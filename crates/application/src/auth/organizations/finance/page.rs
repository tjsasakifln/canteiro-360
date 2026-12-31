//! Quadro econômico, caixa e registros de um contrato ou obra.
use super::*;
use canteiro_contracts::reliability::ReliabilityScope;
use canteiro_domain::finance::{AppliedDeduction, EconomicStages, add, apportion, split, sub};
use canteiro_persistence::finance::{
    StoredAllocation, StoredDeduction, StoredOrigin, StoredSettlement,
};

struct Facts {
    origins: BTreeMap<Uuid, StoredOrigin>,
    titles: Vec<StoredTitle>,
    allocations: Vec<StoredAllocation>,
    deductions: Vec<StoredDeduction>,
    settlements: Vec<StoredSettlement>,
}

#[derive(Default)]
struct Board {
    works: BTreeMap<EntityId, Sheet>,
}
struct Sheet {
    cost: EconomicStages,
    revenue: EconomicStages,
    sources: Vec<FigureSource>,
}

impl Board {
    fn put(
        &mut self,
        work: EntityId,
        stage: EconomicStage,
        direction: Direction,
        label: &str,
        amount: Money,
    ) -> Result<(), AuthError> {
        if amount.value().is_zero() {
            return Ok(());
        }
        // Obra fora do acesso da pessoa não entra no quadro.
        let Some(sheet) = self.works.get_mut(&work) else {
            return Ok(());
        };
        let stages = match direction {
            Direction::Payable => &mut sheet.cost,
            Direction::Receivable => &mut sheet.revenue,
        };
        let slot = match stage {
            EconomicStage::Budgeted => &mut stages.budgeted,
            EconomicStage::Committed => &mut stages.committed,
            EconomicStage::Measured => &mut stages.measured,
            EconomicStage::Invoiced => &mut stages.invoiced,
            EconomicStage::Settled => &mut stages.settled,
            EconomicStage::Open => &mut stages.open,
            EconomicStage::Overdue => &mut stages.overdue,
            EconomicStage::Retained => &mut stages.retained,
        };
        *slot = add(*slot, amount).map_err(failure)?;
        sheet.sources.push(FigureSource {
            stage,
            direction,
            label: label.to_owned(),
            amount,
        });
        Ok(())
    }
}

fn shares(origin: &StoredOrigin) -> Result<Vec<WorkShare>, AuthError> {
    serde_json::from_str(&origin.shares).map_err(|_| AuthError::unavailable())
}
fn kind(origin: &StoredOrigin) -> Result<OriginKind, AuthError> {
    OriginKind::parse(&origin.kind).ok_or_else(AuthError::unavailable)
}

fn pair(
    cost: EconomicStages,
    revenue: EconomicStages,
    uncontracted: Money,
) -> Result<EconomicsPair, AuthError> {
    Ok(EconomicsPair {
        final_forecast: cost.final_forecast(uncontracted).map_err(failure)?,
        deviation: cost.deviation(uncontracted).map_err(failure)?,
        cost,
        revenue,
        uncontracted,
    })
}

/// Quadro econômico das obras que a pessoa pode consultar.
pub(in crate::auth::organizations) struct Economics {
    pub scopes: Vec<FinanceScope>,
    pub works: Vec<WorkEconomics>,
    pub portfolio: EconomicsPair,
    facts: Facts,
}

