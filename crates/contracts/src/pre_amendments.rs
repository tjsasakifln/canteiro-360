use crate::{measurement_review::ResponsibilityChoice, reliability::ReliabilityScope};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion,
    contracts::ContractRegime,
    decimal::{Money, Quantity, UnitPrice},
    measurement_review::{Commission, CommissionAssignment, VerifiedDocument},
    pre_amendments::{
        AmendmentState, ChangePolicy, PolicyProof, ProposalCalculation, ProposalInput,
    },
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmendmentCommand {
    pub context: ReliabilityScope,
    pub contract: EntityId,
    pub contract_version: EntityVersion,
    pub operation_key: String,
    pub change: AmendmentChange,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum AmendmentChange {
    Open {
        proposal: ProposalInput,
    },
    Edit {
        id: EntityId,
        expected: EntityVersion,
        proposal: ProposalInput,
    },
    Vary {
        id: EntityId,
        expected: EntityVersion,
    },
    Submit {
        id: EntityId,
        expected: EntityVersion,
    },
    Decide {
        id: EntityId,
        expected: EntityVersion,
        grant: EntityId,
        grant_version: EntityVersion,
        approve: bool,
        reason: String,
    },
    Configure {
        expected: Option<EntityVersion>,
        policy: ChangePolicy,
        reason: String,
    },
    ConfigureCommission {
        work: EntityId,
        expected: Option<EntityVersion>,
        include_consultant: bool,
        members: Vec<CommissionAssignment>,
        reason: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommissionProof {
    pub work: EntityId,
    pub version: EntityVersion,
    pub commission: Commission,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DecisionProof {
    pub actor: ActorId,
    pub grant: EntityId,
    pub grant_version: EntityVersion,
    pub source_grant_version: Option<EntityVersion>,
    pub subject_version: EntityVersion,
    pub approved: bool,
    pub reason: String,
    pub instant: String,
}

/// Snapshot completo para decisão e para o futuro instrumento formal. Nenhuma
/// versão ou aprovação enviada pelo cliente é utilizada como prova.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AmendmentSnapshot {
    pub contributors: Vec<ActorId>,
    pub input: ProposalInput,
    pub calculation: ProposalCalculation,
    pub documents: Vec<VerifiedDocument>,
    pub commissions: Vec<CommissionProof>,
    pub policy: Option<PolicyProof>,
    pub general_policy: Option<EntityVersion>,
    pub decisions: Vec<DecisionProof>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AmendmentReceipt {
    pub id: Option<EntityId>,
    pub version: EntityVersion,
    pub variation: Option<i64>,
    pub state: Option<AmendmentState>,
}

#[derive(Debug, Serialize)]
pub struct AmendmentPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub today: CivilDate,
    pub contracts: Vec<Choice>,
    pub detail: Option<AmendmentContract>,
}

#[derive(Debug, Serialize)]
pub struct Choice {
    pub id: EntityId,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct AmendmentContract {
    pub id: EntityId,
    pub version: EntityVersion,
    pub name: String,
    pub regime: ContractRegime,
    pub works: Vec<AmendmentWork>,
    pub proposals: Vec<AmendmentSummary>,
    pub selected: Option<AmendmentDetail>,
    pub policy: Option<(EntityVersion, ChangePolicy)>,
    pub may_configure: bool,
    pub may_propose: bool,
    pub general_policy: bool,
}

#[derive(Debug, Serialize)]
pub struct AmendmentWork {
    pub id: EntityId,
    pub name: String,
    pub may_propose: bool,
    pub services: Vec<AmendmentService>,
    pub documents: Vec<VerifiedDocument>,
    pub commission: Option<AmendmentCommissionSetup>,
}

#[derive(Debug, Serialize)]
pub struct AmendmentCommissionSetup {
    pub version: Option<EntityVersion>,
    pub current: Option<Commission>,
    pub requires_consultant: bool,
    pub direct: bool,
    pub responsibilities: Vec<ResponsibilityChoice>,
    pub accounts: Vec<Choice>,
}

#[derive(Debug, Serialize)]
pub struct AmendmentService {
    pub id: String,
    pub code: String,
    pub group: String,
    pub label: String,
    pub quantity: Quantity,
    pub unit: MeasureUnit,
    pub price: UnitPrice,
    pub amount: Money,
}

#[derive(Debug, Serialize)]
pub struct AmendmentSummary {
    pub id: EntityId,
    pub root: EntityId,
    pub variation: i64,
    pub version: EntityVersion,
    pub title: String,
    pub state: AmendmentState,
}

#[derive(Debug, Serialize)]
pub struct AmendmentDetail {
    pub summary: AmendmentSummary,
    pub snapshot: AmendmentSnapshot,
    pub contract_version: EntityVersion,
    pub author: ActorId,
    pub prior: Option<EntityId>,
    pub history: Vec<AmendmentHistory>,
    pub may_edit: bool,
    pub may_vary: bool,
    pub decision_grants: Vec<AmendmentGrant>,
}

#[derive(Debug, Serialize)]
pub struct AmendmentHistory {
    pub revision: EntityVersion,
    pub author: ActorId,
    pub action: String,
    pub reason: String,
    pub state: AmendmentState,
    pub time: String,
}

#[derive(Debug, Serialize)]
pub struct AmendmentGrant {
    pub id: EntityId,
    pub version: EntityVersion,
}
