//! Projetos com papel SQL real (issue 13): isolamento por empresa, referência de projeto
//! só com cadastro, Gerir projeto só em projeto, revisão aprovada imutável, aprovação
//! completa e por quem não editou, decisão de aceite segregada e permanente, e colunas de
//! identidade sem permissão de alteração para o servidor.
use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    portfolio::Saved,
    projects::{ProjectFields, StoredMilestone, StoredRevisionDeliverable},
};

async fn person(fixture: &Fixture, tenant: Option<Uuid>, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid"))
        .execute(&fixture.admin).await.unwrap();
    if let Some(tenant) = tenant {
        sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'member')")
            .bind(tenant).bind(id).execute(&fixture.admin).await.unwrap();
    }
    id
}

async fn company(fixture: &Fixture, label: &str) -> (Uuid, Uuid, Uuid) {
    let owner = person(fixture, None, label).await;
    let tenant = Uuid::new_v4();
    let work = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by) VALUES($1,$2,$3)")
        .bind(tenant)
        .bind(format!("Empresa fictícia {label}"))
        .bind(owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator')")
        .bind(tenant).bind(owner).execute(&fixture.admin).await.unwrap();
    sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work',$3,$4)")
        .bind(tenant).bind(work).bind(format!("Obra {label}")).bind(owner)
        .execute(&fixture.admin).await.unwrap();
    (tenant, owner, work)
}

async fn grant(
    fixture: &Fixture,
    tenant: Uuid,
    scope: Uuid,
    user: Uuid,
    role: &str,
    actions: &[&str],
    by: Uuid,
) -> Result<Uuid, String> {
    let id = Uuid::new_v4();
    let actions: Vec<String> = actions.iter().map(|a| (*a).to_owned()).collect();
    sqlx::query("INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by,reason) VALUES($1,$2,$3,$4,$5,$6,0,'2000-01-01T00:00:00Z',$7,'')")
        .bind(tenant).bind(id).bind(scope).bind(user).bind(role).bind(&actions).bind(by)
        .execute(&fixture.admin).await.map(|_| id).map_err(|e| sql_state(&e))
}

async fn scoped(store: &AuthStore, tenant: Uuid, user: Uuid) -> AuthTransaction {
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(user).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx
}

/// Tenta a instrução e as verificações adiadas, sem deixar efeito na transação.
async fn attempt(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT project_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "{sql}; SET CONSTRAINTS ALL IMMEDIATE"
    )))
    .execute(&mut *tx.tx)
    .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT project_attempt; SET CONSTRAINTS ALL DEFERRED")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| sql_state(&e))
}

fn fields(code: &str, responsible: Option<Uuid>) -> ProjectFields {
    ProjectFields {
        code: code.into(),
        discipline: "architecture".into(),
        objective: "Objetivo fictício".into(),
        responsible_member_id: responsible,
        ..ProjectFields::default()
    }
}

