//! Issue 14: regras puras de ART, RRT, licenças e obrigações técnicas.
use canteiro_domain::CivilDate;
use canteiro_domain::parties::Council;
use canteiro_domain::technical::*;
use std::str::FromStr;
use uuid::Uuid;

fn day(value: &str) -> CivilDate {
    CivilDate::from_str(value).unwrap()
}
fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

const PRO: u128 = 100;

fn art(n: u128, activities: &[Activity]) -> RecordFacts {
    RecordFacts {
        id: id(n),
        kind: RecordKind::Art,
        number: format!("SC2026{n:06}"),
        professional: Some(id(PRO)),
        council: Some(Council::Crea),
        activities: activities.to_vec(),
        valid_from: day("2026-01-01"),
        valid_until: Some(day("2026-12-31")),
        registered_on: Some(day("2026-01-02")),
        status: RecordStatus::Active,
        ended_on: None,
        document: true,
        substituted_on: None,
    }
}

fn designation(n: u128, activity: Activity, starts: &str, ends: Option<&str>) -> DesignationFacts {
    DesignationFacts {
        id: id(n),
        professional: id(PRO),
        activity,
        starts_on: day(starts),
        ends_on: ends.map(day),
    }
}

fn obligation(
    n: u128,
    requirement: Requirement,
    activity: Activity,
    gate: Gate,
) -> ObligationFacts {
    ObligationFacts {
        id: id(n),
        version: 1,
        requirement,
        activity,
        gate,
    }
}

fn facts(
    records: Vec<RecordFacts>,
    designations: Vec<DesignationFacts>,
    obligations: Vec<ObligationFacts>,
) -> Facts {
    Facts {
        obligations,
        records,
        designations,
        professionals: vec![ProfessionalFacts {
            id: id(PRO),
            active: true,
            council: Some(Council::Crea),
        }],
        exceptions: vec![],
    }
}

fn pending(evaluated: &[Evaluated]) -> Vec<Gap> {
    match &evaluated[0].outcome {
        Outcome::Pending(gaps) => gaps.clone(),
        other => panic!("esperava pendência, veio {other:?}"),
    }
}

#[test]
fn budget_art_never_satisfies_execution() {
    // Critério 1: ART de orçamento não satisfaz exigência de execução.
    let f = facts(
        vec![art(1, &[Activity::Budget])],
        vec![
            designation(10, Activity::Budget, "2026-01-01", None),
            designation(11, Activity::Execution, "2026-01-01", None),
        ],
        vec![obligation(
            20,
            Requirement::ArtOrRrt,
            Activity::Execution,
            Gate::ExecutionStart,
        )],
    );
    let out = evaluate(&f, Gate::ExecutionStart, day("2026-03-01"));
    let gaps = pending(&out);
    assert!(gaps.contains(&Gap::ActivityMismatch(vec![Activity::Budget])));
    assert!(!gate_allows(&out).allowed);
    let text = gaps[0].text(Activity::Execution);
    assert!(
        text.contains("orçamento") && text.contains("execução"),
        "{text}"
    );

    // A mesma ART de orçamento atende a exigência do orçamento.
    let f = facts(
        vec![art(1, &[Activity::Budget])],
        vec![designation(10, Activity::Budget, "2026-01-01", None)],
        vec![obligation(
            21,
            Requirement::Art,
            Activity::Budget,
            Gate::BudgetApprove,
        )],
    );
    let out = evaluate(&f, Gate::BudgetApprove, day("2026-03-01"));
    assert!(matches!(out[0].outcome, Outcome::Satisfied { record: Some(r), .. } if r == id(1)));
    assert!(gate_allows(&out).allowed);
}

