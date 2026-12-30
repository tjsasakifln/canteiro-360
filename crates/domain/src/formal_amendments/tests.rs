use super::*;
use crate::{
    contracts::Contract,
    measurement_calculation::{
        AccumulatedInput, MeasurementInput, MeasurementInputLine,
        tests::{contract, entity, global_plan, line},
    },
    measurement_review::EvidenceDocument,
    pre_amendments::{
        self, GroupChange, LineChange, NewService, PriceComponent, ProposalInput, QuantityEntry,
    },
    units::MeasureUnit,
};

fn d(v: &str) -> CivilDate {
    v.parse().unwrap()
}
fn m(v: &str) -> Money {
    v.parse().unwrap()
}

fn proposal(
    contract: &Contract,
    lines: Vec<LineChange>,
    floor: &[(&str, &str)],
) -> Result<ProposalCalculation, pre_amendments::ChangeError> {
    let input = ProposalInput {
        on: d("2027-02-10"),
        title: "Ajuste do escopo".into(),
        reason: "Compatibilização do projeto".into(),
        declared_delta: m("0"),
        groups: vec![GroupChange {
            work: entity(6),
            group: "Obra".into(),
            location: "Setor A".into(),
            reason: "Ajuste técnico".into(),
            solution: "Compatibilizar".into(),
            consequences: "Sem efeito no executado".into(),
            lines,
        }],
        time: None,
        documents: vec![],
    };
    let recognized = floor
        .iter()
        .map(|(k, v)| ((entity(6), (*k).to_owned()), v.parse().unwrap()))
        .collect();
    pre_amendments::calculate(contract, &input, &BTreeMap::new(), &recognized)
}
fn delta(service: &str, v: &str) -> LineChange {
    LineChange::Quantity {
        service: service.into(),
        entry: QuantityEntry::Delta(v.parse().unwrap()),
    }
}
fn instrument(n: u8, on: &str) -> EconomicInstrument {
    EconomicInstrument {
        id: entity(n),
        version: EntityVersion::INITIAL,
        effective_on: d(on),
    }
}
fn act(
    sequence: i64,
    instrument: EconomicInstrument,
    calculation: ProposalCalculation,
    effects: Vec<AmendmentEffect>,
) -> FormalAmendment {
    FormalAmendment {
        sequence,
        instrument,
        proposal: entity(40),
        proposal_version: EntityVersion::INITIAL,
        document: VerifiedDocument {
            reference: EvidenceDocument {
                id: entity(41),
                version: EntityVersion::INITIAL,
            },
            name: "Aditivo".into(),
            sha256: "a".repeat(64),
        },
        title: "Ajuste do escopo".into(),
        calculation,
        index_sources: BTreeMap::new(),
        works: vec![WorkEffects {
            work: entity(6),
            effects,
        }],
        residuals: vec![],
    }
}
fn measured(
    basis: &MeasurementBasis,
    values: &[(usize, &str)],
    previous: Option<&MeasurementResult>,
) -> Result<MeasurementResult, MeasurementError> {
    let lines = values
        .iter()
        .map(|(i, v)| MeasurementInputLine {
            id: basis.lines[*i].id.clone(),
            accumulated: if basis.regime == ContractRegime::GlobalPrice {
                AccumulatedInput::Percent {
                    value: v.parse().unwrap(),
                }
            } else {
                AccumulatedInput::Quantity {
                    value: v.parse().unwrap(),
                    unit: MeasureUnit::Unit,
                }
            },
        })
        .collect();
    basis.calculate(&MeasurementInput { lines }, previous)
}
fn unit() -> (Contract, MeasurementBasis) {
    let c = contract(
        ContractRegime::UnitPrice,
        vec![
            line("a", "Obra", "100", "10"),
            line("b", "Obra", "50", "20"),
        ],
        vec![],
    );
    let b = MeasurementBasis::from_contract(&c, entity(6), 3, None).unwrap();
    (c, b)
}

