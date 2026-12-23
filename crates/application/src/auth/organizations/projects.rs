//! Projetos, entregas e responsáveis (issue 13; OP23, decisão do produto).
//!
//! - o projeto é uma referência de acesso própria (`project`), sem obra mãe e sem herança:
//!   acesso à obra não dá acesso ao projeto, e vice-versa;
//! - quem vê: administrador com verificação em duas etapas vê todos os projetos; as demais
//!   pessoas, só os projetos em que têm Consultar. Lista, busca e acesso direto usam o
//!   mesmo conjunto; projeto inexistente, de outra empresa ou fora do acesso recebe a
//!   mesma resposta;
//! - quem cria: só o administrador com verificação em duas etapas, sem direito técnico
//!   automático; quem gere: Gerir projeto no projeto (gestor ou responsável técnico);
//!   quem aprova o escopo: Aprovar alteração no projeto, sem ter editado o rascunho; quem
//!   aceita a entrega: Dar aceite técnico no projeto, sem ter registrado a entrega nem ser o
//!   responsável por ela;
//! - aceitar uma entrega grava só a decisão, o histórico e a auditoria: não gera medição,
//!   fatura nem transferência de direitos.
use super::*;
use canteiro_contracts::parties::Choice;
use canteiro_contracts::projects::*;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::projects::{
    self as rules, Blocker, ClosureKind, DeliverableStatus, Discipline, ProjectError,
    ProjectStatus, Responsible, RevisionStatus, ScopeDraft, StakeholderRole,
};
use canteiro_persistence::portfolio::Saved;
use canteiro_persistence::projects::{
    DeliverableDecision, ProjectFields, StakeholderFields, StoredDeliverable, StoredMilestone,
    StoredProject, StoredRevision, StoredRevisionDeliverable,
};
use std::collections::{BTreeMap, BTreeSet};

/// Limite de referências por empresa da issue 8, que também limita os projetos.
const SCOPE_LIMIT: usize = 500;
const COMMITMENTS: usize = 5;

fn project_unavailable() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "project_unavailable",
        "Projeto não encontrado ou fora do seu acesso. Atualize a lista; se precisar dele, peça ao administrador da empresa o acesso Consultar no projeto.",
    )
}
fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Forbidden, code, message)
}
fn manage_denied() -> AuthError {
    forbidden(
        "project_manage_denied",
        "Sua conta não pode gerir este projeto. Peça ao administrador da empresa um vínculo de Gestor ou Responsável técnico com o ato Gerir projeto neste projeto. Nada foi gravado.",
    )
}
fn approve_denied() -> AuthError {
    forbidden(
        "project_approve_denied",
        "Sua conta não pode aprovar o escopo deste projeto. A aprovação exige o ato Aprovar alteração no projeto. Nada foi gravado.",
    )
}
fn accept_denied() -> AuthError {
    forbidden(
        "project_accept_denied",
        "Sua conta não pode decidir o aceite das entregas deste projeto. O aceite exige o ato Dar aceite técnico no projeto. Nada foi gravado.",
    )
}
fn record_denied() -> AuthError {
    forbidden(
        "project_record_denied",
        "Sua conta não pode registrar o andamento das entregas deste projeto. É preciso Gerir projeto ou Registrar execução no projeto. Nada foi gravado.",
    )
}
fn admin_only() -> AuthError {
    forbidden(
        "project_admin_only",
        "Somente o administrador da empresa, com a verificação em duas etapas confirmada, cria projetos. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn state(message: String) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, "project_state", message)
}
fn draft_stale() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "O projeto ou o rascunho foi alterado por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para comparar e grave de novo. Nada foi gravado.",
    )
}
fn segregation(message: &'static str) -> AuthError {
    forbidden("conflict_of_interest", message)
}
fn rule(error: ProjectError) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{error} Nada foi gravado."),
    )
}

fn optional_id(value: &str) -> Result<Option<Uuid>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        id(value.trim()).map(Some)
    }
}

/// Pessoa, empresa e alcance conferidos na transação.
struct Reach {
    tenant: Uuid,
    administrator: bool,
    /// `None`: vê todas as referências da empresa.
    visible: Option<BTreeSet<Uuid>>,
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
    Ok(Reach {
        tenant,
        administrator,
        visible,
    })
}

/// Atos da pessoa no projeto agora. O administrador não recebe direito técnico automático.
async fn abilities(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    project: Uuid,
) -> Result<ProjectAbilities, AuthError> {
    let now = tx.now().await?;
    let acts = access::actions_on(tx, reach.tenant, actor.id, project, now).await?;
    let manage = acts.contains(&AccessAction::ManageProject);
    Ok(ProjectAbilities {
        administer: reach.administrator,
        mfa: actor.mfa,
        manage,
        approve: acts.contains(&AccessAction::ApproveChange),
        accept: acts.contains(&AccessAction::TechnicalAccept),
        record: manage || acts.contains(&AccessAction::RecordExecution),
    })
}

/// Filtros vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct ProjectQuery {
    pub filters: ProjectFilters,
    pub project: Option<String>,
    pub revision: Option<i64>,
}

fn check_query(query: &ProjectQuery) -> Result<(), AuthError> {
    let f = &query.filters;
    if f.text.chars().count() > 120 || f.text.chars().any(char::is_control) {
        return Err(invalid("Confira a busca: até 120 caracteres."));
    }
    if let Some(project) = &query.project {
        id(project)?;
    }
    if query.revision.is_some_and(|r| !(1..=10_000).contains(&r)) {
        return Err(invalid("Confira o número da revisão."));
    }
    Ok(())
}

fn status_of(p: &StoredProject) -> ProjectStatus {
    ProjectStatus::parse(&p.status).unwrap_or(ProjectStatus::Drafting)
}
fn discipline_label(p: &StoredProject) -> String {
    match (Discipline::parse(&p.discipline), &p.discipline_label) {
        (Some(Discipline::Other), Some(label)) => label.clone(),
        (Some(d), _) => d.label().into(),
        _ => String::new(),
    }
}
fn work_label(p: &StoredProject, reach: &Reach) -> String {
    match (p.work_id, &p.work_name) {
        (None, _) => "Sem obra vinculada".into(),
        (Some(w), Some(name)) if reach.sees(w) => name.clone(),
        _ => "Obra vinculada fora do seu acesso".into(),
    }
}
fn date(value: &str) -> Option<CivilDate> {
    value.parse().ok()
}
fn show(value: &str) -> String {
    date(value).map(rules::show_date).unwrap_or_default()
}

fn row(
    p: &StoredProject,
    reach: &Reach,
    summary: Option<&canteiro_persistence::projects::StoredProjectSummary>,
    today: Option<CivilDate>,
) -> ProjectRow {
    let status = status_of(p);
    let (pending, next) = match summary {
        Some(s) if s.deliverables > 0 => (
            format!("{} de {} entregas pendentes", s.pending, s.deliverables),
            match (&s.next_due, &s.next_code, &s.next_title) {
                (Some(due), Some(code), Some(title)) => {
                    let note = match (date(due), today) {
                        (Some(d), Some(t)) => format!(" ({})", rules::due_text(d, t)),
                        _ => String::new(),
                    };
                    format!("{} · {code} {title}{note}", show(due))
                }
                _ => String::new(),
            },
        ),
        _ => ("Sem escopo aprovado".into(), String::new()),
    };
    ProjectRow {
        id: p.id.to_string(),
        code: p.code.clone(),
        name: p.name.clone(),
        discipline: discipline_label(p),
        status,
        status_label: status.label().into(),
        next_commitment: next,
        pending,
        work: work_label(p, reach),
        external_reference: p.external_reference.clone().unwrap_or_default(),
    }
}

fn matches(p: &StoredProject, reach: &Reach, f: &ProjectFilters) -> bool {
    if f.status.is_some_and(|s| s != status_of(p)) {
        return false;
    }
    if f.discipline
        .is_some_and(|d| Discipline::parse(&p.discipline) != Some(d))
    {
        return false;
    }
    let text = f.text.trim().to_lowercase();
    if text.is_empty() {
        return true;
    }
    // O nome da obra só conta na busca quando a pessoa vê a obra.
    let work = match (p.work_id, &p.work_name) {
        (Some(w), Some(name)) if reach.sees(w) => name.to_lowercase(),
        _ => String::new(),
    };
    [
        p.code.to_lowercase(),
        p.name.to_lowercase(),
        p.external_reference
            .clone()
            .unwrap_or_default()
            .to_lowercase(),
        work,
    ]
    .iter()
    .any(|v| v.contains(&text))
}

/// Nome de quem é responsável, com aviso para profissional sem acesso ao sistema.
struct Names(BTreeMap<Uuid, String>);
impl Names {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        people: impl IntoIterator<Item = Responsible>,
    ) -> Result<Self, AuthError> {
        let mut members = vec![];
        let mut professionals = vec![];
        for p in people {
            match p {
                Responsible::Member(id) => members.push(id),
                Responsible::Professional(id) => professionals.push(id),
            }
        }
        Ok(Self(
            tx.project_responsible_names(tenant, &members, &professionals)
                .await?
                .into_iter()
                .collect(),
        ))
    }
    fn show(&self, who: Option<Responsible>) -> String {
        match who {
            None => "Sem responsável".into(),
            Some(Responsible::Member(id)) => {
                self.0.get(&id).cloned().unwrap_or_else(|| "Membro".into())
            }
            Some(Responsible::Professional(id)) => format!(
                "{} (profissional, sem acesso ao sistema)",
                self.0
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "Profissional".into())
            ),
        }
    }
}