#[test]
fn ended_designation_does_not_compose_a_future_event_without_a_new_one() {
    // Critério 2: atuação expirada não compõe evento futuro; nova atuação volta a compor.
    let o = vec![obligation(
        20,
        Requirement::Art,
        Activity::Execution,
        Gate::Measurement,
    )];
    let ended = designation(10, Activity::Execution, "2026-01-01", Some("2026-03-31"));
    let f = facts(
        vec![art(1, &[Activity::Execution])],
        vec![ended.clone()],
        o.clone(),
    );
    // Antes do fim, compõe.
    let before = evaluate(&f, Gate::Measurement, day("2026-03-31"));
    assert!(
        matches!(before[0].outcome, Outcome::Satisfied { designation: Some(d), .. } if d == id(10))
    );
    // Depois do fim, não.
    let after = evaluate(&f, Gate::Measurement, day("2026-04-01"));
    assert!(pending(&after).contains(&Gap::DesignationEnded(day("2026-03-31"))));
    // Designação de outra atividade não serve.
    let f = facts(
        vec![art(1, &[Activity::Execution])],
        vec![
            ended.clone(),
            designation(11, Activity::Supervision, "2026-04-01", None),
        ],
        o.clone(),
    );
    assert!(!gate_allows(&evaluate(&f, Gate::Measurement, day("2026-04-10"))).allowed);
    // Nova atuação na mesma atividade volta a compor.
    let f = facts(
        vec![art(1, &[Activity::Execution])],
        vec![
            ended,
            designation(12, Activity::Execution, "2026-04-05", None),
        ],
        o,
    );
    assert!(!gate_allows(&evaluate(&f, Gate::Measurement, day("2026-04-02"))).allowed);
    let out = evaluate(&f, Gate::Measurement, day("2026-04-10"));
    assert!(
        matches!(out[0].outcome, Outcome::Satisfied { designation: Some(d), .. } if d == id(12))
    );

    // Profissional inativo também não compõe.
    let mut f = facts(
        vec![art(1, &[Activity::Execution])],
        vec![designation(10, Activity::Execution, "2026-01-01", None)],
        vec![obligation(
            20,
            Requirement::Art,
            Activity::Execution,
            Gate::Measurement,
        )],
    );
    f.professionals[0].active = false;
    assert!(
        pending(&evaluate(&f, Gate::Measurement, day("2026-02-01")))
            .contains(&Gap::ProfessionalInactive)
    );
}

#[test]
fn sicop_form_absence_is_never_a_legal_exemption() {
    // Critério 3: dispensa de campo em fonte SICOP não é dispensa legal universal.
    for code in ["SIC-012", "SIC-013", "SIC-048"] {
        let basis = Basis {
            kind: BasisKind::LegalNotApplicable,
            source_code: Some(code),
            location: "pp. 1-2",
            document: false,
        };
        assert_eq!(
            validate_basis(&basis),
            Err(TechnicalError::SicopNotLegalBasis)
        );
        let basis = Basis {
            kind: BasisKind::PrivateException,
            ..basis
        };
        assert_eq!(
            validate_basis(&basis),
            Err(TechnicalError::SicopNotLegalBasis)
        );
        let s = source(code).unwrap();
        assert_eq!(s.nature, SourceNature::SicopReference);
        for origin in Origin::ALL {
            assert!(
                !origin_accepts(*origin, s),
                "{code} não pode originar exigência"
            );
        }
    }
    // Norma exige fonte de norma e localização; contrato exige documento e cláusula.
    assert_eq!(
        validate_basis(&Basis {
            kind: BasisKind::LegalNotApplicable,
            source_code: None,
            location: "art. 2º",
            document: false
        }),
        Err(TechnicalError::Basis)
    );
    assert_eq!(
        validate_basis(&Basis {
            kind: BasisKind::LegalNotApplicable,
            source_code: Some("C360-RT04"),
            location: "RT-04",
            document: false
        }),
        Err(TechnicalError::Basis)
    );
    assert!(
        validate_basis(&Basis {
            kind: BasisKind::LegalNotApplicable,
            source_code: Some("CONFEA-1137-2023"),
            location: "art. 2º",
            document: false
        })
        .is_ok()
    );
    assert_eq!(
        validate_basis(&Basis {
            kind: BasisKind::ContractNotApplicable,
            source_code: None,
            location: "cláusula 7.2",
            document: false
        }),
        Err(TechnicalError::Basis)
    );
    // Normas ainda não conferidas no texto oficial aparecem como tal.
    assert!(!source("CONFEA-1137-2023").unwrap().verified);
    assert!(!source("CAU-91-184-2019").unwrap().verified);
}

