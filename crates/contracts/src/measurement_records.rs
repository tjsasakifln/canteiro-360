//! Comandos de capa e projeções da sequência. Valores calculados não entram neste POST.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::ContractRegime,
    decimal::Money,
    measurement_records::{
        Competence, DiaryEvidence, HeaderInput, MeasurementKind, MeasurementPurpose,
        MeasurementState,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementScope {
    pub work_id: EntityId,
    pub contract_id: EntityId,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementCommand {
    pub context: ReliabilityScope,
    pub scope: MeasurementScope,
    pub measurement_id: EntityId,
    pub expected_version: i64,
    pub operation_key: String,
    pub reason: String,
    pub change: MeasurementChange,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MeasurementChange {
    Create {
        header: HeaderInput,
    },
    Edit {
        header: HeaderInput,
        confirm_clear: bool,
    },
    Transfer {
        target: MeasurementScope,
        new_measurement_id: EntityId,
        confirm_clear: bool,
    },
    Discard,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct MeasurementReceipt {
    pub scope: MeasurementScope,
    pub id: EntityId,
    pub sequence: i64,
    pub version: i64,
    pub state: MeasurementState,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementQuery {
    #[serde(rename = "obra")]
    pub work_id: Option<EntityId>,
    #[serde(rename = "contrato")]
    pub contract_id: Option<EntityId>,
    #[serde(rename = "medicao")]
    pub measurement_id: Option<EntityId>,
    #[serde(rename = "versao")]
    pub version: Option<i64>,
    pub before: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MeasurementChoice {
    pub id: EntityId,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MeasurementScopeChoice {
    pub scope: MeasurementScope,
    pub work_name: String,
    pub contract_name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EvidenceChoice {
    pub reference: DiaryEvidence,
    pub day: CivilDate,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MeasurementSummary {
    pub receipt: MeasurementReceipt,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub competence: Competence,
    pub kind: MeasurementKind,
    pub purpose: MeasurementPurpose,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MeasurementHistory {
    pub version: i64,
    pub state: MeasurementState,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MeasurementDetail {
    pub summary: MeasurementSummary,
    pub header: HeaderInput,
    pub current: bool,
    pub has_calculation: bool,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub previous_definitive: Option<MeasurementReceipt>,
    pub history: Vec<MeasurementHistory>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ImplantationOpening {
    pub cutoff: CivilDate,
    pub source_system: String,
    pub base: Money,
    pub adjustment: Money,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MeasurementPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization_name: String,
    pub query: MeasurementQuery,
    pub works: Vec<MeasurementChoice>,
    pub contracts: Vec<MeasurementChoice>,
    pub transfer_targets: Vec<MeasurementScopeChoice>,
    pub evidence: Vec<EvidenceChoice>,
    pub rows: Vec<MeasurementSummary>,
    pub next_before: Option<i64>,
    pub detail: Option<MeasurementDetail>,
    pub last_valid: Option<MeasurementSummary>,
    pub last_definitive: Option<MeasurementSummary>,
    /// MED04. Saldo do sistema anterior aceito na implantação, que é o
    /// acumulado anterior da primeira medição nova.
    #[serde(default)]
    pub implantation_opening: Option<ImplantationOpening>,
    pub regime: Option<ContractRegime>,
    pub may_write: bool,
    pub open_draft: bool,
    pub execution_start: Option<CivilDate>,
    pub execution_end: Option<CivilDate>,
    pub no_progress_end: Option<CivilDate>,
    pub today: Option<CivilDate>,
}
