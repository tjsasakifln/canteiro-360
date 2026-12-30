//! Diário de obra (issue 28; migração 0053): as funções com direitos do dono não são
//! executáveis por PUBLIC; o papel de execução só executa as duas de leitura e as duas das
//! políticas de leitura, que conferem empresa, pessoa e Consultar na obra; não apaga folha nem revisão e não muda número,
//! obra, data, motivo nem autoria; as tabelas recusam TRUNCATE e têm isolamento forçado.
use super::*;

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn field_diary_functions_and_privileges_are_narrow() {
    let fixture = Fixture::ready().await;
    let internal = [
        "canteiro.field_diary_contracts(uuid, uuid)",
        "canteiro.field_diary_first_start(uuid, uuid)",
        "canteiro.field_diary_linked(uuid, uuid, uuid)",
        "canteiro.field_diary_revision_work(uuid, uuid)",
        "canteiro.field_diary_ready(uuid, uuid)",
        "canteiro.guard_field_diary()",
        "canteiro.check_field_diary_revision()",
        "canteiro.guard_field_diary_revision()",
        "canteiro.guard_field_diary_content()",
    ];
    // Leituras e funções das políticas de leitura (avaliadas como o papel de execução):
    // todas conferem a empresa da sessão, a pessoa e Consultar na obra.
    let reads = [
        "canteiro.field_diary_start(uuid, uuid)",
        "canteiro.field_diary_services(uuid, uuid)",
        "canteiro.field_diary_can(uuid, uuid, text)",
        "canteiro.field_diary_reader(uuid, uuid)",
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
    for (table, column, expected) in [
        ("field_diaries", "last_number", true),
        ("field_diaries", "version", true),
        ("field_diaries", "work_id", false),
        ("field_diaries", "diary_date", false),
        ("field_diaries", "created_by", false),
        ("field_diary_revisions", "state", true),
        ("field_diary_revisions", "notes", true),
        ("field_diary_revisions", "number", false),
        ("field_diary_revisions", "reason", false),
        ("field_diary_revisions", "editors", false),
        ("field_diary_revisions", "created_by", false),
        ("field_diary_revisions", "confirmed_at", false),
        ("field_diary_photos", "latitude", false),
        ("field_diary_photos", "coordinate_source", false),
        ("field_diary_photos", "document_id", false),
        ("field_diary_teams", "quantity", false),
    ] {
        let can = check(format!(
            "SELECT has_column_privilege('{role}', 'canteiro.{table}', '{column}', 'UPDATE')"
        ))
        .await;
        assert_eq!(can, expected, "{table}.{column}");
    }
    for (table, delete) in [
        ("field_diaries", false),
        ("field_diary_revisions", false),
        ("field_diary_teams", true),
        ("field_diary_photos", true),
    ] {
        let can = check(format!(
            "SELECT has_table_privilege('{role}', 'canteiro.{table}', 'DELETE')"
        ))
        .await;
        assert_eq!(can, delete, "{table}");
    }
    let forced: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'canteiro' AND c.relname LIKE 'field_diar%' AND c.relkind = 'r' \
         AND c.relrowsecurity AND c.relforcerowsecurity",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(forced, 7);
    let truncate: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid \
         WHERE c.relname LIKE 'field_diar%' AND t.tgname LIKE '%_no_truncate'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(truncate, 7);
    fixture.cleanup().await;
}
