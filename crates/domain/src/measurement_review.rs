//! Conferência técnica de medição, sem autorização financeira.
//! Regras CT-10, RT-01/02, MED09/10/11 e OP18 em docs/regras.
use crate::{ActorId, CivilDate, EntityId, EntityVersion, decimal::Money};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommissionRole {
    Oversight,
    Contractor,
    Consultant,
    DirectExecution,
}

impl CommissionRole {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Oversight => "Fiscalização do contratante",
            Self::Contractor => "Representante da contratada",
            Self::Consultant => "Representante da consultoria",
            Self::DirectExecution => "Responsável pela execução direta",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Oversight => "oversight",
            Self::Contractor => "contractor",
            Self::Consultant => "consultant",
            Self::DirectExecution => "direct_execution",
        }
    }

    pub const fn can_review(self) -> bool {
        matches!(self, Self::Oversight | Self::Consultant)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceDocument {
    pub id: EntityId,
    pub version: EntityVersion,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct VerifiedDocument {
    pub reference: EvidenceDocument,
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommissionAssignment {
    pub role: CommissionRole,
    /// Conta autenticada de quem pratica atos. Um representante sem acesso
    /// continua identificado no registro pela responsabilidade e designação.
    pub account: Option<ActorId>,
    pub responsibility: EntityId,
    pub responsibility_version: EntityVersion,
    pub appointment: EvidenceDocument,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub function: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct CommissionMember {
    pub assignment: CommissionAssignment,
    pub professional: EntityId,
    pub name: String,
    pub responsibility_number: String,
    pub responsibility_document: VerifiedDocument,
    pub appointment: VerifiedDocument,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Commission {
    pub direct_execution: bool,
    pub requires_consultant: bool,
    pub members: Vec<CommissionMember>,
}

impl Commission {
    pub fn validate(&self) -> Result<(), ReviewError> {
        let mut roles = BTreeSet::new();
        let mut professionals = BTreeSet::new();
        let mut accounts = BTreeSet::new();
        if self.members.iter().any(|m| {
            !roles.insert(m.assignment.role)
                || !professionals.insert(m.professional)
                || m.assignment
                    .account
                    .is_some_and(|actor| !accounts.insert(actor))
                || m.assignment.starts_on > m.assignment.ends_on
                || !valid_text(&m.assignment.function, 2, 250)
        }) {
            return Err(ReviewError::Assignment);
        }
        let expected = [
            Some(CommissionRole::Oversight),
            Some(if self.direct_execution {
                CommissionRole::DirectExecution
            } else {
                CommissionRole::Contractor
            }),
            self.requires_consultant
                .then_some(CommissionRole::Consultant),
        ]
        .into_iter()
        .flatten()
        .collect::<BTreeSet<_>>();
        if roles != expected
            || !self.members.iter().any(|m| {
                m.assignment.role == CommissionRole::Oversight && m.assignment.account.is_some()
            })
        {
            return Err(ReviewError::Commission);
        }
        Ok(())
    }

    pub fn covers(&self, first: CivilDate, last: CivilDate, reviewed_on: CivilDate) -> bool {
        self.validate().is_ok()
            && self.members.iter().all(|m| {
                m.assignment.starts_on <= first.min(reviewed_on)
                    && m.assignment.ends_on >= last.max(reviewed_on)
            })
    }

    pub fn reviewer(&self, actor: ActorId) -> bool {
        self.members
            .iter()
            .any(|m| m.assignment.account == Some(actor) && m.assignment.role.can_review())
    }
}

pub fn valid_text(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.trim().chars().count())
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ReviewItem {
    pub id: String,
    pub group: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Pending,
    Approved,
    Rejected,
}

impl Decision {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pendente de avaliação",
            Self::Approved => "Aprovado tecnicamente",
            Self::Rejected => "Reprovado",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Evaluation {
    pub decision: Decision,
    pub note: String,
    pub actor: ActorId,
    pub commission_version: EntityVersion,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPhotoRef {
    pub diary: EntityId,
    pub diary_version: EntityVersion,
    pub document: EvidenceDocument,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ReviewPhoto {
    pub reference: ReviewPhotoRef,
    pub diary_day: CivilDate,
    pub captured_on: CivilDate,
    pub group: String,
    pub name: String,
    pub sha256: String,
}

impl ReviewPhoto {
    pub fn in_period(&self, first: CivilDate, last: CivilDate) -> bool {
        (first..=last).contains(&self.captured_on)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ExceptionProposal {
    pub document: VerifiedDocument,
    pub reason: String,
    pub proposed_by: ActorId,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct PhotoException {
    pub proposal: ExceptionProposal,
    pub approval: Option<ExceptionApproval>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ExceptionApproval {
    pub actor: ActorId,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    #[default]
    Open,
    Returned,
    Validated,
}

impl ReviewStatus {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Returned => "returned",
            Self::Validated => "validated",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Open => "Em conferência",
            Self::Returned => "Devolvida para revisão",
            Self::Validated => "Conferência técnica registrada",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum ReviewEvent {
    Evaluated {
        item: String,
        evaluation: Evaluation,
    },
    PhotoAttached {
        photo: ReviewPhoto,
    },
    ExceptionProposed {
        group: String,
        proposal: ExceptionProposal,
    },
    ExceptionApproved {
        group: String,
        approval: ExceptionApproval,
    },
    Returned {
        reason: String,
    },
    Validated {
        on: CivilDate,
        note: String,
        base_after_glosas: Money,
        commission_version: EntityVersion,
    },
}

impl ReviewEvent {
    pub const fn key(&self) -> &'static str {
        match self {
            Self::Evaluated { .. } => "evaluate",
            Self::PhotoAttached { .. } => "attach_photo",
            Self::ExceptionProposed { .. } => "propose_exception",
            Self::ExceptionApproved { .. } => "approve_exception",
            Self::Returned { .. } => "return",
            Self::Validated { .. } => "validate",
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct ReviewState {
    pub status: ReviewStatus,
    pub evaluations: BTreeMap<String, Evaluation>,
    pub photos: Vec<ReviewPhoto>,
    pub exceptions: BTreeMap<String, PhotoException>,
    pub conclusion: Option<String>,
    pub base_after_glosas: Option<Money>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ReviewSummary {
    pub approved: usize,
    pub rejected: usize,
    pub pending: usize,
    pub groups_without_evidence: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ReviewError {
    #[error("Configure os representantes distintos e a conta da fiscalização antes de conferir.")]
    Commission,
    #[error(
        "Confira as funções, datas e identidades dos representantes. A mesma pessoa não pode ocupar duas funções."
    )]
    Assignment,
    #[error(
        "Revise a comissão. As atuações precisam cobrir o período medido e a data da conferência."
    )]
    Expired,
    #[error("O item ou grupo não pertence à evolução apurada nesta revisão.")]
    Item,
    #[error("Registre a justificativa da reprovação, com até 500 caracteres.")]
    Rejection,
    #[error("Confira a documentação e informe um motivo de 2 a 500 caracteres.")]
    Reason,
    #[error("Esta foto já está na conferência.")]
    DuplicatePhoto,
    #[error("Solicite a exceção e aguarde decisão de outra pessoa com autorização para aprovar.")]
    Exception,
    #[error(
        "Esta conferência já tem uma decisão. Abra uma nova revisão da medição para alterá-la."
    )]
    Final,
    #[error(
        "Avalie todos os serviços com avanço antes de concluir, inclusive os que serão glosados."
    )]
    Pending,
    #[error(
        "Confira a falta de evidência para os grupos medidos. Anexe fotos do período ou use uma exceção aprovada."
    )]
    MissingEvidence,
}

impl ReviewState {
    pub fn summary(
        &self,
        items: &[ReviewItem],
        first: CivilDate,
        last: CivilDate,
        commission_version: Option<EntityVersion>,
    ) -> ReviewSummary {
        let approved = items
            .iter()
            .filter(|i| {
                self.evaluations.get(&i.id).is_some_and(|e| {
                    Some(e.commission_version) == commission_version
                        && e.decision == Decision::Approved
                })
            })
            .count();
        let rejected = items
            .iter()
            .filter(|i| {
                self.evaluations.get(&i.id).is_some_and(|e| {
                    Some(e.commission_version) == commission_version
                        && e.decision == Decision::Rejected
                })
            })
            .count();
        let covered: BTreeSet<_> = self
            .photos
            .iter()
            .filter(|p| p.in_period(first, last))
            .map(|p| p.group.as_str())
            .chain(
                self.exceptions
                    .iter()
                    .filter(|(_, e)| e.approval.is_some())
                    .map(|(g, _)| g.as_str()),
            )
            .collect();
        let groups_without_evidence = items
            .iter()
            .map(|item| item.group.as_str())
            .filter(|g| !covered.contains(g))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect();
        ReviewSummary {
            approved,
            rejected,
            pending: items.len() - approved - rejected,
            groups_without_evidence,
        }
    }

    pub fn apply(
        &mut self,
        event: ReviewEvent,
        items: &[ReviewItem],
        first: CivilDate,
        last: CivilDate,
    ) -> Result<(), ReviewError> {
        if self.status != ReviewStatus::Open {
            return Err(ReviewError::Final);
        }
        let includes_group = |group: &str| items.iter().any(|i| i.group == group);
        match event {
            ReviewEvent::Evaluated { item, evaluation } => {
                if !items.iter().any(|i| i.id == item) {
                    return Err(ReviewError::Item);
                }
                if evaluation.decision == Decision::Rejected
                    && !valid_text(&evaluation.note, 2, 500)
                {
                    return Err(ReviewError::Rejection);
                }
                if !valid_text(&evaluation.note, 0, 500) {
                    return Err(ReviewError::Reason);
                }
                self.evaluations.insert(item, evaluation);
            }
            ReviewEvent::PhotoAttached { photo } => {
                if !includes_group(&photo.group) {
                    return Err(ReviewError::Item);
                }
                if self.photos.iter().any(|p| {
                    p.reference == photo.reference
                        || (p.group == photo.group && p.sha256 == photo.sha256)
                }) {
                    return Err(ReviewError::DuplicatePhoto);
                }
                self.photos.push(photo);
            }
            ReviewEvent::ExceptionProposed { group, proposal } => {
                if !includes_group(&group) {
                    return Err(ReviewError::Item);
                }
                if !valid_text(&proposal.reason, 2, 500) {
                    return Err(ReviewError::Reason);
                }
                if self
                    .exceptions
                    .get(&group)
                    .is_some_and(|e| e.approval.is_some())
                {
                    return Err(ReviewError::Exception);
                }
                self.exceptions.insert(
                    group,
                    PhotoException {
                        proposal,
                        approval: None,
                    },
                );
            }
            ReviewEvent::ExceptionApproved { group, approval } => {
                if !valid_text(&approval.reason, 2, 500) {
                    return Err(ReviewError::Reason);
                }
                let entry = self
                    .exceptions
                    .get_mut(&group)
                    .ok_or(ReviewError::Exception)?;
                if entry.proposal.proposed_by == approval.actor || entry.approval.is_some() {
                    return Err(ReviewError::Exception);
                }
                entry.approval.replace(approval);
            }
            ReviewEvent::Returned { reason } => {
                if !valid_text(&reason, 2, 500) {
                    return Err(ReviewError::Reason);
                }
                self.status = ReviewStatus::Returned;
                self.conclusion = Some(reason);
            }
            ReviewEvent::Validated {
                note,
                base_after_glosas,
                commission_version,
                ..
            } => {
                if !valid_text(&note, 2, 500) {
                    return Err(ReviewError::Reason);
                }
                let summary = self.summary(items, first, last, Some(commission_version));
                if items.is_empty() || summary.pending != 0 {
                    return Err(ReviewError::Pending);
                }
                if !summary.groups_without_evidence.is_empty() {
                    return Err(ReviewError::MissingEvidence);
                }
                self.status = ReviewStatus::Validated;
                self.conclusion = Some(note);
                self.base_after_glosas = Some(base_after_glosas);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
