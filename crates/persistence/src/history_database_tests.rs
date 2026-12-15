//! Auditoria, chaves de operação, saída transacional e alocação com papel SQL real.
use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    history::{AuditOrigin, AuditRecord, OperationReservation, OutboxWorker},
};

async fn user(fixture: &Fixture, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid")).execute(&fixture.admin).await.unwrap();
    id
}

async fn organization(fixture: &Fixture, owner: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by) VALUES($1,'Empresa fictícia',$2)")
        .bind(id).bind(owner).execute(&fixture.admin).await.unwrap();
    id
}

async fn session(fixture: &Fixture, user: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.sessions(id,token_hash,user_id,password_version,stage,mfa_verified,expires_at) VALUES($1,$2,$3,1,'authenticated',true,clock_timestamp()+interval '1 hour')")
        .bind(id).bind(Uuid::new_v4().as_bytes().repeat(2)).bind(user).execute(&fixture.admin).await.unwrap();
    id
}

async fn scoped(store: &AuthStore, tenant: Uuid, actor: Option<Uuid>) -> AuthTransaction {
    let mut work = store.begin().await.unwrap();
    sqlx::query(
        "SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id',$2,true)",
    )
    .bind(tenant.to_string())
    .bind(actor.map(|v| v.to_string()).unwrap_or_default())
    .execute(&mut *work.tx)
    .await
    .unwrap();
    work
}

