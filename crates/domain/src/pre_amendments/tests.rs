use super::*;
use crate::{
    calendar::execution_end,
    measurement_calculation::tests::{contract, entity, line},
};

fn on(v: &str) -> CivilDate {
    v.parse().unwrap()
}
fn money(v: &str) -> Money {
    v.parse().unwrap()
}
fn instrument() -> Contract {
    contract(
        ContractRegime::UnitPrice,
        vec![
            line("one", "Pisos", "100", "5"),
            line("two", "Pisos", "100", "5"),
        ],
        vec![],
    )
}
fn group(lines: Vec<LineChange>) -> GroupChange {
    GroupChange {
        work: entity(6),
        group: "Pisos".into(),
        location: "Setor A".into(),
        reason: "Ajustar as quantidades da execução futura".into(),
        solution: "Compatibilizar o detalhamento".into(),
        consequences: "Reprogramar as frentes sem reprecificar o executado".into(),
        lines,
    }
}
fn proposal(lines: Vec<LineChange>) -> ProposalInput {
    ProposalInput {
        on: on("2027-02-20"),
        title: "Ajuste da pavimentação".into(),
        reason: "Incompatibilidade geométrica identificada no setor".into(),
        declared_delta: money("0"),
        groups: vec![group(lines)],
        time: None,
        documents: vec![],
    }
}
fn qty(key: &str, entry: QuantityEntry) -> LineChange {
    LineChange::Quantity {
        service: key.into(),
        entry,
    }
}

#[test]
fn mixed_with_zero_net_preserves_separate_gross_effects_and_uses_mixed_route() {
    let contract = instrument();
    let input = proposal(vec![
        qty("one", QuantityEntry::Delta("-20".parse().unwrap())),
        qty("two", QuantityEntry::Result("120".parse().unwrap())),
    ]);
    let c = calculate(&contract, &input, &BTreeMap::new(), &BTreeMap::new()).unwrap();
    assert_eq!(
        (c.current_total, c.proposed_total, c.net_change),
        (money("1000"), money("1000"), money("0"))
    );
    assert_eq!(c.route, Route::Mixed);
    assert_eq!(
        (c.impact.increase(), c.impact.decrease()),
        (money("100"), money("100"))
    );
    assert_eq!(c.lines[0].after_quantity.to_string(), "80");
    assert_eq!(c.lines[1].delta_quantity.to_string(), "20");
    let rules = Route::ALL
        .into_iter()
        .map(|route| RouteRule {
            route,
            second_from_amount: (route == Route::Mixed).then_some(money("100")),
            second_from_percent: None,
            second_from_days: None,
            always_two: false,
        })
        .collect();
    let policy = ChangePolicy {
        regime: ContractRegime::UnitPrice,
        rules,
    };
    assert_eq!(policy.required(contract.draft().regime, &c).unwrap(), 2);
    assert_eq!(
        contract.works()[&entity(6)].services()[0]
            .quantity
            .to_string(),
        "100"
    );
    assert_eq!(contract.values().unwrap().declared, money("1000"));
}

#[test]
fn reduction_respects_the_recognized_floor_and_new_price_has_own_documented_date() {
    let contract = instrument();
    let historic = BTreeMap::from([((entity(6), "one".into()), "81".parse().unwrap())]);
    let input = proposal(vec![qty(
        "one",
        QuantityEntry::Result("80".parse().unwrap()),
    )]);
    assert_eq!(
        calculate(&contract, &input, &BTreeMap::new(), &historic),
        Err(ChangeError::Recognized)
    );
    let new = NewService {
        code: "NEW-01".into(),
        description: "Material sintético suplementar".into(),
        unit: MeasureUnit::Unit,
        quantity: "5".parse().unwrap(),
        unit_price: "6".parse().unwrap(),
        priced_on: on("2027-02-15"),
        index_source: Some("Índice contratual A".into()),
        components: vec![
            PriceComponent {
                label: "Insumo sintético".into(),
                unit_amount: "4.5".parse().unwrap(),
            },
            PriceComponent {
                label: "Transporte sintético".into(),
                unit_amount: "1.5".parse().unwrap(),
            },
        ],
    };
    let result = calculate(
        &contract,
        &proposal(vec![LineChange::NewService(new.clone())]),
        &BTreeMap::new(),
        &historic,
    )
    .unwrap();
    assert_eq!(result.lines[0].price_on, on("2027-02-15"));
    assert_eq!(result.lines[0].delta, money("30"));
    assert_eq!(result.lines[0].before, money("0"));
    assert_eq!(
        contract.works()[&entity(6)].services()[0].priced_on,
        on("2027-01-15")
    );
    let invalid = NewService {
        priced_on: on("2027-02-21"),
        ..new
    };
    assert_eq!(
        calculate(
            &contract,
            &proposal(vec![LineChange::NewService(invalid)]),
            &BTreeMap::new(),
            &historic
        ),
        Err(ChangeError::NewService)
    );
}

#[test]
fn day_extension_and_scope_cannot_use_the_same_service_twice() {
    let contract = instrument();
    let start = on("2027-02-01");
    let end = execution_end(start, 30).unwrap();
    let formal_end = execution_end(start, 31).unwrap();
    let new_end = execution_end(start, 38).unwrap();
    let baseline = BTreeMap::from([(
        entity(6),
        DeadlineBase {
            starts: start,
            original_end: end,
            formal_end,
        },
    )]);
    let reference = |n| EvidenceDocument {
        id: entity(n),
        version: EntityVersion::INITIAL,
    };
    let extension = LineChange::Continuous {
        service: "one".into(),
        basis_from: start,
        basis_to: formal_end,
    };
    let mut input = proposal(vec![extension.clone()]);
    input.time = Some(TimeChange {
        execution: vec![DeadlineChange {
            work: entity(6),
            new_execution_end: new_end,
        }],
        new_valid_until: None,
        reason: "Ampliar o período da supervisão de ensaio".into(),
        memory: reference(13),
        updated_schedule: Some(reference(14)),
    });
    let results = calculate(&contract, &input, &baseline, &BTreeMap::new()).unwrap();
    assert_eq!(results.deadlines[0].added_days, 7);
    assert_eq!(results.deadlines[0].original_days, 30);
    assert_eq!(results.lines[0].proportional_days, Some((31, 7)));
    assert_eq!(results.lines[0].delta, money("112.90"));
    assert!(results.lines[0].delta_quantity.is_zero());
    assert_eq!(results.previous_valid_until, results.proposed_valid_until);
    input.groups[0]
        .lines
        .push(qty("one", QuantityEntry::Delta("1".parse().unwrap())));
    assert_eq!(
        calculate(&contract, &input, &baseline, &BTreeMap::new()),
        Err(ChangeError::Service)
    );
    input.groups[0].lines = vec![extension];
    input.groups[0].consequences.clear();
    assert_eq!(
        calculate(&contract, &input, &baseline, &BTreeMap::new()),
        Err(ChangeError::Group)
    );
}

#[test]
fn rejected_or_pending_versions_never_qualify_for_the_formal_instrument() {
    assert!(!AmendmentState::Review.eligible_for_instrument());
    assert!(!AmendmentState::Pending.eligible_for_instrument());
    assert!(!AmendmentState::Rejected.eligible_for_instrument());
    assert!(!AmendmentState::Inactive.eligible_for_instrument());
    assert!(AmendmentState::Released.eligible_for_instrument());
    assert!(!AmendmentState::Incorporated.eligible_for_instrument());
}
