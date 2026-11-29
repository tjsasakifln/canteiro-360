//! Transporte privado do diário. Os comandos não aceitam autor, estado ou geolocalização do cliente.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion,
    work_diary::{DiaryAction, DiaryBody, DiaryInput, DiaryState, PhotoDetails},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkDiaryQuery {
    pub work_id: Option<EntityId>,
    pub day: Option<CivilDate>,
    pub revision: Option<i64>,
    pub from: Option<CivilDate>,
    pub to: Option<CivilDate>,
    pub before: Option<CivilDate>,
    pub history_before: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkDiaryChange {
    Create {
        input: DiaryInput,
    },
    Save {
        input: DiaryInput,
    },
    Attach {
        document_id: EntityId,
        document_version: EntityVersion,
        details: PhotoDetails,
    },
    Detach {
        document_id: EntityId,
    },
    Confirm,
    Revise,
}

impl WorkDiaryChange {
    pub const fn action(&self) -> DiaryAction {
        match self {
            Self::Create { .. } => DiaryAction::Create,
            Self::Save { .. } => DiaryAction::Save,
            Self::Attach { .. } => DiaryAction::Attach,
            Self::Detach { .. } => DiaryAction::Detach,
            Self::Confirm => DiaryAction::Confirm,
            Self::Revise => DiaryAction::Revise,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkDiaryCommand {
    pub context: ReliabilityScope,
    pub work_id: EntityId,
    pub contract_id: EntityId,
    pub day: CivilDate,
    pub expected_version: i64,
    pub operation_key: String,
    pub reason: String,
    pub change: WorkDiaryChange,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct WorkDiaryReceipt {
    pub diary_id: EntityId,
    pub work_id: EntityId,
    pub day: CivilDate,
    pub revision: i64,
    pub state: DiaryState,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkDiaryChoice {
    pub id: EntityId,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkDiarySummary {
    pub diary_id: EntityId,
    pub work_id: EntityId,
    pub contract_id: EntityId,
    pub day: CivilDate,
    pub revision: i64,
    pub state: DiaryState,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkDiaryHistory {
    pub revision: i64,
    pub state: DiaryState,
    pub action: String,
    pub actor: Option<ActorId>,
    pub reason: Option<String>,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkDiaryView {
    pub reference: WorkDiarySummary,
    pub body: DiaryBody,
    pub current: bool,
    pub history: Vec<WorkDiaryHistory>,
    pub previous_history: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct WorkDiaryPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization_name: String,
    pub works: Vec<WorkDiaryChoice>,
    pub work: Option<WorkDiaryChoice>,
    pub contracts: Vec<WorkDiaryChoice>,
    pub may_edit: bool,
    pub may_confirm: bool,
    pub may_read_original: bool,
    pub rows: Vec<WorkDiarySummary>,
    pub next_before: Option<CivilDate>,
    pub view: Option<WorkDiaryView>,
    pub query: WorkDiaryQuery,
}

pub struct WorkDiaryPhotoFile {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

#[derive(Clone, Copy)]
pub struct WorkDiaryPhotoTarget {
    pub work_id: EntityId,
    pub contract_id: EntityId,
    pub day: CivilDate,
    pub expected_version: i64,
}

#[derive(Clone, Copy)]
pub struct WorkDiaryPhotoReference {
    pub work_id: EntityId,
    pub day: CivilDate,
    pub revision: i64,
    pub document_id: EntityId,
    pub original: bool,
}
