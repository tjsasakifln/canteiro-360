use super::*;
use crate::{
    ActorId, UtcInstant,
    budgets::{
        BudgetLine, BudgetRevision, BudgetSchedule, BudgetState, BudgetVariation, PeriodBasis,
    },
    calendar::CalendarPolicy,
    contracts::{
        AdjustmentPolicy, ApprovedBudgetSource, Contract, ContractDates, ContractDocument,
        ContractDocumentKind, ContractDraft, ContractKind, ContractParties, ContractPerspective,
        ContractPolicies, ContractWork, IncidenceInput, PlannedExecution, RetentionPolicy,
        SignaturePolicy, TenantRef, TermDuration, WorkAllocation,
    },
    execution_planning::{GlobalPlan, StageInput, StageItemInput, contract_groups},
};

pub(crate) fn entity(n: u8) -> EntityId {
    format!("f6826701-880d-413e-a5db-958ff3feef{n:02x}")
        .parse()
        .unwrap()
}

fn tenant() -> TenantId {
    entity(1).to_string().parse().unwrap()
}

fn member() -> ActorId {
    entity(2).to_string().parse().unwrap()
}

fn reference(n: u8) -> TenantRef {
    TenantRef {
        id: entity(n),
        tenant: tenant(),
    }
}

fn date(s: &str) -> CivilDate {
    s.parse().unwrap()
}

fn as_money(s: &str) -> Money {
    s.parse().unwrap()
}

fn q(s: &str) -> Quantity {
    s.parse().unwrap()
}

pub(crate) fn line(key: &str, group: &str, quantity: &str, price: &str) -> BudgetLine {
    BudgetLine {
        id: key.to_owned(),
        variation_id: "Principal".into(),
        group: group.to_owned(),
        stage: "Execução".into(),
        substage: "Serviços".into(),
        code: format!("SERV-{key}"),
        description: "Serviço fictício".into(),
        unit: MeasureUnit::Unit,
        quantity: q(quantity),
        price: price.parse().unwrap(),
        catalog_id: Some("catálogo fictício".into()),
        catalog_edition: Some(1),
        price_adjustment: None,
    }
}

fn rule(key: &str, rate: &str, titles: &[&str], include_percentage: bool) -> IncidenceInput {
    IncidenceInput {
        service_id: key.into(),
        version: 1,
        rate: rate.parse().unwrap(),
        eligible_titles: titles.iter().map(|title| (*title).into()).collect(),
        allow_percentage_bases: include_percentage,
    }
}

pub(crate) fn contract(
    regime: ContractRegime,
    lines: Vec<BudgetLine>,
    rules: Vec<IncidenceInput>,
) -> Contract {
    let budget = BudgetRevision {
        budget_id: entity(10).to_string(),
        revision: 4,
        status: BudgetState::Approved,
        responsible_id: member(),
        variations: vec![BudgetVariation {
            id: "Principal".into(),
            work_id: entity(6),
            scope: "Escopo do ensaio".into(),
        }],
        lines,
        schedule: Some(
            BudgetSchedule::linear(date("2027-02-01"), 30, PeriodBasis::Fixed30Days, 1).unwrap(),
        ),
    };
    let work = ContractWork::from_approved_budget(
        ApprovedBudgetSource {
            tenant: tenant(),
            scope: entity(10),
            approval_id: entity(11),
            approved_hash: "a".repeat(64),
            revision: &budget,
        },
        "Principal",
        date("2027-01-15"),
        &BTreeMap::new(),
        rules,
    )
    .unwrap();
    let draft = ContractDraft {
        external_reference: Some("Instrumento particular fictício".into()),
        perspective: ContractPerspective::Expense,
        kind: ContractKind::Construction,
        regime,
        object: "Execução de manutenção em imóvel fictício".into(),
        parties: ContractParties {
            client: reference(3),
            contractor: Some(reference(4)),
        },
        proposal: None,
        accepted_proposal_on: None,
        dates: ContractDates {
            signed_on: Some(date("2027-01-20")),
            valid_from: date("2027-01-25"),
            valid_to: date("2027-04-01"),
            execution: PlannedExecution {
                start_on: date("2027-02-01"),
                duration: TermDuration::Days(30),
                formal_end_on: date("2027-03-03"),
            },
        },
        conditions: "Condições de execução conforme instrumento.".into(),
        documents: vec![ContractDocument {
            document: reference(5),
            version: EntityVersion::INITIAL,
            kind: ContractDocumentKind::Instrument,
        }],
        policies: ContractPolicies {
            calendar: CalendarPolicy::FixedDays,
            calculation: CalculationPolicy::default(),
            authority: reference(7),
            adjustment: AdjustmentPolicy::None,
            retention: RetentionPolicy::None,
            signature: SignaturePolicy::Physical,
        },
        work_allocations: vec![WorkAllocation {
            work: reference(6),
            declared_percent: "100".parse().unwrap(),
        }],
        declared_value: work.total(),
    };
    let mut contract = Contract::create(tenant(), entity(7), 1, 2027, member(), draft).unwrap();
    contract.attach_work(member(), work).unwrap();
    contract
        .formalize(
            member(),
            "2027-02-01T12:00:00Z".parse::<UtcInstant>().unwrap(),
        )
        .unwrap();
    contract
}

