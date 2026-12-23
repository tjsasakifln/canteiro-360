//! Caixa de pendências (issue 15). Textos e prioridade vêm prontos do servidor; o
//! cliente só exibe. Nenhum comando desta caixa executa ato de negócio.
use crate::parties::Choice;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InboxContext {
    pub organization_id: String,
    pub context_version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxOrganization {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxItemView {
    pub id: String,
    pub version: i64,
    /// Endereço interno do próprio item: `/pendencias/{empresa}/{item}`.
    pub link: String,
    pub category: String,
    pub category_label: String,
    pub impact_label: String,
    pub essential: bool,
    pub title: String,
    pub context: String,
    /// Por que o item é desta pessoa.
    pub reason: String,
    pub due_text: String,
    pub group: String,
    pub occurrences_text: Option<String>,
    pub forwarded_text: Option<String>,
    /// Situação da comunicação, separada do registro na caixa.
    pub recorded_text: String,
    pub communication_text: String,
    pub communication_state: String,
    /// Tela do módulo onde o ato é feito, por navegação comum.
    pub destination: Option<String>,
    pub destination_label: String,
    pub status: String,
    pub status_label: String,
    pub muted: bool,
    pub can_mute: bool,
    pub mute_note: String,
    pub can_dismiss: bool,
    pub can_forward: bool,
    pub forward_candidates: Vec<Choice>,
    /// Por que não há a quem encaminhar, quando o item poderia ser encaminhado.
    pub forward_hint: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxGroup {
    pub title: String,
    pub items: Vec<InboxItemView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PreferenceView {
    pub category: String,
    pub label: String,
    pub quiet: bool,
    pub version: i64,
    pub note: String,
    /// Texto da opção de silenciar.
    pub toggle_label: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxCounts {
    pub open: u32,
    pub overdue: u32,
    pub muted: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxState {
    pub organization: Option<InboxOrganization>,
    pub context_version: i64,
    pub today: String,
    pub counts: InboxCounts,
    pub groups: Vec<InboxGroup>,
    pub closed: Vec<InboxItemView>,
    pub preferences: Vec<PreferenceView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxResponse {
    pub state: InboxState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
}

/// Resposta do link de um item. Item inexistente, de outra pessoa ou sem acesso recebe a
/// mesma resposta de indisponível.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxItemResponse {
    pub item: InboxItemView,
    pub organization: InboxOrganization,
    pub csrf: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InboxSummary {
    pub open: u32,
    pub overdue: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum InboxCommand {
    Forward {
        context: InboxContext,
        item_id: String,
        item_version: i64,
        to_user_id: String,
        note: String,
    },
    Mute {
        context: InboxContext,
        item_id: String,
        item_version: i64,
    },
    Unmute {
        context: InboxContext,
        item_id: String,
        item_version: i64,
    },
    Dismiss {
        context: InboxContext,
        item_id: String,
        item_version: i64,
    },
    SetPreference {
        context: InboxContext,
        category: String,
        quiet: bool,
        expected_version: i64,
    },
}

impl InboxCommand {
    pub fn context(&self) -> &InboxContext {
        match self {
            InboxCommand::Forward { context, .. }
            | InboxCommand::Mute { context, .. }
            | InboxCommand::Unmute { context, .. }
            | InboxCommand::Dismiss { context, .. }
            | InboxCommand::SetPreference { context, .. } => context,
        }
    }
}
