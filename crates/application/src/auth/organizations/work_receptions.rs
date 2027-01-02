//! #48 e #49. Encerramento, termos, liberação da final e entrega.
use super::{
    access::zero,
    authorized_requests::{entity, stored_money, version},
    contract_start::today,
    finance,
    measurement_corrections::work_choices,
    measurement_review::evidence::verified_document,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{
    authorized_requests::CorrectionChoice, measurement_finalization::FinalizationSnapshot,
    reliability::ReliabilityScope, work_receptions::*,
};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    contracts::ExecutionState,
    finance::{add, sub},
    measurement_finalization::{FinancialDecision, ReleaseStatus},
    measurement_records::MeasurementPurpose,
    measurement_review::{Commission, EvidenceDocument, VerifiedDocument},
    work_reception::{
        Completion, CompletionReference, DeliveryDocument, DeliveryDocumentInput, ReceptionError,
        Representative, technical_closure, validate_definitive, validate_documents,
        validate_provisional,
    },
};
use canteiro_persistence::{
    measurement_records::StoredMeasurementVersion,
    measurement_review::ReviewScope,
    work_receptions::{
        ClosureWrite, DeliveryEventWrite, ReceptionOperation, ReceptionWrite, StoredReception,
    },
};

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn civil(value: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable())
}

fn visible(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.permits(s.contract, AccessAction::View, now) && a.permits(s.work, AccessAction::View, now)
}
fn may_accept(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.actor.mfa && visible(a, s, now) && a.permits(s.work, AccessAction::TechnicalAccept, now)
}
fn may_release(a: &RecordAccess, s: ReviewScope, now: OffsetDateTime) -> bool {
    a.actor.mfa && visible(a, s, now) && a.permits(s.work, AccessAction::ReviewMeasurement, now)
}
fn permitted(
    a: &RecordAccess,
    s: ReviewScope,
    change: &ReceptionChange,
    now: OffsetDateTime,
) -> bool {
    match change {
        ReceptionChange::Release { .. } => may_release(a, s, now),
        ReceptionChange::PendingDone { .. }
        | ReceptionChange::CallOpen { .. }
        | ReceptionChange::CallDone { .. } => may_accept(a, s, now) || may_release(a, s, now),
        _ => may_accept(a, s, now),
    }
}

/// Última medição financeira da obra, com seu retrato definitivo.
async fn last_measurement(
    tx: &mut AuthTransaction,
    s: ReviewScope,
) -> Result<Option<(StoredMeasurementVersion, FinalizationSnapshot)>, AuthError> {
    let Some(row) = tx
        .measurement_previous_definitive(s.tenant, s.contract, s.work, i64::MAX)
        .await?
    else {
        return Ok(None);
    };
    let saved = tx
        .measurement_finalization(s.tenant, s.contract, s.work, row.id, row.version)
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let snapshot = serde_json::from_str(&saved.payload).map_err(|_| AuthError::unavailable())?;
    Ok(Some((row, snapshot)))
}

async fn completion(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    last: Option<&(StoredMeasurementVersion, FinalizationSnapshot)>,
) -> Result<Option<Completion>, AuthError> {
    if let Some(row) = tx.technical_closure(s).await? {
        return Ok(Some(Completion {
            reference: CompletionReference::Technical {
                closure: entity(row.id)?,
            },
            completed_on: civil(row.completed_on)?,
            scope_balance: stored_money(&row.scope_balance)?,
        }));
    }
    last.filter(|(_, snapshot)| snapshot.header.purpose == MeasurementPurpose::Final)
        .map(|(row, snapshot)| {
            Ok(Completion {
                reference: CompletionReference::FinalMeasurement {
                    finalization: snapshot.id,
                    measurement: entity(row.id)?,
                    version: version(row.version)?,
                },
                completed_on: snapshot.header.ends_on,
                scope_balance: snapshot.totals.remaining,
            })
        })
        .transpose()
}

async fn commission(
    tx: &mut AuthTransaction,
    s: ReviewScope,
) -> Result<Option<(i64, Commission)>, AuthError> {
    tx.measurement_commission(s, None)
        .await?
        .map(|row| {
            Ok((
                row.version,
                serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?,
            ))
        })
        .transpose()
}

async fn proof(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    reference: EvidenceDocument,
) -> Result<VerifiedDocument, AuthError> {
    let row = tx
        .measurement_review_document(s, reference.id.as_uuid(), reference.version.get())
        .await?
        .ok_or_else(|| {
            invalid("Selecione um PDF guardado nesta obra ou neste contrato, na revisão correta.")
        })?;
    verified_document(row)
}

