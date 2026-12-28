//! Orçamentos com o papel SQL de execução (issue 18; migração 0031): criação, gestores e
//! grupos de serviço só pelo administrador; leitura só com vínculo no próprio orçamento;
//! variação por obra do contrato, uma por obra; planilha e cronograma só com gestor,
//! vínculo de edição e reserva vigente, avançando a versão; estrutura, total da linha,
//! exclusão lógica e percentuais conferidos pelo banco; corrida pela mesma versão.
use super::*;
use crate::catalogs::Saved;

struct Plant {
    tenant: Uuid,
    owner: Uuid,
    editor: Uuid,
    viewer: Uuid,
    outsider: Uuid,
    work: Uuid,
    linked: Uuid,
    loose: Uuid,
    contract: Uuid,
    budget: Uuid,
    other_budget: Uuid,
    group: Uuid,
}

async fn admin_sql(fixture: &Fixture, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&fixture.admin)
        .await
        .unwrap();
}

fn grant_sql(t: Uuid, scope: Uuid, user: Uuid, actions: &str, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by) VALUES('{t}','{}','{scope}','{user}','budgeter',ARRAY[{actions}],0,clock_timestamp()-interval '1 hour','{by}')",
        Uuid::new_v4()
    )
}

async fn session(fixture: &Fixture, user: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    let hash: Vec<u8> = id.as_bytes().iter().chain(id.as_bytes()).copied().collect();
    sqlx::query("INSERT INTO canteiro_auth.sessions(id,token_hash,user_id,password_version,stage,mfa_verified,expires_at) VALUES($1,$2,$3,1,'authenticated',true,clock_timestamp()+interval '1 hour')")
        .bind(id).bind(hash).bind(user).execute(&fixture.admin).await.unwrap();
    id
}

/// Empresa com obra, contrato, obra vinculada ao contrato, obra solta, duas referências de
/// orçamento no mesmo contrato e um grupo de serviço.
async fn plant(fixture: &Fixture, store: &AuthStore, label: &str) -> Plant {
    let c = company(fixture, label).await;
    let t = c.tenant;
    admin_sql(fixture, &format!("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES('{t}','{}','administrator') ON CONFLICT DO NOTHING", c.owner)).await;
    let editor = member(fixture, t, "orcamentista").await;
    let viewer = member(fixture, t, "consulta").await;
    let outsider = member(fixture, t, "outro-orcamento").await;
    let (contract, budget, other_budget) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (linked, loose) = (Uuid::new_v4(), Uuid::new_v4());
    let o = c.owner;
    for sql in [
        format!(
            "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES('{t}','{contract}','contract','Contrato fictício','{}','{o}')",
            c.scope
        ),
        format!(
            "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES('{t}','{budget}','budget','Orçamento fictício','{contract}','{o}')"
        ),
        format!(
            "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES('{t}','{other_budget}','budget','Outro orçamento fictício','{contract}','{o}')"
        ),
        format!(
            "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES('{t}','{linked}','work','Obra vinculada fictícia','{o}')"
        ),
        format!(
            "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES('{t}','{loose}','work','Obra solta fictícia','{o}')"
        ),
        format!(
            "INSERT INTO canteiro.works(tenant_id,id,nature,created_by,updated_by) VALUES('{t}','{linked}','building','{o}','{o}')"
        ),
        format!(
            "INSERT INTO canteiro.work_links(tenant_id,id,work_id,kind,target_id,created_by) VALUES('{t}','{}','{linked}','contract','{contract}','{o}')",
            Uuid::new_v4()
        ),
        grant_sql(t, budget, editor, "'view','edit_budget'", o),
        grant_sql(t, budget, viewer, "'view'", o),
        grant_sql(t, other_budget, outsider, "'view','edit_budget'", o),
        grant_sql(t, contract, outsider, "'view','edit_budget'", o),
    ] {
        admin_sql(fixture, &sql).await;
    }
    let group = Uuid::new_v4();
    let mut tx = scoped(store, t, o).await;
    run(&mut tx, &format!("INSERT INTO canteiro.budget_service_groups(tenant_id,id,code,name,created_by) VALUES('{t}','{group}','SG-1','Serviços preliminares fictícios','{o}')")).await;
    tx.commit().await.unwrap();
    Plant {
        tenant: t,
        owner: o,
        editor,
        viewer,
        outsider,
        work: c.scope,
        linked,
        loose,
        contract,
        budget,
        other_budget,
        group,
    }
}

