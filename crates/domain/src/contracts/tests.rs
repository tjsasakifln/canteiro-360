use super::*;
use crate::{
    budgets::{
        BudgetLine, BudgetRevision, BudgetSchedule, BudgetState, BudgetVariation, PeriodBasis,
    },
    units::MeasureUnit,
};

fn id(n: u8) -> EntityId {
    format!("12e8dcac-fecd-47ce-8f8e-475c131d2e{n:02x}")
        .parse()
        .unwrap()
}

fn tenant(n: u8) -> TenantId {
    id(n).to_string().parse().unwrap()
}

fn actor(n: u8) -> ActorId {
    id(n).to_string().parse().unwrap()
}

fn reference(organization: u8, entity: u8) -> TenantRef {
    TenantRef {
        id: id(entity),
        tenant: tenant(organization),
    }
}

fn date(s: &str) -> CivilDate {
    s.parse().unwrap()
}

fn at() -> UtcInstant {
    "2027-02-02T10:15:00Z".parse().unwrap()
}

fn sample_draft(organization: u8, amount: &str) -> ContractDraft {
    ContractDraft {
        external_reference: Some("Instrumento particular fictício 1".into()),
        perspective: ContractPerspective::Expense,
        kind: ContractKind::Construction,
        regime: ContractRegime::UnitPrice,
        object: "Execução de manutenção em imóvel fictício".into(),
        parties: ContractParties {
            client: reference(organization, 1),
            contractor: Some(reference(organization, 2)),
        },
        proposal: None,
        accepted_proposal_on: None,
        dates: ContractDates {
            signed_on: Some(date("2027-01-05")),
            valid_from: date("2027-01-20"),
            valid_to: date("2027-03-05"),
            execution: PlannedExecution {
                start_on: date("2027-01-31"),
                duration: TermDuration::Months(1),
                formal_end_on: date("2027-02-28"),
            },
        },
        conditions: "Condições de execução conforme instrumento.".into(),
        documents: vec![ContractDocument {
            document: reference(organization, 3),
            version: EntityVersion::INITIAL,
            kind: ContractDocumentKind::Instrument,
        }],
        policies: ContractPolicies {
            calendar: CalendarPolicy::FixedDays,
            calculation: CalculationPolicy::default(),
            authority: reference(organization, 4),
            adjustment: AdjustmentPolicy::None,
            retention: RetentionPolicy::None,
            signature: SignaturePolicy::Physical,
        },
        work_allocations: vec![WorkAllocation {
            work: reference(organization, 5),
            declared_percent: "100".parse().unwrap(),
        }],
        declared_value: amount.parse().unwrap(),
    }
}

fn line(line_id: &str, variation: &str, title: &str, quantity: &str, price: &str) -> BudgetLine {
    BudgetLine {
        id: line_id.into(),
        variation_id: variation.into(),
        group: title.into(),
        stage: "Etapa 1".into(),
        substage: "Sem subetapa".into(),
        code: format!("ORC-{line_id}"),
        description: "Serviço fictício".into(),
        unit: MeasureUnit::Unit,
        quantity: quantity.parse().unwrap(),
        price: price.parse().unwrap(),
        catalog_id: Some("catálogo fictício".into()),
        catalog_edition: Some(1),
        price_adjustment: None,
    }
}

fn approved_budget() -> BudgetRevision {
    BudgetRevision {
        budget_id: id(30).to_string(),
        revision: 3,
        status: BudgetState::Approved,
        responsible_id: actor(11),
        variations: vec![
            BudgetVariation {
                id: "principal".into(),
                work_id: id(5),
                scope: "Escopo fictício A".into(),
            },
            BudgetVariation {
                id: "secundaria".into(),
                work_id: id(6),
                scope: "Escopo fictício B".into(),
            },
        ],
        lines: vec![
            line("serv-001", "principal", "Instalação", "2", "10"),
            line("serv-002", "principal", "Instalação", "3", "7.50"),
            line("serv-003", "secundaria", "Estrutura", "1", "30"),
        ],
        schedule: Some(
            BudgetSchedule::linear(date("2027-01-31"), 28, PeriodBasis::CivilMonths, 1).unwrap(),
        ),
    }
}

fn source(organization: u8, revision: &BudgetRevision) -> ApprovedBudgetSource<'_> {
    ApprovedBudgetSource {
        tenant: tenant(organization),
        scope: id(30),
        approval_id: id(31),
        approved_hash: "a".repeat(64),
        revision,
    }
}

