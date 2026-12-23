//! Carteira com papel SQL real (issue 12): isolamento por empresa, autoria, coordenadas
//! válidas, rateio que fecha no fim da transação, revisões permanentes, vínculos que não
//! reabrem, código e identificação externa únicos só dentro da empresa, e a tabela de
//! municípios sem escrita pelo servidor.
use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    portfolio::{LocationFields, Saved, StoredSegment, WorkFields},
};

async fn person(fixture: &Fixture, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid"))
        .execute(&fixture.admin).await.unwrap();
    id
}

/// Empresa com administrador, uma obra e um contrato dessa obra.
async fn company(fixture: &Fixture, label: &str) -> (Uuid, Uuid, Uuid, Uuid) {
    let owner = person(fixture, label).await;
    let tenant = Uuid::new_v4();
    let (work, contract) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by) VALUES($1,$2,$3)")
        .bind(tenant)
        .bind(format!("Empresa fictícia {label}"))
        .bind(owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator')")
        .bind(tenant).bind(owner).execute(&fixture.admin).await.unwrap();
    for (id, kind, parent) in [(work, "work", None), (contract, "contract", Some(work))] {
        sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(tenant).bind(id).bind(kind).bind(format!("{kind} {label}")).bind(parent).bind(owner)
            .execute(&fixture.admin).await.unwrap();
    }
    (tenant, owner, work, contract)
}

async fn scoped(store: &AuthStore, tenant: Uuid, user: Uuid) -> AuthTransaction {
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(user).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx
}

async fn attempt(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT portfolio_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT portfolio_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| sql_state(&e))
}