fn line(code: &str, responsible: Option<Uuid>, criteria: &[&str]) -> StoredRevisionDeliverable {
    StoredRevisionDeliverable {
        code: code.into(),
        title: format!("Entrega {code}"),
        description: String::new(),
        discipline: None,
        responsible_member_id: responsible,
        responsible_professional_id: None,
        due_date: Some("2030-01-10".into()),
        milestone_code: None,
        criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn project_rows_are_isolated_complete_segregated_and_permanent() {
    let fixture = Fixture::ready().await;
    let (ta, oa, wa) = company(&fixture, "Alfa").await;
    let (tb, ob, _) = company(&fixture, "Beta").await;
    let editor = person(&fixture, Some(ta), "editor").await;
    let approver = person(&fixture, Some(ta), "aprovador").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let project = Uuid::new_v4();

    // Referência de projeto e cadastro nascem juntos; mesmo código em outra empresa.
    let mut tx = scoped(&store, ta, oa).await;
    tx.access_create_scope(ta, project, "project", "Projeto Alfa", None, oa)
        .await
        .unwrap();
    assert_eq!(
        tx.project_insert(ta, project, &fields("PRJ-1", Some(editor)), oa)
            .await
            .unwrap(),
        Saved::Done
    );
    // Projeto com obra mãe, projeto sem cadastro e cadastro sobre obra: recusados.
    let loose = Uuid::new_v4();
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES('{ta}','{loose}','project','Solto','{wa}','{oa}')")).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES('{ta}','{loose}','project','Solto','{oa}')")).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.projects(tenant_id,id,code,discipline,objective,created_by,updated_by) VALUES('{ta}','{wa}','PRJ-2','architecture','Obj','{oa}','{oa}')")).await.as_deref(),
        Some("23514")
    );
    // Código repetido na mesma empresa.
    let second = Uuid::new_v4();
    tx.access_create_scope(ta, second, "project", "Projeto Dois", None, oa)
        .await
        .unwrap();
    assert_eq!(
        tx.project_insert(ta, second, &fields("PRJ-1", None), oa)
            .await
            .unwrap(),
        Saved::Duplicate
    );
    drop(tx);
    let mut tx = scoped(&store, ta, oa).await;
    tx.access_create_scope(ta, project, "project", "Projeto Alfa", None, oa)
        .await
        .unwrap();
    tx.project_insert(ta, project, &fields("PRJ-1", Some(editor)), oa)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let other = Uuid::new_v4();
    let mut tx = scoped(&store, tb, ob).await;
    tx.access_create_scope(tb, other, "project", "Projeto Beta", None, ob)
        .await
        .unwrap();
    assert_eq!(
        tx.project_insert(tb, other, &fields("PRJ-1", None), ob)
            .await
            .unwrap(),
        Saved::Done
    );
    // A outra empresa não vê o projeto, nem pelo identificador.
    assert!(tx.projects(tb, Some(project)).await.unwrap().is_empty());
    assert!(tx.projects(ta, None).await.unwrap().is_empty());
    tx.commit().await.unwrap();

    // Gerir projeto: só em projeto e só para gestor ou responsável técnico.
    assert_eq!(
        grant(
            &fixture,
            ta,
            wa,
            editor,
            "manager",
            &["view", "manage_project"],
            oa
        )
        .await,
        Err("23514".into())
    );
    assert_eq!(
        grant(
            &fixture,
            ta,
            project,
            editor,
            "viewer",
            &["view", "manage_project"],
            oa
        )
        .await,
        Err("23514".into())
    );
    grant(
        &fixture,
        ta,
        project,
        editor,
        "manager",
        &["view", "manage_project"],
        oa,
    )
    .await
    .unwrap();
    let approval = grant(
        &fixture,
        ta,
        project,
        approver,
        "approver",
        &["view", "approve_change"],
        oa,
    )
    .await
    .unwrap();
    let editor_approval = grant(
        &fixture,
        ta,
        project,
        editor,
        "approver",
        &["view", "approve_change"],
        oa,
    )
    .await
    .unwrap();

    // Rascunho editado por quem gere; aprovação incompleta é recusada no fim da transação.
    let mut tx = scoped(&store, ta, editor).await;
    tx.project_revision_open(ta, project, 1, None, editor)
        .await
        .unwrap();
    assert!(
        tx.project_revision_save(ta, project, 1, 1, ("Escopo fictício", "", ""), editor)
            .await
            .unwrap()
    );
    tx.project_revision_replace(ta, project, 1, &[], &[line("E-01", None, &[])], editor)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    // Segundo rascunho aberto no mesmo projeto: duplicidade.
    let mut tx = scoped(&store, ta, editor).await;
    assert_eq!(
        tx.project_revision_open(ta, project, 2, None, editor)
            .await
            .unwrap(),
        Saved::Duplicate
    );
    drop(tx);
    let mut tx = scoped(&store, ta, approver).await;
    // Sem responsável e sem critério: a aprovação não fecha.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.project_scope_revisions SET status='approved',approved_by='{approver}',approved_at=now(),approval_grant_id='{approval}',approval_grant_version=1,updated_by='{approver}',version=version+1 WHERE tenant_id='{ta}' AND project_id='{project}' AND number=1")).await.as_deref(),
        Some("23514")
    );
    drop(tx);
    let mut tx = scoped(&store, ta, editor).await;
    tx.project_revision_replace(
        ta,
        project,
        1,
        &[StoredMilestone {
            code: "M-1".into(),
            name: "Marco fictício".into(),
            target_date: "2030-02-01".into(),
        }],
        &[line("E-01", Some(editor), &["Critério fictício"])],
        editor,
    )
    .await
    .unwrap();
    // Quem editou não aprova, mesmo tendo vínculo de aprovador.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.project_scope_revisions SET status='approved',approved_by='{editor}',approved_at=now(),approval_grant_id='{editor_approval}',approval_grant_version=1,updated_by='{editor}',version=version+1 WHERE tenant_id='{ta}' AND project_id='{project}' AND number=1")).await.as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, ta, approver).await;
    let version = tx.project_revisions(ta, project).await.unwrap()[0].version;
    assert!(
        tx.project_revision_approve(ta, project, 1, version, (approval, 1), approver)
            .await
            .unwrap()
    );
    tx.project_deliverable_insert(ta, project, "E-01", 1, approver)
        .await
        .unwrap();
    let p = tx.project_lock(ta, project).await.unwrap().unwrap();
    assert!(
        tx.project_advance(
            ta,
            project,
            p.version,
            Some("executing"),
            Some(1),
            None,
            approver
        )
        .await
        .unwrap()
    );
    tx.commit().await.unwrap();

    // Revisão aprovada: conteúdo, textos e linhas não mudam; nada é excluído.
    let mut tx = scoped(&store, ta, editor).await;
    for sql in [
        format!(
            "UPDATE canteiro.project_scope_revisions SET scope_text='outro',updated_by='{editor}',version=version+1 WHERE tenant_id='{ta}' AND project_id='{project}' AND number=1"
        ),
        format!(
            "INSERT INTO canteiro.project_milestones(tenant_id,project_id,revision,code,position,name,target_date,created_by) VALUES('{ta}','{project}',1,'M-2',2,'Outro marco','2030-03-01','{editor}')"
        ),
        format!(
            "DELETE FROM canteiro.project_revision_criteria WHERE tenant_id='{ta}' AND project_id='{project}' AND revision=1"
        ),
        format!(
            "DELETE FROM canteiro.project_revision_deliverables WHERE tenant_id='{ta}' AND project_id='{project}' AND revision=1"
        ),
        format!(
            "UPDATE canteiro.project_revision_deliverables SET title='Outro' WHERE tenant_id='{ta}' AND project_id='{project}'"
        ),
        format!(
            "DELETE FROM canteiro.project_scope_revisions WHERE tenant_id='{ta}' AND project_id='{project}'"
        ),
        format!("DELETE FROM canteiro.projects WHERE tenant_id='{ta}' AND id='{project}'"),
        format!(
            "UPDATE canteiro.projects SET code='PRJ-9',updated_by='{editor}',version=version+1 WHERE tenant_id='{ta}' AND id='{project}'"
        ),
        format!(
            "UPDATE canteiro.projects SET contract_id='{wa}',updated_by='{editor}',version=version+1 WHERE tenant_id='{ta}' AND id='{project}'"
        ),
        format!(
            "UPDATE canteiro.projects SET status='drafting',updated_by='{editor}',version=version+1 WHERE tenant_id='{ta}' AND id='{project}'"
        ),
    ] {
        assert!(attempt(&mut tx, &sql).await.is_some(), "{sql}");
    }
    // Entrega registrada pelo responsável; a decisão dele mesmo é recusada.
    let deliverable = tx.project_deliverables(ta, project).await.unwrap()[0].clone();
    assert!(
        tx.project_deliverable_set(ta, deliverable.id, deliverable.version, "delivered", editor)
            .await
            .unwrap()
    );
    // Entregue não volta a planejada.
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.project_deliverables SET status='planned',delivered_by=NULL,delivered_at=NULL,updated_by='{editor}',version=version+1 WHERE tenant_id='{ta}' AND id='{}'", deliverable.id)).await.is_some());
    tx.commit().await.unwrap();
    let decision = |by: Uuid| {
        format!(
            "INSERT INTO canteiro.project_deliverable_decisions(tenant_id,id,project_id,deliverable_id,revision,decision,responsible_member_id,criteria,grant_id,grant_version,deliverable_version,created_by) VALUES('{ta}','{}','{project}','{}',1,'accepted','{editor}','[{{\"texto\":\"Critério fictício\",\"atendido\":true}}]','{approval}',1,2,'{by}')",
            Uuid::new_v4(),
            deliverable.id
        )
    };
    let mut tx = scoped(&store, ta, editor).await;
    assert_eq!(
        attempt(&mut tx, &decision(editor)).await.as_deref(),
        Some("23514")
    );
    drop(tx);
    // O aceite usa um vínculo com Dar aceite técnico (correção I-3 da revisão 013).
    let accept = grant(
        &fixture,
        ta,
        project,
        approver,
        "technical_responsible",
        &["view", "technical_accept"],
        oa,
    )
    .await
    .unwrap();
    let decision =
        |by: Uuid| decision(by).replace(&format!("'{approval}'"), &format!("'{accept}'"));
    let mut tx = scoped(&store, ta, approver).await;
    // Responsável diferente da revisão vigente: recusado.
    assert_eq!(
        attempt(
            &mut tx,
            &decision(approver).replace(
                &format!("'accepted','{editor}'"),
                &format!("'accepted','{approver}'")
            )
        )
        .await
        .as_deref(),
        Some("23514")
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(decision(approver)))
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Segundo aceite da mesma entrega: duplicidade.
    assert_eq!(
        attempt(&mut tx, &decision(approver)).await.as_deref(),
        Some("23505")
    );
    assert!(
        tx.project_deliverable_set(ta, deliverable.id, 2, "accepted", approver)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, ta, approver).await;
    for sql in [
        "UPDATE canteiro.project_deliverable_decisions SET note='alterada'".to_owned(),
        "DELETE FROM canteiro.project_deliverable_decisions".to_owned(),
        "DELETE FROM canteiro.project_decisions".to_owned(),
    ] {
        assert!(attempt(&mut tx, &sql).await.is_some(), "{sql}");
    }
    drop(tx);
}

