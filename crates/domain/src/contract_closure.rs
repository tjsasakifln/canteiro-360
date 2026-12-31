//! EN-01 e RC-04. Encerrar interrompe novas obrigações e conserva o que já
//! existe. Nenhuma fórmula de multa, indenização ou acerto é aplicada.
use crate::{CivilDate, decimal::Money, measurement_review::VerifiedDocument};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosureKind {
    Termination,
    Expiry,
    Cancellation,
    Reinstatement,
}

impl ClosureKind {
    pub const ALL: [Self; 4] = [
        Self::Termination,
        Self::Expiry,
        Self::Cancellation,
        Self::Reinstatement,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Termination => "termination",
            Self::Expiry => "expiry",
            Self::Cancellation => "cancellation",
            Self::Reinstatement => "reinstatement",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Termination => "Rescisão",
            Self::Expiry => "Vencimento sem conclusão",
            Self::Cancellation => "Cancelamento do rascunho",
            Self::Reinstatement => "Restabelecimento do contrato",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminationForm {
    Mutual,
    Unilateral,
    Judicial,
}

impl TerminationForm {
    pub const ALL: [Self; 3] = [Self::Mutual, Self::Unilateral, Self::Judicial];
    pub const fn key(self) -> &'static str {
        match self {
            Self::Mutual => "mutual",
            Self::Unilateral => "unilateral",
            Self::Judicial => "judicial",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mutual => "Acordo entre as partes",
            Self::Unilateral => "Decisão de uma das partes",
            Self::Judicial => "Decisão judicial ou arbitral",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == value)
    }
}

/// Posição do contrato que define quais atos cabem agora.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClosureSituation {
    pub formalized: bool,
    pub starts_on: Option<CivilDate>,
    pub valid_until: CivilDate,
    /// Fim da última medição vigente ou data do último diário.
    pub last_activity: Option<CivilDate>,
    pub completed: bool,
    /// Data do encerramento vigente.
    pub closed_on: Option<CivilDate>,
    pub today: CivilDate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ClosureError {
    #[error("Este contrato já foi encerrado. Confira o ato vigente.")]
    AlreadyClosed,
    #[error("Só um contrato encerrado pode ser restabelecido.")]
    NotClosed,
    #[error("Este contrato foi formalizado. Registre a rescisão, com o documento assinado.")]
    Formalized,
    #[error(
        "Este contrato ainda é um rascunho. Use o cancelamento do rascunho em vez da rescisão."
    )]
    Draft,
    #[error("A execução já foi concluída. Siga para o recebimento da obra.")]
    Completed,
    #[error("Informe a forma da rescisão.")]
    Form,
    #[error("Anexe o documento assinado que sustenta este ato.")]
    Document,
    #[error("A data não pode estar no futuro nem anteceder o início da execução.")]
    Date,
    #[error(
        "Há medição ou diário depois desta data. O encerramento não pode anteceder a execução registrada."
    )]
    ActivityAfter,
    #[error(
        "A vigência ainda não terminou, ou a data informada não é o último dia dela. Confira os aditivos."
    )]
    NotExpired,
}

impl ClosureSituation {
    pub fn available(&self) -> Vec<ClosureKind> {
        if self.closed_on.is_some() {
            return vec![ClosureKind::Reinstatement];
        }
        if !self.formalized {
            return vec![ClosureKind::Cancellation];
        }
        if self.completed {
            return vec![];
        }
        let mut out = vec![ClosureKind::Termination];
        if self.today > self.valid_until {
            out.push(ClosureKind::Expiry);
        }
        out
    }

    pub fn check(
        &self,
        kind: ClosureKind,
        form: Option<TerminationForm>,
        on: CivilDate,
        documented: bool,
    ) -> Result<(), ClosureError> {
        if kind == ClosureKind::Reinstatement {
            let closed = self.closed_on.ok_or(ClosureError::NotClosed)?;
            if on < closed || on > self.today {
                return Err(ClosureError::Date);
            }
        } else {
            if self.closed_on.is_some() {
                return Err(ClosureError::AlreadyClosed);
            }
            match (kind, self.formalized) {
                (ClosureKind::Cancellation, true) => return Err(ClosureError::Formalized),
                (ClosureKind::Termination | ClosureKind::Expiry, false) => {
                    return Err(ClosureError::Draft);
                }
                _ => {}
            }
            if self.completed {
                return Err(ClosureError::Completed);
            }
            if on > self.today || self.starts_on.is_some_and(|start| on < start) {
                return Err(ClosureError::Date);
            }
            if kind == ClosureKind::Expiry
                && (self.today <= self.valid_until || on != self.valid_until)
            {
                return Err(ClosureError::NotExpired);
            }
            if self.last_activity.is_some_and(|last| last > on) {
                return Err(ClosureError::ActivityAfter);
            }
        }
        if (kind == ClosureKind::Termination) != form.is_some() {
            return Err(ClosureError::Form);
        }
        if kind != ClosureKind::Cancellation && !documented {
            return Err(ClosureError::Document);
        }
        Ok(())
    }
}

