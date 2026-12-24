//! Regras puras do orçamento (issue 18; decisão 0016; `C360-ORCAMENTO-1`).
use canteiro_domain::CivilDate;
use canteiro_domain::budget::*;
use canteiro_domain::decimal::{ExactDecimal, Money, Quantity, UnitPrice};

fn d(v: &str) -> ExactDecimal {
    v.parse().unwrap()
}
fn q(v: &str) -> Quantity {
    Quantity::new(d(v)).unwrap()
}
fn pu(v: &str) -> UnitPrice {
    UnitPrice::new(d(v)).unwrap()
}
fn node(id: &str, kind: NodeKind, parent: Option<&str>, position: u32) -> Node {
    Node {
        id: id.into(),
        kind,
        parent: parent.map(Into::into),
        position,
    }
}
fn item(id: &str, node: &str, quantity: &str, price: &str) -> Item {
    Item {
        id: id.into(),
        node: node.into(),
        position: 1,
        quantity: q(quantity),
        unit_price: pu(price),
    }
}
fn date(v: &str) -> CivilDate {
    v.parse().unwrap()
}
fn refs(spec: &ScheduleSpec) -> Vec<PeriodRef> {
    periods(spec)
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, p)| PeriodRef {
            id: format!("p{}", i + 1),
            position: i as u32 + 1,
            days: p.days,
        })
        .collect()
}
fn texts(values: &[(String, ExactDecimal)]) -> Vec<String> {
    values
        .iter()
        .map(|(_, v)| v.fixed_text(2).unwrap())
        .collect()
}
fn fixed(start: &str, days: u32) -> ScheduleSpec {
    ScheduleSpec {
        start: date(start),
        duration_days: days,
        policy: SchedulePolicy::FixedDays,
        civil_reason: None,
    }
}

#[test]
fn line_total_truncates_to_cents_once() {
    for (quantity, price, expected) in [
        ("3.333333", "0.335", "1.11"),
        ("2.5", "10.123456", "25.30"),
        ("0", "5", "0.00"),
        ("1", "0.019999", "0.01"),
    ] {
        assert_eq!(
            line_total(q(quantity), pu(price))
                .unwrap()
                .value()
                .fixed_text(2)
                .unwrap(),
            expected,
            "{quantity} × {price}"
        );
    }
}

#[test]
fn group_totals_reconcile_with_the_revision_total() {
    let nodes = vec![
        node("a", NodeKind::Group, None, 1),
        node("b", NodeKind::Group, None, 2),
        node("b1", NodeKind::Stage, Some("b"), 1),
        node("b11", NodeKind::Substage, Some("b1"), 1),
    ];
    let items = vec![
        item("i1", "a", "3.333333", "0.335"),
        item("i2", "a", "2.5", "10.123456"),
        item("i3", "b11", "1", "100"),
    ];
    let t = totals(&nodes, &items).unwrap();
    assert_eq!(t.by_group["a"], d("26.41"));
    assert_eq!(t.by_group["b"], d("100"));
    assert_eq!(t.by_node["b1"], d("100"));
    assert_eq!(t.by_node["b11"], d("100"));
    assert_eq!(t.revision_total, d("126.41"));
    assert!(t.reconciled);
    assert_eq!(t.orphans, 0);
    // Linha fora da estrutura ativa não fecha a conciliação.
    let mut broken = items.clone();
    broken.push(item("i4", "removida", "1", "1"));
    let t = totals(&nodes, &broken).unwrap();
    assert!(!t.reconciled);
    assert_eq!(t.orphans, 1);
}

#[test]
fn moving_a_stage_keeps_the_total_and_refuses_self_descendant_and_level() {
    let nodes = vec![
        node("a", NodeKind::Group, None, 1),
        node("b", NodeKind::Group, None, 2),
        node("a1", NodeKind::Stage, Some("a"), 1),
        node("a11", NodeKind::Substage, Some("a1"), 1),
    ];
    assert_eq!(check_move(&nodes, "a1", Some("b")), Ok(()));
    let items = vec![item("x", "a1", "1", "10"), item("y", "a11", "1", "5")];
    let before = totals(&nodes, &items).unwrap();
    let mut moved = nodes.clone();
    moved[2].parent = Some("b".into());
    let after = totals(&moved, &items).unwrap();
    assert_eq!(before.by_group["a"], d("15"));
    assert_eq!(after.by_group["a"], d("0"));
    assert_eq!(after.by_group["b"], d("15"));
    assert_eq!(before.revision_total, after.revision_total);
    assert_eq!(
        check_move(&nodes, "a1", Some("a1")),
        Err(BudgetError::MoveIntoSelf)
    );
    assert_eq!(
        check_move(&nodes, "a", Some("a11")),
        Err(BudgetError::MoveIntoDescendant)
    );
    assert_eq!(
        check_move(&nodes, "a1", Some("a11")),
        Err(BudgetError::MoveIntoDescendant)
    );
    assert_eq!(
        check_move(&nodes, "a11", Some("b")),
        Err(BudgetError::InvalidLevel)
    );
    assert_eq!(
        check_move(&nodes, "a", Some("b")),
        Err(BudgetError::InvalidLevel)
    );
    assert_eq!(
        check_move(&nodes, "a1", None),
        Err(BudgetError::InvalidLevel)
    );
    assert_eq!(
        check_move(&nodes, "a1", Some("nada")),
        Err(BudgetError::UnknownNode)
    );
    let numbers = numbering(&nodes, &[]);
    assert_eq!(numbers["a"], "1");
    assert_eq!(numbers["b"], "2");
    assert_eq!(numbers["a11"], "1.1.1");
}

