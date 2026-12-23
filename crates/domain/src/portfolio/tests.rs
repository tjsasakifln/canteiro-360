//! Casos do plano da issue 12: coordenadas (G), rateio (R), trechos (N) e mapa (M).
use super::*;

fn d(value: &str) -> ExactDecimal {
    value.parse().unwrap()
}

fn line(municipality: &str, percent: &str, dimension: &str) -> AllocationInput {
    AllocationInput {
        municipality: municipality.into(),
        percent: percent.into(),
        dimension: dimension.into(),
    }
}

#[test]
fn coordinates_are_exact_validated_and_never_invented() {
    // G1, G2: vírgula decimal e limites inclusivos.
    let p = parse_point("-27,5954", "-48,5480").unwrap().unwrap();
    assert_eq!((p.latitude, p.longitude), (d("-27.5954"), d("-48.548")));
    assert!(parse_point("90", "180").unwrap().is_some());
    assert!(parse_point("-90", "-180").unwrap().is_some());
    // G3 a G8.
    // Latitude fora da faixa com longitude que caberia como latitude: provável inversão.
    assert_eq!(
        parse_point("90,0000001", "-48"),
        Err(PortfolioError::CoordinatesSwapped)
    );
    assert_eq!(
        parse_point("90,0000001", "-148"),
        Err(PortfolioError::LatitudeRange)
    );
    assert_eq!(
        parse_point("-27", "180,0000001"),
        Err(PortfolioError::LongitudeRange)
    );
    assert_eq!(
        parse_point("-27,59541234", "-48"),
        Err(PortfolioError::CoordinateScale)
    );
    assert_eq!(
        parse_point("-148,5", "-27,6"),
        Err(PortfolioError::CoordinatesSwapped)
    );
    assert_eq!(
        parse_point("0", "0"),
        Err(PortfolioError::CoordinatePlaceholder)
    );
    assert_eq!(
        parse_point("0,0", "-0"),
        Err(PortfolioError::CoordinatePlaceholder)
    );
    assert_eq!(
        parse_point("-27,5", ""),
        Err(PortfolioError::CoordinatePairIncomplete)
    );
    assert_eq!(
        parse_point("", "-48"),
        Err(PortfolioError::CoordinatePairIncomplete)
    );
    // G9: ausência continua ausência.
    assert_eq!(parse_point("", " "), Ok(None));
    assert_eq!(located("", "", None, false), Ok(None));
    // G10: separador de milhar, notação científica, grau e texto.
    for bad in ["1.234,5", "1e3", "-27°", "abc", "--1", "1,", ",5", "+1"] {
        assert_eq!(
            parse_point(bad, "-48"),
            Err(PortfolioError::CoordinateFormat),
            "{bad}"
        );
    }
    // G11: fora do Brasil exige confirmação; origem é obrigatória.
    let lisboa = parse_point("38,7", "-9,1").unwrap().unwrap();
    assert!(lisboa.outside_brazil());
    assert!(!p.outside_brazil());
    assert_eq!(
        located("38,7", "-9,1", Some(CoordinateOrigin::Manual), false),
        Err(PortfolioError::OutsideBrazil)
    );
    assert!(located("38,7", "-9,1", Some(CoordinateOrigin::Manual), true).is_ok());
    assert_eq!(
        located("-27,5", "-48,5", None, false),
        Err(PortfolioError::CoordinateOriginRequired)
    );
}

