//! A confirmação e as decisões ficam na mesma transação que a última versão e seu saldo.
use super::{
    contract_start::today,
    measurement_adjustment::adjustment_for_consolidation,
    measurement_records::validate_measurement_period,
    measurement_review::review_for_finalization,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use canteiro_contracts::{
    measurement_finalization::*, measurement_records::MeasurementScope,
    measurement_review::ReviewTarget,
};
use canteiro_domain::{
    ActorId, EntityId, EntityVersion,
    access::{
        AccessAction, AccessError, AccessGrant, AccessScope, ApprovalContext, ApprovalQuorum,
        ApprovalRule, MonetaryImpact, RecordedApproval, ScopeKind, approval_quorum,
        authorize_approval,
    },
    measurement_finalization::{FinancialDecision, ReleaseStatus, totals},
    measurement_records::{HeaderInput, MeasurementKind},
};
use canteiro_persistence::{
    measurement_finalization::{
        FinalDecisionWrite, FinalOperationWrite, FinalSnapshotWrite, FinalizationKey,
        StoredMeasurementFinalDecision, StoredMeasurementFinalization,
    },
    measurement_records::{MeasurementVersionWrite, StoredMeasurementVersion},
};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

fn version(value: i64) -> Result<EntityVersion, AuthError> {
    EntityVersion::new(value).map_err(|_| AuthError::unavailable())
}
fn entity(value: Uuid) -> Result<EntityId, AuthError> {
    EntityId::try_from(value).map_err(|_| AuthError::unavailable())
}
fn actor(value: Uuid) -> Result<ActorId, AuthError> {
    ActorId::try_from(value).map_err(|_| AuthError::unavailable())
}
fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn decode<T: DeserializeOwned>(value: &str) -> Result<T, AuthError> {
    serde_json::from_str(value).map_err(|_| AuthError::unavailable())
}

fn scope(a: &RecordAccess, target: ReviewTarget, at: OffsetDateTime) -> Result<(), AuthError> {
    let work = target.work.as_uuid();
    let contract = target.contract.as_uuid();
    if a.permits(work, AccessAction::View, at)
        && a.permits(contract, AccessAction::View, at)
        && (a.permits(work, AccessAction::ReviewMeasurement, at)
            || a.permits(work, AccessAction::ApproveMeasurement, at)
            || a.permits(contract, AccessAction::EditContractRecord, at))
    {
        Ok(())
    } else {
        Err(record_denied())
    }
}

fn can_prepare(a: &RecordAccess, target: ReviewTarget, at: OffsetDateTime) -> bool {
    a.actor.mfa && a.permits(target.work.as_uuid(), AccessAction::ReviewMeasurement, at)
}
fn can_reopen(a: &RecordAccess, target: ReviewTarget, at: OffsetDateTime) -> bool {
    can_prepare(a, target, at)
        && a.permits(
            target.contract.as_uuid(),
            AccessAction::EditContractRecord,
            at,
        )
}

fn parts(a: &RecordAccess, target: ReviewTarget, version: EntityVersion) -> FinalizationKey {
    FinalizationKey {
        tenant: a.tenant,
        contract: target.contract.as_uuid(),
        work: target.work.as_uuid(),
        measurement: target.measurement.as_uuid(),
        version: version.get(),
    }
}

async fn authority(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    work: Uuid,
) -> Result<MeasurementAuthority, AuthError> {
    let policy = tx
        .access_policies(tenant)
        .await?
        .into_iter()
        .find(|r| r.scope_id == work && r.action == AccessAction::ApproveMeasurement.as_str())
        .filter(|r| r.segregate_proposer)
        .ok_or_else(|| {
            invalid("Peça à administração para configurar a alçada Aprovar medição definitiva nas permissões desta obra.")
        })?;
    Ok(MeasurementAuthority {
        version: policy.version,
        threshold: policy
            .threshold
            .parse()
            .map_err(|_| AuthError::unavailable())?,
        approvals_above_threshold: u8::try_from(policy.approvals_above_threshold)
            .map_err(|_| AuthError::unavailable())?,
    })
}

async fn saved_snapshot(
    tx: &mut AuthTransaction,
    key: FinalizationKey,
) -> Result<(StoredMeasurementFinalization, FinalizationSnapshot), AuthError> {
    let row = tx
        .measurement_finalization(
            key.tenant,
            key.contract,
            key.work,
            key.measurement,
            key.version,
        )
        .await?
        .ok_or_else(record_conflict)?;
    let value: FinalizationSnapshot = decode(&row.payload)?;
    if value.id.as_uuid() != row.id
        || value.definitive_version.get() != key.version
        || value.source_version.get() != row.source_version
        || value.target.measurement.as_uuid() != key.measurement
        || value.target.work.as_uuid() != key.work
        || value.target.contract.as_uuid() != key.contract
        || value.position.reference.tenant_id.as_uuid() != key.tenant
        || value.header.purpose.as_str() != row.purpose
        || value.review_version.get() != row.review_version
        || value.commission_version.get() != row.commission_version
        || value.consolidator.as_uuid() != row.actor_id
        || row.total_amount.parse().ok() != Some(value.totals.period)
    {
        return Err(AuthError::unavailable());
    }
    Ok((row, value))
}

async fn current(
    tx: &mut AuthTransaction,
    key: FinalizationKey,
) -> Result<StoredMeasurementVersion, AuthError> {
    tx.measurement_current(key.tenant, key.contract, key.work, key.measurement)
        .await?
        .ok_or_else(record_denied)
}

async fn prepare(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    target: ReviewTarget,
    row: &StoredMeasurementVersion,
    expected: EntityVersion,
    now: OffsetDateTime,
) -> Result<FinalizationSnapshot, AuthError> {
    if row.version != expected.get() || row.state != "draft" {
        return Err(record_conflict());
    }
    if row.kind != "financial" {
        return Err(invalid(
            "Sem avanço não passa pelo cálculo definitivo e não gera cobrança.",
        ));
    }
    if row.calculation.is_none() {
        return Err(invalid(
            "Valide a conferência técnica da revisão atual antes de consolidar.",
        ));
    }
    let selection = MeasurementScope {
        contract_id: target.contract,
        work_id: target.work,
    };
    validate_measurement_period(tx, a.tenant, selection, row.starts_on, row.ends_on, true).await?;
    let effective = tx
        .execution_schedule_approved(a.tenant, row.contract_id, row.ends_on)
        .await?
        .filter(|entry| entry.version == row.schedule_version)
        .ok_or_else(|| {
            invalid(
                "O cronograma mudou. Atualize a capa e refaça a conferência antes de consolidar.",
            )
        })?;
    let prior = tx
        .measurement_previous_definitive(a.tenant, row.contract_id, row.work_id, row.sequence)
        .await?;
    if prior.as_ref().map(|p| (p.id, p.version)) != row.previous_id.zip(row.previous_version) {
        return Err(record_conflict());
    }
    let technical = review_for_finalization(tx, row, today(now)?).await?;
    if technical.position.reference.global_plan_version != effective.global_plan_version {
        return Err(record_conflict());
    }
    let adjustable =
        adjustment_for_consolidation(tx, row, technical.review_version.get(), &technical.position)
            .await?;
    let previous = if let Some(p) = prior {
        let k = FinalizationKey {
            tenant: a.tenant,
            contract: row.contract_id,
            work: row.work_id,
            measurement: p.id,
            version: p.version,
        };
        let (_, final_value) = saved_snapshot(tx, k).await?;
        Some(final_value)
    } else {
        None
    };
    // MED04: sem medição definitiva, a implantação aceita é o acumulado anterior.
    let opening = if previous.is_none() {
        super::implantation::opening_totals(tx, a.tenant, row.contract_id, row.work_id).await?
    } else {
        None
    };
    let expected_base = previous.as_ref().map_or_else(
        || opening.map_or(super::access::zero(), |o| o.base),
        |p| p.position.accumulated,
    );
    if technical
        .position
        .accumulated
        .value()
        .checked_sub(technical.position.total.value())
        .map_err(|e| invalid(e.to_string()))?
        != expected_base.value()
    {
        return Err(invalid(
            "O acumulado não concilia com a última medição definitiva. Confira o histórico.",
        ));
    }
    let totals = totals(
        &technical.position,
        adjustable.amount,
        previous.as_ref().map(|p| p.totals).or(opening),
    )
    .map_err(|e| invalid(e.to_string()))?;
    let authority = authority(tx, a.tenant, row.work_id).await?;
    let candidate = parts(a, target, expected);
    let mut blocked = tx
        .measurement_final_preparers(candidate)
        .await?
        .into_iter()
        .collect::<BTreeSet<_>>();
    blocked.insert(a.actor.id);
    for e in &technical.events {
        // Technical authors never decide the money from their own validation.
        blocked.insert(e.actor_id.as_uuid());
    }
    let conflicts = blocked
        .into_iter()
        .map(actor)
        .collect::<Result<Vec<_>, _>>()?;
    let label = |id| {
        a.snapshot
            .scopes
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .ok_or_else(record_denied)
    };
    let header: HeaderInput = decode(&row.payload)?;
    if header.kind != MeasurementKind::Financial {
        return Err(AuthError::unavailable());
    }
    let position_as_of = technical
        .events
        .last()
        .ok_or_else(record_conflict)?
        .recorded_at
        .clone();
    let definitive_version = expected.next().map_err(|_| record_conflict())?;
    Ok(FinalizationSnapshot {
        // O ID definitivo e o instante do ato só nascem na confirmação.
        id: target.measurement,
        recorded_at: String::new(),
        target,
        source_version: expected,
        definitive_version,
        review_version: technical.review_version,
        commission_version: technical.commission.version,
        sequence: row.sequence,
        contract_label: label(row.contract_id)?,
        work_label: label(row.work_id)?,
        schedule_version: row.schedule_version,
        header,
        previous: previous.map(|p| FinalPositionReference {
            id: p.target.measurement,
            version: p.definitive_version,
        }),
        position: technical.position,
        adjustment: adjustable,
        commission: technical.commission.value,
        review_events: technical.events,
        totals,
        authority,
        consolidator: actor(a.actor.id)?,
        conflicted: conflicts,
        position_as_of,
    })
}

fn proof(snapshot: &FinalizationSnapshot, why: &str) -> Result<String, AuthError> {
    let payload = encode(&(snapshot, why))?;
    Ok(URL_SAFE_NO_PAD.encode(crypto::hash("measurement-final-preview-v1", &payload)))
}

fn authority_context(f: &FinalizationSnapshot) -> Result<ApprovalContext, AuthError> {
    Ok(ApprovalContext {
        proposal_id: f.id.as_uuid(),
        scope: AccessScope {
            tenant_id: f.position.reference.tenant_id.as_uuid(),
            kind: ScopeKind::Work,
            id: f.target.work.as_uuid(),
        },
        action: AccessAction::ApproveMeasurement,
        version: f.definitive_version.get(),
        proposer_id: f.consolidator.as_uuid(),
        impact: MonetaryImpact::new(f.totals.period, super::access::zero())
            .map_err(approval_error)?,
        rule: ApprovalRule {
            threshold: f.authority.threshold,
            approvals_above_threshold: f.authority.approvals_above_threshold,
            segregate_proposer: true,
        },
        conflicted_users: f.conflicted.iter().map(|v| v.as_uuid()).collect(),
    })
}

fn approval_error(e: AccessError) -> AuthError {
    match e {
        AccessError::ConflictOfInterest => AuthError::new(
            AuthErrorKind::Forbidden,
            "conflict_of_interest",
            "Quem preparou ou conferiu esta medição não pode decidir seu valor. Delegar não remove esse impedimento.",
        ),
        AccessError::ValueLimit => AuthError::new(
            AuthErrorKind::Forbidden,
            "authority_limit",
            "O valor desta medição ultrapassa o limite do vínculo. Solicite decisão de outra pessoa com alçada suficiente.",
        ),
        _ => record_denied(),
    }
}

async fn grant_versions(
    tx: &mut AuthTransaction,
    tenant: Uuid,
) -> Result<BTreeMap<Uuid, i64>, AuthError> {
    Ok(tx
        .access_grants(tenant)
        .await?
        .into_iter()
        .map(|g| (g.id, g.version))
        .collect())
}

fn eligible_grant(
    ctx: &ApprovalContext,
    grants: &[AccessGrant],
    actor: Uuid,
    at: OffsetDateTime,
    grant_id: Uuid,
) -> Result<(), AuthError> {
    let grant = grants
        .iter()
        .find(|grant| grant.id == grant_id)
        .ok_or_else(record_denied)?;
    authorize_approval(
        ctx,
        grant,
        grant
            .source_grant_id
            .and_then(|id| grants.iter().find(|g| g.id == id)),
        actor,
        at,
    )
    .map_err(approval_error)?;
    Ok(())
}

fn records(
    snapshot: &FinalizationSnapshot,
    previous: &[StoredMeasurementFinalDecision],
    versions: &BTreeMap<Uuid, i64>,
    a: &RecordAccess,
    now: OffsetDateTime,
) -> Vec<RecordedApproval> {
    previous
        .iter()
        .filter(|entry| {
            entry.approved
                && versions.get(&entry.grant_id) == Some(&entry.grant_version)
                && a.snapshot.permits(
                    entry.actor_id,
                    snapshot.target.contract.as_uuid(),
                    AccessAction::View,
                    super::access::zero(),
                    now,
                )
        })
        .map(|entry| RecordedApproval {
            proposal_id: snapshot.id.as_uuid(),
            actor_id: entry.actor_id,
            grant_id: entry.grant_id,
            version: snapshot.definitive_version.get(),
        })
        .collect()
}

async fn decisions(
    tx: &mut AuthTransaction,
    k: FinalizationKey,
) -> Result<Vec<StoredMeasurementFinalDecision>, AuthError> {
    Ok(tx
        .measurement_final_decisions(k.tenant, k.contract, k.work, k.measurement, k.version)
        .await?)
}

fn decided(rows: &[StoredMeasurementFinalDecision]) -> FinancialDecision {
    if rows.iter().any(|r| r.outcome == "rejected") {
        FinancialDecision::Rejected
    } else if rows.iter().any(|r| r.outcome == "approved") {
        FinancialDecision::Approved
    } else {
        FinancialDecision::Pending
    }
}

fn decision_fields(state: FinancialDecision) -> &'static str {
    match state {
        FinancialDecision::Pending => "pending",
        FinancialDecision::Approved => "approved",
        FinancialDecision::Rejected => "rejected",
    }
}

