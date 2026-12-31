//! Paralisação, retomada e ajuste de prazo (issue 30; PA-01 e PA-02 adaptadas; cálculos 9 e
//! 9.3; decisão 0028, pendente de confirmação).
//!
//! - a paralisação existe depois da ordem de início autorizada, com o contrato Em andamento;
//!   a frente é o contrato inteiro ou um grupo do cronograma aprovado;
//! - o gestor ativo prepara a ordem com emissão, início, causa, justificativa, responsável,
//!   percentual físico exato, evidência de comunicação, termo assinado próprio e foto
//!   histórica; quem tem Formalizar contrato, com segundo fator e alçada, sem ter preparado,
//!   sem gerir nem ter gerido o contrato e sem ligação por delegação, autoriza a partir do
//!   início; no contrato inteiro, a situação passa para Paralisado pelo banco;
//! - a retomada é ordem própria, com a mesma segregação; fecha o intervalo `[início,
//!   retomada)` uma única vez e só com a projeção do término dentro da vigência;
//! - o registro de ajuste de prazo (equivalente privado ao apostilamento) é aprovado por
//!   quem aprova alterações e aplicado pelo gestor uma única vez, com o cronograma aprovado
//!   cobrindo o novo término; muda o prazo formal da frente, nunca a vigência;
//! - execução no escopo parado não é registrada no diário; a ocorrência factual de execução
//!   irregular fica registrada sem liberar cobrança.
use super::*;
use canteiro_domain::pause::{self as pz, AdjustmentState, Cause, Interval, PauseError, State};
use canteiro_persistence::contract_pauses::*;

pub(super) struct Pauses {
    pauses: Vec<StoredPause>,
    resumes: Vec<StoredResume>,
    adjustments: Vec<StoredAdjustment>,
    photos: Vec<StoredPausePhoto>,
    occurrences: Vec<StoredOccurrence>,
    photo_docs: Vec<ContractPhoto>,
    evidence: Vec<ContractEvidence>,
    /// Último serviço executado por grupo, em diário confirmado (revisão 030, I6).
    executions: Vec<FrontExecution>,
}

