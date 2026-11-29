//! Decide exclusivamente a conferência técnica da versão exata de uma medição.
use super::{
    access::zero,
    contract_start::today,
    measurement_workbench::recalculate_review,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{
    measurement_review::*, measurement_workbench::DraftCalculation, reliability::ReliabilityScope,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion,
    access::AccessAction,
    contracts::{Contract, InstrumentState},
    measurement_review::*,
};
use canteiro_persistence::{
    measurement_records::StoredMeasurementVersion,
    measurement_review::{
        CommissionWrite, ReviewDocumentProof, ReviewEventWrite, ReviewKey, ReviewOperation,
        ReviewScope, StoredCommission, StoredReviewEvent,
    },
    measurement_workbench::TechnicalPositionWrite,
};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

mod evidence;
mod view;

fn decode<T: DeserializeOwned>(raw: &str) -> Result<T, AuthError> {
    serde_json::from_str(raw).map_err(|_| AuthError::unavailable())
}

fn entity_id(value: Uuid) -> Result<EntityId, AuthError> {
    EntityId::try_from(value).map_err(|_| AuthError::unavailable())
}

fn actor_id(value: Uuid) -> Result<ActorId, AuthError> {
    ActorId::try_from(value).map_err(|_| AuthError::unavailable())
}

fn version(value: i64) -> Result<EntityVersion, AuthError> {
    EntityVersion::new(value).map_err(|_| AuthError::unavailable())
}

fn next(value: Option<EntityVersion>) -> Result<EntityVersion, AuthError> {
    value
        .map_or(Ok(EntityVersion::INITIAL), |v| v.next())
        .map_err(|_| record_conflict())
}

fn key(a: &RecordAccess, target: ReviewTarget, measurement_version: i64) -> ReviewKey {
    ReviewKey {
        scope: ReviewScope {
            tenant: a.tenant,
            work: target.work.as_uuid(),
            contract: target.contract.as_uuid(),
        },
        measurement: target.measurement.as_uuid(),
        measurement_version,
    }
}

fn has_scope(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.permits(s.work, AccessAction::View, now) && a.permits(s.contract, AccessAction::View, now)
}
fn can_configure(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && has_scope(a, s, now)
        && a.permits(s.contract, AccessAction::EditContractRecord, now)
        && a.permits(s.work, AccessAction::ManageTechnicalObligations, now)
}
fn can_evaluate(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    has_scope(a, s, now) && a.permits(s.work, AccessAction::ReviewMeasurement, now)
}
fn can_validate(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    can_evaluate(a, s, now) && a.actor.mfa && a.permits(s.work, AccessAction::TechnicalAccept, now)
}
fn can_approve_exception(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    has_scope(a, s, now)
        && a.actor.mfa
        && a.permits(s.work, AccessAction::ApproveTechnicalException, now)
}
fn can_view(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    has_scope(a, s, now)
        && (a.permits(s.work, AccessAction::ReviewMeasurement, now)
            || a.permits(s.work, AccessAction::ApproveTechnicalException, now)
            || a.permits(s.contract, AccessAction::EditContractRecord, now))
}
fn require_action(
    a: &RecordAccess,
    s: ReviewScope,
    now: OffsetDateTime,
    change: &ReviewChange,
) -> Result<(), AuthError> {
    let permitted = match change {
        ReviewChange::SetCommission { .. } | ReviewChange::ProposeException { .. } => {
            can_configure(a, s, now)
        }
        ReviewChange::ApproveException { .. } => can_approve_exception(a, s, now),
        ReviewChange::Validate { .. } => can_validate(a, s, now),
        _ => can_evaluate(a, s, now),
    };
    if !permitted {
        return Err(record_denied());
    }
    Ok(())
}

fn dates(row: &StoredMeasurementVersion) -> Result<(CivilDate, CivilDate), AuthError> {
    let to_date = |d| CivilDate::from_naive_date(d).map_err(|_| AuthError::unavailable());
    Ok((to_date(row.starts_on)?, to_date(row.ends_on)?))
}

fn items(row: &StoredMeasurementVersion) -> Result<Vec<ReviewItem>, AuthError> {
    let Some(raw) = &row.calculation else {
        return Ok(vec![]);
    };
    let data: DraftCalculation = decode(raw)?;
    Ok(data
        .result
        .lines
        .into_iter()
        .filter(|line| line.technically_assessable)
        .map(|l| ReviewItem {
            id: l.id,
            group: l.group,
            label: l.label,
        })
        .collect())
}

fn commission_projection(row: StoredCommission) -> Result<ReviewCommission, AuthError> {
    Ok(ReviewCommission {
        version: version(row.version)?,
        recorded_at: row.recorded_at.to_rfc3339(),
        reason: row.reason,
        value: decode(&row.payload)?,
    })
}

fn replay(
    rows: Vec<StoredReviewEvent>,
    items: &[ReviewItem],
    period: (CivilDate, CivilDate),
) -> Result<(ReviewState, Vec<ReviewHistory>, Option<i64>), AuthError> {
    let mut state = ReviewState::default();
    let mut history = Vec::with_capacity(rows.len());
    let mut commission_at_last_event = None;
    for row in rows {
        let event: ReviewEvent = decode(&row.payload)?;
        state
            .apply(event.clone(), items, period.0, period.1)
            .map_err(|_| AuthError::unavailable())?;
        commission_at_last_event = Some(row.commission_version);
        history.push(ReviewHistory {
            version: version(row.version)?,
            recorded_at: row.recorded_at.to_rfc3339(),
            action: event,
        });
    }
    Ok((state, history, commission_at_last_event))
}

fn textual_reason(value: &str) -> Result<String, AuthError> {
    if !valid_text(value, 2, 500) {
        return Err(invalid("Registre o motivo com 2 a 500 caracteres."));
    }
    Ok(value.trim().to_owned())
}

struct ReviewWriteContext<'a> {
    scope: ReviewScope,
    row: &'a StoredMeasurementVersion,
    state: &'a ReviewState,
    commission: &'a ReviewCommission,
    items: &'a [ReviewItem],
    actor: ActorId,
    day: CivilDate,
}

