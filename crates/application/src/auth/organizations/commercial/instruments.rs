use super::*;
use canteiro_domain::{
    access::{ApprovalRule, PermissionRequest, authorize},
    budgets::{BudgetLine, BudgetState},
    contracts::{
        ApprovedBudgetSource, BudgetLink, Contract, ContractDraft, ContractError, ContractWork,
        TenantRef,
    },
    decimal::UnitPrice,
    portfolio::WorkInput,
};
use canteiro_persistence::commercial::ContractBudgetBinding;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
struct ContractStored {
    contract: Contract,
    quote: Option<SelectedQuoteRef>,
    #[serde(default)]
    formalization_policy: Option<FormalizationPolicy>,
}

#[derive(Serialize, Deserialize)]
struct FormalizationPolicy {
    version: i64,
    rule: ApprovalRule,
}

#[derive(Deserialize)]
struct ApprovalEvidence {
    approval_id: EntityId,
    approved_hash: String,
}

pub(super) struct PendingBinding {
    work: EntityId,
    budget: BudgetLink,
}

impl PendingBinding {
    pub(super) async fn save(
        self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        scope: Uuid,
        entity: Uuid,
        version: i64,
    ) -> Result<(), AuthError> {
        if tx
            .contract_budget_bind(&ContractBudgetBinding {
                tenant,
                contract_scope: scope,
                contract_id: entity,
                contract_version: version,
                work: self.work.as_uuid(),
                budget_scope: self.budget.scope.as_uuid(),
                budget_version: i64::from(self.budget.revision),
                variation: &self.budget.variation_id,
                approval_id: self.budget.approval_id.as_uuid(),
                approved_hash: &self.budget.approved_hash,
            })
            .await?
        {
            Ok(())
        } else {
            Err(record_conflict())
        }
    }
}

fn contract_error(error: ContractError) -> AuthError {
    match error {
        ContractError::Manager | ContractError::Scope => record_denied(),
        _ => invalid(error.to_string()),
    }
}

async fn checked_draft(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    scope: Uuid,
    draft: &ContractDraft,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    if draft.work_allocations.len() > 100 || draft.documents.len() > 100 {
        return Err(invalid(
            "Informe até 100 obras e 100 documentos por contrato.",
        ));
    }
    a.require(
        draft.policies.authority.id.as_uuid(),
        AccessAction::View,
        now,
    )?;
    if draft.policies.authority.id.as_uuid() != scope
        || draft.policies.authority.tenant.as_uuid() != a.tenant
    {
        return Err(invalid("Use a política de alçadas do próprio contrato."));
    }
    active_party(tx, a.tenant, draft.parties.client.id).await?;
    if let Some(contractor) = draft.parties.contractor {
        active_party(tx, a.tenant, contractor.id).await?;
    }
    for allocation in &draft.work_allocations {
        let work = allocation.work.id.as_uuid();
        require_kind(a, work, "work")?;
        a.require(work, AccessAction::View, now)?;
        let row = tx
            .portfolio_get(a.tenant, work)
            .await?
            .ok_or_else(record_denied)?;
        let input: WorkInput = decode(&row.data)?;
        if !input
            .contract_ids
            .iter()
            .any(|ref_id| id(ref_id).ok() == Some(scope))
        {
            return Err(invalid(
                "Antes de continuar, vincule o contrato à obra na Carteira.",
            ));
        }
    }
    for document in &draft.documents {
        let meta = tx
            .commercial_document_reference(
                a.tenant,
                document.document.id.as_uuid(),
                document.version.get(),
            )
            .await?
            .ok_or_else(record_denied)?;
        if meta.scope_id != scope || document.document.tenant.as_uuid() != a.tenant {
            return Err(record_denied());
        }
    }
    Ok(())
}

