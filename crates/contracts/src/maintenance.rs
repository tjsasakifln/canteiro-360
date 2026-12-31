//! Acordos, pedidos, ordens, execução e medição da manutenção privada.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    decimal::{Money, Quantity, UnitPrice},
    maintenance::*,
    measurement_review::{EvidenceDocument, VerifiedDocument},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MaintenanceReceipt {
    pub id: EntityId,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgreementChange {
    SaveLot {
        lot: Option<EntityId>,
        expected_version: i64,
        terms: LotTerms,
    },
    Activate {
        lot: EntityId,
        expected_version: i64,
    },
    /// Acrescenta uma edição à base do lote. Ordens existentes não mudam.
    Load {
        lot: EntityId,
        expected_version: i64,
        catalog: String,
        edition: i32,
        quantities: Vec<ServiceQuantity>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgreementCommand {
    pub context: ReliabilityScope,
    pub contract: EntityId,
    pub operation_key: String,
    pub reason: String,
    pub change: AgreementChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogChoice {
    pub catalog: String,
    pub edition: i32,
    pub label: String,
    pub competence: CivilDate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoadView {
    pub sequence: i64,
    pub catalog: String,
    pub edition: i32,
    pub competence: CivilDate,
    pub items: i64,
    pub reason: String,
    pub recorded_on: CivilDate,
    /// Falso quando o BDI ou o desconto mudou depois da carga.
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PriceView {
    pub code: String,
    pub description: String,
    pub unit: String,
    pub reference_price: UnitPrice,
    pub unit_price: UnitPrice,
    pub competence: CivilDate,
    /// Quantidade ainda disponível. Ausente no regime por valor.
    pub available: Option<Quantity>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LotView {
    pub id: EntityId,
    pub version: i64,
    pub state: LotState,
    pub terms: LotTerms,
    pub supplier_name: String,
    pub balance: LotBalance,
    pub available: Money,
    /// Consumo que já entrou em medição. Não reduz o limite outra vez.
    pub measured: Money,
    pub loads: Vec<LoadView>,
    pub price_count: i64,
    pub prices: Vec<PriceView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgreementDetail {
    pub contract: EntityId,
    pub label: String,
    pub value: Money,
    pub valid_until: CivilDate,
    pub closed_on: Option<CivilDate>,
    pub lots: Vec<LotView>,
    pub suppliers: Vec<(EntityId, String)>,
    pub catalogs: Vec<CatalogChoice>,
    pub may_manage: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgreementPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub contracts: Vec<(EntityId, String)>,
    pub detail: Option<AgreementDetail>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: EntityId,
    pub expected_version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaintenanceChange {
    Link {
        user: EntityId,
        role: MaintenanceRole,
        starts_on: CivilDate,
        ends_on: Option<CivilDate>,
        approval_limit: Option<Money>,
        /// Obrigatória para a executora e ausente nos outros papéis.
        #[serde(default)]
        supplier: Option<EntityId>,
    },
    EndLink {
        link: EntityId,
        on: CivilDate,
    },
    SaveRequest {
        request: Option<Target>,
        input: RequestInput,
    },
    /// Encaminhar, aprovar, cancelar ou descartar o rascunho.
    MoveRequest {
        request: Target,
        to: RequestState,
    },
    SaveOrder {
        request: EntityId,
        order: Option<Target>,
        lot: EntityId,
        due_on: CivilDate,
        items: Vec<ServiceQuantity>,
    },
    MoveOrder {
        order: Target,
        to: OrderState,
    },
    Report {
        order: EntityId,
        performed_on: CivilDate,
        items: Vec<ServiceQuantity>,
        evidence: Vec<EvidenceDocument>,
    },
    Decide {
        report: EntityId,
        expected_version: i64,
        outcome: ReportOutcome,
    },
    Measure {
        reports: Vec<EntityId>,
    },
    MoveMeasurement {
        measurement: Target,
        to: MeasurementState,
    },
    Bill {
        measurement: Target,
        cost_centre: String,
    },
    /// Recupera a medição cuja cobrança foi recusada ou retirada.
    ReturnBilling {
        measurement: Target,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceCommand {
    pub context: ReliabilityScope,
    pub work: EntityId,
    pub operation_key: String,
    pub reason: String,
    pub change: MaintenanceChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkView {
    pub id: EntityId,
    pub user: EntityId,
    pub email: String,
    pub role: MaintenanceRole,
    pub starts_on: CivilDate,
    pub ends_on: Option<CivilDate>,
    pub approval_limit: Option<Money>,
    pub supplier_name: Option<String>,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepView {
    pub version: i64,
    pub state: String,
    pub author: String,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestView {
    pub id: EntityId,
    pub version: i64,
    pub sequence: i64,
    pub state: RequestState,
    pub author: EntityId,
    pub kind: RequestKind,
    pub priority: Priority,
    pub observed_on: CivilDate,
    pub description: String,
    pub photos: Vec<EvidenceDocument>,
    pub order_state: Option<OrderState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderItemView {
    pub code: String,
    pub description: String,
    pub unit: String,
    pub unit_price: UnitPrice,
    pub quantity: Quantity,
    pub amount: Money,
    /// Confirmado pela fiscalização.
    pub executed: Quantity,
    pub informed: Quantity,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportView {
    pub id: EntityId,
    pub version: i64,
    pub performed_on: CivilDate,
    pub outcome: ReportOutcome,
    pub author: String,
    pub reason: String,
    pub decision: Option<String>,
    pub items: Vec<ServiceQuantity>,
    pub evidence: Vec<EvidenceDocument>,
    pub amount: Money,
    pub measurement: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderView {
    pub id: EntityId,
    pub version: i64,
    pub state: OrderState,
    pub lot: EntityId,
    pub lot_name: String,
    pub supplier: EntityId,
    pub supplier_name: String,
    pub total: Money,
    pub reserved: Money,
    pub consumed: Money,
    pub due_on: CivilDate,
    pub author: EntityId,
    /// Itens propostos na versão atual.
    pub items: Vec<OrderItemView>,
    /// Itens que a executora pode realizar agora.
    pub authorized: Vec<OrderItemView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeasurementView {
    pub id: EntityId,
    pub version: i64,
    pub sequence: i64,
    pub state: MeasurementState,
    pub lot_name: String,
    pub amount: Money,
    pub reason: String,
    pub reports: i64,
    pub supplier: EntityId,
    pub contract: EntityId,
    /// Cobrança recusada ou retirada, que pode voltar para novo envio.
    pub returnable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LotChoice {
    pub lot: EntityId,
    pub label: String,
    pub available: Money,
}

/// Totais do ativo. Cada coluna é uma etapa; elas não se somam.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MaintenanceTotals {
    pub authorized: Money,
    pub executed: Money,
    pub measured: Money,
    pub billed: Money,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestTrail {
    pub request: RequestView,
    pub steps: Vec<StepView>,
    pub orders: Vec<OrderView>,
    pub order_steps: Vec<StepView>,
    pub reports: Vec<ReportView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaintenanceDetail {
    pub work: EntityId,
    pub label: String,
    pub today: CivilDate,
    pub me: EntityId,
    pub roles: Vec<MaintenanceRole>,
    pub may_manage: bool,
    pub may_bill: bool,
    pub links: Vec<LinkView>,
    pub members: Vec<(EntityId, String)>,
    pub suppliers: Vec<(EntityId, String)>,
    /// Fornecedoras que a pessoa representa neste ativo.
    pub represents: Vec<EntityId>,
    pub requests: Vec<RequestView>,
    pub trail: Option<RequestTrail>,
    pub lots: Vec<LotChoice>,
    pub measurable: Vec<ReportView>,
    pub measurements: Vec<MeasurementView>,
    pub totals: Option<MaintenanceTotals>,
    pub evidence: Vec<VerifiedDocument>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaintenancePage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub works: Vec<(EntityId, String)>,
    pub detail: Option<MaintenanceDetail>,
}