#[test]
fn generic_justifications_are_refused() {
    for text in [
        "não se aplica",
        "Não se aplica. Não se aplica. Não se aplica. Não se aplica.",
        "N/A dispensado conforme SICOP, não precisa, isento, ok ok ok",
        "dispensado dispensado dispensado dispensado dispensado dispensado",
    ] {
        assert_eq!(
            justification(text),
            Err(TechnicalError::GenericJustification),
            "{text}"
        );
    }
    assert!(
        justification(
            "A atividade de fiscalização é feita pelo próprio contratante, sem responsável técnico externo, conforme a cláusula 7.2 do contrato."
        )
        .is_ok()
    );
}

#[test]
fn placeholder_numbers_are_refused() {
    // Critério 4, segunda parte: bloquear documento fictício usado para passar validação.
    for number in [
        "0000",
        "1111111",
        "123456",
        "987654",
        "TESTE123",
        "XXX-0001",
        "SEM NUMERO",
        "NA",
        "12",
        "PROVISORIO1",
        "ART 0000000001",
    ] {
        assert!(record_number(number).is_err(), "{number}");
    }
    let n = record_number(" sc 2026/0001234-5 ").unwrap();
    assert_eq!(n.shown, "SC2026/0001234-5");
    assert_eq!(n.normalized, "SC202600012345");
    assert_eq!(record_number("ÁRT-1234"), Err(TechnicalError::NumberFormat));
}

#[test]
fn substitution_keeps_the_previous_record_for_earlier_dates() {
    // Critério 4: o substituído conserva vigência e responsável; vale antes da data de efeito.
    let mut old = art(1, &[Activity::Execution]);
    old.substituted_on = Some((day("2026-06-01"), id(2)));
    let mut new = art(2, &[Activity::Execution]);
    new.valid_from = day("2026-06-01");
    let f = facts(
        vec![old, new],
        vec![designation(10, Activity::Execution, "2026-01-01", None)],
        vec![obligation(
            20,
            Requirement::Art,
            Activity::Execution,
            Gate::Measurement,
        )],
    );
    let before = evaluate(&f, Gate::Measurement, day("2026-05-31"));
    assert!(matches!(before[0].outcome, Outcome::Satisfied { record: Some(r), .. } if r == id(1)));
    let after = evaluate(&f, Gate::Measurement, day("2026-06-01"));
    assert!(matches!(after[0].outcome, Outcome::Satisfied { record: Some(r), .. } if r == id(2)));

    // Sem o novo, a substituição deixa a exigência pendente depois da data.
    let mut only = art(1, &[Activity::Execution]);
    only.substituted_on = Some((day("2026-06-01"), id(2)));
    let f = facts(
        vec![only],
        vec![designation(10, Activity::Execution, "2026-01-01", None)],
        vec![obligation(
            20,
            Requirement::Art,
            Activity::Execution,
            Gate::Measurement,
        )],
    );
    assert!(
        pending(&evaluate(&f, Gate::Measurement, day("2026-07-01")))
            .contains(&Gap::Substituted(day("2026-06-01")))
    );
}

#[test]
fn records_without_document_invalidated_or_from_the_wrong_council_do_not_count() {
    let mut r = art(1, &[Activity::Execution]);
    r.document = false;
    let o = vec![obligation(
        20,
        Requirement::Art,
        Activity::Execution,
        Gate::ExecutionStart,
    )];
    let d = vec![designation(10, Activity::Execution, "2026-01-01", None)];
    let f = facts(vec![r.clone()], d.clone(), o.clone());
    assert!(
        pending(&evaluate(&f, Gate::ExecutionStart, day("2026-02-01")))
            .contains(&Gap::DocumentMissing)
    );
    r.document = true;
    r.status = RecordStatus::Invalidated;
    let f = facts(vec![r.clone()], d.clone(), o.clone());
    assert!(
        pending(&evaluate(&f, Gate::ExecutionStart, day("2026-02-01")))
            .contains(&Gap::RecordInvalidated)
    );
    r.status = RecordStatus::Ended;
    r.ended_on = Some(day("2026-02-15"));
    let f = facts(vec![r.clone()], d.clone(), o.clone());
    assert!(gate_allows(&evaluate(&f, Gate::ExecutionStart, day("2026-02-15"))).allowed);
    assert!(
        pending(&evaluate(&f, Gate::ExecutionStart, day("2026-02-16")))
            .contains(&Gap::RecordEnded(day("2026-02-15")))
    );
    // RRT exige CAU: o profissional do CREA não serve.
    let mut rrt = art(3, &[Activity::Execution]);
    rrt.kind = RecordKind::Rrt;
    rrt.council = Some(Council::Cau);
    let f = facts(
        vec![rrt],
        d,
        vec![obligation(
            20,
            Requirement::Rrt,
            Activity::Execution,
            Gate::ExecutionStart,
        )],
    );
    assert!(
        pending(&evaluate(&f, Gate::ExecutionStart, day("2026-02-01")))
            .contains(&Gap::CouncilMismatch)
    );
    assert_eq!(
        council_matches(RecordKind::Rrt, Some(Council::Crea)),
        Err(TechnicalError::CouncilMismatch)
    );
    assert!(council_matches(RecordKind::Art, Some(Council::Crea)).is_ok());
    assert!(council_matches(RecordKind::License, None).is_ok());
}