fn record(tenant: Uuid, actor: Option<Uuid>, action: &str) -> AuditRecord<'_> {
    AuditRecord {
        tenant,
        actor,
        origin: if actor.is_some() {
            AuditOrigin::Web
        } else {
            AuditOrigin::Job
        },
        operation_id: None,
        occurred_at: None,
        scope_id: None,
        entity_type: "organization",
        entity_id: Some(tenant),
        entity_version: Some(2),
        previous_version: Some(1),
        action,
        reason: "Conferência fictícia",
        before: Some("{\"nome\":\"Antes\"}".into()),
        after: Some("{\"nome\":\"Depois\"}".into()),
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn legacy_history_is_chained_in_order_and_runtime_cannot_rewrite_it() {
    let fixture = Fixture::new().await;
    let mut migrator = PgConnection::connect_with(&fixture.migrator.options())
        .await
        .unwrap();
    initialize_environment(&mut migrator, DatabaseEnvironment::Test)
        .await
        .unwrap();
    MIGRATOR.run_to(5, &mut migrator).await.unwrap();
    let alice = user(&fixture, "alice").await;
    let bruno = user(&fixture, "bruno").await;
    let company_a = organization(&fixture, alice).await;
    let company_b = organization(&fixture, bruno).await;
    for (index, (company, person, event)) in [
        (company_a, alice, "organization_created"),
        (company_b, bruno, "organization_created"),
        (company_a, alice, "member_changed"),
        (company_a, alice, "invitation_created"),
    ]
    .into_iter()
    .enumerate()
    {
        sqlx::query("INSERT INTO canteiro.organization_audit(tenant_id,id,actor_id,event,detail,created_at) VALUES($1,$2,$3,$4,$5,TIMESTAMPTZ '2026-01-01 10:00:00+00'+($6::integer * interval '1 minute'))")
            .bind(company).bind(Uuid::new_v4()).bind(person).bind(event).bind(format!("detalhe {index}")).bind(index as i32)
            .execute(&fixture.admin).await.unwrap();
    }
    drop(migrator);
    migrate(
        &fixture.migrator,
        &fixture.runtime,
        DatabaseEnvironment::Test,
    )
    .await
    .unwrap();
    let migrated: Vec<(i64, String, String, String)> = sqlx::query_as("SELECT sequence,action,origin,after->>'detalhe' FROM canteiro.audit_events WHERE tenant_id=$1 ORDER BY sequence")
        .bind(company_a).fetch_all(&fixture.admin).await.unwrap();
    assert_eq!(
        migrated,
        vec![
            (
                1,
                "organization_created".into(),
                "migration".into(),
                "detalhe 0".into()
            ),
            (
                2,
                "member_changed".into(),
                "migration".into(),
                "detalhe 2".into()
            ),
            (
                3,
                "invitation_created".into(),
                "migration".into(),
                "detalhe 3".into()
            ),
        ]
    );
    let legacy: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.organization_audit")
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
    assert_eq!(legacy, 4, "a tabela anterior é preservada");

    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let mut work = scoped(&store, company_a, Some(alice)).await;
    let sequence = work
        .audit_append(&record(company_a, Some(alice), "organization_renamed"))
        .await
        .unwrap();
    assert_eq!(sequence, 4);
    let status = work.audit_verify(company_a).await.unwrap();
    assert_eq!(
        (status.checked, status.head, status.first_break),
        (4, 4, None)
    );
    assert!(
        work.audit_verify(company_b).await.is_err(),
        "outra empresa não é verificável"
    );
    drop(work);
    let mut work = scoped(&store, company_a, Some(alice)).await;
    work.audit_append(&record(company_a, Some(alice), "organization_renamed"))
        .await
        .unwrap();
    work.commit().await.unwrap();

    // Papel de execução: sem alteração, remoção, truncamento, autoria alheia ou outra empresa.
    for statement in [
        "UPDATE canteiro.audit_events SET reason='alterado'",
        "DELETE FROM canteiro.audit_events",
        "TRUNCATE canteiro.audit_events",
        "UPDATE canteiro.organization_audit SET detail='alterado'",
        "SELECT * FROM canteiro.audit_heads",
    ] {
        let mut work = scoped(&store, company_a, Some(alice)).await;
        let error = sqlx::raw_sql(statement)
            .execute(&mut *work.tx)
            .await
            .unwrap_err();
        assert_eq!(sql_state(&error), "42501", "{statement}");
    }
    for (tenant, actor, origin) in [
        (company_a, bruno, "web"),
        (company_b, alice, "web"),
        (company_a, alice, "migration"),
    ] {
        let mut work = scoped(&store, company_a, Some(alice)).await;
        let error = sqlx::query("INSERT INTO canteiro.audit_events(tenant_id,sequence,id,actor_id,origin,entity_type,action,previous_hash,hash) VALUES($1,1,$2,$3,$4,'organization','forged',decode(repeat('00',32),'hex'),decode(repeat('00',32),'hex'))")
            .bind(tenant).bind(Uuid::new_v4()).bind(actor).bind(origin)
            .execute(&mut *work.tx).await.unwrap_err();
        assert_eq!(sql_state(&error), "42501");
    }
    let mut work = scoped(&store, company_b, Some(bruno)).await;
    let foreign: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events")
        .fetch_one(&mut *work.tx)
        .await
        .unwrap();
    assert_eq!(foreign, 1, "somente o histórico da própria empresa");
    drop(work);

    // O proprietário também é impedido pelo gatilho; somente desativação explícita permite adulterar.
    let mut owner = PgConnection::connect_with(&fixture.migrator.options())
        .await
        .unwrap();
    let error = sqlx::query("UPDATE canteiro.audit_events SET reason='alterado'")
        .execute(&mut owner)
        .await
        .unwrap_err();
    assert_eq!(sql_state(&error), "42501");
    drop(owner);
    sqlx::raw_sql("ALTER TABLE canteiro.audit_events DISABLE TRIGGER audit_events_immutable")
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE canteiro.audit_events SET reason='adulterado' WHERE tenant_id=$1 AND sequence=2",
    )
    .bind(company_a)
    .execute(&fixture.admin)
    .await
    .unwrap();
    let mut work = scoped(&store, company_a, Some(alice)).await;
    assert_eq!(
        work.audit_verify(company_a).await.unwrap().first_break,
        Some(2)
    );
    drop(work);
    sqlx::query("UPDATE canteiro.audit_events SET reason='' WHERE tenant_id=$1 AND sequence=2")
        .bind(company_a)
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("DELETE FROM canteiro.audit_events WHERE tenant_id=$1 AND sequence=4")
        .bind(company_a)
        .execute(&fixture.admin)
        .await
        .unwrap();
    let mut work = scoped(&store, company_a, Some(alice)).await;
    let status = work.audit_verify(company_a).await.unwrap();
    assert_eq!(
        (status.checked, status.head, status.first_break),
        (3, 4, Some(4)),
        "remover o final também é detectado"
    );
    drop(work);
    assert_clean_pool(&database).await;
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn profile_version_counts_past_renames_and_only_moves_on_the_expected_version() {
    let fixture = Fixture::new().await;
    let mut migrator = PgConnection::connect_with(&fixture.migrator.options())
        .await
        .unwrap();
    initialize_environment(&mut migrator, DatabaseEnvironment::Test)
        .await
        .unwrap();
    MIGRATOR.run_to(5, &mut migrator).await.unwrap();
    let alice = user(&fixture, "alice").await;
    let renamed = organization(&fixture, alice).await;
    let untouched = organization(&fixture, alice).await;
    for (index, event) in [
        "organization_created",
        "organization_renamed",
        "member_changed",
        "organization_renamed",
    ]
    .into_iter()
    .enumerate()
    {
        sqlx::query("INSERT INTO canteiro.organization_audit(tenant_id,id,actor_id,event,detail,created_at) VALUES($1,$2,$3,$4,'fictício',TIMESTAMPTZ '2026-01-01 10:00:00+00'+($5::integer * interval '1 minute'))")
            .bind(renamed).bind(Uuid::new_v4()).bind(alice).bind(event).bind(index as i32)
            .execute(&fixture.admin).await.unwrap();
    }
    drop(migrator);
    migrate(
        &fixture.migrator,
        &fixture.runtime,
        DatabaseEnvironment::Test,
    )
    .await
    .unwrap();
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let mut work = scoped(&store, renamed, Some(alice)).await;
    let org = work.org_get(renamed, true).await.unwrap().unwrap();
    // Duas alterações de nome já auditadas: o cadastro está na versão 3.
    assert_eq!(org.profile_version, 3);
    assert!(!work.org_rename(renamed, "Nome antigo", 2).await.unwrap());
    assert!(work.org_rename(renamed, "Nome novo", 3).await.unwrap());
    assert!(!work.org_rename(renamed, "Outro nome", 3).await.unwrap());
    let org = work.org_get(renamed, false).await.unwrap().unwrap();
    assert_eq!((org.name.as_str(), org.profile_version), ("Nome novo", 4));
    // A versão geral não muda com o cadastro; quem a avança é o ato auditado.
    assert_eq!(org.version, 1);
    // O mesmo identificador não cria uma segunda empresa nem falha a transação.
    assert!(
        !work
            .org_create(renamed, "Duplicada", alice, &[7; 32])
            .await
            .unwrap()
    );
    work.commit().await.unwrap();
    let mut work = scoped(&store, untouched, Some(alice)).await;
    assert_eq!(
        work.org_get(untouched, false)
            .await
            .unwrap()
            .unwrap()
            .profile_version,
        1
    );
    drop(work);
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn concurrent_audit_writes_receive_gapless_sequences_and_rollback_releases_the_head() {
    let fixture = Fixture::ready().await;
    let alice = user(&fixture, "alice").await;
    let company = organization(&fixture, alice).await;
    let database = fixture
        .database(TransactionLimits::new(6, 3_000, 3_000, 2_500, 10_000).unwrap())
        .await;
    let store = AuthStore::new(database.clone());
    let mut rolled_back = scoped(&store, company, Some(alice)).await;
    rolled_back
        .audit_append(&record(company, Some(alice), "discarded"))
        .await
        .unwrap();
    drop(rolled_back);
    let mut tasks = Vec::new();
    for index in 0..6_u8 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            let mut work = scoped(&store, company, Some(alice)).await;
            let action = format!("concurrent_{}", char::from(b'a' + index));
            let sequence = work
                .audit_append(&record(company, Some(alice), &action))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            work.commit().await.unwrap();
            sequence
        }));
    }
    let mut sequences = Vec::new();
    for task in tasks {
        sequences.push(task.await.unwrap());
    }
    sequences.sort_unstable();
    assert_eq!(sequences, (1..=6).collect::<Vec<i64>>());
    let mut work = scoped(&store, company, None).await;
    let status = work.audit_verify(company).await.unwrap();
    assert_eq!(
        (status.checked, status.head, status.first_break),
        (6, 6, None)
    );
    let late = work
        .audit_append(&AuditRecord {
            occurred_at: Some(chrono::Utc::now() - chrono::Duration::days(7)),
            ..record(company, None, "retroactive_event")
        })
        .await
        .unwrap();
    assert_eq!(late, 7);
    let (occurred, recorded): (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as(
            "SELECT occurred_at,recorded_at FROM canteiro.audit_events WHERE sequence=7",
        )
        .fetch_one(&mut *work.tx)
        .await
        .unwrap();
    assert!(recorded - occurred > chrono::Duration::days(6));
    let error = work
        .audit_append(&AuditRecord {
            occurred_at: Some(chrono::Utc::now() + chrono::Duration::days(1)),
            ..record(company, None, "future_event")
        })
        .await;
    assert!(error.is_err(), "evento futuro é recusado");
    drop(work);
    assert_clean_pool(&database).await;
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn operation_key_waits_for_the_first_commit_and_keeps_identity_after_result_expiry() {
    let fixture = Fixture::ready().await;
    let alice = user(&fixture, "alice").await;
    let bruno = user(&fixture, "bruno").await;
    let company_a = organization(&fixture, alice).await;
    let company_b = organization(&fixture, bruno).await;
    let database = fixture
        .database(TransactionLimits::new(4, 3_000, 3_000, 2_500, 10_000).unwrap())
        .await;
    let store = AuthStore::new(database.clone());
    let key = Uuid::new_v4();
    let hash = [5_u8; 32];

    // Primeira tentativa desfeita não deixa chave: a seguinte assume a operação.
    let mut first = scoped(&store, company_a, Some(alice)).await;
    assert!(matches!(
        first
            .operation_reserve(company_a, "test.act", key, alice, &hash, 30)
            .await
            .unwrap(),
        OperationReservation::Reserved
    ));
    drop(first);

    let mut first = scoped(&store, company_a, Some(alice)).await;
    assert!(matches!(
        first
            .operation_reserve(company_a, "test.act", key, alice, &hash, 30)
            .await
            .unwrap(),
        OperationReservation::Reserved
    ));
    let waiting_store = store.clone();
    let waiting = tokio::spawn(async move {
        let mut second = scoped(&waiting_store, company_a, Some(alice)).await;
        let started = Instant::now();
        let result = second
            .operation_reserve(company_a, "test.act", key, alice, &hash, 30)
            .await
            .unwrap();
        (result, started.elapsed())
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        first
            .operation_complete(
                company_a,
                "test.act",
                key,
                "{\"mensagem\":\"feito\"}",
                None,
                Some("organization"),
                Some(company_a)
            )
            .await
            .unwrap()
    );
    first.commit().await.unwrap();
    let (result, waited) = waiting.await.unwrap();
    assert!(
        waited >= Duration::from_millis(250),
        "a repetição concorrente esperou a primeira"
    );
    let OperationReservation::Existing(existing) = result else {
        panic!("a segunda chamada deve ver o resultado confirmado");
    };
    assert_eq!(existing.request_hash, hash);
    assert_eq!(
        existing.result.as_deref(),
        Some("{\"mensagem\": \"feito\"}")
    );
    assert_eq!(existing.entity_id, Some(company_a));

    // A mesma chave em outra empresa é independente e não revela a primeira.
    let mut other = scoped(&store, company_b, Some(bruno)).await;
    assert!(matches!(
        other
            .operation_reserve(company_b, "test.act", key, bruno, &[6; 32], 30)
            .await
            .unwrap(),
        OperationReservation::Reserved
    ));
    let visible: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.operation_keys")
        .fetch_one(&mut *other.tx)
        .await
        .unwrap();
    assert_eq!(visible, 1);
    drop(other);

    for statement in [
        "UPDATE canteiro.operation_keys SET result='{\"mensagem\":\"outro\"}'::jsonb",
        "UPDATE canteiro.operation_keys SET request_hash=decode(repeat('01',32),'hex')",
        "DELETE FROM canteiro.operation_keys",
    ] {
        let mut work = scoped(&store, company_a, Some(alice)).await;
        let error = sqlx::raw_sql(statement)
            .execute(&mut *work.tx)
            .await
            .unwrap_err();
        assert_eq!(sql_state(&error), "42501", "{statement}");
    }
    let worker = OutboxWorker::new(database.clone());
    assert_eq!(
        worker.purge_results().await.unwrap(),
        0,
        "resultado vigente permanece"
    );
    sqlx::query("ALTER TABLE canteiro.operation_keys DISABLE TRIGGER protect_operation_key")
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.operation_keys SET created_at=created_at-interval '40 days',result_expires_at=clock_timestamp()-interval '1 day'")
        .execute(&fixture.admin).await.unwrap();
    sqlx::query("ALTER TABLE canteiro.operation_keys ENABLE TRIGGER protect_operation_key")
        .execute(&fixture.admin)
        .await
        .unwrap();
    assert_eq!(worker.purge_results().await.unwrap(), 1);
    let mut again = scoped(&store, company_a, Some(alice)).await;
    let OperationReservation::Existing(existing) = again
        .operation_reserve(company_a, "test.act", key, alice, &hash, 30)
        .await
        .unwrap()
    else {
        panic!("a identidade do efeito permanece após expirar a resposta");
    };
    assert!(existing.result.is_none() && existing.completed_at.is_some());
    drop(again);
    assert_clean_pool(&database).await;
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn outbox_is_deduplicated_leased_and_delivered_once_after_a_lost_acknowledgement() {
    let fixture = Fixture::ready().await;
    let alice = user(&fixture, "alice").await;
    let bruno = user(&fixture, "bruno").await;
    let company_a = organization(&fixture, alice).await;
    let company_b = organization(&fixture, bruno).await;
    let database = fixture
        .database(TransactionLimits::new(3, 3_000, 3_000, 2_500, 10_000).unwrap())
        .await;
    let store = AuthStore::new(database.clone());
    let mut work = scoped(&store, company_a, Some(alice)).await;
    let payload = "{\"recipient_id\":\"x\"}";
    assert!(
        work.outbox_enqueue(company_a, "member_notice", "event:alpha", payload, None)
            .await
            .unwrap()
    );
    assert!(
        !work
            .outbox_enqueue(company_a, "member_notice", "event:alpha", payload, None)
            .await
            .unwrap(),
        "mesma chave de deduplicação não cria segunda mensagem"
    );
    work.commit().await.unwrap();
    let mut work = scoped(&store, company_b, Some(bruno)).await;
    assert!(
        work.outbox_enqueue(company_b, "member_notice", "event:alpha", payload, None)
            .await
            .unwrap()
    );
    assert_eq!(work.outbox_list(company_b, 10).await.unwrap().len(), 1);
    work.commit().await.unwrap();

    let worker = OutboxWorker::new(database.clone());
    let ready = worker.ready(10).await.unwrap();
    assert_eq!(
        ready.len(),
        2,
        "o consumidor encontra mensagens das duas empresas"
    );
    let id = ready.iter().find(|v| v.0 == company_a).unwrap().1;
    let claimed = worker.claim(company_a, id, 1).await.unwrap().unwrap();
    assert_eq!(claimed.attempts, 1);
    assert!(
        worker.claim(company_a, id, 60).await.unwrap().is_none(),
        "reserva vigente impede envio simultâneo"
    );
    assert!(
        worker.claim(company_b, id, 60).await.unwrap().is_none(),
        "contexto de outra empresa não reserva a mensagem"
    );
    assert!(
        worker
            .deliver_notice(company_a, id, alice, "Aviso fictício", "Conteúdo fictício")
            .await
            .unwrap()
    );
    // Queda antes da confirmação: a reserva vence, a mensagem continua pendente.
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let again = worker.claim(company_a, id, 60).await.unwrap().unwrap();
    assert_eq!(again.attempts, 2);
    assert!(
        !worker
            .complete(company_a, id, claimed.lease_id)
            .await
            .unwrap(),
        "a reserva antiga não confirma a entrega"
    );
    assert!(
        !worker
            .deliver_notice(company_a, id, alice, "Aviso fictício", "Conteúdo fictício")
            .await
            .unwrap(),
        "o destino deduplica pela origem"
    );
    assert!(
        worker
            .complete(company_a, id, again.lease_id)
            .await
            .unwrap()
    );
    let notices: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.notices")
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
    assert_eq!(notices, 1);
    let mut work = scoped(&store, company_a, Some(alice)).await;
    let error = sqlx::query("UPDATE canteiro.outbox SET status='pending',delivered_at=NULL")
        .execute(&mut *work.tx)
        .await
        .unwrap_err();
    assert_eq!(sql_state(&error), "42501", "mensagem entregue é definitiva");
    drop(work);

    // Falha definitiva fica registrada e pode ser recolocada sem perder a deduplicação.
    let other = ready.iter().find(|v| v.0 == company_b).unwrap().1;
    let claimed = worker.claim(company_b, other, 60).await.unwrap().unwrap();
    assert!(
        worker
            .fail(company_b, other, claimed.lease_id, "unavailable", Some(1))
            .await
            .unwrap()
    );
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let claimed = worker.claim(company_b, other, 60).await.unwrap().unwrap();
    assert!(
        worker
            .fail(company_b, other, claimed.lease_id, "rejected", None)
            .await
            .unwrap()
    );
    assert!(worker.claim(company_b, other, 60).await.unwrap().is_none());
    let mut work = scoped(&store, company_b, Some(bruno)).await;
    let failed = work.outbox_list(company_b, 10).await.unwrap().remove(0);
    assert_eq!(
        (failed.status.as_str(), failed.last_error.as_deref()),
        ("failed", Some("rejected"))
    );
    let audited: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE action='communication_failed' AND actor_id IS NULL AND origin='job'")
        .fetch_one(&mut *work.tx).await.unwrap();
    assert_eq!(audited, 1);
    assert!(
        !work
            .outbox_retry(company_b, other, failed.version - 1)
            .await
            .unwrap()
    );
    assert!(
        work.outbox_retry(company_b, other, failed.version)
            .await
            .unwrap()
    );
    work.commit().await.unwrap();
    assert!(worker.claim(company_b, other, 60).await.unwrap().is_some());
    assert_clean_pool(&database).await;
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn edit_allocation_is_exclusive_renewable_and_released_by_a_lost_session() {
    let fixture = Fixture::ready().await;
    let alice = user(&fixture, "alice").await;
    let bruno = user(&fixture, "bruno").await;
    let company = organization(&fixture, alice).await;
    let alice_session = session(&fixture, alice).await;
    let bruno_session = session(&fixture, bruno).await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let lease = Uuid::new_v4();
    let mut work = scoped(&store, company, Some(alice)).await;
    assert!(
        work.allocation_insert(
            company,
            "organization",
            company,
            alice,
            alice_session,
            lease,
            1,
            60
        )
        .await
        .unwrap()
    );
    work.commit().await.unwrap();
    let mut work = scoped(&store, company, Some(bruno)).await;
    assert!(
        !work
            .allocation_insert(
                company,
                "organization",
                company,
                bruno,
                bruno_session,
                Uuid::new_v4(),
                1,
                60
            )
            .await
            .unwrap()
    );
    let current = work
        .allocation_lock(company, "organization", company)
        .await
        .unwrap()
        .unwrap();
    assert!(current.live && current.holder_id == alice);
    assert!(
        !work
            .allocation_renew(company, "organization", company, Uuid::new_v4(), 60)
            .await
            .unwrap(),
        "somente a reserva vigente renova"
    );
    drop(work);
    sqlx::query("UPDATE canteiro_auth.sessions SET revoked_at=clock_timestamp() WHERE id=$1")
        .bind(alice_session)
        .execute(&fixture.admin)
        .await
        .unwrap();
    let mut work = scoped(&store, company, Some(bruno)).await;
    let current = work
        .allocation_lock(company, "organization", company)
        .await
        .unwrap()
        .unwrap();
    assert!(!current.live, "sessão encerrada libera a alocação");
    assert!(
        work.allocation_replace(
            company,
            "organization",
            company,
            bruno,
            bruno_session,
            Uuid::new_v4(),
            2,
            60
        )
        .await
        .unwrap()
    );
    let error = sqlx::query("UPDATE canteiro.edit_allocations SET holder_id=$1")
        .bind(alice)
        .execute(&mut *work.tx)
        .await
        .unwrap_err();
    assert_eq!(
        sql_state(&error),
        "42501",
        "não se cria alocação em nome de outra pessoa"
    );
    drop(work);
    assert_clean_pool(&database).await;
    database.close().await;
    fixture.cleanup().await;
}
