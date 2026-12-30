//! Confere reajustes sob o mesmo bloqueio de cadeia usado pela medição.
use super::{
    access::Snapshot,
    contract_start::today,
    measurement_records::require_measurement_access,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{measurement_adjustment::*, measurement_workbench::DraftCalculation};
use canteiro_domain::{
    CivilDate, EntityId, UtcInstant,
    access::{self as grants, AccessAction, AccessRole, AccessScope, ScopeKind},
    contracts::{AdjustmentMode, AdjustmentPolicy, Contract, InstrumentState},
    decimal::{ExactDecimal, Money},
    measurement_adjustment::*,
    measurement_calculation::MeasurementResult,
};
use canteiro_persistence::{
    commercial::CommercialKind,
    measurement_adjustment::{AdjustmentWrite, StoredAdjustmentEvent},
    measurement_records::StoredMeasurementVersion,
    measurement_review::{ReviewKey, ReviewScope},
};
use model::{Event, Ledger};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

mod model;

fn adjustment_error(e: AdjustmentError) -> AuthError {
    invalid(e.to_string())
}
fn decode<T: DeserializeOwned>(payload: &str) -> Result<T, AuthError> {
    serde_json::from_str(payload).map_err(|_| AuthError::unavailable())
}
fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn entity(id: Uuid) -> Result<EntityId, AuthError> {
    EntityId::from_uuid(id).map_err(|_| AuthError::unavailable())
}
fn doc_from_row(row: &StoredAdjustmentEvent) -> Result<AdjustmentDocument, AuthError> {
    Ok(AdjustmentDocument {
        id: entity(row.document_id)?,
        version: row.document_version,
        sha256: row.document_sha256.clone(),
    })
}
fn scope(a: &RecordAccess, query: AdjustmentQuery) -> ReviewScope {
    ReviewScope {
        tenant: a.tenant,
        contract: query.contrato.as_uuid(),
        work: query.obra.as_uuid(),
    }
}
fn key(row: &StoredMeasurementVersion) -> ReviewKey {
    ReviewKey {
        scope: ReviewScope {
            tenant: row.tenant_id,
            contract: row.contract_id,
            work: row.work_id,
        },
        measurement: row.id,
        measurement_version: row.version,
    }
}
fn period(
    row: &StoredMeasurementVersion,
    review: Option<i64>,
) -> Result<AdjustmentWindow, AuthError> {
    let date = |value| CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable());
    Ok(AdjustmentWindow {
        starts_on: date(row.starts_on)?,
        ends_on: date(row.ends_on)?,
        measurement_version: row.version,
        review_version: review,
    })
}

fn staff(a: &RecordAccess, query: AdjustmentQuery, now: UtcInstant) -> Result<(), AuthError> {
    require_measurement_access(a, query.scope(), false, now.as_datetime())?;
    let rights = a.snapshot.commercial_rights();
    if !rights.iter().any(|grant| {
        grant.user_id == a.actor.id
            && grant.scope.id == query.contrato.as_uuid()
            && grant.scope.kind == ScopeKind::Contract
            && matches!(
                grant.role,
                AccessRole::Manager
                    | AccessRole::Inspector
                    | AccessRole::TechnicalResponsible
                    | AccessRole::Approver
                    | AccessRole::Budgeter
            )
            && grants::authorize(
                grant,
                grant
                    .source_grant_id
                    .and_then(|id| rights.iter().find(|g| g.id == id)),
                &grants::PermissionRequest {
                    actor_id: a.actor.id,
                    scope: grant.scope,
                    action: AccessAction::View,
                    amount: zero(),
                    at: now.as_datetime(),
                },
            )
            .is_ok()
    }) {
        return Err(record_denied());
    }
    Ok(())
}
fn may_manage(a: &RecordAccess, s: ReviewScope, now: UtcInstant) -> bool {
    a.actor.mfa
        && a.permits(
            s.contract,
            AccessAction::EditContractRecord,
            now.as_datetime(),
        )
}
fn may_approve(a: &RecordAccess, s: ReviewScope, now: UtcInstant) -> bool {
    a.actor.mfa && a.permits(s.contract, AccessAction::ApproveChange, now.as_datetime())
}

fn authority_amount(value: Money) -> Result<Money, AuthError> {
    if value.value().is_negative() {
        ExactDecimal::ZERO
            .checked_sub(value.value())
            .and_then(Money::new)
            .map_err(|e| invalid(e.to_string()))
    } else {
        Ok(value)
    }
}