fn work(budget: &BudgetRevision, variation: &str) -> ContractWork {
    ContractWork::from_approved_budget(
        source(1, budget),
        variation,
        date("2027-01-01"),
        &BTreeMap::new(),
        vec![],
    )
    .unwrap()
}

#[test]
fn tenant_boundary_and_manager_follow_contract_not_its_display_code() {
    let draft = sample_draft(1, "42.50");
    let mut a = Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft.clone()).unwrap();
    let b = Contract::create(
        tenant(2),
        id(20),
        1,
        2027,
        actor(21),
        sample_draft(2, "42.50"),
    )
    .unwrap();
    assert_eq!(a.code().to_string(), "CT-00001/2027");
    assert_eq!(a.code(), b.code());
    assert_ne!(a.tenant(), b.tenant());
    assert_eq!(
        a.update_draft(actor(21), draft.clone(), "Revisão"),
        Err(ContractError::Manager)
    );
    assert_eq!(
        a.replace_manager(actor(11), actor(11), None),
        Err(ContractError::LastManager)
    );
    assert_eq!(a.managers(), &BTreeSet::from([actor(11)]));
    a.replace_manager(actor(11), actor(11), Some(actor(12)))
        .unwrap();
    assert_eq!(
        a.update_draft(actor(11), draft.clone(), "Revisão"),
        Err(ContractError::Manager)
    );
    let mut invalid = draft;
    invalid.parties.contractor = Some(reference(2, 2));
    assert_eq!(
        a.update_draft(actor(12), invalid, "Revisão"),
        Err(ContractError::Scope)
    );
    let foreign = ContractWork::from_approved_budget(
        source(2, &approved_budget()),
        "principal",
        date("2027-01-01"),
        &BTreeMap::new(),
        vec![],
    )
    .unwrap();
    assert_eq!(a.attach_work(actor(12), foreign), Err(ContractError::Scope));
}

#[test]
fn dates_are_independent_and_formal_end_is_not_approximated() {
    let draft = sample_draft(1, "42.50");
    let dates = draft.dates;
    assert_eq!(dates.execution.equivalent_days().unwrap(), 28);
    assert_ne!(dates.signed_on, Some(dates.valid_from));
    assert_ne!(dates.signed_on, Some(dates.execution.start_on));
    assert_ne!(dates.valid_from, dates.execution.start_on);
    let mut approximate = draft.clone();
    approximate.dates.execution.duration = TermDuration::Days(30);
    assert_eq!(
        Contract::create(tenant(1), id(20), 1, 2027, actor(11), approximate),
        Err(ContractError::FormalTerm)
    );
    let mut outside = draft;
    outside.dates.valid_to = date("2027-02-27");
    assert_eq!(
        Contract::create(tenant(1), id(20), 1, 2027, actor(11), outside),
        Err(ContractError::Dates)
    );
    let leap = PlannedExecution {
        start_on: date("2028-01-31"),
        duration: TermDuration::Months(1),
        formal_end_on: date("2028-02-29"),
    };
    assert_eq!(leap.equivalent_days().unwrap(), 29);
}

#[test]
fn formalization_requires_complete_conciliation_and_pending_events_have_no_economic_effect() {
    let draft = sample_draft(1, "43.00");
    let mut contract = Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft).unwrap();
    assert_eq!(contract.instrument_state(), InstrumentState::Draft);
    assert_eq!(contract.execution_state(), ExecutionState::NotStarted);
    assert_eq!(
        contract.formalize(actor(11), at()),
        Err(ContractError::MissingWorks)
    );
    assert_eq!(
        contract.record_pending(actor(11), date("2027-02-02"), at(), "Pendente".into()),
        Err(ContractError::Pending)
    );
    contract
        .attach_work(actor(11), work(&approved_budget(), "principal"))
        .unwrap();
    let amounts = contract.values().unwrap();
    assert_eq!(amounts.declared.to_string(), "43.00");
    assert_eq!(amounts.calculated.to_string(), "42.50");
    assert_eq!(amounts.difference.to_string(), "0.50");
    assert_eq!(
        contract.formalize(actor(11), at()),
        Err(ContractError::Divergence)
    );
    assert_eq!(contract.instrument_state(), InstrumentState::Draft);
    contract
        .update_draft(
            actor(11),
            sample_draft(1, "42.50"),
            "Retificação documentada",
        )
        .unwrap();
    contract.formalize(actor(11), at()).unwrap();
    assert_eq!(contract.instrument_state(), InstrumentState::Formalized);
    assert_eq!(contract.execution_state(), ExecutionState::NotStarted);
    let locked = contract.values().unwrap();
    contract
        .record_pending(
            actor(11),
            date("2027-02-02"),
            at(),
            "Aguardando parecer".into(),
        )
        .unwrap();
    contract
        .record_pending(
            actor(11),
            date("2027-02-02"),
            at(),
            "Aguardando resposta".into(),
        )
        .unwrap();
    assert_eq!(contract.pending_events().len(), 2);
    assert_ne!(
        contract.pending_events()[0].reason,
        contract.pending_events()[1].reason
    );
    assert_eq!(contract.pending_events()[0].actor, actor(11));
    assert_eq!(contract.values().unwrap(), locked);
    assert_eq!(contract.execution_state(), ExecutionState::NotStarted);
    assert_eq!(
        contract.record_pending(actor(11), date("2027-01-02"), at(), "Inválida".into()),
        Err(ContractError::Pending)
    );
    assert_eq!(
        contract.update_draft(actor(11), sample_draft(1, "100"), "Alterar valor"),
        Err(ContractError::NotDraft)
    );
    assert_eq!(
        contract.attach_work(actor(11), work(&approved_budget(), "principal")),
        Err(ContractError::NotDraft)
    );
    assert_eq!(
        serde_json::from_value::<Contract>(serde_json::to_value(&contract).unwrap()).unwrap(),
        contract
    );
}

