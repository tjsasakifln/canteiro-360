use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    decimal::Money,
    formal_amendments::{AmendmentWindow, FormalAmendment},
    measurement_review::{EvidenceDocument, VerifiedDocument},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormalizeRequest {
    pub context: ReliabilityScope,
    pub contract: EntityId,
    pub contract_version: EntityVersion,
    pub proposal: EntityId,
    pub proposal_version: EntityVersion,
    pub effective_on: CivilDate,
    pub document: EvidenceDocument,
    /// Critério de aceite das etapas suplementares, só em preço global.
    pub stage_acceptance: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormalizeCommand {
    pub request: FormalizeRequest,
    pub operation_key: String,
    pub confirmation: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct FormalizePreview {
    pub act: FormalAmendment,
    pub confirmation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FormalizeReceipt {
    pub id: EntityId,
    pub sequence: i64,
    pub repeated: bool,
}

#[derive(Debug, Serialize)]
pub struct FormalAmendmentPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub contracts: Vec<(EntityId, String)>,
    pub detail: Option<FormalAmendmentDetail>,
}

#[derive(Debug, Serialize)]
pub struct FormalAmendmentDetail {
    pub id: EntityId,
    pub version: EntityVersion,
    pub name: String,
    pub global: bool,
    pub original_value: Money,
    pub current_value: Money,
    pub original_valid_until: CivilDate,
    pub current_valid_until: CivilDate,
    pub works: Vec<FormalWork>,
    /// `None` explica que não há data elegível ainda.
    pub window: Option<AmendmentWindow>,
    pub released: Vec<ReleasedProposal>,
    pub documents: Vec<VerifiedDocument>,
    pub history: Vec<AppliedAmendment>,
    pub may_formalize: bool,
}

#[derive(Debug, Serialize)]
pub struct FormalWork {
    pub id: EntityId,
    pub name: String,
    pub original_end: CivilDate,
    pub current_end: CivilDate,
}

#[derive(Debug, Serialize)]
pub struct ReleasedProposal {
    pub id: EntityId,
    pub version: EntityVersion,
    pub title: String,
}

#[derive(Debug, Serialize)]
pub struct AppliedAmendment {
    pub act: FormalAmendment,
    pub reason: String,
    pub recorded_at: String,
}
