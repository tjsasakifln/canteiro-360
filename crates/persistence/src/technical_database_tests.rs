//! Obrigações técnicas com papel SQL real (issue 14): isolamento por empresa, autoria,
//! dados do registro imutáveis, documento vinculado uma vez e da mesma referência,
//! arquivo que não comprova dois números, número único, conselho coerente, consultas e
//! ligações somente de inclusão, atuação que não reabre, exigência sem origem SICOP e
//! exceção decidida por outra pessoa, fora de delegação e com vínculo conferido.
use super::documents::{accept_first, company};
use super::*;
use crate::auth::{AuthStore, AuthTransaction};

async fn member(fixture: &Fixture, tenant: Uuid, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid"))
        .execute(&fixture.admin).await.unwrap();
    sqlx::query(
        "INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'member')",
    )
    .bind(tenant)
    .bind(id)
    .execute(&fixture.admin)
    .await
    .unwrap();
    id
}

async fn professional(
    fixture: &Fixture,
    tenant: Uuid,
    council: &str,
    registration: &str,
    by: Uuid,
) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.professionals(tenant_id,id,name,search_key,council,registration,registration_uf,created_by,updated_by) VALUES($1,$2,'Profissional Fictício','profissional ficticio',$3,$4,'SC',$5,$5)")
        .bind(tenant).bind(id).bind(council).bind(registration).bind(by)
        .execute(&fixture.admin).await.unwrap();
    id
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

async fn scoped(store: &AuthStore, tenant: Uuid, user: Uuid) -> AuthTransaction {
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(user).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx
}

/// Executa a instrução e devolve o código de erro, sem deixar efeito.
async fn attempt(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT technical_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT technical_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| sql_state(&e))
}

