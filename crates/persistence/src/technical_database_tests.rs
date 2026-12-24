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

/// Código e mensagem da recusa, para distinguir regras que usam o mesmo código.
async fn refusal(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT technical_refusal")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT technical_refusal")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| match e.as_database_error() {
        Some(d) => format!("{}: {}", sql_state(&e), d.message()),
        None => sql_state(&e),
    })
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
    // ART e RRT trazem a data de registro (revisão 014, M-3).
    let registered = if pro == "NULL" {
        "NULL"
    } else {
        "'2026-01-01'"
    };
    format!(
        "INSERT INTO canteiro.technical_records(tenant_id,id,scope_id,kind,number,number_normalized,council,council_uf,professional_id,issuer,activities,registered_on,valid_from,document_version_id,ruleset_version,created_by,updated_by) VALUES('{tenant}','{id}','{scope}','{kind}','{number}','{}',{council},{uf},{pro},{issuer},ARRAY['execution'],{registered},'2026-01-01',{doc},'RT-BR-2026.12','{actor}','{actor}')",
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
    // O fim vale a partir de hoje (revisão 014, I-2).
    run(
        &mut tx,
        &end(&format!("ends_on={TODAY},end_reason='Troca fictícia'")),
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
    // Exigência de norma não é retirada sem exceção aprovada (revisão 014, I-1).
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.technical_obligations SET active=false,retire_reason='{LONG}',version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{o1}'")).await.as_deref(), Some("23514"));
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
    tx.commit().await.unwrap();
    // Quem pediu não retira (revisão 014, I-1); outra pessoa retira com motivo suficiente.
    let mut tx = scoped(&store, ta, oa).await;
    run(&mut tx, &format!("UPDATE canteiro.technical_obligations SET active=false,retire_reason='{LONG}',version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{o1}'")).await;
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

/// Delegação por instrução direta; devolve o código de erro quando recusada.
#[allow(clippy::too_many_arguments)]
async fn delegation_attempt(
    fixture: &Fixture,
    tenant: Uuid,
    source: Uuid,
    user: Uuid,
    actions: &[&str],
    max_amount: &str,
    valid_from: &str,
    by: Uuid,
) -> Result<Uuid, String> {
    let id = Uuid::new_v4();
    let actions: Vec<String> = actions.iter().map(|a| (*a).to_owned()).collect();
    sqlx::query("INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,valid_until,source_grant_id,created_by,reason) SELECT tenant_id,$2,scope_id,$3,role,$4,$5::numeric,$6::timestamptz,'2099-01-01T00:00:00Z',id,$7,'Ausência fictícia do titular' FROM canteiro.access_grants WHERE tenant_id=$1 AND id=$8")
        .bind(tenant).bind(id).bind(user).bind(&actions).bind(max_amount).bind(valid_from).bind(by).bind(source)
        .execute(&fixture.admin).await.map(|_| id).map_err(|e| sql_state(&e))
}

const TODAY: &str = "(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date";
const LONG: &str = "A política interna fictícia foi revista e esta exigência deixou de constar no manual técnico da empresa.";

/// Empresa com administrador, gestor técnico (g), aprovador (r), delegado (d), terceiro
/// (y), profissional do CREA e a conexão do papel de execução.
struct Review {
    fixture: Fixture,
    store: AuthStore,
    a: super::documents::Company,
    g: Uuid,
    r: Uuid,
    d: Uuid,
    y: Uuid,
    gm: Uuid,
    ra: Uuid,
    crea: Uuid,
}

async fn review(label: &str) -> Review {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, label).await;
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator')")
        .bind(a.tenant).bind(a.owner).execute(&fixture.admin).await.unwrap();
    let (ta, sa, oa) = (a.tenant, a.scope, a.owner);
    let g = member(&fixture, ta, "gestor").await;
    let r = member(&fixture, ta, "aprovador").await;
    let d = member(&fixture, ta, "delegado").await;
    let y = member(&fixture, ta, "terceiro").await;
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
    let crea = professional(&fixture, ta, "crea", "SC246810", oa).await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database);
    Review {
        fixture,
        store,
        a,
        g,
        r,
        d,
        y,
        gm,
        ra,
        crea,
    }
}