fn budget_sql(p: &Plant, id: Uuid, contract: Uuid, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.budgets(tenant_id,id,contract_scope_id,nature,title,created_by,updated_by) VALUES('{}','{id}','{contract}','work','Orçamento fictício','{by}','{by}')",
        p.tenant
    )
}
fn variation_sql(p: &Plant, id: Uuid, budget: Uuid, work: Uuid, position: i32, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.budget_variations(tenant_id,id,budget_id,work_id,name,position,created_by) VALUES('{}','{id}','{budget}','{work}','Variação fictícia {position}',{position},'{by}')",
        p.tenant
    )
}
fn revision_sql(
    p: &Plant,
    id: Uuid,
    budget: Uuid,
    variation: Uuid,
    sequence: i32,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.budget_revisions(tenant_id,id,budget_id,variation_id,sequence,created_by,updated_by) VALUES('{}','{id}','{budget}','{variation}',{sequence},'{by}','{by}')",
        p.tenant
    )
}
fn advance_sql(p: &Plant, revision: Uuid, by: Uuid) -> String {
    format!(
        "UPDATE canteiro.budget_revisions SET version=version+1,updated_by='{by}' WHERE tenant_id='{}' AND id='{revision}'",
        p.tenant
    )
}
fn node_sql(
    p: &Plant,
    id: Uuid,
    revision: Uuid,
    kind: &str,
    parent: Option<Uuid>,
    group: Option<Uuid>,
    by: Uuid,
) -> String {
    let parent = parent.map_or("NULL".to_owned(), |v| format!("'{v}'"));
    let group = group.map_or("NULL".to_owned(), |v| format!("'{v}'"));
    format!(
        "INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,service_group_id,title,created_by) VALUES('{}','{id}','{revision}','{kind}',{parent},1,{group},'Nível fictício','{by}')",
        p.tenant
    )
}
fn item_row_sql(p: &Plant, id: Uuid, revision: Uuid, node: Uuid, total: &str, by: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,created_by) VALUES('{}','{id}','{revision}','{node}',1,'SRV-1','Serviço fictício','m²',3.333333,0.335,{total},'manual','{by}')",
        p.tenant
    )
}
/// Simula o vencimento da reserva (o tempo passa), fora das regras do papel de execução.
async fn expire(fixture: &Fixture, t: Uuid, revision: Uuid) {
    admin_sql(fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.edit_allocations SET acquired_at=clock_timestamp()-interval '10 minutes',renewed_at=clock_timestamp()-interval '10 minutes',expires_at=clock_timestamp()-interval '5 minutes' WHERE tenant_id='{t}' AND entity_id='{revision}'; COMMIT")).await;
}
fn lease_sql(p: &Plant, revision: Uuid, holder: Uuid, session: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.edit_allocations(tenant_id,entity_type,entity_id,holder_id,session_id,lease_id,base_version,expires_at) VALUES('{}','budget_revision','{revision}','{holder}','{session}','{}',1,clock_timestamp()+interval '5 minutes') ON CONFLICT (tenant_id,entity_type,entity_id) DO UPDATE SET holder_id=EXCLUDED.holder_id,session_id=EXCLUDED.session_id,lease_id=EXCLUDED.lease_id,renewed_at=clock_timestamp(),expires_at=EXCLUDED.expires_at",
        p.tenant,
        Uuid::new_v4()
    )
}

