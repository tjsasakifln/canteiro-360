//! #38 e #39. Proposta/decisão não aplicam instrumento, prazo, saldo nem pagamento.
use super::{
    access::zero,
    contract_start::today,
    measurement_review::evidence::{self, check_commission, verified_document},
    projects::{RecordAccess, operation_id, record_conflict, record_denied, repeated_conflict},
    *,
};
use canteiro_contracts::{
    measurement_finalization::FinalizationSnapshot, pre_amendments::*,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion,
    access::{
        self as access_rules, AccessAction, ApprovalContext, ApprovalRule, RecordedApproval,
        ScopeKind,
    },
    contracts::{Contract, InstrumentState},
    decimal::{ExactDecimal, Money},
    measurement_calculation::{MeasurementResult, MeasurementTerms},
    measurement_review::{Commission, EvidenceDocument, VerifiedDocument, valid_text},
    pre_amendments::*,
};
use canteiro_persistence::{
    access::{StoredGrant, StoredPolicy},
    commercial::CommercialKind,
    measurement_review::{CommissionWrite, ReviewOperation, ReviewScope},
    pre_amendments::{AmendmentWrite, PolicyWrite, StoredAmendmentSummary, StoredPreAmendment},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod view;

#[derive(Deserialize)]
struct Instrument {
    contract: Contract,
}

fn decode<T: DeserializeOwned>(raw: &str) -> Result<T, AuthError> {
    serde_json::from_str(raw).map_err(|_| AuthError::unavailable())
}
fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn entity(value: Uuid) -> Result<EntityId, AuthError> {
    EntityId::from_uuid(value).map_err(|_| AuthError::unavailable())
}
fn account(value: Uuid) -> Result<ActorId, AuthError> {
    ActorId::from_uuid(value).map_err(|_| AuthError::unavailable())
}
fn version(value: i64) -> Result<EntityVersion, AuthError> {
    EntityVersion::new(value).map_err(|_| AuthError::unavailable())
}
fn next(value: EntityVersion) -> Result<EntityVersion, AuthError> {
    value.next().map_err(|_| record_conflict())
}
fn state(value: &str) -> Result<AmendmentState, AuthError> {
    Ok(match value {
        "review" => AmendmentState::Review,
        "pending" => AmendmentState::Pending,
        "released" => AmendmentState::Released,
        "rejected" => AmendmentState::Rejected,
        "inactive" => AmendmentState::Inactive,
        "incorporated" => AmendmentState::Incorporated,
        _ => return Err(AuthError::unavailable()),
    })
}

fn review_scope(a: &RecordAccess, contract: EntityId, work: EntityId) -> ReviewScope {
    ReviewScope {
        tenant: a.tenant,
        contract: contract.as_uuid(),
        work: work.as_uuid(),
    }
}

fn policy_missing() -> AuthError {
    invalid(
        "Configure a alçada para aprovar alterações do contrato em Acessos e a política de rotas do pré-aditivo antes de enviar a proposta.",
    )
}
fn fresh_conflict() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "pre_amendment_reference_changed",
        "A referência de prazo, saldo, comissão ou alçada mudou. Em conferência, salve a proposta novamente. Se já estiver em aprovação, crie uma variação e confira os dados antes de enviar.",
    )
}

fn allows(
    a: &RecordAccess,
    scope: Uuid,
    act: AccessAction,
    value: Money,
    now: OffsetDateTime,
) -> bool {
    a.permits(scope, AccessAction::View, now)
        && a.snapshot.permits(a.actor.id, scope, act, value, now)
}
fn may_configure(a: &RecordAccess, contract: EntityId, now: OffsetDateTime) -> bool {
    a.administrator
        && a.actor.mfa
        && allows(
            a,
            contract.as_uuid(),
            AccessAction::EditContractRecord,
            zero(),
            now,
        )
}

fn may_configure_commission(
    a: &RecordAccess,
    contract: EntityId,
    work: EntityId,
    now: OffsetDateTime,
) -> bool {
    a.actor.mfa
        && allows(
            a,
            contract.as_uuid(),
            AccessAction::EditContractRecord,
            zero(),
            now,
        )
        && allows(
            a,
            work.as_uuid(),
            AccessAction::ManageTechnicalObligations,
            zero(),
            now,
        )
}
fn may_see(a: &RecordAccess, snapshot: &AmendmentSnapshot, now: OffsetDateTime) -> bool {
    snapshot
        .calculation
        .works
        .iter()
        .all(|w| a.permits(w.as_uuid(), AccessAction::View, now))
}
fn can_propose(
    a: &RecordAccess,
    contract: EntityId,
    works: &BTreeSet<EntityId>,
    amount: Money,
    now: OffsetDateTime,
) -> bool {
    allows(
        a,
        contract.as_uuid(),
        AccessAction::ProposeChange,
        amount,
        now,
    ) && works
        .iter()
        .all(|w| allows(a, w.as_uuid(), AccessAction::ProposeChange, amount, now))
}

