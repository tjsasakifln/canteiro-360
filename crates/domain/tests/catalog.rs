//! Issue 16: regras puras dos catálogos de custos. Dados fictícios.
use canteiro_domain::CivilDate;
use canteiro_domain::catalog::*;
use canteiro_domain::decimal::{Factor, UnitPrice};
use canteiro_domain::units::MeasureUnit as U;
use std::collections::BTreeMap;

fn c(text: &str) -> Competence {
    text.parse().unwrap()
}
fn p(text: &str) -> UnitPrice {
    text.parse().unwrap()
}
fn item(code: &str, unit: U, price: Option<&str>) -> EditionItem {
    EditionItem {
        code: code.into(),
        description: format!("Item fictício {code}"),
        category: CatalogCategory::Material,
        unit,
        price: price.map(p),
    }
}

#[test]
fn competence_is_month_and_year_shown_as_such() {
    let march = c("2021-03");
    assert_eq!(march.to_string(), "03/2021");
    assert_eq!(march.canonical(), "2021-03");
    assert_eq!(march.first_day(), "2021-03-01");
    assert_eq!(c("2021-03-01"), march);
    for bad in [
        "2021-3",
        "21-03",
        "2021-13",
        "2021-00",
        "1989-12",
        "2101-01",
        "2021/03",
        "2021-03-02",
    ] {
        assert!(bad.parse::<Competence>().is_err(), "{bad}");
    }
    assert_eq!(serde_json::to_string(&march).unwrap(), "\"2021-03\"");
    assert!(serde_json::from_str::<Competence>("202103").is_err());
    assert!(serde_json::from_str::<Competence>("\"2021-3\"").is_err());
    assert_eq!(march.months_until(c("2026-12")), 69);
    assert_eq!(
        Competence::of("2026-12-23".parse::<CivilDate>().unwrap()).unwrap(),
        c("2026-12")
    );
}

#[test]
fn price_2021_is_outdated_and_never_current() {
    let now = c("2026-12");
    let f = freshness(c("2021-03"), None, now, 6);
    assert_eq!(
        f,
        Freshness::Outdated {
            months_old: 69,
            newer: None
        }
    );
    let text = freshness_text(c("2021-03"), f);
    assert!(
        text.contains("03/2021") && text.contains("69 meses"),
        "{text}"
    );
    assert!(
        !text.contains("preço atual") && !text.contains(" atual"),
        "{text}"
    );
    assert_eq!(
        freshness(c("2026-07"), None, now, 6),
        Freshness::Current { months_old: 5 }
    );
    assert_eq!(
        freshness(c("2026-06"), None, now, 6),
        Freshness::Current { months_old: 6 }
    );
    assert_eq!(
        freshness(c("2026-05"), None, now, 6),
        Freshness::Outdated {
            months_old: 7,
            newer: None
        }
    );
    // Edição mais nova da mesma série torna a anterior desatualizada, mesmo recente.
    assert_eq!(
        freshness(c("2026-09"), Some(c("2026-10")), now, 6),
        Freshness::Outdated {
            months_old: 3,
            newer: Some(c("2026-10"))
        }
    );
    // A própria edição mais nova não conta como mais nova que ela mesma.
    assert!(!freshness(c("2026-10"), Some(c("2026-10")), now, 6).outdated());
    assert!(
        freshness_text(
            c("2026-09"),
            freshness(c("2026-09"), Some(c("2026-10")), now, 6)
        )
        .contains("10/2026")
    );
}

#[test]
fn units_must_fit_the_category() {
    use CatalogCategory as K;
    assert!(!K::Labor.allows(U::SquareMetre));
    assert!(K::Labor.allows(U::Hour) && K::Labor.allows(U::Month));
    assert!(K::Transport.allows(U::TonneKilometre));
    assert!(!K::Material.allows(U::TonneKilometre));
    assert!(!K::Material.allows(U::Hour));
    assert!(K::Service.allows(U::Month) && K::Service.allows(U::SquareMetre));
    assert!(!K::Equipment.allows(U::Kilogram));
    assert_eq!(K::Labor.allowed_text(), "h, mês");
    assert_eq!(K::from_file("mao_de_obra"), Some(K::Labor));
    assert_eq!(K::from_file("Mão de obra"), None);
}