async fn review_event(
    tx: &mut AuthTransaction,
    change: ReviewChange,
    data: ReviewWriteContext<'_>,
) -> Result<(ReviewEvent, Option<String>), AuthError> {
    let s = data.scope;
    let mut position = None;
    let event = match change {
        ReviewChange::SetCommission { .. } => return Err(AuthError::unavailable()),
        ReviewChange::Evaluate {
            item,
            decision,
            note,
        } => ReviewEvent::Evaluated {
            item,
            evaluation: Evaluation {
                decision,
                note: note.trim().into(),
                actor: data.actor,
                commission_version: data.commission.version,
            },
        },
        ReviewChange::AttachPhoto { photo: reference } => {
            let saved = tx
                .measurement_review_photo(
                    s,
                    reference.diary.as_uuid(),
                    reference.diary_version.get(),
                    reference.document.id.as_uuid(),
                    reference.document.version.get(),
                )
                .await?
                .ok_or_else(|| {
                    invalid(
                        "Escolha a foto de uma revisão confirmada do diário desta obra e contrato.",
                    )
                })?;
            ReviewEvent::PhotoAttached {
                photo: evidence::photo(saved)?,
            }
        }
        ReviewChange::ProposeException {
            group,
            document,
            reason,
        } => {
            let document = evidence::exact_document(tx, s, document).await?;
            ReviewEvent::ExceptionProposed {
                group,
                proposal: ExceptionProposal {
                    document,
                    reason: textual_reason(&reason)?,
                    proposed_by: data.actor,
                },
            }
        }
        ReviewChange::ApproveException { group, reason } => ReviewEvent::ExceptionApproved {
            group,
            approval: ExceptionApproval {
                actor: data.actor,
                reason: textual_reason(&reason)?,
            },
        },
        ReviewChange::Return { reason } => ReviewEvent::Returned {
            reason: textual_reason(&reason)?,
        },
        ReviewChange::Validate { note } => {
            let period = dates(data.row)?;
            let summary = data.state.summary(
                data.items,
                period.0,
                period.1,
                Some(data.commission.version),
            );
            if summary.pending != 0 || data.items.is_empty() {
                return Err(invalid(ReviewError::Pending.to_string()));
            }
            if !summary.groups_without_evidence.is_empty() {
                return Err(invalid(format!(
                    "Faltam fotos do período ou exceções aprovadas para: {}.",
                    summary.groups_without_evidence.join(", ")
                )));
            }
            if data.row.actor_id == data.actor.as_uuid() {
                return Err(invalid(
                    "Outra pessoa da comissão precisa validar a versão preparada por sua conta.",
                ));
            }
            if tx
                .execution_period_blocked(
                    s.tenant,
                    s.contract,
                    s.work,
                    data.row.starts_on,
                    data.row.ends_on,
                )
                .await?
            {
                return Err(invalid(
                    "O período inclui paralisação desta obra. Devolva a medição para corrigir o intervalo antes da conferência.",
                ));
            }
            let glosed = data
                .state
                .evaluations
                .iter()
                .filter(|(_, v)| {
                    v.commission_version == data.commission.version
                        && v.decision == Decision::Rejected
                })
                .map(|(id, _)| id.clone())
                .collect::<BTreeSet<_>>();
            let proposed = recalculate_review(tx, data.row, &glosed).await?;
            position =
                Some(serde_json::to_string(&proposed).map_err(|_| AuthError::unavailable())?);
            ReviewEvent::Validated {
                on: data.day,
                note: textual_reason(&note)?,
                base_after_glosas: proposed.total,
                commission_version: data.commission.version,
            }
        }
    };
    Ok((event, position))
}

