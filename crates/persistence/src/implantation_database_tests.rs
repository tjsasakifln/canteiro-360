//! #60. Defesas do banco para a implantação: RLS forçada, histórico imutável,
//! funções sem execução pública e guarda de novos atos nas tabelas de obra.
use super::*;

const TABLES: [&str; 5] = [
    "implantation_batches",
    "implantation_lines",
    "implantation_results",
    "implantation_approvals",
    "implantation_events",
];

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn implantation_tables_force_rls_refuse_rewrite_and_guard_new_acts() {
    let fixture = Fixture::ready().await;
    for table in TABLES {
        let (rls, forced): (bool, bool) = sqlx::query_as(
            "SELECT relrowsecurity,relforcerowsecurity FROM pg_class WHERE oid=('canteiro.'||$1)::regclass",
        )
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(rls && forced, "{table} sem RLS forçada");
        let (update, delete): (bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege($1,('canteiro.'||$2)::regclass,'UPDATE'),
                    has_table_privilege($1,('canteiro.'||$2)::regclass,'DELETE')",
        )
        .bind(&fixture.runtime_role)
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(
            !update && !delete,
            "{table} alterável pelo papel de execução"
        );
        // Nem o administrador reescreve o histórico: o gatilho recusa.
        let error = sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DELETE FROM canteiro.{table}")))
            .execute(&fixture.admin)
            .await
            .unwrap_err();
        assert!(!sql_state(&error).is_empty());
    }
    let public: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_proc p WHERE p.pronamespace='canteiro'::regnamespace
           AND p.proname LIKE 'implantation_%' AND has_function_privilege('public',p.oid,'EXECUTE')",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(public, 0, "função de implantação executável por PUBLIC");
    let guarded: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::TEXT FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid
         WHERE t.tgname='implantation_act_guard' ORDER BY 1",
    )
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        guarded,
        [
            "authorized_requests",
            "contract_amendments",
            "measurement_versions",
            "pre_amendment_versions"
        ]
    );
    // Sem lote, a guarda não bloqueia e a data de corte é vazia.
    let (open, cutoff): (bool, Option<time::Date>) = sqlx::query_as(
        "SELECT canteiro.implantation_open($1,$2,NULL),canteiro.implantation_cutoff($1,$2,$3)",
    )
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(!open && cutoff.is_none());
    fixture.cleanup().await;
}
