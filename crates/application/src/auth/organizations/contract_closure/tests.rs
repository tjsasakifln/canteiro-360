//! #50 contra PostgreSQL real: encerrar não apaga direitos nem obrigações.
use super::{
    Fixture,
    contract_start_tests::scoped_grant,
    finance_tests::{Finance, seed_finance},
    formal_amendments_tests::{
        delta, detail as change_detail, formalize, pdf, release, request, seed_change,
    },
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{contract_closure::*, finance::*};
use canteiro_domain::{
    CivilDate, EntityId, TenantId,
    calendar::execution_end,
    contract_closure::{ClosureKind, TerminationForm},
    contracts::ExecutionState,
    decimal::Money,
    finance::OriginKind,
    measurement_records::MeasurementPurpose,
    measurement_review::EvidenceDocument,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}

struct Closing<'a> {
    f: &'a Fixture,
    x: &'a FinalFixture,
    contract: EntityId,
}

impl Closing<'_> {
    async fn page(&self) -> ClosureDetail {
        self.f
            .service
            .closure_page(&self.x.graph.owner.token, None, Some(self.contract))
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn command(
        &self,
        kind: ClosureKind,
        on: CivilDate,
        document: Option<EvidenceDocument>,
    ) -> ClosureCommand {
        ClosureCommand {
            context: self.x.owner_context.clone(),
            contract: self.contract,
            expected_version: self.page().await.version,
            operation_key: Uuid::new_v4().to_string(),
            kind,
            form: (kind == ClosureKind::Termination).then_some(TerminationForm::Mutual),
            effective_on: on,
            document,
            reason: "Ato de encerramento de ensaio".into(),
        }
    }
    async fn send(&self, command: ClosureCommand) -> Result<ClosureReceipt, AuthError> {
        self.f
            .service
            .closure_execute(&self.x.graph.owner.token, command)
            .await
    }
    async fn refused(&self, command: ClosureCommand) -> String {
        let error = self.send(command).await.unwrap_err();
        assert_eq!(error.kind(), AuthErrorKind::InvalidInput, "{error:?}");
        error.message().to_owned()
    }
    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM canteiro.{table} WHERE tenant_id=$1"
        )))
        .bind(self.x.graph.tenant)
        .fetch_one(&self.f.admin)
        .await
        .unwrap()
    }
}

