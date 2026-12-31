//! #59 contra PostgreSQL real: soma da carteira, corte, exportação e revogação.
use super::{
    Fixture, Person,
    contract_start_tests::scoped_grant,
    finance_tests::{Finance, released},
    measurement_finalization_tests::seed_final_fixture,
};
use crate::auth::{AuthError, AuthErrorKind, organizations::reports::run_next};
use canteiro_contracts::{reliability::ReliabilityScope, reports::*};
use canteiro_domain::{
    EntityId, TenantId, calendar::execution_end, decimal::Money, finance::OriginKind, reports::*,
};
use uuid::Uuid;

async fn desk(
    f: &Fixture,
    who: (&Person, &ReliabilityScope),
    key: Uuid,
    change: DeskChange,
) -> Result<DeskReceipt, AuthError> {
    f.service
        .desk_execute(
            &who.0.token,
            DeskCommand {
                context: who.1.clone(),
                operation_key: key.to_string(),
                change,
            },
        )
        .await
}
async fn live(f: &Fixture, who: &Person, filter: ReportFilter) -> ReportDocument {
    f.service
        .report_page(&who.token, None, filter, None, 1)
        .await
        .unwrap()
        .document
        .unwrap()
}
fn total(d: &ReportDocument, name: &str) -> Money {
    match &d.totals.iter().find(|t| t.0 == name).unwrap().1 {
        ReportCell::Money(v) => *v,
        other => panic!("{other:?}"),
    }
}
fn money(v: &str) -> Money {
    v.parse().unwrap()
}

/// Divide a obra em dois municípios, para provar que a soma não duplica.
async fn two_towns(f: &Fixture, work: EntityId) {
    let data: String = sqlx::query_scalar("SELECT data FROM canteiro.portfolio_works WHERE id=$1")
        .bind(work.as_uuid())
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let mut data: serde_json::Value = serde_json::from_str(&data).unwrap();
    data["localities"] = serde_json::json!([
        {"municipality":"Joinville","uf":"SC","percentage":"33.33","dimension":"1"},
        {"municipality":"Araquari","uf":"SC","percentage":"66.67","dimension":"2"}
    ]);
    sqlx::query("UPDATE canteiro.portfolio_works SET data=$2 WHERE id=$1")
        .bind(work.as_uuid())
        .bind(data.to_string())
        .execute(&f.admin)
        .await
        .unwrap();
}

