//! Capa e cronologia das medições (issue 31; MED01, MED02, MED03 e MED06; PA-01 nas
//! medições; cálculos 4.1; decisão 0029, pendente de confirmação).
//!
//! - a capa existe depois da ordem de início autorizada, com o contrato Em andamento ou
//!   Paralisado, e nasce antes de qualquer quantitativo; quantitativos e valores do período
//!   são da issue 32 (MED05) e não entram aqui;
//! - quem tem Registrar execução na obra (e consulta o contrato) prepara, grava e descarta o
//!   rascunho; quem tem Conferir medição na obra, com segundo fator e sem ter escrito o
//!   rascunho, registra o Sem avanço e reabre a última medição;
//! - o período é um mês civil, contínuo desde o início da execução; o banco grava número,
//!   competência, anterior e o percentual do Sem avanço, e repete cada conferência sob a
//!   trava do contrato;
//! - Sem avanço tem valor zero e justificativa, preserva o acumulado e nunca gera parcela;
//!   a medição financeira fica em rascunho nesta versão e nada é liberado.
use super::*;
use canteiro_domain::measurement::{
    self as md, Frame, Kind, MeasurementError, Pace, Previous, Schedule, Stage, WholePause,
};
use canteiro_persistence::contract_pauses::PauseSaved;
use canteiro_persistence::measurements::*;

pub(super) struct Measurements {
    rows: Vec<StoredMeasurement>,
    evidence: Vec<StoredEvidence>,
    pauses: Vec<WholePauseRow>,
}