fn work(code: &str) -> WorkFields {
    WorkFields {
        nature: "linear".into(),
        code: Some(code.into()),
        dimension: Some("1000".into()),
        dimension_unit: Some("m".into()),
        location: LocationFields {
            municipality_code: Some("4299001".into()),
            latitude: Some("-27.5954".into()),
            longitude: Some("-48.548".into()),
            origin: Some("survey".into()),
            ..LocationFields::default()
        },
        ..WorkFields::default()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn portfolio_rows_are_isolated_valid_and_permanent() {
    let fixture = Fixture::ready().await;
    let (ta, oa, wa, ca) = company(&fixture, "Alfa").await;
    let (tb, ob, wb, _) = company(&fixture, "Beta").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());

    // Mesmo código de obra em empresas diferentes; nunca duas vezes na mesma.
    for (tenant, owner, w) in [(ta, oa, wa), (tb, ob, wb)] {
        let mut tx = scoped(&store, tenant, owner).await;
        assert_eq!(
            tx.portfolio_insert_work(tenant, w, &work("OB-1"), owner)
                .await
                .unwrap(),
            Saved::Done
        );
        tx.commit().await.unwrap();
    }
    let mut tx = scoped(&store, ta, oa).await;
    // Inclusão repetida do cadastro da mesma obra: versão antiga, não erro.
    assert_eq!(
        tx.portfolio_insert_work(ta, wa, &work("OB-2"), oa)
            .await
            .unwrap(),
        Saved::Stale
    );
    // A outra empresa não aparece, nem pelo identificador.
    assert_eq!(tx.portfolio_works(ta, None).await.unwrap().len(), 1);
    assert!(tx.portfolio_works(ta, Some(wb)).await.unwrap().is_empty());
    assert!(tx.portfolio_works(tb, None).await.unwrap().is_empty());
    let other = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work','Segunda obra',$3)")
        .bind(ta).bind(other).bind(oa).execute(&mut *tx.tx).await.unwrap();
    // Contrato não recebe cadastro de obra.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.works(tenant_id,id,nature,created_by,updated_by) VALUES('{ta}','{ca}','building','{oa}','{oa}')")).await.as_deref(),
        Some("23514")
    );
    // Coordenadas: faixa, escala, par incompleto, 0,0 e origem.
    for (lat, lon, origin) in [
        ("90.0000001", "-48", "'survey'"),
        ("-27", "180.0000001", "'survey'"),
        ("-27.59541234", "-48", "'survey'"),
        ("-27.5", "NULL", "'survey'"),
        ("0", "0", "'survey'"),
        ("-27.5", "-48.5", "NULL"),
        ("-27.5", "-48.5", "'gps'"),
    ] {
        let code = attempt(&mut tx, &format!("INSERT INTO canteiro.works(tenant_id,id,nature,latitude,longitude,coordinate_origin,created_by,updated_by) VALUES('{ta}','{other}','building',{lat},{lon},{origin},'{oa}','{oa}')")).await;
        assert!(
            matches!(code.as_deref(), Some("23514") | Some("22003")),
            "{lat} {lon} {origin}: {code:?}"
        );
    }
    // Edificação sem via; obra linear só em metros; município fora da tabela recusado.
    for values in [
        "'building',NULL,NULL,'VIA-1',NULL",
        "'linear',1,'m2',NULL,NULL",
        "'building',NULL,NULL,NULL,'4298999'",
    ] {
        assert!(
            attempt(&mut tx, &format!("INSERT INTO canteiro.works(tenant_id,id,nature,dimension,dimension_unit,road,municipality_code,created_by,updated_by) VALUES('{ta}','{other}',{values},'{oa}','{oa}')")).await.is_some(),
            "{values}"
        );
    }
    // Código repetido na mesma empresa: duplicidade.
    assert_eq!(
        tx.portfolio_insert_work(ta, other, &work("OB-1"), oa)
            .await
            .unwrap(),
        Saved::Duplicate
    );
    tx.tx.rollback().await.unwrap();

    // Rateio: a soma é conferida no fim da transação.
    let mut tx = scoped(&store, ta, oa).await;
    tx.portfolio_insert_allocation(
        ta,
        wa,
        1,
        Some(("1000", "m")),
        &[
            ("4299001".into(), "60".into(), Some("600".into())),
            ("4299002".into(), "27.5".into(), Some("275".into())),
        ],
        oa,
    )
    .await
    .unwrap();
    // Mesmas linhas, só a parcela de 12,5% e 125 m faltando: recusadas na confirmação.
    assert!(tx.commit().await.is_err(), "rateio aberto confirmado");
    let mut tx = scoped(&store, ta, oa).await;
    tx.portfolio_insert_allocation(
        ta,
        wa,
        1,
        Some(("1000", "m")),
        &[
            ("4299001".into(), "60".into(), Some("600".into())),
            ("4299002".into(), "40".into(), Some("400".into())),
        ],
        oa,
    )
    .await
    .unwrap();
    assert!(
        tx.portfolio_bump_work(ta, wa, 1, None, Some(1), oa)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    // Revisões permanentes, sem exclusão; vínculo encerrado não reabre.
    let mut tx = scoped(&store, ta, oa).await;
    for sql in [
        format!("UPDATE canteiro.work_allocation_lines SET percent=50 WHERE work_id='{wa}'"),
        format!("DELETE FROM canteiro.work_allocation_lines WHERE work_id='{wa}'"),
        format!("DELETE FROM canteiro.works WHERE id='{wa}'"),
        format!("UPDATE canteiro.works SET tenant_id='{tb}' WHERE id='{wa}'"),
        "UPDATE canteiro_ref.municipalities SET name='Outro nome'".into(),
        "INSERT INTO canteiro_ref.municipalities(code,name,uf,source) VALUES('4299999','Inventado','SC','teste')".into(),
    ] {
        assert!(attempt(&mut tx, &sql).await.is_some(), "{sql}");
    }
    // Contrato de outra obra da empresa (o contrato `ca` pertence a `wa` como obra principal).
    let (wc, cc) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, kind, parent) in [(wc, "work", None), (cc, "contract", Some(wc))] {
        sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES($1,$2,$3,'Referência fictícia',$4,$5)")
            .bind(ta).bind(id).bind(kind).bind(parent).bind(oa)
            .execute(&mut *tx.tx).await.unwrap();
    }
    let link = Uuid::new_v4();
    assert!(
        tx.portfolio_insert_link(ta, link, wa, "contract", cc, oa)
            .await
            .unwrap()
    );
    assert!(
        !tx.portfolio_insert_link(ta, Uuid::new_v4(), wa, "contract", cc, oa)
            .await
            .unwrap(),
        "vínculo vigente repetido"
    );
    // Vínculo de contrato só com referência de contrato da mesma empresa.
    assert!(attempt(&mut tx, &format!("INSERT INTO canteiro.work_links(tenant_id,id,work_id,kind,target_id,created_by) VALUES('{ta}','{}','{wa}','contract','{wa}','{oa}')", Uuid::new_v4())).await.is_some());
    // Contrato cuja obra principal é a própria obra não recebe vínculo (revisão 012, M-9).
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.work_links(tenant_id,id,work_id,kind,target_id,created_by) VALUES('{ta}','{}','{wa}','contract','{ca}','{oa}')", Uuid::new_v4())).await.as_deref(),
        Some("23514")
    );
    assert!(
        tx.portfolio_end_link(ta, wa, link, "Contrato encerrado", oa)
            .await
            .unwrap()
            .is_some()
    );
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.work_links SET ended_at=NULL, ended_by=NULL, end_reason=NULL WHERE id='{link}'")).await.is_some());
    // Identificação externa única na empresa, sem diferença de caixa.
    assert!(
        tx.portfolio_insert_external_id(ta, Uuid::new_v4(), wa, "ERP", "X-1", oa)
            .await
            .unwrap()
    );
    assert!(
        !tx.portfolio_insert_external_id(ta, Uuid::new_v4(), wa, "erp", "x-1", oa)
            .await
            .unwrap()
    );
    // Autoria de outra pessoa é recusada pela política.
    assert!(attempt(&mut tx, &format!("INSERT INTO canteiro.work_external_ids(tenant_id,id,work_id,system,value,created_by) VALUES('{ta}','{}','{wa}','ERP','X-2','{ob}')", Uuid::new_v4())).await.is_some());
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, tb, ob).await;
    assert!(tx.portfolio_external_ids(ta, wa).await.unwrap().is_empty());
    assert!(
        tx.portfolio_allocation_lines(ta, wa, 1)
            .await
            .unwrap()
            .is_empty()
    );
    tx.tx.rollback().await.unwrap();
    database.close().await;
}