#[test]
fn window_starts_after_the_last_definitive_and_never_in_the_future() {
    let window = AmendmentWindow::new(
        d("2027-01-25"),
        d("2027-12-31"),
        Some(d("2027-06-30")),
        None,
        d("2027-07-20"),
    )
    .unwrap();
    assert_eq!(
        window.require(d("2027-06-30")),
        Err(FormalAmendmentError::OutsideWindow(
            d("2027-07-01"),
            d("2027-07-20")
        ))
    );
    window.require(d("2027-07-01")).unwrap();
    assert!(window.require(d("2027-07-21")).is_err());
    assert_eq!(
        AmendmentWindow::new(
            d("2027-01-25"),
            d("2027-06-30"),
            Some(d("2027-06-30")),
            None,
            d("2027-07-20")
        ),
        Err(FormalAmendmentError::NoWindow)
    );
    let second = AmendmentWindow::new(
        d("2027-01-25"),
        d("2027-12-31"),
        None,
        Some(d("2027-07-05")),
        d("2027-07-20"),
    )
    .unwrap();
    assert_eq!(second.from, d("2027-07-05"));
}

#[test]
fn unit_segments_preserve_history_and_the_next_contract_view() {
    let (contract, basis) = unit();
    let first = measured(&basis, &[(0, "40")], None).unwrap();
    let new = LineChange::NewService(NewService {
        code: "NOVO".into(),
        description: "Serviço novo".into(),
        unit: MeasureUnit::Unit,
        quantity: "4".parse().unwrap(),
        unit_price: "25".parse().unwrap(),
        priced_on: d("2027-02-05"),
        index_source: None,
        components: vec![PriceComponent {
            label: "Direto".into(),
            unit_amount: "25".parse().unwrap(),
        }],
    });
    let calculation = proposal(
        &contract,
        vec![delta("a", "20"), delta("b", "-30"), new],
        &[("a", "40")],
    )
    .unwrap();
    let i = instrument(30, "2027-02-12");
    let (effects, residuals) =
        resolve_effects(&basis, Some(&first), &calculation.lines, i, "").unwrap();
    assert!(residuals.is_empty());
    let act = act(1, i, calculation, effects);
    let amended = amended_basis(
        basis.clone(),
        std::slice::from_ref(&act),
        d("2027-02-12"),
        d("2027-02-20"),
    )
    .unwrap();
    // 1000+1000 originais, +200, -600 e +100 do serviço novo.
    assert_eq!(amended.contracted_total().unwrap(), m("1700"));
    assert_eq!(amended.lines[..2], basis.lines[..]);
    let view = contract.amended(std::slice::from_ref(&act)).unwrap();
    assert_eq!(view.draft().declared_value, m("1700"));
    assert_eq!(view.works()[&entity(6)].total(), m("1700"));

    // A redução limita o saldo de B a 20 sem mudar os termos históricos.
    assert!(measured(&amended, &[(1, "21")], Some(&first)).is_err());
    let next = measured(&amended, &[(1, "20"), (2, "5"), (3, "4")], Some(&first)).unwrap();
    assert_eq!(next.lines[0].current_amount, m("400"));
    assert_eq!(next.total, m("550"));
    // O segundo aditivo parte da base vigente.
    let second = proposal(&view, vec![delta("a", "-60")], &[("a", "45")]).unwrap();
    let j = instrument(31, "2027-02-25");
    let (effects, _) = resolve_effects(&amended, Some(&next), &second.lines, j, "").unwrap();
    // 15 saem do segmento novo (20-5) e 45 da base original (100-40).
    let taken = effects
        .iter()
        .map(|e| match e {
            AmendmentEffect::Cancel { quantity, .. } => quantity.unwrap().to_string(),
            _ => panic!("somente redução"),
        })
        .collect::<Vec<_>>();
    assert_eq!(taken, ["15", "45"]);
    let both = [act, super::tests::act(2, j, second, effects)];
    let last = amended_basis(basis, &both, d("2027-02-26"), d("2027-02-27")).unwrap();
    assert_eq!(last.contracted_total().unwrap(), m("1100"));
}