pub(super) async fn load_measurements(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Measurements, AuthError> {
    Ok(Measurements {
        rows: tx.measurements(tenant, contract).await?,
        evidence: tx.measurement_evidence(tenant, contract).await?,
        pauses: tx.measurement_whole_pauses(tenant, contract).await?,
    })
}

fn civil(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}
fn show(d: CivilDate) -> String {
    d.as_naive_date().format("%d/%m/%Y").to_string()
}
fn title(m: &StoredMeasurement) -> String {
    format!(
        "Medição nº {}, competência {}",
        m.number,
        civil(&m.competence)
            .map(md::competence_label)
            .unwrap_or_default()
    )
}
fn rule(e: &MeasurementError) -> AuthError {
    let code = match e {
        MeasurementError::Paused { .. } => "contract_measurement_paused",
        MeasurementError::PercentBelow { .. } => "contract_measurement_percent",
        MeasurementError::Overlap { .. }
        | MeasurementError::Gap { .. }
        | MeasurementError::FirstStart { .. } => "contract_measurement_chronology",
        MeasurementError::Justification
        | MeasurementError::DelayReason
        | MeasurementError::Reason
        | MeasurementError::Percent
        | MeasurementError::Choice
        | MeasurementError::DateRange
        | MeasurementError::FinalNoProgress => "contract_measurement_input",
        _ => "contract_measurement_period",
    };
    let kind = if code == "contract_measurement_input" {
        AuthErrorKind::InvalidInput
    } else {
        AuthErrorKind::Conflict
    };
    AuthError::new(kind, code, format!("{e} Nada foi gravado."))
}
fn stale() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "A medição foi alterada por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
fn missing() -> AuthError {
    conflict(
        "contract_measurement_missing",
        "A medição não está mais nesta situação: foi registrada, reaberta ou descartada agora. Atualize a página. Nada foi gravado.",
    )
}
fn record_denied() -> AuthError {
    forbidden(
        "contract_measurement_denied",
        "Preparar ou descartar a medição exige vínculo vigente com o ato Registrar execução na obra da medição e Consultar no contrato. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}
fn review_denied() -> AuthError {
    forbidden(
        "contract_measurement_review_denied",
        "Registrar o Sem avanço ou reabrir a medição exige vínculo vigente com o ato Conferir medição na obra da medição. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}
const SEGREGATION: &str = "Quem escreveu o rascunho não registra a própria medição. Outra pessoa com Conferir medição na obra registra.";
fn segregation() -> AuthError {
    conflict(
        "contract_measurement_segregation",
        &format!("{SEGREGATION} Nada foi gravado."),
    )
}
const FINANCIAL_DRAFT: &str = "A medição financeira fica em rascunho nesta versão: os quantitativos e valores do período entram na etapa seguinte. Nada é consolidado nem liberado para faturamento.";
/// Recusa da conferência final do banco, com o motivo próprio quando houver.
fn final_refusal(saved: PauseSaved) -> AuthError {
    match saved {
        PauseSaved::Refused(Some(why)) => conflict(
            "contract_measurement_refused",
            &format!(
                "A medição não passou na conferência final: {why} Atualize a página e confira. Nada foi gravado."
            ),
        ),
        PauseSaved::Stale => stale(),
        PauseSaved::Duplicate => conflict(
            "contract_measurement_duplicate",
            "Outra capa foi gravada agora neste contrato para a mesma competência ou o mesmo rascunho. Atualize a página para ver a medição existente. Nada foi gravado.",
        ),
        _ => conflict(
            "contract_measurement_refused",
            "A medição não passou na conferência final: situação do contrato, vínculo, período ou cronologia mudaram agora. Atualize a página e confira. Nada foi gravado.",
        ),
    }
}
fn saved_ok(saved: PauseSaved) -> Result<(), AuthError> {
    match saved {
        PauseSaved::Done => Ok(()),
        other => Err(final_refusal(other)),
    }
}

/// Contrato e obra do formulário (`contrato:obra`).
pub(super) fn target_of(raw: &str) -> Option<(Uuid, Uuid)> {
    let (c, w) = raw.trim().split_once(':')?;
    Some((Uuid::parse_str(c).ok()?, Uuid::parse_str(w).ok()?))
}
fn target_text(c: Uuid, w: Uuid) -> String {
    format!("{c}:{w}")
}

impl Measurements {
    fn draft(&self) -> Option<&StoredMeasurement> {
        self.rows.iter().find(|m| m.state == "draft")
    }
    fn find(&self, id: Uuid) -> Option<&StoredMeasurement> {
        self.rows.iter().find(|m| m.id == id)
    }
    /// Última medição viva antes da informada (ou do fim), como o banco calcula.
    fn last_live(&self, except: Option<Uuid>, below: Option<i32>) -> Option<&StoredMeasurement> {
        self.rows
            .iter()
            .filter(|m| m.state != "discarded" && Some(m.id) != except)
            .filter(|m| below.is_none_or(|b| m.number < b))
            .max_by_key(|m| m.number)
    }
    fn successor(&self, m: &StoredMeasurement) -> Option<&StoredMeasurement> {
        self.rows
            .iter()
            .filter(|x| x.state != "discarded" && x.number > m.number)
            .min_by_key(|x| x.number)
    }
    fn top(&self) -> i32 {
        self.rows.iter().map(|m| m.number).max().unwrap_or(0)
    }
    fn evidence_of(&self, id: Uuid) -> impl Iterator<Item = &StoredEvidence> {
        self.evidence.iter().filter(move |e| e.measurement_id == id)
    }
    fn whole_pauses(&self) -> Vec<WholePause> {
        self.pauses
            .iter()
            .filter_map(|p| {
                Some(WholePause {
                    number: p.number,
                    start: civil(&p.start_on)?,
                    resume: p.resumed_on.as_deref().and_then(civil),
                })
            })
            .collect()
    }
}

/// Saída que existe nesta versão para um rascunho que impede o próximo ato.
fn draft_exit(d: &StoredMeasurement) -> &'static str {
    if d.kind == "financial" {
        "A medição financeira não é registrada nesta versão, porque os quantitativos ainda não existem: mude o tipo desse rascunho para Sem avanço, se não houve execução no período, ou descarte-o."
    } else if d.first_consolidated_at.is_some() {
        "Peça a quem tem Conferir medição na obra que registre de novo esse rascunho reaberto."
    } else {
        "Peça a quem tem Conferir medição na obra que registre esse rascunho, ou descarte-o."
    }
}

fn previous(m: Option<&StoredMeasurement>) -> Result<Option<Previous>, AuthError> {
    let Some(m) = m else { return Ok(None) };
    if m.state != "consolidated" {
        return Err(conflict(
            "contract_measurement_chronology",
            &format!(
                "A medição nº {} ainda está em rascunho: a próxima capa segue da última medição consolidada. {} Nada foi gravado.",
                m.number,
                draft_exit(m)
            ),
        ));
    }
    Ok(Some(Previous {
        number: m.number,
        start: civil(&m.period_start).ok_or_else(AuthError::unavailable)?,
        end: civil(&m.period_end).ok_or_else(AuthError::unavailable)?,
        physical: m.physical_percent.clone(),
    }))
}

/// Contexto do contrato para a cronologia: nulo sem ordem de início autorizada.
fn frame(l: &Loaded) -> Option<Frame> {
    Some(Frame {
        execution_start: civil(&l.starts.authorized()?.start_date)?,
        formal_end: l.pauses.formal_end(l, None)?,
        valid_to: l.c.valid_to.as_deref().and_then(civil)?,
        today: l.today,
    })
}

fn not_started() -> AuthError {
    conflict(
        "contract_measurement_not_started",
        "A medição existe depois da ordem de início autorizada, com o contrato Em andamento ou Paralisado. Nada foi gravado.",
    )
}
fn operable(l: &Loaded) -> Result<Frame, AuthError> {
    if state_of(&l.c) != InstrumentState::Formalized {
        return Err(not_started());
    }
    let f = frame(l).ok_or_else(not_started)?;
    match l.c.execution_status.as_deref() {
        Some("in_progress" | "paused") => Ok(f),
        other => Err(conflict(
            "contract_measurement_status",
            &format!(
                "A medição existe com o contrato Em andamento ou Paralisado. A situação atual é {}. Nada foi gravado.",
                status_label(other.unwrap_or_default())
            ),
        )),
    }
}

/// Capa conferida pela aplicação, antes do banco.
struct Checked {
    kind: Kind,
    stage: Stage,
    start: CivilDate,
    end: CivilDate,
    schedule: Schedule,
    delay_reason: Option<String>,
    pace: Pace,
    physical: String,
    justification: Option<String>,
    previous: Option<i32>,
}
impl Checked {
    fn cover(&self, contract: Uuid, work: Uuid) -> (Uuid, Uuid, [String; 2]) {
        (
            contract,
            work,
            [self.start.to_string(), self.end.to_string()],
        )
    }
}

fn check_cover(
    l: &Loaded,
    ms: &Measurements,
    input: &MeasurementInput,
    this: Option<&StoredMeasurement>,
) -> Result<Checked, AuthError> {
    let f = operable(l)?;
    let kind = Kind::parse(input.kind.trim()).map_err(|e| rule(&e))?;
    let stage = Stage::parse(input.stage.trim()).map_err(|e| rule(&e))?;
    if kind == Kind::NoProgress && stage == Stage::Final {
        return Err(rule(&MeasurementError::FinalNoProgress));
    }
    if kind == Kind::Financial && this.is_some_and(|m| m.first_consolidated_at.is_some()) {
        return Err(input_error(
            "A medição reaberta foi registrada como Sem avanço e continua desse tipo: a medição financeira depende dos quantitativos, que ainda não existem nesta versão.",
        ));
    }
    let start = civil(input.period_start.trim())
        .ok_or_else(|| input_error("Informe a data inicial do período no calendário."))?;
    let end = civil(input.period_end.trim())
        .ok_or_else(|| input_error("Informe a data final do período no calendário."))?;
    let prev_row = ms.last_live(this.map(|m| m.id), this.map(|m| m.number));
    let prev = previous(prev_row)?;
    md::check_period(start, end, stage, &f, prev.as_ref()).map_err(|e| rule(&e))?;
    if kind == Kind::Financial
        && let Some(p) = md::paused_whole(start, end, &ms.whole_pauses())
    {
        return Err(rule(&MeasurementError::Paused {
            pause: p.number,
            start: show(p.start),
        }));
    }
    let schedule = Schedule::parse(input.schedule_status.trim()).map_err(|e| rule(&e))?;
    let delay_reason = if schedule == Schedule::Delayed {
        Some(md::delay_reason(&input.delay_reason).map_err(|e| rule(&e))?)
    } else {
        None
    };
    let pace = Pace::parse(input.pace.trim()).map_err(|e| rule(&e))?;
    let physical = match kind {
        Kind::NoProgress => prev
            .as_ref()
            .map_or_else(|| "0".to_owned(), |p| p.physical.clone()),
        Kind::Financial => {
            md::check_physical(&input.physical_percent, prev.as_ref()).map_err(|e| rule(&e))?
        }
    };
    let justification = match (kind, input.justification.trim().is_empty()) {
        (Kind::Financial, true) => None,
        _ => Some(md::justification(&input.justification).map_err(|e| rule(&e))?),
    };
    Ok(Checked {
        kind,
        stage,
        start,
        end,
        schedule,
        delay_reason,
        pace,
        physical,
        justification,
        previous: prev.map(|p| p.number),
    })
}

fn input_error(message: &str) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "contract_measurement_input",
        format!("{message} Nada foi gravado."),
    )
}

/// Evidências pedidas, na ordem, conferidas contra as opções do contexto. Com `lenient`,
/// as que não cabem no novo contexto são deixadas de fora (mudança confirmada).
fn pick_evidence(
    raw: &[String],
    options: &[EvidenceOption],
    lenient: bool,
) -> Result<(Vec<EvidenceOption>, usize), AuthError> {
    if raw.len() > md::MAX_EVIDENCE {
        return Err(input_error("A medição aceita até 50 evidências."));
    }
    let mut out: Vec<EvidenceOption> = Vec::new();
    let mut dropped = 0;
    for value in raw {
        let found = value.split_once(':').and_then(|(k, id)| {
            let id = Uuid::parse_str(id).ok()?;
            options.iter().find(|o| o.kind == k && o.ref_id == id)
        });
        match found {
            Some(o) if out.iter().any(|x| x.kind == o.kind && x.ref_id == o.ref_id) => {
                return Err(input_error("A mesma evidência foi escolhida duas vezes."));
            }
            Some(o) => out.push(o.clone()),
            None if lenient => dropped += 1,
            None => {
                return Err(AuthError::new(
                    AuthErrorKind::InvalidInput,
                    "contract_measurement_evidence",
                    "Uma evidência escolhida não serve para esta medição: a folha do diário é da obra, com data no período e revisão confirmada; o documento é ativo, da obra ou do contrato; a não conformidade é da obra. Escolha da lista. Nada foi gravado.",
                ));
            }
        }
    }
    Ok((out, dropped))
}

async fn work_acts(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    work: Uuid,
) -> Result<BTreeSet<AccessAction>, AuthError> {
    let now = tx.now().await?;
    access::actions_on(tx, tenant, actor, work, now).await
}

async fn require_record(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    work: Uuid,
) -> Result<(), AuthError> {
    if work_acts(tx, tenant, actor, work)
        .await?
        .contains(&AccessAction::RecordExecution)
    {
        Ok(())
    } else {
        Err(record_denied())
    }
}

async fn person(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    user: Uuid,
    shown: bool,
    role: &str,
) -> Result<String, AuthError> {
    if !shown {
        return Ok(role.to_owned());
    }
    Ok(tx
        .org_member(tenant, user)
        .await?
        .map_or_else(|| role.to_owned(), |m| m.email))
}

fn percent_label(v: &str) -> String {
    md::percent_label(v)
}
fn percent_input(v: &str) -> String {
    v.replace('.', ",")
}

fn input_of(m: &StoredMeasurement, ms: &Measurements) -> MeasurementInput {
    MeasurementInput {
        target: target_text(m.contract_id, m.work_id),
        kind: m.kind.clone(),
        stage: m.stage.clone(),
        period_start: m.period_start.clone(),
        period_end: m.period_end.clone(),
        schedule_status: m.schedule_status.clone(),
        delay_reason: m.delay_reason.clone().unwrap_or_default(),
        pace: m.pace.clone(),
        physical_percent: percent_input(&m.physical_percent),
        justification: m.justification.clone().unwrap_or_default(),
        evidence: ms
            .evidence_of(m.id)
            .map(|e| format!("{}:{}", e.kind, e.ref_id))
            .collect(),
    }
}

fn choices<T: Copy>(
    all: &[T],
    value: impl Fn(T) -> &'static str,
    label: impl Fn(T) -> &'static str,
) -> Vec<PauseChoice> {
    all.iter()
        .map(|c| PauseChoice {
            value: value(*c).into(),
            label: label(*c).into(),
        })
        .collect()
}

fn line(label: &str, value: impl Into<String>) -> PauseLine {
    PauseLine {
        label: label.into(),
        value: value.into(),
    }
}

fn label_of<T: Copy>(
    raw: &str,
    parse: fn(&str) -> Result<T, MeasurementError>,
    label: fn(T) -> &'static str,
) -> String {
    parse(raw).map(label).unwrap_or_default().to_owned()
}

/// Seção Medições da ficha.
#[allow(clippy::too_many_lines)]
pub(super) async fn measurement_view(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    l: &Loaded,
    people: bool,
    see: &(dyn Fn(Option<Uuid>) -> bool + Sync),
) -> Result<MeasurementView, AuthError> {
    let ms = &l.measurements;
    let base = MeasurementView {
        ruleset: md::RULESET.into(),
        kinds: choices(Kind::ALL, Kind::as_str, Kind::label),
        stages: choices(Stage::ALL, Stage::as_str, Stage::label),
        schedules: choices(Schedule::ALL, Schedule::as_str, Schedule::label),
        paces: choices(Pace::ALL, Pace::as_str, Pace::label),
        ..MeasurementView::default()
    };
    let Some(f) = (state_of(&l.c) == InstrumentState::Formalized)
        .then(|| frame(l))
        .flatten()
    else {
        return Ok(MeasurementView {
            note: "A medição existe depois da ordem de início autorizada, com o contrato Em andamento ou Paralisado.".into(),
            ..base
        });
    };
    let mut record = BTreeSet::new();
    let mut review = BTreeSet::new();
    for w in &l.works {
        let acts = work_acts(tx, tenant, actor.id, w.work_id).await?;
        if acts.contains(&AccessAction::RecordExecution) {
            record.insert(w.work_id);
        }
        if acts.contains(&AccessAction::ReviewMeasurement) {
            review.insert(w.work_id);
        }
    }
    let work_name = |w: Uuid| {
        l.works
            .iter()
            .find(|x| x.work_id == w)
            .map(|x| x.work_name.clone())
            .unwrap_or_default()
    };
    let status_ok = matches!(
        l.c.execution_status.as_deref(),
        Some("in_progress" | "paused")
    );
    let last = ms.last_live(None, None).map(|m| m.id);
    let mut items = Vec::new();
    for m in ms.rows.iter().rev() {
        let start = civil(&m.period_start).ok_or_else(AuthError::unavailable)?;
        let end = civil(&m.period_end).ok_or_else(AuthError::unavailable)?;
        let author = see(Some(m.created_by));
        let mut lines = vec![
            line("Tipo", label_of(&m.kind, Kind::parse, Kind::label)),
            line("Etapa", label_of(&m.stage, Stage::parse, Stage::label)),
            line("Período", format!("{} a {}", show(start), show(end))),
            line("Obra", work_name(m.work_id)),
            line(
                "Cronograma",
                label_of(&m.schedule_status, Schedule::parse, Schedule::label),
            ),
        ];
        if let Some(r) = &m.delay_reason {
            lines.push(line(
                "Motivo do atraso",
                if author {
                    r.clone()
                } else {
                    REASON_HIDDEN.to_owned()
                },
            ));
        }
        lines.push(line("Ritmo", label_of(&m.pace, Pace::parse, Pace::label)));
        lines.push(line(
            "Percentual físico acumulado",
            percent_label(&m.physical_percent),
        ));
        lines.push(line(
            "Valor do período",
            if m.kind == "no_progress" {
                "R$ 0,00, sem parcela faturável".to_owned()
            } else {
                "Calculado com os quantitativos, na etapa seguinte; sem parcela faturável"
                    .to_owned()
            },
        ));
        if let Some(j) = &m.justification {
            lines.push(line(
                "Justificativa",
                if author {
                    j.clone()
                } else {
                    REASON_HIDDEN.to_owned()
                },
            ));
        }
        lines.push(line(
            "Anterior",
            m.previous_id.and_then(|p| ms.find(p)).map_or_else(
                || "Primeira medição do contrato".to_owned(),
                |p| format!("Medição nº {}", p.number),
            ),
        ));
        lines.push(line(
            "Preparada",
            format!(
                "{} por {}",
                br_time(m.created_at),
                person(
                    tx,
                    tenant,
                    m.created_by,
                    people || m.created_by == actor.id,
                    "quem prepara a medição"
                )
                .await?
            ),
        ));
        if let (Some(by), Some(at)) = (m.consolidated_by, m.consolidated_at) {
            lines.push(line(
                "Registrada",
                format!(
                    "{} por {}",
                    br_time(at),
                    person(
                        tx,
                        tenant,
                        by,
                        people || by == actor.id,
                        "quem confere a medição"
                    )
                    .await?
                ),
            ));
        }
        if m.reopen_count > 0 {
            lines.push(line(
                "Reaberta",
                format!(
                    "{} vez(es); motivo: {}",
                    m.reopen_count,
                    if see(m.reopened_by) {
                        m.reopen_reason.clone().unwrap_or_default()
                    } else {
                        REASON_HIDDEN.to_owned()
                    }
                ),
            ));
        }
        if let Some(r) = &m.discard_reason {
            lines.push(line(
                "Motivo do descarte",
                if see(m.discarded_by) {
                    r.clone()
                } else {
                    REASON_HIDDEN.to_owned()
                },
            ));
        }
        let mut pending = Vec::new();
        let mut actions = Vec::new();
        let editor = m.editors.contains(&actor.id);
        let button =
            |act: &str, label: &str, primary: bool, needs_reason: bool, blocker: String| {
                PauseActionView {
                    act: act.into(),
                    target_id: m.id.to_string(),
                    target_version: m.version,
                    label: label.into(),
                    primary,
                    needs_reason,
                    blocker,
                }
            };
        match m.state.as_str() {
            "draft" => {
                if m.kind == "financial" {
                    pending.push(FINANCIAL_DRAFT.to_owned());
                } else {
                    if end > l.today {
                        pending.push(format!(
                            "O registro Sem avanço é feito a partir de {}, último dia do período.",
                            show(end)
                        ));
                    }
                    pending.push(SEGREGATION.to_owned());
                    if review.contains(&m.work_id) {
                        let blocker = if !status_ok {
                            "A medição existe com o contrato Em andamento ou Paralisado.".to_owned()
                        } else if end > l.today {
                            format!("Disponível a partir de {}.", show(end))
                        } else if editor {
                            SEGREGATION.to_owned()
                        } else if !actor.mfa {
                            "Ative a verificação em duas etapas na página de acesso.".to_owned()
                        } else {
                            String::new()
                        };
                        actions.push(button(
                            "register",
                            "Registrar sem avanço",
                            true,
                            false,
                            blocker,
                        ));
                    }
                }
                if m.first_consolidated_at.is_none() && record.contains(&m.work_id) {
                    actions.push(button(
                        "discard",
                        "Descartar rascunho",
                        false,
                        true,
                        String::new(),
                    ));
                }
            }
            "consolidated" if review.contains(&m.work_id) => {
                let blocker = match ms.successor(m) {
                    _ if !status_ok => {
                        "A medição existe com o contrato Em andamento ou Paralisado.".to_owned()
                    }
                    Some(s) if s.state == "consolidated" => format!(
                        "A medição nº {}, consolidada, sucede esta: medição com sucessora consolidada não é reaberta.",
                        s.number
                    ),
                    Some(s) if s.first_consolidated_at.is_none() => format!(
                        "A medição nº {}, em rascunho, sucede esta: descarte esse rascunho antes de reabrir.",
                        s.number
                    ),
                    Some(s) => format!(
                        "A medição nº {}, reaberta, sucede esta: medição com sucessora não é reaberta.",
                        s.number
                    ),
                    None if !actor.mfa => {
                        "Ative a verificação em duas etapas na página de acesso.".to_owned()
                    }
                    None => String::new(),
                };
                if Some(m.id) == last || !blocker.is_empty() {
                    actions.push(button("reopen", "Reabrir", false, true, blocker));
                }
            }
            _ => {}
        }
        items.push(MeasurementItemView {
            id: m.id.to_string(),
            version: m.version,
            number: m.number,
            title: title(m),
            state: m.state.clone(),
            state_label: match (m.state.as_str(), m.reopen_count > 0) {
                ("draft", true) => "Reaberta para correção",
                ("draft", false) => "Rascunho",
                ("consolidated", _) => "Registrada sem avanço",
                _ => "Descartada",
            }
            .into(),
            lines,
            evidence: ms.evidence_of(m.id).map(|e| e.label.clone()).collect(),
            pending,
            actions,
        });
    }
    // Próximo período e formulário.
    let draft = ms.draft();
    let prev = ms.last_live(draft.map(|d| d.id), draft.map(|d| d.number));
    let next = previous(prev).ok().flatten();
    let (n_start, n_end) =
        md::next_period(&f, next.as_ref()).map_err(|_| AuthError::unavailable())?;
    let next_label = if n_start > f.formal_end {
        format!(
            "O término formal da execução, {}, já passou: nova medição depende de aditivo, que ainda não existe nesta versão.",
            show(f.formal_end)
        )
    } else {
        format!(
            "Próximo período da cronologia: {} a {}, competência {}.",
            show(n_start),
            show(n_end),
            md::competence_label(md::competence(n_start).map_err(|_| AuthError::unavailable())?)
        )
    };
    let can_edit = draft.is_some_and(|d| record.contains(&d.work_id)) && status_ok;
    let prepare_blocker = if !status_ok {
        "A medição existe com o contrato Em andamento ou Paralisado.".to_owned()
    } else if record.is_empty() {
        "Preparar a medição exige vínculo vigente com o ato Registrar execução em uma obra do contrato.".to_owned()
    } else if let Some(d) = draft {
        format!(
            "A medição nº {} está em rascunho, e o contrato tem uma capa aberta por vez. {}",
            d.number,
            draft_exit(d)
        )
    } else if ms.top() >= md::MAX_MEASUREMENTS {
        "O contrato chegou ao limite de 999 medições.".to_owned()
    } else if n_start > f.formal_end {
        next_label.clone()
    } else if n_start > l.today {
        format!(
            "O próximo período começa em {}: a capa é preparada a partir desse dia.",
            show(n_start)
        )
    } else {
        String::new()
    };
    let form = match draft {
        Some(d) if can_edit => input_of(d, ms),
        _ => {
            let paused = md::paused_whole(n_start, n_end, &ms.whole_pauses()).is_some();
            MeasurementInput {
                target: l
                    .works
                    .iter()
                    .find(|w| record.contains(&w.work_id))
                    .map(|w| target_text(l.c.id, w.work_id))
                    .unwrap_or_default(),
                kind: if paused {
                    Kind::NoProgress
                } else {
                    Kind::Financial
                }
                .as_str()
                .into(),
                stage: Stage::Partial.as_str().into(),
                period_start: n_start.to_string(),
                period_end: n_end.to_string(),
                schedule_status: Schedule::OnTime.as_str().into(),
                pace: Pace::Normal.as_str().into(),
                physical_percent: percent_input(
                    &next
                        .as_ref()
                        .map_or_else(|| "0".to_owned(), |p| p.physical.clone()),
                ),
                ..MeasurementInput::default()
            }
        }
    };
    let code = l.c.code.clone();
    let mut targets: Vec<PauseChoice> = l
        .works
        .iter()
        .filter(|w| record.contains(&w.work_id))
        .map(|w| PauseChoice {
            value: target_text(l.c.id, w.work_id),
            label: format!("{code}, obra {}", w.work_name),
        })
        .collect();
    // O rascunho nunca consolidado e mais recente muda de contrato (MED01).
    if let Some(d) =
        draft.filter(|d| can_edit && d.first_consolidated_at.is_none() && d.number == ms.top())
    {
        let reach: Vec<Uuid> = reachable(tx, tenant, actor.id)
            .await?
            .into_iter()
            .filter(|c| *c != d.contract_id)
            .collect();
        for o in tx.measurement_contexts(tenant, &reach).await? {
            if work_acts(tx, tenant, actor.id, o.work_id)
                .await?
                .contains(&AccessAction::RecordExecution)
            {
                targets.push(PauseChoice {
                    value: target_text(o.contract_id, o.work_id),
                    label: format!("{}, obra {}", o.code, o.work_name),
                });
            }
        }
    }
    let evidences = match target_of(&form.target) {
        Some((c, w)) if c == l.c.id && (can_edit || prepare_blocker.is_empty()) => tx
            .measurement_evidence_options(tenant, c, w, (&form.period_start, &form.period_end))
            .await?
            .into_iter()
            .map(|o| PauseChoice {
                value: format!("{}:{}", o.kind, o.ref_id),
                label: o.label,
            })
            .collect(),
        _ => vec![],
    };
    Ok(MeasurementView {
        available: true,
        note: "A capa registra competência, período e situação; quantitativos e valores do período entram na etapa seguinte. Nenhuma medição desta versão libera faturamento.".into(),
        next_label,
        items,
        can_prepare: prepare_blocker.is_empty(),
        prepare_blocker,
        can_edit,
        draft_id: draft.filter(|_| can_edit).map(|d| d.id.to_string()).unwrap_or_default(),
        draft_version: draft.filter(|_| can_edit).map_or(0, |d| d.version),
        draft_has_evidence: draft.is_some_and(|d| ms.evidence_of(d.id).next().is_some()),
        form,
        targets,
        evidences,
        ..base
    })
}

fn audit_cover(a: AuditDraft, c: &Checked, work: &str, code: &str, evidence: usize) -> AuditDraft {
    a.after("contrato", code.to_owned())
        .after("obra", work.to_owned())
        .after("tipo_medicao", c.kind.label())
        .after("etapa_medicao", c.stage.label())
        .after("periodo", format!("{} a {}", show(c.start), show(c.end)))
        .after(
            "competencia",
            md::competence(c.start)
                .map(md::competence_label)
                .unwrap_or_default(),
        )
        .after("cronograma", c.schedule.label())
        .after_if(
            c.delay_reason.is_some(),
            "motivo_atraso",
            c.delay_reason.clone().unwrap_or_default(),
        )
        .after("ritmo", c.pace.label())
        .after("percentual_fisico", md::percent_label(&c.physical))
        .after_if(
            c.justification.is_some(),
            "justificativa_medicao",
            c.justification.clone().unwrap_or_default(),
        )
        .after(
            "anterior",
            c.previous.map_or_else(
                || "Primeira medição do contrato".to_owned(),
                |n| format!("Medição nº {n}"),
            ),
        )
        .after("evidencias", evidence.to_string())
}

impl AuthService {
    #[allow(clippy::too_many_lines)]
    pub(super) async fn contract_measurement_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        contract: Uuid,
        l: &Loaded,
        command: &ContractCommand,
    ) -> Result<String, AuthError> {
        let ms = &l.measurements;
        let audit = |action: &'static str, scope: Uuid| {
            AuditDraft::new(action, ENTITY, Some(scope))
                .scope(Some(scope))
                .after("regras", md::RULESET)
        };
        let code = l.c.code.clone();
        let work_name = |l: &Loaded, w: Uuid| {
            l.works
                .iter()
                .find(|x| x.work_id == w)
                .map(|x| x.work_name.clone())
                .unwrap_or_default()
        };
        match command {
            ContractCommand::PrepareMeasurement { measurement, .. } => {
                let (c, w) = target_of(&measurement.target)
                    .filter(|(c, w)| *c == contract && l.works.iter().any(|x| x.work_id == *w))
                    .ok_or_else(|| input_error("Escolha a obra deste contrato na lista."))?;
                require_record(tx, tenant, actor.id, w).await?;
                operable(l)?;
                if let Some(d) = ms.draft() {
                    return Err(conflict(
                        "contract_measurement_open_draft",
                        &format!(
                            "O contrato já tem a medição nº {} em rascunho, e tem uma capa aberta por vez. {} Nada foi gravado.",
                            d.number,
                            draft_exit(d)
                        ),
                    ));
                }
                if ms.top() >= md::MAX_MEASUREMENTS {
                    return Err(conflict(
                        "contract_measurement_limit",
                        "O contrato chegou ao limite de 999 medições. Nada foi gravado.",
                    ));
                }
                let checked = check_cover(l, ms, measurement, None)?;
                let (_, _, period) = checked.cover(c, w);
                let options = tx
                    .measurement_evidence_options(tenant, c, w, (&period[0], &period[1]))
                    .await?;
                let (evidence, _) = pick_evidence(&measurement.evidence, &options, false)?;
                let id = Uuid::new_v4();
                let cover = store_cover(&checked, c, w, &period);
                saved_ok(tx.measurement_insert(tenant, id, &cover, actor.id).await?)?;
                for e in &evidence {
                    saved_ok(
                        tx.measurement_evidence_insert(tenant, id, e, actor.id)
                            .await?,
                    )?;
                }
                let stored = tx
                    .measurement_lock(tenant, id)
                    .await?
                    .ok_or_else(AuthError::unavailable)?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit_cover(
                        audit("contract_measurement_prepared", contract)
                            .after("numero_medicao", format!("Medição nº {}", stored.number)),
                        &checked,
                        &work_name(l, w),
                        &code,
                        evidence.len(),
                    ),
                )
                .await?;
                Ok(match checked.kind {
                    Kind::NoProgress => format!(
                        "{} preparada em rascunho como Sem avanço, com valor zero e o percentual físico acumulado preservado. Quem confere a medição na obra registra a competência a partir de {}. Nada foi liberado para faturamento.",
                        title(&stored),
                        show(checked.end)
                    ),
                    Kind::Financial => format!(
                        "{} preparada em rascunho como medição financeira. {FINANCIAL_DRAFT}",
                        title(&stored)
                    ),
                })
            }
            ContractCommand::SaveMeasurement {
                measurement_id,
                measurement_version,
                measurement,
                confirm_context_change,
                ..
            } => {
                let mid = Uuid::parse_str(measurement_id).map_err(|_| missing())?;
                let m = tx
                    .measurement_lock(tenant, mid)
                    .await?
                    .filter(|m| m.contract_id == contract)
                    .ok_or_else(missing)?;
                if m.state != "draft" {
                    return Err(missing());
                }
                if m.version != *measurement_version {
                    return Err(stale());
                }
                require_record(tx, tenant, actor.id, m.work_id).await?;
                let (c, w) = target_of(&measurement.target)
                    .ok_or_else(|| input_error("Escolha o contrato e a obra na lista."))?;
                let moved = (c, w) != (m.contract_id, m.work_id);
                let has_evidence = ms.evidence_of(m.id).count();
                if moved {
                    if m.first_consolidated_at.is_some() {
                        return Err(conflict(
                            "contract_measurement_context_locked",
                            "Medição que já foi consolidada continua no seu contrato e na sua obra: corrija o rascunho reaberto sem mudar o contexto. Nada foi gravado.",
                        ));
                    }
                    if c != contract && m.number != ms.top() {
                        return Err(conflict(
                            "contract_measurement_context_locked",
                            "Só o rascunho mais recente do contrato muda de contrato, para não deixar falha na numeração. Descarte este e prepare a capa no outro contrato. Nada foi gravado.",
                        ));
                    }
                    require_record(tx, tenant, actor.id, w).await?;
                    if has_evidence > 0 && !confirm_context_change {
                        return Err(conflict(
                            "contract_measurement_context_confirm",
                            &format!(
                                "Mudar o contrato ou a obra retira as {has_evidence} evidências escolhidas no contexto anterior; as que você mantiver na lista são conferidas de novo no novo contexto e as que não servirem ficam de fora. Confirme a mudança para continuar. O que você digitou continua na tela. Nada foi gravado."
                            ),
                        ));
                    }
                }
                // Contrato de destino: carregado com trava (a ordem das travas é do comando).
                let other = if c == contract {
                    None
                } else {
                    if !reachable(tx, tenant, actor.id).await?.contains(&c) {
                        return Err(unavailable());
                    }
                    Some(Box::pin(load(tx, tenant, c, true)).await?)
                };
                let target_l = other.as_ref().unwrap_or(l);
                if !target_l.works.iter().any(|x| x.work_id == w) {
                    return Err(input_error("Escolha a obra do contrato na lista."));
                }
                if other.is_some() {
                    if let Some(d) = target_l.measurements.draft() {
                        return Err(conflict(
                            "contract_measurement_open_draft",
                            &format!(
                                "O contrato de destino já tem a medição nº {} em rascunho, e tem uma capa aberta por vez. {} Nada foi gravado.",
                                d.number,
                                draft_exit(d)
                            ),
                        ));
                    }
                    if target_l.measurements.top() >= md::MAX_MEASUREMENTS {
                        return Err(conflict(
                            "contract_measurement_limit",
                            "O contrato de destino chegou ao limite de 999 medições. Nada foi gravado.",
                        ));
                    }
                }
                let this = (c == contract).then_some(&m);
                let checked = check_cover(target_l, &target_l.measurements, measurement, this)?;
                let (_, _, period) = checked.cover(c, w);
                let options = tx
                    .measurement_evidence_options(tenant, c, w, (&period[0], &period[1]))
                    .await?;
                let (evidence, dropped) = pick_evidence(&measurement.evidence, &options, moved)?;
                let before = input_of(&m, ms);
                let cover = store_cover(&checked, c, w, &period);
                let now_input = MeasurementInput {
                    target: target_text(c, w),
                    kind: checked.kind.as_str().into(),
                    stage: checked.stage.as_str().into(),
                    period_start: period[0].clone(),
                    period_end: period[1].clone(),
                    schedule_status: checked.schedule.as_str().into(),
                    delay_reason: checked.delay_reason.clone().unwrap_or_default(),
                    pace: checked.pace.as_str().into(),
                    physical_percent: percent_input(&checked.physical),
                    justification: checked.justification.clone().unwrap_or_default(),
                    evidence: evidence
                        .iter()
                        .map(|e| format!("{}:{}", e.kind, e.ref_id))
                        .collect(),
                };
                if now_input == before {
                    return Ok("Nada mudou no rascunho da medição.".into());
                }
                let mut changed = Vec::new();
                for (label, a, b) in [
                    ("contrato e obra", &before.target, &now_input.target),
                    ("tipo", &before.kind, &now_input.kind),
                    ("etapa", &before.stage, &now_input.stage),
                    ("início", &before.period_start, &now_input.period_start),
                    ("fim", &before.period_end, &now_input.period_end),
                    (
                        "cronograma",
                        &before.schedule_status,
                        &now_input.schedule_status,
                    ),
                    (
                        "motivo do atraso",
                        &before.delay_reason,
                        &now_input.delay_reason,
                    ),
                    ("ritmo", &before.pace, &now_input.pace),
                    (
                        "percentual físico",
                        &before.physical_percent,
                        &now_input.physical_percent,
                    ),
                    (
                        "justificativa",
                        &before.justification,
                        &now_input.justification,
                    ),
                ] {
                    if a != b {
                        changed.push(label);
                    }
                }
                if before.evidence != now_input.evidence {
                    changed.push("evidências");
                }
                let evidence_touched = before.evidence != now_input.evidence
                    || before.period_start != now_input.period_start
                    || before.period_end != now_input.period_end
                    || moved;
                if evidence_touched {
                    saved_ok(tx.measurement_evidence_clear(tenant, m.id).await?)?;
                }
                saved_ok(
                    tx.measurement_save(tenant, m.id, m.version, &cover, actor.id)
                        .await?,
                )?;
                if evidence_touched {
                    for e in &evidence {
                        saved_ok(
                            tx.measurement_evidence_insert(tenant, m.id, e, actor.id)
                                .await?,
                        )?;
                    }
                }
                let stored = tx
                    .measurement_lock(tenant, m.id)
                    .await?
                    .ok_or_else(AuthError::unavailable)?;
                let target_code = target_l.c.code.clone();
                if moved {
                    let shift = |a: AuditDraft| {
                        a.before("contrato", code.clone())
                            .before("obra", work_name(l, m.work_id))
                            .before("numero_medicao", format!("Medição nº {}", m.number))
                            .after("contrato", target_code.clone())
                            .after("obra", work_name(target_l, w))
                            .after("numero_medicao", format!("Medição nº {}", stored.number))
                            .after("evidencias_retiradas", (has_evidence).to_string())
                            .after("evidencias_mantidas", evidence.len().to_string())
                    };
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        shift(audit("contract_measurement_context_changed", contract)),
                    )
                    .await?;
                    if c != contract {
                        protection::record(
                            tx,
                            tenant,
                            actor.id,
                            shift(audit("contract_measurement_context_changed", c)),
                        )
                        .await?;
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit_cover(
                        audit("contract_measurement_saved", c)
                            .after("numero_medicao", format!("Medição nº {}", stored.number))
                            .after("campos_alterados", changed.join(", ")),
                        &checked,
                        &work_name(target_l, w),
                        &target_code,
                        evidence.len(),
                    ),
                )
                .await?;
                let dropped_text = if dropped > 0 {
                    format!(
                        " {dropped} evidência(s) não serviam no novo contexto e ficaram de fora."
                    )
                } else {
                    String::new()
                };
                Ok(if c == contract {
                    format!(
                        "Rascunho da medição nº {} gravado ({}).{dropped_text}",
                        stored.number,
                        changed.join(", ")
                    )
                } else {
                    format!(
                        "Rascunho movido para o contrato {target_code}, obra {}, como {}.{dropped_text} Abra esse contrato para continuar; aqui a medição nº {} fica fora da numeração viva.",
                        work_name(target_l, w),
                        title(&stored),
                        m.number
                    )
                })
            }
            ContractCommand::DecideMeasurement {
                act,
                target_id,
                target_version,
                reason,
                ..
            } => {
                let act = match act.as_str() {
                    "register" | "reopen" | "discard" => act.as_str(),
                    _ => return Err(input_error("Escolha um ato da medição na ficha.")),
                };
                let mid = Uuid::parse_str(target_id).map_err(|_| missing())?;
                let m = tx
                    .measurement_lock(tenant, mid)
                    .await?
                    .filter(|m| m.contract_id == contract)
                    .ok_or_else(missing)?;
                let expected_state = if act == "reopen" {
                    "consolidated"
                } else {
                    "draft"
                };
                if m.state != expected_state {
                    return Err(missing());
                }
                if m.version != *target_version {
                    return Err(stale());
                }
                let acts = work_acts(tx, tenant, actor.id, m.work_id).await?;
                let end = civil(&m.period_end).ok_or_else(AuthError::unavailable)?;
                match act {
                    "register" => {
                        if !acts.contains(&AccessAction::ReviewMeasurement) {
                            return Err(review_denied());
                        }
                        if !actor.mfa {
                            return Err(mfa_required());
                        }
                        if m.kind != "no_progress" {
                            return Err(conflict(
                                "contract_measurement_financial",
                                FINANCIAL_DRAFT,
                            ));
                        }
                        if m.editors.contains(&actor.id) {
                            return Err(segregation());
                        }
                        md::check_ended(end, l.today).map_err(|e| rule(&e))?;
                        // A cronologia é conferida de novo no estado atual do contrato.
                        check_cover(l, ms, &input_of(&m, ms), Some(&m))?;
                        saved_ok(
                            tx.measurement_update(
                                tenant,
                                m.id,
                                m.version,
                                &MeasurementChange::Consolidate,
                                actor.id,
                            )
                            .await?,
                        )?;
                        protection::record(
                            tx,
                            tenant,
                            actor.id,
                            audit("contract_measurement_registered", contract)
                                .after("numero_medicao", format!("Medição nº {}", m.number))
                                .after(
                                    "competencia",
                                    civil(&m.competence)
                                        .map(md::competence_label)
                                        .unwrap_or_default(),
                                )
                                .after("percentual_fisico", md::percent_label(&m.physical_percent))
                                .after("valor_periodo", "R$ 0,00")
                                .after("parcela_faturavel", "Não"),
                        )
                        .await?;
                        Ok(format!(
                            "{} registrada sem avanço: valor zero, percentual físico acumulado de {} preservado e nenhuma parcela faturável. A próxima capa começa em {}.",
                            title(&m),
                            md::percent_label(&m.physical_percent),
                            civil(&m.period_end)
                                .and_then(|d| d.as_naive_date().succ_opt())
                                .and_then(|d| CivilDate::from_naive_date(d).ok())
                                .map(show)
                                .unwrap_or_default()
                        ))
                    }
                    "reopen" => {
                        if !acts.contains(&AccessAction::ReviewMeasurement) {
                            return Err(review_denied());
                        }
                        if !actor.mfa {
                            return Err(mfa_required());
                        }
                        operable(l)?;
                        let why = md::reason(reason).map_err(|e| rule(&e))?;
                        if let Some(s) = ms.successor(&m) {
                            let text = if s.state == "consolidated" {
                                format!(
                                    "A medição nº {}, consolidada, sucede esta: medição com sucessora consolidada não é reaberta, porque a cadeia cronológica já seguiu dela. A correção de competência anterior depende de ajuste em medição posterior, etapa própria que ainda não existe nesta versão. Nada foi gravado.",
                                    s.number
                                )
                            } else if s.first_consolidated_at.is_none() {
                                format!(
                                    "A medição nº {}, em rascunho, sucede esta: descarte esse rascunho antes de reabrir. Nada foi gravado.",
                                    s.number
                                )
                            } else {
                                format!(
                                    "A medição nº {}, reaberta para correção, sucede esta: medição com sucessora não é reaberta. {} Nada foi gravado.",
                                    s.number,
                                    draft_exit(s)
                                )
                            };
                            return Err(conflict("contract_measurement_successor", &text));
                        }
                        saved_ok(
                            tx.measurement_update(
                                tenant,
                                m.id,
                                m.version,
                                &MeasurementChange::Reopen(&why),
                                actor.id,
                            )
                            .await?,
                        )?;
                        protection::record(
                            tx,
                            tenant,
                            actor.id,
                            audit("contract_measurement_reopened", contract)
                                .after("numero_medicao", format!("Medição nº {}", m.number))
                                .after("motivo_reabertura", why),
                        )
                        .await?;
                        Ok(format!(
                            "{} reaberta para correção. Quem registra a execução na obra corrige o rascunho, e outra pessoa com Conferir medição registra de novo.",
                            title(&m)
                        ))
                    }
                    _ => {
                        if !acts.contains(&AccessAction::RecordExecution) {
                            return Err(record_denied());
                        }
                        if m.first_consolidated_at.is_some() {
                            return Err(conflict(
                                "contract_measurement_discard_locked",
                                &format!(
                                    "A medição nº {} já foi registrada antes: ela não é descartada. Corrija o rascunho e registre de novo. Nada foi gravado.",
                                    m.number
                                ),
                            ));
                        }
                        let why = md::reason(reason).map_err(|e| rule(&e))?;
                        saved_ok(
                            tx.measurement_update(
                                tenant,
                                m.id,
                                m.version,
                                &MeasurementChange::Discard(&why),
                                actor.id,
                            )
                            .await?,
                        )?;
                        protection::record(
                            tx,
                            tenant,
                            actor.id,
                            audit("contract_measurement_discarded", contract)
                                .after("numero_medicao", format!("Medição nº {}", m.number))
                                .after("motivo_descarte_medicao", why),
                        )
                        .await?;
                        Ok(format!(
                            "Rascunho da medição nº {} descartado. O número fica no histórico e não é reaproveitado; a próxima capa recebe o número seguinte.",
                            m.number
                        ))
                    }
                }
            }
            _ => Err(AuthError::unavailable()),
        }
    }
}

fn store_cover<'a>(
    c: &'a Checked,
    contract: Uuid,
    work: Uuid,
    period: &'a [String; 2],
) -> MeasurementCover<'a> {
    MeasurementCover {
        contract_id: contract,
        work_id: work,
        kind: c.kind.as_str(),
        stage: c.stage.as_str(),
        period_start: &period[0],
        period_end: &period[1],
        schedule_status: c.schedule.as_str(),
        delay_reason: c.delay_reason.as_deref(),
        pace: c.pace.as_str(),
        physical_percent: &c.physical,
        justification: c.justification.as_deref(),
    }
}
