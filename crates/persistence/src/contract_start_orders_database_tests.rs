//! Ordem de início (issue 27; migrações 0051 e 0052): o término calculado pelo banco é o mesmo do
//! domínio nos exemplos de CT-05 e da política C360-ORDEM-INICIO-1; as funções com
//! direitos do dono não são executáveis por PUBLIC e o papel de execução só executa as
//! duas de leitura, que conferem empresa e vínculo.
use super::*;
use canteiro_domain::contract::{TermUnit, execution_term};
use std::str::FromStr;

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn start_order_term_matches_the_domain_and_functions_are_not_public() {
    let fixture = Fixture::ready().await;
    let cases = [
        ("2026-03-01", 10, "days"),
        ("2027-01-31", 1, "months"),
        ("2027-01-31", 2, "months"),
        ("2028-01-31", 1, "months"),
        ("2026-12-31", 12, "months"),
        ("2026-02-28", 3660, "days"),
        ("2026-05-31", 120, "months"),
    ];
    for (start, quantity, unit) in cases {
        let db: Option<String> =
            sqlx::query_scalar("SELECT canteiro.contract_term_end($1::date, $2, $3)::text")
                .bind(start)
                .bind(quantity)
                .bind(unit)
                .fetch_one(&fixture.admin)
                .await
                .unwrap();
        let u = TermUnit::parse(unit).unwrap();
        let expected = execution_term(
            CivilDate::from_str(start).unwrap(),
            u32::try_from(quantity).unwrap(),
            u,
        )
        .unwrap()
        .end
        .to_string();
        assert_eq!(
            db.as_deref(),
            Some(expected.as_str()),
            "{start} {quantity} {unit}"
        );
    }
    // Exemplos da regra: OS em 01/03 com 10 dias termina em 11/03; 31/01 + 1 mês civil é
    // 28/02, não 02/03.
    let end = |s: &'static str, q: i32, u: &'static str| {
        let pool = fixture.admin.clone();
        async move {
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT canteiro.contract_term_end($1::date, $2, $3)::text",
            )
            .bind(s)
            .bind(q)
            .bind(u)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        end("2026-03-01", 10, "days").await.as_deref(),
        Some("2026-03-11")
    );
    assert_eq!(
        end("2027-01-31", 1, "months").await.as_deref(),
        Some("2027-02-28")
    );
    // Fora dos limites do prazo, nenhum término: a restrição da tabela recusa.
    for (q, u) in [(0, "days"), (3661, "days"), (121, "months"), (1, "years")] {
        assert_eq!(end("2026-03-01", q, u).await, None, "{q} {u}");
    }
    let internal = [
        "canteiro.contract_start_scopes(uuid, uuid)",
        "canteiro.contract_start_technical_ok(uuid, uuid, date)",
        "canteiro.contract_start_now(uuid, uuid, date)",
        "canteiro.contract_document_used(uuid, uuid, uuid)",
        "canteiro.guard_contract_start_order()",
        "canteiro.contract_start_transition()",
        // Migração 0052 (correção das revisões 026-fix e 027).
        "canteiro.guard_contract_schedule_start()",
        "canteiro.guard_quotation_decision_origin()",
        // Migração 0054 (correção das revisões 027-fix e 028).
        "canteiro.contract_last_status_on(uuid, uuid)",
    ];
    let reads = [
        "canteiro.contract_start_checks(uuid, uuid)",
        "canteiro.contract_term_end(date, integer, text)",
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
    // Papel de execução: sem apagar e sem mudar número, datas, prazo ou documento.
    for (column, expected) in [
        ("state", true),
        ("number", false),
        ("start_date", false),
        ("end_date", false),
        ("term_quantity", false),
        ("document_id", false),
        ("authorized_txid", false),
        ("authorized_at", false),
    ] {
        let can: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT has_column_privilege('{}', 'canteiro.contract_start_orders', '{column}', 'UPDATE')",
            fixture.runtime_role
        )))
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert_eq!(can, expected, "{column}");
    }
    let delete: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT has_table_privilege('{}', 'canteiro.contract_start_orders', 'DELETE')",
        fixture.runtime_role
    )))
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(!delete);
    fixture.cleanup().await;
}
