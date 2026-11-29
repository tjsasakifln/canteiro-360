//! O diário não autoriza execução, não mede serviços e não altera o contrato.
use super::{
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{access::AccessAction, reliability::ReliabilityScope, work_diary::*};
use canteiro_domain::{
    ActorId, CivilDate, EntityId,
    contracts::Contract,
    work_diary::{DiaryBody, DiaryPhoto, DiaryState, PhotoDetails, jpeg},
};
use canteiro_persistence::{
    commercial::CommercialKind,
    work_diary::{DiaryFilter, DiaryLookup, DiaryWrite, StoredDiaryVersion},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::str::FromStr;

const LIST_SIZE: usize = 50;

fn typed<T: FromStr>(value: Uuid) -> Result<T, AuthError> {
    value
        .to_string()
        .parse()
        .map_err(|_| AuthError::unavailable())
}

fn civil(value: NaiveDate) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable())
}

fn state(value: &str) -> Result<DiaryState, AuthError> {
    match value {
        "draft" => Ok(DiaryState::Draft),
        "confirmed" => Ok(DiaryState::Confirmed),
        _ => Err(AuthError::unavailable()),
    }
}

fn detail_error(error: canteiro_domain::work_diary::DiaryError) -> AuthError {
    invalid(error.to_string())
}

fn serialize<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}

fn deserialize<T: serde::de::DeserializeOwned>(value: &str) -> Result<T, AuthError> {
    serde_json::from_str(value).map_err(|_| AuthError::unavailable())
}

fn drafting(a: &RecordAccess, work: Uuid, now: DateTime<Utc>) -> bool {
    a.permits(work, AccessAction::RecordExecution, now)
        || a.permits(work, AccessAction::TechnicalAccept, now)
}

fn work_access(
    a: &RecordAccess,
    work: Uuid,
    action: AccessAction,
    now: DateTime<Utc>,
) -> Result<(), AuthError> {
    if !a
        .snapshot
        .scopes
        .iter()
        .any(|s| s.id == work && s.kind == "work")
    {
        return Err(record_denied());
    }
    a.require(work, action, now)
}

fn scoped_contracts(
    a: &RecordAccess,
    started: &[(Uuid, NaiveDate)],
    now: DateTime<Utc>,
) -> Vec<Uuid> {
    started
        .iter()
        .filter_map(|(contract, _)| {
            a.permits(*contract, AccessAction::View, now)
                .then_some(*contract)
        })
        .collect()
}

async fn started(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    work: Uuid,
    contract: Uuid,
    day: CivilDate,
) -> Result<(), AuthError> {
    if tx
        .work_diary_contracts_started(tenant, work)
        .await?
        .iter()
        .any(|(id, start)| *id == contract && *start <= day.as_naive_date())
    {
        Ok(())
    } else {
        Err(invalid(
            "Registre o diário a partir da ordem de início da obra e do contrato escolhidos.",
        ))
    }
}

async fn require_ordinary_entry(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    work: Uuid,
    contract: Uuid,
    day: CivilDate,
) -> Result<(), AuthError> {
    let date = day.as_naive_date();
    if tx
        .execution_period_blocked(tenant, contract, work, date, date)
        .await?
    {
        return Err(invalid(
            "A frente estava paralisada nesta data. Registre o que ocorreu em Paralisação e retomada, como ocorrência factual sem liberação financeira.",
        ));
    }
    Ok(())
}

fn receipt(row: &StoredDiaryVersion) -> Result<WorkDiaryReceipt, AuthError> {
    Ok(WorkDiaryReceipt {
        diary_id: typed(row.diary_id)?,
        work_id: typed(row.work_id)?,
        day: civil(row.record_day)?,
        revision: row.version,
        state: state(&row.state)?,
    })
}

fn require_day(day: CivilDate, now: DateTime<Utc>) -> Result<(), AuthError> {
    if day.as_naive_date()
        > now
            .with_timezone(&chrono_tz::America::Sao_Paulo)
            .date_naive()
    {
        return Err(invalid("Use a data civil de um fato que já ocorreu."));
    }
    Ok(())
}

