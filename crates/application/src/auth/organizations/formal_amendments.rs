//! #40. Aplica uma proposta liberada uma única vez. O contrato assinado, as
//! medições e seus preços permanecem nas versões em que foram gravados.
use super::{
    contract_start::today,
    measurement_review::evidence::verified_document,
    pre_amendments::{self, released_proposal},
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use canteiro_contracts::{formal_amendments::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    access::AccessAction,
    contracts::{Contract, ContractRegime},
    formal_amendments::{AmendmentWindow, FormalAmendment, WorkEffects, resolve_effects},
    measurement_calculation::EconomicInstrument,
    pre_amendments::LineChange,
};
use canteiro_persistence::{
    formal_amendments::{FormalAmendmentWrite, StoredFormalAmendment},
    measurement_review::ReviewScope,
};
use std::collections::BTreeSet;

fn entity(id: Uuid) -> Result<EntityId, AuthError> {
    EntityId::from_uuid(id).map_err(|_| AuthError::unavailable())
}
fn civil(day: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(day).map_err(|_| AuthError::unavailable())
}
fn act(row: &StoredFormalAmendment) -> Result<FormalAmendment, AuthError> {
    let value: FormalAmendment =
        serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?;
    if value.sequence != row.sequence
        || value.instrument.id.as_uuid() != row.id
        || value.proposal.as_uuid() != row.proposal_id
        || value.instrument.effective_on.as_naive_date() != row.effective_on
    {
        return Err(AuthError::unavailable());
    }
    Ok(value)
}

/// Histórico formal na ordem de aplicação. O chamador já autorizou o contrato.
pub(super) async fn amendments(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Vec<FormalAmendment>, AuthError> {
    tx.formal_amendments(tenant, contract)
        .await?
        .iter()
        .map(act)
        .collect()
}

/// Posição contratual vigente. Serve a novas propostas, prazos e cronogramas,
/// nunca ao recálculo de uma medição anterior.
pub(super) async fn amended_contract(
    tx: &mut AuthTransaction,
    contract: Contract,
) -> Result<Contract, AuthError> {
    let acts = amendments(tx, contract.tenant().as_uuid(), contract.id().as_uuid()).await?;
    contract.amended(&acts).map_err(|e| invalid(e.to_string()))
}

fn require(a: &RecordAccess, contract: Uuid, now: OffsetDateTime) -> Result<(), AuthError> {
    require_mfa(&a.actor)?;
    a.require(contract, AccessAction::EditContractRecord, now)
}

async fn window(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: &Contract,
    acts: &[FormalAmendment],
    now: OffsetDateTime,
) -> Result<AmendmentWindow, AuthError> {
    let last = tx
        .contract_last_definitive_end(tenant, contract.id().as_uuid())
        .await?
        .map(civil)
        .transpose()?;
    let dates = contract.draft().dates;
    AmendmentWindow::new(
        dates.valid_from,
        dates.valid_to,
        last,
        acts.last().map(|a| a.instrument.effective_on),
        today(now)?,
    )
    .map_err(|e| invalid(e.to_string()))
}

async fn prepare(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    request: &FormalizeRequest,
    now: OffsetDateTime,
) -> Result<FormalAmendment, AuthError> {
    reason(&request.reason)?;
    // O bloqueio do contrato serializa aditivos, cronogramas e propostas.
    let (version, contract) =
        pre_amendments::instrument(tx, a, request.contract, now, true).await?;
    if version != request.contract_version {
        return Err(record_conflict());
    }
    let id = contract.id().as_uuid();
    let acts = amendments(tx, a.tenant, id).await?;
    if acts.iter().any(|act| act.proposal == request.proposal) {
        return Err(AuthError::new(
            AuthErrorKind::Conflict,
            "amendment_already_applied",
            "Esta proposta já foi incorporada por um aditivo. Valores e prazos não serão somados novamente.",
        ));
    }
    let released = released_proposal(
        tx,
        a,
        &contract,
        request.proposal,
        request.proposal_version,
        now,
    )
    .await?;
    for work in &released.calculation.works {
        if tx
            .measurement_start_window(a.tenant, id, work.as_uuid())
            .await?
            .is_none()
        {
            return Err(invalid(
                "Registre a ordem de início do contrato antes de formalizar o aditivo.",
            ));
        }
    }
    window(tx, a.tenant, &contract, &acts, now)
        .await?
        .require(request.effective_on)
        .map_err(|e| invalid(e.to_string()))?;
    let document = tx
        .measurement_review_document(
            ReviewScope {
                tenant: a.tenant,
                contract: id,
                work: released
                    .calculation
                    .works
                    .first()
                    .ok_or_else(AuthError::unavailable)?
                    .as_uuid(),
            },
            request.document.id.as_uuid(),
            request.document.version.get(),
        )
        .await?
        .ok_or_else(|| {
            invalid("Selecione o PDF do aditivo assinado entre os documentos deste contrato.")
        })?;
    let document = verified_document(document)?;
    let instrument = EconomicInstrument {
        // A identidade nasce na confirmação. A prévia usa a da proposta.
        id: request.proposal,
        version: EntityVersion::INITIAL,
        effective_on: request.effective_on,
    };
    let index_sources = released
        .input
        .groups
        .iter()
        .flat_map(|g| g.lines.iter().map(move |line| (g.work, line)))
        .filter_map(|(work, line)| match line {
            LineChange::NewService(s) => s
                .index_source
                .clone()
                .map(|source| (format!("{work}/{}", s.code), source)),
            _ => None,
        })
        .collect();
    let mut act = FormalAmendment {
        sequence: i64::try_from(acts.len()).map_err(|_| AuthError::unavailable())? + 1,
        instrument,
        proposal: request.proposal,
        proposal_version: request.proposal_version,
        document,
        title: released.input.title.clone(),
        calculation: released.calculation,
        index_sources,
        works: vec![],
        residuals: vec![],
    };
    resolve(tx, a, &contract, &acts, &mut act, &request.stage_acceptance).await?;
    Ok(act)
}

async fn resolve(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    acts: &[FormalAmendment],
    act: &mut FormalAmendment,
    acceptance: &str,
) -> Result<(), AuthError> {
    act.works.clear();
    act.residuals.clear();
    if contract.draft().regime == ContractRegime::DirectAdministration {
        return Ok(());
    }
    let works = act
        .calculation
        .lines
        .iter()
        .map(|line| line.work)
        .collect::<BTreeSet<_>>();
    for work in works {
        let (basis, recognized) = measurement_workbench::current_basis(
            tx,
            a.tenant,
            contract.id().as_uuid(),
            work,
            acts,
            act.instrument.effective_on,
        )
        .await?;
        let (effects, residuals) = resolve_effects(
            &basis,
            recognized.as_ref(),
            &act.calculation.lines,
            act.instrument,
            acceptance,
        )
        .map_err(|e| invalid(e.to_string()))?;
        // Aplicar já na prévia impede formalizar um segmento que a próxima
        // medição não conseguiria usar.
        basis
            .with_amendment(act.instrument, act.instrument.effective_on, &effects)
            .map_err(|e| invalid(e.to_string()))?;
        act.works.push(WorkEffects { work, effects });
        act.residuals.extend(residuals);
    }
    Ok(())
}

fn proof(
    actor: Uuid,
    request: &FormalizeRequest,
    act: &FormalAmendment,
) -> Result<String, AuthError> {
    let data =
        serde_json::to_string(&(actor, request, act)).map_err(|_| AuthError::unavailable())?;
    Ok(URL_SAFE_NO_PAD.encode(crypto::hash("formal-amendment-preview-v1", &data)))
}

impl AuthService {
    pub async fn formal_amendment_preview(
        &self,
        token: &str,
        request: &FormalizeRequest,
    ) -> Result<FormalizePreview, AuthError> {
        self.limit("formal-amendment-preview", token, 60, 60)
            .await?;
        let (mut tx, a) = self.record_access(token, Some(&request.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        require(&a, request.contract.as_uuid(), now)?;
        let act = prepare(&mut tx, &a, request, now).await?;
        let confirmation = proof(a.actor.id, request, &act)?;
        self.record_revalidate(
            &mut tx,
            token,
            &a,
            request.contract.as_uuid(),
            AccessAction::EditContractRecord,
        )
        .await?;
        tx.commit().await?;
        Ok(FormalizePreview { act, confirmation })
    }

    pub async fn formal_amendment_execute(
        &self,
        token: &str,
        command: FormalizeCommand,
    ) -> Result<FormalizeReceipt, AuthError> {
        self.limit("formal-amendment-act", token, 30, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let request = &command.request;
        let why = reason(&request.reason)?;
        let fingerprint = crypto::hash(
            "formal-amendment-act-v1",
            &serde_json::to_string(&command).map_err(|_| AuthError::unavailable())?,
        );
        let (mut tx, a) = self.record_access(token, Some(&request.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let contract = request.contract.as_uuid();
        let now = tx.now().await?;
        require(&a, contract, now)?;
        tx.commercial_current(
            a.tenant,
            canteiro_persistence::commercial::CommercialKind::Contract,
            contract,
            contract,
            true,
        )
        .await?
        .ok_or_else(record_denied)?;
        if let Some(saved) = tx.formal_amendment_operation(a.tenant, operation).await? {
            if saved.actor_id != a.actor.id
                || saved.fingerprint != fingerprint
                || saved.proposal_id != request.proposal.as_uuid()
            {
                return Err(repeated_conflict());
            }
            self.record_revalidate(
                &mut tx,
                token,
                &a,
                contract,
                AccessAction::EditContractRecord,
            )
            .await?;
            tx.commit().await?;
            return Ok(FormalizeReceipt {
                id: entity(saved.id)?,
                sequence: saved.sequence,
                repeated: true,
            });
        }
        let mut act = prepare(&mut tx, &a, request, now).await?;
        if proof(a.actor.id, request, &act)? != command.confirmation {
            return Err(AuthError::new(
                AuthErrorKind::Conflict,
                "amendment_preview_changed",
                "O contrato, a medição ou a proposta mudou depois da prévia. Confira os efeitos novamente antes de aplicar.",
            ));
        }
        act.instrument.id = entity(Uuid::new_v4())?;
        let (_, view) =
            pre_amendments::instrument(&mut tx, &a, request.contract, now, false).await?;
        let previous = amendments(&mut tx, a.tenant, contract).await?;
        resolve(
            &mut tx,
            &a,
            &view,
            &previous,
            &mut act,
            &request.stage_acceptance,
        )
        .await?;
        let payload = serde_json::to_string(&act).map_err(|_| AuthError::unavailable())?;
        self.record_revalidate(
            &mut tx,
            token,
            &a,
            contract,
            AccessAction::EditContractRecord,
        )
        .await?;
        super::implantation::act_guard_for(&mut tx, a.tenant, contract, None, "aditivos").await?;
        tx.formal_amendment_insert(FormalAmendmentWrite {
            tenant: a.tenant,
            contract,
            contract_version: request.contract_version.get(),
            sequence: act.sequence,
            id: act.instrument.id.as_uuid(),
            proposal: act.proposal.as_uuid(),
            proposal_version: act.proposal_version.get(),
            effective_on: act.instrument.effective_on.as_naive_date(),
            valid_until: act.calculation.proposed_valid_until.as_naive_date(),
            document: (
                act.document.reference.id.as_uuid(),
                act.document.reference.version.get(),
                &act.document.sha256,
            ),
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
            reason: why,
            payload: &payload,
            deadlines: act
                .calculation
                .deadlines
                .iter()
                .map(|d| {
                    (
                        d.work.as_uuid(),
                        d.previous_end.as_naive_date(),
                        d.proposed_end.as_naive_date(),
                    )
                })
                .collect(),
        })
        .await?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "aditivo_formalizado",
            Some(contract),
            &format!(
                "Aditivo {} eficaz em {}. Valor vigente {}. Vigência até {}.",
                act.sequence,
                act.instrument.effective_on,
                act.calculation.proposed_total,
                act.calculation.proposed_valid_until
            ),
        )
        .await?;
        tx.commit().await?;
        Ok(FormalizeReceipt {
            id: act.instrument.id,
            sequence: act.sequence,
            repeated: false,
        })
    }

    pub async fn formal_amendment_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<FormalAmendmentPage, AuthError> {
        self.limit("formal-amendment-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = FormalAmendmentPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            contracts: vec![],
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
        let scopes = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "contract" && a.permits(s.id, AccessAction::View, now))
            .map(|s| s.id)
            .collect::<Vec<_>>();
        page.contracts = tx
            .pre_amendment_contract_choices(a.tenant, &scopes)
            .await?
            .into_iter()
            .map(|(id, label)| Ok((entity(id)?, label)))
            .collect::<Result<_, AuthError>>()?;
        if let Some(id) = selected {
            page.detail = Some(detail(&mut tx, &a, id, now).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    now: OffsetDateTime,
) -> Result<FormalAmendmentDetail, AuthError> {
    let scope = id.as_uuid();
    let (version, original) = pre_amendments::signed_instrument(tx, a, id, now, false).await?;
    let rows = tx.formal_amendments(a.tenant, scope).await?;
    let acts = rows.iter().map(act).collect::<Result<Vec<_>, _>>()?;
    let current = original
        .clone()
        .amended(&acts)
        .map_err(|e| invalid(e.to_string()))?;
    let ids = original
        .draft()
        .work_allocations
        .iter()
        .map(|w| w.work.id.as_uuid())
        .collect::<Vec<_>>();
    // O instrumento reúne valores de todas as obras. Sem acesso a cada uma,
    // não há detalhe parcial a exibir.
    if ids.iter().any(|w| !a.permits(*w, AccessAction::View, now)) {
        return Err(record_denied());
    }
    let mut works = Vec::new();
    for (work, name) in tx.work_diary_works(a.tenant, &ids).await? {
        if let Some(start) = tx.measurement_start_window(a.tenant, scope, work).await? {
            let end = tx
                .execution_window_end(a.tenant, scope, work)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            works.push(FormalWork {
                id: entity(work)?,
                name,
                original_end: civil(start.ends_on)?,
                current_end: civil(end)?,
            });
        }
    }
    let may_formalize = require(a, scope, now).is_ok() && works.len() == ids.len();
    let applied = acts.iter().map(|x| x.proposal).collect::<BTreeSet<_>>();
    let mut released = Vec::new();
    for row in tx.pre_amendment_list(a.tenant, scope, &ids).await? {
        let proposal = entity(row.id)?;
        if row.state == "released" && !applied.contains(&proposal) {
            released.push(ReleasedProposal {
                id: proposal,
                version: EntityVersion::new(row.version).map_err(|_| AuthError::unavailable())?,
                title: row.title,
            });
        }
    }
    let documents = if may_formalize {
        tx.measurement_review_documents(ReviewScope {
            tenant: a.tenant,
            contract: scope,
            work: *ids.first().ok_or_else(AuthError::unavailable)?,
        })
        .await?
        .into_iter()
        .map(verified_document)
        .collect::<Result<_, _>>()?
    } else {
        vec![]
    };
    Ok(FormalAmendmentDetail {
        id,
        version,
        name: original.draft().object.clone(),
        global: original.draft().regime == ContractRegime::GlobalPrice,
        original_value: original.draft().declared_value,
        current_value: current.draft().declared_value,
        original_valid_until: original.draft().dates.valid_to,
        current_valid_until: current.draft().dates.valid_to,
        works,
        window: window(tx, a.tenant, &current, &acts, now).await.ok(),
        released,
        documents,
        history: rows
            .into_iter()
            .zip(acts)
            .rev()
            .map(|(row, act)| AppliedAmendment {
                act,
                reason: row.reason,
                recorded_at: row.recorded_at.to_rfc3339(),
            })
            .collect(),
        may_formalize,
    })
}