#[test]
fn linked_work_is_immutable_and_allocations_reconcile_without_double_counting() {
    let mut draft = sample_draft(1, "100000.00");
    draft.work_allocations[0].declared_percent = "60".parse().unwrap();
    draft.work_allocations.push(WorkAllocation {
        work: reference(1, 6),
        declared_percent: "30".parse().unwrap(),
    });
    assert_eq!(
        Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft.clone()),
        Err(ContractError::Allocation)
    );
    draft.work_allocations[1].declared_percent = "40".parse().unwrap();
    let mut contract = Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft).unwrap();
    let mut budget = approved_budget();
    budget.lines = vec![
        line("a", "principal", "Principal", "1", "60000"),
        line("b", "secundaria", "Secundária", "1", "40000"),
    ];
    for variation in ["principal", "secundaria"] {
        contract
            .attach_work(actor(11), work(&budget, variation))
            .unwrap();
    }
    contract.formalize(actor(11), at()).unwrap();
    budget.lines[0].price = "90000".parse().unwrap();
    budget.lines[0].catalog_edition = Some(2);
    budget.revision = 4;
    let totals = contract.values().unwrap();
    assert_eq!(totals.calculated.to_string(), "100000.00");
    assert_eq!(totals.difference.to_string(), "0.00");
    assert_eq!(totals.works[0].calculated_percent.to_string(), "60");
    assert_eq!(totals.works[1].calculated_percent.to_string(), "40");
    let first = &contract.works()[&id(5)];
    assert_eq!(first.total().to_string(), "60000.00");
    assert_eq!(first.budget_link().revision, 3);
    assert_eq!(first.services()[0].unit_price.to_string(), "60000.000000");
    assert!(matches!(
        first.services()[0].origin,
        ServicePriceOrigin::PublishedCatalog { edition: 1, .. }
    ));
}

#[test]
fn missing_origins_and_unapproved_or_cross_work_variation_are_rejected() {
    let mut budget = approved_budget();
    budget.lines[0].catalog_id = None;
    budget.lines[0].catalog_edition = None;
    let make = |budget: &BudgetRevision, variation, origins: &BTreeMap<String, String>| {
        ContractWork::from_approved_budget(
            source(1, budget),
            variation,
            date("2027-01-01"),
            origins,
            vec![],
        )
    };
    assert_eq!(
        make(&budget, "principal", &BTreeMap::new()),
        Err(ContractError::Services)
    );
    let origins = BTreeMap::from([("serv-001".into(), "Proposta técnica negociada".into())]);
    let snap = make(&budget, "principal", &origins).unwrap();
    assert_eq!(snap.work().id, id(5));
    assert_eq!(snap.budget_link().approval_id, id(31));
    let mut contract = Contract::create(
        tenant(1),
        id(20),
        1,
        2027,
        actor(11),
        sample_draft(1, "42.50"),
    )
    .unwrap();
    assert_eq!(
        contract.attach_work(actor(11), work(&budget, "secundaria")),
        Err(ContractError::Scope)
    );
    budget.status = BudgetState::Review;
    assert_eq!(
        make(&budget, "principal", &origins),
        Err(ContractError::Budget)
    );
}

