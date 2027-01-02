//! Conclusão, aceite e entrega da obra, separados de cobrança e quitação.
use crate::{authorized_requests::CorrectionChoice, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::ExecutionState,
    decimal::Money,
    measurement_finalization::{FinancialDecision, ReleaseStatus},
    measurement_review::{EvidenceDocument, VerifiedDocument},
    work_reception::{
        Completion, DeliveryDocument, DeliveryDocumentInput, DeliveryDocumentKind, PendingItem,
        Representative, Warranty,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceptionCommand {
    pub context: ReliabilityScope,
    pub contract: EntityId,
    pub work: EntityId,
    /// Quantidade de registros de recebimento conferida na tela.
    pub expected_version: i64,
    pub operation_key: String,
    pub reason: String,
    pub change: ReceptionChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReceptionChange {
    /// Conclusão de obra já medida, sem nova cobrança.
    Close {
        completed_on: CivilDate,
    },
    Provisional {
        /// Conclusão conferida, para recusar termo de outra versão.
        completion: Completion,
        on: CivilDate,
        document: EvidenceDocument,
        signed: bool,
        representatives: Vec<Representative>,
    },
    CancelProvisional,
    Release {
        finalization: EntityId,
    },
    Definitive {
        on: CivilDate,
        document: EvidenceDocument,
        signed: bool,
        representatives: Vec<Representative>,
        documents: Vec<(DeliveryDocumentKind, DeliveryDocumentInput)>,
        warranties: Vec<Warranty>,
        pending: Vec<PendingItem>,
        observations: String,
    },
    PendingDone {
        item: EntityId,
        on: CivilDate,
    },
    CallOpen {
        on: CivilDate,
        due_on: CivilDate,
        responsible: String,
    },
    CallDone {
        call: EntityId,
        on: CivilDate,
    },
}

/// Conteúdo guardado de cada termo.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceptionRecord {
    pub signed: bool,
    pub completion: Option<Completion>,
    pub term: Option<VerifiedDocument>,
    pub representatives: Vec<Representative>,
    pub documents: Vec<(DeliveryDocumentKind, DeliveryDocument)>,
    pub warranties: Vec<Warranty>,
    pub pending: Vec<PendingRecord>,
    pub observations: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingRecord {
    pub id: EntityId,
    pub item: PendingItem,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ReceptionReceipt {
    pub id: EntityId,
    pub repeated: bool,
}

#[derive(Debug, Serialize)]
pub struct ReceptionPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub choices: Vec<CorrectionChoice>,
    pub detail: Option<ReceptionDetail>,
}

#[derive(Debug, Serialize)]
pub struct ReceptionDetail {
    pub contract: EntityId,
    pub work: EntityId,
    pub label: String,
    pub version: i64,
    pub today: CivilDate,
    pub contract_state: ExecutionState,
    pub completion: Option<Completion>,
    /// Última posição definitiva parcial, elegível a encerramento técnico.
    pub closable: Option<Closable>,
    pub final_measurement: Option<FinalMeasurement>,
    pub provisional: Option<ReceptionView>,
    pub definitive: Option<ReceptionView>,
    pub history: Vec<ReceptionView>,
    pub calls: Vec<ServiceCall>,
    /// Identificação e data de conclusão de cada pendência resolvida.
    pub done: Vec<(EntityId, CivilDate, String)>,
    pub commission: Vec<Representative>,
    pub documents: Vec<VerifiedDocument>,
    /// Ausente quando a pessoa não tem papel financeiro no contrato.
    pub financial: Option<FinancialBalance>,
    pub may_accept: bool,
    pub may_release: bool,
    /// MED04. Aviso de saldo implantado que esta tela ainda não considera.
    pub implantation_notice: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Closable {
    pub ends_on: CivilDate,
    pub accumulated: Money,
    pub scope_balance: Money,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FinalMeasurement {
    pub finalization: EntityId,
    pub sequence: i64,
    pub amount: Money,
    pub decision: FinancialDecision,
    pub release: ReleaseStatus,
}

/// Saldos do contrato inteiro. O aceite técnico não os altera.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct FinancialBalance {
    pub to_invoice: Money,
    pub open: Money,
    pub retained: Money,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReceptionView {
    pub id: EntityId,
    pub kind: ReceptionKind,
    pub on: CivilDate,
    pub reason: String,
    pub recorded_at: String,
    pub record: ReceptionRecord,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceptionKind {
    Provisional,
    CancelProvisional,
    Definitive,
}

impl ReceptionKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Provisional => "provisional",
            Self::CancelProvisional => "cancel_provisional",
            Self::Definitive => "definitive",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Provisional => "Recebimento provisório",
            Self::CancelProvisional => "Cancelamento do provisório",
            Self::Definitive => "Recebimento definitivo",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Provisional, Self::CancelProvisional, Self::Definitive]
            .into_iter()
            .find(|k| k.key() == value)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ServiceCall {
    pub id: EntityId,
    pub opened_on: CivilDate,
    pub due_on: CivilDate,
    pub responsible: String,
    pub description: String,
    pub done: Option<(CivilDate, String)>,
}