async fn with_titles<'a>(
    f: &'a Fixture,
    x: &'a super::measurement_finalization_tests::FinalFixture,
) -> Finance<'a> {
    let fin = released(f, x, "60").await;
    let origin = fin.origin(OriginKind::Measurement).await;
    let due = execution_end(x.graph.day, 40).unwrap();
    for amount in ["400", "200"] {
        fin.run(fin.issue(origin.id, amount, due, vec![]))
            .await
            .unwrap();
    }
    fin
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn every_report_reads_its_source_and_the_portfolio_is_not_counted_twice() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let _fin = with_titles(&f, &x).await;
    let g = &x.graph;
    two_towns(&f, g.work).await;
    let t = TenantId::from_uuid(g.tenant).unwrap();
    let budgets: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM canteiro.access_scopes WHERE tenant_id=$1 AND kind='budget'",
    )
    .bind(g.tenant)
    .fetch_all(&f.admin)
    .await
    .unwrap();
    for id in budgets {
        let scope = EntityId::from_uuid(id).unwrap();
        scoped_grant(&f, t, &g.owner, &g.owner, scope, ("viewer", &["view"], 0)).await;
    }
    let mut filled = vec![];
    for kind in ReportKind::ALL {
        let d = live(&f, &g.owner, ReportFilter::new(*kind)).await;
        assert!(
            d.rows.iter().all(|r| r.cells.len() == kind.columns().len()),
            "{kind:?}"
        );
        assert!(d.rows.iter().all(|r| r.link.starts_with('/')), "{kind:?}");
        if !d.rows.is_empty() {
            filled.push(*kind);
        }
    }
    for kind in [
        ReportKind::Consistency,
        ReportKind::Portfolio,
        ReportKind::Municipality,
        ReportKind::Contracts,
        ReportKind::Services,
        ReportKind::Budgets,
        ReportKind::Schedules,
        ReportKind::Measurements,
        ReportKind::Documents,
        ReportKind::History,
    ] {
        assert!(filled.contains(&kind), "{kind:?}");
    }

    let carteira = live(&f, &g.owner, ReportFilter::new(ReportKind::Portfolio)).await;
    let towns = live(&f, &g.owner, ReportFilter::new(ReportKind::Municipality)).await;
    assert_eq!(towns.rows.len(), 2);
    let finance = f
        .service
        .finance_page(&g.owner.token, None, None)
        .await
        .unwrap();
    for (name, expected) in [
        ("Custo comprometido", finance.portfolio.cost.committed),
        ("Custo medido", finance.portfolio.cost.measured),
        ("Receita contratada", finance.portfolio.revenue.committed),
        ("Receita medida", finance.portfolio.revenue.measured),
    ] {
        assert_eq!(total(&carteira, name).value(), expected.value(), "{name}");
        assert_eq!(total(&towns, name).value(), expected.value(), "{name}");
    }
    assert!(
        towns
            .totals
            .contains(&("Obras".into(), ReportCell::Number("1".into())))
    );

    // O município aberto mostra a mesma parcela da linha que o abriu.
    let mut one = ReportFilter::new(ReportKind::Municipality);
    one.municipality = Some("joinville/sc".into());
    let detail = live(&f, &g.owner, one).await;
    let line = towns
        .rows
        .iter()
        .find(|r| r.cells[0] == ReportCell::Text("Joinville/SC".into()))
        .unwrap();
    assert_eq!(detail.rows.len(), 1);
    assert_eq!(detail.rows[0].cells[2..], line.cells[2..]);

    // Títulos somam o mesmo que o financeiro, na natureza do contrato.
    let sums = [ReportKind::Receivables, ReportKind::Payables];
    let mut open = vec![];
    for kind in sums {
        let d = live(&f, &g.owner, ReportFilter::new(kind)).await;
        if !d.rows.is_empty() {
            assert_eq!(d.rows.len(), 2);
            open.push(total(&d, "Em aberto"));
        }
    }
    assert_eq!(open, [money("600.00")]);

    // O período usa a data de cada registro.
    let mut later = ReportFilter::new(ReportKind::Measurements);
    later.from = Some(execution_end(g.day, 4000).unwrap());
    assert!(live(&f, &g.owner, later).await.rows.is_empty());

    // Quem não tem papel financeiro não recebe valores de caixa.
    let viewer = &x.approvals[1].0;
    for kind in sums {
        assert!(
            live(&f, viewer, ReportFilter::new(kind))
                .await
                .rows
                .is_empty()
        );
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn an_export_matches_the_screen_and_closes_with_the_access() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let fin = with_titles(&f, &x).await;
    let g = &x.graph;
    let owner = (&g.owner, &x.owner_context);
    let filter = ReportFilter::new(ReportKind::Portfolio);
    let key = Uuid::new_v4();
    let change = DeskChange::Generate {
        filter: filter.clone(),
    };
    let asked = desk(&f, owner, key, change.clone()).await.unwrap();
    assert!(desk(&f, owner, key, change).await.unwrap().repeated);
    let screen = live(&f, &g.owner, filter.clone()).await;
    assert!(run_next(&f.database).await.unwrap());
    assert!(!run_next(&f.database).await.unwrap());
    let opened = f
        .service
        .report_page(&g.owner.token, None, filter.clone(), Some(asked.id), 1)
        .await
        .unwrap();
    assert_eq!(opened.requests[0].stage, ReportStage::Ready);
    let saved = opened.document.unwrap();
    assert_eq!((&saved.rows, &saved.totals), (&screen.rows, &screen.totals));

    let file = |format| f.service.report_download(&g.owner.token, asked.id, format);
    let shown = |v: Money| {
        canteiro_contracts::forms::format_decimal_pt_br(&v.value().fixed_text(2).unwrap())
    };
    let committed = shown(
        [
            total(&saved, "Custo comprometido"),
            total(&saved, "Receita contratada"),
        ]
        .into_iter()
        .max_by_key(|v| v.value())
        .unwrap(),
    );
    assert_eq!(committed, "1.000,00");
    let csv = String::from_utf8(file(ReportFormat::Csv).await.unwrap()).unwrap();
    assert!(csv.contains(&committed));
    assert!(csv.lines().next().unwrap().contains("Custo comprometido"));
    let pdf = lopdf::Document::load_mem(&file(ReportFormat::Pdf).await.unwrap()).unwrap();
    let text = pdf
        .extract_text(&pdf.get_pages().keys().copied().collect::<Vec<_>>())
        .unwrap();
    assert!(text.contains(&committed), "{text}");
    assert!(file(ReportFormat::Xlsx).await.unwrap().starts_with(b"PK"));

    // Um fato novo muda a tela e não altera o arquivo já gerado.
    let account = fin
        .run(canteiro_contracts::finance::FinanceChange::Account {
            name: "Conta de ensaio".into(),
        })
        .await
        .unwrap();
    let title = fin.detail().await.titles[0].clone();
    fin.settle(title.id, &title.open.to_string(), account, "100")
        .await
        .unwrap();
    assert_ne!(
        live(&f, &g.owner, filter.clone()).await.totals,
        saved.totals
    );
    let again = f
        .service
        .report_page(&g.owner.token, None, filter.clone(), Some(asked.id), 1)
        .await
        .unwrap();
    assert_eq!(again.document.unwrap().totals, saved.totals);

    // O arquivo é de quem pediu e fecha quando o acesso termina.
    let other = &x.approvals[1].0;
    assert!(
        f.service
            .report_download(&other.token, asked.id, ReportFormat::Csv)
            .await
            .is_err()
    );
    revoke(&f, g.owner.id).await;
    let closed = f
        .service
        .report_download(&g.owner.token, asked.id, ReportFormat::Pdf)
        .await
        .unwrap_err();
    assert_eq!(closed.kind(), AuthErrorKind::Forbidden);
    assert!(live(&f, &g.owner, filter).await.rows.is_empty());
}

