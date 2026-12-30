use crate::reliability::ReliabilityScope;
use canteiro_domain::CivilDate;
pub use canteiro_domain::{
    budget_csv::{ImportDifference, ImportLineChanges, NumberLocale},
    budgets::{BudgetRevision, BudgetSchedule, BudgetState, BudgetSummary},
    catalogs::{CatalogComparison, CatalogEdition, CatalogItem, CatalogItemChange, CostSource},
    compositions::{Composition, CostMemory},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EstimatingScope {
    pub id: String,
    pub name: String,
    pub can_edit: bool,
    pub can_review: bool,
    pub can_approve: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogHeader {
    pub scope_id: String,
    pub catalog_id: String,
    pub edition: u32,
    pub source: CostSource,
    pub published_on: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BudgetRecord {
    pub scope_id: String,
    pub version: i64,
    pub snapshot: BudgetRevision,
    /// Identificador persistido da operação, para rastrear o recibo sem expor dados internos.
    #[serde(default)]
    pub operation_key: String,
    pub actor_id: String,
    pub reason: String,
    pub recorded_at: String,
    #[serde(default)]
    pub workflow_action: String,
    #[serde(default)]
    pub origin: Option<BudgetRevisionOrigin>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetRevisionOrigin {
    pub revision: u32,
    pub documents: Vec<BudgetOriginDocument>,
    pub catalogs: Vec<(String, u32, String)>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetOriginDocument {
    pub id: String,
    pub version: i64,
    pub sha256: String,
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompositionRecord {
    pub scope_id: String,
    pub code: String,
    pub version: i64,
    pub composition: Composition,
    pub actor_id: String,
    pub reason: String,
    pub recorded_at: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EstimatingContext {
    pub csrf: String,
    pub context: Option<ReliabilityScope>,
    pub organization_name: String,
    pub scopes: Vec<EstimatingScope>,
    pub catalogs: Vec<CatalogHeader>,
    pub budgets: Vec<BudgetRecord>,
    pub compositions: Vec<CompositionRecord>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogCsvImportCommand {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub catalog_id: String,
    pub edition: u32,
    pub published_on: String,
    pub source: CostSource,
    pub reason: String,
    pub csv: String,
    pub locale: NumberLocale,
}

#[derive(Clone, Debug, Serialize)]
pub struct CatalogCsvPreviewReply {
    pub header: CatalogHeader,
    pub items_total: usize,
    pub sample: Vec<CatalogItem>,
    pub previous_edition: Option<u32>,
    pub previous_competence: Option<String>,
    pub previous_source: Option<CostSource>,
    pub page: usize,
    pub pages: usize,
    pub included: usize,
    pub changed: usize,
    pub removed: usize,
    /// Páginas de até dez diferenças por categoria; as contagens são integrais.
    pub added_sample: Vec<CatalogItem>,
    pub changed_sample: Vec<CatalogItemChange>,
    pub removed_sample: Vec<CatalogItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogPublishCommand {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub edition: CatalogEdition,
    pub reason: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompositionWriteCommand {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub operation_key: String,
    pub expected_version: Option<i64>,
    pub reason: String,
    pub composition: Composition,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetLeaseCommand {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub lease_key: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BudgetLeaseReply {
    pub scope_id: String,
    pub revision: u32,
    pub lease_key: String,
    pub valid_until: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetCommand {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub operation_key: String,
    pub expected_version: Option<i64>,
    pub lease_key: Option<String>,
    pub reason: String,
    pub change: BudgetChange,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum BudgetChange {
    Save {
        snapshot: BudgetRevision,
    },
    /// Confirma a prévia persistida identificada pela chave da operação.
    /// Não recebe serviços, preços ou o conteúdo do arquivo novamente.
    ApplyImport {},
    RemoveLine {
        line_id: String,
    },
    /// Edita apenas quantidade e preço, preservando a origem histórica no servidor.
    EditLineValues {
        line_id: String,
        quantity: canteiro_domain::decimal::Quantity,
        price: canteiro_domain::decimal::UnitPrice,
    },
    /// Reclassifica somente grupo, etapa e subetapa do serviço vigente.
    EditLineClassification {
        line_id: String,
        group: String,
        stage: String,
        substage: String,
    },
    /// Copia o serviço existente sem aceitar preço ou referência fornecidos pelo cliente.
    CopyLine {
        source_id: String,
        new_id: String,
        target_variation_id: String,
    },
    /// Move um serviço existente, preservando identidade, preço e fonte histórica.
    MoveLine {
        line_id: String,
        target_variation_id: String,
    },
    /// Altera somente o cronograma no servidor, sem aceitar serviços ou preços no pedido.
    RescheduleLinear {
        starts_on: CivilDate,
        deadline_days: u32,
        basis: canteiro_domain::budgets::PeriodBasis,
        periods: u32,
    },
    Approve,
}
#[derive(Clone, Debug, Serialize)]
pub struct BudgetReply {
    pub budget: BudgetRecord,
    pub total: BudgetSummary,
    pub repeated: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum BudgetWorkflowAction {
    Duplicate,
    Refresh {
        editions: Vec<BudgetEditionChoice>,
    },
    Index {
        source: String,
        competence: String,
        factor: canteiro_domain::decimal::ExactDecimal,
        selection: BudgetIndexSelection,
    },
    CreateVariation {
        variation: canteiro_domain::budgets::BudgetVariation,
    },
    BeginReview {
        responsible_professional: canteiro_domain::EntityId,
    },
    Finalize,
    RequestApproval {
        obligation_id: canteiro_domain::EntityId,
    },
    Approve {
        obligation_id: canteiro_domain::EntityId,
    },
    ReturnToReview,
    Deapprove,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetEditionChoice {
    pub catalog_id: String,
    pub edition: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum BudgetIndexSelection {
    Selected { line_ids: Vec<String> },
    All,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetWorkflowPreviewInput {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub expected_version: i64,
    pub change: BudgetWorkflowAction,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetWorkflowCommand {
    pub preview: BudgetWorkflowPreviewInput,
    pub preview_digest: String,
    pub operation_key: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct BudgetApprovalArtifact {
    pub approval_id: String,
    pub approved_hash: String,
    pub content: serde_json::Value,
    pub reviewed_budget: BudgetRevision,
}

#[derive(Clone, Debug, Serialize)]
pub struct BudgetWorkflowResult {
    pub budget: BudgetRecord,
    pub approval_request_id: Option<String>,
    pub approval: Option<BudgetApprovalArtifact>,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct BudgetWorkflowChoices {
    pub budget: BudgetRecord,
    pub professionals: Vec<(String, String)>,
    pub obligations: Vec<(canteiro_domain::EntityId, String)>,
    pub works: Vec<(String, String)>,
    pub approval: Option<BudgetApprovalArtifact>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BudgetWorkflowPreview {
    pub input: BudgetWorkflowPreviewInput,
    pub preview_digest: String,
    pub before_total: canteiro_domain::decimal::Money,
    pub after_total: canteiro_domain::decimal::Money,
    pub changed_lines: usize,
    pub price_differences: Vec<BudgetPriceDifference>,
    pub findings: Vec<BudgetWorkflowFinding>,
    pub responsible_name: Option<String>,
    pub linked_contract: bool,
    pub can_apply: bool,
    pub schedule_days: Option<u32>,
    pub variation_scopes: Vec<String>,
    pub authority_request_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BudgetPriceDifference {
    pub line_id: String,
    pub description: String,
    pub before: canteiro_domain::decimal::UnitPrice,
    pub after: canteiro_domain::decimal::UnitPrice,
}

#[derive(Clone, Debug, Serialize)]
pub struct BudgetWorkflowFinding {
    pub severity: String,
    pub message: String,
    pub line_id: Option<String>,
    pub correction: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetImportPreviewCommand {
    pub context: ReliabilityScope,
    pub scope_id: String,
    pub locale: NumberLocale,
    pub csv: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct BudgetImportPreviewReply {
    pub snapshot: BudgetRevision,
    pub difference: ImportDifference,
    pub change_details: ImportLineChanges,
    pub total: BudgetSummary,
    pub base_version: Option<i64>,
    /// Identificador da previsualização persistida, quando já existe revisão-base.
    pub batch_id: Option<String>,
    pub format: &'static str,
}