/// Insere um vínculo delegado a partir de outro, com o mesmo papel.
async fn delegated(
    fixture: &Fixture,
    tenant: Uuid,
    source: Uuid,
    user: Uuid,
    actions: &[&str],
    by: Uuid,
) -> Uuid {
    let id = Uuid::new_v4();
    let actions: Vec<String> = actions.iter().map(|a| (*a).to_owned()).collect();
    sqlx::query("INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,valid_until,source_grant_id,created_by,reason) SELECT tenant_id,$2,scope_id,$3,role,$4,0,valid_from,'2099-01-01T00:00:00Z',id,$5,'Ausência fictícia do titular' FROM canteiro.access_grants WHERE tenant_id=$1 AND id=$6")
        .bind(tenant).bind(id).bind(user).bind(&actions).bind(by).bind(source)
        .execute(&fixture.admin).await.unwrap();
    id
}

/// Correção I-3 da revisão 013: instruções diretas do papel de execução não contornam
/// editores, segregação por delegação, vínculo da decisão, registro da entrega, aceite
/// sem decisão nem revisão vigente arbitrária.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn direct_sql_cannot_bypass_editors_delegation_delivery_or_current_revision() {
    let fixture = Fixture::ready().await;
    let (ta, oa, _) = company(&fixture, "Gama").await;
    let g = person(&fixture, Some(ta), "titular").await;
    let d = person(&fixture, Some(ta), "delegado").await;
    let r = person(&fixture, Some(ta), "aprovador").await;
    let t = person(&fixture, Some(ta), "tecnico").await;
    let x = person(&fixture, Some(ta), "substituto").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let project = Uuid::new_v4();
    let mut tx = scoped(&store, ta, oa).await;
    tx.access_create_scope(ta, project, "project", "Projeto Gama", None, oa)
        .await
        .unwrap();
    tx.project_insert(ta, project, &fields("PRJ-G", None), oa)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let gm = grant(
        &fixture,
        ta,
        project,
        g,
        "manager",
        &["view", "manage_project"],
        oa,
    )
    .await
    .unwrap();
    let ga = grant(
        &fixture,
        ta,
        project,
        g,
        "approver",
        &["view", "approve_change"],
        oa,
    )
    .await
    .unwrap();
    let ra = grant(
        &fixture,
        ta,
        project,
        r,
        "approver",
        &["view", "approve_change"],
        oa,
    )
    .await
    .unwrap();
    let rv = grant(&fixture, ta, project, r, "viewer", &["view"], oa)
        .await
        .unwrap();
    let rt = grant(
        &fixture,
        ta,
        project,
        r,
        "technical_responsible",
        &["view", "technical_accept"],
        oa,
    )
    .await
    .unwrap();
    let tt = grant(
        &fixture,
        ta,
        project,
        t,
        "technical_responsible",
        &["view", "record_execution", "technical_accept"],
        oa,
    )
    .await
    .unwrap();
    // g delega Gerir projeto a d; t delega Dar aceite técnico a x.
    delegated(&fixture, ta, gm, d, &["view", "manage_project"], g).await;
    let xt = delegated(&fixture, ta, tt, x, &["view", "technical_accept"], t).await;

    // d edita o rascunho.
    let mut tx = scoped(&store, ta, d).await;
    tx.project_revision_open(ta, project, 1, None, d)
        .await
        .unwrap();
    assert!(
        tx.project_revision_save(ta, project, 1, 1, ("Escopo fictício", "", ""), d)
            .await
            .unwrap()
    );
    tx.project_revision_replace(
        ta,
        project,
        1,
        &[],
        &[line("E-01", Some(t), &["Critério"])],
        d,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let revision = |sql: &str| {
        format!(
            "UPDATE canteiro.project_scope_revisions SET {sql},version=version+1 WHERE tenant_id='{ta}' AND project_id='{project}' AND number=1"
        )
    };
    // Editores não são apagados nem trocados.
    let mut tx = scoped(&store, ta, d).await;
    assert_eq!(
        attempt(
            &mut tx,
            &revision(&format!("editors='{{}}',updated_by='{d}'"))
        )
        .await
        .as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &revision(&format!("editors=ARRAY['{r}']::uuid[],updated_by='{d}'"))
        )
        .await
        .as_deref(),
        Some("42501")
    );
    drop(tx);
    // Quem não editou não inclui nem exclui linhas do rascunho; revisão não nasce aprovada.
    let mut tx = scoped(&store, ta, r).await;
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.project_milestones(tenant_id,project_id,revision,code,position,name,target_date,created_by) VALUES('{ta}','{project}',1,'M-9',9,'Marco alheio','2030-03-01','{r}')")).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(&mut tx, &format!("DELETE FROM canteiro.project_revision_criteria WHERE tenant_id='{ta}' AND project_id='{project}' AND revision=1")).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.project_scope_revisions(tenant_id,project_id,number,id,status,scope_text,created_by,updated_by,approved_by,approved_at,approval_grant_id,approval_grant_version) VALUES('{ta}','{project}',2,'{}','approved','Escopo direto','{r}','{r}','{g}',now(),'{ga}',1)", Uuid::new_v4())).await.as_deref(),
        Some("42501")
    );
    drop(tx);
    let approve = |who: Uuid, grant: Uuid, version: i64| {
        revision(&format!(
            "status='approved',approved_by='{who}',approved_at=now(),approval_grant_id='{grant}',approval_grant_version={version},updated_by='{who}'"
        ))
    };
    // g delegou Gerir projeto a quem editou: não aprova, mesmo com vínculo de aprovador.
    let mut tx = scoped(&store, ta, g).await;
    assert_eq!(
        attempt(&mut tx, &approve(g, ga, 1)).await.as_deref(),
        Some("23514")
    );
    drop(tx);
    // Vínculo sem Aprovar alteração, de outra pessoa ou em versão antiga: recusado.
    let mut tx = scoped(&store, ta, r).await;
    assert_eq!(
        attempt(&mut tx, &approve(r, rv, 1)).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &approve(r, ga, 1)).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &approve(r, ra, 2)).await.as_deref(),
        Some("23514")
    );
    let version = tx.project_revisions(ta, project).await.unwrap()[0].version;
    assert!(
        tx.project_revision_approve(ta, project, 1, version, (ra, 1), r)
            .await
            .unwrap()
    );
    tx.project_deliverable_insert(ta, project, "E-01", 1, r)
        .await
        .unwrap();
    let p = tx.project_lock(ta, project).await.unwrap().unwrap();
    // Revisão aprovada sem o projeto apontar para ela não fecha.
    assert!(attempt(&mut tx, "SELECT 1").await.is_some());
    assert!(
        tx.project_advance(ta, project, p.version, Some("executing"), Some(1), None, r)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    // Revisão vigente apontada para revisão inexistente ou não aprovada: recusada.
    let mut tx = scoped(&store, ta, r).await;
    let sql = format!(
        "UPDATE canteiro.projects SET current_revision=2,updated_by='{r}',version=version+1 WHERE tenant_id='{ta}' AND id='{project}'"
    );
    assert_eq!(attempt(&mut tx, &sql).await.as_deref(), Some("23514"));
    drop(tx);

    // t registra a entrega.
    let mut tx = scoped(&store, ta, t).await;
    let e = tx.project_deliverables(ta, project).await.unwrap()[0].clone();
    assert!(
        tx.project_deliverable_set(ta, e.id, e.version, "delivered", t)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let delivered_version = e.version + 1;
    let deliverable = |sql: &str| {
        format!(
            "UPDATE canteiro.project_deliverables SET {sql},version=version+1 WHERE tenant_id='{ta}' AND id='{}'",
            e.id
        )
    };
    // Quem entregou não muda; entrega não é registrada em nome de outra pessoa.
    let mut tx = scoped(&store, ta, t).await;
    assert_eq!(
        attempt(
            &mut tx,
            &deliverable(&format!("delivered_by='{r}',updated_by='{t}'"))
        )
        .await
        .as_deref(),
        Some("42501")
    );
    drop(tx);
    let decision = |by: Uuid, grant: Uuid, kind: &str| {
        format!(
            "INSERT INTO canteiro.project_deliverable_decisions(tenant_id,id,project_id,deliverable_id,revision,decision,responsible_member_id,criteria,note,grant_id,grant_version,deliverable_version,created_by) VALUES('{ta}','{}','{project}','{}',1,'{kind}','{t}','[{{\"texto\":\"Critério\",\"atendido\":true}}]','Nota fictícia de decisão','{grant}',1,{delivered_version},'{by}')",
            Uuid::new_v4(),
            e.id
        )
    };
    // x recebeu de quem entregou o ato de aceite: não decide.
    let mut tx = scoped(&store, ta, x).await;
    assert_eq!(
        attempt(&mut tx, &decision(x, xt, "accepted"))
            .await
            .as_deref(),
        Some("23514")
    );
    drop(tx);
    let mut tx = scoped(&store, ta, r).await;
    // Aceite sem decisão; decisão com vínculo de aprovação; decisão sem mudar a situação.
    assert_eq!(
        attempt(
            &mut tx,
            &deliverable(&format!("status='accepted',updated_by='{r}'"))
        )
        .await
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &deliverable(&format!(
                "status='in_progress',delivered_by=NULL,delivered_at=NULL,updated_by='{r}'"
            ))
        )
        .await
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &decision(r, ra, "accepted"))
            .await
            .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &decision(r, rt, "accepted"))
            .await
            .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &decision(r, rt, "returned"))
            .await
            .as_deref(),
        Some("23514")
    );
    // Decisão e mudança de situação juntas: aceitas.
    sqlx::raw_sql(sqlx::AssertSqlSafe(decision(r, rt, "accepted")))
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    assert!(
        tx.project_deliverable_set(ta, e.id, delivered_version, "accepted", r)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    database.close().await;
}