fn unit_basis(lines: Vec<BudgetLine>, rules: Vec<IncidenceInput>) -> MeasurementBasis {
    let contract = contract(ContractRegime::UnitPrice, lines, rules);
    MeasurementBasis::from_contract(&contract, entity(6), 3, None).unwrap()
}

pub(crate) fn global_plan(contract: &Contract) -> GlobalPlan {
    let groups = contract_groups(contract).unwrap();
    let input = groups
        .iter()
        .map(|group| StageInput {
            group: group.key.clone(),
            name: "Etapa principal".into(),
            acceptance: "Conferir a entrega prevista no instrumento.".into(),
            items: group
                .services
                .iter()
                .map(|service| StageItemInput {
                    service_id: service.id.clone(),
                    internal_percent: None,
                })
                .collect(),
        })
        .collect();
    GlobalPlan::prepare(
        ContractRegime::GlobalPrice,
        &groups,
        contract.draft().declared_value,
        input,
    )
    .unwrap()
}

fn quantity(id: &str, value: &str) -> MeasurementInputLine {
    MeasurementInputLine {
        id: id.into(),
        accumulated: AccumulatedInput::Quantity {
            value: q(value),
            unit: MeasureUnit::Unit,
        },
    }
}

fn percent(id: &str, value: &str) -> MeasurementInputLine {
    MeasurementInputLine {
        id: id.into(),
        accumulated: AccumulatedInput::Percent {
            value: value.parse().unwrap(),
        },
    }
}

fn input(lines: Vec<MeasurementInputLine>) -> MeasurementInput {
    MeasurementInput { lines }
}

