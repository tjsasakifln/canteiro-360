//! Página do ativo: pedido, autorização, execução e medição na mesma trilha.
use super::*;
use canteiro_contracts::reliability::ReliabilityScope;

impl AuthService {
    pub async fn maintenance_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<(EntityId, Option<EntityId>)>,
    ) -> Result<MaintenancePage, AuthError> {
        self.limit("maintenance-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = MaintenancePage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            works: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let now = tx.now().await?;
        let linked = tx.maintenance_linked_works(a.tenant, a.actor.id).await?;
        page.works = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| {
                s.kind == "work"
                    && a.permits(s.id, AccessAction::View, now)
                    && (linked.contains(&s.id)
                        || a.permits(s.id, AccessAction::ManagePortfolio, now))
            })
            .map(|s| Ok((entity(s.id)?, s.name.clone())))
            .collect::<Result<_, AuthError>>()?;
        if let Some((work, request)) = selected {
            let label = page
                .works
                .iter()
                .find(|w| w.0 == work)
                .map(|w| w.1.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(detail(&mut tx, &a, work, label, request).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

fn pair_all(rows: Vec<(Uuid, String)>) -> Result<Vec<(EntityId, String)>, AuthError> {
    rows.into_iter()
        .map(|(id, name)| Ok((entity(id)?, name)))
        .collect()
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    work: EntityId,
    label: String,
    request: Option<EntityId>,
) -> Result<MaintenanceDetail, AuthError> {
    let id = work.as_uuid();
    let who = Standing::load(tx, a, id).await?;
    let now = tx.now().await?;
    let decides = who.is(MaintenanceRole::Coordinator) || who.is(MaintenanceRole::Inspector);
    // Valores aparecem para quem decide, fiscaliza ou executa, não para quem só solicita.
    // A executora vê só o que é da fornecedora que representa.
    let represents = tx
        .maintenance_represents(a.tenant, id, a.actor.id)
        .await?
        .into_iter()
        .map(entity)
        .collect::<Result<Vec<_>, _>>()?;
    let sees_values = decides || !represents.is_empty();
    let mine = |r: &RequestView| r.state != RequestState::Draft || r.author.as_uuid() == a.actor.id;
    let requests = read_all::<RequestView>(tx.maintenance_requests(a.tenant, id).await?)?
        .into_iter()
        .filter(|r| mine(r))
        .collect::<Vec<_>>();
    let trail = match request {
        None => None,
        Some(request) => {
            let (owner, row) = tx
                .maintenance_request(a.tenant, request.as_uuid())
                .await?
                .ok_or_else(record_denied)?;
            let view: RequestView = read(&row)?;
            if owner != id || !mine(&view) {
                return Err(record_denied());
            }
            let mut orders = Vec::new();
            let mut order_steps = Vec::new();
            let mut reports = Vec::new();
            if sees_values {
                orders = read_all::<OrderView>(
                    tx.maintenance_orders(a.tenant, request.as_uuid()).await?,
                )?;
                if !decides {
                    // A executora recebe a versão autorizada, não a proposta em análise.
                    orders.retain(|o| !o.authorized.is_empty() && represents.contains(&o.supplier));
                    for order in &mut orders {
                        order.items.clone_from(&order.authorized);
                    }
                }
                if let Some(order) = orders.first() {
                    reports =
                        read_all(tx.maintenance_reports(a.tenant, order.id.as_uuid()).await?)?;
                    if decides {
                        order_steps = read_all(
                            tx.maintenance_steps(a.tenant, order.id.as_uuid(), true)
                                .await?,
                        )?;
                    }
                }
            }
            Some(RequestTrail {
                request: view,
                steps: read_all(
                    tx.maintenance_steps(a.tenant, request.as_uuid(), false)
                        .await?,
                )?,
                orders,
                order_steps,
                reports,
            })
        }
    };
    let lots = tx.maintenance_work_lots(a.tenant, id).await?;
    // Pelas medições, para que o contrato encerrado continue cobrando o executado.
    let pays = |contract: EntityId| a.permits(contract.as_uuid(), AccessAction::RecordPayment, now);
    let every = read_all::<MeasurementView>(tx.maintenance_measurements(a.tenant, id).await?)?;
    let may_bill = a.actor.mfa && every.iter().any(|m| pays(m.contract));
    let sees_totals = decides || (may_bill && every.iter().all(|m| pays(m.contract)));
    let measurements = every
        .into_iter()
        .filter(|m| decides || represents.contains(&m.supplier) || (may_bill && pays(m.contract)))
        .collect();
    let manages = who.manages && a.actor.mfa;
    Ok(MaintenanceDetail {
        work,
        label,
        today: today(now)?,
        me: entity(a.actor.id)?,
        may_manage: manages,
        may_bill,
        links: if who.manages || decides {
            read_all(tx.maintenance_links(a.tenant, id).await?)?
        } else {
            vec![]
        },
        members: if manages {
            pair_all(tx.member_choices(a.tenant).await?)?
        } else {
            vec![]
        },
        suppliers: if manages {
            pair_all(tx.party_names(a.tenant).await?)?
        } else {
            vec![]
        },
        represents,
        requests,
        trail,
        lots: if decides {
            lots.into_iter()
                .map(|(lot, _, label, available)| {
                    Ok(LotChoice {
                        lot: entity(lot)?,
                        label,
                        available: stored_money(&available)?,
                    })
                })
                .collect::<Result<_, AuthError>>()?
        } else {
            vec![]
        },
        measurable: if who.is(MaintenanceRole::Inspector) {
            read_all(tx.maintenance_measurable(a.tenant, id).await?)?
        } else {
            vec![]
        },
        measurements,
        totals: if sees_totals {
            Some(read(&tx.maintenance_totals(a.tenant, id).await?)?)
        } else {
            None
        },
        evidence: if who.roles.is_empty() {
            vec![]
        } else {
            read_all(tx.maintenance_evidence(a.tenant, id).await?)?
        },
        roles: who.roles,
    })
}