fn responsible_of(member: Option<Uuid>, professional: Option<Uuid>) -> Option<Responsible> {
    member
        .map(Responsible::Member)
        .or(professional.map(Responsible::Professional))
}

/// Conteúdo gravado como rascunho do domínio, para as mesmas regras do navegador.
fn to_scope(
    r: &StoredRevision,
    milestones: &[StoredMilestone],
    deliverables: &[StoredRevisionDeliverable],
) -> ScopeDraft {
    ScopeDraft {
        scope_text: r.scope_text.clone(),
        exclusions: r.exclusions.clone(),
        change_reason: r.change_reason.clone(),
        milestones: milestones
            .iter()
            .filter_map(|m| {
                Some(rules::MilestoneDraft {
                    code: m.code.clone(),
                    name: m.name.clone(),
                    target: date(&m.target_date)?,
                })
            })
            .collect(),
        deliverables: deliverables
            .iter()
            .map(|d| rules::DeliverableDraft {
                code: d.code.clone(),
                title: d.title.clone(),
                description: d.description.clone(),
                discipline: d.discipline.as_deref().and_then(Discipline::parse),
                responsible: responsible_of(d.responsible_member_id, d.responsible_professional_id),
                due: d.due_date.as_deref().and_then(date),
                milestone: d.milestone_code.clone(),
                criteria: d.criteria.clone(),
            })
            .collect(),
    }
}

fn stored_content(scope: &ScopeDraft) -> (Vec<StoredMilestone>, Vec<StoredRevisionDeliverable>) {
    (
        scope
            .milestones
            .iter()
            .map(|m| StoredMilestone {
                code: m.code.clone(),
                name: m.name.clone(),
                target_date: m.target.to_string(),
            })
            .collect(),
        scope
            .deliverables
            .iter()
            .map(|d| StoredRevisionDeliverable {
                code: d.code.clone(),
                title: d.title.clone(),
                description: d.description.clone(),
                discipline: d.discipline.map(|v| v.as_str().to_owned()),
                responsible_member_id: d.responsible.and_then(Responsible::member),
                responsible_professional_id: d.responsible.and_then(Responsible::professional),
                due_date: d.due.map(|v| v.to_string()),
                milestone_code: d.milestone.clone(),
                criteria: d.criteria.clone(),
            })
            .collect(),
    )
}

fn states(list: &[StoredDeliverable]) -> Vec<(String, DeliverableStatus)> {
    list.iter()
        .filter_map(|d| Some((d.code.clone(), DeliverableStatus::parse(&d.status)?)))
        .collect()
}

/// Resumo verificável das linhas do escopo, para a auditoria sem guardar o conteúdo.
fn digest(scope: &ScopeDraft) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(format!("{:?}", scope.input()).as_bytes());
    h.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Revision {
    stored: StoredRevision,
    scope: ScopeDraft,
}

async fn revision(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    project: Uuid,
    stored: StoredRevision,
) -> Result<Revision, AuthError> {
    let (m, d) = tx
        .project_revision_content(tenant, project, stored.number)
        .await?;
    let scope = to_scope(&stored, &m, &d);
    Ok(Revision { stored, scope })
}

#[allow(clippy::too_many_arguments)]
fn revision_view(
    r: &Revision,
    names: &Names,
    deliverables: &[StoredDeliverable],
    decisions: &[canteiro_persistence::projects::StoredDeliverableDecision],
    today: Option<CivilDate>,
    current: bool,
    viewer: Uuid,
    people: bool,
) -> RevisionView {
    // P12: e-mails de quem editou, aprovou e decidiu só para quem gere, aprova ou aceita.
    let approver = |email: &Option<String>| {
        if people {
            email.clone().unwrap_or_default()
        } else {
            "pessoa com o ato Aprovar alteração".to_owned()
        }
    };
    let decider = |email: &str| {
        if people {
            email.to_owned()
        } else {
            "pessoa com o ato Dar aceite técnico".to_owned()
        }
    };
    let status = RevisionStatus::parse(&r.stored.status).unwrap_or(RevisionStatus::Draft);
    let summary = match status {
        RevisionStatus::Draft => {
            format!("Rascunho em edição, atualizado em {}.", r.stored.updated_on)
        }
        RevisionStatus::Approved | RevisionStatus::Superseded => format!(
            "Aprovada em {} por {}.",
            r.stored.approved_on.clone().unwrap_or_default(),
            approver(&r.stored.approver_email)
        ),
        RevisionStatus::Discarded => format!(
            "Descartada: {}",
            r.stored.discard_reason.clone().unwrap_or_default()
        ),
    };
    let milestone_name = |code: &Option<String>| {
        code.as_ref()
            .and_then(|c| r.scope.milestones.iter().find(|m| &m.code == c))
            .map(|m| format!("{} {}", m.code, m.name))
            .unwrap_or_default()
    };
    RevisionView {
        number: i64::from(r.stored.number),
        status,
        status_label: status.label().into(),
        version: r.stored.version,
        based_on: r.stored.based_on.map(i64::from),
        summary,
        editors: if people {
            r.stored.editor_emails.clone()
        } else {
            vec![]
        },
        scope: r.scope.input(),
        milestones: r
            .scope
            .milestones
            .iter()
            .map(|m| MilestoneView {
                code: m.code.clone(),
                name: m.name.clone(),
                target: rules::show_date(m.target),
            })
            .collect(),
        deliverables: r
            .scope
            .deliverables
            .iter()
            .map(|d| {
                let stored = deliverables.iter().find(|s| s.code == d.code);
                let status = stored.and_then(|s| DeliverableStatus::parse(&s.status));
                let decision = stored
                    .and_then(|s| decisions.iter().rev().find(|x| x.deliverable_id == s.id))
                    .map(|x| {
                        let who = names.show(responsible_of(
                            x.responsible_member_id,
                            x.responsible_professional_id,
                        ));
                        if x.decision == "accepted" {
                            format!(
                                "Aceita em {} por {} na revisão {} do escopo. Responsável: {who}.",
                                x.decided_on,
                                decider(&x.author_email),
                                x.revision
                            )
                        } else {
                            format!(
                                "Devolvida em {} por {} na revisão {}: {}",
                                x.decided_on,
                                decider(&x.author_email),
                                x.revision,
                                x.note
                            )
                        }
                    })
                    .unwrap_or_default();
                let finished = matches!(
                    status,
                    Some(DeliverableStatus::Accepted | DeliverableStatus::Cancelled)
                );
                DeliverableView {
                    id: if current {
                        stored.map(|s| s.id.to_string()).unwrap_or_default()
                    } else {
                        String::new()
                    },
                    code: d.code.clone(),
                    title: d.title.clone(),
                    description: d.description.clone(),
                    discipline: d
                        .discipline
                        .map(|v| v.label().to_owned())
                        .unwrap_or_else(|| "Disciplina do projeto".into()),
                    responsible: names.show(d.responsible),
                    responsible_without_login: matches!(
                        d.responsible,
                        Some(Responsible::Professional(_))
                    ),
                    due: d.due.map(rules::show_date).unwrap_or_default(),
                    due_note: match (d.due, today) {
                        (Some(due), Some(t)) if current && !finished => rules::due_text(due, t),
                        _ => String::new(),
                    },
                    milestone: milestone_name(&d.milestone),
                    criteria: d.criteria.clone(),
                    status,
                    status_label: match (status, current) {
                        (Some(s), true) => s.label().into(),
                        (Some(s), false) => format!("Hoje: {}", s.label()),
                        (None, _) => "Nova nesta revisão".into(),
                    },
                    version: if current {
                        stored.map(|s| s.version).unwrap_or_default()
                    } else {
                        0
                    },
                    decision: if current { decision } else { String::new() },
                    ready: d.ready(),
                    own: current
                        && (d.responsible == Some(Responsible::Member(viewer))
                            || stored.is_some_and(|s| s.delivered_by == Some(viewer))),
                }
            })
            .collect(),
    }
}

