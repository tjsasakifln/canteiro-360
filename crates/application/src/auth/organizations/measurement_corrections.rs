//! #41 e #43. Supressão de execução já medida e diferença de reajuste. O
//! reconhecimento original nunca é reescrito.
use super::{
    access::zero,
    authorized_requests::{
        self, Proposal, active_lot, entity, outcome, propose, repeated_request, stored_money,
        version,
    },
    measurement_review::evidence::verified_document,
    projects::{RecordAccess, operation_id, reason, record_conflict, record_denied},
    *,
};
use canteiro_contracts::{
    authorized_requests::*, measurement_finalization::FinalizationSnapshot,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    EntityId,
    access::AccessAction,
    decimal::{ExactDecimal, Money},
    measurement_adjustment::{AdjustmentCalculation, AdjustmentStatus, correction},
    measurement_calculation::MeasurementTerms,
    measurement_review::EvidenceDocument,
    measurement_suppression::{self, RecognizedPeriod, SuppressionInput, SuppressionLot, restore},
};
use canteiro_persistence::{
    authorized_requests::StoredAuthorizedRequest, measurement_finalization::FinalizationKey,
    measurement_records::StoredMeasurementVersion, measurement_review::ReviewScope,
};
use std::collections::BTreeSet;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}

/// Medição definitiva com o reajuste efetivo, já corrigido quando aprovado.
struct Recognized {
    row: StoredMeasurementVersion,
    snapshot: FinalizationSnapshot,
    effective: AdjustmentCalculation,
    corrected: Money,
    pending: bool,
}

async fn chain(tx: &mut AuthTransaction, s: ReviewScope) -> Result<Vec<Recognized>, AuthError> {
    let requests = tx
        .authorized_measurement_requests(s.tenant, s.contract, s.work)
        .await?;
    let mut out = Vec::new();
    let mut before = i64::MAX;
    while let Some(row) = tx
        .measurement_previous_definitive(s.tenant, s.contract, s.work, before)
        .await?
    {
        before = row.sequence;
        let saved = tx
            .measurement_finalization(s.tenant, s.contract, s.work, row.id, row.version)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let snapshot: FinalizationSnapshot =
            serde_json::from_str(&saved.payload).map_err(|_| AuthError::unavailable())?;
        let mut effective = snapshot.adjustment.clone();
        let mut corrected = zero();
        let mut pending = false;
        for request in requests.iter().filter(|r| {
            r.kind == RequestKind::AdjustmentCorrection.key() && r.measurement_id == Some(row.id)
        }) {
            match outcome(&request.outcome)? {
                RequestOutcome::Pending => pending = true,
                RequestOutcome::Approved => {
                    let RequestMemory::Correction(memory) = authorized_requests::memory(request)?
                    else {
                        return Err(AuthError::unavailable());
                    };
                    corrected = Money::new(
                        corrected
                            .value()
                            .checked_add(memory.difference.value())
                            .map_err(failure)?,
                    )
                    .map_err(failure)?;
                    effective = memory
                        .revised
                        .with_reversals(snapshot.adjustment.reversals.clone())
                        .map_err(failure)?;
                }
                _ => {}
            }
        }
        out.push(Recognized {
            row,
            snapshot,
            effective,
            corrected,
            pending,
        });
    }
    out.reverse();
    Ok(out)
}

fn periods(chain: &[Recognized]) -> Result<Vec<RecognizedPeriod<'_>>, AuthError> {
    chain
        .iter()
        .map(|item| {
            Ok(RecognizedPeriod {
                measurement: entity(item.row.id)?,
                version: item.row.version,
                sequence: item.row.sequence,
                ends_on: item.snapshot.header.ends_on,
                position: &item.snapshot.position,
                adjustment: &item.effective,
            })
        })
        .collect()
}

/// Rascunho financeiro aberto, que receberá a correção.
async fn draft(
    tx: &mut AuthTransaction,
    s: ReviewScope,
) -> Result<Option<StoredMeasurementVersion>, AuthError> {
    let Some(tail) = tx
        .measurement_tail(s.tenant, s.contract, s.work, i64::MAX)
        .await?
        .filter(|row| row.state == "draft" && row.kind == "financial")
    else {
        return Ok(None);
    };
    Ok(tx
        .measurement_current(s.tenant, s.contract, s.work, tail.id)
        .await?)
}

