use super::*;

fn d(value: u32) -> CivilDate {
    format!("2026-03-{value:02}").parse().unwrap()
}
fn actor() -> ActorId {
    "cabcd100-1234-4234-a000-000000000001".parse().unwrap()
}
fn id(end: u16) -> EntityId {
    format!("cabcd100-1234-4234-a001-{end:012}")
        .parse()
        .unwrap()
}
fn proof() -> PauseEvidence {
    PauseEvidence {
        document: id(100),
        version: 1,
        sha256: "0".repeat(64),
        label: "Prova sintética".into(),
        captured_on: None,
        diary: None,
        diary_version: None,
    }
}
fn record(
    n: u16,
    work: Option<EntityId>,
    start: CivilDate,
    end: Option<CivilDate>,
) -> ExecutionPause {
    ExecutionPause {
        id: id(n),
        work,
        pause: PauseOrder {
            on: start,
            estimated_restart: None,
            reason: "Registro de ensaio".into(),
            physical_percent: "40".parse().unwrap(),
            responsible: actor(),
            authorized_by: actor(),
            instrument: proof(),
            communication: proof(),
            photos: vec![proof()],
        },
        resume: end.map(|on| ResumeOrder {
            on,
            reason: "Reinício de ensaio".into(),
            instrument: proof(),
            communication: proof(),
            photos: vec![],
            authorized_by: actor(),
            responsible: actor(),
        }),
        adjustment: None,
    }
}

#[test]
fn half_open_dates_reject_overlap_only_for_affected_fronts() {
    let one = record(1, Some(id(20)), d(10), Some(d(13)));
    assert!(!one.contains(d(9)));
    assert!(one.intersects(d(9), d(10)));
    assert!(one.contains(d(12)));
    assert!(!one.contains(d(13)));
    assert!(!one.overlaps(&record(2, Some(id(20)), d(13), None)));
    assert!(!one.overlaps(&record(3, Some(id(21)), d(12), None)));
    assert!(one.overlaps(&record(4, None, d(12), None)));
    assert_eq!(
        record(5, Some(id(20)), d(12), None).check_new(d(1), d(20), d(31), &[one]),
        Err(PauseError::Overlap)
    );
}

#[test]
fn restart_changes_projection_and_only_applied_adjustment_changes_formal_end() {
    let mut stop = record(1, None, d(10), Some(d(13)));
    let original = project_pauses(&[stop.clone()], None, d(23), d(30), d(14)).unwrap();
    assert_eq!(
        (original.formal_end, original.projected_end),
        (d(23), d(26))
    );
    let memory = stop.adjustment_memory(d(23), d(30), 0, d(14)).unwrap();
    assert_eq!(memory.additional_days, 3);
    assert_eq!(memory.before, d(23));
    assert_eq!(memory.after, d(26));
    assert_eq!(memory.valid_to, d(30));
    stop.adjustment = Some(PauseAdjustment {
        memory,
        schedule: AdjustedSchedule::ContractVersion { version: 1 },
        instrument: proof(),
        reason: "Ajuste de ensaio".into(),
        proposed_by: actor(),
        approved_by: Some(actor()),
        approval_reason: Some("Conferido".into()),
        applied_by: Some(actor()),
    });
    assert_eq!(
        stop.adjustment_memory(d(23), d(30), 3, d(14)),
        Err(PauseError::AlreadyApplied)
    );
    let applied = project_pauses(&[stop], None, d(23), d(30), d(14)).unwrap();
    assert_eq!(
        (applied.formal_end, applied.projected_end, applied.valid_to),
        (d(26), d(26), d(30))
    );
}

#[test]
fn partial_does_not_extend_contract_and_projections_keep_the_validity_ceiling() {
    let stop = record(1, Some(id(20)), d(10), Some(d(13)));
    let all = [stop.clone()];
    let contract = project_pauses(&all, None, d(23), d(24), d(14)).unwrap();
    let front = project_pauses(&all, Some(id(20)), d(23), d(24), d(14)).unwrap();
    assert_eq!(contract.projected_end, d(23));
    assert_eq!(front.projected_end, d(26));
    assert!(!front.within_validity);
    assert_eq!(
        stop.adjustment_memory(d(23), d(24), 0, d(14)),
        Err(PauseError::BeyondValidity)
    );
}
