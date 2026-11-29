use super::*;

fn d(text: &str) -> CivilDate {
    text.parse().unwrap()
}
fn m(text: &str) -> Money {
    text.parse().unwrap()
}
fn doc() -> AdjustmentDocument {
    AdjustmentDocument {
        id: "9fd2cf16-b7e8-4eff-881c-50f50fe843c3".parse().unwrap(),
        version: 1,
        sha256: "a".repeat(64),
    }
}
fn window(a: &str, b: &str) -> AdjustmentWindow {
    AdjustmentWindow {
        starts_on: d(a),
        ends_on: d(b),
        measurement_version: 3,
        review_version: Some(2),
    }
}
fn base(id: &str, value: &str) -> AdjustmentBase {
    AdjustmentBase {
        id: id.to_owned(),
        label: id.to_owned(),
        service_id: None,
        terms: IndexTerms {
            source: "Série contratual A".into(),
            price_base_on: d("2024-12-10"),
            reference_on: d("2025-01-10"),
            interval_months: 12,
            allow_negative: false,
        },
        base: m(value),
    }
}
fn add_index(map: &mut Series, month: &str, value: &str, quality: IndexQuality, revision: i64) {
    let date = d(month);
    let value = ObservationInput {
        source: "Série contratual A".into(),
        competence: date,
        value: value.parse().unwrap(),
        quality,
        published_on: date,
    };
    value.validate().unwrap();
    map.insert(
        (value.source.clone(), value.competence),
        Observation {
            value,
            revision,
            document: doc(),
        },
    );
}
fn official() -> Series {
    let mut s = Series::new();
    for (i, (date, value)) in [
        ("2024-12-01", "100"),
        ("2025-12-01", "104"),
        ("2026-01-01", "105"),
        ("2026-02-01", "106"),
    ]
    .into_iter()
    .enumerate()
    {
        add_index(&mut s, date, value, IndexQuality::Published, i as i64 + 1);
    }
    s
}

