//! Projetos, entregas e responsáveis (issue 13). OP23 é decisão do produto: os manuais
//! públicos localizados não especificam o módulo, então nada aqui é atribuído ao SICOP.
//!
//! - o projeto existe antes de contrato ou obra; o vínculo com obra e empreendimento é
//!   opcional e o contrato fica para etapa posterior;
//! - o escopo é aprovado por revisões: rascunho editável, revisão aprovada imutável e,
//!   quando outra é aprovada, apenas substituída;
//! - entrega sem responsável ou sem critério de aceite não entra em revisão aprovada;
//! - entrega aceita ou aguardando aceite não muda nem sai do escopo;
//! - aceitar uma entrega não gera medição, fatura nem transferência de direitos.
//!
//! Funções puras, sem relógio nem banco; o navegador usa as mesmas regras para avisar
//! antes do envio, e o servidor confere de novo.
use crate::CivilDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

pub const MAX_DELIVERABLES: usize = 200;
pub const MAX_CRITERIA: usize = 20;
pub const MAX_MILESTONES: usize = 50;

macro_rules! labelled {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $wire:literal : $label:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

labelled!(
    /// Disciplina. Multidisciplinar e outra valem só para o projeto.
    Discipline {
        Architecture = "architecture": "Arquitetura",
        Structure = "structure": "Estrutura",
        Foundations = "foundations": "Fundações",
        Geotechnics = "geotechnics": "Geotecnia",
        Survey = "survey": "Topografia",
        Plumbing = "plumbing": "Hidrossanitário",
        Electrical = "electrical": "Elétrica",
        Hvac = "hvac": "Climatização",
        FireProtection = "fire_protection": "Prevenção de incêndio",
        Landscaping = "landscaping": "Paisagismo",
        Coordination = "coordination": "Compatibilização",
        Budget = "budget": "Orçamento",
        Multidisciplinary = "multidisciplinary": "Multidisciplinar",
        Other = "other": "Outra",
    }
);
impl Discipline {
    pub const fn for_deliverable(self) -> bool {
        !matches!(self, Self::Multidisciplinary | Self::Other)
    }
}

labelled!(ProjectStatus {
    Drafting = "drafting": "Em elaboração",
    Executing = "executing": "Em execução",
    Closed = "closed": "Encerrado",
});
labelled!(ClosureKind {
    Completed = "completed": "Concluído",
    Cancelled = "cancelled": "Cancelado",
});
labelled!(RevisionStatus {
    Draft = "draft": "Rascunho",
    Approved = "approved": "Aprovada e vigente",
    Superseded = "superseded": "Substituída",
    Discarded = "discarded": "Descartada",
});
labelled!(DeliverableStatus {
    Planned = "planned": "Planejada",
    InProgress = "in_progress": "Em elaboração",
    Delivered = "delivered": "Entregue, aguardando aceite",
    Accepted = "accepted": "Aceita",
    Cancelled = "cancelled": "Cancelada",
});
labelled!(StakeholderRole {
    Client = "client": "Cliente",
    Owner = "owner": "Proprietário",
    Designer = "designer": "Projetista",
    Consultant = "consultant": "Consultor",
    Contractor = "contractor": "Construtora",
    Authority = "authority": "Órgão público",
    EndUser = "end_user": "Usuário final",
    Other = "other": "Outro",
});

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ProjectError {
    #[error(
        "Use no código de 1 a 30 letras sem acento, números, ponto, hífen ou sublinhado, começando por letra ou número."
    )]
    Code,
    #[error("{0}")]
    Text(&'static str),
    #[error("O código {0} aparece mais de uma vez. Cada entrega e cada marco têm código próprio.")]
    DuplicateCode(String),
    #[error(
        "Esta etapa aceita até 200 entregas, 20 critérios por entrega e 50 marcos por revisão."
    )]
    TooMany,
    #[error("Confira a data em {0}. Use uma data válida do calendário.")]
    Date(String),
    #[error("Escolha o responsável na lista de membros e profissionais desta empresa.")]
    Responsible,
    #[error("A entrega {0} aponta para um marco que não está nesta revisão.")]
    Milestone(String),
    #[error(
        "Escolha a disciplina da entrega na lista. Multidisciplinar e outra valem só para o projeto."
    )]
    Discipline,
    #[error(
        "Esta mudança de situação não é permitida agora. Atualize a página e confira a situação atual."
    )]
    Transition,
    #[error(
        "Confirme cada critério de aceite como atendido antes de aceitar. Se algum não foi atendido, devolva a entrega com o motivo."
    )]
    CriteriaNotMet,
    #[error(
        "Os critérios de aceite mudaram desde que a tela foi aberta. Atualize e confira de novo."
    )]
    CriteriaChanged,
}