#[test]
fn file_units_accept_listed_spellings_only() {
    assert_eq!(file_unit("m2"), Some(U::SquareMetre));
    assert_eq!(file_unit("m²"), Some(U::SquareMetre));
    assert_eq!(file_unit("tkm"), Some(U::TonneKilometre));
    assert_eq!(file_unit("mes"), Some(U::Month));
    assert_eq!(file_unit("l"), Some(U::Litre));
    for bad in ["M2", "kgs", "", "m 2", "TKM", "un."] {
        assert_eq!(file_unit(bad), None, "{bad}");
    }
}

#[test]
fn codes_descriptions_and_prices_are_strict() {
    assert_eq!(item_code(" CIM-001 ").unwrap(), "CIM-001");
    assert!(item_code("cim-001").is_ok());
    for bad in ["", "-CIM", "CIM 001", "CIMÉ", &"A".repeat(41), "=SOMA(A1)"] {
        assert!(item_code(bad).is_err(), "{bad}");
    }
    assert!(item_description("A").is_err());
    assert!(item_description("Cimento\nfictício").is_err());
    assert_eq!(reference_price(Some(p("0"))), Err(CatalogError::ZeroPrice));
    assert_eq!(
        reference_price(Some(p("0.000000"))),
        Err(CatalogError::ZeroPrice)
    );
    assert_eq!(reference_price(None), Ok(None));
    assert_eq!(
        reference_price(Some(p("0.85")))
            .unwrap()
            .unwrap()
            .to_string(),
        "0.850000"
    );
    assert!("-1".parse::<UnitPrice>().is_err());
    assert!("0.1234567".parse::<UnitPrice>().is_err());
}

#[test]
fn conversion_makes_prices_comparable_only_when_registered() {
    let kg_to_t =
        UnitConversion::new(U::Kilogram, U::Tonne, "1000".parse::<Factor>().unwrap()).unwrap();
    assert_eq!(
        kg_to_t
            .price_in(p("0.85"), U::Kilogram, U::Tonne)
            .unwrap()
            .to_string(),
        "850.000000"
    );
    assert_eq!(
        kg_to_t
            .price_in(p("870"), U::Tonne, U::Kilogram)
            .unwrap()
            .to_string(),
        "0.870000"
    );
    assert_eq!(kg_to_t.price_in(p("1"), U::Hour, U::Tonne), None);
    let a = vec![
        item("CIM-001", U::Kilogram, Some("0.85")),
        item("AREIA-01", U::CubicMetre, Some("100")),
    ];
    let b = vec![
        item("CIM-001", U::Tonne, Some("870")),
        item("AREIA-01", U::CubicMetre, Some("95.5")),
        item("BRITA-01", U::CubicMetre, None),
    ];
    let mut conversions = BTreeMap::new();
    conversions.insert("CIM-001".to_owned(), vec![kg_to_t]);
    let (diff, same) = compare_editions(&a, &b, &conversions);
    assert_eq!(same, 0);
    assert_eq!(diff.len(), 3);
    match &diff[0] {
        ItemDiff::Changed {
            change: Some(c),
            unit_changed: false,
            ..
        } => {
            assert_eq!(c.difference.fixed_text(6).unwrap(), "-4.500000");
            assert_eq!(c.percent.unwrap().fixed_text(6).unwrap(), "-4.500000");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&diff[1], ItemDiff::Added(i) if i.code == "BRITA-01" && i.price.is_none()));
    match &diff[2] {
        ItemDiff::Changed {
            comparable_before: Some(cb),
            change: Some(c),
            unit_changed: true,
            convertible: true,
            ..
        } => {
            assert_eq!(cb.to_string(), "850.000000");
            assert_eq!(c.difference.fixed_text(6).unwrap(), "20.000000");
            assert_eq!(c.percent.unwrap().fixed_text(6).unwrap(), "2.352941");
        }
        other => panic!("{other:?}"),
    }
    // Sem conversão, unidades diferentes nunca têm percentual.
    let (diff, _) = compare_editions(&a, &b, &BTreeMap::new());
    assert!(matches!(
        &diff[2],
        ItemDiff::Changed {
            change: None,
            convertible: false,
            comparable_before: None,
            ..
        }
    ));
}

