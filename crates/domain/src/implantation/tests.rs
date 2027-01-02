use super::*;
use crate::{
    contracts::ContractRegime,
    measurement_calculation::tests::{contract, entity, line},
};

fn basis() -> MeasurementBasis {
    let c = contract(
        ContractRegime::UnitPrice,
        vec![
            line("a", "Obra", "100", "10"),
            line("b", "Obra", "50", "3.335"),
        ],
        vec![],
    );
    MeasurementBasis::from_contract(&c, entity(6), 3, None).unwrap()
}

fn file(rows: &[String]) -> Vec<u8> {
    let mut out = format!("formato;{FORMAT}\n{}\n", COLUMNS.join(";"));
    for row in rows {
        out.push_str(row);
        out.push('\n');
    }
    out.into_bytes()
}

fn origin() -> String {
    "origem;Sistema legado fictício;;2027-03-31;;;;;;Responsável fictícia;".into()
}

fn balance(id: &str, quantity: &str, value: &str) -> String {
    format!("saldo;{id};;;{quantity};;{value};0,50;;;")
}

fn reference<'a>(b: &'a MeasurementBasis, docs: &'a BTreeSet<String>) -> Reference<'a> {
    Reference {
        basis: b,
        started_on: "2027-01-15".parse().unwrap(),
        today: "2027-06-01".parse().unwrap(),
        stored_documents: docs,
    }
}

#[test]
fn file_errors_reject_the_whole_load_before_any_line() {
    assert_eq!(parse(b"tipo;referencia\n"), Err(FileError::Format));
    assert_eq!(
        parse(b"formato;canteiro-implantacao/2\n"),
        Err(FileError::Format)
    );
    assert_eq!(
        parse(format!("formato;{FORMAT}\ntipo;referencia\n").as_bytes()),
        Err(FileError::Header)
    );
    assert_eq!(parse(&file(&[])), Err(FileError::Empty));
    assert_eq!(parse(&[0xff, 0xfe, 0x00]), Err(FileError::Encoding));
    assert_eq!(parse(&vec![b' '; MAX_BYTES + 1]), Err(FileError::TooLarge));
}

#[test]
fn invalid_lines_are_located_by_line_and_field() {
    let parsed = parse(&file(&[
        origin(),
        balance("x", "1", "10.01"),
        "saldo;y;;;1;50;10,00;;;;".into(),
        "titulo;T-1;;2027-02-10;;;100,00;;pago;;".into(),
        "documento;Contrato assinado;;;;;;;;;abc".into(),
        "medicao;1;2027-02-01;2027-01-01;;;10,00;;;;".into(),
        "outro;z;;;;;;;;;".into(),
        "saldo;q;;;1;;10,00;;;".into(),
        balance("dup", "1", "10,00"),
        balance("dup", "2", "20,00"),
        "indice;2027-13;;;;;1,5;;;INCC fictício;".into(),
    ]))
    .unwrap();
    let errors = parsed
        .lines
        .iter()
        .filter_map(|l| l.error.as_ref().map(|e| (l.line, e.field.as_str())))
        .collect::<Vec<_>>();
    assert_eq!(
        errors,
        [
            (4, "valor"),
            (5, "quantidade"),
            (6, "situacao"),
            (7, "sha256"),
            (8, "fim"),
            (9, "tipo"),
            (10, "tipo"),
            (12, "referencia"),
            (13, "referencia"),
        ]
    );
    let dot = parsed.lines.iter().find(|l| l.line == 4).unwrap();
    assert!(dot.error.as_ref().unwrap().message.contains("vírgula"));
    let dup = parsed.lines.iter().find(|l| l.line == 12).unwrap();
    assert!(dup.error.as_ref().unwrap().message.contains("linha 11"));
}

#[test]
fn med04_divergent_history_keeps_informed_value_and_needs_approval() {
    let b = basis();
    let docs = BTreeSet::from(["a".repeat(64)]);
    let parsed = parse(&file(&[
        origin(),
        balance(&b.lines[0].id, "1", "10,01"),
        balance(&b.lines[1].id, "3", "10,00"),
        "medicao;1;2027-02-01;2027-02-28;;;20,01;;;;".into(),
        "indice;2027-02;;;;;1,0123456789;;;INCC fictício;".into(),
        "titulo;NF-1;;2027-03-10;;;20,01;;em_aberto;;".into(),
        format!("documento;Boletim 1;;;;;;;;;{}", "a".repeat(64)),
        format!("documento;Boletim 2;;;;;;;;;{}", "b".repeat(64)),
    ]))
    .unwrap();
    let simulation = simulate(&parsed, &reference(&b, &docs));
    let first = &simulation.results[1];
    assert_eq!(first.calculated, Some("10.00".parse().unwrap()));
    assert_eq!(first.difference, Some("0.01".parse().unwrap()));
    assert!(first.divergent());
    // 3 x 3,335 = 10,005 truncado a 10,00: sem diferença.
    assert!(!simulation.results[2].divergent());
    let t = &simulation.totals;
    assert_eq!(t.balances_informed, "20.01".parse().unwrap());
    assert_eq!(t.balances_calculated, "20.00".parse().unwrap());
    assert_eq!(t.balances_difference, "0.01".parse().unwrap());
    assert_eq!(t.adjustment_informed, "1.00".parse().unwrap());
    assert_eq!(t.titles_open, "20.01".parse().unwrap());
    assert_eq!((t.documents, t.documents_located), (2, 1));
    assert_eq!((t.rejections, t.divergences), (0, 1));
    assert_eq!(
        acceptance(&simulation.results, &BTreeSet::new()),
        Err(BatchError::PendingDifferences(1))
    );
    assert_eq!(
        acceptance(&simulation.results, &BTreeSet::from([4])),
        Ok(())
    );
    let opening = balances(&parsed);
    assert_eq!(opening[0].informed, "10.01".parse().unwrap());
    let position = b.opening_position(&opening).unwrap();
    assert_eq!(position.lines[0].current_amount, "10.01".parse().unwrap());
}