/// Contrato assinado com os aditivos já formalizados. A versão devolvida é a
/// do instrumento original, que os atos anteriores continuam referenciando.
pub(super) async fn instrument(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    now: OffsetDateTime,
    lock: bool,
) -> Result<(EntityVersion, Contract), AuthError> {
    let (version, contract) = signed_instrument(tx, a, id, now, lock).await?;
    Ok((
        version,
        formal_amendments::amended_contract(tx, contract).await?,
    ))
}

pub(super) async fn signed_instrument(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    now: OffsetDateTime,
    lock: bool,
) -> Result<(EntityVersion, Contract), AuthError> {
    a.require(id.as_uuid(), AccessAction::View, now)?;
    let row = tx
        .commercial_current(
            a.tenant,
            CommercialKind::Contract,
            id.as_uuid(),
            id.as_uuid(),
            lock,
        )
        .await?
        .ok_or_else(record_denied)?;
    let current = decode::<Instrument>(&row.payload)?.contract;
    if current.tenant().as_uuid() != a.tenant
        || current.id() != id
        || current.instrument_state() != InstrumentState::Formalized
    {
        return Err(invalid(
            "Abra um contrato formalizado para preparar a proposta.",
        ));
    }
    Ok((version(row.version)?, current))
}

async fn general_policy(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: EntityId,
) -> Result<Option<StoredPolicy>, AuthError> {
    Ok(tx.access_policies(tenant).await?.into_iter().find(|p| {
        p.scope_id == contract.as_uuid() && p.action == AccessAction::ApproveChange.as_str()
    }))
}

async fn latest_snapshot(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: EntityId,
    work: EntityId,
) -> Result<Option<FinalizationSnapshot>, AuthError> {
    let Some(row) = tx
        .measurement_previous_definitive(a.tenant, contract.as_uuid(), work.as_uuid(), i64::MAX)
        .await?
    else {
        return Ok(None);
    };
    let proof=tx.measurement_finalization(a.tenant,contract.as_uuid(),work.as_uuid(),row.id,row.version).await?
        .ok_or_else(||invalid("A medição definitiva anterior não tem a posição reconhecida. Confira seu histórico antes de propor alteração."))?;
    let snap: FinalizationSnapshot = decode(&proof.payload)?;
    if snap.definitive_version.get() != row.version
        || snap.target.contract != contract
        || snap.target.work != work
        || snap.target.measurement.as_uuid() != row.id
    {
        return Err(AuthError::unavailable());
    }
    Ok(Some(snap))
}

fn observed(
    values: &mut BTreeMap<(EntityId, String), ExactDecimal>,
    work: EntityId,
    contract: &Contract,
    position: MeasurementResult,
) -> Result<(), AuthError> {
    let known = contract.works().get(&work).ok_or_else(record_denied)?;
    for line in position.lines {
        match line.terms {
            MeasurementTerms::Unit { service_key, .. } => {
                let current = line.current.ok_or_else(AuthError::unavailable)?;
                let at = values
                    .entry((work, service_key))
                    .or_insert(ExactDecimal::ZERO);
                *at = at
                    .checked_add(current)
                    .map_err(|_| AuthError::unavailable())?;
            }
            MeasurementTerms::Global { items, .. } => {
                let progress = line.current.ok_or_else(AuthError::unavailable)?;
                if progress.is_zero() {
                    continue;
                }
                // Uma etapa global é reconhecida pelo critério de entrega.
                // Seu rateio interno não prova quantidade física por item.
                // Proteger todos os itens já alcançados evita reduzir serviço
                // com execução reconhecida baseada em uma proporção hipotética.
                for item in items {
                    let quantity = known
                        .services()
                        .iter()
                        .find(|s| {
                            // Itens de etapa suplementar guardam o serviço de origem.
                            Some(s.budget_line_id.as_str()) == item.id.split(":supl:").next()
                        })
                        .ok_or_else(AuthError::unavailable)?
                        .quantity
                        .value();
                    let service = item.id.split(":supl:").next().unwrap_or_default();
                    let at = values
                        .entry((work, service.to_owned()))
                        .or_insert(ExactDecimal::ZERO);
                    *at = (*at).max(quantity);
                }
            }
            MeasurementTerms::Incidence { .. } => {}
        }
    }
    Ok(())
}

async fn calculate_snapshot(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    input: ProposalInput,
    now: OffsetDateTime,
) -> Result<AmendmentSnapshot, AuthError> {
    if input.on > today(now)? {
        return Err(invalid("A data da proposta não pode estar no futuro."));
    }
    let linked = proposed_works(&input, contract).map_err(|e| invalid(e.to_string()))?;
    if !can_propose(a, contract.id(), &linked, zero(), now) {
        return Err(record_denied());
    }
    let (calculation, documents) = verified_inputs(tx, a, contract, &input, linked).await?;
    if !can_propose(
        a,
        contract.id(),
        &calculation.works,
        calculation.impact.authority_amount(),
        now,
    ) {
        return Err(record_denied());
    }
    Ok(AmendmentSnapshot {
        contributors: vec![account(a.actor.id)?],
        input,
        calculation,
        documents,
        commissions: vec![],
        policy: None,
        general_policy: None,
        decisions: vec![],
    })
}

