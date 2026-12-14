//! Comparação de versões, repetição e alocação de edição (issue 9, BR18 e UX04).
use canteiro_domain::concurrency::*;
use uuid::Uuid;

fn field(key: &str, value: &str) -> FieldValue {
    FieldValue {
        key: key.into(),
        label: format!("Campo {key}"),
        value: value.into(),
    }
}

#[test]
fn comparison_identifies_who_changed_each_field_without_losing_the_draft() {
    let base = [
        field("nome", "Aurora"),
        field("cidade", "Lages"),
        field("obs", ""),
    ];
    let saved = [
        field("nome", "Aurora Ltda"),
        field("cidade", "Lages"),
        field("obs", "x"),
    ];
    let draft = [
        field("nome", "Aurora Obras"),
        field("cidade", "Joinville"),
        field("obs", "x"),
    ];
    let result = compare(&base, &saved, &draft);
    let states: Vec<_> = result.iter().map(|f| (f.key.as_str(), f.state)).collect();
    assert_eq!(
        states,
        vec![
            ("nome", ComparisonState::Conflict),
            ("cidade", ComparisonState::DraftOnly),
            ("obs", ComparisonState::Converged),
        ]
    );
    assert!(has_conflict(&result));
    assert_eq!(result[0].draft, "Aurora Obras", "o rascunho é preservado");
    assert_eq!(result[0].saved, "Aurora Ltda", "o que foi salvo é indicado");
    assert_eq!(result[0].base, "Aurora");
}

#[test]
fn rebase_keeps_foreign_changes_that_the_draft_did_not_touch() {
    let base = [field("nome", "Aurora"), field("cidade", "Lages")];
    let saved = [field("nome", "Aurora"), field("cidade", "Blumenau")];
    let draft = [field("nome", "Aurora Obras"), field("cidade", "Lages")];
    let result = compare(&base, &saved, &draft);
    assert!(!has_conflict(&result));
    assert_eq!(
        rebase(&result),
        vec![field("nome", "Aurora Obras"), field("cidade", "Blumenau")]
    );
    let unchanged = compare(&base, &base, &base);
    assert!(
        unchanged
            .iter()
            .all(|f| f.state == ComparisonState::Unchanged)
    );
}

#[test]
fn fields_missing_in_one_version_are_compared_as_empty() {
    let result = compare(&[], &[field("nome", "A")], &[field("extra", "B")]);
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].state, ComparisonState::SavedOnly);
    assert_eq!(result[1].state, ComparisonState::DraftOnly);
}

#[test]
fn old_versions_are_stale_and_repeated_input_is_classified_by_hash() {
    assert_eq!(check_version(3, 3), VersionCheck::Current);
    assert_eq!(
        check_version(1, 2),
        VersionCheck::Stale {
            expected: 1,
            actual: 2
        }
    );
    assert_eq!(classify_repetition(&[1; 32], &[1; 32]), Repetition::Replay);
    let mut other = [1_u8; 32];
    other[31] = 2;
    assert_eq!(
        classify_repetition(&[1; 32], &other),
        Repetition::DifferentInput
    );
    assert_eq!(
        classify_repetition(&[1; 32], &[1; 31]),
        Repetition::DifferentInput
    );
}

#[test]
fn allocation_is_exclusive_while_live_and_recoverable_by_the_holder() {
    let alice = Uuid::from_u128(1);
    let bruno = Uuid::from_u128(2);
    assert_eq!(
        allocation_decision(None, false, alice),
        AllocationDecision::Create
    );
    assert_eq!(
        allocation_decision(Some(alice), true, alice),
        AllocationDecision::Resume
    );
    assert_eq!(
        allocation_decision(Some(alice), false, alice),
        AllocationDecision::Resume
    );
    assert_eq!(
        allocation_decision(Some(alice), true, bruno),
        AllocationDecision::Busy
    );
    assert_eq!(
        allocation_decision(Some(alice), false, bruno),
        AllocationDecision::TakeOver
    );
    const {
        assert!(
            EDIT_RENEW_SECONDS * 2 < EDIT_LEASE_SECONDS,
            "renovação antes do vencimento"
        )
    };
}