struct Signer<'a> {
    access: &'a Snapshot,
    scope: ReviewScope,
    actor: Uuid,
    proposer: Option<Uuid>,
    now: UtcInstant,
    grant: Option<EntityId>,
}

impl Signer<'_> {
    fn authorize(&self, amount: Money) -> Result<EntityId, AuthError> {
        let amount = authority_amount(amount)?;
        if !self.access.permits(
            self.actor,
            self.scope.work,
            AccessAction::View,
            zero(),
            self.now.as_datetime(),
        ) || !self.access.permits(
            self.actor,
            self.scope.contract,
            AccessAction::View,
            zero(),
            self.now.as_datetime(),
        ) {
            return Err(record_denied());
        }
        let base = AccessScope {
            tenant_id: self.scope.tenant,
            kind: ScopeKind::Contract,
            id: self.scope.contract,
        };
        let rights = self.access.commercial_rights();
        for grant in rights {
            if grant.user_id != self.actor
                || grant.scope != base
                || self.grant.is_some_and(|id| id.as_uuid() != grant.id)
            {
                continue;
            }
            if let Ok(authorized) = grants::authorize(
                grant,
                grant
                    .source_grant_id
                    .and_then(|id| rights.iter().find(|g| g.id == id)),
                &grants::PermissionRequest {
                    actor_id: self.actor,
                    scope: base,
                    action: AccessAction::ApproveChange,
                    amount,
                    at: self.now.as_datetime(),
                },
            ) && self
                .proposer
                .is_none_or(|s| s != authorized.actor_id && s != authorized.authority_holder)
            {
                return entity(authorized.grant_id);
            }
        }
        Err(record_denied())
    }
}

#[derive(Deserialize)]
struct ContractStorage {
    contract: Contract,
}

async fn contract(tx: &mut AuthTransaction, s: ReviewScope, v: i64) -> Result<Contract, AuthError> {
    let row = tx
        .commercial_version(
            s.tenant,
            CommercialKind::Contract,
            s.contract,
            s.contract,
            v,
        )
        .await?
        .ok_or_else(record_denied)?;
    let ContractStorage { contract } = decode(&row.payload)?;
    if contract.tenant().as_uuid() != s.tenant
        || contract.id().as_uuid() != s.contract
        || contract.instrument_state() != InstrumentState::Formalized
        || !contract.works().contains_key(&entity(s.work)?)
    {
        return Err(record_denied());
    }
    Ok(contract)
}
/// Serviços de aditivo têm série e data de preço próprias (RJ-02).
async fn read_ledger(
    tx: &mut AuthTransaction,
    contract: Contract,
    s: ReviewScope,
    rows: Vec<StoredAdjustmentEvent>,
) -> Result<Ledger, AuthError> {
    let acts = super::formal_amendments::amendments(tx, s.tenant, s.contract).await?;
    let contract = contract
        .amended(&acts)
        .map_err(|e| invalid(e.to_string()))?;
    let sources = acts
        .iter()
        .flat_map(|act| &act.index_sources)
        .filter_map(|(key, source)| {
            let (work, service) = key.split_once('/')?;
            (work == s.work.to_string()).then(|| (service.to_owned(), source.clone()))
        })
        .collect();
    Ledger::read(&contract, entity(s.work)?, rows, &sources)
}
async fn row(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    q: AdjustmentQuery,
) -> Result<Option<StoredMeasurementVersion>, AuthError> {
    let Some(id) = q.medicao else {
        if q.versao.is_some() {
            return Err(record_conflict());
        }
        return Ok(None);
    };
    let selected = if let Some(v) = q.versao {
        tx.measurement_version(s.tenant, s.contract, s.work, id.as_uuid(), v)
            .await?
    } else {
        tx.measurement_current(s.tenant, s.contract, s.work, id.as_uuid())
            .await?
    };
    let selected = selected.ok_or_else(record_denied)?;
    if selected.kind != "financial" {
        return Err(invalid(
            "Registro sem avanço não recebe reajuste financeiro.",
        ));
    }
    Ok(Some(selected))
}
async fn proof(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    r: DocumentReference,
) -> Result<AdjustmentDocument, AuthError> {
    let v = tx
        .measurement_review_document(s, r.id.as_uuid(), r.version)
        .await?
        .ok_or_else(|| {
            invalid("Selecione uma revisão comprovada de PDF da obra ou do contrato.")
        })?;
    Ok(AdjustmentDocument {
        id: r.id,
        version: v.version,
        sha256: v.sha256,
    })
}
async fn technical(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
) -> Result<Option<(i64, MeasurementResult)>, AuthError> {
    tx.measurement_adjustment_technical_source(key(row))
        .await?
        .map(|(version, payload): (i64, String)| Ok((version, decode(&payload)?)))
        .transpose()
}
fn calculated_basis(calc: &AdjustmentCalculation) -> Result<String, AuthError> {
    let mut model = calc.clone();
    model.approval = None;
    Ok(
        crypto::hash("measurement-adjustment-basis-v1", &encode(&model)?)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}
fn eligibility(calc: &AdjustmentCalculation, manual: Option<Money>) -> Result<Money, AuthError> {
    if !calc.awaiting_allocations.is_empty() {
        return Err(invalid(
            "Comprove quanto se executou antes e depois de cada aniversário. O reajuste não divide o valor pelos dias.",
        ));
    }
    if let Some(m) = manual {
        let eligible: Vec<_> = calc
            .lines
            .iter()
            .filter(|r| r.cycle_starts_on.is_some())
            .collect();
        if eligible.is_empty()
            || (m.value().is_negative() && eligible.iter().any(|l| !l.terms.allow_negative))
        {
            return Err(invalid(
                "O valor informado precisa respeitar carência e permitir redução somente por cláusula expressa.",
            ));
        }
        Ok(m)
    } else if calc.status == AdjustmentStatus::Provisional {
        Ok(calc.amount)
    } else {
        Err(invalid(
            "Para autorizar cálculo provisório, registre os índices de base e de aniversário, inclusive os provisórios identificados.",
        ))
    }
}

struct ApprovalRead<'a> {
    ledger: &'a Ledger,
    row: &'a StoredMeasurementVersion,
    calc: &'a AdjustmentCalculation,
    review: i64,
}

