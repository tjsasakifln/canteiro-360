//! Regras puras de projetos (issue 13): códigos, escopo, bloqueios de aprovação, diferença
//! entre revisões, andamento, aceite por critério e prazos.
use canteiro_domain::CivilDate;
use canteiro_domain::projects::*;
use uuid::Uuid;

fn day(value: &str) -> CivilDate {
    value.parse().unwrap()
}

fn who() -> String {
    format!("membro:{}", Uuid::from_u128(7))
}

fn item(code: &str, responsible: &str, criteria: &[&str]) -> DeliverableInput {
    DeliverableInput {
        code: code.into(),
        title: format!("Entrega {code}"),
        responsible: responsible.into(),
        due_date: "2030-01-10".into(),
        criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
        ..DeliverableInput::default()
    }
}

fn scope(items: Vec<DeliverableInput>) -> ScopeInput {
    ScopeInput {
        scope_text: "Escopo fictício".into(),
        deliverables: items,
        ..ScopeInput::default()
    }
}

#[test]
fn codes_and_texts_are_normalised_or_refused() {
    assert_eq!(code(" prj-01 ").unwrap(), "PRJ-01");
    assert_eq!(code("a.b_c").unwrap(), "A.B_C");
    for bad in ["", "-A", "PRJ 01", "PRJ/01", "AÇÃO", &"A".repeat(31)] {
        assert_eq!(code(bad), Err(ProjectError::Code), "{bad}");
    }
    assert!(line("ab", 2, 10, "x").is_ok());
    assert!(line("a", 2, 10, "x").is_err());
    assert!(line("a\nb", 2, 10, "x").is_err());
    assert!(block("linha 1\nlinha 2", 20, "x").is_ok());
    assert_eq!(
        Responsible::parse(&who()).unwrap(),
        Some(Responsible::Member(Uuid::from_u128(7)))
    );
    assert_eq!(Responsible::parse("").unwrap(), None);
    assert_eq!(
        Responsible::parse("cliente:1"),
        Err(ProjectError::Responsible)
    );
    let pro = Responsible::Professional(Uuid::from_u128(9));
    assert_eq!(Responsible::parse(&pro.key()).unwrap(), Some(pro));
}

#[test]
fn scope_parse_refuses_bad_rows_and_accepts_incomplete_drafts() {
    // Rascunho incompleto grava; só a aprovação exige responsável e critério.
    let draft = parse_scope(&scope(vec![item("e-1", "", &["  "])])).unwrap();
    assert_eq!(draft.deliverables[0].code, "E-1");
    assert!(draft.deliverables[0].criteria.is_empty());
    assert!(!draft.deliverables[0].ready());
    let dup = scope(vec![item("E-1", "", &[]), item("e-1", "", &[])]);
    assert_eq!(
        parse_scope(&dup),
        Err(ProjectError::DuplicateCode("E-1".into()))
    );
    let mut bad_date = item("E-1", "", &[]);
    bad_date.due_date = "2030-02-30".into();
    assert!(matches!(
        parse_scope(&scope(vec![bad_date])),
        Err(ProjectError::Date(_))
    ));
    let mut old = item("E-1", "", &[]);
    old.due_date = "1800-01-01".into();
    assert!(parse_scope(&scope(vec![old])).is_err());
    let mut orphan = item("E-1", "", &[]);
    orphan.milestone = "M-9".into();
    assert_eq!(
        parse_scope(&scope(vec![orphan])),
        Err(ProjectError::Milestone("E-1".into()))
    );
    let mut multi = item("E-1", "", &[]);
    multi.discipline = Some(Discipline::Multidisciplinary);
    assert_eq!(
        parse_scope(&scope(vec![multi])),
        Err(ProjectError::Discipline)
    );
    let many: Vec<_> = (0..=MAX_DELIVERABLES)
        .map(|i| item(&format!("E-{i}"), "", &[]))
        .collect();
    assert_eq!(parse_scope(&scope(many)), Err(ProjectError::TooMany));
    // Ida e volta pelo formulário mantém o conteúdo.
    let full = parse_scope(&scope(vec![item("E-1", &who(), &["Critério"])])).unwrap();
    assert_eq!(parse_scope(&full.input()).unwrap(), full);
}