#[test]
fn any_rejected_line_blocks_the_whole_batch() {
    let b = basis();
    let docs = BTreeSet::new();
    let parsed = parse(&file(&[
        origin(),
        balance(&b.lines[0].id, "1", "10,00"),
        balance("servico-inexistente", "1", "10,00"),
        balance(&b.lines[1].id, "60", "10,00"),
    ]))
    .unwrap();
    let simulation = simulate(&parsed, &reference(&b, &docs));
    let errors = simulation
        .results
        .iter()
        .filter_map(|r| r.error.as_ref().map(|e| (r.line, e.field.as_str())))
        .collect::<Vec<_>>();
    assert_eq!(errors, [(5, "referencia"), (6, "quantidade")]);
    assert_eq!(
        acceptance(&simulation.results, &BTreeSet::from([4, 5, 6])),
        Err(BatchError::Rejections(2))
    );
}

#[test]
fn cutoff_and_reconciliation_are_checked() {
    let b = basis();
    let docs = BTreeSet::new();
    let early = parse(&file(&[
        "origem;Legado;;2027-01-01;;;;;;Responsável;".into(),
        balance(&b.lines[0].id, "1", "10,00"),
        "medicao;1;2027-01-01;2027-05-01;;;9,00;;;;".into(),
    ]))
    .unwrap();
    let s = simulate(&early, &reference(&b, &docs));
    assert_eq!(s.results[0].error.as_ref().unwrap().field, "fim");
    let missing = parse(&file(&[balance(&b.lines[0].id, "1", "10,00")])).unwrap();
    let s = simulate(&missing, &reference(&b, &docs));
    assert!(
        s.results[0]
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("origem")
    );
    let reconciled = parse(&file(&[
        origin(),
        balance(&b.lines[0].id, "1", "10,00"),
        "medicao;1;2027-01-20;2027-02-28;;;9,00;;;;".into(),
    ]))
    .unwrap();
    let s = simulate(&reconciled, &reference(&b, &docs));
    assert_eq!(s.results[0].difference, Some("-1.00".parse().unwrap()));
    assert!(s.results[0].divergent());
}

#[test]
fn batch_states_only_move_forward() {
    use BatchAction as A;
    use BatchState as S;
    assert_eq!(S::Loaded.next(A::Simulate), Ok(S::Simulated));
    assert_eq!(S::Simulated.next(A::Accept), Ok(S::Accepted));
    assert_eq!(S::Accepted.next(A::Revert), Ok(S::Reverted));
    assert!(S::Loaded.next(A::Accept).is_err());
    assert!(S::Accepted.next(A::Accept).is_err());
    assert!(S::Reverted.next(A::Revert).is_err());
    assert!(S::Accepted.next(A::Discard).is_err());
    assert!(S::Loaded.open() && S::Simulated.open() && !S::Accepted.open());
}

#[test]
fn control_total_overflow_rejects_the_line_instead_of_hiding_the_value() {
    let b = basis();
    let docs = BTreeSet::new();
    let big = "titulo;NF-{};;2027-03-01;;;999999999999999999,99;;liquidado;;";
    let parsed = parse(&file(&[
        origin(),
        big.replace("{}", "1"),
        big.replace("{}", "2"),
    ]))
    .unwrap();
    let simulation = simulate(&parsed, &reference(&b, &docs));
    // O total não volta ao primeiro valor em silêncio: a segunda linha é recusada.
    assert_eq!(
        simulation.totals.titles_settled,
        "999999999999999999.99".parse().unwrap()
    );
    let error = simulation.results[2].error.as_ref().unwrap();
    assert_eq!(error.field, "valor");
    assert!(error.message.contains("passa do limite aceito"));
    assert!(matches!(
        acceptance(&simulation.results, &BTreeSet::new()),
        Err(BatchError::Rejections(1))
    ));
}

#[test]
fn overflow_in_one_total_keeps_the_refused_line_out_of_every_total() {
    let b = basis();
    let docs = BTreeSet::new();
    let huge = "999999999999999999,99";
    let parsed = parse(&file(&[
        origin(),
        format!("saldo;{};;;1;;10,00;{huge};;;", b.lines[0].id),
        format!("saldo;{};;;1;;3,34;{huge};;;", b.lines[1].id),
    ]))
    .unwrap();
    let simulation = simulate(&parsed, &reference(&b, &docs));
    // Só o reajuste estoura na segunda linha. O informado e o calculado dela
    // também ficam fora dos totais, que continuam coerentes entre si.
    let error = simulation.results[2].error.as_ref().unwrap();
    assert!(error.message.contains("passa do limite aceito"));
    assert!(simulation.results[1].error.is_none());
    assert_eq!(
        simulation.totals.balances_informed,
        "10.00".parse().unwrap()
    );
    assert_eq!(
        simulation.totals.balances_calculated,
        "10.00".parse().unwrap()
    );
    assert_eq!(
        simulation.totals.adjustment_informed,
        "999999999999999999.99".parse().unwrap()
    );
}
