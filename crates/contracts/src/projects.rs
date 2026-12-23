//! Projetos, entregas e responsáveis (issue 13). Nenhum campo aqui concede autorização:
//! o servidor revalida empresa, vínculo no projeto, ato, versão e situação, e valida de
//! novo o escopo com o mesmo código do domínio usado pelo navegador. Datas vão como
//! texto AAAA-MM-DD; não há valores monetários nesta etapa.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use canteiro_domain::projects::{
    ClosureKind, DeliverableStatus, Discipline, ProjectStatus, RevisionDiff, RevisionStatus,
    ScopeInput, StakeholderRole,
};
use serde::{Deserialize, Serialize};

/// Empresa e geração da seleção da sessão.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Cadastro do projeto como digitado. O nome só é informado na criação.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectInput {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub discipline: Option<Discipline>,
    #[serde(default)]
    pub discipline_label: String,
    #[serde(default)]
    pub objective: String,
    /// Obra vinculada (opcional): só obras que a pessoa consulta.
    #[serde(default)]
    pub work_id: String,
    #[serde(default)]
    pub enterprise_id: String,
    #[serde(default)]
    pub external_reference: String,
    /// `membro:<id>` ou `profissional:<id>`; vazio é sem responsável.
    #[serde(default)]
    pub responsible: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StakeholderInput {
    pub name: String,
    pub role: Option<StakeholderRole>,
    #[serde(default)]
    pub role_label: String,
    #[serde(default)]
    pub party_id: String,
    #[serde(default)]
    pub contact: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Start,
    Deliver,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectCommand {
    /// Cria a referência de acesso e o cadastro do projeto, sem obra nem contrato.
    CreateProject {
        context: ProjectContext,
        name: String,
        project: ProjectInput,
    },
    UpdateProject {
        context: ProjectContext,
        project_id: String,
        expected_version: i64,
        project: ProjectInput,
    },
    /// Grava o rascunho do escopo. `draft_version` 0 abre um rascunho novo a partir da
    /// revisão vigente; senão é a versão do rascunho que a pessoa viu.
    SaveScopeDraft {
        context: ProjectContext,
        project_id: String,
        draft_version: i64,
        scope: ScopeInput,
    },
    DiscardScopeDraft {
        context: ProjectContext,
        project_id: String,
        revision: i64,
        draft_version: i64,
        reason: String,
    },
    /// Aprova a revisão conferida, na versão exata mostrada.
    ApproveScope {
        context: ProjectContext,
        project_id: String,
        revision: i64,
        draft_version: i64,
    },
    StartExecution {
        context: ProjectContext,
        project_id: String,
        expected_version: i64,
    },
    CloseProject {
        context: ProjectContext,
        project_id: String,
        expected_version: i64,
        kind: ClosureKind,
        reason: String,
    },
    SetDeliverableProgress {
        context: ProjectContext,
        project_id: String,
        deliverable_id: String,
        expected_version: i64,
        to: Progress,
    },
    /// Aceite ou devolução da entrega entregue, com cada critério conferido.
    DecideDeliverable {
        context: ProjectContext,
        project_id: String,
        deliverable_id: String,
        expected_version: i64,
        revision: i64,
        accept: bool,
        criteria_checks: Vec<bool>,
        #[serde(default)]
        note: String,
    },
    SaveStakeholder {
        context: ProjectContext,
        project_id: String,
        /// Vazio inclui uma parte interessada.
        #[serde(default)]
        stakeholder_id: String,
        #[serde(default)]
        expected_version: i64,
        stakeholder: StakeholderInput,
    },
    DeactivateStakeholder {
        context: ProjectContext,
        project_id: String,
        stakeholder_id: String,
        expected_version: i64,
    },
    RecordDecision {
        context: ProjectContext,
        project_id: String,
        summary: String,
        decided_on: String,
    },
}

impl ProjectCommand {
    pub fn context(&self) -> &ProjectContext {
        match self {
            Self::CreateProject { context, .. }
            | Self::UpdateProject { context, .. }
            | Self::SaveScopeDraft { context, .. }
            | Self::DiscardScopeDraft { context, .. }
            | Self::ApproveScope { context, .. }
            | Self::StartExecution { context, .. }
            | Self::CloseProject { context, .. }
            | Self::SetDeliverableProgress { context, .. }
            | Self::DecideDeliverable { context, .. }
            | Self::SaveStakeholder { context, .. }
            | Self::DeactivateStakeholder { context, .. }
            | Self::RecordDecision { context, .. } => context,
        }
    }

    /// Projeto afetado, quando o ato é sobre um projeto existente.
    pub fn project_id(&self) -> Option<&str> {
        match self {
            Self::CreateProject { .. } => None,
            Self::UpdateProject { project_id, .. }
            | Self::SaveScopeDraft { project_id, .. }
            | Self::DiscardScopeDraft { project_id, .. }
            | Self::ApproveScope { project_id, .. }
            | Self::StartExecution { project_id, .. }
            | Self::CloseProject { project_id, .. }
            | Self::SetDeliverableProgress { project_id, .. }
            | Self::DecideDeliverable { project_id, .. }
            | Self::SaveStakeholder { project_id, .. }
            | Self::DeactivateStakeholder { project_id, .. }
            | Self::RecordDecision { project_id, .. } => Some(project_id),
        }
    }
}

/// O que a pessoa pode fazer agora nesta empresa ou neste projeto. Só habilita botões;
/// o servidor confere de novo em cada ato.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProjectAbilities {
    /// Administrador com verificação em duas etapas: cria projetos.
    pub administer: bool,
    pub mfa: bool,
    pub manage: bool,
    pub approve: bool,
    pub accept: bool,
    pub record: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProjectRow {
    pub id: String,
    pub code: String,
    pub name: String,
    pub discipline: String,
    pub status: ProjectStatus,
    pub status_label: String,
    /// "05/04/2026 · E-01 Projeto legal (vence em 3 dias)" ou vazio.
    pub next_commitment: String,
    /// "2 de 5 entregas pendentes".
    pub pending: String,
    pub work: String,
    pub external_reference: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DeliverableView {
    /// Vazio para entrega ainda só no rascunho.
    pub id: String,
    pub code: String,
    pub title: String,
    pub description: String,
    pub discipline: String,
    pub responsible: String,
    pub responsible_without_login: bool,
    pub due: String,
    pub due_note: String,
    pub milestone: String,
    pub criteria: Vec<String>,
    pub status: Option<DeliverableStatus>,
    pub status_label: String,
    pub version: i64,
    /// "Aceita em 12/03/2026 por ... na revisão 2. Responsável: ..."
    pub decision: String,
    pub ready: bool,
    /// A pessoa que consulta registrou a entrega ou responde por ela: não decide o aceite.
    #[serde(default)]
    pub own: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MilestoneView {
    pub code: String,
    pub name: String,
    pub target: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RevisionView {
    pub number: i64,
    pub status: RevisionStatus,
    pub status_label: String,
    pub version: i64,
    pub based_on: Option<i64>,
    /// "Aprovada em 12/03/2026 por ..." ou "Rascunho de ... atualizado em ...".
    pub summary: String,
    pub editors: Vec<String>,
    pub scope: ScopeInput,
    pub deliverables: Vec<DeliverableView>,
    pub milestones: Vec<MilestoneView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RevisionSummary {
    pub number: i64,
    pub status_label: String,
    pub summary: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CommitmentView {
    pub due: String,
    pub code: String,
    pub title: String,
    pub milestone: bool,
    pub note: String,
    pub late: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct StakeholderView {
    pub id: String,
    pub version: i64,
    pub input: StakeholderInput,
    pub role_label: String,
    pub party: String,
    pub active: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DecisionView {
    pub sequence: i64,
    pub kind_label: String,
    pub summary: String,
    pub decided_on: String,
    pub author: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProjectDetail {
    pub row: ProjectRow,
    pub version: i64,
    pub input: ProjectInput,
    pub abilities: ProjectAbilities,
    pub work: String,
    pub enterprise: String,
    pub responsible: String,
    pub closure: String,
    /// Revisão vigente (aprovada), se houver.
    pub current: Option<RevisionView>,
    /// Rascunho aberto, para quem gere ou aprova o projeto.
    pub draft: Option<RevisionView>,
    /// O que impede aprovar o rascunho, em texto para a pessoa; vazio se nada.
    pub blockers: String,
    pub diff: Option<RevisionDiff>,
    /// Revisão anterior consultada pelo endereço (`revisao`), somente leitura.
    pub viewed: Option<RevisionView>,
    pub revisions: Vec<RevisionSummary>,
    pub commitments: Vec<CommitmentView>,
    pub stakeholders: Vec<StakeholderView>,
    pub decisions: Vec<DecisionView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProjectFilters {
    pub text: String,
    pub status: Option<ProjectStatus>,
    pub discipline: Option<Discipline>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProjectState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub abilities: ProjectAbilities,
    pub filters: ProjectFilters,
    pub projects: Vec<ProjectRow>,
    /// Projetos visíveis depois dos filtros.
    pub total: i64,
    pub detail: Option<ProjectDetail>,
    /// Obras que a pessoa consulta, para vincular.
    pub works: Vec<Choice>,
    /// Empreendimentos das obras visíveis (todos para o administrador).
    pub enterprises: Vec<Choice>,
    /// Membros e profissionais ativos, para responsável (projeto aberto ou criação).
    pub responsibles: Vec<Choice>,
    /// Clientes e fornecedores ativos, para parte interessada.
    pub parties: Vec<Choice>,
    /// Data de hoje no servidor (AAAA-MM-DD), para prazos.
    pub today: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProjectResponse {
    pub state: ProjectState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
