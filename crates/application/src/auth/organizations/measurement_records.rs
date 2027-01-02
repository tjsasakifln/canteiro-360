//! Capa, cronologia e evidências. A ordem de início delimita a obra e o período.
use super::{
    contract_start::today,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{measurement_records::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    contracts::Contract,
    measurement_records::{
        Competence, DiaryEvidence, HeaderError, HeaderInput, MeasurementKind, MeasurementPurpose,
        MeasurementState, PreviousPeriod, validate_new_period, validate_physical_progress,
    },
};
use canteiro_persistence::{
    commercial::CommercialKind,
    measurement_records::{
        MeasurementOperationWrite, MeasurementVersionWrite, StoredMeasurementSummary,
        StoredMeasurementVersion, StoredMeasurementWindow,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use time::Date;

const PAGE_SIZE: i64 = 50;

#[derive(Deserialize)]
struct Instrument {
    contract: Contract,
}

fn typed(value: Uuid) -> Result<EntityId, AuthError> {
    EntityId::from_uuid(value).map_err(|_| AuthError::unavailable())
}

fn civil(value: Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable())
}

fn decode<T: DeserializeOwned>(payload: &str) -> Result<T, AuthError> {
    serde_json::from_str(payload).map_err(|_| AuthError::unavailable())
}

fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}

fn header_error(error: HeaderError) -> AuthError {
    invalid(error.to_string())
}

fn state(value: &str) -> Result<MeasurementState, AuthError> {
    MeasurementState::from_storage(value).ok_or_else(AuthError::unavailable)
}

pub(super) fn require_measurement_access(
    a: &RecordAccess,
    scope: MeasurementScope,
    writing: bool,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    let work = scope.work_id.as_uuid();
    let contract = scope.contract_id.as_uuid();
    if !a
        .snapshot
        .scopes
        .iter()
        .any(|s| s.kind == "work" && s.id == work)
        || !a
            .snapshot
            .scopes
            .iter()
            .any(|s| s.kind == "contract" && s.id == contract)
    {
        return Err(record_denied());
    }
    a.require(
        work,
        if writing {
            AccessAction::RecordExecution
        } else {
            AccessAction::View
        },
        now,
    )?;
    a.require(contract, AccessAction::View, now)
}

pub(super) async fn validate_measurement_period(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: MeasurementScope,
    starts_on: Date,
    ends_on: Date,
    financial: bool,
) -> Result<(), AuthError> {
    let contract = scope.contract_id.as_uuid();
    let work = scope.work_id.as_uuid();
    let window = window(tx, tenant, scope).await?;
    let effective_end = tx
        .execution_window_end(tenant, contract, work)
        .await?
        .ok_or_else(record_denied)?;
    let administrative_pause = !financial
        && ends_on > effective_end
        && ends_on <= window.valid_to
        && tx
            .execution_period_blocked(tenant, contract, work, ends_on, ends_on)
            .await?;
    if starts_on > ends_on
        || starts_on < window.starts_on
        || ends_on > window.valid_to
        || (ends_on > effective_end && !administrative_pause)
    {
        return Err(invalid(
            "Use um período dentro do prazo de execução válido da obra e do contrato.",
        ));
    }
    if ends_on > today(tx.now().await?)?.as_naive_date() {
        return Err(invalid(
            "Não registre período de medição com data final futura.",
        ));
    }
    if financial
        && tx
            .execution_period_blocked(tenant, contract, work, starts_on, ends_on)
            .await?
    {
        return Err(invalid(
            "O período inclui paralisação desta obra. Separe os dias de execução e use Sem avanço para o trecho parado.",
        ));
    }
    Ok(())
}

async fn window(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: MeasurementScope,
) -> Result<StoredMeasurementWindow, AuthError> {
    tx.measurement_start_window(tenant, scope.contract_id.as_uuid(), scope.work_id.as_uuid())
        .await?
        .ok_or_else(record_denied)
}

fn receipt_from(
    work: Uuid,
    contract: Uuid,
    id: Uuid,
    sequence: i64,
    version: i64,
    status: &str,
) -> Result<MeasurementReceipt, AuthError> {
    Ok(MeasurementReceipt {
        scope: MeasurementScope {
            work_id: typed(work)?,
            contract_id: typed(contract)?,
        },
        id: typed(id)?,
        sequence,
        version,
        state: state(status)?,
    })
}

pub(super) fn measurement_receipt(
    row: &StoredMeasurementVersion,
) -> Result<MeasurementReceipt, AuthError> {
    receipt_from(
        row.work_id,
        row.contract_id,
        row.id,
        row.sequence,
        row.version,
        &row.state,
    )
}

fn summary(row: &StoredMeasurementSummary) -> Result<MeasurementSummary, AuthError> {
    summary_from(
        receipt_from(
            row.work_id,
            row.contract_id,
            row.id,
            row.sequence,
            row.version,
            &row.state,
        )?,
        row.starts_on,
        row.ends_on,
        row.competence,
        &row.kind,
        &row.purpose,
    )
}

fn view_summary(row: &StoredMeasurementVersion) -> Result<MeasurementSummary, AuthError> {
    summary_from(
        measurement_receipt(row)?,
        row.starts_on,
        row.ends_on,
        row.competence,
        &row.kind,
        &row.purpose,
    )
}

fn summary_from(
    receipt: MeasurementReceipt,
    starts: Date,
    ends: Date,
    competence: Date,
    kind: &str,
    purpose: &str,
) -> Result<MeasurementSummary, AuthError> {
    Ok(MeasurementSummary {
        receipt,
        starts_on: civil(starts)?,
        ends_on: civil(ends)?,
        competence: Competence::for_day(civil(competence)?),
        kind: match kind {
            "financial" => MeasurementKind::Financial,
            "no_progress" => MeasurementKind::NoProgress,
            _ => return Err(AuthError::unavailable()),
        },
        purpose: match purpose {
            "partial" => MeasurementPurpose::Partial,
            "final" => MeasurementPurpose::Final,
            _ => return Err(AuthError::unavailable()),
        },
    })
}

async fn select_scopes(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    now: OffsetDateTime,
) -> Result<Vec<MeasurementScopeChoice>, AuthError> {
    let names = |kind| {
        a.snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == kind && a.permits(s.id, AccessAction::View, now))
            .map(|s| (s.id, s.name.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let contracts = names("contract");
    let works = names("work");
    let allowed = tx
        .measurement_scopes(
            a.tenant,
            &works.keys().copied().collect::<Vec<_>>(),
            &contracts.keys().copied().collect::<Vec<_>>(),
        )
        .await?;
    let mut values = Vec::with_capacity(allowed.len());
    for (work, contract) in allowed {
        let work_name = works.get(&work).ok_or_else(AuthError::unavailable)?;
        let contract_name = contracts
            .get(&contract)
            .ok_or_else(AuthError::unavailable)?;
        values.push(MeasurementScopeChoice {
            scope: MeasurementScope {
                work_id: typed(work)?,
                contract_id: typed(contract)?,
            },
            work_name: work_name.to_owned(),
            contract_name: contract_name.to_owned(),
        });
    }
    values.sort_by(|a, b| {
        a.work_name
            .cmp(&b.work_name)
            .then(a.contract_name.cmp(&b.contract_name))
    });
    Ok(values)
}

async fn measurement_detail(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: MeasurementScope,
    id: EntityId,
    version: Option<i64>,
) -> Result<MeasurementDetail, AuthError> {
    let contract = scope.contract_id.as_uuid();
    let work = scope.work_id.as_uuid();
    let row = match version {
        Some(version) => {
            tx.measurement_version(tenant, contract, work, id.as_uuid(), version)
                .await?
        }
        None => {
            tx.measurement_current(tenant, contract, work, id.as_uuid())
                .await?
        }
    }
    .ok_or_else(record_denied)?;
    let previous_definitive = match (row.previous_id, row.previous_version) {
        (Some(id), Some(version)) => {
            let previous = tx
                .measurement_version(tenant, contract, work, id, version)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            Some(measurement_receipt(&previous)?)
        }
        (None, None) => None,
        _ => return Err(AuthError::unavailable()),
    };
    let history = tx
        .measurement_history(tenant, contract, work, id.as_uuid())
        .await?
        .into_iter()
        .map(|event| {
            Ok(MeasurementHistory {
                version: event.version,
                state: state(&event.state)?,
                reason: event.reason,
                recorded_at: event.recorded_at.to_rfc3339(),
            })
        })
        .collect::<Result<Vec<_>, AuthError>>()?;
    Ok(MeasurementDetail {
        summary: view_summary(&row)?,
        header: decode(&row.payload)?,
        current: row.is_current,
        has_calculation: row.calculation.is_some(),
        contract_version: row.contract_version,
        schedule_version: row.schedule_version,
        previous_definitive,
        history,
    })
}

#[derive(Clone, Copy)]
struct PreparedHeader {
    sequence: i64,
    contract_version: i64,
    schedule_version: i64,
    previous_id: Option<Uuid>,
    previous_version: Option<i64>,
}

async fn prepare_header(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: MeasurementScope,
    header: &HeaderInput,
    sequence: i64,
) -> Result<PreparedHeader, AuthError> {
    let contract = scope.contract_id.as_uuid();
    let work = scope.work_id.as_uuid();
    let financial = header.kind == MeasurementKind::Financial;
    let starts_on = header.starts_on.as_naive_date();
    let ends_on = header.ends_on.as_naive_date();
    validate_measurement_period(tx, tenant, scope, starts_on, ends_on, financial).await?;
    super::implantation::act_guard(tx, tenant, contract, Some(work), Some(starts_on)).await?;
    let order = window(tx, tenant, scope).await?;
    let schedule = tx
        .execution_schedule_approved(tenant, contract, ends_on)
        .await?
        .ok_or_else(|| invalid("O período precisa de um cronograma contratual aprovado."))?;
    let tail = tx
        .measurement_tail(tenant, contract, work, sequence)
        .await?
        .as_ref()
        .map(summary)
        .transpose()?;
    let has_zero = !financial
        && tx
            .measurement_competence_exists(
                tenant,
                contract,
                work,
                header.competence.first_day().as_naive_date(),
            )
            .await?;
    validate_new_period(
        header,
        tail.map(|p| PreviousPeriod {
            ends_on: p.ends_on,
            state: p.receipt.state,
            purpose: p.purpose,
        }),
        has_zero,
    )
    .map_err(header_error)?;
    for reference in &header.evidence {
        if !tx
            .measurement_evidence_day(
                tenant,
                contract,
                work,
                reference.diary_id.as_uuid(),
                reference.version,
            )
            .await?
            .is_some_and(|day| day >= starts_on && day <= ends_on)
        {
            return Err(invalid(
                "Selecione somente revisões confirmadas do diário desta obra e dentro do período.",
            ));
        }
    }
    let previous = tx
        .measurement_previous_definitive(tenant, contract, work, sequence)
        .await?;
    if header.physical_percent.is_some() {
        let prior = tx
            .measurement_last_physical_observation(tenant, contract, work, sequence)
            .await?
            .map(|raw| raw.parse().map_err(|_| AuthError::unavailable()))
            .transpose()?;
        // Nesta etapa a versão econômica vem da OS. O ato formal da #40
        // será a única fonte de uma nova base autorizada.
        validate_physical_progress(prior, header.physical_percent, None).map_err(header_error)?;
    }
    Ok(PreparedHeader {
        sequence,
        contract_version: order.contract_version,
        schedule_version: schedule.version,
        previous_id: previous.as_ref().map(|v| v.id),
        previous_version: previous.map(|v| v.version),
    })
}

#[derive(Clone, Copy)]
struct WriteTarget {
    tenant: Uuid,
    actor: Uuid,
    scope: MeasurementScope,
    id: EntityId,
    expected_version: i64,
    action: &'static str,
}

async fn write_header(
    tx: &mut AuthTransaction,
    target: WriteTarget,
    header: &HeaderInput,
    prepared: PreparedHeader,
    why: &str,
) -> Result<MeasurementReceipt, AuthError> {
    let payload = encode(header)?;
    let status = match header.kind {
        MeasurementKind::Financial => MeasurementState::Draft,
        MeasurementKind::NoProgress => MeasurementState::NoProgress,
    };
    let write = MeasurementVersionWrite {
        tenant: target.tenant,
        contract: target.scope.contract_id.as_uuid(),
        work: target.scope.work_id.as_uuid(),
        id: target.id.as_uuid(),
        sequence: prepared.sequence,
        expected_version: target.expected_version,
        contract_version: prepared.contract_version,
        schedule_version: prepared.schedule_version,
        starts_on: header.starts_on.as_naive_date(),
        ends_on: header.ends_on.as_naive_date(),
        competence: header.competence.first_day().as_naive_date(),
        kind: header.kind.as_str(),
        purpose: header.purpose.as_str(),
        state: status.as_str(),
        action: target.action,
        actor: target.actor,
        reason: why,
        previous_id: prepared.previous_id,
        previous_version: prepared.previous_version,
        payload: &payload,
        calculation: None,
    };
    if !tx.measurement_append(&write).await? {
        return Err(record_conflict());
    }
    Ok(MeasurementReceipt {
        scope: target.scope,
        id: target.id,
        sequence: prepared.sequence,
        version: target
            .expected_version
            .checked_add(1)
            .ok_or_else(record_conflict)?,
        state: status,
    })
}

async fn archive_draft(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
    actor: Uuid,
    why: &str,
    transfer: bool,
) -> Result<MeasurementReceipt, AuthError> {
    if !tx
        .measurement_append(&MeasurementVersionWrite::supersede(
            row, actor, why, transfer,
        ))
        .await?
    {
        return Err(record_conflict());
    }
    let mut receipt = measurement_receipt(row)?;
    receipt.version = receipt.version.checked_add(1).ok_or_else(record_conflict)?;
    receipt.state = MeasurementState::Superseded;
    Ok(receipt)
}

async fn writable_head(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    command: &MeasurementCommand,
) -> Result<StoredMeasurementVersion, AuthError> {
    let row = tx
        .measurement_current(
            a.tenant,
            command.scope.contract_id.as_uuid(),
            command.scope.work_id.as_uuid(),
            command.measurement_id.as_uuid(),
        )
        .await?
        .ok_or_else(record_denied)?;
    if row.version != command.expected_version {
        return Err(record_conflict());
    }
    if row.state != "draft" {
        return Err(invalid(
            "O registro não é mais um rascunho. Consulte a revisão preservada.",
        ));
    }
    Ok(row)
}

async fn lock_scope(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: MeasurementScope,
) -> Result<(), AuthError> {
    tx.measurement_chain_lock(tenant, scope.contract_id.as_uuid(), scope.work_id.as_uuid())
        .await?;
    Ok(())
}

impl AuthService {
    pub async fn measurement_page(
        &self,
        token: &str,
        query: MeasurementQuery,
    ) -> Result<MeasurementPage, AuthError> {
        self.measurement_page_with_context(token, None, query).await
    }

    pub async fn measurement_page_with_context(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        query: MeasurementQuery,
    ) -> Result<MeasurementPage, AuthError> {
        self.limit("measurement-read", token, 120, 60).await?;
        if (query.contract_id.is_some() && query.work_id.is_none())
            || (query.measurement_id.is_some() && query.contract_id.is_none())
            || query
                .version
                .is_some_and(|v| v <= 0 || query.measurement_id.is_none())
            || query
                .before
                .is_some_and(|v| v <= 0 || query.contract_id.is_none())
        {
            return Err(invalid("Selecione obra, contrato e revisão válidos."));
        }
        let (mut tx, a) = self.record_access(token, context).await?;
        let mut out = MeasurementPage {
            query,
            csrf: self.csrf(token),
            ..Default::default()
        };
        let Some(a) = a else {
            tx.commit().await?;
            return Ok(out);
        };
        let now = tx.now().await?;
        out.today = Some(today(now)?);
        let scopes = select_scopes(&mut tx, &a, now).await?;
        for item in &scopes {
            if !out
                .works
                .iter()
                .any(|candidate| candidate.id == item.scope.work_id)
            {
                out.works.push(MeasurementChoice {
                    id: item.scope.work_id,
                    name: item.work_name.clone(),
                });
            }
            if out.query.work_id == Some(item.scope.work_id) {
                out.contracts.push(MeasurementChoice {
                    id: item.scope.contract_id,
                    name: item.contract_name.clone(),
                });
            }
        }
        if let Some(work_id) = out.query.work_id
            && !out.works.iter().any(|v| v.id == work_id)
        {
            return Err(record_denied());
        }
        if let Some((work_id, contract_id)) = out.query.work_id.zip(out.query.contract_id) {
            let scope = MeasurementScope {
                work_id,
                contract_id,
            };
            if !scopes.iter().any(|item| item.scope == scope) {
                return Err(record_denied());
            }
            require_measurement_access(&a, scope, false, now)?;
            out.may_write = require_measurement_access(&a, scope, true, now).is_ok();
            let contract = contract_id.as_uuid();
            let work = work_id.as_uuid();
            let order = window(&mut tx, a.tenant, scope).await?;
            out.execution_start = Some(civil(order.starts_on)?);
            out.execution_end = tx
                .execution_window_end(a.tenant, contract, work)
                .await?
                .map(civil)
                .transpose()?;
            out.no_progress_end = out.execution_end;
            let through = today(now)?.as_naive_date().min(order.valid_to);
            if out
                .execution_end
                .is_some_and(|v| v.as_naive_date() < through)
                && tx
                    .execution_period_blocked(a.tenant, contract, work, through, through)
                    .await?
            {
                out.no_progress_end = Some(civil(through)?);
            }
            let instrument: Instrument = decode(
                &tx.commercial_version(
                    a.tenant,
                    CommercialKind::Contract,
                    contract,
                    contract,
                    order.contract_version,
                )
                .await?
                .ok_or_else(AuthError::unavailable)?
                .payload,
            )?;
            out.regime = Some(instrument.contract.draft().regime);
            let rows = tx
                .measurement_list(
                    a.tenant,
                    contract,
                    work,
                    out.query.before.unwrap_or(i64::MAX),
                    PAGE_SIZE + 1,
                )
                .await?;
            let more = rows.len() > PAGE_SIZE as usize;
            out.rows = rows
                .iter()
                .take(PAGE_SIZE as usize)
                .map(summary)
                .collect::<Result<Vec<_>, _>>()?;
            if more {
                out.next_before = out.rows.last().map(|r| r.receipt.sequence);
            }
            out.last_valid = tx
                .measurement_tail(a.tenant, contract, work, i64::MAX)
                .await?
                .as_ref()
                .map(summary)
                .transpose()?;
            out.open_draft = out
                .last_valid
                .as_ref()
                .is_some_and(|r| r.receipt.state == MeasurementState::Draft);
            out.last_definitive = tx
                .measurement_previous_definitive(a.tenant, contract, work, i64::MAX)
                .await?
                .as_ref()
                .map(view_summary)
                .transpose()?;
            out.implantation_opening =
                super::implantation::accepted_summary(&mut tx, a.tenant, contract, work)
                    .await?
                    .map(|(cutoff, source_system, base, adjustment)| {
                        canteiro_contracts::measurement_records::ImplantationOpening {
                            cutoff,
                            source_system,
                            base,
                            adjustment,
                        }
                    });
            if let Some(id) = out.query.measurement_id {
                out.detail = Some(
                    measurement_detail(&mut tx, a.tenant, scope, id, out.query.version).await?,
                );
            }
            if out.may_write {
                let period = out.detail.as_ref().map(|d| {
                    (
                        d.header.starts_on.as_naive_date(),
                        d.header.ends_on.as_naive_date(),
                    )
                });
                out.evidence = tx
                    .measurement_evidence_choices(a.tenant, contract, work, period)
                    .await?
                    .into_iter()
                    .map(|e| {
                        Ok(EvidenceChoice {
                            reference: DiaryEvidence {
                                diary_id: typed(e.diary_id)?,
                                version: e.version,
                            },
                            day: civil(e.record_day)?,
                        })
                    })
                    .collect::<Result<Vec<_>, AuthError>>()?;
                // Mantém no formulário uma prova válida já vinculada, ainda
                // que o diário tenha recebido outra confirmação depois.
                if let Some(detail) = &out.detail {
                    for previous in &detail.header.evidence {
                        if !out.evidence.iter().any(|e| e.reference == *previous) {
                            let day = tx
                                .measurement_evidence_day(
                                    a.tenant,
                                    contract,
                                    work,
                                    previous.diary_id.as_uuid(),
                                    previous.version,
                                )
                                .await?
                                .ok_or_else(AuthError::unavailable)?;
                            out.evidence.push(EvidenceChoice {
                                reference: *previous,
                                day: civil(day)?,
                            });
                        }
                    }
                }
                out.transfer_targets = scopes
                    .iter()
                    .filter(|c| {
                        c.scope != scope
                            && require_measurement_access(&a, c.scope, true, now).is_ok()
                    })
                    .cloned()
                    .collect();
            }
        }
        self.locked(&mut tx, token).await?;
        let last = tx.now().await?;
        if scopes
            .iter()
            .any(|c| require_measurement_access(&a, c.scope, false, last).is_err())
            || out
                .transfer_targets
                .iter()
                .any(|c| require_measurement_access(&a, c.scope, true, last).is_err())
        {
            return Err(record_denied());
        }
        if out.may_write
            && let Some((work_id, contract_id)) = out.query.work_id.zip(out.query.contract_id)
        {
            require_measurement_access(
                &a,
                MeasurementScope {
                    work_id,
                    contract_id,
                },
                true,
                last,
            )?;
        }
        out.context = Some(a.context);
        out.organization_name = a.organization_name;
        tx.commit().await?;
        Ok(out)
    }

    pub async fn measurement_execute(
        &self,
        token: &str,
        command: MeasurementCommand,
    ) -> Result<MeasurementReceipt, AuthError> {
        self.limit("measurement-write", token, 80, 60).await?;
        let key = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let scope = command.scope;
        let target = match &command.change {
            MeasurementChange::Transfer {
                target,
                new_measurement_id,
                ..
            } => {
                if *target == scope || *new_measurement_id == command.measurement_id {
                    return Err(invalid(
                        "Selecione outro vínculo de obra e contrato para o novo rascunho.",
                    ));
                }
                Some(*target)
            }
            _ => None,
        };
        let fingerprint = crypto::hash(
            "measurement-header-v1",
            &encode(&(
                scope,
                command.measurement_id,
                command.expected_version,
                why,
                &command.change,
            ))?,
        );
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        require_measurement_access(&a, scope, true, now)?;
        if let Some(target) = target {
            require_measurement_access(&a, target, true, now)?;
        }
        let mut locks = vec![scope];
        locks.extend(target);
        locks.sort();
        for locked_scope in locks {
            lock_scope(&mut tx, a.tenant, locked_scope).await?;
        }
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        require_measurement_access(&a, scope, true, now)?;
        if let Some(target) = target {
            require_measurement_access(&a, target, true, now)?;
        }
        if let Some(saved) = tx.measurement_operation(a.tenant, a.actor.id, key).await? {
            if saved.fingerprint != fingerprint {
                return Err(repeated_conflict());
            }
            let saved_scope = MeasurementScope {
                work_id: typed(saved.work_id)?,
                contract_id: typed(saved.contract_id)?,
            };
            if saved_scope != target.unwrap_or(scope) {
                return Err(repeated_conflict());
            }
            let result = tx
                .measurement_version(
                    a.tenant,
                    saved.contract_id,
                    saved.work_id,
                    saved.id,
                    saved.version,
                )
                .await?
                .ok_or_else(AuthError::unavailable)?;
            let result = measurement_receipt(&result)?;
            tx.commit().await?;
            return Ok(result);
        }
        let contract = scope.contract_id.as_uuid();
        let work = scope.work_id.as_uuid();
        let target_write = WriteTarget {
            tenant: a.tenant,
            actor: a.actor.id,
            scope,
            id: command.measurement_id,
            expected_version: command.expected_version,
            action: "create",
        };
        let (receipt, detail) = match &command.change {
            MeasurementChange::Create { header } => {
                if command.expected_version != 0 {
                    return Err(record_conflict());
                }
                let header = header.clone().validate().map_err(header_error)?;
                let sequence = tx
                    .measurement_next_sequence(a.tenant, contract, work)
                    .await?;
                let prepared = prepare_header(&mut tx, a.tenant, scope, &header, sequence).await?;
                (
                    write_header(&mut tx, target_write, &header, prepared, why).await?,
                    "medicao_aberta",
                )
            }
            MeasurementChange::Edit {
                header,
                confirm_clear,
            } => {
                let row = writable_head(&mut tx, &a, &command).await?;
                if row.calculation.is_some() && !confirm_clear {
                    return Err(invalid(
                        "Confirme a retirada do cálculo para alterar a capa e recalcular os valores.",
                    ));
                }
                let header = header.clone().validate().map_err(header_error)?;
                if header.kind != MeasurementKind::Financial {
                    return Err(invalid(
                        "O tipo da medição não pode ser trocado. Abra o registro correto após retirar o rascunho.",
                    ));
                }
                let prepared =
                    prepare_header(&mut tx, a.tenant, scope, &header, row.sequence).await?;
                let target_write = WriteTarget {
                    action: "edit",
                    ..target_write
                };
                (
                    write_header(&mut tx, target_write, &header, prepared, why).await?,
                    "capa_medicao_revisada",
                )
            }
            MeasurementChange::Transfer {
                target,
                new_measurement_id,
                confirm_clear,
            } => {
                let row = writable_head(&mut tx, &a, &command).await?;
                if !confirm_clear {
                    return Err(invalid(
                        "Confirme a abertura de um novo número e a retirada dos quantitativos e evidências do vínculo anterior.",
                    ));
                }
                let mut header: HeaderInput = decode(&row.payload)?;
                header.evidence.clear();
                header.physical_percent = None;
                let sequence = tx
                    .measurement_next_sequence(
                        a.tenant,
                        target.contract_id.as_uuid(),
                        target.work_id.as_uuid(),
                    )
                    .await?;
                let prepared =
                    prepare_header(&mut tx, a.tenant, *target, &header, sequence).await?;
                archive_draft(&mut tx, &row, a.actor.id, why, true).await?;
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    "rascunho_medicao_transferido",
                    Some(row.id),
                    why,
                )
                .await?;
                let target_write = WriteTarget {
                    scope: *target,
                    id: *new_measurement_id,
                    expected_version: 0,
                    action: "transfer_in",
                    ..target_write
                };
                (
                    write_header(&mut tx, target_write, &header, prepared, why).await?,
                    "medicao_recebeu_rascunho",
                )
            }
            MeasurementChange::Discard => {
                let row = writable_head(&mut tx, &a, &command).await?;
                (
                    archive_draft(&mut tx, &row, a.actor.id, why, false).await?,
                    "rascunho_medicao_retirado",
                )
            }
        };
        self.locked(&mut tx, token).await?;
        let last = tx.now().await?;
        require_measurement_access(&a, scope, true, last)?;
        if let Some(target) = target {
            require_measurement_access(&a, target, true, last)?;
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            detail,
            Some(receipt.id.as_uuid()),
            why,
        )
        .await?;
        if !tx
            .measurement_record_operation(&MeasurementOperationWrite {
                tenant: a.tenant,
                key,
                actor: a.actor.id,
                fingerprint: &fingerprint,
                contract: receipt.scope.contract_id.as_uuid(),
                work: receipt.scope.work_id.as_uuid(),
                id: receipt.id.as_uuid(),
                version: receipt.version,
            })
            .await?
        {
            return Err(repeated_conflict());
        }
        tx.commit().await?;
        Ok(receipt)
    }
}