async fn verified_inputs(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    input: &ProposalInput,
    linked: BTreeSet<EntityId>,
) -> Result<(ProposalCalculation, Vec<VerifiedDocument>), AuthError> {
    let contract_id = contract.id();
    let mut deadlines = BTreeMap::new();
    let mut quantities = BTreeMap::new();
    // Todos os consumidores da cadeia de medição usam este bloqueio. A ordem
    // estável é a mesma para proposta com mais de uma obra.
    for &work in &linked {
        tx.measurement_chain_lock(a.tenant, contract_id.as_uuid(), work.as_uuid())
            .await?;
        let window = tx
            .measurement_start_window(a.tenant, contract_id.as_uuid(), work.as_uuid())
            .await?;
        if let Some(window) = window {
            let convert = |on| CivilDate::from_naive_date(on).map_err(|_| AuthError::unavailable());
            let end = tx
                .execution_window_end(a.tenant, contract_id.as_uuid(), work.as_uuid())
                .await?
                .ok_or_else(AuthError::unavailable)?;
            deadlines.insert(
                work,
                DeadlineBase {
                    starts: convert(window.starts_on)?,
                    original_end: convert(window.ends_on)?,
                    formal_end: convert(end)?,
                },
            );
        } else {
            // Antes da OS existe a referência formal do instrumento, não uma
            // data de início efetivo. O ato desta etapa continua propositivo.
            let planned = contract.draft().dates.execution;
            deadlines.insert(
                work,
                DeadlineBase {
                    starts: planned.start_on,
                    original_end: planned.formal_end_on,
                    formal_end: planned.formal_end_on,
                },
            );
        }
        // MED04: antes da primeira medição nova, o acumulado observado é o
        // saldo aceito na implantação, o mesmo que a formalização considera.
        let position = match latest_snapshot(tx, a, contract_id, work).await? {
            Some(previous) => Some(previous.position),
            None => {
                super::implantation::opening_now(
                    tx,
                    a.tenant,
                    contract_id.as_uuid(),
                    work.as_uuid(),
                )
                .await?
            }
        };
        if let Some(position) = position {
            observed(&mut quantities, work, contract, position)?;
        }
    }
    let calculation =
        calculate(contract, input, &deadlines, &quantities).map_err(|e| invalid(e.to_string()))?;
    let mut documents = Vec::new();
    let mut seen = BTreeSet::new();
    let requested = input.documents.iter().copied().chain(
        input
            .time
            .iter()
            .flat_map(|t| [Some(t.memory), t.updated_schedule].into_iter().flatten()),
    );
    for reference in requested {
        if !seen.insert((reference.id, reference.version)) {
            return Err(invalid(
                "Não repita a mesma revisão de documento na proposta.",
            ));
        }
        documents.push(scoped_document(tx, a, contract_id, &linked, reference).await?);
    }
    Ok((calculation, documents))
}

async fn scoped_document(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: EntityId,
    works: &BTreeSet<EntityId>,
    reference: EvidenceDocument,
) -> Result<VerifiedDocument, AuthError> {
    for &work in works {
        if let Some(row) = tx
            .measurement_review_document(
                review_scope(a, contract, work),
                reference.id.as_uuid(),
                reference.version.get(),
            )
            .await?
        {
            return verified_document(row);
        }
    }
    Err(invalid(
        "Escolha a revisão PDF de um documento técnico da própria obra ou do contrato.",
    ))
}

async fn commissions(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    calc: &ProposalCalculation,
    proposal_on: CivilDate,
    action_on: CivilDate,
) -> Result<Vec<CommissionProof>, AuthError> {
    let mut proofs = Vec::with_capacity(calc.works.len());
    for &work in &calc.works {
        let scope = review_scope(a, contract.id(), work);
        let row=tx.measurement_commission(scope,None).await?.ok_or_else(||invalid(
            "Configure uma comissão válida em cada obra afetada antes de enviar, com funções, designações e responsabilidades compatíveis com o ato."))?;
        let commission: Commission = decode(&row.payload)?;
        if !commission.covers(proposal_on, proposal_on, action_on) {
            return Err(invalid(
                "Há profissional cuja atuação não cobre a data da proposta ou o dia da decisão. Atualize a comissão.",
            ));
        }
        check_commission(
            tx,
            scope,
            contract,
            &commission,
            (proposal_on, proposal_on, action_on),
        )
        .await?;
        proofs.push(CommissionProof {
            work,
            version: version(row.version)?,
            commission,
        });
    }
    Ok(proofs)
}

async fn current_policy(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    calc: &ProposalCalculation,
) -> Result<(PolicyProof, EntityVersion), AuthError> {
    let local = tx
        .pre_amendment_policy(a.tenant, contract.id().as_uuid())
        .await?
        .ok_or_else(policy_missing)?;
    let general = general_policy(tx, a.tenant, contract.id())
        .await?
        .ok_or_else(policy_missing)?;
    let policy: ChangePolicy = decode(&local.policy)?;
    let general_rule = ApprovalRule {
        threshold: general
            .threshold
            .parse()
            .map_err(|_| AuthError::unavailable())?,
        approvals_above_threshold: u8::try_from(general.approvals_above_threshold)
            .map_err(|_| AuthError::unavailable())?,
        segregate_proposer: true,
    };
    let desired = policy
        .required(contract.draft().regime, calc)
        .map_err(|e| invalid(e.to_string()))?;
    let general_min = general_rule
        .required_approvals(calc.impact)
        .map_err(|_| AuthError::unavailable())?;
    Ok((
        PolicyProof {
            version: version(local.version)?,
            route: calc.route,
            required: desired.max(general_min),
        },
        version(general.version)?,
    ))
}

