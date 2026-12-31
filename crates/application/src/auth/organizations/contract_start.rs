//! #27. A decisão é vinculada às versões, ao documento e às evidências conferidas.
use super::{
    access::zero,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use canteiro_contracts::contract_start::*;
use canteiro_domain::{
    ActorId, CivilDate, EntityId,
    access::{AccessAction, AccessRole},
    contract_start::ExecutionWindow,
    contracts::{Contract, ContractKind, ContractRegime, ExecutionState, InstrumentState},
    decimal::Money,
    obligations::{ObligationKind, ObligationSpec, TechnicalActivity},
    parties::{PartyInput, PartyRole},
    portfolio::WorkInput,
};
use canteiro_persistence::{
    commercial::{CommercialKind, StoredCommercialVersion},
    contract_start::{StartWrite, StoredStartDocument},
    obligations::StoredObligationVersion,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct StoredInstrument {
    contract: Contract,
}

fn decode<T: DeserializeOwned>(payload: &str) -> Result<T, AuthError> {
    serde_json::from_str(payload).map_err(|_| AuthError::unavailable())
}
fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn typed<T: TryFrom<Uuid>>(value: Uuid) -> Result<T, AuthError> {
    T::try_from(value).map_err(|_| AuthError::unavailable())
}
fn civil(date: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(date).map_err(|_| AuthError::unavailable())
}
pub(super) fn today(now: OffsetDateTime) -> Result<CivilDate, AuthError> {
    civil(
        canteiro_domain::temporal::sao_paulo_at(now)
            .ok_or_else(AuthError::unavailable)?
            .date(),
    )
}

fn instrument(
    row: &StoredCommercialVersion,
    a: &RecordAccess,
    id: EntityId,
) -> Result<Contract, AuthError> {
    let value: StoredInstrument = decode(&row.payload)?;
    if value.contract.id() != id || value.contract.tenant().as_uuid() != a.tenant {
        return Err(AuthError::unavailable());
    }
    Ok(value.contract)
}

fn staff(a: &RecordAccess, user: Uuid, scope: Uuid, at: OffsetDateTime) -> bool {
    a.snapshot
        .scopes
        .iter()
        .any(|s| s.id == scope && s.kind == "contract")
        && a.snapshot.commercial_rights().iter().any(|grant| {
            grant.scope.id == scope
                && grant.user_id == user
                && matches!(
                    grant.role,
                    AccessRole::Manager
                        | AccessRole::Inspector
                        | AccessRole::TechnicalResponsible
                        | AccessRole::Approver
                )
                && canteiro_domain::access::authorize(
                    grant,
                    grant
                        .source_grant_id
                        .and_then(|id| a.snapshot.commercial_rights().iter().find(|g| g.id == id)),
                    &canteiro_domain::access::PermissionRequest {
                        actor_id: user,
                        scope: grant.scope,
                        action: AccessAction::View,
                        amount: zero(),
                        at,
                    },
                )
                .is_ok()
        })
}
fn authorize_for(
    a: &RecordAccess,
    scope: Uuid,
    value: Money,
    at: OffsetDateTime,
) -> Result<(), AuthError> {
    if !staff(a, a.actor.id, scope, at)
        || !a.permits(scope, AccessAction::View, at)
        || !a.snapshot.permits(
            a.actor.id,
            scope,
            AccessAction::AuthorizeContractStart,
            value,
            at,
        )
    {
        return Err(record_denied());
    }
    Ok(())
}
fn work_permissions(
    a: &RecordAccess,
    contract: &Contract,
    at: OffsetDateTime,
) -> Result<(), AuthError> {
    for allocation in &contract.draft().work_allocations {
        a.require(allocation.work.id.as_uuid(), AccessAction::View, at)?;
    }
    Ok(())
}

fn doc(row: StoredStartDocument) -> Result<StartDocumentChoice, AuthError> {
    Ok(StartDocumentChoice {
        reference: StartDocumentRef {
            id: typed(row.id)?,
            version: row.version,
        },
        label: row.label,
        sha256: row.sha256,
    })
}
fn contract_label(contract: &Contract) -> String {
    format!("{} · {}", contract.code(), contract.draft().object)
}

async fn work_choices(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
) -> Result<Vec<StartChoice>, AuthError> {
    let mut out = Vec::new();
    for allocation in &contract.draft().work_allocations {
        let work = allocation.work.id;
        let record = tx
            .portfolio_get(a.tenant, work.as_uuid())
            .await?
            .ok_or_else(record_denied)?;
        let input: WorkInput = decode(&record.data)?;
        if !input
            .contract_ids
            .iter()
            .any(|c| c == &contract.id().to_string())
        {
            return Err(invalid(
                "O contrato precisa continuar vinculado a todas as obras previstas na Carteira.",
            ));
        }
        out.push(StartChoice {
            id: work,
            label: input.title,
        });
    }
    out.sort_by_key(|w| w.id);
    Ok(out)
}
async fn party(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    key: EntityId,
) -> Result<PartyInput, AuthError> {
    let row = tx
        .party_get(tenant, key.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    let item: PartyInput = decode(&row.data)?;
    if !item.active {
        return Err(invalid(
            "Confira as partes e os responsáveis ativos no cadastro.",
        ));
    }
    Ok(item)
}

async fn verified_evidence(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    item: &StoredObligationVersion,
    spec: &ObligationSpec,
    at: CivilDate,
) -> Result<StartEvidence, AuthError> {
    let missing = || {
        invalid(format!(
            "A obrigação \"{}\" precisa estar confirmada, com evidência válida na data de início.",
            spec.description
        ))
    };
    if !item.confirmed
        || !spec.covers(spec.activity, &spec.discipline, at)
        || spec.registered_on.is_some_and(|date| date > at)
    {
        return Err(missing());
    }
    let document_id = spec.document_id.ok_or_else(missing)?;
    let document_version = spec.document_version.ok_or_else(missing)?;
    let stored = tx
        .commercial_document_reference(tenant, document_id.as_uuid(), document_version)
        .await?
        .ok_or_else(missing)?;
    if stored.scope_id != item.scope_id || item.document_sha256.as_deref() != Some(&stored.sha256) {
        return Err(missing());
    }
    let professional = if spec.kind.requires_professional() {
        let id = spec.professional_id.ok_or_else(missing)?;
        let registered = party(tx, tenant, id).await?;
        if !registered.roles.contains(&PartyRole::Professional)
            || !registered.professional.as_ref().is_some_and(|value| {
                value.effective_on(at)
                    && match spec.kind {
                        ObligationKind::Art => value.council.eq_ignore_ascii_case("CREA"),
                        ObligationKind::Rrt => value.council.eq_ignore_ascii_case("CAU"),
                        _ => true,
                    }
            })
        {
            return Err(invalid(
                "O responsável técnico da obrigação não está cadastrado e válido para o início informado.",
            ));
        }
        Some(StartChoice {
            id,
            label: registered.name,
        })
    } else {
        None
    };
    Ok(StartEvidence {
        obligation: typed(item.obligation_id)?,
        version: item.version,
        kind: spec.kind,
        description: spec.description.clone(),
        scope: typed(item.scope_id)?,
        document: StartDocumentRef {
            id: document_id,
            version: document_version,
        },
        sha256: stored.sha256,
        professional,
    })
}

async fn review_works(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    choices: Vec<StartChoice>,
    input: &StartInput,
) -> Result<Vec<StartWorkReview>, AuthError> {
    let mut explanations = BTreeMap::new();
    for line in &input.license_explanations {
        let basis = reason(&line.reason)?;
        if basis.chars().count() < 12 || canteiro_domain::obligations::placeholder(basis) {
            return Err(invalid(
                "Descreva a situação concreta que torna a licença não aplicável à obra indicada.",
            ));
        }
        if !choices.iter().any(|w| w.id == line.work_id)
            || explanations
                .insert(line.work_id, basis.to_owned())
                .is_some()
        {
            return Err(invalid(
                "Informe um fundamento de não aplicação apenas para cada obra que compõe esta ordem.",
            ));
        }
    }
    let contract_id = contract.id().as_uuid();
    let mut scopes = choices.iter().map(|w| w.id.as_uuid()).collect::<Vec<_>>();
    scopes.push(contract_id);
    let all = tx
        .obligation_list(a.tenant, &scopes)
        .await?
        .into_iter()
        .filter(|item| item.replaced_by.is_none())
        .map(|item| {
            let spec: ObligationSpec = decode(&item.payload)?;
            Ok((item, spec))
        })
        .collect::<Result<Vec<_>, AuthError>>()?;
    let activity = match contract.draft().kind {
        ContractKind::Supervision => TechnicalActivity::Inspection,
        _ => TechnicalActivity::Execution,
    };
    let single = choices.len() == 1;
    let mut out = Vec::new();
    for work in choices {
        let mut responsibilities = Vec::new();
        let mut licenses = Vec::new();
        for (item, spec) in &all {
            let local = item.scope_id == work.id.as_uuid();
            let central = item.scope_id == contract_id;
            let technical = matches!(spec.kind, ObligationKind::Art | ObligationKind::Rrt)
                && spec.activity == activity
                && (local || (central && single));
            let licensing = spec.kind == ObligationKind::License
                && (local || (central && single))
                && matches!(
                    spec.activity,
                    TechnicalActivity::Execution | TechnicalActivity::Other
                );
            if technical {
                responsibilities
                    .push(verified_evidence(tx, a.tenant, item, spec, input.starts_on).await?);
            } else if licensing {
                licenses.push(verified_evidence(tx, a.tenant, item, spec, input.starts_on).await?);
            }
        }
        if responsibilities.is_empty() {
            return Err(invalid(format!(
                "A obra \"{}\" não tem ART ou RRT confirmada para a atividade prevista. Confira o responsável e a obrigação no escopo da obra.",
                work.label
            )));
        }
        let explanation = explanations.remove(&work.id);
        if licenses.is_empty() && explanation.is_none() {
            return Err(invalid(format!(
                "Informe a licença aplicável na obra \"{}\" ou registre por que não se aplica a este início.",
                work.label
            )));
        }
        if !licenses.is_empty() && explanation.is_some() {
            return Err(invalid(format!(
                "A obra \"{}\" tem licença aplicável cadastrada. Remova o fundamento de não aplicação.",
                work.label
            )));
        }
        out.push(StartWorkReview {
            work,
            responsibilities,
            licenses,
            license_not_applicable: explanation,
        });
    }
    Ok(out)
}

fn confirmation(input: &StartInput, order: &StartOrder) -> Result<String, AuthError> {
    let exact = encode(&(input, order))?;
    Ok(URL_SAFE_NO_PAD.encode(crypto::hash("contract-start-preview", &exact)))
}

async fn build_order(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    input: &StartInput,
    row: &StoredCommercialVersion,
    contract: &Contract,
    now: OffsetDateTime,
) -> Result<StartOrder, AuthError> {
    if input.contract_version != row.version {
        return Err(record_conflict());
    }
    if contract.instrument_state() != InstrumentState::Formalized {
        return Err(invalid(
            "Formalize o instrumento antes de autorizar a execução. Um orçamento aprovado não é uma ordem de início.",
        ));
    }
    let number = input.number.trim();
    if !(1..=80).contains(&number.chars().count())
        || number.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(invalid(
            "Informe o número que consta na ordem, com até 80 caracteres.",
        ));
    }
    let why = reason(&input.reason)?.to_owned();
    let scope = contract.id().as_uuid();
    let draft = contract.draft();
    let schedule = tx
        .execution_schedule_approved(a.tenant, scope, input.starts_on.as_naive_date())
        .await?
        .ok_or_else(|| {
            invalid("Aprove o cronograma que cobre esta data antes de autorizar a execução.")
        })?;
    if schedule.version != input.schedule_version {
        return Err(record_conflict());
    }
    if (draft.regime == ContractRegime::GlobalPrice) != schedule.global_plan_version.is_some() {
        return Err(invalid(
            "O cronograma precisa estar vinculado à decomposição global aplicável a este contrato.",
        ));
    }
    let window = ExecutionWindow::check(
        draft.dates,
        input.issued_on,
        input.starts_on,
        (civil(schedule.starts_on)?, civil(schedule.ends_on)?),
        today(now)?,
    )
    .map_err(|e| invalid(e.to_string()))?;
    let doc_ref = input.document;
    let document = tx
        .contract_start_documents(
            a.tenant,
            scope,
            Some((doc_ref.id.as_uuid(), doc_ref.version)),
        )
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| {
            invalid("Vincule a versão aceita do PDF contratual da ordem neste contrato.")
        })?;
    let client_id = draft.parties.client.id;
    let client = party(tx, a.tenant, client_id).await?;
    let contractor = if let Some(reference) = draft.parties.contractor {
        Some(StartChoice {
            id: reference.id,
            label: party(tx, a.tenant, reference.id).await?.name,
        })
    } else {
        None
    };
    if !a.snapshot.commercial_rights().iter().any(|g| {
        g.scope.id == scope
            && g.role == AccessRole::Manager
            && a.snapshot.permits(
                g.user_id,
                scope,
                AccessAction::EditContractRecord,
                zero(),
                now,
            )
            && a.snapshot
                .permits(g.user_id, scope, AccessAction::View, zero(), now)
    }) {
        return Err(invalid(
            "Vincule um gestor vigente ao contrato antes de autorizar o início.",
        ));
    }
    let choices = work_choices(tx, a, contract).await?;
    let works = review_works(tx, a, contract, choices, input).await?;
    Ok(StartOrder {
        number: number.to_owned(),
        contract: StartChoice {
            id: contract.id(),
            label: contract_label(contract),
        },
        contract_version: row.version,
        schedule_version: schedule.version,
        window,
        value: draft.declared_value,
        regime: draft.regime,
        client: StartChoice {
            id: client_id,
            label: client.name,
        },
        contractor,
        document: doc(document)?,
        author: typed::<ActorId>(a.actor.id)?,
        reason: why,
        works,
    })
}

impl AuthService {
    pub async fn contract_start_workspace(
        &self,
        token: &str,
        contract: Option<EntityId>,
    ) -> Result<StartWorkspace, AuthError> {
        self.contract_start_workspace_at(token, contract, None)
            .await
    }

    pub async fn contract_start_workspace_at(
        &self,
        token: &str,
        requested: Option<EntityId>,
        on: Option<CivilDate>,
    ) -> Result<StartWorkspace, AuthError> {
        self.limit("contract-start-read", token, 120, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let now = tx.now().await?;
        let day = today(now)?;
        let mut out = StartWorkspace {
            company: String::new(),
            context: None,
            csrf: self.csrf(token),
            today: day,
            contracts: vec![],
            detail: None,
        };
        if let Some(a) = a {
            let scopes = a
                .snapshot
                .scopes
                .iter()
                .filter(|s| {
                    staff(&a, a.actor.id, s.id, now) && a.permits(s.id, AccessAction::View, now)
                })
                .map(|s| s.id)
                .collect::<Vec<_>>();
            let existing = tx
                .commercial_list(a.tenant, CommercialKind::Contract, &scopes, None, 100)
                .await?;
            for row in existing {
                if let Some(scope) = a.snapshot.scopes.iter().find(|s| s.id == row.id) {
                    out.contracts.push(StartChoice {
                        id: typed(row.id)?,
                        label: scope.name.clone(),
                    });
                }
            }
            if let Some(id) = requested {
                let scope = id.as_uuid();
                if !scopes.contains(&scope) {
                    return Err(record_denied());
                }
                let row = tx
                    .commercial_current(a.tenant, CommercialKind::Contract, scope, scope, false)
                    .await?
                    .ok_or_else(record_denied)?;
                let contract = instrument(&row, &a, id)?;
                work_permissions(&a, &contract, now)?;
                let order: Option<StartOrder> = tx
                    .contract_start_order(a.tenant, scope)
                    .await?
                    .map(|row| decode(&row.payload))
                    .transpose()?;
                let draft = contract.draft();
                let original_start = draft.dates.execution.start_on;
                let schedule = tx
                    .execution_schedule_approved(
                        a.tenant,
                        scope,
                        on.unwrap_or(day.max(original_start)).as_naive_date(),
                    )
                    .await?
                    .map(|v| -> Result<_, AuthError> {
                        Ok(StartSchedule {
                            version: v.version,
                            starts_on: civil(v.starts_on)?,
                            ends_on: civil(v.ends_on)?,
                        })
                    })
                    .transpose()?;
                let documents = tx
                    .contract_start_documents(a.tenant, scope, None)
                    .await?
                    .into_iter()
                    .map(doc)
                    .collect::<Result<Vec<_>, _>>()?;
                let works = work_choices(&mut tx, &a, &contract).await?;
                let mut pending = Vec::new();
                if contract.instrument_state() != InstrumentState::Formalized {
                    pending.push("Formalize o instrumento em Contratação.".into());
                }
                if schedule.is_none() {
                    pending.push("Aprove um cronograma contratual para a data pretendida.".into());
                }
                if documents.is_empty() {
                    pending.push("Anexe o PDF da ordem ao contrato na área Documentos, como documento contratual ou evidência.".into());
                }
                let can_authorize = order.is_none()
                    && pending.is_empty()
                    && authorize_for(&a, scope, draft.declared_value, now).is_ok();
                let execution_state = match order.as_ref() {
                    _ if tx.contract_closed_on(a.tenant, scope).await?.is_some() => {
                        ExecutionState::Ended
                    }
                    Some(_)
                        if tx
                            .measurement_final_contract_complete(a.tenant, scope)
                            .await? =>
                    {
                        ExecutionState::Completed
                    }
                    Some(_)
                        if tx
                            .execution_contract_paused_on(a.tenant, scope, day.as_naive_date())
                            .await? =>
                    {
                        ExecutionState::Paused
                    }
                    Some(order) => order.window.state_on(day),
                    None => ExecutionState::NotStarted,
                };
                out.detail = Some(StartDetail {
                    contract_id: id,
                    contract_version: row.version,
                    label: contract_label(&contract),
                    status: execution_state,
                    valid_from: draft.dates.valid_from,
                    valid_to: draft.dates.valid_to,
                    original_start,
                    duration: draft.dates.execution.duration,
                    schedule,
                    documents,
                    works,
                    order,
                    pending,
                    can_authorize,
                });
                self.locked(&mut tx, token).await?;
                let now = tx.now().await?;
                a.require(scope, AccessAction::View, now)?;
                if !staff(&a, a.actor.id, scope, now) {
                    return Err(record_denied());
                }
                work_permissions(&a, &contract, now)?;
            }
            self.locked(&mut tx, token).await?;
            let final_now = tx.now().await?;
            if a.member_until.is_some_and(|until| until <= final_now)
                || out
                    .contracts
                    .iter()
                    .any(|c| !staff(&a, a.actor.id, c.id.as_uuid(), final_now))
            {
                return Err(record_denied());
            }
            out.context = Some(a.context);
            out.company = a.organization_name;
        }
        tx.commit().await?;
        Ok(out)
    }

    pub async fn contract_start_preview(
        &self,
        token: &str,
        input: &StartInput,
    ) -> Result<StartPreview, AuthError> {
        self.limit("contract-start-preview", token, 45, 60).await?;
        operation_id(&input.operation_key)?;
        let (mut tx, a) = self.record_access(token, Some(&input.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let scope = input.contract_id.as_uuid();
        let now = tx.now().await?;
        a.require(scope, AccessAction::AuthorizeContractStart, now)?;
        let row = tx
            .commercial_current(a.tenant, CommercialKind::Contract, scope, scope, false)
            .await?
            .ok_or_else(record_denied)?;
        let contract = instrument(&row, &a, input.contract_id)?;
        authorize_for(&a, scope, contract.draft().declared_value, now)?;
        work_permissions(&a, &contract, now)?;
        if tx.contract_start_order(a.tenant, scope).await?.is_some() {
            return Err(record_conflict());
        }
        let order = build_order(&mut tx, &a, input, &row, &contract, now).await?;
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        authorize_for(&a, scope, order.value, now)?;
        work_permissions(&a, &contract, now)?;
        let confirmation = confirmation(input, &order)?;
        tx.commit().await?;
        Ok(StartPreview {
            order,
            confirmation,
        })
    }

    pub async fn contract_start_confirm(
        &self,
        token: &str,
        command: StartConfirm,
    ) -> Result<StartReply, AuthError> {
        self.limit("contract-start-confirm", token, 30, 60).await?;
        let input = &command.input;
        let key = operation_id(&input.operation_key)?;
        let fingerprint = crypto::hash("contract-start-confirm", &encode(&command)?);
        let scope = input.contract_id.as_uuid();
        let (mut tx, a) = self.record_access(token, Some(&input.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        a.require(scope, AccessAction::AuthorizeContractStart, tx.now().await?)?;
        let row = tx
            .commercial_current(a.tenant, CommercialKind::Contract, scope, scope, true)
            .await?
            .ok_or_else(record_denied)?;
        let contract = instrument(&row, &a, input.contract_id)?;
        let now = tx.now().await?;
        authorize_for(&a, scope, contract.draft().declared_value, now)?;
        work_permissions(&a, &contract, now)?;
        if let Some(saved) = tx.contract_start_order(a.tenant, scope).await? {
            if saved.operation_key != key
                || saved.actor_id != a.actor.id
                || saved.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            let order = decode(&saved.payload)?;
            self.locked(&mut tx, token).await?;
            let now = tx.now().await?;
            authorize_for(&a, scope, contract.draft().declared_value, now)?;
            work_permissions(&a, &contract, now)?;
            tx.commit().await?;
            return Ok(StartReply {
                order,
                repeated: true,
            });
        }
        let order = build_order(&mut tx, &a, input, &row, &contract, now).await?;
        if confirmation(input, &order)? != command.confirmation {
            return Err(record_conflict());
        }
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        authorize_for(&a, scope, order.value, now)?;
        work_permissions(&a, &contract, now)?;
        let works = order
            .works
            .iter()
            .map(|w| w.work.id.as_uuid())
            .collect::<Vec<_>>();
        let payload = encode(&order)?;
        if !tx
            .contract_start_write(&StartWrite {
                tenant: a.tenant,
                contract: scope,
                contract_version: order.contract_version,
                schedule_version: order.schedule_version,
                actor: a.actor.id,
                key,
                fingerprint: &fingerprint,
                number: &order.number,
                issued_on: order.window.issued_on.as_naive_date(),
                starts_on: order.window.starts_on.as_naive_date(),
                ends_on: order.window.ends_on.as_naive_date(),
                document: order.document.reference.id.as_uuid(),
                document_version: order.document.reference.version,
                document_sha256: &order.document.sha256,
                payload: &payload,
                works: &works,
            })
            .await?
        {
            return Err(repeated_conflict());
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "contract_start_authorized",
            Some(scope),
            &format!(
                "Ordem {} · instrumento {} · cronograma {}",
                order.number, order.contract_version, order.schedule_version
            ),
        )
        .await?;
        let recipients = a
            .snapshot
            .commercial_rights()
            .iter()
            .filter(|g| g.scope.id == scope)
            .map(|g| g.user_id)
            .collect::<BTreeSet<_>>();
        for user in recipients {
            if staff(&a, user, scope, now)
                && works.iter().all(|work| {
                    a.snapshot
                        .permits(user, *work, AccessAction::View, zero(), now)
                })
            {
                tx.contract_start_notify(
                    a.tenant,
                    scope,
                    user,
                    key,
                    order.window.starts_on.as_naive_date(),
                )
                .await?;
            }
        }
        self.locked(&mut tx, token).await?;
        let latest = tx.now().await?;
        authorize_for(&a, scope, order.value, latest)?;
        work_permissions(&a, &contract, latest)?;
        tx.commit().await?;
        Ok(StartReply {
            order,
            repeated: false,
        })
    }
}