impl Review {
    fn art(&self, id: Uuid, number: &str, doc: Option<Uuid>) -> String {
        record_sql(
            self.a.tenant,
            id,
            self.a.scope,
            "art",
            number,
            "crea",
            Some(self.crea),
            doc,
            self.a.owner,
        )
    }
}

/// Revisão 014, I-2: o número normalizado é o próprio número sem separadores.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_normalized_number_is_derived_from_the_number() {
    let w = review("Tecnica R14 numero").await;
    let mut tx = scoped(&w.store, w.a.tenant, w.a.owner).await;
    let forged = w
        .art(Uuid::new_v4(), "SC2026/0004321-1", None)
        .replace("'SC202600043211'", "'QUALQUEROUTRO1'");
    assert_eq!(attempt(&mut tx, &forged).await.as_deref(), Some("23514"));
    run(&mut tx, &w.art(Uuid::new_v4(), "SC2026/0004321-1", None)).await;
}

/// Revisão 014, I-2: o registro não é encerrado numa data anterior a hoje.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_record_end_is_not_retroactive() {
    let w = review("Tecnica R14 fim registro").await;
    let (ta, oa) = (w.a.tenant, w.a.owner);
    let mut tx = scoped(&w.store, ta, oa).await;
    let r1 = Uuid::new_v4();
    run(&mut tx, &w.art(r1, "SC2026/0008642-0", None)).await;
    let end = |day: &str| {
        format!(
            "UPDATE canteiro.technical_records SET status='ended',ended_on={day},end_reason='Fim fictício',version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{r1}'"
        )
    };
    assert_eq!(
        attempt(&mut tx, &end(&format!("{TODAY} - 1")))
            .await
            .as_deref(),
        Some("23514")
    );
    run(&mut tx, &end(TODAY)).await;
}

/// Revisão 014, I-2: a atuação não é encerrada numa data anterior a hoje.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_designation_end_is_not_retroactive() {
    let w = review("Tecnica R14 fim atuacao").await;
    let (ta, sa, oa) = (w.a.tenant, w.a.scope, w.a.owner);
    let mut tx = scoped(&w.store, ta, oa).await;
    let d1 = Uuid::new_v4();
    run(&mut tx, &format!("INSERT INTO canteiro.technical_designations(tenant_id,id,scope_id,professional_id,activity,starts_on,created_by,updated_by) VALUES('{ta}','{d1}','{sa}','{}','execution','2026-01-01','{oa}','{oa}')", w.crea)).await;
    let end = |day: &str| {
        format!(
            "UPDATE canteiro.technical_designations SET ends_on={day},end_reason='Troca fictícia',version=version+1,updated_by='{oa}' WHERE tenant_id='{ta}' AND id='{d1}'"
        )
    };
    assert_eq!(
        attempt(&mut tx, &end(&format!("{TODAY} - 1")))
            .await
            .as_deref(),
        Some("23514")
    );
    run(&mut tx, &end(TODAY)).await;
}

fn obligation_sql(w: &Review, id: Uuid, origin: &str, source: &str, requirement: &str) -> String {
    format!(
        "INSERT INTO canteiro.technical_obligations(tenant_id,id,scope_id,requirement,activity,gate,origin,source_code,source_location,ruleset_version,created_by,updated_by) VALUES('{}','{id}','{}','{requirement}','supervision','measurement','{origin}',{source},'art. 27','RT-BR-2026.12','{g}','{g}')",
        w.a.tenant,
        w.a.scope,
        g = w.g
    )
}

fn exception_sql(
    w: &Review,
    id: Uuid,
    obligation: Uuid,
    basis: &str,
    until: &str,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.technical_exceptions(tenant_id,id,scope_id,obligation_id,obligation_version,basis_kind,basis_source_code,basis_location,basis_document_version_id,justification,valid_until,ruleset_version,created_by,updated_by) VALUES('{}','{id}','{}','{obligation}',1,{basis},'A fiscalização é feita pela equipe própria do contratante, sem profissional externo designado.',{until},'RT-BR-2026.12','{by}','{by}')",
        w.a.tenant, w.a.scope
    )
}

