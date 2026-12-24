//! Composições, insumos, BDI e incidências (issue 17). Os números digitados vão como texto
//! no formato brasileiro e o servidor interpreta; valores calculados voltam como texto
//! canônico e como texto pronto para exibir. Situação, memória, preço e o que cada pessoa
//! pode fazer vêm prontos do servidor, que confere de novo cada ato.
use canteiro_domain::composition::{
    ApplyMode, ComponentCategory, CompositionKind, EquipmentUse, PriceBasis,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CompositionsContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Valores de uma revisão de parâmetros de preço (ORC18). Nada vem preenchido.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ParameterInput {
    /// `AAAA-MM`.
    pub base_month: String,
    pub reference_label: String,
    pub reference_salary: String,
    pub hours_per_month: String,
    pub charges_percent: String,
    pub charges_mode: Option<ApplyMode>,
    pub bdi_percent: String,
    pub bdi_mode: Option<ApplyMode>,
    pub discount_percent: String,
    pub equipment_interest_percent: String,
}

/// Tipo de componente.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Item,
    Crew,
    Child,
    Transport,
    Incidence,
}

impl ComponentKind {
    pub const ALL: [Self; 5] = [
        Self::Item,
        Self::Crew,
        Self::Child,
        Self::Transport,
        Self::Incidence,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Crew => "crew",
            Self::Child => "child",
            Self::Transport => "transport",
            Self::Incidence => "incidence",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Item => "Insumo do catálogo",
            Self::Crew => "Integrante da equipe (por hora)",
            Self::Child => "Outra composição",
            Self::Transport => "Transporte por fórmula",
            Self::Incidence => "Incidência percentual",
        }
    }
}

