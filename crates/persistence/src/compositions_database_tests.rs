//! Composições e parâmetros de preço com o papel SQL de execução (issue 17): leitura só
//! com permissão de catálogo e na própria empresa, rascunho por quem prepara, publicação
//! por outra pessoa que revisa e não editou, revisão publicada e cálculo imutáveis, faixas
//! e base de incidência no banco, unidade só com conversão registrada, ciclo recusado
//! também entre duas transações e arquivamento recusado quando há uso.
use super::*;

fn set_sql(t: Uuid, id: Uuid, name: &str, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.pricing_parameter_sets(tenant_id,id,name,created_by) VALUES('{t}','{id}','{name}','{by}')"
    )
}
fn set_revision_sql(t: Uuid, set: Uuid, bdi: &str, discount: &str, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.pricing_parameter_revisions(tenant_id,set_id,revision,policy,base_month,reference_label,charges_mode,bdi_percent,bdi_mode,discount_percent,editors,created_by) VALUES('{t}','{set}',1,'C360-PRECO-1','2026-01-01','Tabela fictícia','incorporated',{bdi},'apply',{discount},ARRAY['{by}'::uuid],'{by}')"
    )
}
fn publish_set_sql(t: Uuid, set: Uuid, by: Uuid) -> [String; 2] {
    [
        format!(
            "UPDATE canteiro.pricing_parameter_revisions SET status='published',published_by='{by}',published_at=clock_timestamp(),version=version+1 WHERE tenant_id='{t}' AND set_id='{set}' AND revision=1"
        ),
        format!(
            "UPDATE canteiro.pricing_parameter_sets SET current_revision=1,version=version+1 WHERE tenant_id='{t}' AND id='{set}'"
        ),
    ]
}
fn composition_sql(t: Uuid, id: Uuid, code: &str, edition: Uuid, by: Uuid) -> [String; 2] {
    [
        format!(
            "INSERT INTO canteiro.compositions(tenant_id,id,code,description,unit,kind,created_by) VALUES('{t}','{id}','{code}','Serviço fictício {code}','m²','service','{by}')"
        ),
        format!(
            "INSERT INTO canteiro.composition_revisions(tenant_id,composition_id,revision,policy,edition_id,cost_mode,editors,created_by) VALUES('{t}','{id}',1,'C360-PRECO-1','{edition}','formula',ARRAY['{by}'::uuid],'{by}')"
        ),
    ]
}
fn item_sql(t: Uuid, c: Uuid, rev: i32, position: i32, code: &str, unit: &str) -> String {
    format!(
        "INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,item_code,line_unit,coefficient) VALUES('{t}','{c}',{rev},{position},'item','material','{code}','{unit}',2)"
    )
}
fn child_sql(t: Uuid, c: Uuid, position: i32, child: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,coefficient,child_id,child_revision) VALUES('{t}','{c}',1,{position},'child','service',1,'{child}',1)"
    )
}
fn publish_composition_sql(t: Uuid, c: Uuid, by: Uuid) -> [String; 2] {
    [
        format!(
            "UPDATE canteiro.composition_revisions SET status='published',published_by='{by}',published_at=clock_timestamp(),version=version+1 WHERE tenant_id='{t}' AND composition_id='{c}' AND revision=1"
        ),
        format!(
            "UPDATE canteiro.compositions SET current_revision=1,version=version+1 WHERE tenant_id='{t}' AND id='{c}'"
        ),
    ]
}
fn calculation_sql(t: Uuid, c: Uuid, set: Uuid, cost: &str, price: &str, by: Uuid) -> String {
    // Revisão 017, I-2: a memória traz política, custo, PU e linhas que somam o custo.
    calculation_with(
        t,
        c,
        set,
        "direct_cost",
        cost,
        price,
        false,
        &memory_json(cost, price, false, &[cost]),
        by,
    )
}

