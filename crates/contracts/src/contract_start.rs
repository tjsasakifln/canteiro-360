use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    ActorId, CivilDate, EntityId,
    contract_start::ExecutionWindow,
    contracts::{ContractRegime, ExecutionState, TermDuration},
    decimal::Money,
    obligations::ObligationKind,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartInput {
    pub context: ReliabilityScope,
    pub contract_id: EntityId,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub operation_key: String,
    pub number: String,
    pub issued_on: CivilDate,
    pub starts_on: CivilDate,
    pub document: StartDocumentRef,
    pub reason: String,
    pub license_explanations: Vec<StartLicenseExplanation>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartDocumentRef {
    pub id: EntityId,
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartLicenseExplanation {
    pub work_id: EntityId,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartConfirm {
    pub input: StartInput,
    pub confirmation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartChoice {
    pub id: EntityId,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartWorkspace {
    pub company: String,
    pub csrf: String,
    pub context: Option<ReliabilityScope>,
    pub contracts: Vec<StartChoice>,
    pub detail: Option<StartDetail>,
    pub today: CivilDate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartDetail {
    pub contract_id: EntityId,
    pub contract_version: i64,
    pub label: String,
    pub status: ExecutionState,
    pub valid_from: CivilDate,
    pub valid_to: CivilDate,
    pub duration: TermDuration,
    pub original_start: CivilDate,
    pub schedule: Option<StartSchedule>,
    pub works: Vec<StartChoice>,
    pub documents: Vec<StartDocumentChoice>,
    pub can_authorize: bool,
    pub order: Option<StartOrder>,
    pub pending: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartSchedule {
    pub version: i64,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartDocumentChoice {
    pub reference: StartDocumentRef,
    pub label: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartEvidence {
    pub obligation: EntityId,
    pub version: i64,
    pub kind: ObligationKind,
    pub description: String,
    pub scope: EntityId,
    pub document: StartDocumentRef,
    pub sha256: String,
    pub professional: Option<StartChoice>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartWorkReview {
    pub work: StartChoice,
    pub responsibilities: Vec<StartEvidence>,
    pub licenses: Vec<StartEvidence>,
    pub license_not_applicable: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartOrder {
    pub number: String,
    pub contract: StartChoice,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub window: ExecutionWindow,
    pub value: Money,
    pub regime: ContractRegime,
    pub client: StartChoice,
    pub contractor: Option<StartChoice>,
    pub document: StartDocumentChoice,
    pub author: ActorId,
    pub reason: String,
    pub works: Vec<StartWorkReview>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartPreview {
    pub order: StartOrder,
    pub confirmation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartReply {
    pub order: StartOrder,
    pub repeated: bool,
}