#[test]
fn allocation_closes_exactly_and_reports_the_missing_part() {
    let total = Some((d("1000"), DimensionUnit::Metre));
    // R1.
    let lines = [line("4299001", "60", "600"), line("4299002", "40", "400")];
    assert_eq!(validate_allocation(&lines, total).unwrap().len(), 2);
    // R2: faltam 12,5% e 125 m.
    let open = [line("4299001", "60", "600"), line("4299002", "27,5", "275")];
    let error = validate_allocation(&open, total).unwrap_err().to_string();
    assert!(error.contains("faltam 12,5% e 125 m"), "{error}");
    // R3 e R4: seis casas, sem tolerância.
    let thirds = [
        line("4299001", "33,333333", ""),
        line("4299002", "33,333333", ""),
        line("4299003", "33,333334", ""),
    ];
    assert!(validate_allocation(&thirds, None).is_ok());
    let short = [
        line("4299001", "33,333333", ""),
        line("4299002", "33,333333", ""),
        line("4299003", "33,333333", ""),
    ];
    let error = validate_allocation(&short, None).unwrap_err().to_string();
    assert!(error.contains("faltam 0,000001%"), "{error}");
    // R5: excede.
    let over = [line("4299001", "70", ""), line("4299002", "40", "")];
    assert!(
        validate_allocation(&over, None)
            .unwrap_err()
            .to_string()
            .contains("excedem 10%")
    );
    // R6: dimensão excede por 0,000001 m.
    let error = validate_allocation(&[line("4299001", "100", "1000,000001")], total)
        .unwrap_err()
        .to_string();
    assert!(error.contains("excedem 0,000001 m"), "{error}");
    // R7, R8, R9.
    assert_eq!(
        validate_allocation(
            &[line("4299001", "50", ""), line("4299001", "50", "")],
            None
        ),
        Err(PortfolioError::DuplicateMunicipality)
    );
    for bad in ["0", "100,0000001", "10,1234567", "-5", ""] {
        assert_eq!(
            validate_allocation(&[line("4299001", bad, "")], None),
            Err(PortfolioError::AllocationPercent),
            "{bad}"
        );
    }
    assert_eq!(
        validate_allocation(&[line("4299001", "100", "10")], None),
        Err(PortfolioError::AllocationDimensionUnexpected)
    );
    assert_eq!(
        validate_allocation(&[line("4299001", "100", "")], total),
        Err(PortfolioError::AllocationDimensionMissing)
    );
    assert_eq!(
        validate_allocation(&[line("Florianópolis", "100", "")], None),
        Err(PortfolioError::Municipality)
    );
    assert_eq!(
        validate_allocation(&[], None),
        Err(PortfolioError::AllocationCount)
    );
    // Estado parcial para a tela: somas e diferenças com sinal.
    let (_, status) = check_allocation(&open, Some(d("1000"))).unwrap();
    assert_eq!(status.percent_sum, d("87.5"));
    assert_eq!(status.dimension_gap, Some(d("125")));
    assert!(!status.closed());
}

#[test]
fn suggested_percentages_always_sum_one_hundred() {
    // R10 e R11.
    let thirds = suggest_percentages(&[d("1"), d("1"), d("1")]).unwrap();
    assert_eq!(thirds, [d("33.333334"), d("33.333333"), d("33.333333")]);
    let parts = suggest_percentages(&[d("500"), d("1000"), d("1500")]).unwrap();
    assert_eq!(parts, [d("16.666667"), d("33.333333"), d("50")]);
    // Propriedade em laço determinístico: soma exata 100 e escala até 6.
    let mut seed: u64 = 12;
    for _ in 0..200 {
        let weights: Vec<ExactDecimal> = (0..(seed % 7 + 1))
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                d(&format!("{}.{}", seed % 9999 + 1, seed % 1000))
            })
            .collect();
        let result = suggest_percentages(&weights).unwrap();
        let sum = result
            .iter()
            .fold(ExactDecimal::ZERO, |a, b| a.checked_add(*b).unwrap());
        assert_eq!(sum, d("100"));
        assert!(result.iter().all(|p| p.scale() <= 6));
    }
    assert_eq!(
        suggest_percentages(&[d("1"), ExactDecimal::ZERO]),
        Err(PortfolioError::SuggestionWeights)
    );
}

#[test]
fn segments_only_on_linear_works_with_two_levels() {
    let seg = |code: &str, parent: &str| SegmentInput {
        code: code.into(),
        parent: parent.into(),
        start: "0".into(),
        end: "1500".into(),
        extension: "1500".into(),
        ..SegmentInput::default()
    };
    // N1: edificação sem trechos e sem via.
    assert_eq!(
        check_segments(WorkNature::Building, &[seg("T1", "")]),
        Err(PortfolioError::SegmentsRequireLinear)
    );
    assert_eq!(check_segments(WorkNature::Building, &[]), Ok(vec![]));
    let ok = check_segments(
        WorkNature::Linear,
        &[seg("t1", ""), seg("T1.1", "T1"), seg("T2", "")],
    )
    .unwrap();
    assert_eq!(ok[1].parent.as_deref(), Some("T1"));
    assert_eq!(ok[0].code, "T1");
    // N2: terceiro nível, pai inexistente, código repetido.
    assert_eq!(
        check_segments(
            WorkNature::Linear,
            &[seg("T1", ""), seg("T1.1", "T1"), seg("T1.1.1", "T1.1")]
        ),
        Err(PortfolioError::SegmentParent)
    );
    assert_eq!(
        check_segments(WorkNature::Linear, &[seg("T1.1", "T1")]),
        Err(PortfolioError::SegmentParent)
    );
    assert_eq!(
        check_segments(WorkNature::Linear, &[seg("T1", ""), seg("t1", "")]),
        Err(PortfolioError::SegmentDuplicate)
    );
    let mut backwards = seg("T1", "");
    backwards.end = "0".into();
    assert_eq!(
        check_segments(WorkNature::Linear, &[backwards]),
        Err(PortfolioError::SegmentChainage)
    );
    // Revisão 012, M-5: descrição longa ou com quebra de linha tem mensagem própria.
    for description in ["x".repeat(301), "Linha um\nLinha dois".into()] {
        let mut long = seg("T1", "");
        long.description = description;
        let error = check_segments(WorkNature::Linear, &[long]).unwrap_err();
        assert_eq!(error, PortfolioError::SegmentDescription);
        assert!(error.to_string().contains("descrição do trecho"));
    }
    let mut fits = seg("T1", "");
    fits.description = "x".repeat(300);
    assert!(check_segments(WorkNature::Linear, &[fits]).is_ok());
}