async fn build_lot(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    row: &StoredMeasurementVersion,
    items: &[SuppressionInput],
) -> Result<SuppressionLot, AuthError> {
    let (basis, _) = measurement_workbench::sources(tx, row).await?;
    let history = chain(tx, s).await?;
    if history.iter().any(|item| item.pending) {
        return Err(invalid(
            "Há correção de reajuste aguardando decisão. Conclua-a antes de suprimir, para reverter o valor certo.",
        ));
    }
    measurement_suppression::propose(
        &basis,
        &periods(&history)?,
        entity(row.id)?,
        row.sequence,
        items,
    )
    .map_err(failure)
}

async fn build_restoration(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    row: &StoredMeasurementVersion,
    original: &StoredAuthorizedRequest,
    why: &str,
) -> Result<SuppressionLot, AuthError> {
    let (basis, previous) = measurement_workbench::sources(tx, row).await?;
    let latest = previous.ok_or_else(record_conflict)?;
    if chain(tx, s).await?.iter().any(|item| item.pending) {
        return Err(record_conflict());
    }
    restore(
        &basis,
        &latest,
        entity(original.id)?,
        &authorized_requests::lot(original)?,
        entity(row.id)?,
        row.sequence,
        why,
    )
    .map_err(failure)
}

/// Diferença ainda não reconhecida, com os índices publicados até agora.
async fn build_correction(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    item: &Recognized,
) -> Result<CorrectionMemory, AuthError> {
    if item.snapshot.adjustment.status == AdjustmentStatus::NotApplicable {
        return Err(invalid("Esta medição não tem reajuste contratual."));
    }
    if tx
        .measurement_final_release(s.tenant, s.contract, s.work, item.row.id, item.row.version)
        .await?
        .is_none()
    {
        return Err(invalid(
            "A parcela ainda não foi liberada. Reabra a medição para corrigir o cálculo antes da liberação.",
        ));
    }
    let requests = tx
        .authorized_measurement_requests(s.tenant, s.contract, s.work)
        .await?;
    for request in requests.iter().filter(|r| {
        matches!(
            RequestKind::parse(&r.kind),
            Some(RequestKind::Suppression | RequestKind::SuppressionRestore)
        )
    }) {
        let touches = authorized_requests::lot(request)?
            .items
            .iter()
            .flat_map(|i| &i.origins)
            .any(|o| o.measurement.as_uuid() == item.row.id);
        let open = outcome(&request.outcome)? == RequestOutcome::Pending;
        if touches && (open || tx.suppression_is_active(s.tenant, request.id).await?) {
            return Err(invalid(
                "Parte desta execução foi suprimida depois. Apure a diferença do saldo mantido e registre crédito ou despesa autorizada com a memória, sem recalcular a parcela já revertida.",
            ));
        }
    }
    let revised =
        measurement_adjustment::correction_calculation(tx, &item.row, &item.snapshot).await?;
    let original = item.snapshot.adjustment.period_amount().map_err(failure)?;
    let already = Money::new(
        original
            .value()
            .checked_add(item.corrected.value())
            .map_err(failure)?,
    )
    .map_err(failure)?;
    let mut recognition = item.snapshot.adjustment.clone();
    recognition.reversals.clear();
    let difference = correction(&recognition, &revised, already).map_err(failure)?;
    Ok(CorrectionMemory {
        measurement: entity(item.row.id)?,
        version: version(item.row.version)?,
        sequence: item.row.sequence,
        already_recognized: already,
        revised_total: revised.amount,
        difference,
        recognized: recognition,
        revised,
    })
}

