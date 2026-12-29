//! Cotações privadas e seleção de fornecedores (issue 22). Nenhum campo aqui concede
//! autorização: o servidor revalida empresa, vínculo no orçamento, ato, versão, situação,
//! prazo, cálculo e sigilo. Dinheiro, quantidade e preço vão como texto decimal com ponto
//! (`1234.56`); datas como `AAAA-MM-DD`; o prazo de envio como `AAAA-MM-DDTHH:MM` no
//! horário de Brasília.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use canteiro_domain::quotation::{Criterion, EqualizationMethod, LineStatus};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QuotationContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Linha da proposta como digitada: preço só para item cotado.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LineInput {
    pub item_id: String,
    pub status: LineStatus,
    #[serde(default)]
    pub unit_price: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProposalInput {
    #[serde(default)]
    pub valid_until: String,
    #[serde(default)]
    pub execution_days: String,
    #[serde(default)]
    pub payment_terms: String,
    #[serde(default)]
    pub exclusions: String,
    /// Total que o fornecedor declara (opcional); o quadro usa o total calculado.
    #[serde(default)]
    pub declared_total: String,
    #[serde(default)]
    pub lines: Vec<LineInput>,
}

/// Atos de quem conduz ou aprova a cotação.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum QuotationCommand {
    Create {
        context: QuotationContext,
        budget_id: String,
        revision_id: String,
        title: String,
        #[serde(default)]
        criteria: String,
        #[serde(default)]
        requested_days: String,
        hide_internal_prices: bool,
        /// Serviços da revisão; vazio para todos.
        #[serde(default)]
        item_ids: Vec<String>,
    },
    EditDraft {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        title: String,
        #[serde(default)]
        criteria: String,
        #[serde(default)]
        requested_days: String,
        hide_internal_prices: bool,
    },
    Invite {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        supplier_id: String,
        responder_email: String,
    },
    Withdraw {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        invitation_id: String,
        invitation_version: i64,
        reason: String,
    },
    Open {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        deadline: String,
    },
    Extend {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        deadline: String,
    },
    Close {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
    },
    /// Proposta recebida fora do sistema, registrada com o documento recebido.
    Record {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        invitation_id: String,
        expected_number: i32,
        proposal: ProposalInput,
        document_ids: Vec<String>,
    },
    Equalize {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        proposal_id: String,
        item_id: String,
        method: EqualizationMethod,
        #[serde(default)]
        amount: String,
        #[serde(default)]
        reason: String,
    },
    Confirm {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        comparison_hash: String,
    },
    Propose {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        comparison_hash: String,
        proposal_id: String,
        criteria: Vec<Criterion>,
        reasons: String,
        #[serde(default)]
        not_lowest_reason: String,
        #[serde(default)]
        single_reason: String,
    },
    Decide {
        context: QuotationContext,
        request_id: String,
        decision_id: String,
        expected_version: i64,
        approve: bool,
        #[serde(default)]
        reason: String,
        comparison_hash: String,
    },
    NewRound {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        revision_id: String,
        reason: String,
    },
    Cancel {
        context: QuotationContext,
        request_id: String,
        expected_version: i64,
        reason: String,
    },
}