#[test]
fn municipality_codes_dimensions_and_numbers() {
    assert_eq!(municipality_code(" 4299001 "), Ok("4299001".into()));
    assert_eq!(uf_of("4299001"), Some("SC"));
    for bad in ["429900", "42990011", "9999001", "4299a01", ""] {
        assert_eq!(
            municipality_code(bad),
            Err(PortfolioError::Municipality),
            "{bad}"
        );
    }
    assert_eq!(
        dimension(
            "1.500",
            Some(DimensionUnit::SquareMetre),
            WorkNature::Linear
        ),
        Err(PortfolioError::LinearUnit)
    );
    assert_eq!(
        dimension("1500,5", None, WorkNature::Building),
        Err(PortfolioError::DimensionUnit)
    );
    assert_eq!(
        dimension("0", Some(DimensionUnit::Metre), WorkNature::Linear),
        Err(PortfolioError::Dimension)
    );
    assert_eq!(dimension("", None, WorkNature::Other), Ok(None));
    assert_eq!(parse_number("007,50"), Some(d("7.5")));
    assert_eq!(display(d("1234567.125")), "1.234.567,125");
    assert_eq!(display(d("-27.5954")), "-27,5954");
    assert_eq!(code(" ob-01 "), Ok(Some("OB-01".into())));
    assert_eq!(code("obra 1"), Err(PortfolioError::Code));
    assert_eq!(cep("88.010-000"), Ok(Some("88010000".into())));
}

#[test]
fn map_projection_is_integer_and_stays_inside_the_frame() {
    // M1: mesmo meridiano, sem divisão por zero.
    let a = parse_point("-27,5", "-48,5").unwrap().unwrap();
    let b = parse_point("-26,5", "-48,5").unwrap().unwrap();
    let points = project(&[a, b], 1000, 600, 40);
    assert_eq!(points.len(), 2);
    assert!(
        points
            .iter()
            .all(|(x, y)| (40..=960).contains(x) && (40..=560).contains(y))
    );
    assert!(points[0].1 > points[1].1, "norte fica acima");
    // M2: extremos do globo.
    let s = parse_point("-90", "-180").unwrap().unwrap();
    let n = parse_point("90", "180").unwrap().unwrap();
    assert_eq!(project(&[s, n], 1000, 600, 40), [(40, 560), (960, 40)]);
    assert_eq!(project(&[a], 1000, 600, 40), [(500, 300)]);
    assert!(project(&[], 1000, 600, 40).is_empty());
}

/// O texto enviado em JSON é o mesmo da base e das listas de escolha da tela.
#[test]
fn choices_travel_with_the_stored_text() {
    fn same<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug + Copy>(
        all: &[T],
        text: fn(T) -> &'static str,
    ) {
        for value in all {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(json, format!("\"{}\"", text(*value)));
            assert_eq!(serde_json::from_str::<T>(&json).unwrap(), *value);
        }
    }
    same(WorkNature::ALL, WorkNature::as_str);
    same(AssetKind::ALL, AssetKind::as_str);
    same(Tenure::ALL, Tenure::as_str);
    same(CoordinateOrigin::ALL, CoordinateOrigin::as_str);
    same(DimensionUnit::ALL, DimensionUnit::as_str);
    assert!(serde_json::from_str::<DimensionUnit>("\"metre\"").is_err());
}