/// Chamado com a cadeia bloqueada, imediatamente antes de aprovar.
pub(super) async fn revalidate(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    row: &StoredAuthorizedRequest,
) -> Result<(), AuthError> {
    let kind = RequestKind::parse(&row.kind).ok_or_else(AuthError::unavailable)?;
    if !kind.is_measurement() {
        return Ok(());
    }
    let (Some(contract), Some(work), Some(measurement)) =
        (row.contract_id, row.work_id, row.measurement_id)
    else {
        return Err(AuthError::unavailable());
    };
    let s = ReviewScope {
        tenant,
        contract,
        work,
    };
    let stale = || {
        AuthError::new(
            AuthErrorKind::Conflict,
            "correction_outdated",
            "A medição ou os índices mudaram depois do pedido. Quem propôs deve retirá-lo e apresentar a memória atual.",
        )
    };
    let current = match kind {
        RequestKind::SuppressionAnnulment => return Ok(()),
        RequestKind::AdjustmentCorrection => {
            let history = chain(tx, s).await?;
            let item = history
                .iter()
                .find(|i| i.row.id == measurement && Some(i.row.version) == row.measurement_version)
                .ok_or_else(stale)?;
            let RequestMemory::Correction(saved) = authorized_requests::memory(row)? else {
                return Err(AuthError::unavailable());
            };
            return if build_correction(tx, s, item).await? == *saved {
                Ok(())
            } else {
                Err(stale())
            };
        }
        _ => draft(tx, s)
            .await?
            .filter(|d| d.id == measurement)
            .ok_or_else(stale)?,
    };
    let saved = authorized_requests::lot(row)?;
    let rebuilt = if let Some(original) = row.related_id {
        let original = tx
            .authorized_request(tenant, original)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let why = saved
            .items
            .first()
            .map(|i| i.reason.clone())
            .ok_or_else(AuthError::unavailable)?;
        build_restoration(tx, s, &current, &original, &why).await?
    } else {
        let inputs = saved
            .items
            .iter()
            .map(|i| SuppressionInput {
                line: i.line.clone(),
                accumulated: i.after,
                reason: i.reason.clone(),
            })
            .collect::<Vec<_>>();
        build_lot(tx, s, &current, &inputs).await?
    };
    if rebuilt == saved {
        Ok(())
    } else {
        Err(stale())
    }
}

fn may_propose(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.permits(s.contract, AccessAction::View, now)
        && a.permits(s.work, AccessAction::View, now)
        && a.permits(s.work, AccessAction::ReviewMeasurement, now)
}
fn may_read(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.permits(s.contract, AccessAction::View, now)
        && a.permits(s.work, AccessAction::View, now)
        && (a.permits(s.work, AccessAction::ReviewMeasurement, now)
            || a.permits(s.work, AccessAction::ApproveMeasurement, now))
}

async fn document(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    reference: Option<EvidenceDocument>,
) -> Result<Option<(Uuid, i64, String)>, AuthError> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let row = tx
        .measurement_review_document(s, reference.id.as_uuid(), reference.version.get())
        .await?
        .ok_or_else(|| invalid("Selecione um PDF desta obra ou deste contrato."))?;
    Ok(Some((row.id, row.version, row.sha256)))
}