impl AuthService {
    pub async fn work_diary_page(
        &self,
        token: &str,
        query: WorkDiaryQuery,
    ) -> Result<WorkDiaryPage, AuthError> {
        self.limit("work-diary-read", token, 120, 60).await?;
        if query.from.zip(query.to).is_some_and(|(from, to)| from > to)
            || query
                .revision
                .is_some_and(|version| version <= 0 || query.day.is_none())
            || query
                .history_before
                .is_some_and(|version| version <= 0 || query.day.is_none())
            || (query.work_id.is_none() && query.day.is_some())
        {
            return Err(invalid(
                "Confira as datas e a revisão que deseja consultar.",
            ));
        }
        let (mut tx, a) = self.record_access(token, None).await?;
        let mut out = WorkDiaryPage {
            query,
            csrf: self.csrf(token),
            ..Default::default()
        };
        let Some(a) = a else {
            tx.commit().await?;
            return Ok(out);
        };
        let now = tx.now().await?;
        let work_scopes: Vec<_> = a
            .snapshot
            .scopes
            .iter()
            .filter(|scope| scope.kind == "work" && a.permits(scope.id, AccessAction::View, now))
            .map(|scope| scope.id)
            .collect();
        out.works = tx
            .work_diary_works(a.tenant, &work_scopes)
            .await?
            .into_iter()
            .map(|(id, name)| {
                Ok(WorkDiaryChoice {
                    id: typed(id)?,
                    name,
                })
            })
            .collect::<Result<_, AuthError>>()?;
        if let Some(work_id) = out.query.work_id {
            let work = work_id.as_uuid();
            work_access(&a, work, AccessAction::View, now)?;
            out.work = Some(
                out.works
                    .iter()
                    .find(|row| row.id == work_id)
                    .ok_or_else(record_denied)?
                    .clone(),
            );
            let started = tx.work_diary_contracts_started(a.tenant, work).await?;
            let permitted = scoped_contracts(&a, &started, now);
            for id in &permitted {
                if let Some(scope) = a.snapshot.scopes.iter().find(|scope| scope.id == *id) {
                    out.contracts.push(WorkDiaryChoice {
                        id: typed(*id)?,
                        name: scope.name.clone(),
                    });
                }
            }
            let include_drafts = drafting(&a, work, now);
            out.may_edit = a.permits(work, AccessAction::RecordExecution, now);
            out.may_confirm = a.permits(work, AccessAction::TechnicalAccept, now);
            out.may_read_original = out.may_confirm;
            let rows = tx
                .work_diary_list(&DiaryFilter {
                    tenant: a.tenant,
                    work,
                    contracts: &permitted,
                    include_drafts,
                    from: out.query.from.map(CivilDate::as_naive_date),
                    to: out.query.to.map(CivilDate::as_naive_date),
                    before: out.query.before.map(CivilDate::as_naive_date),
                })
                .await?;
            let more = rows.len() > LIST_SIZE;
            for row in rows.into_iter().take(LIST_SIZE) {
                out.rows.push(WorkDiarySummary {
                    diary_id: typed(row.diary_id)?,
                    work_id: typed(row.work_id)?,
                    contract_id: typed(row.contract_id)?,
                    day: civil(row.record_day)?,
                    revision: row.version,
                    state: state(&row.state)?,
                });
            }
            if more {
                out.next_before = out.rows.last().map(|row| row.day);
            }
            if let Some(day) = out.query.day {
                if let Some(row) = tx
                    .work_diary_get(&DiaryLookup {
                        tenant: a.tenant,
                        work,
                        day: day.as_naive_date(),
                        contracts: &permitted,
                        include_drafts,
                        version: out.query.revision,
                    })
                    .await?
                {
                    let stored: DiaryBody = deserialize(&row.payload)?;
                    let history = tx
                        .work_diary_history(
                            a.tenant,
                            row.diary_id,
                            include_drafts,
                            out.query.history_before,
                        )
                        .await?;
                    let more_history = history.len() > LIST_SIZE;
                    let mut body = stored;
                    if !out.may_read_original {
                        for photo in &mut body.photos {
                            photo.coordinates = None;
                            photo.file_name.clear();
                            photo.sha256.clear();
                        }
                    }
                    let history = history
                        .into_iter()
                        .take(LIST_SIZE)
                        .map(|event| {
                            Ok(WorkDiaryHistory {
                                revision: event.version,
                                state: state(&event.state)?,
                                action: event.action,
                                actor: include_drafts
                                    .then(|| typed::<ActorId>(event.actor_id))
                                    .transpose()?,
                                reason: include_drafts.then_some(event.reason),
                                recorded_at: event.recorded_at.to_rfc3339(),
                            })
                        })
                        .collect::<Result<Vec<_>, AuthError>>()?;
                    let previous_history = if more_history {
                        history.last().map(|entry| entry.revision)
                    } else {
                        None
                    };
                    out.view = Some(WorkDiaryView {
                        reference: WorkDiarySummary {
                            diary_id: typed(row.diary_id)?,
                            work_id,
                            contract_id: typed(row.contract_id)?,
                            day,
                            revision: row.version,
                            state: state(&row.state)?,
                        },
                        body,
                        current: row.is_current
                            || (!include_drafts && out.query.revision.is_none()),
                        history,
                        previous_history,
                    });
                } else if out.query.revision.is_some() {
                    return Err(record_denied());
                }
            }
            self.locked(&mut tx, token).await?;
            let last = tx.now().await?;
            work_access(&a, work, AccessAction::View, last)?;
            if scoped_contracts(&a, &started, last) != permitted
                || drafting(&a, work, last) != include_drafts
                || a.permits(work, AccessAction::TechnicalAccept, last) != out.may_confirm
                || a.permits(work, AccessAction::RecordExecution, last) != out.may_edit
            {
                return Err(record_denied());
            }
        }
        self.locked(&mut tx, token).await?;
        let last = tx.now().await?;
        if out
            .works
            .iter()
            .any(|work| !a.permits(work.id.as_uuid(), AccessAction::View, last))
        {
            return Err(record_denied());
        }
        out.context = Some(a.context);
        out.organization_name = a.organization_name;
        tx.commit().await?;
        Ok(out)
    }