impl AuthService {
    pub async fn measurement_review_execute(
        &self,
        token: &str,
        command: ReviewCommand,
    ) -> Result<ReviewReceipt, AuthError> {
        self.limit("measurement-review-write", token, 90, 60)
            .await?;
        let op = operation_id(&command.operation_key)?;
        let fingerprint =
            Sha256::digest(serde_json::to_vec(&command).map_err(|_| AuthError::unavailable())?);
        let (mut tx, access) = self.record_access(token, Some(&command.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let k = key(&a, command.target, command.measurement_version.get());
        let s = k.scope;
        let now = tx.now().await?;
        require_action(&a, s, now, &command.change)?;
        tx.measurement_chain_lock(s.tenant, s.contract, s.work)
            .await?;
        let row = tx
            .measurement_current(s.tenant, s.contract, s.work, k.measurement)
            .await?
            .ok_or_else(record_denied)?;
        let configuration = matches!(command.change, ReviewChange::SetCommission { .. });
        if let Some(previous) = tx.measurement_review_operation(s.tenant, op).await? {
            if previous.contract_id != s.contract
                || previous.work_id != s.work
                || previous.actor_id != a.actor.id
                || previous.fingerprint.as_slice() != &fingerprint[..]
                || previous.measurement != (!configuration).then_some(k.measurement)
                || previous.measurement_version != (!configuration).then_some(k.measurement_version)
            {
                return Err(repeated_conflict());
            }
            self.locked(&mut tx, token).await?;
            require_action(&a, s, tx.now().await?, &command.change)?;
            tx.commit().await?;
            return Ok(ReviewReceipt {
                recorded_version: version(previous.version)?,
                repeated: true,
            });
        }
        if row.version != k.measurement_version || row.state != "draft" {
            return Err(record_conflict());
        }
        let contract = evidence::instrument(&mut tx, s, row.contract_version).await?;
        let commission = tx
            .measurement_commission(s, None)
            .await?
            .map(commission_projection)
            .transpose()?;
        if commission.as_ref().map(|c| c.version) != command.expected_commission {
            return Err(record_conflict());
        }
        let permission_check = command.change.clone();
        let operation = ReviewOperation {
            actor: a.actor.id,
            operation: op,
            fingerprint: &fingerprint,
        };
        let result = if let ReviewChange::SetCommission {
            include_consultant,
            members,
            reason: why,
        } = command.change
        {
            if members.len() > 3 {
                return Err(invalid(ReviewError::Commission.to_string()));
            }
            let mut checked = Vec::with_capacity(members.len());
            let requires_consultant = include_consultant
                || evidence::contract_needs_consultant(&contract)
                || commission
                    .as_ref()
                    .is_some_and(|c| c.value.requires_consultant);
            for assignment in members {
                if assignment.role.can_review() {
                    let account = assignment.account.ok_or_else(|| {
                        invalid("Vincule a conta de quem praticará a conferência.")
                    })?;
                    if !a.snapshot.permits(
                        account.as_uuid(),
                        s.work,
                        AccessAction::ReviewMeasurement,
                        zero(),
                        now,
                    ) || !a.snapshot.permits(
                        account.as_uuid(),
                        s.work,
                        AccessAction::View,
                        zero(),
                        now,
                    ) || !a.snapshot.permits(
                        account.as_uuid(),
                        s.contract,
                        AccessAction::View,
                        zero(),
                        now,
                    ) {
                        return Err(invalid(
                            "A pessoa que fará a conferência precisa ter acesso à obra e ao contrato e autorização de conferência.",
                        ));
                    }
                }
                checked.push(evidence::member(&mut tx, s, &contract, assignment).await?);
            }
            let value = Commission {
                direct_execution: evidence::direct(&contract),
                requires_consultant,
                members: checked,
            };
            value.validate().map_err(|e| invalid(e.to_string()))?;
            let v = next(command.expected_commission)?;
            let payload = serde_json::to_string(&value).map_err(|_| AuthError::unavailable())?;
            if !tx
                .append_measurement_commission(CommissionWrite {
                    scope: s,
                    version: v.get(),
                    operation,
                    reason: reason(&why)?,
                    payload: &payload,
                })
                .await?
            {
                return Err(record_conflict());
            }
            tx.org_audit(
                s.tenant,
                a.actor.id,
                "medicao_comissao_registrada",
                Some(s.work),
                &format!("Comissão versão {}", v.get()),
            )
            .await?;
            v
        } else {
            let commission =
                commission.ok_or_else(|| invalid(ReviewError::Commission.to_string()))?;
            if row.calculation.is_none() {
                return Err(invalid(
                    "Salve a apuração da medição antes de iniciar a conferência técnica.",
                ));
            }
            let items = items(&row)?;
            let period = dates(&row)?;
            let (mut state, history, _) =
                replay(tx.measurement_review_history(k).await?, &items, period)?;
            if history.last().map(|v| v.version) != command.expected_review {
                return Err(record_conflict());
            }
            if state.status != ReviewStatus::Open {
                return Err(invalid(ReviewError::Final.to_string()));
            }
            let actor = actor_id(a.actor.id)?;
            let day = today(now)?;
            if !matches!(
                command.change,
                ReviewChange::ProposeException { .. } | ReviewChange::ApproveException { .. }
            ) {
                if !commission.value.reviewer(actor) {
                    return Err(record_denied());
                }
                evidence::check_commission(
                    &mut tx,
                    s,
                    &contract,
                    &commission.value,
                    (period.0, period.1, day),
                )
                .await?;
            }
            let (mut event, position) = review_event(
                &mut tx,
                command.change,
                ReviewWriteContext {
                    scope: s,
                    row: &row,
                    state: &state,
                    commission: &commission,
                    items: &items,
                    actor,
                    day,
                },
            )
            .await?;
            if let ReviewEvent::Validated { on, .. } = &mut event {
                self.locked(&mut tx, token).await?;
                let final_now = tx.now().await?;
                require_action(&a, s, final_now, &permission_check)?;
                *on = today(final_now)?;
                evidence::check_commission(
                    &mut tx,
                    s,
                    &contract,
                    &commission.value,
                    (period.0, period.1, *on),
                )
                .await?;
            }
            state
                .apply(event.clone(), &items, period.0, period.1)
                .map_err(|e| invalid(e.to_string()))?;
            let (diary, document) = match &event {
                ReviewEvent::PhotoAttached { photo } => (
                    Some((
                        photo.reference.diary.as_uuid(),
                        photo.reference.diary_version.get(),
                    )),
                    Some(ReviewDocumentProof {
                        document: photo.reference.document.id.as_uuid(),
                        version: photo.reference.document.version.get(),
                        sha256: &photo.sha256,
                    }),
                ),
                ReviewEvent::ExceptionProposed { proposal, .. } => (
                    None,
                    Some(ReviewDocumentProof {
                        document: proposal.document.reference.id.as_uuid(),
                        version: proposal.document.reference.version.get(),
                        sha256: &proposal.document.sha256,
                    }),
                ),
                _ => (None, None),
            };
            let v = next(command.expected_review)?;
            let payload = serde_json::to_string(&event).map_err(|_| AuthError::unavailable())?;
            if !tx
                .append_measurement_review(ReviewEventWrite {
                    key: k,
                    version: v.get(),
                    commission_version: commission.version.get(),
                    operation,
                    action: event.key(),
                    state: state.status.key(),
                    diary,
                    document,
                    payload: &payload,
                })
                .await?
            {
                return Err(record_conflict());
            }
            if let Some(payload) = position {
                tx.measurement_stage_technical_position(&TechnicalPositionWrite {
                    tenant: s.tenant,
                    contract: s.contract,
                    work: s.work,
                    id: k.measurement,
                    measurement_version: k.measurement_version,
                    review_version: v.get(),
                    payload: &payload,
                })
                .await?;
            }
            tx.org_audit(
                s.tenant,
                a.actor.id,
                "medicao_conferencia_tecnica",
                Some(k.measurement),
                &format!(
                    "Conferência {}, edição {} da medição, sem liberação financeira",
                    v.get(),
                    k.measurement_version
                ),
            )
            .await?;
            v
        };
        self.locked(&mut tx, token).await?;
        require_action(&a, s, tx.now().await?, &permission_check)?;
        tx.commit().await?;
        Ok(ReviewReceipt {
            recorded_version: result,
            repeated: false,
        })
    }
}
