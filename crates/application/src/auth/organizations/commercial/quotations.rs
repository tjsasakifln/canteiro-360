use super::*;
use canteiro_domain::{
    EntityVersion,
    access::{ApprovalRule, RecordedApproval, authorize_approval},
    quotes::*,
};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
pub(super) struct QuoteStored {
    pub request: QuoteRequest,
    pub proposals: Vec<QuoteProposal>,
    pub selected: Option<SelectedProposal>,
    pending: Option<PendingSelection>,
}

#[derive(Serialize, Deserialize)]
struct PendingSelection {
    intent: SelectionIntent,
    policy_version: i64,
    approvals: Vec<RecordedApproval>,
}

fn quote_error(error: QuoteError) -> AuthError {
    match error {
        QuoteError::NotInvited => record_denied(),
        QuoteError::StaleScope => record_conflict(),
        _ => invalid(error.to_string()),
    }
}
async fn validate_invitation(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    invitation: SupplierInvitation,
) -> Result<(), AuthError> {
    let party = active_party(tx, a.tenant, invitation.supplier_id).await?;
    let actor = tx
        .org_member(a.tenant, invitation.actor_id.as_uuid())
        .await?
        .filter(|m| m.effective)
        .ok_or_else(record_denied)?;
    if !party.roles.contains(&PartyRole::Supplier)
        || !party
            .contacts
            .iter()
            .any(|c| c.email.trim().eq_ignore_ascii_case(&actor.email))
    {
        return Err(invalid(
            "O fornecedor precisa ter cadastro ativo e e-mail de contato igual ao da conta convidada.",
        ));
    }
    Ok(())
}
fn requires_current_key(
    quote: &QuoteStored,
    row: &StoredCommercialVersion,
) -> Result<(), AuthError> {
    if quote.request.key().id.as_uuid() != row.id || quote.request.source().scope.id != row.scope_id
    {
        return Err(AuthError::unavailable());
    }
    Ok(())
}
async fn rule(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
) -> Result<(i64, ApprovalRule), AuthError> {
    let p = tx
        .access_policies(tenant)
        .await?
        .into_iter()
        .find(|p| p.scope_id == scope && p.action == AccessAction::ApproveChange.as_str())
        .ok_or_else(|| {
            invalid(
                "Configure a política de aprovação de alteração neste orçamento antes da escolha.",
            )
        })?;
    Ok((
        p.version,
        ApprovalRule {
            threshold: p.threshold.parse().map_err(|_| AuthError::unavailable())?,
            approvals_above_threshold: p
                .approvals_above_threshold
                .try_into()
                .map_err(|_| AuthError::unavailable())?,
            segregate_proposer: true, // A decisão comercial exige outro responsável.
        },
    ))
}