#[test]
fn february_keeps_the_january_anniversary_without_using_december_or_february() {
    let calc = calculate(
        AdjustmentMode::PerWork,
        window("2026-02-01", "2026-02-28"),
        &[base("A", "4000"), base("B", "6000")],
        &official(),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(calc.status, AdjustmentStatus::Definitive);
    assert_eq!(calc.amount, m("500"));
    assert_eq!(calc.lines.len(), 1);
    let row = &calc.lines[0];
    assert_eq!(row.base, m("10000"));
    assert_eq!(row.index_base_on, d("2024-12-01"));
    assert_eq!(row.cycle_starts_on, Some(d("2026-01-10")));
    assert_eq!(row.index_current_on, Some(d("2026-01-01")));
    assert_eq!(row.factor, Some("1.05".parse().unwrap()));
    let roundtrip: AdjustmentCalculation =
        serde_json::from_str(&serde_json::to_string(&calc).unwrap()).unwrap();
    assert_eq!(calc, roundtrip);
}

#[test]
fn missing_is_pending_invalid_index_is_refused_and_deflation_requires_clause() {
    let period = window("2026-02-01", "2026-02-28");
    let line = base("A", "10000");
    let mut series = Series::new();
    add_index(&mut series, "2024-12-01", "100", IndexQuality::Published, 1);
    let missing = calculate(
        AdjustmentMode::PerWork,
        period.clone(),
        std::slice::from_ref(&line),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(missing.status, AdjustmentStatus::Pending);
    assert!(missing.lines[0].amount.is_none());
    assert!("0".parse::<IndexValue>().is_err());
    assert!("-5".parse::<IndexValue>().is_err());
    add_index(&mut series, "2026-01-01", "98", IndexQuality::Published, 2);
    let ignored = calculate(
        AdjustmentMode::PerWork,
        period.clone(),
        std::slice::from_ref(&line),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(ignored.amount, zero());
    assert!(ignored.lines[0].decrease_ignored);
    let mut with_clause = line;
    with_clause.terms.allow_negative = true;
    let allowed = calculate(
        AdjustmentMode::PerWork,
        period,
        &[with_clause],
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(allowed.amount, m("-200"));
}

#[test]
fn new_service_keeps_its_july_price_and_independent_carencia() {
    let mut line = base("Novo", "10000");
    line.service_id = Some("novo".into());
    line.terms.price_base_on = d("2026-07-01");
    line.terms.reference_on = d("2026-07-01");
    let mut series = Series::new();
    add_index(&mut series, "2026-07-01", "100", IndexQuality::Published, 1);
    add_index(&mut series, "2027-01-01", "106", IndexQuality::Published, 2);
    add_index(&mut series, "2027-07-01", "110", IndexQuality::Published, 3);
    let earlier = calculate(
        AdjustmentMode::PerService,
        window("2027-01-01", "2027-01-10"),
        std::slice::from_ref(&line),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(earlier.amount, zero());
    assert_eq!(earlier.lines[0].index_current_on, None);
    let later = calculate(
        AdjustmentMode::PerService,
        window("2027-07-01", "2027-07-15"),
        std::slice::from_ref(&line),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(later.amount, m("1000"));
    assert_eq!(later.lines[0].index_current_on, Some(d("2027-07-01")));
    assert!(
        calculate(
            AdjustmentMode::PerWork,
            window("2027-07-01", "2027-07-15"),
            &[line],
            &series,
            &BTreeMap::new()
        )
        .is_err()
    );
}

#[test]
fn crossing_cycle_never_splits_by_days_and_reconciles_documented_parts() {
    let w = window("2026-01-01", "2026-01-20");
    let b = base("A", "10000");
    let series = official();
    let pending = calculate(
        AdjustmentMode::PerWork,
        w.clone(),
        std::slice::from_ref(&b),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(
        pending.awaiting_allocations.as_slice(),
        std::slice::from_ref(&b)
    );
    assert!(pending.lines.is_empty());
    let allocation = AllocationEvidence {
        parts: vec![
            DatedBase {
                performed_on: d("2026-01-09"),
                base: m("9000"),
            },
            DatedBase {
                performed_on: d("2026-01-10"),
                base: m("1000"),
            },
        ],
        document: doc(),
    };
    let good = calculate(
        AdjustmentMode::PerWork,
        w.clone(),
        std::slice::from_ref(&b),
        &series,
        &BTreeMap::from([("A".into(), allocation.clone())]),
    )
    .unwrap();
    assert_eq!(good.amount, m("50"));
    assert_eq!(good.lines[1].basis[0].evidence, Some(doc()));
    let mut wrong = allocation;
    wrong.parts[0].performed_on = d("2026-01-21");
    assert!(validate_allocation(&w, &b, &wrong.parts).is_err());
    wrong.parts[0].performed_on = d("2026-01-08");
    wrong.parts[0].base = m("0");
    assert!(validate_allocation(&w, &b, &wrong.parts).is_err());
}

#[test]
fn publication_creates_only_the_difference_in_the_fixed_competence() {
    let w = window("2026-02-01", "2026-02-10");
    let b = base("A", "10000");
    let mut series = official();
    add_index(
        &mut series,
        "2026-01-01",
        "108",
        IndexQuality::Provisional,
        5,
    );
    let provisional = calculate(
        AdjustmentMode::PerWork,
        w.clone(),
        std::slice::from_ref(&b),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(provisional.status, AdjustmentStatus::Provisional);
    assert_eq!(provisional.amount, m("800"));
    add_index(
        &mut series,
        "2026-01-01",
        "109.5",
        IndexQuality::Published,
        6,
    );
    let definitive = calculate(
        AdjustmentMode::PerWork,
        w,
        std::slice::from_ref(&b),
        &series,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(definitive.amount, m("950"));
    assert_eq!(
        complement(&provisional, &definitive, provisional.amount).unwrap(),
        m("150")
    );
    let mut other = definitive;
    other.window.measurement_version += 1;
    assert!(complement(&provisional, &other, provisional.amount).is_err());
}

#[test]
fn leap_boundary_keeps_original_anchor_each_cycle() {
    let mut b = base("A", "100");
    b.terms.reference_on = d("2024-02-29");
    assert_eq!(cycle_start(&b.terms, d("2025-02-27")).unwrap(), None);
    assert_eq!(
        cycle_start(&b.terms, d("2025-02-28")).unwrap(),
        Some(d("2025-02-28"))
    );
    assert_eq!(
        cycle_start(&b.terms, d("2028-02-28")).unwrap(),
        Some(d("2027-02-28"))
    );
    assert_eq!(
        cycle_start(&b.terms, d("2028-02-29")).unwrap(),
        Some(d("2028-02-29"))
    );
}
