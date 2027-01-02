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
    // 0065: a decomposição e o cronograma aprovado ficam presos ao lote vivo,
    // e títulos do contrato tomam a trava que aceite e reversão esperam.
    let extra: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::TEXT||':'||t.tgname FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid
         WHERE t.tgname IN ('implantation_plan_guard','implantation_title_lock') ORDER BY 1",
    )
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        extra,
        [
            "contract_execution_schedule_approvals:implantation_plan_guard",
            "contract_global_plans:implantation_plan_guard",
            "financial_titles:implantation_title_lock"
        ]
    );
    // O mesmo arquivo pode voltar depois de descarte ou reversão: não há
    // unicidade por SHA-256; a guarda da carga impede dois lotes vivos.
    let unique_sha: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint WHERE conrelid='canteiro.implantation_batches'::regclass
           AND contype='u' AND pg_get_constraintdef(oid) LIKE '%sha256%'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(unique_sha, 0);
    // 0069: a função sem uso saiu do banco, e a fila da obra é tomada com as
    // colunas da linha, sem serializá-la inteira.
    let (plan_gone, direct_columns): (bool, bool) = sqlx::query_as(
        "SELECT to_regprocedure('canteiro.implantation_plan_versions(uuid,uuid)') IS NULL,
                (SELECT prosrc NOT LIKE '%to_jsonb%' AND prosrc LIKE '%NEW.contract_id%'
                   FROM pg_proc WHERE oid='canteiro.chain_lock_first()'::regprocedure)",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(plan_gone);
    assert!(direct_columns);
    // 0067: pedidos de medição e versões de medição tomam a fila da obra antes
    // de qualquer trava do contrato; o gatilho dispara antes dos demais.
    let first: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::TEXT||':'||(SELECT t2.tgname FROM pg_trigger t2 WHERE t2.tgrelid=c.oid
             AND NOT t2.tgisinternal ORDER BY t2.tgname LIMIT 1)
           FROM pg_class c WHERE c.oid IN ('canteiro.authorized_requests'::regclass,'canteiro.measurement_versions'::regclass)
          ORDER BY 1",
    )
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        first,
        [
            "authorized_requests:chain_lock_first",
            "measurement_versions:chain_lock_first"
        ]
    );
    let (runtime_revertible, public_revertible): (bool, bool) = sqlx::query_as(
        "SELECT has_function_privilege($1,'canteiro.implantation_revertible(uuid,uuid)','EXECUTE'),
                has_function_privilege('public','canteiro.implantation_revertible(uuid,uuid)','EXECUTE')",
    )
    .bind(&fixture.runtime_role)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(runtime_revertible && !public_revertible);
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
