//! Planejamento contratual por versões, com a origem econômica conferida no servidor.
use super::{
    access::zero,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{execution_planning::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    access::{AccessAction, AccessRole, PermissionRequest, authorize},
    budgets::{BudgetRevision, BudgetSchedule},
    contracts::{Contract, ContractRegime, InstrumentState},
    execution_planning::{
        AppliedAct, ExecutedGroup, GlobalPlan, PlanningError, PlanningGroupKey, PlanningSchedule,
        ReprogrammingMemory, contract_groups,
    },
    formal_amendments::FormalAmendment,
};
use canteiro_persistence::{
    commercial::{CommercialKind, StoredCommercialVersion},
    execution_planning::{
        ExecutionScheduleWrite, PlanningWrite, StoredExecutionSchedule, StoredGlobalPlan,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use time::Date;

#[derive(Deserialize)]
struct InstrumentPayload {
    contract: Contract,
}

#[derive(Deserialize)]
struct BudgetApproval {
    approval_id: EntityId,
    approved_hash: String,
}

fn decode<T: DeserializeOwned>(payload: &str) -> Result<T, AuthError> {
    serde_json::from_str(payload).map_err(|_| AuthError::unavailable())
}

fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}

fn planning_error(error: PlanningError) -> AuthError {
    invalid(error.to_string())
}

fn date(value: Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable())
}

fn readable(access: &RecordAccess, scope: Uuid, now: OffsetDateTime) -> bool {
    let grants = access.snapshot.commercial_rights();
    access.permits(scope, AccessAction::View, now)
        && grants.iter().any(|g| {
            g.scope.id == scope
                && g.user_id == access.actor.id
                && !matches!(
                    g.role,
                    AccessRole::Supplier | AccessRole::Client | AccessRole::Support
                )
                && authorize(
                    g,
                    g.source_grant_id
                        .and_then(|id| grants.iter().find(|grant| grant.id == id)),
                    &PermissionRequest {
                        actor_id: access.actor.id,
                        scope: g.scope,
                        action: AccessAction::View,
                        amount: zero(),
                        at: now,
                    },
                )
                .is_ok()
        })
}

fn instrument(
    row: &StoredCommercialVersion,
    access: &RecordAccess,
    id: EntityId,
) -> Result<Contract, AuthError> {
    let stored: InstrumentPayload = decode(&row.payload)?;
    if stored.contract.id() != id || stored.contract.tenant().as_uuid() != access.tenant {
        return Err(AuthError::unavailable());
    }
    Ok(stored.contract)
}

fn work_scopes(contract: &Contract) -> Vec<Uuid> {
    contract
        .draft()
        .work_allocations
        .iter()
        .map(|a| a.work.id.as_uuid())
        .collect()
}

fn require_works(
    access: &RecordAccess,
    works: &[Uuid],
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    for &work in works {
        if !access
            .snapshot
            .scopes
            .iter()
            .any(|s| s.id == work && s.kind == "work")
        {
            return Err(record_denied());
        }
        access.require(work, AccessAction::View, now)?;
    }
    Ok(())
}

fn plan_view(row: StoredGlobalPlan) -> Result<GlobalPlanView, AuthError> {
    Ok(GlobalPlanView {
        version: row.version,
        contract_version: row.contract_version,
        reason: row.reason,
        recorded_at: row.created_at.to_rfc3339(),
        plan: decode(&row.payload)?,
    })
}

fn schedule_view(row: StoredExecutionSchedule, actor: Uuid) -> Result<ScheduleView, AuthError> {
    Ok(ScheduleView {
        version: row.version,
        contract_version: row.contract_version,
        global_plan_version: row.global_plan_version,
        schedule: decode(&row.payload)?,
        reason: row.reason,
        recorded_at: row.created_at.to_rfc3339(),
        approved_at: row.approved_at.map(|value| value.to_rfc3339()),
        approval_reason: row.approval_reason,
        authored_by_current_user: row.actor_id == actor,
    })
}

async fn original_sources(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: &Contract,
) -> Result<BTreeMap<EntityId, BudgetSchedule>, AuthError> {
    let mut sources = BTreeMap::new();
    for (&work, contract_work) in contract.works() {
        let source = contract_work.budget_link();
        let row = tx
            .budget_version(tenant, source.scope.as_uuid(), i64::from(source.revision))
            .await?
            .filter(|r| r.state == "approved" && r.action == "approve")
            .ok_or_else(|| planning_error(PlanningError::Original))?;
        let evidence: BudgetApproval = decode(&row.evidence)?;
        let budget: BudgetRevision = decode(&row.payload)?;
        if evidence.approval_id != source.approval_id
            || evidence.approved_hash != source.approved_hash
            || budget.budget_id != source.budget_id
            || budget.revision != source.revision
            || !budget
                .variations
                .iter()
                .any(|v| v.id == source.variation_id && v.work_id == work)
        {
            return Err(planning_error(PlanningError::Original));
        }
        sources.insert(
            work,
            budget
                .schedule
                .ok_or_else(|| planning_error(PlanningError::Original))?,
        );
    }
    Ok(sources)
}

/// O chamador já autorizou o contrato e todas as suas obras.
async fn reprogramming_memory(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: &Contract,
    acts: &[FormalAmendment],
    previous_version: i64,
) -> Result<ReprogrammingMemory, AuthError> {
    let id = contract.id().as_uuid();
    let mut memory = ReprogrammingMemory {
        previous_version,
        valid_until: Some(contract.draft().dates.valid_to),
        ..Default::default()
    };
    for &work in contract.works().keys() {
        let last = tx
            .measurement_previous_definitive(tenant, id, work.as_uuid(), i64::MAX)
            .await?;
        // MED04: antes da primeira medição nova, o executado é o saldo aceito
        // na implantação.
        let position = match last {
            Some(row) => {
                let saved = tx
                    .measurement_finalization(tenant, id, work.as_uuid(), row.id, row.version)
                    .await?
                    .ok_or_else(AuthError::unavailable)?;
                let snapshot: canteiro_contracts::measurement_finalization::FinalizationSnapshot =
                    decode(&saved.payload)?;
                Some(snapshot.position)
            }
            None => super::implantation::opening_now(tx, tenant, id, work.as_uuid()).await?,
        };
        if let Some(position) = position {
            memory.executed.extend(
                position
                    .groups
                    .into_iter()
                    .filter(|g| !g.current_amount.value().is_zero())
                    .map(|g| ExecutedGroup {
                        group: PlanningGroupKey {
                            work_id: work,
                            group: g.group,
                        },
                        amount: g.current_amount,
                    }),
            );
        }
        if let Some(end) = tx.execution_window_end(tenant, id, work.as_uuid()).await? {
            memory.formal_ends.push((work, date(end)?));
        }
    }
    memory.amendments = acts
        .iter()
        .map(|act| AppliedAct {
            id: act.instrument.id,
            label: format!("Aditivo {} · {}", act.sequence, act.title),
            added_days: act.calculation.authority_days(),
        })
        .collect();
    for (id, label, days) in tx.execution_pauses_applied(tenant, id).await? {
        memory.pauses.push(AppliedAct {
            id: EntityId::try_from(id).map_err(|_| AuthError::unavailable())?,
            label,
            added_days: u32::try_from(days).map_err(|_| AuthError::unavailable())?,
        });
    }
    Ok(memory)
}

impl AuthService {
    async fn revalidate_planning(
        &self,
        tx: &mut AuthTransaction,
        token: &str,
        access: &RecordAccess,
        scope: Uuid,
        action: AccessAction,
        works: &[Uuid],
    ) -> Result<(), AuthError> {
        self.locked(tx, token).await?;
        let now = tx.now().await?;
        if !readable(access, scope, now) {
            return Err(record_denied());
        }
        access.require(scope, action, now)?;
        require_works(access, works, now)
    }

    pub async fn execution_planning_view(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
        revision: Option<i64>,
    ) -> Result<PlanningPage, AuthError> {
        self.limit("execution-planning-read", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = PlanningPage {
            csrf: self.csrf(token),
            organization_name: String::new(),
            context: None,
            contracts: Vec::new(),
            detail: None,
        };
        let Some(access) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        let now = tx.now().await?;
        let contract_scopes: Vec<_> = access
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "contract" && readable(&access, s.id, now))
            .map(|s| s.id)
            .collect();
        let rows = tx
            .commercial_list(
                access.tenant,
                CommercialKind::Contract,
                &contract_scopes,
                None,
                100,
            )
            .await?;
        for row in rows {
            if let Some(scope) = access.snapshot.scopes.iter().find(|s| s.id == row.id) {
                page.contracts.push(PlanningContract {
                    id: EntityId::try_from(row.id).map_err(|_| AuthError::unavailable())?,
                    title: scope.name.clone(),
                });
            }
        }
        let mut selected_works = Vec::new();
        if let Some(id) = selected {
            let scope = id.as_uuid();
            let name = access
                .snapshot
                .scopes
                .iter()
                .find(|s| s.id == scope && s.kind == "contract" && readable(&access, scope, now))
                .ok_or_else(record_denied)?
                .name
                .clone();
            let row = tx
                .commercial_current(access.tenant, CommercialKind::Contract, scope, scope, false)
                .await?
                .ok_or_else(record_denied)?;
            let contract = instrument(&row, &access, id)?;
            selected_works = work_scopes(&contract);
            require_works(&access, &selected_works, now)?;
            let acts = formal_amendments::amendments(&mut tx, access.tenant, scope).await?;
            let contract = contract
                .amended(&acts)
                .map_err(|e| invalid(e.to_string()))?;
            let dates = contract.draft().dates;
            let formalized = contract.instrument_state() == InstrumentState::Formalized;
            let mut detail = PlanningDetail {
                id,
                title: name,
                contract_version: row.version,
                regime: contract.draft().regime,
                formalized,
                can_edit: formalized
                    && access.permits(scope, AccessAction::EditContractRecord, now),
                can_approve: formalized && access.permits(scope, AccessAction::ApproveChange, now),
                valid_from: dates.valid_from,
                valid_to: dates.valid_to,
                contract_value: contract.draft().declared_value,
                groups: Vec::new(),
                work_names: BTreeMap::new(),
                current_global_plan: None,
                latest_schedule_version: None,
                effective_schedule_version: None,
                original: None,
                history: Vec::new(),
                selected_schedule: None,
                pinned_global_plan: None,
                documents: Vec::new(),
                memory: ReprogrammingMemory::default(),
            };
            if formalized {
                detail.groups = contract_groups(&contract).map_err(planning_error)?;
                detail.work_names = detail
                    .groups
                    .iter()
                    .filter_map(|g| {
                        access
                            .snapshot
                            .scopes
                            .iter()
                            .find(|s| s.id == g.key.work_id.as_uuid() && s.kind == "work")
                            .map(|s| (g.key.work_id, s.name.clone()))
                    })
                    .collect();
                detail.current_global_plan = tx
                    .global_plan_current(access.tenant, scope)
                    .await?
                    .map(plan_view)
                    .transpose()?;
                let history = tx
                    .execution_schedule_revisions(access.tenant, scope)
                    .await?;
                detail.latest_schedule_version = history.first().map(|r| r.version);
                let today = super::contract_start::today(now)?.as_naive_date();
                detail.effective_schedule_version = tx
                    .execution_schedule_approved(access.tenant, scope, today)
                    .await?
                    .map(|r| r.version);
                detail.history = history
                    .into_iter()
                    .map(|r| {
                        Ok(ScheduleRevisionSummary {
                            version: r.version,
                            effective_on: date(r.effective_on)?,
                            approved: r.approved_at.is_some(),
                        })
                    })
                    .collect::<Result<Vec<_>, AuthError>>()?;
                detail.selected_schedule = tx
                    .execution_schedule(access.tenant, scope, revision)
                    .await?
                    .map(|r| schedule_view(r, access.actor.id))
                    .transpose()?;
                if revision.is_some() && detail.selected_schedule.is_none() {
                    return Err(record_denied());
                }
                if let Some(version) = detail
                    .selected_schedule
                    .as_ref()
                    .and_then(|r| r.global_plan_version)
                    && detail.current_global_plan.as_ref().map(|p| p.version) != Some(version)
                {
                    let pinned = tx
                        .global_plan(access.tenant, scope, Some(version))
                        .await?
                        .ok_or_else(AuthError::unavailable)?;
                    detail.pinned_global_plan = Some(plan_view(pinned)?);
                }
                let original = tx.execution_schedule(access.tenant, scope, Some(0)).await?;
                if let Some(r) = original {
                    let original: PlanningSchedule = decode(&r.payload)?;
                    detail.original = Some(ScheduleReference {
                        starts_on: original.starts_on,
                        ends_on: original.ends_on,
                        total: original.total,
                    });
                }
                detail.memory = reprogramming_memory(
                    &mut tx,
                    access.tenant,
                    &contract,
                    &acts,
                    detail.effective_schedule_version.unwrap_or(0),
                )
                .await?;
                if detail.can_edit {
                    detail.documents = tx
                        .execution_extension_documents(access.tenant, scope, None)
                        .await?
                        .into_iter()
                        .map(|d| PlanningDocument {
                            document_id: d.document_id.to_string(),
                            version: d.version,
                            label: d.label,
                        })
                        .collect();
                }
            }
            page.detail = Some(detail);
        }
        self.locked(&mut tx, token).await?;
        let final_now = tx.now().await?;
        if access.member_until.is_some_and(|until| until <= final_now)
            || contract_scopes
                .into_iter()
                .any(|id| !readable(&access, id, final_now))
        {
            return Err(record_denied());
        }
        require_works(&access, &selected_works, final_now)?;
        page.organization_name = access.organization_name;
        page.context = Some(access.context);
        tx.commit().await?;
        Ok(page)
    }

    pub async fn execution_planning_execute(
        &self,
        token: &str,
        input: PlanningCommand,
    ) -> Result<PlanningReply, AuthError> {
        self.limit("execution-planning-write", token, 30, 60)
            .await?;
        let key = operation_id(&input.operation_key)?;
        let why = reason(&input.reason)?;
        let fingerprint = crypto::hash("execution-planning-command", &encode(&input)?);
        let scope = input.contract_id.as_uuid();
        let (mut tx, access) = self.record_access(token, Some(&input.context)).await?;
        let access = access.ok_or_else(record_denied)?;
        let action = if matches!(input.change, PlanningChange::ApproveSchedule { .. }) {
            AccessAction::ApproveChange
        } else {
            AccessAction::EditContractRecord
        };
        access.require(scope, action, tx.now().await?)?;
        let row = tx
            .commercial_current(access.tenant, CommercialKind::Contract, scope, scope, true)
            .await?
            .ok_or_else(record_denied)?;
        let contract = instrument(&row, &access, input.contract_id)?;
        let works = work_scopes(&contract);
        self.revalidate_planning(&mut tx, token, &access, scope, action, &works)
            .await?;
        if let Some(saved) = tx
            .execution_planning_operation(access.tenant, scope, key)
            .await?
        {
            if saved.actor_id != access.actor.id || saved.fingerprint != fingerprint {
                return Err(repeated_conflict());
            }
            self.revalidate_planning(&mut tx, token, &access, scope, action, &works)
                .await?;
            tx.commit().await?;
            return Ok(PlanningReply {
                version: saved.version,
                repeated: true,
            });
        }
        if row.version != input.expected_contract_version {
            return Err(record_conflict());
        }
        // Etapas e cronograma inicial seguem o instrumento assinado. Só a
        // reprogramação parte da base aditada.
        let groups = contract_groups(&contract).map_err(planning_error)?;
        let acts = formal_amendments::amendments(&mut tx, access.tenant, scope).await?;
        let current = contract
            .clone()
            .amended(&acts)
            .map_err(|e| invalid(e.to_string()))?;
        let plan = tx.global_plan_current(access.tenant, scope).await?;
        let dates = current.draft().dates;
        let latest = tx.execution_schedule(access.tenant, scope, None).await?;
        let base = |version, payload| PlanningWrite {
            tenant: access.tenant,
            contract: scope,
            actor: access.actor.id,
            reason: why,
            version,
            contract_version: row.version,
            payload,
        };
        let stage_version = || -> Result<Option<i64>, AuthError> {
            if contract.draft().regime == ContractRegime::GlobalPrice {
                Ok(Some(plan.as_ref().ok_or_else(|| invalid("Configure as etapas desta empreitada antes de gravar o cronograma."))?.version))
            } else {
                Ok(None)
            }
        };
        let (version, audit_action) = match input.change {
            PlanningChange::SaveGlobalPlan {
                expected_plan_version,
                stages,
            } => {
                let actual = plan.as_ref().map(|row| row.version);
                if expected_plan_version != actual {
                    return Err(record_conflict());
                }
                if !acts.is_empty()
                    || tx
                        .frozen_global_measurement_plan(access.tenant, scope)
                        .await?
                        .is_some()
                {
                    return Err(invalid(
                        "A decomposição já está vinculada a uma medição ou a um aditivo. Preserve a referência e use um suplemento formal para futuras alterações.",
                    ));
                }
                // MED04: o saldo implantado foi conferido com estas etapas.
                super::implantation::plan_guard(&mut tx, access.tenant, scope, None).await?;
                let proposal = GlobalPlan::prepare(
                    contract.draft().regime,
                    &groups,
                    contract.draft().declared_value,
                    stages,
                )
                .map_err(planning_error)?;
                let version = actual
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(AuthError::unavailable)?;
                self.revalidate_planning(&mut tx, token, &access, scope, action, &works)
                    .await?;
                tx.global_plan_append(base(version, &encode(&proposal)?))
                    .await?;
                (version, "global_plan_proposed")
            }
            PlanningChange::ApproveSchedule { schedule_version } => {
                let candidate = latest.ok_or_else(record_conflict)?;
                if candidate.version != schedule_version
                    || candidate.approved_at.is_some()
                    || (candidate.version > 0 && candidate.global_plan_version != stage_version()?)
                {
                    return Err(record_conflict());
                }
                if candidate.actor_id == access.actor.id {
                    return Err(invalid(
                        "Outra pessoa com permissão de aprovar alterações deve conferir este cronograma.",
                    ));
                }
                super::implantation::plan_guard(
                    &mut tx,
                    access.tenant,
                    scope,
                    Some(candidate.global_plan_version),
                )
                .await?;
                self.revalidate_planning(&mut tx, token, &access, scope, action, &works)
                    .await?;
                tx.execution_schedule_approve(
                    access.tenant,
                    scope,
                    schedule_version,
                    access.actor.id,
                    why,
                )
                .await?;
                (schedule_version, "execution_schedule_approved")
            }
            schedule_change => {
                let (version, schedule, audit_action) = match schedule_change {
                    PlanningChange::CreateOriginalSchedule => {
                        if latest.is_some() {
                            return Err(record_conflict());
                        }
                        let sources = original_sources(&mut tx, access.tenant, &contract).await?;
                        (
                            0,
                            PlanningSchedule::original(&groups, &sources)
                                .map_err(planning_error)?,
                            "execution_schedule_original",
                        )
                    }
                    PlanningChange::ProposeSchedule {
                        expected_schedule_version,
                        schedule,
                    } => {
                        let latest = latest
                            .filter(|r| r.version == expected_schedule_version)
                            .ok_or_else(record_conflict)?;
                        let horizon = time::macros::date!(9999 - 12 - 31);
                        let approved = tx.execution_schedule_approved(access.tenant, scope, horizon).await?
                            .ok_or_else(|| invalid("Aprove o cronograma original antes de propor uma reprogramação."))?;
                        let verified_document = if let Some(memo) = &schedule.extension {
                            let doc = tx
                                .execution_extension_documents(
                                    access.tenant,
                                    scope,
                                    Some((memo.document_id.as_uuid(), memo.document_version.get())),
                                )
                                .await?
                                .into_iter().next()
                                .ok_or_else(|| invalid("Selecione uma versão PDF aceita de um documento contratual ou de evidência deste contrato."))?;
                            Some(doc.sha256)
                        } else {
                            None
                        };
                        let version = latest
                            .version
                            .checked_add(1)
                            .ok_or_else(AuthError::unavailable)?;
                        let memory = reprogramming_memory(
                            &mut tx,
                            access.tenant,
                            &current,
                            &acts,
                            approved.version,
                        )
                        .await?;
                        let proposal = PlanningSchedule::reprogrammed(
                            &contract_groups(&current).map_err(planning_error)?,
                            (&decode(&approved.payload)?, approved.version == 0),
                            (dates.valid_from, dates.valid_to),
                            schedule,
                            verified_document,
                            memory,
                        )
                        .map_err(planning_error)?;
                        (version, proposal, "execution_schedule_proposed")
                    }
                    _ => return Err(AuthError::unavailable()),
                };
                self.revalidate_planning(&mut tx, token, &access, scope, action, &works)
                    .await?;
                tx.execution_schedule_append(ExecutionScheduleWrite {
                    base: base(version, &encode(&schedule)?),
                    global_plan_version: stage_version()?,
                    starts_on: schedule.starts_on.as_naive_date(),
                    ends_on: schedule.ends_on.as_naive_date(),
                    effective_on: schedule.effective_on.as_naive_date(),
                    extension: schedule.extension.as_ref().map(|e| {
                        (
                            e.document_id.as_uuid(),
                            e.document_version.get(),
                            e.sha256.as_str(),
                        )
                    }),
                })
                .await?;
                (version, audit_action)
            }
        };
        tx.execution_planning_record(
            access.tenant,
            scope,
            key,
            access.actor.id,
            &fingerprint,
            version,
        )
        .await?;
        tx.org_audit(
            access.tenant,
            access.actor.id,
            audit_action,
            Some(scope),
            &format!("versão {version}"),
        )
        .await?;
        self.revalidate_planning(&mut tx, token, &access, scope, action, &works)
            .await?;
        tx.commit().await?;
        Ok(PlanningReply {
            version,
            repeated: false,
        })
    }
}
