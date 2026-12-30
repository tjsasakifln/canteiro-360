use super::*;

impl AuthService {
    pub async fn pre_amendment_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        contract_id: Option<EntityId>,
        proposal: Option<EntityId>,
    ) -> Result<AmendmentPage, AuthError> {
        self.limit("pre-amendment-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let now = tx.now().await?;
        let mut page = AmendmentPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            today: today(now)?,
            contracts: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if contract_id.is_some() || proposal.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization = a.organization_name.clone();
        let scopes = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "contract" && a.permits(s.id, AccessAction::View, now))
            .map(|s| s.id)
            .collect::<Vec<_>>();
        let visible = tx.pre_amendment_contract_choices(a.tenant, &scopes).await?;
        page.contracts = visible
            .into_iter()
            .map(|(id, label)| {
                Ok(Choice {
                    id: entity(id)?,
                    label,
                })
            })
            .collect::<Result<_, AuthError>>()?;
        let Some(id) = contract_id else {
            if proposal.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        let (version, contract) = instrument(&mut tx, &a, id, now, false).await?;
        page.detail = Some(contract_page(&mut tx, &a, &contract, version, proposal, now).await?);
        tx.commit().await?;
        Ok(page)
    }
}

async fn contract_page(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    current: EntityVersion,
    selected: Option<EntityId>,
    now: OffsetDateTime,
) -> Result<AmendmentContract, AuthError> {
    let id = contract.id();
    let ids = contract
        .draft()
        .work_allocations
        .iter()
        .map(|w| w.work.id.as_uuid())
        .filter(|&w| a.permits(w, AccessAction::View, now))
        .collect::<Vec<_>>();
    let names = tx.work_diary_works(a.tenant, &ids).await?;
    let allow_contract = allows(a, id.as_uuid(), AccessAction::ProposeChange, zero(), now);
    let mut works = Vec::new();
    for (raw, name) in names {
        let work = entity(raw)?;
        let may_propose =
            allow_contract && allows(a, raw, AccessAction::ProposeChange, zero(), now);
        let services = contract
            .works()
            .get(&work)
            .into_iter()
            .flat_map(|w| w.services())
            .filter(|s| s.incidence.is_none())
            .map(|s| AmendmentService {
                id: s.budget_line_id.clone(),
                code: s.item.clone(),
                group: s.title.clone(),
                label: s.description.clone(),
                quantity: s.quantity,
                unit: s.unit,
                price: s.unit_price,
                amount: s.amount,
            })
            .collect();
        let may_setup = may_configure_commission(a, id, work, now);
        let documents = if may_propose || may_setup {
            tx.measurement_review_documents(review_scope(a, id, work))
                .await?
                .into_iter()
                .map(verified_document)
                .collect::<Result<_, _>>()?
        } else {
            vec![]
        };
        let commission = if may_setup {
            let s = review_scope(a, id, work);
            let row = tx.measurement_commission(s, None).await?;
            let version = row.as_ref().map(|r| version(r.version)).transpose()?;
            let current = row.map(|r| decode::<Commission>(&r.payload)).transpose()?;
            let requires_consultant = evidence::contract_needs_consultant(contract)
                || current.as_ref().is_some_and(|c| c.requires_consultant);
            let mut accounts = Vec::new();
            for m in tx
                .org_members(a.tenant, "", 240, 0)
                .await?
                .into_iter()
                .filter(|m| m.effective)
            {
                if a.snapshot
                    .permits(m.user_id, s.contract, AccessAction::View, zero(), now)
                    && a.snapshot
                        .permits(m.user_id, s.work, AccessAction::View, zero(), now)
                    && tx
                        .measurement_review_verified_email(a.tenant, m.user_id)
                        .await?
                        .is_some()
                {
                    accounts.push(Choice {
                        id: entity(m.user_id)?,
                        label: m.email,
                    });
                }
            }
            Some(AmendmentCommissionSetup {
                version,
                current,
                requires_consultant,
                direct: evidence::direct(contract),
                responsibilities: evidence::responsibility_choices(tx, s, today(now)?).await?,
                accounts,
            })
        } else {
            None
        };
        works.push(AmendmentWork {
            id: work,
            name,
            may_propose,
            services,
            documents,
            commission,
        });
    }
    let incorporated = incorporated(tx, a.tenant, id.as_uuid()).await?;
    let proposals = tx
        .pre_amendment_list(a.tenant, id.as_uuid(), &ids)
        .await?
        .into_iter()
        .map(|row| {
            let mut value = summary(row)?;
            if incorporated.contains(&value.id.as_uuid()) {
                value.state = AmendmentState::Incorporated;
            }
            Ok(value)
        })
        .collect::<Result<_, AuthError>>()?;
    let selected = if let Some(which) = selected {
        Some(proposal_page(tx, a, contract, which, now).await?)
    } else {
        None
    };
    let policy = tx
        .pre_amendment_policy(a.tenant, id.as_uuid())
        .await?
        .map(|p| Ok::<_, AuthError>((version(p.version)?, decode::<ChangePolicy>(&p.policy)?)))
        .transpose()?;
    let may_propose = works.iter().any(|w| w.may_propose);
    Ok(AmendmentContract {
        id,
        version: current,
        name: contract.draft().object.clone(),
        regime: contract.draft().regime,
        works,
        proposals,
        selected,
        policy,
        may_configure: may_configure(a, id, now),
        may_propose,
        general_policy: general_policy(tx, a.tenant, id).await?.is_some(),
    })
}

