//! Histórico, edição protegida e comunicações. Nenhum campo aqui concede autorização.
use crate::organizations::OrganizationSummary;
pub use canteiro_domain::concurrency::{ComparisonState, FieldComparison, FieldValue};
use serde::{Deserialize, Serialize};

/// Empresa e geração da seleção da sessão. A versão do registro vai no próprio comando.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HistoryContext {
    pub organization_id: String,
    pub context_version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum HistoryCommand {
    StartEdit {
        context: HistoryContext,
    },
    RenewEdit {
        context: HistoryContext,
        lease_id: String,
    },
    CancelEdit {
        context: HistoryContext,
        lease_id: String,
    },
    SaveOrganization {
        context: HistoryContext,
        lease_id: String,
        expected_version: i64,
        name: String,
        reason: String,
    },
    RetryDelivery {
        context: HistoryContext,
        message_id: String,
        message_version: i64,
    },
}
impl HistoryCommand {
    pub fn context(&self) -> &HistoryContext {
        match self {
            Self::StartEdit { context }
            | Self::RenewEdit { context, .. }
            | Self::CancelEdit { context, .. }
            | Self::SaveOrganization { context, .. }
            | Self::RetryDelivery { context, .. } => context,
        }
    }
}

/// Versão salva de um registro, com autoria e instante conhecidos pela auditoria.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RecordSnapshot {
    pub entity_type: String,
    pub entity_id: String,
    pub version: i64,
    pub fields: Vec<FieldValue>,
    pub saved_by: Option<String>,
    pub saved_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EditAllocationView {
    pub holder_email: String,
    pub mine: bool,
    /// Presente somente para quem detém a alocação.
    pub lease_id: Option<String>,
    pub base_version: i64,
    pub acquired_at: String,
    pub expires_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ChangeView {
    pub label: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AuditEventView {
    pub sequence: i64,
    pub recorded_at: String,
    pub occurred_at: String,
    /// O fato ocorreu antes do registro (inclusão tardia).
    pub late: bool,
    pub author: String,
    pub origin: String,
    pub action: String,
    pub action_label: String,
    pub entity_label: String,
    pub entity_id: Option<String>,
    pub version: Option<i64>,
    pub previous_version: Option<i64>,
    pub reason: String,
    pub changes: Vec<ChangeView>,
    pub hash_prefix: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ChainView {
    pub checked: i64,
    pub head: i64,
    pub intact: bool,
    pub first_break: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CommunicationView {
    pub id: String,
    pub topic: String,
    pub status: String,
    pub status_label: String,
    pub attempts: i32,
    pub error_label: Option<String>,
    pub created_at: String,
    pub delivered_at: Option<String>,
    pub next_attempt_at: Option<String>,
    pub version: i64,
    /// Pode ser recolocada na fila por esta tela. A advertência de qualidade não pode:
    /// o reenvio é nova tentativa, pela ficha da advertência (revisão 029, B1).
    #[serde(default)]
    pub retry: bool,
    /// Orientação quando não há reenvio por esta tela.
    #[serde(default)]
    pub retry_hint: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct NoticeView {
    pub title: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct HistoryState {
    pub current_user_id: String,
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub mfa_verified: bool,
    /// Relatório completo da empresa e comunicações: administrador com verificação em duas etapas.
    pub full_history: bool,
    pub can_edit: bool,
    pub record: Option<RecordSnapshot>,
    pub allocation: Option<EditAllocationView>,
    pub events: Vec<AuditEventView>,
    pub total_events: i64,
    pub offset: i64,
    pub chain: Option<ChainView>,
    pub communications: Vec<CommunicationView>,
    pub notices: Vec<NoticeView>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HistoryResponse {
    pub state: HistoryState,
    pub csrf: String,
    pub message: String,
    /// Resposta de uma repetição confirmada da mesma operação.
    #[serde(default)]
    pub replayed: bool,
}

/// Falha com a versão salva atual quando a recusa decorre de versão antiga.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct HistoryFailure {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub current: Option<Box<RecordSnapshot>>,
}