/// Código normalizado: sem espaços nas pontas e em maiúsculas.
pub fn code(value: &str) -> Result<String, ProjectError> {
    let value = value.trim().to_uppercase();
    let mut chars = value.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if !first_ok
        || value.len() > 30
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(ProjectError::Code);
    }
    Ok(value)
}

/// Texto de uma linha entre `min` e `max` caracteres, sem controles.
pub fn line(
    value: &str,
    min: usize,
    max: usize,
    message: &'static str,
) -> Result<String, ProjectError> {
    let value = value.trim();
    if !(min..=max).contains(&value.chars().count()) || value.chars().any(char::is_control) {
        return Err(ProjectError::Text(message));
    }
    Ok(value.to_owned())
}

/// Texto longo com quebras de linha permitidas (sem outros controles).
pub fn block(value: &str, max: usize, message: &'static str) -> Result<String, ProjectError> {
    let value = value.trim();
    if value.chars().count() > max
        || value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
    {
        return Err(ProjectError::Text(message));
    }
    Ok(value.replace("\r\n", "\n"))
}

/// Responsável por uma entrega ou pelo projeto: membro da empresa ou profissional
/// cadastrado. Profissional sem conta não ganha acesso ao sistema.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Responsible {
    Member(Uuid),
    Professional(Uuid),
}
impl Responsible {
    /// Valor da lista de escolha: `membro:<id>` ou `profissional:<id>`; vazio é nenhum.
    pub fn parse(value: &str) -> Result<Option<Self>, ProjectError> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(None);
        }
        let (kind, id) = value.split_once(':').ok_or(ProjectError::Responsible)?;
        let id = Uuid::parse_str(id).map_err(|_| ProjectError::Responsible)?;
        if id.is_nil() {
            return Err(ProjectError::Responsible);
        }
        match kind {
            "membro" => Ok(Some(Self::Member(id))),
            "profissional" => Ok(Some(Self::Professional(id))),
            _ => Err(ProjectError::Responsible),
        }
    }
    pub fn key(self) -> String {
        match self {
            Self::Member(id) => format!("membro:{id}"),
            Self::Professional(id) => format!("profissional:{id}"),
        }
    }
    pub fn member(self) -> Option<Uuid> {
        match self {
            Self::Member(id) => Some(id),
            Self::Professional(_) => None,
        }
    }
    pub fn professional(self) -> Option<Uuid> {
        match self {
            Self::Professional(id) => Some(id),
            Self::Member(_) => None,
        }
    }
}

