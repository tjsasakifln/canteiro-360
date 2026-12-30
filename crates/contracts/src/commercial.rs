//! Comandos e projeções da contratação privada. Total e identidade do ator são calculados no servidor.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::{Contract, ContractDraft, IncidenceInput},
    quotes::{
        OfferedItem, ProposalAttachment, ProposalComparison, SelectedProposal, SupplierInvitation,
        SupplierQuote,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommercialRecordKind {
    Quote,
    Contract,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommercialCommand {
    pub context: ReliabilityScope,
    pub scope_id: EntityId,
    pub entity_id: EntityId,
    pub expected_version: Option<i64>,
    pub operation_key: String,
    pub reason: String,
    pub change: CommercialChange,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommercialChange {
    CreateQuote {
        budget_version: i64,
        variation_id: String,
        opens_on: CivilDate,
        closes_on: CivilDate,
        invitations: Vec<SupplierInvitation>,
        publish_reference_prices: bool,
    },
    ReconfirmQuote {
        budget_version: i64,
        opens_on: CivilDate,
        closes_on: CivilDate,
    },
    SubmitProposal {
        valid_until: CivilDate,
        lead_time_days: u32,
        items: Vec<OfferedItem>,
        exclusions: Vec<String>,
        attachments: Vec<ProposalAttachment>,
    },
    ProposeSupplier {
        proposal_id: EntityId,
        acknowledged_exclusions: bool,
    },
    SelectSupplier,
    CreateContract {
        draft: Box<ContractDraft>,
        quote: Option<SelectedQuoteRef>,
    },
    UpdateContract {
        draft: Box<ContractDraft>,
    },
    BindBudget {
        budget_scope: EntityId,
        budget_version: i64,
        variation_id: String,
        priced_on: CivilDate,
        origins: BTreeMap<String, String>,
        incidences: Vec<IncidenceInput>,
    },
    Formalize,
    RecordPending {
        effective_on: CivilDate,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedQuoteRef {
    pub scope_id: EntityId,
    pub id: EntityId,
    pub version: i64,
}

#[derive(Debug, Serialize)]
pub struct CommercialReply {
    pub version: i64,
    pub repeated: bool,
}

#[derive(Debug, Serialize)]
pub struct CommercialContext {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization_name: String,
    pub records: Vec<CommercialListing>,
    pub budget_scopes: Vec<CommercialChoice>,
    pub contract_scopes: Vec<CommercialChoice>,
    pub party_choices: Vec<CommercialChoice>,
    pub work_choices: Vec<CommercialChoice>,
}

#[derive(Debug, Serialize)]
pub struct CommercialChoice {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct CommercialListing {
    pub kind: CommercialRecordKind,
    pub scope_id: EntityId,
    pub id: EntityId,
    pub title: String,
    pub version: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct BuyerQuote {
    pub version: i64,
    pub scope_id: EntityId,
    pub id: EntityId,
    pub budget_version: u32,
    pub live_budget_version: u32,
    pub variation_id: String,
    pub proposals: Vec<ProposalComparison>,
    pub selection: Option<Box<SelectedProposal>>,
    pub pending_reason: Option<String>,
    pub pending_proposal: Option<EntityId>,
    pub can_edit: bool,
    pub can_decide: bool,
}

#[derive(Debug, Serialize)]
pub struct SupplierQuoteView {
    // Não expor a versão interna, que aumenta quando outro fornecedor envia proposta.
    pub quote: SupplierQuote,
    pub own_proposal: Option<canteiro_domain::quotes::ProposalInput>,
    pub open: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "role", content = "quote", rename_all = "snake_case")]
pub enum QuoteView {
    Buyer(BuyerQuote),
    Supplier(SupplierQuoteView),
}

#[derive(Debug, Serialize)]
pub struct ContractView {
    pub version: i64,
    pub contract: Contract,
    pub execution_state: canteiro_domain::contracts::ExecutionState,
    pub source_quote: Option<SelectedQuoteRef>,
    pub editable: bool,
}
