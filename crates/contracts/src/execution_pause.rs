use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    ActorId, CivilDate, EntityId,
    decimal::Percent,
    execution_pause::{ExecutionPause, PauseEvidence, PauseProjection},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PauseDocumentRef {
    pub document: EntityId,
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPauseCommand {
    pub context: ReliabilityScope,
    pub contract_id: EntityId,
    pub expected_contract_version: i64,
    pub operation_key: String,
    pub change: PauseChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PauseChange {
    Pause {
        work_id: Option<EntityId>,
        on: CivilDate,
        estimated_restart: Option<CivilDate>,
        responsible: ActorId,
        physical_percent: Percent,
        reason: String,
        instrument: PauseDocumentRef,
        communication: PauseDocumentRef,
        photos: Vec<PauseDocumentRef>,
    },
    Resume {
        pause_id: EntityId,
        expected_version: i64,
        on: CivilDate,
        responsible: ActorId,
        reason: String,
        instrument: PauseDocumentRef,
        communication: PauseDocumentRef,
        photos: Vec<PauseDocumentRef>,
    },
    Propose {
        pause_id: EntityId,
        expected_version: i64,
        reason: String,
        instrument: PauseDocumentRef,
        schedule: PauseScheduleRef,
    },
    Approve {
        pause_id: EntityId,
        expected_version: i64,
        reason: String,
    },
    Apply {
        pause_id: EntityId,
        expected_version: i64,
    },
    RecordIrregular {
        work_id: EntityId,
        on: CivilDate,
        description: String,
    },
}

impl PauseChange {
    pub fn prior(&self) -> Option<(EntityId, i64)> {
        match self {
            Self::Resume {
                pause_id,
                expected_version,
                ..
            }
            | Self::Propose {
                pause_id,
                expected_version,
                ..
            }
            | Self::Approve {
                pause_id,
                expected_version,
                ..
            }
            | Self::Apply {
                pause_id,
                expected_version,
            } => Some((*pause_id, *expected_version)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PauseScheduleRef {
    ContractVersion { version: i64 },
    WorkInstrument { document: PauseDocumentRef },
}

#[derive(Debug, Serialize)]
pub struct PauseChoice {
    pub id: EntityId,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct PausePage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization_name: String,
    pub today: CivilDate,
    pub contracts: Vec<PauseChoice>,
    pub detail: Option<PauseDetail>,
}

#[derive(Debug, Serialize)]
pub struct PauseDetail {
    pub contract_id: EntityId,
    pub contract_version: i64,
    pub title: String,
    pub starts_on: CivilDate,
    pub contract_projection: PauseProjection,
    pub works: Vec<PauseWork>,
    pub documents: Vec<PauseChoiceDocument>,
    pub photos: Vec<PauseChoiceDocument>,
    pub members: Vec<PauseChoice>,
    pub entries: Vec<PauseEntry>,
    pub history: Vec<PauseEntry>,
    pub facts: Vec<IrregularView>,
    pub schedules: Vec<PauseChoiceSchedule>,
    pub can_order: bool,
    pub can_edit: bool,
    pub can_order_all: bool,
    pub viewer: ActorId,
}

#[derive(Debug, Serialize)]
pub struct PauseWork {
    pub id: EntityId,
    pub title: String,
    pub projection: PauseProjection,
    pub can_record: bool,
}

#[derive(Debug, Serialize)]
pub struct PauseChoiceDocument {
    pub scope: EntityId,
    pub evidence: PauseEvidence,
}

#[derive(Debug, Serialize)]
pub struct PauseChoiceSchedule {
    pub version: i64,
    pub ends_on: CivilDate,
}

#[derive(Debug, Serialize)]
pub struct PauseEntry {
    pub version: i64,
    pub action: String,
    pub recorded_at: String,
    pub record: ExecutionPause,
}

#[derive(Debug, Serialize)]
pub struct IrregularView {
    pub work_id: EntityId,
    pub pause_id: EntityId,
    pub on: CivilDate,
    pub description: String,
}

#[derive(Debug, Serialize)]
pub struct PauseReply {
    pub id: EntityId,
    pub version: i64,
    pub repeated: bool,
    pub irregular: bool,
}
