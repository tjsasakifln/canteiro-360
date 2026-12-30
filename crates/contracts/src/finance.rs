//! Origem, título, documento, caixa e custo como fatos distintos.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    decimal::{ExactDecimal, Money},
    finance::{
        AppliedDeduction, DeductionInput, DeductionKind, DirectCommitment, Direction,
        EconomicStages, OriginAllocation, OriginKind, WorkShare,
    },
    measurement_review::{EvidenceDocument, VerifiedDocument},
};
use serde::{Deserialize, Serialize};

pub use crate::authorized_requests::ContractAuthorization;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FiscalNature {
    ServiceInvoice,
    GoodsInvoice,
    Receipt,
    Other,
}

impl FiscalNature {
    pub const ALL: [Self; 4] = [
        Self::ServiceInvoice,
        Self::GoodsInvoice,
        Self::Receipt,
        Self::Other,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::ServiceInvoice => "service_invoice",
            Self::GoodsInvoice => "goods_invoice",
            Self::Receipt => "receipt",
            Self::Other => "other",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::ServiceInvoice => "Nota fiscal de serviço",
            Self::GoodsInvoice => "Nota fiscal de mercadoria",
            Self::Receipt => "Recibo",
            Self::Other => "Outro documento",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.key() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractAuthorizationKind {
    Advance,
    RetentionRelease,
    Credit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinanceCommand {
    pub context: ReliabilityScope,
    pub operation_key: String,
    pub reason: String,
    pub change: FinanceChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FinanceChange {
    /// Compra ou despesa sem medição. Segue para decisão antes de existir.
    Commit {
        contract: Option<EntityId>,
        commitment: DirectCommitment,
        document: Option<EvidenceDocument>,
    },
    Authorize {
        kind: ContractAuthorizationKind,
        contract: EntityId,
        input: ContractAuthorization,
        document: Option<EvidenceDocument>,
    },
    Title {
        scope: EntityId,
        description: String,
        due_on: CivilDate,
        allocations: Vec<OriginAllocation>,
        deductions: Vec<DeductionInput>,
    },
    Due {
        title: EntityId,
        expected_version: EntityVersion,
        due_on: CivilDate,
    },
    CancelTitle {
        title: EntityId,
        expected_version: EntityVersion,
    },
    Document {
        scope: EntityId,
        issuer: EntityId,
        nature: FiscalNature,
        series: String,
        number: String,
        issued_on: CivilDate,
        external_reference: String,
        document: Option<EvidenceDocument>,
        titles: Vec<OriginAllocationToTitle>,
    },
    AnnulDocument {
        document: EntityId,
    },
    Account {
        name: String,
    },
    Statement {
        account: EntityId,
        text: String,
    },
    Settle {
        title: EntityId,
        expected_open: Money,
        account: EntityId,
        on: CivilDate,
        amount: Money,
        document: Option<EvidenceDocument>,
    },
    /// Baixa e concilia uma linha do extrato, com data e valor dela.
    SettleEntry {
        title: EntityId,
        expected_open: Money,
        entry: EntityId,
    },
    Reverse {
        settlement: EntityId,
        on: CivilDate,
    },
    Reconcile {
        settlement: EntityId,
        entry: Option<EntityId>,
    },
    Estimate {
        work: EntityId,
        expected_version: i64,
        amount: Money,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginAllocationToTitle {
    pub title: EntityId,
    pub amount: Money,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct FinanceReceipt {
    pub id: EntityId,
    /// O fato ainda depende de decisão independente.
    pub awaiting_decision: bool,
    pub repeated: bool,
}

#[derive(Debug, Serialize)]
pub struct FinancePage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub scopes: Vec<FinanceScope>,
    pub accounts: Vec<(EntityId, String)>,
    pub entries: Vec<StatementEntryView>,
    pub works: Vec<WorkEconomics>,
    pub portfolio: EconomicsPair,
    pub cash: Vec<CashMonth>,
    pub may_record: bool,
    pub detail: Option<FinanceDetail>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FinanceScope {
    pub id: EntityId,
    pub name: String,
    pub contract: bool,
    pub direction: Option<Direction>,
    pub works: Vec<(EntityId, String)>,
}

#[derive(Debug, Serialize)]
pub struct FinanceDetail {
    pub scope: FinanceScope,
    pub origins: Vec<OriginView>,
    pub credits: Vec<CreditView>,
    pub titles: Vec<TitleView>,
    pub documents: Vec<FiscalDocumentView>,
    pub parties: Vec<(EntityId, String)>,
    pub files: Vec<VerifiedDocument>,
    pub retention_open: Money,
    pub may_record: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct OriginView {
    pub id: EntityId,
    pub kind: OriginKind,
    pub direction: Direction,
    pub party: Option<String>,
    pub label: String,
    pub occurred_on: CivilDate,
    pub amount: Money,
    /// Ainda sem título, isto é, a faturar.
    pub open: Money,
    pub cost_centre: Option<String>,
    pub covered_by_contract: bool,
    pub shares: Vec<WorkShare>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CreditView {
    pub id: EntityId,
    pub kind: DeductionKind,
    pub direction: Direction,
    pub label: String,
    pub amount: Money,
    pub open: Money,
}

#[derive(Clone, Debug, Serialize)]
pub struct TitleView {
    pub id: EntityId,
    pub version: EntityVersion,
    pub direction: Direction,
    pub party: Option<String>,
    pub description: String,
    pub due_on: CivilDate,
    pub gross: Money,
    pub deductions: Vec<AppliedDeduction>,
    pub net: Money,
    pub settled: Money,
    pub open: Money,
    pub active: bool,
    pub overdue: bool,
    pub origins: Vec<(String, Money)>,
    pub settlements: Vec<SettlementView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SettlementView {
    pub id: EntityId,
    pub account: EntityId,
    pub on: CivilDate,
    pub amount: Money,
    pub reversal: bool,
    pub reversed: bool,
    pub reconciled: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct FiscalDocumentView {
    pub id: EntityId,
    pub issuer: String,
    pub nature: FiscalNature,
    pub series: String,
    pub number: String,
    pub revision: i32,
    pub issued_on: CivilDate,
    pub amount: Money,
    pub external_reference: Option<String>,
    pub titles: Vec<String>,
    pub annulled: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct StatementEntryView {
    pub id: EntityId,
    pub account: EntityId,
    pub external_id: String,
    pub on: CivilDate,
    pub description: String,
    pub amount: Money,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct EconomicsPair {
    pub cost: EconomicStages,
    pub revenue: EconomicStages,
    pub uncontracted: Money,
    pub final_forecast: Money,
    pub deviation: Money,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkEconomics {
    pub work: EntityId,
    pub name: String,
    pub figures: EconomicsPair,
    pub estimate_version: i64,
    pub may_estimate: bool,
    /// Origem de cada número do quadro.
    pub sources: Vec<FigureSource>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EconomicStage {
    Budgeted,
    Committed,
    Measured,
    Invoiced,
    Settled,
    Open,
    Overdue,
    Retained,
}

impl EconomicStage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Budgeted => "Orçado",
            Self::Committed => "Comprometido",
            Self::Measured => "Medido",
            Self::Invoiced => "Faturado",
            Self::Settled => "Baixado",
            Self::Open => "Em aberto",
            Self::Overdue => "Vencido",
            Self::Retained => "Retido",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FigureSource {
    pub stage: EconomicStage,
    pub direction: Direction,
    pub label: String,
    pub amount: Money,
}

/// Previsto por vencimento em aberto e realizado por baixa conciliada.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CashMonth {
    pub year: i32,
    pub month: u8,
    pub to_receive: Money,
    pub to_pay: Money,
    pub received: Money,
    pub paid: Money,
    pub unreconciled: ExactDecimal,
}
