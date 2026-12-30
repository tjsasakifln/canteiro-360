//! ART, RRT, licenças e obrigações técnicas (issue 14; RT-04, ORC24, ORC25, BR11 a BR13).
//!
//! - os registros, atuações, exigências e exceções pertencem a uma referência de acesso
//!   (obra, contrato, orçamento ou projeto), sem herança: quem vê a obra não vê o contrato;
//! - quem vê: Consultar na referência (o administrador com verificação em duas etapas vê
//!   todas, sem direito técnico automático); referência inexistente, de outra empresa ou
//!   fora do acesso recebe a mesma resposta;
//! - quem grava: Gerir obrigações técnicas na referência (gestor ou responsável técnico);
//!   quem decide a exceção: Aprovar exceção técnica na referência, sem ter pedido nem estar
//!   ligado por delegação a quem pediu;
//! - profissionais e empresas para escolha só aparecem a quem também consulta cadastros
//!   (issue 11); quem só consulta a referência não recebe e-mails de quem gravou;
//! - a avaliação das exigências é do servidor; nada afirma autenticação pelo conselho.
use super::*;
use canteiro_contracts::parties::Choice;
use canteiro_contracts::technical::*;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::decimal::ExactDecimal;
use canteiro_domain::parties::{Capabilities, Capability, Council, UFS};
use canteiro_domain::technical::{
    self as rules, Activity, BasisKind, ExceptionStatus, Gate, Origin, Outcome, RecordKind,
    RecordStatus, Relation, Requirement, TechnicalError,
};
use canteiro_persistence::access::StoredScope;
use canteiro_persistence::portfolio::Saved;
use canteiro_persistence::technical::*;
use std::collections::BTreeSet;
use std::str::FromStr;

fn unavailable_scope() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "technical_unavailable",
        "Referência não encontrada ou fora do seu acesso. Atualize a lista; se precisar dela, peça ao administrador da empresa o acesso Consultar na obra, contrato, orçamento ou projeto.",
    )
}
fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Forbidden, code, message)
}
fn manage_denied() -> AuthError {
    forbidden(
        "technical_manage_denied",
        "Sua conta não pode gravar obrigações técnicas nesta referência. Peça ao administrador da empresa um vínculo de Gestor ou Responsável técnico com o ato Gerir obrigações técnicas. Nada foi gravado.",
    )
}
fn approve_denied() -> AuthError {
    forbidden(
        "technical_approve_denied",
        "Sua conta não pode decidir exceções nesta referência. A decisão exige o ato Aprovar exceção técnica, de um Aprovador ou Responsável técnico. Nada foi gravado.",
    )
}
fn registry_denied() -> AuthError {
    forbidden(
        "technical_registry_denied",
        "Para escolher profissional ou empresa, sua conta precisa também consultar os cadastros da empresa. Peça essa capacidade ao administrador. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn version_conflict() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "O registro foi alterado por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
fn state_error(message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, "technical_state", message)
}
fn conflict(code: &'static str, message: String) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, code, message)
}
fn rule(error: TechnicalError) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{error} Nada foi gravado."),
    )
}
fn input(message: &'static str) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{message} Nada foi gravado."),
    )
}

fn parse_date(value: &str, what: &'static str) -> Result<CivilDate, AuthError> {
    CivilDate::from_str(value.trim()).map_err(|_| input(what))
}
fn optional_date(value: &str, what: &'static str) -> Result<Option<CivilDate>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        parse_date(value, what).map(Some)
    }
}
fn stored_date(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}
fn optional_id(value: &str) -> Result<Option<Uuid>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        id(value.trim()).map(Some)
    }
}
fn optional_text(
    value: &str,
    min: usize,
    max: usize,
    message: &'static str,
) -> Result<Option<String>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        rules::line(value, min, max, message)
            .map(Some)
            .map_err(rule)
    }
}
fn show(value: &str) -> String {
    stored_date(value).map(rules::show_date).unwrap_or_default()
}

/// Pessoa, empresa e alcance conferidos na transação.
struct Reach {
    tenant: Uuid,
    administrator: bool,
    /// `None`: vê todas as referências da empresa.
    visible: Option<BTreeSet<Uuid>>,
    /// Consulta os cadastros da empresa (issue 11).
    registry: bool,
}
impl Reach {
    fn sees(&self, scope: Uuid) -> bool {
        self.visible.as_ref().is_none_or(|v| v.contains(&scope))
    }
}

async fn reach(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    own: &StoredMember,
) -> Result<Reach, AuthError> {
    let now = tx.now().await?;
    if own.valid_until.is_some_and(|end| end <= now) {
        return Err(denied());
    }
    let administrator = own.role == "administrator" && actor.mfa;
    let visible = if administrator {
        None
    } else {
        Some(
            access::readable_scopes(tx, tenant, actor.id, now)
                .await?
                .into_iter()
                .collect(),
        )
    };
    let granted: Vec<Capability> = tx
        .party_capabilities(tenant, actor.id)
        .await?
        .iter()
        .filter_map(|c| Capability::parse(c))
        .collect();
    let registry = Capabilities::resolve(&granted, administrator, actor.mfa).view;
    Ok(Reach {
        tenant,
        administrator,
        visible,
        registry,
    })
}

/// Atos da pessoa na referência agora. O administrador não recebe direito técnico.
async fn abilities(
    tx: &mut AuthTransaction,
    reach: &Reach,
    actor: &Actor,
    scope: Uuid,
) -> Result<TechnicalAbilities, AuthError> {
    let now = tx.now().await?;
    let acts = access::actions_on(tx, reach.tenant, actor.id, scope, now).await?;
    Ok(TechnicalAbilities {
        administer: reach.administrator,
        manage: acts.contains(&AccessAction::ManageTechnical),
        approve: acts.contains(&AccessAction::ApproveTechnicalException),
    })
}

/// Filtros vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct TechnicalQuery {
    pub scope: Option<String>,
    pub on: Option<String>,
    pub gate: Option<Gate>,
}

fn check_query(query: &TechnicalQuery) -> Result<(), AuthError> {
    if let Some(scope) = &query.scope {
        id(scope)?;
    }
    if let Some(on) = &query.on {
        CivilDate::from_str(on).map_err(|_| invalid("Confira a data da avaliação."))?;
    }
    Ok(())
}

fn scope_label(s: &StoredScope) -> String {
    let kind = match s.kind.as_str() {
        "work" => "Obra",
        "contract" => "Contrato",
        "budget" => "Orçamento",
        "project" => "Projeto",
        _ => "Referência",
    };
    format!("{kind}: {}", s.name)
}

fn council_text(council: Option<&str>, uf: Option<&str>, number: Option<&str>) -> String {
    let council = council.and_then(Council::parse).map(Council::label);
    match (council, uf, number) {
        (Some(c), Some(uf), Some(n)) => format!("{c}-{uf} {n}"),
        (Some(c), Some(uf), None) => format!("{c}-{uf}"),
        (Some(c), None, _) => c.to_owned(),
        _ => String::new(),
    }
}

fn activities_of(list: &[String]) -> Vec<Activity> {
    list.iter().filter_map(|a| Activity::parse(a)).collect()
}

fn record_label(r: &StoredTechnicalRecord) -> String {
    let kind = RecordKind::parse(&r.kind)
        .map(RecordKind::label)
        .unwrap_or("Registro");
    format!("{kind} {}", r.number)
}

/// Tudo o que a referência guarda, carregado uma vez por consulta.
struct Loaded {
    records: Vec<StoredTechnicalRecord>,
    checks: Vec<StoredRecordCheck>,
    relations: Vec<StoredRelation>,
    designations: Vec<StoredDesignation>,
    obligations: Vec<StoredObligation>,
    exceptions: Vec<StoredException>,
    professionals: Vec<TechnicalProfessional>,
}

impl Loaded {
    async fn load(tx: &mut AuthTransaction, tenant: Uuid, scope: Uuid) -> Result<Self, AuthError> {
        Ok(Self {
            records: tx.technical_records(tenant, scope).await?,
            checks: tx.technical_checks(tenant, scope).await?,
            relations: tx.technical_relations(tenant, scope).await?,
            designations: tx.technical_designations(tenant, scope).await?,
            obligations: tx.technical_obligations(tenant, scope).await?,
            exceptions: tx.technical_exceptions(tenant, scope).await?,
            professionals: tx.technical_professionals(tenant).await?,
        })
    }

    fn substitute_of(&self, record: Uuid) -> Option<(CivilDate, Uuid)> {
        self.relations
            .iter()
            .find(|x| x.relation == "substitutes" && x.to_record == record)
            .and_then(|x| stored_date(&x.effective_on).map(|d| (d, x.from_record)))
    }