/// Empresa com edição disponibilizada: `MAT-1` em kg a 30, `CABO` em km a 2000 com
/// conversão registrada para m, `AREIA` em m³ sem conversão.
async fn priced_shop(fixture: &Fixture, store: &AuthStore, label: &str) -> (Shop, Uuid) {
    let s = shop(fixture, store, label).await;
    let t = s.tenant;
    let (edition, import) = prepared(
        store,
        &s,
        s.prep,
        "2026-01-01",
        &[
            ("AREIA", "material", "m³", "90"),
            ("CABO", "material", "km", "2000"),
            ("MAT-1", "material", "kg", "30"),
        ],
    )
    .await;
    let mut tx = scoped(store, t, s.prep).await;
    run(&mut tx, &format!("INSERT INTO canteiro.catalog_unit_conversions(tenant_id,id,catalog_id,code,from_unit,to_unit,factor,justification,created_by) VALUES('{t}','{}','{}','CABO','m','km',1000,'Mil metros em um quilômetro.','{}')", Uuid::new_v4(), s.catalog, s.prep)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(store, t, s.rev).await;
    run(&mut tx, &publish_sql(t, edition, import, s.rev)).await;
    run(&mut tx, &imported_sql(t, import)).await;
    tx.commit().await.unwrap();
    (s, edition)
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn compositions_need_the_permission_the_company_and_an_independent_publisher() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let (s, edition) = priced_shop(&fixture, &store, "Composicao A").await;
    let (other, _) = priced_shop(&fixture, &store, "Composicao B").await;
    let t = s.tenant;
    let outsider = member(&fixture, t, "sem-catalogo").await;
    let (a, set) = (Uuid::new_v4(), Uuid::new_v4());
    // Quem prepara cria composição, rascunho e componente em nome próprio.
    let mut tx = scoped(&store, t, s.prep).await;
    for sql in composition_sql(t, a, "A001", edition, s.prep) {
        run(&mut tx, &sql).await;
    }
    run(&mut tx, &item_sql(t, a, 1, 1, "MAT-1", "kg")).await;
    run(&mut tx, &set_sql(t, set, "Conjunto fictício", s.prep)).await;
    run(&mut tx, &set_revision_sql(t, set, "20", "10", s.prep)).await;
    // Autoria forjada e faixas fora da política são recusadas pelo banco.
    assert_eq!(
        attempt(
            &mut tx,
            &composition_sql(t, Uuid::new_v4(), "A002", edition, s.rev)[0]
        )
        .await
        .as_deref(),
        Some("42501")
    );
    let other_set = Uuid::new_v4();
    run(&mut tx, &set_sql(t, other_set, "Conjunto faixa", s.prep)).await;
    assert_eq!(
        attempt(
            &mut tx,
            &set_revision_sql(t, other_set, "20", "150", s.prep)
        )
        .await
        .as_deref(),
        Some("23514"),
        "desconto de 150%"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &set_revision_sql(t, other_set, "1000.000001", "0", s.prep)
        )
        .await
        .as_deref(),
        Some("23514"),
        "BDI acima de 1.000%"
    );
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,item_code,line_unit,coefficient) VALUES('{t}','{a}',1,2,'item','material','MAT-1','kg',-1)")).await.as_deref(),
        Some("23514"),
        "coeficiente negativo"
    );
    // Critério 3 no banco: a base da incidência não inclui a própria linha nem incidências.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,incidence_rate,base_positions) VALUES('{t}','{a}',1,3,'incidence','incidence',10,ARRAY[1,3])")).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,incidence_rate,base_categories) VALUES('{t}','{a}',1,3,'incidence','incidence',10,ARRAY['incidence'])")).await.as_deref(),
        Some("23514")
    );
    run(&mut tx, &format!("INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,incidence_rate,base_positions) VALUES('{t}','{a}',1,3,'incidence','incidence',10,ARRAY[1])")).await;
    // Critério 4 no banco: unidade diferente só com conversão registrada para o código.
    assert_eq!(
        attempt(&mut tx, &item_sql(t, a, 1, 4, "AREIA", "m"))
            .await
            .as_deref(),
        Some("23514")
    );
    run(&mut tx, &item_sql(t, a, 1, 4, "CABO", "m")).await;
    assert_eq!(
        attempt(&mut tx, &item_sql(t, a, 1, 5, "INEXISTENTE", "kg"))
            .await
            .as_deref(),
        Some("23514")
    );
    // Quem preparou não publica, nem o rascunho nem o conjunto.
    for sql in publish_composition_sql(t, a, s.prep)
        .iter()
        .take(1)
        .chain(publish_set_sql(t, set, s.prep).iter().take(1))
    {
        assert_eq!(
            attempt(&mut tx, sql).await.as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    tx.commit().await.unwrap();
    // Sem permissão de catálogo nada é lido nem gravado; outra empresa não vê nada.
    for (user, tenant) in [(outsider, t), (other.viewer, other.tenant)] {
        let mut tx = scoped(&store, tenant, user).await;
        assert_eq!(
            count(&mut tx, "SELECT count(*) FROM canteiro.compositions").await,
            0
        );
        assert_eq!(
            count(
                &mut tx,
                "SELECT count(*) FROM canteiro.composition_components"
            )
            .await,
            0
        );
        tx.commit().await.unwrap();
    }
    let mut tx = scoped(&store, t, s.viewer).await;
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.composition_components"
        )
        .await,
        3
    );
    assert_eq!(
        attempt(&mut tx, &item_sql(t, a, 1, 6, "MAT-1", "kg"))
            .await
            .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Revisor que editou o rascunho vira autor e não publica (mesma pessoa em dois papéis).
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &format!("UPDATE canteiro.composition_revisions SET editors=editors||'{}'::uuid,productivity=4,version=version+1 WHERE tenant_id='{t}' AND composition_id='{a}' AND revision=1", s.rev)).await;
    assert_eq!(
        attempt(&mut tx, &publish_composition_sql(t, a, s.rev)[0])
            .await
            .as_deref(),
        Some("42501")
    );
    // Autoria não é apagada para liberar a publicação.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.composition_revisions SET editors=ARRAY['{}'::uuid],version=version+1 WHERE tenant_id='{t}' AND composition_id='{a}' AND revision=1", s.prep)).await.as_deref(),
        Some("42501")
    );
    drop(tx);
    // Outra pessoa com a permissão de revisão publica; o conjunto também.
    let mut tx = scoped(&store, t, s.rev).await;
    for sql in publish_composition_sql(t, a, s.rev)
        .iter()
        .chain(publish_set_sql(t, set, s.rev).iter())
    {
        run(&mut tx, sql).await;
    }
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn published_revisions_and_calculations_never_change_and_price_follows_the_policy() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let (s, edition) = priced_shop(&fixture, &store, "Composicao C").await;
    let t = s.tenant;
    let (a, set) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, s.prep).await;
    for sql in composition_sql(t, a, "C001", edition, s.prep) {
        run(&mut tx, &sql).await;
    }
    run(&mut tx, &item_sql(t, a, 1, 1, "MAT-1", "kg")).await;
    run(&mut tx, &set_sql(t, set, "Conjunto C", s.prep)).await;
    run(&mut tx, &set_revision_sql(t, set, "20", "10", s.prep)).await;
    // Cálculo de rascunho não é registrado.
    assert_eq!(
        attempt(&mut tx, &calculation_sql(t, a, set, "60", "64.8", s.prep))
            .await
            .as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.rev).await;
    for sql in publish_composition_sql(t, a, s.rev)
        .iter()
        .chain(publish_set_sql(t, set, s.rev).iter())
    {
        run(&mut tx, sql).await;
    }
    // Critério 1 no banco: custo 60 (2 kg × 30), BDI 20% e desconto 10% só aceitam PU 64,8.
    assert_eq!(
        attempt(&mut tx, &calculation_sql(t, a, set, "60", "72", s.rev))
            .await
            .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &calculation_sql(t, a, set, "60", "-1", s.rev))
            .await
            .as_deref(),
        Some("23514")
    );
    run(&mut tx, &calculation_sql(t, a, set, "60", "64.8", s.rev)).await;
    // Repetir o mesmo par composição e conjunto é duplicidade.
    assert_eq!(
        attempt(&mut tx, &calculation_sql(t, a, set, "60", "64.8", s.rev))
            .await
            .as_deref(),
        Some("23505")
    );
    tx.commit().await.unwrap();
    // Revisão publicada, componentes, parâmetros e cálculo não mudam, nem para quem prepara.
    for user in [s.prep, s.rev] {
        let mut tx = scoped(&store, t, user).await;
        for change in [
            format!(
                "UPDATE canteiro.composition_revisions SET productivity=9,version=version+1 WHERE tenant_id='{t}' AND composition_id='{a}'"
            ),
            format!(
                "UPDATE canteiro.composition_revisions SET status='draft',published_by=NULL,published_at=NULL,version=version+1 WHERE tenant_id='{t}' AND composition_id='{a}'"
            ),
            format!(
                "DELETE FROM canteiro.composition_components WHERE tenant_id='{t}' AND composition_id='{a}'"
            ),
            item_sql(t, a, 1, 2, "MAT-1", "kg"),
            format!(
                "UPDATE canteiro.pricing_parameter_revisions SET bdi_percent=30,version=version+1 WHERE tenant_id='{t}' AND set_id='{set}'"
            ),
            format!(
                "UPDATE canteiro.composition_calculations SET unit_price=1 WHERE tenant_id='{t}'"
            ),
            format!("DELETE FROM canteiro.composition_calculations WHERE tenant_id='{t}'"),
            format!("DELETE FROM canteiro.composition_revisions WHERE tenant_id='{t}'"),
            format!("DELETE FROM canteiro.compositions WHERE tenant_id='{t}'"),
            format!(
                "UPDATE canteiro.compositions SET code='Z9',version=version+1 WHERE tenant_id='{t}'"
            ),
        ] {
            assert!(
                matches!(
                    attempt(&mut tx, &change).await.as_deref(),
                    Some("42501" | "23514")
                ),
                "{change}"
            );
        }
        tx.commit().await.unwrap();
    }
    let mut tx = scoped(&store, t, s.viewer).await;
    let stored: String =
        sqlx::query_scalar("SELECT unit_price::text FROM canteiro.composition_calculations")
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
    assert_eq!(stored, "64.800000");
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn cycles_are_refused_also_between_two_transactions_and_used_compositions_stay() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let (s, edition) = priced_shop(&fixture, &store, "Composicao D").await;
    let t = s.tenant;
    let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, s.prep).await;
    for (id, code) in [(a, "A1"), (b, "B1"), (c, "C1")] {
        for sql in composition_sql(t, id, code, edition, s.prep) {
            run(&mut tx, &sql).await;
        }
    }
    // A depende de B; B depender de A é recusado (critério 2), também por C intermediária.
    run(&mut tx, &child_sql(t, a, 1, b)).await;
    assert_eq!(
        attempt(&mut tx, &child_sql(t, b, 1, a)).await.as_deref(),
        Some("23514")
    );
    run(&mut tx, &child_sql(t, b, 1, c)).await;
    assert_eq!(
        attempt(&mut tx, &child_sql(t, c, 1, a)).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &child_sql(t, a, 2, a)).await.as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    // Duas transações ao mesmo tempo: D → E numa e E → D na outra; só uma grava.
    let (d, e) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, s.prep).await;
    for (id, code) in [(d, "D1"), (e, "E1")] {
        for sql in composition_sql(t, id, code, edition, s.prep) {
            run(&mut tx, &sql).await;
        }
    }
    tx.commit().await.unwrap();
    let mut first = scoped(&store, t, s.prep).await;
    run(&mut first, &child_sql(t, d, 1, e)).await;
    let second_store = store.clone();
    let second = tokio::spawn(async move {
        let mut tx = scoped(&second_store, t, s.prep).await;
        let result = attempt(&mut tx, &child_sql(t, e, 1, d)).await;
        tx.commit().await.unwrap();
        result
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    first.commit().await.unwrap();
    assert_eq!(second.await.unwrap().as_deref(), Some("23514"));
    // Composição usada por outra composição ativa não é arquivada.
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.compositions SET status='archived',archived_by='{}',archived_at=clock_timestamp(),archived_reason='Sem uso previsto na empresa.',version=version+1 WHERE tenant_id='{t}' AND id='{b}'", s.prep)).await.as_deref(),
        Some("23514")
    );
    // Sem uso, arquiva em nome próprio; arquivada não compõe outra.
    run(&mut tx, &format!("UPDATE canteiro.compositions SET status='archived',archived_by='{}',archived_at=clock_timestamp(),archived_reason='Sem uso previsto na empresa.',version=version+1 WHERE tenant_id='{t}' AND id='{a}'", s.prep)).await;
    assert_eq!(
        attempt(&mut tx, &child_sql(t, c, 1, a)).await.as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
}

/// Memória coerente com custo e PU, no formato gravado pela aplicação.
fn memory_json(cost: &str, price: &str, free: bool, lines: &[&str]) -> String {
    let lines: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{{\"position\":{},\"label\":\"L\",\"category\":\"material\",\"formula\":\"f\",\"conversion\":null,\"value\":\"{v}\"}}", i + 1))
        .collect();
    format!(
        "{{\"memory\":{{\"policy\":\"C360-PRECO-1\",\"informed\":false,\"basis\":\"direct_cost\",\"lines\":[{}],\"categories\":[],\"direct_cost\":\"{cost}\"}},\"price\":{{\"direct_cost\":\"{cost}\",\"bdi_applied\":true,\"bdi_amount\":\"0\",\"discount_amount\":\"0\",\"unit_price\":\"{price}\",\"free\":{free},\"note\":\"n\"}}}}",
        lines.join(",")
    )
}
#[allow(clippy::too_many_arguments)]
fn calculation_with(
    t: Uuid,
    c: Uuid,
    set: Uuid,
    basis: &str,
    cost: &str,
    price: &str,
    free: bool,
    memory: &str,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.composition_calculations(tenant_id,id,composition_id,revision,set_id,set_revision,policy,basis,direct_cost,unit_price,free,memory,input_hash,created_by) VALUES('{t}','{}','{c}',1,'{set}',1,'C360-PRECO-1','{basis}',{cost},{price},{free},'{memory}'::jsonb,sha256('x'::bytea),'{by}')",
        Uuid::new_v4()
    )
}