pub(super) async fn mutate(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    command: &CommercialCommand,
    row: Option<&StoredCommercialVersion>,
    now: OffsetDateTime,
    key: Uuid,
) -> Result<Mutation, AuthError> {
    use CommercialChange as C;
    let by = typed::<ActorId>(a.actor.id)?;
    let scope = budget_scope(a, command.scope_id.as_uuid());
    let on = civil(now)?;
    if let C::CreateQuote {
        budget_version,
        variation_id,
        opens_on,
        closes_on,
        invitations,
        publish_reference_prices,
    } = &command.change
    {
        if row.is_some() {
            return Err(record_conflict());
        }
        if invitations.len() > 50 || *closes_on < on {
            return Err(invalid("Confira o prazo e informe até 50 fornecedores."));
        }
        let budget = current_budget(tx, a.tenant, scope.id).await?;
        if i64::from(budget.revision) != *budget_version {
            return Err(record_conflict());
        }
        for invite in invitations {
            validate_invitation(tx, a, *invite).await?;
        }
        let request = QuoteRequest::from_budget(
            QuoteRequestInput {
                key: QuoteKey {
                    id: command.entity_id,
                    version: EntityVersion::new(1).expect("versão válida"),
                },
                scope,
                initiator: by,
                variation_id: variation_id.clone(),
                opens_on: *opens_on,
                closes_on: *closes_on,
                invitations: invitations.clone(),
                publish_reference_prices: *publish_reference_prices,
            },
            &budget,
        )
        .map_err(quote_error)?;
        return Mutation::new(&QuoteStored {
            request,
            proposals: vec![],
            selected: None,
            pending: None,
        });
    }
    let row = row.ok_or_else(record_denied)?;
    let mut quote: QuoteStored = decode(&row.payload)?;
    requires_current_key(&quote, row)?;
    if quote.selected.is_some() {
        return Err(invalid(
            "Esta cotação já tem escolha aprovada. Abra outra cotação se o escopo mudou.",
        ));
    }
    let is_supplier = quote
        .request
        .invited_actor_ids()
        .any(|id| id.as_uuid() == a.actor.id);
    if is_supplier != matches!(command.change, C::SubmitProposal { .. }) {
        return Err(record_denied());
    }
    let budget = current_budget(tx, a.tenant, scope.id).await?;
    if let C::ReconfirmQuote {
        budget_version,
        opens_on,
        closes_on,
    } = &command.change
    {
        if i64::from(budget.revision) != *budget_version {
            return Err(record_conflict());
        }
        if *closes_on < on {
            return Err(invalid("O prazo de resposta não pode estar encerrado."));
        }
        for invite in quote.request.invitations() {
            validate_invitation(tx, a, *invite).await?;
        }
        quote.request = quote
            .request
            .copy_reconfirm(&budget, by, *opens_on, *closes_on)
            .map_err(quote_error)?;
        quote.proposals.clear();
        quote.pending = None;
        return Mutation::new(&quote);
    }
    let source = QuoteSource::from_budget(scope, &budget, &quote.request.source().variation_id)
        .map_err(quote_error)?;
    match &command.change {
        C::SubmitProposal {
            valid_until,
            lead_time_days,
            items,
            exclusions,
            attachments,
        } => {
            let round = quote.request.key();
            if command.expected_version != Some(round.version.get()) {
                return Err(record_conflict());
            }
            let invitation = quote
                .request
                .invitations()
                .iter()
                .find(|i| i.actor_id == by)
                .ok_or_else(record_denied)?;
            validate_invitation(tx, a, *invitation).await?;
            if attachments.len() > 20 {
                return Err(invalid("Associe até 20 documentos à proposta."));
            }
            let mut verified = BTreeSet::new();
            for attachment in attachments {
                let document = tx
                    .commercial_document_reference(
                        a.tenant,
                        attachment.document_id.as_uuid(),
                        attachment.version.get(),
                    )
                    .await?
                    .ok_or_else(record_denied)?;
                a.require(document.scope_id, AccessAction::View, now)?;
                if document.created_by != a.actor.id
                    || document.scope_id == scope.id
                    || quote.request.invitations().iter().any(|other| {
                        other.actor_id != by
                            && a.snapshot.permits(
                                other.actor_id.as_uuid(),
                                document.scope_id,
                                AccessAction::View,
                                zero(),
                                now,
                            )
                    })
                {
                    return Err(record_denied());
                }
                if !tx
                    .commercial_protect_attachment(
                        a.tenant,
                        attachment.document_id.as_uuid(),
                        attachment.version.get(),
                        a.actor.id,
                    )
                    .await?
                {
                    return Err(record_denied());
                }
                verified.insert(*attachment);
            }
            let proposal = quote
                .request
                .submit(
                    by,
                    &source,
                    on,
                    ProposalInput {
                        id: typed(key)?,
                        request: round,
                        valid_until: *valid_until,
                        lead_time_days: *lead_time_days,
                        items: items.clone(),
                        exclusions: exclusions.clone(),
                        attachments: attachments.clone(),
                    },
                    &verified,
                )
                .map_err(quote_error)?;
            quote
                .proposals
                .retain(|p| p.supplier_id() != proposal.supplier_id());
            quote.proposals.push(proposal);
            quote.pending = None; // Nova proposta pede nova comparação e decisão.
        }
        C::ProposeSupplier {
            proposal_id,
            acknowledged_exclusions,
        } => {
            let proposal = quote
                .proposals
                .iter()
                .find(|p| p.id() == *proposal_id)
                .ok_or_else(record_denied)?;
            let (policy_version, rule) = rule(tx, a.tenant, scope.id).await?;
            let intent = SelectionIntent {
                id: typed(key)?,
                version: EntityVersion::new(row.version).map_err(|_| record_conflict())?,
                quote: quote.request.key(),
                proposal_id: *proposal_id,
                proposer: by,
                reason: command.reason.trim().to_owned(),
                acknowledged_exclusions: *acknowledged_exclusions,
            };
            quote
                .request
                .selection_context(&source, proposal, &intent, on, rule)
                .map_err(quote_error)?;
            quote.pending = Some(PendingSelection {
                intent,
                policy_version,
                approvals: vec![],
            });
        }
        C::SelectSupplier => {
            let pending = quote.pending.as_mut().ok_or_else(|| {
                invalid("Registre primeiro uma escolha justificada para aprovação.")
            })?;
            let proposal = quote
                .proposals
                .iter()
                .find(|p| p.id() == pending.intent.proposal_id)
                .ok_or_else(record_conflict)?;
            let (policy_version, rule) = rule(tx, a.tenant, scope.id).await?;
            if policy_version != pending.policy_version {
                return Err(invalid(
                    "A política mudou. Registre a escolha novamente com a política vigente.",
                ));
            }
            let now = tx.now().await?;
            let on = civil(now)?;
            let context = quote
                .request
                .selection_context(&source, proposal, &pending.intent, on, rule)
                .map_err(quote_error)?;
            let grants = a.snapshot.commercial_rights();
            let grant = grants.iter().filter(|g| g.user_id == a.actor.id).find(|g| {
                let source = g.source_grant_id.and_then(|id| grants.iter().find(|r| r.id == id));
                authorize_approval(&context, g, source, a.actor.id, now).is_ok()
            }).ok_or_else(|| invalid("Sua alçada não permite decidir este valor ou a decisão exige outra pessoa."))?;
            // Uma pessoa pode renovar sua decisão se seu vínculo mudou, mas não contar duas vezes.
            pending
                .approvals
                .retain(|signature| signature.actor_id != a.actor.id);
            pending.approvals.push(RecordedApproval {
                proposal_id: context.proposal_id,
                actor_id: a.actor.id,
                grant_id: grant.id,
                version: context.version,
            });
            match quote.request.select(
                &source,
                proposal,
                pending.intent.clone(),
                SelectionApproval {
                    on,
                    now: instant(now)?,
                    rule,
                    approvals: &pending.approvals,
                    grants,
                },
            ) {
                Ok(selected) => {
                    quote.selected = Some(selected);
                    quote.pending = None;
                }
                Err(QuoteError::InsufficientApprovals) => {}
                Err(other) => return Err(quote_error(other)),
            }
        }
        _ => return Err(record_denied()),
    }
    Mutation::new(&quote)
}

