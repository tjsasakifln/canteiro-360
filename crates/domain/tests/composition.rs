//! Issue 17: composições, incidências, encargos, BDI e desconto (política C360-PRECO-1).
//! Dados fictícios. Os casos P, I, K, U, T, G e O são os do plano e da validação. Os
//! vetores independentes, calculados à mão a partir da política, estão em
//! docs/validacao/issue-017/vetores-preco.json e são conferidos por
//! tools/calculation-verification/tests/pricing.rs.
use canteiro_domain::composition::*;
use canteiro_domain::decimal::*;
use canteiro_domain::units::MeasureUnit;
use std::collections::BTreeMap;

fn d(v: &str) -> ExactDecimal {
    v.parse().unwrap()
}
fn pct(v: &str) -> Percent {
    v.parse().unwrap()
}
fn up(v: &str) -> UnitPrice {
    v.parse().unwrap()
}
fn coef(v: &str) -> Coefficient {
    v.parse().unwrap()
}
fn qty(v: &str) -> Quantity {
    v.parse().unwrap()
}

fn params(bdi: &str, bdi_mode: ApplyMode, discount: &str) -> PriceParameters {
    PriceParameters {
        charges: None,
        charges_mode: ApplyMode::Incorporated,
        bdi: pct(bdi),
        bdi_mode,
        discount: pct(discount),
        equipment_interest: None,
        reference_salary: None,
        hours_per_month: None,
    }
}

fn item(
    position: u32,
    category: ComponentCategory,
    c: &str,
    price: &str,
    unit: MeasureUnit,
) -> Line {
    Line {
        position,
        label: format!("ITEM-{position}"),
        category,
        kind: LineKind::Item {
            coefficient: coef(c),
            line_unit: unit,
            item_unit: unit,
            conversion: None,
            price: Some(up(price)),
            equipment_use: None,
        },
    }
}

fn incidence(position: u32, rate: &str, bases: Vec<IncidenceBase>) -> Line {
    Line {
        position,
        label: format!("INC-{position}"),
        category: ComponentCategory::Incidence,
        kind: LineKind::Incidence {
            rate: pct(rate),
            bases,
        },
    }
}

fn formula(lines: Vec<Line>) -> CompositionInput {
    CompositionInput {
        mode: CostMode::Formula,
        productivity: None,
        lines,
    }
}

fn cost(input: &CompositionInput, p: &PriceParameters) -> String {
    compute(input, p).unwrap().direct_cost.to_string()
}

#[test]
fn p1_to_p4_price_follows_the_policy_and_identifies_free_items() {
    // Critério 1: custo 100, BDI 20% e desconto 10% resultam PU 108.
    let p1 = price_service(
        up("100"),
        PriceBasis::DirectCost,
        &params("20", ApplyMode::Apply, "10"),
    )
    .unwrap();
    assert_eq!(p1.unit_price.to_string(), "108.000000");
    assert!(!p1.free && p1.bdi_applied);
    assert_eq!(p1.bdi_amount, d("20"));
    assert_eq!(p1.discount_amount, d("12"));
    // BDI já incorporado na fonte: não é aplicado de novo.
    let p2 = price_service(
        up("100"),
        PriceBasis::DirectCost,
        &params("20", ApplyMode::Incorporated, "10"),
    )
    .unwrap();
    assert_eq!(p2.unit_price.to_string(), "90.000000");
    assert!(!p2.bdi_applied);
    // Critério 5: desconto de 100% identifica item gratuito, distinto de custo zero.
    let p3 = price_service(
        up("100"),
        PriceBasis::DirectCost,
        &params("0", ApplyMode::Apply, "100"),
    )
    .unwrap();
    assert_eq!(
        (p3.unit_price.to_string().as_str(), p3.free),
        ("0.000000", true)
    );
    let p4 = price_service(
        up("0"),
        PriceBasis::DirectCost,
        &params("20", ApplyMode::Apply, "0"),
    )
    .unwrap();
    assert_eq!(
        (p4.unit_price.to_string().as_str(), p4.free),
        ("0.000000", false)
    );
}