/// Revisão 018, I3: serviço não fica direto no grupo, e a etapa que tem serviços e uma
/// subetapa numera tudo numa só sequência, sem repetir número.
#[test]
fn services_stay_in_stages_and_numbers_never_repeat() {
    assert_eq!(
        check_item_level(NodeKind::Group),
        Err(BudgetError::ItemInGroup)
    );
    assert_eq!(check_item_level(NodeKind::Stage), Ok(()));
    assert_eq!(check_item_level(NodeKind::Substage), Ok(()));
    let nodes = vec![
        node("g", NodeKind::Group, None, 1),
        node("s", NodeKind::Stage, Some("g"), 1),
        node("u", NodeKind::Substage, Some("s"), 1),
        node("s2", NodeKind::Stage, Some("g"), 2),
    ];
    let mut first = item("i1", "s", "1", "1");
    let mut second = item("i2", "s", "1", "1");
    first.position = 2;
    second.position = 1;
    let inner = item("i3", "u", "1", "1");
    let n = numbering(&nodes, &[first, second, inner]);
    assert_eq!(n["g"], "1");
    assert_eq!(n["s"], "1.1");
    assert_eq!(n["i2"], "1.1.1", "posição menor primeiro");
    assert_eq!(n["i1"], "1.1.2");
    assert_eq!(
        n["u"], "1.1.3",
        "subetapa continua a sequência dos serviços"
    );
    assert_eq!(n["i3"], "1.1.3.1");
    assert_eq!(n["s2"], "1.2");
    let all: Vec<&String> = n.values().collect();
    let unique: std::collections::BTreeSet<&String> = all.iter().copied().collect();
    assert_eq!(all.len(), unique.len(), "número repetido: {n:?}");
}

#[test]
fn three_equal_periods_linearize_with_the_residual_on_the_first_in_any_input_order() {
    let base = refs(&fixed("2027-01-01", 90));
    assert_eq!(
        base.iter().map(|p| p.days).collect::<Vec<_>>(),
        [30, 30, 30]
    );
    let p = periods(&fixed("2027-01-01", 90)).unwrap();
    assert_eq!(p[0].start.to_string(), "2027-01-01");
    assert_eq!(p[1].start.to_string(), "2027-01-31");
    assert_eq!(p[2].start.to_string(), "2027-03-02");
    assert_eq!(p[2].end.to_string(), "2027-04-01");
    let orders: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in orders {
        let shuffled: Vec<PeriodRef> = order.iter().map(|i| base[*i].clone()).collect();
        let result = linearize(&shuffled).unwrap();
        assert_eq!(
            result,
            vec![
                ("p1".to_string(), d("33.34")),
                ("p2".to_string(), d("33.33")),
                ("p3".to_string(), d("33.33")),
            ],
            "ordem {order:?}"
        );
    }
}

#[test]
fn linearization_weights_days_and_always_sums_one_hundred() {
    assert_eq!(
        texts(&linearize(&refs(&fixed("2027-01-01", 100))).unwrap()),
        ["30.00", "30.00", "30.00", "10.00"]
    );
    assert_eq!(
        texts(&linearize(&refs(&fixed("2027-01-01", 210))).unwrap()),
        [
            "14.29", "14.29", "14.29", "14.29", "14.28", "14.28", "14.28"
        ]
    );
    for days in [1, 29, 30, 31, 59, 365, 1_000, MAX_DURATION_DAYS] {
        let r = linearize(&refs(&fixed("2027-01-01", days))).unwrap();
        let sum = r
            .iter()
            .fold(ExactDecimal::ZERO, |a, (_, v)| a.checked_add(*v).unwrap());
        assert_eq!(sum, d("100"), "{days} dias");
        let mut reversed = refs(&fixed("2027-01-01", days));
        reversed.reverse();
        assert_eq!(linearize(&reversed).unwrap(), r, "{days} dias invertidos");
    }
    assert_eq!(linearize(&[]), Err(BudgetError::NoPeriods));
}

