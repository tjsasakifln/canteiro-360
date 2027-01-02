//! #61. Defesas do banco para integrações: RLS forçada, histórico imutável,
//! funções protegidas sem execução pública e diretório de chaves fechado.
use super::*;

const TABLES: [&str; 12] = [
    "integration_connections",
    "integration_events",
    "integration_secrets",
    "integration_calls",
    "external_operations",
    "external_attempts",
    "signature_requests",
    "webhook_receipts",
    "signature_events",
    "organization_exports",
    "organization_export_downloads",
    "integration_mail_attempts",
];

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn integration_tables_force_rls_refuse_rewrite_and_hide_directory() {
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
        let (update, delete, truncate): (bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege($1,('canteiro.'||$2)::regclass,'UPDATE'),
                    has_table_privilege($1,('canteiro.'||$2)::regclass,'DELETE'),
                    has_table_privilege($1,('canteiro.'||$2)::regclass,'TRUNCATE')",
        )
        .bind(&fixture.runtime_role)
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(
            !update && !delete && !truncate,
            "{table} alterável pelo papel de execução"
        );
        let error = sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DELETE FROM canteiro.{table}")))
            .execute(&fixture.admin)
            .await
            .unwrap_err();
        assert!(!sql_state(&error).is_empty());
    }
    // As tentativas externas só entram pelas funções da fila.
    let insert_attempt: bool =
        sqlx::query_scalar("SELECT has_table_privilege($1,'canteiro.external_attempts','INSERT')")
            .bind(&fixture.runtime_role)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert!(!insert_attempt);
    for table in [
        "external_queue",
        "integration_keys",
        "signature_watch",
        "integration_mail_queue",
    ] {
        let any: bool = sqlx::query_scalar(
            "SELECT has_table_privilege($1,('canteiro_meta.'||$2)::regclass,'SELECT,INSERT,UPDATE,DELETE')",
        )
        .bind(&fixture.runtime_role)
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(!any, "{table} acessível pelo papel de execução");
    }
    let public: Vec<String> = sqlx::query_scalar(
        "SELECT p.oid::regprocedure::TEXT FROM pg_proc p
         WHERE p.pronamespace IN ('canteiro'::regnamespace,'canteiro_meta'::regnamespace)
           AND (p.proname LIKE 'integration_%' OR p.proname LIKE '%external_%' OR p.proname LIKE '%signature%'
                OR p.proname LIKE 'webhook_%' OR p.proname LIKE 'organization_export%' OR p.proname='register_integration_key'
                OR p.proname LIKE '%integration_mail%')
           AND has_function_privilege('public',p.oid,'EXECUTE') ORDER BY 1",
    )
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert!(public.is_empty(), "executáveis por PUBLIC: {public:?}");
    let (record, register, credential): (bool, bool, bool) = sqlx::query_as(
        "SELECT has_function_privilege($1,'canteiro_meta.record_external_attempt(canteiro_meta.external_queue,text,text,text)','EXECUTE'),
                has_function_privilege($1,'canteiro_meta.register_integration_key()','EXECUTE'),
                has_function_privilege($1,'canteiro_meta.integration_credential(text,bytea)','EXECUTE')",
    )
    .bind(&fixture.runtime_role)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(!record && !register && credential);
    // Prefixo inexistente e identificador malformado não devolvem nada.
    let none: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM canteiro_meta.integration_credential('aaaaaaaaaaaa',decode(repeat('00',32),'hex')))
              + (SELECT count(*) FROM canteiro_meta.webhook_connection('cx_%'))",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(none, 0);
    let guards: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::TEXT FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid
         WHERE t.tgname LIKE '%_guard' AND c.relname=ANY($1) ORDER BY 1",
    )
    .bind(TABLES.map(str::to_owned).to_vec())
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        guards,
        [
            "external_attempts",
            "external_operations",
            "integration_connections",
            "integration_events",
            "integration_secrets",
            "organization_exports",
            "signature_events",
            "signature_requests"
        ]
    );
    fixture.cleanup().await;
}

/// A exportação é lista de permissão: toda tabela da empresa precisa estar na
/// lista de incluídas ou na de excluídas com motivo. Tabela nova sem decisão
/// faz este teste falhar, em vez de entrar ou sumir sem ninguém ver.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn every_company_table_has_an_export_decision() {
    use canteiro_domain::integrations::{EXPORT_INCLUDED, export_excluded, export_included};
    let fixture = Fixture::ready().await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::TEXT FROM pg_class c JOIN pg_attribute a ON a.attrelid=c.oid
         WHERE c.relnamespace='canteiro'::regnamespace AND c.relkind='r' AND a.attname='tenant_id' AND NOT a.attisdropped
         ORDER BY 1",
    )
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    let undecided: Vec<&String> = tables
        .iter()
        .filter(|t| !export_included(t) && export_excluded(t).is_none())
        .collect();
    assert!(
        undecided.is_empty(),
        "sem decisão de exportação: {undecided:?}"
    );
    let both: Vec<&String> = tables
        .iter()
        .filter(|t| export_included(t) && export_excluded(t).is_some())
        .collect();
    assert!(both.is_empty(), "incluída e excluída: {both:?}");
    let missing: Vec<&&str> = EXPORT_INCLUDED
        .iter()
        .filter(|t| !tables.iter().any(|x| x == *t))
        .collect();
    assert!(missing.is_empty(), "incluída sem tabela: {missing:?}");
    fixture.cleanup().await;
}