#[test]
fn unit_accumulation_telescopes_but_does_not_reprice_or_erase_history() {
    let basis = unit_basis(vec![line("a", "Obra", "100", "10")], vec![]);
    let id = &basis.lines[0].id;
    let first = basis
        .calculate(&input(vec![quantity(id, "20")]), None)
        .unwrap();
    let next = basis
        .calculate(&input(vec![quantity(id, "35")]), Some(&first))
        .unwrap();
    assert_eq!(first.total, as_money("200"));
    let row = &next.lines[0];
    assert_eq!(next.total, as_money("150"));
    assert_eq!(row.difference.unwrap().to_string(), "15");
    assert_eq!(row.previous.unwrap().to_string(), "20");
    assert_eq!(row.current.unwrap().to_string(), "35");
    assert_eq!(row.remaining.unwrap().to_string(), "65");
    assert_eq!(next.accumulated, as_money("350"));
    assert_eq!(next.remaining, as_money("650"));
    assert_eq!(
        basis.calculate(&input(vec![quantity(id, "101")]), Some(&first)),
        Err(MeasurementError::Decimal(DecimalError::InsufficientBalance)),
    );
    assert_eq!(
        basis.calculate(&input(vec![quantity(id, "15")]), Some(&first)),
        Err(MeasurementError::Decimal(DecimalError::Decreasing)),
    );
    let mut replaced = basis.clone();
    if let MeasurementTerms::Unit { unit_price, .. } = &mut replaced.lines[0].terms {
        *unit_price = "11".parse().unwrap();
    }
    assert_eq!(
        replaced.calculate(&input(vec![quantity(id, "35")]), Some(&first)),
        Err(MeasurementError::FrozenReference),
    );
    let mut false_history = first.clone();
    false_history.lines[0].current_amount = as_money("199.99");
    false_history.accumulated = as_money("199.99");
    assert_eq!(
        basis.calculate(&input(vec![quantity(id, "35")]), Some(&false_history)),
        Err(MeasurementError::Decimal(
            DecimalError::InconsistentPrevious
        )),
    );
    let mut other_work = basis.clone();
    other_work.reference.tenant_id = "800e6701-880d-413e-a5db-958ff3feef01".parse().unwrap();
    assert_eq!(
        other_work.calculate(&input(vec![quantity(id, "35")]), Some(&first)),
        Err(MeasurementError::FrozenReference),
    );
}

#[test]
fn unit_precision_keeps_all_cents_and_subcent_execution_is_assessable() {
    let basis = unit_basis(vec![line("a", "Obra", "3", "0.335")], vec![]);
    let id = &basis.lines[0].id;
    let once = basis
        .calculate(&input(vec![quantity(id, "1")]), None)
        .unwrap();
    let twice = basis
        .calculate(&input(vec![quantity(id, "2")]), Some(&once))
        .unwrap();
    let end = basis
        .calculate(&input(vec![quantity(id, "3")]), Some(&twice))
        .unwrap();
    assert_eq!(
        [once.total, twice.total, end.total].map(|x| x.to_string()),
        ["0.33", "0.34", "0.33"]
    );
    assert_eq!(end.accumulated, as_money("1.00"));
    assert_eq!(end.remaining, zero());

    let tiny = unit_basis(vec![line("a", "Obra", "2", "0.005")], vec![]);
    let first = tiny
        .calculate(&input(vec![quantity(&tiny.lines[0].id, "1")]), None)
        .unwrap();
    assert_eq!(first.total, zero());
    assert!(first.lines[0].technically_assessable);
}

#[test]
fn percentage_and_quantity_are_alternative_positions_and_wrong_unit_or_precision_fail() {
    let basis = unit_basis(
        vec![line("a", "Obra", "10", "10"), line("b", "Obra", "20", "10")],
        vec![],
    );
    let both = basis.group_input("Obra", "40".parse().unwrap()).unwrap();
    let first = basis.calculate(&both, None).unwrap();
    assert_eq!(
        first
            .lines
            .iter()
            .map(|r| r.current_amount.to_string())
            .collect::<Vec<_>>(),
        ["40.00", "80.00"]
    );
    assert_eq!(basis.calculate(&both, Some(&first)).unwrap().total, zero());
    let id = &basis.lines[0].id;
    assert_eq!(
        basis.calculate(&input(vec![quantity(id, "4"), percent(id, "40")]), None),
        Err(MeasurementError::InputLines)
    );
    assert_eq!(
        basis.calculate(
            &input(vec![MeasurementInputLine {
                id: id.clone(),
                accumulated: AccumulatedInput::Quantity {
                    value: q("4"),
                    unit: MeasureUnit::Metre
                }
            }]),
            None
        ),
        Err(MeasurementError::InputMode)
    );
    assert_eq!(
        unit_input(
            q("0.000001"),
            MeasureUnit::Metre,
            AccumulatedInput::Percent {
                value: "50".parse().unwrap()
            }
        ),
        Err(MeasurementError::PercentageQuantity)
    );
    let serialized = serde_json::to_value(input(vec![percent(id, "40")])).unwrap();
    assert_eq!(serialized["lines"][0]["accumulated"]["value"], "40");
    let mut forged = serialized;
    forged["lines"][0]["unit_price"] = serde_json::json!("9999.99");
    assert!(serde_json::from_value::<MeasurementInput>(forged).is_err());
}