pub(super) async fn load_pauses(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Pauses, AuthError> {
    Ok(Pauses {
        pauses: tx.contract_pauses(tenant, contract).await?,
        resumes: tx.contract_resumes(tenant, contract).await?,
        adjustments: tx.contract_adjustments(tenant, contract).await?,
        photos: tx.contract_pause_photos(tenant, contract).await?,
        occurrences: tx.contract_pause_occurrences(tenant, contract).await?,
        photo_docs: tx.contract_photo_documents(tenant, contract).await?,
        evidence: tx.contract_evidence_documents(tenant, contract).await?,
        executions: tx.contract_front_executions(tenant, contract).await?,
    })
}

fn civil(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}
fn show(d: CivilDate) -> String {
    d.as_naive_date().format("%d/%m/%Y").to_string()
}
fn days_u32(v: i32) -> u32 {
    u32::try_from(v).unwrap_or(0)
}
fn plus(d: CivilDate, days: u32) -> Option<CivilDate> {
    d.as_naive_date()
        .checked_add_days(chrono::Days::new(u64::from(days)))
        .and_then(|n| CivilDate::from_naive_date(n).ok())
}
fn pause_title(n: i32) -> String {
    format!("Paralisação nº {n}")
}
fn front_label(code: Option<&str>, title: Option<&str>) -> String {
    match (code, title) {
        (Some(c), Some(t)) => format!("Grupo {c}, {t}"),
        (Some(c), None) => format!("Grupo {c}"),
        _ => "Contrato inteiro".to_owned(),
    }
}
fn rule(e: PauseError) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "contract_pause_input",
        format!("{e} Nada foi gravado."),
    )
}
fn missing(what: &str) -> AuthError {
    conflict(
        "contract_pause_missing",
        &format!(
            "{what} não está mais nesta situação: foi decidida ou descartada agora. Repetir não cria outro intervalo nem soma dias. Atualize a página. Nada foi gravado."
        ),
    )
}
fn stale() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "O registro foi alterado por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
/// Recusa na conferência final do banco. Com o motivo próprio do banco (revisão 030, I6),
/// a mensagem diz qual foi; sem ele, as causas possíveis.
fn final_refusal(what: &str, saved: PauseSaved) -> AuthError {
    match saved {
        PauseSaved::Refused(Some(why)) => conflict(
            "contract_pause_refused",
            &format!(
                "{what} não passou na conferência final: {why} Atualize a página e confira as pendências. Nada foi gravado."
            ),
        ),
        _ => conflict(
            "contract_pause_refused",
            &format!(
                "{what} não passou na conferência final: situação, gestão, datas, sobreposição de paralisações, documento, fotos, alçada ou segregação mudaram agora, ou há serviço executado registrado no diário dentro do intervalo. Atualize a página e confira as pendências. Nada foi gravado."
            ),
        ),
    }
}
/// Serviço executado registrado no diário dentro do intervalo pedido (revisão 030, I6).
fn executed_text(last: CivilDate, prepared: bool) -> String {
    if prepared {
        format!(
            "Há serviço executado registrado em diário confirmado em {}, dentro do intervalo da paralisação. A gestão precisa descartar esta ordem e preparar outra com início depois desse dia.",
            show(last)
        )
    } else {
        format!(
            "Há serviço executado registrado em diário confirmado em {}, dentro do intervalo pedido: a paralisação começa depois do último registro de execução da frente. Escolha início a partir de {}.",
            show(last),
            plus(last, 1).map(show).unwrap_or_default()
        )
    }
}
/// Mensagem da contenção pela vigência (cálculos 9): sem saída que o sistema recuse.
/// A frente aparece quando é um grupo (revisão 030, B1), como no banco.
fn beyond_text(front: Option<&str>, end: CivilDate, valid_to: CivilDate) -> String {
    format!(
        "A projeção do término da execução{}, {}, passa do fim da vigência, {}. A retomada e a consolidação com esse prazo ficam bloqueadas: ampliar a vigência depende de aditivo, que ainda não existe nesta versão.",
        front.map(|g| format!(" do grupo {g}")).unwrap_or_default(),
        show(end),
        show(valid_to)
    )
}
fn beyond(front: Option<&str>, end: CivilDate, valid_to: CivilDate) -> AuthError {
    conflict(
        "contract_pause_beyond_validity",
        &format!("{} Nada foi gravado.", beyond_text(front, end, valid_to)),
    )
}
/// Projeção da retomada: a da própria frente, gravada na ordem, e o maior término entre
/// as frentes alcançadas, conferido contra a vigência (revisão 030, B1).
struct Reach {
    own: CivilDate,
    front: Option<String>,
    end: CivilDate,
    fits: bool,
}
pub(super) const PAUSE_CONFLICT: &str = "Você preparou este ato, gere ou geriu este contrato, ou tem ligação por delegação com quem preparou ou gere. Outra pessoa com o vínculo exigido precisa decidir.";
pub(super) fn pause_denied() -> AuthError {
    forbidden(
        "contract_pause_denied",
        "Autorizar paralisação ou retomada é de quem tem Formalizar contrato neste contrato, com alçada para o valor. Peça o vínculo ao administrador da empresa. Nada foi gravado.",
    )
}
pub(super) fn adjustment_denied() -> AuthError {
    forbidden(
        "contract_adjustment_denied",
        "Aprovar o registro de ajuste de prazo exige vínculo vigente com o ato Aprovar alteração neste contrato. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}
pub(super) fn pause_manager_conflict() -> AuthError {
    conflict(
        "contract_pause_conflict",
        "Quem gere ou geriu o contrato, quem preparou o ato e quem está ligado a essas pessoas por delegação não decidem a paralisação, a retomada nem o ajuste de prazo. Peça a outra pessoa com o vínculo exigido neste contrato. Nada foi gravado.",
    )
}

/// Ato pedido no comando de decisão.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Act {
    AuthorizePause,
    DiscardPause,
    AuthorizeResume,
    DiscardResume,
    ApproveAdjustment,
    ApplyAdjustment,
    DiscardAdjustment,
}

impl Act {
    pub(super) fn parse(v: &str) -> Option<Self> {
        Some(match v {
            "authorize_pause" => Self::AuthorizePause,
            "discard_pause" => Self::DiscardPause,
            "authorize_resume" => Self::AuthorizeResume,
            "discard_resume" => Self::DiscardResume,
            "approve_adjustment" => Self::ApproveAdjustment,
            "apply_adjustment" => Self::ApplyAdjustment,
            "discard_adjustment" => Self::DiscardAdjustment,
            _ => return None,
        })
    }
}

/// Conferência de vínculo antes de abrir a operação: cada ato com o seu papel.
pub(super) fn precheck(act: &str, me: &Can, mfa: bool) -> Result<(), AuthError> {
    match Act::parse(act) {
        None => Err(input(
            "Escolha um ato da paralisação na ficha. Nada foi gravado.",
        )),
        Some(Act::AuthorizePause | Act::AuthorizeResume) => {
            if !me.formalize {
                Err(pause_denied())
            } else if !mfa {
                Err(mfa_required())
            } else if me.manage || me.manager {
                Err(pause_manager_conflict())
            } else {
                Ok(())
            }
        }
        Some(Act::ApproveAdjustment) => {
            if !me.approve {
                Err(adjustment_denied())
            } else if !mfa {
                Err(mfa_required())
            } else if me.manage || me.manager {
                Err(pause_manager_conflict())
            } else {
                Ok(())
            }
        }
        Some(_) if !me.manager => Err(manage_denied()),
        Some(_) => Ok(()),
    }
}

impl Pauses {
    /// Documentos que sustentam ato vivo da paralisação.
    pub(super) fn documents_used(&self) -> BTreeSet<Uuid> {
        self.pauses
            .iter()
            .filter(|p| p.state != "discarded")
            .map(|p| p.document_id)
            .chain(
                self.resumes
                    .iter()
                    .filter(|r| r.state != "discarded")
                    .map(|r| r.document_id),
            )
            .chain(
                self.adjustments
                    .iter()
                    .filter(|a| a.state != "discarded")
                    .map(|a| a.document_id),
            )
            .collect()
    }
    /// Há registro de ajuste aprovado e não aplicado com este novo término.
    pub(super) fn approved_end(&self, end: &str) -> bool {
        self.adjustments
            .iter()
            .any(|a| a.state == "approved" && a.new_end == end)
    }
    pub(super) fn has_approved(&self) -> bool {
        self.adjustments.iter().any(|a| a.state == "approved")
    }
    fn find(&self, id: Uuid) -> Option<&StoredPause> {
        self.pauses.iter().find(|p| p.id == id)
    }
    fn resume_live(&self, pause: Uuid) -> Option<&StoredResume> {
        self.resumes
            .iter()
            .find(|r| r.pause_id == pause && r.state != "discarded")
    }
    fn adjustment_live(&self, pause: Uuid) -> Option<&StoredAdjustment> {
        self.adjustments
            .iter()
            .find(|a| a.pause_id == pause && a.state != "discarded")
    }
    fn intervals(&self) -> Vec<Interval> {
        self.pauses
            .iter()
            .filter(|p| p.state != "discarded")
            .filter_map(|p| {
                Some(Interval {
                    number: p.number,
                    front: p.group_code.clone(),
                    start: civil(&p.start_on)?,
                    resume: p.resumed_on.as_deref().and_then(civil),
                })
            })
            .collect()
    }
    /// Prazo formal da frente (cálculos 9.3): término da ordem de início mais os dias dos
    /// ajustes aplicados no contrato inteiro e na própria frente.
    pub(super) fn formal_end(&self, l: &Loaded, front: Option<&str>) -> Option<CivilDate> {
        let base = civil(&l.starts.authorized()?.end_date)?;
        let extra: u32 = self
            .adjustments
            .iter()
            .filter(|a| a.state == "applied")
            .filter(|a| a.group_code.is_none() || a.group_code.as_deref() == front)
            .map(|a| days_u32(a.days))
            .sum();
        plus(base, extra)
    }
    /// Dias de paralisações retomadas sem ajuste aplicado que alcançam a frente.
    fn pending_days(&self, front: Option<&str>, except: Option<Uuid>) -> u32 {
        self.pauses
            .iter()
            .filter(|p| p.state == "resumed" && Some(p.id) != except)
            .filter(|p| p.group_code.is_none() || p.group_code.as_deref() == front)
            .filter(|p| {
                !self
                    .adjustments
                    .iter()
                    .any(|a| a.pause_id == p.id && a.state == "applied")
            })
            .filter_map(|p| {
                let s = civil(&p.start_on)?;
                let r = civil(p.resumed_on.as_deref()?)?;
                pz::days(s, r).ok()
            })
            .sum()
    }
    /// Maior término entre as frentes alcançadas pelo ato (revisão 030, B1): para um grupo,
    /// o próprio grupo; para o contrato inteiro, ele e cada grupo do cronograma aprovado ou
    /// com paralisação. Prazo formal da frente, mais os dias pendentes dela fora a
    /// paralisação do ato quando pedido, mais os dias do ato. Em empate, o contrato inteiro
    /// e depois o menor código, como no banco.
    fn reach(
        &self,
        l: &Loaded,
        front: Option<&str>,
        except: Option<Uuid>,
        days: u32,
        pending: bool,
    ) -> Option<(Option<String>, CivilDate)> {
        let mut fronts: Vec<Option<String>> = vec![front.map(str::to_owned)];
        if front.is_none() {
            let mut codes: BTreeSet<String> = groups(l).into_iter().map(|(c, _)| c).collect();
            codes.extend(
                self.pauses
                    .iter()
                    .filter(|p| p.state != "discarded")
                    .filter_map(|p| p.group_code.clone()),
            );
            fronts.extend(codes.into_iter().map(Some));
        }
        let mut best: Option<(Option<String>, CivilDate)> = None;
        for f in fronts {
            let extra = if pending {
                self.pending_days(f.as_deref(), except)
            } else {
                0
            };
            let end = plus(self.formal_end(l, f.as_deref())?, extra.checked_add(days)?)?;
            if best.as_ref().is_none_or(|(_, b)| end > *b) {
                best = Some((f, end));
            }
        }
        best
    }
    /// Último dia com serviço executado em diário confirmado que alcança a frente: no
    /// contrato inteiro, qualquer grupo (revisão 030, I6).
    fn last_execution(&self, front: Option<&str>) -> Option<CivilDate> {
        self.executions
            .iter()
            .filter(|e| front.is_none_or(|g| e.group_code == g))
            .filter_map(|e| civil(&e.last_on))
            .max()
    }
    fn photo_choices(&self) -> Vec<DocumentChoice> {
        self.photo_docs
            .iter()
            .map(|d| DocumentChoice {
                id: d.id.to_string(),
                label: format!("{} (versão {})", d.title, d.number),
                signed: false,
            })
            .collect()
    }
    fn photo_lines(&self, pause: Uuid, resume: Option<Uuid>) -> String {
        let list: Vec<String> = self
            .photos
            .iter()
            .filter(|f| f.pause_id == pause && f.resume_id == resume)
            .map(|f| {
                let title = self
                    .photo_docs
                    .iter()
                    .find(|d| d.id == f.document_id)
                    .map(|d| d.title.clone())
                    .unwrap_or_else(|| "Foto fora do seu acesso ou retirada".into());
                format!("{} ({}, {})", f.caption, title, br_date(&f.taken_on))
            })
            .collect();
        if list.is_empty() {
            "Nenhuma".into()
        } else {
            list.join("; ")
        }
    }
}

fn document_label(l: &Loaded, id: Uuid) -> String {
    l.documents
        .iter()
        .find(|d| d.id == id)
        .map(|d| format!("{} (versão {})", d.title, d.number))
        .unwrap_or_else(|| "Documento fora do seu acesso ou retirado".into())
}
fn last_status_on(l: &Loaded) -> Option<CivilDate> {
    l.events.iter().filter_map(|e| civil(&e.effective_on)).max()
}
fn groups(l: &Loaded) -> Vec<(String, String)> {
    l.schedules.approved_groups()
}
fn valid_to(l: &Loaded) -> Result<CivilDate, AuthError> {
    l.c.valid_to
        .as_deref()
        .and_then(civil)
        .ok_or_else(AuthError::unavailable)
}
fn line(label: &str, value: impl Into<String>) -> PauseLine {
    PauseLine {
        label: label.into(),
        value: value.into(),
    }
}
fn value_of(l: &Loaded) -> Result<Money, AuthError> {
    l.c.declared_value
        .as_deref()
        .and_then(parse_money)
        .ok_or_else(AuthError::unavailable)
}
fn active_manager(l: &Loaded, user: Uuid) -> bool {
    l.managers
        .iter()
        .any(|m| m.user_id == user && m.inactivated_at.is_none())
}
/// Quem não decide: quem preparou, quem gere ou geriu (indicação ou vínculo, vigente ou
/// não) e, para a retomada, também quem preparou a paralisação.
async fn impeded(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    l: &Loaded,
    preparers: &[Uuid],
) -> Result<Vec<Uuid>, AuthError> {
    let rights = access::rights(tx, tenant).await?;
    let mut out: BTreeSet<Uuid> = l.managers.iter().map(|m| m.user_id).collect();
    out.extend(preparers.iter().copied());
    out.extend(rights.ever_held(l.c.id, AccessAction::ManageContract));
    Ok(out.into_iter().collect())
}
/// Autoridade da pessoa para o ato: Formalizar contrato com alçada para paralisação e
/// retomada; Aprovar alteração para o ajuste.
async fn authority(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    l: &Loaded,
    subject: (Uuid, i64),
    preparers: &[Uuid],
    approve: bool,
) -> Result<access::Authority, AuthError> {
    let blocked = impeded(tx, tenant, l, preparers).await?;
    let now = tx.now().await?;
    if approve {
        Box::pin(access::schedule_authority(
            tx,
            tenant,
            actor,
            l.c.id,
            subject,
            preparers[0],
            blocked,
            now,
        ))
        .await
    } else {
        let value = value_of(l)?;
        Box::pin(access::formalize_authority(
            tx,
            tenant,
            actor,
            l.c.id,
            subject,
            preparers[0],
            blocked,
            value,
            now,
        ))
        .await
    }
}
fn authority_text(a: &access::Authority) -> String {
    match a {
        access::Authority::Granted(_) => String::new(),
        access::Authority::Conflict => PAUSE_CONFLICT.into(),
        access::Authority::Limit => {
            "Sua alçada não cobre o valor deste contrato. A pendência continua para quem tem alçada."
                .into()
        }
        access::Authority::Denied => "Seu vínculo não permite decidir este ato agora.".into(),
    }
}

/// Pendências da paralisação em preparação, para qualquer pessoa.
fn pause_pending(l: &Loaded, pauses: &Pauses, p: &StoredPause) -> Vec<String> {
    let mut out = Vec::new();
    match l.c.execution_status.as_deref() {
        Some("in_progress") => {}
        Some("administrative_pending") => out.push("O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução; depois a gestão descarta esta ordem, porque o contrato mudou, e prepara outra.".into()),
        _ => out.push("A situação do contrato deixou de ser Em andamento. A gestão pode descartar esta ordem com motivo.".into()),
    }
    if p.contract_version != l.c.version && out.is_empty() {
        out.push("O contrato mudou depois da preparação. A gestão precisa descartar esta ordem e preparar outra.".into());
    }
    if let Some(s) = civil(&p.start_on).filter(|s| *s > l.today) {
        out.push(format!(
            "O início da paralisação ({}) ainda não chegou: a autorização fica disponível a partir desse dia.",
            show(s)
        ));
    }
    if !p.document_signed {
        out.push("O termo de paralisação deixou de estar assinado na versão vigente. A gestão precisa descartar esta ordem e preparar outra com o termo assinado.".into());
    }
    if !active_manager(l, p.responsible_id) {
        out.push("O responsável indicado deixou de ser gestor ativo do contrato. A gestão precisa descartar esta ordem e preparar outra.".into());
    }
    if let Some(last) = pauses
        .last_execution(p.group_code.as_deref())
        .filter(|d| civil(&p.start_on).is_some_and(|s| *d >= s))
    {
        out.push(executed_text(last, true));
    }
    out
}

/// Projeção do término da frente com a retomada pedida.
fn projection(l: &Loaded, pauses: &Pauses, p: &StoredPause, days: u32) -> Result<Reach, AuthError> {
    let formal = pauses
        .formal_end(l, p.group_code.as_deref())
        .ok_or_else(AuthError::unavailable)?;
    let pending = pauses.pending_days(p.group_code.as_deref(), Some(p.id));
    let to = valid_to(l)?;
    let (own, _) = pz::project(formal, pending, days, to).map_err(rule)?;
    let (front, end) = pauses
        .reach(l, p.group_code.as_deref(), Some(p.id), days, true)
        .ok_or_else(|| rule(PauseError::DateRange))?;
    Ok(Reach {
        own,
        front,
        end,
        fits: end <= to,
    })
}
/// Novo término de cada frente alcançada pelo registro de ajuste, conferido contra a
/// vigência (revisão 030, B1). `None` quando cabe.
fn adjustment_beyond(l: &Loaded, pauses: &Pauses, p: &StoredPause, days: u32) -> Option<String> {
    let to = valid_to(l).ok()?;
    match pauses.reach(l, p.group_code.as_deref(), None, days, false) {
        Some((front, end)) if end > to => Some(beyond_text(front.as_deref(), end, to)),
        Some(_) => None,
        None => Some("O prazo formal da frente não está disponível.".into()),
    }
}

fn resume_pending(l: &Loaded, pauses: &Pauses, p: &StoredPause, r: &StoredResume) -> Vec<String> {
    let mut out = Vec::new();
    let status = l.c.execution_status.as_deref();
    let whole = p.group_code.is_none();
    if status == Some("administrative_pending") {
        out.push("O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução; depois a gestão descarta esta ordem, porque o contrato mudou, e prepara outra.".into());
    } else if (whole && status != Some("paused")) || (!whole && status != Some("in_progress")) {
        out.push(
            "A situação do contrato mudou. A gestão pode descartar esta ordem com motivo.".into(),
        );
    } else if r.contract_version != l.c.version {
        out.push("O contrato mudou depois da preparação da retomada. A gestão precisa descartar esta ordem e preparar outra.".into());
    }
    if let Some(d) = civil(&r.resume_on).filter(|d| *d > l.today) {
        out.push(format!(
            "A data de retomada ({}) ainda não chegou: a autorização fica disponível a partir desse dia.",
            show(d)
        ));
    }
    if let (Ok(x), Ok(v)) = (projection(l, pauses, p, days_u32(r.days)), valid_to(l))
        && !x.fits
    {
        out.push(beyond_text(x.front.as_deref(), x.end, v));
    }
    if !r.document_signed {
        out.push("O documento da retomada deixou de estar assinado na versão vigente. A gestão precisa descartar esta ordem e preparar outra.".into());
    }
    out
}

fn adjustment_pending(l: &Loaded, pauses: &Pauses, a: &StoredAdjustment) -> Vec<String> {
    let mut out = Vec::new();
    let formal = pauses.formal_end(l, a.group_code.as_deref());
    if formal.map(|f| f.to_string()) != Some(a.previous_end.clone()) {
        out.push("O prazo formal da frente mudou depois da preparação. A gestão precisa descartar este registro e preparar outro.".into());
    }
    if !a.document_signed {
        out.push("O documento do registro de ajuste deixou de estar assinado na versão vigente. A gestão precisa descartar este registro e preparar outro.".into());
    }
    if let Some(text) = pauses
        .find(a.pause_id)
        .and_then(|p| adjustment_beyond(l, pauses, p, days_u32(a.days)))
    {
        out.push(text);
    }
    if a.state == "approved" {
        let end = l.schedules.approved().map(|s| s.end_date.clone());
        if end.as_deref().is_none_or(|e| e < a.new_end.as_str()) {
            out.push(format!(
                "O cronograma aprovado termina em {}, antes do novo término, {}. Aprove antes, na seção Cronograma, a reprogramação com esse término e o instrumento assinado; depois a gestão aplica o registro.",
                end.as_deref().map(br_date).unwrap_or_default(),
                br_date(&a.new_end)
            ));
        }
    }
    out
}

fn act_button(
    act: &str,
    id: Uuid,
    version: i64,
    label: &str,
    primary: bool,
    blocker: String,
) -> PauseActionView {
    PauseActionView {
        act: act.into(),
        target_id: id.to_string(),
        target_version: version,
        label: label.into(),
        primary,
        needs_reason: act.starts_with("discard_"),
        blocker,
    }
}

/// Seção Paralisação da ficha.
#[allow(clippy::too_many_lines)]
pub(super) async fn pause_view(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    l: &Loaded,
    me: &Can,
    people: bool,
    see: &(dyn Fn(Option<Uuid>) -> bool + Sync),
) -> Result<PauseView, AuthError> {
    let pz_ = &l.pauses;
    let Some(start) = l.starts.authorized() else {
        return Ok(PauseView {
            note: "A paralisação existe depois da ordem de início autorizada, com o contrato Em andamento.".into(),
            ruleset: pz::RULESET.into(),
            ..PauseView::default()
        });
    };
    let to = valid_to(l)?;
    let status = l.c.execution_status.as_deref();
    let who = |user: Uuid| {
        l.managers
            .iter()
            .find(|m| m.user_id == user)
            .map(|m| {
                if people || user == actor.id {
                    m.email.clone()
                } else {
                    "Gestor do contrato".to_owned()
                }
            })
            .unwrap_or_else(|| "Gestor do contrato".into())
    };
    let intervals = pz_.intervals();
    let mut fronts = Vec::new();
    let mut list: Vec<(Option<String>, String)> = vec![(None, "Contrato inteiro".to_owned())];
    list.extend(
        groups(l)
            .into_iter()
            .map(|(c, t)| (Some(c.clone()), front_label(Some(&c), Some(&t)))),
    );
    for (code, label) in &list {
        let front = code.as_deref();
        let formal = pz_.formal_end(l, front);
        let pending = pz_.pending_days(front, None);
        let open = intervals
            .iter()
            .filter(|i| i.resume.is_none() && i.affects(front))
            .filter(|i| {
                pz_.pauses
                    .iter()
                    .any(|p| p.number == i.number && p.state == "paused")
            })
            .min_by_key(|i| i.start);
        let open_days = open.map_or(0, |i| {
            pz::days(i.start, l.today.max(plus(i.start, 0).unwrap_or(i.start))).unwrap_or(0)
        });
        let closed: u32 = intervals
            .iter()
            .filter(|i| i.affects(front))
            .filter(|i| {
                pz_.pauses
                    .iter()
                    .any(|p| p.number == i.number && p.state == "resumed")
            })
            .filter_map(|i| pz::days(i.start, i.resume?).ok())
            .sum();
        let projected = formal.and_then(|f| plus(f, pending + open_days));
        let beyond = projected.is_some_and(|p| p > to);
        // Revisão 030, I3: com a projeção além da vigência, a retomada com a data de hoje é
        // recusada; a frente não oferece o caminho bloqueado.
        let mut lines = vec![
            line("Dias de paralisação retomados", format!("{closed} dias")),
            line(
                "Prazo formal da execução",
                formal.map(show).unwrap_or_default(),
            ),
            line("Dias ainda não consolidados", format!("{pending} dias")),
        ];
        if let Some(i) = open {
            lines.push(line(
                "Paralisação em aberto",
                format!(
                    "{} desde {}: {open_days} dias até hoje, contagem provisória",
                    pause_title(i.number),
                    show(i.start)
                ),
            ));
            if beyond {
                lines.push(line(
                    "Retomada",
                    "Retomar com a data de hoje passa do fim da vigência e é recusado. Só é aceita a retomada cuja projeção caiba na vigência, com emissão a partir do início da paralisação, conforme o documento assinado. Ampliar a vigência depende de aditivo, que esta versão do sistema ainda não registra e que virá em etapa posterior; até lá, a frente segue parada no sistema e a pendência fica com quem responde pelo produto.",
                ));
            } else {
                lines.push(line(
                    "Para retomar",
                    "Ordem de retomada com data, justificativa e termo assinado próprio, preparada pelo gestor e autorizada por quem tem Formalizar contrato e não gere o contrato",
                ));
            }
        }
        lines.push(line(
            "Projeção do término",
            projected
                .map(|p| {
                    if open.is_some() {
                        format!("{} (provisória, conta até hoje)", show(p))
                    } else {
                        show(p)
                    }
                })
                .unwrap_or_default(),
        ));
        lines.push(line(
            "Fim da vigência",
            format!("{}, sem alteração pela paralisação", show(to)),
        ));
        if beyond {
            lines.push(line(
                "Vigência",
                projected
                    .map(|p| beyond_text(front, p, to))
                    .unwrap_or_default(),
            ));
        }
        let covered_today = intervals.iter().any(|i| i.covers(front, l.today));
        fronts.push(PauseFrontView {
            label: label.clone(),
            state_label: if covered_today {
                "Paralisada".into()
            } else if pending > 0 {
                "Em execução, com dias a consolidar".into()
            } else {
                "Em execução".into()
            },
            lines,
            beyond_validity: beyond,
        });
    }
    // Formulário de preparação.
    let used: BTreeSet<Uuid> = l
        .starts
        .documents_used()
        .union(&l.schedules.documents_used())
        .chain(pz_.documents_used().iter())
        .copied()
        .collect();
    let documents: Vec<DocumentChoice> = if me.manager {
        l.documents
            .iter()
            .filter(|d| d.signed && Some(d.id) != l.c.document_id && !used.contains(&d.id))
            .map(|d| DocumentChoice {
                id: d.id.to_string(),
                label: format!("{} (versão {}), assinado", d.title, d.number),
                signed: true,
            })
            .collect()
    } else {
        vec![]
    };
    let prepare_blocker = if !me.manager {
        "Só gestor ativo do contrato prepara a ordem de paralisação.".to_owned()
    } else if status == Some("administrative_pending") {
        "O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução para preparar a paralisação.".to_owned()
    } else if status == Some("paused") {
        "O contrato inteiro está paralisado. Prepare a ordem de retomada da paralisação aberta antes de outra paralisação.".to_owned()
    } else if status != Some("in_progress") {
        "A paralisação vale para contrato Em andamento.".to_owned()
    } else if i32::try_from(pz_.pauses.len()).unwrap_or(i32::MAX) >= pz::MAX_PAUSES {
        "O contrato chegou ao limite de 99 paralisações.".to_owned()
    } else if documents.is_empty() {
        "Nenhum termo assinado disponível. Envie em Documentos, na categoria Contrato desta referência, o termo de paralisação assinado e registre a assinatura; o instrumento do contrato e os documentos de outros atos não servem.".to_owned()
    } else if pz_.photo_docs.is_empty() {
        "Nenhuma foto disponível. Envie em Documentos, na categoria Fotografia deste contrato, ao menos uma foto do estado da frente até o início da paralisação.".to_owned()
    } else {
        String::new()
    };
    // Atos por paralisação.
    let mut items = Vec::new();
    for p in pz_.pauses.iter().rev() {
        let state = State::parse(&p.state).unwrap_or(State::Discarded);
        let mut lines = vec![
            line(
                "Frente",
                front_label(p.group_code.as_deref(), p.group_title.as_deref()),
            ),
            line("Emissão", br_date(&p.issued_on)),
            line("Início", br_date(&p.start_on)),
        ];
        if let Some(e) = &p.estimated_resume_on {
            lines.push(line("Retomada estimada", br_date(e)));
        }
        if let Some(r) = &p.resumed_on {
            lines.push(line("Retomada", br_date(r)));
            if let (Some(s), Some(r)) = (civil(&p.start_on), civil(r)) {
                lines.push(line(
                    "Dias de paralisação",
                    format!(
                        "{} dias corridos, do início até a véspera da retomada",
                        pz::days(s, r).unwrap_or(0)
                    ),
                ));
            }
        }
        lines.extend([
            line(
                "Causa",
                Cause::parse(&p.cause).map(Cause::label).unwrap_or_default(),
            ),
            line(
                "Justificativa",
                if see(Some(p.created_by)) {
                    p.justification.clone()
                } else {
                    REASON_HIDDEN.to_owned()
                },
            ),
            line("Responsável", who(p.responsible_id)),
            line(
                "Percentual físico executado",
                pz::percent_label(&p.physical_percent),
            ),
            line(
                "Evidência de comunicação",
                if see(Some(p.created_by)) {
                    p.communication.clone()
                } else {
                    REASON_HIDDEN.to_owned()
                },
            ),
            line("Termo", document_label(l, p.document_id)),
            line("Fotos históricas", pz_.photo_lines(p.id, None)),
            line("Prazo formal na preparação", br_date(&p.formal_end_on)),
            line(
                "Preparada",
                format!(
                    "{}{}",
                    br_time(p.created_at),
                    if p.created_by == actor.id {
                        ", por você"
                    } else {
                        ""
                    }
                ),
            ),
        ]);
        if let Some(at) = p.authorized_at {
            lines.push(line(
                "Autorizada",
                format!(
                    "{}{}",
                    br_time(at),
                    if p.authorized_by == Some(actor.id) {
                        ", por você"
                    } else {
                        ""
                    }
                ),
            ));
        }
        if let (Some(at), Some(why)) = (p.discarded_at, &p.discard_reason) {
            lines.push(line("Descartada", br_time(at)));
            lines.push(line(
                "Motivo do descarte",
                if see(Some(p.created_by)) || p.discarded_by == Some(actor.id) {
                    why.clone()
                } else {
                    REASON_HIDDEN.to_owned()
                },
            ));
        }
        let mut actions = Vec::new();
        let mut pending = Vec::new();
        if state == State::Draft {
            pending = pause_pending(l, pz_, p);
            let blocker = if me.manage || me.manager || p.created_by == actor.id {
                "Você preparou esta ordem ou gere este contrato. Outra pessoa com Formalizar contrato, que não gere o contrato, precisa autorizar.".to_owned()
            } else if !me.formalize {
                "Autorizar a paralisação é de quem tem Formalizar contrato neste contrato, com alçada para o valor.".to_owned()
            } else if !actor.mfa {
                "Autorizar a paralisação exige a verificação em duas etapas nesta sessão."
                    .to_owned()
            } else if !pending.is_empty() {
                "Há pendências abaixo. Elas precisam ser resolvidas antes da autorização."
                    .to_owned()
            } else {
                authority_text(
                    &authority(
                        tx,
                        tenant,
                        actor.id,
                        l,
                        (p.id, p.version),
                        &[p.created_by],
                        false,
                    )
                    .await?,
                )
            };
            if me.formalize && !me.manager {
                actions.push(act_button(
                    "authorize_pause",
                    p.id,
                    p.version,
                    "Autorizar paralisação",
                    true,
                    blocker,
                ));
            }
            if me.manager {
                actions.push(act_button(
                    "discard_pause",
                    p.id,
                    p.version,
                    "Descartar ordem",
                    false,
                    String::new(),
                ));
            }
        }
        let mut acts = Vec::new();
        for r in pz_.resumes.iter().filter(|r| r.pause_id == p.id).rev() {
            let mut rl = vec![
                line("Emissão", br_date(&r.issued_on)),
                line("Retomada", br_date(&r.resume_on)),
                line("Dias de paralisação", format!("{} dias corridos", r.days)),
                line(
                    "Projeção do término na preparação",
                    br_date(&r.projected_end),
                ),
                line(
                    "Justificativa",
                    if see(Some(r.created_by)) {
                        r.justification.clone()
                    } else {
                        REASON_HIDDEN.to_owned()
                    },
                ),
                line("Documento", document_label(l, r.document_id)),
                line("Fotos de vistoria", pz_.photo_lines(p.id, Some(r.id))),
            ];
            if let Some(at) = r.authorized_at {
                rl.push(line("Autorizada", br_time(at)));
            }
            if let (Some(at), Some(why)) = (r.discarded_at, &r.discard_reason) {
                rl.push(line("Descartada", br_time(at)));
                rl.push(line(
                    "Motivo do descarte",
                    if see(Some(r.created_by)) || r.discarded_by == Some(actor.id) {
                        why.clone()
                    } else {
                        REASON_HIDDEN.to_owned()
                    },
                ));
            }
            let mut rp = Vec::new();
            if r.state == "draft" {
                rp = resume_pending(l, pz_, p, r);
                let blocker = if me.manage
                    || me.manager
                    || r.created_by == actor.id
                    || p.created_by == actor.id
                {
                    "Você preparou a paralisação ou a retomada, ou gere este contrato. Outra pessoa com Formalizar contrato, que não gere o contrato, precisa autorizar.".to_owned()
                } else if !me.formalize {
                    "Autorizar a retomada é de quem tem Formalizar contrato neste contrato, com alçada para o valor.".to_owned()
                } else if !actor.mfa {
                    "Autorizar a retomada exige a verificação em duas etapas nesta sessão."
                        .to_owned()
                } else if !rp.is_empty() {
                    "Há pendências na retomada. Elas precisam ser resolvidas antes da autorização."
                        .to_owned()
                } else {
                    authority_text(
                        &authority(
                            tx,
                            tenant,
                            actor.id,
                            l,
                            (r.id, r.version),
                            &[r.created_by, p.created_by],
                            false,
                        )
                        .await?,
                    )
                };
                if me.formalize && !me.manager {
                    actions.push(act_button(
                        "authorize_resume",
                        r.id,
                        r.version,
                        "Autorizar retomada",
                        true,
                        blocker,
                    ));
                }
                if me.manager {
                    actions.push(act_button(
                        "discard_resume",
                        r.id,
                        r.version,
                        "Descartar retomada",
                        false,
                        String::new(),
                    ));
                }
            }
            acts.push(PauseActView {
                title: format!("Ordem de retomada nº {}", r.number),
                state_label: match r.state.as_str() {
                    "authorized" => "Autorizada".into(),
                    "draft" => "Em preparação".into(),
                    _ => "Descartada".into(),
                },
                lines: rl,
                pending: rp,
            });
        }
        for a in pz_.adjustments.iter().filter(|a| a.pause_id == p.id).rev() {
            let st = AdjustmentState::parse(&a.state).unwrap_or(AdjustmentState::Discarded);
            let mut al = vec![
                line("Dias de paralisação", format!("{} dias corridos", a.days)),
                line(
                    "Prazo original da ordem de início",
                    format!("{} dias", a.original_days),
                ),
                line(
                    "Dias já consolidados antes",
                    format!("{} dias", a.accumulated_before),
                ),
                line("Término anterior", br_date(&a.previous_end)),
                line("Novo término", br_date(&a.new_end)),
                line(
                    "Fim da vigência",
                    format!("{}, sem alteração", br_date(&a.valid_to)),
                ),
                line("Memória", a.memory.clone()),
                line(
                    "Justificativa",
                    if see(Some(a.created_by)) {
                        a.justification.clone()
                    } else {
                        REASON_HIDDEN.to_owned()
                    },
                ),
                line("Documento", document_label(l, a.document_id)),
            ];
            if let Some(at) = a.approved_at {
                al.push(line("Aprovado", br_time(at)));
            }
            if let Some(at) = a.applied_at {
                al.push(line(
                    "Aplicado",
                    format!(
                        "{}, com o cronograma nº {} cobrindo o novo término",
                        br_time(at),
                        a.schedule_number.unwrap_or(0)
                    ),
                ));
            }
            if let (Some(at), Some(why)) = (a.discarded_at, &a.discard_reason) {
                al.push(line("Descartado", br_time(at)));
                al.push(line(
                    "Motivo do descarte",
                    if see(Some(a.created_by)) || a.discarded_by == Some(actor.id) {
                        why.clone()
                    } else {
                        REASON_HIDDEN.to_owned()
                    },
                ));
            }
            let mut ap = Vec::new();
            if matches!(st, AdjustmentState::Draft | AdjustmentState::Approved) {
                ap = adjustment_pending(l, pz_, a);
            }
            if st == AdjustmentState::Draft {
                let blocker = if me.manage || me.manager || a.created_by == actor.id {
                    "Você preparou este registro ou gere este contrato. Outra pessoa com Aprovar alteração, que não gere o contrato, precisa aprovar.".to_owned()
                } else if !me.approve {
                    "Aprovar o registro de ajuste é de quem tem Aprovar alteração neste contrato."
                        .to_owned()
                } else if !actor.mfa {
                    "Aprovar o registro exige a verificação em duas etapas nesta sessão.".to_owned()
                } else if !ap.is_empty() {
                    "Há pendências no registro. Elas precisam ser resolvidas antes da aprovação."
                        .to_owned()
                } else {
                    authority_text(
                        &authority(
                            tx,
                            tenant,
                            actor.id,
                            l,
                            (a.id, a.version),
                            &[a.created_by],
                            true,
                        )
                        .await?,
                    )
                };
                if me.approve && !me.manager {
                    actions.push(act_button(
                        "approve_adjustment",
                        a.id,
                        a.version,
                        "Aprovar registro de ajuste",
                        true,
                        blocker,
                    ));
                }
            }
            if st == AdjustmentState::Approved && me.manager {
                actions.push(act_button(
                    "apply_adjustment",
                    a.id,
                    a.version,
                    "Aplicar ao prazo formal",
                    true,
                    if ap.is_empty() {
                        String::new()
                    } else {
                        "Há pendências no registro. Elas precisam ser resolvidas antes da aplicação.".into()
                    },
                ));
            }
            if matches!(st, AdjustmentState::Draft | AdjustmentState::Approved) && me.manager {
                actions.push(act_button(
                    "discard_adjustment",
                    a.id,
                    a.version,
                    "Descartar registro",
                    false,
                    String::new(),
                ));
            }
            acts.push(PauseActView {
                title: format!("Registro de ajuste de prazo nº {}", a.number),
                state_label: st.label().into(),
                lines: al,
                pending: ap,
            });
        }
        for o in pz_.occurrences.iter().filter(|o| o.pause_id == p.id) {
            acts.push(PauseActView {
                title: format!("Ocorrência de execução irregular nº {}", o.number),
                state_label: "Registrada, sem liberar cobrança".into(),
                lines: vec![
                    line("Dia", br_date(&o.occurred_on)),
                    line(
                        "Descrição",
                        if see(Some(o.created_by)) {
                            o.description.clone()
                        } else {
                            REASON_HIDDEN.to_owned()
                        },
                    ),
                    line(
                        "Evidência",
                        o.document_id
                            .map(|d| {
                                pz_.evidence
                                    .iter()
                                    .find(|e| e.id == d)
                                    .map(|e| format!("{} (versão {})", e.title, e.number))
                                    .unwrap_or_else(|| {
                                        "Documento fora do seu acesso ou retirado".into()
                                    })
                            })
                            .unwrap_or_else(|| "Nenhuma".into()),
                    ),
                    line("Registrada", br_time(o.created_at)),
                ],
                pending: vec![],
            });
        }
        // Próximos atos do gestor.
        let resume_blocker = if state != State::Paused {
            String::new()
        } else if !me.manager {
            "Só gestor ativo do contrato prepara a ordem de retomada.".into()
        } else if pz_.resume_live(p.id).is_some() {
            "Já há ordem de retomada viva para esta paralisação. Peça a autorização ou descarte a ordem antes de preparar outra.".into()
        } else if status == Some("administrative_pending") {
            "O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução para preparar a retomada.".into()
        } else if documents.is_empty() {
            "Nenhum documento assinado disponível para a retomada. Envie em Documentos, na categoria Contrato, a ordem de retomada assinada e registre a assinatura.".into()
        } else {
            match civil(&p.start_on)
                .and_then(|s| pz::days(s, l.today.max(plus(s, 1).unwrap_or(s))).ok())
                .map(|d| projection(l, pz_, p, d))
            {
                Some(Ok(x)) if !x.fits => beyond_text(x.front.as_deref(), x.end, to),
                _ => String::new(),
            }
        };
        let adjust_blocker = if state != State::Resumed {
            String::new()
        } else if !me.manager {
            "Só gestor ativo do contrato prepara o registro de ajuste de prazo.".into()
        } else if pz_.adjustment_live(p.id).is_some() {
            "Esta paralisação já tem registro de ajuste vivo: aplicar de novo não soma os dias."
                .into()
        } else if documents.is_empty() {
            "Nenhum documento assinado disponível para o registro. Envie em Documentos, na categoria Contrato, o registro de ajuste assinado e registre a assinatura.".into()
        } else {
            let days = civil(&p.start_on)
                .zip(p.resumed_on.as_deref().and_then(civil))
                .and_then(|(s, r)| pz::days(s, r).ok())
                .unwrap_or(0);
            adjustment_beyond(l, pz_, p, days).unwrap_or_default()
        };
        let irregular_blocker = if !matches!(state, State::Paused | State::Resumed) {
            String::new()
        } else if !me.manager {
            "Só gestor ativo do contrato registra ocorrência de execução irregular.".into()
        } else {
            String::new()
        };
        items.push(PauseItemView {
            id: p.id.to_string(),
            version: p.version,
            number: p.number,
            title: pause_title(p.number),
            state: state.as_str().into(),
            state_label: state.label().into(),
            lines,
            acts,
            pending,
            actions,
            can_resume: state == State::Paused && resume_blocker.is_empty(),
            resume_blocker,
            can_adjust: state == State::Resumed && adjust_blocker.is_empty(),
            adjust_blocker,
            can_irregular: matches!(state, State::Paused | State::Resumed)
                && irregular_blocker.is_empty(),
            irregular_blocker,
            suggested_resume: p.estimated_resume_on.clone().unwrap_or_default(),
        });
    }
    let note = format!(
        "Execução iniciada em {}, com término formal em {}. Paralisar não altera a vigência, que termina em {}; o dia da retomada já é de execução.",
        br_date(&start.start_date),
        pz_.formal_end(l, None).map(show).unwrap_or_default(),
        show(to)
    );
    let mut group_choices = vec![PauseChoice {
        value: String::new(),
        label: "Contrato inteiro".into(),
    }];
    group_choices.extend(groups(l).into_iter().map(|(c, t)| PauseChoice {
        label: front_label(Some(&c), Some(&t)),
        value: c,
    }));
    Ok(PauseView {
        available: true,
        note,
        fronts,
        items,
        can_prepare: prepare_blocker.is_empty(),
        prepare_blocker,
        groups: group_choices,
        causes: Cause::ALL
            .iter()
            .map(|c| PauseChoice {
                value: c.as_str().into(),
                label: c.label().into(),
            })
            .collect(),
        responsibles: l
            .managers
            .iter()
            .filter(|m| m.inactivated_at.is_none())
            .map(|m| PauseChoice {
                value: m.user_id.to_string(),
                label: who(m.user_id),
            })
            .collect(),
        documents,
        photos: if me.manager {
            pz_.photo_choices()
        } else {
            vec![]
        },
        evidences: if me.manager {
            pz_.evidence
                .iter()
                .map(|d| DocumentChoice {
                    id: d.id.to_string(),
                    label: format!("{} (versão {})", d.title, d.number),
                    signed: false,
                })
                .collect()
        } else {
            vec![]
        },
        today: l.today.to_string(),
        ruleset: pz::RULESET.into(),
    })
}

/// Fotos informadas no comando, conferidas contra as fotos do contrato.
fn photos_of<'a>(
    pauses: &'a Pauses,
    input: &[PausePhotoInput],
    required: bool,
    fits: &dyn Fn(CivilDate) -> bool,
    when: &str,
    today: CivilDate,
) -> Result<Vec<(&'a ContractPhoto, String, CivilDate)>, AuthError> {
    if input.len() > pz::MAX_PHOTOS {
        return Err(input_error("Anexe no máximo 10 fotos. Nada foi gravado."));
    }
    if required && input.is_empty() {
        return Err(AuthError::new(
            AuthErrorKind::InvalidInput,
            "contract_pause_photo",
            "Anexe ao menos uma foto histórica do estado da frente, com data até o início da paralisação. Nada foi gravado.",
        ));
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (n, f) in input.iter().enumerate() {
        let doc = opt_uuid(&f.document_id, "Escolha a foto da lista.")?
            .and_then(|d| pauses.photo_docs.iter().find(|x| x.id == d))
            .ok_or_else(|| {
                AuthError::new(
                    AuthErrorKind::InvalidInput,
                    "contract_pause_photo",
                    format!("Foto {}: escolha da lista uma foto da categoria Fotografia deste contrato. Nada foi gravado.", n + 1),
                )
            })?;
        if !seen.insert(doc.id) {
            return Err(input_error(
                "A mesma foto foi escolhida duas vezes. Nada foi gravado.",
            ));
        }
        let caption = pz::caption(&f.caption)
            .map_err(|e| input_error(&format!("Foto {}: {e} Nada foi gravado.", n + 1)))?;
        let taken =
            opt_date(&f.taken_on, "Data da foto: informe uma data válida.")?.ok_or_else(|| {
                input_error(&format!(
                    "Foto {}: informe a data da foto. Nada foi gravado.",
                    n + 1
                ))
            })?;
        if taken > today || !fits(taken) {
            return Err(AuthError::new(
                AuthErrorKind::InvalidInput,
                "contract_pause_photo",
                format!("Foto {}: {when} Nada foi gravado.", n + 1),
            ));
        }
        out.push((doc, caption, taken));
    }
    Ok(out)
}
async fn check_lock(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    table: PauseTable,
    id: Uuid,
    expected: i64,
    current: i64,
) -> Result<(), AuthError> {
    if tx
        .contract_pause_lock(tenant, table, id)
        .await?
        .map(|(v, _)| v)
        != Some(expected)
        || current != expected
    {
        return Err(stale());
    }
    Ok(())
}
fn input_error(message: &str) -> AuthError {
    input(message)
}

impl AuthService {
    #[allow(clippy::too_many_lines)]
    pub(super) async fn contract_pause_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        contract: Uuid,
        l: &Loaded,
        command: &ContractCommand,
    ) -> Result<String, AuthError> {
        if state_of(&l.c) != InstrumentState::Formalized || l.starts.authorized().is_none() {
            return Err(conflict(
                "contract_pause_not_started",
                "A paralisação existe depois da ordem de início autorizada, com o contrato Em andamento. Nada foi gravado.",
            ));
        }
        let pauses = &l.pauses;
        let audit = |action: &'static str| {
            AuditDraft::new(action, ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", pz::RULESET)
        };
        let to = valid_to(l)?;
        let status = l.c.execution_status.as_deref();
        let used: BTreeSet<Uuid> = l
            .starts
            .documents_used()
            .union(&l.schedules.documents_used())
            .chain(pauses.documents_used().iter())
            .copied()
            .collect();
        let pick_document = |raw: &str, what: &str| {
            opt_uuid(raw, "Escolha o documento da lista.")?
                .and_then(|d| {
                    l.documents.iter().find(|x| {
                        x.id == d && x.signed && Some(x.id) != l.c.document_id && !used.contains(&x.id)
                    })
                })
                .ok_or_else(|| {
                    AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_pause_document",
                        format!("{what} exige documento próprio da categoria Contrato desta referência, com assinatura registrada na versão vigente, diferente do instrumento do contrato e dos documentos de outros atos. Escolha da lista. Nada foi gravado."),
                    )
                })
        };
        match command {
            ContractCommand::PreparePause { pause, .. } => {
                let PauseInput {
                    group_code,
                    issued_on,
                    start_on,
                    estimated_resume_on,
                    cause,
                    justification,
                    responsible_id,
                    physical_percent,
                    communication,
                    document_id,
                    photos,
                } = pause.as_ref();
                match status {
                    Some("in_progress") => {}
                    Some("paused") => {
                        return Err(conflict(
                            "contract_pause_status",
                            "O contrato inteiro já está paralisado. Prepare a ordem de retomada da paralisação aberta antes de outra paralisação. Nada foi gravado.",
                        ));
                    }
                    Some("administrative_pending") => {
                        return Err(conflict(
                            "contract_pause_status",
                            "O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução para preparar a paralisação. Nada foi gravado.",
                        ));
                    }
                    _ => {
                        return Err(conflict(
                            "contract_pause_status",
                            "A paralisação vale para contrato Em andamento. Nada foi gravado.",
                        ));
                    }
                }
                if i32::try_from(pauses.pauses.len()).unwrap_or(i32::MAX) >= pz::MAX_PAUSES {
                    return Err(conflict(
                        "contract_pause_full",
                        "O contrato chegou ao limite de 99 paralisações. Nada foi gravado.",
                    ));
                }
                let code = group_code.trim();
                let front: Option<(String, String)> = if code.is_empty() {
                    None
                } else {
                    Some(groups(l).into_iter().find(|(c, _)| c == code).ok_or_else(|| {
                        AuthError::new(
                            AuthErrorKind::InvalidInput,
                            "contract_pause_front",
                            "A frente parcial é um grupo de serviço do cronograma aprovado vigente. Escolha da lista. Nada foi gravado.",
                        )
                    })?)
                };
                let front_code = front.as_ref().map(|(c, _)| c.as_str());
                let issued = opt_date(issued_on, "Emissão: informe uma data válida.")?
                    .ok_or_else(|| input("Informe a data de emissão da ordem, como está no termo assinado. Nada foi gravado."))?;
                let start = opt_date(start_on, "Início: informe uma data válida.")?
                    .ok_or_else(|| input("Informe o dia de início da paralisação, como está no termo assinado. Nada foi gravado."))?;
                let estimate = opt_date(
                    estimated_resume_on,
                    "Retomada estimada: informe uma data válida.",
                )?;
                pz::check_order(issued, start, estimate, l.today).map_err(rule)?;
                let exec_start = l
                    .starts
                    .authorized()
                    .and_then(|s| civil(&s.start_date))
                    .ok_or_else(AuthError::unavailable)?;
                let formal = pauses
                    .formal_end(l, front_code)
                    .ok_or_else(AuthError::unavailable)?;
                if start < exec_start || start > formal || start > to {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_pause_dates",
                        format!(
                            "O início da paralisação fica entre o início da execução, {}, e o término formal da frente, {}, dentro da vigência. Nada foi gravado.",
                            show(exec_start),
                            show(formal.min(to))
                        ),
                    ));
                }
                // Revisão 030, I3 e M5: a emissão não retrocede antes do início da execução.
                if issued < exec_start {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_pause_dates",
                        format!(
                            "A emissão da ordem de paralisação não antecede o início da execução, {}. Confira a data no termo assinado. Nada foi gravado.",
                            show(exec_start)
                        ),
                    ));
                }
                if let Some(last) = last_status_on(l).filter(|d| start < *d) {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_pause_after_events",
                        format!(
                            "O início da paralisação não pode ser anterior a {}, data do último registro de situação do contrato. Nada foi gravado.",
                            show(last)
                        ),
                    ));
                }
                if let Some(other) = pz::conflict(&pauses.intervals(), front_code, start) {
                    return Err(AuthError::new(
                        AuthErrorKind::Conflict,
                        "contract_pause_overlap",
                        format!(
                            "O intervalo pedido se sobrepõe à {} ({}, de {}{}). Cada frente tem uma paralisação por vez, e a do contrato inteiro alcança todos os grupos. Retome ou descarte a outra antes, ou escolha início a partir da retomada dela. Nada foi gravado.",
                            pause_title(other.number).to_lowercase(),
                            front_label(other.front.as_deref(), None).to_lowercase(),
                            show(other.start),
                            other.resume.map_or_else(
                                || ", em aberto".to_owned(),
                                |r| format!(" a {}", show(r))
                            )
                        ),
                    ));
                }
                // Revisão 030, I6: conferido antes do banco, com a data e a saída.
                if let Some(last) = pauses.last_execution(front_code).filter(|d| *d >= start) {
                    return Err(conflict(
                        "contract_pause_executed",
                        &format!("{} Nada foi gravado.", executed_text(last, false)),
                    ));
                }
                let cause = Cause::parse(cause.trim()).ok_or_else(|| rule(PauseError::Cause))?;
                let justification = pz::justification(justification).map_err(rule)?;
                let communication = pz::communication(communication).map_err(rule)?;
                let percent = pz::percent(physical_percent).map_err(rule)?;
                let responsible = opt_uuid(responsible_id, "Escolha o responsável da lista.")?
                    .filter(|u| active_manager(l, *u))
                    .ok_or_else(|| {
                        AuthError::new(
                            AuthErrorKind::InvalidInput,
                            "contract_pause_responsible",
                            "O responsável pela paralisação é gestor ativo do contrato. Escolha da lista. Nada foi gravado.",
                        )
                    })?;
                let doc = pick_document(document_id, "A ordem de paralisação")?;
                let shots = photos_of(
                    pauses,
                    photos,
                    true,
                    &|d| d <= start,
                    "a foto histórica tem data até o início da paralisação e não fica no futuro.",
                    l.today,
                )?;
                let pause = Uuid::new_v4();
                let (issued_t, start_t, est_t) = (
                    issued.to_string(),
                    start.to_string(),
                    estimate.map(|e| e.to_string()),
                );
                match tx
                    .contract_pause_insert(
                        tenant,
                        contract,
                        &NewPause {
                            id: pause,
                            group_code: front_code,
                            issued_on: &issued_t,
                            start_on: &start_t,
                            estimated_resume_on: est_t.as_deref(),
                            cause: cause.as_str(),
                            justification: &justification,
                            responsible_id: responsible,
                            physical_percent: &percent,
                            communication: &communication,
                            document: (doc.id, doc.version_id, &doc.sha256),
                        },
                        actor.id,
                    )
                    .await?
                {
                    PauseSaved::Done => {}
                    PauseSaved::Duplicate => {
                        return Err(conflict(
                            "contract_pause_open",
                            "Outra paralisação desta frente, ou com este termo, foi preparada agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => return Err(final_refusal("A preparação", other)),
                }
                for (n, (d, caption, taken)) in shots.iter().enumerate() {
                    let t = taken.to_string();
                    match tx
                        .contract_pause_photo_insert(
                            tenant,
                            contract,
                            pause,
                            None,
                            &NewPhoto {
                                position: i32::try_from(n + 1).unwrap_or(1),
                                document: (d.id, d.version_id, &d.sha256),
                                caption,
                                taken_on: &t,
                            },
                            actor.id,
                        )
                        .await?
                    {
                        PauseSaved::Done => {}
                        other => return Err(final_refusal("A foto histórica", other)),
                    }
                }
                let saved = tx
                    .contract_pauses(tenant, contract)
                    .await?
                    .into_iter()
                    .find(|p| p.id == pause)
                    .ok_or_else(AuthError::unavailable)?;
                // O banco gravou o mesmo prazo formal; divergência é defeito.
                if civil(&saved.formal_end_on) != Some(formal) {
                    return Err(AuthError::unavailable());
                }
                let front_text = front_label(front_code, front.as_ref().map(|(_, t)| t.as_str()));
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_pause_prepared")
                        .after("numero_paralisacao", pause_title(saved.number))
                        .after("frente", front_text.clone())
                        .after("emissao", show(issued))
                        .after("inicio_paralisacao", show(start))
                        .after(
                            "retomada_estimada",
                            estimate.map(show).unwrap_or_else(|| "Não informada".into()),
                        )
                        .after("causa", cause.label())
                        .after("justificativa_paralisacao", justification.clone())
                        .after("percentual_fisico", pz::percent_label(&percent))
                        // Revisão 030, M2: o responsável indicado (PA-01).
                        .after(
                            "responsavel_paralisacao",
                            l.managers
                                .iter()
                                .find(|m| m.user_id == responsible)
                                .map(|m| m.email.clone())
                                .unwrap_or_default(),
                        )
                        .after("comunicacao", communication.clone())
                        .after(
                            "documento_paralisacao",
                            format!("{} (versão {})", doc.title, doc.number),
                        )
                        .after("fotos", shots.len().to_string())
                        .after("termino_execucao", show(formal)),
                )
                .await?;
                let mut blocked = impeded(tx, tenant, l, &[actor.id]).await?;
                blocked.push(actor.id);
                let people = inbox::pause_prepared(
                    tx,
                    tenant,
                    contract,
                    pause,
                    "authorize",
                    AccessAction::FormalizeContract,
                    actor.id,
                    &blocked,
                    value_of(l)?,
                )
                .await?;
                let nobody = if people == 0 {
                    " Ninguém pode autorizar agora: peça ao administrador o vínculo Formalizar contrato, com alçada para o valor, a uma pessoa que nunca teve Gerir contrato neste contrato e não tem ligação por delegação com quem preparou ou gere."
                } else {
                    ""
                };
                Ok(format!(
                    "{} preparada: {} a partir de {}. A execução segue até a autorização por quem tem Formalizar contrato.{nobody}",
                    pause_title(saved.number),
                    front_text.to_lowercase(),
                    show(start)
                ))
            }
            ContractCommand::PrepareResume {
                pause_id,
                pause_version,
                resume,
                ..
            } => {
                let ResumeInput {
                    issued_on,
                    resume_on,
                    justification,
                    document_id,
                    photos,
                } = resume.as_ref();
                let pid = id(pause_id)?;
                let p = pauses.find(pid).ok_or_else(|| missing("A paralisação"))?;
                if p.state == "resumed" {
                    return Err(conflict(
                        "contract_pause_resumed",
                        "Esta paralisação já foi retomada: repetir não cria outro intervalo nem soma dias. Nada foi gravado.",
                    ));
                }
                if p.state != "paused" {
                    return Err(missing("A paralisação"));
                }
                if p.version != *pause_version {
                    return Err(stale());
                }
                if pauses.resume_live(pid).is_some() {
                    return Err(conflict(
                        "contract_resume_open",
                        "Já há ordem de retomada viva para esta paralisação. Peça a autorização ou descarte a ordem antes de preparar outra. Nada foi gravado.",
                    ));
                }
                if status == Some("administrative_pending") {
                    return Err(conflict(
                        "contract_pause_status",
                        "O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução para preparar a retomada. Nada foi gravado.",
                    ));
                }
                let issued =
                    opt_date(issued_on, "Emissão: informe uma data válida.")?.ok_or_else(|| {
                        input("Informe a data de emissão da ordem de retomada. Nada foi gravado.")
                    })?;
                let resume = opt_date(resume_on, "Retomada: informe uma data válida.")?
                    .ok_or_else(|| input("Informe o dia da retomada, como está no documento assinado. Nada foi gravado."))?;
                let start = civil(&p.start_on).ok_or_else(AuthError::unavailable)?;
                let days = pz::check_resume(issued, resume, start, l.today).map_err(rule)?;
                let reach = projection(l, pauses, p, days)?;
                if !reach.fits {
                    return Err(beyond(reach.front.as_deref(), reach.end, to));
                }
                let end = reach.own;
                let justification = pz::justification(justification).map_err(rule)?;
                let doc = pick_document(document_id, "A ordem de retomada")?;
                let shots = photos_of(
                    pauses,
                    photos,
                    false,
                    &|d| d > start && d <= resume,
                    "a foto de vistoria tem data depois do início da paralisação e até a retomada, e não fica no futuro.",
                    l.today,
                )?;
                let rid = Uuid::new_v4();
                match tx
                    .contract_resume_insert(
                        tenant,
                        contract,
                        pid,
                        rid,
                        &issued.to_string(),
                        &resume.to_string(),
                        &justification,
                        (doc.id, doc.version_id, &doc.sha256),
                        actor.id,
                    )
                    .await?
                {
                    PauseSaved::Done => {}
                    PauseSaved::Duplicate => {
                        return Err(conflict(
                            "contract_resume_open",
                            "Outra ordem de retomada desta paralisação, ou com este documento, foi preparada agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => return Err(final_refusal("A preparação da retomada", other)),
                }
                for (n, (d, caption, taken)) in shots.iter().enumerate() {
                    let t = taken.to_string();
                    match tx
                        .contract_pause_photo_insert(
                            tenant,
                            contract,
                            pid,
                            Some(rid),
                            &NewPhoto {
                                position: i32::try_from(n + 1).unwrap_or(1),
                                document: (d.id, d.version_id, &d.sha256),
                                caption,
                                taken_on: &t,
                            },
                            actor.id,
                        )
                        .await?
                    {
                        PauseSaved::Done => {}
                        other => return Err(final_refusal("A foto de vistoria", other)),
                    }
                }
                let saved = tx
                    .contract_resumes(tenant, contract)
                    .await?
                    .into_iter()
                    .find(|r| r.id == rid)
                    .ok_or_else(AuthError::unavailable)?;
                if days_u32(saved.days) != days || civil(&saved.projected_end) != Some(end) {
                    return Err(AuthError::unavailable());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_resume_prepared")
                        .after("numero_paralisacao", pause_title(p.number))
                        .after(
                            "numero_retomada",
                            format!("Ordem de retomada nº {}", saved.number),
                        )
                        .after("emissao", show(issued))
                        .after("data_retomada", show(resume))
                        .after("dias_paralisados", format!("{days} dias"))
                        .after("projecao_termino", show(end))
                        .after("justificativa_paralisacao", justification.clone())
                        .after(
                            "documento_paralisacao",
                            format!("{} (versão {})", doc.title, doc.number),
                        )
                        .after("fotos", shots.len().to_string()),
                )
                .await?;
                let mut blocked = impeded(tx, tenant, l, &[actor.id, p.created_by]).await?;
                blocked.push(actor.id);
                inbox::pause_prepared(
                    tx,
                    tenant,
                    contract,
                    rid,
                    "resume",
                    AccessAction::FormalizeContract,
                    actor.id,
                    &blocked,
                    value_of(l)?,
                )
                .await?;
                Ok(format!(
                    "Ordem de retomada da {} preparada: retomada em {}, com {days} dias de paralisação e projeção do término em {}. A paralisação continua até a autorização.",
                    pause_title(p.number).to_lowercase(),
                    show(resume),
                    show(end)
                ))
            }
            ContractCommand::PrepareAdjustment {
                pause_id,
                pause_version,
                justification,
                document_id,
                ..
            } => {
                let pid = id(pause_id)?;
                let p = pauses.find(pid).ok_or_else(|| missing("A paralisação"))?;
                if p.state != "resumed" {
                    return Err(conflict(
                        "contract_adjustment_state",
                        "O registro de ajuste consolida paralisação já retomada por ordem autorizada. Nada foi gravado.",
                    ));
                }
                if p.version != *pause_version {
                    return Err(stale());
                }
                if pauses.adjustment_live(pid).is_some() {
                    return Err(conflict(
                        "contract_adjustment_open",
                        "Esta paralisação já tem registro de ajuste vivo: aplicar de novo não soma os dias. Nada foi gravado.",
                    ));
                }
                let start = civil(&p.start_on).ok_or_else(AuthError::unavailable)?;
                let resume = p
                    .resumed_on
                    .as_deref()
                    .and_then(civil)
                    .ok_or_else(AuthError::unavailable)?;
                let days = pz::days(start, resume).map_err(rule)?;
                let previous = pauses
                    .formal_end(l, p.group_code.as_deref())
                    .ok_or_else(AuthError::unavailable)?;
                let new_end = plus(previous, days).ok_or_else(|| rule(PauseError::DateRange))?;
                if new_end > to {
                    return Err(beyond(p.group_code.as_deref(), new_end, to));
                }
                if let Some(text) = adjustment_beyond(l, pauses, p, days) {
                    return Err(conflict(
                        "contract_pause_beyond_validity",
                        &format!("{text} Nada foi gravado."),
                    ));
                }
                let so = l.starts.authorized().ok_or_else(AuthError::unavailable)?;
                let so_end = civil(&so.end_date).ok_or_else(AuthError::unavailable)?;
                let accumulated =
                    u32::try_from((previous.as_naive_date() - so_end.as_naive_date()).num_days())
                        .unwrap_or(0);
                let justification = pz::justification(justification).map_err(rule)?;
                let doc = pick_document(document_id, "O registro de ajuste de prazo")?;
                let memory = pz::memory(
                    p.number,
                    start,
                    resume,
                    days,
                    days_u32(so.term_days),
                    accumulated,
                    previous,
                    new_end,
                );
                let aid = Uuid::new_v4();
                match tx
                    .contract_adjustment_insert(
                        tenant,
                        contract,
                        pid,
                        aid,
                        &justification,
                        &memory,
                        (doc.id, doc.version_id, &doc.sha256),
                        actor.id,
                    )
                    .await?
                {
                    PauseSaved::Done => {}
                    PauseSaved::Duplicate => {
                        return Err(conflict(
                            "contract_adjustment_open",
                            "Outro registro de ajuste desta paralisação, ou com este documento, foi preparado agora: aplicar de novo não soma os dias. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => {
                        return Err(final_refusal("A preparação do registro de ajuste", other));
                    }
                }
                let saved = tx
                    .contract_adjustments(tenant, contract)
                    .await?
                    .into_iter()
                    .find(|a| a.id == aid)
                    .ok_or_else(AuthError::unavailable)?;
                if civil(&saved.new_end) != Some(new_end) || days_u32(saved.days) != days {
                    return Err(AuthError::unavailable());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_term_adjustment_prepared")
                        .after("numero_paralisacao", pause_title(p.number))
                        .after(
                            "numero_ajuste",
                            format!("Registro de ajuste nº {}", saved.number),
                        )
                        .after("dias_paralisados", format!("{days} dias"))
                        .after("prazo_original", format!("{} dias", so.term_days))
                        .after("dias_consolidados", format!("{accumulated} dias"))
                        .after("termino_anterior", show(previous))
                        .after("novo_termino", show(new_end))
                        .after("memoria_ajuste", memory.clone())
                        .after(
                            "vigencia_inalterada",
                            format!("Termina em {}, sem alteração", show(to)),
                        )
                        .after(
                            "documento_paralisacao",
                            format!("{} (versão {})", doc.title, doc.number),
                        ),
                )
                .await?;
                let mut blocked = impeded(tx, tenant, l, &[actor.id]).await?;
                blocked.push(actor.id);
                inbox::pause_prepared(
                    tx,
                    tenant,
                    contract,
                    aid,
                    "adjustment",
                    AccessAction::ApproveChange,
                    actor.id,
                    &blocked,
                    value_of(l)?,
                )
                .await?;
                Ok(format!(
                    "Registro de ajuste nº {} preparado: {days} dias, término de {} para {}. O prazo formal muda só depois da aprovação por quem aprova alterações e da aplicação pela gestão. A vigência não muda.",
                    saved.number,
                    show(previous),
                    show(new_end)
                ))
            }
            ContractCommand::RecordIrregular {
                pause_id,
                pause_version,
                occurred_on,
                description,
                document_id,
                ..
            } => {
                let pid = id(pause_id)?;
                let p = pauses
                    .find(pid)
                    .filter(|p| matches!(p.state.as_str(), "paused" | "resumed"))
                    .ok_or_else(|| missing("A paralisação"))?;
                if p.version != *pause_version {
                    return Err(stale());
                }
                let on = opt_date(occurred_on, "Dia da ocorrência: informe uma data válida.")?
                    .ok_or_else(|| input("Informe o dia da ocorrência. Nada foi gravado."))?;
                let start = civil(&p.start_on).ok_or_else(AuthError::unavailable)?;
                let resume = p.resumed_on.as_deref().and_then(civil);
                if on < start || on > l.today || resume.is_some_and(|r| on >= r) {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_irregular_date",
                        "A ocorrência fica dentro do intervalo da paralisação, do início até a véspera da retomada, e não no futuro. Nada foi gravado.",
                    ));
                }
                let description = pz::justification(description).map_err(|_| {
                    input("A descrição vai de 20 a 2.000 caracteres: diga o que foi executado, onde e por quem. Nada foi gravado.")
                })?;
                let evidence = match opt_uuid(document_id, "Escolha a evidência da lista.")? {
                    None => None,
                    Some(d) => Some(pauses.evidence.iter().find(|e| e.id == d).ok_or_else(|| {
                        input("Escolha da lista um documento ativo deste contrato como evidência. Nada foi gravado.")
                    })?),
                };
                match tx
                    .contract_occurrence_insert(
                        tenant,
                        contract,
                        pid,
                        &on.to_string(),
                        &description,
                        evidence.map(|e| (e.id, e.version_id)),
                        actor.id,
                    )
                    .await?
                {
                    PauseSaved::Done => {}
                    other => return Err(final_refusal("A ocorrência", other)),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_pause_irregular_recorded")
                        .after("numero_paralisacao", pause_title(p.number))
                        .after("data_ocorrencia", show(on))
                        .after("descricao_ocorrencia", description.clone())
                        .after("cobranca_liberada", "Não"),
                )
                .await?;
                Ok(format!(
                    "Ocorrência de execução irregular registrada na {}, em {}. O registro não autoriza o fato nem libera cobrança.",
                    pause_title(p.number).to_lowercase(),
                    show(on)
                ))
            }
            ContractCommand::DecidePause {
                act,
                target_id,
                target_version,
                reason,
                ..
            } => {
                let act = Act::parse(act).ok_or_else(|| {
                    input("Escolha um ato da paralisação na ficha. Nada foi gravado.")
                })?;
                let tid = id(target_id)?;
                Box::pin(self.pause_decide(
                    tx,
                    actor,
                    tenant,
                    contract,
                    l,
                    act,
                    tid,
                    *target_version,
                    reason,
                ))
                .await
            }
            _ => Err(AuthError::unavailable()),
        }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn pause_decide(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        contract: Uuid,
        l: &Loaded,
        act: Act,
        tid: Uuid,
        version: i64,
        reason: &str,
    ) -> Result<String, AuthError> {
        let pauses = &l.pauses;
        let audit = |action: &'static str| {
            AuditDraft::new(action, ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", pz::RULESET)
        };
        let to = valid_to(l)?;
        let saved_or = |s: PauseSaved, what: &str| match s {
            PauseSaved::Done => Ok(()),
            PauseSaved::Stale => Err(stale()),
            other => Err(final_refusal(what, other)),
        };
        match act {
            Act::AuthorizePause | Act::DiscardPause => {
                let p = pauses
                    .find(tid)
                    .filter(|p| p.state == "draft")
                    .ok_or_else(|| missing("A ordem de paralisação"))?;
                check_lock(tx, tenant, PauseTable::Pause, tid, version, p.version).await?;
                let front = front_label(p.group_code.as_deref(), p.group_title.as_deref());
                if act == Act::DiscardPause {
                    let why = pz::discard_reason(reason).map_err(rule)?;
                    saved_or(
                        tx.contract_pause_update(
                            tenant,
                            PauseTable::Pause,
                            tid,
                            p.version,
                            &PauseChange::Discard(&why),
                            actor.id,
                        )
                        .await?,
                        "O descarte",
                    )?;
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        audit("contract_pause_discarded")
                            .after("numero_paralisacao", pause_title(p.number))
                            .after("frente", front)
                            .after("inicio_paralisacao", br_date(&p.start_on))
                            .after("motivo_descarte_paralisacao", why),
                    )
                    .await?;
                    inbox::pause_settled(
                        tx,
                        tenant,
                        tid,
                        "authorize",
                        "discarded",
                        false,
                        actor.id,
                    )
                    .await?;
                    return Ok(format!(
                        "{} descartada. Nada foi apagado: a ordem fica no histórico e a execução segue.",
                        pause_title(p.number)
                    ));
                }
                let pending = pause_pending(l, pauses, p);
                if !pending.is_empty() {
                    return Err(conflict(
                        "contract_pause_pending",
                        &format!("{} Nada foi gravado.", pending.join(" ")),
                    ));
                }
                let (grant, grant_version) = match authority(
                    tx,
                    tenant,
                    actor.id,
                    l,
                    (p.id, p.version),
                    &[p.created_by],
                    false,
                )
                .await?
                {
                    access::Authority::Granted(g) => g,
                    access::Authority::Conflict => return Err(pause_manager_conflict()),
                    access::Authority::Limit => {
                        return Err(forbidden(
                            "contract_limit",
                            "Sua alçada não cobre o valor deste contrato. A pendência continua para quem tem alçada. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Denied => return Err(pause_denied()),
                };
                saved_or(
                    tx.contract_pause_update(
                        tenant,
                        PauseTable::Pause,
                        tid,
                        p.version,
                        &PauseChange::Authorize {
                            grant,
                            grant_version,
                        },
                        actor.id,
                    )
                    .await?,
                    "A autorização",
                )?;
                let whole = p.group_code.is_none();
                let mut draft = audit("contract_pause_authorized")
                    .after("numero_paralisacao", pause_title(p.number))
                    .after("frente", front.clone())
                    .after("inicio_paralisacao", br_date(&p.start_on))
                    .after("documento_paralisacao", document_label(l, p.document_id))
                    .after("percentual_fisico", pz::percent_label(&p.physical_percent));
                if whole {
                    draft = draft
                        .versions(Some(l.c.version), l.c.version + 1)
                        .after("situacao_execucao", "Paralisado");
                }
                protection::record(tx, tenant, actor.id, draft).await?;
                inbox::pause_settled(tx, tenant, tid, "authorize", "authorized", true, actor.id)
                    .await?;
                Ok(if whole {
                    format!(
                        "{} autorizada: a situação do contrato passou para Paralisado a partir de {}. Serviço executado nesse período não é registrado no diário. A vigência não mudou.",
                        pause_title(p.number),
                        br_date(&p.start_on)
                    )
                } else {
                    format!(
                        "{} autorizada: {} parada a partir de {}. O restante do contrato segue Em andamento. A vigência não mudou.",
                        pause_title(p.number),
                        front.to_lowercase(),
                        br_date(&p.start_on)
                    )
                })
            }
            Act::AuthorizeResume | Act::DiscardResume => {
                let r = pauses
                    .resumes
                    .iter()
                    .find(|r| r.id == tid && r.state == "draft")
                    .ok_or_else(|| missing("A ordem de retomada"))?;
                let p = pauses.find(r.pause_id).ok_or_else(AuthError::unavailable)?;
                check_lock(tx, tenant, PauseTable::Resume, tid, version, r.version).await?;
                if act == Act::DiscardResume {
                    let why = pz::discard_reason(reason).map_err(rule)?;
                    saved_or(
                        tx.contract_pause_update(
                            tenant,
                            PauseTable::Resume,
                            tid,
                            r.version,
                            &PauseChange::Discard(&why),
                            actor.id,
                        )
                        .await?,
                        "O descarte",
                    )?;
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        audit("contract_resume_discarded")
                            .after("numero_paralisacao", pause_title(p.number))
                            .after(
                                "numero_retomada",
                                format!("Ordem de retomada nº {}", r.number),
                            )
                            .after("data_retomada", br_date(&r.resume_on))
                            .after("motivo_descarte_paralisacao", why),
                    )
                    .await?;
                    inbox::pause_settled(tx, tenant, tid, "resume", "discarded", false, actor.id)
                        .await?;
                    return Ok(format!(
                        "Ordem de retomada nº {} descartada. A paralisação continua em aberto; nada foi apagado.",
                        r.number
                    ));
                }
                if p.state != "paused" {
                    return Err(conflict(
                        "contract_pause_resumed",
                        "Esta paralisação já foi retomada: repetir não cria outro intervalo nem soma dias. Nada foi gravado.",
                    ));
                }
                if let Some(last) =
                    last_status_on(l).filter(|d| civil(&r.resume_on).is_some_and(|x| x < *d))
                {
                    return Err(conflict(
                        "contract_pause_after_events",
                        &format!(
                            "A retomada antecede o último registro de situação do contrato, de {}. A gestão precisa descartar esta ordem e preparar outra. Nada foi gravado.",
                            show(last)
                        ),
                    ));
                }
                let pending = resume_pending(l, pauses, p, r);
                if let Ok(x) = projection(l, pauses, p, days_u32(r.days))
                    && !x.fits
                {
                    return Err(beyond(x.front.as_deref(), x.end, to));
                }
                if !pending.is_empty() {
                    return Err(conflict(
                        "contract_resume_pending",
                        &format!("{} Nada foi gravado.", pending.join(" ")),
                    ));
                }
                let (grant, grant_version) = match authority(
                    tx,
                    tenant,
                    actor.id,
                    l,
                    (r.id, r.version),
                    &[r.created_by, p.created_by],
                    false,
                )
                .await?
                {
                    access::Authority::Granted(g) => g,
                    access::Authority::Conflict => return Err(pause_manager_conflict()),
                    access::Authority::Limit => {
                        return Err(forbidden(
                            "contract_limit",
                            "Sua alçada não cobre o valor deste contrato. A pendência continua para quem tem alçada. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Denied => return Err(pause_denied()),
                };
                saved_or(
                    tx.contract_pause_update(
                        tenant,
                        PauseTable::Resume,
                        tid,
                        r.version,
                        &PauseChange::Authorize {
                            grant,
                            grant_version,
                        },
                        actor.id,
                    )
                    .await?,
                    "A autorização da retomada",
                )?;
                let whole = p.group_code.is_none();
                let mut draft = audit("contract_resume_authorized")
                    .after("numero_paralisacao", pause_title(p.number))
                    .after(
                        "numero_retomada",
                        format!("Ordem de retomada nº {}", r.number),
                    )
                    .after("inicio_paralisacao", br_date(&p.start_on))
                    .after("data_retomada", br_date(&r.resume_on))
                    .after("dias_paralisados", format!("{} dias", r.days))
                    .after("projecao_termino", br_date(&r.projected_end))
                    .after(
                        "vigencia_inalterada",
                        format!("Termina em {}, sem alteração", show(to)),
                    );
                if whole {
                    draft = draft
                        .versions(Some(l.c.version), l.c.version + 1)
                        .after("situacao_execucao", "Em andamento");
                }
                protection::record(tx, tenant, actor.id, draft).await?;
                inbox::pause_settled(tx, tenant, tid, "resume", "authorized", true, actor.id)
                    .await?;
                Ok(format!(
                    "Retomada autorizada: a {} durou {} dias corridos, de {} até a véspera de {}{}. A projeção do término é {}; o prazo formal muda só pelo registro de ajuste. A vigência não mudou.",
                    pause_title(p.number).to_lowercase(),
                    r.days,
                    br_date(&p.start_on),
                    br_date(&r.resume_on),
                    if whole {
                        ", e a situação voltou para Em andamento"
                    } else {
                        ""
                    },
                    br_date(&r.projected_end)
                ))
            }
            Act::ApproveAdjustment | Act::ApplyAdjustment | Act::DiscardAdjustment => {
                let a = pauses
                    .adjustments
                    .iter()
                    .find(|a| a.id == tid)
                    .ok_or_else(|| missing("O registro de ajuste"))?;
                if a.state == "applied" {
                    return Err(conflict(
                        "contract_adjustment_applied",
                        "Este registro de ajuste já foi aplicado: aplicar de novo não soma os dias. Nada foi gravado.",
                    ));
                }
                let from_ok = match act {
                    Act::ApproveAdjustment => a.state == "draft",
                    Act::ApplyAdjustment => a.state == "approved",
                    _ => matches!(a.state.as_str(), "draft" | "approved"),
                };
                if !from_ok {
                    return Err(missing("O registro de ajuste"));
                }
                check_lock(tx, tenant, PauseTable::Adjustment, tid, version, a.version).await?;
                let p = pauses.find(a.pause_id).ok_or_else(AuthError::unavailable)?;
                if act == Act::DiscardAdjustment {
                    let why = pz::discard_reason(reason).map_err(rule)?;
                    // Revisão 030, M1: o aprovado que sustentou a reprogramação não é descartado.
                    if let Some(n) = a
                        .approved_at
                        .filter(|_| a.state == "approved")
                        .and_then(|at| l.schedules.approved_since(&a.new_end, at))
                    {
                        return Err(conflict(
                            "contract_adjustment_used",
                            &format!(
                                "O registro aprovado já sustenta a reprogramação nº {n} do cronograma, aprovada com o novo término, {}: não é descartado. Aplique o registro ao prazo formal. Nada foi gravado.",
                                br_date(&a.new_end)
                            ),
                        ));
                    }
                    saved_or(
                        tx.contract_pause_update(
                            tenant,
                            PauseTable::Adjustment,
                            tid,
                            a.version,
                            &PauseChange::Discard(&why),
                            actor.id,
                        )
                        .await?,
                        "O descarte",
                    )?;
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        audit("contract_term_adjustment_discarded")
                            .after("numero_paralisacao", pause_title(p.number))
                            .after(
                                "numero_ajuste",
                                format!("Registro de ajuste nº {}", a.number),
                            )
                            .after("motivo_descarte_paralisacao", why),
                    )
                    .await?;
                    if a.state == "draft" {
                        inbox::pause_settled(
                            tx,
                            tenant,
                            tid,
                            "adjustment",
                            "discarded",
                            false,
                            actor.id,
                        )
                        .await?;
                    } else {
                        inbox::pause_settled(
                            tx,
                            tenant,
                            tid,
                            "apply",
                            "discarded",
                            false,
                            actor.id,
                        )
                        .await?;
                    }
                    return Ok(format!(
                        "Registro de ajuste nº {} descartado. O prazo formal não mudou; nada foi apagado.",
                        a.number
                    ));
                }
                let formal = pauses.formal_end(l, a.group_code.as_deref());
                if formal.map(|f| f.to_string()) != Some(a.previous_end.clone()) {
                    return Err(conflict(
                        "contract_adjustment_changed",
                        "O prazo formal da frente mudou depois da preparação. A gestão precisa descartar este registro e preparar outro. Nada foi gravado.",
                    ));
                }
                let new_end = civil(&a.new_end).ok_or_else(AuthError::unavailable)?;
                if new_end > to {
                    return Err(beyond(a.group_code.as_deref(), new_end, to));
                }
                if let Some(text) = adjustment_beyond(l, pauses, p, days_u32(a.days)) {
                    return Err(conflict(
                        "contract_pause_beyond_validity",
                        &format!("{text} Nada foi gravado."),
                    ));
                }
                if !a.document_signed {
                    return Err(conflict(
                        "contract_adjustment_document",
                        "O documento do registro de ajuste deixou de estar assinado na versão vigente. A gestão precisa descartar este registro e preparar outro. Nada foi gravado.",
                    ));
                }
                if act == Act::ApproveAdjustment {
                    let (grant, grant_version) = match authority(
                        tx,
                        tenant,
                        actor.id,
                        l,
                        (a.id, a.version),
                        &[a.created_by],
                        true,
                    )
                    .await?
                    {
                        access::Authority::Granted(g) => g,
                        access::Authority::Conflict => return Err(pause_manager_conflict()),
                        _ => return Err(adjustment_denied()),
                    };
                    saved_or(
                        tx.contract_pause_update(
                            tenant,
                            PauseTable::Adjustment,
                            tid,
                            a.version,
                            &PauseChange::Approve {
                                grant,
                                grant_version,
                            },
                            actor.id,
                        )
                        .await?,
                        "A aprovação",
                    )?;
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        audit("contract_term_adjustment_approved")
                            .after("numero_paralisacao", pause_title(p.number))
                            .after(
                                "numero_ajuste",
                                format!("Registro de ajuste nº {}", a.number),
                            )
                            .after("termino_anterior", br_date(&a.previous_end))
                            .after("novo_termino", br_date(&a.new_end)),
                    )
                    .await?;
                    inbox::pause_settled(tx, tenant, tid, "adjustment", "approved", true, actor.id)
                        .await?;
                    // Revisão 030, M7: a gestão ativa recebe a pendência de aplicar.
                    let managers: BTreeSet<Uuid> = l
                        .managers
                        .iter()
                        .filter(|m| m.inactivated_at.is_none())
                        .map(|m| m.user_id)
                        .collect();
                    inbox::adjustment_to_apply(tx, tenant, contract, tid, &managers, actor.id)
                        .await?;
                    return Ok(format!(
                        "Registro de ajuste nº {} aprovado. O prazo formal muda quando a gestão aplicar o registro, com o cronograma aprovado cobrindo o novo término, {}.",
                        a.number,
                        br_date(&a.new_end)
                    ));
                }
                let schedule = l.schedules.approved();
                if schedule.is_none_or(|s| s.end_date.as_str() < a.new_end.as_str()) {
                    return Err(conflict(
                        "contract_adjustment_schedule",
                        &format!(
                            "O cronograma aprovado termina em {}, antes do novo término, {}. Aprove antes, na seção Cronograma, a reprogramação com esse término e o instrumento assinado; depois aplique o registro. Nada foi gravado.",
                            schedule.map(|s| br_date(&s.end_date)).unwrap_or_default(),
                            br_date(&a.new_end)
                        ),
                    ));
                }
                saved_or(
                    tx.contract_pause_update(
                        tenant,
                        PauseTable::Adjustment,
                        tid,
                        a.version,
                        &PauseChange::Apply,
                        actor.id,
                    )
                    .await?,
                    "A aplicação",
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_term_adjustment_applied")
                        .after("numero_paralisacao", pause_title(p.number))
                        .after(
                            "numero_ajuste",
                            format!("Registro de ajuste nº {}", a.number),
                        )
                        .after("termino_anterior", br_date(&a.previous_end))
                        .after("novo_termino", br_date(&a.new_end))
                        .after(
                            "cronograma_compativel",
                            schedule
                                .map(|s| format!("Cronograma nº {}", s.number))
                                .unwrap_or_default(),
                        )
                        .after(
                            "vigencia_inalterada",
                            format!("Termina em {}, sem alteração", show(to)),
                        ),
                )
                .await?;
                inbox::pause_settled(tx, tenant, tid, "apply", "applied", true, actor.id).await?;
                Ok(format!(
                    "Registro de ajuste nº {} aplicado: o término formal da execução passou de {} para {}. Aplicar de novo não soma os dias. A vigência não mudou.",
                    a.number,
                    br_date(&a.previous_end),
                    br_date(&a.new_end)
                ))
            }
        }
    }
}