impl AuthService {
    pub async fn correction_execute(
        &self,
        token: &str,
        command: CorrectionCommand,
    ) -> Result<RequestReceipt, AuthError> {
        self.limit("measurement-correction", token, 40, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash(
            "measurement-correction-v1",
            &serde_json::to_string(&command).map_err(|_| AuthError::unavailable())?,
        );
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = ReviewScope {
            tenant: a.tenant,
            contract: command.contract.as_uuid(),
            work: command.work.as_uuid(),
        };
        if !may_propose(&a, s, tx.now().await?) {
            return Err(record_denied());
        }
        tx.measurement_chain_lock(s.tenant, s.contract, s.work)
            .await?;
        if let Some(saved) = repeated_request(&mut tx, &a, operation, &fingerprint).await? {
            tx.commit().await?;
            return Ok(saved);
        }
        let mut proposal = match command.change {
            CorrectionChange::Suppress {
                measurement,
                measurement_version,
                items,
                document: reference,
            } => {
                let row = draft(&mut tx, s)
                    .await?
                    .filter(|d| {
                        d.id == measurement.as_uuid() && d.version == measurement_version.get()
                    })
                    .ok_or_else(record_conflict)?;
                let lot = build_lot(&mut tx, s, &row, &items).await?;
                Proposal {
                    kind: RequestKind::Suppression,
                    scope: s.work,
                    contract: Some(s.contract),
                    work: Some(s.work),
                    measurement: Some((row.id, row.version)),
                    related: None,
                    amount: lot.authority_amount().map_err(failure)?,
                    conflicted: BTreeSet::new(),
                    document: document(&mut tx, s, reference).await?,
                    memory: RequestMemory::Suppression(lot),
                }
            }
            CorrectionChange::Annul {
                lot,
                document: reference,
            } => {
                let original = tx
                    .authorized_request(s.tenant, lot.as_uuid())
                    .await?
                    .filter(|r| r.contract_id == Some(s.contract) && r.work_id == Some(s.work))
                    .ok_or_else(record_denied)?;
                if !tx.suppression_is_active(s.tenant, original.id).await? {
                    return Err(record_conflict());
                }
                let row = draft(&mut tx, s).await?.ok_or_else(|| {
                    invalid("Abra a próxima medição para restabelecer a execução com sua memória original.")
                })?;
                let same = original.measurement_id == Some(row.id);
                let (kind, value) = if same {
                    (
                        RequestKind::SuppressionAnnulment,
                        authorized_requests::lot(&original)?,
                    )
                } else {
                    (
                        RequestKind::SuppressionRestore,
                        build_restoration(&mut tx, s, &row, &original, why).await?,
                    )
                };
                Proposal {
                    kind,
                    scope: s.work,
                    contract: Some(s.contract),
                    work: Some(s.work),
                    measurement: Some((row.id, row.version)),
                    related: Some(original.id),
                    amount: value.authority_amount().map_err(failure)?,
                    // Quem suprimiu também não decide a anulação.
                    conflicted: BTreeSet::from([original.actor_id]),
                    document: document(&mut tx, s, reference).await?,
                    memory: RequestMemory::Suppression(value),
                }
            }
            CorrectionChange::CorrectAdjustment {
                measurement,
                measurement_version,
                expected_difference,
                document: reference,
            } => {
                let history = chain(&mut tx, s).await?;
                let item = history
                    .iter()
                    .find(|i| {
                        i.row.id == measurement.as_uuid()
                            && i.row.version == measurement_version.get()
                    })
                    .ok_or_else(record_conflict)?;
                if item.pending {
                    return Err(record_conflict());
                }
                let memory = build_correction(&mut tx, s, item).await?;
                if memory.difference.value().is_zero() {
                    return Err(invalid(
                        "O valor já reconhecido corresponde aos índices publicados. Não há diferença a registrar.",
                    ));
                }
                if memory.difference != expected_difference {
                    return Err(record_conflict());
                }
                let amount = if memory.difference.value().is_negative() {
                    Money::new(
                        ExactDecimal::ZERO
                            .checked_sub(memory.difference.value())
                            .map_err(failure)?,
                    )
                    .map_err(failure)?
                } else {
                    memory.difference
                };
                Proposal {
                    kind: RequestKind::AdjustmentCorrection,
                    scope: s.work,
                    contract: Some(s.contract),
                    work: Some(s.work),
                    measurement: Some((item.row.id, item.row.version)),
                    related: None,
                    amount,
                    conflicted: BTreeSet::new(),
                    document: document(&mut tx, s, Some(reference)).await?,
                    memory: RequestMemory::Correction(Box::new(memory)),
                }
            }
        };
        let (measurement, revision) = proposal.measurement.ok_or_else(AuthError::unavailable)?;
        proposal.conflicted.extend(
            tx.measurement_final_preparers(FinalizationKey {
                tenant: s.tenant,
                contract: s.contract,
                work: s.work,
                measurement,
                version: revision,
            })
            .await?,
        );
        let receipt = propose(&mut tx, &a, proposal, why, operation, &fingerprint).await?;
        self.locked(&mut tx, token).await?;
        if !may_propose(&a, s, tx.now().await?) {
            return Err(record_denied());
        }
        tx.commit().await?;
        Ok(receipt)
    }

    pub async fn correction_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<(EntityId, EntityId)>,
    ) -> Result<CorrectionPage, AuthError> {
        self.limit("measurement-correction-page", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = CorrectionPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            choices: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        let now = tx.now().await?;
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        for (contract, work, label) in work_choices(&mut tx, &a).await? {
            let s = ReviewScope {
                tenant: a.tenant,
                contract,
                work,
            };
            if may_read(&a, s, now) {
                page.choices.push(CorrectionChoice {
                    contract: entity(contract)?,
                    work: entity(work)?,
                    label,
                });
            }
        }
        if let Some((contract, work)) = selected {
            let label = page
                .choices
                .iter()
                .find(|c| c.contract == contract && c.work == work)
                .map(|c| c.label.clone())
                .ok_or_else(record_denied)?;
            let s = ReviewScope {
                tenant: a.tenant,
                contract: contract.as_uuid(),
                work: work.as_uuid(),
            };
            page.detail = Some(detail(&mut tx, &a, s, label, now).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

/// Obras com ordem de início, em contratos e obras visíveis para a pessoa.
pub(super) async fn work_choices(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
) -> Result<Vec<(Uuid, Uuid, String)>, AuthError> {
    let now = tx.now().await?;
    let names = |kind: &str| {
        a.snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == kind && a.permits(s.id, AccessAction::View, now))
            .map(|s| (s.id, s.name.clone()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let (contracts, works) = (names("contract"), names("work"));
    Ok(tx
        .measurement_scopes(
            a.tenant,
            &works.keys().copied().collect::<Vec<_>>(),
            &contracts.keys().copied().collect::<Vec<_>>(),
        )
        .await?
        .into_iter()
        .map(|(work, contract)| {
            let label = format!("{} · {}", works[&work], contracts[&contract]);
            (contract, work, label)
        })
        .collect())
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    s: ReviewScope,
    label: String,
    now: OffsetDateTime,
) -> Result<CorrectionDetail, AuthError> {
    tx.measurement_chain_lock(s.tenant, s.contract, s.work)
        .await?;
    let open = draft(tx, s).await?;
    let history = chain(tx, s).await?;
    let lines = history.last().map_or_else(Vec::new, |last| {
        last.snapshot
            .position
            .lines
            .iter()
            .filter_map(|line| {
                let accumulated = line.current.filter(|v| !v.is_zero())?;
                Some(RecognizedLine {
                    id: line.id.clone(),
                    label: line.label.clone(),
                    group: line.group.clone(),
                    unit: match &line.terms {
                        MeasurementTerms::Unit { unit, .. } => unit.to_string(),
                        _ => "%".into(),
                    },
                    accumulated,
                    amount: line.current_amount,
                })
            })
            .collect()
    });
    let mut lots = Vec::new();
    for row in tx
        .authorized_measurement_requests(s.tenant, s.contract, s.work)
        .await?
    {
        let kind = RequestKind::parse(&row.kind).ok_or_else(AuthError::unavailable)?;
        if kind == RequestKind::AdjustmentCorrection {
            continue;
        }
        lots.push(LotView {
            id: entity(row.id)?,
            kind,
            outcome: outcome(&row.outcome)?,
            active: tx.suppression_is_active(s.tenant, row.id).await?,
            consolidated: history.iter().any(|h| Some(h.row.id) == row.measurement_id),
            lot: authorized_requests::lot(&row)?,
            recorded_at: row.recorded_at.to_rfc3339(),
        });
    }
    lots.reverse();
    let mut adjustments = Vec::new();
    for item in history
        .iter()
        .rev()
        .filter(|h| h.snapshot.adjustment.status != AdjustmentStatus::NotApplicable)
        .take(24)
    {
        let (preview, impediment) = match build_correction(tx, s, item).await {
            Ok(memory) => (Some((memory.revised_total, memory.difference)), None),
            Err(e) if e.kind() == AuthErrorKind::InvalidInput => {
                (None, Some(e.message().to_owned()))
            }
            Err(e) => return Err(e),
        };
        adjustments.push(AdjustmentPosition {
            measurement: entity(item.row.id)?,
            version: version(item.row.version)?,
            sequence: item.row.sequence,
            recognized: item.snapshot.adjustment.period_amount().map_err(failure)?,
            corrected: item.corrected,
            pending: item.pending,
            status: item.snapshot.adjustment.status.label().into(),
            preview,
            impediment,
        });
    }
    let can = may_propose(a, s, now);
    let documents = if can {
        tx.measurement_review_documents(s)
            .await?
            .into_iter()
            .map(verified_document)
            .collect::<Result<_, _>>()?
    } else {
        vec![]
    };
    Ok(CorrectionDetail {
        contract: entity(s.contract)?,
        work: entity(s.work)?,
        label,
        draft: open
            .map(|d| {
                Ok::<_, AuthError>(DraftMeasurement {
                    id: entity(d.id)?,
                    version: version(d.version)?,
                    sequence: d.sequence,
                })
            })
            .transpose()?,
        lines,
        lots,
        adjustments,
        documents,
        may_propose: can,
    })
}

/// Correção que integra o cálculo desta medição, se houver lote aprovado.
pub(super) async fn lot_for(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
) -> Result<Option<(EntityId, SuppressionLot)>, AuthError> {
    active_lot(tx, row.tenant_id, row.contract_id, row.work_id, row.id).await
}

/// Valor nominal de um pedido, para efeitos que preservam o sinal.
pub(super) fn signed_amount(row: &StoredAuthorizedRequest) -> Result<Money, AuthError> {
    match authorized_requests::memory(row)? {
        RequestMemory::Correction(memory) => Ok(memory.difference),
        _ => stored_money(&row.amount),
    }
}
