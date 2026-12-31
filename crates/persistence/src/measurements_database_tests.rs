//! Capa e cronologia das medições (issue 31; migração 0059): as funções com direitos do
//! dono não são executáveis por PUBLIC e o papel de execução só executa a de leitura das
//! evidências; as duas tabelas têm leitura por empresa forçada, nada é apagado nem
//! esvaziado, e o papel de execução não muda número, competência, anterior, valor,
//! liberação, autores nem datas de consolidação.
use super::*;

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn measurement_functions_are_not_public_and_tables_keep_their_records() {
    let fixture = Fixture::ready().await;
    let internal = [
        "canteiro.measurement_period_refusal(uuid, uuid, uuid, text, text, date, date)",
        "canteiro.measurement_last_live(uuid, uuid, uuid, integer)",
        "canteiro.guard_measurement()",
        "canteiro.guard_measurement_evidence()",
    ];
    let reads = ["canteiro.measurement_evidence_options(uuid, uuid, uuid, date, date)"];
    for f in internal.iter().chain(reads.iter()) {
        let public: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT has_function_privilege('public', '{f}', 'EXECUTE')"
        )))
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(!public, "{f} não pode ser de PUBLIC");
    }
    for (list, allowed) in [(&internal[..], false), (&reads[..], true)] {
        for f in list {
            let runtime: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT has_function_privilege('{}', '{f}', 'EXECUTE')",
                fixture.runtime_role
            )))
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
            assert_eq!(runtime, allowed, "{f}");
        }
    }
    for (table, delete) in [("measurements", false), ("measurement_evidence", true)] {
        let (rls, forced): (bool, bool) = sqlx::query_as(
            "SELECT relrowsecurity, relforcerowsecurity FROM pg_class WHERE oid = ('canteiro.' || $1)::regclass",
        )
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(rls && forced, "{table}: leitura por empresa forçada");
        for (privilege, expected) in [("DELETE", delete), ("TRUNCATE", false)] {
            let can: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT has_table_privilege('{}', 'canteiro.{table}', '{privilege}')",
                fixture.runtime_role
            )))
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
            assert_eq!(can, expected, "{table} {privilege}");
        }
    }
    let triggers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_trigger WHERE tgname IN ('measurements_no_truncate','measurement_evidence_no_truncate','guard_measurement','guard_measurement_evidence')",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(triggers, 4);
    // Papel de execução: dados da capa, situação, versão e quem decide; o resto é do banco.
    for (column, expected) in [
        ("state", true),
        ("period_start", true),
        ("physical_percent", true),
        ("number", false),
        ("competence", false),
        ("previous_id", false),
        ("period_amount", false),
        ("billing_released", false),
        ("editors", false),
        ("created_by", false),
        ("consolidated_at", false),
        ("first_consolidated_at", false),
        ("reopen_count", false),
        ("reopened_at", false),
        ("discarded_at", false),
    ] {
        let can: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT has_column_privilege('{}', 'canteiro.measurements', '{column}', 'UPDATE')",
            fixture.runtime_role
        )))
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert_eq!(can, expected, "measurements.{column}");
    }
    for column in ["label", "position", "kind", "diary_id"] {
        let can: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT has_column_privilege('{}', 'canteiro.measurement_evidence', '{column}', 'UPDATE')",
            fixture.runtime_role
        )))
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(!can, "measurement_evidence.{column}");
    }
    // Índices da cronologia: número único por contrato, um rascunho aberto e uma medição
    // viva por competência.
    for index in [
        "measurements_number",
        "measurements_open",
        "measurements_competence",
    ] {
        let unique: bool = sqlx::query_scalar(
            "SELECT indisunique FROM pg_index WHERE indexrelid = ('canteiro.' || $1)::regclass",
        )
        .bind(index)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(unique, "{index}");
    }
    fixture.cleanup().await;
}
