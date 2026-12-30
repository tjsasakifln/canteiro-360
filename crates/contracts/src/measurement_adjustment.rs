use crate::{measurement_records::MeasurementScope, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::AdjustmentMode,
    decimal::Money,
    measurement_adjustment::{
        AdjustmentCalculation, DatedBase, IndexTerms, Observation, ObservationInput,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentQuery {
    pub obra: EntityId,
    pub contrato: EntityId,
    pub medicao: Option<EntityId>,
    pub versao: Option<i64>,
}

impl AdjustmentQuery {
    pub fn scope(self) -> MeasurementScope {
        MeasurementScope {
            work_id: self.obra,
            contract_id: self.contrato,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentReference {
    pub id: EntityId,
    pub version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentCommand {
    pub context: ReliabilityScope,
    pub query: AdjustmentQuery,
    pub expected_revision: i64,
    pub operation_key: String,
    pub reason: String,
    pub change: AdjustmentChange,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdjustmentChange {
    ServiceSeries {
        service: String,
        source: String,
        document: DocumentReference,
    },
    Observation {
        input: ObservationInput,
        document: DocumentReference,
    },
    /// Retifica um índice publicado. Vale para novos cálculos e diferenças.
    Revise {
        input: ObservationInput,
        document: DocumentReference,
    },
    Allocate {
        line: String,
        parts: Vec<DatedBase>,
        document: DocumentReference,
    },
    Propose {
        manual_amount: Option<Money>,
        document: DocumentReference,
    },
    Approve {
        proposed_revision: i64,
    },
    Complement {
        document: DocumentReference,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentServiceChoice {
    pub id: String,
    pub label: String,
    pub source: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentDocumentChoice {
    pub reference: DocumentReference,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentProposalView {
    pub revision: i64,
    pub author: EntityId,
    pub amount: Money,
    pub manual: bool,
    pub reason: String,
    pub still_current: bool,
    pub approved: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentComplementView {
    pub recognized: Money,
    pub definitive: Money,
    pub difference: Money,
    pub recorded_revision: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentTimelineEntry {
    pub revision: i64,
    pub actor: EntityId,
    pub recorded_at: String,
    pub reason: String,
    pub action: &'static str,
    pub historical_measurement_revision: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentPage {
    pub context: ReliabilityScope,
    pub query: AdjustmentQuery,
    pub csrf: String,
    pub organization: String,
    pub work: String,
    pub contract: String,
    pub contract_version: i64,
    pub revision: i64,
    pub sequence: Option<i64>,
    pub starts_on: Option<CivilDate>,
    pub ends_on: Option<CivilDate>,
    pub mode: Option<AdjustmentMode>,
    pub terms: Option<IndexTerms>,
    pub frozen: bool,
    pub technically_checked: bool,
    pub draft: bool,
    pub calculation: Option<AdjustmentCalculation>,
    pub sources: Vec<String>,
    pub services: Vec<AdjustmentServiceChoice>,
    pub documents: Vec<AdjustmentDocumentChoice>,
    pub observations: Vec<Observation>,
    pub proposal: Option<AdjustmentProposalView>,
    pub history: Vec<AdjustmentTimelineEntry>,
    pub complement: Option<AdjustmentComplementView>,
    pub may_manage: bool,
    pub may_approve: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdjustmentReceipt {
    pub revision: i64,
    pub repeated: bool,
}
