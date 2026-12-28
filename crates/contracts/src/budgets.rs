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
    /// Atualização de preços por fator ou índice (issue 20, ORC21 e ORC22). Sem
    /// `preview_hash` o servidor só devolve a prévia; com ele, grava se a prévia não mudou.
    UpdatePrices {
        /// `factor` ou `index`.
        basis: String,
        factor: String,
        index_name: String,
        index_base: String,
        index_current: String,
        /// `MM/AAAA`.
        base_month: String,
        reference_month: String,
        reason: String,
        /// `selection` ou `all`.
        scope: String,
        item_ids: Vec<String>,
        /// Confirmação de aplicar a todos os serviços da revisão.
        confirm_all: bool,
        /// Confirmação de aplicar outro fator a serviço já atualizado nesta revisão.
        confirm_accumulate: bool,
        preview_hash: String,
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
            Self::UpdatePrices { .. } => "budget.prices_update",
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
    /// Nova revisão temporal da mesma variação (issue 20, ORC07): duplicar mantendo preços
    /// ou copiar com preços da edição escolhida. Sem `preview_hash` o servidor só devolve a
    /// prévia; com ele, cria se a prévia não mudou. A revisão de origem não muda.
    CreateRevision {
        context: BudgetsContext,
        source_revision_id: String,
        expected_version: i64,
        /// `duplicate` ou `update`.
        mode: String,
        /// Edição de catálogo disponibilizada, só para `update`.
        edition_id: String,
        reason: String,
        preview_hash: String,
    },
    /// Conferência e aprovação da revisão (issue 21).
    Review {
        context: BudgetsContext,
        revision_id: String,
        expected_version: i64,
        step: ReviewStep,
    },
    /// Importação de planilha em CSV ou XLSX (issue 19).
    Import {
        context: BudgetsContext,
        revision_id: String,
        lease_id: String,
        expected_version: i64,
        step: ImportStep,
    },
}

/// Coluna do arquivo escolhida para um campo do formato.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MappingInput {
    /// Chave do campo: `item`, `level`, `code`, `description`, `unit`, `quantity`,
    /// `unit_price`, `total`, `service_group`, `origin` ou `id`.
    pub field: String,
    /// Coluna do arquivo, a partir de 0 (A); vazio deixa o campo sem coluna.
    pub column: Option<u32>,
}

/// Etapa de um lote de importação. Só quem enviou o lote age sobre ele.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum ImportStep {
    /// Envia o arquivo para a fila de leitura.
    Upload {
        file_name: String,
        /// `pt_br` (1.234,56) ou `canonical` (1234.56) para números escritos como texto.
        numeric_convention: String,
        content_base64: String,
    },
    SetMapping {
        import_id: String,
        mapping: Vec<MappingInput>,
        numeric_convention: String,
    },
    /// Exclui (ou devolve) linhas do lote; as linhas abaixo delas vão junto.
    Exclude {
        import_id: String,
        lines: Vec<u32>,
        excluded: bool,
    },
    /// Aplica o lote inteiro, de uma vez, conforme a prévia vista.
    Confirm {
        import_id: String,
        preview_hash: String,
    },
    Discard {
        import_id: String,
    },
}

impl ImportStep {
    pub const fn act(&self) -> &'static str {
        match self {
            Self::Upload { .. } => "budget.import_upload",
            Self::SetMapping { .. } => "budget.import_mapping",
            Self::Exclude { .. } => "budget.import_exclude",
            Self::Confirm { .. } => "budget.import_confirm",
            Self::Discard { .. } => "budget.import_discard",
        }
    }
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
            | Self::Sheet { context, .. }
            | Self::CreateRevision { context, .. }
            | Self::Review { context, .. }
            | Self::Import { context, .. } => context,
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
    /// Lotes de importação recentes da própria pessoa nesta revisão.
    pub imports: Vec<ImportSummary>,
    /// Prévia do lote aberto.
    pub import: Option<ImportPreview>,
    /// Número de serviços e total que a exportação leva.
    pub export: ExportView,
    /// De onde veio esta revisão (issue 20); ausente na primeira revisão da variação.
    pub lineage: Option<Box<LineageView>>,
    /// Atualizações de preço registradas nesta revisão, da mais recente para a mais antiga.
    pub price_updates: Vec<PriceUpdateView>,
    /// Criar nova revisão a partir desta: só para gestor com vínculo de edição.
    pub new_revision: Option<Box<NewRevisionView>>,
    /// Conferência, finalização e aprovação (issue 21).
    pub review: Option<Box<ReviewView>>,
}