#[allow(clippy::too_many_lines)]
pub(in crate::auth::organizations) async fn economics(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    now: OffsetDateTime,
) -> Result<Economics, AuthError> {
    let mut page = Partial::default();
    let contracts = contracts(tx, a, now).await?;
    let ids = contracts.iter().map(|c| c.0).collect::<Vec<_>>();
    sync_releases(tx, a.tenant, a.actor.id, &ids).await?;
    let works = a
        .snapshot
        .scopes
        .iter()
        .filter(|s| s.kind == "work" && a.permits(s.id, AccessAction::View, now))
        .map(|s| Ok((entity(s.id)?, s.name.clone())))
        .collect::<Result<BTreeMap<_, _>, AuthError>>()?;
    for (id, contract, name) in &contracts {
        page.scopes.push(FinanceScope {
            id: entity(*id)?,
            name: name.clone(),
            contract: true,
            direction: Some(Direction::of(contract.draft().perspective)),
            works: contract
                .draft()
                .work_allocations
                .iter()
                .filter_map(|w| Some((w.work.id, works.get(&w.work.id)?.clone())))
                .collect(),
        });
    }
    for (id, name) in &works {
        if may_read(a, id.as_uuid(), now) {
            page.scopes.push(FinanceScope {
                id: *id,
                name: name.clone(),
                contract: false,
                direction: None,
                works: vec![(*id, name.clone())],
            });
        }
    }
    let scopes = page
        .scopes
        .iter()
        .map(|s| s.id.as_uuid())
        .collect::<Vec<_>>();
    let facts = facts(tx, a.tenant, &scopes).await?;
    let mut board = board(tx, a, &contracts, &facts, &works, now).await?;
    // Sem papel financeiro em nenhum registro da obra, ela não aparece.
    let relevant = page
        .scopes
        .iter()
        .flat_map(|s| s.works.iter().map(|w| w.0))
        .collect::<BTreeSet<_>>();
    board.works.retain(|work, _| relevant.contains(work));
    let estimates = tx
        .work_estimates(
            a.tenant,
            &board.works.keys().map(|w| w.as_uuid()).collect::<Vec<_>>(),
        )
        .await?;
    let (mut cost, mut revenue, mut uncontracted) =
        (EconomicStages::empty(), EconomicStages::empty(), zero());
    for (work, sheet) in board.works {
        let estimate = estimates.iter().find(|e| e.0 == work.as_uuid());
        let value = estimate
            .map(|e| stored_money(&e.2))
            .transpose()?
            .unwrap_or_else(zero);
        cost = cost.combine(sheet.cost).map_err(failure)?;
        revenue = revenue.combine(sheet.revenue).map_err(failure)?;
        uncontracted = add(uncontracted, value).map_err(failure)?;
        let mut sources = sheet.sources;
        sources.sort_by_key(|s| (s.direction == Direction::Receivable, s.stage));
        page.works.push(WorkEconomics {
            work,
            name: works.get(&work).cloned().unwrap_or_default(),
            figures: pair(sheet.cost, sheet.revenue, value)?,
            estimate_version: estimate.map_or(0, |e| e.1),
            may_estimate: may_record(a, work.as_uuid(), now),
            sources,
        });
    }
    Ok(Economics {
        scopes: page.scopes,
        works: page.works,
        portfolio: pair(cost, revenue, uncontracted)?,
        facts,
    })
}
#[derive(Default)]
struct Partial {
    scopes: Vec<FinanceScope>,
    works: Vec<WorkEconomics>,
}