const PRIVATE: &str = "'private_exception',NULL,NULL,NULL";
const LEGAL: &str = "'legal_not_applicable','CONFEA-1137-2023','art. 2',NULL";

/// Revisão 014, I-2: o prazo da exceção não é anterior a hoje.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_exception_deadline_is_not_in_the_past() {
    let w = review("Tecnica R14 prazo").await;
    let o = Uuid::new_v4();
    let mut tx = scoped(&w.store, w.a.tenant, w.g).await;
    run(
        &mut tx,
        &obligation_sql(&w, o, "internal_policy", "NULL", "insurance"),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &exception_sql(&w, Uuid::new_v4(), o, PRIVATE, &format!("{TODAY} - 1"), w.g)
        )
        .await
        .as_deref(),
        Some("23514")
    );
    run(
        &mut tx,
        &exception_sql(&w, Uuid::new_v4(), o, PRIVATE, TODAY, w.g),
    )
    .await;
}

/// Revisão 014, M-3: ART e RRT exigem a data de registro que consta no documento.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_art_and_rrt_need_the_registration_date() {
    let w = review("Tecnica R14 data registro").await;
    let mut tx = scoped(&w.store, w.a.tenant, w.a.owner).await;
    let undated = w
        .art(Uuid::new_v4(), "SC2026/0001357-9", None)
        .replace(",'2026-01-01','2026-01-01',", ",NULL,'2026-01-01',");
    assert_eq!(attempt(&mut tx, &undated).await.as_deref(), Some("23514"));
    run(&mut tx, &w.art(Uuid::new_v4(), "SC2026/0001357-9", None)).await;
}

/// Revisão 014, M-5: licença com o mesmo número de emissores diferentes é aceita; do
/// mesmo emissor (sem diferença de maiúsculas e espaços), recusada.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_license_number_is_unique_per_issuer() {
    let w = review("Tecnica R14 emissor").await;
    let (ta, sa, oa) = (w.a.tenant, w.a.scope, w.a.owner);
    let mut tx = scoped(&w.store, ta, oa).await;
    let license = |issuer: &str| {
        record_sql(
            ta,
            Uuid::new_v4(),
            sa,
            "license",
            "ALV-1234/2026",
            "",
            None,
            None,
            oa,
        )
        .replace("'Prefeitura Fictícia'", &format!("'{issuer}'"))
    };
    run(&mut tx, &license("Prefeitura Fictícia de Norte")).await;
    assert_eq!(
        attempt(&mut tx, &license("Prefeitura Fictícia de Sul")).await,
        None,
        "outro emissor"
    );
    assert_eq!(
        attempt(&mut tx, &license("prefeitura  fictícia de NORTE"))
            .await
            .as_deref(),
        Some("23505"),
        "mesmo emissor"
    );
}

/// Revisão 014, M-1: duas transações com o mesmo arquivo e números diferentes; a
/// segunda espera a primeira e é recusada.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_same_file_race_is_serialized() {
    let w = review("Tecnica R14 corrida").await;
    let (ta, oa) = (w.a.tenant, w.a.owner);
    let doc = accept_first(&w.store, &w.a, 71).await;
    let same = accept_first(&w.store, &w.a, 71).await;
    // Duas conexões e espera de trava maior que a pausa da primeira transação.
    let racing_db = w
        .fixture
        .database(TransactionLimits::new(2, 2_000, 2_000, 1_500, 3_000).unwrap())
        .await;
    let racing_store = AuthStore::new(racing_db);
    let mut first = scoped(&racing_store, ta, oa).await;
    run(
        &mut first,
        &w.art(Uuid::new_v4(), "SC2026/0003141-5", Some(doc.version)),
    )
    .await;
    let mut second = scoped(&racing_store, ta, oa).await;
    let racing = w.art(Uuid::new_v4(), "SC2026/0002718-2", Some(same.version));
    let (raced, ()) = tokio::join!(attempt(&mut second, &racing), async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        first.commit().await.unwrap();
    });
    assert_eq!(raced.as_deref(), Some("23514"));
}

