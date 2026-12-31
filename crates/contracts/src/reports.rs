//! Relatório com corte, política e origem de cada linha. Tela e arquivo usam o mesmo.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{CivilDate, EntityId, decimal::Money, reports::*};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportCell {
    Text(String),
    Number(String),
    Money(Money),
    Date(CivilDate),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReportRow {
    /// Registros que a pessoa precisa consultar para ver esta linha.
    pub scopes: Vec<EntityId>,
    pub cells: Vec<ReportCell>,
    /// Página do registro de origem.
    pub link: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReportDocument {
    pub organization: String,
    pub filter: ReportFilter,
    pub work: Option<String>,
    pub cut_at: String,
    pub version: u32,
    pub calculation_policy: String,
    /// Registros financeiros que formaram os valores. Todos são exigidos ao reabrir.
    #[serde(default)]
    pub basis: Vec<EntityId>,
    pub rows: Vec<ReportRow>,
    pub totals: Vec<(String, ReportCell)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStage {
    Queued,
    Ready,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportRequestView {
    pub id: EntityId,
    pub filter: ReportFilter,
    pub stage: ReportStage,
    pub message: Option<String>,
    pub requested_at: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    Pdf,
    Xlsx,
    Csv,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeskChange {
    Generate { filter: ReportFilter },
    SaveFilter { name: String, filter: ReportFilter },
    SaveRecord { scope: EntityId },
    SaveTask { task: String },
    Remove { item: EntityId },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeskCommand {
    pub context: ReliabilityScope,
    pub operation_key: String,
    pub change: DeskChange,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DeskReceipt {
    pub id: EntityId,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Found {
    pub kind: String,
    pub label: String,
    pub detail: String,
    pub link: String,
    /// Registro que pode virar favorito.
    pub scope: Option<EntityId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedView {
    pub id: EntityId,
    /// Ausente quando o acesso ao registro terminou.
    pub entry: Option<(String, String)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FinderPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub query: String,
    /// Chave, nome e caminho das tarefas encontradas.
    pub tasks: Vec<(String, String, String)>,
    pub records: Vec<Found>,
    pub truncated: bool,
    pub saved: Vec<SavedView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub works: Vec<(EntityId, String)>,
    pub filter: ReportFilter,
    /// Pedido concluído que está aberto. Nulo mostra a posição de agora.
    pub request: Option<EntityId>,
    /// Só com as linhas da página atual.
    pub document: Option<ReportDocument>,
    pub total_rows: usize,
    pub page: usize,
    pub pages: usize,
    pub requests: Vec<ReportRequestView>,
    pub saved: Vec<SavedView>,
}