/// Proposta liberada, reconferida contra a base vigente. Uma medição posterior
/// à liberação é admitida; mudança de valor, prazo ou documento não é.
pub(super) async fn released_proposal(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    id: EntityId,
    expected: EntityVersion,
    now: OffsetDateTime,
) -> Result<AmendmentSnapshot, AuthError> {
    let row = tx
        .pre_amendment_current(a.tenant, contract.id().as_uuid(), id.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    let snapshot: AmendmentSnapshot = decode(&row.payload)?;
    if !may_see(a, &snapshot, now) {
        return Err(record_denied());
    }
    if row.version != expected.get() {
        return Err(record_conflict());
    }
    if !state(&row.state)?.eligible_for_instrument() {
        return Err(invalid(
            "Somente uma proposta liberada pode originar o aditivo formal.",
        ));
    }
    let linked = snapshot.calculation.works.clone();
    let (calculation, documents) =
        verified_inputs(tx, a, contract, &snapshot.input, linked).await?;
    let comparable = |value: &ProposalCalculation| {
        let mut value = value.clone();
        for line in &mut value.lines {
            line.recognized_floor = ExactDecimal::ZERO;
        }
        value
    };
    if comparable(&calculation) != comparable(&snapshot.calculation)
        || documents != snapshot.documents
    {
        return Err(AuthError::new(
            AuthErrorKind::Conflict,
            "released_proposal_outdated",
            "A base do contrato mudou depois da liberação. Prepare nova proposta sobre o valor e o prazo vigentes.",
        ));
    }
    Ok(AmendmentSnapshot {
        calculation,
        ..snapshot
    })
}

fn authority(
    a: &RecordAccess,
    row: &StoredPreAmendment,
    s: &AmendmentSnapshot,
) -> Result<ApprovalContext, AuthError> {
    let rule = s.policy.as_ref().ok_or_else(AuthError::unavailable)?;
    // A aprovação já tem o quórum calculado pelo maior dos limites. Reusar o
    // motor de segregação e delegação exige uma regra que conserve esse número.
    let conflicted = std::iter::once(row.author_id)
        .chain(s.contributors.iter().copied().map(ActorId::as_uuid))
        .chain(
            s.commissions
                .iter()
                .flat_map(|p| p.commission.members.iter())
                .filter_map(|m| m.assignment.account.map(ActorId::as_uuid)),
        )
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok(ApprovalContext {
        proposal_id: row.id,
        scope: access_rules::AccessScope {
            tenant_id: a.tenant,
            kind: ScopeKind::Contract,
            id: row.contract_id,
        },
        action: AccessAction::ApproveChange,
        version: row.subject_version,
        proposer_id: row.author_id,
        impact: s.calculation.impact,
        rule: ApprovalRule {
            threshold: zero(),
            approvals_above_threshold: rule.required,
            segregate_proposer: true,
        },
        conflicted_users: conflicted,
    })
}

fn fresh_grant(stored: &[StoredGrant], id: Uuid) -> Option<&StoredGrant> {
    stored.iter().find(|g| g.id == id)
}

fn source_version(stored: &[StoredGrant], grant: &StoredGrant) -> Option<i64> {
    grant
        .source_grant_id
        .and_then(|id| fresh_grant(stored, id))
        .map(|g| g.version)
}

fn check_decider(
    a: &RecordAccess,
    ctx: &ApprovalContext,
    grants: &[StoredGrant],
    grant: EntityId,
    expected: EntityVersion,
    now: OffsetDateTime,
) -> Result<Option<EntityVersion>, AuthError> {
    let row = fresh_grant(grants, grant.as_uuid())
        .filter(|g| g.user_id == a.actor.id)
        .ok_or_else(record_denied)?;
    if row.version != expected.get() {
        return Err(record_conflict());
    }
    let rights = a.snapshot.commercial_rights();
    let right = rights
        .iter()
        .find(|g| g.id == row.id)
        .ok_or_else(record_denied)?;
    let source = right
        .source_grant_id
        .and_then(|id| rights.iter().find(|g| g.id == id));
    access_rules::authorize_approval(ctx, right, source, a.actor.id, now).map_err(|e| {
        AuthError::new(
            AuthErrorKind::Forbidden,
            "pre_amendment_authority",
            e.to_string(),
        )
    })?;
    source_version(grants, row).map(version).transpose()
}

fn receipt(row: &StoredPreAmendment) -> Result<AmendmentReceipt, AuthError> {
    Ok(AmendmentReceipt {
        id: Some(entity(row.id)?),
        version: version(row.version)?,
        variation: Some(row.variation),
        state: Some(state(&row.state)?),
    })
}

fn summary(row: StoredAmendmentSummary) -> Result<AmendmentSummary, AuthError> {
    Ok(AmendmentSummary {
        id: entity(row.id)?,
        root: entity(row.root_id)?,
        variation: row.variation,
        version: version(row.version)?,
        title: row.title,
        state: state(&row.state)?,
    })
}

struct Event<'a> {
    id: Uuid,
    root: Uuid,
    prior: Option<Uuid>,
    variation: i64,
    version: EntityVersion,
    subject: EntityVersion,
    author: Uuid,
    operation: Uuid,
    fingerprint: &'a [u8],
    state: AmendmentState,
    action: &'static str,
    reason: &'a str,
}