fn incidence(
    service_id: &str,
    eligible_titles: &[&str],
    rate: &str,
    allow: bool,
) -> IncidenceInput {
    IncidenceInput {
        service_id: service_id.into(),
        version: 1,
        rate: rate.parse().unwrap(),
        eligible_titles: eligible_titles.iter().map(ToString::to_string).collect(),
        allow_percentage_bases: allow,
    }
}

#[test]
fn percentage_services_have_explicit_bases_order_and_no_duplicate_contract_value() {
    let mut budget = approved_budget();
    budget.lines = vec![
        line("estrutura", "principal", "Estrutura", "1", "10000"),
        line("supervisao", "principal", "Supervisão", "1", "2000"),
        line("coord", "principal", "Coordenação", "1", "200"),
    ];
    let snap = ContractWork::from_approved_budget(
        source(1, &budget),
        "principal",
        date("2027-01-01"),
        &BTreeMap::new(),
        vec![
            incidence("coord", &["Supervisão"], "10", true),
            incidence("supervisao", &["Estrutura"], "20", false),
        ],
    )
    .unwrap();
    assert_eq!(snap.total().to_string(), "12200.00");
    let by_id = |id: &str| {
        snap.services()
            .iter()
            .find(|service| service.budget_line_id == id)
            .and_then(|service| service.incidence.as_ref())
            .unwrap()
    };
    let supervision = by_id("supervisao");
    assert_eq!(supervision.base_value.to_string(), "10000.00");
    assert_eq!(supervision.amount.to_string(), "2000.00");
    assert_eq!(supervision.ordered_position, 0);
    assert!(
        supervision
            .excluded
            .contains(&IncidenceExclusion::OtherPercentageServices)
    );
    let coordination = by_id("coord");
    assert_eq!(coordination.amount.to_string(), "200.00");
    assert_eq!(coordination.ordered_position, 1);
    assert_eq!(
        coordination.base[0].included_incidence_services,
        ["supervisao"]
    );
}

#[test]
fn circular_self_no_origin_and_duplicate_titles_do_not_materialize() {
    let mut budget = approved_budget();
    budget.lines = vec![
        line("base", "principal", "Estrutura", "1", "10000"),
        line("fee", "principal", "Supervisão", "1", "2000"),
        line("coord", "principal", "Coordenação", "1", "200"),
    ];
    let make = |incidences| {
        ContractWork::from_approved_budget(
            source(1, &budget),
            "principal",
            date("2027-01-01"),
            &BTreeMap::new(),
            incidences,
        )
    };
    for rule in [
        incidence("fee", &["Supervisão"], "20", true),
        incidence("fee", &["Estrutura", "Estrutura"], "20", false),
        incidence("fee", &["Título inexistente"], "20", false),
    ] {
        assert_eq!(make(vec![rule]), Err(ContractError::Incidence));
    }
    assert_eq!(
        make(vec![
            incidence("fee", &["Coordenação"], "20", true),
            incidence("coord", &["Supervisão"], "10", true),
        ]),
        Err(ContractError::Incidence)
    );
    assert_eq!(
        make(vec![incidence("fee", &["Estrutura"], "19", false)]),
        Err(ContractError::IncidenceTotal)
    );
}

#[test]
fn allocations_award_one_residual_and_do_not_modify_the_bound_snapshot_on_overflow() {
    let mut draft = sample_draft(1, "100.00");
    draft.work_allocations = [(5, "33.33"), (6, "33.33"), (7, "33.34")]
        .into_iter()
        .rev()
        .map(|(work, rate)| WorkAllocation {
            work: reference(1, work),
            declared_percent: rate.parse().unwrap(),
        })
        .collect();
    let mut contract = Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft).unwrap();
    let mut budget = approved_budget();
    budget.variations.push(BudgetVariation {
        id: "terceira".into(),
        work_id: id(7),
        scope: "Escopo fictício C".into(),
    });
    budget.lines = vec![
        line("a", "principal", "Instalação", "1", "10"),
        line("b", "secundaria", "Estrutura", "1", "10"),
        line("c", "terceira", "Pintura", "1", "10"),
    ];
    for variation in ["principal", "secundaria", "terceira"] {
        contract
            .attach_work(actor(11), work(&budget, variation))
            .unwrap();
    }
    let values = contract.values().unwrap();
    assert_eq!(values.calculated.to_string(), "30.00");
    assert_eq!(values.difference.to_string(), "70.00");
    assert_eq!(
        values
            .works
            .iter()
            .map(|row| row.calculated_percent.to_string())
            .collect::<Vec<_>>(),
        ["33.34", "33.33", "33.33"]
    );
    assert!(values.works[0].percentage_residual);
    assert_eq!(
        values
            .works
            .iter()
            .map(|row| row.value_at_declared_percent.to_string())
            .collect::<Vec<_>>(),
        ["33.33", "33.33", "33.34"]
    );

    budget.lines[0] = line("a", "principal", "Instalação", "1000000", "800000000000");
    budget.lines[1] = line("b", "secundaria", "Estrutura", "1000000", "800000000000");
    contract
        .attach_work(actor(11), work(&budget, "principal"))
        .unwrap();
    let prior = contract.clone();
    assert_eq!(
        contract.attach_work(actor(11), work(&budget, "secundaria")),
        Err(ContractError::Decimal(DecimalError::Overflow))
    );
    assert_eq!(contract, prior);
}