fn current(rows: &[StoredReception], kind: ReceptionKind) -> Option<&StoredReception> {
    // Um cancelamento encerra o provisório anterior.
    let last = rows.last()?;
    if last.kind == ReceptionKind::CancelProvisional.key() {
        return None;
    }
    rows.iter().rev().find(|r| r.kind == kind.key())
}

fn view(row: &StoredReception) -> Result<ReceptionView, AuthError> {
    Ok(ReceptionView {
        id: entity(row.id)?,
        kind: ReceptionKind::parse(&row.kind).ok_or_else(AuthError::unavailable)?,
        on: civil(row.received_on)?,
        reason: row.reason.clone(),
        recorded_at: row.recorded_at.to_rfc3339(),
        record: serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?,
    })
}

/// Repetição do mesmo ato, em qualquer dos registros da entrega.
async fn repeated(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    a: &RecordAccess,
    change: &ReceptionChange,
    operation: Uuid,
    fingerprint: &[u8],
) -> Result<Option<Uuid>, AuthError> {
    let mut saved = tx
        .work_receptions(s)
        .await?
        .into_iter()
        .map(|r| (r.operation_key, r.actor_id, r.fingerprint, r.id))
        .collect::<Vec<_>>();
    saved.extend(
        tx.technical_closure(s)
            .await?
            .map(|r| (r.operation_key, r.actor_id, r.fingerprint, r.id)),
    );
    saved.extend(
        tx.delivery_events(s)
            .await?
            .into_iter()
            .map(|r| (r.operation_key, r.actor_id, r.fingerprint, r.id)),
    );
    if let Some((_, actor, print, id)) = saved.into_iter().find(|r| r.0 == operation) {
        if actor != a.actor.id || print != fingerprint {
            return Err(repeated_conflict());
        }
        return Ok(Some(id));
    }
    if matches!(change, ReceptionChange::Release { .. })
        && let Some((actor, print, id)) = tx.financial_operation(a.tenant, operation).await?
    {
        if actor != a.actor.id || print != fingerprint {
            return Err(repeated_conflict());
        }
        return Ok(Some(id));
    }
    Ok(None)
}