/// Atos de quem responde pelo fornecedor, só no próprio convite.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum SupplierCommand {
    Submit {
        context: QuotationContext,
        invitation_id: String,
        /// Número da versão vigente que a pessoa viu (0 quando ainda não enviou).
        expected_number: i32,
        proposal: ProposalInput,
    },
    Withdraw {
        context: QuotationContext,
        invitation_id: String,
        expected_number: i32,
    },
    Decline {
        context: QuotationContext,
        invitation_id: String,
        expected_version: i64,
        reason: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct QuotationAbilities {
    pub manage: bool,
    pub approve: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RequestSummary {
    pub id: String,
    pub title: String,
    pub round: i32,
    pub state: String,
    pub state_label: String,
    pub deadline_label: String,
    pub stale: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ItemView {
    pub id: String,
    pub position: i32,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    /// Só para quem conduz ou aprova, ou para o fornecedor quando o comprador mostra.
    pub internal_unit_price: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct LineView {
    pub item_id: String,
    pub status: LineStatus,
    pub status_label: String,
    pub unit_price: Option<String>,
    pub line_total: Option<String>,
    pub note: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProposalView {
    pub id: String,
    pub number: i32,
    pub source_label: String,
    pub state: String,
    pub state_label: String,
    pub valid_until: String,
    pub execution_days: i32,
    pub payment_terms: String,
    pub exclusions: String,
    pub declared_total: Option<String>,
    pub computed_total: String,
    pub submitted_at: String,
    pub lines: Vec<LineView>,
    pub documents: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct InvitationView {
    pub id: String,
    pub supplier: String,
    pub responder_email: String,
    pub state: String,
    pub state_label: String,
    pub state_reason: Option<String>,
    /// Resultado derivado: aguardando, enviada, declinou, retirado, escolhida.
    pub outcome_label: String,
    pub version: i64,
    pub current_number: i32,
    pub proposals: Vec<ProposalView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EqualizationView {
    pub method: EqualizationMethod,
    pub method_label: String,
    pub amount: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CellView {
    pub proposal_id: String,
    pub status: LineStatus,
    pub unit_price: Option<String>,
    pub line_total: Option<String>,
    pub equalization: Option<EqualizationView>,
    /// Valor de cada método para este item faltante (vazio quando não se aplica).
    pub suggestions: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RowView {
    pub item_id: String,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub cells: Vec<CellView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ColumnView {
    pub proposal_id: String,
    pub supplier: String,
    pub number: i32,
    pub quoted_total: String,
    pub equalized_total: Option<String>,
    pub missing: usize,
    pub pending_equalization: usize,
    pub execution_days: i32,
    pub valid_until: String,
    pub expired: bool,
    pub divergences: Vec<String>,
    pub rank: Option<usize>,
    pub tie: bool,
    pub lowest: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ComparisonView {
    pub hash: String,
    pub confirmed: bool,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<String>,
    pub columns: Vec<ColumnView>,
    pub rows: Vec<RowView>,
    pub lowest: Option<String>,
    pub comparable: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DecisionView {
    pub id: String,
    pub proposal_id: String,
    pub supplier: String,
    pub amount: String,
    pub criteria: Vec<String>,
    pub reasons: String,
    pub not_lowest_reason: String,
    pub single_reason: String,
    pub state: String,
    pub state_label: String,
    pub proposed_by: String,
    pub proposed_at: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<String>,
    pub decision_reason: Option<String>,
    pub version: i64,
    /// Aprovada, com escopo atual: pronta para formalizar o contrato (que não é criado aqui).
    pub ready_for_contract: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RequestDetail {
    pub id: String,
    pub title: String,
    pub criteria: String,
    pub requested_days: Option<i32>,
    pub hide_internal_prices: bool,
    pub round: i32,
    pub previous_id: Option<String>,
    pub round_reason: Option<String>,
    pub state: String,
    pub state_label: String,
    pub version: i64,
    pub deadline_input: String,
    pub deadline_label: String,
    pub revision_label: String,
    pub stale: bool,
    /// A revisão cotada voltou para conferência ou foi desaprovada depois da cotação: a
    /// escolha desta cotação não vira contrato (revisão 025-fix, I-1).
    #[serde(default)]
    pub origin_changed: bool,
    pub cancel_reason: Option<String>,
    pub items: Vec<ItemView>,
    pub invitations: Vec<InvitationView>,
    pub comparison: Option<ComparisonView>,
    pub decisions: Vec<DecisionView>,
    /// Documentos ativos da categoria Proposta de fornecedor deste orçamento.
    pub documents: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct QuotationState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub budgets: Vec<Choice>,
    pub selected_budget: Option<String>,
    pub abilities: QuotationAbilities,
    /// Revisões finalizadas ou aprovadas do orçamento (base de nova cotação).
    pub revisions: Vec<Choice>,
    /// Serviços da revisão escolhida para nova cotação.
    pub revision_items: Vec<Choice>,
    pub suppliers: Vec<Choice>,
    pub requests: Vec<RequestSummary>,
    pub detail: Option<RequestDetail>,
    pub criteria: Vec<Choice>,
    pub methods: Vec<Choice>,
    pub ruleset: String,
    pub today: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct QuotationResponse {
    pub state: QuotationState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SupplierInvitation {
    pub invitation_id: String,
    pub supplier: String,
    pub title: String,
    pub criteria: String,
    pub requested_days: Option<i32>,
    pub round: i32,
    pub state_label: String,
    /// Aceita envio agora (aberta, antes do prazo, convite ativo).
    pub open: bool,
    pub declined: bool,
    pub deadline_label: String,
    pub version: i64,
    pub current_number: i32,
    pub items: Vec<ItemView>,
    pub proposals: Vec<ProposalView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SupplierState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub invitations: Vec<SupplierInvitation>,
    pub today: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SupplierResponse {
    pub state: SupplierState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}

impl QuotationCommand {
    pub fn context(&self) -> &QuotationContext {
        match self {
            Self::Create { context, .. }
            | Self::EditDraft { context, .. }
            | Self::Invite { context, .. }
            | Self::Withdraw { context, .. }
            | Self::Open { context, .. }
            | Self::Extend { context, .. }
            | Self::Close { context, .. }
            | Self::Record { context, .. }
            | Self::Equalize { context, .. }
            | Self::Confirm { context, .. }
            | Self::Propose { context, .. }
            | Self::Decide { context, .. }
            | Self::NewRound { context, .. }
            | Self::Cancel { context, .. } => context,
        }
    }
    /// Solicitação do ato; `None` só na criação.
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Create { .. } => None,
            Self::EditDraft { request_id, .. }
            | Self::Invite { request_id, .. }
            | Self::Withdraw { request_id, .. }
            | Self::Open { request_id, .. }
            | Self::Extend { request_id, .. }
            | Self::Close { request_id, .. }
            | Self::Record { request_id, .. }
            | Self::Equalize { request_id, .. }
            | Self::Confirm { request_id, .. }
            | Self::Propose { request_id, .. }
            | Self::Decide { request_id, .. }
            | Self::NewRound { request_id, .. }
            | Self::Cancel { request_id, .. } => Some(request_id),
        }
    }
}

impl SupplierCommand {
    pub fn context(&self) -> &QuotationContext {
        match self {
            Self::Submit { context, .. }
            | Self::Withdraw { context, .. }
            | Self::Decline { context, .. } => context,
        }
    }
    pub fn invitation_id(&self) -> &str {
        match self {
            Self::Submit { invitation_id, .. }
            | Self::Withdraw { invitation_id, .. }
            | Self::Decline { invitation_id, .. } => invitation_id,
        }
    }
}