#[test]
fn global_stage_charges_once_and_ends_on_the_frozen_cents() {
    let contract = contract(
        ContractRegime::GlobalPrice,
        vec![
            line("a", "Estrutura", "4", "10000"),
            line("b", "Estrutura", "6", "10000"),
        ],
        vec![],
    );
    let plan = global_plan(&contract);
    let basis = MeasurementBasis::from_contract(&contract, entity(6), 3, Some((5, &plan))).unwrap();
    let id = &basis.lines[0].id;
    let first = basis
        .calculate(&input(vec![percent(id, "20")]), None)
        .unwrap();
    let next = basis
        .calculate(&input(vec![percent(id, "45")]), Some(&first))
        .unwrap();
    assert_eq!(next.total, as_money("25000"));
    assert_eq!(next.accumulated, as_money("45000"));
    assert_eq!(next.groups[0].period_amount, next.total);
    let row = &next.lines[0];
    assert!(row.technically_assessable);
    assert_eq!(
        row.stage_allocations
            .iter()
            .map(|entry| entry.period_amount.to_string())
            .collect::<Vec<_>>(),
        ["10000.00", "15000.00"]
    );
    assert_eq!(row.current.unwrap().to_string(), "45");
    let full = basis
        .calculate(&input(vec![percent(id, "100")]), Some(&next))
        .unwrap();
    assert_eq!(full.total, as_money("55000"));
    assert_eq!(full.accumulated, as_money("100000"));
    assert_eq!(full.remaining, zero());
    assert_eq!(
        full.lines[0]
            .stage_allocations
            .iter()
            .map(|entry| entry.current_amount.to_string())
            .collect::<Vec<_>>(),
        ["40000.00", "60000.00"]
    );
    assert_eq!(
        basis.calculate(&input(vec![percent(id, "100.000001")]), Some(&next)),
        Err(MeasurementError::PercentRange),
    );
    let replacement =
        MeasurementBasis::from_contract(&contract, entity(6), 3, Some((6, &plan))).unwrap();
    assert_eq!(
        replacement.calculate(&input(vec![percent(id, "45")]), Some(&first)),
        Err(MeasurementError::FrozenReference),
    );
}

#[test]
fn stage_residuals_never_take_back_a_cent_from_an_internal_item() {
    let contract = contract(
        ContractRegime::GlobalPrice,
        vec![
            line("a", "Estrutura", "1", "0.33"),
            line("b", "Estrutura", "1", "0.34"),
            line("c", "Estrutura", "1", "0.33"),
        ],
        vec![],
    );
    let plan = global_plan(&contract);
    let b = MeasurementBasis::from_contract(&contract, entity(6), 3, Some((1, &plan))).unwrap();
    let key = &b.lines[0].id;
    let a = b.calculate(&input(vec![percent(key, "33")]), None).unwrap();
    let f = b
        .calculate(&input(vec![percent(key, "67")]), Some(&a))
        .unwrap();
    let z = b
        .calculate(&input(vec![percent(key, "100")]), Some(&f))
        .unwrap();
    for result in [&a, &f, &z] {
        let parts = &result.lines[0].stage_allocations;
        let allocated = parts
            .iter()
            .try_fold(zero(), |sum, item| add(sum, item.period_amount))
            .unwrap();
        assert_eq!(allocated, result.total);
        assert!(
            parts
                .iter()
                .all(|item| item.previous_amount <= item.current_amount
                    && !item.period_amount.value().is_negative())
        );
    }
    assert_eq!(
        z.lines[0]
            .stage_allocations
            .iter()
            .map(|part| part.current_amount.to_string())
            .collect::<Vec<_>>(),
        ["0.33", "0.34", "0.33"]
    );
    assert!(
        a.lines[0]
            .stage_allocations
            .iter()
            .any(|item| item.received_residual)
    );
}

