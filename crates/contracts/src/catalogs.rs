//! Catálogos de custos e preços de referência (issue 16). Preços e fatores trafegam como
//! texto decimal; todo preço vem junto da edição (competência, local, regime e revisão).
//! Textos, situação e o que cada pessoa pode fazer vêm prontos do servidor.
use canteiro_domain::catalog::{CatalogCapability, LicenseKind, PayrollRegime};
use canteiro_domain::units::MeasureUnit;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogsContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Convenção numérica do arquivo, escolhida no envio. Nunca adivinhada.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NumericConvention {
    /// `1.234,56`
    PtBr,
    /// `1234.56`
    Canonical,
}

impl NumericConvention {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PtBr => "pt_br",
            Self::Canonical => "canonical",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::PtBr, Self::Canonical]
            .into_iter()
            .find(|c| c.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::PtBr => "Brasileira (1.234,56)",
            Self::Canonical => "Ponto decimal sem milhar (1234.56)",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogInput {
    pub name: String,
    pub source_name: String,
    pub license_kind: Option<LicenseKind>,
    pub license_holder: String,
    pub license_reference: String,
    pub license_url: String,
    /// `AAAA-MM-DD` ou vazio.
    pub license_accessed_on: String,
    pub license_valid_until: String,
    pub staleness_months: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EditionInput {
    pub catalog_id: String,
    /// `AAAA-MM`.
    pub competence: String,
    pub uf: String,
    pub municipality_code: String,
    pub locality_label: String,
    pub regime: Option<PayrollRegime>,
    pub source_published_on: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum CatalogCommand {
    /// Administrador concede ou retira uma permissão de catálogo.
    SetCapability {
        context: CatalogsContext,
        user_id: String,
        capability: CatalogCapability,
        granted: bool,
        reason: String,
    },
    CreateCatalog {
        context: CatalogsContext,
        catalog: CatalogInput,
    },
    UpdateCatalog {
        context: CatalogsContext,
        catalog_id: String,
        expected_version: i64,
        catalog: CatalogInput,
    },
    CreateEdition {
        context: CatalogsContext,
        edition: EditionInput,
    },
    /// Arquivo `C360-CATALOGO-1` em base64. Conferido na hora; nada fica consultável.
    SubmitImport {
        context: CatalogsContext,
        edition_id: String,
        edition_version: i64,
        file_name: String,
        numeric_convention: NumericConvention,
        content_base64: String,
    },
    /// Descarta a importação com problema e confere o mesmo arquivo de novo (depois de
    /// registrar conversões).
    RevalidateImport {
        context: CatalogsContext,
        import_id: String,
        import_version: i64,
    },
    DiscardImport {
        context: CatalogsContext,
        import_id: String,
        import_version: i64,
        reason: String,
    },
    RegisterConversion {
        context: CatalogsContext,
        catalog_id: String,
        code: String,
        from_unit: MeasureUnit,
        to_unit: MeasureUnit,
        factor: String,
        justification: String,
    },
    /// O revisor confirma o hash do conteúdo que viu.
    PublishEdition {
        context: CatalogsContext,
        edition_id: String,
        edition_version: i64,
        import_id: String,
        import_version: i64,
        reviewed_content_hash: String,
    },
    WithdrawEdition {
        context: CatalogsContext,
        edition_id: String,
        edition_version: i64,
        reason: String,
    },
}

impl CatalogCommand {
    pub fn context(&self) -> &CatalogsContext {
        match self {
            Self::SetCapability { context, .. }
            | Self::CreateCatalog { context, .. }
            | Self::UpdateCatalog { context, .. }
            | Self::CreateEdition { context, .. }
            | Self::SubmitImport { context, .. }
            | Self::RevalidateImport { context, .. }
            | Self::DiscardImport { context, .. }
            | Self::RegisterConversion { context, .. }
            | Self::PublishEdition { context, .. }
            | Self::WithdrawEdition { context, .. } => context,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogOrganization {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogPermissions {
    pub view: bool,
    pub manage: bool,
    pub review: bool,
    /// Administrador com verificação em duas etapas: concede permissões de catálogo.
    pub administer: bool,
    pub mfa: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogSummary {
    pub id: String,
    pub name: String,
    pub source_name: String,
    pub license_text: String,
    pub license_warning: Option<String>,
    pub edition_count: u32,
    pub published_count: u32,
    /// Última edição disponibilizada, com mês e local: nunca "preço atual".
    pub latest_text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EditionSummary {
    pub id: String,
    pub catalog_id: String,
    pub version: i64,
    /// `AAAA-MM`.
    pub competence: String,
    pub competence_text: String,
    pub locality_text: String,
    pub regime_label: String,
    pub revision: i16,
    /// Competência, local, regime e revisão numa linha.
    pub label: String,
    pub status: String,
    pub status_label: String,
    pub withdrawn: bool,
    pub withdrawn_reason: Option<String>,
    pub outdated: bool,
    pub freshness_text: String,
    pub item_count: Option<i32>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ConversionView {
    pub code: String,
    /// "1 t = 1.000 kg".
    pub text: String,
    pub justification: String,
    /// Autor só para quem prepara ou revisa.
    pub author: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogDetail {
    pub id: String,
    pub version: i64,
    pub name: String,
    pub source_name: String,
    pub license_text: String,
    pub license_warning: Option<String>,
    pub staleness_months: i16,
    pub input: CatalogInput,
    pub editions: Vec<EditionSummary>,
    pub conversions: Vec<ConversionView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ItemView {
    pub code: String,
    pub description: String,
    pub category_label: String,
    pub unit: String,
    /// Canônico com 6 casas, ou vazio quando não há preço.
    pub price: String,
    pub price_text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ConversionNeed {
    pub code: String,
    pub from_unit: MeasureUnit,
    pub to_unit: MeasureUnit,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProblemRow {
    pub line: i32,
    pub raw: String,
    pub problems: Vec<String>,
    pub conversion: Option<ConversionNeed>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CategoryCount {
    pub label: String,
    pub count: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportView {
    pub id: String,
    pub version: i64,
    pub status: String,
    pub status_label: String,
    pub file_name: String,
    pub file_text: String,
    pub convention_label: String,
    pub row_count: Option<i32>,
    pub error_count: Option<i32>,
    pub counts: Vec<CategoryCount>,
    /// Hash do conteúdo em hexadecimal, que o revisor confirma ao disponibilizar.
    pub content_hash: String,
    pub file_sha256: String,
    pub author: Option<String>,
    pub created_text: String,
    pub failure_text: Option<String>,
    pub discarded_reason: Option<String>,
    pub problems: Vec<ProblemRow>,
    pub problems_hidden: i64,
    /// Comparação prévia com a edição disponibilizada mais recente da mesma série.
    pub preview: Option<ComparisonView>,
    pub can_discard: bool,
    pub can_revalidate: bool,
    pub can_publish: bool,
    /// Por que esta pessoa não pode disponibilizar, quando a importação está pronta.
    pub publish_block: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EditionDetail {
    pub summary: EditionSummary,
    pub catalog_name: String,
    pub origin_text: String,
    /// Aviso sobre a licença atual do catálogo, que rege novas disponibilizações.
    pub license_warning: Option<String>,
    /// Licença guardada na edição ao disponibilizar; não muda com o catálogo.
    pub published_license: Option<String>,
    pub published_text: Option<String>,
    pub items: Vec<ItemView>,
    pub total: i64,
    pub page: u32,
    pub pages: u32,
    pub text: String,
    pub category: String,
    pub import: Option<ImportView>,
    pub past_imports: Vec<ImportView>,
    pub can_import: bool,
    pub can_withdraw: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DiffRow {
    pub code: String,
    pub kind: String,
    pub kind_label: String,
    pub description: String,
    pub before_text: String,
    pub after_text: String,
    pub difference_text: String,
    pub note: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ComparisonView {
    pub from: EditionSummary,
    pub to: EditionSummary,
    pub added: u32,
    pub removed: u32,
    pub changed: u32,
    pub same: u32,
    pub rows: Vec<DiffRow>,
    pub total: u32,
    pub page: u32,
    pub pages: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct HistoryPointView {
    pub edition_id: String,
    pub label: String,
    pub description: String,
    pub unit: String,
    pub price_text: String,
    pub withdrawn: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CodeHistoryView {
    pub catalog_id: String,
    pub code: String,
    pub points: Vec<HistoryPointView>,
    pub conversions: Vec<ConversionView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CapabilityGrant {
    pub capability: CatalogCapability,
    pub label: String,
    pub granted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogPerson {
    pub user_id: String,
    pub email: String,
    pub grants: Vec<CapabilityGrant>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogsState {
    pub current_user_email: String,
    pub organization: Option<CatalogOrganization>,
    pub context_version: i64,
    pub permissions: CatalogPermissions,
    /// Mês corrente no fuso de São Paulo, `MM/AAAA`.
    pub current_month: String,
    pub catalogs: Vec<CatalogSummary>,
    pub catalog: Option<CatalogDetail>,
    pub edition: Option<EditionDetail>,
    pub comparison: Option<ComparisonView>,
    pub history: Option<CodeHistoryView>,
    /// Somente para quem administra as permissões.
    pub people: Vec<CatalogPerson>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CatalogsResponse {
    pub state: CatalogsState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