/// Origem da revisão: revisão de origem, como foi criada, por quê, por quem e quando.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct LineageView {
    pub source_sequence: i32,
    pub mode_label: String,
    pub edition: String,
    pub reason: String,
    pub author: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PriceUpdateView {
    pub id: String,
    pub created_at: String,
    pub author: String,
    pub basis_label: String,
    pub factor: String,
    pub index: String,
    pub reference_month: String,
    pub reason: String,
    pub scope_label: String,
    pub lines: i32,
    pub total_before: String,
    pub total_after: String,
    pub accumulated: bool,
    pub undone: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct NewRevisionView {
    pub allowed: bool,
    pub blocked_reason: String,
    pub next_sequence: i32,
    pub source_version: i64,
    /// Edições de catálogo disponibilizadas, para copiar com preços atualizados.
    pub editions: Vec<OptionView>,
}

/// Linha da prévia de cópia ou atualização de preços.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ChangeLine {
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub price_before: String,
    pub price_after: String,
    pub total_before: String,
    pub total_after: String,
    pub changed: bool,
    pub note: String,
}

/// Prévia calculada no servidor antes de gravar; confirmar reenvia o comando com `hash`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ChangePreview {
    /// `revision` ou `prices`.
    pub kind: String,
    pub title: String,
    pub summary: Vec<String>,
    /// Alteradas primeiro, até o limite exibido.
    pub lines: Vec<ChangeLine>,
    pub lines_omitted: u32,
    pub affected: u32,
    pub unchanged: u32,
    pub total_before: String,
    pub total_after: String,
    pub difference: String,
    pub warnings: Vec<String>,
    /// Ação em todos os serviços: exige confirmação própria.
    pub needs_all_confirmation: bool,
    pub all_count: u32,
    /// Serviços já atualizados nesta revisão: aplicar outro fator exige confirmação.
    pub needs_accumulate_confirmation: bool,
    pub accumulated_count: u32,
    pub hash: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ExportView {
    pub services: u32,
    pub levels: u32,
    pub total: String,
    pub filter: String,
    pub format: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportSummary {
    pub id: String,
    pub file_name: String,
    /// `queued`, `ready`, `failed`, `applied` ou `discarded`.
    pub status: String,
    pub status_label: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MappingView {
    pub field: String,
    pub label: String,
    pub required: bool,
    pub column: Option<u32>,
}

/// Linha da prévia: o que acontece com ela e por quê.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportLine {
    pub line: u32,
    pub item: String,
    pub level: String,
    /// `insert`, `update`, `unchanged`, `rejected` ou `excluded`.
    pub action: String,
    pub action_label: String,
    pub text: String,
    pub issues: Vec<String>,
    pub warnings: Vec<String>,
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportPreview {
    pub id: String,
    pub file_name: String,
    pub file_kind: String,
    pub file_sha256: String,
    pub status: String,
    pub status_label: String,
    /// Motivo da recusa do arquivo, ou resultado da aplicação.
    pub message: String,
    pub sheet: String,
    pub numeric_convention: String,
    pub fields: Vec<MappingView>,
    pub columns: Vec<OptionView>,
    pub missing: Vec<String>,
    pub rows: u32,
    pub valid: u32,
    pub inserts: u32,
    pub updates: u32,
    pub unchanged: u32,
    pub rejected: u32,
    pub excluded: u32,
    pub warnings: u32,
    /// Linhas da revisão que não aparecem no arquivo e ficam como estão.
    pub absent: u32,
    pub total_before: String,
    pub total_after: String,
    pub effect: String,
    /// Rejeitadas primeiro; depois alterações, inclusões e avisos, até o limite exibido.
    pub lines: Vec<ImportLine>,
    pub lines_omitted: u32,
    /// Linhas excluídas além das mostradas (a lista tem o mesmo teto da prévia).
    pub excluded_omitted: u32,
    /// O que a planilha mostra de modo diferente do que guarda (linhas e colunas ocultas,
    /// formatos que exibem outro valor): conferir antes de importar.
    pub file_notes: Vec<String>,
    pub preview_hash: String,
    pub version: i64,
    pub can_confirm: bool,
    pub blocked_reason: String,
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
    /// Prévia de nova revisão ou de atualização de preços; nada foi gravado.
    pub preview: Option<Box<ChangePreview>>,
}

/// Ato de conferência e aprovação da revisão (issue 21). Finalizar e aprovar levam o
/// resumo da conferência vista (geral e por seção); se algo mudou, nada é gravado e a
/// resposta diz o que mudou.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewStep {
    Finalize {
        review_hash: String,
        sections: Vec<String>,
    },
    Return {
        reason: String,
    },
    Approve {
        review_hash: String,
        sections: Vec<String>,
    },
    Unapprove {
        reason: String,
    },
}

impl ReviewStep {
    pub const fn act(&self) -> &'static str {
        match self {
            Self::Finalize { .. } => "budget.review_finalize",
            Self::Return { .. } => "budget.review_return",
            Self::Approve { .. } => "budget.review_approve",
            Self::Unapprove { .. } => "budget.review_unapprove",
        }
    }
}