async fn run(tx: &mut AuthTransaction, sql: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

#[allow(clippy::too_many_arguments)]
fn record_sql(
    tenant: Uuid,
    id: Uuid,
    scope: Uuid,
    kind: &str,
    number: &str,
    council: &str,
    pro: Option<Uuid>,
    doc: Option<Uuid>,
    actor: Uuid,
) -> String {
    let (council, uf, pro) = match pro {
        Some(p) => (format!("'{council}'"), "'SC'".to_owned(), format!("'{p}'")),
        None => ("NULL".into(), "NULL".into(), "NULL".into()),
    };
    let issuer = if kind == "license" {
        "'Prefeitura Fictícia'"
    } else {
        "NULL"
    };
    let doc = doc.map_or("NULL".to_owned(), |d| format!("'{d}'"));
    format!(
        "INSERT INTO canteiro.technical_records(tenant_id,id,scope_id,kind,number,number_normalized,council,council_uf,professional_id,issuer,activities,valid_from,document_version_id,ruleset_version,created_by,updated_by) VALUES('{tenant}','{id}','{scope}','{kind}','{number}','{}',{council},{uf},{pro},{issuer},ARRAY['execution'],'2026-01-01',{doc},'RT-BR-2026.12','{actor}','{actor}')",
        number.replace(['/', '-', '.'], "")
    )
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn technical_rows_are_isolated_immutable_unique_and_need_their_own_file() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Tecnica A").await;
    let b = company(&fixture, "Tecnica B").await;
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator'),($3,$4,'administrator')")
        .bind(a.tenant).bind(a.owner).bind(b.tenant).bind(b.owner).execute(&fixture.admin).await.unwrap();
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let doc = accept_first(&store, &a, 31).await;
    let same_bytes = accept_first(&store, &a, 31).await;
    let other_scope = accept_first(&store, &b, 33).await;
    let crea = professional(&fixture, a.tenant, "crea", "SC123456", a.owner).await;
    let cau = professional(&fixture, a.tenant, "cau", "A99887-7", a.owner).await;
    let (ta, sa, oa) = (a.tenant, a.scope, a.owner);

    let mut tx = scoped(&store, ta, oa).await;
    let r1 = Uuid::new_v4();
    run(
        &mut tx,
        &record_sql(
            ta,
            r1,
            sa,
            "art",
            "SC2026/0004321-1",
            "crea",
            Some(crea),
            Some(doc.version),
            oa,
        ),
    )
    .await;
    // Número repetido (mesma forma normalizada) é recusado na empresa.
    assert_eq!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "art",
                "SC20260004321-1",
                "crea",
                Some(crea),
                None,
                oa
            )
        )
        .await
        .as_deref(),
        Some("23505")
    );
    // O mesmo arquivo (mesmo conteúdo, mesmo em outro documento) não comprova outro número.
    for version in [doc.version, same_bytes.version] {
        assert_eq!(
            attempt(
                &mut tx,
                &record_sql(
                    ta,
                    Uuid::new_v4(),
                    sa,
                    "art",
                    "SC2026/0007777-2",
                    "crea",
                    Some(crea),
                    Some(version),
                    oa
                )
            )
            .await
            .as_deref(),
            Some("23514")
        );
    }
    // Documento de outra empresa ou referência não serve.
    assert!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "art",
                "SC2026/0008888-3",
                "crea",
                Some(crea),
                Some(other_scope.version),
                oa
            )
        )
        .await
        .is_some()
    );
    // ART com profissional do CAU, RRT com o do CREA, ART sem profissional.
    assert_eq!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "art",
                "SC2026/0005555-5",
                "crea",
                Some(cau),
                None,
                oa
            )
        )
        .await
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "rrt",
                "RRT-0005555",
                "cau",
                Some(crea),
                None,
                oa
            )
        )
        .await
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "art",
                "SC2026/0006666-6",
                "crea",
                None,
                None,
                oa
            )
        )
        .await
        .as_deref(),
        Some("23514")
    );
    // Autoria trocada.
    let stranger = member(&fixture, ta, "outro").await;
    assert_eq!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "license",
                "LIC-2026-0451",
                "",
                None,
                None,
                stranger
            )
        )
        .await
        .as_deref(),
        Some("42501")
    );
    let r2 = Uuid::new_v4();
    run(
        &mut tx,
        &record_sql(ta, r2, sa, "license", "LIC-2026-0451", "", None, None, oa),
    )
    .await;
    let upd = |id: Uuid, set: &str| {
        format!(
            "UPDATE canteiro.technical_records SET {set},version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{id}'"
        )
    };
    // Dados do registro não mudam; o número, o período, a atividade e o profissional ficam.
    for set in [
        "number='SC2026/0009999-9',number_normalized='SC2026000999999'",
        "valid_from='2025-01-01'",
        "activities=ARRAY['budget']",
        "professional_id=NULL",
        "scope_id=scope_id",
    ] {
        let state = attempt(&mut tx, &upd(r1, set)).await;
        assert!(state.is_some(), "{set}");
    }
    // Documento vinculado uma vez; trocar é recusado.
    assert!(
        attempt(
            &mut tx,
            &upd(r1, &format!("document_version_id='{}'", same_bytes.version))
        )
        .await
        .is_some()
    );
    // O arquivo do registro r1 não comprova a licença de outro número.
    assert_eq!(
        attempt(
            &mut tx,
            &upd(r2, &format!("document_version_id='{}'", doc.version))
        )
        .await
        .as_deref(),
        Some("23514")
    );
    // Versão que não avança, situação que volta, encerramento sem motivo.
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.technical_records SET status='ended',ended_on='2026-06-01',end_reason='Fim fictício',updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{r1}'")).await.is_some());
    assert!(
        attempt(&mut tx, &upd(r1, "status='ended',ended_on='2026-06-01'"))
            .await
            .is_some()
    );
    run(
        &mut tx,
        &upd(
            r1,
            "status='invalidated',invalidated_reason='Número digitado errado no cadastro fictício'",
        ),
    )
    .await;
    assert!(
        attempt(&mut tx, &upd(r1, "status='active',invalidated_reason=NULL"))
            .await
            .is_some()
    );
    assert!(
        attempt(
            &mut tx,
            &upd(
                r1,
                "invalidated_reason='Outro motivo qualquer para a invalidação'"
            )
        )
        .await
        .is_some()
    );
    // Invalidado libera o número para o registro correto.
    run(
        &mut tx,
        &record_sql(
            ta,
            Uuid::new_v4(),
            sa,
            "art",
            "SC2026/0004321-1",
            "crea",
            Some(crea),
            None,
            oa,
        ),
    )
    .await;
    // Nada é apagado.
    assert_eq!(
        attempt(
            &mut tx,
            &format!("DELETE FROM canteiro.technical_records WHERE tenant_id='{ta}' AND id='{r2}'")
        )
        .await
        .as_deref(),
        Some("42501")
    );
    tx.commit().await.unwrap();

    // Outra empresa não vê nem grava na empresa A.
    let mut tx = scoped(&store, b.tenant, b.owner).await;
    let seen: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.technical_records WHERE tenant_id=$1")
            .bind(ta)
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
    assert_eq!(seen, 0);
    assert_eq!(
        attempt(
            &mut tx,
            &record_sql(
                ta,
                Uuid::new_v4(),
                sa,
                "license",
                "LIC-2026-0999",
                "",
                None,
                None,
                b.owner
            )
        )
        .await
        .as_deref(),
        Some("42501")
    );
    let changed = sqlx::query("UPDATE canteiro.technical_records SET status='invalidated',invalidated_reason='Tentativa de outra empresa fictícia',version=version+1,updated_by=$2 WHERE tenant_id=$1")
        .bind(ta).bind(b.owner).execute(&mut *tx.tx).await.unwrap().rows_affected();
    assert_eq!(changed, 0);
    drop(tx);
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn checks_relations_designations_and_obligations_keep_their_history() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Tecnica C").await;
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator')")
        .bind(a.tenant).bind(a.owner).execute(&fixture.admin).await.unwrap();
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let doc = accept_first(&store, &a, 51).await;
    let crea = professional(&fixture, a.tenant, "crea", "SC765432", a.owner).await;
    let (ta, sa, oa) = (a.tenant, a.scope, a.owner);
    let mut tx = scoped(&store, ta, oa).await;
    let (old, new, lic) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    run(
        &mut tx,
        &record_sql(
            ta,
            old,
            sa,
            "art",
            "SC2026/0001111-1",
            "crea",
            Some(crea),
            None,
            oa,
        ),
    )
    .await;
    run(
        &mut tx,
        &record_sql(
            ta,
            new,
            sa,
            "art",
            "SC2026/0002222-2",
            "crea",
            Some(crea),
            None,
            oa,
        ),
    )
    .await;
    run(
        &mut tx,
        &record_sql(ta, lic, sa, "license", "LIC-2026-0777", "", None, None, oa),
    )
    .await;
    // Consulta: somente inclusão.
    run(&mut tx, &format!("INSERT INTO canteiro.technical_record_checks(tenant_id,id,record_id,checked_on,source,evidence_version_id,created_by) VALUES('{ta}','{}','{old}','2026-02-01','Consulta pública fictícia do conselho','{}','{oa}')", Uuid::new_v4(), doc.version)).await;
    for sql in [
        format!(
            "UPDATE canteiro.technical_record_checks SET source='Outra' WHERE tenant_id='{ta}'"
        ),
        format!("DELETE FROM canteiro.technical_record_checks WHERE tenant_id='{ta}'"),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    // Substituição: mesmo tipo, data dentro dos períodos, uma vez, sem volta.
    let relation = |from: Uuid, to: Uuid, kind: &str, on: &str| {
        format!(
            "INSERT INTO canteiro.technical_record_relations(tenant_id,id,scope_id,from_record,to_record,relation,effective_on,reason,created_by) VALUES('{ta}','{}','{sa}','{from}','{to}','{kind}','{on}','Troca fictícia do responsável','{oa}')",
            Uuid::new_v4()
        )
    };
    assert_eq!(
        attempt(&mut tx, &relation(lic, old, "substitutes", "2026-03-01"))
            .await
            .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &relation(new, old, "substitutes", "2025-12-01"))
            .await
            .as_deref(),
        Some("23514")
    );
    run(&mut tx, &relation(new, old, "substitutes", "2026-03-01")).await;
    assert_eq!(
        attempt(&mut tx, &relation(lic, old, "substitutes", "2026-03-01"))
            .await
            .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &relation(old, new, "substitutes", "2026-03-01"))
            .await
            .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &relation(new, old, "substitutes", "2026-04-01"))
            .await
            .as_deref(),
        Some("23505")
    );
    for sql in [
        format!(
            "UPDATE canteiro.technical_record_relations SET effective_on='2026-01-01' WHERE tenant_id='{ta}'"
        ),
        format!("DELETE FROM canteiro.technical_record_relations WHERE tenant_id='{ta}'"),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    // Atuação: nasce aberta, recebe o fim uma vez e não reabre; uma aberta por atividade.
    let designation = |id: Uuid, ends: &str| {
        format!(
            "INSERT INTO canteiro.technical_designations(tenant_id,id,scope_id,professional_id,activity,starts_on,ends_on,end_reason,created_by,updated_by) VALUES('{ta}','{id}','{sa}','{crea}','execution','2026-01-01',{ends},'{oa}','{oa}')"
        )
    };
    let d1 = Uuid::new_v4();
    assert_eq!(
        attempt(
            &mut tx,
            &designation(Uuid::new_v4(), "'2026-02-01','Fim fictício'")
        )
        .await
        .as_deref(),
        Some("23514")
    );
    run(&mut tx, &designation(d1, "NULL,NULL")).await;
    assert_eq!(
        attempt(&mut tx, &designation(Uuid::new_v4(), "NULL,NULL"))
            .await
            .as_deref(),
        Some("23505")
    );
    let end = |set: &str| {
        format!(
            "UPDATE canteiro.technical_designations SET {set},version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{d1}'"
        )
    };
    run(
        &mut tx,
        &end("ends_on='2026-03-31',end_reason='Troca fictícia'"),
    )
    .await;
    assert!(
        attempt(&mut tx, &end("ends_on=NULL,end_reason=NULL"))
            .await
            .is_some()
    );
    assert!(
        attempt(&mut tx, &end("ends_on='2026-12-31'"))
            .await
            .is_some()
    );
    // Exigência: sem origem SICOP, norma com fonte, não muda, retirada uma vez.
    let obligation = |id: Uuid, origin: &str, source: &str| {
        format!(
            "INSERT INTO canteiro.technical_obligations(tenant_id,id,scope_id,requirement,activity,gate,origin,source_code,source_location,ruleset_version,created_by,updated_by) VALUES('{ta}','{id}','{sa}','art','execution','execution_start','{origin}',{source},'art. 27','RT-BR-2026.12','{oa}','{oa}')"
        )
    };
    assert_eq!(
        attempt(
            &mut tx,
            &obligation(Uuid::new_v4(), "legal_reference", "'SIC-048'")
        )
        .await
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &obligation(Uuid::new_v4(), "legal_reference", "NULL")
        )
        .await
        .as_deref(),
        Some("23514")
    );
    let o1 = Uuid::new_v4();
    run(
        &mut tx,
        &obligation(o1, "legal_reference", "'CONFEA-1137-2023'"),
    )
    .await;
    assert_eq!(
        attempt(&mut tx, &obligation(Uuid::new_v4(), "contract", "NULL"))
            .await
            .as_deref(),
        Some("23505")
    );
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.technical_obligations SET gate='measurement',version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{o1}'")).await.is_some());
    run(&mut tx, &format!("UPDATE canteiro.technical_obligations SET active=false,retire_reason='Retirada fictícia',version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{o1}'")).await;
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.technical_obligations SET active=true,retire_reason=NULL,version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{o1}'")).await.is_some());
    for table in [
        "technical_designations",
        "technical_obligations",
        "technical_exceptions",
    ] {
        assert_eq!(
            attempt(
                &mut tx,
                &format!("DELETE FROM canteiro.{table} WHERE tenant_id='{ta}'")
            )
            .await
            .as_deref(),
            Some("42501"),
            "{table}"
        );
    }
    drop(tx);
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn exceptions_need_another_person_outside_delegation_with_a_current_grant() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Tecnica D").await;
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator')")
        .bind(a.tenant).bind(a.owner).execute(&fixture.admin).await.unwrap();
    let (ta, sa, oa) = (a.tenant, a.scope, a.owner);
    let g = member(&fixture, ta, "gestor").await;
    let d = member(&fixture, ta, "delegado").await;
    let r = member(&fixture, ta, "aprovador").await;
    let v = member(&fixture, ta, "consulta").await;
    // Atos novos só nos papéis previstos.
    assert_eq!(
        grant(
            &fixture,
            ta,
            sa,
            v,
            "viewer",
            &["view", "manage_technical"],
            oa
        )
        .await
        .err()
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        grant(
            &fixture,
            ta,
            sa,
            v,
            "manager",
            &["view", "approve_technical_exception"],
            oa
        )
        .await
        .err()
        .as_deref(),
        Some("23514")
    );
    assert_eq!(
        grant(
            &fixture,
            ta,
            sa,
            v,
            "finance",
            &["view", "manage_technical"],
            oa
        )
        .await
        .err()
        .as_deref(),
        Some("23514")
    );
    let gm = grant(
        &fixture,
        ta,
        sa,
        g,
        "technical_responsible",
        &["view", "manage_technical", "approve_technical_exception"],
        oa,
    )
    .await
    .unwrap();
    let ra = grant(
        &fixture,
        ta,
        sa,
        r,
        "approver",
        &["view", "approve_technical_exception"],
        oa,
    )
    .await
    .unwrap();
    let rv = grant(&fixture, ta, sa, r, "viewer", &["view"], oa)
        .await
        .unwrap();
    // g delega Aprovar exceção técnica a d.
    let dg = delegated(
        &fixture,
        ta,
        gm,
        d,
        &["view", "approve_technical_exception"],
        g,
    )
    .await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let o1 = Uuid::new_v4();
    let e1 = Uuid::new_v4();
    let mut tx = scoped(&store, ta, g).await;
    run(&mut tx, &format!("INSERT INTO canteiro.technical_obligations(tenant_id,id,scope_id,requirement,activity,gate,origin,source_location,ruleset_version,created_by,updated_by) VALUES('{ta}','{o1}','{sa}','art','supervision','measurement','internal_policy','Política fictícia 3.1','RT-BR-2026.12','{g}','{g}')")).await;
    let exception = |id: Uuid, version: i64, status: &str| {
        format!(
            "INSERT INTO canteiro.technical_exceptions(tenant_id,id,scope_id,obligation_id,obligation_version,basis_kind,justification,status,ruleset_version,created_by,updated_by) VALUES('{ta}','{id}','{sa}','{o1}',{version},'private_exception','A fiscalização é feita pela equipe própria do contratante, sem profissional externo designado.','{status}','RT-BR-2026.12','{g}','{g}')"
        )
    };
    assert_eq!(
        attempt(&mut tx, &exception(Uuid::new_v4(), 2, "requested"))
            .await
            .as_deref(),
        Some("23514")
    );
    assert!(
        attempt(&mut tx, &exception(Uuid::new_v4(), 1, "approved"))
            .await
            .is_some()
    );
    assert_eq!(attempt(&mut tx, &format!("INSERT INTO canteiro.technical_exceptions(tenant_id,id,scope_id,obligation_id,obligation_version,basis_kind,justification,ruleset_version,created_by,updated_by) VALUES('{ta}','{}','{sa}','{o1}',1,'legal_not_applicable','A fiscalização é feita pela equipe própria do contratante, sem profissional externo designado.','RT-BR-2026.12','{g}','{g}')", Uuid::new_v4())).await.as_deref(), Some("23514"));
    run(&mut tx, &exception(e1, 1, "requested")).await;
    assert_eq!(
        attempt(&mut tx, &exception(Uuid::new_v4(), 1, "requested"))
            .await
            .as_deref(),
        Some("23505")
    );
    // Quem pediu não decide, nem com o próprio vínculo.
    let decide = |by: Uuid, grant: Uuid| {
        format!(
            "UPDATE canteiro.technical_exceptions SET status='approved',decided_by='{by}',decided_at=clock_timestamp(),decision_grant_id='{grant}',decision_grant_version=1,version=version+1,updated_by='{by}' WHERE tenant_id='{ta}' AND id='{e1}'"
        )
    };
    assert_eq!(
        attempt(&mut tx, &decide(g, gm)).await.as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    // O delegado de quem pediu não decide.
    let mut tx = scoped(&store, ta, d).await;
    assert_eq!(
        attempt(&mut tx, &decide(d, dg)).await.as_deref(),
        Some("23514")
    );
    drop(tx);
    // O aprovador independente decide só com o vínculo de Aprovar exceção técnica dele.
    let mut tx = scoped(&store, ta, r).await;
    assert_eq!(
        attempt(&mut tx, &decide(r, rv)).await.as_deref(),
        Some("23514")
    );
    assert_eq!(
        attempt(&mut tx, &decide(r, gm)).await.as_deref(),
        Some("23514")
    );
    // Decisão em nome de outra pessoa.
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.technical_exceptions SET status='approved',decided_by='{oa}',decided_at=clock_timestamp(),decision_grant_id='{ra}',decision_grant_version=1,version=version+1,updated_by='{r}' WHERE tenant_id='{ta}' AND id='{e1}'")).await.is_some());
    run(&mut tx, &decide(r, ra)).await;
    // Decisão não muda; só a revogação por quem grava.
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.technical_exceptions SET status='rejected',version=version+1,updated_by='{r}' WHERE tenant_id='{ta}' AND id='{e1}'")).await.is_some());
    assert!(attempt(&mut tx, &format!("UPDATE canteiro.technical_exceptions SET justification='Outra justificativa qualquer, também longa o bastante.',version=version+1,updated_by='{r}' WHERE tenant_id='{ta}' AND id='{e1}'")).await.is_some());
    run(&mut tx, &format!("UPDATE canteiro.technical_exceptions SET status='revoked',revoked_by='{r}',revoked_at=clock_timestamp(),revoke_reason='Revogação fictícia',version=version+1,updated_by='{r}' WHERE tenant_id='{ta}' AND id='{e1}'")).await;
    tx.commit().await.unwrap();
    // Pedido de exigência retirada não é decidido.
    let mut tx = scoped(&store, ta, g).await;
    let e2 = Uuid::new_v4();
    run(&mut tx, &exception(e2, 1, "requested")).await;
    run(&mut tx, &format!("UPDATE canteiro.technical_obligations SET active=false,retire_reason='Retirada fictícia',version=version+1,updated_by='{g}' WHERE tenant_id='{ta}' AND id='{o1}'")).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, ta, r).await;
    assert_eq!(
        attempt(
            &mut tx,
            &decide(r, ra).replace(&e1.to_string(), &e2.to_string())
        )
        .await
        .as_deref(),
        Some("23514")
    );
    drop(tx);
}