/// A incorporação é um fato do aditivo. A proposta liberada não é reescrita.
async fn incorporated(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<BTreeSet<Uuid>, AuthError> {
    Ok(tx
        .formal_amendments(tenant, contract)
        .await?
        .into_iter()
        .map(|row| row.proposal_id)
        .collect())
}

async fn proposal_page(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contract: &Contract,
    selected: EntityId,
    now: OffsetDateTime,
) -> Result<AmendmentDetail, AuthError> {
    let row = tx
        .pre_amendment_current(a.tenant, contract.id().as_uuid(), selected.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    let snapshot: AmendmentSnapshot = decode(&row.payload)?;
    if !may_see(a, &snapshot, now) {
        return Err(record_denied());
    }
    let current = if incorporated(tx, a.tenant, contract.id().as_uuid())
        .await?
        .contains(&row.id)
    {
        AmendmentState::Incorporated
    } else {
        state(&row.state)?
    };
    let mut decision_grants = Vec::new();
    if current == AmendmentState::Pending
        && a.actor.mfa
        && !snapshot
            .decisions
            .iter()
            .any(|d| d.actor.as_uuid() == a.actor.id)
    {
        let ctx = authority(a, &row, &snapshot)?;
        let grants = tx.access_grants(a.tenant).await?;
        for g in grants
            .iter()
            .filter(|g| g.user_id == a.actor.id && g.scope_id == contract.id().as_uuid())
        {
            let id = entity(g.id)?;
            let version = version(g.version)?;
            if check_decider(a, &ctx, &grants, id, version, now).is_ok() {
                decision_grants.push(AmendmentGrant { id, version });
            }
        }
    }
    let history = tx
        .pre_amendment_history(a.tenant, contract.id().as_uuid(), row.id)
        .await?
        .into_iter()
        .map(|r| {
            Ok(AmendmentHistory {
                revision: version(r.version)?,
                author: account(r.actor_id)?,
                action: r.action,
                reason: r.reason,
                state: state(&r.state)?,
                time: r.recorded_at.to_rfc3339(),
            })
        })
        .collect::<Result<_, AuthError>>()?;
    let allowed = can_propose(
        a,
        contract.id(),
        &snapshot.calculation.works,
        snapshot.calculation.impact.authority_amount(),
        now,
    );
    let latest = tx
        .pre_amendment_is_latest_variation(
            a.tenant,
            contract.id().as_uuid(),
            row.root_id,
            row.variation,
        )
        .await?;
    Ok(AmendmentDetail {
        summary: AmendmentSummary {
            id: selected,
            root: entity(row.root_id)?,
            variation: row.variation,
            version: version(row.version)?,
            title: snapshot.input.title.clone(),
            state: current,
        },
        snapshot,
        contract_version: version(row.contract_version)?,
        author: account(row.author_id)?,
        prior: row.prior_id.map(entity).transpose()?,
        history,
        may_edit: allowed && row.author_id == a.actor.id && current == AmendmentState::Review,
        may_vary: allowed
            && latest
            && (current == AmendmentState::Rejected
                || (current == AmendmentState::Pending && row.author_id == a.actor.id)),
        decision_grants,
    })
}