#[test]
fn conversions_need_two_units_and_a_positive_factor() {
    assert_eq!(
        UnitConversion::new(U::Kilogram, U::Kilogram, "1".parse().unwrap()),
        Err(CatalogError::SameUnit)
    );
    assert_eq!(
        UnitConversion::new(U::Kilogram, U::Tonne, "0".parse().unwrap()),
        Err(CatalogError::ConversionFactor)
    );
    assert!("0.00000000001".parse::<Factor>().is_err());
    assert!(UnitConversion::new(U::Kilogram, U::Tonne, "0.0000000001".parse().unwrap()).is_ok());
}

#[test]
fn import_transitions_and_abilities() {
    use ImportStatus as S;
    assert!(S::Validating.can_become(S::Ready));
    assert!(S::Ready.can_become(S::Published));
    assert!(!S::Invalid.can_become(S::Published));
    assert!(!S::Published.can_become(S::Discarded));
    assert!(!S::Published.can_become(S::Validating));
    assert!(!S::Discarded.can_become(S::Ready));
    let admin = CatalogAbilities::resolve(&[], true, true);
    assert!(admin.view && !admin.manage && !admin.review);
    assert!(!CatalogAbilities::resolve(&[], true, false).view);
    assert!(!CatalogAbilities::resolve(&[], false, true).view);
    let reviewer = CatalogAbilities::resolve(&[CatalogCapability::Review], false, false);
    assert!(reviewer.view && reviewer.review && !reviewer.manage);
    let (a, b, r) = (
        uuid::Uuid::from_u128(1),
        uuid::Uuid::from_u128(2),
        uuid::Uuid::from_u128(3),
    );
    assert!(independent_reviewer(r, a, b, &[]));
    assert!(!independent_reviewer(a, a, b, &[]));
    assert!(!independent_reviewer(b, a, b, &[]));
    assert!(!independent_reviewer(r, a, b, &[r]));
}

#[test]
fn licenses_require_their_terms_and_expire_without_hiding_history() {
    let today: CivilDate = "2026-12-23".parse().unwrap();
    let base = LicenseTerms {
        kind: LicenseKind::Own,
        holder: None,
        reference: None,
        url: None,
        accessed_on: None,
        valid_until: None,
    };
    assert!(base.validate(today).is_ok());
    let public = LicenseTerms {
        kind: LicenseKind::PublicReference,
        ..base.clone()
    };
    assert_eq!(public.validate(today), Err(CatalogError::PublicTerms));
    let public = LicenseTerms {
        url: Some("https://exemplo.invalid/base".into()),
        accessed_on: Some(today),
        ..public
    };
    assert!(public.validate(today).is_ok());
    assert_eq!(
        LicenseTerms {
            url: Some("http://exemplo.invalid/x".into()),
            ..public.clone()
        }
        .validate(today),
        Err(CatalogError::Url)
    );
    assert_eq!(
        LicenseTerms {
            accessed_on: Some("2026-12-24".parse().unwrap()),
            ..public.clone()
        }
        .validate(today),
        Err(CatalogError::AccessedInFuture)
    );
    let licensed = LicenseTerms {
        kind: LicenseKind::Licensed,
        holder: Some("Editora Fictícia".into()),
        ..base.clone()
    };
    assert_eq!(licensed.validate(today), Err(CatalogError::LicensedTerms));
    let licensed = LicenseTerms {
        reference: Some("Contrato fictício 12/2026".into()),
        valid_until: Some("2026-12-22".parse().unwrap()),
        ..licensed
    };
    assert!(licensed.validate(today).is_ok());
    assert!(licensed.expired(today));
}

#[test]
fn canonical_lines_change_with_any_price_digit() {
    let a = item("CIM-001", U::Kilogram, Some("0.85"));
    let b = item("CIM-001", U::Kilogram, Some("0.850001"));
    assert_eq!(
        canonical_line(&a),
        "CIM-001|Item fictício CIM-001|material|kg|0.850000"
    );
    assert_ne!(canonical_line(&a), canonical_line(&b));
    assert!(canonical_line(&item("X", U::Unit, None)).ends_with("|un|"));
}