/// Resumo SHA-256 de uma seção da conferência.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReviewSectionView {
    pub key: String,
    pub label: String,
    pub hash: String,
}

/// Item da conferência (ORC20): peso, texto e onde se corrige.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct FindingView {
    pub code: String,
    /// `finalize`, `approve` ou `notice`.
    pub level: String,
    pub level_label: String,
    pub message: String,
    /// `header`, `managers`, `sheet`, `item`, `group`, `schedule`, `technical` ou `revision`.
    pub target_kind: String,
    pub target_id: String,
    pub action_label: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SummaryLine {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ComparisonLine {
    pub code: String,
    pub unit: String,
    pub change: String,
}

/// Diferença para a última revisão aprovada da variação ou para a revisão de origem.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ComparisonView {
    pub against: String,
    pub total_before: String,
    pub total_after: String,
    pub difference: String,
    pub added: u32,
    pub removed: u32,
    pub changed: u32,
    pub omitted: u32,
    pub lines: Vec<ComparisonLine>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReviewActView {
    pub label: String,
    pub version: i64,
    pub author: String,
    pub at: String,
    pub reason: String,
    pub hash: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ApprovedView {
    pub act_id: String,
    pub sha256: String,
    pub at: String,
    pub author: String,
    pub total: String,
    pub download: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReviewView {
    pub hash: String,
    pub sections: Vec<ReviewSectionView>,
    pub findings: Vec<FindingView>,
    pub finalize_blockers: u32,
    pub approve_blockers: u32,
    pub notices: u32,
    pub summary: Vec<SummaryLine>,
    pub comparison: Option<ComparisonView>,
    pub can_finalize: bool,
    pub can_return: bool,
    pub can_approve: bool,
    pub can_unapprove: bool,
    /// Por que a pessoa não pode agir agora, e como resolver.
    pub notes: Vec<String>,
    pub signatures: String,
    pub acts: Vec<ReviewActView>,
    pub approved: Option<ApprovedView>,
}