async fn quote_source(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    quote: SelectedQuoteRef,
    now: OffsetDateTime,
) -> Result<quotations::QuoteStored, AuthError> {
    let scope = quote.scope_id.as_uuid();
    require_kind(a, scope, "budget")?;
    if !staff_view(a, scope, now) {
        return Err(record_denied());
    }
    let row = tx
        .commercial_current(
            a.tenant,
            CommercialKind::Quote,
            scope,
            quote.id.as_uuid(),
            false,
        )
        .await?
        .ok_or_else(record_denied)?;
    if row.version != quote.version {
        return Err(record_conflict());
    }
    let source: quotations::QuoteStored = decode(&row.payload)?;
    if source.request.key().id != quote.id
        || source.request.source().scope.id != scope
        || source
            .request
            .invited_actor_ids()
            .any(|id| id.as_uuid() == a.actor.id)
    {
        return Err(record_denied());
    }
    Ok(source)
}

fn effective_managers(
    a: &RecordAccess,
    scope: Uuid,
    now: OffsetDateTime,
) -> Result<BTreeSet<ActorId>, AuthError> {
    let rights = a.snapshot.commercial_rights();
    rights
        .iter()
        .filter(|g| {
            g.scope.id == scope
                && g.scope.kind == ScopeKind::Contract
                && g.scope.tenant_id == a.tenant
                && g.role == AccessRole::Manager
        })
        .filter(|g| {
            let source = g
                .source_grant_id
                .and_then(|id| rights.iter().find(|r| r.id == id));
            authorize(
                g,
                source,
                &PermissionRequest {
                    actor_id: g.user_id,
                    scope: g.scope,
                    action: AccessAction::EditContractRecord,
                    amount: zero(),
                    at: now,
                },
            )
            .is_ok()
                && a.snapshot
                    .permits(g.user_id, scope, AccessAction::View, zero(), now)
        })
        .map(|g| typed::<ActorId>(g.user_id))
        .collect()
}

async fn formalization_policy(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
) -> Result<FormalizationPolicy, AuthError> {
    let policy = tx.access_policies(tenant).await?.into_iter()
        .find(|policy| policy.scope_id == scope && policy.action == AccessAction::ApproveChange.as_str())
        .ok_or_else(|| invalid("Configure a política de aprovação de alterações deste contrato antes de formalizar."))?;
    let rule = ApprovalRule {
        threshold: policy
            .threshold
            .parse()
            .map_err(|_| AuthError::unavailable())?,
        approvals_above_threshold: policy
            .approvals_above_threshold
            .try_into()
            .map_err(|_| AuthError::unavailable())?,
        segregate_proposer: policy.segregate_proposer,
    };
    rule.validate().map_err(|_| AuthError::unavailable())?;
    Ok(FormalizationPolicy {
        version: policy.version,
        rule,
    })
}

fn matching_quote_line(
    line: &BudgetLine,
    offered_price: Option<UnitPrice>,
    service: &canteiro_domain::contracts::ContractService,
) -> bool {
    line.id == service.budget_line_id
        && line.code == service.item
        && line.description == service.description
        && line.unit == service.unit
        && line.quantity == service.quantity
        && line.group == service.title
        && line.stage == service.stage
        && line.substage == service.substage
        && offered_price == Some(service.unit_price)
}