/// Retrato no dia do ato. Cada saldo segue conciliável em seu próprio registro.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClosureBalances {
    pub contracted: Money,
    pub measured: Money,
    pub unexecuted: Money,
    pub to_invoice: Money,
    pub open_titles: Money,
    pub retained: Money,
    pub advances: Money,
    pub credits: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClosureRecord {
    pub form: Option<TerminationForm>,
    pub document: Option<VerifiedDocument>,
    pub balances: ClosureBalances,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(value: &str) -> CivilDate {
        value.parse().unwrap()
    }
    fn running() -> ClosureSituation {
        ClosureSituation {
            formalized: true,
            starts_on: Some(day("2030-01-10")),
            valid_until: day("2030-06-30"),
            last_activity: Some(day("2030-02-28")),
            completed: false,
            closed_on: None,
            today: day("2030-03-15"),
        }
    }
    const MUTUAL: Option<TerminationForm> = Some(TerminationForm::Mutual);

    #[test]
    fn a_running_contract_is_terminated_and_a_draft_is_cancelled() {
        let s = running();
        assert_eq!(s.available(), [ClosureKind::Termination]);
        s.check(ClosureKind::Termination, MUTUAL, day("2030-03-01"), true)
            .unwrap();
        assert_eq!(
            s.check(ClosureKind::Cancellation, None, day("2030-03-01"), true),
            Err(ClosureError::Formalized)
        );
        let draft = ClosureSituation {
            formalized: false,
            starts_on: None,
            last_activity: None,
            ..s
        };
        assert_eq!(draft.available(), [ClosureKind::Cancellation]);
        draft
            .check(ClosureKind::Cancellation, None, day("2030-03-01"), false)
            .unwrap();
        assert_eq!(
            draft.check(ClosureKind::Termination, MUTUAL, day("2030-03-01"), true),
            Err(ClosureError::Draft)
        );
    }

    #[test]
    fn termination_needs_form_document_and_a_date_after_the_recorded_work() {
        let s = running();
        let check = |form, on: &str, documented| {
            s.check(ClosureKind::Termination, form, day(on), documented)
        };
        assert_eq!(check(None, "2030-03-01", true), Err(ClosureError::Form));
        assert_eq!(
            check(MUTUAL, "2030-03-01", false),
            Err(ClosureError::Document)
        );
        assert_eq!(
            check(MUTUAL, "2030-02-27", true),
            Err(ClosureError::ActivityAfter)
        );
        assert_eq!(check(MUTUAL, "2030-03-16", true), Err(ClosureError::Date));
        assert_eq!(check(MUTUAL, "2030-01-09", true), Err(ClosureError::Date));
        let done = ClosureSituation {
            completed: true,
            ..s
        };
        assert!(done.available().is_empty());
        assert_eq!(
            done.check(ClosureKind::Termination, MUTUAL, day("2030-03-01"), true),
            Err(ClosureError::Completed)
        );
    }

    #[test]
    fn expiry_uses_the_last_valid_day_and_reinstatement_needs_a_closure() {
        let s = running();
        assert_eq!(
            s.check(ClosureKind::Expiry, None, day("2030-03-15"), true),
            Err(ClosureError::NotExpired)
        );
        let late = ClosureSituation {
            today: day("2030-07-02"),
            ..s
        };
        assert!(late.available().contains(&ClosureKind::Expiry));
        assert_eq!(
            late.check(ClosureKind::Expiry, None, day("2030-07-01"), true),
            Err(ClosureError::NotExpired)
        );
        late.check(ClosureKind::Expiry, None, day("2030-06-30"), true)
            .unwrap();
        let back = |s: ClosureSituation, on: &str| {
            s.check(ClosureKind::Reinstatement, None, day(on), true)
        };
        assert_eq!(back(late, "2030-07-01"), Err(ClosureError::NotClosed));
        let closed = ClosureSituation {
            closed_on: Some(day("2030-06-30")),
            ..late
        };
        assert_eq!(closed.available(), [ClosureKind::Reinstatement]);
        assert_eq!(back(closed, "2030-06-29"), Err(ClosureError::Date));
        back(closed, "2030-07-01").unwrap();
        assert_eq!(
            closed.check(ClosureKind::Termination, MUTUAL, day("2030-07-01"), true),
            Err(ClosureError::AlreadyClosed)
        );
    }
}