/// Revisão 012, I-1 e M-9: inserção direta pelo papel de execução numa revisão já gravada
/// é recusada no fim da transação; trecho só em obra linear e com trecho de origem na
/// mesma revisão; Editar cadastro da obra só para gestor em obra.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn confirmed_revisions_do_not_accept_new_lines_and_grants_follow_the_rules() {
    let fixture = Fixture::ready().await;
    let (ta, oa, wa, ca) = company(&fixture, "Revisões").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let mut tx = scoped(&store, ta, oa).await;
    assert_eq!(
        tx.portfolio_insert_work(ta, wa, &work("REV-1"), oa)
            .await
            .unwrap(),
        Saved::Done
    );
    tx.commit().await.unwrap();
    // Revisão 1 do rateio (60% + 40%) e dos trechos (T1 e T1.1), gravadas pela aplicação.
    let mut tx = scoped(&store, ta, oa).await;
    tx.portfolio_insert_allocation(
        ta,
        wa,
        1,
        Some(("1000", "m")),
        &[
            ("4299001".into(), "60".into(), Some("600".into())),
            ("4299002".into(), "40".into(), Some("400".into())),
        ],
        oa,
    )
    .await
    .unwrap();
    let segment = |position: i32, code: &str, parent: Option<&str>| StoredSegment {
        position,
        code: code.into(),
        parent_code: parent.map(str::to_owned),
        extension: Some("500".into()),
        ..StoredSegment::default()
    };
    tx.portfolio_insert_segments(
        ta,
        wa,
        1,
        &[segment(1, "T1", None), segment(2, "T1.1", Some("T1"))],
        oa,
    )
    .await
    .unwrap();
    assert!(
        tx.portfolio_bump_work(ta, wa, 1, Some(1), Some(1), oa)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();

    let refused = |sql: String| {
        let store = store.clone();
        async move {
            let mut tx = scoped(&store, ta, oa).await;
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
                .execute(&mut *tx.tx)
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"));
            let outcome = tx.commit().await;
            assert!(outcome.is_err(), "aceito: {sql}");
        }
    };
    // Linha nova numa revisão de rateio já confirmada (somaria 125%).
    refused(format!("INSERT INTO canteiro.work_allocation_lines(tenant_id,work_id,revision,position,municipality_code,percent,dimension,created_by) VALUES('{ta}','{wa}',1,3,'4299003',25,250,'{oa}')")).await;
    // Cabeçalho de uma revisão que a obra não abriu nesta transação.
    refused(format!("INSERT INTO canteiro.work_allocations(tenant_id,work_id,revision,dimension,dimension_unit,created_by) VALUES('{ta}','{wa}',2,1000,'m','{oa}'); INSERT INTO canteiro.work_allocation_lines(tenant_id,work_id,revision,position,municipality_code,percent,dimension,created_by) VALUES('{ta}','{wa}',2,1,'4299001',100,1000,'{oa}')")).await;
    // Trecho novo numa revisão de trechos já confirmada.
    refused(format!("INSERT INTO canteiro.work_segments(tenant_id,work_id,revision,position,code,extension,created_by) VALUES('{ta}','{wa}',1,3,'T9',10,'{oa}')")).await;
    // Revisão que salta números ou volta atrás.
    let mut tx = scoped(&store, ta, oa).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.works SET segments_revision=3,version=version+1,updated_by='{oa}' WHERE id='{wa}'")).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.works SET allocation_revision=0,version=version+1,updated_by='{oa}' WHERE id='{wa}'")).await.as_deref(),
        Some("42501")
    );
    tx.tx.rollback().await.unwrap();
    // Nova revisão aberta pela obra na mesma transação: subtrecho órfão ou de terceiro nível
    // é recusado; a lista válida é aceita.
    for rows in [
        vec![segment(1, "T1", None), segment(2, "T2.1", Some("T2"))],
        vec![
            segment(1, "T1", None),
            segment(2, "T1.1", Some("T1")),
            segment(3, "T1.1.1", Some("T1.1")),
        ],
    ] {
        let mut tx = scoped(&store, ta, oa).await;
        assert!(
            tx.portfolio_bump_work(ta, wa, 2, Some(2), None, oa)
                .await
                .unwrap()
        );
        tx.portfolio_insert_segments(ta, wa, 2, &rows, oa)
            .await
            .unwrap();
        assert!(tx.commit().await.is_err(), "{rows:?}");
    }
    // Obra que não é linear não recebe trechos.
    let mut tx = scoped(&store, ta, oa).await;
    let mut building = work("REV-2");
    building.nature = "building".into();
    building.dimension = None;
    building.dimension_unit = None;
    assert!(
        tx.portfolio_update_work(ta, wa, 2, &building, oa)
            .await
            .is_ok()
    );
    assert!(
        tx.portfolio_bump_work(ta, wa, 3, Some(2), None, oa)
            .await
            .unwrap()
    );
    tx.portfolio_insert_segments(ta, wa, 2, &[segment(1, "T1", None)], oa)
        .await
        .unwrap();
    assert!(tx.commit().await.is_err(), "trecho em edificação");
    // A lista válida continua aceita.
    let mut tx = scoped(&store, ta, oa).await;
    assert!(
        tx.portfolio_bump_work(ta, wa, 2, Some(2), None, oa)
            .await
            .unwrap()
    );
    tx.portfolio_insert_segments(
        ta,
        wa,
        2,
        &[segment(1, "T1", None), segment(2, "T1.1", Some("T1"))],
        oa,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, ta, oa).await;
    assert_eq!(tx.portfolio_segments(ta, wa, 1).await.unwrap().len(), 2);
    assert_eq!(
        tx.portfolio_allocation_lines(ta, wa, 1)
            .await
            .unwrap()
            .len(),
        2
    );

    // Editar cadastro da obra: gestor em obra; nunca em contrato nem para outro papel.
    let grant = |scope: Uuid, role: &str| {
        format!(
            "INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by) VALUES('{ta}','{}','{scope}','{oa}','{role}',ARRAY['view','edit_work'],0,now(),'{oa}')",
            Uuid::new_v4()
        )
    };
    assert_eq!(
        attempt(&mut tx, &grant(ca, "manager")).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &grant(wa, "viewer")).await.as_deref(),
        Some("23514")
    );
    assert_eq!(attempt(&mut tx, &grant(wa, "manager")).await, None);
    tx.tx.rollback().await.unwrap();

    // Revisão nova sem conteúdo (correção N-1 da revisão de cf738ab): o rateio não avança
    // sem cabeçalho; os trechos avançam vazios só para retirar os trechos existentes.
    refused(format!("UPDATE canteiro.works SET allocation_revision=allocation_revision+1,version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{wa}'")).await;
    let mut tx = scoped(&store, ta, oa).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("UPDATE canteiro.works SET segments_revision=segments_revision+1,version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{wa}'")))
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    refused(format!("UPDATE canteiro.works SET segments_revision=segments_revision+1,version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{wa}'")).await;
    database.close().await;
}