impl<'a> Event<'a> {
    fn first(
        prior: Option<&StoredPreAmendment>,
        a: &RecordAccess,
        operation: Uuid,
        fingerprint: &'a [u8],
        reason: &'a str,
    ) -> Result<Self, AuthError> {
        let id = Uuid::new_v4();
        Ok(Self {
            id,
            root: prior.map_or(id, |v| v.root_id),
            prior: prior.map(|v| v.id),
            variation: prior
                .map_or(Some(1), |v| v.variation.checked_add(1))
                .ok_or_else(record_conflict)?,
            version: EntityVersion::INITIAL,
            subject: EntityVersion::INITIAL,
            author: a.actor.id,
            operation,
            fingerprint,
            state: AmendmentState::Review,
            action: if prior.is_some() { "vary" } else { "open" },
            reason,
        })
    }
    fn next(
        row: &StoredPreAmendment,
        operation: Uuid,
        fingerprint: &'a [u8],
        reason: &'a str,
    ) -> Result<Self, AuthError> {
        Ok(Self {
            id: row.id,
            root: row.root_id,
            prior: row.prior_id,
            variation: row.variation,
            version: next(version(row.version)?)?,
            subject: version(row.subject_version)?,
            author: row.author_id,
            operation,
            fingerprint,
            state: state(&row.state)?,
            action: "edit",
            reason,
        })
    }
}

async fn append(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: EntityId,
    contract_version: EntityVersion,
    snapshot: &AmendmentSnapshot,
    e: Event<'_>,
) -> Result<AmendmentReceipt, AuthError> {
    let payload = encode(snapshot)?;
    if payload.len() > 7_500_000 {
        return Err(invalid(
            "Reduza o tamanho da proposta ou divida as alterações em variações com escopo explícito.",
        ));
    }
    super::implantation::act_guard_for(tx, a.tenant, contract.as_uuid(), None, "pré-aditivos")
        .await?;
    tx.pre_amendment_append(AmendmentWrite {
        tenant: a.tenant,
        contract: contract.as_uuid(),
        contract_version: contract_version.get(),
        id: e.id,
        root: e.root,
        prior: e.prior,
        variation: e.variation,
        version: e.version.get(),
        subject: e.subject.get(),
        author: e.author,
        actor: a.actor.id,
        operation: e.operation,
        fingerprint: e.fingerprint,
        policy: snapshot.policy.as_ref().map(|p| p.version.get()),
        state: e.state.key(),
        action: e.action,
        reason: e.reason,
        payload: &payload,
    })
    .await?;
    tx.org_audit(
        a.tenant,
        a.actor.id,
        "pre_aditivo_ato_registrado",
        Some(e.id),
        &format!(
            "{} / {} / revisão {}",
            e.action,
            e.state.key(),
            e.version.get()
        ),
    )
    .await?;
    Ok(AmendmentReceipt {
        id: Some(entity(e.id)?),
        version: e.version,
        variation: Some(e.variation),
        state: Some(e.state),
    })
}

struct Execution<'a> {
    a: &'a RecordAccess,
    contract: &'a Contract,
    contract_version: EntityVersion,
    operation: Uuid,
    fingerprint: &'a [u8],
    now: OffsetDateTime,
}
impl Execution<'_> {
    fn id(&self) -> EntityId {
        self.contract.id()
    }
}