#[test]
fn approval_blockers_cover_missing_data_reason_and_locked_deliverables() {
    let empty = parse_scope(&ScopeInput::default()).unwrap();
    let b = approval_blockers(&empty, None, &[]);
    assert!(b.contains(&Blocker::NoScope) && b.contains(&Blocker::NoDeliverables));
    let draft = parse_scope(&scope(vec![item("E-1", "", &[])])).unwrap();
    let b = approval_blockers(&draft, None, &[]);
    assert_eq!(
        b,
        [
            Blocker::MissingResponsible("E-1".into()),
            Blocker::MissingCriteria("E-1".into())
        ]
    );
    assert!(blockers_text(&b).contains("responsável de: E-1"));
    let first = parse_scope(&scope(vec![
        item("E-1", &who(), &["Critério A"]),
        item("E-2", &who(), &["Critério B"]),
    ]))
    .unwrap();
    assert!(approval_blockers(&first, None, &[]).is_empty());
    // Segunda revisão sem motivo; entrega aceita alterada; entregue retirada; cancelada de volta.
    let mut next = first.clone();
    next.deliverables[0].criteria = vec!["Outro".into()];
    next.deliverables.retain(|d| d.code != "E-2");
    next.deliverables.push(
        parse_scope(&scope(vec![item("E-3", &who(), &["Critério C"])]))
            .unwrap()
            .deliverables
            .remove(0),
    );
    let states = [
        ("E-1".to_owned(), DeliverableStatus::Accepted),
        ("E-2".to_owned(), DeliverableStatus::Delivered),
        ("E-3".to_owned(), DeliverableStatus::Cancelled),
    ];
    let b = approval_blockers(&next, Some(&first), &states);
    assert!(b.contains(&Blocker::ChangeReason));
    assert!(b.contains(&Blocker::LockedChanged("E-1".into())));
    assert!(b.contains(&Blocker::LockedRemoved("E-2".into())));
    assert!(b.contains(&Blocker::CancelledReused("E-3".into())));
    // Planejada pode mudar ou sair.
    let planned = [("E-1".to_owned(), DeliverableStatus::Planned)];
    let mut ok = next.clone();
    ok.change_reason = "Ajuste pedido pelo cliente".into();
    ok.deliverables.retain(|d| d.code == "E-1");
    assert!(approval_blockers(&ok, Some(&first), &planned).is_empty());
    let d = diff(Some(&first), &next);
    assert_eq!(
        (d.added, d.changed, d.removed),
        (
            vec!["E-3".to_owned()],
            vec!["E-1".to_owned()],
            vec!["E-2".to_owned()]
        )
    );
    assert!(diff(Some(&first), &first).is_empty());
}

#[test]
fn progress_acceptance_and_due_dates() {
    use DeliverableStatus as S;
    assert!(progress(S::Planned, S::InProgress).is_ok());
    assert!(progress(S::InProgress, S::Delivered).is_ok());
    for (from, to) in [
        (S::Delivered, S::InProgress),
        (S::Accepted, S::Delivered),
        (S::Cancelled, S::InProgress),
        (S::InProgress, S::Accepted),
    ] {
        assert_eq!(progress(from, to), Err(ProjectError::Transition));
    }
    let criteria = vec!["A".to_owned(), "B".to_owned()];
    assert!(acceptance(&criteria, &[true, true], true).is_ok());
    assert_eq!(
        acceptance(&criteria, &[true, false], true),
        Err(ProjectError::CriteriaNotMet)
    );
    assert!(acceptance(&criteria, &[true, false], false).is_ok());
    assert_eq!(
        acceptance(&criteria, &[true], true),
        Err(ProjectError::CriteriaChanged)
    );
    assert_eq!(
        acceptance(&[], &[], true),
        Err(ProjectError::CriteriaChanged)
    );
    let today = day("2030-01-10");
    assert_eq!(due_text(day("2030-01-10"), today), "vence hoje");
    assert_eq!(due_text(day("2030-01-07"), today), "atrasada há 3 dias");
    assert_eq!(due_text(day("2030-01-11"), today), "vence em 1 dia");
    assert_eq!(show_date(today), "10/01/2030");
    let mut s = scope(vec![
        item("E-2", &who(), &["Critério A"]),
        item("E-1", &who(), &["Critério A"]),
    ]);
    s.milestones.push(MilestoneInput {
        code: "M-1".into(),
        name: "Marco".into(),
        target_date: "2030-01-05".into(),
    });
    let s = parse_scope(&s).unwrap();
    let next = next_commitments(&s, &[("E-2".to_owned(), S::Accepted)], 5);
    let codes: Vec<_> = next.iter().map(|c| c.code.as_str()).collect();
    assert_eq!(codes, ["M-1", "E-1"]);
}
