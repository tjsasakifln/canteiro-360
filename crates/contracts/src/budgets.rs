//! Orçamentos, variações e estrutura de serviços (issue 18; decisão 0016). Números
//! digitados vão como texto no formato brasileiro e o servidor interpreta; valores
//! calculados voltam prontos para exibir. O que cada pessoa pode fazer, totais, pendências
//! e cronograma vêm do servidor, que confere de novo cada ato.
use serde::{Deserialize, Serialize};

/// Recusas do servidor que pedem confirmação explícita: a tela guarda o comando e mostra a
/// prévia com Confirmar ou Cancelar; confirmar reenvia o mesmo comando com a confirmação.
/// Revisão 018, B1: a exclusão de serviço sem cópia também pede confirmação.
pub const CONFIRMATION_CODES: &[&str] = &[
    "delete_confirm_required",
    "item_in_use",
    "schedule_reset_required",
];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BudgetsContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Modo de colar a seleção.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PasteMode {
    /// Cria cópias com procedência (pode vir de outro orçamento autorizado).
    Copy,
    /// Recorta e cola na mesma revisão, preservando a identidade.
    Move,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CellInput {
    pub group_id: String,
    pub period_id: String,
    /// Percentual digitado, `0` a `100`, até 2 casas.
    pub percent: String,
}

/// Mudança da planilha ou do cronograma de uma revisão em edição.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum SheetChange {
    AddNode {
        /// `group`, `stage` ou `substage`.
        kind: String,
        parent_id: Option<String>,
        title: String,
        service_group_id: Option<String>,
    },
    RenameNode {
        node_id: String,
        title: String,
    },
    MoveNode {
        node_id: String,
        parent_id: Option<String>,
    },
    DeleteNode {
        node_id: String,
    },
    AddItem {
        node_id: String,
        code: String,
        description: String,
        unit: String,
        quantity: String,
        unit_price: String,
    },
    AddCatalogItem {
        node_id: String,
        edition_id: String,
        code: String,
        quantity: String,
    },
    EditItem {
        item_id: String,
        description: String,
        quantity: String,
        unit_price: String,
    },
    PasteRows {
        node_id: String,
        text: String,
    },
    Paste {
        node_id: String,
        mode: PasteMode,
        source_revision_id: String,
        item_ids: Vec<String>,
    },
    DeleteItems {
        item_ids: Vec<String>,
        /// Confirmação depois da prévia de impacto: quantas linhas, redução no total e
        /// cópias em outros orçamentos, que continuam com seus próprios valores.
        keep_copies: bool,
    },
    Undo {
        operation_id: String,
    },
    SetSchedule {
        /// `AAAA-MM-DD`.
        start: String,
        duration_days: String,
        /// `DIAS_FIXOS_SICOP` ou `CALENDARIO_CIVIL`.
        policy: String,
        civil_reason: String,
        confirm_reset: bool,
    },
    SetPercents {
        cells: Vec<CellInput>,
    },
    Linearize {
        group_ids: Vec<String>,
    },
    ZeroSchedule {
        group_ids: Vec<String>,
    },
}