async fn detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    p: &StoredProject,
    viewed: Option<i64>,
    today: Option<CivilDate>,
) -> Result<ProjectDetail, AuthError> {
    let tenant = reach.tenant;
    let can = abilities(tx, actor, reach, p.id).await?;
    let show_people = can.manage || can.approve || can.accept;
    let stored = tx.project_revisions(tenant, p.id).await?;
    let deliverables = tx.project_deliverables(tenant, p.id).await?;
    let decisions = tx.project_deliverable_decisions(tenant, p.id).await?;
    let mut current = None;
    let mut draft = None;
    let mut old = None;
    for r in &stored {
        let number = i64::from(r.number);
        if r.status == "approved" {
            current = Some(revision(tx, tenant, p.id, r.clone()).await?);
        } else if r.status == "draft" && (can.manage || can.approve) {
            draft = Some(revision(tx, tenant, p.id, r.clone()).await?);
        } else if viewed == Some(number)
            && (r.status == "superseded"
                || (r.status == "discarded" && (can.manage || can.approve)))
        {
            old = Some(revision(tx, tenant, p.id, r.clone()).await?);
        }
    }
    let mut people: Vec<Responsible> =
        responsible_of(p.responsible_member_id, p.responsible_professional_id)
            .into_iter()
            .collect();
    for r in [&current, &draft, &old].into_iter().flatten() {
        people.extend(r.scope.deliverables.iter().filter_map(|d| d.responsible));
    }
    people.extend(
        decisions
            .iter()
            .filter_map(|d| responsible_of(d.responsible_member_id, d.responsible_professional_id)),
    );
    let names = Names::load(tx, tenant, people).await?;
    let state_list = states(&deliverables);
    let (blockers, diff) = match &draft {
        Some(d) => {
            let previous = current.as_ref().map(|c| &c.scope);
            (
                rules::blockers_text(&rules::approval_blockers(&d.scope, previous, &state_list)),
                Some(rules::diff(previous, &d.scope)),
            )
        }
        None => (String::new(), None),
    };
    let commitments = match (&current, today) {
        (Some(c), Some(t)) => rules::next_commitments(&c.scope, &state_list, COMMITMENTS)
            .into_iter()
            .map(|x| CommitmentView {
                due: rules::show_date(x.due),
                code: x.code,
                title: x.title,
                milestone: x.kind == rules::CommitmentKind::Milestone,
                note: rules::due_text(x.due, t),
                late: rules::days_late(x.due, t) > 0,
            })
            .collect(),
        _ => vec![],
    };
    let offered = enterprise_choices(tx, reach).await?;
    let enterprise_visible = p.enterprise_id.is_some_and(|e| {
        reach.administrator || offered.contains(&e) || p.work_id.is_some_and(|w| reach.sees(w))
    });
    let enterprise = match (p.enterprise_id, &p.enterprise_title) {
        (None, _) => String::new(),
        (Some(_), Some(title)) if enterprise_visible => title.clone(),
        _ => "Empreendimento fora do seu acesso".into(),
    };
    let stakeholders = tx
        .project_stakeholders(tenant, p.id)
        .await?
        .into_iter()
        .map(|s| {
            let role = StakeholderRole::parse(&s.role);
            StakeholderView {
                id: s.id.to_string(),
                version: s.version,
                role_label: match (role, &s.role_label) {
                    (Some(StakeholderRole::Other), Some(l)) => l.clone(),
                    (Some(r), _) => r.label().into(),
                    _ => String::new(),
                },
                party: s.party_name.clone().unwrap_or_default(),
                active: s.active,
                input: StakeholderInput {
                    name: s.name,
                    role,
                    role_label: s.role_label.unwrap_or_default(),
                    party_id: s.party_id.map(|v| v.to_string()).unwrap_or_default(),
                    contact: s.contact.unwrap_or_default(),
                },
            }
        })
        .collect();
    let history = tx
        .project_decisions(tenant, p.id)
        .await?
        .into_iter()
        .map(|d| DecisionView {
            sequence: i64::from(d.sequence),
            kind_label: decision_label(&d.kind).into(),
            summary: d.summary,
            decided_on: d.decided_on,
            author: if show_people {
                d.author_email
            } else {
                "Equipe do projeto".into()
            },
        })
        .collect();
    let status = status_of(p);
    let closure = if status == ProjectStatus::Closed {
        format!(
            "{} em {}: {}",
            p.closure_kind
                .as_deref()
                .and_then(ClosureKind::parse)
                .map(|k| k.label())
                .unwrap_or_default(),
            p.closed_on.clone().unwrap_or_default(),
            p.closure_reason.clone().unwrap_or_default()
        )
    } else {
        String::new()
    };
    let summaries = tx.project_summaries(tenant).await?;
    Ok(ProjectDetail {
        row: row(
            p,
            reach,
            summaries.iter().find(|s| s.project_id == p.id),
            today,
        ),
        version: p.version,
        input: ProjectInput {
            code: p.code.clone(),
            discipline: Discipline::parse(&p.discipline),
            discipline_label: p.discipline_label.clone().unwrap_or_default(),
            objective: p.objective.clone(),
            work_id: p
                .work_id
                .filter(|w| reach.sees(*w))
                .map(|v| v.to_string())
                .unwrap_or_default(),
            enterprise_id: p
                .enterprise_id
                .filter(|_| enterprise_visible)
                .map(|v| v.to_string())
                .unwrap_or_default(),
            external_reference: p.external_reference.clone().unwrap_or_default(),
            responsible: responsible_of(p.responsible_member_id, p.responsible_professional_id)
                .map(Responsible::key)
                .unwrap_or_default(),
        },
        abilities: can.clone(),
        work: work_label(p, reach),
        enterprise,
        responsible: names.show(responsible_of(
            p.responsible_member_id,
            p.responsible_professional_id,
        )),
        closure,
        current: current.as_ref().map(|c| {
            revision_view(
                c,
                &names,
                &deliverables,
                &decisions,
                today,
                true,
                actor.id,
                show_people,
            )
        }),
        draft: draft.as_ref().map(|d| {
            revision_view(
                d,
                &names,
                &deliverables,
                &decisions,
                today,
                false,
                actor.id,
                show_people,
            )
        }),
        blockers,
        diff,
        viewed: old.as_ref().map(|o| {
            revision_view(
                o,
                &names,
                &deliverables,
                &decisions,
                today,
                false,
                actor.id,
                show_people,
            )
        }),
        revisions: stored
            .iter()
            .filter(|r| {
                r.status == "superseded" || (r.status == "discarded" && (can.manage || can.approve))
            })
            .map(|r| {
                let status = RevisionStatus::parse(&r.status).unwrap_or(RevisionStatus::Draft);
                RevisionSummary {
                    number: i64::from(r.number),
                    status_label: status.label().into(),
                    summary: match status {
                        RevisionStatus::Discarded => format!(
                            "Descartada: {}",
                            r.discard_reason.clone().unwrap_or_default()
                        ),
                        _ => format!(
                            "Aprovada em {} por {}",
                            r.approved_on.clone().unwrap_or_default(),
                            if show_people {
                                r.approver_email.clone().unwrap_or_default()
                            } else {
                                "pessoa com o ato Aprovar alteração".to_owned()
                            }
                        ),
                    },
                }
            })
            .collect(),
        commitments,
        stakeholders,
        decisions: history,
    })
}

fn decision_label(kind: &str) -> &'static str {
    match kind {
        "scope_approved" => "Escopo aprovado",
        "execution_started" => "Execução iniciada",
        "project_closed" => "Projeto encerrado",
        "deliverable_accepted" => "Entrega aceita",
        "deliverable_returned" => "Entrega devolvida",
        _ => "Decisão registrada",
    }
}

async fn project_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &ProjectQuery,
) -> Result<ProjectState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = ProjectState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        abilities: ProjectAbilities {
            mfa: actor.mfa,
            ..ProjectAbilities::default()
        },
        filters: query.filters.clone(),
        projects: vec![],
        total: 0,
        detail: None,
        works: vec![],
        enterprises: vec![],
        responsibles: vec![],
        parties: vec![],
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
    state.abilities.administer = reach.administrator;
    state.today = tx.projects_today().await?;
    let today = date(&state.today);
    // O conjunto visível é aplicado antes de qualquer filtro ou contagem.
    let all = tx.projects(tenant, None).await?;
    let summaries = tx.project_summaries(tenant).await?;
    let filtered: Vec<&StoredProject> = all
        .iter()
        .filter(|p| reach.sees(p.id) && matches(p, &reach, &query.filters))
        .collect();
    state.total = filtered.len() as i64;
    state.projects = filtered
        .iter()
        .map(|p| {
            row(
                p,
                &reach,
                summaries.iter().find(|s| s.project_id == p.id),
                today,
            )
        })
        .collect();
    if let Some(target) = &query.project {
        let target = id(target)?;
        if !reach.sees(target) {
            return Err(project_unavailable());
        }
        let p = all
            .iter()
            .find(|p| p.id == target)
            .ok_or_else(project_unavailable)?;
        state.detail = Some(detail(tx, actor, &reach, p, query.revision, today).await?);
    }
    let scopes = tx.access_scopes(tenant).await?;
    state.works = scopes
        .iter()
        .filter(|s| s.kind == "work" && reach.sees(s.id))
        .map(|s| Choice {
            value: s.id.to_string(),
            label: s.name.clone(),
        })
        .collect();
    let manages = state.detail.as_ref().is_some_and(|d| d.abilities.manage);
    if reach.administrator || manages {
        let offered = enterprise_choices(tx, &reach).await?;
        state.enterprises = tx
            .portfolio_enterprises(tenant, None)
            .await?
            .into_iter()
            .filter(|e| offered.contains(&e.id))
            .map(|e| Choice {
                value: e.id.to_string(),
                label: e.title,
            })
            .collect();
        let (keep, keep_parties, project) = match &query.project {
            Some(target) => {
                let target = id(target)?;
                let p = all
                    .iter()
                    .find(|p| p.id == target)
                    .ok_or_else(project_unavailable)?;
                let parties: Vec<Uuid> = tx
                    .project_stakeholders(tenant, target)
                    .await?
                    .into_iter()
                    .filter_map(|x| x.party_id)
                    .collect();
                (kept_people(tx, tenant, p).await?, parties, Some(target))
            }
            None => (vec![], vec![], None),
        };
        let directory = Directory::load(tx, actor, &reach, project, &keep, &keep_parties).await?;
        state.responsibles = directory.responsibles();
        state.parties = directory
            .parties
            .into_iter()
            .map(|(id, name)| Choice {
                value: id.to_string(),
                label: name,
            })
            .collect();
    }
    Ok(state)
}