    pub async fn work_diary_execute(
        &self,
        token: &str,
        command: WorkDiaryCommand,
    ) -> Result<WorkDiaryReceipt, AuthError> {
        self.limit("work-diary-write", token, 80, 60).await?;
        let work = command.work_id.as_uuid();
        let contract = command.contract_id.as_uuid();
        let key = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let action = command.change.action();
        let permission = if matches!(command.change, WorkDiaryChange::Confirm) {
            AccessAction::TechnicalAccept
        } else {
            AccessAction::RecordExecution
        };
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        work_access(&a, work, permission, now)?;
        a.require(contract, AccessAction::View, now)?;
        require_day(command.day, now)?;
        let fingerprint = crypto::hash(
            "work-diary-v1",
            &serialize(&(
                work,
                contract,
                command.day,
                command.expected_version,
                why,
                &command.change,
            ))?,
        );
        if let Some(saved) = tx.work_diary_operation(a.tenant, a.actor.id, key).await? {
            if saved.fingerprint != fingerprint {
                return Err(repeated_conflict());
            }
            revalidate(self, &mut tx, token, &a, work, contract, permission).await?;
            let result = receipt(&saved)?;
            tx.commit().await?;
            return Ok(result);
        }
        started(&mut tx, a.tenant, work, contract, command.day).await?;
        require_ordinary_entry(&mut tx, a.tenant, work, contract, command.day).await?;
        let before = tx
            .work_diary_get(&DiaryLookup {
                tenant: a.tenant,
                work,
                day: command.day.as_naive_date(),
                contracts: &[contract],
                include_drafts: true,
                version: None,
            })
            .await?;
        if command.expected_version < 0
            || before.as_ref().map_or(0, |row| row.version) != command.expected_version
        {
            return Err(record_conflict());
        }
        let next_state = action
            .resulting_state(before.as_ref().map(|row| state(&row.state)).transpose()?)
            .map_err(detail_error)?;
        let mut body: DiaryBody = before
            .as_ref()
            .map(|row| deserialize(&row.payload))
            .transpose()?
            .unwrap_or_default();
        match command.change {
            WorkDiaryChange::Create { input } | WorkDiaryChange::Save { input } => {
                body.input = input.validated().map_err(detail_error)?;
            }
            WorkDiaryChange::Attach {
                document_id,
                document_version,
                details,
            } => {
                let details = details.validated().map_err(detail_error)?;
                require_day(details.captured_on, now)?;
                verify_photo_subject(
                    &mut tx,
                    a.tenant,
                    command.work_id,
                    command.contract_id,
                    &details,
                )
                .await?;
                let row = tx
                    .document_version(a.tenant, document_id.as_uuid(), document_version.get())
                    .await?
                    .filter(|row| {
                        row.scope_id == work
                            && row.created_by == a.actor.id
                            && row.category == "field_photo"
                    })
                    .ok_or_else(record_denied)?;
                let coordinates = match row.content_type.as_str() {
                    "image/jpeg" => jpeg::photo_coordinates(&row.content)
                        .map_err(|_| AuthError::unavailable())?,
                    "image/png" => None,
                    _ => return Err(record_denied()),
                };
                body.attach(DiaryPhoto {
                    document_id,
                    document_version,
                    file_name: row.file_name,
                    sha256: row.sha256,
                    details,
                    coordinates,
                })
                .map_err(detail_error)?;
            }
            WorkDiaryChange::Detach { document_id } => {
                body.detach(document_id).map_err(detail_error)?
            }
            WorkDiaryChange::Confirm => body.input.ready_to_confirm().map_err(detail_error)?,
            WorkDiaryChange::Revise => {}
        }
        let diary = before
            .as_ref()
            .map_or_else(Uuid::new_v4, |row| row.diary_id);
        let payload = serialize(&body)?;
        revalidate(self, &mut tx, token, &a, work, contract, permission).await?;
        if !tx
            .work_diary_write(&DiaryWrite {
                tenant: a.tenant,
                work,
                contract,
                diary,
                day: command.day.as_naive_date(),
                expected: command.expected_version,
                actor: a.actor.id,
                operation_key: key,
                fingerprint: &fingerprint,
                reason: why,
                action: action.as_str(),
                state: next_state.as_str(),
                payload: &payload,
            })
            .await?
        {
            return Err(if command.expected_version == 0 {
                AuthError::new(
                    AuthErrorKind::Conflict,
                    "work_day_conflict",
                    "Já existe um registro para esta obra e dia. Use o diário existente ou peça acesso ao responsável. Nenhum vínculo foi alterado.",
                )
            } else {
                record_conflict()
            });
        }
        revalidate(self, &mut tx, token, &a, work, contract, permission).await?;
        tx.commit().await?;
        Ok(WorkDiaryReceipt {
            diary_id: typed(diary)?,
            work_id: command.work_id,
            day: command.day,
            revision: command
                .expected_version
                .checked_add(1)
                .ok_or_else(record_conflict)?,
            state: next_state,
        })
    }

