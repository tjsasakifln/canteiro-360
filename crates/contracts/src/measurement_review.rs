use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    measurement_review::{
        Commission, CommissionAssignment, Decision, EvidenceDocument, ReviewEvent, ReviewItem,
        ReviewPhoto, ReviewPhotoRef, ReviewState, ReviewSummary, VerifiedDocument,
    },
    obligations::TechnicalActivity,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewTarget {
    pub work: EntityId,
    pub contract: EntityId,
    pub measurement: EntityId,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewCommand {
    pub context: ReliabilityScope,
    pub target: ReviewTarget,
    pub measurement_version: EntityVersion,
    pub expected_commission: Option<EntityVersion>,
    pub expected_review: Option<EntityVersion>,
    pub operation_key: String,
    pub change: ReviewChange,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewChange {
    SetCommission {
        include_consultant: bool,
        members: Vec<CommissionAssignment>,
        reason: String,
    },
    Evaluate {
        item: String,
        decision: Decision,
        note: String,
    },
    AttachPhoto {
        photo: ReviewPhotoRef,
    },
    ProposeException {
        group: String,
        document: EvidenceDocument,
        reason: String,
    },
    ApproveException {
        group: String,
        reason: String,
    },
    Return {
        reason: String,
    },
    Validate {
        note: String,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewReceipt {
    pub recorded_version: EntityVersion,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewChoice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ResponsibilityChoice {
    pub id: EntityId,
    pub version: EntityVersion,
    pub name: String,
    pub activity: TechnicalActivity,
    pub number: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewCommission {
    pub version: EntityVersion,
    pub recorded_at: String,
    pub reason: String,
    pub value: Commission,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewHistory {
    pub version: EntityVersion,
    pub recorded_at: String,
    pub action: ReviewEvent,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewDetail {
    pub target: ReviewTarget,
    pub measurement_version: EntityVersion,
    pub sequence: i64,
    pub work_name: String,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub direct_execution: bool,
    pub needs_consultant: bool,
    pub commission: Option<ReviewCommission>,
    pub commission_effective: bool,
    pub review_version: Option<EntityVersion>,
    pub state: ReviewState,
    pub summary: ReviewSummary,
    pub items: Vec<ReviewItem>,
    pub has_calculation: bool,
    pub photos: Vec<ReviewPhoto>,
    pub documents: Vec<VerifiedDocument>,
    pub responsibilities: Vec<ResponsibilityChoice>,
    pub accounts: Vec<ReviewChoice>,
    pub history: Vec<ReviewHistory>,
    pub historical: bool,
    pub can_configure: bool,
    pub can_review: bool,
    pub can_validate: bool,
    pub can_approve_exception: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub detail: Option<ReviewDetail>,
}