#[test]
fn p5_p6_o1_out_of_range_negative_and_overflow_are_refused() {
    // Critério 5: desconto de 150% recusado; BDI acima de 1.000% recusado.
    assert_eq!(
        price_service(
            up("100"),
            PriceBasis::DirectCost,
            &params("20", ApplyMode::Apply, "150")
        ),
        Err(CompositionError::Discount)
    );
    assert_eq!(
        price_service(
            up("100"),
            PriceBasis::DirectCost,
            &params("1000.000001", ApplyMode::Apply, "0")
        ),
        Err(CompositionError::Bdi)
    );
    // Coeficiente, custo e PU negativos não existem nos tipos.
    assert_eq!("-1".parse::<Coefficient>(), Err(DecimalError::Negative));
    assert_eq!("-5".parse::<UnitPrice>(), Err(DecimalError::Negative));
    assert_eq!(
        "-0.000001".parse::<UnitPrice>(),
        Err(DecimalError::Negative)
    );
    assert_eq!("1.0000001".parse::<Coefficient>(), Err(DecimalError::Scale));
    assert_eq!(
        CompositionError::from(DecimalError::Negative),
        CompositionError::Negative
    );
    // O1: o produto não cabe; nada é reduzido em silêncio.
    let big = formula(vec![item(
        1,
        ComponentCategory::Material,
        "99999999999999.999999",
        "99999999999999.999999",
        MeasureUnit::Unit,
    )]);
    assert_eq!(
        compute(&big, &params("0", ApplyMode::Apply, "0")),
        Err(CompositionError::Overflow)
    );
}

#[test]
fn p7_selling_price_receives_the_discount_but_no_bdi_and_cannot_compose_another() {
    // Decisão 0015, P20 (revisão 017, I-3): calculos.md §3.1 zera só o BDI do preço de
    // venda; o desconto do conjunto se aplica, e 100% marca gratuito.
    let p = price_service(
        up("120"),
        PriceBasis::SellingPrice,
        &params("20", ApplyMode::Apply, "10"),
    )
    .unwrap();
    assert_eq!(p.unit_price.to_string(), "108.000000");
    assert_eq!(p.discount_amount, d("12"));
    assert!(!p.bdi_applied && !p.free);
    assert!(p.note.contains("o desconto de 10% foi aplicado"));
    let free = price_service(
        up("200"),
        PriceBasis::SellingPrice,
        &params("20", ApplyMode::Apply, "100"),
    )
    .unwrap();
    assert_eq!(free.unit_price.to_string(), "0.000000");
    assert!(free.free && !free.bdi_applied);
    let parent = formula(vec![Line {
        position: 1,
        label: "B002".into(),
        category: ComponentCategory::Service,
        kind: LineKind::Child {
            coefficient: coef("1"),
            code: "B002".into(),
            direct_cost: up("120"),
            basis: PriceBasis::SellingPrice,
        },
    }]);
    assert_eq!(
        compute(&parent, &params("20", ApplyMode::Apply, "0")),
        Err(CompositionError::SellingPriceNeedsClassification {
            code: "B002".into()
        })
    );
}

