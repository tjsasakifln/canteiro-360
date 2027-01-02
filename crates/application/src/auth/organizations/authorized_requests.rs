//! Pedidos com decisão integral e alçada independente. O efeito aprovado é
//! gravado na mesma transação, e a recusa não produz efeito.
use super::{
    access::{Snapshot, zero},
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{authorized_requests::*, reliability::ReliabilityScope};
use canteiro_domain::{
    EntityId, EntityVersion,
    access::{
        AccessAction, AccessError, AccessScope, ApprovalContext, ApprovalRule, MonetaryImpact,
        RecordedApproval, ScopeKind, approval_quorum, authorize_approval,
    },
    decimal::Money,
    measurement_suppression::SuppressionLot,
};
use canteiro_persistence::{
    access::StoredGrant,
    authorized_requests::{
        AuthorizedDecisionWrite, AuthorizedRequestWrite, StoredAuthorizedDecision,
        StoredAuthorizedRequest,
    },
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn entity(id: Uuid) -> Result<EntityId, AuthError> {
    EntityId::from_uuid(id).map_err(|_| AuthError::unavailable())
}
pub(super) fn version(value: i64) -> Result<EntityVersion, AuthError> {
    EntityVersion::new(value).map_err(|_| AuthError::unavailable())
}
pub(super) fn stored_money(value: &str) -> Result<Money, AuthError> {
    value.parse().map_err(|_| AuthError::unavailable())
}
fn kind(row: &StoredAuthorizedRequest) -> Result<RequestKind, AuthError> {
    RequestKind::parse(&row.kind).ok_or_else(AuthError::unavailable)
}
pub(super) fn outcome(value: &str) -> Result<RequestOutcome, AuthError> {
    RequestOutcome::parse(value).ok_or_else(AuthError::unavailable)
}
pub(super) fn memory(row: &StoredAuthorizedRequest) -> Result<RequestMemory, AuthError> {
    serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())
}
pub(super) fn lot(row: &StoredAuthorizedRequest) -> Result<SuppressionLot, AuthError> {
    match memory(row)? {
        RequestMemory::Suppression(lot) => Ok(lot),
        _ => Err(AuthError::unavailable()),
    }
}

pub(super) async fn active_lot(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: Uuid,
    measurement: Uuid,
) -> Result<Option<(EntityId, SuppressionLot)>, AuthError> {
    tx.active_suppression(tenant, contract, work, measurement)
        .await?
        .map(|row| Ok((entity(row.id)?, lot(&row)?)))
        .transpose()
}

pub(super) struct Proposal {
    pub kind: RequestKind,
    pub scope: Uuid,
    pub contract: Option<Uuid>,
    pub work: Option<Uuid>,
    pub measurement: Option<(Uuid, i64)>,
    pub related: Option<Uuid>,
    pub amount: Money,
    /// Quem preparou o fato que será decidido, além de quem propõe.
    pub conflicted: BTreeSet<Uuid>,
    pub document: Option<(Uuid, i64, String)>,
    pub memory: RequestMemory,
}

const fn action(kind: RequestKind) -> AccessAction {
    if kind.is_measurement() {
        AccessAction::ApproveMeasurement
    } else {
        AccessAction::AuthorizePayment
    }
}

/// Repetição do mesmo envio. O chamador já conferiu a permissão atual.
pub(super) async fn repeated_request(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    operation: Uuid,
    fingerprint: &[u8],
) -> Result<Option<RequestReceipt>, AuthError> {
    let Some(row) = tx.authorized_request_operation(a.tenant, operation).await? else {
        return Ok(None);
    };
    if row.actor_id != a.actor.id || row.fingerprint != fingerprint {
        return Err(repeated_conflict());
    }
    Ok(Some(RequestReceipt {
        id: entity(row.id)?,
        outcome: outcome(&row.outcome)?,
        repeated: true,
    }))
}

pub(super) async fn propose(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    p: Proposal,
    why: &str,
    operation: Uuid,
    fingerprint: &[u8],
) -> Result<RequestReceipt, AuthError> {
    propose_as(tx, a, Uuid::new_v4(), p, why, (operation, fingerprint)).await
}

/// Pedido com identidade definida por quem o vincula a outro registro.
pub(super) async fn propose_as(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: Uuid,
    mut p: Proposal,
    why: &str,
    (operation, fingerprint): (Uuid, &[u8]),
) -> Result<RequestReceipt, AuthError> {
    let act = action(p.kind);
    let policy = tx
        .access_policies(a.tenant)
        .await?
        .into_iter()
        .find(|r| r.scope_id == p.scope && r.action == act.as_str())
        .filter(|r| r.segregate_proposer)
        .ok_or_else(|| {
            invalid(format!(
                "Peça à administração para configurar a alçada {}, com segregação de quem propõe, nas permissões deste registro.",
                act.label()
            ))
        })?;
    let threshold = stored_money(&policy.threshold)?;
    let approvals = if p.amount >= threshold {
        policy.approvals_above_threshold
    } else {
        1
    };
    p.conflicted.insert(a.actor.id);
    let conflicted = p.conflicted.into_iter().collect::<Vec<_>>();
    if let Some(contract) = p.contract {
        super::implantation::act_guard_for(
            tx,
            a.tenant,
            contract,
            p.work,
            "pedidos de autorização",
        )
        .await?;
    }
    let payload = serde_json::to_string(&p.memory).map_err(|_| AuthError::unavailable())?;
    tx.authorized_request_insert(AuthorizedRequestWrite {
        tenant: a.tenant,
        id,
        kind: p.kind.key(),
        action: act.as_str(),
        scope: p.scope,
        contract: p.contract,
        work: p.work,
        measurement: p.measurement,
        related: p.related,
        amount: &p.amount.to_string(),
        policy_version: policy.version,
        threshold: &policy.threshold,
        approvals_required: approvals,
        conflicted: &conflicted,
        document: p.document.as_ref().map(|d| (d.0, d.1, d.2.as_str())),
        actor: a.actor.id,
        operation,
        fingerprint,
        reason: why,
        payload: &payload,
    })
    .await?;
    tx.org_audit(
        a.tenant,
        a.actor.id,
        "pedido_proposto",
        Some(id),
        &format!("{} no valor de {}", p.kind.label(), p.amount),
    )
    .await?;
    Ok(RequestReceipt {
        id: entity(id)?,
        outcome: RequestOutcome::Pending,
        repeated: false,
    })
}

fn approval_error(e: AccessError) -> AuthError {
    match e {
        AccessError::ConflictOfInterest => AuthError::new(
            AuthErrorKind::Forbidden,
            "conflict_of_interest",
            "Quem propôs ou preparou este fato não pode decidir o pedido. Delegar não remove esse impedimento.",
        ),
        AccessError::ValueLimit => AuthError::new(
            AuthErrorKind::Forbidden,
            "authority_limit",
            "O valor do pedido ultrapassa o limite do seu vínculo. Solicite decisão de outra pessoa com alçada suficiente.",
        ),
        _ => record_denied(),
    }
}

fn approval_context(
    a: &RecordAccess,
    row: &StoredAuthorizedRequest,
) -> Result<ApprovalContext, AuthError> {
    let kind = kind(row)?;
    let scope_kind = a
        .snapshot
        .scopes
        .iter()
        .find(|s| s.id == row.scope_id)
        .map(|s| {
            if s.kind == "work" {
                ScopeKind::Work
            } else {
                ScopeKind::Contract
            }
        })
        .ok_or_else(record_denied)?;
    Ok(ApprovalContext {
        proposal_id: row.id,
        scope: AccessScope {
            tenant_id: a.tenant,
            kind: scope_kind,
            id: row.scope_id,
        },
        action: action(kind),
        version: 1,
        proposer_id: row.actor_id,
        impact: MonetaryImpact::new(stored_money(&row.amount)?, zero()).map_err(approval_error)?,
        // O quórum foi fixado no pedido, com a versão da regra que o definiu.
        rule: ApprovalRule {
            threshold: zero(),
            approvals_above_threshold: u8::try_from(row.approvals_required)
                .map_err(|_| AuthError::unavailable())?,
            segregate_proposer: true,
        },
        conflicted_users: row.conflicted.clone(),
    })
}

fn eligible(
    a: &RecordAccess,
    ctx: &ApprovalContext,
    grants: &[StoredGrant],
    grant: Uuid,
    now: OffsetDateTime,
) -> Result<i64, AuthError> {
    let stored = grants
        .iter()
        .find(|g| g.id == grant && g.user_id == a.actor.id)
        .ok_or_else(record_denied)?;
    let rights = a.snapshot.commercial_rights();
    let right = rights
        .iter()
        .find(|g| g.id == grant)
        .ok_or_else(record_denied)?;
    let source = right
        .source_grant_id
        .and_then(|id| rights.iter().find(|g| g.id == id));
    authorize_approval(ctx, right, source, a.actor.id, now).map_err(approval_error)?;
    Ok(stored.version)
}

/// Consulta do conteúdo exige um papel no fato, não só acesso à obra.
fn may_read(a: &RecordAccess, scope: Uuid, measurement: bool, now: OffsetDateTime) -> bool {
    let acts: &[AccessAction] = if measurement {
        &[
            AccessAction::ReviewMeasurement,
            AccessAction::ApproveMeasurement,
        ]
    } else {
        &[
            AccessAction::RecordPayment,
            AccessAction::AuthorizePayment,
            AccessAction::EditContractRecord,
        ]
    };
    a.permits(scope, AccessAction::View, now) && acts.iter().any(|act| a.permits(scope, *act, now))
}

impl AuthService {
    pub async fn request_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
    ) -> Result<RequestPage, AuthError> {
        self.limit("authorized-request-page", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = RequestPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            requests: vec![],
        };
        let Some(a) = access else {
            tx.commit().await?;
            return Ok(page);
        };
        let now = tx.now().await?;
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let scopes = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| may_read(&a, s.id, true, now) || may_read(&a, s.id, false, now))
            .map(|s| s.id)
            .collect::<Vec<_>>();
        let rows = tx.authorized_requests(a.tenant, &scopes, 60).await?;
        let mut visible = Vec::new();
        for row in rows {
            if may_read(&a, row.scope_id, kind(&row)?.is_measurement(), now) {
                visible.push(row);
            }
        }
        let ids = visible.iter().map(|r| r.id).collect::<Vec<_>>();
        let mut decisions = BTreeMap::<Uuid, Vec<StoredAuthorizedDecision>>::new();
        for row in tx.authorized_decisions(a.tenant, &ids).await? {
            decisions.entry(row.request_id).or_default().push(row);
        }
        let grants = tx.access_grants(a.tenant).await?;
        for row in visible {
            let past = decisions.remove(&row.id).unwrap_or_default();
            page.requests
                .push(request_view(&a, &row, &past, &grants, now)?);
        }
        tx.commit().await?;
        Ok(page)
    }

    pub async fn request_decide(
        &self,
        token: &str,
        command: DecisionCommand,
    ) -> Result<RequestReceipt, AuthError> {
        self.limit("authorized-request-decide", token, 40, 60)
            .await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash(
            "authorized-request-decide-v1",
            &serde_json::to_string(&command).map_err(|_| AuthError::unavailable())?,
        );
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let mut a = a.ok_or_else(record_denied)?;
        require_mfa(&a.actor)?;
        let row = tx
            .authorized_request(a.tenant, command.request.as_uuid())
            .await?
            .ok_or_else(record_denied)?;
        let measurement = kind(&row)?.is_measurement();
        if !may_read(&a, row.scope_id, measurement, tx.now().await?) {
            return Err(record_denied());
        }
        // Mesma ordem de bloqueio usada na consolidação e nas baixas.
        if let (true, Some(contract), Some(work)) = (measurement, row.contract_id, row.work_id) {
            tx.measurement_chain_lock(a.tenant, contract, work).await?;
        }
        tx.financial_lock(a.tenant).await?;
        a.snapshot = Snapshot::load_permissions(&mut tx, a.tenant).await?;
        let now = tx.now().await?;
        if !may_read(&a, row.scope_id, measurement, now) {
            return Err(record_denied());
        }
        if let Some(saved) = tx
            .authorized_decision_operation(a.tenant, operation)
            .await?
        {
            if saved.actor_id != a.actor.id
                || saved.request_id != row.id
                || saved.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(RequestReceipt {
                id: command.request,
                outcome: outcome(&saved.outcome)?,
                repeated: true,
            });
        }
        let row = tx
            .authorized_request(a.tenant, row.id)
            .await?
            .ok_or_else(record_denied)?;
        if outcome(&row.outcome)? != RequestOutcome::Pending {
            return Err(record_conflict());
        }
        let past = tx.authorized_decisions(a.tenant, &[row.id]).await?;
        let (result, grant, valid) = match command.decision {
            RequestDecision::Withdraw => {
                if row.actor_id != a.actor.id {
                    return Err(record_denied());
                }
                (RequestOutcome::Withdrawn, None, 0)
            }
            RequestDecision::Decide {
                grant,
                grant_version,
                approve,
            } => {
                if past.iter().any(|d| d.actor_id == a.actor.id) {
                    return Err(invalid("Sua decisão já foi registrada neste pedido."));
                }
                let ctx = approval_context(&a, &row)?;
                let grants = tx.access_grants(a.tenant).await?;
                if eligible(&a, &ctx, &grants, grant.as_uuid(), now)? != grant_version.get() {
                    return Err(record_conflict());
                }
                let mut approvals = past
                    .iter()
                    .filter(|d| {
                        d.approved
                            && grants.iter().any(|g| {
                                Some(g.id) == d.grant_id && Some(g.version) == d.grant_version
                            })
                    })
                    .filter_map(|d| {
                        Some(RecordedApproval {
                            proposal_id: row.id,
                            actor_id: d.actor_id,
                            grant_id: d.grant_id?,
                            version: 1,
                        })
                    })
                    .collect::<Vec<_>>();
                if approve {
                    approvals.push(RecordedApproval {
                        proposal_id: row.id,
                        actor_id: a.actor.id,
                        grant_id: grant.as_uuid(),
                        version: 1,
                    });
                }
                let quorum = approval_quorum(&ctx, &approvals, a.snapshot.commercial_rights(), now)
                    .map_err(approval_error)?;
                let result = match (approve, quorum.approved) {
                    (false, _) => RequestOutcome::Rejected,
                    (true, false) => RequestOutcome::Pending,
                    (true, true) => RequestOutcome::Approved,
                };
                (
                    result,
                    Some((grant.as_uuid(), grant_version.get())),
                    if approve { quorum.valid } else { 0 },
                )
            }
        };
        if result == RequestOutcome::Approved {
            // O lote precisa continuar igual ao que o histórico produz agora.
            measurement_corrections::revalidate(&mut tx, a.tenant, &row).await?;
        }
        self.locked(&mut tx, token).await?;
        tx.authorized_decision_insert(AuthorizedDecisionWrite {
            tenant: a.tenant,
            request: row.id,
            actor: a.actor.id,
            grant,
            approved: matches!(result, RequestOutcome::Pending | RequestOutcome::Approved),
            outcome: match result {
                RequestOutcome::Pending => "pending",
                RequestOutcome::Approved => "approved",
                RequestOutcome::Rejected => "rejected",
                RequestOutcome::Withdrawn => "withdrawn",
            },
            valid_approvals: i16::from(valid),
            operation,
            fingerprint: &fingerprint,
            reason: why,
        })
        .await?;
        if result == RequestOutcome::Approved {
            finance::apply_approved(&mut tx, &a, &row).await?;
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "pedido_decidido",
            Some(row.id),
            &format!(
                "{}: {}. Nenhuma baixa foi realizada.",
                kind(&row)?.label(),
                result.label()
            ),
        )
        .await?;
        tx.commit().await?;
        Ok(RequestReceipt {
            id: command.request,
            outcome: result,
            repeated: false,
        })
    }
}