impl AuthService {
    pub async fn reception_execute(
        &self,
        token: &str,
        command: ReceptionCommand,
    ) -> Result<ReceptionReceipt, AuthError> {
        self.limit("work-reception", token, 40, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash(
            "work-reception-v1",
            &serde_json::to_string(&command).map_err(|_| AuthError::unavailable())?,
        );
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = ReviewScope {
            tenant: a.tenant,
            contract: command.contract.as_uuid(),
            work: command.work.as_uuid(),
        };
        if !permitted(&a, s, &command.change, tx.now().await?) {
            return Err(record_denied());
        }
        tx.measurement_chain_lock(s.tenant, s.contract, s.work)
            .await?;
        if let Some(id) = repeated(&mut tx, s, &a, &command.change, operation, &fingerprint).await?
        {
            tx.commit().await?;
            return Ok(ReceptionReceipt {
                id: entity(id)?,
                repeated: true,
            });
        }
        if tx
            .measurement_start_window(s.tenant, s.contract, s.work)
            .await?
            .is_none()
        {
            return Err(record_denied());
        }
        let op = ReceptionOperation {
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
            reason: why,
        };
        let now = tx.now().await?;
        let (id, note) = record(
            &mut tx,
            s,
            &command.change,
            command.expected_version,
            &op,
            now,
        )
        .await?;
        self.locked(&mut tx, token).await?;
        if !permitted(&a, s, &command.change, tx.now().await?) {
            return Err(record_denied());
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "entrega_registrada",
            Some(s.work),
            &note,
        )
        .await?;
        tx.commit().await?;
        Ok(ReceptionReceipt {
            id: entity(id)?,
            repeated: false,
        })
    }

    pub async fn reception_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<(EntityId, EntityId)>,
    ) -> Result<ReceptionPage, AuthError> {
        self.limit("work-reception-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = ReceptionPage {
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
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        for (contract, work, label) in work_choices(&mut tx, &a).await? {
            page.choices.push(CorrectionChoice {
                contract: entity(contract)?,
                work: entity(work)?,
                label,
            });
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
            page.detail = Some(detail(&mut tx, &a, s, label).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

#[allow(clippy::too_many_lines)]
async fn record(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    change: &ReceptionChange,
    expected: i64,
    op: &ReceptionOperation<'_>,
    now: OffsetDateTime,
) -> Result<(Uuid, String), AuthError> {
    let day = today(now)?;
    let id = Uuid::new_v4();
    let rows = tx.work_receptions(s).await?;
    let revision = rows.last().map_or(0, |r| r.version);
    if revision != expected {
        return Err(record_conflict());
    }
    let provisional = current(&rows, ReceptionKind::Provisional);
    let definitive = current(&rows, ReceptionKind::Definitive);
    let save = |record: &ReceptionRecord| {
        serde_json::to_string(record).map_err(|_| AuthError::unavailable())
    };
    Ok(match change {
        ReceptionChange::Close { completed_on } => {
            if tx.technical_closure(s).await?.is_some() {
                return Err(record_conflict());
            }
            let (row, snapshot) = last_measurement(tx, s)
                .await?
                .ok_or_else(|| failure(ReceptionError::NotCompleted))?;
            if snapshot.header.purpose == MeasurementPurpose::Final {
                return Err(invalid(
                    "A medição final já concluiu esta obra. Siga para o recebimento provisório.",
                ));
            }
            if tx
                .measurement_tail(s.tenant, s.contract, s.work, i64::MAX)
                .await?
                .is_some_and(|tail| tail.kind == "financial" && tail.sequence > row.sequence)
            {
                return Err(invalid(
                    "Há medição em aberto depois da última definitiva. Conclua ou substitua o rascunho antes de encerrar.",
                ));
            }
            technical_closure(
                snapshot.totals.accumulated,
                *completed_on,
                snapshot.header.ends_on,
                day,
                op.reason,
            )
            .map_err(failure)?;
            let (commission, _) = commission(tx, s)
                .await?
                .ok_or_else(|| invalid("Configure a comissão desta obra antes de encerrar."))?;
            tx.technical_closure_insert(
                s,
                &ClosureWrite {
                    id,
                    completed_on: completed_on.as_naive_date(),
                    measurement: (row.id, row.version),
                    scope_balance: &snapshot.totals.remaining.to_string(),
                    commission,
                },
                op,
            )
            .await?;
            (
                id,
                format!(
                    "Encerramento técnico em {completed_on}, com valor novo a faturar igual a zero."
                ),
            )
        }
        ReceptionChange::Provisional {
            completion: checked,
            on,
            document,
            signed,
            representatives,
        } => {
            if provisional.is_some() {
                return Err(record_conflict());
            }
            let last = last_measurement(tx, s).await?;
            let completion = completion(tx, s, last.as_ref())
                .await?
                .ok_or_else(|| failure(ReceptionError::NotCompleted))?;
            if completion != *checked {
                return Err(AuthError::new(
                    AuthErrorKind::Conflict,
                    "completion_changed",
                    "A conclusão desta obra mudou. Confira a versão final e o saldo antes de registrar o termo.",
                ));
            }
            validate_provisional(&completion, *on, *signed, representatives, day)
                .map_err(failure)?;
            let (commission, _) = commission(tx, s).await?.ok_or_else(|| {
                invalid("Configure a comissão desta obra antes de registrar o termo.")
            })?;
            let term = proof(tx, s, *document).await?;
            let (finalization, closure) = match completion.reference {
                CompletionReference::FinalMeasurement { finalization, .. } => {
                    (Some(finalization.as_uuid()), None)
                }
                CompletionReference::Technical { closure } => (None, Some(closure.as_uuid())),
            };
            let payload = save(&ReceptionRecord {
                signed: true,
                completion: Some(completion),
                term: Some(term.clone()),
                representatives: representatives.clone(),
                ..ReceptionRecord::default()
            })?;
            tx.work_reception_insert(
                s,
                &ReceptionWrite {
                    version: revision + 1,
                    id,
                    kind: ReceptionKind::Provisional.key(),
                    on: on.as_naive_date(),
                    finalization,
                    closure,
                    commission: Some(commission),
                    document: Some(reference(&term)),
                    payload: &payload,
                },
                op,
            )
            .await?;
            (
                id,
                format!(
                    "Recebimento provisório em {on}, com saldo de escopo de {}. Nenhum título foi baixado.",
                    completion.scope_balance
                ),
            )
        }
        ReceptionChange::CancelProvisional => {
            if let Some(row) = definitive {
                let (year, month, day) = row.received_on.to_calendar_date();
                return Err(invalid(format!(
                    "O recebimento definitivo de {day:02}/{:02}/{year} depende deste termo provisório. Ele não pode ser cancelado.",
                    u8::from(month)
                )));
            }
            let row = provisional.ok_or_else(record_conflict)?;
            if let Some(Completion {
                reference:
                    CompletionReference::FinalMeasurement {
                        measurement,
                        version,
                        ..
                    },
                ..
            }) = view(row)?.record.completion
                && tx
                    .measurement_final_release(
                        s.tenant,
                        s.contract,
                        s.work,
                        measurement.as_uuid(),
                        version.get(),
                    )
                    .await?
                    .is_some()
            {
                return Err(invalid(
                    "A parcela da medição final já foi liberada com base neste termo. Ele não pode ser cancelado.",
                ));
            }
            tx.work_reception_insert(
                s,
                &ReceptionWrite {
                    version: revision + 1,
                    id,
                    kind: ReceptionKind::CancelProvisional.key(),
                    on: day.as_naive_date(),
                    finalization: None,
                    closure: None,
                    commission: None,
                    document: None,
                    payload: &save(&ReceptionRecord::default())?,
                },
                op,
            )
            .await?;
            (
                id,
                "Termo provisório cancelado. O registro original foi preservado.".into(),
            )
        }
        ReceptionChange::Release { finalization } => {
            let row = provisional.ok_or_else(|| {
                invalid("Registre o termo provisório assinado antes de liberar a medição final.")
            })?;
            if !matches!(
                view(row)?.record.completion.map(|c| c.reference),
                Some(CompletionReference::FinalMeasurement { finalization: bound, .. }) if bound == *finalization
            ) {
                return Err(invalid(
                    "O termo provisório pertence a outra versão da conclusão. Confira a medição final.",
                ));
            }
            tx.financial_lock(s.tenant).await?;
            if !tx
                .final_release_after_reception(s, finalization.as_uuid(), id, op.actor)
                .await?
            {
                return Err(invalid(
                    "A medição final ainda não foi aprovada ou já está liberada. Confira a decisão no cálculo definitivo.",
                ));
            }
            tx.financial_operation_insert(s.tenant, op.operation, op.actor, op.fingerprint, id)
                .await?;
            finance::sync_releases(tx, s.tenant, op.actor, &[s.contract]).await?;
            (
                id,
                "Medição final liberada para faturamento. Nenhum pagamento foi registrado.".into(),
            )
        }
        ReceptionChange::Definitive {
            on,
            document,
            signed,
            representatives,
            documents,
            warranties,
            pending,
            observations,
        } => {
            if definitive.is_some() {
                return Err(record_conflict());
            }
            let before = provisional.map(|r| civil(r.received_on)).transpose()?;
            validate_definitive(
                before,
                *on,
                day,
                *signed,
                representatives,
                warranties,
                pending,
            )
            .map_err(failure)?;
            validate_documents(documents).map_err(failure)?;
            if observations.chars().count() > 2_000 {
                return Err(invalid("Use até 2.000 caracteres nas observações."));
            }
            let term = proof(tx, s, *document).await?;
            let mut attached = Vec::with_capacity(documents.len());
            for (kind, item) in documents {
                attached.push((
                    *kind,
                    match item {
                        DeliveryDocumentInput::Attached { document } => {
                            DeliveryDocument::Attached {
                                document: proof(tx, s, *document).await?,
                            }
                        }
                        DeliveryDocumentInput::NotApplicable { reason, decided_by } => {
                            DeliveryDocument::NotApplicable {
                                reason: reason.trim().to_owned(),
                                decided_by: decided_by.trim().to_owned(),
                            }
                        }
                    },
                ));
            }
            let payload = save(&ReceptionRecord {
                signed: true,
                completion: None,
                term: Some(term.clone()),
                representatives: representatives.clone(),
                documents: attached,
                warranties: warranties.clone(),
                pending: pending
                    .iter()
                    .map(|item| {
                        Ok(PendingRecord {
                            id: entity(Uuid::new_v4())?,
                            item: item.clone(),
                        })
                    })
                    .collect::<Result<_, AuthError>>()?,
                observations: observations.trim().to_owned(),
            })?;
            tx.work_reception_insert(
                s,
                &ReceptionWrite {
                    version: revision + 1,
                    id,
                    kind: ReceptionKind::Definitive.key(),
                    on: on.as_naive_date(),
                    finalization: None,
                    closure: None,
                    commission: None,
                    document: Some(reference(&term)),
                    payload: &payload,
                },
                op,
            )
            .await?;
            (
                id,
                format!(
                    "Recebimento definitivo em {on}. Títulos, retenções e garantias foram mantidos."
                ),
            )
        }
        ReceptionChange::PendingDone { item, on } => {
            let source = definitive
                .map(view)
                .transpose()?
                .filter(|v| v.record.pending.iter().any(|p| p.id == *item))
                .ok_or_else(record_denied)?;
            event_date(source.on, *on, day)?;
            event(tx, s, "pending_done", id, item.as_uuid(), *on, None, op).await?;
            (id, format!("Pendência da entrega concluída em {on}."))
        }
        ReceptionChange::CallOpen {
            on,
            due_on,
            responsible,
        } => {
            let base = provisional.ok_or_else(|| {
                invalid("Chamados de correção começam depois do recebimento provisório.")
            })?;
            event_date(civil(base.received_on)?, *on, day)?;
            if due_on < on || !canteiro_domain::measurement_review::valid_text(responsible, 2, 160)
            {
                return Err(failure(ReceptionError::Obligations));
            }
            event(
                tx,
                s,
                "call_open",
                id,
                id,
                *on,
                Some((*due_on, responsible.trim())),
                op,
            )
            .await?;
            (
                id,
                format!("Chamado de correção aberto, com prazo em {due_on}."),
            )
        }
        ReceptionChange::CallDone { call, on } => {
            let opened = tx
                .delivery_events(s)
                .await?
                .into_iter()
                .find(|e| e.id == call.as_uuid() && e.kind == "call_open")
                .ok_or_else(record_denied)?;
            event_date(civil(opened.happened_on)?, *on, day)?;
            event(tx, s, "call_done", id, call.as_uuid(), *on, None, op).await?;
            (id, format!("Chamado de correção concluído em {on}."))
        }
    })
}

fn reference(term: &VerifiedDocument) -> (Uuid, i64, &str) {
    (
        term.reference.id.as_uuid(),
        term.reference.version.get(),
        &term.sha256,
    )
}

fn event_date(from: CivilDate, on: CivilDate, day: CivilDate) -> Result<(), AuthError> {
    if on < from || on > day {
        return Err(invalid(
            "Use uma data entre o registro de origem e o dia de hoje.",
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn event(
    tx: &mut AuthTransaction,
    s: ReviewScope,
    kind: &str,
    id: Uuid,
    subject: Uuid,
    on: CivilDate,
    due: Option<(CivilDate, &str)>,
    op: &ReceptionOperation<'_>,
) -> Result<(), AuthError> {
    if tx
        .delivery_event_insert(
            s,
            &DeliveryEventWrite {
                id,
                kind,
                subject,
                on: on.as_naive_date(),
                due_on: due.map(|d| d.0.as_naive_date()),
                responsible: due.map(|d| d.1),
            },
            op,
        )
        .await?
    {
        Ok(())
    } else {
        Err(record_conflict())
    }
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    s: ReviewScope,
    label: String,
) -> Result<ReceptionDetail, AuthError> {
    tx.measurement_chain_lock(s.tenant, s.contract, s.work)
        .await?;
    let now = tx.now().await?;
    let day = today(now)?;
    let last = last_measurement(tx, s).await?;
    let completion = completion(tx, s, last.as_ref()).await?;
    let rows = tx.work_receptions(s).await?;
    let mut closable = None;
    let mut final_measurement = None;
    if let Some((row, snapshot)) = &last {
        if snapshot.header.purpose == MeasurementPurpose::Final {
            let decisions = tx
                .measurement_final_decisions(s.tenant, s.contract, s.work, row.id, row.version)
                .await?;
            let decision = if decisions.iter().any(|d| d.outcome == "rejected") {
                FinancialDecision::Rejected
            } else if decisions.iter().any(|d| d.outcome == "approved") {
                FinancialDecision::Approved
            } else {
                FinancialDecision::Pending
            };
            let released = tx
                .measurement_final_release(s.tenant, s.contract, s.work, row.id, row.version)
                .await?
                .is_some();
            final_measurement = Some(FinalMeasurement {
                finalization: snapshot.id,
                sequence: row.sequence,
                amount: snapshot.totals.period,
                decision,
                release: if released {
                    ReleaseStatus::Released
                } else {
                    ReleaseStatus::for_measurement(MeasurementPurpose::Final, decision)
                },
            });
        } else if completion.is_none() {
            let open = tx
                .measurement_tail(s.tenant, s.contract, s.work, i64::MAX)
                .await?
                .is_some_and(|tail| tail.kind == "financial" && tail.sequence > row.sequence);
            closable = (!open).then_some(Closable {
                ends_on: snapshot.header.ends_on,
                accumulated: snapshot.totals.accumulated,
                scope_balance: snapshot.totals.remaining,
            });
        }
    }
    let events = tx.delivery_events(s).await?;
    let mut calls = Vec::new();
    for e in events.iter().filter(|e| e.kind == "call_open") {
        calls.push(ServiceCall {
            id: entity(e.id)?,
            opened_on: civil(e.happened_on)?,
            due_on: civil(e.due_on.ok_or_else(AuthError::unavailable)?)?,
            responsible: e.responsible.clone().unwrap_or_default(),
            description: e.description.clone(),
            done: events
                .iter()
                .find(|d| d.kind == "call_done" && d.subject_id == e.id)
                .map(|d| Ok::<_, AuthError>((civil(d.happened_on)?, d.description.clone())))
                .transpose()?,
        });
    }
    let done = events
        .iter()
        .filter(|e| e.kind == "pending_done")
        .map(|e| {
            Ok((
                entity(e.subject_id)?,
                civil(e.happened_on)?,
                e.description.clone(),
            ))
        })
        .collect::<Result<_, AuthError>>()?;
    let accept = may_accept(a, s, now);
    let contract_state = if tx
        .measurement_final_contract_complete(s.tenant, s.contract)
        .await?
    {
        ExecutionState::Completed
    } else {
        ExecutionState::InProgress
    };
    // MED04: o saldo do sistema anterior não é medição. A entrega e o
    // encerramento técnico partem de medição registrada no Canteiro 360.
    let implantation_notice = if last.is_none()
        && tx
            .implantation_accepted(s.tenant, s.contract, s.work)
            .await?
            .is_some()
    {
        Some("Esta obra tem saldo do sistema anterior aceito na implantação. Esses valores ainda não aparecem aqui até a primeira medição: o encerramento técnico e a entrega usam a última medição definitiva registrada no Canteiro 360.".to_owned())
    } else {
        None
    };
    Ok(ReceptionDetail {
        implantation_notice,
        contract: entity(s.contract)?,
        work: entity(s.work)?,
        label,
        version: rows.last().map_or(0, |r| r.version),
        today: day,
        contract_state,
        completion,
        closable,
        final_measurement,
        provisional: current(&rows, ReceptionKind::Provisional)
            .map(view)
            .transpose()?,
        definitive: current(&rows, ReceptionKind::Definitive)
            .map(view)
            .transpose()?,
        history: rows.iter().map(view).collect::<Result<_, _>>()?,
        calls,
        done,
        commission: commission(tx, s).await?.map_or_else(Vec::new, |(_, c)| {
            c.members
                .into_iter()
                .map(|m| Representative {
                    name: m.name,
                    role: m.assignment.function,
                })
                .collect()
        }),
        documents: if accept {
            tx.measurement_review_documents(s)
                .await?
                .into_iter()
                .map(verified_document)
                .collect::<Result<_, _>>()?
        } else {
            vec![]
        },
        financial: if finance::may_read(a, s.contract, now) {
            Some(balance(tx, a, s).await?)
        } else {
            None
        },
        may_accept: accept,
        may_release: may_release(a, s, now),
    })
}

async fn balance(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    s: ReviewScope,
) -> Result<FinancialBalance, AuthError> {
    finance::sync_releases(tx, s.tenant, a.actor.id, &[s.contract]).await?;
    let (mut to_invoice, mut open) = (zero(), zero());
    for origin in tx.financial_origins(s.tenant, &[s.contract]).await? {
        to_invoice = add(to_invoice, stored_money(&origin.open)?).map_err(failure)?;
    }
    for title in tx
        .financial_titles(s.tenant, &[s.contract])
        .await?
        .iter()
        .filter(|t| t.active)
    {
        let left =
            sub(stored_money(&title.net)?, stored_money(&title.settled)?).map_err(failure)?;
        open = add(open, left).map_err(failure)?;
    }
    Ok(FinancialBalance {
        to_invoice,
        open,
        retained: stored_money(&tx.retention_open(s.tenant, s.contract).await?)?,
    })
}
