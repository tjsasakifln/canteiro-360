//! Encerramento documentado, com consequências e obrigações que continuam.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    contract_closure::{
        ClosureBalances, ClosureKind, ClosureRecord, ClosureSituation, TerminationForm,
    },
    measurement_review::{EvidenceDocument, VerifiedDocument},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosureCommand {
    pub context: ReliabilityScope,
    pub contract: EntityId,
    pub expected_version: i64,
    pub operation_key: String,
    pub kind: ClosureKind,
    pub form: Option<TerminationForm>,
    pub effective_on: CivilDate,
    pub document: Option<EvidenceDocument>,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ClosureReceipt {
    pub id: EntityId,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClosureView {
    pub version: i64,
    pub kind: ClosureKind,
    pub effective_on: CivilDate,
    pub reason: String,
    pub record: ClosureRecord,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClosureDetail {
    pub contract: EntityId,
    pub label: String,
    pub version: i64,
    pub situation: ClosureSituation,
    pub available: Vec<ClosureKind>,
    /// Ausente para quem não consulta o financeiro deste contrato.
    pub balances: Option<ClosureBalances>,
    pub history: Vec<ClosureView>,
    pub documents: Vec<VerifiedDocument>,
    pub may_close: bool,
    /// Compromissos aguardando decisão, que não podem mais ser aprovados.
    pub pending: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClosurePage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub contracts: Vec<(EntityId, String)>,
    pub detail: Option<ClosureDetail>,
}