#[test]
fn a_period_crossing_the_effective_date_must_be_split() {
    let (contract, basis) = unit();
    let calculation = proposal(&contract, vec![delta("a", "1")], &[]).unwrap();
    let i = instrument(30, "2027-02-12");
    let (effects, _) = resolve_effects(&basis, None, &calculation.lines, i, "").unwrap();
    let acts = [act(1, i, calculation, effects)];
    assert_eq!(
        amended_basis(basis.clone(), &acts, d("2027-02-01"), d("2027-02-20")),
        Err(MeasurementError::AmendmentInsidePeriod(d("2027-02-12")))
    );
    assert_eq!(
        amended_basis(basis.clone(), &acts, d("2027-02-01"), d("2027-02-11")).unwrap(),
        basis
    );
}

#[test]
fn reducing_below_recognized_execution_requires_a_measurement_correction() {
    let (contract, basis) = unit();
    let first = measured(&basis, &[(0, "80")], None).unwrap();
    assert!(proposal(&contract, vec![delta("a", "-30")], &[("a", "80")]).is_err());
    // Mesmo se a memória fosse obsoleta, a resolução confere cada segmento.
    let stale = proposal(&contract, vec![delta("a", "-30")], &[]).unwrap();
    assert_eq!(
        resolve_effects(
            &basis,
            Some(&first),
            &stale.lines,
            instrument(30, "2027-02-12"),
            ""
        ),
        Err(FormalAmendmentError::Recognized)
    );
}

#[test]
fn global_supplement_never_changes_the_measured_stage() {
    let contract = contract(
        ContractRegime::GlobalPrice,
        vec![
            line("a", "Obra", "100", "10"),
            line("b", "Fechamento", "10", "20"),
        ],
        vec![],
    );
    let plan = global_plan(&contract);
    let basis = MeasurementBasis::from_contract(&contract, entity(6), 3, Some((1, &plan))).unwrap();
    let main = basis.lines.iter().position(|l| l.group == "Obra").unwrap();
    let first = measured(&basis, &[(main, "20")], None).unwrap();
    assert_eq!(first.total, m("200"));
    let calculation = proposal(&contract, vec![delta("a", "30")], &[("a", "100")]).unwrap();
    let i = instrument(30, "2027-02-12");
    assert_eq!(
        resolve_effects(&basis, Some(&first), &calculation.lines, i, ""),
        Err(FormalAmendmentError::Acceptance)
    );
    let (effects, _) = resolve_effects(
        &basis,
        Some(&first),
        &calculation.lines,
        i,
        "Entrega conferida",
    )
    .unwrap();
    let act = act(1, i, calculation, effects);
    let amended = amended_basis(
        basis,
        std::slice::from_ref(&act),
        d("2027-02-12"),
        d("2027-02-13"),
    )
    .unwrap();
    let supplement = amended.lines.len() - 1;
    let next = measured(&amended, &[(main, "45"), (supplement, "50")], Some(&first)).unwrap();
    assert_eq!(next.lines[main].current_amount, m("450"));
    assert_eq!(next.lines[main].period_amount, m("250"));
    assert_eq!(next.lines[supplement].current_amount, m("150"));

    // Item de etapa com avanço não pode ser cancelado; o suplemento sem
    // avanço pode, e a etapa sem avanço reduz seu próprio denominador.
    let view = contract.amended(&[act]).unwrap();
    let reduce = proposal(&view, vec![delta("a", "-10")], &[]).unwrap();
    let j = instrument(31, "2027-02-14");
    let (effects, _) = resolve_effects(&amended, Some(&first), &reduce.lines, j, "").unwrap();
    assert!(
        matches!(&effects[..], [AmendmentEffect::Cancel { amount, .. }] if *amount == m("100"))
    );
    assert_eq!(
        resolve_effects(&amended, Some(&next), &reduce.lines, j, ""),
        Err(FormalAmendmentError::Recognized)
    );
    let reduced = amended
        .with_amendment(j, d("2027-02-14"), &effects)
        .unwrap();
    let done = measured(&reduced, &[(supplement, "100")], Some(&first)).unwrap();
    assert_eq!(done.lines[supplement].current_amount, m("200"));
}