/// Revisão independente da issue 17: o banco garante, também por SQL direto do papel de
/// execução, que a publicação não muda o conteúdo (I-1), que o cálculo só é gravado por
/// quem publicou na mesma transação e com memória coerente (I-2), que o preço de venda
/// recebe o desconto (I-3), que composição e conjunto nascem limpos (M-5), que a
/// descrição não muda (M-6), que o grafo exige leitura confirmada (M-7) e que a filha fica
/// na categoria do seu tipo (M-8).
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn composition_review_fixes_hold_in_the_database_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let (s, edition) = priced_shop(&fixture, &store, "Composicao R").await;
    let t = s.tenant;
    let (a, informed, set, sale_set) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = scoped(&store, t, s.prep).await;
    for sql in composition_sql(t, a, "R001", edition, s.prep) {
        run(&mut tx, &sql).await;
    }
    run(&mut tx, &item_sql(t, a, 1, 1, "MAT-1", "kg")).await;
    run(&mut tx, &format!("INSERT INTO canteiro.compositions(tenant_id,id,code,description,unit,kind,created_by) VALUES('{t}','{informed}','R002','Serviço informado fictício','m²','service','{}')", s.prep)).await;
    run(&mut tx, &format!("INSERT INTO canteiro.composition_revisions(tenant_id,composition_id,revision,policy,edition_id,cost_mode,informed_cost,informed_basis,informed_origin,editors,created_by) VALUES('{t}','{informed}',1,'C360-PRECO-1','{edition}','informed',200,'selling_price','Proposta fictícia de fornecedor.',ARRAY['{}'::uuid],'{}')", s.prep, s.prep)).await;
    run(&mut tx, &set_sql(t, set, "Conjunto R", s.prep)).await;
    run(&mut tx, &set_revision_sql(t, set, "20", "10", s.prep)).await;
    run(
        &mut tx,
        &set_sql(t, sale_set, "Conjunto R gratuito", s.prep),
    )
    .await;
    run(&mut tx, &set_revision_sql(t, sale_set, "20", "100", s.prep)).await;
    // M-5: composição e conjunto nascem ativos, na versão 1 e sem revisão vigente.
    for sql in [
        format!(
            "INSERT INTO canteiro.compositions(tenant_id,id,code,description,unit,kind,status,archived_by,archived_at,archived_reason,created_by) VALUES('{t}','{}','R003','Arquivada ao nascer','m²','service','archived','{}',clock_timestamp(),'Motivo inventado por outra pessoa.','{}')",
            Uuid::new_v4(),
            s.rev,
            s.prep
        ),
        format!(
            "INSERT INTO canteiro.compositions(tenant_id,id,code,description,unit,kind,version,created_by) VALUES('{t}','{}','R004','Versão forjada','m²','service',7,'{}')",
            Uuid::new_v4(),
            s.prep
        ),
        format!(
            "INSERT INTO canteiro.pricing_parameter_sets(tenant_id,id,name,version,created_by) VALUES('{t}','{}','Conjunto forjado',3,'{}')",
            Uuid::new_v4(),
            s.prep
        ),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("23514"),
            "{sql}"
        );
    }
    // M-8: composição usada como componente fica na categoria do seu tipo.
    let child = Uuid::new_v4();
    for sql in composition_sql(t, child, "R005", edition, s.prep) {
        run(&mut tx, &sql).await;
    }
    let c2 = Uuid::new_v4();
    for sql in composition_sql(t, c2, "R006", edition, s.prep) {
        run(&mut tx, &sql).await;
    }
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,coefficient,child_id,child_revision) VALUES('{t}','{c2}',1,1,'child','labor',1,'{child}',1)")).await.as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    // M-5: quem só revisa não cria composição nem conjunto.
    let only = member(&fixture, t, "so-revisa").await;
    allow(&store, t, s.owner, only, "catalog_review").await;
    let mut tx = scoped(&store, t, only).await;
    assert_eq!(
        attempt(
            &mut tx,
            &composition_sql(t, Uuid::new_v4(), "R007", edition, only)[0]
        )
        .await
        .as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &set_sql(t, Uuid::new_v4(), "Conjunto do revisor", only)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, s.rev).await;
    // I-1: quem publica não muda o conteúdo no mesmo comando da publicação.
    for sql in [
        format!(
            "UPDATE canteiro.pricing_parameter_revisions SET status='published',published_by='{}',published_at=clock_timestamp(),bdi_percent=35,discount_percent=0,version=version+1 WHERE tenant_id='{t}' AND set_id='{set}' AND revision=1",
            s.rev
        ),
        format!(
            "UPDATE canteiro.composition_revisions SET status='published',published_by='{}',published_at=clock_timestamp(),informed_cost=1000,version=version+1 WHERE tenant_id='{t}' AND composition_id='{informed}' AND revision=1",
            s.rev
        ),
        format!(
            "UPDATE canteiro.composition_revisions SET status='published',published_by='{}',published_at=clock_timestamp(),productivity=3,version=version+1 WHERE tenant_id='{t}' AND composition_id='{a}' AND revision=1",
            s.rev
        ),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("23514"),
            "{sql}"
        );
    }
    // Publicação limpa da composição calculada e do conjunto, sem cálculo nesta transação.
    for sql in publish_composition_sql(t, a, s.rev)
        .iter()
        .chain(publish_set_sql(t, set, s.rev).iter())
    {
        run(&mut tx, sql).await;
    }
    tx.commit().await.unwrap();
    // I-2: depois da transação de publicação, ninguém grava cálculo para o par, nem quem
    // publicou, com PU e memória coerentes.
    let good = memory_json("60.000000", "64.800000", false, &["60"]);
    let mut tx = scoped(&store, t, s.rev).await;
    assert_eq!(
        attempt(
            &mut tx,
            &calculation_with(t, a, set, "direct_cost", "60", "64.8", false, &good, s.rev)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Quem só prepara não grava cálculo, nem em nome próprio.
    let mut tx = scoped(&store, t, s.prep).await;
    assert_eq!(
        attempt(
            &mut tx,
            &calculation_with(t, a, set, "direct_cost", "60", "64.8", false, &good, s.prep)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();
    // Na transação em que publica a composição de preço de venda, quem publica grava o
    // cálculo; memória incoerente e preço sem desconto são recusados (I-3).
    let mut tx = scoped(&store, t, s.rev).await;
    run(&mut tx, &format!("UPDATE canteiro.composition_revisions SET status='published',published_by='{}',published_at=clock_timestamp(),version=version+1 WHERE tenant_id='{t}' AND composition_id='{informed}' AND revision=1", s.rev)).await;
    run(&mut tx, &format!("UPDATE canteiro.compositions SET current_revision=1,version=version+1 WHERE tenant_id='{t}' AND id='{informed}'")).await;
    let sale = |price: &str, memory: &str| {
        calculation_with(
            t,
            informed,
            set,
            "selling_price",
            "200",
            price,
            false,
            memory,
            s.rev,
        )
    };
    let sale_memory = |price: &str| {
        memory_json("200.000000", price, false, &[])
            .replace("\"basis\":\"direct_cost\"", "\"basis\":\"selling_price\"")
    };
    for (sql, why) in [
        (
            sale("200", &sale_memory("200.000000")),
            "preço de venda sem o desconto",
        ),
        (sale("180", "{}"), "memória vazia"),
        (
            sale("180", &sale_memory("170.000000")),
            "PU da memória diferente da coluna",
        ),
        (
            sale(
                "180",
                &sale_memory("180.000000").replace("C360-PRECO-1", "OUTRA"),
            ),
            "outra política",
        ),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("23514"),
            "{why}"
        );
    }
    run(&mut tx, &sale("180", &sale_memory("180.000000"))).await;
    tx.commit().await.unwrap();
    // Conjunto com desconto de 100%: o preço de venda vira gratuito, na transação em que o
    // conjunto é publicado; linhas cuja soma não é o custo direto são recusadas.
    let mut tx = scoped(&store, t, s.rev).await;
    for sql in publish_set_sql(t, sale_set, s.rev) {
        run(&mut tx, &sql).await;
    }
    let free_memory = memory_json("200.000000", "0.000000", true, &[])
        .replace("\"basis\":\"direct_cost\"", "\"basis\":\"selling_price\"");
    assert_eq!(
        attempt(
            &mut tx,
            &calculation_with(
                t,
                informed,
                sale_set,
                "selling_price",
                "200",
                "0",
                false,
                &free_memory,
                s.rev
            )
        )
        .await
        .as_deref(),
        Some("23514"),
        "gratuito não marcado"
    );
    run(
        &mut tx,
        &calculation_with(
            t,
            informed,
            sale_set,
            "selling_price",
            "200",
            "0",
            true,
            &free_memory,
            s.rev,
        ),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &calculation_with(
                t,
                a,
                sale_set,
                "direct_cost",
                "60",
                "0",
                true,
                &memory_json("60.000000", "0.000000", true, &["30", "20"]),
                s.rev
            )
        )
        .await
        .as_deref(),
        Some("23514"),
        "soma das linhas diferente do custo"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &calculation_with(
                t,
                a,
                sale_set,
                "direct_cost",
                "60",
                "0",
                true,
                &memory_json("60.000000", "0.000000", true, &[]),
                s.rev
            )
        )
        .await
        .as_deref(),
        Some("23514"),
        "composição calculada sem linhas"
    );
    // Revisão 018 (017, I1): quem publica não inventa o custo direto. Memória coerente
    // consigo mesma (custo, PU e linhas que somam o custo) com um custo que não é o dos
    // componentes (2 kg × 30 = 60) é recusada; linhas que somam 60 mas não são as dos
    // componentes também.
    let invented = |cost: &str, lines: &[&str], category: &str| {
        calculation_with(
            t,
            a,
            sale_set,
            "direct_cost",
            cost,
            "0",
            true,
            &memory_json(&format!("{cost}.000000"), "0.000000", true, lines).replace(
                "\"category\":\"material\"",
                &format!("\"category\":\"{category}\""),
            ),
            s.rev,
        )
    };
    for (sql, expected) in [
        (
            invented("50", &["50"], "material"),
            "23514: O custo direto não é o que os componentes da revisão e os preços da edição produzem.",
        ),
        (
            invented("1", &["1"], "material"),
            "23514: O custo direto não é o que os componentes da revisão e os preços da edição produzem.",
        ),
        (
            invented("60", &["30", "30"], "material"),
            "23514: Cada linha da memória tem o valor e a categoria do componente de mesma posição.",
        ),
        (
            invented("60", &["60"], "labor"),
            "23514: Cada linha da memória tem o valor e a categoria do componente de mesma posição.",
        ),
    ] {
        assert_eq!(
            refusal(&mut tx, &sql).await.as_deref(),
            Some(expected),
            "{sql}"
        );
    }
    run(
        &mut tx,
        &calculation_with(
            t,
            a,
            sale_set,
            "direct_cost",
            "60",
            "0",
            true,
            &memory_json("60.000000", "0.000000", true, &["60"]),
            s.rev,
        ),
    )
    .await;
    tx.commit().await.unwrap();
    // M-6: a descrição não muda.
    let mut tx = scoped(&store, t, s.prep).await;
    assert!(matches!(
        attempt(&mut tx, &format!("UPDATE canteiro.compositions SET description='Serviço fictício trocado',version=version+1 WHERE tenant_id='{t}' AND id='{a}'")).await.as_deref(),
        Some("42501")
    ));
    tx.commit().await.unwrap();
    // M-7: no nível REPEATABLE READ a trava não protege a consulta recursiva; recusado.
    let mut tx = store.begin().await.unwrap();
    sqlx::raw_sql("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    tx.org_set_actor(s.prep).await.unwrap();
    tx.org_set_tenant(t).await.unwrap();
    assert_eq!(
        attempt(&mut tx, &child_sql(t, c2, 1, child))
            .await
            .as_deref(),
        Some("0A000")
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.compositions SET status='archived',archived_by='{}',archived_at=clock_timestamp(),archived_reason='Sem uso previsto na empresa.',version=version+1 WHERE tenant_id='{t}' AND id='{c2}'", s.prep)).await.as_deref(),
        Some("0A000")
    );
    drop(tx);
    // Na leitura confirmada, a mesma filha na categoria Serviço é aceita.
    let mut tx = scoped(&store, t, s.prep).await;
    run(&mut tx, &child_sql(t, c2, 1, child)).await;
    tx.commit().await.unwrap();
}

#[path = "budgets_database_tests.rs"]
mod budgets;
