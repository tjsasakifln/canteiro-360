//! Compartilhamento por item e visão de quem recebeu.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    measurement_review::{EvidenceDocument, VerifiedDocument},
    portal::*,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PortalReceipt {
    pub id: EntityId,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShareChange {
    Share {
        scope: EntityId,
        recipient: EntityId,
        input: ShareInput,
        document: Option<EvidenceDocument>,
    },
    Revoke {
        share: EntityId,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareCommand {
    pub context: ReliabilityScope,
    pub operation_key: String,
    pub reason: String,
    pub change: ShareChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PortalAnswer {
    Accept,
    Decline,
    Propose { input: Proposal },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalCommand {
    pub context: ReliabilityScope,
    pub share: EntityId,
    pub operation_key: String,
    pub reason: String,
    pub answer: PortalAnswer,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PortalEventView {
    pub kind: PortalEventKind,
    pub author: String,
    pub reason: String,
    pub recorded_at: String,
    pub body: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShareView {
    pub id: EntityId,
    pub purpose: SharePurpose,
    pub title: String,
    pub message: String,
    pub expires_on: CivilDate,
    pub active: bool,
    pub sender: String,
    /// Só aparece para quem compartilhou.
    pub recipient: Option<String>,
    pub document: Option<VerifiedDocument>,
    pub events: Vec<PortalEventView>,
}

impl ShareView {
    pub fn answered(&self) -> bool {
        self.events.iter().any(|e| {
            matches!(
                e.kind,
                PortalEventKind::Accepted | PortalEventKind::Declined
            )
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShareDetail {
    pub scope: EntityId,
    pub label: String,
    pub shares: Vec<ShareView>,
    pub people: Vec<(EntityId, String)>,
    pub files: Vec<VerifiedDocument>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharePage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub scopes: Vec<(EntityId, String)>,
    pub detail: Option<ShareDetail>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PortalPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub items: Vec<ShareView>,
    pub selected: Option<EntityId>,
}
