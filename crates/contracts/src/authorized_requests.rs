use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    decimal::Money,
    finance::DirectCommitment,
    measurement_adjustment::AdjustmentCalculation,
    measurement_review::{EvidenceDocument, VerifiedDocument},
    measurement_suppression::{SuppressionInput, SuppressionLot},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Suppression,
    SuppressionAnnulment,
    SuppressionRestore,
    AdjustmentCorrection,
    Commitment,
    Advance,
    RetentionRelease,
    Credit,
}

impl RequestKind {
    pub const ALL: [Self; 8] = [
        Self::Suppression,
        Self::SuppressionAnnulment,
        Self::SuppressionRestore,
        Self::AdjustmentCorrection,
        Self::Commitment,
        Self::Advance,
        Self::RetentionRelease,
        Self::Credit,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Suppression => "suppression",
            Self::SuppressionAnnulment => "suppression_annulment",
            Self::SuppressionRestore => "suppression_restore",
            Self::AdjustmentCorrection => "adjustment_correction",
            Self::Commitment => "commitment",
            Self::Advance => "advance",
            Self::RetentionRelease => "retention_release",
            Self::Credit => "credit",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Suppression => "Supressão de serviço já medido",
            Self::SuppressionAnnulment => "Anulação de supressão antes da consolidação",
            Self::SuppressionRestore => "Anulação de supressão já consolidada",
            Self::AdjustmentCorrection => "Complemento ou correção de reajuste",
            Self::Commitment => "Compra ou despesa direta",
            Self::Advance => "Adiantamento",
            Self::RetentionRelease => "Liberação de retenção contratual",
            Self::Credit => "Crédito de compensação",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == value)
    }
    pub const fn is_measurement(self) -> bool {
        matches!(
            self,
            Self::Suppression
                | Self::SuppressionAnnulment
                | Self::SuppressionRestore
                | Self::AdjustmentCorrection
        )
    }
}

/// Diferença entre o que já foi reconhecido e o cálculo com índices publicados.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CorrectionMemory {
    pub measurement: EntityId,
    pub version: EntityVersion,
    pub sequence: i64,
    pub already_recognized: Money,
    pub revised_total: Money,
    pub difference: Money,
    pub recognized: AdjustmentCalculation,
    pub revised: AdjustmentCalculation,
}

/// Adiantamento, liberação de retenção ou crédito, sempre em um contrato.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractAuthorization {
    pub description: String,
    pub amount: Money,
    pub on: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "memory", rename_all = "snake_case")]
pub enum RequestMemory {
    Suppression(SuppressionLot),
    Correction(Box<CorrectionMemory>),
    Commitment(DirectCommitment),
    Contract(ContractAuthorization),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionCommand {
    pub context: ReliabilityScope,
    pub request: EntityId,
    pub operation_key: String,
    pub reason: String,
    pub decision: RequestDecision,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RequestDecision {
    Decide {
        grant: EntityId,
        grant_version: EntityVersion,
        approve: bool,
    },
    Withdraw,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestOutcome {
    Pending,
    Approved,
    Rejected,
    Withdrawn,
}

impl RequestOutcome {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Aguardando decisão",
            Self::Approved => "Aprovado",
            Self::Rejected => "Rejeitado",
            Self::Withdrawn => "Retirado por quem propôs",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "rejected" => Some(Self::Rejected),
            "withdrawn" => Some(Self::Withdrawn),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestReceipt {
    pub id: EntityId,
    pub outcome: RequestOutcome,
    pub repeated: bool,
}

#[derive(Debug, Serialize)]
pub struct RequestView {
    pub id: EntityId,
    pub kind: RequestKind,
    pub scope_name: String,
    pub amount: Money,
    pub approvals_required: u8,
    pub outcome: RequestOutcome,
    pub reason: String,
    pub recorded_at: String,
    pub memory: RequestMemory,
    pub decisions: Vec<RequestDecisionView>,
    /// Vínculos com que a pessoa atual pode decidir este pedido.
    pub grants: Vec<(EntityId, EntityVersion)>,
    pub may_withdraw: bool,
}

#[derive(Debug, Serialize)]
pub struct RequestDecisionView {
    pub outcome: RequestOutcome,
    pub approved: bool,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Debug, Serialize)]
pub struct RequestPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub requests: Vec<RequestView>,
}

// Correções de medição (#41 e #43).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionCommand {
    pub context: ReliabilityScope,
    pub contract: EntityId,
    pub work: EntityId,
    pub operation_key: String,
    pub reason: String,
    pub change: CorrectionChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CorrectionChange {
    Suppress {
        measurement: EntityId,
        measurement_version: EntityVersion,
        items: Vec<SuppressionInput>,
        document: Option<EvidenceDocument>,
    },
    /// Anula o lote. Se ele já foi consolidado, a execução volta na medição
    /// em conferência, com a memória original.
    Annul {
        lot: EntityId,
        document: Option<EvidenceDocument>,
    },
    CorrectAdjustment {
        measurement: EntityId,
        measurement_version: EntityVersion,
        expected_difference: Money,
        document: EvidenceDocument,
    },
}

#[derive(Debug, Serialize)]
pub struct CorrectionPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub choices: Vec<CorrectionChoice>,
    pub detail: Option<CorrectionDetail>,
}

#[derive(Debug, Serialize)]
pub struct CorrectionChoice {
    pub contract: EntityId,
    pub work: EntityId,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct CorrectionDetail {
    pub contract: EntityId,
    pub work: EntityId,
    pub label: String,
    pub draft: Option<DraftMeasurement>,
    /// Linhas com execução reconhecida na última medição definitiva.
    pub lines: Vec<RecognizedLine>,
    pub lots: Vec<LotView>,
    pub adjustments: Vec<AdjustmentPosition>,
    pub documents: Vec<VerifiedDocument>,
    pub may_propose: bool,
}

#[derive(Debug, Serialize)]
pub struct DraftMeasurement {
    pub id: EntityId,
    pub version: EntityVersion,
    pub sequence: i64,
}

#[derive(Debug, Serialize)]
pub struct RecognizedLine {
    pub id: String,
    pub label: String,
    pub group: String,
    pub unit: String,
    pub accumulated: canteiro_domain::decimal::ExactDecimal,
    pub amount: Money,
}

#[derive(Debug, Serialize)]
pub struct LotView {
    pub id: EntityId,
    pub kind: RequestKind,
    pub outcome: RequestOutcome,
    pub active: bool,
    pub consolidated: bool,
    pub lot: SuppressionLot,
    pub recorded_at: String,
}

#[derive(Debug, Serialize)]
pub struct AdjustmentPosition {
    pub measurement: EntityId,
    pub version: EntityVersion,
    pub sequence: i64,
    pub recognized: Money,
    /// Complementos e correções já aprovados para a mesma competência.
    pub corrected: Money,
    pub pending: bool,
    pub status: String,
    /// Novo total e diferença, quando os índices publicados permitem apurar.
    pub preview: Option<(Money, Money)>,
    pub impediment: Option<String>,
}