/// Orçamento criado pelo administrador com variação, revisão 1 e o orçamentista gestor.
async fn created(fixture: &Fixture, store: &AuthStore, p: &Plant) -> (Uuid, Uuid) {
    let _ = fixture;
    let (variation, revision) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(store, p.tenant, p.owner).await;
    run(&mut tx, &budget_sql(p, p.budget, p.contract, p.owner)).await;
    run(
        &mut tx,
        &variation_sql(p, variation, p.budget, p.work, 1, p.owner),
    )
    .await;
    run(
        &mut tx,
        &revision_sql(p, revision, p.budget, variation, 1, p.owner),
    )
    .await;
    run(&mut tx, &format!("INSERT INTO canteiro.budget_managers(tenant_id,budget_id,user_id,added_by) VALUES('{}','{}','{}','{}')", p.tenant, p.budget, p.editor, p.owner)).await;
    tx.commit().await.unwrap();
    (variation, revision)
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn budgets_creation_reading_and_variations_hold_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento A").await;
    let foreign = plant(&fixture, &store, "Orcamento B").await;
    let t = p.tenant;
    // Só o administrador cria; a referência precisa ser de orçamento com o contrato dado.
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(&mut tx, &budget_sql(&p, p.budget, p.contract, p.editor))
            .await
            .as_deref(),
        Some("42501")
    );
    drop(tx);
    let mut tx = scoped(&store, t, p.owner).await;
    assert_eq!(
        attempt(&mut tx, &budget_sql(&p, p.budget, p.work, p.owner))
            .await
            .as_deref(),
        Some("23514"),
        "contrato diferente do pai da referência"
    );
    assert_eq!(
        attempt(&mut tx, &budget_sql(&p, p.contract, p.work, p.owner))
            .await
            .as_deref(),
        Some("23514"),
        "referência de contrato não é orçamento"
    );
    drop(tx);
    let (variation, revision) = created(&fixture, &store, &p).await;
    // Variação por obra do contrato: obra vinculada aceita, repetida e obra solta recusadas.
    let mut tx = scoped(&store, t, p.editor).await;
    run(
        &mut tx,
        &variation_sql(&p, Uuid::new_v4(), p.budget, p.linked, 2, p.editor),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &variation_sql(&p, Uuid::new_v4(), p.budget, p.work, 3, p.editor)
        )
        .await
        .as_deref(),
        Some("23505"),
        "segunda variação da mesma obra"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &variation_sql(&p, Uuid::new_v4(), p.budget, p.loose, 3, p.editor)
        )
        .await
        .as_deref(),
        Some("23514"),
        "obra fora do contrato"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &revision_sql(&p, Uuid::new_v4(), p.budget, variation, 2, p.editor)
        )
        .await
        .as_deref(),
        Some("23514"),
        "nova revisão sem revisão de origem (issue 20)"
    );
    tx.commit().await.unwrap();
    // Quem consulta não inclui variação; gestor só pelo administrador e com vínculo de edição.
    let mut tx = scoped(&store, t, p.viewer).await;
    assert_eq!(
        attempt(
            &mut tx,
            &variation_sql(&p, Uuid::new_v4(), p.budget, p.linked, 9, p.viewer)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    drop(tx);
    let manager = |user: Uuid, by: Uuid| {
        format!(
            "INSERT INTO canteiro.budget_managers(tenant_id,budget_id,user_id,added_by) VALUES('{t}','{}','{user}','{by}')",
            p.budget
        )
    };
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(&mut tx, &manager(p.viewer, p.editor))
            .await
            .as_deref(),
        Some("42501")
    );
    drop(tx);
    let mut tx = scoped(&store, t, p.owner).await;
    assert_eq!(
        attempt(&mut tx, &manager(p.viewer, p.owner))
            .await
            .as_deref(),
        Some("23514"),
        "gestor sem vínculo de edição"
    );
    drop(tx);
    // Leitura: vínculo de consulta no orçamento lê; vínculo em outro orçamento ou no
    // contrato não lê; outra empresa não lê.
    let count = |sql: &'static str| sql;
    for (user, tenant, expected) in [
        (p.viewer, t, 1_i64),
        (p.editor, t, 1),
        (p.outsider, t, 0),
        (foreign.owner, foreign.tenant, 0),
    ] {
        let mut tx = scoped(&store, tenant, user).await;
        let seen: i64 = sqlx::query_scalar(count("SELECT count(*) FROM canteiro.budgets"))
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
        let revisions: i64 =
            sqlx::query_scalar("SELECT count(*) FROM canteiro.budget_revisions WHERE id=$1")
                .bind(revision)
                .fetch_one(&mut *tx.tx)
                .await
                .unwrap();
        assert_eq!((seen, revisions), (expected, expected), "leitura de {user}");
        let children: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM canteiro.budget_variations WHERE budget_id=$1)+(SELECT count(*) FROM canteiro.budget_managers WHERE budget_id=$1)")
            .bind(p.budget)
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
        assert_eq!(
            children > 0,
            expected == 1,
            "variações e gestores de {user}"
        );
        drop(tx);
    }
    // Cabeçalho: gestor com vínculo de edição avança a versão; quem consulta não altera.
    let header = |by: Uuid| {
        format!(
            "UPDATE canteiro.budgets SET title='Título novo fictício',version=version+1,updated_by='{by}',updated_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{}'",
            p.budget
        )
    };
    let mut tx = scoped(&store, t, p.viewer).await;
    let changed = sqlx::raw_sql(sqlx::AssertSqlSafe(header(p.viewer)))
        .execute(&mut *tx.tx)
        .await;
    assert!(
        changed
            .as_ref()
            .map(|r| r.rows_affected() == 0)
            .unwrap_or(true),
        "quem só consulta não muda o cabeçalho"
    );
    drop(tx);
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &header(p.editor)).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budgets SET contract_scope_id='{}',version=version+1,updated_by='{}' WHERE tenant_id='{t}' AND id='{}'", p.work, p.editor, p.budget)).await.as_deref(),
        Some("42501"),
        "contrato do orçamento não tem permissão de alteração de coluna"
    );
    tx.commit().await.unwrap();
    let _ = (p.other_budget, p.group);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn sheet_changes_need_manager_grant_live_lease_and_a_new_version() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento C").await;
    let t = p.tenant;
    let (_, revision) = created(&fixture, &store, &p).await;
    let editor_session = session(&fixture, p.editor).await;
    let viewer_session = session(&fixture, p.viewer).await;
    let group = Uuid::new_v4();
    // Sem reserva de edição: recusado, mesmo com gestor e vínculo.
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(
            &mut tx,
            &node_sql(&p, group, revision, "group", None, Some(p.group), p.editor)
        )
        .await
        .as_deref(),
        Some("42501"),
        "sem reserva"
    );
    assert_eq!(
        attempt(&mut tx, &advance_sql(&p, revision, p.editor))
            .await
            .as_deref(),
        Some("42501"),
        "versão sem reserva"
    );
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    // Mudança sem avançar a versão da revisão na mesma transação é recusada.
    assert_eq!(
        attempt(
            &mut tx,
            &format!(
                "{}; SET CONSTRAINTS ALL IMMEDIATE",
                node_sql(&p, group, revision, "group", None, Some(p.group), p.editor)
            )
        )
        .await
        .as_deref(),
        Some("23514"),
        "planilha sem nova versão"
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_revisions SET version=version+2,updated_by='{}' WHERE tenant_id='{t}' AND id='{revision}'", p.editor)).await.as_deref(),
        Some("42501"),
        "versão salta"
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_revisions SET state='approved',version=version+1,updated_by='{}' WHERE tenant_id='{t}' AND id='{revision}'", p.editor)).await.as_deref(),
        Some("42501"),
        "situação só muda com o ato registrado"
    );
    run(&mut tx, &advance_sql(&p, revision, p.editor)).await;
    assert_eq!(
        attempt(
            &mut tx,
            &node_sql(&p, Uuid::new_v4(), revision, "group", None, None, p.editor)
        )
        .await
        .as_deref(),
        Some("23514"),
        "grupo sem grupo de serviço"
    );
    run(
        &mut tx,
        &node_sql(&p, group, revision, "group", None, Some(p.group), p.editor),
    )
    .await;
    let stage = Uuid::new_v4();
    run(
        &mut tx,
        &node_sql(&p, stage, revision, "stage", Some(group), None, p.editor),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &node_sql(
                &p,
                Uuid::new_v4(),
                revision,
                "stage",
                Some(stage),
                None,
                p.editor
            )
        )
        .await
        .as_deref(),
        Some("23514"),
        "etapa dentro de etapa"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &node_sql(
                &p,
                Uuid::new_v4(),
                revision,
                "substage",
                Some(group),
                None,
                p.editor
            )
        )
        .await
        .as_deref(),
        Some("23514"),
        "subetapa dentro de grupo"
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_nodes SET parent_id='{stage}' WHERE tenant_id='{t}' AND id='{stage}'")).await.as_deref(),
        Some("23514"),
        "nível dentro de si"
    );
    // Total da linha conferido: trunc(3,333333 × 0,335; 2) = 1,11.
    let item = Uuid::new_v4();
    assert_eq!(
        attempt(
            &mut tx,
            &item_row_sql(&p, Uuid::new_v4(), revision, stage, "1.12", p.editor)
        )
        .await
        .as_deref(),
        Some("23514"),
        "total arredondado para cima"
    );
    run(
        &mut tx,
        &item_row_sql(&p, item, revision, stage, "1.11", p.editor),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &format!("DELETE FROM canteiro.budget_items WHERE tenant_id='{t}' AND id='{item}'")
        )
        .await
        .as_deref(),
        Some("42501"),
        "exclusão física"
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_items SET code='OUTRO' WHERE tenant_id='{t}' AND id='{item}'")).await.as_deref(),
        Some("42501"),
        "código sem permissão de coluna"
    );
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_nodes SET removed_at=clock_timestamp(),removed_by='{}' WHERE tenant_id='{t}' AND id='{stage}'", p.editor)).await.as_deref(),
        Some("23514"),
        "nível com serviço não é excluído"
    );
    // Cronograma: calendário civil exige justificativa; percentual com 3 casas ou acima de 100.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,calendar_policy,updated_by) VALUES('{t}','{revision}','2027-01-01',90,'CALENDARIO_CIVIL','{}')", p.editor)).await.as_deref(),
        Some("23514")
    );
    run(&mut tx, &format!("INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,updated_by) VALUES('{t}','{revision}','2027-01-01',90,'{}')", p.editor)).await;
    let period = Uuid::new_v4();
    run(&mut tx, &format!("INSERT INTO canteiro.budget_schedule_periods(tenant_id,id,revision_id,position,start_date,end_date,days,residual) VALUES('{t}','{period}','{revision}',1,'2027-01-01','2027-01-31',30,false)")).await;
    for bad in ["33.333", "100.01", "-1"] {
        assert_eq!(
            attempt(&mut tx, &format!("INSERT INTO canteiro.budget_schedule_cells(tenant_id,revision_id,group_id,period_id,percent) VALUES('{t}','{revision}','{group}','{period}',{bad})")).await.as_deref(),
            Some("23514"),
            "percentual {bad}"
        );
    }
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.budget_schedule_cells(tenant_id,revision_id,group_id,period_id,percent) VALUES('{t}','{revision}','{stage}','{period}',10)")).await.as_deref(),
        Some("23514"),
        "percentual de etapa"
    );
    run(&mut tx, &format!("INSERT INTO canteiro.budget_schedule_cells(tenant_id,revision_id,group_id,period_id,percent) VALUES('{t}','{revision}','{group}','{period}',33.34)")).await;
    run(&mut tx, &format!("INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{}','{revision}','add_item','Inclusão fictícia','{}',1,2,'[]'::jsonb)", Uuid::new_v4(), p.editor)).await;
    tx.commit().await.unwrap();
    // Revisão 018, M2: quem tem vínculo em outro orçamento não lê nenhuma das seis tabelas
    // filhas (linhas, níveis, operações, cronograma, períodos e células); quem consulta lê
    // cada uma delas, então o zero não é vazio por falta de dados.
    let tables = [
        "budget_items",
        "budget_nodes",
        "budget_operations",
        "budget_schedules",
        "budget_schedule_periods",
        "budget_schedule_cells",
    ];
    for (user, expected) in [(p.outsider, false), (p.viewer, true)] {
        let mut tx = scoped(&store, t, user).await;
        for table in tables {
            let rows: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT count(*) FROM canteiro.{table} WHERE revision_id=$1"
            )))
            .bind(revision)
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
            assert_eq!(rows > 0, expected, "{table} lida por {user}");
        }
        drop(tx);
    }
    // A reserva vigente do gestor não é tomada nem apagada por outra pessoa.
    let mut tx = scoped(&store, t, p.viewer).await;
    assert_eq!(
        attempt(&mut tx, &lease_sql(&p, revision, p.viewer, viewer_session))
            .await
            .as_deref(),
        Some("42501"),
        "tomar reserva vigente"
    );
    assert_eq!(attempt(&mut tx, &format!("DELETE FROM canteiro.edit_allocations WHERE tenant_id='{t}' AND entity_id='{revision}'")).await.as_deref(), Some("42501"), "apagar reserva vigente");
    drop(tx);
    // Quem só consulta não reserva a revisão, nem depois de vencida a reserva do gestor
    // (revisão 019 da correção 018, M2; migração 0034), e não altera.
    expire(&fixture, t, revision).await;
    let mut tx = scoped(&store, t, p.viewer).await;
    assert_eq!(
        attempt(&mut tx, &lease_sql(&p, revision, p.viewer, viewer_session))
            .await
            .as_deref(),
        Some("42501"),
        "consulta reserva a revisão"
    );
    assert_eq!(
        attempt(&mut tx, &advance_sql(&p, revision, p.viewer))
            .await
            .as_deref(),
        Some("42501")
    );
    drop(tx);
    // Reserva vencida: recusado.
    expire(&fixture, t, revision).await;
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(&mut tx, &advance_sql(&p, revision, p.editor))
            .await
            .as_deref(),
        Some("42501"),
        "reserva vencida"
    );
    drop(tx);
    // Gestor inativado perde a escrita na hora, mesmo com reserva vigente.
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, p.owner).await;
    run(&mut tx, &format!("UPDATE canteiro.budget_managers SET inactivated_by='{}',inactivated_at=clock_timestamp(),reason='Troca de equipe fictícia' WHERE tenant_id='{t}' AND budget_id='{}' AND user_id='{}' AND inactivated_at IS NULL", p.owner, p.budget, p.editor)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(&mut tx, &advance_sql(&p, revision, p.editor))
            .await
            .as_deref(),
        Some("42501"),
        "gestor inativado"
    );
    drop(tx);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn two_transactions_racing_for_the_same_revision_version_keep_one_change() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento D").await;
    let t = p.tenant;
    let (_, revision) = created(&fixture, &store, &p).await;
    let s = session(&fixture, p.editor).await;
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, s)).await;
    tx.commit().await.unwrap();
    let mut first = scoped(&store, t, p.editor).await;
    assert!(matches!(
        first
            .budget_revision_advance(t, revision, 1, p.editor)
            .await
            .unwrap(),
        Saved::Done
    ));
    let second_store = store.clone();
    let editor = p.editor;
    let racer = tokio::spawn(async move {
        let mut second = scoped(&second_store, t, editor).await;
        let outcome = second
            .budget_revision_advance(t, revision, 1, editor)
            .await
            .unwrap();
        drop(second);
        outcome
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    first.commit().await.unwrap();
    assert!(
        matches!(racer.await.unwrap(), Saved::Stale),
        "a segunda gravação com a mesma versão não vale"
    );
    let mut tx = scoped(&store, t, p.editor).await;
    let version = tx
        .budget_revision(t, revision, false)
        .await
        .unwrap()
        .unwrap()
        .version;
    assert_eq!(version, 2);
    drop(tx);
    fixture.cleanup().await;
}

/// Revisão 018 (I4): cada regra de 0031 que o papel de execução alcança pelas colunas que
/// pode gravar é conferida pela própria mensagem, para que desligar uma regra faça o teste
/// falhar mesmo quando outra camada recusaria com o mesmo código.
#[tokio::test]
#[ignore = "requer PostgreSQL local; use cargo xtask test-persistence"]
async fn each_reachable_budget_rule_refuses_with_its_own_message() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento R").await;
    let t = p.tenant;
    let (variation, revision) = created(&fixture, &store, &p).await;
    admin_sql(
        &fixture,
        &grant_sql(t, p.budget, p.outsider, "'view','edit_budget'", p.owner),
    )
    .await;
    let editor_session = session(&fixture, p.editor).await;
    let expect = |m: &str| Some(m.to_owned());
    // Administrador.
    let mut tx = scoped(&store, t, p.owner).await;
    for (sql, message) in [
        (
            format!(
                "INSERT INTO canteiro.budget_service_groups(tenant_id,id,code,name,created_by) VALUES('{t}','{}','SG-9','Grupo fictício','{}')",
                Uuid::new_v4(),
                p.editor
            ),
            "42501: Só o administrador cadastra grupos de serviço, ativos e em nome próprio.",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_managers(tenant_id,budget_id,user_id,added_by) VALUES('{t}','{}','{}','{}')",
                p.budget, p.outsider, p.editor
            ),
            "42501: Gestor incluído ativo, em nome de quem inclui.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_managers SET inactivated_by='{}',inactivated_at=clock_timestamp(),reason='Troca fictícia' WHERE tenant_id='{t}' AND budget_id='{}' AND user_id='{}'",
                p.editor, p.budget, p.editor
            ),
            "42501: Gestor inativado uma vez, em nome de quem inativa; o registro não muda.",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{sql}");
    }
    drop(tx);
    // Gestor com reserva e versão nova na mesma transação.
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    run(&mut tx, &advance_sql(&p, revision, p.editor)).await;
    let (group, stage, empty, item) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    run(
        &mut tx,
        &node_sql(&p, group, revision, "group", None, Some(p.group), p.editor),
    )
    .await;
    run(
        &mut tx,
        &node_sql(&p, stage, revision, "stage", Some(group), None, p.editor),
    )
    .await;
    run(
        &mut tx,
        &node_sql(&p, empty, revision, "stage", Some(group), None, p.editor)
            .replace(",1,NULL,", ",2,NULL,"),
    )
    .await;
    run(
        &mut tx,
        &item_row_sql(&p, item, revision, stage, "1.11", p.editor),
    )
    .await;
    run(&mut tx, &format!("UPDATE canteiro.budget_nodes SET removed_at=clock_timestamp(),removed_by='{}' WHERE tenant_id='{t}' AND id='{empty}'", p.editor)).await;
    let operation = Uuid::new_v4();
    run(&mut tx, &format!("INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{operation}','{revision}','add_item','Inclusão fictícia','{}',1,2,'[]'::jsonb)", p.editor)).await;
    // Operação já desfeita não é desfeita de novo (`undone_by` aponta a operação inversa).
    let (inverse, again) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, from) in [(inverse, 2), (again, 3)] {
        run(&mut tx, &format!("INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{id}','{revision}','undo','Desfazer fictício','{}',{from},{},'[]'::jsonb)", p.editor, from + 1)).await;
    }
    run(&mut tx, &format!("UPDATE canteiro.budget_operations SET undone_by='{inverse}' WHERE tenant_id='{t}' AND id='{operation}'")).await;
    for (sql, message) in [
        (
            node_sql(
                &p,
                Uuid::new_v4(),
                revision,
                "stage",
                Some(group),
                None,
                p.owner,
            ),
            "42501: Nível incluído ativo, em nome de quem inclui.",
        ),
        (
            node_sql(
                &p,
                Uuid::new_v4(),
                revision,
                "group",
                None,
                Some(Uuid::new_v4()),
                p.editor,
            ),
            "23514: O grupo exige um grupo de serviço ativo.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_nodes SET removed_at=clock_timestamp()+interval '1 second',removed_by='{}' WHERE tenant_id='{t}' AND id='{empty}'",
                p.editor
            ),
            "23514: Tipo, grupo de serviço e autoria do nível não mudam.",
        ),
        (
            item_row_sql(&p, Uuid::new_v4(), revision, stage, "1.11", p.owner),
            "42501: Serviço incluído ativo, em nome de quem inclui.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_items SET removed_at=clock_timestamp(),removed_by='{}' WHERE tenant_id='{t}' AND id='{item}'",
                p.owner
            ),
            "42501: A exclusão registra quem excluiu.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_items SET node_id='{empty}' WHERE tenant_id='{t}' AND id='{item}'"
            ),
            "23514: O serviço fica em grupo, etapa ou subetapa ativo da mesma revisão.",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{}','{revision}','add_item','Inclusão fictícia','{}',1,2,'[]'::jsonb)",
                Uuid::new_v4(),
                p.owner
            ),
            "42501: Operação registrada em nome de quem a fez.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_operations SET undone_by='{again}' WHERE tenant_id='{t}' AND id='{operation}'"
            ),
            "23514: Operação desfeita uma vez, por quem a fez; o registro não muda.",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,updated_by) VALUES('{t}','{revision}','2027-01-01',90,'{}')",
                p.owner
            ),
            "42501: O cronograma registra quem o gravou.",
        ),
        (
            format!(
                "UPDATE canteiro.budgets SET technical_professional_id='{}',version=version+1,updated_by='{}' WHERE tenant_id='{t}' AND id='{}'",
                Uuid::new_v4(),
                p.editor,
                p.budget
            ),
            "23514: O responsável técnico é um profissional ativo da empresa.",
        ),
        (
            revision_sql(&p, Uuid::new_v4(), p.budget, variation, 2, p.owner),
            "42501: Revisão incluída pelo administrador ou por gestor com vínculo de edição.",
        ),
        (
            // Cópia que aponta para um serviço existente, mas de outra revisão.
            origin_item_sql(
                &p,
                Uuid::new_v4(),
                revision,
                stage,
                "SRV-1",
                "3.333333",
                "0.335",
                "1.11",
                &format!("'copy',NULL,'{item}','{}'", Uuid::new_v4()),
                p.editor,
            ),
            "23514: A cópia aponta para o serviço da revisão de origem.",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{sql}");
    }
    tx.commit().await.unwrap();
    // Regras atrás do privilégio de coluna: o papel de execução nem pode gravar essas
    // colunas (42501, conferido acima e nos outros testes). O dono das tabelas, com a
    // pessoa e a empresa da transação definidas, mostra que o gatilho também recusa.
    for (sql, message) in [
        (
            format!(
                "UPDATE canteiro.budget_items SET revision_id='{}' WHERE tenant_id='{t}' AND id='{item}'",
                Uuid::new_v4()
            ),
            "23514: A linha não muda de revisão.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_items SET code='SRV-9' WHERE tenant_id='{t}' AND id='{item}'"
            ),
            "23514: Código, unidade, origem e autoria do serviço não mudam.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_items SET origin_unit_price=1 WHERE tenant_id='{t}' AND id='{item}'"
            ),
            "23514: O preço de referência da linha não muda.",
        ),
        (
            format!(
                "UPDATE canteiro.budgets SET contract_scope_id='{}' WHERE tenant_id='{t}' AND id='{}'",
                p.work, p.budget
            ),
            "23514: Referência, contrato e autoria do orçamento não mudam.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_revisions SET contract_linked=true WHERE tenant_id='{t}' AND id='{revision}'"
            ),
            "23514: Sequência, origem, autoria e vínculo de contrato da revisão não mudam.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_revisions SET state='approved' WHERE tenant_id='{t}' AND id='{revision}'"
            ),
            "42501: A situação da revisão muda só com o ato registrado de quem age, na versão atual, sem mudar a planilha junto.",
        ),
    ] {
        assert_eq!(
            owner_refusal(&fixture, t, p.editor, &sql).await,
            expect(message),
            "{sql}"
        );
    }
    fixture.cleanup().await;
}