impl ApprovalRead<'_> {
    async fn find(
        &self,
        tx: &mut AuthTransaction,
    ) -> Result<Option<(AdjustmentApproval, Money, bool)>, AuthError> {
        let Some((proposal, event)) = self.ledger.proposals(self.row, Some(self.review)).next()
        else {
            return Ok(None);
        };
        let Event::Propose {
            manual,
            amount,
            basis,
        } = event
        else {
            return Err(AuthError::unavailable());
        };
        if *basis != calculated_basis(self.calc)?
            || eligibility(self.calc, manual.then_some(*amount)).is_err()
        {
            return Ok(None);
        }
        let Some((decision, Event::Approve { grant })) = self.ledger.approval(proposal.revision)
        else {
            return Ok(None);
        };
        let s = key(self.row).scope;
        let rights = Snapshot::load_permissions(tx, s.tenant).await?;
        let now =
            UtcInstant::from_datetime(tx.now().await?).map_err(|_| AuthError::unavailable())?;
        if (Signer {
            access: &rights,
            scope: s,
            actor: decision.actor_id,
            proposer: Some(proposal.actor_id),
            now,
            grant: Some(*grant),
        })
        .authorize(*amount)
        .is_err()
        {
            return Ok(None);
        }
        let document = proof(
            tx,
            s,
            DocumentReference {
                id: entity(proposal.document_id)?,
                version: proposal.document_version,
            },
        )
        .await?;
        if document.sha256 != proposal.document_sha256 {
            return Err(AuthError::unavailable());
        }
        Ok(Some((
            AdjustmentApproval {
                proposed_version: proposal.revision,
                approved_version: decision.revision,
                proposed_by: entity(proposal.actor_id)?,
                approved_by: entity(decision.actor_id)?,
                grant: *grant,
                document,
                reason: proposal.reason.clone(),
            },
            *amount,
            *manual,
        )))
    }
}

async fn include_approval(
    tx: &mut AuthTransaction,
    ledger: &Ledger,
    row: &StoredMeasurementVersion,
    review: i64,
    mut calc: AdjustmentCalculation,
) -> Result<AdjustmentCalculation, AuthError> {
    if let Some((proof, amount, manual)) = (ApprovalRead {
        ledger,
        row,
        calc: &calc,
        review,
    })
    .find(tx)
    .await?
    {
        calc.approval = Some(proof);
        if manual {
            calc.status = AdjustmentStatus::Manual;
            calc.amount = amount;
        }
    }
    Ok(calc)
}

