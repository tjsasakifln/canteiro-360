//! Documentos de projeto, solicitações, riscos, problemas e mudanças.
use crate::{maintenance::Target, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    measurement_review::{EvidenceDocument, VerifiedDocument},
    project_control::*,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ControlReceipt {
    pub id: EntityId,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ControlChange {
    Design {
        design: Option<Target>,
        input: DesignInput,
    },
    Revision {
        design: EntityId,
        revision: Option<Target>,
        input: RevisionInput,
        file: EvidenceDocument,
    },
    /// Enviar, devolver, aprovar ou emitir a revisão.
    MoveRevision {
        revision: Target,
        to: RecordState,
    },
    Distribute {
        revision: EntityId,
        recipients: Vec<EntityId>,
    },
    Acknowledge {
        distribution: Target,
    },
    Grant {
        user: EntityId,
        until: CivilDate,
        input: GrantInput,
    },
    Revoke {
        grant: Target,
    },
    Rfi {
        responsible: EntityId,
        due_on: CivilDate,
        input: RfiInput,
    },
    Answer {
        rfi: Target,
        answer: String,
        affects_scope: bool,
    },
    /// Aceitar a resposta ou reabrir a pergunta.
    MoveRfi {
        rfi: Target,
        to: RecordState,
    },
    LinkRevision {
        revision: EntityId,
        kind: RevisionUse,
        target: EntityId,
    },
    Risk {
        risk: Option<Target>,
        responsible: EntityId,
        due_on: CivilDate,
        input: RiskInput,
    },
    MoveRisk {
        risk: Target,
        to: RecordState,
    },
    Issue {
        issue: Option<Target>,
        responsible: EntityId,
        due_on: CivilDate,
        input: IssueInput,
    },
    MoveIssue {
        issue: Target,
        to: RecordState,
        evidence: Option<EvidenceDocument>,
    },
    Change {
        change: Option<Target>,
        input: ChangeInput,
    },
    MoveChange {
        change: Target,
        to: RecordState,
        evidence: Option<EvidenceDocument>,
        proposal: Option<EntityId>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlCommand {
    pub context: ReliabilityScope,
    pub project: EntityId,
    pub operation_key: String,
    pub reason: String,
    pub change: ControlChange,
}

/// Registro vigente com o conteúdo próprio do seu tipo em `body`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlRecord {
    pub id: EntityId,
    pub version: i64,
    pub kind: RecordKind,
    pub sequence: i64,
    pub state: RecordState,
    pub parent: Option<EntityId>,
    pub author: EntityId,
    pub author_email: String,
    pub holder: Option<EntityId>,
    pub holder_email: Option<String>,
    pub due_on: Option<CivilDate>,
    pub document: Option<VerifiedDocument>,
    pub reason: String,
    pub recorded_at: String,
    pub body: serde_json::Value,
}

impl ControlRecord {
    pub fn read<T: serde::de::DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_value(self.body.clone()).ok()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlStep {
    pub version: i64,
    pub state: RecordState,
    pub author: String,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RevisionLinkView {
    pub kind: RevisionUse,
    pub target: EntityId,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlDetail {
    pub project: EntityId,
    pub label: String,
    pub today: CivilDate,
    pub me: EntityId,
    /// Consulta por concessão, sem acesso ao restante do projeto.
    pub external: bool,
    pub may_edit: bool,
    pub may_approve: bool,
    /// Falso oculta a avaliação financeira interna.
    pub sees_values: bool,
    pub records: Vec<ControlRecord>,
    pub selected: Option<EntityId>,
    pub steps: Vec<ControlStep>,
    pub links: Vec<RevisionLinkView>,
    pub usable: Vec<RevisionLinkView>,
    pub people: Vec<(EntityId, String)>,
    pub files: Vec<VerifiedDocument>,
}

impl ControlDetail {
    pub fn of(&self, kind: RecordKind) -> impl Iterator<Item = &ControlRecord> {
        self.records.iter().filter(move |r| r.kind == kind)
    }
    pub fn find(&self, id: EntityId) -> Option<&ControlRecord> {
        self.records.iter().find(|r| r.id == id)
    }
    pub fn children(&self, id: EntityId, kind: RecordKind) -> impl Iterator<Item = &ControlRecord> {
        self.of(kind).filter(move |r| r.parent == Some(id))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub projects: Vec<(EntityId, String)>,
    pub detail: Option<ControlDetail>,
}