#[test]
fn civil_calendar_needs_a_reason_and_fixed_days_is_never_the_civil_default() {
    let mut spec = fixed("2027-01-31", 90);
    spec.policy = SchedulePolicy::Civil;
    assert_eq!(periods(&spec), Err(BudgetError::CivilReasonRequired));
    spec.civil_reason = Some("curto".into());
    assert_eq!(periods(&spec), Err(BudgetError::CivilReasonRequired));
    spec.civil_reason = Some("Contratante privado mede por mês civil fechado.".into());
    let civil = periods(&spec).unwrap();
    let total: u32 = civil.iter().map(|p| p.days).sum();
    assert_eq!(total, 90);
    assert!(civil.last().unwrap().end.to_string() == "2027-05-01");
    let fixed_days = periods(&fixed("2027-01-31", 90)).unwrap();
    assert_eq!(
        fixed_days.iter().map(|p| p.days).collect::<Vec<_>>(),
        [30, 30, 30]
    );
    assert_ne!(
        civil.iter().map(|p| p.days).collect::<Vec<_>>(),
        [30, 30, 30]
    );
    assert_eq!(
        SchedulePolicy::parse("DIAS_FIXOS_SICOP"),
        Some(SchedulePolicy::FixedDays)
    );
    for days in [0, MAX_DURATION_DAYS + 1] {
        assert_eq!(
            periods(&fixed("2027-01-01", days)),
            Err(BudgetError::InvalidDuration)
        );
    }
}

#[test]
fn closure_and_period_values_close_exactly() {
    let third = d("33.33");
    assert_eq!(
        closure(&[third, third, third]).unwrap(),
        Closure::Missing(d("0.01"))
    );
    assert_eq!(
        closure(&[d("33.34"), third, d("33.34")]).unwrap(),
        Closure::Exceeds(d("0.01"))
    );
    assert_eq!(
        closure(&[d("33.34"), third, third]).unwrap(),
        Closure::Closed
    );
    assert_eq!(closure(&[]).unwrap(), Closure::Empty);
    assert_eq!(closure(&[d("0"), d("0")]).unwrap(), Closure::Empty);
    assert_eq!(Closure::Missing(d("0.01")).text(), "Faltam 0,01 pontos");
    let base = refs(&fixed("2027-01-01", 90));
    let cells: Vec<(PeriodRef, ExactDecimal)> = base
        .iter()
        .cloned()
        .zip([d("33.34"), third, third])
        .collect();
    let values = period_values(Money::new(d("1000.01")).unwrap(), &cells).unwrap();
    assert_eq!(texts(&values), ["333.41", "333.30", "333.30"]);
    assert_eq!(percent(d("100")), Ok(d("100")));
    assert_eq!(percent(d("100.01")), Err(BudgetError::PercentRange));
    assert_eq!(percent(d("-1")), Err(BudgetError::PercentRange));
    assert_eq!(percent(d("33.333")), Err(BudgetError::PercentScale));
}

#[test]
fn pasted_rows_follow_the_brazilian_format_and_refuse_everything_on_any_error() {
    assert_eq!(parse_br("1.234,56"), Ok(d("1234.56")));
    assert_eq!(parse_br("1234,5"), Ok(d("1234.5")));
    assert_eq!(parse_br("12"), Ok(d("12")));
    assert!(parse_br("1.234").is_err(), "ponto sem vírgula é ambíguo");
    assert!(parse_br("12.34,5").is_err());
    assert!(parse_br("-1").is_err());
    assert!(parse_br("1e3").is_err());
    assert!(parse_br("").is_err());
    let rows = parse_pasted_rows(
        "SRV-1\tAlvenaria fictícia\tm2\t1.234,5\t10,25\nSRV-2\tPintura fictícia\tm²\t3\t2,000001\n",
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].quantity.value(), d("1234.5"));
    assert_eq!(rows[0].unit.symbol(), "m²");
    assert_eq!(rows[1].unit_price.value(), d("2.000001"));
    let Err(BudgetError::Paste(problems)) = parse_pasted_rows(
        "SRV-1\tAlvenaria fictícia\tm2\t1,1234567\t10\nSRV-2\tPintura\tm²\t3\t-2\nSRV-3\tSó quatro\tm\t1\n",
    ) else {
        panic!("colagem inválida aceita");
    };
    let columns: Vec<(usize, &str)> = problems.iter().map(|p| (p.line, p.column)).collect();
    assert_eq!(
        columns,
        [(1, "quantidade"), (2, "preço unitário"), (3, "linha")]
    );
    let message = BudgetError::Paste(problems).to_string();
    assert!(
        message.starts_with("Nenhuma linha foi incluída."),
        "{message}"
    );
    let many = "A\tDescrição fictícia\tun\t1\t1\n".repeat(MAX_PASTE_ROWS + 1);
    assert_eq!(parse_pasted_rows(&many), Err(BudgetError::TooManyRows));
}

#[test]
fn only_the_revision_in_review_without_contract_is_editable() {
    assert!(RevisionState::InReview.editable(false));
    assert!(!RevisionState::InReview.editable(true));
    assert!(!RevisionState::Finalized.editable(false));
    assert!(!RevisionState::Approved.editable(false));
    assert_eq!(check_level(NodeKind::Group, None), Ok(()));
    assert_eq!(check_level(NodeKind::Stage, Some(NodeKind::Group)), Ok(()));
    assert_eq!(
        check_level(NodeKind::Substage, Some(NodeKind::Group)),
        Err(BudgetError::InvalidLevel)
    );
}
