use super::*;

fn header(kind: MeasurementKind) -> HeaderInput {
    let financial = kind == MeasurementKind::Financial;
    HeaderInput {
        starts_on: "2026-04-10".parse().unwrap(),
        ends_on: "2026-04-24".parse().unwrap(),
        competence: "2026-04".parse().unwrap(),
        kind,
        purpose: MeasurementPurpose::Partial,
        rhythm: financial.then_some(ExecutionRhythm::Regular),
        schedule_status: financial.then_some(ScheduleStatus::OnSchedule),
        physical_percent: None,
        explanation: String::new(),
        evidence: Vec::new(),
    }
}

#[test]
fn separates_no_progress_and_explains_delay_and_bad_period() {
    let financial = header(MeasurementKind::Financial);
    assert!(financial.clone().validate().is_ok());
    let mut late = financial.clone();
    late.schedule_status = Some(ScheduleStatus::Behind);
    assert_eq!(late.validate(), Err(HeaderError::ExplanationRequired));
    let mut inverted = financial;
    inverted.ends_on = "2026-04-09".parse().unwrap();
    assert_eq!(inverted.validate(), Err(HeaderError::Period));
    let mut zero = header(MeasurementKind::NoProgress);
    assert_eq!(
        zero.clone().validate(),
        Err(HeaderError::ExplanationRequired)
    );
    zero.explanation = "Pausa vigente na frente.".into();
    assert!(zero.clone().validate().is_ok());
    zero.physical_percent = Some("1".parse().unwrap());
    assert_eq!(zero.validate(), Err(HeaderError::ZeroFields));
}

#[test]
fn chronology_treats_end_day_as_included_and_drafts_as_pending() {
    let input = header(MeasurementKind::Financial);
    let mut previous = PreviousPeriod {
        ends_on: "2026-04-10".parse().unwrap(),
        state: MeasurementState::Definitive,
        purpose: MeasurementPurpose::Partial,
    };
    assert_eq!(
        validate_new_period(&input, Some(previous), false),
        Err(HeaderError::Chronology)
    );
    previous.ends_on = "2026-04-09".parse().unwrap();
    assert!(validate_new_period(&input, Some(previous), false).is_ok());
    previous.state = MeasurementState::Draft;
    assert_eq!(
        validate_new_period(&input, Some(previous), false),
        Err(HeaderError::DraftExists)
    );
    assert_eq!(
        require_reopenable(true, false),
        Err(HeaderError::HasSuccessor)
    );
    assert_eq!(
        require_reopenable(false, true),
        Err(HeaderError::HasDependent)
    );
}

#[test]
fn an_approved_denominator_can_change_percent_without_erasing_quantities() {
    let previous = Some("40".parse().unwrap());
    let now = Some("20".parse().unwrap());
    assert_eq!(
        validate_physical_progress(previous, now, None),
        Err(HeaderError::PhysicalDecrease)
    );
    let increase = ScopeIncrease {
        from_version: 1,
        to_version: 2,
        old_scope: "100".parse().unwrap(),
        new_scope: "200".parse().unwrap(),
        old_executed: "40".parse().unwrap(),
        new_executed: "40".parse().unwrap(),
    };
    assert!(validate_physical_progress(previous, now, Some(increase)).is_ok());
    assert_eq!(
        validate_physical_progress(
            previous,
            now,
            Some(ScopeIncrease {
                new_executed: "39".parse().unwrap(),
                ..increase
            })
        ),
        Err(HeaderError::PhysicalDecrease)
    );
}

#[test]
fn a_competence_serializes_as_a_month_and_zero_is_unique() {
    assert!("2026-4".parse::<Competence>().is_err());
    assert!("2026-13".parse::<Competence>().is_err());
    let mut zero = header(MeasurementKind::NoProgress);
    assert_eq!(zero.competence.to_string(), "2026-04");
    assert_eq!(
        validate_new_period(&zero, None, true),
        Err(HeaderError::ZeroDuplicate)
    );
    zero.starts_on = "2026-03-31".parse().unwrap();
    assert_eq!(zero.validate(), Err(HeaderError::ZeroMonth));
}