async fn outcome(
    tx: &mut AuthTransaction,
    k: FinalizationKey,
    snapshot: &FinalizationSnapshot,
    decisions: &[StoredMeasurementFinalDecision],
) -> Result<(FinancialDecision, ReleaseStatus, Option<EntityId>), AuthError> {
    let decision = decided(decisions);
    let release = tx
        .measurement_final_release(k.tenant, k.contract, k.work, k.measurement, k.version)
        .await?;
    let state = match ReleaseStatus::for_measurement(snapshot.header.purpose, decision) {
        // A final aprovada só libera depois do termo provisório, em ato próprio.
        ReleaseStatus::AwaitingReception
            if decision == FinancialDecision::Approved && release.is_some() =>
        {
            ReleaseStatus::Released
        }
        state => state,
    };
    if release.is_some() != (state == ReleaseStatus::Released)
        || release.as_ref().is_some_and(|r| {
            r.finalization_id != snapshot.id.as_uuid()
                || r.amount.parse().ok() != Some(snapshot.totals.period)
        })
    {
        return Err(AuthError::unavailable());
    }
    Ok((decision, state, release.map(|r| entity(r.id)).transpose()?))
}

fn require_execution_access(
    a: &RecordAccess,
    command: &FinalizationCommand,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    scope(a, command.target, now)?;
    require_mfa(&a.actor)?;
    if match command.change {
        FinalizationChange::Consolidate { .. } => can_prepare(a, command.target, now),
        FinalizationChange::Reopen { .. } => can_reopen(a, command.target, now),
        FinalizationChange::Decide { .. } => a.permits(
            command.target.work.as_uuid(),
            AccessAction::ApproveMeasurement,
            now,
        ),
    } {
        Ok(())
    } else {
        Err(record_denied())
    }
}

fn quorum(
    ctx: &ApprovalContext,
    records: &[RecordedApproval],
    grants: &[AccessGrant],
    now: OffsetDateTime,
) -> Result<ApprovalQuorum, AuthError> {
    approval_quorum(ctx, records, grants, now).map_err(approval_error)
}

mod command;
mod page;