/// Entrega como digitada; datas no formato AAAA-MM-DD do campo de data.
#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeliverableInput {
    pub code: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub discipline: Option<Discipline>,
    #[serde(default)]
    pub responsible: String,
    #[serde(default)]
    pub due_date: String,
    #[serde(default)]
    pub milestone: String,
    #[serde(default)]
    pub criteria: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MilestoneInput {
    pub code: String,
    pub name: String,
    pub target_date: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ScopeInput {
    #[serde(default)]
    pub scope_text: String,
    #[serde(default)]
    pub exclusions: String,
    #[serde(default)]
    pub change_reason: String,
    #[serde(default)]
    pub deliverables: Vec<DeliverableInput>,
    #[serde(default)]
    pub milestones: Vec<MilestoneInput>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneDraft {
    pub code: String,
    pub name: String,
    pub target: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeliverableDraft {
    pub code: String,
    pub title: String,
    pub description: String,
    pub discipline: Option<Discipline>,
    pub responsible: Option<Responsible>,
    pub due: Option<CivilDate>,
    pub milestone: Option<String>,
    pub criteria: Vec<String>,
}
impl DeliverableDraft {
    pub fn input(&self) -> DeliverableInput {
        DeliverableInput {
            code: self.code.clone(),
            title: self.title.clone(),
            description: self.description.clone(),
            discipline: self.discipline,
            responsible: self.responsible.map(Responsible::key).unwrap_or_default(),
            due_date: self.due.map(|d| d.to_string()).unwrap_or_default(),
            milestone: self.milestone.clone().unwrap_or_default(),
            criteria: self.criteria.clone(),
        }
    }
    /// Pronta para compromisso aprovado: responsável e ao menos um critério.
    pub fn ready(&self) -> bool {
        self.responsible.is_some() && !self.criteria.is_empty()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScopeDraft {
    pub scope_text: String,
    pub exclusions: String,
    pub change_reason: String,
    pub deliverables: Vec<DeliverableDraft>,
    pub milestones: Vec<MilestoneDraft>,
}
impl ScopeDraft {
    pub fn input(&self) -> ScopeInput {
        ScopeInput {
            scope_text: self.scope_text.clone(),
            exclusions: self.exclusions.clone(),
            change_reason: self.change_reason.clone(),
            deliverables: self
                .deliverables
                .iter()
                .map(DeliverableDraft::input)
                .collect(),
            milestones: self
                .milestones
                .iter()
                .map(|m| MilestoneInput {
                    code: m.code.clone(),
                    name: m.name.clone(),
                    target_date: m.target.to_string(),
                })
                .collect(),
        }
    }
    pub fn deliverable(&self, code: &str) -> Option<&DeliverableDraft> {
        self.deliverables.iter().find(|d| d.code == code)
    }
}

fn date(value: &str, field: &str) -> Result<Option<CivilDate>, ProjectError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let parsed: CivilDate = value
        .parse()
        .map_err(|_| ProjectError::Date(field.to_owned()))?;
    let year = parsed.to_string()[..4].parse::<i32>().unwrap_or(0);
    if !(1900..=2999).contains(&year) {
        return Err(ProjectError::Date(field.to_owned()));
    }
    Ok(Some(parsed))
}

/// Valida o rascunho inteiro. Aceita entrega ainda sem responsável ou sem critério: isso
/// só impede a aprovação (veja [`approval_blockers`]).
pub fn parse_scope(input: &ScopeInput) -> Result<ScopeDraft, ProjectError> {
    if input.deliverables.len() > MAX_DELIVERABLES || input.milestones.len() > MAX_MILESTONES {
        return Err(ProjectError::TooMany);
    }
    let mut seen = BTreeSet::new();
    let mut milestones = Vec::with_capacity(input.milestones.len());
    for m in &input.milestones {
        let code = code(&m.code)?;
        if !seen.insert(code.clone()) {
            return Err(ProjectError::DuplicateCode(code));
        }
        let name = line(
            &m.name,
            2,
            160,
            "Informe o nome de cada marco com 2 a 160 caracteres, sem quebras de linha.",
        )?;
        let target = date(&m.target_date, &format!("marco {code}"))?
            .ok_or_else(|| ProjectError::Date(format!("marco {code}")))?;
        milestones.push(MilestoneDraft { code, name, target });
    }
    let mut deliverables = Vec::with_capacity(input.deliverables.len());
    for d in &input.deliverables {
        let code = code(&d.code)?;
        if !seen.insert(code.clone()) {
            return Err(ProjectError::DuplicateCode(code));
        }
        if d.criteria.len() > MAX_CRITERIA {
            return Err(ProjectError::TooMany);
        }
        if d.discipline.is_some_and(|v| !v.for_deliverable()) {
            return Err(ProjectError::Discipline);
        }
        let milestone = match d.milestone.trim() {
            "" => None,
            m => {
                let m = m.to_uppercase();
                if !milestones.iter().any(|x| x.code == m) {
                    return Err(ProjectError::Milestone(code));
                }
                Some(m)
            }
        };
        let criteria = d
            .criteria
            .iter()
            .filter(|c| !c.trim().is_empty())
            .map(|c| {
                line(
                    c,
                    3,
                    500,
                    "Escreva cada critério de aceite com 3 a 500 caracteres, sem quebras de linha.",
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        deliverables.push(DeliverableDraft {
            title: line(
                &d.title,
                2,
                200,
                "Informe o título de cada entrega com 2 a 200 caracteres, sem quebras de linha.",
            )?,
            description: block(
                &d.description,
                2000,
                "A descrição da entrega tem até 2.000 caracteres.",
            )?,
            discipline: d.discipline,
            responsible: Responsible::parse(&d.responsible)?,
            due: date(&d.due_date, &format!("prazo da entrega {code}"))?,
            milestone,
            criteria,
            code,
        });
    }
    Ok(ScopeDraft {
        scope_text: block(
            &input.scope_text,
            8000,
            "O escopo tem até 8.000 caracteres.",
        )?,
        exclusions: block(
            &input.exclusions,
            4000,
            "As exclusões têm até 4.000 caracteres.",
        )?,
        change_reason: block(
            &input.change_reason,
            1000,
            "O motivo da alteração tem até 1.000 caracteres.",
        )?,
        deliverables,
        milestones,
    })
}

/// Impedimento para aprovar a revisão, com o que a pessoa precisa fazer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Blocker {
    NoScope,
    NoDeliverables,
    MissingResponsible(String),
    MissingCriteria(String),
    ChangeReason,
    LockedChanged(String),
    LockedRemoved(String),
    CancelledReused(String),
}

/// Bloqueios da aprovação. `previous` é a revisão vigente; `states` traz a situação de
/// cada entrega já aprovada antes.
pub fn approval_blockers(
    draft: &ScopeDraft,
    previous: Option<&ScopeDraft>,
    states: &[(String, DeliverableStatus)],
) -> Vec<Blocker> {
    let mut out = vec![];
    if draft.scope_text.trim().chars().count() < 2 {
        out.push(Blocker::NoScope);
    }
    if draft.deliverables.is_empty() {
        out.push(Blocker::NoDeliverables);
    }
    for d in &draft.deliverables {
        if d.responsible.is_none() {
            out.push(Blocker::MissingResponsible(d.code.clone()));
        }
        if d.criteria.is_empty() {
            out.push(Blocker::MissingCriteria(d.code.clone()));
        }
    }
    if previous.is_some() && draft.change_reason.trim().chars().count() < 5 {
        out.push(Blocker::ChangeReason);
    }
    for (code, status) in states {
        match status {
            DeliverableStatus::Accepted | DeliverableStatus::Delivered => {
                match (
                    draft.deliverable(code),
                    previous.and_then(|p| p.deliverable(code)),
                ) {
                    (None, _) => out.push(Blocker::LockedRemoved(code.clone())),
                    (Some(now), Some(before)) if now != before => {
                        out.push(Blocker::LockedChanged(code.clone()));
                    }
                    _ => {}
                }
            }
            DeliverableStatus::Cancelled if draft.deliverable(code).is_some() => {
                out.push(Blocker::CancelledReused(code.clone()));
            }
            _ => {}
        }
    }
    out
}

/// Texto único com todos os bloqueios, agrupados pelo que falta.
pub fn blockers_text(blockers: &[Blocker]) -> String {
    let codes = |pick: fn(&Blocker) -> Option<&String>| {
        blockers
            .iter()
            .filter_map(pick)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = vec![];
    if blockers.contains(&Blocker::NoScope) {
        parts.push("Descreva o escopo.".to_owned());
    }
    if blockers.contains(&Blocker::NoDeliverables) {
        parts.push("Inclua ao menos uma entrega.".to_owned());
    }
    let responsible = codes(|b| match b {
        Blocker::MissingResponsible(c) => Some(c),
        _ => None,
    });
    if !responsible.is_empty() {
        parts.push(format!("Defina o responsável de: {responsible}."));
    }
    let criteria = codes(|b| match b {
        Blocker::MissingCriteria(c) => Some(c),
        _ => None,
    });
    if !criteria.is_empty() {
        parts.push(format!(
            "Defina ao menos um critério de aceite de: {criteria}."
        ));
    }
    if blockers.contains(&Blocker::ChangeReason) {
        parts.push(
            "Explique o motivo da alteração do escopo aprovado, com ao menos 5 caracteres."
                .to_owned(),
        );
    }
    let locked = codes(|b| match b {
        Blocker::LockedChanged(c) | Blocker::LockedRemoved(c) => Some(c),
        _ => None,
    });
    if !locked.is_empty() {
        parts.push(format!(
            "Desfaça a mudança em {locked}: entrega aceita ou aguardando aceite não muda nem sai do escopo. Para um acréscimo, crie uma nova entrega com outro código."
        ));
    }
    let reused = codes(|b| match b {
        Blocker::CancelledReused(c) => Some(c),
        _ => None,
    });
    if !reused.is_empty() {
        parts.push(format!(
            "Use outro código no lugar de {reused}: entrega cancelada não volta com o mesmo código."
        ));
    }
    parts.join(" ")
}

/// Diferenças entre a revisão vigente e o rascunho, por código de entrega.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RevisionDiff {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub scope_changed: bool,
    pub milestones_changed: bool,
}
impl RevisionDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.changed.is_empty()
            && self.removed.is_empty()
            && !self.scope_changed
            && !self.milestones_changed
    }
}

pub fn diff(previous: Option<&ScopeDraft>, draft: &ScopeDraft) -> RevisionDiff {
    let empty = ScopeDraft::default();
    let before = previous.unwrap_or(&empty);
    let mut out = RevisionDiff {
        scope_changed: before.scope_text != draft.scope_text
            || before.exclusions != draft.exclusions,
        milestones_changed: before.milestones != draft.milestones,
        ..RevisionDiff::default()
    };
    for d in &draft.deliverables {
        match before.deliverable(&d.code) {
            None => out.added.push(d.code.clone()),
            Some(b) if b != d => out.changed.push(d.code.clone()),
            _ => {}
        }
    }
    for b in &before.deliverables {
        if draft.deliverable(&b.code).is_none() {
            out.removed.push(b.code.clone());
        }
    }
    out
}

/// Andamento registrado pela equipe: iniciar ou registrar a entrega.
pub fn progress(from: DeliverableStatus, to: DeliverableStatus) -> Result<(), ProjectError> {
    use DeliverableStatus as S;
    match (from, to) {
        (S::Planned, S::InProgress) | (S::Planned | S::InProgress, S::Delivered) => Ok(()),
        _ => Err(ProjectError::Transition),
    }
}

/// Aceite exige todos os critérios conferidos, na mesma quantidade e ordem da revisão.
pub fn acceptance(criteria: &[String], checks: &[bool], accept: bool) -> Result<(), ProjectError> {
    if criteria.is_empty() || checks.len() != criteria.len() {
        return Err(ProjectError::CriteriaChanged);
    }
    if accept && !checks.iter().all(|c| *c) {
        return Err(ProjectError::CriteriaNotMet);
    }
    Ok(())
}

/// Dias entre o prazo e hoje: positivo é atraso, zero vence hoje, negativo falta.
pub fn days_late(due: CivilDate, today: CivilDate) -> i64 {
    today
        .as_naive_date()
        .signed_duration_since(due.as_naive_date())
        .num_days()
}

pub fn due_text(due: CivilDate, today: CivilDate) -> String {
    let plural = |n: i64| if n == 1 { "dia" } else { "dias" };
    match days_late(due, today) {
        0 => "vence hoje".into(),
        n if n > 0 => format!("atrasada há {n} {}", plural(n)),
        n => format!("vence em {} {}", -n, plural(-n)),
    }
}

/// Data como a pessoa lê: dia/mês/ano.
pub fn show_date(date: CivilDate) -> String {
    date.as_naive_date().format("%d/%m/%Y").to_string()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum CommitmentKind {
    Milestone,
    Deliverable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Commitment {
    pub kind: CommitmentKind,
    pub code: String,
    pub title: String,
    pub due: CivilDate,
}

/// Próximos compromissos da revisão vigente: entregas pendentes com prazo e marcos com
/// entrega pendente (ou sem entrega ligada), por data e código.
pub fn next_commitments(
    scope: &ScopeDraft,
    states: &[(String, DeliverableStatus)],
    limit: usize,
) -> Vec<Commitment> {
    let finished = |code: &str| {
        states.iter().any(|(c, s)| {
            c == code
                && matches!(
                    s,
                    DeliverableStatus::Accepted | DeliverableStatus::Cancelled
                )
        })
    };
    let mut out: Vec<Commitment> = scope
        .deliverables
        .iter()
        .filter(|d| !finished(&d.code))
        .filter_map(|d| {
            d.due.map(|due| Commitment {
                kind: CommitmentKind::Deliverable,
                code: d.code.clone(),
                title: d.title.clone(),
                due,
            })
        })
        .collect();
    for m in &scope.milestones {
        let linked: Vec<&DeliverableDraft> = scope
            .deliverables
            .iter()
            .filter(|d| d.milestone.as_deref() == Some(m.code.as_str()))
            .collect();
        if linked.is_empty() || linked.iter().any(|d| !finished(&d.code)) {
            out.push(Commitment {
                kind: CommitmentKind::Milestone,
                code: m.code.clone(),
                title: m.name.clone(),
                due: m.target,
            });
        }
    }
    out.sort_by(|a, b| (a.due, &a.code).cmp(&(b.due, &b.code)));
    out.truncate(limit);
    out
}