#[test]
fn i1_to_i4_incidence_has_a_declared_base_without_itself() {
    let p = params("0", ApplyMode::Apply, "0");
    // Critério 3: 10% sobre base 100 gera 10.
    let i1 = formula(vec![
        item(
            1,
            ComponentCategory::Material,
            "1",
            "100",
            MeasureUnit::Unit,
        ),
        incidence(2, "10", vec![IncidenceBase::Position(1)]),
    ]);
    let m = compute(&i1, &p).unwrap();
    assert_eq!(m.lines[1].value, Some(d("10")));
    assert_eq!(m.direct_cost.to_string(), "110.000000");
    // A própria incidência, ou a categoria das incidências, não entram na base.
    for bases in [
        vec![IncidenceBase::Position(1), IncidenceBase::Position(2)],
        vec![IncidenceBase::Category(ComponentCategory::Incidence)],
    ] {
        let bad = formula(vec![
            item(
                1,
                ComponentCategory::Material,
                "1",
                "100",
                MeasureUnit::Unit,
            ),
            incidence(2, "10", bases),
        ]);
        assert_eq!(
            compute(&bad, &p),
            Err(CompositionError::IncidenceSelfBase { position: 2 })
        );
    }
    assert_eq!(
        compute(
            &formula(vec![
                item(1, ComponentCategory::Material, "1", "1", MeasureUnit::Unit),
                incidence(2, "10", vec![])
            ]),
            &p
        ),
        Err(CompositionError::EmptyIncidenceBase { position: 2 })
    );
    assert_eq!(
        compute(
            &formula(vec![incidence(2, "10", vec![IncidenceBase::Position(9)])]),
            &p
        ),
        Err(CompositionError::MissingBase {
            position: 2,
            base: 9
        })
    );
    // I3: incidência sobre outra só por escolha explícita, na ordem certa.
    let mut i3 = formula(vec![
        incidence(
            4,
            "5",
            vec![
                IncidenceBase::Category(ComponentCategory::Labor),
                IncidenceBase::Position(3),
            ],
        ),
        item(1, ComponentCategory::Material, "2", "30", MeasureUnit::Unit),
        item(2, ComponentCategory::Labor, "1", "18", MeasureUnit::Hour),
        incidence(
            3,
            "10",
            vec![IncidenceBase::Category(ComponentCategory::Material)],
        ),
    ]);
    let m = compute(&i3, &p).unwrap();
    let inc: BTreeMap<u32, ExactDecimal> = m
        .lines
        .iter()
        .filter_map(|l| Some((l.position, l.value?)))
        .collect();
    assert_eq!(inc[&3], d("6"));
    assert_eq!(inc[&4], d("1.2"));
    assert_eq!(m.direct_cost.to_string(), "85.200000");
    // I4: duas incidências que se escolhem formam ciclo.
    i3.lines[3] = incidence(3, "10", vec![IncidenceBase::Position(4)]);
    match compute(&i3, &p) {
        Err(CompositionError::IncidenceCycle { path }) => {
            assert_eq!(path.len(), 3, "{path:?}");
            assert_eq!(path.first(), path.last());
        }
        other => panic!("{other:?}"),
    }
}

fn k1() -> CompositionInput {
    let equipment = |position, c: &str, price: &str, u| Line {
        position,
        label: format!("EQ-{position}"),
        category: ComponentCategory::Equipment,
        kind: LineKind::Item {
            coefficient: coef(c),
            line_unit: MeasureUnit::Hour,
            item_unit: MeasureUnit::Hour,
            conversion: None,
            price: Some(up(price)),
            equipment_use: Some(u),
        },
    };
    let lines = vec![
        item(
            1,
            ComponentCategory::Material,
            "2",
            "30",
            MeasureUnit::Kilogram,
        ),
        item(2, ComponentCategory::Labor, "0.5", "20", MeasureUnit::Hour),
        equipment(3, "0.1", "150", EquipmentUse::Productive),
        equipment(4, "0.05", "40", EquipmentUse::Unproductive),
        incidence(
            5,
            "5",
            vec![IncidenceBase::Category(ComponentCategory::Labor)],
        ),
    ];
    formula(lines)
}

#[test]
fn k1_k2_two_parameter_sets_give_distinct_results_with_memory_by_category() {
    let mut a = params("25", ApplyMode::Apply, "0");
    a.charges = Some(pct("80"));
    a.charges_mode = ApplyMode::Apply;
    let m1 = compute(&k1(), &a).unwrap();
    assert_eq!(m1.direct_cost.to_string(), "95.900000");
    let totals: BTreeMap<_, _> = m1
        .categories
        .iter()
        .map(|c| (c.category, c.total))
        .collect();
    assert_eq!(totals[&ComponentCategory::Material], d("60"));
    assert_eq!(totals[&ComponentCategory::Labor], d("18"));
    assert_eq!(totals[&ComponentCategory::Equipment], d("17"));
    assert_eq!(totals[&ComponentCategory::Incidence], d("0.9"));
    let pu1 = price_service(m1.direct_cost, PriceBasis::DirectCost, &a).unwrap();
    assert_eq!(pu1.unit_price.to_string(), "119.875000");
    // ORC18: outro conjunto, sem afetar o primeiro.
    let b = params("20", ApplyMode::Apply, "0");
    let m2 = compute(&k1(), &b).unwrap();
    assert_eq!(m2.direct_cost.to_string(), "87.500000");
    let pu2 = price_service(m2.direct_cost, PriceBasis::DirectCost, &b).unwrap();
    assert_eq!(pu2.unit_price.to_string(), "105.000000");
    let diff = price_diff(&pu1, &pu2).unwrap();
    assert_eq!(diff.last().unwrap().difference, d("-14.875"));
    assert_eq!(compute(&k1(), &a).unwrap(), m1);
    // Encargos para aplicar sem percentual: recusado, sem padrão inventado.
    let mut c = params("0", ApplyMode::Apply, "0");
    c.charges_mode = ApplyMode::Apply;
    assert_eq!(compute(&k1(), &c), Err(CompositionError::MissingCharges));
}