    fn facts(&self) -> rules::Facts {
        rules::Facts {
            obligations: self
                .obligations
                .iter()
                .filter(|o| o.active)
                .filter_map(|o| {
                    Some(rules::ObligationFacts {
                        id: o.id,
                        version: o.version,
                        requirement: Requirement::parse(&o.requirement)?,
                        activity: Activity::parse(&o.activity)?,
                        gate: Gate::parse(&o.gate)?,
                    })
                })
                .collect(),
            records: self
                .records
                .iter()
                .filter_map(|r| {
                    Some(rules::RecordFacts {
                        id: r.id,
                        kind: RecordKind::parse(&r.kind)?,
                        number: r.number.clone(),
                        professional: r.professional_id,
                        council: r.council.as_deref().and_then(Council::parse),
                        activities: activities_of(&r.activities),
                        valid_from: stored_date(&r.valid_from)?,
                        valid_until: r.valid_until.as_deref().and_then(stored_date),
                        registered_on: r.registered_on.as_deref().and_then(stored_date),
                        status: RecordStatus::parse(&r.status)?,
                        ended_on: r.ended_on.as_deref().and_then(stored_date),
                        document: r.document_version_id.is_some(),
                        substituted_on: self.substitute_of(r.id),
                    })
                })
                .collect(),
            designations: self
                .designations
                .iter()
                .filter_map(|d| {
                    Some(rules::DesignationFacts {
                        id: d.id,
                        professional: d.professional_id,
                        activity: Activity::parse(&d.activity)?,
                        starts_on: stored_date(&d.starts_on)?,
                        ends_on: d.ends_on.as_deref().and_then(stored_date),
                    })
                })
                .collect(),
            professionals: self
                .professionals
                .iter()
                .map(|p| rules::ProfessionalFacts {
                    id: p.id,
                    active: p.active,
                    council: p.council.as_deref().and_then(Council::parse),
                })
                .collect(),
            exceptions: self
                .exceptions
                .iter()
                .filter_map(|e| {
                    Some(rules::ExceptionFacts {
                        id: e.id,
                        obligation: e.obligation_id,
                        obligation_version: e.obligation_version,
                        status: ExceptionStatus::parse(&e.status)?,
                        valid_until: e.valid_until.as_deref().and_then(stored_date),
                        decided_on: e.decided_day.as_deref().and_then(stored_date),
                        revoked_on: e.revoked_day.as_deref().and_then(stored_date),
                    })
                })
                .collect(),
        }
    }
}

fn obligation_label(o: &StoredObligation) -> String {
    let requirement = Requirement::parse(&o.requirement)
        .map(Requirement::label)
        .unwrap_or("Exigência");
    let activity = Activity::parse(&o.activity)
        .map(|a| a.label().to_lowercase())
        .unwrap_or_default();
    let gate = Gate::parse(&o.gate).map(Gate::label).unwrap_or_default();
    format!("{requirement} de {activity}, exigida em: {gate}")
}

fn origin_text(o: &StoredObligation) -> String {
    let origin = Origin::parse(&o.origin)
        .map(Origin::label)
        .unwrap_or("Origem");
    match o.source_code.as_deref().and_then(rules::source) {
        Some(s) => format!(
            "{origin}: {}, {}, {}{}",
            s.issuer,
            s.act,
            o.source_location,
            if s.verified {
                ""
            } else {
                " (referência registrada; texto pendente de conferência)"
            }
        ),
        None => format!("{origin}: {}", o.source_location),
    }
}

fn people(list: &[String], show: bool) -> String {
    if !show || list.is_empty() {
        String::new()
    } else {
        format!(": {}", list.join(", "))
    }
}

