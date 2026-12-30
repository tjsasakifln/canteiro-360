//! A autorização e a prova documental são reavaliadas no servidor. PA-01/PA-02.
use super::{
    access::zero,
    contract_start::today,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{execution_pause::*, reliability::ReliabilityScope};
use canteiro_domain::{
    ActorId, CivilDate, EntityId,
    access::AccessAction,
    calendar::execution_end,
    contracts::Contract,
    execution_pause::{
        AdjustedSchedule, AdjustmentMemory, ExecutionPause, PauseAdjustment, PauseError,
        PauseEvidence, PauseOrder, PauseProjection, ResumeOrder, project_pauses,
    },
};
use canteiro_persistence::{
    commercial::CommercialKind,
    execution_pause::{
        PauseEventWrite, PauseFactWrite, StoredExecutionPause, StoredPauseDoc, StoredPausePhoto,
        StoredPauseWindow,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use time::Date;

#[derive(Deserialize)]
struct InstrumentPayload {
    contract: Contract,
}

struct PausedContract {
    row: StoredPauseWindow,
    works: Vec<Uuid>,
    starts: CivilDate,
    original_end: CivilDate,
    valid_to: CivilDate,
    /// Dias de execução já acrescidos por aditivo, por obra.
    amended_days: Vec<(Uuid, u32)>,
}

impl PausedContract {
    /// Término da ordem de início com os aditivos, antes das pausas. Uma ordem
    /// de alcance integral usa a obra com o término mais distante.
    fn base_end(&self, work: Option<EntityId>) -> Result<CivilDate, AuthError> {
        let days = self
            .amended_days
            .iter()
            .filter(|(id, _)| work.is_none_or(|w| w.as_uuid() == *id))
            .map(|(_, days)| *days)
            .max()
            .unwrap_or(0);
        execution_end(self.original_end, days).map_err(|e| pause_error(e.into()))
    }

    fn projection(
        &self,
        ledger: &[ExecutionPause],
        work: Option<EntityId>,
        day: CivilDate,
    ) -> Result<PauseProjection, AuthError> {
        project_pauses(ledger, work, self.base_end(work)?, self.valid_to, day).map_err(pause_error)
    }
}

fn raw<T: DeserializeOwned>(value: &str) -> Result<T, AuthError> {
    serde_json::from_str(value).map_err(|_| AuthError::unavailable())
}
fn text<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn entity(id: Uuid) -> Result<EntityId, AuthError> {
    EntityId::try_from(id).map_err(|_| AuthError::unavailable())
}
fn actor(id: Uuid) -> Result<ActorId, AuthError> {
    ActorId::try_from(id).map_err(|_| AuthError::unavailable())
}
fn date(value: Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable())
}
fn pause_error(value: PauseError) -> AuthError {
    invalid(value.to_string())
}

async fn contract(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    scope: Uuid,
) -> Result<PausedContract, AuthError> {
    let row = tx
        .execution_pause_window(a.tenant, scope)
        .await?
        .ok_or_else(record_denied)?;
    let instrument: InstrumentPayload = raw(&row.instrument)?;
    if instrument.contract.tenant().as_uuid() != a.tenant
        || instrument.contract.id().as_uuid() != scope
    {
        return Err(AuthError::unavailable());
    }
    let works = tx.execution_pause_works(a.tenant, scope).await?;
    if works.is_empty() {
        return Err(record_denied());
    }
    let amended_days = tx
        .amendment_days(a.tenant, scope)
        .await?
        .into_iter()
        .map(|(id, days)| {
            Ok((
                id,
                u32::try_from(days).map_err(|_| AuthError::unavailable())?,
            ))
        })
        .collect::<Result<_, AuthError>>()?;
    let current = super::formal_amendments::amended_contract(tx, instrument.contract).await?;
    Ok(PausedContract {
        amended_days,
        starts: date(row.starts_on)?,
        original_end: date(row.ends_on)?,
        valid_to: current.draft().dates.valid_to,
        row,
        works,
    })
}

fn permitted_work(a: &RecordAccess, work: Uuid, now: OffsetDateTime) -> bool {
    a.snapshot
        .scopes
        .iter()
        .any(|s| s.kind == "work" && s.id == work)
        && a.permits(work, AccessAction::View, now)
}
fn require_target(
    a: &RecordAccess,
    scope: Uuid,
    works: &[Uuid],
    work: Option<EntityId>,
    action: AccessAction,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    if !a
        .snapshot
        .scopes
        .iter()
        .any(|s| s.kind == "contract" && s.id == scope)
    {
        return Err(record_denied());
    }
    if action == AccessAction::RecordExecution {
        a.require(scope, AccessAction::View, now)?;
        let work = work.ok_or_else(record_denied)?.as_uuid();
        if !works.contains(&work) || !permitted_work(a, work, now) {
            return Err(record_denied());
        }
        a.require(work, action, now)?;
    } else {
        a.require(scope, action, now)?;
        if let Some(work) = work {
            if !works.contains(&work.as_uuid()) || !permitted_work(a, work.as_uuid(), now) {
                return Err(record_denied());
            }
        } else if !works.iter().all(|w| permitted_work(a, *w, now)) {
            return Err(record_denied());
        }
    }
    Ok(())
}

fn responsible_for(
    a: &RecordAccess,
    scope: Uuid,
    works: &[Uuid],
    user: Uuid,
    at: OffsetDateTime,
) -> bool {
    a.snapshot
        .permits(user, scope, AccessAction::View, zero(), at)
        && works
            .iter()
            .all(|w| a.snapshot.permits(user, *w, AccessAction::View, zero(), at))
        && (a
            .snapshot
            .permits(user, scope, AccessAction::EditContractRecord, zero(), at)
            || works.iter().all(|w| {
                a.snapshot
                    .permits(user, *w, AccessAction::RecordExecution, zero(), at)
            }))
}
async fn require_responsible(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    scope: Uuid,
    works: &[Uuid],
    user: ActorId,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    if !responsible_for(a, scope, works, user.as_uuid(), now)
        || !tx
            .org_member(a.tenant, user.as_uuid())
            .await?
            .is_some_and(|m| m.effective)
    {
        return Err(invalid(
            "Selecione um responsável ativo e autorizado para a execução desse escopo.",
        ));
    }
    Ok(())
}

fn document(row: StoredPauseDoc) -> Result<PauseChoiceDocument, AuthError> {
    Ok(PauseChoiceDocument {
        scope: entity(row.scope)?,
        evidence: PauseEvidence {
            document: entity(row.id)?,
            version: row.version,
            label: row.label,
            sha256: row.sha256,
            captured_on: None,
            diary: None,
            diary_version: None,
        },
    })
}
fn photo(row: StoredPausePhoto) -> Result<PauseChoiceDocument, AuthError> {
    Ok(PauseChoiceDocument {
        scope: entity(row.scope)?,
        evidence: PauseEvidence {
            document: entity(row.id)?,
            version: row.version,
            label: row.label,
            sha256: row.sha256,
            captured_on: Some(date(row.captured_on)?),
            diary: Some(entity(row.diary)?),
            diary_version: Some(row.diary_version),
        },
    })
}
async fn proof(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    r: PauseDocumentRef,
) -> Result<PauseEvidence, AuthError> {
    let row = tx
        .execution_pause_docs(tenant, &[scope], Some((r.document.as_uuid(), r.version)))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| invalid("Selecione uma versão de PDF conferida, no escopo indicado."))?;
    Ok(document(row)?.evidence)
}
fn distinct_docs(a: &PauseEvidence, b: &PauseEvidence) -> Result<(), AuthError> {
    if a.document == b.document || a.sha256 == b.sha256 {
        return Err(invalid(
            "A ordem, o comprovante de comunicação e o ajuste não podem reaproveitar o mesmo arquivo para atos distintos.",
        ));
    }
    Ok(())
}
struct PhotosAt {
    record_on: CivilDate,
    no_earlier_than: Option<CivilDate>,
    required: bool,
}
async fn photos(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    works: &[Uuid],
    refs: &[PauseDocumentRef],
    date_rule: PhotosAt,
) -> Result<Vec<PauseEvidence>, AuthError> {
    if refs.len() > 12 || (date_rule.required && refs.is_empty()) {
        return Err(invalid(
            "Vincule de uma a doze fotos históricas da frente no Diário confirmado.",
        ));
    }
    let mut out = Vec::<PauseEvidence>::with_capacity(refs.len());
    for r in refs {
        let row = tx
            .execution_pause_photos(
                tenant,
                contract,
                works,
                Some((r.document.as_uuid(), r.version)),
            )
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| {
                invalid("Use somente fotos do Diário confirmado deste contrato e desta frente.")
            })?;
        let p = photo(row)?.evidence;
        let on = p.captured_on.ok_or_else(AuthError::unavailable)?;
        if on > date_rule.record_on || date_rule.no_earlier_than.is_some_and(|limit| on < limit) {
            return Err(invalid(
                "A data da foto não corresponde ao momento documentado. Foto posterior não comprova a situação histórica da pausa.",
            ));
        }
        if out
            .iter()
            .any(|item| item.document == p.document || item.sha256 == p.sha256)
        {
            return Err(invalid("Cada foto deve ser informada uma única vez."));
        }
        out.push(p);
    }
    Ok(out)
}
fn decode_entry(row: StoredExecutionPause) -> Result<PauseEntry, AuthError> {
    let record: ExecutionPause = raw(&row.payload)?;
    if record.id.as_uuid() != row.pause_id || record.work.map(EntityId::as_uuid) != row.work_id {
        return Err(AuthError::unavailable());
    }
    Ok(PauseEntry {
        version: row.version,
        action: row.action,
        recorded_at: row.recorded_at.to_rfc3339(),
        record,
    })
}
async fn load_ledger(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    scope: Uuid,
) -> Result<Vec<PauseEntry>, AuthError> {
    tx.execution_pause_latest(a.tenant, scope)
        .await?
        .into_iter()
        .map(decode_entry)
        .collect()
}

