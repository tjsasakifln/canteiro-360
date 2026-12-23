//! Carteira de empreendimentos, obras e ativos (issue 12). Nenhum campo aqui concede
//! autorização: o servidor revalida empresa, vínculo, ato na obra, versão e valida de
//! novo coordenadas, rateio e trechos com o mesmo código do domínio usado pelo navegador.
//! Decimais trafegam como texto.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use canteiro_domain::portfolio::{
    AllocationInput, AssetKind, CoordinateOrigin, DimensionUnit, SegmentInput, Tenure, WorkNature,
};
use serde::{Deserialize, Serialize};

/// Empresa e geração da seleção da sessão.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PortfolioContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Localização digitada: município pelo código, endereço e coordenadas opcionais.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LocationInput {
    #[serde(default)]
    pub municipality: String,
    #[serde(default)]
    pub cep: String,
    #[serde(default)]
    pub street: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub district: String,
    #[serde(default)]
    pub latitude: String,
    #[serde(default)]
    pub longitude: String,
    #[serde(default)]
    pub origin: Option<CoordinateOrigin>,
    /// Confirmação explícita de coordenada fora do Brasil.
    #[serde(default)]
    pub confirm_outside_brazil: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorkInput {
    pub nature: Option<WorkNature>,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub enterprise_id: String,
    #[serde(default)]
    pub cost_center_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub road: String,
    #[serde(default)]
    pub dimension: String,
    #[serde(default)]
    pub dimension_unit: Option<DimensionUnit>,
    #[serde(default)]
    pub location: LocationInput,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AssetInput {
    pub name: String,
    pub kind: Option<AssetKind>,
    pub tenure: Option<Tenure>,
    #[serde(default)]
    pub holder_party_id: String,
    #[serde(default)]
    pub location: LocationInput,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EnterpriseInput {
    pub title: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub client_party_id: String,
    #[serde(default)]
    pub cost_center_id: String,
    #[serde(default)]
    pub description: String,
}

/// Vínculo organizacional da obra. Não cria rateio, custo, saldo nem acesso.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Asset,
    Contract,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum PortfolioCommand {
    CreateCostCenter {
        context: PortfolioContext,
        code: String,
        name: String,
    },
    CreateEnterprise {
        context: PortfolioContext,
        enterprise: EnterpriseInput,
    },
    UpdateEnterprise {
        context: PortfolioContext,
        enterprise_id: String,
        expected_version: i64,
        enterprise: EnterpriseInput,
    },
    CreateAsset {
        context: PortfolioContext,
        asset: AssetInput,
    },
    UpdateAsset {
        context: PortfolioContext,
        asset_id: String,
        expected_version: i64,
        asset: AssetInput,
    },
    /// Cria a obra (referência de obra e cadastro na mesma operação).
    CreateWork {
        context: PortfolioContext,
        name: String,
        work: WorkInput,
    },
    /// Cadastro da obra. Versão 0 completa uma obra criada antes da carteira.
    UpdateWork {
        context: PortfolioContext,
        work_id: String,
        expected_version: i64,
        work: WorkInput,
    },
    /// Substitui o conjunto de trechos por uma nova revisão.
    SaveSegments {
        context: PortfolioContext,
        work_id: String,
        expected_version: i64,
        segments: Vec<SegmentInput>,
    },
    /// Nova revisão do rateio de localidade. Só grava se fechar.
    SaveAllocation {
        context: PortfolioContext,
        work_id: String,
        expected_version: i64,
        lines: Vec<AllocationInput>,
    },
    Link {
        context: PortfolioContext,
        work_id: String,
        /// Versão da obra que a pessoa viu.
        expected_version: i64,
        kind: LinkKind,
        target_id: String,
    },
    EndLink {
        context: PortfolioContext,
        work_id: String,
        /// Versão da obra que a pessoa viu.
        expected_version: i64,
        link_id: String,
        reason: String,
    },
    AddExternalId {
        context: PortfolioContext,
        work_id: String,
        /// Versão da obra que a pessoa viu.
        expected_version: i64,
        system: String,
        value: String,
    },
    EndExternalId {
        context: PortfolioContext,
        work_id: String,
        /// Versão da obra que a pessoa viu.
        expected_version: i64,
        external_id: String,
        reason: String,
    },
}

impl PortfolioCommand {
    pub fn context(&self) -> &PortfolioContext {
        match self {
            Self::CreateCostCenter { context, .. }
            | Self::CreateEnterprise { context, .. }
            | Self::UpdateEnterprise { context, .. }
            | Self::CreateAsset { context, .. }
            | Self::UpdateAsset { context, .. }
            | Self::CreateWork { context, .. }
            | Self::UpdateWork { context, .. }
            | Self::SaveSegments { context, .. }
            | Self::SaveAllocation { context, .. }
            | Self::Link { context, .. }
            | Self::EndLink { context, .. }
            | Self::AddExternalId { context, .. }
            | Self::EndExternalId { context, .. } => context,
        }
    }

    /// Obra afetada, quando o ato é sobre uma obra existente.
    pub fn work_id(&self) -> Option<&str> {
        match self {
            Self::UpdateWork { work_id, .. }
            | Self::SaveSegments { work_id, .. }
            | Self::SaveAllocation { work_id, .. }
            | Self::Link { work_id, .. }
            | Self::EndLink { work_id, .. }
            | Self::AddExternalId { work_id, .. }
            | Self::EndExternalId { work_id, .. } => Some(work_id),
            _ => None,
        }
    }
}

/// O que a pessoa pode fazer agora nesta empresa.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PortfolioPermissions {
    /// Administrador com verificação em duas etapas: vê todas as obras e cria cadastros.
    pub administer: bool,
    pub mfa: bool,
}

/// Linha da carteira: uma por obra, por mais vínculos que tenha.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkRow {
    pub id: String,
    pub name: String,
    pub code: String,
    pub nature: Option<WorkNature>,
    /// "Cadastro completo" ou o que falta.
    pub registration: String,
    pub enterprise: String,
    pub municipality: String,
    pub uf: String,
    /// Dimensão com unidade, já formatada.
    pub dimension: String,
    pub located: bool,
    pub allocation_pending: bool,
    pub assets: i64,
    pub contracts: i64,
    pub external_ids: Vec<String>,
}

