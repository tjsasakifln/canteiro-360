//! Catálogos de custos com o papel SQL de execução (issue 16): leitura só com permissão e
//! na própria empresa, autoria e permissão em cada gravação, linhas válidas conferidas pelo
//! banco, hash e contagens recalculados, disponibilização por outra pessoa e de uma vez,
//! unidade nova só com conversão, edição disponibilizada imutável, nada se apaga, e
//! corridas entre transações.
use super::super::documents::company;
use super::*;

const HASH: &str = "sha256(convert_to(string_agg(code || '|' || description || '|' || category || '|' || unit || '|' || coalesce(unit_price::text, ''), E'\\n' ORDER BY code COLLATE \"C\"), 'UTF8'))";

/// Concede a permissão de catálogo em nome do administrador da empresa.
async fn allow(store: &AuthStore, tenant: Uuid, admin: Uuid, user: Uuid, cap: &str) {
    let mut tx = scoped(store, tenant, admin).await;
    run(&mut tx, &format!("INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{tenant}','{user}','{cap}','Concessão de teste','{admin}')")).await;
    tx.commit().await.unwrap();
}

fn catalog_sql(tenant: Uuid, id: Uuid, name: &str, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.cost_catalogs(tenant_id,id,name,source_name,license_kind,created_by,updated_by) VALUES('{tenant}','{id}','{name}','Fonte fictícia','own','{by}','{by}')"
    )
}
fn edition_sql(
    tenant: Uuid,
    id: Uuid,
    catalog: Uuid,
    competence: &str,
    revision: i32,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.catalog_editions(tenant_id,id,catalog_id,competence,uf,locality_label,regime,revision,created_by,updated_by) VALUES('{tenant}','{id}','{catalog}','{competence}','SC','Estado SC','not_applicable',{revision},'{by}','{by}')"
    )
}
fn import_sql(tenant: Uuid, id: Uuid, edition: Uuid, catalog: Uuid, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.catalog_imports(tenant_id,id,edition_id,catalog_id,file_format,numeric_convention,file_name,file_size,file_sha256,file_content,created_by) VALUES('{tenant}','{id}','{edition}','{catalog}','C360-CATALOGO-1','pt_br','base.csv',3,sha256('abc'::bytea),'abc'::bytea,'{by}')"
    )
}
#[allow(clippy::too_many_arguments)]
fn row_sql(
    tenant: Uuid,
    import: Uuid,
    catalog: Uuid,
    line: i32,
    code: &str,
    category: &str,
    unit: &str,
    price: &str,
) -> String {
    format!(
        "INSERT INTO canteiro.catalog_import_rows(tenant_id,import_id,line_number,catalog_id,code,description,category,unit,unit_price,raw) VALUES('{tenant}','{import}',{line},'{catalog}','{code}','Item fictício {code}','{category}','{unit}',{price},'linha')"
    )
}
fn ready_sql(tenant: Uuid, import: Uuid, rows: i32) -> String {
    format!(
        "UPDATE canteiro.catalog_imports SET status='ready',row_count={rows},error_count=0,content_hash=(SELECT {HASH} FROM canteiro.catalog_import_rows WHERE tenant_id='{tenant}' AND import_id='{import}'),version=version+1 WHERE tenant_id='{tenant}' AND id='{import}'"
    )
}
fn publish_sql(tenant: Uuid, edition: Uuid, import: Uuid, by: Uuid) -> String {
    format!(
        "UPDATE canteiro.catalog_editions e SET status='published',published_at=clock_timestamp(),published_by='{by}',published_import_id='{import}',item_count=i.row_count,content_hash=i.content_hash,updated_by='{by}',version=e.version+1 FROM canteiro.catalog_imports i WHERE e.tenant_id='{tenant}' AND e.id='{edition}' AND i.tenant_id=e.tenant_id AND i.id='{import}'"
    )
}
fn imported_sql(tenant: Uuid, import: Uuid) -> String {
    format!(
        "UPDATE canteiro.catalog_imports SET status='published',version=version+1 WHERE tenant_id='{tenant}' AND id='{import}'"
    )
}

struct Shop {
    tenant: Uuid,
    owner: Uuid,
    prep: Uuid,
    rev: Uuid,
    viewer: Uuid,
    catalog: Uuid,
}

