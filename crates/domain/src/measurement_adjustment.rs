//! RJ-01/03/05 e MED07. Reajuste não determina liberação de medição ou pagamento.
use crate::{
    CivilDate, EntityId,
    calendar::civil_months_after,
    contracts::AdjustmentMode,
    decimal::{
        AllocationWeight, CalculationPolicy, DecimalError, ExactDecimal, Factor, IndexValue, Money,
        adjustment, allocate_money,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum AdjustmentError {
    #[error("Confira a série, a data-base, a data de referência e a periodicidade assinadas.")]
    Terms,
    #[error("A competência deve identificar o mês da série.")]
    Competence,
    #[error("Informe valores não negativos e confira o total apurado na medição.")]
    Base,
    #[error(
        "Informe porções datadas e documentadas. A soma deve ser igual ao valor do item no período."
    )]
    Allocation,
    #[error("Confira as datas. O ciclo de reajuste ultrapassa o calendário admitido.")]
    Dates,
    #[error(
        "O valor provisório só pode gerar complemento para os mesmos serviços, bases e competências."
    )]
    ComplementReference,
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexTerms {
    pub source: String,
    pub price_base_on: CivilDate,
    pub reference_on: CivilDate,
    pub interval_months: u16,
    pub allow_negative: bool,
}

impl IndexTerms {
    pub fn validate(&self) -> Result<(), AdjustmentError> {
        if self.interval_months == 0 || !valid_source(&self.source) {
            return Err(AdjustmentError::Terms);
        }
        Ok(())
    }
}

pub fn valid_source(value: &str) -> bool {
    (1..=180).contains(&value.chars().count())
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

pub fn competence(day: CivilDate) -> CivilDate {
    format!("{}-01", &day.to_string()[..7])
        .parse()
        .expect("primeiro dia do mês de uma data civil")
}

fn month_number(day: CivilDate) -> u32 {
    let text = day.to_string();
    let year = text[..4].parse::<u32>().expect("ano canônico");
    let month = text[5..7].parse::<u32>().expect("mês canônico");
    year * 12 + month
}

/// Cada aniversário conta da data de referência original. A data-base
/// econômica escolhe I0 e jamais se torna automaticamente a âncora do ciclo.
fn cycle_start(terms: &IndexTerms, day: CivilDate) -> Result<Option<CivilDate>, AdjustmentError> {
    terms.validate()?;
    if day < terms.reference_on {
        return Ok(None);
    }
    let width = u32::from(terms.interval_months);
    let mut periods = (month_number(day) - month_number(terms.reference_on)) / width;
    let start = civil_months_after(terms.reference_on, periods * width)
        .map_err(|_| AdjustmentError::Dates)?;
    if day < start {
        periods = periods.saturating_sub(1);
    }
    (periods != 0)
        .then(|| {
            civil_months_after(terms.reference_on, periods * width)
                .map_err(|_| AdjustmentError::Dates)
        })
        .transpose()
}

pub fn zero() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero válido")
}

