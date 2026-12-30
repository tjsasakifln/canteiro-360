use super::*;

fn asof(raw: &str) -> CivilDate {
    raw.parse().unwrap()
}
fn id(raw: u128) -> EntityId {
    EntityId::try_from(uuid::Uuid::from_u128(raw)).unwrap()
}
fn actor(raw: u128) -> ActorId {
    ActorId::try_from(uuid::Uuid::from_u128(raw)).unwrap()
}
fn document(raw: u128) -> VerifiedDocument {
    VerifiedDocument {
        reference: EvidenceDocument {
            id: id(raw),
            version: EntityVersion::INITIAL,
        },
        name: "Prova sintética".into(),
        sha256: "a".repeat(64),
    }
}
fn subject() -> Vec<ReviewItem> {
    vec![
        ReviewItem {
            id: "a".into(),
            group: "Estrutura".into(),
            label: "Laje A".into(),
        },
        ReviewItem {
            id: "b".into(),
            group: "Fundação".into(),
            label: "Sapata A".into(),
        },
    ]
}

#[test]
fn one_day_expiration_precludes_a_valid_commission() {
    let works = |role, person, account| CommissionMember {
        assignment: CommissionAssignment {
            role,
            account,
            responsibility: id(person + 3),
            responsibility_version: EntityVersion::INITIAL,
            appointment: document(person + 6).reference,
            starts_on: asof("2026-03-01"),
            ends_on: asof("2026-03-31"),
            function: "Fiscal do período".into(),
        },
        professional: id(person),
        name: "Profissional fictício".into(),
        responsibility_number: "ART42".into(),
        responsibility_document: document(person + 10),
        appointment: document(person + 6),
    };
    let commission = Commission {
        direct_execution: false,
        requires_consultant: false,
        members: vec![
            works(CommissionRole::Oversight, 1, Some(actor(20))),
            works(CommissionRole::Contractor, 2, None),
        ],
    };
    assert!(commission.covers(asof("2026-03-01"), asof("2026-03-31"), asof("2026-03-31")));
    assert!(!commission.covers(asof("2026-03-01"), asof("2026-03-31"), asof("2026-04-01")));
    assert!(!commission.reviewer(actor(21)));
}

#[test]
fn rejection_requires_reason_and_the_other_item_stays_pending() {
    let mut state = ReviewState::default();
    let first = asof("2026-03-03");
    let last = asof("2026-03-29");
    let initial = EntityVersion::INITIAL;
    let event = |note: &str| ReviewEvent::Evaluated {
        item: "a".into(),
        evaluation: Evaluation {
            decision: Decision::Rejected,
            note: note.into(),
            actor: actor(20),
            commission_version: initial,
        },
    };
    assert_eq!(
        state.apply(event(""), &subject(), first, last),
        Err(ReviewError::Rejection)
    );
    state
        .apply(
            event("Ainda há falha de acabamento."),
            &subject(),
            first,
            last,
        )
        .unwrap();
    let expected = state.summary(&subject(), first, last, Some(initial));
    assert_eq!(
        (expected.approved, expected.rejected, expected.pending),
        (0, 1, 1)
    );
    assert_eq!(
        state
            .summary(&subject(), first, last, Some(initial.next().unwrap()))
            .pending,
        2
    );
}

#[test]
fn photo_outside_period_is_visible_but_not_coverage_and_requires_independent_override() {
    let mut state = ReviewState::default();
    let first = asof("2026-03-03");
    let last = asof("2026-03-29");
    let attach = |day, group: &str, n| ReviewEvent::PhotoAttached {
        photo: ReviewPhoto {
            reference: ReviewPhotoRef {
                diary: id(n),
                diary_version: EntityVersion::INITIAL,
                document: document(n + 1).reference,
            },
            diary_day: asof("2026-03-29"),
            captured_on: asof(day),
            group: group.into(),
            name: "Foto".into(),
            sha256: format!("{n:064x}"),
        },
    };
    state
        .apply(
            attach("2026-02-28", "Estrutura", 52),
            &subject(),
            first,
            last,
        )
        .unwrap();
    state
        .apply(
            attach("2026-03-15", "Fundação", 55),
            &subject(),
            first,
            last,
        )
        .unwrap();
    assert!(!state.photos[0].in_period(first, last));
    assert_eq!(
        state
            .summary(&subject(), first, last, None)
            .groups_without_evidence,
        vec!["Estrutura"]
    );
    let proposal = ExceptionProposal {
        document: document(80),
        reason: "Ensaio técnico documentado em boletim".into(),
        proposed_by: actor(20),
    };
    state
        .apply(
            ReviewEvent::ExceptionProposed {
                group: "Estrutura".into(),
                proposal,
            },
            &subject(),
            first,
            last,
        )
        .unwrap();
    let approval = |author| ReviewEvent::ExceptionApproved {
        group: "Estrutura".into(),
        approval: ExceptionApproval {
            actor: actor(author),
            reason: "Documento equivalente conferido".into(),
        },
    };
    assert_eq!(
        state.apply(approval(20), &subject(), first, last),
        Err(ReviewError::Exception)
    );
    state.apply(approval(21), &subject(), first, last).unwrap();
    assert!(
        state
            .summary(&subject(), first, last, None)
            .groups_without_evidence
            .is_empty()
    );
    let close = ReviewEvent::Validated {
        on: last,
        note: "Concluída a análise.".into(),
        base_after_glosas: "0".parse().unwrap(),
        commission_version: EntityVersion::INITIAL,
    };
    assert_eq!(
        state.apply(close, &subject(), first, last),
        Err(ReviewError::Pending)
    );
    state
        .apply(
            ReviewEvent::Returned {
                reason: "Corrigir dados da medição.".into(),
            },
            &subject(),
            first,
            last,
        )
        .unwrap();
    assert_eq!(
        state.apply(approval(21), &subject(), first, last),
        Err(ReviewError::Final)
    );
}