struct CommandAccess<'a> {
    a: &'a RecordAccess,
    scope: Uuid,
    c: &'a PausedContract,
    work: Option<EntityId>,
    action: AccessAction,
}
impl CommandAccess<'_> {
    fn check(&self, now: OffsetDateTime) -> Result<(), AuthError> {
        require_target(
            self.a,
            self.scope,
            &self.c.works,
            self.work,
            self.action,
            now,
        )
    }
    fn affected(&self) -> Vec<Uuid> {
        self.work
            .map_or_else(|| self.c.works.clone(), |w| vec![w.as_uuid()])
    }
}

impl AuthService {
    pub async fn execution_pause_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
        history: Option<EntityId>,
    ) -> Result<PausePage, AuthError> {
        self.limit("execution-pause-read", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let now = tx.now().await?;
        let day = today(now)?;
        let mut page = PausePage {
            context: None,
            csrf: self.csrf(token),
            organization_name: String::new(),
            today: day,
            contracts: Vec::new(),
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() || history.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        let contracts: Vec<Uuid> = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "contract" && a.permits(s.id, AccessAction::View, now))
            .map(|s| s.id)
            .collect();
        for id in tx
            .execution_pause_started_contracts(a.tenant, &contracts)
            .await?
        {
            let scope = a
                .snapshot
                .scopes
                .iter()
                .find(|s| s.id == id)
                .ok_or_else(record_denied)?;
            page.contracts.push(PauseChoice {
                id: entity(id)?,
                label: scope.name.clone(),
            });
        }
        if let Some(id) = selected {
            let scope = id.as_uuid();
            if !contracts.contains(&scope) {
                return Err(record_denied());
            }
            let title = a
                .snapshot
                .scopes
                .iter()
                .find(|s| s.id == scope)
                .ok_or_else(record_denied)?
                .name
                .clone();
            let c = contract(&mut tx, &a, scope).await?;
            let allowed: Vec<Uuid> = c
                .works
                .iter()
                .copied()
                .filter(|w| permitted_work(&a, *w, now))
                .collect();
            if allowed.is_empty() {
                return Err(record_denied());
            }
            let complete = allowed.len() == c.works.len();
            let mut entries = load_ledger(&mut tx, &a, scope).await?;
            let ledger: Vec<_> = entries.iter().map(|e| e.record.clone()).collect();
            let contract_projection = c.projection(&ledger, None, day)?;
            let mut works = Vec::new();
            for w in &allowed {
                let entry = a
                    .snapshot
                    .scopes
                    .iter()
                    .find(|s| s.id == *w)
                    .ok_or_else(record_denied)?;
                let id = entity(*w)?;
                works.push(PauseWork {
                    id,
                    title: entry.name.clone(),
                    projection: c.projection(&ledger, Some(id), day)?,
                    can_record: a.permits(*w, AccessAction::RecordExecution, now),
                });
            }
            entries.retain(|e| {
                e.record
                    .work
                    .map_or(complete, |w| allowed.contains(&w.as_uuid()))
            });
            entries.sort_by_key(|e| (std::cmp::Reverse(e.record.pause.on), e.record.id));
            let history = if let Some(history) = history {
                if !entries.iter().any(|e| e.record.id == history) {
                    return Err(record_denied());
                }
                tx.execution_pause_history(a.tenant, scope, history.as_uuid())
                    .await?
                    .into_iter()
                    .map(decode_entry)
                    .collect::<Result<_, _>>()?
            } else {
                vec![]
            };
            let can_order = a.permits(scope, AccessAction::ApproveChange, now);
            let can_edit = a.permits(scope, AccessAction::EditContractRecord, now);
            let mut proof_scopes = allowed.clone();
            proof_scopes.push(scope);
            let mut documents = Vec::new();
            let mut pictures = Vec::new();
            let mut members = Vec::new();
            let mut schedules = Vec::new();
            if can_order || can_edit {
                documents = tx
                    .execution_pause_docs(a.tenant, &proof_scopes, None)
                    .await?
                    .into_iter()
                    .map(document)
                    .collect::<Result<_, _>>()?;
                if can_order {
                    pictures = tx
                        .execution_pause_photos(a.tenant, scope, &allowed, None)
                        .await?
                        .into_iter()
                        .map(photo)
                        .collect::<Result<_, _>>()?;
                    for m in tx.org_members(a.tenant, "", 500, 0).await? {
                        if m.effective
                            && allowed
                                .iter()
                                .any(|w| responsible_for(&a, scope, &[*w], m.user_id, now))
                        {
                            members.push(PauseChoice {
                                id: entity(m.user_id)?,
                                label: m.email,
                            });
                        }
                    }
                }
                if complete {
                    for r in tx.execution_schedule_revisions(a.tenant, scope).await? {
                        if r.approved_at.is_some()
                            && r.version > c.row.schedule_version
                            && let Some(s) = tx
                                .execution_schedule(a.tenant, scope, Some(r.version))
                                .await?
                        {
                            schedules.push(PauseChoiceSchedule {
                                version: r.version,
                                ends_on: date(s.ends_on)?,
                            });
                        }
                    }
                }
            }
            let mut facts = Vec::new();
            for f in tx.execution_pause_facts(a.tenant, scope, &allowed).await? {
                facts.push(IrregularView {
                    work_id: entity(f.work_id)?,
                    pause_id: entity(f.pause_id)?,
                    on: date(f.happened_on)?,
                    description: f.description,
                });
            }
            self.locked(&mut tx, token).await?;
            let final_now = tx.now().await?;
            if !a.permits(scope, AccessAction::View, final_now)
                || !allowed.iter().all(|w| permitted_work(&a, *w, final_now))
                || (can_order && !a.permits(scope, AccessAction::ApproveChange, final_now))
                || (can_edit && !a.permits(scope, AccessAction::EditContractRecord, final_now))
            {
                return Err(record_denied());
            }
            page.detail = Some(PauseDetail {
                contract_id: id,
                contract_version: c.row.contract_version,
                title,
                starts_on: c.starts,
                contract_projection,
                works,
                documents,
                photos: pictures,
                members,
                entries,
                history,
                facts,
                schedules,
                can_order,
                can_edit,
                can_order_all: can_order && complete,
                viewer: actor(a.actor.id)?,
            });
        } else if history.is_some() {
            return Err(record_denied());
        }
        page.context = Some(a.context);
        page.organization_name = a.organization_name;
        tx.commit().await?;
        Ok(page)
    }

    pub async fn execution_pause_execute(
        &self,
        token: &str,
        cmd: ExecutionPauseCommand,
    ) -> Result<PauseReply, AuthError> {
        self.limit("execution-pause-write", token, 30, 60).await?;
        let scope = cmd.contract_id.as_uuid();
        let key = operation_id(&cmd.operation_key)?;
        let fingerprint = crypto::hash("execution-pause-v1", &text(&cmd)?);
        let (mut tx, area) = self.record_access(token, Some(&cmd.context)).await?;
        let a = area.ok_or_else(record_denied)?;
        a.require(scope, AccessAction::View, tx.now().await?)?;
        let c = contract(&mut tx, &a, scope).await?;
        let who = actor(a.actor.id)?;
        let now = tx.now().await?;
        let day = today(now)?;
        let changing = &cmd.change;
        let entries = load_ledger(&mut tx, &a, scope).await?;
        let ledger: Vec<_> = entries.iter().map(|e| e.record.clone()).collect();
        let selected = if let Some((pause_id, _)) = changing.prior() {
            Some(
                entries
                    .iter()
                    .find(|e| e.record.id == pause_id)
                    .ok_or_else(record_denied)?,
            )
        } else {
            None
        };
        let work = match changing {
            PauseChange::Pause { work_id, .. } => *work_id,
            PauseChange::RecordIrregular { work_id, .. } => Some(*work_id),
            _ => selected.and_then(|e| e.record.work),
        };
        let action = match changing {
            PauseChange::Pause { .. }
            | PauseChange::Resume { .. }
            | PauseChange::Approve { .. } => AccessAction::ApproveChange,
            PauseChange::RecordIrregular { .. } => AccessAction::RecordExecution,
            _ => AccessAction::EditContractRecord,
        };
        let guard = CommandAccess {
            a: &a,
            scope,
            c: &c,
            work,
            action,
        };
        guard.check(now)?;
        let irregular = matches!(changing, PauseChange::RecordIrregular { .. });
        if let Some(saved) = tx.execution_pause_replay(a.tenant, scope, key).await? {
            if irregular || saved.actor_id != a.actor.id || saved.fingerprint != fingerprint {
                return Err(repeated_conflict());
            }
            self.locked(&mut tx, token).await?;
            guard.check(tx.now().await?)?;
            tx.commit().await?;
            return Ok(PauseReply {
                id: entity(saved.pause_id)?,
                version: saved.version,
                repeated: true,
                irregular: false,
            });
        }
        if let Some(saved) = tx.execution_pause_fact_replay(a.tenant, scope, key).await? {
            if !irregular || saved.actor_id != a.actor.id || saved.fingerprint != fingerprint {
                return Err(repeated_conflict());
            }
            self.locked(&mut tx, token).await?;
            guard.check(tx.now().await?)?;
            tx.commit().await?;
            return Ok(PauseReply {
                id: entity(saved.pause_id)?,
                version: saved.pause_version,
                repeated: true,
                irregular: true,
            });
        }
        if cmd.expected_contract_version != c.row.contract_version {
            return Err(record_conflict());
        }
        if let Some((_, expected)) = changing.prior()
            && selected.is_none_or(|e| e.version != expected)
        {
            return Err(record_conflict());
        }
        let affected = guard.affected();
        if let PauseChange::RecordIrregular {
            work_id,
            on,
            description,
        } = changing
        {
            let description = description.trim();
            if !(2..=1500).contains(&description.chars().count())
                || description.chars().any(char::is_control)
                || *on > day
                || *on < c.starts
            {
                return Err(invalid(
                    "Informe uma data ocorrida e descreva o fato sem quebras de linha, em até 1500 caracteres.",
                ));
            }
            let entry = entries
                .iter()
                .find(|e| e.record.applies_to(Some(*work_id)) && e.record.contains(*on))
                .ok_or_else(|| {
                    invalid("A data não faz parte de uma paralisação da frente selecionada.")
                })?;
            self.locked(&mut tx, token).await?;
            guard.check(tx.now().await?)?;
            tx.execution_pause_write_fact(PauseFactWrite {
                tenant: a.tenant,
                contract: scope,
                work: work_id.as_uuid(),
                pause: entry.record.id.as_uuid(),
                pause_version: entry.version,
                happened_on: on.as_naive_date(),
                actor: a.actor.id,
                key,
                fingerprint: &fingerprint,
                description,
            })
            .await?;
            tx.org_audit(
                a.tenant,
                a.actor.id,
                "paused_execution_reported",
                Some(entry.record.id.as_uuid()),
                "Ocorrência factual registrada sem autorização de execução, medição ou cobrança.",
            )
            .await?;
            tx.commit().await?;
            return Ok(PauseReply {
                id: entry.record.id,
                version: entry.version,
                repeated: false,
                irregular: true,
            });
        }
        let choose = || selected.ok_or_else(record_denied);
        let (next, version, step) = match changing {
            PauseChange::Pause {
                work_id,
                on,
                estimated_restart,
                responsible,
                physical_percent,
                reason: why,
                instrument,
                communication,
                photos: refs,
            } => {
                require_responsible(&mut tx, &a, scope, &affected, *responsible, now).await?;
                let formal = c.projection(&ledger, work, *on)?.formal_end;
                let instrument = proof(&mut tx, a.tenant, scope, *instrument).await?;
                let communication = proof(&mut tx, a.tenant, scope, *communication).await?;
                distinct_docs(&instrument, &communication)?;
                let photos = photos(
                    &mut tx,
                    a.tenant,
                    scope,
                    &affected,
                    refs,
                    PhotosAt {
                        record_on: *on,
                        no_earlier_than: None,
                        required: true,
                    },
                )
                .await?;
                let next = ExecutionPause {
                    id: entity(Uuid::new_v4())?,
                    work: *work_id,
                    pause: PauseOrder {
                        on: *on,
                        estimated_restart: *estimated_restart,
                        reason: reason(why)?.into(),
                        physical_percent: *physical_percent,
                        responsible: *responsible,
                        authorized_by: who,
                        instrument,
                        communication,
                        photos,
                    },
                    resume: None,
                    adjustment: None,
                };
                next.check_new(c.starts, formal, c.valid_to, &ledger)
                    .map_err(pause_error)?;
                (next, 1, "pause")
            }
            PauseChange::Resume {
                on,
                responsible,
                reason: why,
                instrument,
                communication,
                photos: refs,
                ..
            } => {
                let current = choose()?;
                require_responsible(&mut tx, &a, scope, &affected, *responsible, now).await?;
                let instrument = proof(&mut tx, a.tenant, scope, *instrument).await?;
                let communication = proof(&mut tx, a.tenant, scope, *communication).await?;
                distinct_docs(&instrument, &communication)?;
                distinct_docs(&instrument, &current.record.pause.instrument)?;
                let photos = photos(
                    &mut tx,
                    a.tenant,
                    scope,
                    &affected,
                    refs,
                    PhotosAt {
                        record_on: *on,
                        no_earlier_than: Some(current.record.pause.on),
                        required: false,
                    },
                )
                .await?;
                let next = current
                    .record
                    .with_resume(ResumeOrder {
                        on: *on,
                        reason: reason(why)?.into(),
                        responsible: *responsible,
                        authorized_by: who,
                        instrument,
                        communication,
                        photos,
                    })
                    .map_err(pause_error)?;
                let revised: Vec<_> = ledger
                    .iter()
                    .map(|e| {
                        if e.id == next.id {
                            next.clone()
                        } else {
                            e.clone()
                        }
                    })
                    .collect();
                for w in affected.iter().copied().map(entity) {
                    let p = c.projection(&revised, Some(w?), *on)?;
                    if !p.within_validity || *on > c.valid_to || *on > p.projected_end {
                        return Err(pause_error(PauseError::BeyondValidity));
                    }
                }
                (next, version_after(current)?, "resume")
            }
            PauseChange::Propose {
                reason: why,
                instrument,
                schedule,
                ..
            } => {
                let current = choose()?;
                let mut next = current.record.clone();
                let memory = adjustment_memory(&c, &ledger, &next, day, &affected)?;
                let instrument = proof(&mut tx, a.tenant, scope, *instrument).await?;
                distinct_docs(&instrument, &next.pause.instrument)?;
                if let Some(resume) = &next.resume {
                    distinct_docs(&instrument, &resume.instrument)?;
                }
                let schedule = match (work, schedule) {
                    (None, PauseScheduleRef::ContractVersion { version }) => {
                        verify_schedule(&mut tx, a.tenant, scope, &c, *version, memory).await?;
                        AdjustedSchedule::ContractVersion { version: *version }
                    }
                    (Some(w), PauseScheduleRef::WorkInstrument { document }) => {
                        let doc = proof(&mut tx, a.tenant, w.as_uuid(), *document).await?;
                        distinct_docs(&doc, &instrument)?;
                        AdjustedSchedule::WorkInstrument { document: doc }
                    }
                    _ => {
                        return Err(invalid(
                            "Vincule um cronograma aprovado do contrato inteiro ou, para uma frente, o cronograma atualizado dessa obra.",
                        ));
                    }
                };
                next.adjustment = Some(PauseAdjustment {
                    memory,
                    schedule,
                    instrument,
                    reason: reason(why)?.into(),
                    proposed_by: who,
                    approved_by: None,
                    approval_reason: None,
                    applied_by: None,
                });
                (next, version_after(current)?, "propose")
            }
            PauseChange::Approve { reason: why, .. } => {
                let current = choose()?;
                let mut next = current.record.clone();
                let memory = adjustment_memory(&c, &ledger, &next, day, &affected)?;
                let adj = next
                    .adjustment
                    .as_mut()
                    .ok_or_else(|| pause_error(PauseError::ApprovalRequired))?;
                if adj.memory != memory {
                    return Err(pause_error(PauseError::AdjustmentChanged));
                }
                if adj.proposed_by == who || adj.approved_by.is_some() {
                    return Err(pause_error(PauseError::RequiresIndependentApproval));
                }
                if let AdjustedSchedule::ContractVersion { version } = &adj.schedule {
                    verify_schedule(&mut tx, a.tenant, scope, &c, *version, memory).await?;
                }
                adj.approved_by = Some(who);
                adj.approval_reason = Some(reason(why)?.into());
                (next, version_after(current)?, "approve")
            }
            PauseChange::Apply { .. } => {
                let current = choose()?;
                let mut next = current.record.clone();
                let memory = adjustment_memory(&c, &ledger, &next, day, &affected)?;
                let adj = next
                    .adjustment
                    .as_mut()
                    .ok_or_else(|| pause_error(PauseError::ApprovalRequired))?;
                if adj.memory != memory {
                    return Err(pause_error(PauseError::AdjustmentChanged));
                }
                let approver = adj
                    .approved_by
                    .ok_or_else(|| pause_error(PauseError::ApprovalRequired))?;
                if approver == who
                    || !a.snapshot.permits(
                        approver.as_uuid(),
                        scope,
                        AccessAction::View,
                        zero(),
                        now,
                    )
                    || !a.snapshot.permits(
                        approver.as_uuid(),
                        scope,
                        AccessAction::ApproveChange,
                        zero(),
                        now,
                    )
                    || !affected.iter().all(|w| {
                        a.snapshot
                            .permits(approver.as_uuid(), *w, AccessAction::View, zero(), now)
                    })
                {
                    return Err(pause_error(PauseError::ApprovalRequired));
                }
                if let AdjustedSchedule::ContractVersion { version } = &adj.schedule {
                    verify_schedule(&mut tx, a.tenant, scope, &c, *version, memory).await?;
                }
                adj.applied_by = Some(who);
                (next, version_after(current)?, "apply")
            }
            PauseChange::RecordIrregular { .. } => unreachable!("handled above"),
        };
        self.locked(&mut tx, token).await?;
        guard.check(tx.now().await?)?;
        let payload = text(&next)?;
        tx.execution_pause_write(PauseEventWrite {
            tenant: a.tenant,
            contract: scope,
            pause: next.id.as_uuid(),
            work: next.work.map(EntityId::as_uuid),
            version,
            action: step,
            starts_on: next.pause.on.as_naive_date(),
            restarts_on: next.restart_on().map(CivilDate::as_naive_date),
            actor: a.actor.id,
            key,
            fingerprint: &fingerprint,
            payload: &payload,
        })
        .await?;
        let label = match step {
            "pause" => "execution_pause_ordered",
            "resume" => "execution_resume_ordered",
            "propose" => "execution_pause_adjustment_proposed",
            "approve" => "execution_pause_adjustment_approved",
            "apply" => "execution_pause_adjustment_applied",
            _ => unreachable!("typed step"),
        };
        tx.org_audit(
            a.tenant,
            a.actor.id,
            label,
            Some(next.id.as_uuid()),
            &format!("Revisão {version}"),
        )
        .await?;
        tx.commit().await?;
        Ok(PauseReply {
            id: next.id,
            version,
            repeated: false,
            irregular: false,
        })
    }
}