#[test]
fn explicit_signature_and_policy_references_are_required_without_promoting_internal_approval() {
    let mut draft = sample_draft(1, "42.50");
    draft.policies.signature = SignaturePolicy::ElectronicQualified;
    draft.documents.clear();
    let mut contract =
        Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft.clone()).unwrap();
    contract
        .attach_work(actor(11), work(&approved_budget(), "principal"))
        .unwrap();
    assert_eq!(
        contract.formalize(actor(11), at()),
        Err(ContractError::Policy)
    );
    draft.policies.adjustment = AdjustmentPolicy::Index {
        mode: AdjustmentMode::PerWork,
        source: "Índice contratual fictício".into(),
        price_base_on: date("2027-01-01"),
        reference_on: date("2027-02-01"),
        interval_months: 6,
        allow_negative: false,
    };
    assert_eq!(
        contract.update_draft(actor(11), draft, "Configuração fictícia"),
        Err(ContractError::Policy)
    );
}

#[test]
fn ordinary_items_in_the_same_title_remain_eligible_but_the_fee_never_includes_itself() {
    let mut budget = approved_budget();
    budget.lines = vec![
        line("estrutura", "principal", "Escopo", "1", "10000"),
        line("supervisao", "principal", "Escopo", "1", "2000"),
    ];
    let snap = ContractWork::from_approved_budget(
        source(1, &budget),
        "principal",
        date("2027-01-01"),
        &BTreeMap::new(),
        vec![incidence("supervisao", &["Escopo"], "20", true)],
    )
    .unwrap();
    assert_eq!(snap.total().to_string(), "12000.00");
    let details = snap.services()[1].incidence.as_ref().unwrap();
    assert_eq!(details.base_value.to_string(), "10000.00");
    assert!(details.base[0].included_incidence_services.is_empty());
    let mut wrong_scope = source(1, &budget);
    wrong_scope.scope = id(61);
    assert_eq!(
        ContractWork::from_approved_budget(
            wrong_scope,
            "principal",
            date("2027-01-01"),
            &BTreeMap::new(),
            vec![]
        ),
        Err(ContractError::Budget)
    );
}

#[test]
fn conditions_preserve_multiple_clauses_without_accepting_other_control_characters() {
    let mut draft = sample_draft(1, "42.50");
    draft.conditions = "Primeira cláusula.\r\nSegunda cláusula.".into();
    let contract = Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft.clone()).unwrap();
    assert_eq!(
        contract.draft().conditions,
        "Primeira cláusula.\nSegunda cláusula."
    );
    draft.conditions.push('\0');
    assert_eq!(
        Contract::create(tenant(1), id(20), 1, 2027, actor(11), draft),
        Err(ContractError::Header)
    );
}

#[test]
fn changing_live_manager_authority_preserves_previous_contract_history() {
    let mut contract = Contract::create(
        tenant(1),
        id(20),
        1,
        2027,
        actor(11),
        sample_draft(1, "42.50"),
    )
    .unwrap();
    let original = contract.clone();
    assert_eq!(
        contract.update_managers_from_authority(BTreeSet::new()),
        Err(ContractError::LastManager)
    );
    assert_eq!(contract, original);
    contract
        .update_managers_from_authority(BTreeSet::from([actor(12)]))
        .unwrap();
    assert_eq!(
        contract.require_manager(actor(11)),
        Err(ContractError::Manager)
    );
    contract.require_manager(actor(12)).unwrap();
    assert_eq!(original.managers(), &BTreeSet::from([actor(11)]));
    assert_eq!(contract.managers(), &BTreeSet::from([actor(12)]));
}