#[allow(clippy::too_many_arguments)]
async fn detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    scope: &StoredScope,
    on: CivilDate,
    gate: Option<Gate>,
    today: CivilDate,
) -> Result<TechnicalDetail, AuthError> {
    let tenant = reach.tenant;
    let can = abilities(tx, reach, actor, scope.id).await?;
    // E-mails de quem gravou e de quem pode resolver só para quem gere ou decide.
    let show_people = can.manage || can.approve;
    let data = Loaded::load(tx, tenant, scope.id).await?;
    let now = tx.now().await?;
    let mut managers: Vec<String> = Vec::new();
    let mut approvers: Vec<String> = Vec::new();
    if show_people {
        let emails = tx.project_members(tenant).await?;
        let with = |set: &BTreeSet<Uuid>| -> Vec<String> {
            emails
                .iter()
                .filter(|(id, _)| set.contains(id))
                .map(|(_, e)| e.clone())
                .collect()
        };
        managers = with(
            &access::scope_holders(tx, tenant, scope.id, AccessAction::ManageTechnical, now)
                .await?,
        );
        approvers = with(
            &access::scope_holders(
                tx,
                tenant,
                scope.id,
                AccessAction::ApproveTechnicalException,
                now,
            )
            .await?,
        );
    }
    let facts = data.facts();
    let evaluated = match gate {
        Some(g) => rules::evaluate(&facts, g, on),
        None => rules::evaluate_all(&facts, on),
    };
    let gate_summary = match gate {
        Some(g) => {
            let d = rules::gate_allows(&evaluated);
            let warnings = match d.warnings {
                0 => String::new(),
                1 => " Há 1 aviso de exigência do evento seguinte.".into(),
                n => format!(" Há {n} avisos de exigências do evento seguinte."),
            };
            if evaluated.is_empty() {
                format!(
                    "{} em {}: nenhuma exigência definida para este evento.",
                    g.label(),
                    rules::show_date(on)
                )
            } else if d.allowed {
                format!(
                    "{} em {}: as exigências deste evento estão atendidas.{warnings}",
                    g.label(),
                    rules::show_date(on)
                )
            } else {
                format!(
                    "{} em {}: bloqueado por {}.{warnings}",
                    g.label(),
                    rules::show_date(on),
                    if d.blockers == 1 {
                        "1 exigência pendente".to_owned()
                    } else {
                        format!("{} exigências pendentes", d.blockers)
                    }
                )
            }
        }
        None => String::new(),
    };
    let pending = evaluated
        .iter()
        .filter_map(|e| {
            let o = data.obligations.iter().find(|o| o.id == e.obligation)?;
            let activity = Activity::parse(&o.activity)?;
            let (state, state_label, missing, satisfied_by, notice) = match &e.outcome {
                Outcome::Satisfied {
                    record,
                    designation,
                    notice,
                } => {
                    let by = record
                        .and_then(|r| data.records.iter().find(|x| x.id == r))
                        .map(record_label)
                        .or_else(|| {
                            designation
                                .and_then(|d| data.designations.iter().find(|x| x.id == d))
                                .map(|d| format!("Atuação de {}", d.professional_name))
                        })
                        .unwrap_or_default();
                    ("satisfied", "Atendida", vec![], by, notice.clone().unwrap_or_default())
                }
                Outcome::Excepted(_) => (
                    "excepted",
                    "Não se aplica, por exceção aprovada",
                    vec![],
                    String::new(),
                    String::new(),
                ),
                Outcome::Pending(gaps) => (
                    "pending",
                    if e.blocking { "Pendente" } else { "Pendente (aviso)" },
                    gaps.iter().map(|g| g.text(activity)).collect(),
                    String::new(),
                    String::new(),
                ),
            };
            let resolver = if state == "pending" {
                format!(
                    "Quem tem Gerir obrigações técnicas nesta referência{}. Para não aplicabilidade com fundamento, quem tem Aprovar exceção técnica decide{}.",
                    people(&managers, show_people),
                    people(&approvers, show_people)
                )
            } else {
                String::new()
            };
            Some(PendingRow {
                obligation_id: o.id.to_string(),
                requirement: Requirement::parse(&o.requirement)
                    .map(Requirement::label)
                    .unwrap_or_default()
                    .into(),
                activity: activity.label().into(),
                gate: Gate::parse(&o.gate).map(Gate::label).unwrap_or_default().into(),
                state: state.into(),
                state_label: state_label.into(),
                blocking: e.blocking,
                missing,
                satisfied_by,
                notice,
                resolver,
                origin: origin_text(o),
            })
        })
        .collect();
    let mut alerts = Vec::new();
    for r in data.records.iter().filter(|r| r.status == "active") {
        if let Some(until) = r.valid_until.as_deref().and_then(stored_date)
            && data.substitute_of(r.id).is_none()
            && let Some(text) = rules::expiry_text(&record_label(r), until, today)
        {
            alerts.push(text);
        }
    }
    for x in data
        .relations
        .iter()
        .filter(|x| x.relation == "substitutes")
    {
        let (Some(from), Some(to)) = (
            data.records.iter().find(|r| r.id == x.from_record),
            data.records.iter().find(|r| r.id == x.to_record),
        ) else {
            continue;
        };
        if let Some(on) = stored_date(&x.effective_on)
            && (on.as_naive_date() - today.as_naive_date())
                .num_days()
                .abs()
                <= rules::ALERT_DAYS
        {
            alerts.push(format!(
                "{} substitui {} a partir de {}. O registro anterior conserva número, profissional e período.",
                record_label(from),
                record_label(to),
                rules::show_date(on)
            ));
        }
    }
    for d in data.designations.iter() {
        if let Some(end) = d.ends_on.as_deref().and_then(stored_date)
            && end >= today
            && (end.as_naive_date() - today.as_naive_date()).num_days() <= rules::ALERT_DAYS
        {
            alerts.push(format!(
                "A atuação de {} em {} termina em {}. Para continuar, crie uma nova atuação.",
                d.professional_name,
                Activity::parse(&d.activity)
                    .map(|a| a.label().to_lowercase())
                    .unwrap_or_default(),
                rules::show_date(end)
            ));
        }
    }
    for e in data.exceptions.iter().filter(|e| e.status == "approved") {
        if let Some(until) = e.valid_until.as_deref().and_then(stored_date)
            && let Some(text) = rules::expiry_text("A exceção aprovada", until, today)
        {
            alerts.push(text.replace(
                "Envie o documento renovado ou registre a substituição.",
                "Depois disso a exigência volta a valer.",
            ));
        }
    }
    let author = |email: &str| {
        if show_people {
            email.to_owned()
        } else {
            "Equipe da referência".to_owned()
        }
    };
    let records = data
        .records
        .iter()
        .map(|r| {
            let kind = RecordKind::parse(&r.kind).unwrap_or(RecordKind::License);
            let status = RecordStatus::parse(&r.status).unwrap_or(RecordStatus::Active);
            let mut notes = Vec::new();
            if let Some((on, by)) = data.substitute_of(r.id) {
                let by = data
                    .records
                    .iter()
                    .find(|x| x.id == by)
                    .map(record_label)
                    .unwrap_or_default();
                notes.push(format!(
                    "Substituído por {by} a partir de {}.",
                    rules::show_date(on)
                ));
            }
            for x in data
                .relations
                .iter()
                .filter(|x| x.from_record == r.id || x.to_record == r.id)
                .filter(|x| x.relation != "substitutes" || x.from_record == r.id)
            {
                let other = if x.from_record == r.id {
                    x.to_record
                } else {
                    x.from_record
                };
                let other = data
                    .records
                    .iter()
                    .find(|o| o.id == other)
                    .map(record_label)
                    .unwrap_or_default();
                let relation = Relation::parse(&x.relation)
                    .map(Relation::label)
                    .unwrap_or_default();
                notes.push(format!(
                    "{relation}: {other}, a partir de {}. Motivo: {}",
                    show(&x.effective_on),
                    x.reason
                ));
            }
            if let Some(end) = &r.ended_on {
                notes.push(format!(
                    "Encerrado em {}. Motivo: {}",
                    show(end),
                    r.end_reason.clone().unwrap_or_default()
                ));
            }
            if let Some(reason) = &r.invalidated_reason {
                notes.push(format!(
                    "Invalidado; não comprova nenhuma exigência. Motivo: {reason}"
                ));
            }
            if kind == RecordKind::Cno {
                notes.push("Cadastro mantido pela Receita Federal. Este registro é dado de apoio e não substitui a inscrição.".into());
            }
            let checks = data
                .checks
                .iter()
                .filter(|c| c.record_id == r.id)
                .map(|c| {
                    format!(
                        "Consulta registrada por {} em {}: {}. Evidência: {}.{}",
                        author(&c.author_email),
                        show(&c.checked_on),
                        c.source,
                        c.evidence_label,
                        c.note
                            .as_deref()
                            .map(|n| format!(" {n}"))
                            .unwrap_or_default()
                    )
                })
                .collect();
            let professional = match &r.professional_name {
                Some(name) => format!(
                    "{name}, {}",
                    council_text(
                        r.professional_council.as_deref(),
                        r.professional_uf.as_deref(),
                        r.professional_registration.as_deref()
                    )
                ),
                None => String::new(),
            };
            RecordView {
                id: r.id.to_string(),
                kind,
                kind_label: kind.label().into(),
                number: r.number.clone(),
                council: council_text(r.council.as_deref(), r.council_uf.as_deref(), None),
                professional,
                issuer: r.issuer.clone().unwrap_or_default(),
                description: r.description.clone().unwrap_or_default(),
                activities: rules::activities_text(&activities_of(&r.activities)),
                amount: r
                    .amount
                    .as_deref()
                    .map(|a| format!("R$ {}", a.replace('.', ",")))
                    .unwrap_or_default(),
                registered_on: r.registered_on.as_deref().map(show).unwrap_or_default(),
                period: match &r.valid_until {
                    Some(u) => format!("{} a {}", show(&r.valid_from), show(u)),
                    None => format!("A partir de {}, sem data final", show(&r.valid_from)),
                },
                status,
                status_label: status.label().into(),
                notes,
                document: r
                    .document_label
                    .clone()
                    .unwrap_or_else(|| "Sem documento anexado".into()),
                checks,
                version: r.version,
                has_document: r.document_version_id.is_some(),
            }
        })
        .collect();
    let designations = data
        .designations
        .iter()
        .map(|d| DesignationView {
            id: d.id.to_string(),
            professional: d.professional_name.clone(),
            registration: council_text(
                d.professional_council.as_deref(),
                d.professional_uf.as_deref(),
                d.professional_registration.as_deref(),
            ),
            activity: Activity::parse(&d.activity)
                .map(Activity::label)
                .unwrap_or_default()
                .into(),
            position: d.position.clone().unwrap_or_default(),
            company: d.party_name.clone().unwrap_or_default(),
            period: match &d.ends_on {
                Some(e) => format!(
                    "{} a {}. Motivo do fim: {}",
                    show(&d.starts_on),
                    show(e),
                    d.end_reason.clone().unwrap_or_default()
                ),
                None => format!("A partir de {}", show(&d.starts_on)),
            },
            open: d.ends_on.is_none(),
            version: d.version,
            recorded_by: author(&d.author_email),
        })
        .collect();
    // ORC24: quem responde por cada atividade, separado de quem digitou.
    let report = data
        .designations
        .iter()
        .filter(|d| {
            d.ends_on
                .as_deref()
                .and_then(stored_date)
                .is_none_or(|e| e >= on)
                && stored_date(&d.starts_on).is_some_and(|s| s <= on)
        })
        .map(|d| {
            let activity = Activity::parse(&d.activity);
            let records: Vec<String> = data
                .records
                .iter()
                .filter(|r| {
                    r.professional_id == Some(d.professional_id)
                        && r.status != "invalidated"
                        && activity.is_some_and(|a| activities_of(&r.activities).contains(&a))
                })
                .map(record_label)
                .collect();
            ReportRow {
                activity: activity.map(Activity::label).unwrap_or_default().into(),
                professional: d.professional_name.clone(),
                registration: council_text(
                    d.professional_council.as_deref(),
                    d.professional_uf.as_deref(),
                    d.professional_registration.as_deref(),
                ),
                position: d.position.clone().unwrap_or_default(),
                company: d.party_name.clone().unwrap_or_default(),
                records: if records.is_empty() {
                    "Nenhum registro desta atividade".into()
                } else {
                    records.join(", ")
                },
                recorded_by: author(&d.author_email),
            }
        })
        .collect();
    let obligations = data
        .obligations
        .iter()
        .filter_map(|o| {
            Some(ObligationView {
                id: o.id.to_string(),
                version: o.version,
                label: obligation_label(o),
                requirement: Requirement::parse(&o.requirement)?,
                activity: Activity::parse(&o.activity)?,
                gate: Gate::parse(&o.gate)?,
                origin: origin_text(o),
                note: o.note.clone().unwrap_or_default(),
                active: o.active,
                retire_reason: o.retire_reason.clone().unwrap_or_default(),
            })
        })
        .collect();
    let exceptions = data
        .exceptions
        .iter()
        .filter_map(|e| {
            let status = ExceptionStatus::parse(&e.status)?;
            let o = data.obligations.iter().find(|o| o.id == e.obligation_id);
            let basis_kind = BasisKind::parse(&e.basis_kind)?;
            let mut basis = basis_kind.label().to_owned();
            if let Some(s) = e.basis_source_code.as_deref().and_then(rules::source) {
                basis.push_str(&format!(": {}, {}", s.issuer, s.act));
            }
            if let Some(l) = &e.basis_location {
                basis.push_str(&format!(", {l}"));
            }
            if let Some(d) = &e.basis_document_label {
                basis.push_str(&format!(". Documento: {d}"));
            }
            let decision = match (&e.decider_email, &e.decided_on) {
                (Some(by), Some(on)) => {
                    let who = if show_people {
                        by.clone()
                    } else {
                        "pessoa com o ato Aprovar exceção técnica".into()
                    };
                    let mut text = format!("{} por {who} em {on}.", status.label());
                    if let Some(n) = &e.decision_note {
                        text.push_str(&format!(" {n}"));
                    }
                    if let Some(r) = &e.revoke_reason {
                        text.push_str(&format!(" Revogada: {r}"));
                    }
                    text
                }
                _ => String::new(),
            };
            Some(ExceptionView {
                id: e.id.to_string(),
                version: e.version,
                obligation: o.map(obligation_label).unwrap_or_default(),
                basis,
                justification: e.justification.clone(),
                valid_until: e
                    .valid_until
                    .as_deref()
                    .map(show)
                    .unwrap_or_else(|| "Sem prazo".into()),
                status,
                status_label: status.label().into(),
                requested_by: author(&e.requester_email),
                decision,
                own: e.created_by == actor.id,
            })
        })
        .collect();
    // Listas de escolha só para quem grava; profissionais e empresas exigem também a
    // consulta aos cadastros (issue 11).
    let (professionals, parties, documents) = if can.manage {
        let professionals = if reach.registry {
            data.professionals
                .iter()
                .filter(|p| p.active && matches!(p.council.as_deref(), Some("crea" | "cau")))
                .map(|p| Choice {
                    value: p.id.to_string(),
                    label: format!(
                        "{}, {}",
                        p.name,
                        council_text(
                            p.council.as_deref(),
                            p.registration_uf.as_deref(),
                            p.registration.as_deref()
                        )
                    ),
                })
                .collect()
        } else {
            vec![]
        };
        let parties = if reach.registry {
            tx.portfolio_parties(tenant)
                .await?
                .into_iter()
                .map(|(id, name)| Choice {
                    value: id.to_string(),
                    label: name,
                })
                .collect()
        } else {
            vec![]
        };
        let documents = tx
            .technical_documents(tenant, scope.id)
            .await?
            .into_iter()
            .map(|d| Choice {
                value: d.version_id.to_string(),
                label: d.label,
            })
            .collect();
        (professionals, parties, documents)
    } else {
        (vec![], vec![], vec![])
    };
    Ok(TechnicalDetail {
        scope_id: scope.id.to_string(),
        scope_label: scope_label(scope),
        abilities: can,
        evaluated_on: on.to_string(),
        gate,
        gate_summary,
        pending,
        alerts,
        records,
        designations,
        obligations,
        exceptions,
        report,
        professionals,
        parties,
        documents,
    })
}