/// Ponto do mapa privado, já projetado em pixels inteiros.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MapPoint {
    pub id: String,
    pub name: String,
    pub nature: Option<WorkNature>,
    pub x: i64,
    pub y: i64,
    /// Coordenada formatada para leitura.
    pub coordinate: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Count {
    pub label: String,
    pub count: i64,
}

/// Painel inicial: somente o que esta etapa conhece, sobre as obras visíveis e filtradas.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PortfolioSummary {
    pub works: i64,
    pub by_nature: Vec<Count>,
    pub by_uf: Vec<Count>,
    pub unlocated: i64,
    pub incomplete: i64,
    pub allocation_pending: i64,
    /// Soma por unidade ("1.500 m"); unidades diferentes nunca são somadas.
    pub dimension_totals: Vec<String>,
    pub contract_links: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct LinkView {
    pub id: String,
    pub kind: LinkKind,
    pub target_id: String,
    pub label: String,
    /// Contrato cuja obra principal é esta (derivado da referência, não é um vínculo).
    pub principal: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ExternalIdView {
    pub id: String,
    pub system: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AllocationView {
    pub revision: i64,
    pub lines: Vec<AllocationInput>,
    /// Nomes "Município/UF" na ordem das linhas.
    pub names: Vec<String>,
    pub total: String,
    /// O rateio gravado não corresponde à dimensão atual da obra.
    pub outdated: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkDetail {
    pub row: WorkRow,
    /// 0 quando a obra ainda não tem cadastro de carteira.
    pub version: i64,
    pub can_edit: bool,
    /// Valores para o formulário, no formato de entrada.
    pub input: WorkInput,
    pub municipality_name: String,
    pub links: Vec<LinkView>,
    pub external_ids: Vec<ExternalIdView>,
    pub segments_revision: i64,
    pub segments: Vec<SegmentInput>,
    pub allocation: Option<AllocationView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EnterpriseView {
    pub id: String,
    pub version: i64,
    pub input: EnterpriseInput,
    pub client: String,
    pub cost_center: String,
    pub works: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AssetView {
    pub id: String,
    pub version: i64,
    pub input: AssetInput,
    pub holder: String,
    pub municipality: String,
    pub works: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CostCenterView {
    pub id: String,
    pub code: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MunicipalityOption {
    pub code: String,
    pub name: String,
    pub uf: String,
}

/// Filtros da carteira, ecoados na resposta.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PortfolioFilters {
    pub text: String,
    pub nature: Option<WorkNature>,
    pub uf: String,
    pub enterprise_id: String,
    pub asset_id: String,
    pub unlocated: bool,
    pub pending: bool,
    pub offset: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PortfolioState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub permissions: PortfolioPermissions,
    pub filters: PortfolioFilters,
    /// Página atual da lista filtrada.
    pub works: Vec<WorkRow>,
    /// Obras visíveis depois dos filtros.
    pub total: i64,
    pub summary: PortfolioSummary,
    pub map: Vec<MapPoint>,
    pub unlocated: Vec<Choice>,
    pub detail: Option<WorkDetail>,
    /// Empreendimentos, ativos e centros de custo: só para administradores; demais pessoas
    /// recebem só os ligados a obras visíveis, para filtrar.
    pub enterprises: Vec<EnterpriseView>,
    pub assets: Vec<AssetView>,
    pub cost_centers: Vec<CostCenterView>,
    /// Contratos que a pessoa vê, para vincular.
    pub contracts: Vec<Choice>,
    /// Clientes e fornecedores ativos, para empreendimento e ativo (administradores).
    pub parties: Vec<Choice>,
    /// Municípios citados na obra aberta e no filtro, e os da UF consultada.
    pub municipalities: Vec<MunicipalityOption>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PortfolioResponse {
    pub state: PortfolioState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
