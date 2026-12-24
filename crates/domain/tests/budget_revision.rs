//! Regras puras de revisão, cópia, duplicação e atualização de preços (issue 20; decisão
//! 0018; `C360-ATUALIZACAO-1`).
use canteiro_domain::budget_revision::*;
use canteiro_domain::decimal::{ExactDecimal, Quantity, UnitPrice};

fn d(v: &str) -> ExactDecimal {
    v.parse().unwrap()
}
fn q(v: &str) -> Quantity {
    Quantity::new(d(v)).unwrap()
}
fn pu(v: &str) -> UnitPrice {
    UnitPrice::new(d(v)).unwrap()
}

#[test]
fn duplicate_keeps_ten_and_update_uses_eleven_from_the_edition() {
    // ORC07: preço original 10,00 e nova tabela 11,00.
    let found = CatalogMatch::Found {
        unit: "m²",
        price: pu("11"),
    };
    let (kept, outcome) =
        copied_price(RevisionMode::Duplicate, "m²", q("2"), pu("10"), found).unwrap();
    assert_eq!(outcome, CopyOutcome::Kept);
    assert_eq!(kept.price_after, pu("10"));
    assert_eq!(kept.total_after.value(), d("20"));
    assert!(!kept.changed());
    let (updated, outcome) =
        copied_price(RevisionMode::Update, "m²", q("2"), pu("10"), found).unwrap();
    assert_eq!(outcome, CopyOutcome::Updated);
    assert_eq!(updated.price_after, pu("11"));
    assert_eq!(updated.total_after.value(), d("22"));
    assert_eq!(updated.difference().unwrap(), d("2"));
}

#[test]
fn update_keeps_the_price_when_the_edition_lacks_the_code_or_the_unit() {
    let (c, o) = copied_price(
        RevisionMode::Update,
        "m²",
        q("1"),
        pu("10"),
        CatalogMatch::Missing,
    )
    .unwrap();
    assert_eq!((o, c.price_after), (CopyOutcome::NotInEdition, pu("10")));
    let (c, o) = copied_price(
        RevisionMode::Update,
        "m²",
        q("1"),
        pu("10"),
        CatalogMatch::Found {
            unit: "m³",
            price: pu("99"),
        },
    )
    .unwrap();
    assert_eq!((o, c.price_after), (CopyOutcome::OtherUnit, pu("10")));
}

#[test]
fn factor_one_point_ten_turns_one_hundred_into_one_hundred_ten() {
    // ORC21: fator 1,10 sobre item de 100,00.
    let f = informed_factor(d("1.10")).unwrap();
    let c = factor_change(q("1"), pu("100"), f).unwrap();
    assert_eq!(c.price_after, pu("110"));
    assert_eq!(c.total_after.value(), d("110"));
}

#[test]
fn price_rounds_once_to_six_places_away_from_zero_and_total_truncates() {
    // 0,335 × 1,0000015 = 0,3350005025 → 0,335001 (arredondar6, sobe por passar da metade).
    let f = informed_factor(d("1.0000015")).unwrap();
    assert_eq!(updated_price(pu("0.335"), f).unwrap(), pu("0.335001"));
    // Empate exato: 0,000001 × 1,5 = 0,0000015 → 0,000002 (afasta de zero).
    let f = informed_factor(d("1.5")).unwrap();
    assert_eq!(updated_price(pu("0.000001"), f).unwrap(), pu("0.000002"));
    // Total da linha truncado: 3,333333 × 0,335001 = 1,116669... → 1,11.
    let c = factor_change(
        q("3.333333"),
        pu("0.335"),
        informed_factor(d("1.0000015")).unwrap(),
    )
    .unwrap();
    assert_eq!(c.total_after.value(), d("1.11"));
    // Ordem das operações: o preço é arredondado antes de multiplicar pela quantidade.
    // 1.000.000 × arredondar6(0,000001 × 1,5) = 2,00, e não truncar2(1.000.000 × 0,0000015)
    // = 1,50.
    let c = factor_change(
        q("1000000"),
        pu("0.000001"),
        informed_factor(d("1.5")).unwrap(),
    )
    .unwrap();
    assert_eq!(c.total_after.value(), d("2"));
}

#[test]
fn factor_outside_zero_to_ten_or_with_eleven_places_is_refused() {
    for bad in ["0", "-1", "10.0000000001", "11"] {
        assert_eq!(
            informed_factor(d(bad)).unwrap_err(),
            PriceUpdateError::FactorRange,
            "{bad}"
        );
    }
    assert_eq!(
        informed_factor(d("1.00000000001")).unwrap_err(),
        PriceUpdateError::FactorScale
    );
    assert!(informed_factor(d("10")).is_ok());
    assert!(informed_factor(d("0.0000000001")).is_ok());
}

#[test]
fn index_factor_divides_and_rounds_to_ten_places() {
    // 105 ÷ 100 = 1,05.
    assert_eq!(index_factor(d("100"), d("105")).unwrap().value(), d("1.05"));
    // 2 ÷ 3 = 0,66666666666… → 0,6666666667.
    assert_eq!(
        index_factor(d("3"), d("2")).unwrap().value(),
        d("0.6666666667")
    );
    for (base, current) in [("0", "1"), ("1", "0"), ("1", "11"), ("-1", "1")] {
        assert_eq!(
            index_factor(d(base), d(current)).unwrap_err(),
            PriceUpdateError::IndexRange,
            "{base} {current}"
        );
    }
}

#[test]
fn update_beyond_the_unit_price_limit_is_refused_not_saturated() {
    let f = informed_factor(d("10")).unwrap();
    assert_eq!(
        updated_price(pu("99999999999999.999999"), f).unwrap_err(),
        PriceUpdateError::Overflow
    );
}

#[test]
fn sums_are_exact_and_months_are_parsed_strictly() {
    // 0,01 × 1,5 = 0,015 (preço com 6 casas); total da linha truncado a 0,01.
    let a = factor_change(q("1"), pu("0.01"), informed_factor(d("1.5")).unwrap()).unwrap();
    let b = factor_change(q("1"), pu("0.02"), informed_factor(d("1.5")).unwrap()).unwrap();
    assert_eq!(a.price_after, pu("0.015"));
    let (before, after) = sum_changes(&[a, b]).unwrap();
    assert_eq!((before.value(), after.value()), (d("0.03"), d("0.04")));
    assert_eq!(parse_month("03/2026"), Some((2026, 3)));
    assert_eq!(parse_month("2026-03"), Some((2026, 3)));
    for bad in ["13/2026", "3/26", "", "00/2026", "2026/03", "03-2026x"] {
        assert_eq!(parse_month(bad), None, "{bad}");
    }
}

#[test]
fn labels_are_plain_portuguese() {
    assert_eq!(RevisionMode::Duplicate.label(), "Duplicada mantendo preços");
    assert_eq!(PriceScope::All.label(), "Todos os serviços da revisão");
    assert_eq!(RevisionMode::parse("update"), Some(RevisionMode::Update));
    assert_eq!(PriceBasis::parse("x"), None);
}
