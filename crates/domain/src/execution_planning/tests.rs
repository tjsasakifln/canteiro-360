use super::*;
use crate::budgets::SchedulePeriod;

fn entity(n: u8) -> EntityId {
    format!("{n:032x}").parse().unwrap()
}

fn civil(date: &str) -> CivilDate {
    date.parse().unwrap()
}

fn service(id: &str, amount: &str) -> PlanningService {
    PlanningService {
        id: id.into(),
        code: format!("item-{id}"),
        description: "Serviço fictício".into(),
        source_stage: "Etapa A".into(),
        amount: amount.parse().unwrap(),
    }
}

fn group(work: u8, name: &str, services: Vec<PlanningService>) -> PlanningGroup {
    PlanningGroup {
        key: PlanningGroupKey {
            work_id: entity(work),
            group: name.into(),
        },
        source: BudgetLink {
            scope: entity(12),
            budget_id: "orçamento fictício".into(),
            revision: 2,
            variation_id: format!("variação {work}"),
            approval_id: entity(13),
            approved_hash: "a".repeat(64),
        },
        amount: Money::new(sum(services.iter().map(|s| s.amount.value())).unwrap()).unwrap(),
        services,
    }
}

fn stage(key: &PlanningGroupKey, name: &str, items: &[(&str, Option<&str>)]) -> StageInput {
    StageInput {
        group: key.clone(),
        name: name.to_owned(),
        acceptance: "Conferir a entrega fictícia".into(),
        items: items
            .iter()
            .map(|(id, share)| StageItemInput {
                service_id: (*id).to_owned(),
                internal_percent: share.map(|v| v.parse().unwrap()),
            })
            .collect(),
    }
}

#[test]
fn global_contract_closes_once_and_preserves_stable_item_positions() {
    let south = group(
        1,
        "Terraplenagem",
        vec![
            service("c", "0.33"),
            service("a", "0.34"),
            service("b", "0.33"),
        ],
    );
    let north = group(2, "Terraplenagem", vec![service("a", "2.00")]);
    let input = vec![
        stage(&north.key, "Parte 1", &[("a", None)]),
        stage(
            &south.key,
            "Parte 1",
            &[
                ("c", Some("33.333333")),
                ("a", Some("33.333334")),
                ("b", Some("33.333333")),
            ],
        ),
    ];
    let plan = GlobalPlan::prepare(
        ContractRegime::GlobalPrice,
        &[south, north],
        "3".parse().unwrap(),
        input,
    )
    .unwrap();
    assert_eq!(plan.amount.to_string(), "3.00");
    assert_eq!(plan.stages[0].base_amount.to_string(), "1.00");
    assert_eq!(
        plan.stages[0].contract_percent.unwrap().to_string(),
        "33.33"
    );
    assert_eq!(plan.stages[0].source.approval_id, entity(13));
    let items = &plan.stages[0].items;
    assert_eq!(
        items
            .iter()
            .map(|i| (
                &*i.service.id,
                i.distributed_amount.to_string(),
                i.received_residual
            ))
            .collect::<Vec<_>>(),
        [
            ("c", "0.33".into(), false),
            ("a", "0.34".into(), true),
            ("b", "0.33".into(), false)
        ]
    );
    let frozen = plan.clone().freeze_for_measurement();
    assert_eq!(frozen.base().amount, plan.amount);
    assert!(matches!(
        frozen.replace_base(plan.clone()),
        Err(PlanningError::Frozen)
    ));
    assert!(matches!(
        frozen.supplemental_plan(entity(31), EntityVersion::INITIAL, plan.clone()),
        Err(PlanningError::Frozen)
    ));
    let later = GlobalPlan {
        stages: plan
            .stages
            .iter()
            .map(|s| GlobalStage {
                name: format!("Suplemento {}", s.name),
                ..s.clone()
            })
            .collect(),
        ..plan
    };
    assert_eq!(
        frozen
            .supplemental_plan(entity(31), EntityVersion::INITIAL, later)
            .unwrap()
            .formal_instrument,
        entity(31)
    );
}

#[test]
fn rejects_empty_groups_duplicate_cross_group_items_and_regime_changes() {
    let south = group(1, "Estrutura", vec![service("a", "1")]);
    let north = group(2, "Vedação", vec![service("b", "1")]);
    let groups = [south.clone(), north.clone()];
    let first = stage(&south.key, "Etapa", &[("a", None)]);
    assert!(matches!(
        GlobalPlan::prepare(
            ContractRegime::GlobalPrice,
            &groups,
            "2".parse().unwrap(),
            vec![first.clone()]
        ),
        Err(PlanningError::Structure)
    ));
    let mixed = stage(&north.key, "Etapa", &[("a", None)]);
    assert!(matches!(
        GlobalPlan::prepare(
            ContractRegime::GlobalPrice,
            &groups,
            "2".parse().unwrap(),
            vec![first.clone(), mixed]
        ),
        Err(PlanningError::Structure)
    ));
    let empty = stage(&north.key, "Etapa", &[]);
    assert!(matches!(
        GlobalPlan::prepare(
            ContractRegime::GlobalPrice,
            &groups,
            "2".parse().unwrap(),
            vec![first.clone(), empty]
        ),
        Err(PlanningError::Structure)
    ));
    let valid = stage(&north.key, "Etapa", &[("b", None)]);
    assert!(matches!(
        GlobalPlan::prepare(
            ContractRegime::UnitPrice,
            &groups,
            "2".parse().unwrap(),
            vec![first, valid]
        ),
        Err(PlanningError::Regime)
    ));
}