async fn revoke(f: &Fixture, person: Uuid) {
    // A transferência obrigatória de papel tem testes próprios.
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("ALTER TABLE canteiro.access_grants DISABLE TRIGGER USER")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(),version=version+1
         WHERE user_id=$1 AND revoked_at IS NULL",
    )
    .bind(person)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("ALTER TABLE canteiro.access_grants ENABLE TRIGGER USER")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

/// Confere, no cenário de outra fatia, que o relatório lê o registro dela.
pub(super) async fn assert_listed(f: &Fixture, who: &Person, kinds: &[ReportKind]) {
    for kind in kinds {
        let d = live(f, who, ReportFilter::new(*kind)).await;
        assert!(!d.rows.is_empty(), "{kind:?}");
        assert!(d.rows.iter().all(|r| r.cells.len() == kind.columns().len()));
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn search_and_favorites_follow_the_current_access() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let (viewer, context) = (&x.approvals[1].0, &x.approvals[1].1);
    let name: String = sqlx::query_scalar("SELECT name FROM canteiro.access_scopes WHERE id=$1")
        .bind(g.work.as_uuid())
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let find = |who: &Person, query: &str| {
        let (token, query) = (who.token.clone(), query.to_owned());
        let service = &f.service;
        async move { service.finder_page(&token, None, &query).await.unwrap() }
    };
    let page = find(viewer, &name.to_uppercase()).await;
    assert!(page.records.iter().any(|r| r.scope == Some(g.work)));
    assert_eq!(
        find(viewer, "medição").await.tasks[0].2,
        "/privado/medicoes"
    );
    assert!(find(viewer, "").await.records.is_empty());

    let save = |change| desk(&f, (viewer, context), Uuid::new_v4(), change);
    let first = save(DeskChange::SaveRecord { scope: g.work })
        .await
        .unwrap();
    let twin = save(DeskChange::SaveRecord { scope: g.work })
        .await
        .unwrap();
    assert_eq!(first.id, twin.id);
    save(DeskChange::SaveTask {
        task: "medicoes".into(),
    })
    .await
    .unwrap();
    let mut filter = ReportFilter::new(ReportKind::Diary);
    filter.work = Some(g.work);
    save(DeskChange::SaveFilter {
        name: format!("Diário de {name}"),
        filter: filter.clone(),
    })
    .await
    .unwrap();
    let saved = find(viewer, "").await.saved;
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().all(|s| s.entry.is_some()));
    // Favorito é pessoal.
    assert!(find(&g.owner, "").await.saved.is_empty());
    assert!(
        desk(
            &f,
            (&g.owner, &x.owner_context),
            Uuid::new_v4(),
            DeskChange::Remove { item: first.id }
        )
        .await
        .is_err()
    );

    revoke(&f, viewer.id).await;
    let after = find(viewer, &name).await;
    assert!(after.records.is_empty() && !after.truncated);
    let report = f
        .service
        .report_page(
            &viewer.token,
            None,
            ReportFilter::new(ReportKind::Consistency),
            None,
            1,
        )
        .await
        .unwrap();
    let mut json = serde_json::to_string(&after).unwrap();
    json = json.replacen(&name, "", 1); // a própria palavra buscada
    json.push_str(&serde_json::to_string(&report).unwrap());
    assert!(!json.contains(&name), "{json}");
    assert_eq!(after.saved.iter().filter(|s| s.entry.is_none()).count(), 1);
    assert!(
        f.service
            .report_page(&viewer.token, None, filter, None, 1)
            .await
            .is_err()
    );
    // Sem nome, a referência ainda pode ser removida.
    save(DeskChange::Remove { item: first.id }).await.unwrap();
    assert_eq!(find(viewer, "").await.saved.len(), 1);
}