/// Empresa com quem prepara, quem revisa (que também pode preparar), quem consulta e um
/// catálogo.
async fn shop(fixture: &Fixture, store: &AuthStore, label: &str) -> Shop {
    let c = company(fixture, label).await;
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator') ON CONFLICT DO NOTHING")
        .bind(c.tenant)
        .bind(c.owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    let prep = member(fixture, c.tenant, "prepara").await;
    let rev = member(fixture, c.tenant, "revisa").await;
    let viewer = member(fixture, c.tenant, "consulta").await;
    for (user, cap) in [
        (prep, "catalog_manage"),
        (rev, "catalog_review"),
        (rev, "catalog_manage"),
        (viewer, "catalog_view"),
    ] {
        allow(store, c.tenant, c.owner, user, cap).await;
    }
    let catalog = Uuid::new_v4();
    let mut tx = scoped(store, c.tenant, prep).await;
    run(
        &mut tx,
        &catalog_sql(c.tenant, catalog, &format!("Base {label}"), prep),
    )
    .await;
    tx.commit().await.unwrap();
    Shop {
        tenant: c.tenant,
        owner: c.owner,
        prep,
        rev,
        viewer,
        catalog,
    }
}

/// Edição pronta para revisão: edição e importação de `by`, com as linhas dadas.
async fn prepared(
    store: &AuthStore,
    s: &Shop,
    by: Uuid,
    competence: &str,
    rows: &[(&str, &str, &str, &str)],
) -> (Uuid, Uuid) {
    let (t, edition, import) = (s.tenant, Uuid::new_v4(), Uuid::new_v4());
    let revision: i32 = {
        let mut tx = scoped(store, t, by).await;
        let n = count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_editions WHERE tenant_id='{t}' AND competence='{competence}'")).await;
        tx.commit().await.unwrap();
        i32::try_from(n).unwrap() + 1
    };
    let mut tx = scoped(store, t, by).await;
    run(
        &mut tx,
        &edition_sql(t, edition, s.catalog, competence, revision, by),
    )
    .await;
    run(&mut tx, &import_sql(t, import, edition, s.catalog, by)).await;
    for (i, (code, category, unit, price)) in rows.iter().enumerate() {
        let line = i32::try_from(i).unwrap() + 2;
        run(
            &mut tx,
            &row_sql(t, import, s.catalog, line, code, category, unit, price),
        )
        .await;
    }
    run(
        &mut tx,
        &ready_sql(t, import, i32::try_from(rows.len()).unwrap()),
    )
    .await;
    tx.commit().await.unwrap();
    (edition, import)
}

async fn count(tx: &mut AuthTransaction, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn catalog_reads_and_writes_need_the_permission_the_company_and_the_author() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let s = shop(&fixture, &store, "Catalogo A").await;
    let other = shop(&fixture, &store, "Catalogo B").await;
    let t = s.tenant;
    let outsider = member(&fixture, t, "sem-permissao").await;
    // Só o administrador concede permissão de catálogo, também em SQL direto.
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{t}','{}','catalog_review','Concessão forjada','{}')", s.prep, s.prep)).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.organization_capabilities SET revoked_at=clock_timestamp(),revoked_by='{}',version=version+1 WHERE tenant_id='{t}' AND user_id='{}' AND capability='catalog_review'", s.prep, s.rev)).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Sem permissão de catálogo nada é lido; com ela, só a própria empresa.
    let mut tx = scoped(&store, t, outsider).await;
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.cost_catalogs").await,
        0
    );
    assert_eq!(
        attempt(
            &mut tx,
            &catalog_sql(t, Uuid::new_v4(), "Base forjada", outsider)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.cost_catalogs").await,
        1
    );
    // Quem consulta não grava catálogo, edição, importação nem conversão.
    assert_eq!(
        attempt(
            &mut tx,
            &catalog_sql(t, Uuid::new_v4(), "Base do leitor", s.viewer)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), s.catalog, "2026-01-01", 1, s.viewer)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // O administrador sem permissão de catálogo não prepara.
    let mut tx = scoped(&store, t, s.owner).await;
    assert_eq!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), s.catalog, "2026-01-01", 1, s.owner)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Autoria forjada e catálogo de outra empresa são recusados.
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(
            &mut tx,
            &catalog_sql(t, Uuid::new_v4(), "Base com autor falso", s.rev)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    assert!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), other.catalog, "2026-01-01", 1, s.prep)
        )
        .await
        .is_some()
    );
    assert!(
        attempt(
            &mut tx,
            &catalog_sql(
                other.tenant,
                Uuid::new_v4(),
                "Base em outra empresa",
                s.prep
            )
        )
        .await
        .is_some()
    );
    // Nome repetido (sem diferença de caixa) é recusado.
    assert_eq!(
        attempt(
            &mut tx,
            &catalog_sql(t, Uuid::new_v4(), "base catalogo a", s.prep)
        )
        .await
        .as_deref(),
        Some("23505")
    );
    // Licença de terceiro sem titular e referência é recusada.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.cost_catalogs(tenant_id,id,name,source_name,license_kind,created_by,updated_by) VALUES('{t}','{}','Base licenciada','Fonte fictícia','licensed','{}','{}')", Uuid::new_v4(), s.prep, s.prep)).await.as_deref(),
        Some("23514")
    );
    // Edição nova não nasce disponibilizada; competência é sempre o primeiro dia do mês.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.catalog_editions(tenant_id,id,catalog_id,competence,uf,locality_label,regime,revision,status,published_at,published_by,published_import_id,item_count,content_hash,created_by,updated_by) VALUES('{t}','{}','{}','2026-01-01','SC','Estado SC','not_applicable',1,'published',clock_timestamp(),'{}','{}',1,sha256('x'::bytea),'{}','{}')", Uuid::new_v4(), s.catalog, s.prep, Uuid::new_v4(), s.prep, s.prep)).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), s.catalog, "2026-01-15", 1, s.prep)
        )
        .await
        .as_deref(),
        Some("23514")
    );
    // Município de outra UF é recusado.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.catalog_editions(tenant_id,id,catalog_id,competence,uf,municipality_code,locality_label,regime,revision,created_by,updated_by) VALUES('{t}','{}','{}','2026-01-01','SC','4199001','Município fictício','not_applicable',1,'{}','{}')", Uuid::new_v4(), s.catalog, s.prep, s.prep)).await.as_deref(),
        Some("23514")
    );
    // Mesma competência, local, regime e revisão é recusada; a correção é a revisão seguinte.
    let e1 = Uuid::new_v4();
    run(
        &mut tx,
        &edition_sql(t, e1, s.catalog, "2026-01-01", 1, s.prep),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), s.catalog, "2026-01-01", 1, s.prep)
        )
        .await
        .as_deref(),
        Some("23505")
    );
    // Arquivo com hash que não corresponde ao conteúdo é recusado.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.catalog_imports(tenant_id,id,edition_id,catalog_id,file_format,numeric_convention,file_name,file_size,file_sha256,file_content,created_by) VALUES('{t}','{}','{e1}','{}','C360-CATALOGO-1','pt_br','base.csv',3,sha256('abd'::bytea),'abc'::bytea,'{}')", Uuid::new_v4(), s.catalog, s.prep)).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Outra empresa não vê nada de A.
    let mut tx = scoped(&store, other.tenant, other.viewer).await;
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.cost_catalogs WHERE tenant_id='{t}'")
        )
        .await,
        0
    );
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.catalog_editions").await,
        0
    );
    tx.commit().await.unwrap();
    // Vínculo encerrado: a permissão deixa de valer, para ler e para gravar.
    sqlx::query("UPDATE canteiro.organization_members SET active=false,version=version+1 WHERE tenant_id=$1 AND user_id=$2")
        .bind(t)
        .bind(s.prep)
        .execute(&fixture.admin)
        .await
        .unwrap();
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.cost_catalogs").await,
        0
    );
    assert_eq!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), s.catalog, "2026-02-01", 1, s.prep)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn catalog_rows_counts_and_hash_are_checked_by_the_database_and_nothing_partial_is_usable() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let s = shop(&fixture, &store, "Linhas").await;
    let (t, c) = (s.tenant, s.catalog);
    let (edition, import) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, s.prep).await;
    run(
        &mut tx,
        &edition_sql(t, edition, c, "2026-03-01", 1, s.prep),
    )
    .await;
    run(&mut tx, &import_sql(t, import, edition, c, s.prep)).await;
    // Segunda importação em andamento na mesma edição é recusada.
    assert_eq!(
        attempt(&mut tx, &import_sql(t, Uuid::new_v4(), edition, c, s.prep))
            .await
            .as_deref(),
        Some("23505")
    );
    // Linha sem problema precisa ser item válido: unidade da categoria e preço positivo.
    for (code, category, unit, price) in [
        ("MO-1", "labor", "m²", "10"),
        ("MAT-1", "material", "h", "10"),
        ("FR-1", "transport", "kg", "1"),
        ("MAT-2", "material", "kg", "0"),
        ("MAT-3", "material", "kg", "-1"),
        ("MAT-4", "material", "kgs", "1"),
        ("MAT-5", "outra", "kg", "1"),
    ] {
        assert_eq!(
            attempt(
                &mut tx,
                &row_sql(t, import, c, 9, code, category, unit, price)
            )
            .await
            .as_deref(),
            Some("23514"),
            "{code}"
        );
    }
    run(
        &mut tx,
        &row_sql(t, import, c, 2, "CIM-001", "material", "kg", "0.85"),
    )
    .await;
    run(
        &mut tx,
        &row_sql(t, import, c, 3, "AREIA-01", "material", "m³", "NULL"),
    )
    .await;
    // Código repetido entre linhas válidas é recusado.
    assert_eq!(
        attempt(
            &mut tx,
            &row_sql(t, import, c, 4, "CIM-001", "material", "kg", "1")
        )
        .await
        .as_deref(),
        Some("23505")
    );
    tx.commit().await.unwrap();
    // Linhas só entram pela pessoa que enviou o arquivo.
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        attempt(
            &mut tx,
            &row_sql(t, import, c, 5, "OUTRO", "material", "kg", "1")
        )
        .await
        .as_deref(),
        Some("42501")
    );
    // E a conferência só é concluída por ela.
    assert_eq!(
        attempt(&mut tx, &ready_sql(t, import, 2)).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.prep).await;
    // Contagens e hash são recalculados pelo banco.
    assert_eq!(
        attempt(&mut tx, &ready_sql(t, import, 3)).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='ready',row_count=2,error_count=0,content_hash=sha256('outro'::bytea),version=version+1 WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='failed',row_count=2,error_count=0,failure='header',version=version+1 WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(),
        Some("23514")
    );
    run(&mut tx, &ready_sql(t, import, 2)).await;
    // Depois de conferida, nenhuma linha entra, muda ou sai; o resultado não muda.
    assert_eq!(
        attempt(
            &mut tx,
            &row_sql(t, import, c, 5, "NOVO", "material", "kg", "1")
        )
        .await
        .as_deref(),
        Some("42501")
    );
    for change in [
        format!(
            "UPDATE canteiro.catalog_import_rows SET unit_price=0.86 WHERE tenant_id='{t}' AND import_id='{import}' AND code='CIM-001'"
        ),
        format!(
            "DELETE FROM canteiro.catalog_import_rows WHERE tenant_id='{t}' AND import_id='{import}'"
        ),
        format!(
            "UPDATE canteiro.catalog_imports SET row_count=1,version=version+1 WHERE tenant_id='{t}' AND id='{import}'"
        ),
        format!(
            "UPDATE canteiro.catalog_imports SET file_content='abd'::bytea,file_sha256=sha256('abd'::bytea),version=version+1 WHERE tenant_id='{t}' AND id='{import}'"
        ),
        format!("DELETE FROM canteiro.catalog_imports WHERE tenant_id='{t}' AND id='{import}'"),
    ] {
        assert_eq!(
            attempt(&mut tx, &change).await.as_deref(),
            Some("42501"),
            "{change}"
        );
    }
    // Pronta não é disponibilizada sem a edição (critério: nada parcial fica consultável).
    assert_eq!(
        attempt(&mut tx, &imported_sql(t, import)).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Importação com problema: fica registrada, sem hash, e só pode ser descartada.
    let (e2, i2) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &edition_sql(t, e2, c, "2026-04-01", 1, s.prep)).await;
    run(&mut tx, &import_sql(t, i2, e2, c, s.prep)).await;
    run(&mut tx, &format!("INSERT INTO canteiro.catalog_import_rows(tenant_id,import_id,line_number,catalog_id,code,unit,raw,problems) VALUES('{t}','{i2}',2,'{c}','X-1','kgs','linha',ARRAY['Unidade não reconhecida'])")).await;
    run(&mut tx, &row_sql(t, i2, c, 3, "X-2", "material", "kg", "1")).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='ready',row_count=2,error_count=0,content_hash=(SELECT {HASH} FROM canteiro.catalog_import_rows WHERE tenant_id='{t}' AND import_id='{i2}'),version=version+1 WHERE tenant_id='{t}' AND id='{i2}'")).await.as_deref(),
        Some("23514")
    );
    run(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='invalid',row_count=2,error_count=1,version=version+1 WHERE tenant_id='{t}' AND id='{i2}'")).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='ready',version=version+1 WHERE tenant_id='{t}' AND id='{i2}'")).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // A revisão não disponibiliza a partir de importação com problema.
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, e2, i2, s.rev))
            .await
            .as_deref(),
        Some("23514")
    );
    // Descarte é registrado em nome de quem descarta.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='discarded',discarded_at=clock_timestamp(),discarded_by='{}',discarded_reason='Arquivo com erro de unidade',version=version+1 WHERE tenant_id='{t}' AND id='{i2}'", s.prep)).await.as_deref(),
        Some("42501")
    );
    run(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='discarded',discarded_at=clock_timestamp(),discarded_by='{}',discarded_reason='Arquivo com erro de unidade',version=version+1 WHERE tenant_id='{t}' AND id='{i2}'", s.rev)).await;
    tx.commit().await.unwrap();
    // Arquivo ilegível: falha sem linhas; o motivo continua depois do descarte.
    let i3 = Uuid::new_v4();
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &import_sql(t, i3, e2, c, s.prep)).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='failed',row_count=0,error_count=0,version=version+1 WHERE tenant_id='{t}' AND id='{i3}'")).await.as_deref(),
        Some("23514")
    );
    run(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='failed',row_count=0,error_count=0,failure='header',version=version+1 WHERE tenant_id='{t}' AND id='{i3}'")).await;
    run(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='discarded',discarded_at=clock_timestamp(),discarded_by='{}',discarded_reason='Cabeçalho fora do formato',version=version+1 WHERE tenant_id='{t}' AND id='{i3}'", s.prep)).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_imports WHERE tenant_id='{t}' AND id='{i3}' AND failure='header'")).await,
        1
    );
    tx.commit().await.unwrap();
    // Quem consulta não vê itens de edição em preparação como itens: só existem as linhas,
    // e a consulta de itens usa a importação disponibilizada.
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_editions e JOIN canteiro.catalog_import_rows r ON r.tenant_id=e.tenant_id AND r.import_id=e.published_import_id WHERE e.tenant_id='{t}'")).await,
        0
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn catalog_publication_needs_another_reviewer_is_all_at_once_and_then_frozen() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let s = shop(&fixture, &store, "Revisao").await;
    let t = s.tenant;
    let (edition, import) = prepared(
        &store,
        &s,
        s.prep,
        "2021-03-01",
        &[
            ("CIM-001", "material", "kg", "0.85"),
            ("PED-01", "labor", "h", "25.5"),
        ],
    )
    .await;
    // Quem preparou não disponibiliza, nem tendo também a permissão de revisão. As
    // permissões de catálogo só existem por concessão direta do administrador: nenhuma
    // delegação de acesso por escopo (0005) alimenta `actor_has`.
    allow(&store, t, s.owner, s.prep, "catalog_review").await;
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, edition, import, s.prep))
            .await
            .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Quem só consulta não disponibiliza.
    // A linha nem é alcançada pela atualização.
    let mut tx = scoped(&store, t, s.viewer).await;
    let changed = sqlx::raw_sql(sqlx::AssertSqlSafe(publish_sql(
        t, edition, import, s.viewer,
    )))
    .execute(&mut *tx.tx)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(changed, 0);
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.rev).await;
    // Em nome de outra pessoa, ou com conteúdo diferente do conferido, é recusado.
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, edition, import, s.owner))
            .await
            .as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_editions SET status='published',published_at=clock_timestamp(),published_by='{}',published_import_id='{import}',item_count=2,content_hash=sha256('outro'::bytea),updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{edition}'", s.rev, s.rev)).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.catalog_editions e SET status='published',published_at=clock_timestamp(),published_by='{}',published_import_id='{import}',item_count=1,content_hash=i.content_hash,updated_by='{}',version=e.version+1 FROM canteiro.catalog_imports i WHERE e.tenant_id='{t}' AND e.id='{edition}' AND i.tenant_id=e.tenant_id AND i.id='{import}'", s.rev, s.rev)).await.as_deref(),
        Some("23514")
    );
    // Outra pessoa com a permissão disponibiliza de uma vez.
    run(&mut tx, &publish_sql(t, edition, import, s.rev)).await;
    run(&mut tx, &imported_sql(t, import)).await;
    tx.commit().await.unwrap();
    // Quem consulta passa a ver os dois itens pela edição.
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_editions e JOIN canteiro.catalog_import_rows r ON r.tenant_id=e.tenant_id AND r.import_id=e.published_import_id WHERE e.tenant_id='{t}' AND e.id='{edition}'")).await,
        2
    );
    tx.commit().await.unwrap();
    // Disponibilizada não muda: nem preço, nem contagem, nem volta a preparação, nem sai.
    let mut tx = scoped(&store, t, s.rev).await;
    for change in [
        format!(
            "UPDATE canteiro.catalog_editions SET item_count=3,updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{edition}'",
            s.rev
        ),
        format!(
            "UPDATE canteiro.catalog_editions SET status='draft',published_at=NULL,published_by=NULL,published_import_id=NULL,item_count=NULL,content_hash=NULL,updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{edition}'",
            s.rev
        ),
        format!(
            "UPDATE canteiro.catalog_editions SET competence='2026-03-01',updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{edition}'",
            s.rev
        ),
        format!("DELETE FROM canteiro.catalog_editions WHERE tenant_id='{t}' AND id='{edition}'"),
        format!(
            "UPDATE canteiro.catalog_import_rows SET unit_price=0.9 WHERE tenant_id='{t}' AND import_id='{import}'"
        ),
        format!(
            "UPDATE canteiro.catalog_imports SET status='discarded',discarded_at=clock_timestamp(),discarded_by='{}',discarded_reason='Tentativa de apagar',version=version+1 WHERE tenant_id='{t}' AND id='{import}'",
            s.rev
        ),
        "TRUNCATE canteiro.catalog_import_rows".to_owned(),
    ] {
        assert!(attempt(&mut tx, &change).await.is_some(), "{change}");
    }
    // Nova importação na edição disponibilizada é recusada.
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(t, Uuid::new_v4(), edition, s.catalog, s.rev)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    // Retirada de novas escolhas: uma vez, com motivo, em nome de quem retira.
    let withdraw = |by: Uuid| {
        format!(
            "UPDATE canteiro.catalog_editions SET withdrawn_at=clock_timestamp(),withdrawn_by='{by}',withdrawn_reason='Base substituída pela revisão 2',updated_by='{by}',version=version+1 WHERE tenant_id='{t}' AND id='{edition}'"
        )
    };
    assert_eq!(
        attempt(&mut tx, &withdraw(s.owner)).await.as_deref(),
        Some("42501")
    );
    // Retirar não é ocasião para trocar contagem ou hash do conteúdo disponibilizado.
    for sneak in ["item_count=9", "content_hash=sha256('outro'::bytea)"] {
        let change = format!(
            "UPDATE canteiro.catalog_editions SET {sneak},withdrawn_at=clock_timestamp(),withdrawn_by='{}',withdrawn_reason='Base substituída pela revisão 2',updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{edition}'",
            s.rev, s.rev
        );
        assert_eq!(
            attempt(&mut tx, &change).await.as_deref(),
            Some("42501"),
            "{change}"
        );
    }
    run(&mut tx, &withdraw(s.rev)).await;
    assert_eq!(
        attempt(&mut tx, &withdraw(s.rev)).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // A edição retirada continua consultável.
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_editions WHERE tenant_id='{t}' AND id='{edition}' AND withdrawn_at IS NOT NULL AND status='published'")).await,
        1
    );
    tx.commit().await.unwrap();
    // Quem preparou a edição não pode ter enviado o arquivo por outra pessoa: o revisor
    // que envia o arquivo também não disponibiliza.
    let (e2, i2) = prepared(
        &store,
        &s,
        s.rev,
        "2021-04-01",
        &[("CIM-001", "material", "kg", "0.9")],
    )
    .await;
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, e2, i2, s.rev))
            .await
            .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn catalog_unit_and_category_changes_need_a_conversion_from_someone_else_and_expired_license_blocks()
 {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let s = shop(&fixture, &store, "Unidades").await;
    let (t, c) = (s.tenant, s.catalog);
    let third = member(&fixture, t, "terceira").await;
    allow(&store, t, s.owner, third, "catalog_review").await;
    let (e1, i1) = prepared(
        &store,
        &s,
        s.prep,
        "2026-01-01",
        &[("CIM-001", "material", "kg", "0.85")],
    )
    .await;
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &publish_sql(t, e1, i1, s.rev)).await;
    run(&mut tx, &imported_sql(t, i1)).await;
    tx.commit().await.unwrap();
    // Mesmo código em tonelada sem conversão registrada: recusado.
    let (e2, i2) = prepared(
        &store,
        &s,
        s.prep,
        "2026-02-01",
        &[("CIM-001", "material", "t", "870")],
    )
    .await;
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, e2, i2, s.rev))
            .await
            .as_deref(),
        Some("23514")
    );
    // Mudança de categoria também é recusada, com ou sem conversão.
    tx.commit().await.unwrap();
    let (e3, i3) = prepared(
        &store,
        &s,
        s.prep,
        "2026-03-01",
        &[("CIM-001", "service", "kg", "1")],
    )
    .await;
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, e3, i3, s.rev))
            .await
            .as_deref(),
        Some("23514")
    );
    // A revisão registra a conversão: ela mesma não disponibiliza a edição que a usa.
    let conversion = format!(
        "INSERT INTO canteiro.catalog_unit_conversions(tenant_id,id,catalog_id,code,from_unit,to_unit,factor,justification,created_by) VALUES('{t}','{}','{c}','CIM-001','kg','t',1000,'Uma tonelada tem mil quilos','{}')",
        Uuid::new_v4(),
        s.rev
    );
    run(&mut tx, &conversion).await;
    // Conversão repetida em qualquer sentido, fator zero e mesma unidade são recusados;
    // registrada, a conversão não muda nem sai.
    for (sql, code) in [
        (
            format!(
                "INSERT INTO canteiro.catalog_unit_conversions(tenant_id,id,catalog_id,code,from_unit,to_unit,factor,justification,created_by) VALUES('{t}','{}','{c}','CIM-001','t','kg',0.001,'Sentido inverso repetido','{}')",
                Uuid::new_v4(),
                s.rev
            ),
            "23505",
        ),
        (
            format!(
                "INSERT INTO canteiro.catalog_unit_conversions(tenant_id,id,catalog_id,code,from_unit,to_unit,factor,justification,created_by) VALUES('{t}','{}','{c}','AREIA','kg','t',0,'Fator zero não vale','{}')",
                Uuid::new_v4(),
                s.rev
            ),
            "23514",
        ),
        (
            format!(
                "INSERT INTO canteiro.catalog_unit_conversions(tenant_id,id,catalog_id,code,from_unit,to_unit,factor,justification,created_by) VALUES('{t}','{}','{c}','AREIA','kg','kg',1,'Mesma unidade não vale','{}')",
                Uuid::new_v4(),
                s.rev
            ),
            "23514",
        ),
        (
            format!(
                "UPDATE canteiro.catalog_unit_conversions SET factor=999 WHERE tenant_id='{t}'"
            ),
            "42501",
        ),
        (
            format!("DELETE FROM canteiro.catalog_unit_conversions WHERE tenant_id='{t}'"),
            "42501",
        ),
    ] {
        assert_eq!(attempt(&mut tx, &sql).await.as_deref(), Some(code), "{sql}");
    }
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, e2, i2, s.rev))
            .await
            .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Outra pessoa com a permissão de revisão disponibiliza.
    let mut tx = scoped(&store, t, third).await;
    run(&mut tx, &publish_sql(t, e2, i2, third)).await;
    run(&mut tx, &imported_sql(t, i2)).await;
    tx.commit().await.unwrap();
    // Licença vencida: nova edição não é disponibilizada; as existentes continuam lidas.
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET license_valid_until=DATE '2020-01-01',updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{c}'", s.prep)).await;
    // Catálogo: identidade e autoria não mudam; versão avança de um em um.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET created_by='{}',updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{c}'", s.rev, s.prep)).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET name='Outro nome',updated_by='{}',version=version+5 WHERE tenant_id='{t}' AND id='{c}'", s.prep)).await.as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    let (e4, i4) = prepared(
        &store,
        &s,
        s.prep,
        "2026-04-01",
        &[("CIM-001", "material", "t", "880")],
    )
    .await;
    let mut tx = scoped(&store, t, third).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, e4, i4, third))
            .await
            .as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_editions WHERE tenant_id='{t}' AND status='published'")).await,
        2
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn catalog_same_publication_or_revision_in_two_transactions_is_recorded_once() {
    let fixture = Fixture::ready().await;
    let database = fixture
        .database(TransactionLimits::new(2, 2_000, 2_000, 1_500, 3_000).unwrap())
        .await;
    let store = AuthStore::new(database.clone());
    let s = shop(&fixture, &store, "Corrida").await;
    let t = s.tenant;
    let third = member(&fixture, t, "terceira").await;
    allow(&store, t, s.owner, third, "catalog_review").await;
    let (edition, import) = prepared(
        &store,
        &s,
        s.prep,
        "2026-05-01",
        &[("CIM-001", "material", "kg", "0.85")],
    )
    .await;
    // Duas revisoras disponibilizam ao mesmo tempo a partir da mesma versão: uma vence.
    let guarded =
        move |by: Uuid| format!("{} AND e.version=1", publish_sql(t, edition, import, by));
    let mut first = scoped(&store, t, s.rev).await;
    let mut second = scoped(&store, t, third).await;
    let done: u64 = sqlx::raw_sql(sqlx::AssertSqlSafe(guarded(s.rev)))
        .execute(&mut *first.tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(done, 1);
    let racing = tokio::spawn(async move {
        let result = sqlx::raw_sql(sqlx::AssertSqlSafe(guarded(third)))
            .execute(&mut *second.tx)
            .await
            .map(|r| r.rows_affected());
        (result, second)
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    run(&mut first, &imported_sql(t, import)).await;
    first.commit().await.unwrap();
    let (result, second) = racing.await.unwrap();
    // Depois da primeira, a linha já tem a versão 2: a segunda não grava nada.
    assert_eq!(result.unwrap(), 0);
    drop(second);
    // Duas pessoas criam a mesma revisão da mesma competência ao mesmo tempo: uma vence.
    let mut a = scoped(&store, t, s.prep).await;
    let mut b = scoped(&store, t, s.rev).await;
    run(
        &mut a,
        &edition_sql(t, Uuid::new_v4(), s.catalog, "2026-06-01", 1, s.prep),
    )
    .await;
    let sql = edition_sql(t, Uuid::new_v4(), s.catalog, "2026-06-01", 1, s.rev);
    let racing = tokio::spawn(async move {
        let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut *b.tx)
            .await
            .err()
            .map(|e| sql_state(&e));
        (result, b)
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    a.commit().await.unwrap();
    let (result, b) = racing.await.unwrap();
    assert_eq!(result.as_deref(), Some("23505"));
    drop(b);
    // Uma só importação em andamento por edição, também em corrida.
    let edition = Uuid::new_v4();
    let mut tx = scoped(&store, t, s.prep).await;
    run(
        &mut tx,
        &edition_sql(t, edition, s.catalog, "2026-07-01", 1, s.prep),
    )
    .await;
    tx.commit().await.unwrap();
    let mut a = scoped(&store, t, s.prep).await;
    let mut b = scoped(&store, t, s.rev).await;
    run(
        &mut a,
        &import_sql(t, Uuid::new_v4(), edition, s.catalog, s.prep),
    )
    .await;
    let sql = import_sql(t, Uuid::new_v4(), edition, s.catalog, s.rev);
    let racing = tokio::spawn(async move {
        let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut *b.tx)
            .await
            .err()
            .map(|e| sql_state(&e));
        (result, b)
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    a.commit().await.unwrap();
    let (result, b) = racing.await.unwrap();
    assert_eq!(result.as_deref(), Some("23505"));
    drop(b);
}

/// Revisão independente da issue 16 (correção, migração 0029): conferir de novo herda
/// quem enviou o arquivo; mensagens de problema com tamanho limitado; edição e importação
/// disponibilizadas juntas; origem congelada na edição; competência futura recusada;
/// quem só consulta não lê importações; quem alterou o catálogo não disponibiliza.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn catalog_review_fixes_hold_in_the_database_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let s = shop(&fixture, &store, "Correcao").await;
    let (t, c) = (s.tenant, s.catalog);
    // B1: a pessoa A (prep, também revisora) envia o arquivo; B (rev) descarta e confere
    // de novo o mesmo arquivo. A não disponibiliza, com ou sem a origem declarada.
    allow(&store, t, s.owner, s.prep, "catalog_review").await;
    let other = member(&fixture, t, "outra").await;
    allow(&store, t, s.owner, other, "catalog_manage").await;
    let edition = Uuid::new_v4();
    let first = Uuid::new_v4();
    let mut tx = scoped(&store, t, other).await;
    run(&mut tx, &edition_sql(t, edition, c, "2021-05-01", 1, other)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &import_sql(t, first, edition, c, s.prep)).await;
    run(&mut tx, &format!("INSERT INTO canteiro.catalog_import_rows(tenant_id,import_id,line_number,catalog_id,code,raw,problems) VALUES('{t}','{first}',2,'{c}','CIM-001','linha',ARRAY['Unidade a conferir'])")).await;
    run(&mut tx, &format!("UPDATE canteiro.catalog_imports SET status='invalid',row_count=1,error_count=1,version=version+1 WHERE tenant_id='{t}' AND id='{first}'")).await;
    tx.commit().await.unwrap();
    let discard = |id: Uuid, by: Uuid| {
        format!(
            "UPDATE canteiro.catalog_imports SET status='discarded',discarded_at=clock_timestamp(),discarded_by='{by}',discarded_reason='Conferir de novo o mesmo arquivo',version=version+1 WHERE tenant_id='{t}' AND id='{id}'"
        )
    };
    // Sem declarar a origem: o mesmo arquivo na mesma edição continua sendo de A.
    let second = Uuid::new_v4();
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &discard(first, s.rev)).await;
    run(&mut tx, &import_sql(t, second, edition, c, s.rev)).await;
    run(
        &mut tx,
        &row_sql(t, second, c, 2, "CIM-001", "material", "kg", "0.85"),
    )
    .await;
    run(&mut tx, &ready_sql(t, second, 1)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, edition, second, s.prep))
            .await
            .as_deref(),
        Some("42501"),
        "quem enviou o arquivo não disponibiliza a nova conferência sem origem"
    );
    tx.commit().await.unwrap();
    // Declarando a origem: o autor do arquivo é herdado e não pode ser trocado.
    let third = Uuid::new_v4();
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &discard(second, s.rev)).await;
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.catalog_imports(tenant_id,id,edition_id,catalog_id,file_format,numeric_convention,file_name,file_size,file_sha256,file_content,created_by,source_import_id,file_uploaded_by) VALUES('{t}','{third}','{edition}','{c}','C360-CATALOGO-1','pt_br','base.csv',3,sha256('abc'::bytea),'abc'::bytea,'{}','{first}','{}')", s.rev, s.rev)).await.as_deref(),
        Some("42501"),
        "a nova conferência não troca o autor do arquivo"
    );
    run(&mut tx, &format!("INSERT INTO canteiro.catalog_imports(tenant_id,id,edition_id,catalog_id,file_format,numeric_convention,file_name,file_size,file_sha256,file_content,created_by,source_import_id) VALUES('{t}','{third}','{edition}','{c}','C360-CATALOGO-1','pt_br','base.csv',3,sha256('abc'::bytea),'abc'::bytea,'{}','{first}')", s.rev)).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_imports WHERE tenant_id='{t}' AND id='{third}' AND file_uploaded_by='{}'", s.prep)).await,
        1
    );
    run(
        &mut tx,
        &row_sql(t, third, c, 2, "CIM-001", "material", "kg", "0.85"),
    )
    .await;
    run(&mut tx, &ready_sql(t, third, 1)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(&mut tx, &publish_sql(t, edition, third, s.prep))
            .await
            .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // B2: mensagem de problema longa demais é recusada pelo banco.
    let (e_long, i_long) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &edition_sql(t, e_long, c, "2021-06-01", 1, s.prep)).await;
    run(&mut tx, &import_sql(t, i_long, e_long, c, s.prep)).await;
    for (line, problems) in [
        (2, "ARRAY[repeat('x', 501)]".to_owned()),
        (
            3,
            "ARRAY(SELECT repeat('y', 450) FROM generate_series(1, 9))".to_owned(),
        ),
        (4, "ARRAY['']".to_owned()),
    ] {
        assert_eq!(
            attempt(&mut tx, &format!("INSERT INTO canteiro.catalog_import_rows(tenant_id,import_id,line_number,catalog_id,raw,problems) VALUES('{t}','{i_long}',{line},'{c}','linha',{problems})")).await.as_deref(),
            Some("23514"),
            "{problems}"
        );
    }
    run(&mut tx, &format!("INSERT INTO canteiro.catalog_import_rows(tenant_id,import_id,line_number,catalog_id,raw,problems) VALUES('{t}','{i_long}',5,'{c}','linha',ARRAY[repeat('z', 500)])")).await;
    tx.commit().await.unwrap();
    // I1: edição disponibilizada sem a importação disponibilizada não é confirmada.
    let (e1, i1) = prepared(
        &store,
        &s,
        other,
        "2021-07-01",
        &[("AREIA-01", "material", "kg", "1")],
    )
    .await;
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &publish_sql(t, e1, i1, s.rev)).await;
    let committed = tx.commit().await;
    assert!(
        committed.is_err(),
        "a edição não fica disponibilizada com a importação ainda pronta"
    );
    // Revisão 018 (016, M1): na transação em que a edição é disponibilizada, a importação
    // ainda pronta não é descartada; a recusa vem da regra de uso, não da transição.
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &publish_sql(t, e1, i1, s.rev)).await;
    assert_eq!(
        refusal(&mut tx, &discard(i1, s.rev)).await.as_deref(),
        Some("42501: Importação usada por edição disponibilizada não é descartada.")
    );
    drop(tx);
    // Disponibilizada corretamente, a importação usada não é descartada (a transição de
    // disponibilizada para descartada já não existe).
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &publish_sql(t, e1, i1, s.rev)).await;
    run(&mut tx, &imported_sql(t, i1)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        refusal(&mut tx, &discard(i1, s.rev)).await.as_deref(),
        Some("42501: Mudança de situação da importação não permitida.")
    );
    tx.commit().await.unwrap();
    // I2: a edição guarda a origem vigente; trocar a origem do catálogo não a muda.
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET source_name='Outra fonte fictícia',updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{c}'", s.prep)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_editions WHERE tenant_id='{t}' AND id='{e1}' AND published_source_name='Fonte fictícia' AND published_license_kind='own'")).await,
        1
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        refusal(&mut tx, &format!("UPDATE canteiro.catalog_editions SET published_source_name='Troca',withdrawn_at=clock_timestamp(),withdrawn_by='{}',withdrawn_reason='Troca de origem indevida',updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{e1}'", s.rev, s.rev)).await.as_deref(),
        // A origem guardada nem tem permissão de alteração de coluna.
        Some("42501: permission denied for table catalog_editions")
    );
    tx.commit().await.unwrap();
    // M8: quem alterou o catálogo depois da criação da edição não disponibiliza.
    let (e8, i8) = prepared(
        &store,
        &s,
        other,
        "2021-08-01",
        &[("AREIA-01", "material", "kg", "1.1")],
    )
    .await;
    let mut tx = scoped(&store, t, s.rev).await;
    // Revisão 018 (016, M3): a data e o autor da alteração são os da transação.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET license_valid_until=NULL,updated_by='{}',version=version+1,updated_at='2000-01-01' WHERE tenant_id='{t}' AND id='{c}'", s.rev)).await.as_deref(),
        Some("42501"),
        "data da alteração escolhida por quem altera"
    );
    assert_eq!(
        refusal(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET license_valid_until=NULL,updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{c}'", s.prep)).await.as_deref(),
        Some("42501: A alteração do catálogo registra quem a fez."),
        "alteração em nome de outra pessoa"
    );
    run(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET license_valid_until=NULL,updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{c}'", s.rev)).await;
    tx.commit().await.unwrap();
    // Outra pessoa altera o catálogo depois; quem alterou antes continua impedido.
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &format!("UPDATE canteiro.cost_catalogs SET staleness_months=staleness_months,updated_by='{}',version=version+1 WHERE tenant_id='{t}' AND id='{c}'", s.prep)).await;
    tx.commit().await.unwrap();
    // O registro de alterações só recebe linha em nome de quem está na transação, e não
    // muda nem perde linha pelo papel de execução.
    let mut tx = scoped(&store, t, s.rev).await;
    let forged = refusal(&mut tx, &format!("INSERT INTO canteiro.cost_catalog_changes(tenant_id,catalog_id,changed_by) VALUES('{t}','{c}','{}')", s.prep)).await.unwrap_or_default();
    assert!(
        forged.starts_with("42501: new row violates row-level security policy"),
        "{forged}"
    );
    for sql in [
        format!(
            "DELETE FROM canteiro.cost_catalog_changes WHERE tenant_id='{t}' AND catalog_id='{c}'"
        ),
        format!(
            "UPDATE canteiro.cost_catalog_changes SET changed_at='2000-01-01' WHERE tenant_id='{t}' AND catalog_id='{c}'"
        ),
    ] {
        assert_eq!(
            refusal(&mut tx, &sql).await.as_deref(),
            Some("42501: permission denied for table cost_catalog_changes"),
            "{sql}"
        );
    }
    drop(tx);
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        refusal(&mut tx, &publish_sql(t, e8, i8, s.rev))
            .await
            .as_deref(),
        Some("42501: Quem alterou o catálogo depois da criação da edição não a disponibiliza.")
    );
    tx.commit().await.unwrap();
    // M2: competência posterior ao mês corrente é recusada.
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(
            &mut tx,
            &edition_sql(t, Uuid::new_v4(), c, "2099-01-01", 1, s.prep)
        )
        .await
        .as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    // M3: quem só consulta não lê importações nem linhas fora de edição disponibilizada.
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.catalog_imports WHERE tenant_id='{t}'")
        )
        .await,
        0
    );
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_import_rows WHERE tenant_id='{t}' AND import_id IN ('{first}','{i8}','{i_long}')")).await,
        0
    );
    assert_eq!(
        count(&mut tx, &format!("SELECT count(*) FROM canteiro.catalog_import_rows WHERE tenant_id='{t}' AND import_id='{i1}'")).await,
        1
    );
    tx.commit().await.unwrap();
}

#[path = "compositions_database_tests.rs"]
mod compositions;
