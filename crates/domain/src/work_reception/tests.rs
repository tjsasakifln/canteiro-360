use super::*;

fn d(v: &str) -> CivilDate {
    v.parse().unwrap()
}
fn m(v: &str) -> Money {
    v.parse().unwrap()
}
fn people() -> Vec<Representative> {
    [
        ("Ana Fictícia", "Contratante"),
        ("Beto Fictício", "Contratada"),
    ]
    .map(|(n, r)| Representative {
        name: n.into(),
        role: r.into(),
    })
    .to_vec()
}
fn completion(balance: &str) -> Completion {
    Completion {
        reference: CompletionReference::Technical {
            closure: "f6826701-880d-413e-a5db-958ff3feef01".parse().unwrap(),
        },
        completed_on: d("2027-07-10"),
        scope_balance: m(balance),
    }
}

#[test]
fn provisional_accepts_remaining_scope_and_rejects_earlier_or_unsigned_terms() {
    let today = d("2027-07-30");
    for balance in ["0", "350"] {
        validate_provisional(
            &completion(balance),
            d("2027-07-10"),
            true,
            &people(),
            today,
        )
        .unwrap();
    }
    assert_eq!(
        validate_provisional(&completion("0"), d("2027-07-09"), true, &people(), today),
        Err(ReceptionError::ProvisionalDate)
    );
    assert_eq!(
        validate_provisional(&completion("0"), d("2027-07-31"), true, &people(), today),
        Err(ReceptionError::ProvisionalDate)
    );
    assert_eq!(
        validate_provisional(&completion("0"), d("2027-07-10"), false, &people(), today),
        Err(ReceptionError::Unsigned)
    );
    assert_eq!(
        validate_provisional(
            &completion("0"),
            d("2027-07-10"),
            true,
            &people()[..1],
            today
        ),
        Err(ReceptionError::Representatives)
    );
}

#[test]
fn technical_closure_follows_the_last_measurement() {
    let today = d("2027-07-30");
    technical_closure(
        m("1000"),
        d("2027-07-10"),
        d("2027-06-30"),
        today,
        "Vistoria concluída",
    )
    .unwrap();
    assert!(
        technical_closure(
            m("1000"),
            d("2027-06-29"),
            d("2027-06-30"),
            today,
            "Vistoria"
        )
        .is_err()
    );
    assert!(
        technical_closure(m("0"), d("2027-07-10"), d("2027-06-30"), today, "Vistoria").is_err()
    );
}

#[test]
fn definitive_depends_on_provisional_and_documents_need_a_decision() {
    let today = d("2027-12-01");
    let check =
        |provisional, on| validate_definitive(provisional, on, today, true, &people(), &[], &[]);
    assert_eq!(
        check(None, d("2027-10-01")),
        Err(ReceptionError::DefinitiveDate)
    );
    assert_eq!(
        check(Some(d("2027-10-02")), d("2027-10-01")),
        Err(ReceptionError::DefinitiveDate)
    );
    check(Some(d("2027-10-01")), d("2027-10-01")).unwrap();
    let missing = |reason: &str| {
        DeliveryDocumentKind::ALL.map(|k| {
            (
                k,
                DeliveryDocumentInput::NotApplicable {
                    reason: reason.into(),
                    decided_by: "Ana Fictícia".into(),
                },
            )
        })
    };
    validate_documents(&missing("Reforma interna sem alvará")).unwrap();
    assert_eq!(
        validate_documents(&missing("")),
        Err(ReceptionError::Documents)
    );
    assert_eq!(
        validate_documents(&missing("Reforma interna")[..4]),
        Err(ReceptionError::Documents)
    );
}