/// Volume do relatório de serviços, sem banco: nada some e o arquivo cabe.
#[test]
fn ten_thousand_rows_keep_every_line_in_all_files() {
    use crate::auth::organizations::reports::{csv, files};
    let row = |i: usize| ReportRow {
        scopes: vec![],
        cells: vec![
            ReportCell::Text("Contrato de ensaio".into()),
            ReportCell::Text("Obra de ensaio".into()),
            ReportCell::Text("Custo".into()),
            ReportCell::Text(format!("SV-{i:05}")),
            ReportCell::Text("=Serviço com descrição longa para conferir a quebra de linha".into()),
            ReportCell::Text("m2".into()),
            ReportCell::Number("10".into()),
            ReportCell::Number("1.25".into()),
            ReportCell::Money(money("12.50")),
        ],
        link: "/privado/contratacao".into(),
    };
    let document = ReportDocument {
        organization: "Empresa de ensaio".into(),
        filter: ReportFilter::new(ReportKind::Services),
        work: None,
        cut_at: "2030-01-01T12:00:00Z".into(),
        version: REPORT_VERSION,
        calculation_policy: "C360-DECIMAL-1".into(),
        basis: vec![],
        rows: (0..10_000).map(row).collect(),
        totals: vec![],
    };
    let (pdf, xlsx) = files(&document).unwrap();
    let pages = lopdf::Document::load_mem(&pdf).unwrap();
    let all = pages.get_pages().keys().copied().collect::<Vec<_>>();
    let text = pages.extract_text(&all).unwrap();
    assert_eq!(text.matches("SV-").count(), 10_000);
    assert!(xlsx.starts_with(b"PK"));
    let csv = String::from_utf8(csv(&document)).unwrap();
    assert_eq!(csv.matches("SV-").count(), 10_000);
    assert!(csv.contains("\"'=Serviço"));
}