    /// Autoriza o destino antes de receber/decodificar os bytes do multipart.
    pub async fn work_diary_photo_preflight(
        &self,
        token: &str,
        context: &ReliabilityScope,
        target: WorkDiaryPhotoTarget,
        operation_key: &str,
    ) -> Result<(), AuthError> {
        self.limit("work-diary-photo-upload", token, 30, 60).await?;
        let key = operation_id(operation_key)?;
        let (mut tx, a) = self.record_access(token, Some(context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let work = target.work_id.as_uuid();
        let contract = target.contract_id.as_uuid();
        let now = tx.now().await?;
        work_access(&a, work, AccessAction::RecordExecution, now)?;
        a.require(contract, AccessAction::View, now)?;
        if let Some(prior) = tx.work_diary_operation(a.tenant, a.actor.id, key).await? {
            if (prior.work_id, prior.contract_id, prior.record_day)
                != (work, contract, target.day.as_naive_date())
            {
                return Err(repeated_conflict());
            }
            // O envio anterior pode já ter gravado o vínculo. O serviço de
            // documentos e o comando final ainda comparam suas impressões.
        } else {
            require_ordinary_entry(&mut tx, a.tenant, work, contract, target.day).await?;
            let row = tx
                .work_diary_get(&DiaryLookup {
                    tenant: a.tenant,
                    work,
                    day: target.day.as_naive_date(),
                    contracts: &[contract],
                    include_drafts: true,
                    version: None,
                })
                .await?
                .ok_or_else(record_denied)?;
            if row.state != "draft" || row.version != target.expected_version {
                return Err(record_conflict());
            }
        }
        revalidate(
            self,
            &mut tx,
            token,
            &a,
            work,
            contract,
            AccessAction::RecordExecution,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn work_diary_photo_file(
        &self,
        token: &str,
        reference: WorkDiaryPhotoReference,
    ) -> Result<WorkDiaryPhotoFile, AuthError> {
        self.limit("work-diary-photo-read", token, 90, 60).await?;
        let work = reference.work_id.as_uuid();
        let (mut tx, a) = self.record_access(token, None).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        let action = if reference.original {
            AccessAction::TechnicalAccept
        } else {
            AccessAction::View
        };
        work_access(&a, work, action, now)?;
        let started = tx.work_diary_contracts_started(a.tenant, work).await?;
        let permitted = scoped_contracts(&a, &started, now);
        let include_drafts = drafting(&a, work, now);
        let row = tx
            .work_diary_get(&DiaryLookup {
                tenant: a.tenant,
                work,
                day: reference.day.as_naive_date(),
                contracts: &permitted,
                include_drafts,
                version: Some(reference.revision),
            })
            .await?
            .ok_or_else(record_denied)?;
        let document = reference.document_id.as_uuid();
        let (version, sha256) = tx
            .work_diary_photo_linked(a.tenant, row.diary_id, row.version, document)
            .await?
            .ok_or_else(record_denied)?;
        let original = tx
            .document_version(a.tenant, document, version)
            .await?
            .filter(|document| {
                document.scope_id == work
                    && document.category == "field_photo"
                    && document.sha256 == sha256
            })
            .ok_or_else(record_denied)?;
        let (bytes, content_type) = match (original.content_type.as_str(), reference.original) {
            ("image/jpeg", false) => (
                jpeg::without_metadata(&original.content).map_err(|_| AuthError::unavailable())?,
                "image/jpeg",
            ),
            ("image/jpeg", true) => (original.content, "image/jpeg"),
            ("image/png", _) => (original.content, "image/png"),
            _ => return Err(record_denied()),
        };
        let required = if row.state == "draft" && action == AccessAction::View {
            if a.permits(work, AccessAction::RecordExecution, now) {
                AccessAction::RecordExecution
            } else {
                AccessAction::TechnicalAccept
            }
        } else {
            action
        };
        revalidate(self, &mut tx, token, &a, work, row.contract_id, required).await?;
        tx.commit().await?;
        Ok(WorkDiaryPhotoFile {
            bytes,
            content_type,
        })
    }
}

async fn revalidate(
    service: &AuthService,
    tx: &mut AuthTransaction,
    token: &str,
    a: &RecordAccess,
    work: Uuid,
    contract: Uuid,
    permission: AccessAction,
) -> Result<(), AuthError> {
    service.locked(tx, token).await?;
    let now = tx.now().await?;
    work_access(a, work, permission, now)?;
    a.require(contract, AccessAction::View, now)
}

async fn verify_photo_subject(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    work: EntityId,
    contract: EntityId,
    details: &PhotoDetails,
) -> Result<(), AuthError> {
    if details.group.is_empty() && details.service_id.is_empty() {
        return Ok(());
    }
    #[derive(Deserialize)]
    struct Instrument {
        contract: Contract,
    }
    let row = tx
        .commercial_current(
            tenant,
            CommercialKind::Contract,
            contract.as_uuid(),
            contract.as_uuid(),
            false,
        )
        .await?
        .ok_or_else(record_denied)?;
    let stored: Instrument = deserialize(&row.payload)?;
    if stored.contract.works().get(&work).is_some_and(|scope| {
        scope.services().iter().any(|service| {
            (details.group.is_empty() || details.group == service.title)
                && (details.service_id.is_empty() || details.service_id == service.budget_line_id)
        })
    }) {
        Ok(())
    } else {
        Err(invalid(
            "O grupo e o serviço da foto precisam pertencer à referência contratada desta obra.",
        ))
    }
}