fn act(command: &ProjectCommand) -> &'static str {
    match command {
        ProjectCommand::CreateProject { .. } => "projects.create",
        ProjectCommand::UpdateProject { .. } => "projects.update",
        ProjectCommand::SaveScopeDraft { .. } => "projects.save_draft",
        ProjectCommand::DiscardScopeDraft { .. } => "projects.discard_draft",
        ProjectCommand::ApproveScope { .. } => "projects.approve_scope",
        ProjectCommand::StartExecution { .. } => "projects.start_execution",
        ProjectCommand::CloseProject { .. } => "projects.close",
        ProjectCommand::SetDeliverableProgress { .. } => "projects.deliverable_progress",
        ProjectCommand::DecideDeliverable { .. } => "projects.decide_deliverable",
        ProjectCommand::SaveStakeholder { .. } => "projects.stakeholder",
        ProjectCommand::DeactivateStakeholder { .. } => "projects.stakeholder_end",
        ProjectCommand::RecordDecision { .. } => "projects.record_decision",
    }
}

/// O ato que o comando exige no projeto, conferido antes da chave de operação, para que
/// a repetição também dependa do direito de agora.
fn required(command: &ProjectCommand, can: &ProjectAbilities) -> Result<(), AuthError> {
    match command {
        ProjectCommand::CreateProject { .. } => Ok(()),
        ProjectCommand::ApproveScope { .. } if !can.approve => Err(approve_denied()),
        ProjectCommand::DecideDeliverable { .. } if !can.accept => Err(accept_denied()),
        ProjectCommand::SetDeliverableProgress { .. } if !can.record => Err(record_denied()),
        ProjectCommand::ApproveScope { .. }
        | ProjectCommand::DecideDeliverable { .. }
        | ProjectCommand::SetDeliverableProgress { .. } => Ok(()),
        _ if !can.manage => Err(manage_denied()),
        _ => Ok(()),
    }
}

fn open(p: &StoredProject) -> Result<(), AuthError> {
    if status_of(p) == ProjectStatus::Closed {
        return Err(state(
            "Este projeto está encerrado e não recebe alterações. O registro fica disponível para consulta. Nada foi gravado.".into(),
        ));
    }
    Ok(())
}

/// Cadastro validado: obra só entre as que a pessoa consulta; empreendimento igual ao da
/// obra, quando ela tem um; responsável membro vigente ou profissional ativo.
async fn fields(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    input: &ProjectInput,
    before: Option<&StoredProject>,
) -> Result<ProjectFields, AuthError> {
    let tenant = reach.tenant;
    let code = rules::code(&input.code).map_err(rule)?;
    let discipline = input
        .discipline
        .ok_or_else(|| invalid("Escolha a disciplina do projeto. Nada foi gravado."))?;
    let discipline_label = if discipline == Discipline::Other {
        Some(
            rules::line(
                &input.discipline_label,
                2,
                60,
                "Descreva a disciplina com 2 a 60 caracteres.",
            )
            .map_err(rule)?,
        )
    } else {
        None
    };
    let objective = rules::block(
        &input.objective,
        2000,
        "O objetivo tem até 2.000 caracteres.",
    )
    .map_err(rule)?;
    if objective.chars().count() < 2 {
        return Err(invalid(
            "Descreva o objetivo do projeto com ao menos 2 caracteres. Nada foi gravado.",
        ));
    }
    let external_reference = match input.external_reference.trim() {
        "" => None,
        v => Some(
            rules::line(
                v,
                1,
                80,
                "A referência externa tem até 80 caracteres, sem quebras de linha.",
            )
            .map_err(rule)?,
        ),
    };
    // Obra fora do acesso já vinculada continua como estava; nova obra só entre as visíveis.
    let work_id = match optional_id(&input.work_id)? {
        None => before.and_then(|b| b.work_id.filter(|w| !reach.sees(*w))),
        Some(w) => {
            let exists = tx
                .access_scopes(tenant)
                .await?
                .iter()
                .any(|s| s.id == w && s.kind == "work");
            if !reach.sees(w) || !exists {
                return Err(invalid(
                    "Escolha a obra na lista das obras do seu acesso. Nada foi gravado.",
                ));
            }
            Some(w)
        }
    };
    // Empreendimento: só entre os oferecidos a quem grava (todos para o administrador; os
    // das obras que a pessoa consulta para os demais). O já gravado fora do acesso continua.
    let offered = enterprise_choices(tx, reach).await?;
    let kept = before.and_then(|b| b.enterprise_id);
    let mut enterprise_id = match optional_id(&input.enterprise_id)? {
        None => kept.filter(|e| !offered.contains(e)),
        Some(e) if Some(e) == kept => Some(e),
        Some(e) => {
            if !offered.contains(&e) || tx.portfolio_enterprises(tenant, Some(e)).await?.is_empty()
            {
                return Err(invalid(
                    "Escolha o empreendimento na lista oferecida a você. Nada foi gravado.",
                ));
            }
            Some(e)
        }
    };
    if let Some(w) = work_id
        && let Some(own) = tx
            .portfolio_works(tenant, Some(w))
            .await?
            .into_iter()
            .next()
            .and_then(|w| w.enterprise_id)
    {
        match enterprise_id {
            None => enterprise_id = Some(own),
            Some(e) if e != own => {
                return Err(invalid(
                    "O empreendimento do projeto precisa ser o mesmo da obra vinculada. Deixe o empreendimento em branco para usar o da obra. Nada foi gravado.",
                ));
            }
            _ => {}
        }
    }
    let responsible = Responsible::parse(&input.responsible).map_err(rule)?;
    let keep = match before {
        Some(b) => kept_people(tx, tenant, b).await?,
        None => vec![],
    };
    Directory::load(tx, actor, reach, before.map(|b| b.id), &keep, &[])
        .await?
        .check(responsible.into_iter())?;
    Ok(ProjectFields {
        code,
        discipline: discipline.as_str().into(),
        discipline_label,
        objective,
        work_id,
        enterprise_id,
        external_reference,
        responsible_member_id: responsible.and_then(Responsible::member),
        responsible_professional_id: responsible.and_then(Responsible::professional),
    })
}

/// Pessoas e cadastros que quem grava pode escolher no projeto (revisão 013, I-2), como
/// na issue 11: o administrador com verificação em duas etapas vê todos os membros; quem
/// consulta cadastros vê os profissionais e os clientes e fornecedores ativos; quem só
/// gere o projeto escolhe entre os membros que já consultam o projeto e mantém os
/// responsáveis e cadastros já gravados. Sem a capacidade de cadastros, a parte
/// interessada é registrada só pelo nome.
struct Directory {
    members: Vec<(Uuid, String)>,
    professionals: Vec<(Uuid, String, Option<String>)>,
    parties: Vec<(Uuid, String)>,
}
impl Directory {
    async fn load(
        tx: &mut AuthTransaction,
        actor: &Actor,
        reach: &Reach,
        project: Option<Uuid>,
        keep: &[Responsible],
        keep_parties: &[Uuid],
    ) -> Result<Self, AuthError> {
        let tenant = reach.tenant;
        let granted: Vec<canteiro_domain::parties::Capability> = tx
            .party_capabilities(tenant, actor.id)
            .await?
            .iter()
            .filter_map(|c| canteiro_domain::parties::Capability::parse(c))
            .collect();
        let registry = canteiro_domain::parties::Capabilities::resolve(
            &granted,
            reach.administrator,
            actor.mfa,
        )
        .view;
        let viewers = match (reach.administrator, project) {
            (true, _) => None,
            (false, Some(p)) => {
                let now = tx.now().await?;
                Some(access::scope_viewers(tx, tenant, p, now).await?)
            }
            (false, None) => Some(BTreeSet::new()),
        };
        let kept = |r: Responsible| keep.contains(&r);
        let members = tx
            .project_members(tenant)
            .await?
            .into_iter()
            .filter(|(id, _)| {
                viewers.as_ref().is_none_or(|v| v.contains(id)) || kept(Responsible::Member(*id))
            })
            .collect();
        let professionals = tx
            .project_professionals(tenant)
            .await?
            .into_iter()
            .filter(|(id, _, _)| registry || kept(Responsible::Professional(*id)))
            .collect();
        let parties = tx
            .portfolio_parties(tenant)
            .await?
            .into_iter()
            .filter(|(id, _)| registry || keep_parties.contains(id))
            .collect();
        Ok(Self {
            members,
            professionals,
            parties,
        })
    }
    fn responsibles(&self) -> Vec<Choice> {
        self.members
            .iter()
            .map(|(id, email)| Choice {
                value: Responsible::Member(*id).key(),
                label: email.clone(),
            })
            .chain(
                self.professionals
                    .iter()
                    .map(|(id, name, profession)| Choice {
                        value: Responsible::Professional(*id).key(),
                        label: match profession {
                            Some(p) => format!("{name}, {p} (sem acesso ao sistema)"),
                            None => format!("{name} (sem acesso ao sistema)"),
                        },
                    }),
            )
            .collect()
    }
    /// Responsáveis informados: só entre os oferecidos a quem grava.
    fn check(&self, people: impl Iterator<Item = Responsible>) -> Result<(), AuthError> {
        for p in people {
            let known = match p {
                Responsible::Member(id) => self.members.iter().any(|m| m.0 == id),
                Responsible::Professional(id) => self.professionals.iter().any(|m| m.0 == id),
            };
            if !known {
                return Err(rule(ProjectError::Responsible));
            }
        }
        Ok(())
    }
}