// Regressões da revisão independente das etapas #50 a #59.
async fn revoke_scope(f: &Fixture, person: Uuid, scope: EntityId) {
    let mut tx = f.admin.begin().await.unwrap();
    for (sql, bind) in [
        (
            "ALTER TABLE canteiro.access_grants DISABLE TRIGGER USER",
            false,
        ),
        (
            "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(),version=version+1 WHERE user_id=$1 AND scope_id=$2 AND revoked_at IS NULL",
            true,
        ),
        (
            "ALTER TABLE canteiro.access_grants ENABLE TRIGGER USER",
            false,
        ),
    ] {
        let q = sqlx::query(sql);
        let q = if bind {
            q.bind(person).bind(scope.as_uuid())
        } else {
            q
        };
        q.execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn a_stored_portfolio_closes_when_one_contract_is_revoked() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let _fin = with_titles(&f, &x).await;
    let g = &x.graph;
    let owner = (&g.owner, &x.owner_context);
    let filter = ReportFilter::new(ReportKind::Portfolio);
    let asked = desk(
        &f,
        owner,
        Uuid::new_v4(),
        DeskChange::Generate {
            filter: filter.clone(),
        },
    )
    .await
    .unwrap();
    assert!(run_next(&f.database).await.unwrap());
    // Perde o contrato inteiro e conserva o papel financeiro na obra.
    revoke_scope(&f, g.owner.id, g.contract).await;
    let now = live(&f, &g.owner, filter.clone()).await;
    let closed = f
        .service
        .report_download(&g.owner.token, asked.id, ReportFormat::Csv)
        .await
        .unwrap_err();
    assert_eq!(closed.kind(), AuthErrorKind::Forbidden);
    assert!(!format!("{:?}", now.totals).contains("1000"));
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn a_stored_report_closes_when_its_work_is_revoked() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let owner = (&g.owner, &x.owner_context);
    let mut filter = ReportFilter::new(ReportKind::Contracts);
    filter.work = Some(g.work);
    let asked = desk(
        &f,
        owner,
        Uuid::new_v4(),
        DeskChange::Generate {
            filter: filter.clone(),
        },
    )
    .await
    .unwrap();
    assert!(run_next(&f.database).await.unwrap());
    revoke_scope(&f, g.owner.id, g.work).await;
    assert!(
        f.service
            .report_page(&g.owner.token, None, filter.clone(), None, 1)
            .await
            .is_err()
    );
    assert!(
        f.service
            .report_page(&g.owner.token, None, filter, Some(asked.id), 1)
            .await
            .is_err()
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn titles_by_work_add_up_to_the_contract() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let _fin = with_titles(&f, &x).await;
    let g = &x.graph;
    let second = Uuid::new_v4();
    let t = TenantId::from_uuid(g.tenant).unwrap();
    // O contrato passa a atender uma segunda obra.
    let mut tx = f.admin.begin().await.unwrap();
    for sql in [
        "INSERT INTO canteiro.access_scopes SELECT (jsonb_populate_record(s,jsonb_build_object('id',$3::UUID,'name','Segunda obra'))).* FROM canteiro.access_scopes s WHERE (s.tenant_id,s.id)=($1,$2)",
        "INSERT INTO canteiro.portfolio_works SELECT (jsonb_populate_record(s,jsonb_build_object('id',$3::UUID,'title','Segunda obra'))).* FROM canteiro.portfolio_works s WHERE (s.tenant_id,s.id)=($1,$2)",
    ] {
        sqlx::query(sql)
            .bind(g.tenant)
            .bind(g.work.as_uuid())
            .bind(second)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    // Contrato e origem financeira repartidos em 60% e 40%.
    for sql in [
        "ALTER TABLE canteiro.commercial_versions DISABLE TRIGGER USER",
        "ALTER TABLE canteiro.financial_origins DISABLE TRIGGER USER",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    for sql in [
        "UPDATE canteiro.commercial_versions SET payload=jsonb_set(jsonb_set(payload,'{contract,draft,work_allocations}',jsonb_build_array(jsonb_set(payload#>'{contract,draft,work_allocations,0}','{declared_percent}','\"60\"'),jsonb_set(replace((payload#>'{contract,draft,work_allocations,0}')::TEXT,$2::TEXT,$3::TEXT)::JSONB,'{declared_percent}','\"40\"'))),'{contract,works}',(payload#>'{contract,works}')||replace((payload#>'{contract,works}')::TEXT,$2::TEXT,$3::TEXT)::JSONB) WHERE id=$1",
        "UPDATE canteiro.financial_origins SET shares=jsonb_build_array(jsonb_build_object('work',$2::TEXT,'percent','60'),jsonb_build_object('work',$3::TEXT,'percent','40')) WHERE contract_id=$1",
    ] {
        sqlx::query(sql)
            .bind(g.contract.as_uuid())
            .bind(g.work.as_uuid().to_string())
            .bind(second.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    for sql in [
        "ALTER TABLE canteiro.commercial_versions ENABLE TRIGGER USER",
        "ALTER TABLE canteiro.financial_origins ENABLE TRIGGER USER",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let second = EntityId::from_uuid(second).unwrap();
    scoped_grant(&f, t, &g.owner, &g.owner, second, ("viewer", &["view"], 0)).await;
    for (work, expected) in [
        (None, "600.00"),
        (Some(g.work), "360.00"),
        (Some(second), "240.00"),
    ] {
        let mut filter = ReportFilter::new(ReportKind::Payables);
        filter.work = work;
        let d = live(&f, &g.owner, filter).await;
        let open = d
            .totals
            .iter()
            .find(|t| t.0 == "Em aberto")
            .map_or(ReportCell::Money(money("0")), |t| t.1.clone());
        assert_eq!(open, ReportCell::Money(money(expected)));
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn a_viewer_opens_the_origin_of_a_measurement() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let _fin = with_titles(&f, &x).await;
    let g = &x.graph;
    let t = TenantId::from_uuid(g.tenant).unwrap();
    revoke(&f, g.supplier.id).await;
    for scope in [g.work, g.contract] {
        scoped_grant(
            &f,
            t,
            &g.owner,
            &g.supplier,
            scope,
            ("viewer", &["view"], 0),
        )
        .await;
    }
    let _ = f.current_scope(&g.supplier).await;
    let page = f
        .service
        .finance_page(&g.supplier.token, None, None)
        .await
        .unwrap();
    assert!(page.scopes.is_empty());
    let c = live(&f, &g.supplier, ReportFilter::new(ReportKind::Contracts)).await;
    assert_eq!(c.rows[0].cells[5], ReportCell::Text(String::new()));
    let d = live(&f, &g.supplier, ReportFilter::new(ReportKind::Measurements)).await;
    assert!(!d.rows.is_empty());
    assert!(
        d.rows
            .iter()
            .all(|r| r.link.starts_with("/privado/caderno-medicao?"))
    );
    let own = live(&f, &g.owner, ReportFilter::new(ReportKind::Measurements)).await;
    assert!(
        own.rows[0]
            .link
            .starts_with("/privado/medicoes/definitiva?")
    );
}
