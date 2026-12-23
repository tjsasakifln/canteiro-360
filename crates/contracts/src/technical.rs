//! ART, RRT, licenças e obrigações técnicas (issue 14). Nenhum campo aqui concede
//! autorização: o servidor revalida empresa, vínculo na referência, ato, versão e situação
//! e faz a avaliação das exigências. Datas vão como texto AAAA-MM-DD e o valor segurado
//! como texto decimal; nada afirma autenticação pelo conselho.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use canteiro_domain::technical::{
    Activity, BasisKind, ExceptionStatus, Gate, Origin, RecordKind, RecordStatus, Relation,
    Requirement,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TechnicalContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Registro técnico como digitado.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecordInput {
    pub kind: Option<RecordKind>,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub council_uf: String,
    #[serde(default)]
    pub professional_id: String,
    #[serde(default)]
    pub issuer: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub activities: Vec<Activity>,
    /// Valor segurado ou garantido, texto decimal com até duas casas (opcional).
    #[serde(default)]
    pub amount: String,
    #[serde(default)]
    pub registered_on: String,
    #[serde(default)]
    pub valid_from: String,
    #[serde(default)]
    pub valid_until: String,
    /// Versão aceita de um documento da mesma referência (opcional na criação).
    #[serde(default)]
    pub document_version_id: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DesignationInput {
    #[serde(default)]
    pub professional_id: String,
    pub activity: Option<Activity>,
    #[serde(default)]
    pub position: String,
    #[serde(default)]
    pub party_id: String,
    #[serde(default)]
    pub starts_on: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ObligationInput {
    pub requirement: Option<Requirement>,
    pub activity: Option<Activity>,
    pub gate: Option<Gate>,
    pub origin: Option<Origin>,
    #[serde(default)]
    pub source_code: String,
    #[serde(default)]
    pub source_location: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExceptionInput {
    #[serde(default)]
    pub obligation_id: String,
    #[serde(default)]
    pub obligation_version: i64,
    pub basis_kind: Option<BasisKind>,
    #[serde(default)]
    pub basis_source_code: String,
    #[serde(default)]
    pub basis_location: String,
    #[serde(default)]
    pub basis_document_version_id: String,
    #[serde(default)]
    pub justification: String,
    #[serde(default)]
    pub valid_until: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum TechnicalCommand {
    CreateRecord {
        context: TechnicalContext,
        scope_id: String,
        record: RecordInput,
    },
    AttachDocument {
        context: TechnicalContext,
        scope_id: String,
        record_id: String,
        expected_version: i64,
        document_version_id: String,
    },
    EndRecord {
        context: TechnicalContext,
        scope_id: String,
        record_id: String,
        expected_version: i64,
        ended_on: String,
        reason: String,
    },
    InvalidateRecord {
        context: TechnicalContext,
        scope_id: String,
        record_id: String,
        expected_version: i64,
        reason: String,
    },
    /// Consulta ao conselho ou ao emissor feita por uma pessoa, com fonte e evidência.
    RecordCheck {
        context: TechnicalContext,
        scope_id: String,
        record_id: String,
        checked_on: String,
        source: String,
        evidence_version_id: String,
        #[serde(default)]
        note: String,
    },
    /// `from_record` substitui (ou se liga a) `to_record` a partir de `effective_on`.
    RelateRecords {
        context: TechnicalContext,
        scope_id: String,
        from_record: String,
        to_record: String,
        relation: Relation,
        effective_on: String,
        reason: String,
    },
    Designate {
        context: TechnicalContext,
        scope_id: String,
        designation: DesignationInput,
    },
    EndDesignation {
        context: TechnicalContext,
        scope_id: String,
        designation_id: String,
        expected_version: i64,
        ends_on: String,
        reason: String,
    },
    DefineObligation {
        context: TechnicalContext,
        scope_id: String,
        obligation: ObligationInput,
    },
    RetireObligation {
        context: TechnicalContext,
        scope_id: String,
        obligation_id: String,
        expected_version: i64,
        reason: String,
    },
    RequestException {
        context: TechnicalContext,
        scope_id: String,
        exception: ExceptionInput,
    },
    DecideException {
        context: TechnicalContext,
        scope_id: String,
        exception_id: String,
        expected_version: i64,
        approve: bool,
        #[serde(default)]
        note: String,
    },
    RevokeException {
        context: TechnicalContext,
        scope_id: String,
        exception_id: String,
        expected_version: i64,
        reason: String,
    },
}

impl TechnicalCommand {
    pub fn context(&self) -> &TechnicalContext {
        match self {
            Self::CreateRecord { context, .. }
            | Self::AttachDocument { context, .. }
            | Self::EndRecord { context, .. }
            | Self::InvalidateRecord { context, .. }
            | Self::RecordCheck { context, .. }
            | Self::RelateRecords { context, .. }
            | Self::Designate { context, .. }
            | Self::EndDesignation { context, .. }
            | Self::DefineObligation { context, .. }
            | Self::RetireObligation { context, .. }
            | Self::RequestException { context, .. }
            | Self::DecideException { context, .. }
            | Self::RevokeException { context, .. } => context,
        }
    }

    pub fn scope_id(&self) -> &str {
        match self {
            Self::CreateRecord { scope_id, .. }
            | Self::AttachDocument { scope_id, .. }
            | Self::EndRecord { scope_id, .. }
            | Self::InvalidateRecord { scope_id, .. }
            | Self::RecordCheck { scope_id, .. }
            | Self::RelateRecords { scope_id, .. }
            | Self::Designate { scope_id, .. }
            | Self::EndDesignation { scope_id, .. }
            | Self::DefineObligation { scope_id, .. }
            | Self::RetireObligation { scope_id, .. }
            | Self::RequestException { scope_id, .. }
            | Self::DecideException { scope_id, .. }
            | Self::RevokeException { scope_id, .. } => scope_id,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct TechnicalAbilities {
    pub administer: bool,
    pub manage: bool,
    pub approve: bool,
}

/// Uma exigência avaliada na data e no evento escolhidos.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PendingRow {
    pub obligation_id: String,
    pub requirement: String,
    pub activity: String,
    pub gate: String,
    /// `satisfied`, `excepted` ou `pending`.
    pub state: String,
    pub state_label: String,
    pub blocking: bool,
    /// O que falta, em frases acionáveis.
    pub missing: Vec<String>,
    pub satisfied_by: String,
    pub notice: String,
    /// Quem pode resolver: o ato exigido e, para quem gere ou aprova, as pessoas.
    pub resolver: String,
    pub origin: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RecordView {
    pub id: String,
    pub kind: RecordKind,
    pub kind_label: String,
    pub number: String,
    pub council: String,
    pub professional: String,
    pub issuer: String,
    pub description: String,
    pub activities: String,
    pub amount: String,
    pub registered_on: String,
    pub period: String,
    pub status: RecordStatus,
    pub status_label: String,
    /// "Substituído por ... a partir de ...", ligações e prazo de registro.
    pub notes: Vec<String>,
    pub document: String,
    /// Consultas ao conselho registradas; anexar arquivo não marca consulta.
    pub checks: Vec<String>,
    pub version: i64,
    pub has_document: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DesignationView {
    pub id: String,
    pub professional: String,
    pub registration: String,
    pub activity: String,
    pub position: String,
    pub company: String,
    pub period: String,
    pub open: bool,
    pub version: i64,
    pub recorded_by: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ObligationView {
    pub id: String,
    pub version: i64,
    pub label: String,
    pub requirement: Requirement,
    pub activity: Activity,
    pub gate: Gate,
    pub origin: String,
    pub note: String,
    pub active: bool,
    pub retire_reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ExceptionView {
    pub id: String,
    pub version: i64,
    pub obligation: String,
    pub basis: String,
    pub justification: String,
    pub valid_until: String,
    pub status: ExceptionStatus,
    pub status_label: String,
    pub requested_by: String,
    pub decision: String,
    pub own: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SourceView {
    pub code: String,
    pub label: String,
    pub nature: String,
    pub location: String,
    pub url: String,
    pub verified: bool,
    /// Pode fundamentar uma exceção por norma (fontes do SICOP nunca podem).
    pub legal_basis: bool,
    /// Pode ser citada como origem de exigência (fontes do SICOP nunca podem).
    #[serde(default)]
    pub origin_source: bool,
}

/// Responsável técnico por atividade (ORC24): quem responde não é quem digitou.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReportRow {
    pub activity: String,
    pub professional: String,
    pub registration: String,
    pub position: String,
    pub company: String,
    pub records: String,
    pub recorded_by: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TechnicalDetail {
    pub scope_id: String,
    pub scope_label: String,
    pub abilities: TechnicalAbilities,
    /// Data e evento da avaliação mostrada.
    pub evaluated_on: String,
    pub gate: Option<Gate>,
    /// Resultado do evento escolhido: permitido, bloqueios e avisos.
    pub gate_summary: String,
    pub pending: Vec<PendingRow>,
    pub alerts: Vec<String>,
    pub records: Vec<RecordView>,
    pub designations: Vec<DesignationView>,
    pub obligations: Vec<ObligationView>,
    pub exceptions: Vec<ExceptionView>,
    pub report: Vec<ReportRow>,
    /// Profissionais ativos (só para quem gere e consulta cadastros).
    pub professionals: Vec<Choice>,
    /// Empresas cadastradas (só para quem gere e consulta cadastros).
    pub parties: Vec<Choice>,
    /// Versões aceitas de documentos ativos da referência.
    pub documents: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TechnicalState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    /// Referências que a pessoa consulta.
    pub scopes: Vec<Choice>,
    pub detail: Option<TechnicalDetail>,
    pub sources: Vec<SourceView>,
    pub ruleset: String,
    pub today: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TechnicalResponse {
    pub state: TechnicalState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
