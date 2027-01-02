//! Salva uma memória de cálculo como rascunho. Nunca consolida nem reconhece valor.
use super::{
    measurement_records::{require_measurement_access, validate_measurement_period},
    projects::{operation_id, reason, record_conflict, record_denied, repeated_conflict},
    *,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use canteiro_contracts::{measurement_records::MeasurementScope, measurement_workbench::*};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessRole,
    contracts::Contract,
    execution_planning::GlobalPlan,
    formal_amendments::{FormalAmendment, amended_basis},
    measurement_calculation::{
        MeasurementBasis, MeasurementInput, MeasurementInputLine, MeasurementResult,
        MeasurementTerms, SuppressedPositions,
    },
};
use canteiro_persistence::{
    commercial::CommercialKind,
    measurement_records::{
        MeasurementOperationWrite, MeasurementVersionWrite, StoredMeasurementVersion,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};

const MAX_EDITS: usize = 200;
const MAX_CALCULATION_BYTES: usize = 8_000_000;

#[derive(Deserialize)]
struct StoredContract {
    contract: Contract,
}

fn decode<T: DeserializeOwned>(data: &str) -> Result<T, AuthError> {
    serde_json::from_str(data).map_err(|_| AuthError::unavailable())
}

fn encode<T: Serialize>(data: &T) -> Result<String, AuthError> {
    serde_json::to_string(data).map_err(|_| AuthError::unavailable())
}

fn date(day: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(day).map_err(|_| AuthError::unavailable())
}

fn saved(row: &StoredMeasurementVersion) -> Result<Option<DraftCalculation>, AuthError> {
    row.calculation.as_deref().map(decode).transpose()
}

pub(super) async fn sources(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
) -> Result<(MeasurementBasis, Option<MeasurementResult>), AuthError> {
    let contract = tx
        .commercial_version(
            row.tenant_id,
            CommercialKind::Contract,
            row.contract_id,
            row.contract_id,
            row.contract_version,
        )
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let origin: StoredContract = decode(&contract.payload)?;
    if origin.contract.tenant().as_uuid() != row.tenant_id
        || origin.contract.id().as_uuid() != row.contract_id
    {
        return Err(AuthError::unavailable());
    }
    let work = EntityId::from_uuid(row.work_id).map_err(|_| AuthError::unavailable())?;
    let schedule = tx
        .execution_schedule(row.tenant_id, row.contract_id, Some(row.schedule_version))
        .await?
        .filter(|item| item.approved_at.is_some())
        .ok_or_else(AuthError::unavailable)?;
    let global = if let Some(version) = schedule.global_plan_version {
        let plan = tx
            .global_plan(row.tenant_id, row.contract_id, Some(version))
            .await?
            .ok_or_else(AuthError::unavailable)?;
        Some((version, decode::<GlobalPlan>(&plan.payload)?))
    } else {
        None
    };
    let basis = MeasurementBasis::from_contract(
        &origin.contract,
        work,
        row.contract_version,
        global.as_ref().map(|(revision, plan)| (*revision, plan)),
    )
    .map_err(|e| invalid(e.to_string()))?;
    let acts = formal_amendments::amendments(tx, row.tenant_id, row.contract_id).await?;
    let basis = amended_basis(basis, &acts, date(row.starts_on)?, date(row.ends_on)?)
        .map_err(|e| invalid(e.to_string()))?;
    let previous = match (row.previous_id, row.previous_version) {
        (Some(id), Some(version)) => {
            let former = tx
                .measurement_version(row.tenant_id, row.contract_id, row.work_id, id, version)
                .await?
                .filter(|v| v.state == "definitive")
                .ok_or_else(AuthError::unavailable)?;
            let definitive = tx
                .measurement_finalization(former.tenant_id, former.contract_id, former.work_id, former.id, former.version)
                .await?
                .ok_or_else(|| invalid("A medição anterior precisa da posição técnica vinculada ao cálculo definitivo. Confira o histórico antes de continuar."))?;
            let snapshot: canteiro_contracts::measurement_finalization::FinalizationSnapshot =
                decode(&definitive.payload)?;
            Some(snapshot.position)
        }
        // MED04: sem medição anterior, a implantação aceita é o acumulado anterior.
        (None, None) => {
            implantation::opening(tx, row.tenant_id, row.contract_id, row.work_id, &basis).await?
        }
        _ => return Err(AuthError::unavailable()),
    };
    Ok((basis, previous))
}

/// Base vigente em uma data, com a última posição definitiva da obra. Usada
/// por atos contratuais que ainda não têm uma medição própria.
pub(super) async fn current_basis(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: EntityId,
    acts: &[FormalAmendment],
    on: CivilDate,
) -> Result<(MeasurementBasis, Option<MeasurementResult>), AuthError> {
    let (basis, position) = contract_basis(tx, tenant, contract, work, acts, on).await?;
    let position = match position {
        Some(p) => Some(p),
        None => implantation::opening(tx, tenant, contract, work.as_uuid(), &basis).await?,
    };
    Ok((basis, position))
}

/// Base vigente e última posição definitiva registrada no Canteiro 360,
/// sem considerar a implantação.
pub(super) async fn contract_basis(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    work: EntityId,
    acts: &[FormalAmendment],
    on: CivilDate,
) -> Result<(MeasurementBasis, Option<MeasurementResult>), AuthError> {
    tx.measurement_chain_lock(tenant, contract, work.as_uuid())
        .await?;
    let window = tx
        .measurement_start_window(tenant, contract, work.as_uuid())
        .await?
        .ok_or_else(|| invalid("Registre a ordem de início antes desta operação."))?;
    let stored = tx
        .commercial_version(
            tenant,
            CommercialKind::Contract,
            contract,
            contract,
            window.contract_version,
        )
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let origin: StoredContract = decode(&stored.payload)?;
    let previous = tx
        .measurement_previous_definitive(tenant, contract, work.as_uuid(), i64::MAX)
        .await?;
    let position = match previous {
        Some(row) => {
            let saved = tx
                .measurement_finalization(tenant, contract, work.as_uuid(), row.id, row.version)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            let snapshot: canteiro_contracts::measurement_finalization::FinalizationSnapshot =
                decode(&saved.payload)?;
            Some(snapshot.position)
        }
        None => None,
    };
    // Depois da primeira medição, a decomposição é a que ela congelou.
    let version = match &position {
        Some(p) => p.reference.global_plan_version,
        None => tx
            .execution_schedule_approved(tenant, contract, on.as_naive_date())
            .await?
            .and_then(|s| s.global_plan_version),
    };
    let global = match version {
        Some(version) => {
            let plan = tx
                .global_plan(tenant, contract, Some(version))
                .await?
                .ok_or_else(AuthError::unavailable)?;
            Some((version, decode::<GlobalPlan>(&plan.payload)?))
        }
        None => None,
    };
    let basis = MeasurementBasis::from_contract(
        &origin.contract,
        work,
        window.contract_version,
        global.as_ref().map(|(revision, plan)| (*revision, plan)),
    )
    .map_err(|e| invalid(e.to_string()))?;
    let basis = amended_basis(basis, acts, on, on).map_err(|e| invalid(e.to_string()))?;
    Ok((basis, position))
}

/// Called only inside the authorized, chain-locked review. Rejected physical
/// increments remain outside eligible incidence bases and never affect billing.
pub(super) async fn recalculate_review(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
    glosed: &BTreeSet<String>,
) -> Result<MeasurementResult, AuthError> {
    let draft = saved(row)?.ok_or_else(|| {
        invalid("Calcule e salve os quantitativos desta revisão antes de conferir.")
    })?;
    let (basis, previous) = sources(tx, row).await?;
    let lot = measurement_corrections::lot_for(tx, row).await?;
    let positions = lot.map(|(_, lot)| lot.positions()).unwrap_or_default();
    let recalculated = basis
        .calculate_corrected(
            &draft.input,
            previous.as_ref(),
            &BTreeSet::new(),
            &positions,
        )
        .map_err(|e| invalid(e.to_string()))?;
    if recalculated != draft.result {
        return Err(record_conflict());
    }
    basis
        .calculate_corrected(&draft.input, previous.as_ref(), glosed, &positions)
        .map_err(|e| invalid(e.to_string()))
}

fn staff(
    a: &projects::RecordAccess,
    scope: MeasurementScope,
    now: OffsetDateTime,
    write: bool,
) -> Result<(), AuthError> {
    require_measurement_access(a, scope, write, now)?;
    // The private commercial and execution readers do not disclose frozen
    // budget terms to general or external accounts. Reuse an explicit staff
    // grant, not role membership alone. Suppliers have a separate future portal.
    let grants = a.snapshot.commercial_rights();
    let has_staff_view = grants.iter().any(|grant| {
        grant.user_id == a.actor.id
            && grant.scope.id == scope.contract_id.as_uuid()
            && matches!(
                grant.role,
                AccessRole::Manager
                    | AccessRole::Inspector
                    | AccessRole::TechnicalResponsible
                    | AccessRole::Approver
                    | AccessRole::Budgeter
            )
            && canteiro_domain::access::authorize(
                grant,
                grant
                    .source_grant_id
                    .and_then(|id| grants.iter().find(|right| right.id == id)),
                &canteiro_domain::access::PermissionRequest {
                    actor_id: a.actor.id,
                    scope: grant.scope,
                    action: canteiro_domain::access::AccessAction::View,
                    amount: super::access::zero(),
                    at: now,
                },
            )
            .is_ok()
    });
    if !has_staff_view {
        return Err(record_denied());
    }
    Ok(())
}

fn apply_edits(
    basis: &MeasurementBasis,
    saved: Option<DraftCalculation>,
    command: &WorkbenchCommand,
    corrected: &SuppressedPositions,
) -> Result<MeasurementInput, AuthError> {
    let mut all = saved
        .into_iter()
        .flat_map(|saved| saved.input.lines)
        .map(|line| (line.id, line.accumulated))
        .collect::<BTreeMap<_, _>>();
    if let Some(group) = &command.group {
        if !command.edits.is_empty() || group.group.is_empty() || group.group.chars().count() > 120
        {
            return Err(invalid(
                "Confira um grupo inteiro ou linhas individuais em cada operação.",
            ));
        }
        for line in basis
            .group_input(&group.group, group.accumulated)
            .map_err(|e| invalid(e.to_string()))?
            .lines
        {
            all.insert(line.id, line.accumulated);
        }
    } else {
        // Com supressão aprovada, salvar sem outra edição reconfere os totais.
        if (command.edits.is_empty() && corrected.is_empty()) || command.edits.len() > MAX_EDITS {
            return Err(invalid(
                "Informe entre uma e 200 linhas das páginas exibidas, ou selecione um grupo.",
            ));
        }
        let known = basis
            .lines
            .iter()
            .filter(|line| !matches!(line.terms, MeasurementTerms::Incidence { .. }))
            .map(|line| line.id.as_str())
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        for edit in &command.edits {
            if !known.contains(edit.id.as_str()) || !seen.insert(edit.id.as_str()) {
                return Err(invalid(
                    "A linha não pertence a esta obra e revisão, é automática ou foi repetida.",
                ));
            }
            if let Some(value) = edit.accumulated {
                all.insert(edit.id.clone(), value);
            } else {
                all.remove(&edit.id);
            }
        }
    }
    Ok(MeasurementInput {
        lines: all
            .into_iter()
            .filter(|(id, _)| !corrected.contains_key(id))
            .map(|(id, accumulated)| MeasurementInputLine { id, accumulated })
            .collect(),
    })
}

fn proof(
    actor: Uuid,
    command: &WorkbenchCommand,
    draft: &DraftCalculation,
) -> Result<String, AuthError> {
    let data = encode(&(actor, command, draft))?;
    Ok(URL_SAFE_NO_PAD.encode(crypto::hash("measurement-draft-preview-v1", &data)))
}

async fn prepare(
    tx: &mut AuthTransaction,
    row: &StoredMeasurementVersion,
    command: &WorkbenchCommand,
) -> Result<DraftCalculation, AuthError> {
    if row.state != "draft" || row.version != command.expected_version {
        return Err(record_conflict());
    }
    validate_measurement_period(
        tx,
        row.tenant_id,
        command.scope,
        row.starts_on,
        row.ends_on,
        true,
    )
    .await?;
    let preceding = tx
        .measurement_previous_definitive(row.tenant_id, row.contract_id, row.work_id, row.sequence)
        .await?;
    if preceding.as_ref().map(|p| (p.id, p.version)) != row.previous_id.zip(row.previous_version) {
        return Err(record_conflict());
    }
    let effective = tx
        .execution_schedule_approved(row.tenant_id, row.contract_id, row.ends_on)
        .await?
        .ok_or_else(record_conflict)?;
    if effective.version != row.schedule_version {
        return Err(invalid(
            "O cronograma aprovado mudou. Confira e salve novamente a capa antes de calcular.",
        ));
    }
    let (basis, previous) = sources(tx, row).await?;
    if let Some(plan_version) = basis.reference.global_plan_version {
        let latest = tx
            .global_plan_current(row.tenant_id, row.contract_id)
            .await?;
        if latest.as_ref().map(|plan| plan.version) != Some(plan_version) {
            return Err(invalid(
                "Há uma decomposição de etapas mais recente. Aprove o cronograma com a base correta antes de iniciar esta medição.",
            ));
        }
    }
    let lot = measurement_corrections::lot_for(tx, row).await?;
    let positions = lot.map(|(_, lot)| lot.positions()).unwrap_or_default();
    if command
        .edits
        .iter()
        .any(|edit| edit.accumulated.is_some() && positions.contains_key(&edit.id))
    {
        return Err(invalid(
            "Esta linha tem correção aprovada neste período. Registre nova execução dela na medição seguinte.",
        ));
    }
    let input = apply_edits(&basis, saved(row)?, command, &positions)?;
    let result = basis
        .calculate_corrected(&input, previous.as_ref(), &BTreeSet::new(), &positions)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(DraftCalculation { input, result })
}

impl AuthService {
    pub async fn measurement_workbench(
        &self,
        token: &str,
        scope: MeasurementScope,
        measurement: EntityId,
    ) -> Result<WorkbenchWorkspace, AuthError> {
        self.limit("measurement-workbench-read", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, None).await?;
        let a = access.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        staff(&a, scope, now, false)?;
        let row = tx
            .measurement_current(
                a.tenant,
                scope.contract_id.as_uuid(),
                scope.work_id.as_uuid(),
                measurement.as_uuid(),
            )
            .await?
            .ok_or_else(record_denied)?;
        if row.state == "no_progress" || row.state == "superseded" {
            return Err(invalid(
                "A capa escolhida não admite cálculo financeiro. Consulte seu histórico em Medições.",
            ));
        }
        let (basis, previous) = sources(&mut tx, &row).await?;
        let correction = measurement_corrections::lot_for(&mut tx, &row)
            .await?
            .map(|(_, lot)| {
                lot.items
                    .into_iter()
                    .map(|item| (item.label, item.before, item.after))
                    .collect::<Vec<_>>()
            });
        let basis = basis.for_display().map_err(|e| invalid(e.to_string()))?;
        let mut saved = saved(&row)?;
        let definitive = row.state == "definitive";
        if definitive {
            let memory = tx
                .measurement_finalization(
                    row.tenant_id,
                    row.contract_id,
                    row.work_id,
                    row.id,
                    row.version,
                )
                .await?
                .ok_or_else(AuthError::unavailable)?;
            let consolidated: canteiro_contracts::measurement_finalization::FinalizationSnapshot =
                decode(&memory.payload)?;
            saved.as_mut().ok_or_else(AuthError::unavailable)?.result = consolidated.position;
        }
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        staff(&a, scope, now, false)?;
        let editable = row.state == "draft" && staff(&a, scope, now, true).is_ok();
        let out = WorkbenchWorkspace {
            scope,
            context: a.context,
            csrf: self.csrf(token),
            company: a.organization_name,
            measurement,
            version: row.version,
            sequence: row.sequence,
            starts: date(row.starts_on)?,
            ends: date(row.ends_on)?,
            editable,
            definitive,
            basis,
            previous,
            saved,
            corrections: correction.unwrap_or_default(),
        };
        tx.commit().await?;
        Ok(out)
    }

    pub async fn measurement_workbench_preview(
        &self,
        token: &str,
        command: &WorkbenchCommand,
    ) -> Result<WorkbenchPreview, AuthError> {
        self.limit("measurement-workbench-preview", token, 60, 60)
            .await?;
        operation_id(&command.operation_key)?;
        reason(&command.reason)?;
        let scope = command.scope;
        let (mut tx, access) = self.record_access(token, Some(&command.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        staff(&a, scope, tx.now().await?, true)?;
        tx.measurement_chain_lock(
            a.tenant,
            scope.contract_id.as_uuid(),
            scope.work_id.as_uuid(),
        )
        .await?;
        let row = tx
            .measurement_current(
                a.tenant,
                scope.contract_id.as_uuid(),
                scope.work_id.as_uuid(),
                command.measurement.as_uuid(),
            )
            .await?
            .ok_or_else(record_denied)?;
        let draft = prepare(&mut tx, &row, command).await?;
        let confirmation = proof(a.actor.id, command, &draft)?;
        self.locked(&mut tx, token).await?;
        staff(&a, scope, tx.now().await?, true)?;
        tx.commit().await?;
        Ok(WorkbenchPreview {
            result: draft.result,
            confirmation,
        })
    }

    pub async fn measurement_workbench_confirm(
        &self,
        token: &str,
        input: WorkbenchConfirmation,
    ) -> Result<WorkbenchReply, AuthError> {
        self.limit("measurement-workbench-confirm", token, 35, 60)
            .await?;
        let command = &input.command;
        let key = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("measurement-draft-commit-v1", &encode(&input)?);
        let (mut tx, access) = self.record_access(token, Some(&command.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = command.scope;
        let contract = scope.contract_id.as_uuid();
        let work = scope.work_id.as_uuid();
        let id = command.measurement.as_uuid();
        staff(&a, scope, tx.now().await?, true)?;
        tx.measurement_chain_lock(a.tenant, contract, work).await?;
        let row = tx
            .measurement_current(a.tenant, contract, work, id)
            .await?
            .ok_or_else(record_denied)?;
        if let Some(op) = tx.measurement_operation(a.tenant, a.actor.id, key).await? {
            if (op.contract_id, op.work_id, op.id) != (contract, work, id)
                || op.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            self.locked(&mut tx, token).await?;
            staff(&a, scope, tx.now().await?, true)?;
            tx.commit().await?;
            return Ok(WorkbenchReply {
                version: op.version,
                repeated: true,
            });
        }
        let draft = prepare(&mut tx, &row, command).await?;
        if proof(a.actor.id, command, &draft)? != input.confirmation {
            return Err(record_conflict());
        }
        let payload = encode(&draft)?;
        if payload.len() > MAX_CALCULATION_BYTES {
            return Err(invalid(
                "O cálculo excede o limite desta revisão. Confira o tamanho da medição antes de salvar.",
            ));
        }
        self.locked(&mut tx, token).await?;
        staff(&a, scope, tx.now().await?, true)?;
        let write = MeasurementVersionWrite::calculation(&row, a.actor.id, why, &payload);
        let version = row.version.checked_add(1).ok_or_else(record_conflict)?;
        if !tx.measurement_append(&write).await? {
            return Err(record_conflict());
        }
        if !tx
            .measurement_record_operation(&MeasurementOperationWrite {
                tenant: a.tenant,
                key,
                actor: a.actor.id,
                fingerprint: &fingerprint,
                contract,
                work,
                id,
                version,
            })
            .await?
        {
            return Err(repeated_conflict());
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "measurement_draft_calculated",
            Some(id),
            &format!("Memória de cálculo da revisão {version}"),
        )
        .await?;
        self.locked(&mut tx, token).await?;
        staff(&a, scope, tx.now().await?, true)?;
        tx.commit().await?;
        Ok(WorkbenchReply {
            version,
            repeated: false,
        })
    }
}