impl AuthService {
    pub async fn commercial_quote(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope: EntityId,
        id: EntityId,
    ) -> Result<QuoteView, AuthError> {
        self.limit("commercial-quote", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        require_kind(&a, scope.as_uuid(), "budget")?;
        let row = tx
            .commercial_current(
                a.tenant,
                CommercialKind::Quote,
                scope.as_uuid(),
                id.as_uuid(),
                false,
            )
            .await?
            .ok_or_else(record_denied)?;
        let quote: QuoteStored = decode(&row.payload)?;
        requires_current_key(&quote, &row)?;
        let by: ActorId = typed(a.actor.id)?;
        if let Ok(supplier) = quote.request.supplier_view(by) {
            let own = quote
                .proposals
                .iter()
                .find_map(|p| quote.request.supplier_proposal(by, p).ok());
            let invitation = quote
                .request
                .invitations()
                .iter()
                .find(|i| i.actor_id == by)
                .ok_or_else(record_denied)?;
            validate_invitation(&mut tx, &a, *invitation).await?;
            let budget = current_budget(&mut tx, a.tenant, scope.as_uuid()).await?;
            self.locked(&mut tx, token).await?;
            let now = tx.now().await?;
            if a.member_until.is_some_and(|until| until <= now) {
                return Err(record_denied());
            }
            let on = civil(now)?;
            let open = quote.selected.is_none()
                && quote.request.source().revision == budget.revision
                && (supplier.opens_on..=supplier.closes_on).contains(&on);
            tx.commit().await?;
            return Ok(QuoteView::Supplier(SupplierQuoteView {
                quote: supplier,
                own_proposal: own.map(|p| p.terms.clone()),
                open,
            }));
        }
        let now = tx.now().await?;
        if !staff_view(&a, scope.as_uuid(), now) {
            return Err(record_denied());
        }
        let budget = current_budget(&mut tx, a.tenant, scope.as_uuid()).await?;
        let stable = budget.revision == quote.request.source().revision;
        let proposals = if stable {
            let source = QuoteSource::from_budget(
                budget_scope(&a, scope.as_uuid()),
                &budget,
                &quote.request.source().variation_id,
            )
            .map_err(quote_error)?;
            quote
                .request
                .compare(&source, &quote.proposals, civil(now)?)
                .map_err(quote_error)?
        } else {
            vec![]
        };
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        if !staff_view(&a, scope.as_uuid(), now) {
            return Err(record_denied());
        }
        let info = BuyerQuote {
            version: row.version,
            scope_id: scope,
            id,
            budget_version: quote.request.source().revision,
            live_budget_version: budget.revision,
            variation_id: quote.request.source().variation_id.clone(),
            proposals,
            selection: quote.selected.map(Box::new),
            pending_reason: quote.pending.as_ref().map(|p| p.intent.reason.clone()),
            pending_proposal: quote.pending.as_ref().map(|p| p.intent.proposal_id),
            can_edit: a.permits(scope.as_uuid(), AccessAction::EditBudget, now),
            can_decide: a.permits(scope.as_uuid(), AccessAction::ApproveChange, now),
        };
        tx.commit().await?;
        Ok(QuoteView::Buyer(info))
    }
}

impl AuthService {
    pub async fn commercial_attachment(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope: EntityId,
        id: EntityId,
        attachment: ProposalAttachment,
    ) -> Result<super::super::documents::DocumentDownload, AuthError> {
        use sha2::{Digest, Sha256};
        self.limit("commercial-attachment", token, 60, 60).await?;
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        require_kind(&a, scope.as_uuid(), "budget")?;
        if !staff_view(&a, scope.as_uuid(), tx.now().await?) {
            return Err(record_denied());
        }
        let row = tx
            .commercial_current(
                a.tenant,
                CommercialKind::Quote,
                scope.as_uuid(),
                id.as_uuid(),
                false,
            )
            .await?
            .ok_or_else(record_denied)?;
        let quote: QuoteStored = decode(&row.payload)?;
        requires_current_key(&quote, &row)?;
        if quote
            .request
            .invited_actor_ids()
            .any(|actor| actor.as_uuid() == a.actor.id)
        {
            return Err(record_denied());
        }
        let owner = quote
            .proposals
            .iter()
            .find_map(|p| p.attachment_owner(attachment))
            .ok_or_else(record_denied)?;
        let row = tx
            .commercial_attachment_for_buyer(
                a.tenant,
                scope.as_uuid(),
                id.as_uuid(),
                attachment.document_id.as_uuid(),
                attachment.version.get(),
            )
            .await?
            .filter(|r| r.created_by == owner.as_uuid())
            .ok_or_else(record_denied)?;
        if format!("{:x}", Sha256::digest(&row.content)) != row.sha256 {
            return Err(AuthError::unavailable());
        }
        self.locked(&mut tx, token).await?;
        if !staff_view(&a, scope.as_uuid(), tx.now().await?) {
            return Err(record_denied());
        }
        tx.commit().await?;
        Ok(super::super::documents::DocumentDownload {
            content: row.content,
            content_type: row.content_type,
            file_name: row.file_name,
            sha256: row.sha256,
            preview: false,
        })
    }
}
