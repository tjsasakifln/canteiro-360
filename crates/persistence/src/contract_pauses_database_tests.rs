//! Paralisação, retomada e ajuste de prazo (issue 30; migração 0057): as funções com
//! direitos do dono não são executáveis por PUBLIC e o papel de execução só executa a de
//! leitura do diário; as cinco tabelas novas têm leitura por empresa forçada, nada é
//! apagado nem esvaziado, e o papel de execução não muda datas, dias, prazos nem
//! documentos gravados. A mensagem da contenção pela vigência diz que ampliar a vigência
//! depende de aditivo, sem outra saída.
use super::*;

const TABLES: [&str; 5] = [
    "contract_pauses",
    "contract_resume_orders",
    "contract_term_adjustments",
    "contract_pause_photos",
    "contract_pause_occurrences",
];

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn pause_functions_are_not_public_and_tables_keep_their_records() {
    let fixture = Fixture::ready().await;
    let internal = [
        "canteiro.contract_formal_end(uuid, uuid, text)",
        "canteiro.contract_pending_days(uuid, uuid, text, uuid)",
        "canteiro.contract_document_taken(uuid, uuid, uuid)",
        "canteiro.contract_front_last_execution(uuid, uuid, text)",
        "canteiro.contract_service_paused(uuid, uuid, date)",
        "canteiro.contract_pause_now(uuid, uuid, date, boolean)",
        "canteiro.contract_pause_decider(uuid, uuid, uuid, bigint, text, uuid[], numeric)",
        "canteiro.contract_pause_beyond(date, date)",
        "canteiro.contract_active_manager(uuid, uuid, uuid)",
        "canteiro.guard_contract_pause()",
        "canteiro.contract_pause_transition()",
        "canteiro.guard_contract_resume_order()",
        "canteiro.contract_resume_transition()",
        "canteiro.guard_contract_term_adjustment()",
        "canteiro.guard_contract_pause_photo()",
        "canteiro.guard_contract_pause_occurrence()",
        "canteiro.guard_field_diary_pause()",
        "canteiro.contract_document_used(uuid, uuid, uuid)",
        // Revisão 030 (0058).
        "canteiro.contract_front_reach(uuid, uuid, text, uuid, integer, boolean)",
        "canteiro.contract_pause_beyond_front(text, date, date)",
        "canteiro.guard_contract_pause_issue()",
        "canteiro.contract_refuse(text)",
    ];
    let reads = [
        "canteiro.field_diary_paused(uuid, uuid, date)",
        "canteiro.contract_front_executions(uuid, uuid)",
    ];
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
    for table in TABLES {
        let (rls, forced): (bool, bool) = sqlx::query_as(
            "SELECT relrowsecurity, relforcerowsecurity FROM pg_class WHERE oid = ('canteiro.' || $1)::regclass",
        )
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(rls && forced, "{table}: leitura por empresa forçada");
        for privilege in ["DELETE", "TRUNCATE"] {
            let can: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT has_table_privilege('{}', 'canteiro.{table}', '{privilege}')",
                fixture.runtime_role
            )))
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
            assert!(!can, "{table} {privilege}");
        }
    }
    // Papel de execução: só a situação, a versão e quem decide mudam.
    for (table, column, expected) in [
        ("contract_pauses", "state", true),
        ("contract_pauses", "start_on", false),
        ("contract_pauses", "group_code", false),
        ("contract_pauses", "physical_percent", false),
        ("contract_pauses", "formal_end_on", false),
        ("contract_pauses", "resumed_on", false),
        ("contract_pauses", "authorized_txid", false),
        ("contract_pauses", "document_id", false),
        ("contract_resume_orders", "state", true),
        ("contract_resume_orders", "resume_on", false),
        ("contract_resume_orders", "days", false),
        ("contract_resume_orders", "projected_end", false),
        ("contract_term_adjustments", "state", true),
        ("contract_term_adjustments", "days", false),
        ("contract_term_adjustments", "previous_end", false),
        ("contract_term_adjustments", "new_end", false),
        ("contract_term_adjustments", "memory", false),
        ("contract_term_adjustments", "schedule_id", false),
        ("contract_pause_photos", "taken_on", false),
        ("contract_pause_occurrences", "billing_released", false),
        ("contract_pause_occurrences", "description", false),
    ] {
        let can: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT has_column_privilege('{}', 'canteiro.{table}', '{column}', 'UPDATE')",
            fixture.runtime_role
        )))
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert_eq!(can, expected, "{table}.{column}");
    }
    // Contenção pela vigência: a mensagem do banco não oferece saída inexistente.
    let text: String = sqlx::query_scalar(
        "SELECT canteiro.contract_pause_beyond('2027-12-13'::date, '2027-12-12'::date)",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(
        text.contains("13/12/2027") && text.contains("12/12/2027"),
        "{text}"
    );
    assert!(text.contains("depende de aditivo"), "{text}");
    assert!(
        !text.contains('\u{2014}') && !text.contains('\u{2013}'),
        "{text}"
    );
    fixture.cleanup().await;
}