async fn check_quote_binding(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    selected_quote: SelectedQuoteRef,
    work: &ContractWork,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    let quote = quote_source(tx, a, selected_quote, now).await?;
    let selected = quote.selected.as_ref().ok_or_else(record_conflict)?;
    let source = &selected.source;
    if work.work().id != source.work_id {
        return Ok(()); // Outras obras têm suas próprias origens de orçamento.
    }
    let link = work.budget_link();
    if link.scope.as_uuid() != source.scope.id
        || link.variation_id != source.variation_id
        || link.revision < source.revision
    {
        return Err(invalid(
            "Vincule à obra a mesma variação e referência de orçamento da cotação escolhida.",
        ));
    }
    let row = tx
        .budget_version(a.tenant, source.scope.id, i64::from(source.revision))
        .await?
        .ok_or_else(record_conflict)?;
    let origin: BudgetRevision = decode(&row.payload)?;
    if origin.revision != source.revision || origin.budget_id != link.budget_id {
        return Err(AuthError::unavailable());
    }
    let variation = origin
        .variations
        .iter()
        .find(|variation| {
            variation.id == source.variation_id && variation.work_id == source.work_id
        })
        .ok_or_else(AuthError::unavailable)?;
    let history = origin
        .lines
        .iter()
        .filter(|line| line.variation_id == variation.id)
        .map(|line| (line.id.as_str(), line))
        .collect::<BTreeMap<_, _>>();
    let approved_on = civil(selected.decided_at.as_datetime())?;
    let chosen = quote
        .request
        .compare(source, &quote.proposals, approved_on)
        .map_err(|_| record_conflict())?
        .into_iter()
        .find(|p| {
            p.proposal_id == selected.decision.proposal_id && p.supplier_id == selected.supplier_id
        })
        .ok_or_else(record_conflict)?;
    let offered = chosen
        .items
        .into_iter()
        .map(|item| (item.item_id, item.unit_price))
        .collect::<BTreeMap<_, _>>();
    if variation.scope != work.scope_description()
        || !chosen.in_force
        || !chosen.omitted_items.is_empty()
        || history.len() != work.services().len()
        || offered.len() != work.services().len()
        || work.services().iter().any(|service| {
            let offered_price = offered.get(&service.budget_line_id).copied().flatten();
            !history
                .get(service.budget_line_id.as_str())
                .is_some_and(|original| matching_quote_line(original, offered_price, service))
        })
    {
        return Err(invalid(
            "O orçamento aprovado diverge dos serviços, das quantidades ou dos preços da proposta selecionada. Concilie a revisão antes de vincular.",
        ));
    }
    Ok(())
}