pub fn add(a: Money, b: Money) -> Result<Money, AdjustmentError> {
    Ok(Money::new(a.value().checked_add(b.value())?)?)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexQuality {
    Provisional,
    Published,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentDocument {
    pub id: EntityId,
    pub version: i64,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationInput {
    pub source: String,
    pub competence: CivilDate,
    pub value: IndexValue,
    pub quality: IndexQuality,
    pub published_on: CivilDate,
}

impl ObservationInput {
    pub fn validate(&self) -> Result<(), AdjustmentError> {
        if !valid_source(&self.source) {
            return Err(AdjustmentError::Terms);
        }
        if competence(self.competence) != self.competence || self.published_on < self.competence {
            return Err(AdjustmentError::Competence);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub value: ObservationInput,
    pub revision: i64,
    pub document: AdjustmentDocument,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatedBase {
    pub performed_on: CivilDate,
    pub base: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationEvidence {
    pub parts: Vec<DatedBase>,
    pub document: AdjustmentDocument,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentBase {
    pub id: String,
    pub label: String,
    pub service_id: Option<String>,
    pub terms: IndexTerms,
    pub base: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentWindow {
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub measurement_version: i64,
    pub review_version: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentPortion {
    pub id: String,
    pub label: String,
    pub base: Money,
    pub performed_on: Option<CivilDate>,
    pub evidence: Option<AdjustmentDocument>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentSegment {
    pub service_id: Option<String>,
    pub terms: IndexTerms,
    /// None indica que as execuções deste trecho antecedem a primeira carência.
    pub cycle_starts_on: Option<CivilDate>,
    pub index_base_on: CivilDate,
    pub index_current_on: Option<CivilDate>,
    pub basis: Vec<AdjustmentPortion>,
    pub base: Money,
    pub index_base: Option<Observation>,
    pub index_current: Option<Observation>,
    pub factor: Option<Factor>,
    pub amount: Option<Money>,
    pub decrease_ignored: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentApproval {
    pub proposed_version: i64,
    pub approved_version: i64,
    pub proposed_by: EntityId,
    pub approved_by: EntityId,
    pub grant: EntityId,
    pub document: AdjustmentDocument,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdjustmentStatus {
    NotApplicable,
    Pending,
    Provisional,
    Definitive,
    Manual,
}

impl AdjustmentStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotApplicable => "Sem reajuste aplicável",
            Self::Pending => "Reajuste pendente",
            Self::Provisional => "Cálculo provisório",
            Self::Definitive => "Índices publicados",
            Self::Manual => "Valor informado com aprovação",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentCalculation {
    pub policy: CalculationPolicy,
    pub mode: Option<AdjustmentMode>,
    pub window: AdjustmentWindow,
    pub status: AdjustmentStatus,
    pub lines: Vec<AdjustmentSegment>,
    pub awaiting_allocations: Vec<AdjustmentBase>,
    /// Soma dos trechos calculáveis. Em estado pendente não é um valor definitivo.
    pub amount: Money,
    pub approval: Option<AdjustmentApproval>,
    /// Reversões de reajuste já reconhecido, pela memória da origem. Não usam
    /// o índice atual e já integram `amount`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reversals: Vec<AdjustmentReversal>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdjustmentReversal {
    pub lot: EntityId,
    pub line: String,
    pub origin: EntityId,
    pub origin_version: i64,
    pub factor: Option<Factor>,
    pub service: Money,
    pub amount: Money,
}

impl AdjustmentCalculation {
    pub fn with_reversals(
        mut self,
        reversals: Vec<AdjustmentReversal>,
    ) -> Result<Self, AdjustmentError> {
        for entry in &reversals {
            self.amount = add(self.amount, entry.amount)?;
        }
        self.reversals.extend(reversals);
        Ok(self)
    }

    /// Reajuste próprio do período, sem as reversões de períodos anteriores.
    pub fn period_amount(&self) -> Result<Money, AdjustmentError> {
        self.reversals.iter().try_fold(self.amount, |sum, r| {
            Ok(Money::new(sum.value().checked_sub(r.amount.value())?)?)
        })
    }

    /// Parcela do reajuste atribuída a cada linha medida. A soma preserva os
    /// centavos do valor reconhecido.
    pub fn amount_by_line(&self) -> Result<BTreeMap<String, LineAdjustment>, AdjustmentError> {
        let mut result = BTreeMap::<String, LineAdjustment>::new();
        let mut distribute = |amount: Money,
                              basis: Vec<&AdjustmentPortion>,
                              factor: Option<Factor>|
         -> Result<(), AdjustmentError> {
            let negative = amount.value().is_negative();
            let gross = if negative {
                Money::new(ExactDecimal::ZERO.checked_sub(amount.value())?)?
            } else {
                amount
            };
            if gross.value().is_zero() {
                return Ok(());
            }
            let weights = basis
                .iter()
                .enumerate()
                .map(|(i, part)| AllocationWeight {
                    id: i.to_string(),
                    position: i as u32,
                    weight: part.base.value(),
                })
                .collect::<Vec<_>>();
            for (part, share) in basis.iter().zip(allocate_money(gross, &weights)?.parts) {
                let line = part.id.split(":ajuste:").next().unwrap_or(&part.id);
                let entry = result.entry(line.to_owned()).or_insert(LineAdjustment {
                    amount: zero(),
                    factor,
                });
                let share = if negative {
                    ExactDecimal::ZERO.checked_sub(share.value)?
                } else {
                    share.value
                };
                entry.amount = add(entry.amount, Money::new(share)?)?;
                if entry.factor != factor {
                    entry.factor = None;
                }
            }
            Ok(())
        };
        if self.status == AdjustmentStatus::Manual {
            distribute(
                self.period_amount()?,
                self.lines
                    .iter()
                    .filter(|l| l.cycle_starts_on.is_some())
                    .flat_map(|l| l.basis.iter())
                    .collect(),
                None,
            )?;
        } else {
            for segment in &self.lines {
                if let Some(amount) = segment.amount {
                    distribute(amount, segment.basis.iter().collect(), segment.factor)?;
                }
            }
        }
        for reversal in &self.reversals {
            let entry = result
                .entry(reversal.line.clone())
                .or_insert(LineAdjustment {
                    amount: zero(),
                    factor: None,
                });
            entry.amount = add(entry.amount, reversal.amount)?;
        }
        Ok(result)
    }

    pub fn not_applicable(window: AdjustmentWindow) -> Self {
        Self {
            policy: CalculationPolicy::default(),
            mode: None,
            window,
            status: AdjustmentStatus::NotApplicable,
            lines: vec![],
            awaiting_allocations: vec![],
            amount: zero(),
            approval: None,
            reversals: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineAdjustment {
    pub amount: Money,
    pub factor: Option<Factor>,
}

pub type Series = BTreeMap<(String, CivilDate), Observation>;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct SegmentKey {
    service_id: Option<String>,
    terms: IndexTerms,
    cycle: Option<CivilDate>,
}

fn add_portion(
    segments: &mut BTreeMap<SegmentKey, Vec<AdjustmentPortion>>,
    line: &AdjustmentBase,
    cycle: Option<CivilDate>,
    base: Money,
    evidence: Option<(CivilDate, AdjustmentDocument)>,
) {
    let (performed_on, evidence) =
        evidence.map_or((None, None), |(day, proof)| (Some(day), Some(proof)));
    segments
        .entry(SegmentKey {
            service_id: line.service_id.clone(),
            terms: line.terms.clone(),
            cycle,
        })
        .or_default()
        .push(AdjustmentPortion {
            id: line.id.clone(),
            label: line.label.clone(),
            base,
            performed_on,
            evidence,
        });
}

pub fn validate_allocation(
    window: &AdjustmentWindow,
    line: &AdjustmentBase,
    parts: &[DatedBase],
) -> Result<(), AdjustmentError> {
    let mut dates = BTreeSet::new();
    if parts.is_empty()
        || parts.len() > 128
        || parts.iter().any(|p| {
            p.performed_on < window.starts_on
                || p.performed_on > window.ends_on
                || p.base.value() <= ExactDecimal::ZERO
                || !dates.insert(p.performed_on)
        })
        || parts.iter().try_fold(zero(), |sum, p| add(sum, p.base))? != line.base
    {
        return Err(AdjustmentError::Allocation);
    }
    Ok(())
}

/// A porção sem data individual só é admissível se todas as suas datas
/// possíveis pertencem ao mesmo ciclo. Não é criado rateio pelo número de dias.
pub fn calculate(
    mode: AdjustmentMode,
    window: AdjustmentWindow,
    bases: &[AdjustmentBase],
    indexed: &Series,
    allocations: &BTreeMap<String, AllocationEvidence>,
) -> Result<AdjustmentCalculation, AdjustmentError> {
    if window.starts_on > window.ends_on {
        return Err(AdjustmentError::Dates);
    }
    if mode == AdjustmentMode::PerWork
        && let Some(first) = bases.first()
        && bases
            .iter()
            .any(|line| line.terms.source != first.terms.source)
    {
        return Err(AdjustmentError::Terms);
    }
    let mut ids = BTreeSet::new();
    let mut result = AdjustmentCalculation::not_applicable(window);
    result.mode = Some(mode);
    result.status = AdjustmentStatus::Definitive;
    let mut segments = BTreeMap::new();
    for line in bases {
        if !ids.insert(line.id.as_str())
            || (mode == AdjustmentMode::PerService) != line.service_id.is_some()
            || line.base.value().is_negative()
        {
            return Err(AdjustmentError::Base);
        }
        if line.base.value().is_zero() {
            continue;
        }
        let from = cycle_start(&line.terms, result.window.starts_on)?;
        let to = cycle_start(&line.terms, result.window.ends_on)?;
        if let Some(proof) = allocations.get(&line.id) {
            validate_allocation(&result.window, line, &proof.parts)?;
            for p in &proof.parts {
                add_portion(
                    &mut segments,
                    line,
                    cycle_start(&line.terms, p.performed_on)?,
                    p.base,
                    Some((p.performed_on, proof.document.clone())),
                );
            }
        } else if from == to {
            add_portion(&mut segments, line, from, line.base, None);
        } else {
            result.awaiting_allocations.push(line.clone());
            result.status = AdjustmentStatus::Pending;
        }
    }
    for (segment, basis) in segments {
        let base_on = competence(segment.terms.price_base_on);
        let current_on = segment.cycle.map(competence);
        let find = |m| indexed.get(&(segment.terms.source.clone(), m)).cloned();
        let base = basis
            .iter()
            .try_fold(zero(), |sum, part| add(sum, part.base))?;
        let mut row = AdjustmentSegment {
            index_base_on: base_on,
            index_current_on: current_on,
            cycle_starts_on: segment.cycle,
            service_id: segment.service_id,
            terms: segment.terms.clone(),
            index_base: None,
            index_current: None,
            basis,
            base,
            factor: None,
            amount: Some(zero()),
            decrease_ignored: false,
        };
        if let Some(m) = current_on {
            row.index_base = find(base_on);
            row.index_current = find(m);
            if let (Some(i0), Some(i1)) = (&row.index_base, &row.index_current) {
                let calc = adjustment(base, i0.value.value, i1.value.value)?;
                row.factor = Some(calc.factor);
                row.decrease_ignored =
                    calc.factor.value() < ExactDecimal::ONE && !segment.terms.allow_negative;
                if !row.decrease_ignored {
                    row.amount = Some(calc.amount);
                    result.amount = add(result.amount, calc.amount)?;
                }
                if result.status == AdjustmentStatus::Definitive
                    && [i0.value.quality, i1.value.quality].contains(&IndexQuality::Provisional)
                {
                    result.status = AdjustmentStatus::Provisional;
                }
            } else {
                row.amount = None;
                result.status = AdjustmentStatus::Pending;
            }
        }
        result.lines.push(row);
    }
    Ok(result)
}

/// Diferença entre o total definitivo da mesma competência e tudo o que já
/// foi reconhecido, inclusive complementos e correções anteriores.
pub fn correction(
    recognition: &AdjustmentCalculation,
    revised: &AdjustmentCalculation,
    already_recognized: Money,
) -> Result<Money, AdjustmentError> {
    if recognition.status == AdjustmentStatus::NotApplicable
        || revised.status != AdjustmentStatus::Definitive
        || !same_reference(recognition, revised)
    {
        return Err(AdjustmentError::ComplementReference);
    }
    Ok(Money::new(
        revised
            .amount
            .value()
            .checked_sub(already_recognized.value())?,
    )?)
}

fn same_reference(a: &AdjustmentCalculation, b: &AdjustmentCalculation) -> bool {
    a.mode == b.mode
        && a.window == b.window
        && a.lines.len() == b.lines.len()
        && a.lines.iter().zip(&b.lines).all(|(a, b)| {
            a.service_id == b.service_id
                && a.terms == b.terms
                && a.cycle_starts_on == b.cycle_starts_on
                && a.index_current_on == b.index_current_on
                && a.base == b.base
                && a.basis == b.basis
        })
}

pub fn complement(
    recognition: &AdjustmentCalculation,
    definitive: &AdjustmentCalculation,
    already_recognized: Money,
) -> Result<Money, AdjustmentError> {
    if !matches!(
        recognition.status,
        AdjustmentStatus::Provisional | AdjustmentStatus::Manual
    ) || definitive.status != AdjustmentStatus::Definitive
        || recognition.mode != definitive.mode
        || recognition.window != definitive.window
        || recognition.lines.len() != definitive.lines.len()
        || recognition
            .lines
            .iter()
            .zip(&definitive.lines)
            .any(|(a, b)| {
                a.service_id != b.service_id
                    || a.terms != b.terms
                    || a.cycle_starts_on != b.cycle_starts_on
                    || a.index_current_on != b.index_current_on
                    || a.base != b.base
                    || a.basis != b.basis
            })
    {
        return Err(AdjustmentError::ComplementReference);
    }
    Ok(Money::new(
        definitive
            .amount
            .value()
            .checked_sub(already_recognized.value())?,
    )?)
}