fn version_after(e: &PauseEntry) -> Result<i64, AuthError> {
    e.version.checked_add(1).ok_or_else(AuthError::unavailable)
}
fn adjustment_memory(
    c: &PausedContract,
    ledger: &[ExecutionPause],
    entry: &ExecutionPause,
    day: CivilDate,
    affected: &[Uuid],
) -> Result<AdjustmentMemory, AuthError> {
    let p = c.projection(ledger, entry.work, day)?;
    let memo = entry
        .adjustment_memory(
            c.base_end(entry.work)?,
            c.valid_to,
            p.formally_applied_days,
            day,
        )
        .map_err(pause_error)?;
    for work in affected.iter().copied().map(entity) {
        let p = c.projection(ledger, Some(work?), day)?;
        if execution_end(p.formal_end, memo.additional_days).map_err(|e| pause_error(e.into()))?
            > c.valid_to
        {
            return Err(pause_error(PauseError::BeyondValidity));
        }
    }
    Ok(memo)
}
async fn verify_schedule(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    c: &PausedContract,
    version: i64,
    memo: AdjustmentMemory,
) -> Result<(), AuthError> {
    let refuse = || {
        invalid(
            "Escolha uma revisão aprovada do cronograma com o início da ordem e o novo término da memória.",
        )
    };
    let schedule = tx
        .execution_schedule(tenant, scope, Some(version))
        .await?
        .filter(|s| {
            s.approved_at.is_some()
                && s.version > c.row.schedule_version
                && s.contract_version >= c.row.contract_version
                && date(s.ends_on).is_ok_and(|d| d == memo.after)
                && s.starts_on == c.row.starts_on
        })
        .ok_or_else(refuse)?;
    if schedule.contract_version != c.row.contract_version {
        let original: InstrumentPayload = raw(&c.row.instrument)?;
        let row = tx
            .commercial_version(
                tenant,
                CommercialKind::Contract,
                scope,
                scope,
                schedule.contract_version,
            )
            .await?
            .ok_or_else(refuse)?;
        let compared: InstrumentPayload = raw(&row.payload)?;
        if compared.contract.draft() != original.contract.draft()
            || compared.contract.works() != original.contract.works()
        {
            return Err(refuse());
        }
    }
    Ok(())
}