#[test]
fn k3_k5_crew_productivity_and_rounding() {
    let crew = |position, category, q: &str, price: &str| Line {
        position,
        label: format!("EQUIPE-{position}"),
        category,
        kind: LineKind::Crew {
            quantity: coef(q),
            price: Some(up(price)),
        },
    };
    let p = params("0", ApplyMode::Apply, "0");
    let mut input = CompositionInput {
        mode: CostMode::Formula,
        productivity: Some(qty("4")),
        lines: vec![
            crew(1, ComponentCategory::Labor, "1", "20"),
            crew(2, ComponentCategory::Labor, "2", "12"),
        ],
    };
    assert_eq!(cost(&input, &p), "11.000000");
    input.productivity = Some(qty("3"));
    let m = compute(&input, &p).unwrap();
    assert_eq!(m.lines[0].value, Some(d("6.6666666667")));
    assert_eq!(m.direct_cost.to_string(), "14.666667");
    input.productivity = None;
    assert_eq!(
        compute(&input, &p),
        Err(CompositionError::MissingProductivity)
    );
    // K5: 0,000001 × 0,5 arredonda a 6 casas com empate afastando de zero.
    let k5 = formula(vec![item(
        1,
        ComponentCategory::Material,
        "0.000001",
        "0.5",
        MeasureUnit::Unit,
    )]);
    assert_eq!(cost(&k5, &p), "0.000001");
}

#[test]
fn k6_informed_cost_does_not_run_the_formula() {
    // A linha estouraria se fosse calculada: o custo informado não a executa (ORC14).
    let input = CompositionInput {
        mode: CostMode::Informed {
            cost: up("50"),
            basis: PriceBasis::DirectCost,
        },
        productivity: None,
        lines: vec![item(
            1,
            ComponentCategory::Material,
            "99999999999999.999999",
            "99999999999999.999999",
            MeasureUnit::Unit,
        )],
    };
    let m = compute(&input, &params("0", ApplyMode::Apply, "0")).unwrap();
    assert!(m.informed);
    assert_eq!(m.direct_cost.to_string(), "50.000000");
    assert!(
        m.lines
            .iter()
            .all(|l| l.value.is_none() && l.formula.contains("não somado"))
    );
}

#[test]
fn u1_u2_t1_t2_units_need_explicit_conversion_and_keep_the_physical_value() {
    let p = params("0", ApplyMode::Apply, "0");
    // Critério 4: componente em m, item em km, conversão registrada 1 km = 1000 m.
    let line = |conversion| Line {
        position: 1,
        label: "CABO".into(),
        category: ComponentCategory::Material,
        kind: LineKind::Item {
            coefficient: coef("1"),
            line_unit: MeasureUnit::Metre,
            item_unit: MeasureUnit::Kilometre,
            conversion,
            price: Some(up("2000")),
            equipment_use: None,
        },
    };
    let km = Conversion {
        from: MeasureUnit::Metre,
        to: MeasureUnit::Kilometre,
        factor: "1000".parse().unwrap(),
    };
    let m = compute(&formula(vec![line(Some(km))]), &p).unwrap();
    assert_eq!(m.direct_cost.to_string(), "2.000000");
    assert!(m.lines[0].conversion.as_deref().unwrap().contains("1000"));
    // A mesma conversão no outro sentido dá o mesmo valor.
    let reverse = Conversion {
        from: MeasureUnit::Kilometre,
        to: MeasureUnit::Metre,
        factor: "0.001".parse().unwrap(),
    };
    assert_eq!(cost(&formula(vec![line(Some(reverse))]), &p), "2.000000");
    assert_eq!(
        compute(&formula(vec![line(None)]), &p),
        Err(CompositionError::UnitMismatch {
            position: 1,
            line: "m".into(),
            item: "km".into()
        })
    );
    // Conversão de outro par não serve.
    let other = Conversion {
        from: MeasureUnit::Kilogram,
        to: MeasureUnit::Tonne,
        factor: "1000".parse().unwrap(),
    };
    assert!(matches!(
        compute(&formula(vec![line(Some(other))]), &p),
        Err(CompositionError::UnitMismatch { .. })
    ));
    // T1 e T2: transporte 2,5 t × 12 km × 0,80; 12.000 m só com a conversão confirmada.
    let transport = |distance| {
        formula(vec![Line {
            position: 1,
            label: "TRANSP".into(),
            category: ComponentCategory::Transport,
            kind: LineKind::Transport {
                mass: qty("2.5"),
                distance,
                price: Some(up("0.80")),
            },
        }])
    };
    assert_eq!(
        cost(&transport(Distance::Kilometres(qty("12"))), &p),
        "24.000000"
    );
    let metres = compute(
        &transport(Distance::Metres {
            value: qty("12000"),
            confirmed: true,
        }),
        &p,
    )
    .unwrap();
    assert_eq!(metres.direct_cost.to_string(), "24.000000");
    assert!(
        metres.lines[0]
            .conversion
            .as_deref()
            .unwrap()
            .contains("12 km")
    );
    assert_eq!(
        compute(
            &transport(Distance::Metres {
                value: qty("12000"),
                confirmed: false
            }),
            &p
        ),
        Err(CompositionError::DistanceUnit)
    );
}