#[test]
fn incidence_uses_actual_base_and_removes_only_unrecognized_increments() {
    let b = unit_basis(
        vec![
            line("obra", "Obra", "100", "100"),
            line("supervisao", "Supervisão", "1", "2000"),
        ],
        vec![rule("supervisao", "20", &["Obra"], false)],
    );
    let key = &b.lines[0].id;
    let first = b
        .calculate(&input(vec![quantity(key, "20")]), None)
        .unwrap();
    let next = b
        .calculate(&input(vec![quantity(key, "40")]), Some(&first))
        .unwrap();
    let incidence = &next.lines[1];
    assert!(!incidence.technically_assessable);
    assert_eq!(incidence.previous_amount, as_money("400"));
    assert_eq!(incidence.current_amount, as_money("800"));
    assert_eq!(incidence.period_amount, as_money("400"));
    assert_eq!(
        incidence.incidence.as_ref().unwrap().current_base,
        as_money("4000")
    );
    assert_eq!(next.total, as_money("2400"));
    let held = b
        .calculate_excluding(
            &input(vec![quantity(key, "40")]),
            Some(&first),
            &BTreeSet::from([key.clone()]),
        )
        .unwrap();
    assert_eq!(held.total, zero());
    assert!(held.lines[0].excluded_current_progress);
    assert_eq!(held.lines[0].current_amount, as_money("2000"));
    assert_eq!(held.lines[1].current_amount, as_money("400"));
    assert_eq!(held.lines[1].period_amount, zero());
    assert_eq!(
        b.calculate(&input(vec![quantity(&b.lines[1].id, "1")]), Some(&first)),
        Err(MeasurementError::InputLines)
    );
}

#[test]
fn selected_titles_only_and_explicit_nested_incidence_have_no_cycles() {
    let b = unit_basis(
        vec![
            line("a", "A", "100", "10"),
            line("b", "B", "100", "5"),
            line("c", "C", "100", "100"),
            line("s1", "Supervisão", "1", "150"),
            line("s2", "Consultoria", "1", "75"),
        ],
        vec![
            rule("s1", "10", &["A", "B"], false),
            rule("s2", "50", &["Supervisão"], true),
        ],
    );
    let result = b
        .calculate(
            &input(vec![
                quantity(&b.lines[0].id, "10"),
                quantity(&b.lines[1].id, "20"),
                quantity(&b.lines[2].id, "100"),
            ]),
            None,
        )
        .unwrap();
    assert_eq!(result.lines[3].period_amount, as_money("20"));
    assert_eq!(result.lines[4].period_amount, as_money("10"));
    assert_eq!(
        result.lines[4].incidence.as_ref().unwrap().titles[0].included_incidence_ids,
        vec![b.lines[3].id.clone()]
    );
    let mut cycle = b.clone();
    if let MeasurementTerms::Incidence {
        eligible_titles,
        allow_percentage_bases,
        ..
    } = &mut cycle.lines[3].terms
    {
        *eligible_titles = vec!["Consultoria".into()];
        *allow_percentage_bases = true;
    }
    assert_eq!(
        cycle.calculate(&MeasurementInput::default(), None),
        Err(MeasurementError::Incidence)
    );
}

#[test]
fn self_is_excluded_even_when_other_percentage_services_are_explicitly_enabled() {
    let b = unit_basis(
        vec![
            line("obra", "Título", "10", "100"),
            line("supervisao", "Título", "1", "200"),
        ],
        vec![rule("supervisao", "20", &["Título"], true)],
    );
    let result = b
        .calculate(&input(vec![quantity(&b.lines[0].id, "5")]), None)
        .unwrap();
    assert_eq!(result.lines[1].period_amount, as_money("100"));
    assert!(
        result.lines[1].incidence.as_ref().unwrap().titles[0]
            .included_incidence_ids
            .is_empty()
    );
}

