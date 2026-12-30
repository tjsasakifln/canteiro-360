use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::ContractRegime,
    decimal::Money,
    execution_planning::ReprogrammingMemory,
    execution_planning::{
        GlobalPlan, PlanningGroup, PlanningSchedule, PlanningScheduleInput, StageInput,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningCommand {
    pub context: ReliabilityScope,
    pub contract_id: EntityId,
    pub expected_contract_version: i64,
    pub operation_key: String,
    pub reason: String,
    pub change: PlanningChange,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanningChange {
    SaveGlobalPlan {
        expected_plan_version: Option<i64>,
        stages: Vec<StageInput>,
    },
    CreateOriginalSchedule,
    ProposeSchedule {
        expected_schedule_version: i64,
        schedule: PlanningScheduleInput,
    },
    ApproveSchedule {
        schedule_version: i64,
    },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PlanningReply {
    pub version: i64,
    pub repeated: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanningContract {
    pub id: EntityId,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GlobalPlanView {
    pub version: i64,
    pub contract_version: i64,
    pub reason: String,
    pub recorded_at: String,
    pub plan: GlobalPlan,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ScheduleRevisionSummary {
    pub version: i64,
    pub effective_on: CivilDate,
    pub approved: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ScheduleReference {
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub total: Money,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ScheduleView {
    pub version: i64,
    pub contract_version: i64,
    pub global_plan_version: Option<i64>,
    pub schedule: PlanningSchedule,
    pub reason: String,
    pub recorded_at: String,
    pub approved_at: Option<String>,
    pub approval_reason: Option<String>,
    pub authored_by_current_user: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanningDocument {
    pub document_id: String,
    pub version: i64,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanningDetail {
    pub id: EntityId,
    pub title: String,
    pub contract_version: i64,
    pub regime: ContractRegime,
    pub formalized: bool,
    pub can_edit: bool,
    pub can_approve: bool,
    pub valid_from: CivilDate,
    pub valid_to: CivilDate,
    pub groups: Vec<PlanningGroup>,
    pub work_names: BTreeMap<EntityId, String>,
    pub contract_value: Money,
    pub current_global_plan: Option<GlobalPlanView>,
    pub latest_schedule_version: Option<i64>,
    pub effective_schedule_version: Option<i64>,
    pub original: Option<ScheduleReference>,
    pub history: Vec<ScheduleRevisionSummary>,
    pub selected_schedule: Option<ScheduleView>,
    pub pinned_global_plan: Option<GlobalPlanView>,
    pub documents: Vec<PlanningDocument>,
    /// Execução, aditivos e pausas que a próxima reprogramação deve respeitar.
    pub memory: ReprogrammingMemory,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanningPage {
    pub csrf: String,
    pub organization_name: String,
    pub context: Option<ReliabilityScope>,
    pub contracts: Vec<PlanningContract>,
    pub detail: Option<PlanningDetail>,
}