pub(super) async fn mutate(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    command: &CommercialCommand,
    row: Option<&StoredCommercialVersion>,
    now: OffsetDateTime,
) -> Result<Mutation, AuthError> {
    use CommercialChange as C;
    let scope = command.scope_id.as_uuid();
    let actor: ActorId = typed(a.actor.id)?;
    let tenant: TenantId = typed(a.tenant)?;
    if let C::CreateContract { draft, quote } = &command.change {
        if row.is_some() {
            return Err(record_conflict());
        }
        let mut draft = draft.as_ref().clone();
        draft.proposal = if let Some(quote) = quote {
            let source = quote_source(tx, a, *quote, now).await?;
            let picked = source
                .selected
                .ok_or_else(|| invalid("A cotação não tem escolha aprovada."))?;
            if draft.parties.contractor.map(|p| p.id) != Some(picked.supplier_id)
                || !draft
                    .work_allocations
                    .iter()
                    .any(|w| w.work.id == picked.source.work_id)
            {
                return Err(invalid(
                    "A obra e o fornecedor do contrato precisam coincidir com a cotação escolhida.",
                ));
            }
            Some(TenantRef {
                tenant,
                id: picked.decision.proposal_id,
            })
        } else {
            draft
                .documents
                .iter()
                .find(|d| {
                    matches!(
                        d.kind,
                        canteiro_domain::contracts::ContractDocumentKind::Proposal
                    )
                })
                .map(|d| d.document)
        };
        checked_draft(tx, a, scope, &draft, now).await?;
        if !tx
            .commercial_require_contract_manager(a.tenant, scope)
            .await?
        {
            return Err(invalid(
                "Antes de cadastrar, configure um gestor titular sem vencimento para este contrato.",
            ));
        }
        let year: u16 = civil(now)?
            .as_naive_date()
            .year()
            .try_into()
            .map_err(|_| AuthError::unavailable())?;
        let sequence = tx.commercial_next_contract_sequence(a.tenant, year).await?;
        let contract = Contract::create(tenant, command.entity_id, sequence, year, actor, draft)
            .map_err(contract_error)?;
        let mut mutation = Mutation::new(&ContractStored {
            contract,
            quote: *quote,
            formalization_policy: None,
        })?;
        mutation.contract_number = Some((year, sequence));
        return Ok(mutation);
    }
    let row = row.ok_or_else(record_denied)?;
    let mut state: ContractStored = decode(&row.payload)?;
    if state.contract.id() != command.entity_id || state.contract.tenant() != tenant {
        return Err(AuthError::unavailable());
    }
    state
        .contract
        .update_managers_from_authority(effective_managers(a, scope, now)?)
        .map_err(contract_error)?;
    let mut binding = None;
    match &command.change {
        C::UpdateContract { draft } => {
            let mut draft = draft.as_ref().clone();
            draft.proposal = if let Some(quote) = state.quote {
                let source = quote_source(tx, a, quote, now).await?;
                let selected = source.selected.ok_or_else(record_conflict)?;
                if draft.parties.contractor.map(|p| p.id) != Some(selected.supplier_id)
                    || !draft
                        .work_allocations
                        .iter()
                        .any(|w| w.work.id == selected.source.work_id)
                {
                    return Err(invalid(
                        "A obra e o fornecedor precisam manter o vínculo com a cotação de origem.",
                    ));
                }
                Some(TenantRef {
                    tenant,
                    id: selected.decision.proposal_id,
                })
            } else {
                draft
                    .documents
                    .iter()
                    .find(|d| {
                        matches!(
                            d.kind,
                            canteiro_domain::contracts::ContractDocumentKind::Proposal
                        )
                    })
                    .map(|d| d.document)
            };
            checked_draft(tx, a, scope, &draft, now).await?;
            state
                .contract
                .update_draft(actor, draft, command.reason.clone())
                .map_err(contract_error)?;
        }
        C::BindBudget {
            budget_scope,
            budget_version,
            variation_id,
            priced_on,
            origins,
            incidences,
        } => {
            let budget = budget_scope.as_uuid();
            require_kind(a, budget, "budget")?;
            a.require(budget, AccessAction::View, now)?;
            let current = current_budget(tx, a.tenant, budget).await?;
            if i64::from(current.revision) != *budget_version {
                return Err(record_conflict());
            }
            if current.status != BudgetState::Approved {
                return Err(invalid("A variação precisa estar em uma revisão aprovada."));
            }
            let approved = tx
                .budget_version(a.tenant, budget, *budget_version)
                .await?
                .ok_or_else(record_conflict)?;
            let evidence: ApprovalEvidence = serde_json::from_str(&approved.evidence)
                .map_err(|_| invalid("A aprovação ainda não tem evidência verificável. Confira e aprove esta revisão."))?;
            let work = ContractWork::from_approved_budget(
                ApprovedBudgetSource {
                    tenant,
                    scope: *budget_scope,
                    approval_id: evidence.approval_id,
                    approved_hash: evidence.approved_hash,
                    revision: &current,
                },
                variation_id,
                *priced_on,
                origins,
                incidences.clone(),
            )
            .map_err(contract_error)?;
            require_kind(a, work.work().id.as_uuid(), "work")?;
            a.require(work.work().id.as_uuid(), AccessAction::View, now)?;
            if let Some(quote) = state.quote {
                check_quote_binding(tx, a, quote, &work, now).await?;
            }
            binding = Some(PendingBinding {
                work: work.work().id,
                budget: work.budget_link().clone(),
            });
            state
                .contract
                .attach_work(actor, work)
                .map_err(contract_error)?;
        }
        C::Formalize => {
            checked_draft(tx, a, scope, state.contract.draft(), now).await?;
            let on = civil(now)?;
            if state
                .contract
                .draft()
                .dates
                .signed_on
                .is_some_and(|signed| signed > on)
            {
                return Err(invalid(
                    "A data de assinatura não pode ser futura ao registrar a formalização.",
                ));
            }
            let policy = formalization_policy(tx, a.tenant, scope).await?;
            state
                .contract
                .formalize(actor, instant(now)?)
                .map_err(contract_error)?;
            state.formalization_policy = Some(policy);
        }
        C::RecordPending { effective_on } => {
            state
                .contract
                .record_pending(actor, *effective_on, instant(now)?, command.reason.clone())
                .map_err(contract_error)?;
        }
        _ => return Err(record_denied()),
    }
    let code = state.contract.code();
    let mut mutation = Mutation::new(&state)?;
    mutation.budget_binding = binding;
    mutation.contract_number = Some((code.year, code.sequence));
    Ok(mutation)
}

