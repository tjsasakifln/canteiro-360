//! MED01, MED02, MED03 e MED06. Capa, competência e sequência privadas.
//! O dia civil em que termina o período identifica a competência. Nenhum
//! estado desta etapa autoriza faturamento ou pagamento.
use crate::{
    CivilDate, EntityId,
    decimal::{ExactDecimal, Percent, Quantity},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Competence(CivilDate);

impl Competence {
    pub fn for_day(day: CivilDate) -> Self {
        Self(
            CivilDate::from_naive_date(day.as_naive_date().replace_day(1).expect("valid month"))
                .expect("year already validated"),
        )
    }

    pub const fn first_day(self) -> CivilDate {
        self.0
    }
}

impl fmt::Display for Competence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let day = self.0.as_naive_date();
        write!(f, "{:04}-{:02}", day.year(), day.month() as u8)
    }
}

impl From<Competence> for String {
    fn from(value: Competence) -> Self {
        value.to_string()
    }
}

impl TryFrom<String> for Competence {
    type Error = HeaderError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl FromStr for Competence {
    type Err = HeaderError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() != 7 {
            return Err(HeaderError::Competence);
        }
        format!("{value}-01")
            .parse::<CivilDate>()
            .map(Self)
            .map_err(|_| HeaderError::Competence)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementKind {
    Financial,
    NoProgress,
}

impl MeasurementKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Financial => "Medição financeira",
            Self::NoProgress => "Sem avanço",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Financial => "financial",
            Self::NoProgress => "no_progress",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementState {
    Draft,
    NoProgress,
    Definitive,
    Superseded,
}

impl MeasurementState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::NoProgress => "no_progress",
            Self::Definitive => "definitive",
            Self::Superseded => "superseded",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Rascunho",
            Self::NoProgress => "Registro sem avanço",
            Self::Definitive => "Cálculo definitivo",
            Self::Superseded => "Rascunho retirado da sequência",
        }
    }

    pub fn from_storage(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            "no_progress" => Some(Self::NoProgress),
            "definitive" => Some(Self::Definitive),
            "superseded" => Some(Self::Superseded),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementPurpose {
    Partial,
    Final,
}
impl MeasurementPurpose {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Partial => "Parcial",
            Self::Final => "Final",
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Partial => "partial",
            Self::Final => "final",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionRhythm {
    Regular,
    Slow,
    Accelerated,
    Paused,
}
impl ExecutionRhythm {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Regular => "Regular",
            Self::Slow => "Lento",
            Self::Accelerated => "Acelerado",
            Self::Paused => "Paralisado",
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Slow => "slow",
            Self::Accelerated => "accelerated",
            Self::Paused => "paused",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleStatus {
    OnSchedule,
    Behind,
    Ahead,
}
impl ScheduleStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnSchedule => "on_schedule",
            Self::Behind => "behind",
            Self::Ahead => "ahead",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::OnSchedule => "No prazo",
            Self::Behind => "Atrasado",
            Self::Ahead => "Adiantado",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiaryEvidence {
    pub diary_id: EntityId,
    pub version: i64,
}

pub const MAX_EVIDENCE: usize = 40;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeaderInput {
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub competence: Competence,
    pub kind: MeasurementKind,
    pub purpose: MeasurementPurpose,
    pub rhythm: Option<ExecutionRhythm>,
    pub schedule_status: Option<ScheduleStatus>,
    /// Observação declarada, não um percentual financeiro nem prova de execução.
    pub physical_percent: Option<Percent>,
    pub explanation: String,
    pub evidence: Vec<DiaryEvidence>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum HeaderError {
    #[error("A data final da medição precisa ser igual ou posterior à inicial.")]
    Period,
    #[error("Informe a competência (ano e mês) correspondente ao fim do período.")]
    Competence,
    #[error("O registro sem avanço precisa ficar dentro de uma competência.")]
    ZeroMonth,
    #[error("Sem avanço é um registro mensal, sem etapa final, percentual novo ou valor a cobrar.")]
    ZeroFields,
    #[error("Informe o ritmo da obra e a situação do cronograma na medição financeira.")]
    FinancialFields,
    #[error("Informe o motivo do atraso ou da ausência de avanço.")]
    ExplanationRequired,
    #[error("Use até 2.000 caracteres na justificativa, sem controles de texto invisíveis.")]
    Explanation,
    #[error("O percentual físico precisa estar entre zero e cem.")]
    PhysicalRange,
    #[error(
        "Um percentual físico menor exige ampliação formal da base sem redução do executado, ou correção própria."
    )]
    PhysicalDecrease,
    #[error("Selecione até 40 versões distintas e confirmadas do diário.")]
    Evidence,
    #[error(
        "A sequência já contém um rascunho anterior. Conclua ou retire o rascunho antes de abrir outro período."
    )]
    DraftExists,
    #[error(
        "O período se sobrepõe ou fica antes da última medição válida. Confira as datas informadas."
    )]
    Chronology,
    #[error("Já existe um registro sem avanço desta competência na obra e no contrato.")]
    ZeroDuplicate,
    #[error("A sequência já tem uma medição final definitiva.")]
    AlreadyFinal,
    #[error(
        "A medição tem sucessora e não pode ser reaberta. Use a correção vinculada na última competência."
    )]
    HasSuccessor,
    #[error("A medição tem efeitos vinculados e não pode ser reaberta.")]
    HasDependent,
}

