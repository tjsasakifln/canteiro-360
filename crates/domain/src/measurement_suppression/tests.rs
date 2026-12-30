use super::*;
use crate::{
    contracts::{AdjustmentMode, ContractRegime},
    measurement_adjustment::{
        AdjustmentBase, AdjustmentDocument, AdjustmentWindow, IndexQuality, IndexTerms,
        Observation, ObservationInput, Series, calculate,
    },
    measurement_calculation::{
        AccumulatedInput, MeasurementInput, MeasurementInputLine,
        tests::{contract, entity, line},
    },
    units::MeasureUnit,
};
use std::collections::{BTreeMap, BTreeSet};

fn d(v: &str) -> CivilDate {
    v.parse().unwrap()
}
fn m(v: &str) -> Money {
    v.parse().unwrap()
}
fn basis(lines: Vec<crate::budgets::BudgetLine>) -> MeasurementBasis {
    MeasurementBasis::from_contract(
        &contract(ContractRegime::UnitPrice, lines, vec![]),
        entity(6),
        3,
        None,
    )
    .unwrap()
}
fn input(basis: &MeasurementBasis, values: &[(usize, &str)]) -> MeasurementInput {
    MeasurementInput {
        lines: values
            .iter()
            .map(|(i, v)| MeasurementInputLine {
                id: basis.lines[*i].id.clone(),
                accumulated: AccumulatedInput::Quantity {
                    value: v.parse().unwrap(),
                    unit: MeasureUnit::Unit,
                },
            })
            .collect(),
    }
}
/// Índice 100 na base; o ciclo vigente define o fator do período.
fn adjusted(result: &MeasurementResult, on: &str, index: &str) -> AdjustmentCalculation {
    let day = d(on);
    let month = d(&format!("{}-01", &on[..7]));
    let observation = |competence: CivilDate, value: &str| Observation {
        value: ObservationInput {
            source: "Série".into(),
            competence,
            value: value.parse().unwrap(),
            quality: IndexQuality::Published,
            published_on: competence,
        },
        revision: 1,
        document: AdjustmentDocument {
            id: entity(50),
            version: 1,
            sha256: "a".repeat(64),
        },
    };
    let terms = IndexTerms {
        source: "Série".into(),
        price_base_on: d("2024-01-10"),
        reference_on: format!("2025{}", &on[4..7])
            .parse::<String>()
            .map(|v| d(&format!("{v}-01")))
            .unwrap(),
        interval_months: 12,
        allow_negative: false,
    };
    let series = Series::from([
        (
            ("Série".into(), d("2024-01-01")),
            observation(d("2024-01-01"), "100"),
        ),
        (("Série".into(), month), observation(month, index)),
    ]);
    let bases = result
        .lines
        .iter()
        .filter(|l| l.period_amount.value() > ExactDecimal::ZERO)
        .map(|l| AdjustmentBase {
            id: format!("{}:ajuste:x", l.id),
            label: l.label.clone(),
            service_id: None,
            terms: terms.clone(),
            base: l.period_amount,
        })
        .collect::<Vec<_>>();
    calculate(
        AdjustmentMode::PerWork,
        AdjustmentWindow {
            starts_on: day,
            ends_on: day,
            measurement_version: 1,
            review_version: Some(1),
        },
        &bases,
        &series,
        &BTreeMap::new(),
    )
    .unwrap()
}
fn period<'a>(
    n: u8,
    position: &'a MeasurementResult,
    adjustment: &'a AdjustmentCalculation,
) -> RecognizedPeriod<'a> {
    RecognizedPeriod {
        measurement: entity(n),
        version: 4,
        sequence: i64::from(n),
        ends_on: d("2026-01-31"),
        position,
        adjustment,
    }
}
fn cut(basis: &MeasurementBasis, i: usize, to: &str) -> SuppressionInput {
    SuppressionInput {
        line: basis.lines[i].id.clone(),
        accumulated: to.parse().unwrap(),
        reason: "Contagem corrigida".into(),
    }
}

#[test]
fn approved_lot_nets_150_and_its_absence_requires_200() {
    let b = basis(vec![
        line("a", "Obra", "100", "10"),
        line("b", "Obra", "100", "20"),
    ]);
    let first = b.calculate(&input(&b, &[(0, "20")]), None).unwrap();
    let none = AdjustmentCalculation::not_applicable(AdjustmentWindow {
        starts_on: d("2026-01-01"),
        ends_on: d("2026-01-31"),
        measurement_version: 1,
        review_version: None,
    });
    let lot = propose(
        &b,
        &[period(20, &first, &none)],
        entity(21),
        2,
        &[cut(&b, 0, "15")],
    )
    .unwrap();
    assert_eq!((lot.service, lot.adjustment), (m("-50"), m("0")));
    let data = input(&b, &[(1, "10")]);
    assert_eq!(b.calculate(&data, Some(&first)).unwrap().total, m("200"));
    let net = b
        .calculate_corrected(&data, Some(&first), &BTreeSet::new(), &lot.positions())
        .unwrap();
    assert_eq!(net.total, m("150"));
    assert_eq!(net.accumulated, m("350"));
    assert_eq!(net.lines[0].remaining_amount, m("850"));
    // Outra execução da linha suprimida no mesmo período é recusada.
    assert_eq!(
        b.calculate_corrected(
            &input(&b, &[(0, "18")]),
            Some(&first),
            &BTreeSet::new(),
            &lot.positions()
        ),
        Err(MeasurementError::Suppression)
    );
}

