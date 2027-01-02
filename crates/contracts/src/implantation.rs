//! #60. Implantação assistida: carga, conferência, aprovação, aceite e reversão.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    decimal::Money,
    implantation::{BatchAction, BatchState, ControlTotals, RowData, RowKind},
};
use serde::{Deserialize, Serialize};

/// Obra e contrato escolhidos. A obra pertence a um único contrato iniciado.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplantationScope {
    pub contract: EntityId,
    pub work: EntityId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ImplantationChange {
    /// Arquivo no formato versionado. O servidor calcula o SHA-256.
    Load {
        content: String,
    },
    Simulate {
        batch: EntityId,
    },
    ApproveDifference {
        batch: EntityId,
        line: u32,
    },
    Accept {
        batch: EntityId,
    },
    Revert {
        batch: EntityId,
    },
    Discard {
        batch: EntityId,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplantationCommand {
    pub context: ReliabilityScope,
    pub scope: ImplantationScope,
    pub operation_key: String,
    /// Versão do lote vista na tela. Zero para carregar.
    pub expected_version: i32,
    pub reason: String,
    pub change: ImplantationChange,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ImplantationReceipt {
    pub batch: EntityId,
    pub version: i32,
    pub state: BatchState,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationLine {
    pub line: u32,
    pub kind: Option<RowKind>,
    pub reference: String,
    pub data: Option<RowData>,
    pub calculated: Option<Money>,
    pub difference: Option<Money>,
    pub error_field: Option<String>,
    pub error: Option<String>,
    pub note: Option<String>,
    pub approved_by: Option<String>,
    pub approval_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationEvent {
    pub version: i32,
    pub action: String,
    pub label: String,
    pub author: String,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationBatchView {
    pub id: EntityId,
    pub version: i32,
    pub state: BatchState,
    pub format: String,
    pub sha256: String,
    pub source_system: Option<String>,
    pub responsible: Option<String>,
    pub cutoff: Option<CivilDate>,
    pub author: String,
    pub recorded_at: String,
    pub totals: Option<ControlTotals>,
    pub lines: Vec<ImplantationLine>,
    pub events: Vec<ImplantationEvent>,
    /// Ações que a pessoa pode executar agora, com o motivo das recusas.
    pub actions: Vec<BatchAction>,
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationSummary {
    pub id: EntityId,
    pub state: BatchState,
    pub sha256: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationServiceLine {
    pub id: String,
    pub label: String,
    pub mode: String,
    pub unit: String,
    pub contracted: String,
    pub limit: Money,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationDetail {
    pub scope: ImplantationScope,
    pub label: String,
    pub started_on: CivilDate,
    /// Serviços da base contratual, com o código a usar no arquivo.
    pub services: Vec<ImplantationServiceLine>,
    pub batches: Vec<ImplantationSummary>,
    pub batch: Option<ImplantationBatchView>,
    /// Há lotes mais antigos que os 50 listados.
    #[serde(default)]
    pub older_batches: bool,
    pub in_implantation: bool,
    pub may_manage: bool,
    pub may_approve: bool,
    /// Motivo que impede carregar, quando houver.
    pub load_blocked: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImplantationPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub works: Vec<(ImplantationScope, String)>,
    pub detail: Option<ImplantationDetail>,
}