impl HeaderInput {
    pub fn validate(mut self) -> Result<Self, HeaderError> {
        if self.ends_on < self.starts_on {
            return Err(HeaderError::Period);
        }
        if self.competence != Competence::for_day(self.ends_on) {
            return Err(HeaderError::Competence);
        }
        self.explanation = self.explanation.trim().to_owned();
        if self.explanation.chars().count() > 2_000
            || self.explanation.chars().any(|c| {
                (c.is_control() && c != '\n')
                    || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
            })
        {
            return Err(HeaderError::Explanation);
        }
        match self.kind {
            MeasurementKind::NoProgress => {
                if self.competence != Competence::for_day(self.starts_on) {
                    return Err(HeaderError::ZeroMonth);
                }
                if self.purpose != MeasurementPurpose::Partial
                    || self.physical_percent.is_some()
                    || self.rhythm.is_some()
                    || self.schedule_status.is_some()
                {
                    return Err(HeaderError::ZeroFields);
                }
            }
            MeasurementKind::Financial => {
                if self.rhythm.is_none() || self.schedule_status.is_none() {
                    return Err(HeaderError::FinancialFields);
                }
                if self.rhythm == Some(ExecutionRhythm::Paused) {
                    return Err(HeaderError::FinancialFields);
                }
            }
        }
        if (self.kind == MeasurementKind::NoProgress
            || self.schedule_status == Some(ScheduleStatus::Behind))
            && self.explanation.chars().count() < 2
        {
            return Err(HeaderError::ExplanationRequired);
        }
        if let Some(value) = self.physical_percent
            && (value.value().is_negative()
                || value.value() > "100".parse::<ExactDecimal>().unwrap())
        {
            return Err(HeaderError::PhysicalRange);
        }
        let mut unique = BTreeSet::new();
        if self.evidence.len() > MAX_EVIDENCE
            || self
                .evidence
                .iter()
                .any(|e| e.version <= 0 || !unique.insert(e.diary_id))
        {
            return Err(HeaderError::Evidence);
        }
        self.evidence.sort();
        Ok(self)
    }
}

#[derive(Clone, Copy)]
pub struct PreviousPeriod {
    pub ends_on: CivilDate,
    pub state: MeasurementState,
    pub purpose: MeasurementPurpose,
}

pub fn validate_new_period(
    header: &HeaderInput,
    predecessor: Option<PreviousPeriod>,
    has_zero_for_month: bool,
) -> Result<(), HeaderError> {
    if let Some(predecessor) = predecessor {
        match predecessor.state {
            MeasurementState::Draft => return Err(HeaderError::DraftExists),
            MeasurementState::Definitive if predecessor.purpose == MeasurementPurpose::Final => {
                return Err(HeaderError::AlreadyFinal);
            }
            _ => {}
        }
        if header.starts_on <= predecessor.ends_on {
            return Err(HeaderError::Chronology);
        }
    }
    if header.kind == MeasurementKind::NoProgress && has_zero_for_month {
        return Err(HeaderError::ZeroDuplicate);
    }
    Ok(())
}

/// Chamador carrega a referência do instrumento formal, nunca de entrada da interface.
/// Até a #40, o serviço sempre usa a mesma base de escopo da ordem de início.
pub fn validate_physical_progress(
    previous: Option<Percent>,
    reported: Option<Percent>,
    approved_scope_increase: Option<ScopeIncrease>,
) -> Result<(), HeaderError> {
    if let Some((before, after)) = previous.zip(reported)
        && after < before
        && !approved_scope_increase.is_some_and(|change| {
            change.new_scope > change.old_scope
                && change.new_executed >= change.old_executed
                && change.to_version > change.from_version
                && ratio_matches(change.old_executed, change.old_scope, before)
                && ratio_matches(change.new_executed, change.new_scope, after)
        })
    {
        return Err(HeaderError::PhysicalDecrease);
    }
    Ok(())
}

/// Evidência construída pelo serviço que incorpora o instrumento, não pelo usuário.
#[derive(Clone, Copy)]
pub struct ScopeIncrease {
    pub from_version: i64,
    pub to_version: i64,
    pub old_scope: Quantity,
    pub new_scope: Quantity,
    pub old_executed: Quantity,
    pub new_executed: Quantity,
}

fn ratio_matches(executed: Quantity, scope: Quantity, percent: Percent) -> bool {
    let hundred = "100".parse().expect("exact integer");
    !scope.value().is_zero()
        && executed <= scope
        && executed
            .value()
            .checked_mul(hundred)
            .ok()
            .zip(percent.value().checked_mul(scope.value()).ok())
            .is_some_and(|(a, b)| a == b)
}

/// O cálculo definitivo e sua reabertura pública pertencem à #36. O
/// predicado de segurança se aplica dentro da transação que bloqueia a cadeia.
pub fn require_reopenable(
    has_active_successor: bool,
    has_dependent: bool,
) -> Result<(), HeaderError> {
    if has_active_successor {
        Err(HeaderError::HasSuccessor)
    } else if has_dependent {
        Err(HeaderError::HasDependent)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