/// #36 chama dentro da transação que já bloqueou o vínculo. A versão
/// definitiva recalcula da posição técnica, nunca transporta uma prévia antiga.
pub(super) async fn adjustment_for_consolidation(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
    review_version: i64,
    position: &MeasurementResult,
) -> Result<AdjustmentCalculation, AuthError> {
    let s = key(row).scope;
    let c = contract(tx, s, row.contract_version).await?;
    let events = tx.measurement_adjustment_events(s, Some(row.id)).await?;
    let ledger = read_ledger(tx, c, s, events).await?;
    let calc = ledger.compute(row, Some(review_version), position)?;
    let calc = include_approval(tx, &ledger, row, review_version, calc).await?;
    let calc = match super::measurement_corrections::lot_for(tx, row).await? {
        Some((id, lot)) => calc
            .with_reversals(lot.reversals(id).map_err(|e| invalid(e.to_string()))?)
            .map_err(adjustment_error)?,
        None => calc,
    };
    match calc.status {
        AdjustmentStatus::Pending if !calc.awaiting_allocations.is_empty() => Err(invalid(
            "Comprove a repartição da execução entre os ciclos antes de consolidar.",
        )),
        AdjustmentStatus::Pending => Err(invalid(
            "Há competência de índice pendente. Registre a publicação ou obtenha a aprovação expressa de valor documentado.",
        )),
        AdjustmentStatus::Provisional if calc.approval.is_none() => Err(invalid(
            "O reajuste provisório desta revisão precisa de aprovação expressa.",
        )),
        _ => Ok(calc),
    }
}

/// Mesma posição e mesmo período, com os índices publicados até agora.
pub(super) async fn correction_calculation(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
    snapshot: &canteiro_contracts::measurement_finalization::FinalizationSnapshot,
) -> Result<AdjustmentCalculation, AuthError> {
    let s = key(row).scope;
    let c = contract(tx, s, row.contract_version).await?;
    let events = tx.measurement_adjustment_events(s, Some(row.id)).await?;
    let ledger = read_ledger(tx, c, s, events).await?;
    let source = tx
        .measurement_version(
            s.tenant,
            s.contract,
            s.work,
            row.id,
            snapshot.source_version.get(),
        )
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let calc = ledger.compute(
        &source,
        Some(snapshot.review_version.get()),
        &snapshot.position,
    )?;
    if calc.status != AdjustmentStatus::Definitive {
        return Err(invalid(
            "Registre os índices publicados desta competência antes de apurar a diferença.",
        ));
    }
    Ok(calc)
}

#[derive(Deserialize)]
struct FrozenRecognition {
    adjustment: AdjustmentCalculation,
    position: MeasurementResult,
}
type ComplementPreview = Option<(AdjustmentComplementView, AdjustmentCalculation, EntityId)>;

async fn recognized(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
    ledger: &Ledger,
) -> Result<(AdjustmentCalculation, ComplementPreview), AuthError> {
    let s = key(row).scope;
    let stored = tx
        .measurement_finalization(s.tenant, s.contract, s.work, row.id, row.version)
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let original: FrozenRecognition = decode(&stored.payload)?;
    let release = tx
        .measurement_final_release(s.tenant, s.contract, s.work, row.id, row.version)
        .await?;
    let mut preview = None;
    if let Some(release) = release
        && release.finalization_id == stored.id
        && matches!(
            original.adjustment.status,
            AdjustmentStatus::Provisional | AdjustmentStatus::Manual
        )
    {
        let source = tx
            .measurement_version(s.tenant, s.contract, s.work, row.id, stored.source_version)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let later = ledger.compute(&source, Some(stored.review_version), &original.position)?;
        if later.status == AdjustmentStatus::Definitive {
            let value = complement(&original.adjustment, &later, original.adjustment.amount)
                .map_err(adjustment_error)?;
            preview = Some((
                AdjustmentComplementView {
                    recognized: original.adjustment.amount,
                    definitive: later.amount,
                    difference: value,
                    recorded_revision: None,
                },
                later,
                entity(release.id)?,
            ));
        }
    }
    Ok((original.adjustment, preview))
}