async fn configure_commission(
    tx: &mut AuthTransaction,
    e: &Execution<'_>,
    change: AmendmentChange,
) -> Result<AmendmentReceipt, AuthError> {
    let AmendmentChange::ConfigureCommission {
        work,
        expected,
        include_consultant,
        members,
        reason,
    } = change
    else {
        return Err(AuthError::unavailable());
    };
    if !may_configure_commission(e.a, e.id(), work, e.now)
        || !e
            .contract
            .draft()
            .work_allocations
            .iter()
            .any(|w| w.work.id == work)
    {
        return Err(record_denied());
    }
    let s = review_scope(e.a, e.id(), work);
    tx.measurement_chain_lock(s.tenant, s.contract, s.work)
        .await?;
    if let Some(prior) = tx
        .measurement_review_operation(s.tenant, e.operation)
        .await?
    {
        if prior.actor_id != e.a.actor.id
            || prior.contract_id != s.contract
            || prior.work_id != s.work
            || prior.measurement.is_some()
            || prior.fingerprint != e.fingerprint
        {
            return Err(repeated_conflict());
        }
        return Ok(AmendmentReceipt {
            id: None,
            version: version(prior.version)?,
            variation: None,
            state: None,
        });
    }
    if members.len() > 3 || !valid_text(&reason, 2, 500) {
        return Err(invalid(
            "Confira a composição da comissão e justifique a designação.",
        ));
    }
    let current = tx.measurement_commission(s, None).await?;
    let revision = current.as_ref().map(|c| version(c.version)).transpose()?;
    if expected != revision {
        return Err(record_conflict());
    }
    let old = current
        .as_ref()
        .map(|c| decode::<Commission>(&c.payload))
        .transpose()?;
    let mut people = Vec::with_capacity(members.len());
    for assignment in members {
        if assignment.role.can_review() {
            let user = assignment
                .account
                .ok_or_else(|| {
                    invalid("Vincule uma conta ativa de quem fará a conferência técnica.")
                })?
                .as_uuid();
            if !e
                .a
                .snapshot
                .permits(user, s.work, AccessAction::View, zero(), e.now)
                || !e
                    .a
                    .snapshot
                    .permits(user, s.contract, AccessAction::View, zero(), e.now)
                || !e.a.snapshot.permits(
                    user,
                    s.work,
                    AccessAction::ReviewMeasurement,
                    zero(),
                    e.now,
                )
            {
                return Err(invalid(
                    "A fiscalização e a consultoria precisam ter acesso à obra e ao contrato, com permissão de conferência.",
                ));
            }
        }
        people.push(evidence::member(tx, s, e.contract, assignment).await?);
    }
    let commission = Commission {
        direct_execution: evidence::direct(e.contract),
        requires_consultant: include_consultant
            || evidence::contract_needs_consultant(e.contract)
            || old.is_some_and(|c| c.requires_consultant),
        members: people,
    };
    commission.validate().map_err(|e| invalid(e.to_string()))?;
    let version = revision.map_or(Ok(EntityVersion::INITIAL), next)?;
    let encoded = encode(&commission)?;
    if !tx
        .append_measurement_commission(CommissionWrite {
            scope: s,
            version: version.get(),
            operation: ReviewOperation {
                actor: e.a.actor.id,
                operation: e.operation,
                fingerprint: e.fingerprint,
            },
            reason: reason.trim(),
            payload: &encoded,
        })
        .await?
    {
        return Err(record_conflict());
    }
    tx.org_audit(
        e.a.tenant,
        e.a.actor.id,
        "pre_aditivo_comissao_designada",
        Some(s.work),
        &format!("Comissão técnica revisão {}", version.get()),
    )
    .await?;
    Ok(AmendmentReceipt {
        id: None,
        version,
        variation: None,
        state: None,
    })
}

async fn decision(
    tx: &mut AuthTransaction,
    e: &Execution<'_>,
    row: &StoredPreAmendment,
    mut snapshot: AmendmentSnapshot,
    requested: AmendmentChange,
) -> Result<AmendmentReceipt, AuthError> {
    let AmendmentChange::Decide {
        grant,
        grant_version,
        approve,
        reason,
        ..
    } = requested
    else {
        return Err(AuthError::unavailable());
    };
    require_mfa(&e.a.actor)?;
    if !valid_text(&reason, 2, 500)
        || row.contract_version != e.contract_version.get()
        || state(&row.state)? != AmendmentState::Pending
    {
        return Err(record_conflict());
    }
    let ctx = authority(e.a, row, &snapshot)?;
    let grants = tx.access_grants(e.a.tenant).await?;
    let source_grant_version = check_decider(e.a, &ctx, &grants, grant, grant_version, e.now)?;
    if snapshot
        .decisions
        .iter()
        .any(|p| p.actor.as_uuid() == e.a.actor.id)
    {
        return Err(invalid("Sua decisão já foi registrada nesta versão."));
    }
    let linked = snapshot.calculation.works.clone();
    let (calc, docs) = verified_inputs(tx, e.a, e.contract, &snapshot.input, linked).await?;
    if calc != snapshot.calculation || docs != snapshot.documents {
        return Err(fresh_conflict());
    }
    let proofs = commissions(tx, e.a, e.contract, &calc, snapshot.input.on, today(e.now)?).await?;
    let (policy, general) = current_policy(tx, e.a, e.contract, &calc).await?;
    if snapshot.policy.as_ref() != Some(&policy)
        || snapshot.general_policy != Some(general)
        || snapshot.commissions != proofs
    {
        return Err(fresh_conflict());
    }
    snapshot.decisions.push(DecisionProof {
        actor: account(e.a.actor.id)?,
        grant,
        grant_version,
        source_grant_version,
        subject_version: version(row.subject_version)?,
        approved: approve,
        reason: reason.trim().to_owned(),
        instant: e.now.to_rfc3339(),
    });
    let valid = snapshot
        .decisions
        .iter()
        .filter(|p| {
            p.approved
                && p.subject_version.get() == row.subject_version
                && fresh_grant(&grants, p.grant.as_uuid()).is_some_and(|g| {
                    g.version == p.grant_version.get()
                        && source_version(&grants, g)
                            == p.source_grant_version.map(EntityVersion::get)
                })
        })
        .map(|p| RecordedApproval {
            proposal_id: row.id,
            actor_id: p.actor.as_uuid(),
            grant_id: p.grant.as_uuid(),
            version: row.subject_version,
        })
        .collect::<Vec<_>>();
    let quorum =
        access_rules::approval_quorum(&ctx, &valid, e.a.snapshot.commercial_rights(), e.now)
            .map_err(|_| AuthError::unavailable())?;
    let mut stored = Event::next(row, e.operation, e.fingerprint, reason.trim())?;
    (stored.state, stored.action) = match (approve, quorum.approved) {
        (false, _) => (AmendmentState::Rejected, "reject"),
        (true, false) => (AmendmentState::Pending, "approve"),
        (true, true) => (AmendmentState::Released, "approve"),
    };
    append(tx, e.a, e.id(), e.contract_version, &snapshot, stored).await
}

