//! Correção das revisões 028-fix e 029 (migração 0056): as funções novas com direitos do
//! dono não são de PUBLIC; o papel de execução só executa as duas usadas pelas políticas
//! de leitura; o resultado das tentativas de envio é só de leitura para ele, tem isolamento
//! forçado e recusa TRUNCATE; a troca de responsável é a única coluna nova que ele grava.
use super::*;

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn quality_review_functions_and_privileges_are_narrow() {
    let fixture = Fixture::ready().await;
    let internal = [
        "canteiro.quality_supplier_only(uuid, uuid)",
        "canteiro.quality_correction_count(uuid, uuid, integer)",
        "canteiro.quality_field(text)",
        "canteiro.record_quality_send_event()",
        "canteiro.guard_quality_outbox()",
        "canteiro.quality_correction_authors(uuid, uuid, integer)",
        "canteiro.quality_warning_digest(uuid, uuid)",
        "canteiro.guard_quality_warning_revision_summary()",
    ];
    let reads = [
        "canteiro.quality_nc_open_to(uuid, uuid, uuid, uuid)",
        "canteiro.quality_send_event_reader(uuid, uuid)",
        "canteiro.quality_nc_reader(uuid, uuid)",
        "canteiro.quality_warning_delivery(uuid, uuid)",
        "canteiro.quality_warning_delivery_locked(uuid, uuid)",
    ];
    let check = |sql: String| {
        let pool = fixture.admin.clone();
        async move {
            sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(sql))
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let role = fixture.runtime_role.clone();
    for f in internal.iter().chain(reads.iter()) {
        assert!(
            !check(format!(
                "SELECT has_function_privilege('public', '{f}', 'EXECUTE')"
            ))
            .await,
            "{f} não pode ser de PUBLIC"
        );
    }
    for (list, allowed) in [(&internal[..], false), (&reads[..], true)] {
        for f in list {
            let runtime = check(format!(
                "SELECT has_function_privilege('{role}', '{f}', 'EXECUTE')"
            ))
            .await;
            assert_eq!(runtime, allowed, "{f}");
        }
    }
    for (column, expected) in [
        ("responsible_id", true),
        ("reassign_reason", true),
        ("requirement", false),
        ("work_id", false),
    ] {
        let can = check(format!(
            "SELECT has_column_privilege('{role}', 'canteiro.quality_nonconformities', '{column}', 'UPDATE')"
        ))
        .await;
        assert_eq!(can, expected, "{column}");
    }
    for (privilege, expected) in [
        ("SELECT", true),
        ("INSERT", false),
        ("UPDATE", false),
        ("DELETE", false),
    ] {
        let can = check(format!(
            "SELECT has_table_privilege('{role}', 'canteiro.quality_warning_send_events', '{privilege}')"
        ))
        .await;
        assert_eq!(can, expected, "{privilege}");
    }
    let forced: bool = sqlx::query_scalar(
        "SELECT c.relrowsecurity AND c.relforcerowsecurity FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'canteiro' AND c.relname = 'quality_warning_send_events'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(forced);
    let truncate: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid \
         WHERE c.relname = 'quality_warning_send_events' AND t.tgname LIKE '%_no_truncate'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(truncate, 1);
    // Resumo sem ambiguidade: o mesmo texto partido em campos diferentes dá outro valor
    // (sem o prefixo de tamanho, os dois pares dariam "Sa;Sb;Sc;").
    let (a, b): (String, String) = sqlx::query_as(
        "SELECT canteiro.quality_field('a;Sb') || canteiro.quality_field('c'), canteiro.quality_field('a') || canteiro.quality_field('b;Sc')",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_ne!(a, b);
    let null_vs_empty: (String, String) =
        sqlx::query_as("SELECT canteiro.quality_field(NULL), canteiro.quality_field('')")
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_ne!(null_vs_empty.0, null_vs_empty.1);
    fixture.cleanup().await;
}

/// Revisão 028-fix, m-C: dados gravados sob a 0053 com a mesma imagem duas vezes na mesma
/// revisão impedem o índice único da 0054. A conferência prévia de `canteiro-db migrate`
/// conta as revisões por situação e diz a saída de cada uma, sem alterar nada; sem
/// repetição, não há bloqueio e a migração segue até a última.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn diary_duplicates_from_0053_block_the_migration_with_an_exit() {
    use crate::migration::migration_blockers;
    use sqlx::migrate::Migrator;
    use std::borrow::Cow;
    let fixture = Fixture::new().await;
    let partial = |count: usize| Migrator {
        migrations: Cow::Owned(MIGRATOR.migrations[..count].to_vec()),
        ignore_missing: MIGRATOR.ignore_missing,
        locking: MIGRATOR.locking,
        no_tx: MIGRATOR.no_tx,
        table_name: MIGRATOR.table_name.clone(),
        create_schemas: MIGRATOR.create_schemas.clone(),
    };
    let mut connection = PgConnection::connect_with(&fixture.migrator.options())
        .await
        .unwrap();
    sqlx::raw_sql("SET search_path = public")
        .execute(&mut connection)
        .await
        .unwrap();
    initialize_environment(&mut connection, DatabaseEnvironment::Test)
        .await
        .unwrap();
    partial(53).run(&mut connection).await.unwrap();
    connection.close().await.unwrap();
    // Três revisões, uma em cada situação, cada uma com a mesma imagem em dois documentos,
    // gravadas fora das regras (sem gatilhos nem chaves estrangeiras), como a 0053 permitia.
    let (t, author, checker) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut sql = String::from("BEGIN; SET LOCAL session_replication_role = replica;");
    for (state, extra) in [
        ("draft", "NULL,NULL,NULL,NULL,NULL,NULL,NULL"),
        (
            "in_review",
            "'clear','clear','dry',$A,clock_timestamp(),NULL,NULL",
        ),
        (
            "confirmed",
            "'clear','clear','dry',$A,clock_timestamp(),$C,clock_timestamp()",
        ),
    ] {
        let revision = Uuid::new_v4();
        let extra = extra
            .replace("$A", &format!("'{author}'"))
            .replace("$C", &format!("'{checker}'"));
        sql.push_str(&format!(
            "INSERT INTO canteiro.field_diary_revisions(tenant_id,id,diary_id,number,state,weather_morning,weather_afternoon,site_condition,submitted_by,submitted_at,confirmed_by,confirmed_at,editors,created_by,updated_by) VALUES('{t}','{revision}',gen_random_uuid(),1,'{state}',{extra},ARRAY['{author}']::uuid[],'{author}','{author}');"
        ));
        for position in [1, 2] {
            sql.push_str(&format!(
                "INSERT INTO canteiro.field_diary_photos(tenant_id,id,revision_id,position,document_id,document_version_id,sha256,caption,place,coordinate_source,created_by) VALUES('{t}',gen_random_uuid(),'{revision}',{position},gen_random_uuid(),gen_random_uuid(),sha256('foto fictícia'::bytea),'Foto fictícia','Bloco A','absent','{author}');"
            ));
        }
    }
    sql.push_str(" COMMIT");
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&fixture.admin)
        .await
        .unwrap();
    let photos = || {
        let admin = fixture.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM canteiro.field_diary_photos")
                .fetch_one(&admin)
                .await
                .unwrap()
        }
    };
    let blockers = migration_blockers(&fixture.migrator).await.unwrap();
    assert_eq!(blockers.len(), 1, "{blockers:?}");
    let text = &blockers[0];
    for part in [
        "A migração 0054 não pode ser aplicada: 3 revisão(ões)",
        "Nada foi alterado.",
        "Em rascunho (1): retire a foto repetida",
        "Em conferência (1): quem confere devolve a revisão ao rascunho",
        "Confirmadas (1): a revisão confirmada é definitiva e o sistema não a altera",
        "Depois, rode a migração de novo.",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(
        !text.contains("canteiro.") && !text.contains('\u{2014}'),
        "{text}"
    );
    assert_eq!(photos().await, 6);
    // A conferência não muda o isolamento das tabelas.
    let forced: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_class WHERE oid IN ('canteiro.field_diary_photos'::regclass, 'canteiro.field_diary_revisions'::regclass) AND relforcerowsecurity")
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
    assert_eq!(forced, 2);
    // Sem repetição, não há bloqueio e a migração segue até a última.
    sqlx::raw_sql("BEGIN; SET LOCAL session_replication_role = replica; DELETE FROM canteiro.field_diary_photos WHERE position = 2; COMMIT")
        .execute(&fixture.admin)
        .await
        .unwrap();
    assert!(
        migration_blockers(&fixture.migrator)
            .await
            .unwrap()
            .is_empty()
    );
    migrate(
        &fixture.migrator,
        &fixture.runtime,
        DatabaseEnvironment::Test,
    )
    .await
    .expect("sem repetição, a migração segue");
    let last: i64 =
        sqlx::query_scalar("SELECT max(version) FROM public._sqlx_migrations WHERE success")
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_eq!(last, MIGRATOR.migrations.last().unwrap().version);
    // Já migrado, a conferência não se aplica.
    assert!(
        migration_blockers(&fixture.migrator)
            .await
            .unwrap()
            .is_empty()
    );
    fixture.cleanup().await;
}