async fn advance(
    fin: &Finance<'_>,
    contract: EntityId,
    amount: &str,
) -> Result<EntityId, AuthError> {
    let request = fin
        .authorize(ContractAuthorizationKind::Advance, amount)
        .await?;
    fin.approve(contract, request).await?;
    Ok(fin.origin(OriginKind::Advance).await.id)
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn termination_stops_new_obligations_and_keeps_every_open_balance() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let change = seed_change(&f, &x).await;
    let (target, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "60").await;
    let receipt = x.consolidate(&f, target, version).await;
    x.approve(&f, target, &receipt).await;
    let fin = seed_finance(&f, &x).await;
    let due = execution_end(g.day, 30).unwrap();
    let origin = fin.origin(OriginKind::Measurement).await.id;
    let title = fin
        .run(fin.issue(origin, "400", due, vec![]))
        .await
        .unwrap();
    let account = fin
        .run(FinanceChange::Account {
            name: "Conta de obras".into(),
        })
        .await
        .unwrap();
    let paid_in = advance(&fin, g.contract, "100").await.unwrap();
    let prepaid = fin
        .run(fin.issue(paid_in, "100", due, vec![]))
        .await
        .unwrap();
    fin.settle(prepaid, "100", account, "100").await.unwrap();

    let service = change_detail(&f, &x).await.works[0].services[0].id.clone();
    let proposal = release(&f, &x, &change, vec![delta(&service, "5")], None).await;

    let c = Closing {
        f: &f,
        x: &x,
        contract: g.contract,
    };
    let next = execution_end(g.day, 1).unwrap();
    let signed = pdf(&f, &x, g.contract, "Termo de rescisão").await;
    let before = c.page().await;
    assert_eq!(before.available, [ClosureKind::Termination]);
    assert_eq!(before.situation.last_activity, Some(g.day));

    // Tipo, prova, forma e data são conferidos antes de qualquer registro.
    let ask = |kind, on, document| c.command(kind, on, document);
    c.refused(ask(ClosureKind::Termination, next, None).await)
        .await;
    let text = c
        .refused(ask(ClosureKind::Cancellation, next, Some(signed)).await)
        .await;
    assert!(text.contains("rescisão"));
    c.refused(ask(ClosureKind::Expiry, next, Some(signed)).await)
        .await;
    c.refused(ask(ClosureKind::Reinstatement, next, Some(signed)).await)
        .await;
    let early = g.day.as_naive_date().previous_day().unwrap();
    let early = CivilDate::from_naive_date(early).unwrap();
    c.refused(ask(ClosureKind::Termination, early, Some(signed)).await)
        .await;
    let mut formless = ask(ClosureKind::Termination, next, Some(signed)).await;
    formless.form = None;
    c.refused(formless).await;
    let mut foreign = ask(ClosureKind::Termination, next, Some(signed)).await;
    foreign.document = Some(pdf(&f, &x, g.work, "Documento da obra").await);
    c.refused(foreign).await;

    // Quem apenas consulta o contrato não o encerra.
    let command = ask(ClosureKind::Termination, next, Some(signed)).await;
    assert_eq!(
        f.service
            .closure_execute(&g.supplier.token, command.clone())
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );

    let counts = (
        c.count("measurement_versions").await,
        c.count("financial_titles").await,
        c.count("commercial_versions").await,
        c.count("document_versions").await,
    );
    let (a, b) = tokio::join!(c.send(command.clone()), c.send(command.clone()));
    assert_ne!(a.unwrap().repeated, b.unwrap().repeated);
    let mut changed = command;
    changed.reason = "Outro conteúdo".into();
    assert_eq!(
        c.send(changed).await.unwrap_err().kind(),
        AuthErrorKind::Conflict
    );
    assert_eq!(
        counts,
        (
            c.count("measurement_versions").await,
            c.count("financial_titles").await,
            c.count("commercial_versions").await,
            c.count("document_versions").await,
        )
    );
    let page = c.page().await;
    assert_eq!(page.situation.closed_on, Some(next));
    assert_eq!(page.available, [ClosureKind::Reinstatement]);
    let b = page.balances.unwrap();
    assert_eq!(
        (b.contracted, b.measured, b.unexecuted),
        (money("1000"), money("600"), money("400"))
    );
    assert_eq!(
        (b.to_invoice, b.open_titles, b.advances),
        (money("200"), money("400"), money("100"))
    );
    assert_eq!(page.history[0].record.balances, b);
    let contract = f
        .service
        .commercial_contract(&g.owner.token, &x.owner_context, g.contract)
        .await
        .unwrap();
    assert_eq!(contract.execution_state, ExecutionState::Ended);
    assert!(!contract.editable);

    // Compromissos novos param, com a causa explicada.
    let refused = advance(&fin, g.contract, "50").await.unwrap_err();
    assert!(refused.message().contains("encerrado"), "{refused:?}");
    let command = formalize(&f, &x, request(&f, &x, proposal, next).await).await;
    let refused = f
        .service
        .formal_amendment_execute(&g.owner.token, command)
        .await
        .unwrap_err();
    assert!(refused.message().contains("encerrado"), "{refused:?}");
    let later = execution_end(next, 1).unwrap();
    let refused = x
        .try_open(&f, later, MeasurementPurpose::Partial)
        .await
        .unwrap_err();
    assert!(refused.message().contains("encerrado"), "{refused:?}");
    // O serviço executado até o encerramento ainda pode ser medido.
    x.try_open(&f, next, MeasurementPurpose::Partial)
        .await
        .unwrap();

    // Liquidações legítimas seguem: título do que foi medido, baixa e amortização.
    let rest = fin
        .run(fin.issue(origin, "200", due, vec![]))
        .await
        .unwrap();
    fin.settle(rest, "200", account, "200").await.unwrap();
    fin.settle(title, "400", account, "150").await.unwrap();
    let b = c.page().await.balances.unwrap();
    assert_eq!(
        (b.to_invoice, b.open_titles, b.advances),
        (money("0"), money("250"), money("100"))
    );

    // Só um ato documentado devolve ao contrato a capacidade de contratar.
    c.refused(ask(ClosureKind::Termination, next, Some(signed)).await)
        .await;
    c.refused(ask(ClosureKind::Reinstatement, next, None).await)
        .await;
    let back = pdf(&f, &x, g.contract, "Termo de restabelecimento").await;
    c.send(ask(ClosureKind::Reinstatement, next, Some(back)).await)
        .await
        .unwrap();
    let page = c.page().await;
    assert_eq!(page.situation.closed_on, None);
    assert_eq!(page.history.len(), 2);
    let request = request(&f, &x, proposal, next).await;
    let command = formalize(&f, &x, request).await;
    f.service
        .formal_amendment_execute(&g.owner.token, command)
        .await
        .unwrap();
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn cancelled_draft_cannot_be_signed_later_and_hides_values_without_finance_role() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let draft = Uuid::new_v4();
    let contract = EntityId::from_uuid(draft).unwrap();
    let copy = async |sql: &'static str| {
        sqlx::query(sql)
            .bind(g.tenant)
            .bind(g.contract.as_uuid())
            .bind(draft)
            .execute(&f.admin)
            .await
            .unwrap();
    };
    copy("INSERT INTO canteiro.access_scopes SELECT (jsonb_populate_record(s,jsonb_build_object('id',$3::UUID,'name','Contrato em rascunho'))).* FROM canteiro.access_scopes s WHERE (s.tenant_id,s.id)=($1,$2)").await;
    scoped_grant(
        &f,
        TenantId::from_uuid(g.tenant).unwrap(),
        &g.owner,
        &g.owner,
        contract,
        ("manager", &["view", "edit_contract_record"], 0),
    )
    .await;
    let mut tx = f.admin.begin().await.unwrap();
    for sql in [
        "INSERT INTO canteiro.access_requirements SELECT (jsonb_populate_record(r,jsonb_build_object('scope_id',$3::UUID))).* FROM canteiro.access_requirements r WHERE (r.tenant_id,r.scope_id)=($1,$2)",
        "INSERT INTO canteiro.commercial_records SELECT (jsonb_populate_record(r,jsonb_build_object('id',$3::UUID,'scope_id',$3::UUID,'current_version',1,'contract_sequence',r.contract_sequence+1))).* FROM canteiro.commercial_records r WHERE (r.tenant_id,r.id)=($1,$2)",
        "INSERT INTO canteiro.commercial_versions SELECT (jsonb_populate_record(v,jsonb_build_object('id',$3::UUID,'scope_id',$3::UUID,'version',1,'operation_key',gen_random_uuid(),'payload',jsonb_set(jsonb_set(v.payload,'{contract,formalization}','null'),'{contract,id}',to_jsonb($3::TEXT))))).* FROM canteiro.commercial_versions v WHERE (v.tenant_id,v.id)=($1,$2) ORDER BY v.version LIMIT 1",
    ] {
        sqlx::query(sql)
            .bind(g.tenant)
            .bind(g.contract.as_uuid())
            .bind(draft)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let c = Closing {
        f: &f,
        x: &x,
        contract,
    };
    let page = c.page().await;
    assert_eq!(page.available, [ClosureKind::Cancellation]);
    let today = page.situation.today;
    c.refused(c.command(ClosureKind::Termination, today, None).await)
        .await;
    c.send(c.command(ClosureKind::Cancellation, today, None).await)
        .await
        .unwrap();
    let page = c.page().await;
    assert_eq!(page.situation.closed_on, Some(today));
    assert_eq!(page.history[0].record.balances.contracted, money("1000"));
    // Quem só consulta o contrato vê o ato, sem os valores guardados nele.
    let (viewer, _, _) = &x.approvals[0];
    scoped_grant(
        &f,
        TenantId::from_uuid(g.tenant).unwrap(),
        &g.owner,
        viewer,
        contract,
        ("viewer", &["view"], 0),
    )
    .await;
    let seen = f
        .service
        .closure_page(&viewer.token, None, Some(contract))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert!(seen.balances.is_none() && !seen.may_close && seen.documents.is_empty());
    assert_eq!(seen.history[0].record.balances.contracted, money("0"));
    let formalize = sqlx::query(
        "INSERT INTO canteiro.commercial_versions SELECT (jsonb_populate_record(v,jsonb_build_object('version',2,'operation_key',gen_random_uuid()))).* FROM canteiro.commercial_versions v WHERE (v.tenant_id,v.id)=($1,$2)",
    )
    .bind(g.tenant)
    .bind(draft)
    .execute(&f.admin)
    .await
    .unwrap_err();
    assert_eq!(
        formalize.as_database_error().unwrap().code().as_deref(),
        Some("CT360")
    );
    // O outro contrato segue em vigor.
    let other = Closing {
        contract: g.contract,
        ..c
    };
    assert!(other.page().await.situation.closed_on.is_none());
    f.close().await;
}

// Regressões da revisão independente das etapas #50 a #59.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn a_pending_advance_is_not_approved_after_termination() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let fin = seed_finance(&f, &x).await;
    let pending = fin
        .authorize(ContractAuthorizationKind::Advance, "100")
        .await
        .unwrap();
    let c = Closing {
        f: &f,
        x: &x,
        contract: g.contract,
    };
    let signed = pdf(&f, &x, g.contract, "Termo de rescisão").await;
    let today = c.page().await.situation.today;
    c.send(
        c.command(ClosureKind::Termination, today, Some(signed))
            .await,
    )
    .await
    .unwrap();
    assert!(advance(&fin, g.contract, "50").await.is_err());
    assert_eq!(c.page().await.pending, 1);
    let refused = fin.approve(g.contract, pending).await.unwrap_err();
    assert!(refused.message().contains("encerrado"), "{refused:?}");
}