#[derive(Clone)]
enum Control {
    Manage,
    Approve(Money, Option<Uuid>, EntityId),
}

impl AuthService {
    pub async fn adjustment_page(
        &self,
        token: &str,
        mut query: AdjustmentQuery,
    ) -> Result<AdjustmentPage, AuthError> {
        self.limit("measurement-adjustment-page", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, None).await?;
        let mut a = access.ok_or_else(record_denied)?;
        let now =
            UtcInstant::from_datetime(tx.now().await?).map_err(|_| AuthError::unavailable())?;
        staff(&a, query, now)?;
        let s = scope(&a, query);
        tx.measurement_chain_lock(s.tenant, s.contract, s.work)
            .await?;
        a.snapshot = Snapshot::load_permissions(&mut tx, s.tenant).await?;
        let now =
            UtcInstant::from_datetime(tx.now().await?).map_err(|_| AuthError::unavailable())?;
        staff(&a, query, now)?;
        let w = tx
            .measurement_start_window(s.tenant, s.contract, s.work)
            .await?
            .ok_or_else(record_denied)?;
        let c = contract(&mut tx, s, w.contract_version).await?;
        let loaded = row(&mut tx, s, query).await?;
        query.versao = loaded.as_ref().map(|r| r.version);
        let history = tx
            .measurement_adjustment_events(s, query.medicao.map(EntityId::as_uuid))
            .await?;
        let ledger = read_ledger(&mut tx, c.clone(), s, history).await?;
        let history = ledger
            .rows
            .iter()
            .rev()
            .take(45)
            .map(|(r, e)| {
                Ok(AdjustmentTimelineEntry {
                    revision: r.revision,
                    actor: entity(r.actor_id)?,
                    recorded_at: r.recorded_at.clone(),
                    reason: r.reason.clone(),
                    action: e.label(),
                    historical_measurement_revision: r.measurement_version,
                })
            })
            .collect::<Result<_, AuthError>>()?;
        let (mut calculation, mut checked, mut proposal, mut adjustment_difference) =
            (None, false, None, None);
        if let Some(row) = &loaded {
            match row.state.as_str() {
                "definitive" => {
                    let (frozen, proposal) = recognized(&mut tx, row, &ledger).await?;
                    calculation = Some(frozen);
                    checked = true;
                    adjustment_difference = ledger
                        .recorded_complement(row)
                        .map(|(_, v)| v)
                        .or_else(|| proposal.map(|(v, _, _)| v));
                }
                "draft" => {
                    if let Some((review, position)) = technical(&mut tx, row).await? {
                        let calc = ledger.compute(row, Some(review), &position)?;
                        let basis = calculated_basis(&calc)?;
                        let applied = include_approval(&mut tx, &ledger, row, review, calc).await?;
                        if let Some((
                            p,
                            Event::Propose {
                                amount,
                                manual,
                                basis: stored,
                            },
                        )) = ledger.proposals(row, Some(review)).next()
                        {
                            proposal = Some(AdjustmentProposalView {
                                revision: p.revision,
                                author: entity(p.actor_id)?,
                                amount: *amount,
                                manual: *manual,
                                reason: p.reason.clone(),
                                still_current: &basis == stored,
                                approved: applied.approval.is_some(),
                            });
                        }
                        checked = true;
                        calculation = Some(applied);
                    } else if let Some(raw) = &row.calculation {
                        let draft: DraftCalculation = decode(raw)?;
                        calculation = Some(ledger.compute(row, None, &draft.result)?);
                    }
                }
                _ => {}
            }
        }
        let docs = if ledger.mode.is_some() && (may_manage(&a, s, now) || may_approve(&a, s, now)) {
            tx.measurement_review_documents(s)
                .await?
                .into_iter()
                .map(|v| {
                    Ok(AdjustmentDocumentChoice {
                        reference: DocumentReference {
                            id: entity(v.id)?,
                            version: v.version,
                        },
                        label: format!("{} · revisão {}", v.name, v.version),
                    })
                })
                .collect::<Result<_, AuthError>>()?
        } else {
            vec![]
        };
        let work = a
            .snapshot
            .scopes
            .iter()
            .find(|item| item.id == s.work)
            .ok_or_else(record_denied)?
            .name
            .clone();
        self.locked(&mut tx, token).await?;
        a.snapshot = Snapshot::load_permissions(&mut tx, s.tenant).await?;
        let final_now =
            UtcInstant::from_datetime(tx.now().await?).map_err(|_| AuthError::unavailable())?;
        staff(&a, query, final_now)?;
        let draft = loaded
            .as_ref()
            .is_some_and(|r| r.is_current && r.state == "draft");
        let mutable = loaded.as_ref().is_none_or(|r| r.is_current);
        let window = loaded.as_ref().map(|r| period(r, None)).transpose()?;
        let sources = ledger.sources().into_iter().collect();
        let reply = AdjustmentPage {
            query,
            csrf: self.csrf(token),
            organization: a.organization_name.clone(),
            work,
            contract: format!("{} · {}", c.code(), c.draft().object),
            context: a.context.clone(),
            contract_version: w.contract_version,
            revision: tx.measurement_adjustment_revision(s).await?,
            sequence: loaded.as_ref().map(|r| r.sequence),
            starts_on: window.as_ref().map(|p| p.starts_on),
            ends_on: window.as_ref().map(|p| p.ends_on),
            mode: ledger.mode,
            terms: ledger.terms,
            frozen: tx.measurement_adjustment_is_frozen(s).await?,
            technically_checked: checked,
            draft,
            calculation,
            sources,
            services: ledger.services.into_values().collect(),
            documents: docs,
            observations: ledger.series.into_values().rev().take(60).collect(),
            proposal,
            history,
            complement: adjustment_difference,
            may_manage: mutable && may_manage(&a, s, final_now),
            may_approve: mutable && may_approve(&a, s, final_now),
        };
        tx.commit().await?;
        Ok(reply)
    }