impl AuthService {
    pub async fn finance_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<FinancePage, AuthError> {
        self.limit("finance-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = FinancePage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            scopes: vec![],
            accounts: vec![],
            entries: vec![],
            works: vec![],
            portfolio: pair(EconomicStages::empty(), EconomicStages::empty(), zero())?,
            cash: vec![],
            may_record: false,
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
        page.may_record = a.snapshot.scopes.iter().any(|s| may_record(&a, s.id, now));
        let Economics {
            scopes,
            works,
            portfolio,
            facts,
        } = economics(&mut tx, &a, now).await?;
        (page.scopes, page.works, page.portfolio) = (scopes, works, portfolio);
        if page.may_record {
            page.accounts = tx
                .financial_accounts(a.tenant)
                .await?
                .into_iter()
                .map(|(id, name)| Ok((entity(id)?, name)))
                .collect::<Result<_, AuthError>>()?;
            page.entries = tx
                .statement_entries_open(a.tenant)
                .await?
                .into_iter()
                .map(|e| {
                    Ok(StatementEntryView {
                        id: entity(e.id)?,
                        account: entity(e.account_id)?,
                        external_id: e.external_id,
                        on: civil(e.happened_on)?,
                        description: e.description,
                        amount: stored_money(&e.amount)?,
                    })
                })
                .collect::<Result<_, AuthError>>()?;
        }
        page.cash = cash(&facts)?;
        if let Some(id) = selected {
            let scope = page
                .scopes
                .iter()
                .find(|s| s.id == id)
                .cloned()
                .ok_or_else(record_denied)?;
            page.detail = Some(detail(&mut tx, &a, scope, &facts, now).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

type ContractRow = (Uuid, Contract, String);

async fn contracts(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    now: OffsetDateTime,
) -> Result<Vec<ContractRow>, AuthError> {
    let scopes = a
        .snapshot
        .scopes
        .iter()
        .filter(|s| s.kind == "contract" && may_read(a, s.id, now))
        .map(|s| s.id)
        .collect::<Vec<_>>();
    let mut out = Vec::new();
    for (id, label) in tx.pre_amendment_contract_choices(a.tenant, &scopes).await? {
        out.push((id, signed(tx, a.tenant, id).await?, label));
    }
    Ok(out)
}

async fn facts(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scopes: &[Uuid],
) -> Result<Facts, AuthError> {
    let titles = tx.financial_titles(tenant, scopes).await?;
    let ids = titles.iter().map(|t| t.id).collect::<Vec<_>>();
    Ok(Facts {
        origins: tx
            .financial_origins(tenant, scopes)
            .await?
            .into_iter()
            .map(|o| (o.id, o))
            .collect(),
        allocations: tx.title_allocations(tenant, &ids).await?,
        deductions: tx.title_deductions(tenant, &ids).await?,
        settlements: tx.settlements(tenant, &ids).await?,
        titles,
    })
}

/// Parte de cada obra em um título, pelas origens que o formam.
fn title_weights(facts: &Facts, title: Uuid) -> Result<Vec<(EntityId, ExactDecimal)>, AuthError> {
    let mut weights = BTreeMap::<EntityId, ExactDecimal>::new();
    for item in facts.allocations.iter().filter(|x| x.title_id == title) {
        let origin = facts
            .origins
            .get(&item.origin_id)
            .ok_or_else(AuthError::unavailable)?;
        for (work, part) in
            apportion(stored_money(&item.amount)?, &shares(origin)?).map_err(failure)?
        {
            let slot = weights.entry(work).or_insert(ExactDecimal::ZERO);
            *slot = slot.checked_add(part.value()).map_err(failure)?;
        }
    }
    Ok(weights.into_iter().collect())
}

impl Economics {
    pub fn title_shares(
        &self,
        title: EntityId,
    ) -> Result<Vec<(EntityId, ExactDecimal)>, AuthError> {
        title_weights(&self.facts, title.as_uuid())
    }
}

#[allow(clippy::too_many_lines)]
async fn board(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    contracts: &[ContractRow],
    facts: &Facts,
    works: &BTreeMap<EntityId, String>,
    now: OffsetDateTime,
) -> Result<Board, AuthError> {
    let mut board = Board::default();
    for work in works.keys() {
        board.works.insert(
            *work,
            Sheet {
                cost: EconomicStages::empty(),
                revenue: EconomicStages::empty(),
                sources: vec![],
            },
        );
    }
    let mut budgets = BTreeSet::new();
    let mut ways = BTreeMap::new();
    for (id, contract, name) in contracts {
        let way = Direction::of(contract.draft().perspective);
        ways.insert(*id, (way, name.clone()));
        let original = contract.values().map_err(failure)?;
        for value in &original.works {
            let link = contract
                .works()
                .get(&value.work)
                .ok_or_else(AuthError::unavailable)?
                .budget_link();
            // Dois contratos da mesma base não duplicam o orçamento.
            if budgets.insert((way.key(), value.work, link.scope, link.variation_id.clone())) {
                board.put(
                    value.work,
                    EconomicStage::Budgeted,
                    way,
                    &format!("Orçamento {} · revisão {}", link.budget_id, link.revision),
                    value.calculated_value,
                )?;
            }
        }
        let current = amended_contract(tx, contract.clone())
            .await?
            .values()
            .map_err(failure)?;
        for value in current.works {
            board.put(
                value.work,
                EconomicStage::Committed,
                way,
                &format!("{name} · valor vigente"),
                value.calculated_value,
            )?;
        }
    }
    let ids = contracts.iter().map(|c| c.0).collect::<Vec<_>>();
    for row in tx.measured_totals(a.tenant, &ids).await? {
        let (way, name) = &ways[&row.contract_id];
        let work = entity(row.work_id)?;
        let total = stored_money(&row.total_amount)?;
        let label = format!("{name} · medição {}", row.sequence);
        board.put(work, EconomicStage::Measured, *way, &label, total)?;
        board.put(
            work,
            EconomicStage::Committed,
            *way,
            &format!("{label} · reajuste reconhecido"),
            sub(total, stored_money(&row.base_amount)?).map_err(failure)?,
        )?;
    }
    for (contract, work, sequence, amount) in tx.maintenance_measured(a.tenant, &ids).await? {
        let (way, name) = &ways[&contract];
        board.put(
            entity(work)?,
            EconomicStage::Measured,
            *way,
            &format!("{name} · medição de manutenção {sequence}"),
            stored_money(&amount)?,
        )?;
    }
    for (contract, work, amount) in tx.adjustment_credits(a.tenant, &ids).await? {
        let (way, name) = &ways[&contract];
        board.put(
            entity(work)?,
            EconomicStage::Committed,
            *way,
            &format!("{name} · diferença de reajuste a compensar"),
            negated(stored_money(&amount)?)?,
        )?;
    }
    for origin in facts.origins.values() {
        let way = direction(&origin.direction)?;
        let amount = stored_money(&origin.amount)?;
        let (stage, amount) = match kind(origin)? {
            OriginKind::Commitment if origin.covered_by_contract => continue,
            OriginKind::Commitment | OriginKind::Adjustment => (EconomicStage::Committed, amount),
            OriginKind::RetentionRelease => (EconomicStage::Retained, negated(amount)?),
            _ => continue,
        };
        for (work, part) in apportion(amount, &shares(origin)?).map_err(failure)? {
            board.put(work, stage, way, &origin.label, part)?;
        }
    }
    let day = today(now)?;
    for title in facts.titles.iter().filter(|t| t.active) {
        let way = direction(&title.direction)?;
        for item in facts.allocations.iter().filter(|x| x.title_id == title.id) {
            let origin = facts
                .origins
                .get(&item.origin_id)
                .ok_or_else(AuthError::unavailable)?;
            for (work, part) in
                apportion(stored_money(&item.amount)?, &shares(origin)?).map_err(failure)?
            {
                if kind(origin)?.is_cost() {
                    board.put(
                        work,
                        EconomicStage::Invoiced,
                        way,
                        &format!("{} · {}", title.description, origin.label),
                        part,
                    )?;
                }
            }
        }
        let weights = title_weights(facts, title.id)?;
        let open = open_amount(title)?;
        let mut retained = zero();
        for d in facts
            .deductions
            .iter()
            .filter(|d| d.title_id == title.id && d.kind == DeductionKind::Retention.key())
        {
            retained = add(retained, stored_money(&d.amount)?).map_err(failure)?;
        }
        let late = civil(title.due_on)? < day;
        for (stage, amount) in [
            (EconomicStage::Settled, stored_money(&title.settled)?),
            (EconomicStage::Open, open),
            (EconomicStage::Overdue, if late { open } else { zero() }),
            (EconomicStage::Retained, retained),
        ] {
            for (work, part) in split(amount, &weights).map_err(failure)? {
                board.put(work, stage, way, &title.description, part)?;
            }
        }
    }
    Ok(board)
}

fn cash(facts: &Facts) -> Result<Vec<CashMonth>, AuthError> {
    let mut months = BTreeMap::<(i32, u8), CashMonth>::new();
    let mut month = |date: time::Date| -> (i32, u8) {
        let key = (date.year(), u8::from(date.month()));
        months.entry(key).or_insert(CashMonth {
            year: key.0,
            month: key.1,
            to_receive: zero(),
            to_pay: zero(),
            received: zero(),
            paid: zero(),
            unreconciled: ExactDecimal::ZERO,
        });
        key
    };
    let mut entries = Vec::new();
    for title in facts.titles.iter().filter(|t| t.active) {
        entries.push((
            month(title.due_on),
            direction(&title.direction)?,
            None,
            open_amount(title)?,
        ));
    }
    let ways = facts
        .titles
        .iter()
        .map(|t| Ok((t.id, direction(&t.direction)?)))
        .collect::<Result<BTreeMap<_, _>, AuthError>>()?;
    for s in &facts.settlements {
        let amount = stored_money(&s.amount)?;
        let amount = if s.reverses_id.is_some() {
            negated(amount)?
        } else {
            amount
        };
        entries.push((
            month(s.settled_on),
            ways[&s.title_id],
            Some(s.reconciled),
            amount,
        ));
    }
    for (key, way, settled, amount) in entries {
        let row = months.get_mut(&key).ok_or_else(AuthError::unavailable)?;
        let slot = match (settled, way) {
            (None, Direction::Receivable) => &mut row.to_receive,
            (None, Direction::Payable) => &mut row.to_pay,
            (Some(true), Direction::Receivable) => &mut row.received,
            (Some(true), Direction::Payable) => &mut row.paid,
            (Some(false), way) => {
                let signed = if way == Direction::Receivable {
                    amount
                } else {
                    negated(amount)?
                };
                row.unreconciled = row
                    .unreconciled
                    .checked_add(signed.value())
                    .map_err(failure)?;
                continue;
            }
        };
        *slot = add(*slot, amount).map_err(failure)?;
    }
    Ok(months.into_values().collect())
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    scope: FinanceScope,
    facts: &Facts,
    now: OffsetDateTime,
) -> Result<FinanceDetail, AuthError> {
    let id = scope.id.as_uuid();
    let recordable = may_record(a, id, now);
    let parties = tx.party_names(a.tenant).await?;
    let party = |id: Option<Uuid>| {
        id.and_then(|id| parties.iter().find(|p| p.0 == id))
            .map(|p| p.1.clone())
    };
    let origins = facts
        .origins
        .values()
        .filter(|o| o.scope_id == id)
        .map(|o| {
            Ok(OriginView {
                id: entity(o.id)?,
                kind: kind(o)?,
                direction: direction(&o.direction)?,
                party: party(o.party_id),
                label: o.label.clone(),
                occurred_on: civil(o.occurred_on)?,
                amount: stored_money(&o.amount)?,
                open: stored_money(&o.open)?,
                cost_centre: o.cost_centre.clone(),
                covered_by_contract: o.covered_by_contract,
                shares: shares(o)?,
            })
        })
        .collect::<Result<Vec<_>, AuthError>>()?;
    let day = today(now)?;
    let titles = facts
        .titles
        .iter()
        .filter(|t| t.scope_id == id)
        .map(|t| title_view(t, facts, party(t.party_id), day))
        .collect::<Result<Vec<_>, AuthError>>()?;
    let own = if scope.contract { vec![id] } else { vec![] };
    let credits = tx
        .financial_credits(a.tenant, &own)
        .await?
        .into_iter()
        .map(|c| {
            Ok(CreditView {
                id: entity(c.id)?,
                kind: deduction_kind(&c.kind)?,
                direction: direction(&c.direction)?,
                label: c.label,
                amount: stored_money(&c.amount)?,
                open: stored_money(&c.open)?,
            })
        })
        .collect::<Result<_, AuthError>>()?;
    let documents = tx
        .fiscal_documents(a.tenant, &[id])
        .await?
        .into_iter()
        .map(|d| {
            Ok(FiscalDocumentView {
                id: entity(d.id)?,
                issuer: party(Some(d.issuer_id)).unwrap_or_default(),
                nature: FiscalNature::parse(&d.nature).ok_or_else(AuthError::unavailable)?,
                series: d.series,
                number: d.number,
                revision: d.revision,
                issued_on: civil(d.issued_on)?,
                amount: stored_money(&d.amount)?,
                external_reference: d.external_reference,
                titles: d
                    .titles
                    .iter()
                    .filter_map(|id| facts.titles.iter().find(|t| t.id == *id))
                    .map(|t| t.description.clone())
                    .collect(),
                annulled: d.annulled,
            })
        })
        .collect::<Result<_, AuthError>>()?;
    let files = if recordable {
        tx.measurement_review_documents(ReviewScope {
            tenant: a.tenant,
            contract: id,
            work: id,
        })
        .await?
        .into_iter()
        .map(verified_document)
        .collect::<Result<_, _>>()?
    } else {
        vec![]
    };
    Ok(FinanceDetail {
        retention_open: if scope.contract {
            stored_money(&tx.retention_open(a.tenant, id).await?)?
        } else {
            zero()
        },
        scope,
        origins,
        credits,
        titles,
        documents,
        parties: if recordable {
            parties
                .iter()
                .map(|(id, name)| Ok((entity(*id)?, name.clone())))
                .collect::<Result<_, AuthError>>()?
        } else {
            vec![]
        },
        files,
        may_record: recordable,
    })
}

fn title_view(
    t: &StoredTitle,
    facts: &Facts,
    party: Option<String>,
    day: CivilDate,
) -> Result<TitleView, AuthError> {
    let open = if t.active { open_amount(t)? } else { zero() };
    let due_on = civil(t.due_on)?;
    Ok(TitleView {
        id: entity(t.id)?,
        version: version(t.version)?,
        direction: direction(&t.direction)?,
        party,
        description: t.description.clone(),
        due_on,
        gross: stored_money(&t.gross)?,
        net: stored_money(&t.net)?,
        settled: stored_money(&t.settled)?,
        open,
        active: t.active,
        overdue: !open.value().is_zero() && due_on < day,
        deductions: facts
            .deductions
            .iter()
            .filter(|d| d.title_id == t.id)
            .map(|d| {
                Ok(AppliedDeduction {
                    kind: deduction_kind(&d.kind)?,
                    nature: d.nature.clone(),
                    base: d.base.as_deref().map(stored_money).transpose()?,
                    rate: d
                        .rate
                        .as_deref()
                        .map(str::parse)
                        .transpose()
                        .map_err(|_| AuthError::unavailable())?,
                    source: d.source_id.map(entity).transpose()?,
                    amount: stored_money(&d.amount)?,
                })
            })
            .collect::<Result<_, AuthError>>()?,
        origins: facts
            .allocations
            .iter()
            .filter(|x| x.title_id == t.id)
            .map(|x| {
                Ok((
                    facts
                        .origins
                        .get(&x.origin_id)
                        .ok_or_else(AuthError::unavailable)?
                        .label
                        .clone(),
                    stored_money(&x.amount)?,
                ))
            })
            .collect::<Result<_, AuthError>>()?,
        settlements: facts
            .settlements
            .iter()
            .filter(|s| s.title_id == t.id)
            .map(|s| {
                Ok(SettlementView {
                    id: entity(s.id)?,
                    account: entity(s.account_id)?,
                    on: civil(s.settled_on)?,
                    amount: stored_money(&s.amount)?,
                    reversal: s.reverses_id.is_some(),
                    reversed: s.reversed,
                    reconciled: s.reconciled,
                    reason: s.reason.clone(),
                })
            })
            .collect::<Result<_, AuthError>>()?,
    })
}