async fn use_proposal(
    tx: &mut AuthTransaction,
    e: &Execution<'_>,
    id: EntityId,
    expected: EntityVersion,
    change: AmendmentChange,
) -> Result<AmendmentReceipt, AuthError> {
    let row = tx
        .pre_amendment_current(e.a.tenant, e.id().as_uuid(), id.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    let mut snapshot: AmendmentSnapshot = decode(&row.payload)?;
    if !may_see(e.a, &snapshot, e.now) {
        return Err(record_denied());
    }
    if row.version != expected.get() {
        return Err(record_conflict());
    }
    let current = state(&row.state)?;
    if !matches!(change, AmendmentChange::Decide { .. })
        && !can_propose(
            e.a,
            e.id(),
            &snapshot.calculation.works,
            snapshot.calculation.impact.authority_amount(),
            e.now,
        )
    {
        return Err(record_denied());
    }
    match change {
        AmendmentChange::Edit { proposal, .. } => {
            if current != AmendmentState::Review || row.author_id != e.a.actor.id {
                return Err(record_conflict());
            }
            let mut replaced = calculate_snapshot(tx, e.a, e.contract, proposal, e.now).await?;
            replaced.contributors = snapshot.contributors;
            let mut event = Event::next(&row, e.operation, e.fingerprint, &replaced.input.reason)?;
            event.subject = event.version;
            append(tx, e.a, e.id(), e.contract_version, &replaced, event).await
        }
        AmendmentChange::Vary { .. } => {
            if !matches!(current, AmendmentState::Pending | AmendmentState::Rejected)
                || !tx
                    .pre_amendment_is_latest_variation(
                        e.a.tenant,
                        e.id().as_uuid(),
                        row.root_id,
                        row.variation,
                    )
                    .await?
            {
                return Err(record_conflict());
            }
            if current == AmendmentState::Pending && row.author_id != e.a.actor.id {
                return Err(record_denied());
            }
            let mut input = snapshot.input.clone();
            input.on = today(e.now)?;
            let mut copied = calculate_snapshot(tx, e.a, e.contract, input, e.now).await?;
            copied.contributors = snapshot
                .contributors
                .iter()
                .copied()
                .chain(copied.contributors)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if current == AmendmentState::Pending {
                let mut event = Event::next(
                    &row,
                    Uuid::new_v4(),
                    e.fingerprint,
                    "Decisões da variação anterior não valem para a nova proposta.",
                )?;
                event.state = AmendmentState::Inactive;
                event.action = "deactivate";
                append(
                    tx,
                    e.a,
                    e.id(),
                    version(row.contract_version)?,
                    &snapshot,
                    event,
                )
                .await?;
            }
            let event = Event::first(
                Some(&row),
                e.a,
                e.operation,
                e.fingerprint,
                "Nova variação a partir da proposta anterior, sem aproveitar decisões.",
            )?;
            append(tx, e.a, e.id(), e.contract_version, &copied, event).await
        }
        AmendmentChange::Submit { .. } => {
            if row.author_id != e.a.actor.id
                || current != AmendmentState::Review
                || row.contract_version != e.contract_version.get()
            {
                return Err(record_conflict());
            }
            let new =
                calculate_snapshot(tx, e.a, e.contract, snapshot.input.clone(), e.now).await?;
            if new.calculation != snapshot.calculation || new.documents != snapshot.documents {
                return Err(fresh_conflict());
            }
            snapshot.commissions = commissions(
                tx,
                e.a,
                e.contract,
                &new.calculation,
                snapshot.input.on,
                today(e.now)?,
            )
            .await?;
            let (policy, general) =
                current_policy(tx, e.a, e.contract, &snapshot.calculation).await?;
            snapshot.policy = Some(policy);
            snapshot.general_policy = Some(general);
            let mut event = Event::next(
                &row,
                e.operation,
                e.fingerprint,
                "Proposta e efeitos brutos encaminhados à decisão desta versão.",
            )?;
            event.state = AmendmentState::Pending;
            event.action = "submit";
            append(tx, e.a, e.id(), e.contract_version, &snapshot, event).await
        }
        change @ AmendmentChange::Decide { .. } => decision(tx, e, &row, snapshot, change).await,
        _ => Err(AuthError::unavailable()),
    }
}

async fn repeat(
    tx: &mut AuthTransaction,
    e: &Execution<'_>,
    configured: bool,
) -> Result<Option<AmendmentReceipt>, AuthError> {
    if let Some(old) = tx
        .pre_amendment_policy_operation(e.a.tenant, e.operation)
        .await?
    {
        if !configured
            || old.actor_id != e.a.actor.id
            || old.contract_id != e.id().as_uuid()
            || old.fingerprint != e.fingerprint
            || !may_configure(e.a, e.id(), e.now)
        {
            return Err(repeated_conflict());
        }
        return Ok(Some(AmendmentReceipt {
            id: None,
            version: version(old.version)?,
            variation: None,
            state: None,
        }));
    }
    if let Some(old) = tx.pre_amendment_operation(e.a.tenant, e.operation).await? {
        if configured
            || old.actor_id != e.a.actor.id
            || old.contract_id != e.id().as_uuid()
            || old.fingerprint != e.fingerprint
        {
            return Err(repeated_conflict());
        }
        let s: AmendmentSnapshot = decode(&old.payload)?;
        if !may_see(e.a, &s, e.now) {
            return Err(record_denied());
        }
        if matches!(old.action.as_str(), "approve" | "reject") {
            require_mfa(&e.a.actor)?;
            let ctx = authority(e.a, &old, &s)?;
            let grants = tx.access_grants(e.a.tenant).await?;
            let p = s.decisions.last().ok_or_else(AuthError::unavailable)?;
            check_decider(e.a, &ctx, &grants, p.grant, p.grant_version, e.now)?;
        } else if !can_propose(
            e.a,
            e.id(),
            &s.calculation.works,
            s.calculation.impact.authority_amount(),
            e.now,
        ) {
            return Err(record_denied());
        }
        return Ok(Some(receipt(&old)?));
    }
    Ok(None)
}

impl AuthService {
    pub async fn pre_amendment_execute(
        &self,
        token: &str,
        command: AmendmentCommand,
    ) -> Result<AmendmentReceipt, AuthError> {
        self.limit("pre-amendment-command", token, 45, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let fingerprint = Sha256::digest(encode(&(
            command.contract,
            command.contract_version,
            &command.change,
        ))?)
        .to_vec();
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        let (contract_version, contract) =
            instrument(&mut tx, &a, command.contract, now, true).await?;
        let e = Execution {
            a: &a,
            contract: &contract,
            contract_version,
            operation,
            fingerprint: &fingerprint,
            now,
        };
        if let Some(saved) = repeat(
            &mut tx,
            &e,
            matches!(command.change, AmendmentChange::Configure { .. }),
        )
        .await?
        {
            tx.commit().await?;
            return Ok(saved);
        }
        if contract_version != command.contract_version {
            return Err(record_conflict());
        }
        let r = match command.change {
            change @ AmendmentChange::ConfigureCommission { .. } => {
                configure_commission(&mut tx, &e, change).await?
            }
            AmendmentChange::Configure {
                expected,
                policy,
                reason,
            } => {
                if !may_configure(&a, contract.id(), now) {
                    return Err(record_denied());
                }
                if policy.regime != contract.draft().regime
                    || !policy.valid()
                    || !valid_text(&reason, 2, 500)
                {
                    return Err(invalid(
                        "Confira os limites das quatro rotas e justifique a nova política de decisão.",
                    ));
                }
                let stored = tx
                    .pre_amendment_policy(a.tenant, contract.id().as_uuid())
                    .await?;
                let current = stored.as_ref().map(|v| version(v.version)).transpose()?;
                if current != expected {
                    return Err(record_conflict());
                }
                let version = current.map_or(Ok(EntityVersion::INITIAL), next)?;
                let encoded = encode(&policy)?;
                tx.pre_amendment_put_policy(PolicyWrite {
                    tenant: a.tenant,
                    contract: contract.id().as_uuid(),
                    version: version.get(),
                    actor: a.actor.id,
                    operation,
                    fingerprint: &fingerprint,
                    reason: reason.trim(),
                    policy: &encoded,
                })
                .await?;
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    "pre_aditivo_politica_registrada",
                    Some(contract.id().as_uuid()),
                    &format!("Política de rotas versão {}", version.get()),
                )
                .await?;
                AmendmentReceipt {
                    id: None,
                    version,
                    variation: None,
                    state: None,
                }
            }
            AmendmentChange::Open { proposal } => {
                let s = calculate_snapshot(&mut tx, &a, &contract, proposal, now).await?;
                let event = Event::first(None, &a, operation, &fingerprint, &s.input.reason)?;
                append(&mut tx, &a, contract.id(), contract_version, &s, event).await?
            }
            change @ (AmendmentChange::Edit { id, expected, .. }
            | AmendmentChange::Vary { id, expected }
            | AmendmentChange::Submit { id, expected }
            | AmendmentChange::Decide { id, expected, .. }) => {
                use_proposal(&mut tx, &e, id, expected, change).await?
            }
        };
        tx.commit().await?;
        Ok(r)
    }
}