fn request_view(
    a: &RecordAccess,
    row: &StoredAuthorizedRequest,
    past: &[StoredAuthorizedDecision],
    grants: &[StoredGrant],
    now: OffsetDateTime,
) -> Result<RequestView, AuthError> {
    let current = outcome(&row.outcome)?;
    let pending = current == RequestOutcome::Pending;
    let mut usable = Vec::new();
    if pending && a.actor.mfa && !past.iter().any(|d| d.actor_id == a.actor.id) {
        let ctx = approval_context(a, row)?;
        for grant in grants
            .iter()
            .filter(|g| g.user_id == a.actor.id && g.scope_id == row.scope_id)
        {
            if let Ok(v) = eligible(a, &ctx, grants, grant.id, now) {
                usable.push((entity(grant.id)?, version(v)?));
            }
        }
    }
    Ok(RequestView {
        id: entity(row.id)?,
        kind: kind(row)?,
        scope_name: a
            .snapshot
            .scopes
            .iter()
            .find(|s| s.id == row.scope_id)
            .map(|s| s.name.clone())
            .ok_or_else(record_denied)?,
        amount: stored_money(&row.amount)?,
        approvals_required: u8::try_from(row.approvals_required)
            .map_err(|_| AuthError::unavailable())?,
        outcome: current,
        reason: row.reason.clone(),
        recorded_at: row.recorded_at.to_rfc3339(),
        memory: memory(row)?,
        decisions: past
            .iter()
            .map(|d| {
                Ok(RequestDecisionView {
                    outcome: outcome(&d.outcome)?,
                    approved: d.approved,
                    reason: d.reason.clone(),
                    recorded_at: d.recorded_at.to_rfc3339(),
                })
            })
            .collect::<Result<_, AuthError>>()?,
        grants: usable,
        may_withdraw: pending && a.actor.mfa && row.actor_id == a.actor.id,
    })
}