#[test]
fn mixed_global_basis_does_not_charge_incidence_already_in_a_stage() {
    let contract = contract(
        ContractRegime::GlobalPrice,
        vec![
            line("a", "Obra", "10", "100"),
            line("b", "Consultoria", "1", "200"),
        ],
        vec![rule("b", "20", &["Obra"], false)],
    );
    let plan = global_plan(&contract);
    assert_eq!(
        MeasurementBasis::from_contract(&contract, entity(6), 3, Some((1, &plan))),
        Err(MeasurementError::MixedGlobalIncidence)
    );
}

#[test]
fn formal_extra_scope_changes_relative_percent_without_debit_or_repricing() {
    let b = unit_basis(vec![line("a", "Obra", "100", "10")], vec![]);
    let original = b
        .calculate(&input(vec![quantity(&b.lines[0].id, "40")]), None)
        .unwrap();
    assert_eq!(
        b.relative_unit_progress(&original, "a")
            .unwrap()
            .to_string(),
        "40"
    );
    let instrument = EconomicInstrument {
        id: entity(14),
        version: EntityVersion::INITIAL,
        effective_on: date("2027-03-05"),
    };
    let supplement = [SupplementalUnit {
        segment_key: "acrescimo-assinado".into(),
        service_key: "a".into(),
        contracted: q("100"),
        unit_price: "12".parse().unwrap(),
    }];
    assert_eq!(
        b.clone()
            .with_unit_supplement(instrument, date("2027-03-04"), &supplement),
        Err(MeasurementError::Supplement)
    );
    let expanded = b
        .clone()
        .with_unit_supplement(instrument, date("2027-03-05"), &supplement)
        .unwrap();
    assert_eq!(
        expanded
            .relative_unit_progress(&original, "a")
            .unwrap()
            .to_string(),
        "20"
    );
    let no_new_exec = expanded
        .calculate(&MeasurementInput::default(), Some(&original))
        .unwrap();
    assert_eq!(no_new_exec.total, zero());
    assert_eq!(no_new_exec.accumulated, as_money("400"));
    let executed = expanded
        .calculate(
            &input(vec![quantity(&expanded.lines[1].id, "5")]),
            Some(&no_new_exec),
        )
        .unwrap();
    assert_eq!(executed.lines[0].current_amount, as_money("400"));
    assert_eq!(executed.total, as_money("60"));
    assert_eq!(executed.accumulated, as_money("460"));
    assert_eq!(
        expanded
            .relative_unit_progress(&executed, "a")
            .unwrap()
            .to_string(),
        "22.5"
    );
}

fn opening(line: &str, position: &str, informed: &str) -> OpeningBalance {
    OpeningBalance {
        line: line.into(),
        position: position.parse().unwrap(),
        informed: as_money(informed),
    }
}

#[test]
fn med04_opening_keeps_informed_amount_and_first_measurement_charges_only_the_increment() {
    let basis = unit_basis(
        vec![
            line("a", "Obra", "100", "10"),
            line("b", "Obra", "100", "10"),
        ],
        vec![],
    );
    let (a, b) = (basis.lines[0].id.clone(), basis.lines[1].id.clone());
    // Sistema anterior truncou de outra forma: 1 un a R$ 10 aparece como 10,01.
    let open = basis
        .opening_position(&[opening(&a, "1", "10.01"), opening(&b, "2", "20")])
        .unwrap();
    assert_eq!(open.lines[0].current_amount, as_money("10.01"));
    assert!(open.lines[0].informed);
    assert_eq!(open.accumulated, as_money("30.01"));
    assert_eq!(
        basis.opening_calculated(&a, "1".parse().unwrap()).unwrap(),
        as_money("10.00")
    );
    // Primeira medição nova: a passa a 3 un; b sem avanço.
    let first = basis
        .calculate(&input(vec![quantity(&a, "3")]), Some(&open))
        .unwrap();
    let row = &first.lines[0];
    assert_eq!(row.previous.unwrap().to_string(), "1");
    assert_eq!(row.previous_amount, as_money("10.01"));
    assert_eq!(row.current_amount, as_money("30.00"));
    assert_eq!(row.period_amount, as_money("19.99"));
    assert!(!row.informed);
    assert_eq!(first.lines[1].current_amount, as_money("20.00"));
    assert!(first.lines[1].informed);
    assert_eq!(first.total, as_money("19.99"));
    assert_eq!(first.accumulated, as_money("50.00"));
    // Linha ainda informada continua aceita na medição seguinte.
    let second = basis
        .calculate(&input(vec![quantity(&b, "4")]), Some(&first))
        .unwrap();
    assert_eq!(second.total, as_money("20.00"));
    assert_eq!(second.accumulated, as_money("70.00"));
}

