//! A ordem autoriza execução, sem alterar o instrumento ou produzir efeitos de medição.
use crate::{
    CivilDate,
    calendar::CalendarError,
    contracts::{ContractDates, ExecutionState},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionWindow {
    pub issued_on: CivilDate,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StartError {
    #[error(
        "A emissão da ordem deve estar dentro da vigência, após ou no dia da assinatura, até o início autorizado e sem data futura."
    )]
    OrderDate,
    #[error(
        "Todo o período de execução precisa caber na vigência do contrato. A ordem não estende a vigência."
    )]
    Validity,
    #[error(
        "As datas calculadas pela ordem diferem do cronograma aprovado. Confira e aprove a programação compatível antes de autorizar."
    )]
    Schedule,
    #[error(transparent)]
    Calendar(#[from] CalendarError),
}

impl ExecutionWindow {
    pub fn check(
        dates: ContractDates,
        issued_on: CivilDate,
        starts_on: CivilDate,
        schedule: (CivilDate, CivilDate),
        today: CivilDate,
    ) -> Result<Self, StartError> {
        if dates.signed_on.is_none_or(|signed| issued_on < signed)
            || issued_on < dates.valid_from
            || issued_on > today
            || issued_on > starts_on
        {
            return Err(StartError::OrderDate);
        }
        let ends_on = dates.execution.duration.end_from(starts_on)?;
        if starts_on < dates.valid_from || ends_on > dates.valid_to || ends_on <= starts_on {
            return Err(StartError::Validity);
        }
        if schedule != (starts_on, ends_on) {
            return Err(StartError::Schedule);
        }
        Ok(Self {
            issued_on,
            starts_on,
            ends_on,
        })
    }

    pub fn state_on(self, day: CivilDate) -> ExecutionState {
        if day < self.starts_on {
            ExecutionState::Authorized
        } else {
            ExecutionState::InProgress
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{PlannedExecution, TermDuration};

    fn d(value: &str) -> CivilDate {
        value.parse().unwrap()
    }

    fn dates(duration: TermDuration, end: &str) -> ContractDates {
        ContractDates {
            signed_on: Some(d("2026-01-10")),
            valid_from: d("2026-01-15"),
            valid_to: d("2026-03-15"),
            execution: PlannedExecution {
                start_on: d("2026-01-31"),
                duration,
                formal_end_on: d(end),
            },
        }
    }

    #[test]
    fn ten_days_excludes_the_start_and_future_start_is_not_in_progress() {
        let before = d("2026-01-25");
        let start = d("2026-01-31");
        let end = d("2026-02-10");
        let window = ExecutionWindow::check(
            dates(TermDuration::Days(10), "2026-02-10"),
            before,
            start,
            (start, end),
            before,
        )
        .unwrap();
        assert_eq!(window.ends_on, end);
        assert_eq!(window.state_on(before), ExecutionState::Authorized);
        assert_eq!(window.state_on(start), ExecutionState::InProgress);
        assert_eq!(
            ExecutionWindow::check(
                dates(TermDuration::Days(10), "2026-02-10"),
                d("2026-01-14"),
                start,
                (start, end),
                before
            ),
            Err(StartError::OrderDate)
        );
    }

    #[test]
    fn a_civil_month_is_not_thirty_days_and_schedule_must_match() {
        let start = d("2026-01-31");
        let month = dates(TermDuration::Months(1), "2026-02-28");
        let ok =
            ExecutionWindow::check(month, start, start, (start, d("2026-02-28")), start).unwrap();
        assert_eq!(ok.ends_on, d("2026-02-28"));
        assert_eq!(
            ExecutionWindow::check(month, start, start, (start, d("2026-03-02")), start),
            Err(StartError::Schedule)
        );
    }

    #[test]
    fn order_cannot_extend_validity_or_mask_its_actual_issue_date() {
        let contract = dates(TermDuration::Months(1), "2026-02-28");
        let issue = d("2026-02-10");
        let start = d("2026-02-20");
        assert_eq!(
            ExecutionWindow::check(contract, issue, start, (start, d("2026-03-20")), start),
            Err(StartError::Validity)
        );
        assert_eq!(
            ExecutionWindow::check(contract, start, start, (start, d("2026-03-20")), issue),
            Err(StartError::OrderDate)
        );
    }
}
