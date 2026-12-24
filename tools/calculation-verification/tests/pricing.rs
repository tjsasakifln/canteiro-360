//! Vetores independentes da política C360-PRECO-1 (issue 17, revisão 017, I-7). Os
//! valores esperados foram calculados à mão a partir de docs/regras/calculos.md §3.1 e
//! ficam só no documento; o adaptador chama o domínio real e nunca lê `expected`.
use canteiro_calculation_verification::{run_case, verify_calculation_vector};
use serde_json::Value;

const VECTORS: &str = include_str!("../../../docs/validacao/issue-017/vetores-preco.json");

fn check(rule: &str) -> usize {
    let document: Value = serde_json::from_str(VECTORS).unwrap();
    assert_eq!(document["policy"], "C360-PRECO-1");
    let mut count = 0;
    for case in document["vectors"].as_array().unwrap() {
        if case["rule"] != rule {
            continue;
        }
        let actual = run_case(case);
        assert_eq!(actual, case["expected"], "{}", case["id"]);
        // O mesmo resultado pela entrada usada no navegador.
        assert_eq!(
            verify_calculation_vector(&case.to_string()),
            actual.to_string(),
            "{}",
            case["id"]
        );
        count += 1;
    }
    count
}

#[test]
fn pu_follows_bdi_and_discount_rounded_once() {
    assert_eq!(check("pu"), 3);
}

#[test]
fn hundred_percent_discount_marks_free_and_zero_cost_does_not() {
    assert_eq!(check("gratuito"), 2);
}

#[test]
fn selling_price_receives_the_discount_but_not_the_bdi() {
    assert_eq!(check("preco_de_venda"), 2);
}

#[test]
fn ranges_and_signs_are_refused() {
    assert_eq!(check("faixas"), 3);
}

#[test]
fn incidence_has_a_declared_base_in_topological_order_without_cycles() {
    assert_eq!(check("incidencia"), 3);
}

#[test]
fn charges_apply_only_to_labor_and_are_not_reapplied_when_incorporated() {
    assert_eq!(check("encargos"), 2);
}

#[test]
fn crew_cost_is_divided_by_productivity() {
    assert_eq!(check("equipe"), 2);
}

#[test]
fn transport_uses_tonne_kilometres_and_confirmed_metres() {
    assert_eq!(check("transporte"), 3);
}

#[test]
fn unit_conversion_is_explicit_and_rounded_once() {
    assert_eq!(check("conversao"), 3);
}

#[test]
fn child_enters_by_direct_cost_and_selling_price_cannot_compose() {
    assert_eq!(check("filha"), 2);
}

#[test]
fn informed_cost_replaces_the_formula() {
    assert_eq!(check("custo_informado"), 1);
}

#[test]
fn line_values_keep_ten_places_and_the_direct_cost_six() {
    assert_eq!(check("arredondamento"), 1);
}

#[test]
fn every_vector_belongs_to_a_tested_rule() {
    let document: Value = serde_json::from_str(VECTORS).unwrap();
    let rules = [
        "pu",
        "gratuito",
        "preco_de_venda",
        "faixas",
        "incidencia",
        "encargos",
        "equipe",
        "transporte",
        "conversao",
        "filha",
        "custo_informado",
        "arredondamento",
    ];
    let vectors = document["vectors"].as_array().unwrap();
    assert!(
        vectors
            .iter()
            .all(|v| rules.contains(&v["rule"].as_str().unwrap()))
    );
    assert_eq!(vectors.len(), 27);
}