impl SheetChange {
    pub fn act(&self) -> &'static str {
        match self {
            Self::AddNode { .. } => "budget.node_add",
            Self::RenameNode { .. } => "budget.node_rename",
            Self::MoveNode { .. } => "budget.node_move",
            Self::DeleteNode { .. } => "budget.node_delete",
            Self::AddItem { .. } => "budget.item_add",
            Self::AddCatalogItem { .. } => "budget.item_catalog",
            Self::EditItem { .. } => "budget.item_edit",
            Self::PasteRows { .. } => "budget.rows_paste",
            Self::Paste { .. } => "budget.paste",
            Self::DeleteItems { .. } => "budget.items_delete",
            Self::Undo { .. } => "budget.undo",
            Self::SetSchedule { .. } => "budget.schedule_set",
            Self::SetPercents { .. } => "budget.schedule_percents",
            Self::Linearize { .. } => "budget.schedule_linearize",
            Self::ZeroSchedule { .. } => "budget.schedule_zero",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum BudgetCommand {
    CreateServiceGroup {
        context: BudgetsContext,
        code: String,
        name: String,
    },
    CreateBudget {
        context: BudgetsContext,
        /// Referência de orçamento criada em Permissões, ainda sem orçamento.
        scope_id: String,
        nature: String,
        title: String,
        work_id: String,
        variation_name: String,
    },
    UpdateHeader {
        context: BudgetsContext,
        budget_id: String,
        expected_version: i64,
        title: String,
        nature: String,
        technical_professional_id: Option<String>,
    },
    AddManager {
        context: BudgetsContext,
        budget_id: String,
        user_email: String,
    },
    InactivateManager {
        context: BudgetsContext,
        budget_id: String,
        user_id: String,
        reason: String,
    },
    CreateVariation {
        context: BudgetsContext,
        budget_id: String,
        work_id: String,
        name: String,
    },
    SelectRevision {
        context: BudgetsContext,
        budget_id: String,
        revision_id: String,
    },
    OpenEdit {
        context: BudgetsContext,
        revision_id: String,
    },
    RenewEdit {
        context: BudgetsContext,
        revision_id: String,
        lease_id: String,
    },
    ReleaseEdit {
        context: BudgetsContext,
        revision_id: String,
        lease_id: String,
    },
    Sheet {
        context: BudgetsContext,
        revision_id: String,
        lease_id: String,
        expected_version: i64,
        change: SheetChange,
    },
}

impl BudgetCommand {
    pub fn context(&self) -> &BudgetsContext {
        match self {
            Self::CreateServiceGroup { context, .. }
            | Self::CreateBudget { context, .. }
            | Self::UpdateHeader { context, .. }
            | Self::AddManager { context, .. }
            | Self::InactivateManager { context, .. }
            | Self::CreateVariation { context, .. }
            | Self::SelectRevision { context, .. }
            | Self::OpenEdit { context, .. }
            | Self::RenewEdit { context, .. }
            | Self::ReleaseEdit { context, .. }
            | Self::Sheet { context, .. } => context,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct OptionView {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetOrganization {
    pub id: String,
    pub name: String,
}

/// Referência de orçamento ainda sem orçamento, com as obras do contrato.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct FreeScopeView {
    pub id: String,
    pub label: String,
    pub works: Vec<OptionView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetSummary {
    pub id: String,
    pub title: String,
    pub nature: String,
    pub contract: String,
    pub variations: usize,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ManagerView {
    pub user_id: String,
    pub email: String,
    pub active: bool,
    pub since: String,
    pub ended: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct RevisionSummary {
    pub id: String,
    pub sequence: i32,
    pub state: String,
    pub total: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct VariationView {
    pub id: String,
    pub name: String,
    pub work: String,
    pub revisions: Vec<RevisionSummary>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetAbilities {
    /// Administrador com segundo fator: gestores, grupos de serviço e criação.
    pub administer: bool,
    /// Gestor ativo com vínculo de edição vigente: cabeçalho, variações e planilha.
    pub edit: bool,
    /// Pode incluir serviços pelo código de um catálogo disponibilizado.
    pub catalog: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct AllocationView {
    pub holder: String,
    pub until: String,
    pub mine: bool,
    /// Só para quem detém a reserva.
    pub lease_id: Option<String>,
}

/// Linha da planilha: nível (grupo, etapa, subetapa) ou serviço.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SheetRow {
    /// `group`, `stage`, `substage` ou `item`.
    pub kind: String,
    pub id: String,
    pub parent_id: String,
    pub depth: u8,
    pub number: String,
    pub code: String,
    pub title: String,
    pub unit: String,
    /// Valores canônicos para edição e formatados para exibir.
    pub quantity: String,
    pub unit_price: String,
    pub quantity_text: String,
    pub unit_price_text: String,
    pub total_text: String,
    pub origin: String,
    pub service_group: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct GroupTotal {
    pub id: String,
    pub number: String,
    pub title: String,
    pub total: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PeriodView {
    pub id: String,
    pub position: u32,
    pub label: String,
    pub days: u32,
    pub residual: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScheduleGroup {
    pub group_id: String,
    pub number: String,
    pub title: String,
    pub total: String,
    /// Percentual canônico por período, na ordem dos períodos.
    pub percents: Vec<String>,
    pub percents_text: Vec<String>,
    pub values_text: Vec<String>,
    pub closure: String,
    pub closed: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScheduleView {
    pub start: String,
    pub duration_days: u32,
    pub policy: String,
    pub policy_label: String,
    pub civil_reason: String,
    /// Início no formato brasileiro.
    pub start_text: String,
    /// Último dia do prazo (o término é exclusivo: início + prazo).
    pub end_text: String,
    pub periods: Vec<PeriodView>,
    pub groups: Vec<ScheduleGroup>,
    pub closed: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct FoundRow {
    pub id: String,
    pub number: String,
    pub code: String,
    pub description: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SourceView {
    pub revision_id: String,
    pub label: String,
    pub rows: Vec<SheetRow>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct RevisionDetail {
    pub id: String,
    pub sequence: i32,
    pub variation: String,
    pub work: String,
    pub state: String,
    pub editable: bool,
    pub locked_reason: String,
    pub version: i64,
    pub allocation: Option<AllocationView>,
    pub rows: Vec<SheetRow>,
    pub total: String,
    pub reconciled: bool,
    pub groups: Vec<GroupTotal>,
    pub pending: Vec<String>,
    pub schedule: Option<ScheduleView>,
    /// Última operação que a própria pessoa pode desfazer.
    pub undo: Option<OptionView>,
    pub found: Option<Vec<FoundRow>>,
    pub source: Option<SourceView>,
    pub sources: Vec<OptionView>,
    pub editions: Vec<OptionView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetDetail {
    pub id: String,
    pub title: String,
    pub nature: String,
    pub nature_label: String,
    pub contract: String,
    pub version: i64,
    pub technical_professional_id: String,
    pub technical_professional: String,
    pub created_by: String,
    pub professionals: Vec<OptionView>,
    pub managers: Vec<ManagerView>,
    pub variations: Vec<VariationView>,
    pub works: Vec<OptionView>,
    pub can: BudgetAbilities,
    pub revision: Option<RevisionDetail>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetsState {
    pub current_user_email: String,
    pub organization: Option<BudgetOrganization>,
    pub context_version: i64,
    pub administer: bool,
    pub policy: String,
    pub budgets: Vec<BudgetSummary>,
    pub free_scopes: Vec<FreeScopeView>,
    pub service_groups: Vec<OptionView>,
    pub natures: Vec<OptionView>,
    pub units: Vec<String>,
    pub budget: Option<BudgetDetail>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetsResponse {
    pub state: BudgetsState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