#[test]
fn budget_finalize_warns_and_budget_approve_blocks() {
    // ORC25: ao finalizar, a ART da aprovação aparece como aviso; ao aprovar, bloqueia.
    let f = facts(
        vec![],
        vec![designation(10, Activity::Budget, "2026-01-01", None)],
        vec![
            obligation(
                20,
                Requirement::Designation,
                Activity::Budget,
                Gate::BudgetFinalize,
            ),
            obligation(
                21,
                Requirement::ArtOrRrt,
                Activity::Budget,
                Gate::BudgetApprove,
            ),
        ],
    );
    let finalize = evaluate(&f, Gate::BudgetFinalize, day("2026-02-01"));
    let d = gate_allows(&finalize);
    assert!(d.allowed);
    assert_eq!((d.blockers, d.warnings), (0, 1));
    let approve = gate_allows(&evaluate(&f, Gate::BudgetApprove, day("2026-02-01")));
    assert!(!approve.allowed);
    assert_eq!(approve.blockers, 1);
    // Sem elaborador designado, a finalização também para.
    let f = facts(
        vec![],
        vec![],
        vec![obligation(
            20,
            Requirement::Designation,
            Activity::Budget,
            Gate::BudgetFinalize,
        )],
    );
    assert!(
        pending(&evaluate(&f, Gate::BudgetFinalize, day("2026-02-01")))
            .contains(&Gap::MissingDesignation)
    );
}

#[test]
fn approved_exceptions_count_only_for_the_same_version_and_until_their_date() {
    let o = obligation(
        20,
        Requirement::Art,
        Activity::Design,
        Gate::TechnicalAccept,
    );
    let mut f = facts(vec![], vec![], vec![o.clone()]);
    f.exceptions = vec![ExceptionFacts {
        id: id(30),
        obligation: o.id,
        obligation_version: 1,
        status: ExceptionStatus::Approved,
        valid_until: Some(day("2026-05-31")),
        decided_on: None,
        revoked_on: None,
    }];
    assert!(
        matches!(evaluate(&f, Gate::TechnicalAccept, day("2026-05-31"))[0].outcome, Outcome::Excepted(e) if e == id(30))
    );
    assert!(
        pending(&evaluate(&f, Gate::TechnicalAccept, day("2026-06-01")))
            .contains(&Gap::ExceptionExpired(day("2026-05-31")))
    );
    // Pedido sem decisão, recusado ou de outra versão não vale.
    for (status, version) in [
        (ExceptionStatus::Requested, 1),
        (ExceptionStatus::Rejected, 1),
        (ExceptionStatus::Revoked, 1),
        (ExceptionStatus::Approved, 2),
    ] {
        f.exceptions[0].status = status;
        f.exceptions[0].obligation_version = version;
        f.exceptions[0].valid_until = None;
        assert!(matches!(
            evaluate(&f, Gate::TechnicalAccept, day("2026-05-01"))[0].outcome,
            Outcome::Pending(_)
        ));
    }
}