/// Executa como dono das tabelas, com a pessoa e a empresa da transação, e desfaz.
async fn owner_refusal(fixture: &Fixture, tenant: Uuid, actor: Uuid, sql: &str) -> Option<String> {
    let mut tx = fixture.admin.begin().await.unwrap();
    sqlx::query(
        "SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id',$2,true)",
    )
    .bind(tenant.to_string())
    .bind(actor.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx)
        .await;
    tx.rollback().await.unwrap();
    result.err().map(|e| match e.as_database_error() {
        Some(d) => format!("{}: {}", d.code().unwrap_or_default(), d.message()),
        None => e.to_string(),
    })
}

#[allow(clippy::too_many_arguments)]
fn origin_item_sql(
    p: &Plant,
    id: Uuid,
    revision: Uuid,
    node: Uuid,
    code: &str,
    quantity: &str,
    price: &str,
    total: &str,
    origin: &str,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,origin_edition_id,origin_item_id,origin_revision_id,created_by) VALUES('{}','{id}','{revision}','{node}',9,'{code}','Serviço fictício de origem','kg',{quantity},{price},{total},{origin},'{by}')",
        p.tenant
    )
}

/// Revisão independente da issue 18, também por SQL direto do papel de execução: serviço
/// só em etapa ou subetapa (I3); linha do catálogo com o preço da edição e cópia com os
/// valores da origem, guardando o preço de referência imutável (I2); reserva de edição
/// que nunca vence mais de 300 s adiante, não começa no futuro, não é alterada por outra
/// pessoa e só é apagada pelo administrador de quem deixou de ser gestor (M1).
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn budget_review_fixes_hold_in_the_database_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento E").await;
    let t = p.tenant;
    // Catálogo da mesma empresa com uma edição disponibilizada.
    let prep = member(&fixture, t, "prepara").await;
    let rev = member(&fixture, t, "revisa").await;
    for (user, cap) in [
        (prep, "catalog_manage"),
        (rev, "catalog_review"),
        (p.editor, "catalog_view"),
    ] {
        allow(&store, t, p.owner, user, cap).await;
    }
    let catalog = Uuid::new_v4();
    let mut tx = scoped(&store, t, prep).await;
    run(&mut tx, &catalog_sql(t, catalog, "Base fictícia E", prep)).await;
    tx.commit().await.unwrap();
    let shop = Shop {
        tenant: t,
        owner: p.owner,
        prep,
        rev,
        viewer: p.viewer,
        catalog,
    };
    let (edition, import) = prepared(
        &store,
        &shop,
        prep,
        "2026-01-01",
        &[("CIM-001", "material", "kg", "12.345678")],
    )
    .await;
    let mut tx = scoped(&store, t, rev).await;
    run(&mut tx, &publish_sql(t, edition, import, rev)).await;
    run(&mut tx, &imported_sql(t, import)).await;
    tx.commit().await.unwrap();
    let (_, revision) = created(&fixture, &store, &p).await;
    let editor_session = session(&fixture, p.editor).await;
    let (group, stage) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    run(&mut tx, &advance_sql(&p, revision, p.editor)).await;
    run(
        &mut tx,
        &node_sql(&p, group, revision, "group", None, Some(p.group), p.editor),
    )
    .await;
    run(
        &mut tx,
        &node_sql(&p, stage, revision, "stage", Some(group), None, p.editor),
    )
    .await;
    // I3: serviço direto no grupo é recusado; na etapa, aceito.
    assert_eq!(
        attempt(
            &mut tx,
            &item_row_sql(&p, Uuid::new_v4(), revision, group, "1.11", p.editor)
        )
        .await
        .as_deref(),
        Some("23514"),
        "serviço direto no grupo"
    );
    let manual = Uuid::new_v4();
    run(
        &mut tx,
        &item_row_sql(&p, manual, revision, stage, "1.11", p.editor),
    )
    .await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_items SET node_id='{group}' WHERE tenant_id='{t}' AND id='{manual}'")).await.as_deref(),
        Some("23514"),
        "mover serviço para o grupo"
    );
    // I2: linha do catálogo só com o código e o preço da edição.
    let from_edition = format!("'catalog','{edition}',NULL,NULL");
    for (code, price, total, why) in [
        ("CIM-001", "20", "40", "preço diferente do da edição"),
        ("CIM-999", "12.345678", "24.69", "código fora da edição"),
    ] {
        assert_eq!(
            attempt(
                &mut tx,
                &origin_item_sql(
                    &p,
                    Uuid::new_v4(),
                    revision,
                    stage,
                    code,
                    "2",
                    price,
                    total,
                    &from_edition,
                    p.editor
                )
            )
            .await
            .as_deref(),
            Some("23514"),
            "{why}"
        );
    }
    let line = Uuid::new_v4();
    run(
        &mut tx,
        &origin_item_sql(
            &p,
            line,
            revision,
            stage,
            "CIM-001",
            "2",
            "12.345678",
            "24.69",
            &from_edition,
            p.editor,
        ),
    )
    .await;
    // O preço pode ser alterado depois; a referência guardada não muda.
    run(&mut tx, &format!("UPDATE canteiro.budget_items SET unit_price=20,line_total=40 WHERE tenant_id='{t}' AND id='{line}'")).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.budget_items SET origin_unit_price=20 WHERE tenant_id='{t}' AND id='{line}'")).await.as_deref(),
        Some("42501"),
        "referência sem permissão de coluna"
    );
    let reference: String =
        sqlx::query_scalar("SELECT origin_unit_price::text FROM canteiro.budget_items WHERE id=$1")
            .bind(line)
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
    assert_eq!(reference, "12.345678");
    // Cópia só com código, unidade, quantidade e preço atuais da origem.
    let from_line = format!("'copy',NULL,'{line}','{revision}'");
    for (quantity, price, total, why) in [
        (
            "2",
            "12.345678",
            "24.69",
            "preço de referência em vez do atual",
        ),
        ("3", "20", "60", "quantidade diferente"),
    ] {
        assert_eq!(
            attempt(
                &mut tx,
                &origin_item_sql(
                    &p,
                    Uuid::new_v4(),
                    revision,
                    stage,
                    "CIM-001",
                    quantity,
                    price,
                    total,
                    &from_line,
                    p.editor
                )
            )
            .await
            .as_deref(),
            Some("23514"),
            "{why}"
        );
    }
    let copy = Uuid::new_v4();
    run(
        &mut tx,
        &origin_item_sql(
            &p, copy, revision, stage, "CIM-001", "2", "20", "40", &from_line, p.editor,
        ),
    )
    .await;
    let reference: String =
        sqlx::query_scalar("SELECT origin_unit_price::text FROM canteiro.budget_items WHERE id=$1")
            .bind(copy)
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
    assert_eq!(reference, "20");
    // Linha digitada não tem referência, mesmo que quem inclui a informe.
    let typed = Uuid::new_v4();
    run(&mut tx, &format!("INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,origin_unit_price,created_by) VALUES('{t}','{typed}','{revision}','{stage}',7,'SRV-7','Serviço fictício digitado','m²',1,5,5,'manual',99,'{}')", p.editor)).await;
    let typed_reference: Option<String> =
        sqlx::query_scalar("SELECT origin_unit_price::text FROM canteiro.budget_items WHERE id=$1")
            .bind(typed)
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
    assert_eq!(typed_reference, None);
    tx.commit().await.unwrap();
    // M1: quem tem a reserva não a prorroga além de 300 s nem a renova no futuro.
    let lease = |set: &str| {
        format!(
            "UPDATE canteiro.edit_allocations SET {set} WHERE tenant_id='{t}' AND entity_type='budget_revision' AND entity_id='{revision}'"
        )
    };
    let mut tx = scoped(&store, t, p.editor).await;
    for (set, why) in [
        (
            "renewed_at=clock_timestamp(),expires_at=clock_timestamp()+interval '20 minutes'",
            "prorrogar por 20 minutos",
        ),
        (
            "renewed_at='2099-01-01',expires_at='2099-01-01 00:04'",
            "renovar no futuro",
        ),
        ("acquired_at='2099-01-01'", "reserva iniciada no futuro"),
    ] {
        assert_eq!(
            attempt(&mut tx, &lease(set)).await.as_deref(),
            Some("23514"),
            "{why}"
        );
    }
    run(
        &mut tx,
        &lease("renewed_at=clock_timestamp(),expires_at=clock_timestamp()+interval '299 seconds'"),
    )
    .await;
    tx.commit().await.unwrap();
    // A reserva não muda de objeto.
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        refusal(&mut tx, &lease("entity_type='history_record'"))
            .await
            .as_deref(),
        Some("42501: A reserva de edição não muda de objeto.")
    );
    drop(tx);
    // Outra pessoa não altera a reserva vigente, nem sem trocar quem a tem.
    let mut tx = scoped(&store, t, p.viewer).await;
    assert_eq!(
        refusal(
            &mut tx,
            &lease("expires_at=clock_timestamp()+interval '1 second'")
        )
        .await
        .as_deref(),
        Some("42501: A reserva de edição vigente de outra pessoa não é tomada antes de vencer."),
        "encurtar a reserva de outra pessoa"
    );
    drop(tx);
    // O administrador não apaga a reserva vigente de gestor ativo.
    let remove = format!(
        "DELETE FROM canteiro.edit_allocations WHERE tenant_id='{t}' AND entity_type='budget_revision' AND entity_id='{revision}'"
    );
    let mut tx = scoped(&store, t, p.owner).await;
    assert_eq!(
        attempt(&mut tx, &remove).await.as_deref(),
        Some("42501"),
        "apagar reserva de gestor ativo"
    );
    drop(tx);
    // Ao inativar o gestor, na mesma transação, apaga.
    let mut tx = scoped(&store, t, p.owner).await;
    run(&mut tx, &format!("UPDATE canteiro.budget_managers SET inactivated_by='{}',inactivated_at=clock_timestamp(),reason='Troca de equipe fictícia' WHERE tenant_id='{t}' AND budget_id='{}' AND user_id='{}' AND inactivated_at IS NULL", p.owner, p.budget, p.editor)).await;
    run(&mut tx, &remove).await;
    tx.commit().await.unwrap();
    // Reserva nova também não vence mais de 300 s adiante.
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(
            &mut tx,
            &lease_sql(&p, revision, p.editor, editor_session)
                .replace("interval '5 minutes'", "interval '20 minutes'")
        )
        .await
        .as_deref(),
        Some("23514"),
        "reserva nova de 20 minutos"
    );
    drop(tx);
    fixture.cleanup().await;
}

#[path = "budget_sheets_database_tests.rs"]
mod sheets;

#[path = "budget_revisions_database_tests.rs"]
mod revisions;

#[path = "budget_reviews_database_tests.rs"]
mod reviews;