/// Responsáveis já gravados no projeto: cadastro, revisão vigente e rascunho aberto.
async fn kept_people(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    p: &StoredProject,
) -> Result<Vec<Responsible>, AuthError> {
    let mut out: Vec<Responsible> =
        responsible_of(p.responsible_member_id, p.responsible_professional_id)
            .into_iter()
            .collect();
    for r in tx
        .project_revisions(tenant, p.id)
        .await?
        .into_iter()
        .filter(|r| matches!(r.status.as_str(), "approved" | "draft"))
    {
        let (_, rows) = tx.project_revision_content(tenant, p.id, r.number).await?;
        out.extend(rows.iter().filter_map(|d| {
            responsible_of(d.responsible_member_id, d.responsible_professional_id)
        }));
    }
    Ok(out)
}

/// Empreendimentos que quem grava pode escolher: todos para o administrador; para os
/// demais, os das obras que a pessoa consulta.
async fn enterprise_choices(
    tx: &mut AuthTransaction,
    reach: &Reach,
) -> Result<BTreeSet<Uuid>, AuthError> {
    let tenant = reach.tenant;
    let all = tx.portfolio_enterprises(tenant, None).await?;
    if reach.administrator {
        return Ok(all.into_iter().map(|e| e.id).collect());
    }
    Ok(tx
        .portfolio_works(tenant, None)
        .await?
        .into_iter()
        .filter(|w| reach.sees(w.id))
        .filter_map(|w| w.enterprise_id)
        .collect())
}

fn stakeholder_fields(
    tx_parties: &BTreeSet<Uuid>,
    input: &StakeholderInput,
) -> Result<StakeholderFields, AuthError> {
    let role = input
        .role
        .ok_or_else(|| invalid("Escolha o papel da parte interessada. Nada foi gravado."))?;
    let party_id = optional_id(&input.party_id)?;
    if party_id.is_some_and(|p| !tx_parties.contains(&p)) {
        return Err(invalid(
            "Escolha o cadastro na lista de clientes e fornecedores ativos desta empresa. Nada foi gravado.",
        ));
    }
    Ok(StakeholderFields {
        name: rules::line(
            &input.name,
            2,
            160,
            "Informe o nome da parte interessada com 2 a 160 caracteres.",
        )
        .map_err(rule)?,
        role: role.as_str().into(),
        role_label: if role == StakeholderRole::Other {
            Some(
                rules::line(
                    &input.role_label,
                    2,
                    60,
                    "Descreva o papel com 2 a 60 caracteres.",
                )
                .map_err(rule)?,
            )
        } else {
            None
        },
        party_id,
        contact: match input.contact.trim() {
            "" => None,
            v => Some(rules::line(v, 1, 160, "O contato tem até 160 caracteres.").map_err(rule)?),
        },
    })
}