fn proposal(basis: PeriodBasis) -> BudgetSchedule {
    BudgetSchedule {
        starts_on: civil("2027-01-31"),
        deadline_days: 59,
        basis,
        periods: [("p2", 1, "50"), ("p1", 0, "50")]
            .into_iter()
            .map(|(id, position, p)| SchedulePeriod {
                id: id.into(),
                position,
                percentage: p.parse().unwrap(),
            })
            .collect(),
    }
}

#[test]
fn zero_preserves_original_dates_and_groups_and_calendar_modes_do_not_conflate() {
    let first = group(1, "Estrutura", vec![service("a", "0.01")]);
    let second = group(2, "Alvenaria", vec![service("c", "1")]);
    let groups = vec![first.clone(), second.clone()];
    let civil_proposal = proposal(PeriodBasis::CivilMonths);
    let zero = PlanningSchedule::original(
        &groups,
        &BTreeMap::from([
            (first.key.work_id, civil_proposal.clone()),
            (second.key.work_id, civil_proposal),
        ]),
    )
    .unwrap();
    assert_eq!(zero.starts_on, civil("2027-01-31"));
    assert_eq!(zero.ends_on, civil("2027-03-31"));
    assert_eq!(zero.periods[0].ends_on, civil("2027-02-28"));
    assert_eq!(zero.periods[0].amount.to_string(), "0.51");
    assert_eq!(zero.periods[1].amount.to_string(), "0.50");
    assert!(zero.groups[0].periods[0].received_residual);
    assert_eq!(zero.total.to_string(), "1.01");

    let fixed = proposal(PeriodBasis::Fixed30Days);
    let thirty = PlanningSchedule::original(
        &groups,
        &BTreeMap::from([
            (first.key.work_id, fixed.clone()),
            (second.key.work_id, fixed.clone()),
        ]),
    )
    .unwrap();
    assert_eq!(thirty.periods[0].ends_on, civil("2027-03-02"));
    assert!(thirty.periods[1].residual_period);
    assert!(matches!(
        PlanningSchedule::original(
            &groups,
            &BTreeMap::from([
                (first.key.work_id, fixed),
                (second.key.work_id, proposal(PeriodBasis::CivilMonths)),
            ])
        ),
        Err(PlanningError::Original)
    ));
}

#[test]
fn new_revision_leaves_original_untouched_and_cannot_extend_without_a_formal_reference() {
    let group = group(1, "Fundação", vec![service("a", "1.03")]);
    let key = group.key.clone();
    let base = PlanningSchedule::original(
        std::slice::from_ref(&group),
        &BTreeMap::from([(key.work_id, proposal(PeriodBasis::CivilMonths))]),
    )
    .unwrap();
    let mut revision = PlanningScheduleInput {
        starts_on: base.starts_on,
        ends_on: base.ends_on,
        effective_on: civil("2027-02-01"),
        calendar: CalendarPolicy::FixedDays,
        groups: vec![GroupShares {
            group: key,
            percentages: vec!["33.333333".parse().unwrap(), "66.666667".parse().unwrap()],
        }],
        milestones: vec![Milestone {
            name: "Vistoria intermediária".into(),
            on: civil("2027-03-01"),
        }],
        extension: None,
    };
    let from = civil("2027-01-01");
    let until = civil("2027-04-30");
    let groups = [group];
    let later =
        PlanningSchedule::revised(&groups, &base, true, from, until, revision.clone(), None)
            .unwrap();
    assert_eq!(later.periods[0].amount.to_string(), "0.34");
    assert_eq!(later.periods[1].amount.to_string(), "0.69");
    assert_eq!(later.total, base.total);
    assert_eq!(base.periods[0].ends_on, civil("2027-02-28"));
    assert_eq!(later.milestones[0].on, civil("2027-03-01"));
    revision.groups[0].percentages[1] = "66.666666".parse().unwrap();
    assert!(matches!(
        PlanningSchedule::revised(&groups, &base, true, from, until, revision.clone(), None),
        Err(PlanningError::Percentages)
    ));
    revision.ends_on = civil("2027-04-15");
    assert!(matches!(
        PlanningSchedule::revised(&groups, &base, true, from, until, revision.clone(), None),
        Err(PlanningError::Extension)
    ));
    revision.extension = Some(ExtensionMemo {
        document_id: entity(54),
        document_version: EntityVersion::INITIAL,
        memory: "Memória técnica fictícia".into(),
    });
    assert!(matches!(
        PlanningSchedule::revised(&groups, &base, true, from, until, revision.clone(), None),
        Err(PlanningError::Extension)
    ));
    revision.groups[0].percentages = vec![
        "33.333333".parse().unwrap(),
        "66.666667".parse().unwrap(),
        "0".parse().unwrap(),
    ];
    let approved_evidence = PlanningSchedule::revised(
        &groups,
        &base,
        true,
        from,
        until,
        revision,
        Some("e".repeat(64)),
    )
    .unwrap()
    .extension
    .unwrap();
    assert_eq!(approved_evidence.sha256, "e".repeat(64));
    assert_eq!(approved_evidence.document_id, entity(54));
}