/// Revisão 014, I-1: retirar exigência de norma ou contrato exige exceção sem prazo,
/// com fundamento, decidida por outra pessoa fora de delegação de quem retira; retirar a
/// de política própria exige motivo de 40 caracteres e é recusado a quem tem pedido
/// aberto para ela. A exceção que fundamentou a retirada não é revogada.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_014_retirement_follows_the_exception_path() {
    let w = review("Tecnica R14 retirada").await;
    let (ta, oa, g, r, d) = (w.a.tenant, w.a.owner, w.g, w.r, w.d);
    let doc = accept_first(&w.store, &w.a, 73).await;
    let dg = delegation_attempt(
        &w.fixture,
        ta,
        w.gm,
        d,
        &["view", "approve_technical_exception"],
        "0",
        "2000-01-01T00:00:00Z",
        g,
    )
    .await
    .unwrap();
    let (ol, oc, op) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let retire = |id: Uuid, by: Uuid, why: &str| {
        format!(
            "UPDATE canteiro.technical_obligations SET active=false,retire_reason='{why}',version=version+1,updated_by='{by}' WHERE tenant_id='{ta}' AND id='{id}'"
        )
    };
    let decide = |id: Uuid, by: Uuid, grant: Uuid| {
        format!(
            "UPDATE canteiro.technical_exceptions SET status='approved',decided_by='{by}',decided_at=clock_timestamp(),decision_grant_id='{grant}',decision_grant_version=1,version=version+1,updated_by='{by}' WHERE tenant_id='{ta}' AND id='{id}'"
        )
    };
    let contract = format!(
        "'contract_not_applicable',NULL,'cláusula 4.1','{}'",
        doc.version
    );
    let mut tx = scoped(&w.store, ta, g).await;
    run(
        &mut tx,
        &obligation_sql(&w, ol, "legal_reference", "'CONFEA-1137-2023'", "art"),
    )
    .await;
    run(
        &mut tx,
        &obligation_sql(&w, oc, "contract", "NULL", "license"),
    )
    .await;
    run(
        &mut tx,
        &obligation_sql(&w, op, "internal_policy", "NULL", "insurance"),
    )
    .await;
    // Norma e contrato: uma só pessoa, sem exceção aprovada, não retira.
    assert_eq!(
        attempt(&mut tx, &retire(ol, g, LONG)).await.as_deref(),
        Some("23514"),
        "norma"
    );
    assert_eq!(
        attempt(&mut tx, &retire(oc, g, LONG)).await.as_deref(),
        Some("23514"),
        "contrato"
    );
    // Política própria: motivo curto; pedido aberto de quem retira.
    assert_eq!(
        attempt(&mut tx, &retire(op, g, "Retirada fictícia"))
            .await
            .as_deref(),
        Some("23514"),
        "motivo curto"
    );
    run(
        &mut tx,
        &exception_sql(&w, Uuid::new_v4(), op, PRIVATE, "NULL", g),
    )
    .await;
    assert_eq!(
        attempt(&mut tx, &retire(op, g, LONG)).await.as_deref(),
        Some("23514"),
        "pedido aberto"
    );
    let el_short = Uuid::new_v4();
    run(
        &mut tx,
        &exception_sql(&w, el_short, ol, LEGAL, &format!("{TODAY} + 30"), g),
    )
    .await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&w.store, ta, r).await;
    run(&mut tx, &decide(el_short, r, w.ra)).await;
    tx.commit().await.unwrap();
    // Exceção com prazo não vira retirada definitiva.
    let mut tx = scoped(&w.store, ta, g).await;
    assert_eq!(
        attempt(&mut tx, &retire(ol, g, LONG)).await.as_deref(),
        Some("23514"),
        "com prazo"
    );
    drop(tx);
    let mut tx = scoped(&w.store, ta, r).await;
    run(&mut tx, &format!("UPDATE canteiro.technical_exceptions SET status='revoked',revoked_by='{r}',revoked_at=clock_timestamp(),revoke_reason='Troca por exceção sem prazo',version=version+1,updated_by='{r}' WHERE tenant_id='{ta}' AND id='{el_short}'")).await;
    tx.commit().await.unwrap();
    let (el, ec) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&w.store, ta, oa).await;
    run(&mut tx, &exception_sql(&w, el, ol, LEGAL, "NULL", oa)).await;
    run(&mut tx, &exception_sql(&w, ec, oc, &contract, "NULL", oa)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&w.store, ta, r).await;
    run(&mut tx, &decide(el, r, w.ra)).await;
    // Quem decidiu não retira.
    assert_eq!(
        attempt(&mut tx, &retire(ol, r, LONG)).await.as_deref(),
        Some("23514"),
        "quem decidiu"
    );
    tx.commit().await.unwrap();
    // d decide com o vínculo que recebeu de g; g não retira essa exigência.
    let mut tx = scoped(&w.store, ta, d).await;
    run(&mut tx, &decide(ec, d, dg)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&w.store, ta, g).await;
    assert_eq!(
        attempt(&mut tx, &retire(oc, g, LONG)).await.as_deref(),
        Some("23514"),
        "quem delegou a quem decidiu"
    );
    // Com a exceção sem prazo, de outra pessoa e fora de delegação, a retirada passa.
    run(&mut tx, &retire(ol, g, LONG)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&w.store, ta, oa).await;
    run(&mut tx, &retire(oc, oa, LONG)).await;
    run(&mut tx, &retire(op, oa, LONG)).await;
    tx.commit().await.unwrap();
    // A exceção que fundamentou a retirada não é revogada depois.
    let mut tx = scoped(&w.store, ta, r).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.technical_exceptions SET status='revoked',revoked_by='{r}',revoked_at=clock_timestamp(),revoke_reason='Revogação fictícia',version=version+1,updated_by='{r}' WHERE tenant_id='{ta}' AND id='{el}'")).await.as_deref(),
        Some("23514"),
        "revogar a base da retirada"
    );
}