#[test]
fn missing_price_is_not_zero() {
    let mut line = item(1, ComponentCategory::Material, "1", "1", MeasureUnit::Unit);
    if let LineKind::Item { price, .. } = &mut line.kind {
        *price = None;
    }
    assert_eq!(
        compute(&formula(vec![line]), &params("0", ApplyMode::Apply, "0")),
        Err(CompositionError::MissingPrice { position: 1 })
    );
}

#[test]
fn g1_to_g5_cycles_are_refused_with_the_path_and_diamonds_accepted() {
    let g = |edges: &[(u8, &[u8])]| -> Graph<u8> {
        edges
            .iter()
            .map(|(id, ch)| (*id, (format!("C{id}"), ch.to_vec())))
            .collect()
    };
    // Critério 2: A depende de B, que depende de A.
    let graph = g(&[(1, &[2]), (2, &[])]);
    assert_eq!(
        check_graph(&graph, 2, "C2", &[1]),
        Err(CompositionError::Cycle {
            path: vec!["C2".into(), "C1".into(), "C2".into()]
        })
    );
    assert_eq!(
        check_graph(&g(&[]), 1, "C1", &[1]),
        Err(CompositionError::Cycle {
            path: vec!["C1".into(), "C1".into()]
        })
    );
    let chain = g(&[(1, &[2]), (2, &[3]), (3, &[])]);
    assert_eq!(
        check_graph(&chain, 3, "C3", &[1]),
        Err(CompositionError::Cycle {
            path: vec!["C3".into(), "C1".into(), "C2".into(), "C3".into()]
        })
    );
    let text = CompositionError::Cycle {
        path: vec!["A".into(), "B".into(), "A".into()],
    }
    .to_string();
    assert!(text.contains("A → B → A"), "{text}");
    // Diamante aceito; dependentes pelo grafo reverso (ORC16).
    let diamond = g(&[(1, &[2, 3]), (2, &[4]), (3, &[4]), (4, &[]), (5, &[])]);
    assert_eq!(check_graph(&diamond, 1, "C1", &[2, 3]), Ok(()));
    assert_eq!(
        dependents(&diamond, 4).into_iter().collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(dependents(&diamond, 5).is_empty());
    // G5: mais de 32 níveis.
    let mut deep: Graph<u8> = BTreeMap::new();
    for i in 0..33u8 {
        deep.insert(i, (format!("C{i}"), vec![i + 1]));
    }
    deep.insert(33, ("C33".into(), vec![]));
    assert_eq!(
        check_graph(&deep, 33, "C33", &[]),
        Err(CompositionError::TooDeep)
    );
}

#[test]
fn policy_is_versioned_and_unknown_versions_are_refused() {
    assert_eq!(
        PricingPolicy::require("C360-PRECO-1"),
        Ok(PricingPolicy::C360Preco1)
    );
    assert_eq!(
        PricingPolicy::require("C360-PRECO-9"),
        Err(DecimalError::UnknownPolicy)
    );
}

#[test]
fn categories_follow_the_catalog_and_texts_have_no_dashes() {
    assert_eq!(
        ComponentCategory::allowed_for_catalog("material"),
        &[ComponentCategory::Material, ComponentCategory::Fuel]
    );
    assert!(ComponentCategory::allowed_for_catalog("labor").contains(&ComponentCategory::Labor));
    assert!(ComponentCategory::allowed_for_catalog("x").is_empty());
    for e in [
        CompositionError::Discount,
        CompositionError::MissingCharges,
        CompositionError::IncidenceSelfBase { position: 1 },
        CompositionError::SellingPriceNeedsClassification { code: "X".into() },
    ] {
        let t = e.to_string();
        assert!(!t.contains('—') && !t.contains('–'), "{t}");
    }
}

#[test]
fn review_017_m1_conversion_and_transport_are_rounded_once() {
    let p = params("0", ApplyMode::Apply, "0");
    // 1 m³ = 3 t; linha em t, item em m³ a R$ 1.000.000: 1 ÷ 3 × 1.000.000 com um só
    // arredondamento a 10 casas, não 0,3333333333 × 1.000.000.
    let line = Line {
        position: 1,
        label: "AGREGADO".into(),
        category: ComponentCategory::Material,
        kind: LineKind::Item {
            coefficient: coef("1"),
            line_unit: MeasureUnit::Tonne,
            item_unit: MeasureUnit::CubicMetre,
            conversion: Some(Conversion {
                from: MeasureUnit::Tonne,
                to: MeasureUnit::CubicMetre,
                factor: "3".parse().unwrap(),
            }),
            price: Some(up("1000000")),
            equipment_use: None,
        },
    };
    let m = compute(&formula(vec![line]), &p).unwrap();
    assert_eq!(
        m.lines[0].value.unwrap().fixed_text(10).unwrap(),
        "333333.3333333333"
    );
    assert_eq!(m.direct_cost.to_string(), "333333.333333");
    // Transporte: 0,3333333 t × 3 km × 1.000.000 por t·km sem arredondar o momento.
    let transport = Line {
        position: 1,
        label: "FRETE".into(),
        category: ComponentCategory::Transport,
        kind: LineKind::Transport {
            mass: qty("0.333333"),
            distance: Distance::Metres {
                value: qty("3333.333333"),
                confirmed: true,
            },
            price: Some(up("1000000")),
        },
    };
    let m = compute(&formula(vec![transport]), &p).unwrap();
    // 0,333333 × 3,333333333 = 1,111109999888889 (exato); × 1.000.000 =
    // 1.111.109,999888889 → 1.111.109,9998888890 a 10 casas. Arredondar o momento antes
    // daria 1.111.109,9999.
    assert_eq!(
        m.lines[0].value.unwrap().fixed_text(10).unwrap(),
        "1111109.9998888890"
    );
}

#[test]
fn review_017_m2_incidence_cycle_path_is_never_empty() {
    // 1 sobre material; 3 sobre 1 e 4; 4 sobre 3: o ciclo é 3 → 4 → 3.
    let lines = vec![
        item(
            5,
            ComponentCategory::Material,
            "1",
            "100",
            MeasureUnit::Unit,
        ),
        incidence(
            1,
            "10",
            vec![IncidenceBase::Category(ComponentCategory::Material)],
        ),
        incidence(
            3,
            "10",
            vec![IncidenceBase::Position(1), IncidenceBase::Position(4)],
        ),
        incidence(4, "10", vec![IncidenceBase::Position(3)]),
    ];
    let Err(CompositionError::IncidenceCycle { path }) =
        compute(&formula(lines), &params("0", ApplyMode::Apply, "0"))
    else {
        panic!("ciclo esperado");
    };
    assert_eq!(path, vec!["3 (INC-3)", "4 (INC-4)", "3 (INC-3)"]);
    let text = CompositionError::IncidenceCycle { path }.to_string();
    assert!(text.contains("3 (INC-3) → 4 (INC-4) → 3 (INC-3)"), "{text}");
}

#[test]
fn review_017_m3_interest_and_hours_have_their_own_messages() {
    let mut p = params("0", ApplyMode::Apply, "0");
    p.equipment_interest = Some(pct("1000.000001"));
    let e = p.validate().unwrap_err().to_string();
    assert!(e.contains("juros de equipamento"), "{e}");
    let mut p = params("0", ApplyMode::Apply, "0");
    p.hours_per_month = Some(qty("0"));
    let e = p.validate().unwrap_err().to_string();
    assert!(e.contains("horas por mês"), "{e}");
}
