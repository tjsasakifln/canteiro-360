//! Caixa de pendências com o papel SQL de execução (issue 15): um item aberto por pessoa e
//! dever, evento do produtor gravado uma vez (também em corrida), item fechado imutável,
//! atos do destinatário só pela própria pessoa, essencial sem silêncio, preferências só
//! da própria pessoa e isolamento por empresa.
use super::super::documents::company;
use super::*;

fn item_sql(
    tenant: Uuid,
    id: Uuid,
    recipient: Uuid,
    duty: &str,
    category: &str,
    essential: bool,
) -> String {
    format!(
        "INSERT INTO canteiro.inbox_items(tenant_id,id,recipient_id,duty_key,category,impact,essential,source_type,source_id) VALUES('{tenant}','{id}','{recipient}','{duty}','{category}','normal',{essential},'invitation','{}')",
        Uuid::new_v4()
    )
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn inbox_rows_are_unique_per_duty_immutable_when_closed_and_owned_by_the_recipient() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Pendencias A").await;
    let b = company(&fixture, "Pendencias B").await;
    let p = member(&fixture, a.tenant, "destinatario").await;
    let q = member(&fixture, a.tenant, "outra").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let (ta, duty) = (a.tenant, "invitation:abc:follow");
    let i1 = Uuid::new_v4();
    let mut tx = scoped(&store, ta, q).await;
    run(&mut tx, &item_sql(ta, i1, p, duty, "deadline", false)).await;
    // Critério 1: um só item aberto por pessoa e dever.
    assert_eq!(
        attempt(
            &mut tx,
            &item_sql(ta, Uuid::new_v4(), p, duty, "deadline", false)
        )
        .await
        .as_deref(),
        Some("23505")
    );
    // Essencial não fica silenciado; só aviso informativo é marcado como lido.
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.inbox_items(tenant_id,id,recipient_id,duty_key,category,impact,essential,source_type,source_id,muted) VALUES('{ta}','{}','{p}','invitation:m:n','approval','high',true,'invitation','{}',true)", Uuid::new_v4(), Uuid::new_v4())).await.as_deref(),
        Some("23514")
    );
    // Outra pessoa (autoria q) não silencia, não marca como lido nem encaminha o item de p.
    for change in [
        "muted=true",
        "status='dismissed',closed_reason='read',closed_at=clock_timestamp()",
        &format!(
            "status='forwarded',closed_reason='forwarded',closed_at=clock_timestamp(),forwarded_to='{q}'"
        ),
    ] {
        assert_eq!(
            attempt(&mut tx, &format!("UPDATE canteiro.inbox_items SET {change},version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await.as_deref(),
            Some("42501"),
            "{change}"
        );
    }
    // Encaminhamento registrado em nome de outra pessoa é recusado.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.inbox_items SET forwarded_by='{p}',version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await.as_deref(),
        Some("42501")
    );
    // Identidade imutável, sem exclusão, versão que avança uma a uma.
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.inbox_items SET recipient_id='{q}',version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await.as_deref(),
        Some("42501")
    );
    assert_eq!(
        attempt(
            &mut tx,
            &format!(
                "UPDATE canteiro.inbox_items SET occurrences=2 WHERE tenant_id='{ta}' AND id='{i1}'"
            )
        )
        .await
        .as_deref(),
        Some("23514")
    );
    assert!(
        attempt(
            &mut tx,
            &format!("DELETE FROM canteiro.inbox_items WHERE tenant_id='{ta}' AND id='{i1}'")
        )
        .await
        .is_some()
    );
    tx.commit().await.unwrap();
    // A própria pessoa silencia; quem não é aviso não é marcado como lido.
    let mut tx = scoped(&store, ta, p).await;
    run(&mut tx, &format!("UPDATE canteiro.inbox_items SET muted=true,version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.inbox_items SET status='dismissed',closed_reason='read',closed_at=clock_timestamp(),version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await.as_deref(),
        Some("23514")
    );
    // Fechado pelo produtor, o item não reabre nem muda; um novo item do mesmo dever pode nascer.
    run(&mut tx, &format!("UPDATE canteiro.inbox_items SET status='resolved',closed_reason='source_resolved',closed_at=clock_timestamp(),version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await;
    assert_eq!(
        attempt(&mut tx, &format!("UPDATE canteiro.inbox_items SET status='open',closed_reason=NULL,closed_at=NULL,version=version+1 WHERE tenant_id='{ta}' AND id='{i1}'")).await.as_deref(),
        Some("23514")
    );
    run(
        &mut tx,
        &item_sql(ta, Uuid::new_v4(), p, duty, "deadline", false),
    )
    .await;
    // Preferência só da própria pessoa.
    run(&mut tx, &format!("INSERT INTO canteiro.notification_preferences(tenant_id,user_id,category,quiet) VALUES('{ta}','{p}','deadline',true)")).await;
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.notification_preferences(tenant_id,user_id,category,quiet) VALUES('{ta}','{q}','deadline',true)")).await.as_deref(),
        Some("42501")
    );
    // Eventos do produtor: só inclusão.
    run(&mut tx, &format!("INSERT INTO canteiro.inbox_events(tenant_id,event_key,duty_key,kind,recipients) VALUES('{ta}','invitation:abc:created','{duty}','raised',1)")).await;
    assert_eq!(
        attempt(&mut tx, &format!("INSERT INTO canteiro.inbox_events(tenant_id,event_key,duty_key,kind,recipients) VALUES('{ta}','invitation:abc:created','{duty}','raised',1)")).await.as_deref(),
        Some("23505")
    );
    for change in [
        format!("UPDATE canteiro.inbox_events SET recipients=2 WHERE tenant_id='{ta}'"),
        format!("DELETE FROM canteiro.inbox_events WHERE tenant_id='{ta}'"),
    ] {
        assert!(attempt(&mut tx, &change).await.is_some(), "{change}");
    }
    tx.commit().await.unwrap();
    // Outra empresa não vê nem grava itens de A.
    let mut tx = scoped(&store, b.tenant, b.owner).await;
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.inbox_items")
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap();
    assert_eq!(seen, 0);
    assert_eq!(
        attempt(
            &mut tx,
            &item_sql(ta, Uuid::new_v4(), p, "invitation:z:w", "deadline", false)
        )
        .await
        .as_deref(),
        Some("42501")
    );
    drop(tx);
    database.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn inbox_same_event_in_two_transactions_is_recorded_once() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Pendencias corrida").await;
    let p = member(&fixture, a.tenant, "corrida").await;
    let database = fixture
        .database(TransactionLimits::new(2, 2_000, 2_000, 1_500, 3_000).unwrap())
        .await;
    let store = AuthStore::new(database.clone());
    let event = format!(
        "INSERT INTO canteiro.inbox_events(tenant_id,event_key,duty_key,kind,recipients) VALUES('{}','technical_exception:e1:requested','technical_exception:e1:decide','raised',1) ON CONFLICT DO NOTHING",
        a.tenant
    );
    let mut first = scoped(&store, a.tenant, p).await;
    let mut second = scoped(&store, a.tenant, p).await;
    let one = sqlx::raw_sql(sqlx::AssertSqlSafe(event.clone()))
        .execute(&mut *first.tx)
        .await
        .unwrap()
        .rows_affected();
    let waiting = tokio::spawn(async move {
        let n = sqlx::raw_sql(sqlx::AssertSqlSafe(event))
            .execute(&mut *second.tx)
            .await
            .unwrap()
            .rows_affected();
        second.commit().await.unwrap();
        n
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    first.commit().await.unwrap();
    let two = waiting.await.unwrap();
    assert_eq!((one, two), (1, 0));
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.inbox_events")
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
    assert_eq!(total, 1);
    database.close().await;
}

/// Revisão 015, M-2: o papel de execução não grava item com "essencial" incoerente com a
/// categoria e o impacto, nem item que já nasce fechado, encaminhado em nome de outra
/// pessoa, com ocorrências somadas ou em versão diferente de 1.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_015_inbox_insert_keeps_essential_and_initial_state_coherent() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Pendencias inclusao").await;
    let p = member(&fixture, a.tenant, "inclusao-destino").await;
    let q = member(&fixture, a.tenant, "inclusao-autor").await;
    let r = member(&fixture, a.tenant, "inclusao-terceiro").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let ta = a.tenant;
    let insert = |category: &str,
                  impact: &str,
                  essential: bool,
                  extra_cols: &str,
                  extra_vals: &str| {
        format!(
            "INSERT INTO canteiro.inbox_items(tenant_id,id,recipient_id,duty_key,category,impact,essential,source_type,source_id{extra_cols}) VALUES('{ta}','{}','{p}','invitation:{}:follow','{category}','{impact}',{essential},'invitation','{}'{extra_vals})",
            Uuid::new_v4(),
            Uuid::new_v4().simple(),
            Uuid::new_v4()
        )
    };
    let mut tx = scoped(&store, ta, q).await;
    // Essencial incoerente: aprovação, bloqueio ou prazo alto gravados como não essenciais,
    // e informativo gravado como essencial.
    for (category, impact, essential) in [
        ("approval", "normal", false),
        ("task", "blocking", false),
        ("deadline", "high", false),
        ("notice", "low", true),
    ] {
        assert_eq!(
            attempt(&mut tx, &insert(category, impact, essential, "", ""))
                .await
                .as_deref(),
            Some("23514"),
            "{category} {impact} {essential}"
        );
    }
    // Estado inicial: aberto, versão 1, uma ocorrência, sem fechamento.
    for (cols, vals) in [
        (
            ",status,closed_reason,closed_at",
            ",'resolved','source_resolved',clock_timestamp()",
        ),
        (",version", ",2"),
        (",occurrences", ",3"),
        (",muted", ",true"),
    ] {
        assert!(
            attempt(&mut tx, &insert("deadline", "normal", false, cols, vals))
                .await
                .is_some(),
            "{cols}"
        );
    }
    // Encaminhamento em nome de outra pessoa (r) recusado; em nome de quem grava (q), aceito.
    assert_eq!(
        attempt(
            &mut tx,
            &insert(
                "deadline",
                "normal",
                false,
                ",forwarded_by,forward_note",
                &format!(",'{r}','Recado fictício'")
            )
        )
        .await
        .as_deref(),
        Some("42501")
    );
    run(
        &mut tx,
        &insert(
            "deadline",
            "normal",
            false,
            ",forwarded_by,forward_note",
            &format!(",'{q}','Recado fictício'"),
        ),
    )
    .await;
    // Coerentes passam.
    run(&mut tx, &insert("approval", "high", true, "", "")).await;
    run(&mut tx, &insert("deadline", "high", true, "", "")).await;
    run(&mut tx, &insert("notice", "low", false, "", "")).await;
    tx.commit().await.unwrap();
    database.close().await;
}