/// Revisão 013, N-2: delegação de vínculo já delegado, para si, com mais alçada, antes da
/// origem ou com ato a mais é recusada no banco; dentro da origem, passa.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_013_delegation_is_one_hop_within_the_source() {
    let w = review("Tecnica R13 delegacao").await;
    let (ta, oa) = (w.a.tenant, w.a.owner);
    let dg = delegation_attempt(
        &w.fixture,
        ta,
        w.gm,
        w.d,
        &["view", "approve_technical_exception"],
        "0",
        "2000-01-01T00:00:00Z",
        w.g,
    )
    .await
    .unwrap();
    for (source, user, actions, amount, from, case) in [
        (
            dg,
            w.y,
            &["view"][..],
            "0",
            "2000-01-01T00:00:00Z",
            "cadeia",
        ),
        (
            w.ra,
            w.r,
            &["view"][..],
            "0",
            "2000-01-01T00:00:00Z",
            "para si",
        ),
        (
            w.ra,
            w.y,
            &["view"][..],
            "5",
            "2000-01-01T00:00:00Z",
            "alçada maior",
        ),
        (
            w.ra,
            w.y,
            &["view"][..],
            "0",
            "1999-01-01T00:00:00Z",
            "antes da origem",
        ),
        (
            w.ra,
            w.y,
            &["view", "edit_budget"][..],
            "0",
            "2000-01-01T00:00:00Z",
            "ato a mais",
        ),
    ] {
        assert_eq!(
            delegation_attempt(&w.fixture, ta, source, user, actions, amount, from, oa)
                .await
                .err()
                .as_deref(),
            Some("23514"),
            "{case}"
        );
    }
    delegation_attempt(
        &w.fixture,
        ta,
        w.ra,
        w.y,
        &["view"],
        "0",
        "2000-01-01T00:00:00Z",
        oa,
    )
    .await
    .unwrap();
}

#[path = "inbox_database_tests.rs"]
mod inbox;

#[path = "catalogs_database_tests.rs"]
mod catalogs;
