use super::*;

fn m(v: &str) -> Money {
    v.parse().unwrap()
}
fn e(n: u8) -> EntityId {
    format!("f6826701-880d-413e-a5db-958ff3feef{n:02x}")
        .parse()
        .unwrap()
}
fn rate(kind: DeductionKind, nature: &str, base: &str, percent: &str) -> DeductionInput {
    DeductionInput::Rate {
        kind,
        nature: nature.into(),
        base: m(base),
        rate: percent.parse().unwrap(),
    }
}
fn source(kind: DeductionKind, n: u8, amount: &str) -> DeductionInput {
    DeductionInput::Source {
        kind,
        source: e(n),
        requested: m(amount),
    }
}

#[test]
fn reference_case_1000_50_100_is_850() {
    let balances = BTreeMap::from([(e(1), (DeductionKind::Advance, m("100")))]);
    let r = deduct(
        m("1000"),
        &[
            source(DeductionKind::Advance, 1, "100"),
            rate(DeductionKind::Retention, "Retenção contratual", "1000", "5"),
        ],
        &balances,
    )
    .unwrap();
    assert_eq!(r.net, m("850"));
    // A ordem da política independe da ordem do formulário.
    assert_eq!(r.deductions[0].kind, DeductionKind::Retention);
}

#[test]
fn amortization_stops_at_the_eligible_net_and_keeps_the_excess() {
    let balances = BTreeMap::from([(e(1), (DeductionKind::Advance, m("100")))]);
    let r = deduct(
        m("80"),
        &[
            rate(
                DeductionKind::Retention,
                "Retenção contratual",
                "80",
                "12.5",
            ),
            source(DeductionKind::Advance, 1, "100"),
        ],
        &balances,
    )
    .unwrap();
    assert_eq!((r.deductions[1].amount, r.net), (m("70"), m("0")));
}

#[test]
fn retention_never_truncates_silently_and_invalid_rates_fail() {
    let none = BTreeMap::new();
    assert_eq!(
        deduct(
            m("100"),
            &[
                rate(DeductionKind::Tax, "ISS", "100", "60"),
                rate(DeductionKind::Retention, "Contrato", "100", "50"),
            ],
            &none
        ),
        Err(FinanceError::RetentionAboveGross)
    );
    for bad in [
        rate(DeductionKind::Tax, "ISS", "101", "5"),
        rate(DeductionKind::Tax, "ISS", "100", "101"),
        rate(DeductionKind::Tax, "ISS", "100", "0"),
        rate(DeductionKind::Advance, "ISS", "100", "5"),
    ] {
        assert_eq!(deduct(m("100"), &[bad], &none), Err(FinanceError::Rate));
    }
    assert_eq!(
        deduct(m("100"), &[source(DeductionKind::Credit, 1, "10")], &none),
        Err(FinanceError::CreditBalance)
    );
    // Um adiantamento não pode ser consumido como se fosse outro crédito.
    let advance = BTreeMap::from([(e(1), (DeductionKind::Advance, m("100")))]);
    assert_eq!(
        deduct(
            m("100"),
            &[source(DeductionKind::Credit, 1, "10")],
            &advance
        ),
        Err(FinanceError::CreditBalance)
    );
}

#[test]
fn a_third_allocation_above_the_origin_is_blocked() {
    let item = |n, v: &str| OriginAllocation {
        origin: e(n),
        amount: m(v),
    };
    let balance = |v: &str| {
        BTreeMap::from([
            (e(1), (Direction::Payable, m(v))),
            (e(2), (Direction::Payable, m("50"))),
            (e(3), (Direction::Receivable, m("50"))),
        ])
    };
    assert_eq!(
        gross_from_allocations(&[item(1, "600")], &balance("1000"))
            .unwrap()
            .1,
        m("600")
    );
    assert_eq!(
        gross_from_allocations(&[item(1, "400"), item(2, "50")], &balance("400"))
            .unwrap()
            .1,
        m("450")
    );
    assert_eq!(
        gross_from_allocations(&[item(1, "0.01")], &balance("0")),
        Err(FinanceError::OriginBalance)
    );
    assert_eq!(
        gross_from_allocations(&[item(1, "1"), item(1, "1")], &balance("10")),
        Err(FinanceError::Origins)
    );
    assert_eq!(
        gross_from_allocations(&[item(1, "1"), item(3, "1")], &balance("10")),
        Err(FinanceError::Direction)
    );
}

#[test]
fn shares_close_100_and_stages_are_never_added_to_each_other() {
    let share = |n, p: &str| WorkShare {
        work: e(n),
        percent: p.parse().unwrap(),
    };
    validate_shares(&[share(1, "33.34"), share(2, "66.66")]).unwrap();
    assert!(validate_shares(&[share(1, "50"), share(2, "49.99")]).is_err());
    assert!(validate_shares(&[share(1, "50"), share(1, "50")]).is_err());
    let s = EconomicStages {
        budgeted: m("950"),
        committed: m("1000"),
        measured: m("600"),
        invoiced: m("600"),
        settled: m("400"),
        ..EconomicStages::empty()
    };
    assert_eq!(s.final_forecast(m("0")).unwrap(), m("1000"));
    assert_eq!(s.deviation(m("20")).unwrap(), m("70"));
    assert_eq!(
        s.combine(s).unwrap().final_forecast(m("0")).unwrap(),
        m("2000")
    );
}

#[test]
fn statement_requires_identity_and_exact_values() {
    let head = "data;identificador;descrição;valor\n";
    let rows = parse_statement(&format!(
        "{head}2027-02-03;A1;TED;-1.234,56\n2027-02-04;A2;Receb;600,00\n"
    ))
    .unwrap();
    assert_eq!((rows[0].amount, rows[1].amount), (m("-1234.56"), m("600")));
    for bad in [
        "2027-02-03;A1;TED;1,234",
        "2027-02-03;A1;TED;12.34,00",
        "2027-02-30;A1;TED;1,00",
        "2027-02-03;;TED;1,00",
        "2027-02-03;A1;TED;0,00",
        "2027-02-03;A1;x;1,00\n2027-02-03;A1;x;1,00",
    ] {
        assert!(parse_statement(&format!("{head}{bad}")).is_err(), "{bad}");
    }
    assert!(parse_statement("2027-02-03;A1;TED;1,00").is_err());
}

#[test]
fn shares_never_lose_cents_and_reconcile_with_the_total() {
    let share = |n, p: &str| WorkShare {
        work: e(n),
        percent: p.parse().unwrap(),
    };
    let parts = apportion(
        m("100.01"),
        &[share(1, "33.33"), share(2, "33.33"), share(3, "33.34")],
    )
    .unwrap();
    let total = parts.iter().try_fold(zero(), |s, p| add(s, p.1)).unwrap();
    assert_eq!(total, m("100.01"));
    assert!(apportion(m("10"), &[share(1, "60"), share(2, "39")]).is_err());
}