impl AuthService {
    pub async fn commercial_contract(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope: EntityId,
    ) -> Result<ContractView, AuthError> {
        self.limit("commercial-contract", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let id = scope.as_uuid();
        require_kind(&a, id, "contract")?;
        if !staff_view(&a, id, tx.now().await?) {
            return Err(record_denied());
        }
        let row = tx
            .commercial_current(a.tenant, CommercialKind::Contract, id, id, false)
            .await?
            .ok_or_else(record_denied)?;
        let mut stored: ContractStored = decode(&row.payload)?;
        let order = tx.contract_start_order(a.tenant, id).await?;
        if stored.contract.id() != scope || stored.contract.tenant().as_uuid() != a.tenant {
            return Err(AuthError::unavailable());
        }
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        if !staff_view(&a, id, now) {
            return Err(record_denied());
        }
        stored
            .contract
            .update_managers_from_authority(effective_managers(&a, id, now)?)
            .map_err(contract_error)?;
        let editable = a.permits(id, AccessAction::EditContractRecord, now)
            && stored.contract.managers().contains(&typed(a.actor.id)?);
        use canteiro_domain::contracts::ExecutionState;
        let day = super::super::contract_start::today(now)?.as_naive_date();
        let execution_state = match order {
            _ if tx.contract_closed_on(a.tenant, id).await?.is_some() => ExecutionState::Ended,
            Some(_) if tx.measurement_final_contract_complete(a.tenant, id).await? => {
                ExecutionState::Completed
            }
            Some(order) if order.starts_on <= day => {
                if tx.execution_contract_paused_on(a.tenant, id, day).await? {
                    ExecutionState::Paused
                } else {
                    ExecutionState::InProgress
                }
            }
            Some(_) => ExecutionState::Authorized,
            None => ExecutionState::NotStarted,
        };
        let editable = editable && execution_state != ExecutionState::Ended;
        tx.commit().await?;
        Ok(ContractView {
            version: row.version,
            execution_state,
            contract: stored.contract,
            source_quote: stored.quote,
            editable,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canteiro_domain::{
        contracts::{ContractService, ServicePriceOrigin},
        units::MeasureUnit,
    };

    #[test]
    fn contracted_quote_line_needs_the_award_price_and_the_original_scope() {
        let quoted = BudgetLine {
            id: "item-ficticio".into(),
            variation_id: "variação fictícia".into(),
            group: "Título".into(),
            stage: "Etapa".into(),
            substage: "Subetapa".into(),
            code: "CAT-001".into(),
            description: "Instalação fictícia".into(),
            unit: MeasureUnit::Metre,
            quantity: "2".parse().unwrap(),
            price: "15".parse().unwrap(),
            catalog_id: None,
            catalog_edition: None,
            price_adjustment: None,
        };
        let mut contracted = ContractService {
            budget_line_id: quoted.id.clone(),
            title: quoted.group.clone(),
            stage: quoted.stage.clone(),
            substage: quoted.substage.clone(),
            item: quoted.code.clone(),
            description: quoted.description.clone(),
            quantity: quoted.quantity,
            unit: quoted.unit,
            unit_price: "12.50".parse().unwrap(),
            priced_on: "2027-03-01".parse().unwrap(),
            origin: ServicePriceOrigin::JustifiedBudgetPrice {
                justification: "Oferta vencedora fictícia".into(),
            },
            price_adjustment: None,
            amount: "25.00".parse().unwrap(),
            incidence: None,
        };
        let offered = Some("12.50".parse().unwrap());
        assert!(matching_quote_line(&quoted, offered, &contracted));
        assert!(!matching_quote_line(&quoted, None, &contracted));
        assert!(!matching_quote_line(
            &quoted,
            Some(quoted.price),
            &contracted
        ));
        contracted.quantity = "3".parse().unwrap();
        assert!(!matching_quote_line(&quoted, offered, &contracted));
        contracted.quantity = quoted.quantity;
        contracted.budget_line_id = "diferente".into();
        assert!(!matching_quote_line(&quoted, offered, &contracted));
    }
}
