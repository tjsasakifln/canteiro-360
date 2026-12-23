//! Regras da caixa de pendências (issue 15). Datas fictícias.
use canteiro_domain::CivilDate;
use canteiro_domain::notifications::*;
use std::str::FromStr;

fn day(value: &str) -> CivilDate {
    CivilDate::from_str(value).unwrap()
}

#[test]
fn urgency_counts_civil_days_across_month_year_and_leap_day() {
    let due = Some(day("2027-03-10"));
    assert_eq!(
        urgency(due, day("2027-03-12")),
        Urgency::Overdue { days: 2 }
    );
    assert_eq!(urgency(due, day("2027-03-10")), Urgency::DueToday);
    assert_eq!(
        urgency(due, day("2027-03-03")),
        Urgency::DueSoon { days: 7 }
    );
    assert_eq!(urgency(due, day("2027-03-02")), Urgency::Later { days: 8 });
    assert_eq!(
        urgency(Some(day("2028-01-01")), day("2027-12-31")),
        Urgency::DueSoon { days: 1 }
    );
    assert_eq!(
        urgency(Some(day("2028-02-29")), day("2028-02-28")),
        Urgency::DueSoon { days: 1 }
    );
    assert_eq!(
        urgency(Some(day("2027-03-01")), day("2027-02-28")),
        Urgency::DueSoon { days: 1 }
    );
    assert_eq!(urgency(None, day("2027-03-01")), Urgency::NoDeadline);
    assert_eq!(
        Urgency::Overdue { days: 2 }.text(due),
        "Vencida há 2 dias, em 10/03/2027"
    );
    assert_eq!(
        Urgency::Overdue { days: 1 }.text(due),
        "Vencida há 1 dia, em 10/03/2027"
    );
    assert_eq!(
        Urgency::DueSoon { days: 1 }.text(due),
        "Vence amanhã, 10/03/2027"
    );
    for text in [
        Urgency::DueToday.text(due),
        Urgency::Later { days: 9 }.text(due),
        Urgency::NoDeadline.text(None),
    ] {
        assert!(!text.contains('—') && !text.contains('–'), "{text}");
    }
}

#[test]
fn reminders_send_only_the_current_stage_once_a_day() {
    let due = Some(day("2027-03-20"));
    assert_eq!(next_stage(due, day("2027-03-12"), &[], false), None);
    assert_eq!(
        next_stage(due, day("2027-03-13"), &[], false),
        Some(Stage::Due7)
    );
    assert_eq!(next_stage(due, day("2027-03-13"), &[], true), None);
    assert_eq!(
        next_stage(due, day("2027-03-14"), &[Stage::Due7], false),
        None
    );
    assert_eq!(
        next_stage(due, day("2027-03-19"), &[Stage::Due7], false),
        Some(Stage::Due1)
    );
    assert_eq!(
        next_stage(due, day("2027-03-20"), &[], false),
        Some(Stage::Due0)
    );
    assert_eq!(
        next_stage(due, day("2027-03-21"), &[], false),
        Some(Stage::Overdue(1))
    );
    assert_eq!(
        next_stage(due, day("2027-03-27"), &[Stage::Overdue(1)], false),
        Some(Stage::Overdue(7))
    );
    assert_eq!(
        next_stage(due, day("2027-04-10"), &[], false),
        Some(Stage::Overdue(21))
    );
    assert_eq!(
        next_stage(due, day("2027-04-11"), &[Stage::Overdue(21)], false),
        None
    );
    // Trabalho parado: no dia 22/03, só o lembrete atual, sem as etapas perdidas.
    assert_eq!(
        next_stage(due, day("2027-03-22"), &[], false),
        Some(Stage::Overdue(1))
    );
    assert_eq!(next_stage(None, day("2027-03-22"), &[], false), None);
    for stage in [
        Stage::Created,
        Stage::Due7,
        Stage::Due1,
        Stage::Due0,
        Stage::Overdue(14),
    ] {
        assert_eq!(Stage::parse(&stage.as_str()), Some(stage));
    }
    assert_eq!(Stage::parse("overdue_3"), None);
}