#[test]
fn municipality_file_is_checked_line_by_line() {
    let rows = crate::parse_municipalities(
        "\u{feff}codigo;nome;uf\n4299001;Município Fictício Alfa;SC\n4199001;\"Município Fictício Delta\";pr\n",
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1],
        (
            "4199001".into(),
            "Município Fictício Delta".into(),
            "PR".into()
        )
    );
    for bad in [
        "4299001;Alfa;PR",
        "4299001;Alfa;SC\n4299001;Beta;SC",
        "42990;Alfa;SC",
        "4299001;A;SC",
        "4299001;Alfa",
        "",
    ] {
        assert!(crate::parse_municipalities(bad).is_err(), "{bad}");
    }
}

/// Carga do operador: inclui, atualiza o nome e não repete o que já está igual; a fonte
/// fica registrada em cada linha alterada.
#[tokio::test]
#[ignore = "requires an isolated PostgreSQL test cluster"]
async fn operator_load_inserts_updates_and_keeps_unchanged_rows() {
    let fixture = Fixture::ready().await;
    let rows = crate::parse_municipalities(
        "4299001;Município Fictício Alfa;SC\n4299009;Município Fictício Novo;SC\n",
    )
    .unwrap();
    let first = crate::load_municipalities(&fixture.migrator, &rows, "Arquivo fictício v1")
        .await
        .unwrap();
    assert_eq!((first.inserted, first.updated, first.unchanged), (1, 0, 1));
    let renamed = crate::parse_municipalities("4299009;Município Fictício Renomeado;SC").unwrap();
    let second = crate::load_municipalities(&fixture.migrator, &renamed, "Arquivo fictício v2")
        .await
        .unwrap();
    assert_eq!(
        (second.inserted, second.updated, second.unchanged),
        (0, 1, 0)
    );
    let (name, source): (String, String) = sqlx::query_as(
        "SELECT name, source FROM canteiro_ref.municipalities WHERE code = '4299009'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        (name.as_str(), source.as_str()),
        ("Município Fictício Renomeado", "Arquivo fictício v2")
    );
    assert!(
        crate::load_municipalities(&fixture.migrator, &renamed, "x")
            .await
            .is_err()
    );
}