/// Uma linha da composição como a pessoa digitou.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ComponentInput {
    pub kind: Option<ComponentKind>,
    pub category: Option<ComponentCategory>,
    /// Código do item na edição da revisão (insumo, equipe e transporte).
    pub item_code: String,
    /// Unidade da linha (insumo); vazia usa a do item.
    pub line_unit: String,
    /// Coeficiente, quantidade da equipe ou da composição filha.
    pub coefficient: String,
    pub equipment_use: Option<EquipmentUse>,
    /// Código da composição filha.
    pub child_code: String,
    pub mass: String,
    pub distance: String,
    /// `km` ou `m`.
    pub distance_unit: String,
    pub distance_confirmed: bool,
    pub rate: String,
    pub base_positions: Vec<u32>,
    pub base_categories: Vec<ComponentCategory>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DraftInput {
    pub edition_id: String,
    pub informed: bool,
    pub informed_cost: String,
    pub informed_basis: Option<PriceBasis>,
    pub informed_origin: String,
    pub productivity: String,
    pub components: Vec<ComponentInput>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum CompositionCommand {
    CreateParameterSet {
        context: CompositionsContext,
        name: String,
        parameters: ParameterInput,
    },
    SaveParameterDraft {
        context: CompositionsContext,
        set_id: String,
        revision: i32,
        expected_version: i64,
        parameters: ParameterInput,
    },
    /// Novo rascunho a partir da revisão publicada.
    DeriveParameterRevision {
        context: CompositionsContext,
        set_id: String,
        expected_version: i64,
    },
    PublishParameterRevision {
        context: CompositionsContext,
        set_id: String,
        revision: i32,
        expected_version: i64,
    },
    CreateComposition {
        context: CompositionsContext,
        code: String,
        description: String,
        unit: String,
        kind: Option<CompositionKind>,
        edition_id: String,
    },
    SaveDraft {
        context: CompositionsContext,
        composition_id: String,
        revision: i32,
        expected_version: i64,
        draft: DraftInput,
    },
    /// Novo rascunho a partir da revisão publicada, com as composições filhas fixadas na
    /// revisão publicada vigente de cada uma.
    DeriveRevision {
        context: CompositionsContext,
        composition_id: String,
        expected_version: i64,
    },
    PublishRevision {
        context: CompositionsContext,
        composition_id: String,
        revision: i32,
        expected_version: i64,
    },
    Archive {
        context: CompositionsContext,
        composition_id: String,
        expected_version: i64,
        reason: String,
    },
}

impl CompositionCommand {
    pub fn context(&self) -> &CompositionsContext {
        match self {
            Self::CreateParameterSet { context, .. }
            | Self::SaveParameterDraft { context, .. }
            | Self::DeriveParameterRevision { context, .. }
            | Self::PublishParameterRevision { context, .. }
            | Self::CreateComposition { context, .. }
            | Self::SaveDraft { context, .. }
            | Self::DeriveRevision { context, .. }
            | Self::PublishRevision { context, .. }
            | Self::Archive { context, .. } => context,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct CompositionPermissions {
    pub view: bool,
    pub manage: bool,
    pub review: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CompositionOrganization {
    pub id: String,
    pub name: String,
}

/// Revisão de um conjunto de parâmetros, com valores já formatados.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ParameterRevisionView {
    pub revision: i32,
    pub status: String,
    pub status_label: String,
    pub version: i64,
    /// Valores como foram gravados, para editar o rascunho (formato brasileiro).
    pub input: ParameterInput,
    /// Linhas legíveis: "BDI: 20% (aplicar)".
    pub lines: Vec<String>,
    pub author_text: String,
    /// Motivo de não poder publicar, quando houver.
    pub publish_block: Option<String>,
    /// Prévia do rascunho (ORC18): efeito no PU de cada composição publicada, contra a
    /// revisão publicada do mesmo conjunto. Vazio fora de rascunho.
    pub effects: Vec<EffectView>,
}

/// Efeito de um rascunho de conjunto no PU de uma composição publicada.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EffectView {
    pub composition_id: String,
    pub code: String,
    pub before: String,
    pub after: String,
    pub difference: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ParameterSetView {
    pub id: String,
    pub name: String,
    pub version: i64,
    pub current_label: String,
    pub revisions: Vec<ParameterRevisionView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CompositionSummary {
    pub id: String,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub kind_label: String,
    pub status_label: String,
    pub revision_text: String,
    pub mode_text: String,
}

/// Linha da memória de cálculo, com a origem do valor.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MemoryLineView {
    pub position: u32,
    pub label: String,
    pub formula: String,
    pub conversion: Option<String>,
    /// Texto do valor (R$) ou "não somado".
    pub value_text: String,
    pub counted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MemoryGroupView {
    pub category: ComponentCategory,
    pub label: String,
    pub subtotal_text: String,
    pub lines: Vec<MemoryLineView>,
}

/// Preço sob um conjunto de parâmetros.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PriceView {
    pub set_id: String,
    pub set_revision: i32,
    pub set_label: String,
    pub direct_cost: String,
    pub direct_cost_text: String,
    pub bdi_text: String,
    pub discount_text: String,
    pub unit_price: String,
    pub unit_price_text: String,
    pub free: bool,
    pub note: String,
    /// Registrado no banco (revisão publicada) ou só prévia do rascunho.
    pub recorded: bool,
    /// "Registrado em 24/12/2026 às 10:00" ou o aviso de prévia.
    pub recorded_text: String,
    /// Grupos por categoria sob este conjunto.
    pub groups: Vec<MemoryGroupView>,
    /// Erro de cálculo sob este conjunto (por exemplo, encargos ausentes).
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DiffLineView {
    pub field: String,
    pub before: String,
    pub after: String,
    pub difference: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RevisionView {
    pub revision: i32,
    pub status: String,
    pub status_label: String,
    pub version: i64,
    pub edition_label: String,
    pub informed: bool,
    /// Faixa do custo informado: valor, base e origem.
    pub informed_text: Option<String>,
    pub productivity_text: Option<String>,
    pub author_text: String,
    pub publish_block: Option<String>,
    /// Rascunho como gravado, para editar.
    pub draft: DraftInput,
    pub prices: Vec<PriceView>,
    /// Problema estrutural (sem depender de conjunto), por exemplo item sem preço.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct UseView {
    pub composition_id: String,
    pub text: String,
    /// Usa diretamente (componente de uma revisão em rascunho ou publicada).
    pub direct: bool,
}

/// Comparação de preço sob duas revisões de conjunto (ORC18).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ComparisonView {
    pub title: String,
    pub note: String,
    /// A comparação usa um rascunho de conjunto: nada está registrado.
    pub draft: bool,
    pub lines: Vec<DiffLineView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CompositionDetail {
    pub id: String,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub kind_label: String,
    pub status: String,
    pub status_label: String,
    pub version: i64,
    pub archived_reason: Option<String>,
    pub revisions: Vec<RevisionView>,
    /// Composições que usam esta (grafo reverso), a recalcular se ela mudar (ORC16).
    pub dependents: Vec<UseView>,
    /// Comparações de preço (ORC18): entre os dois primeiros conjuntos publicados e, para
    /// cada conjunto com rascunho, entre a revisão publicada e o rascunho.
    pub comparisons: Vec<ComparisonView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EditionOption {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ItemOption {
    pub code: String,
    pub label: String,
    pub category: String,
    pub unit: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CompositionsState {
    pub current_user_email: String,
    pub organization: Option<CompositionOrganization>,
    pub context_version: i64,
    pub permissions: CompositionPermissions,
    pub policy: String,
    pub parameter_sets: Vec<ParameterSetView>,
    pub compositions: Vec<CompositionSummary>,
    pub composition: Option<CompositionDetail>,
    pub editions: Vec<EditionOption>,
    /// Itens da edição do rascunho aberto.
    pub items: Vec<ItemOption>,
    /// Usos de um código de item consultado.
    pub item_uses: Option<(String, Vec<UseView>)>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CompositionsResponse {
    pub state: CompositionsState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