fn sources() -> Vec<SourceView> {
    rules::SOURCES
        .iter()
        .map(|s| SourceView {
            code: s.code.into(),
            label: format!("{}, {}", s.issuer, s.act),
            nature: s.nature.label().into(),
            location: s.location.into(),
            url: s.url.into(),
            verified: s.verified,
            legal_basis: s.nature == rules::SourceNature::LegalNorm,
            origin_source: s.nature != rules::SourceNature::SicopReference,
        })
        .collect()
}

async fn technical_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &TechnicalQuery,
) -> Result<TechnicalState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = TechnicalState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        scopes: vec![],
        detail: None,
        sources: sources(),
        ruleset: rules::RULESET.into(),
        today: String::new(),
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(state);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(summary(&org, &own)?);
    let reach = reach(tx, actor, tenant, &own).await?;
    state.today = tx.technical_today().await?;
    let today = stored_date(&state.today).ok_or_else(AuthError::unavailable)?;
    let scopes = tx.access_scopes(tenant).await?;
    state.scopes = scopes
        .iter()
        .filter(|s| reach.sees(s.id))
        .map(|s| Choice {
            value: s.id.to_string(),
            label: scope_label(s),
        })
        .collect();
    if let Some(target) = &query.scope {
        let target = id(target)?;
        if !reach.sees(target) {
            return Err(unavailable_scope());
        }
        let scope = scopes
            .iter()
            .find(|s| s.id == target)
            .ok_or_else(unavailable_scope)?;
        let on = match &query.on {
            Some(on) => {
                CivilDate::from_str(on).map_err(|_| invalid("Confira a data da avaliação."))?
            }
            None => today,
        };
        state.detail = Some(detail(tx, actor, &reach, scope, on, query.gate, today).await?);
    }
    Ok(state)
}

fn act(command: &TechnicalCommand) -> &'static str {
    match command {
        TechnicalCommand::CreateRecord { .. } => "technical.create_record",
        TechnicalCommand::AttachDocument { .. } => "technical.attach_document",
        TechnicalCommand::EndRecord { .. } => "technical.end_record",
        TechnicalCommand::InvalidateRecord { .. } => "technical.invalidate_record",
        TechnicalCommand::RecordCheck { .. } => "technical.record_check",
        TechnicalCommand::RelateRecords { .. } => "technical.relate_records",
        TechnicalCommand::Designate { .. } => "technical.designate",
        TechnicalCommand::EndDesignation { .. } => "technical.end_designation",
        TechnicalCommand::DefineObligation { .. } => "technical.define_obligation",
        TechnicalCommand::RetireObligation { .. } => "technical.retire_obligation",
        TechnicalCommand::RequestException { .. } => "technical.request_exception",
        TechnicalCommand::DecideException { .. } => "technical.decide_exception",
        TechnicalCommand::RevokeException { .. } => "technical.revoke_exception",
    }
}

/// O ato exigido, conferido antes da chave de operação: a repetição também depende do
/// direito de agora.
fn required(command: &TechnicalCommand, can: &TechnicalAbilities) -> Result<(), AuthError> {
    match command {
        TechnicalCommand::DecideException { .. } if !can.approve => Err(approve_denied()),
        TechnicalCommand::DecideException { .. } => Ok(()),
        TechnicalCommand::RevokeException { .. } if !(can.approve || can.manage) => {
            Err(manage_denied())
        }
        TechnicalCommand::RevokeException { .. } => Ok(()),
        _ if !can.manage => Err(manage_denied()),
        _ => Ok(()),
    }
}

/// Versão aceita de documento ativo da referência.
async fn offered_document(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    value: &str,
) -> Result<Option<Uuid>, AuthError> {
    let Some(version) = optional_id(value)? else {
        return Ok(None);
    };
    if !tx
        .technical_documents(tenant, scope)
        .await?
        .iter()
        .any(|d| d.version_id == version)
    {
        return Err(input(
            "Escolha um documento aceito desta referência, enviado na página de documentos.",
        ));
    }
    Ok(Some(version))
}

/// Profissional escolhido: só entre os oferecidos (cadastros visíveis), ativo.
async fn offered_professional(
    tx: &mut AuthTransaction,
    reach: &Reach,
    value: &str,
) -> Result<TechnicalProfessional, AuthError> {
    if !reach.registry {
        return Err(registry_denied());
    }
    let id = optional_id(value)?.ok_or_else(|| input("Escolha o profissional na lista."))?;
    tx.technical_professionals(reach.tenant)
        .await?
        .into_iter()
        .find(|p| p.id == id && p.active)
        .ok_or_else(|| input("Escolha um profissional ativo da lista de cadastros desta empresa."))
}

fn reason(value: &str, min: usize, message: &'static str) -> Result<String, AuthError> {
    rules::line(value, min, 500, message).map_err(rule)
}

fn file_reused() -> AuthError {
    conflict(
        "technical_document_reused",
        "Este arquivo já comprova outro registro com número diferente. Anexe o documento correspondente a este número. Nada foi gravado.".into(),
    )
}

async fn record_in_scope(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    value: &str,
) -> Result<StoredTechnicalRecord, AuthError> {
    let record = id(value)?;
    tx.technical_record_lock(tenant, record)
        .await?
        .filter(|r| r.scope_id == scope)
        .ok_or_else(|| {
            AuthError::new(
                AuthErrorKind::Forbidden,
                "technical_record_unavailable",
                "Registro técnico não encontrado nesta referência. Atualize a página. Nada foi gravado.",
            )
        })
}