#[test]
fn med04_without_informed_marker_the_previous_is_rejected_as_inconsistent() {
    let basis = unit_basis(vec![line("a", "Obra", "100", "10")], vec![]);
    let a = basis.lines[0].id.clone();
    let mut open = basis
        .opening_position(&[opening(&a, "1", "10.01")])
        .unwrap();
    open.lines[0].informed = false;
    assert!(
        basis
            .calculate(&input(vec![quantity(&a, "3")]), Some(&open))
            .is_err()
    );
    // A serialização de linhas comuns não muda.
    let plain = basis
        .calculate(&input(vec![quantity(&a, "3")]), None)
        .unwrap();
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value["lines"][0].get("informed").is_none());
    let informed = serde_json::to_value(
        basis
            .opening_position(&[opening(&a, "1", "10.01")])
            .unwrap(),
    )
    .unwrap();
    assert_eq!(informed["lines"][0]["informed"], true);
}

#[test]
fn med04_new_position_below_informed_amount_is_refused() {
    let basis = unit_basis(vec![line("a", "Obra", "100", "10")], vec![]);
    let a = basis.lines[0].id.clone();
    let open = basis
        .opening_position(&[opening(&a, "1", "10.02")])
        .unwrap();
    assert_eq!(
        basis.calculate(&input(vec![quantity(&a, "1.001")]), Some(&open)),
        Err(MeasurementError::OpeningAbsorption)
    );
    assert_eq!(
        basis.opening_position(&[opening(&a, "1", "1000.01")]),
        Err(MeasurementError::OpeningLine)
    );
    assert_eq!(
        basis.opening_position(&[opening("inexistente", "1", "10")]),
        Err(MeasurementError::OpeningLine)
    );
    assert_eq!(
        basis.opening_position(&[opening(&a, "1", "10"), opening(&a, "2", "20")]),
        Err(MeasurementError::OpeningLine)
    );
}

#[test]
fn med04_global_stage_opening_moves_the_cent_to_one_internal_item() {
    let contract = contract(
        ContractRegime::GlobalPrice,
        vec![
            line("a", "Estrutura", "4", "10000"),
            line("b", "Estrutura", "6", "10000"),
        ],
        vec![],
    );
    let plan = global_plan(&contract);
    let basis = MeasurementBasis::from_contract(&contract, entity(6), 3, Some((5, &plan))).unwrap();
    let id = basis.lines[0].id.clone();
    let open = basis
        .opening_position(&[opening(&id, "20", "20000.01")])
        .unwrap();
    let parts = &open.lines[0].stage_allocations;
    let total = parts
        .iter()
        .try_fold(zero(), |s, p| add(s, p.current_amount))
        .unwrap();
    assert_eq!(total, as_money("20000.01"));
    let next = basis
        .calculate(&input(vec![percent(&id, "45")]), Some(&open))
        .unwrap();
    assert_eq!(next.total, as_money("24999.99"));
    assert_eq!(next.accumulated, as_money("45000"));
}

#[test]
fn med04_opening_refuses_incidence_contracts() {
    let basis = unit_basis(
        vec![
            line("obra", "Obra", "100", "100"),
            line("supervisao", "Supervisão", "1", "2000"),
        ],
        vec![rule("supervisao", "20", &["Obra"], false)],
    );
    let a = basis.lines[0].id.clone();
    assert_eq!(
        basis.opening_position(&[opening(&a, "1", "10")]),
        Err(MeasurementError::OpeningIncidence)
    );
}
