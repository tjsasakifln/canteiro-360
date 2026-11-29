//! Confere os limites transacionais além das rotas e das validações Rust.
use super::*;
use crate::{
    auth::{AuthStore, AuthStoreError, AuthTransaction},
    budgets::{BudgetTransition, BudgetWrite, StoredBudgetVersion},
    commercial::{CommercialKind, CommercialWrite, ContractBudgetBinding, StoredCommercialVersion},
};
use serde_json::{Value, json};

struct Graph {
    tenant: Uuid,
    proposer: Uuid,
    approver: Uuid,
    work: Uuid,
    contract: Uuid,
    other_contract: Uuid,
    budget: Uuid,
}

impl Graph {
    async fn create(fixture: &Fixture, ids: [Uuid; 4]) -> Self {
        let [work, contract, other_contract, budget] = ids;
        let tenant = Uuid::new_v4();
        let proposer = Uuid::new_v4();
        let approver = Uuid::new_v4();
        for actor in [proposer, approver] {
            sqlx::query(
                "INSERT INTO canteiro_auth.users(id,email,password_hash,verified)
                         VALUES($1,$2,'test-only',true)",
            )
            .bind(actor)
            .bind(format!("{actor}@example.invalid"))
            .execute(&fixture.admin)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO canteiro.organizations(tenant_id,name,created_by,access_code_hash)
                     VALUES($1,'Empresa comercial fictícia',$2,$3)",
        )
        .bind(tenant)
        .bind(proposer)
        .bind([9_u8; 32].as_slice())
        .execute(&fixture.admin)
        .await
        .unwrap();
        for actor in [proposer, approver] {
            sqlx::query(
                "INSERT INTO canteiro.organization_members(tenant_id,user_id,role)
                         VALUES($1,$2,'member')",
            )
            .bind(tenant)
            .bind(actor)
            .execute(&fixture.admin)
            .await
            .unwrap();
        }
        for (id, kind, parent) in [
            (work, "work", None),
            (contract, "contract", Some(work)),
            (other_contract, "contract", Some(work)),
            (budget, "budget", Some(contract)),
        ] {
            sqlx::query(
                "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by)
                         VALUES($1,$2,$3,'Escopo de teste',$4,$5)",
            )
            .bind(tenant)
            .bind(id)
            .bind(kind)
            .bind(parent)
            .bind(proposer)
            .execute(&fixture.admin)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO canteiro.portfolio_works(tenant_id,id,title,status,data,created_by)
                     VALUES($1,$2,'Obra de teste','planned','{}',$3)",
        )
        .bind(tenant)
        .bind(work)
        .bind(proposer)
        .execute(&fixture.admin)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO canteiro.portfolio_contract_links(tenant_id,work_id,contract_id)
                     VALUES($1,$2,$3)",
        )
        .bind(tenant)
        .bind(work)
        .bind(contract)
        .execute(&fixture.admin)
        .await
        .unwrap();
        sqlx::query("INSERT INTO canteiro.access_policies(
                         tenant_id,scope_id,action,threshold,approvals_above_threshold,segregate_proposer)
                     VALUES($1,$2,'approve_change',1000,1,true)")
            .bind(tenant).bind(contract).execute(&fixture.admin).await.unwrap();
        for scope in [contract, other_contract] {
            Self::grant_manager(
                fixture,
                tenant,
                scope,
                proposer,
                &["view", "edit_contract_record"],
            )
            .await;
        }
        Self {
            tenant,
            proposer,
            approver,
            work,
            contract,
            other_contract,
            budget,
        }
    }

    async fn grant_manager(
        fixture: &Fixture,
        tenant: Uuid,
        scope: Uuid,
        actor: Uuid,
        actions: &[&str],
    ) -> Uuid {
        let grant = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO canteiro.access_grants
                     (tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by)
                     VALUES($1,$2,$3,$4,'manager',$5,0,clock_timestamp()-interval '1 hour',$4)",
        )
        .bind(tenant)
        .bind(grant)
        .bind(scope)
        .bind(actor)
        .bind(actions)
        .execute(&fixture.admin)
        .await
        .unwrap();
        grant
    }

    async fn connect(&self, store: &AuthStore, actor: Uuid) -> AuthTransaction {
        let mut tx = store.begin().await.unwrap();
        tx.org_set_actor(actor).await.unwrap();
        tx.org_set_tenant(self.tenant).await.unwrap();
        tx
    }

    async fn write_budget(
        &self,
        tx: &mut AuthTransaction,
        actor: Uuid,
        previous: Option<i64>,
        change: (&str, Option<BudgetTransition>),
        evidence: &Value,
        price: &str,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        let (state, transition) = change;
        let payload = json!({
            "budget_id": self.budget, "revision": previous.unwrap_or(0)+1,
            "variations": [{ "id": "v-1", "work_id": self.work }],
            "status": state, "explicit_price": price
        })
        .to_string();
        let write = BudgetWrite {
            tenant: self.tenant,
            scope: self.budget,
            expected: previous,
            actor,
            operation_key: Uuid::new_v4(),
            fingerprint: &[11; 32],
            reason: "Conferência de teste",
            state,
            payload: &payload,
        };
        match transition {
            Some(transition) => {
                tx.budget_write_transition(&write, transition, &evidence.to_string())
                    .await
            }
            None => tx.budget_write(&write).await,
        }
    }

    async fn write_contract(
        &self,
        tx: &mut AuthTransaction,
        scope: Uuid,
        previous: Option<i64>,
        key: Uuid,
        change: (&str, &Value),
    ) -> Result<Option<StoredCommercialVersion>, AuthStoreError> {
        let (action, payload) = change;
        if action == "create_contract" {
            assert!(
                tx.commercial_require_contract_manager(self.tenant, scope)
                    .await
                    .unwrap()
            );
        }
        tx.commercial_write(&CommercialWrite {
            tenant: self.tenant,
            kind: CommercialKind::Contract,
            scope,
            id: scope,
            expected: previous,
            actor: self.proposer,
            operation_key: key,
            fingerprint: &[29; 32],
            reason: "Alteração válida de teste",
            action,
            payload: &payload.to_string(),
            contract_number: Some((2027, 1)),
        })
        .await
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn commercial_versions_are_sequential_idempotent_and_tenant_private() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(TransactionLimits::default()).await;
    let store = AuthStore::new(database.clone());
    let ids = std::array::from_fn(|_| Uuid::new_v4());
    let a = Graph::create(&fixture, ids).await;
    let b = Graph::create(&fixture, ids).await;
    let key = Uuid::new_v4();
    let draft = json!({ "contract": {"works": {}, "pending_events": [], "formalization": null} });

    for graph in [&a, &b] {
        let mut tx = graph.connect(&store, graph.proposer).await;
        assert_eq!(
            tx.commercial_next_contract_sequence(graph.tenant, 2027)
                .await
                .unwrap(),
            1
        );
        let saved = graph
            .write_contract(
                &mut tx,
                graph.contract,
                None,
                key,
                ("create_contract", &draft),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.version, 1);
        assert_eq!(
            tx.commercial_next_contract_sequence(graph.tenant, 2027)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            tx.commercial_next_contract_sequence(graph.tenant, 2028)
                .await
                .unwrap(),
            1
        );
        // A mesma empresa não reutiliza o número anual em outra referência.
        assert!(
            graph
                .write_contract(
                    &mut tx,
                    graph.other_contract,
                    None,
                    Uuid::new_v4(),
                    ("create_contract", &draft)
                )
                .await
                .unwrap()
                .is_none()
        );
        tx.commit().await.unwrap();
    }

    let mut own = a.connect(&store, a.proposer).await;
    let receipt = own
        .commercial_operation(a.tenant, CommercialKind::Contract, a.contract, key)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.actor_id, a.proposer);
    assert_eq!(receipt.fingerprint, [29; 32]);
    assert!(
        own.commercial_operation(a.tenant, CommercialKind::Contract, a.other_contract, key)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        own.commercial_current(
            b.tenant,
            CommercialKind::Contract,
            b.contract,
            b.contract,
            false
        )
        .await
        .unwrap()
        .is_none()
    );
    let records = own
        .commercial_list(a.tenant, CommercialKind::Contract, &[a.contract], None, 10)
        .await
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].contract_sequence, Some(1));
    let after = own
        .commercial_list(
            a.tenant,
            CommercialKind::Contract,
            &[a.contract],
            Some(a.contract),
            10,
        )
        .await
        .unwrap();
    assert!(after.is_empty());
    assert!(
        a.write_contract(
            &mut own,
            a.contract,
            Some(9),
            Uuid::new_v4(),
            ("update_contract", &draft)
        )
        .await
        .unwrap()
        .is_none()
    );

    let quote = Uuid::new_v4();
    let invited = json!({ "request": { "invitations": [{ "actor_id": a.approver }] } }).to_string();
    let quotation = own
        .commercial_write(&CommercialWrite {
            tenant: a.tenant,
            kind: CommercialKind::Quote,
            scope: a.budget,
            id: quote,
            expected: None,
            actor: a.proposer,
            operation_key: key,
            fingerprint: &[6; 32],
            reason: "Teste de cotação",
            action: "create_quote",
            payload: &invited,
            contract_number: None,
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(quotation.version, 1);
    assert!(
        own.commercial_invited_quotes(a.tenant, a.approver, 10)
            .await
            .unwrap()
            .is_empty()
    );
    own.commit().await.unwrap();

    let mut someone_else = a.connect(&store, a.approver).await;
    assert_eq!(
        someone_else
            .commercial_invited_quotes(a.tenant, a.approver, 10)
            .await
            .unwrap(),
        vec![(a.budget, quote)]
    );
    assert!(
        someone_else
            .commercial_operation(a.tenant, CommercialKind::Quote, a.budget, key)
            .await
            .unwrap()
            .is_none()
    );
    let forbidden = sqlx::query(
        "UPDATE canteiro.commercial_versions SET payload='{}'
                                WHERE tenant_id=$1 AND id=$2",
    )
    .bind(a.tenant)
    .bind(quote)
    .execute(&mut *someone_else.tx)
    .await
    .unwrap_err();
    assert_eq!(sql_state(&forbidden), "42501");
    drop(someone_else);

    drop(store);
    database.pool.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn exact_approval_is_locked_when_binding_and_pending_events_cannot_change_terms() {
    use BudgetTransition::{Approve, Deapprove, Finalize, StartReview};
    let fixture = Fixture::ready().await;
    let database = fixture.database(TransactionLimits::default()).await;
    let store = AuthStore::new(database.clone());
    let graph = Arc::new(Graph::create(&fixture, std::array::from_fn(|_| Uuid::new_v4())).await);
    let mut setup = graph.connect(&store, graph.proposer).await;
    let empty = json!({});
    let reviewer = json!({ "proposer_id": graph.proposer });
    for (prior, stage, evidence) in [
        (None, ("draft", None), &empty),
        (Some(1), ("review", Some(StartReview)), &empty),
        (Some(2), ("finalized", Some(Finalize)), &reviewer),
    ] {
        graph
            .write_budget(&mut setup, graph.proposer, prior, stage, evidence, "10.00")
            .await
            .unwrap()
            .unwrap();
    }
    let initial = json!({ "contract": {
        "declared_value": "10.00", "works": {}, "formalization": null, "pending_events": []
    }});
    graph
        .write_contract(
            &mut setup,
            graph.contract,
            None,
            Uuid::new_v4(),
            ("create_contract", &initial),
        )
        .await
        .unwrap()
        .unwrap();
    setup.commit().await.unwrap();

    let approval = Uuid::new_v4();
    let approved_hash = "a".repeat(64);
    let evidence = json!({ "approval_id": approval, "approved_hash": approved_hash });
    for (actor, price, action) in [
        (graph.proposer, "10.00", Some(Approve)),
        (graph.approver, "11.00", Some(Approve)),
        (graph.approver, "10.00", None),
    ] {
        let mut denied = graph.connect(&store, actor).await;
        assert!(
            graph
                .write_budget(
                    &mut denied,
                    actor,
                    Some(3),
                    ("approved", action),
                    &evidence,
                    price
                )
                .await
                .is_err()
        );
        drop(denied);
    }
    let mut approving = graph.connect(&store, graph.approver).await;
    let approved = graph
        .write_budget(
            &mut approving,
            graph.approver,
            Some(3),
            ("approved", Some(Approve)),
            &evidence,
            "10.00",
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(approved.version, 4);
    assert_eq!(approved.action, "approve");
    assert_eq!(
        serde_json::from_str::<Value>(&approved.evidence).unwrap(),
        evidence
    );
    approving.commit().await.unwrap();

    let mut linked = initial;
    linked["contract"]["works"][graph.work.to_string()] = json!({ "budget_link": {
        "scope": graph.budget, "revision": 4, "approval_id": approval,
        "approved_hash": approved_hash, "variation_id": "v-1"
    }});
    let binding_args = ContractBudgetBinding {
        tenant: graph.tenant,
        contract_scope: graph.contract,
        contract_id: graph.contract,
        contract_version: 2,
        work: graph.work,
        budget_scope: graph.budget,
        budget_version: 4,
        variation: "v-1",
        approval_id: approval,
        approved_hash: &approved_hash,
    };
    let mut invalid = graph.connect(&store, graph.proposer).await;
    graph
        .write_contract(
            &mut invalid,
            graph.contract,
            Some(1),
            Uuid::new_v4(),
            ("bind_budget", &linked),
        )
        .await
        .unwrap()
        .unwrap();
    let invalid_hash = "b".repeat(64);
    assert!(
        !invalid
            .contract_budget_bind(&ContractBudgetBinding {
                approved_hash: &invalid_hash,
                ..binding_args
            })
            .await
            .unwrap()
    );
    // Uma versão que promete vínculo sem guardar a fonte não fica no banco.
    assert!(invalid.commit().await.is_err());

    let mut binding = graph.connect(&store, graph.proposer).await;
    let head = binding
        .budget_current(graph.tenant, graph.budget)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(head.version, 4);
    graph
        .write_contract(
            &mut binding,
            graph.contract,
            Some(1),
            Uuid::new_v4(),
            ("bind_budget", &linked),
        )
        .await
        .unwrap()
        .unwrap();
    assert!(binding.contract_budget_bind(&binding_args).await.unwrap());

    let (attempted, started) = tokio::sync::oneshot::channel();
    let deapprove_graph = graph.clone();
    let deapprove_store = store.clone();
    let mut concurrent = tokio::spawn(async move {
        let mut tx = deapprove_graph
            .connect(&deapprove_store, deapprove_graph.approver)
            .await;
        attempted.send(()).unwrap();
        let outcome = deapprove_graph
            .write_budget(
                &mut tx,
                deapprove_graph.approver,
                Some(4),
                ("review", Some(Deapprove)),
                &json!({}),
                "10.00",
            )
            .await;
        assert!(outcome.is_err());
    });
    started.await.unwrap();
    assert!(
        timeout(Duration::from_millis(35), &mut concurrent)
            .await
            .is_err()
    );
    binding.commit().await.unwrap();
    concurrent.await.unwrap();

    let mut direct_edit = linked.clone();
    direct_edit["contract"]["works"][graph.work.to_string()]["services"] = json!([]);
    let mut denied = graph.connect(&store, graph.proposer).await;
    assert!(
        graph
            .write_contract(
                &mut denied,
                graph.contract,
                Some(2),
                Uuid::new_v4(),
                ("update_contract", &direct_edit)
            )
            .await
            .is_err()
    );
    drop(denied);

    let mut formalized = linked;
    formalized["contract"]["formalization"] = json!({ "actor": graph.proposer });
    formalized["formalization_policy"] = json!({ "version": 1, "rule": {
        "threshold": "1000.00", "approvals_above_threshold": 1, "segregate_proposer": true
    }});
    let mut formalize = graph.connect(&store, graph.proposer).await;
    assert!(
        formalize
            .budget_has_contract_binding(graph.tenant, graph.budget, 4)
            .await
            .unwrap()
    );
    let frozen = graph
        .write_contract(
            &mut formalize,
            graph.contract,
            Some(2),
            Uuid::new_v4(),
            ("formalize", &formalized),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(frozen.version, 3);
    formalize.commit().await.unwrap();

    let mut pending = formalized.clone();
    pending["contract"]["pending_events"] =
        json!([{ "actor": graph.proposer, "reason": "Pendência documental" }]);
    let mut forgery = pending.clone();
    forgery["contract"]["declared_value"] = json!("1.00");
    let mut invalid_pending = graph.connect(&store, graph.proposer).await;
    assert!(
        graph
            .write_contract(
                &mut invalid_pending,
                graph.contract,
                Some(3),
                Uuid::new_v4(),
                ("record_pending", &forgery)
            )
            .await
            .is_err()
    );
    drop(invalid_pending);
    let mut valid_pending = graph.connect(&store, graph.proposer).await;
    graph
        .write_contract(
            &mut valid_pending,
            graph.contract,
            Some(3),
            Uuid::new_v4(),
            ("record_pending", &pending),
        )
        .await
        .unwrap()
        .unwrap();
    let original = valid_pending
        .commercial_version(
            graph.tenant,
            CommercialKind::Contract,
            graph.contract,
            graph.contract,
            3,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&original.payload).unwrap(),
        formalized
    );
    valid_pending.commit().await.unwrap();

    // Começar um novo rascunho não reescreve nem transfere a aprovação de origem.
    let mut wrong_duplicate = graph.connect(&store, graph.proposer).await;
    assert!(
        graph
            .write_budget(
                &mut wrong_duplicate,
                graph.proposer,
                Some(4),
                ("draft", Some(BudgetTransition::Duplicate)),
                &json!({ "source_revision": 4 }),
                "11.00"
            )
            .await
            .is_err()
    );
    drop(wrong_duplicate);
    let mut duplicate = graph.connect(&store, graph.proposer).await;
    let copy = graph
        .write_budget(
            &mut duplicate,
            graph.proposer,
            Some(4),
            ("draft", Some(BudgetTransition::Duplicate)),
            &json!({ "source_revision": 4 }),
            "10.00",
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!((copy.version, copy.state.as_str()), (5, "draft"));
    let source = duplicate
        .budget_version(graph.tenant, graph.budget, 4)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (source.state.as_str(), source.evidence),
        ("approved", approved.evidence)
    );
    assert!(
        duplicate
            .budget_has_contract_binding(graph.tenant, graph.budget, 4)
            .await
            .unwrap()
    );
    assert!(
        !duplicate
            .budget_has_contract_binding(graph.tenant, graph.budget, 5)
            .await
            .unwrap()
    );
    duplicate.commit().await.unwrap();

    drop(store);
    database.pool.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn commercial_contract_cannot_lose_the_last_usable_permanent_manager() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(TransactionLimits::default()).await;
    let store = AuthStore::new(database.clone());
    let graph = Graph::create(&fixture, std::array::from_fn(|_| Uuid::new_v4())).await;
    Graph::grant_manager(
        &fixture,
        graph.tenant,
        graph.contract,
        graph.approver,
        &["edit_contract_record"],
    )
    .await;
    let mut setup = graph.connect(&store, graph.proposer).await;
    assert!(
        setup
            .commercial_require_contract_manager(graph.tenant, graph.contract)
            .await
            .unwrap()
    );
    assert!(
        !setup
            .commercial_require_contract_manager(graph.tenant, graph.budget)
            .await
            .unwrap()
    );
    let grant = setup
        .access_grants(graph.tenant)
        .await
        .unwrap()
        .into_iter()
        .find(|g| g.scope_id == graph.contract && g.user_id == graph.proposer)
        .unwrap();
    setup.commit().await.unwrap();

    let mut deny = graph.connect(&store, graph.proposer).await;
    assert!(
        deny.access_revoke_grant(graph.tenant, grant.id, grant.version)
            .await
            .is_err()
    );
    drop(deny);

    Graph::grant_manager(
        &fixture,
        graph.tenant,
        graph.contract,
        graph.approver,
        &["view", "edit_contract_record"],
    )
    .await;
    let mut transferred = graph.connect(&store, graph.proposer).await;
    assert!(
        transferred
            .access_revoke_grant(graph.tenant, grant.id, grant.version)
            .await
            .unwrap()
    );
    transferred.commit().await.unwrap();

    drop(store);
    database.pool.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn commercial_runtime_refuses_direct_snapshot_and_privacy_grants() {
    let fixture = Fixture::ready().await;
    let role = quoted_identifier(&fixture.runtime_role);
    let quick = TransactionLimits::new(1, 240, 150, 90, 350).unwrap();
    for (table, acl) in [
        ("commercial_versions", "UPDATE (payload)"),
        ("budget_versions", "UPDATE (lifecycle_evidence)"),
        ("contract_budget_bindings", "INSERT (approval_id)"),
        ("quote_attachment_privacy", "INSERT (owner_id)"),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "GRANT {acl} ON canteiro.{table} TO {role}"
        )))
        .execute(&fixture.admin)
        .await
        .unwrap();
        assert!(
            Database::connect(&fixture.runtime, DatabaseEnvironment::Test, quick)
                .await
                .is_err(),
            "{table} {acl}"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE {acl} ON canteiro.{table} FROM {role}"
        )))
        .execute(&fixture.admin)
        .await
        .unwrap();
    }
    fixture.database(limits()).await.close().await;
    fixture.cleanup().await;
}