impl AuthService {
    pub async fn projects_context(
        &self,
        token: &str,
        query: &ProjectQuery,
    ) -> Result<ProjectResponse, AuthError> {
        self.limit("projects-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = project_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(ProjectResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn projects_execute(
        &self,
        token: &str,
        command: ProjectCommand,
        operation_key: Option<Uuid>,
        query: &ProjectQuery,
    ) -> Result<ProjectResponse, AuthError> {
        self.limit("projects-command", token, 120, 60).await?;
        check_query(query)?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
            return Err(context_changed());
        }
        // Criar projeto cria uma referência de acesso: trava a empresa para alteração, como
        // a criação de referência da issue 8. Os atos sobre um projeto travam em modo
        // compartilhado, e a retirada de vínculo confirmada antes prevalece.
        let create = matches!(command, ProjectCommand::CreateProject { .. });
        let own = if create {
            authorize(&mut tx, &actor, tenant).await?.1
        } else {
            membership_before_lock(&mut tx, &actor, tenant).await?;
            if !tx.org_lock_shared(tenant).await? {
                return Err(denied());
            }
            tx.org_member(tenant, actor.id)
                .await?
                .filter(|m| m.effective)
                .ok_or_else(denied)?
        };
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        if create {
            require_mfa(&actor)?;
            if !reach.administrator {
                return Err(admin_only());
            }
        }
        if matches!(command, ProjectCommand::CloseProject { .. }) {
            require_mfa(&actor)?;
        }
        let project = command.project_id().map(id).transpose()?;
        let mut locked = None;
        if let Some(project) = project {
            // Mesma resposta para projeto inexistente, de outra empresa ou fora do acesso.
            if !reach.sees(project) {
                return Err(project_unavailable());
            }
            let p = tx
                .project_lock(tenant, project)
                .await?
                .ok_or_else(project_unavailable)?;
            let can = abilities(&mut tx, &actor, &reach, project).await?;
            required(&command, &can)?;
            locked = Some(p);
        }
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            // A autorização já foi revalidada acima com o acesso de agora.
            let subject = result.subject.clone();
            let query = ProjectQuery {
                project: query
                    .project
                    .clone()
                    .or_else(|| project.map(|p| p.to_string()))
                    .or_else(|| subject.clone()),
                ..query.clone()
            };
            let state = project_state(&mut tx, &actor, &query).await?;
            tx.commit().await?;
            return Ok(ProjectResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject,
            });
        }
        let (message, subject) = self
            .projects_apply(&mut tx, &actor, &reach, locked.as_ref(), &command)
            .await?;
        let scope = project.or(subject);
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: scope,
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            scope,
            Some("project"),
            scope,
        )
        .await?;
        let query = ProjectQuery {
            project: scope.map(|s| s.to_string()),
            revision: None,
            ..query.clone()
        };
        let state = project_state(&mut tx, &actor, &query).await?;
        tx.commit().await?;
        Ok(ProjectResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }

    async fn projects_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        reach: &Reach,
        locked: Option<&StoredProject>,
        command: &ProjectCommand,
    ) -> Result<(String, Option<Uuid>), AuthError> {
        let tenant = reach.tenant;
        let project = || locked.ok_or_else(project_unavailable);
        match command {
            ProjectCommand::CreateProject { name, project, .. } => {
                let name = rules::line(
                    name,
                    2,
                    160,
                    "Informe o nome do projeto com 2 a 160 caracteres, sem quebras de linha.",
                )
                .map_err(rule)?;
                let fields = fields(tx, actor, reach, project, None).await?;
                if tx.access_scopes(tenant).await?.len() >= SCOPE_LIMIT {
                    return Err(invalid(
                        "O limite desta configuração é de 500 obras, contratos, orçamentos e projetos por empresa. Nada foi gravado.",
                    ));
                }
                let new_id = Uuid::new_v4();
                tx.access_create_scope(tenant, new_id, "project", &name, None, actor.id)
                    .await?;
                match tx.project_insert(tenant, new_id, &fields, actor.id).await? {
                    Saved::Done => {}
                    Saved::Stale => return Err(stale()),
                    Saved::Duplicate => {
                        return Err(AuthError::new(
                            AuthErrorKind::Conflict,
                            "project_duplicate",
                            format!(
                                "Já existe projeto com o código {} nesta empresa. Abra o projeto existente ou use outro código. Nada foi gravado.",
                                fields.code
                            ),
                        ));
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("project_created", "project", Some(new_id))
                        .scope(Some(new_id))
                        .versions(None, 1)
                        .after("nome", name.as_str())
                        .after("codigo", fields.code.as_str())
                        .after(
                            "disciplina",
                            Discipline::parse(&fields.discipline)
                                .map(|d| d.label())
                                .unwrap_or_default(),
                        )
                        .after("obra_vinculada", fields.work_id.is_some()),
                )
                .await?;
                Ok((
                    "Projeto cadastrado em elaboração. Conceda na página de permissões o acesso Consultar e o ato Gerir projeto a quem vai conduzi-lo; o cadastro do projeto não dá direito técnico automático.".into(),
                    Some(new_id),
                ))
            }
            ProjectCommand::UpdateProject {
                expected_version,
                project: input,
                ..
            } => {
                let p = project()?;
                open(p)?;
                if p.version != *expected_version {
                    return Err(draft_stale());
                }
                if rules::code(&input.code).ok().as_deref() != Some(p.code.as_str()) {
                    return Err(invalid(
                        "O código do projeto não muda depois do cadastro. Nada foi gravado.",
                    ));
                }
                let fields = fields(tx, actor, reach, input, Some(p)).await?;
                match tx
                    .project_update(tenant, p.id, p.version, &fields, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(draft_stale()),
                }
                let mut draft = AuditDraft::new("project_updated", "project", Some(p.id))
                    .scope(Some(p.id))
                    .versions(Some(p.version), p.version + 1);
                if p.objective != fields.objective {
                    draft = draft.after("objetivo", "alterado");
                }
                if p.discipline != fields.discipline
                    || p.discipline_label != fields.discipline_label
                {
                    draft = draft.after(
                        "disciplina",
                        Discipline::parse(&fields.discipline)
                            .map(|d| d.label())
                            .unwrap_or_default(),
                    );
                }
                if p.work_id != fields.work_id {
                    draft = draft.after("obra_vinculada", fields.work_id.is_some());
                }
                if p.external_reference != fields.external_reference {
                    draft = draft.after(
                        "referencia_externa",
                        fields.external_reference.clone().unwrap_or_default(),
                    );
                }
                if (p.responsible_member_id, p.responsible_professional_id)
                    != (
                        fields.responsible_member_id,
                        fields.responsible_professional_id,
                    )
                {
                    draft = draft.after("responsavel", "alterado");
                }
                protection::record(tx, tenant, actor.id, draft).await?;
                Ok(("Cadastro do projeto atualizado.".into(), Some(p.id)))
            }
            ProjectCommand::SaveScopeDraft {
                draft_version,
                scope,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let parsed = rules::parse_scope(scope).map_err(rule)?;
                let keep = kept_people(tx, tenant, p).await?;
                Directory::load(tx, actor, reach, Some(p.id), &keep, &[])
                    .await?
                    .check(parsed.deliverables.iter().filter_map(|d| d.responsible))?;
                let revisions = tx.project_revisions(tenant, p.id).await?;
                let current = match revisions.iter().find(|r| r.status == "approved") {
                    Some(c) => Some(revision(tx, tenant, p.id, c.clone()).await?),
                    None => None,
                };
                let deliverables = tx.project_deliverables(tenant, p.id).await?;
                let state_list = states(&deliverables);
                // Entrega aceita, aguardando aceite ou cancelada não muda neste rascunho.
                let locked_blockers: Vec<Blocker> = rules::approval_blockers(
                    &parsed,
                    current.as_ref().map(|c| &c.scope),
                    &state_list,
                )
                .into_iter()
                .filter(|b| {
                    matches!(
                        b,
                        Blocker::LockedChanged(_)
                            | Blocker::LockedRemoved(_)
                            | Blocker::CancelledReused(_)
                    )
                })
                .collect();
                if !locked_blockers.is_empty() {
                    return Err(state(format!(
                        "{} Nada foi gravado.",
                        rules::blockers_text(&locked_blockers)
                    )));
                }
                let existing = revisions.iter().find(|r| r.status == "draft");
                let (number, version, created) = match (existing, *draft_version) {
                    (None, 0) => {
                        let number = tx.project_next_revision(tenant, p.id).await?;
                        match tx
                            .project_revision_open(
                                tenant,
                                p.id,
                                number,
                                current.as_ref().map(|c| c.stored.number),
                                actor.id,
                            )
                            .await?
                        {
                            Saved::Done => (number, 1, true),
                            _ => return Err(draft_stale()),
                        }
                    }
                    (Some(d), v) if v == d.version => (d.number, d.version, false),
                    _ => return Err(draft_stale()),
                };
                if !tx
                    .project_revision_save(
                        tenant,
                        p.id,
                        number,
                        version,
                        (
                            &parsed.scope_text,
                            &parsed.exclusions,
                            &parsed.change_reason,
                        ),
                        actor.id,
                    )
                    .await?
                {
                    return Err(draft_stale());
                }
                let (milestones, rows) = stored_content(&parsed);
                tx.project_revision_replace(tenant, p.id, number, &milestones, &rows, actor.id)
                    .await?;
                let ready = parsed.deliverables.iter().filter(|d| d.ready()).count();
                let total = parsed.deliverables.len();
                let saved_id = tx
                    .project_revisions(tenant, p.id)
                    .await?
                    .into_iter()
                    .find(|r| r.number == number)
                    .map(|r| r.id);
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        if created {
                            "project_scope_draft_opened"
                        } else {
                            "project_scope_draft_saved"
                        },
                        "project_scope_revision",
                        saved_id,
                    )
                    .scope(Some(p.id))
                    .versions((!created).then_some(version), version + 1)
                    .after("revisao", i64::from(number))
                    .after("entregas", total as i64)
                    .after("prontas", ready as i64)
                    .after("marcos", parsed.milestones.len() as i64)
                    .after("conferencia_linhas", digest(&parsed)),
                )
                .await?;
                let blockers = rules::blockers_text(&rules::approval_blockers(
                    &parsed,
                    current.as_ref().map(|c| &c.scope),
                    &state_list,
                ));
                let tail = if blockers.is_empty() {
                    " O rascunho já pode ser aprovado por outra pessoa com o ato Aprovar alteração."
                        .to_owned()
                } else {
                    format!(" Antes de aprovar: {blockers}")
                };
                Ok((
                    format!(
                        "Rascunho da revisão {number} gravado. {ready} de {total} entregas prontas para aprovação.{tail}"
                    ),
                    Some(p.id),
                ))
            }
            ProjectCommand::DiscardScopeDraft {
                revision: number,
                draft_version,
                reason,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let reason = rules::line(
                    reason,
                    3,
                    500,
                    "Informe o motivo do descarte com 3 a 500 caracteres, sem quebras de linha.",
                )
                .map_err(rule)?;
                let number = i32::try_from(*number).map_err(|_| draft_stale())?;
                let draft = tx
                    .project_revisions(tenant, p.id)
                    .await?
                    .into_iter()
                    .find(|r| r.number == number && r.status == "draft")
                    .ok_or_else(draft_stale)?;
                if draft.version != *draft_version
                    || !tx
                        .project_revision_discard(
                            tenant,
                            p.id,
                            number,
                            draft.version,
                            &reason,
                            actor.id,
                        )
                        .await?
                {
                    return Err(draft_stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "project_scope_draft_discarded",
                        "project_scope_revision",
                        Some(draft.id),
                    )
                    .scope(Some(p.id))
                    .versions(Some(draft.version), draft.version + 1)
                    .reason(&reason)
                    .after("revisao", i64::from(number)),
                )
                .await?;
                Ok((
                    format!(
                        "Rascunho da revisão {number} descartado. Ele fica guardado com o motivo; o número não é reutilizado e a revisão vigente continua valendo."
                    ),
                    Some(p.id),
                ))
            }
            ProjectCommand::ApproveScope {
                revision: number,
                draft_version,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let number = i32::try_from(*number).map_err(|_| draft_stale())?;
                let revisions = tx.project_revisions(tenant, p.id).await?;
                let draft = revisions
                    .iter()
                    .find(|r| r.number == number && r.status == "draft")
                    .cloned()
                    .ok_or_else(draft_stale)?;
                if draft.version != *draft_version {
                    return Err(draft_stale());
                }
                let current = match revisions.iter().find(|r| r.status == "approved") {
                    Some(c) => Some(revision(tx, tenant, p.id, c.clone()).await?),
                    None => None,
                };
                if draft.based_on != current.as_ref().map(|c| c.stored.number) {
                    return Err(draft_stale());
                }
                let draft = revision(tx, tenant, p.id, draft).await?;
                let deliverables = tx.project_deliverables(tenant, p.id).await?;
                let state_list = states(&deliverables);
                let previous = current.as_ref().map(|c| &c.scope);
                let blockers = rules::approval_blockers(&draft.scope, previous, &state_list);
                if !blockers.is_empty() {
                    return Err(AuthError::new(
                        AuthErrorKind::Conflict,
                        "scope_blocked",
                        format!(
                            "A revisão {number} não pode ser aprovada. {} Nada foi gravado.",
                            rules::blockers_text(&blockers)
                        ),
                    ));
                }
                let now = tx.now().await?;
                let grant = match access::decision_grant(
                    tx,
                    tenant,
                    actor.id,
                    p.id,
                    AccessAction::ApproveChange,
                    (draft.stored.id, draft.stored.version),
                    draft.stored.created_by,
                    draft
                        .stored
                        .editors
                        .iter()
                        .copied()
                        .chain([draft.stored.created_by])
                        .collect(),
                    &[AccessAction::ManageProject],
                    now,
                )
                .await?
                {
                    access::Decision::Granted(g) => g,
                    access::Decision::Conflict => {
                        return Err(segregation(
                            "Quem abriu ou editou esta revisão do escopo, quem concedeu Gerir projeto a quem editou e quem recebeu esse ato de quem editou não podem aprová-la. Peça a outra pessoa com o ato Aprovar alteração no projeto. Nada foi gravado.",
                        ));
                    }
                    access::Decision::Denied => return Err(approve_denied()),
                };
                if let Some(c) = &current
                    && !tx
                        .project_revision_supersede(tenant, p.id, c.stored.number, actor.id)
                        .await?
                {
                    return Err(draft_stale());
                }
                if !tx
                    .project_revision_approve(
                        tenant,
                        p.id,
                        number,
                        draft.stored.version,
                        grant,
                        actor.id,
                    )
                    .await?
                {
                    return Err(draft_stale());
                }
                let changes = rules::diff(previous, &draft.scope);
                for code in &changes.added {
                    tx.project_deliverable_insert(tenant, p.id, code, number, actor.id)
                        .await?;
                }
                for code in &changes.removed {
                    if let Some(d) = deliverables.iter().find(|d| &d.code == code)
                        && matches!(d.status.as_str(), "planned" | "in_progress")
                        && !tx
                            .project_deliverable_set(tenant, d.id, d.version, "cancelled", actor.id)
                            .await?
                    {
                        return Err(draft_stale());
                    }
                }
                if !tx
                    .project_advance(tenant, p.id, p.version, None, Some(number), None, actor.id)
                    .await?
                {
                    return Err(draft_stale());
                }
                let summary = format!(
                    "Revisão {number} do escopo aprovada. Entregas novas: {}; alteradas: {}; retiradas: {}.",
                    list_or_none(&changes.added),
                    list_or_none(&changes.changed),
                    list_or_none(&changes.removed)
                );
                tx.project_decision_insert(
                    tenant,
                    p.id,
                    "scope_approved",
                    &summary,
                    Some(number),
                    None,
                    None,
                    actor.id,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "project_scope_approved",
                        "project_scope_revision",
                        Some(draft.stored.id),
                    )
                    .scope(Some(p.id))
                    .versions(Some(draft.stored.version), draft.stored.version + 1)
                    .after("revisao", i64::from(number))
                    .after(
                        "substitui",
                        current.as_ref().map(|c| i64::from(c.stored.number)),
                    )
                    .after("entregas_novas", changes.added.join(", "))
                    .after("entregas_alteradas", changes.changed.join(", "))
                    .after("entregas_retiradas", changes.removed.join(", "))
                    .after("conferencia_linhas", digest(&draft.scope)),
                )
                .await?;
                let replaced = match &current {
                    Some(c) => format!(
                        " A revisão {} fica guardada sem alteração, como substituída.",
                        c.stored.number
                    ),
                    None => String::new(),
                };
                Ok((
                    format!("Revisão {number} do escopo aprovada e vigente.{replaced}"),
                    Some(p.id),
                ))
            }
            ProjectCommand::StartExecution {
                expected_version, ..
            } => {
                let p = project()?;
                open(p)?;
                if p.version != *expected_version {
                    return Err(draft_stale());
                }
                if status_of(p) != ProjectStatus::Drafting {
                    return Err(state(
                        "A execução deste projeto já foi iniciada. Nada foi gravado.".into(),
                    ));
                }
                if p.current_revision.is_none() {
                    return Err(state(
                        "Aprove uma revisão do escopo antes de iniciar a execução. Nada foi gravado.".into(),
                    ));
                }
                if !tx
                    .project_advance(
                        tenant,
                        p.id,
                        p.version,
                        Some("executing"),
                        None,
                        None,
                        actor.id,
                    )
                    .await?
                {
                    return Err(draft_stale());
                }
                tx.project_decision_insert(
                    tenant,
                    p.id,
                    "execution_started",
                    &format!(
                        "Execução iniciada com a revisão {} do escopo.",
                        p.current_revision.unwrap_or_default()
                    ),
                    p.current_revision,
                    None,
                    None,
                    actor.id,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("project_execution_started", "project", Some(p.id))
                        .scope(Some(p.id))
                        .versions(Some(p.version), p.version + 1)
                        .before("situacao", ProjectStatus::Drafting.label())
                        .after("situacao", ProjectStatus::Executing.label()),
                )
                .await?;
                Ok((
                    "Execução iniciada. As entregas da revisão vigente já podem ter o andamento registrado.".into(),
                    Some(p.id),
                ))
            }
            ProjectCommand::CloseProject {
                expected_version,
                kind,
                reason,
                ..
            } => {
                let p = project()?;
                open(p)?;
                if p.version != *expected_version {
                    return Err(draft_stale());
                }
                let reason = rules::line(
                    reason,
                    5,
                    500,
                    "Informe o motivo do encerramento com 5 a 500 caracteres, sem quebras de linha.",
                )
                .map_err(rule)?;
                let pending: Vec<String> = tx
                    .project_deliverables(tenant, p.id)
                    .await?
                    .into_iter()
                    .filter(|d| !matches!(d.status.as_str(), "accepted" | "cancelled"))
                    .map(|d| d.code)
                    .collect();
                let status = status_of(p);
                if !tx
                    .project_advance(
                        tenant,
                        p.id,
                        p.version,
                        Some("closed"),
                        None,
                        Some((kind.as_str(), reason.as_str())),
                        actor.id,
                    )
                    .await?
                {
                    return Err(draft_stale());
                }
                let pending_text = if pending.is_empty() {
                    "Nenhuma entrega pendente.".to_owned()
                } else {
                    format!(
                        "Entregas pendentes ficam registradas como estavam, sem aceite automático: {}.",
                        pending.join(", ")
                    )
                };
                tx.project_decision_insert(
                    tenant,
                    p.id,
                    "project_closed",
                    &format!(
                        "Projeto encerrado como {}: {reason}",
                        kind.label().to_lowercase()
                    ),
                    p.current_revision,
                    None,
                    None,
                    actor.id,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("project_closed", "project", Some(p.id))
                        .scope(Some(p.id))
                        .versions(Some(p.version), p.version + 1)
                        .reason(&reason)
                        .before("situacao", status.label())
                        .after("situacao", ProjectStatus::Closed.label())
                        .after("encerramento", kind.label())
                        .after("pendentes", pending.join(", ")),
                )
                .await?;
                Ok((
                    format!(
                        "Projeto encerrado como {}. {pending_text} O projeto continua disponível para consulta.",
                        kind.label().to_lowercase()
                    ),
                    Some(p.id),
                ))
            }
            ProjectCommand::SetDeliverableProgress {
                deliverable_id,
                expected_version,
                to,
                ..
            } => {
                let p = project()?;
                open(p)?;
                if status_of(p) != ProjectStatus::Executing {
                    return Err(state(
                        "Inicie a execução do projeto antes de registrar o andamento das entregas. Nada foi gravado.".into(),
                    ));
                }
                let target = id(deliverable_id)?;
                let d = tx
                    .project_deliverables(tenant, p.id)
                    .await?
                    .into_iter()
                    .find(|d| d.id == target)
                    .ok_or_else(project_unavailable)?;
                if d.version != *expected_version {
                    return Err(draft_stale());
                }
                let from =
                    DeliverableStatus::parse(&d.status).ok_or_else(AuthError::unavailable)?;
                let to = match to {
                    Progress::Start => DeliverableStatus::InProgress,
                    Progress::Deliver => DeliverableStatus::Delivered,
                };
                rules::progress(from, to).map_err(|e| state(format!("{e} Nada foi gravado.")))?;
                if !tx
                    .project_deliverable_set(tenant, d.id, d.version, to.as_str(), actor.id)
                    .await?
                {
                    return Err(draft_stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "project_deliverable_progress",
                        "project_deliverable",
                        Some(d.id),
                    )
                    .scope(Some(p.id))
                    .versions(Some(d.version), d.version + 1)
                    .after("entrega", d.code.as_str())
                    .before("situacao", from.label())
                    .after("situacao", to.label()),
                )
                .await?;
                Ok((
                    match to {
                        DeliverableStatus::Delivered => format!(
                            "Entrega {} registrada como entregue. Ela aguarda o aceite de outra pessoa com o ato Dar aceite técnico.",
                            d.code
                        ),
                        _ => format!("Entrega {} em elaboração.", d.code),
                    },
                    Some(p.id),
                ))
            }
            ProjectCommand::DecideDeliverable {
                deliverable_id,
                expected_version,
                revision: number,
                accept,
                criteria_checks,
                note,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let target = id(deliverable_id)?;
                let d = tx
                    .project_deliverables(tenant, p.id)
                    .await?
                    .into_iter()
                    .find(|d| d.id == target)
                    .ok_or_else(project_unavailable)?;
                if d.version != *expected_version {
                    return Err(draft_stale());
                }
                if d.status != "delivered" {
                    return Err(state(format!(
                        "A entrega {} não está aguardando aceite. Atualize a página e confira a situação. Nada foi gravado.",
                        d.code
                    )));
                }
                let current_number = p.current_revision.ok_or_else(draft_stale)?;
                if i64::from(current_number) != *number {
                    return Err(state(format!(
                        "O escopo vigente passou para a revisão {current_number}. Atualize e confira os critérios dessa revisão antes de decidir. Nada foi gravado."
                    )));
                }
                let current = tx
                    .project_revisions(tenant, p.id)
                    .await?
                    .into_iter()
                    .find(|r| r.number == current_number)
                    .ok_or_else(draft_stale)?;
                let current = revision(tx, tenant, p.id, current).await?;
                let content = current
                    .scope
                    .deliverable(&d.code)
                    .cloned()
                    .ok_or_else(draft_stale)?;
                rules::acceptance(&content.criteria, criteria_checks, *accept).map_err(rule)?;
                let note = rules::block(note, 2000, "A observação tem até 2.000 caracteres.")
                    .map_err(rule)?;
                if !accept && note.chars().count() < 5 {
                    return Err(invalid(
                        "Explique o motivo da devolução com ao menos 5 caracteres, para quem vai ajustar a entrega. Nada foi gravado.",
                    ));
                }
                let responsible = content.responsible.ok_or_else(draft_stale)?;
                let delivered_by = d.delivered_by.ok_or_else(draft_stale)?;
                let mut conflicted = vec![delivered_by];
                conflicted.extend(responsible.member());
                let now = tx.now().await?;
                let grant = match access::decision_grant(
                    tx,
                    tenant,
                    actor.id,
                    p.id,
                    AccessAction::TechnicalAccept,
                    (d.id, d.version),
                    delivered_by,
                    conflicted,
                    &[
                        AccessAction::ManageProject,
                        AccessAction::RecordExecution,
                        AccessAction::TechnicalAccept,
                    ],
                    now,
                )
                .await?
                {
                    access::Decision::Granted(g) => g,
                    access::Decision::Conflict => {
                        return Err(segregation(
                            "Quem registrou a entrega ou é o responsável por ela não decide o aceite, nem por delegação. Peça a outra pessoa com o ato Dar aceite técnico no projeto. Nada foi gravado.",
                        ));
                    }
                    access::Decision::Denied => return Err(accept_denied()),
                };
                let criteria = serde_json::Value::Array(
                    content
                        .criteria
                        .iter()
                        .zip(criteria_checks)
                        .enumerate()
                        .map(|(i, (text, met))| {
                            serde_json::json!({"posicao": i + 1, "texto": text, "atendido": met})
                        })
                        .collect(),
                );
                let decision_id = Uuid::new_v4();
                match tx
                    .project_decide_deliverable(
                        tenant,
                        &DeliverableDecision {
                            id: decision_id,
                            project_id: p.id,
                            deliverable_id: d.id,
                            revision: current_number,
                            accepted: *accept,
                            responsible_member_id: responsible.member(),
                            responsible_professional_id: responsible.professional(),
                            criteria: criteria.to_string(),
                            note: &note,
                            grant_id: grant.0,
                            grant_version: grant.1,
                            deliverable_version: d.version,
                        },
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    _ => return Err(draft_stale()),
                }
                let to = if *accept {
                    DeliverableStatus::Accepted
                } else {
                    DeliverableStatus::InProgress
                };
                if !tx
                    .project_deliverable_set(tenant, d.id, d.version, to.as_str(), actor.id)
                    .await?
                {
                    return Err(draft_stale());
                }
                let summary = if *accept {
                    format!(
                        "Entrega {} aceita na revisão {current_number} do escopo.",
                        d.code
                    )
                } else {
                    format!("Entrega {} devolvida: {note}", d.code)
                };
                tx.project_decision_insert(
                    tenant,
                    p.id,
                    if *accept {
                        "deliverable_accepted"
                    } else {
                        "deliverable_returned"
                    },
                    &summary,
                    Some(current_number),
                    Some(d.id),
                    None,
                    actor.id,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        if *accept {
                            "project_deliverable_accepted"
                        } else {
                            "project_deliverable_returned"
                        },
                        "project_deliverable",
                        Some(d.id),
                    )
                    .scope(Some(p.id))
                    .versions(Some(d.version), d.version + 1)
                    .after("entrega", d.code.as_str())
                    .after("revisao", i64::from(current_number))
                    .after("criterios", content.criteria.len() as i64),
                )
                .await?;
                Ok((
                    if *accept {
                        format!(
                            "Entrega {} aceita na revisão {current_number} do escopo. O aceite não gera medição, fatura nem transferência de direitos; esses atos seguem fluxos próprios.",
                            d.code
                        )
                    } else {
                        format!(
                            "Entrega {} devolvida com o motivo registrado. Ela volta para Em elaboração.",
                            d.code
                        )
                    },
                    Some(p.id),
                ))
            }
            ProjectCommand::SaveStakeholder {
                stakeholder_id,
                expected_version,
                stakeholder,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let kept_parties: Vec<Uuid> = tx
                    .project_stakeholders(tenant, p.id)
                    .await?
                    .into_iter()
                    .filter_map(|x| x.party_id)
                    .collect();
                let parties: BTreeSet<Uuid> =
                    Directory::load(tx, actor, reach, Some(p.id), &[], &kept_parties)
                        .await?
                        .parties
                        .into_iter()
                        .map(|x| x.0)
                        .collect();
                let f = stakeholder_fields(&parties, stakeholder)?;
                let (target, created) = match optional_id(stakeholder_id)? {
                    None => {
                        if tx.project_stakeholders(tenant, p.id).await?.len() >= 100 {
                            return Err(invalid(
                                "Esta etapa aceita até 100 partes interessadas por projeto. Nada foi gravado.",
                            ));
                        }
                        let new_id = Uuid::new_v4();
                        tx.project_stakeholder_insert(tenant, p.id, new_id, &f, actor.id)
                            .await?;
                        (new_id, true)
                    }
                    Some(existing) => {
                        if !tx
                            .project_stakeholder_update(
                                tenant,
                                p.id,
                                existing,
                                *expected_version,
                                Some(&f),
                                actor.id,
                            )
                            .await?
                        {
                            return Err(draft_stale());
                        }
                        (existing, false)
                    }
                };
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        if created {
                            "project_stakeholder_added"
                        } else {
                            "project_stakeholder_updated"
                        },
                        "project_stakeholder",
                        Some(target),
                    )
                    .scope(Some(p.id))
                    .versions(
                        (!created).then_some(*expected_version),
                        if created { 1 } else { expected_version + 1 },
                    )
                    .after("nome", f.name.as_str())
                    .after(
                        "papel",
                        StakeholderRole::parse(&f.role)
                            .map(|r| r.label())
                            .unwrap_or_default(),
                    ),
                )
                .await?;
                Ok((
                    "Parte interessada gravada. Ela não ganha acesso ao sistema por estar no projeto.".into(),
                    Some(p.id),
                ))
            }
            ProjectCommand::DeactivateStakeholder {
                stakeholder_id,
                expected_version,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let target = id(stakeholder_id)?;
                if !tx
                    .project_stakeholder_update(
                        tenant,
                        p.id,
                        target,
                        *expected_version,
                        None,
                        actor.id,
                    )
                    .await?
                {
                    return Err(draft_stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "project_stakeholder_removed",
                        "project_stakeholder",
                        Some(target),
                    )
                    .scope(Some(p.id))
                    .versions(Some(*expected_version), expected_version + 1),
                )
                .await?;
                Ok((
                    "Parte interessada retirada da lista ativa. O registro anterior continua no histórico.".into(),
                    Some(p.id),
                ))
            }
            ProjectCommand::RecordDecision {
                summary,
                decided_on,
                ..
            } => {
                let p = project()?;
                open(p)?;
                let summary = rules::block(summary, 2000, "A decisão tem até 2.000 caracteres.")
                    .map_err(rule)?;
                if summary.chars().count() < 5 {
                    return Err(invalid(
                        "Descreva a decisão com ao menos 5 caracteres. Nada foi gravado.",
                    ));
                }
                let day: CivilDate = decided_on
                    .trim()
                    .parse()
                    .map_err(|_| rule(ProjectError::Date("data da decisão".into())))?;
                let year = day.to_string()[..4].parse::<i32>().unwrap_or(0);
                if !(1900..=2999).contains(&year) {
                    return Err(rule(ProjectError::Date("data da decisão".into())));
                }
                tx.project_decision_insert(
                    tenant,
                    p.id,
                    "recorded",
                    &summary,
                    p.current_revision,
                    None,
                    Some(&day.to_string()),
                    actor.id,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("project_decision_recorded", "project", Some(p.id))
                        .scope(Some(p.id))
                        .after("data", rules::show_date(day)),
                )
                .await?;
                Ok((
                    "Decisão registrada no histórico do projeto. Registros de decisão não são alterados depois.".into(),
                    Some(p.id),
                ))
            }
        }
    }
}

fn list_or_none(list: &[String]) -> String {
    if list.is_empty() {
        "nenhuma".into()
    } else {
        list.join(", ")
    }
}
