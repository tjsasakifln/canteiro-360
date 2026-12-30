//! A aprovação recebe a identificação do definitivo e a versão, nunca valores do cliente.
use crate::{measurement_review::ReviewTarget, reliability::ReliabilityScope};
use canteiro_domain::{
    ActorId, EntityId, EntityVersion,
    decimal::Money,
    measurement_adjustment::AdjustmentCalculation,
    measurement_calculation::MeasurementResult,
    measurement_finalization::{FinalTotals, FinancialDecision, ReleaseStatus},
    measurement_records::HeaderInput,
    measurement_review::{Commission, ReviewEvent},
};
use serde::{Deserialize, Serialize};

pub use canteiro_domain::measurement_finalization::FinalTotals as ConsolidatedTotals;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoundReviewEvent {
    pub version: EntityVersion,
    pub actor_id: ActorId,
    pub recorded_at: String,
    pub event: ReviewEvent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FinalPositionReference {
    pub id: EntityId,
    pub version: EntityVersion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementAuthority {
    pub version: i64,
    pub threshold: Money,
    pub approvals_above_threshold: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FinalizationSnapshot {
    pub id: EntityId,
    pub target: ReviewTarget,
    pub source_version: EntityVersion,
    pub definitive_version: EntityVersion,
    pub review_version: EntityVersion,
    pub commission_version: EntityVersion,
    pub sequence: i64,
    pub contract_label: String,
    pub work_label: String,
    pub schedule_version: i64,
    pub header: HeaderInput,
    pub previous: Option<FinalPositionReference>,
    pub position: MeasurementResult,
    pub adjustment: AdjustmentCalculation,
    pub commission: Commission,
    pub review_events: Vec<BoundReviewEvent>,
    pub totals: FinalTotals,
    pub authority: MeasurementAuthority,
    pub consolidator: ActorId,
    pub conflicted: Vec<ActorId>,
    pub position_as_of: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FinalizationCommand {
    pub context: ReliabilityScope,
    pub target: ReviewTarget,
    pub expected_version: EntityVersion,
    pub operation_key: String,
    pub reason: String,
    pub change: FinalizationChange,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FinalizationChange {
    Consolidate {
        confirmation: String,
    },
    Decide {
        finalization: EntityId,
        grant: EntityId,
        grant_version: i64,
        approve: bool,
    },
    Reopen {
        finalization: EntityId,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FinalizationPreviewRequest {
    pub context: ReliabilityScope,
    pub target: ReviewTarget,
    pub expected_version: EntityVersion,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FinalizationPreview {
    pub confirmation: String,
    pub totals: FinalTotals,
    pub header: HeaderInput,
    pub review_version: EntityVersion,
    pub commission_version: EntityVersion,
    pub adjustment: AdjustmentCalculation,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FinalizationReceipt {
    pub version: EntityVersion,
    pub finalization: EntityId,
    pub decision: FinancialDecision,
    pub release: ReleaseStatus,
    pub reopened: bool,
    pub repeated: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FinalizationQuery {
    #[serde(rename = "obra")]
    pub work: Option<EntityId>,
    #[serde(rename = "contrato")]
    pub contract: Option<EntityId>,
    #[serde(rename = "medicao")]
    pub measurement: Option<EntityId>,
    #[serde(rename = "versao")]
    pub version: Option<EntityVersion>,
}

impl FinalizationQuery {
    pub fn target(&self) -> Option<ReviewTarget> {
        Some(ReviewTarget {
            work: self.work?,
            contract: self.contract?,
            measurement: self.measurement?,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FinalizationDecisionEvent {
    pub actor: ActorId,
    pub approved: bool,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FinalizationGrantChoice {
    pub id: EntityId,
    pub version: i64,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FinalizationDetail {
    pub target: ReviewTarget,
    pub version: EntityVersion,
    pub sequence: i64,
    pub current: bool,
    pub financial: bool,
    pub consolidated: Option<FinalizationSnapshot>,
    pub may_preview: bool,
    pub approval_options: Vec<FinalizationGrantChoice>,
    pub decisions: Vec<FinalizationDecisionEvent>,
    pub valid_approvals: usize,
    pub required_approvals: Option<u8>,
    pub decision: FinancialDecision,
    pub release: ReleaseStatus,
    pub release_id: Option<EntityId>,
    pub can_reopen: bool,
    pub impediment: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FinalizationPage {
    pub context: Option<ReliabilityScope>,
    pub organization: String,
    pub csrf: String,
    pub detail: Option<FinalizationDetail>,
}
