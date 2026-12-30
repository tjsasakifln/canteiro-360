//! Contrato da bancada de medição. A entrada nunca contém preço, saldo ou valor reconhecido.
use crate::{measurement_records::MeasurementScope, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    decimal::{ExactDecimal, Percent},
    measurement_calculation::{
        AccumulatedInput, MeasurementBasis, MeasurementInput, MeasurementResult,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftCalculation {
    pub input: MeasurementInput,
    pub result: MeasurementResult,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmountEdit {
    pub id: String,
    /// Sem valor, limpa a entrada desta linha e mantém o acumulado anterior.
    pub accumulated: Option<AccumulatedInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbenchCommand {
    pub context: ReliabilityScope,
    pub scope: MeasurementScope,
    pub measurement: EntityId,
    pub expected_version: i64,
    pub operation_key: String,
    pub reason: String,
    pub edits: Vec<AmountEdit>,
    pub group: Option<GroupEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupEntry {
    pub group: String,
    pub accumulated: Percent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkbenchConfirmation {
    pub command: WorkbenchCommand,
    pub confirmation: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkbenchPreview {
    pub result: MeasurementResult,
    pub confirmation: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkbenchReply {
    pub version: i64,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkbenchWorkspace {
    pub scope: MeasurementScope,
    pub context: ReliabilityScope,
    pub csrf: String,
    pub company: String,
    pub measurement: EntityId,
    pub version: i64,
    pub sequence: i64,
    pub starts: CivilDate,
    pub ends: CivilDate,
    pub editable: bool,
    pub definitive: bool,
    pub basis: MeasurementBasis,
    pub previous: Option<MeasurementResult>,
    pub saved: Option<DraftCalculation>,
    /// Correções aprovadas neste período: linha, acumulado anterior e novo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<(String, ExactDecimal, ExactDecimal)>,
}