    pub async fn adjustment_execute(
        &self,
        token: &str,
        cmd: AdjustmentCommand,
    ) -> Result<AdjustmentReceipt, AuthError> {
        self.limit("measurement-adjustment-write", token, 35, 60)
            .await?;
        let op = operation_id(&cmd.operation_key)?;
        let note = reason(&cmd.reason)?;
        let fingerprint = crypto::hash("measurement-adjustment-event-v1", &encode(&cmd)?);
        let query = cmd.query;
        let (mut tx, access) = self.record_access(token, Some(&cmd.context)).await?;
        let mut a = access.ok_or_else(record_denied)?;
        let s = scope(&a, query);
        tx.measurement_chain_lock(s.tenant, s.contract, s.work)
            .await?;
        a.snapshot = Snapshot::load_permissions(&mut tx, s.tenant).await?;
        let now =
            UtcInstant::from_datetime(tx.now().await?).map_err(|_| AuthError::unavailable())?;
        staff(&a, query, now)?;
        let writing = matches!(
            &cmd.change,
            AdjustmentChange::Approve { .. } | AdjustmentChange::Complement { .. }
        );
        if !(if writing {
            may_approve(&a, s, now)
        } else {
            may_manage(&a, s, now)
        }) {
            return Err(record_denied());
        }
        if let Some(prior) = tx
            .measurement_adjustment_operation(s.tenant, a.actor.id, op)
            .await?
        {
            if prior.work_id != s.work
                || prior.contract_id != s.contract
                || prior.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(AdjustmentReceipt {
                revision: prior.revision,
                repeated: true,
            });
        }
        let tail = tx.measurement_adjustment_revision(s).await?;
        if tail != cmd.expected_revision {
            return Err(record_conflict());
        }
        let next = tail
            .checked_add(1)
            .filter(|v| *v <= i64::from(i32::MAX))
            .ok_or_else(record_conflict)?;
        let window = tx
            .measurement_start_window(s.tenant, s.contract, s.work)
            .await?
            .ok_or_else(record_denied)?;
        let c = contract(&mut tx, s, window.contract_version).await?;
        let events = tx
            .measurement_adjustment_events(s, query.medicao.map(EntityId::as_uuid))
            .await?;
        let ledger = read_ledger(&mut tx, c, s, events).await?;
        if ledger.mode.is_none() {
            return Err(invalid(
                "O instrumento assinado está sem cláusula de reajuste.",
            ));
        }
        let selected = row(&mut tx, s, query).await?;
        if selected
            .as_ref()
            .is_some_and(|r| !r.is_current || query.versao != Some(r.version))
        {
            return Err(record_conflict());
        }
        let mut measurement = None;
        let mut technical_version = None;
        let mut related = None;
        let mut control = Control::Manage;
        let (event, proof) = match cmd.change {
            AdjustmentChange::ServiceSeries {
                service,
                source,
                document,
            } => {
                if ledger.mode != Some(AdjustmentMode::PerService) {
                    return Err(invalid(
                        "Em reajuste por obra, o índice por serviço está desativado.",
                    ));
                }
                if tx.measurement_adjustment_is_frozen(s).await? {
                    return Err(invalid(
                        "Os parâmetros estão congelados desde a primeira capa financeira. Use a revisão formal para corrigir.",
                    ));
                }
                if !valid_source(&source) || !ledger.services.contains_key(&service) {
                    return Err(invalid(
                        "Confira o serviço, a série e o documento de referência assinado.",
                    ));
                }
                (
                    Event::ServiceSeries { service, source },
                    proof(&mut tx, s, document).await?,
                )
            }
            AdjustmentChange::Observation { input, document } => {
                input.validate().map_err(adjustment_error)?;
                if !ledger.sources().contains(&input.source)
                    || input.published_on > today(now.as_datetime())?
                {
                    return Err(invalid(
                        "Use uma série prevista no instrumento e a data de uma publicação já ocorrida.",
                    ));
                }
                if let Some(current) = ledger.series.get(&(input.source.clone(), input.competence))
                {
                    if current.value.quality == IndexQuality::Published {
                        return Err(invalid(
                            "Esta competência já tem publicação definitiva. Retificação exige revisão formal.",
                        ));
                    }
                    if input.published_on < current.value.published_on {
                        return Err(invalid(
                            "A revisão da série não pode anteceder a sua publicação anterior.",
                        ));
                    }
                }
                (
                    Event::Observation { input },
                    proof(&mut tx, s, document).await?,
                )
            }
            AdjustmentChange::Revise { input, document } => {
                input.validate().map_err(adjustment_error)?;
                let current = ledger
                    .series
                    .get(&(input.source.clone(), input.competence))
                    .filter(|o| o.value.quality == IndexQuality::Published)
                    .ok_or_else(|| {
                        invalid("A retificação substitui um índice já publicado desta série e competência.")
                    })?;
                if input.quality != IndexQuality::Published
                    || input.published_on < current.value.published_on
                    || input.published_on > today(now.as_datetime())?
                    || input.value == current.value.value
                {
                    return Err(invalid(
                        "Informe o valor retificado, diferente do anterior, com a data da nova publicação.",
                    ));
                }
                (
                    Event::Revision { input },
                    proof(&mut tx, s, document).await?,
                )
            }
            AdjustmentChange::Allocate {
                line,
                parts,
                document,
            } => {
                let row = selected
                    .as_ref()
                    .filter(|r| r.state == "draft")
                    .ok_or_else(record_conflict)?;
                let (v, position) = technical(&mut tx, row).await?.ok_or_else(|| {
                    invalid("Conclua a conferência técnica antes de documentar a repartição.")
                })?;
                let basis = ledger
                    .bases(&position)?
                    .into_iter()
                    .find(|b| b.id == line)
                    .ok_or_else(record_conflict)?;
                validate_allocation(&period(row, Some(v))?, &basis, &parts)
                    .map_err(adjustment_error)?;
                measurement = Some((row.id, row.version));
                technical_version = Some(v);
                (
                    Event::Allocation { line, parts },
                    proof(&mut tx, s, document).await?,
                )
            }
            AdjustmentChange::Propose {
                manual_amount,
                document,
            } => {
                let row = selected
                    .as_ref()
                    .filter(|r| r.state == "draft")
                    .ok_or_else(record_conflict)?;
                let (v, position) = technical(&mut tx, row).await?.ok_or_else(|| {
                    invalid(
                        "Conclua a conferência técnica antes de propor valor provisório ou manual.",
                    )
                })?;
                let calc = ledger.compute(row, Some(v), &position)?;
                let amount = eligibility(&calc, manual_amount)?;
                measurement = Some((row.id, row.version));
                technical_version = Some(v);
                (
                    Event::Propose {
                        manual: manual_amount.is_some(),
                        amount,
                        basis: calculated_basis(&calc)?,
                    },
                    proof(&mut tx, s, document).await?,
                )
            }
            AdjustmentChange::Approve { proposed_revision } => {
                let row = selected
                    .as_ref()
                    .filter(|r| r.state == "draft")
                    .ok_or_else(record_conflict)?;
                let (v, position) = technical(&mut tx, row).await?.ok_or_else(record_conflict)?;
                let (p, e) = ledger
                    .proposals(row, Some(v))
                    .next()
                    .filter(|(p, _)| p.revision == proposed_revision)
                    .ok_or_else(record_conflict)?;
                let Event::Propose {
                    amount,
                    basis,
                    manual,
                } = e
                else {
                    return Err(AuthError::unavailable());
                };
                let calc = ledger.compute(row, Some(v), &position)?;
                if *basis != calculated_basis(&calc)?
                    || *amount != eligibility(&calc, manual.then_some(*amount))?
                    || ledger.approval(proposed_revision).is_some()
                {
                    return Err(record_conflict());
                }
                let grant = (Signer {
                    access: &a.snapshot,
                    scope: s,
                    actor: a.actor.id,
                    proposer: Some(p.actor_id),
                    now,
                    grant: None,
                })
                .authorize(*amount)?;
                let ref_doc = DocumentReference {
                    id: entity(p.document_id)?,
                    version: p.document_version,
                };
                let doc = proof(&mut tx, s, ref_doc).await?;
                if doc.sha256 != p.document_sha256 {
                    return Err(record_conflict());
                }
                measurement = Some((row.id, row.version));
                technical_version = Some(v);
                related = Some(p.revision);
                control = Control::Approve(*amount, Some(p.actor_id), grant);
                (Event::Approve { grant }, doc)
            }
            AdjustmentChange::Complement { document } => {
                let row = selected
                    .as_ref()
                    .filter(|r| r.state == "definitive")
                    .ok_or_else(record_conflict)?;
                if ledger.recorded_complement(row).is_some() {
                    return Err(record_conflict());
                }
                let (original, preview) = recognized(&mut tx, row, &ledger).await?;
                let (v, calc, original_release) = preview.ok_or_else(|| {
                    invalid("O complemento exige índices publicados da mesma competência e uma origem anterior efetivamente liberada.")
                })?;
                let proposer = original.approval.map(|a| a.proposed_by.as_uuid());
                let grant = (Signer {
                    access: &a.snapshot,
                    scope: s,
                    actor: a.actor.id,
                    proposer,
                    now,
                    grant: None,
                })
                .authorize(v.difference)?;
                measurement = Some((row.id, row.version));
                control = Control::Approve(v.difference, proposer, grant);
                (
                    Event::Complement {
                        original_release,
                        grant,
                        recognized: v.recognized,
                        definitive: v.definitive,
                        difference: v.difference,
                        memory: calculated_basis(&calc)?,
                    },
                    proof(&mut tx, s, document).await?,
                )
            }
        };
        self.locked(&mut tx, token).await?;
        a.snapshot = Snapshot::load_permissions(&mut tx, s.tenant).await?;
        let now =
            UtcInstant::from_datetime(tx.now().await?).map_err(|_| AuthError::unavailable())?;
        staff(&a, query, now)?;
        match control {
            Control::Manage if may_manage(&a, s, now) => {}
            Control::Approve(amount, proposer, grant) if may_approve(&a, s, now) => {
                (Signer {
                    access: &a.snapshot,
                    scope: s,
                    actor: a.actor.id,
                    proposer,
                    now,
                    grant: Some(grant),
                })
                .authorize(amount)?;
            }
            _ => return Err(record_denied()),
        }
        let payload = encode(&event)?;
        if !tx
            .append_measurement_adjustment(AdjustmentWrite {
                scope: s,
                revision: next,
                contract_version: window.contract_version,
                measurement,
                review_version: technical_version,
                related_revision: related,
                event: event.key(),
                actor: a.actor.id,
                operation: op,
                fingerprint: &fingerprint,
                reason: note,
                document: (proof.id.as_uuid(), proof.version, &proof.sha256),
                payload: &payload,
            })
            .await?
        {
            return Err(record_conflict());
        }
        tx.org_audit(
            s.tenant,
            a.actor.id,
            "measurement_adjustment_recorded",
            measurement.map(|p| p.0).or(Some(s.contract)),
            "Registro de reajuste vinculado à empresa e versão, sem autorização de pagamento.",
        )
        .await?;
        tx.commit().await?;
        Ok(AdjustmentReceipt {
            revision: next,
            repeated: false,
        })
    }
}
