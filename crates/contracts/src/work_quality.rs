//! Comandos e projeções de qualidade. A identidade e a autoridade vêm da sessão.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion,
    work_quality::{QualityAttachment, QualityCorrection, QualityDraft, QualityRevision},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityCommand {
    pub context: ReliabilityScope,
    pub work_id: EntityId,
    pub contract_id: EntityId,
    pub occurrence_id: EntityId,
    pub expected_version: Option<EntityVersion>,
    pub operation_key: String,
    pub reason: String,
    pub change: QualityChange,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum QualityChange {
    Save {
        draft: QualityDraft,
    },
    Correct {
        correction: QualityCorrection,
    },
    Accept {
        note: String,
    },
    Dispatch {
        recipient: ActorId,
        confirmed_email: String,
    },
    Reply {
        answer: String,
    },
}

#[derive(Debug, Serialize)]
pub struct QualityReply {
    pub occurrence_id: EntityId,
    pub version: EntityVersion,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityChoice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityContext {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization_name: String,
    pub works: Vec<QualityChoice>,
    pub contracts: Vec<QualityChoice>,
    pub people: Vec<QualityChoice>,
    pub recipients: Vec<QualityChoice>,
    pub services: Vec<QualityChoice>,
    pub documents: Vec<QualityChoice>,
    pub can_create: bool,
    pub staff: bool,
    pub rows: Vec<QualityView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "visibility", rename_all = "snake_case")]
pub enum QualityView {
    Staff(Box<QualityStaffView>),
    Recipient(Box<QualityRecipientView>),
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityStaffView {
    pub id: EntityId,
    pub version: EntityVersion,
    pub revision: QualityRevision,
    pub actor: ActorId,
    pub recorded_at: String,
    pub reason: String,
    pub responsible_name: String,
    pub can_edit: bool,
    pub can_correct: bool,
    pub can_accept: bool,
    pub can_dispatch: bool,
    pub dispatch: Option<QualityDispatchView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityRecipientView {
    pub id: EntityId,
    pub version: EntityVersion,
    pub title: String,
    pub facts: String,
    pub occurred_on: CivilDate,
    pub due_on: CivilDate,
    pub attachments: Vec<QualityAttachment>,
    pub answer: Option<String>,
    pub can_reply: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityDispatchView {
    pub recipient_email: String,
    pub snapshot_hash: String,
    pub report_hash: String,
    pub queued_at: String,
    pub delivery: Vec<QualityDeliveryEvent>,
    pub answer: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityDeliveryEvent {
    pub attempt: i16,
    pub event: String,
    pub at: String,
    pub provider_receipt: Option<String>,
}