#[test]
fn priority_orders_by_deadline_then_impact() {
    let today = day("2027-03-12");
    let item = |category, impact, due: Option<&str>, created| PriorityFacts {
        category,
        impact,
        due: due.map(day),
        created,
    };
    let mut list = [
        ("A", item(Category::Approval, Impact::High, None, 1)),
        (
            "B",
            item(Category::Deadline, Impact::Normal, Some("2027-03-10"), 2),
        ),
        (
            "C",
            item(Category::Task, Impact::High, Some("2027-03-15"), 3),
        ),
        ("D", item(Category::Notice, Impact::Low, None, 4)),
        (
            "E",
            item(Category::Deadline, Impact::Blocking, Some("2027-03-15"), 5),
        ),
    ];
    list.sort_by_key(|(_, f)| priority_key(f, today));
    let order: Vec<&str> = list.iter().map(|(n, _)| *n).collect();
    // Revisão 015, M-5: a aprovação essencial sem prazo (A) vem antes da tarefa não
    // essencial com prazo próximo (C).
    assert_eq!(order, ["B", "E", "A", "C", "D"]);
}

#[test]
fn essential_items_are_not_muted_and_only_notices_are_dismissed() {
    assert!(is_essential(Category::Approval, Impact::Low));
    assert!(is_essential(Category::Task, Impact::Blocking));
    assert!(is_essential(Category::Deadline, Impact::High));
    assert!(!is_essential(Category::Deadline, Impact::Normal));
    assert!(!is_essential(Category::Notice, Impact::Low));
    assert_eq!(
        transition(
            ItemStatus::Open,
            Category::Approval,
            Impact::High,
            InboxAct::Mute
        ),
        Err(InboxError::EssentialCannotBeMuted)
    );
    assert_eq!(
        transition(
            ItemStatus::Open,
            Category::Deadline,
            Impact::Low,
            InboxAct::Mute
        ),
        Ok(ItemStatus::Open)
    );
    assert_eq!(
        transition(
            ItemStatus::Resolved,
            Category::Approval,
            Impact::High,
            InboxAct::Forward
        ),
        Err(InboxError::NotOpen)
    );
    assert_eq!(
        transition(
            ItemStatus::Open,
            Category::Task,
            Impact::Normal,
            InboxAct::Dismiss
        ),
        Err(InboxError::OnlyNoticesCanBeDismissed)
    );
    assert_eq!(
        transition(
            ItemStatus::Open,
            Category::Notice,
            Impact::Low,
            InboxAct::Dismiss
        ),
        Ok(ItemStatus::Dismissed)
    );
    assert_eq!(
        transition(
            ItemStatus::Open,
            Category::Notice,
            Impact::Low,
            InboxAct::Forward
        ),
        Err(InboxError::NoticesAreNotForwarded)
    );
    assert!(should_communicate(true, true, false));
    assert!(!should_communicate(false, true, false));
    assert!(!should_communicate(false, false, true));
    assert!(should_communicate(false, false, false));
    for error in [
        InboxError::NotOpen,
        InboxError::EssentialCannotBeMuted,
        InboxError::OnlyNoticesCanBeDismissed,
        InboxError::NoticesAreNotForwarded,
        InboxError::ForwardToSelf,
    ] {
        let text = error.to_string();
        assert!(!text.contains('—') && !text.contains('–'), "{text}");
    }
}

/// Revisão 015, M-5: aprovação essencial sem prazo fica acima de acompanhamento
/// informativo que vence em poucos dias; essencial com prazo próximo continua antes.
#[test]
fn review_015_essential_without_deadline_comes_before_non_essential_due_soon() {
    let today = day("2027-03-12");
    let item = |category, impact, due: Option<&str>, created| PriorityFacts {
        category,
        impact,
        due: due.map(day),
        created,
    };
    let invitation = item(Category::Deadline, Impact::Low, Some("2027-03-15"), 1);
    let approval = item(Category::Approval, Impact::High, None, 2);
    let license = item(Category::Deadline, Impact::High, Some("2027-03-15"), 3);
    assert!(priority_key(&approval, today) < priority_key(&invitation, today));
    assert!(priority_key(&license, today) < priority_key(&approval, today));
    assert_eq!(group_title(&license, today), "Próximos 7 dias");
    assert_eq!(group_title(&approval, today), "Essenciais sem prazo");
    assert_eq!(
        group_title(&invitation, today),
        "Próximos 7 dias, não essenciais"
    );
}
