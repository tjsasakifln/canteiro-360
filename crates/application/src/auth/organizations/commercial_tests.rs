//! Exercita membros reais do PostgreSQL com convites distintos, alçada e concorrência.
use super::*;
use canteiro_contracts::{commercial::*, estimating::*, parties::*, reliability::ReliabilityScope};
use canteiro_domain::{
    ActorId, EntityId,
    budgets::{BudgetLine, BudgetRevision, BudgetState, BudgetVariation},
    quotes::{OfferedItem, SupplierInvitation},
};

fn entity() -> EntityId {
    EntityId::from_uuid(Uuid::new_v4()).unwrap()
}
fn context(selection: OrganizationScope) -> ReliabilityScope {
    ReliabilityScope {
        organization_id: selection.organization_id,
        context_version: selection.context_version,
    }
}
async fn supplier(f: &Fixture, buyer: &Person, person: &Person) -> EntityId {
    let reply = f
        .service
        .parties_execute(
            &buyer.token,
            PartyCommand::Save {
                context: f.current_scope(buyer).await,
                key: Uuid::new_v4().to_string(),
                id: None,
                expected_version: None,
                input: PartyInput {
                    kind: PartyKind::Company,
                    name: format!("Fornecedor sintético {}", person.id),
                    tax_id: None,
                    roles: vec![PartyRole::Supplier],
                    contacts: vec![Contact {
                        name: "Contato fictício".into(),
                        email: person.email.clone(),
                        phone: String::new(),
                    }],
                    address: String::new(),
                    professional: None,
                    active: true,
                },
                reason: "Cadastro de fornecedor de ensaio".into(),
            },
        )
        .await
        .unwrap();
    reply.ids[0].parse().unwrap()
}
fn offer(lines: &[(&str, &str)]) -> CommercialChange {
    CommercialChange::SubmitProposal {
        valid_until: "2099-12-10".parse().unwrap(),
        lead_time_days: 5,
        items: lines
            .iter()
            .map(|(item, price)| OfferedItem {
                item_id: (*item).into(),
                unit_price: price.parse().unwrap(),
            })
            .collect(),
        exclusions: vec![],
        attachments: vec![],
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn commercial_quote_isolates_suppliers_rejects_omission_and_selects_without_contract() {
    let f = Fixture::new(8).await;
    let buyer = f.person("commercial-buyer", true).await;
    let first = f.person("commercial-supplier-a", false).await;
    let second = f.person("commercial-supplier-b", false).await;
    let approver = f.person("commercial-approver", false).await;
    let stranger = f.person("commercial-uninvited", false).await;
    let (company, _) = f.create(&buyer, "Contratação sintética").await;
    let buyer_ctx = context(f.select(&buyer, &company).await);
    for person in [&first, &second, &approver, &stranger] {
        f.add(&buyer, person, OrganizationRole::Member).await;
    }
    let a_ctx = context(f.select(&first, &company).await);
    let b_ctx = context(f.select(&second, &company).await);
    let approver_ctx = context(f.select(&approver, &company).await);
    let stranger_ctx = context(f.select(&stranger, &company).await);
    let a_party = supplier(&f, &buyer, &first).await;
    let b_party = supplier(&f, &buyer, &second).await;
    let tenant: Uuid = company.parse().unwrap();
    let work = entity();
    let contract = entity();
    let budget = entity();
    let request = entity();
    for (id, kind, parent) in [
        (work, "work", None),
        (contract, "contract", Some(work)),
        (budget, "budget", Some(contract)),
    ] {
        sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(tenant).bind(id.as_uuid()).bind(kind).bind("Escopo sintético").bind(parent.map(EntityId::as_uuid))
            .bind(buyer.id).execute(&f.admin).await.unwrap();
    }
    for (user, role, actions) in [
        (
            &buyer,
            "budgeter",
            vec!["view", "edit_budget", "review_budget"],
        ),
        (&approver, "approver", vec!["view", "approve_change"]),
        // Até com consulta ao escopo, a projeção para fornecedor continua privada.
        (&first, "supplier", vec!["view"]),
        (&stranger, "supplier", vec!["view"]),
    ] {
        sqlx::query("INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by) VALUES($1,$2,$3,$4,$5,$6,100000,clock_timestamp(),$7)")
            .bind(tenant).bind(Uuid::new_v4()).bind(budget.as_uuid()).bind(user.id).bind(role)
            .bind(actions).bind(buyer.id).execute(&f.admin).await.unwrap();
    }
    sqlx::query("INSERT INTO canteiro.access_policies(tenant_id,scope_id,action,threshold,approvals_above_threshold,segregate_proposer) VALUES($1,$2,'approve_change',0,1,true)")
        .bind(tenant).bind(budget.as_uuid()).execute(&f.admin).await.unwrap();
    sqlx::query("INSERT INTO canteiro.portfolio_works(tenant_id,id,title,status,data,created_by) VALUES($1,$2,'Obra sintética','planned','{}',$3)")
        .bind(tenant).bind(work.as_uuid()).bind(buyer.id).execute(&f.admin).await.unwrap();
    sqlx::query("INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by) VALUES($1,$2,$3,$4,'manager',ARRAY['view'],0,clock_timestamp(),$4)")
        .bind(tenant).bind(Uuid::new_v4()).bind(work.as_uuid()).bind(buyer.id).execute(&f.admin).await.unwrap();
    let lease_key = Uuid::new_v4().to_string();
    f.service
        .estimating_budget_lease(
            &buyer.token,
            BudgetLeaseCommand {
                context: buyer_ctx.clone(),
                scope_id: budget.to_string(),
                lease_key: lease_key.clone(),
            },
        )
        .await
        .unwrap();
    let full = BudgetRevision {
        budget_id: budget.to_string(),
        revision: 1,
        status: BudgetState::Draft,
        responsible_id: ActorId::from_uuid(buyer.id).unwrap(),
        variations: vec![BudgetVariation {
            id: "principal".into(),
            work_id: work,
            scope: "Fundações sintéticas".into(),
        }],
        lines: ["sapata", "pedestal"]
            .into_iter()
            .map(|name| BudgetLine {
                id: name.into(),
                variation_id: "principal".into(),
                group: "Fundações".into(),
                stage: "Executar".into(),
                substage: "Concretar".into(),
                code: name.into(),
                description: name.into(),
                unit: "un".parse().unwrap(),
                quantity: "1".parse().unwrap(),
                price: "100".parse().unwrap(),
                catalog_id: None,
                catalog_edition: None,
                price_adjustment: None,
            })
            .collect(),
        schedule: None,
    };
    f.service
        .estimating_budget_execute(
            &buyer.token,
            BudgetCommand {
                context: buyer_ctx.clone(),
                scope_id: budget.to_string(),
                expected_version: None,
                operation_key: Uuid::new_v4().to_string(),
                lease_key: Some(lease_key),
                reason: "Escopo de orçamento fictício".into(),
                change: BudgetChange::Save { snapshot: full },
            },
        )
        .await
        .unwrap();
    let action = |ctx: &ReliabilityScope, expected_version, change| CommercialCommand {
        context: ctx.clone(),
        scope_id: budget,
        entity_id: request,
        expected_version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Ação de ensaio comercial".into(),
        change,
    };
    f.service
        .commercial_execute(
            &buyer.token,
            action(
                &buyer_ctx,
                None,
                CommercialChange::CreateQuote {
                    budget_version: 1,
                    variation_id: "principal".into(),
                    opens_on: "2000-01-01".parse().unwrap(),
                    closes_on: "2099-12-01".parse().unwrap(),
                    invitations: vec![
                        SupplierInvitation {
                            supplier_id: a_party,
                            actor_id: ActorId::from_uuid(first.id).unwrap(),
                        },
                        SupplierInvitation {
                            supplier_id: b_party,
                            actor_id: ActorId::from_uuid(second.id).unwrap(),
                        },
                    ],
                    publish_reference_prices: false,
                },
            ),
        )
        .await
        .unwrap();
    let (first_reply, second_reply) = tokio::join!(
        f.service.commercial_execute(
            &first.token,
            action(&a_ctx, Some(1), offer(&[("sapata", "20")]))
        ),
        f.service.commercial_execute(
            &second.token,
            action(
                &b_ctx,
                Some(1),
                offer(&[("sapata", "30"), ("pedestal", "47.78")])
            )
        ),
    );
    assert_eq!(first_reply.unwrap().version, 1);
    assert_eq!(second_reply.unwrap().version, 1);
    let projected = f
        .service
        .commercial_quote(&first.token, &a_ctx, budget, request)
        .await
        .unwrap();
    let document = serde_json::to_value(&projected).unwrap().to_string();
    assert!(
        !document.contains("47.78")
            && !document.contains("reference_price")
            && !document.contains(&b_party.to_string())
    );
    let QuoteView::Supplier(own) = projected else {
        panic!("projeção do fornecedor");
    };
    assert_eq!(own.own_proposal.unwrap().items.len(), 1);
    assert!(!own.quote.export_csv().unwrap().contains("Preço"));
    let hub = f.service.commercial_context(&first.token).await.unwrap();
    assert!(
        hub.records
            .iter()
            .any(|q| q.id == request && q.version.is_none())
    );
    assert!(
        f.service
            .commercial_quote(&stranger.token, &stranger_ctx, budget, request)
            .await
            .is_err()
    );
    let view = f
        .service
        .commercial_quote(&buyer.token, &buyer_ctx, budget, request)
        .await
        .unwrap();
    let QuoteView::Buyer(view) = view else {
        panic!("projeção compradora");
    };
    let omitted = view
        .proposals
        .iter()
        .find(|p| p.supplier_id == a_party)
        .unwrap();
    assert_eq!(omitted.omitted_items, ["pedestal"]);
    assert!(omitted.equivalent_total.is_none());
    assert!(
        f.service
            .commercial_execute(
                &buyer.token,
                action(
                    &buyer_ctx,
                    Some(view.version),
                    CommercialChange::ProposeSupplier {
                        proposal_id: omitted.proposal_id,
                        acknowledged_exclusions: false,
                    }
                )
            )
            .await
            .is_err()
    );
    let equivalent = view
        .proposals
        .iter()
        .find(|p| p.supplier_id == b_party)
        .unwrap();
    assert_eq!(equivalent.equivalent_total.unwrap().to_string(), "77.78");
    let pending = f
        .service
        .commercial_execute(
            &buyer.token,
            action(
                &buyer_ctx,
                Some(view.version),
                CommercialChange::ProposeSupplier {
                    proposal_id: equivalent.proposal_id,
                    acknowledged_exclusions: false,
                },
            ),
        )
        .await
        .unwrap();
    assert!(
        f.service
            .commercial_execute(
                &approver.token,
                action(
                    &approver_ctx,
                    Some(view.version),
                    CommercialChange::SelectSupplier
                )
            )
            .await
            .is_err()
    );
    let decide = action(
        &approver_ctx,
        Some(pending.version),
        CommercialChange::SelectSupplier,
    );
    let repeated: CommercialCommand =
        serde_json::from_value(serde_json::to_value(&decide).unwrap()).unwrap();
    let confirmed = f
        .service
        .commercial_execute(&approver.token, decide)
        .await
        .unwrap();
    let replay = f
        .service
        .commercial_execute(&approver.token, repeated)
        .await
        .unwrap();
    assert_eq!(confirmed.version, replay.version);
    assert!(replay.repeated);
    let QuoteView::Buyer(completed) = f
        .service
        .commercial_quote(&buyer.token, &buyer_ctx, budget, request)
        .await
        .unwrap()
    else {
        panic!("projeção compradora");
    };
    assert_eq!(completed.selection.unwrap().supplier_id, b_party);
    let contracts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.commercial_records WHERE kind='contract'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(contracts, 0);
    f.close().await;
}
