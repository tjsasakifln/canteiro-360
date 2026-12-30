//! MED08/14. Reconhecimento do período, decisão de alçada e liberação não são pagamento.
use crate::{
    decimal::{DecimalError, ExactDecimal, Money},
    measurement_calculation::MeasurementResult,
    measurement_records::MeasurementPurpose,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalTotals {
    pub base: Money,
    pub adjustment: Money,
    pub period: Money,
    pub previous_accumulated: Money,
    pub accumulated: Money,
    /// Saldo dos serviços contratados, sem reajustes de competência futura.
    pub remaining: Money,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum FinalizationError {
    #[error(
        "Sem valor financeiro positivo após a conferência. Use Sem avanço quando não houve execução faturável ou revise os itens e as glosas."
    )]
    NonPayable,
    #[error("A memória não concilia com a posição definitiva anterior. Confira a sequência.")]
    InconsistentPosition,
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

pub fn totals(
    position: &MeasurementResult,
    adjustment: Money,
    preceding: Option<FinalTotals>,
) -> Result<FinalTotals, FinalizationError> {
    let zero = Money::new(ExactDecimal::ZERO).expect("zero");
    let previous_base = position
        .accumulated
        .value()
        .checked_sub(position.total.value())?;
    let previous_accumulated = preceding.map_or(zero, |last| last.accumulated);
    if previous_base < ExactDecimal::ZERO
        || position.remaining.value() < ExactDecimal::ZERO
        || preceding.is_some_and(|last| last.accumulated.value() < ExactDecimal::ZERO)
    {
        return Err(FinalizationError::InconsistentPosition);
    }
    let period = Money::new(position.total.value().checked_add(adjustment.value())?)?;
    if position.total.value() <= ExactDecimal::ZERO || period.value() <= ExactDecimal::ZERO {
        return Err(FinalizationError::NonPayable);
    }
    let accumulated = Money::new(previous_accumulated.value().checked_add(period.value())?)?;
    Ok(FinalTotals {
        base: position.total,
        adjustment,
        period,
        previous_accumulated,
        accumulated,
        remaining: position.remaining,
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinancialDecision {
    #[default]
    Pending,
    Approved,
    Rejected,
}

impl FinancialDecision {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Aguardando aprovação financeira",
            Self::Approved => "Aprovada",
            Self::Rejected => "Rejeitada",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseStatus {
    NotReleased,
    AwaitingReception,
    Released,
}

impl ReleaseStatus {
    pub const fn for_measurement(purpose: MeasurementPurpose, decision: FinancialDecision) -> Self {
        match (purpose, decision) {
            (MeasurementPurpose::Partial, FinancialDecision::Approved) => Self::Released,
            (
                MeasurementPurpose::Final,
                FinancialDecision::Pending | FinancialDecision::Approved,
            ) => Self::AwaitingReception,
            _ => Self::NotReleased,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::NotReleased => "Sem parcela liberada",
            Self::AwaitingReception => "Aguardando recebimento provisório",
            Self::Released => "Parcela liberada, não paga",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measurement_calculation::MeasurementReference;

    fn money(raw: &str) -> Money {
        raw.parse().unwrap()
    }

    fn position(period: &str, accumulated: &str, remaining: &str) -> MeasurementResult {
        let tenant = "e97bcf29-8e77-4734-9cc4-a7072252f411".parse().unwrap();
        let id = "56d758bd-923c-4f12-a5e8-9d23fa0e39ba".parse().unwrap();
        MeasurementResult {
            policy: Default::default(),
            reference: MeasurementReference {
                tenant_id: tenant,
                contract_id: id,
                work_id: id,
                contract_version: 3,
                global_plan_version: None,
                budget_approval_id: id,
                budget_revision: 4,
            },
            instruments: vec![],
            lines: vec![],
            groups: vec![],
            total: money(period),
            accumulated: money(accumulated),
            remaining: money(remaining),
        }
    }

    #[test]
    fn accumulation_keeps_each_period_and_the_signed_adjustment() {
        let first = totals(&position("200", "200", "800"), money("10"), None).unwrap();
        let second = totals(&position("150", "350", "650"), money("-1.01"), Some(first)).unwrap();
        assert_eq!(first.period, money("210"));
        assert_eq!(second.period, money("148.99"));
        assert_eq!(second.accumulated, money("358.99"));
        assert_eq!(second.remaining, money("650"));
    }

    #[test]
    fn zero_never_creates_a_financial_amount_and_final_never_releases_here() {
        assert_eq!(
            totals(&position("0", "0", "100"), money("0"), None),
            Err(FinalizationError::NonPayable),
        );
        assert_eq!(
            totals(&position("10", "10", "90"), money("-10"), None),
            Err(FinalizationError::NonPayable),
        );
        assert_eq!(
            ReleaseStatus::for_measurement(MeasurementPurpose::Final, FinancialDecision::Approved),
            ReleaseStatus::AwaitingReception,
        );
        assert_eq!(
            ReleaseStatus::for_measurement(
                MeasurementPurpose::Partial,
                FinancialDecision::Approved
            ),
            ReleaseStatus::Released,
        );
    }
}