impl AuthService {
    pub async fn technical_context(
        &self,
        token: &str,
        query: &TechnicalQuery,
    ) -> Result<TechnicalResponse, AuthError> {
        self.limit("technical-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = technical_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(TechnicalResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn technical_execute(
        &self,
        token: &str,
        command: TechnicalCommand,
        operation_key: Option<Uuid>,
        query: &TechnicalQuery,
    ) -> Result<TechnicalResponse, AuthError> {
        self.limit("technical-command", token, 120, 60).await?;
        check_query(query)?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
            return Err(context_changed());
        }
        // Atos técnicos travam a empresa em modo compartilhado: a retirada de vínculo
        // confirmada antes prevalece.
        membership_before_lock(&mut tx, &actor, tenant).await?;
        if !tx.org_lock_shared(tenant).await? {
            return Err(denied());
        }
        let own = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        let scope_id = id(command.scope_id())?;
        // Mesma resposta para referência inexistente, de outra empresa ou fora do acesso.
        if !reach.sees(scope_id) {
            return Err(unavailable_scope());
        }
        let scope = tx
            .access_scopes(tenant)
            .await?
            .into_iter()
            .find(|s| s.id == scope_id)
            .ok_or_else(unavailable_scope)?;
        let can = abilities(&mut tx, &reach, &actor, scope_id).await?;
        required(&command, &can)?;
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        let query = TechnicalQuery {
            scope: Some(scope_id.to_string()),
            ..query.clone()
        };
        if let protection::Operation::Replay(result) = &operation {
            // A autorização já foi revalidada acima com o acesso de agora.
            let state = technical_state(&mut tx, &actor, &query).await?;
            tx.commit().await?;
            return Ok(TechnicalResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
            });
        }
        let (message, subject) = self
            .technical_apply(&mut tx, &actor, &reach, &scope, &command)
            .await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: Some(scope_id),
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            Some(scope_id),
            Some("technical"),
            subject.or(Some(scope_id)),
        )
        .await?;
        let state = technical_state(&mut tx, &actor, &query).await?;
        tx.commit().await?;
        Ok(TechnicalResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }

    async fn technical_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        reach: &Reach,
        scope: &StoredScope,
        command: &TechnicalCommand,
    ) -> Result<(String, Option<Uuid>), AuthError> {
        let tenant = reach.tenant;
        let today = stored_date(&tx.technical_today().await?).ok_or_else(AuthError::unavailable)?;
        let audit = |action: &'static str, entity: &'static str, subject: Uuid| {
            AuditDraft::new(action, entity, Some(subject))
                .scope(Some(scope.id))
                .after("regras", rules::RULESET)
        };
        match command {
            TechnicalCommand::CreateRecord { record: i, .. } => {
                let kind = i.kind.ok_or_else(|| input("Escolha o tipo do registro."))?;
                let number = rules::record_number(&i.number).map_err(rule)?;
                let mut activities: Vec<Activity> = i.activities.clone();
                activities.sort();
                activities.dedup();
                if activities.is_empty() || activities.len() != i.activities.len() {
                    return Err(rule(TechnicalError::Activities));
                }
                let valid_from =
                    parse_date(&i.valid_from, "Informe a data de início da vigência.")?;
                let valid_until =
                    optional_date(&i.valid_until, "Confira a data final da vigência.")?;
                rules::period(valid_from, valid_until).map_err(rule)?;
                let registered_on = optional_date(&i.registered_on, "Confira a data de registro.")?;
                if kind.professional() && registered_on.is_none() {
                    return Err(input(
                        "Informe a data de registro que consta na ART ou no RRT. Ela permite conferir se o registro foi feito antes do início da atividade.",
                    ));
                }
                if registered_on.is_some_and(|d| d > today) {
                    return Err(input(
                        "A data de registro não pode ser futura. Informe a data que consta no documento.",
                    ));
                }
                let (council, council_uf, professional) = if kind.professional() {
                    let p = offered_professional(tx, reach, &i.professional_id).await?;
                    rules::council_matches(kind, p.council.as_deref().and_then(Council::parse))
                        .map_err(rule)?;
                    let uf = i.council_uf.trim().to_uppercase();
                    if !UFS.contains(&uf.as_str()) {
                        return Err(rule(TechnicalError::CouncilUf));
                    }
                    (
                        kind.council().map(|c| c.as_str().to_owned()),
                        Some(uf),
                        Some(p.id),
                    )
                } else {
                    if !i.professional_id.trim().is_empty() || !i.council_uf.trim().is_empty() {
                        return Err(input("Profissional e conselho só se aplicam a ART e RRT."));
                    }
                    (None, None, None)
                };
                let issuer = match kind {
                    RecordKind::License | RecordKind::Insurance | RecordKind::Guarantee => Some(
                        rules::line(
                            &i.issuer,
                            2,
                            160,
                            "Informe o emissor (órgão, seguradora ou garantidor) com 2 a 160 caracteres.",
                        )
                        .map_err(rule)?,
                    ),
                    _ => optional_text(&i.issuer, 2, 160, "Confira o emissor: 2 a 160 caracteres.")?,
                };
                let description = optional_text(
                    &i.description,
                    2,
                    500,
                    "Confira o objeto ou a descrição: até 500 caracteres.",
                )?;
                let amount = if i.amount.trim().is_empty() {
                    None
                } else {
                    if !kind.amount() {
                        return Err(rule(TechnicalError::AmountKind));
                    }
                    let value = ExactDecimal::from_str(&i.amount.trim().replace(',', "."))
                        .map_err(|_| rule(TechnicalError::Amount))?;
                    if value.is_negative() || value.scale() > 2 {
                        return Err(rule(TechnicalError::Amount));
                    }
                    Some(
                        value
                            .fixed_text(2)
                            .map_err(|_| rule(TechnicalError::Amount))?,
                    )
                };
                let document =
                    offered_document(tx, tenant, scope.id, &i.document_version_id).await?;
                if let Some(v) = document {
                    tx.technical_file_lock(tenant, v).await?;
                    if tx
                        .technical_file_reused(tenant, v, &number.normalized)
                        .await?
                    {
                        return Err(file_reused());
                    }
                }
                let fields = TechnicalRecordFields {
                    kind: kind.as_str().into(),
                    number: number.shown.clone(),
                    number_normalized: number.normalized.clone(),
                    council,
                    council_uf,
                    professional_id: professional,
                    issuer,
                    description,
                    activities: activities.iter().map(|a| a.as_str().to_owned()).collect(),
                    amount,
                    registered_on: registered_on.map(|d| d.to_string()),
                    valid_from: valid_from.to_string(),
                    valid_until: valid_until.map(|d| d.to_string()),
                    document_version_id: document,
                    ruleset_version: rules::RULESET.into(),
                };
                let new_id = Uuid::new_v4();
                match tx
                    .technical_record_insert(tenant, new_id, scope.id, &fields, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Duplicate => {
                        return Err(conflict(
                            "technical_duplicate",
                            format!(
                                "Já existe {} com o número {}{} nesta empresa. Abra o registro existente ou confira o número. Nada foi gravado.",
                                kind.label(),
                                number.shown,
                                if kind.professional() {
                                    " no mesmo conselho e UF"
                                } else if matches!(
                                    kind,
                                    RecordKind::License
                                        | RecordKind::Insurance
                                        | RecordKind::Guarantee
                                ) {
                                    " do mesmo emissor"
                                } else {
                                    ""
                                }
                            ),
                        ));
                    }
                    Saved::Stale => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_record_created", "technical_record", new_id)
                        .versions(None, 1)
                        .after("tipo", kind.label())
                        .after("numero", number.shown.as_str())
                        .after("atividades", rules::activities_text(&activities))
                        .after("documento_anexado", document.is_some()),
                )
                .await?;
                if let Some(until) = valid_until {
                    inbox::record_expires(
                        tx,
                        tenant,
                        scope.id,
                        new_id,
                        &until.to_string(),
                        actor.id,
                    )
                    .await?;
                }
                Ok((
                    format!(
                        "Registro gravado: {} {}. {}Anexar o arquivo não é consulta ao conselho; registre a consulta quando ela for feita.",
                        kind.label(),
                        number.shown,
                        if document.is_none() {
                            "O registro só comprova exigências depois que o documento for anexado. "
                        } else {
                            ""
                        }
                    ),
                    Some(new_id),
                ))
            }
            TechnicalCommand::AttachDocument {
                record_id,
                expected_version,
                document_version_id,
                ..
            } => {
                let r = record_in_scope(tx, tenant, scope.id, record_id).await?;
                if r.version != *expected_version {
                    return Err(version_conflict());
                }
                if r.status != "active" || r.document_version_id.is_some() {
                    return Err(state_error(
                        "O documento só é vinculado uma vez, a registro em vigor. Para trocar o arquivo, invalide o registro e cadastre outro. Nada foi gravado.",
                    ));
                }
                let document = offered_document(tx, tenant, scope.id, document_version_id)
                    .await?
                    .ok_or_else(|| input("Escolha o documento."))?;
                tx.technical_file_lock(tenant, document).await?;
                if tx
                    .technical_file_reused(tenant, document, &r.number_normalized)
                    .await?
                {
                    return Err(file_reused());
                }
                match tx
                    .technical_record_attach(tenant, r.id, r.version, document, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_record_document", "technical_record", r.id)
                        .versions(Some(r.version), r.version + 1)
                        .after("numero", r.number.as_str()),
                )
                .await?;
                Ok((
                    format!(
                        "Documento vinculado a {}. O registro passa a comprovar as exigências da atividade que cobre.",
                        record_label(&r)
                    ),
                    Some(r.id),
                ))
            }
            TechnicalCommand::EndRecord {
                record_id,
                expected_version,
                ended_on,
                reason: why,
                ..
            } => {
                let r = record_in_scope(tx, tenant, scope.id, record_id).await?;
                if r.version != *expected_version {
                    return Err(version_conflict());
                }
                if r.status != "active" {
                    return Err(state_error(
                        "Só um registro em vigor pode ser encerrado. Nada foi gravado.",
                    ));
                }
                let end = parse_date(ended_on, "Informe a data de encerramento.")?;
                let from = stored_date(&r.valid_from).ok_or_else(AuthError::unavailable)?;
                if end < today || end < from {
                    return Err(input(
                        "O encerramento vale a partir de hoje e não antes do início do registro: eventos passados continuam com o registro que valia. Para registro com dados errados, use Invalidar.",
                    ));
                }
                let why = reason(
                    why,
                    5,
                    "Informe o motivo do encerramento com 5 a 500 caracteres.",
                )?;
                match tx
                    .technical_record_end(tenant, r.id, r.version, &end.to_string(), &why, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_record_ended", "technical_record", r.id)
                        .versions(Some(r.version), r.version + 1)
                        .reason(&why)
                        .after("encerrado_em", end.to_string()),
                )
                .await?;
                inbox::record_closed(tx, tenant, r.id, actor.id).await?;
                Ok((
                    format!(
                        "{} encerrado em {}. Os dados e a vigência anterior continuam guardados.",
                        record_label(&r),
                        rules::show_date(end)
                    ),
                    Some(r.id),
                ))
            }
            TechnicalCommand::InvalidateRecord {
                record_id,
                expected_version,
                reason: why,
                ..
            } => {
                let r = record_in_scope(tx, tenant, scope.id, record_id).await?;
                if r.version != *expected_version {
                    return Err(version_conflict());
                }
                if r.status == "invalidated" {
                    return Err(state_error(
                        "Este registro já está invalidado. Nada foi gravado.",
                    ));
                }
                let why = reason(
                    why,
                    20,
                    "Explique a invalidação com 20 a 500 caracteres: o que está errado no registro.",
                )?;
                match tx
                    .technical_record_invalidate(tenant, r.id, r.version, &why, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_record_invalidated", "technical_record", r.id)
                        .versions(Some(r.version), r.version + 1)
                        .reason(&why)
                        .after("numero", r.number.as_str()),
                )
                .await?;
                inbox::record_closed(tx, tenant, r.id, actor.id).await?;
                Ok((
                    format!(
                        "{} invalidado. Ele deixa de comprovar exigências e as pendências reabrem; o histórico do que foi gravado continua disponível.",
                        record_label(&r)
                    ),
                    Some(r.id),
                ))
            }
            TechnicalCommand::RecordCheck {
                record_id,
                checked_on,
                source,
                evidence_version_id,
                note,
                ..
            } => {
                let r = record_in_scope(tx, tenant, scope.id, record_id).await?;
                let on = parse_date(checked_on, "Informe a data da consulta.")?;
                if on > today {
                    return Err(input("A data da consulta não pode ser futura."));
                }
                let source = rules::line(
                    source,
                    3,
                    200,
                    "Informe onde a consulta foi feita (por exemplo, o serviço de consulta do conselho), com 3 a 200 caracteres.",
                )
                .map_err(rule)?;
                let evidence = offered_document(tx, tenant, scope.id, evidence_version_id)
                    .await?
                    .ok_or_else(|| {
                        input("Anexe a evidência da consulta na página de documentos e escolha-a aqui.")
                    })?;
                let note =
                    optional_text(note, 2, 500, "Confira a observação: até 500 caracteres.")?;
                tx.technical_check_insert(
                    tenant,
                    r.id,
                    &on.to_string(),
                    &source,
                    evidence,
                    note.as_deref(),
                    actor.id,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_record_checked", "technical_record", r.id)
                        .after("consultado_em", on.to_string())
                        .after("fonte", source.as_str()),
                )
                .await?;
                Ok((
                    format!(
                        "Consulta registrada para {}. O registro mostra quem consultou, quando e onde; o sistema não autentica o documento.",
                        record_label(&r)
                    ),
                    Some(r.id),
                ))
            }
            TechnicalCommand::RelateRecords {
                from_record,
                to_record,
                relation,
                effective_on,
                reason: why,
                ..
            } => {
                // Trava os dois registros na ordem do identificador: duas ligações cruzadas
                // ao mesmo tempo esperam uma pela outra em vez de travar o banco (M-1).
                let (from_id, to_id) = (id(from_record)?, id(to_record)?);
                if from_id == to_id {
                    return Err(input("Escolha dois registros diferentes."));
                }
                let (first, second) = if from_id < to_id {
                    (from_record, to_record)
                } else {
                    (to_record, from_record)
                };
                let first = record_in_scope(tx, tenant, scope.id, first).await?;
                let second = record_in_scope(tx, tenant, scope.id, second).await?;
                let (from, to) = if first.id == from_id {
                    (first, second)
                } else {
                    (second, first)
                };
                if *relation == Relation::Substitutes
                    && tx
                        .technical_relations(tenant, scope.id)
                        .await?
                        .iter()
                        .any(|x| {
                            x.relation == "substitutes"
                                && ((x.from_record == to.id && x.to_record == from.id)
                                    || x.to_record == to.id)
                        })
                {
                    return Err(conflict(
                        "technical_duplicate",
                        "Este registro já foi substituído, ou o outro registro já o substitui. Atualize a página e confira as ligações. Nada foi gravado.".into(),
                    ));
                }
                if from.status != "active" || to.status == "invalidated" {
                    return Err(state_error(
                        "A ligação usa um registro em vigor e outro que não esteja invalidado. Nada foi gravado.",
                    ));
                }
                let on = parse_date(effective_on, "Informe a data de efeito.")?;
                let why = reason(why, 10, "Informe o motivo com 10 a 500 caracteres.")?;
                if *relation == Relation::Substitutes {
                    let to_from = stored_date(&to.valid_from).ok_or_else(AuthError::unavailable)?;
                    let from_from =
                        stored_date(&from.valid_from).ok_or_else(AuthError::unavailable)?;
                    let to_until = to.valid_until.as_deref().and_then(stored_date);
                    if from.kind != to.kind
                        || on < to_from
                        || on < from_from
                        || to_until.is_some_and(|u| {
                            on > u
                                .as_naive_date()
                                .succ_opt()
                                .and_then(|n| CivilDate::from_naive_date(n).ok())
                                .unwrap_or(u)
                        })
                    {
                        return Err(input(
                            "A substituição liga registros do mesmo tipo, a partir de uma data dentro do período do registro substituído e do novo.",
                        ));
                    }
                }
                match tx
                    .technical_relation_insert(
                        tenant,
                        scope.id,
                        from.id,
                        to.id,
                        relation.as_str(),
                        &on.to_string(),
                        &why,
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    _ => {
                        return Err(conflict(
                            "technical_duplicate",
                            "Esta ligação já existe, ou o registro já foi substituído por outro. Atualize a página e confira. Nada foi gravado.".into(),
                        ));
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_records_related", "technical_record", from.id)
                        .reason(&why)
                        .after("ligacao", relation.label())
                        .after("registro_ligado", record_label(&to))
                        .after("a_partir_de", on.to_string()),
                )
                .await?;
                if *relation == Relation::Substitutes {
                    inbox::record_closed(tx, tenant, to.id, actor.id).await?;
                }
                Ok((
                    if *relation == Relation::Substitutes {
                        format!(
                            "{} substitui {} a partir de {}. O registro anterior conserva número, profissional e período e continua valendo para datas anteriores.",
                            record_label(&from),
                            record_label(&to),
                            rules::show_date(on)
                        )
                    } else {
                        format!(
                            "Ligação registrada: {} entre {} e {}.",
                            relation.label(),
                            record_label(&from),
                            record_label(&to)
                        )
                    },
                    Some(from.id),
                ))
            }
            TechnicalCommand::Designate { designation: d, .. } => {
                let p = offered_professional(tx, reach, &d.professional_id).await?;
                let activity = d
                    .activity
                    .ok_or_else(|| input("Escolha a atividade da atuação."))?;
                let position =
                    optional_text(&d.position, 2, 120, "Confira o cargo: 2 a 120 caracteres.")?;
                let party = optional_id(&d.party_id)?;
                if let Some(party) = party
                    && !tx
                        .portfolio_parties(tenant)
                        .await?
                        .iter()
                        .any(|(id, _)| *id == party)
                {
                    return Err(input("Escolha a empresa na lista de cadastros."));
                }
                let starts = parse_date(&d.starts_on, "Informe o início da atuação.")?;
                let (saved, designation_id) = tx
                    .technical_designation_insert(
                        tenant,
                        scope.id,
                        p.id,
                        activity.as_str(),
                        position.as_deref(),
                        party,
                        &starts.to_string(),
                        actor.id,
                    )
                    .await?;
                match saved {
                    Saved::Done => {}
                    _ => {
                        return Err(conflict(
                            "technical_duplicate",
                            format!(
                                "{} já tem atuação aberta em {} nesta referência. Encerre a atuação atual antes de criar outra. Nada foi gravado.",
                                p.name,
                                activity.label().to_lowercase()
                            ),
                        ));
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit(
                        "technical_designation_created",
                        "technical_designation",
                        designation_id,
                    )
                    .after("profissional", p.name.as_str())
                    .after("atividade", activity.label())
                    .after("inicio", starts.to_string()),
                )
                .await?;
                Ok((
                    format!(
                        "Atuação de {} em {} a partir de {}. Quem digitou não aparece como responsável técnico.",
                        p.name,
                        activity.label().to_lowercase(),
                        rules::show_date(starts)
                    ),
                    Some(designation_id),
                ))
            }
            TechnicalCommand::EndDesignation {
                designation_id,
                expected_version,
                ends_on,
                reason: why,
                ..
            } => {
                let target = id(designation_id)?;
                let d = tx
                    .technical_designations(tenant, scope.id)
                    .await?
                    .into_iter()
                    .find(|d| d.id == target)
                    .ok_or_else(|| {
                        input("Atuação não encontrada nesta referência. Atualize a página.")
                    })?;
                if d.version != *expected_version {
                    return Err(version_conflict());
                }
                if d.ends_on.is_some() {
                    return Err(state_error(
                        "Esta atuação já foi encerrada e não reabre. Para voltar a atuar, crie outra. Nada foi gravado.",
                    ));
                }
                let end = parse_date(ends_on, "Informe o fim da atuação.")?;
                let starts = stored_date(&d.starts_on).ok_or_else(AuthError::unavailable)?;
                if end < today || end < starts {
                    return Err(input(
                        "O fim da atuação vale a partir de hoje e não antes do início: eventos passados continuam com a atuação que valia.",
                    ));
                }
                let why = reason(why, 5, "Informe o motivo do fim com 5 a 500 caracteres.")?;
                match tx
                    .technical_designation_end(
                        tenant,
                        scope.id,
                        d.id,
                        d.version,
                        &end.to_string(),
                        &why,
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_designation_ended", "technical_designation", d.id)
                        .versions(Some(d.version), d.version + 1)
                        .reason(&why)
                        .after("fim", end.to_string()),
                )
                .await?;
                Ok((
                    format!(
                        "A atuação de {} termina em {}. Depois dessa data, o profissional só compõe eventos com nova atuação.",
                        d.professional_name,
                        rules::show_date(end)
                    ),
                    None,
                ))
            }
            TechnicalCommand::DefineObligation { obligation: o, .. } => {
                let requirement = o
                    .requirement
                    .ok_or_else(|| input("Escolha o que é exigido."))?;
                let activity = o.activity.ok_or_else(|| input("Escolha a atividade."))?;
                let gate = o
                    .gate
                    .ok_or_else(|| input("Escolha o evento em que é exigido."))?;
                let origin = o
                    .origin
                    .ok_or_else(|| input("Escolha a origem da exigência."))?;
                let source = match o.source_code.trim() {
                    "" => None,
                    code => Some(
                        rules::source(code).ok_or_else(|| input("Escolha a fonte no catálogo."))?,
                    ),
                };
                if origin == Origin::LegalReference && source.is_none() {
                    return Err(input(
                        "Para exigência por norma, escolha a fonte no catálogo.",
                    ));
                }
                if let Some(s) = source
                    && !rules::origin_accepts(origin, s)
                {
                    return Err(rule(TechnicalError::SourceNature));
                }
                let location = rules::line(
                    &o.source_location,
                    3,
                    200,
                    "Informe o artigo, a cláusula ou a regra interna que fundamenta a exigência, com 3 a 200 caracteres.",
                )
                .map_err(rule)?;
                let note =
                    optional_text(&o.note, 2, 500, "Confira a observação: até 500 caracteres.")?;
                let fields = ObligationFields {
                    requirement: requirement.as_str().into(),
                    activity: activity.as_str().into(),
                    gate: gate.as_str().into(),
                    origin: origin.as_str().into(),
                    source_code: source.map(|s| s.code.to_owned()),
                    source_location: location,
                    note,
                    ruleset_version: rules::RULESET.into(),
                };
                let (saved, new_id) = tx
                    .technical_obligation_insert(tenant, scope.id, &fields, actor.id)
                    .await?;
                match saved {
                    Saved::Done => {}
                    _ => {
                        return Err(conflict(
                            "technical_duplicate",
                            "Esta exigência já está definida para a atividade e o evento nesta referência. Nada foi gravado.".into(),
                        ));
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit(
                        "technical_obligation_defined",
                        "technical_obligation",
                        new_id,
                    )
                    .versions(None, 1)
                    .after("exigencia", requirement.label())
                    .after("atividade", activity.label())
                    .after("evento", gate.label())
                    .after("origem", origin.label()),
                )
                .await?;
                Ok((
                    format!(
                        "Exigência definida: {} de {}, conferida em {}.",
                        requirement.label(),
                        activity.label().to_lowercase(),
                        gate.label().to_lowercase()
                    ),
                    Some(new_id),
                ))
            }
            TechnicalCommand::RetireObligation {
                obligation_id,
                expected_version,
                reason: why,
                ..
            } => {
                let target = id(obligation_id)?;
                let o = tx
                    .technical_obligations(tenant, scope.id)
                    .await?
                    .into_iter()
                    .find(|o| o.id == target)
                    .ok_or_else(|| {
                        input("Exigência não encontrada nesta referência. Atualize a página.")
                    })?;
                if o.version != *expected_version {
                    return Err(version_conflict());
                }
                if !o.active {
                    return Err(state_error(
                        "Esta exigência já foi retirada. Nada foi gravado.",
                    ));
                }
                // Revisão 014, I-1 (decisão 0011, T14): motivo com conteúdo para toda
                // retirada; norma e contrato passam pelo caminho da exceção.
                let why = reason(
                    why,
                    40,
                    "Explique a retirada com 40 a 500 caracteres: por que a exigência deixa de valer nesta referência. Nada foi gravado.",
                )?;
                rules::justification(&why).map_err(|_| {
                    input(
                        "O motivo da retirada precisa dizer por que a exigência deixa de valer, não só uma frase genérica como \"não se aplica\". Nada foi gravado.",
                    )
                })?;
                let origin = Origin::parse(&o.origin).ok_or_else(AuthError::unavailable)?;
                let exceptions = tx.technical_exceptions(tenant, scope.id).await?;
                let basis = match origin {
                    Origin::LegalReference | Origin::Contract => {
                        let linked = access::delegation_linked(
                            tx,
                            tenant,
                            scope.id,
                            vec![actor.id],
                            &[
                                AccessAction::ManageTechnical,
                                AccessAction::ApproveTechnicalException,
                            ],
                        )
                        .await?;
                        let found = exceptions.iter().find(|e| {
                            e.obligation_id == o.id
                                && e.obligation_version == o.version
                                && e.status == "approved"
                                && e.valid_until.is_none()
                                && e.basis_kind != "private_exception"
                                && e.decided_by.is_some_and(|d| !linked.contains(&d))
                        });
                        let Some(found) = found else {
                            return Err(conflict(
                                "technical_retire_basis",
                                "Exigência de norma ou de contrato só é retirada depois de uma exceção aprovada, sem prazo, com fundamento na norma ou no contrato, decidida por outra pessoa com Aprovar exceção técnica que não seja você nem esteja ligada a você por delegação. Peça a exceção nesta página; até a decisão, a exigência continua valendo. Nada foi gravado.".into(),
                            ));
                        };
                        Some(found.id)
                    }
                    Origin::InternalPolicy => {
                        if exceptions.iter().any(|e| {
                            e.obligation_id == o.id
                                && e.status == "requested"
                                && e.created_by == actor.id
                        }) {
                            return Err(conflict(
                                "technical_retire_basis",
                                "Você tem um pedido de exceção aberto para esta exigência e não pode retirá-la enquanto ele aguarda decisão. Aguarde a decisão de outra pessoa, ou peça a outra pessoa com Gerir obrigações técnicas que avalie a retirada. Nada foi gravado.".into(),
                            ));
                        }
                        None
                    }
                };
                match tx
                    .technical_obligation_retire(tenant, scope.id, o.id, o.version, &why, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_obligation_retired", "technical_obligation", o.id)
                        .versions(Some(o.version), o.version + 1)
                        .reason(&why)
                        .after("origem", origin.label())
                        .after("excecao", basis.map(|b| b.to_string()).unwrap_or_default()),
                )
                .await?;
                Ok((
                    "Exigência retirada. Ela fica guardada com o motivo e deixa de ser conferida nos próximos eventos; pedidos de exceção abertos para ela ficam sem efeito.".into(),
                    Some(o.id),
                ))
            }
            TechnicalCommand::RequestException { exception: e, .. } => {
                let target = id(&e.obligation_id)?;
                let o = tx
                    .technical_obligations(tenant, scope.id)
                    .await?
                    .into_iter()
                    .find(|o| o.id == target && o.active)
                    .ok_or_else(|| input("Escolha uma exigência ativa desta referência."))?;
                if o.version != e.obligation_version {
                    return Err(version_conflict());
                }
                let kind = e
                    .basis_kind
                    .ok_or_else(|| input("Escolha o tipo de fundamento."))?;
                let document =
                    offered_document(tx, tenant, scope.id, &e.basis_document_version_id).await?;
                rules::validate_basis(&rules::Basis {
                    kind,
                    source_code: Some(e.basis_source_code.trim()),
                    location: &e.basis_location,
                    document: document.is_some(),
                })
                .map_err(rule)?;
                let justification = rules::justification(&e.justification).map_err(rule)?;
                let until = optional_date(&e.valid_until, "Confira o prazo da exceção.")?;
                if until.is_some_and(|u| u < today) {
                    return Err(input("O prazo da exceção não pode ser anterior a hoje."));
                }
                let fields = ExceptionFields {
                    obligation_id: o.id,
                    obligation_version: o.version,
                    basis_kind: kind.as_str().into(),
                    basis_source_code: Some(e.basis_source_code.trim().to_owned())
                        .filter(|c| !c.is_empty()),
                    basis_location: Some(e.basis_location.trim().to_owned())
                        .filter(|c| !c.is_empty()),
                    basis_document_version_id: document,
                    justification,
                    valid_until: until.map(|d| d.to_string()),
                    ruleset_version: rules::RULESET.into(),
                };
                let (saved, new_id) = tx
                    .technical_exception_insert(tenant, scope.id, &fields, actor.id)
                    .await?;
                match saved {
                    Saved::Done => {}
                    _ => {
                        return Err(conflict(
                            "technical_duplicate",
                            "Já existe pedido ou exceção em vigor para esta exigência. Aguarde a decisão ou peça a revogação. Nada foi gravado.".into(),
                        ));
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit(
                        "technical_exception_requested",
                        "technical_exception",
                        new_id,
                    )
                    .versions(None, 1)
                    .after("exigencia", obligation_label(&o))
                    .after("fundamento", kind.label()),
                )
                .await?;
                let deciders =
                    inbox::exception_requested(tx, tenant, scope.id, new_id, actor.id).await?;
                Ok((
                    if deciders == 0 {
                        "Pedido de exceção gravado, mas ninguém pode decidir agora: nenhuma outra pessoa sem ligação com você tem o ato Aprovar exceção técnica nesta referência. Peça ao administrador esse vínculo para alguém; até a decisão a exigência continua pendente."
                    } else {
                        "Pedido de exceção gravado. Outra pessoa, com o ato Aprovar exceção técnica nesta referência, decide; até lá a exigência continua pendente."
                    }
                    .into(),
                    Some(new_id),
                ))
            }
            TechnicalCommand::DecideException {
                exception_id,
                expected_version,
                approve,
                note,
                ..
            } => {
                let target = id(exception_id)?;
                let e = tx
                    .technical_exception_lock(tenant, scope.id, target)
                    .await?
                    .ok_or_else(|| {
                        input(
                            "Pedido de exceção não encontrado nesta referência. Atualize a página.",
                        )
                    })?;
                if e.version != *expected_version {
                    return Err(version_conflict());
                }
                if e.status != "requested" {
                    return Err(state_error(
                        "Este pedido já foi decidido. Atualize a página para ver a decisão. Nada foi gravado.",
                    ));
                }
                if !tx
                    .technical_obligations(tenant, scope.id)
                    .await?
                    .iter()
                    .any(|o| {
                        o.id == e.obligation_id && o.version == e.obligation_version && o.active
                    })
                {
                    return Err(state_error(
                        "A exigência foi retirada ou mudou depois do pedido. O pedido não pode mais ser decidido; peça outro, se ainda for preciso. Nada foi gravado.",
                    ));
                }
                let note = optional_text(
                    note,
                    3,
                    500,
                    "Confira a observação da decisão: 3 a 500 caracteres.",
                )?;
                if !approve && note.is_none() {
                    return Err(input("Explique o motivo da recusa."));
                }
                let now = tx.now().await?;
                let grant = match access::decision_grant(
                    tx,
                    tenant,
                    actor.id,
                    scope.id,
                    AccessAction::ApproveTechnicalException,
                    (e.id, e.version),
                    e.created_by,
                    vec![e.created_by],
                    &[
                        AccessAction::ManageTechnical,
                        AccessAction::ApproveTechnicalException,
                    ],
                    now,
                )
                .await?
                {
                    access::Decision::Granted(g) => g,
                    access::Decision::Conflict => {
                        return Err(forbidden(
                            "conflict_of_interest",
                            "Quem pediu a exceção não a decide, nem quem concedeu a essa pessoa ou recebeu dela, por delegação, o ato Gerir obrigações técnicas ou Aprovar exceção técnica. Peça a outra pessoa com Aprovar exceção técnica nesta referência. Nada foi gravado.",
                        ));
                    }
                    access::Decision::Denied => return Err(approve_denied()),
                };
                match tx
                    .technical_exception_decide(
                        tenant,
                        scope.id,
                        e.id,
                        e.version,
                        *approve,
                        note.as_deref(),
                        grant,
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                let sequence = protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit(
                        if *approve {
                            "technical_exception_approved"
                        } else {
                            "technical_exception_rejected"
                        },
                        "technical_exception",
                        e.id,
                    )
                    .versions(Some(e.version), e.version + 1)
                    .reason(note.as_deref().unwrap_or_default()),
                )
                .await?;
                protection::notify(
                    tx,
                    tenant,
                    e.created_by,
                    "technical_exception_decided",
                    sequence,
                )
                .await?;
                inbox::exception_decided(tx, tenant, e.id, actor.id).await?;
                Ok((
                    if *approve {
                        "Exceção aprovada. A exigência fica identificada como não aplicável, com o fundamento e a decisão registrados."
                    } else {
                        "Exceção recusada. A exigência continua pendente."
                    }
                    .into(),
                    Some(e.id),
                ))
            }
            TechnicalCommand::RevokeException {
                exception_id,
                expected_version,
                reason: why,
                ..
            } => {
                let target = id(exception_id)?;
                let e = tx
                    .technical_exception_lock(tenant, scope.id, target)
                    .await?
                    .ok_or_else(|| {
                        input("Exceção não encontrada nesta referência. Atualize a página.")
                    })?;
                if e.version != *expected_version {
                    return Err(version_conflict());
                }
                if e.status != "approved" {
                    return Err(state_error(
                        "Só uma exceção aprovada pode ser revogada. Nada foi gravado.",
                    ));
                }
                if tx
                    .technical_obligations(tenant, scope.id)
                    .await?
                    .iter()
                    .any(|o| {
                        o.id == e.obligation_id
                            && !o.active
                            && matches!(
                                Origin::parse(&o.origin),
                                Some(Origin::LegalReference | Origin::Contract)
                            )
                    })
                {
                    return Err(state_error(
                        "Esta exceção fundamentou a retirada da exigência e não é revogada. Para voltar a exigir, defina a exigência de novo. Nada foi gravado.",
                    ));
                }
                let why = reason(
                    why,
                    5,
                    "Informe o motivo da revogação com 5 a 500 caracteres.",
                )?;
                match tx
                    .technical_exception_revoke(tenant, scope.id, e.id, e.version, &why, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(version_conflict()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("technical_exception_revoked", "technical_exception", e.id)
                        .versions(Some(e.version), e.version + 1)
                        .reason(&why),
                )
                .await?;
                Ok((
                    "Exceção revogada. A exigência volta a valer para datas a partir de hoje; as datas anteriores continuam com a exceção que valia.".into(),
                    Some(e.id),
                ))
            }
        }
    }
}

/// Exigência técnica de um evento do orçamento, para a conferência e a aprovação
/// (issue 21; ORC25; decisão 0011, T7: o evento grava o resultado junto do ato).
pub(super) struct GateItem {
    pub obligation: Uuid,
    pub version: i64,
    pub label: String,
    /// Exigida neste evento; as do evento seguinte vêm como aviso.
    pub blocking: bool,
    pub state: &'static str,
    pub missing: Vec<String>,
    pub satisfied_by: String,
    /// Registro ou exceção que atende, com a versão e a versão do documento.
    pub evidence: Option<(Uuid, i64, Option<Uuid>)>,
}

/// Avaliação na referência exata (sem herança da obra ou do contrato), no dia de hoje
/// em São Paulo.
pub(super) async fn budget_gate(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    gate: Gate,
) -> Result<Vec<GateItem>, AuthError> {
    let today = stored_date(&tx.technical_today().await?).ok_or_else(AuthError::unavailable)?;
    gate_on(tx, tenant, scope, gate, today).await
}

/// Avaliação na referência exata numa data (issue 27: no início da execução e hoje).
pub(super) async fn gate_on(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    gate: Gate,
    today: CivilDate,
) -> Result<Vec<GateItem>, AuthError> {
    let data = Loaded::load(tx, tenant, scope).await?;
    let facts = data.facts();
    let mut out: Vec<GateItem> = rules::evaluate(&facts, gate, today)
        .into_iter()
        .filter_map(|e| {
            let o = data.obligations.iter().find(|o| o.id == e.obligation)?;
            let activity = Activity::parse(&o.activity)?;
            let (state, missing, satisfied_by, evidence) = match &e.outcome {
                Outcome::Satisfied {
                    record,
                    designation,
                    ..
                } => {
                    let found = record.and_then(|r| data.records.iter().find(|x| x.id == r));
                    let by = found.map(record_label).or_else(|| {
                        designation
                            .and_then(|d| data.designations.iter().find(|x| x.id == d))
                            .map(|d| format!("Atuação de {}", d.professional_name))
                    });
                    let evidence = found
                        .map(|r| (r.id, r.version, r.document_version_id))
                        .or_else(|| {
                            designation
                                .and_then(|d| data.designations.iter().find(|x| x.id == d))
                                .map(|d| (d.id, d.version, None))
                        });
                    ("satisfied", vec![], by.unwrap_or_default(), evidence)
                }
                Outcome::Excepted(id) => (
                    "excepted",
                    vec![],
                    "Exceção aprovada".to_owned(),
                    data.exceptions
                        .iter()
                        .find(|x| x.id == *id)
                        .map(|x| (x.id, x.version, None)),
                ),
                Outcome::Pending(gaps) => (
                    "pending",
                    gaps.iter().map(|g| g.text(activity)).collect(),
                    String::new(),
                    None,
                ),
            };
            Some(GateItem {
                obligation: o.id,
                version: o.version,
                label: obligation_label(o),
                blocking: e.blocking,
                state,
                missing,
                satisfied_by,
                evidence,
            })
        })
        .collect();
    out.sort_by_key(|g| g.obligation);
    Ok(out)
}