#[test]
fn late_registration_is_a_notice_and_rrt_deadlines_point_to_the_source() {
    let mut r = art(1, &[Activity::Execution]);
    r.registered_on = Some(day("2026-02-10"));
    assert_eq!(
        timeliness(&r, Activity::Execution, day("2026-02-01")),
        Timeliness::Late(day("2026-02-10"))
    );
    assert_eq!(
        timeliness(&r, Activity::Execution, day("2026-02-10")),
        Timeliness::Timely
    );
    r.kind = RecordKind::Rrt;
    assert!(matches!(
        timeliness(&r, Activity::Design, day("2026-02-01")),
        Timeliness::NotComputed("CAU-91-184-2019")
    ));
    assert!(
        Timeliness::NotComputed("CAU-91-184-2019")
            .text()
            .unwrap()
            .contains("pendente de conferência")
    );
}

#[test]
fn alerts_periods_and_labels() {
    let today = day("2026-06-01");
    assert!(expiry_text("A licença", day("2026-07-02"), today).is_none());
    assert!(
        expiry_text("A licença", day("2026-07-01"), today)
            .unwrap()
            .contains("30 dias")
    );
    assert!(
        expiry_text("A licença", today, today)
            .unwrap()
            .contains("vence hoje")
    );
    assert!(
        expiry_text("A licença", day("2026-05-01"), today)
            .unwrap()
            .contains("venceu")
    );
    let text = expiry_text("A licença", day("2026-05-01"), today).unwrap();
    assert!(!text.to_lowercase().contains("autentic"), "{text}");
    assert_eq!(
        period(day("2026-02-01"), Some(day("2026-01-31"))),
        Err(TechnicalError::Period)
    );
    assert!(period(day("2026-02-01"), None).is_ok());
    assert_eq!(
        activities_text(&[Activity::Budget, Activity::Design, Activity::Execution]),
        "orçamento, projeto e execução"
    );
    for kind in RecordKind::ALL {
        assert_eq!(RecordKind::parse(kind.as_str()), Some(*kind));
    }
    assert!(!RecordKind::Cno.professional() && RecordKind::Cno.label().contains("apoio"));
    assert!(RecordKind::Guarantee.amount() && !RecordKind::Art.amount());
    assert!(
        Requirement::ArtOrRrt.accepts(RecordKind::Rrt)
            && !Requirement::Art.accepts(RecordKind::Rrt)
    );
    assert!(!Requirement::Designation.accepts(RecordKind::Art));
    // Textos sem travessão.
    for s in SOURCES {
        assert!(!s.location.contains('—') && !s.location.contains('–'));
    }
}

/// Revisão 014, M-2: a exceção vale do dia da decisão até a véspera da revogação.
#[test]
fn exceptions_apply_from_the_decision_until_the_revocation() {
    let o = obligation(
        21,
        Requirement::Art,
        Activity::Design,
        Gate::TechnicalAccept,
    );
    let mut f = facts(vec![], vec![], vec![o.clone()]);
    f.exceptions = vec![ExceptionFacts {
        id: id(31),
        obligation: o.id,
        obligation_version: 1,
        status: ExceptionStatus::Approved,
        valid_until: None,
        decided_on: Some(day("2026-12-20")),
        revoked_on: None,
    }];
    let at = |f: &Facts, on: &str| {
        evaluate(f, Gate::TechnicalAccept, day(on))[0]
            .outcome
            .clone()
    };
    assert!(
        matches!(at(&f, "2026-12-19"), Outcome::Pending(_)),
        "antes da decisão"
    );
    assert!(matches!(at(&f, "2026-12-20"), Outcome::Excepted(_)));
    f.exceptions[0].status = ExceptionStatus::Revoked;
    f.exceptions[0].revoked_on = Some(day("2026-12-22"));
    assert!(
        matches!(at(&f, "2026-12-21"), Outcome::Excepted(_)),
        "antes da revogação"
    );
    assert!(
        matches!(at(&f, "2026-12-22"), Outcome::Pending(_)),
        "a partir da revogação"
    );
    assert!(matches!(at(&f, "2026-12-19"), Outcome::Pending(_)));
}

/// Revisão 014, M-3: sem a data de registro, a tela diz que a tempestividade não foi
/// conferida em vez de silenciar.
#[test]
fn missing_registration_date_is_said_not_hidden() {
    let mut r = art(2, &[Activity::Execution]);
    r.registered_on = None;
    let t = timeliness(&r, Activity::Execution, day("2026-02-01"));
    assert_eq!(t, Timeliness::NotChecked);
    assert!(
        t.text()
            .unwrap()
            .contains("não foi possível conferir a tempestividade")
    );
}