#[test]
fn reversal_uses_the_original_cycle_never_the_current_index() {
    let b = basis(vec![
        line("a", "Obra", "1000", "10"),
        line("b", "Obra", "1000", "10"),
    ]);
    let first = b.calculate(&input(&b, &[(0, "100")]), None).unwrap();
    let old = adjusted(&first, "2026-01-15", "105");
    assert_eq!(old.amount, m("50"));
    let lot = propose(
        &b,
        &[period(20, &first, &old)],
        entity(21),
        2,
        &[cut(&b, 0, "90")],
    )
    .unwrap();
    assert_eq!((lot.service, lot.adjustment), (m("-100"), m("-5")));
    assert_eq!(
        lot.items[0].origins[0].factor.unwrap().value(),
        "1.05".parse().unwrap()
    );
    let second = b
        .calculate_corrected(
            &input(&b, &[(1, "100")]),
            Some(&first),
            &BTreeSet::new(),
            &lot.positions(),
        )
        .unwrap();
    assert_eq!(second.total, m("900"));
    let new = adjusted(&second, "2027-01-15", "110")
        .with_reversals(lot.reversals(entity(30)).unwrap())
        .unwrap();
    // 100 da execução nova menos 5 da reversão. Nunca 10% sobre 900.
    assert_eq!(new.amount, m("95"));
    assert_eq!(new.period_amount().unwrap(), m("100"));
    assert_eq!(add(second.total, new.amount).unwrap(), m("995"));

    // Anulação posterior usa a mesma memória, ainda que o índice seja outro.
    let back = restore(
        &b,
        &second,
        entity(30),
        &lot,
        entity(22),
        3,
        "Contagem original confirmada",
    )
    .unwrap();
    assert_eq!((back.service, back.adjustment), (m("100"), m("5")));
    let third = b
        .calculate_corrected(
            &MeasurementInput::default(),
            Some(&second),
            &BTreeSet::new(),
            &back.positions(),
        )
        .unwrap();
    assert_eq!(third.total, m("100"));
    assert_eq!(third.lines[0].current.unwrap().to_string(), "100");
    // E a execução restabelecida pode ser novamente corrigida com a origem certa.
    let third_adjustment = AdjustmentCalculation::not_applicable(new.window.clone())
        .with_reversals(back.reversals(entity(31)).unwrap())
        .unwrap();
    let again = propose(
        &b,
        &[
            period(20, &first, &old),
            period(21, &second, &new),
            period(22, &third, &third_adjustment),
        ],
        entity(23),
        4,
        &[cut(&b, 0, "90")],
    )
    .unwrap();
    assert_eq!(again.adjustment, m("-5"));
}

#[test]
fn newest_recognition_goes_first_and_the_last_cent_closes_each_origin() {
    let b = basis(vec![line("a", "Obra", "100", "0.335")]);
    let first = b.calculate(&input(&b, &[(0, "1")]), None).unwrap();
    let second = b.calculate(&input(&b, &[(0, "3")]), Some(&first)).unwrap();
    assert_eq!((first.total, second.total), (m("0.33"), m("0.67")));
    let (x, y) = (
        adjusted(&first, "2026-01-15", "150"),
        adjusted(&second, "2026-02-15", "150"),
    );
    let chain = [period(20, &first, &x), period(21, &second, &y)];
    let all = propose(&b, &chain, entity(22), 3, &[cut(&b, 0, "0")]).unwrap();
    assert_eq!(all.service, m("-1"));
    assert_eq!(
        all.adjustment,
        sub(m("0"), add(x.amount, y.amount).unwrap()).unwrap()
    );
    assert_eq!(
        all.items[0]
            .origins
            .iter()
            .map(|o| o.sequence)
            .collect::<Vec<_>>(),
        [21, 20]
    );
    let part = propose(&b, &chain, entity(22), 3, &[cut(&b, 0, "2")]).unwrap();
    assert_eq!(part.items[0].origins.len(), 1);
    assert_eq!(part.service, m("-0.33"));
}

#[test]
fn invalid_items_and_incidence_bases_are_rejected() {
    let b = basis(vec![line("a", "Obra", "100", "10")]);
    let first = b.calculate(&input(&b, &[(0, "20")]), None).unwrap();
    let none = AdjustmentCalculation::not_applicable(AdjustmentWindow {
        starts_on: d("2026-01-01"),
        ends_on: d("2026-01-31"),
        measurement_version: 1,
        review_version: None,
    });
    let chain = [period(20, &first, &none)];
    for bad in [
        vec![],
        vec![cut(&b, 0, "20")],
        vec![cut(&b, 0, "21")],
        vec![cut(&b, 0, "1"), cut(&b, 0, "2")],
    ] {
        assert_eq!(
            propose(&b, &chain, entity(21), 2, &bad),
            Err(SuppressionError::Items)
        );
    }
    let mut silent = cut(&b, 0, "1");
    silent.reason = " ".into();
    assert_eq!(
        propose(&b, &chain, entity(21), 2, &[silent]),
        Err(SuppressionError::Reason)
    );
}
