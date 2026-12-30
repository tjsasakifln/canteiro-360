//! MF-03 e SUP01 a SUP06. Correção de execução já medida, por lote decidido
//! integralmente. Não se confunde com redução de escopo ainda não executado.
use crate::{
    CivilDate, EntityId,
    decimal::{DecimalError, ExactDecimal, Factor, Money},
    measurement_adjustment::{AdjustmentCalculation, AdjustmentError, AdjustmentReversal},
    measurement_calculation::{
        MeasurementBasis, MeasurementError, MeasurementMode, MeasurementResult, SuppressedPositions,
    },
    measurement_review::valid_text,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_ITEMS: usize = 200;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum SuppressionError {
    #[error(
        "Informe entre uma e 200 linhas já medidas, sem repetição, com novo acumulado menor que o reconhecido."
    )]
    Items,
    #[error("Justifique cada item suprimido.")]
    Reason,
    #[error("A linha compõe a base de uma incidência. Corrija a base e a incidência em conjunto.")]
    Incidence,
    #[error("O histórico definitivo não concilia com a posição desta linha.")]
    History,
    #[error(transparent)]
    Measurement(#[from] MeasurementError),
    #[error(transparent)]
    Adjustment(#[from] AdjustmentError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuppressionInput {
    pub line: String,
    pub accumulated: ExactDecimal,
    pub reason: String,
}

/// Medição definitiva da cadeia, da mais antiga para a mais recente.
pub struct RecognizedPeriod<'a> {
    pub measurement: EntityId,
    pub version: i64,
    pub sequence: i64,
    pub ends_on: CivilDate,
    pub position: &'a MeasurementResult,
    pub adjustment: &'a AdjustmentCalculation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginReversal {
    pub measurement: EntityId,
    pub version: i64,
    pub sequence: i64,
    pub ends_on: CivilDate,
    pub quantity: ExactDecimal,
    pub service: Money,
    pub adjustment: Money,
    pub factor: Option<Factor>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuppressionItem {
    pub line: String,
    pub label: String,
    pub mode: MeasurementMode,
    pub reason: String,
    pub before: ExactDecimal,
    pub after: ExactDecimal,
    /// Valores com sinal: negativos na supressão, positivos na anulação.
    pub service: Money,
    pub adjustment: Money,
    pub origins: Vec<OriginReversal>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuppressionLot {
    pub measurement: EntityId,
    pub sequence: i64,
    /// Lote anulado, quando este registro restabelece a execução suprimida.
    pub restores: Option<EntityId>,
    pub items: Vec<SuppressionItem>,
    pub service: Money,
    pub adjustment: Money,
}

fn zero() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero")
}
fn add(a: Money, b: Money) -> Result<Money, DecimalError> {
    Money::new(a.value().checked_add(b.value())?)
}
fn sub(a: Money, b: Money) -> Result<Money, DecimalError> {
    Money::new(a.value().checked_sub(b.value())?)
}
fn negative(a: Money) -> Result<Money, DecimalError> {
    sub(zero(), a)
}

/// Trecho da posição acumulada que nasceu em uma única medição.
#[derive(Clone)]
struct Interval {
    origin: usize,
    low: ExactDecimal,
    /// Topo original e topo ainda reconhecido.
    high: ExactDecimal,
    top: ExactDecimal,
    adjustment: Money,
    factor: Option<Factor>,
}

struct Memory<'a> {
    basis: &'a MeasurementBasis,
    line: &'a str,
}

impl Memory<'_> {
    fn service(&self, low: ExactDecimal, high: ExactDecimal) -> Result<Money, SuppressionError> {
        Ok(sub(
            self.basis.amount_at(self.line, high)?,
            self.basis.amount_at(self.line, low)?,
        )?)
    }

    /// Reajuste que permanece no trecho ao reduzir seu topo. A redução total
    /// devolve exatamente os centavos do reconhecimento original.
    fn kept(&self, entry: &Interval, top: ExactDecimal) -> Result<Money, SuppressionError> {
        let whole = self.service(entry.low, entry.high)?;
        if whole.value().is_zero() {
            return Ok(if top == entry.low {
                zero()
            } else {
                entry.adjustment
            });
        }
        let removed = self.service(top, entry.high)?;
        let reverted = entry
            .adjustment
            .value()
            .checked_mul(removed.value())?
            .divide_truncated(whole.value(), 2)?;
        Ok(Money::new(entry.adjustment.value().checked_sub(reverted)?)?)
    }

    fn reduce(
        &self,
        stack: &mut Vec<Interval>,
        target: ExactDecimal,
        chain: &[RecognizedPeriod<'_>],
    ) -> Result<Vec<OriginReversal>, SuppressionError> {
        let mut origins = Vec::new();
        while stack.last().is_some_and(|entry| entry.top > target) {
            let mut entry = stack.pop().ok_or(SuppressionError::History)?;
            let top = target.max(entry.low);
            let period = chain.get(entry.origin).ok_or(SuppressionError::History)?;
            origins.push(OriginReversal {
                measurement: period.measurement,
                version: period.version,
                sequence: period.sequence,
                ends_on: period.ends_on,
                quantity: entry.top.checked_sub(top)?,
                service: self.service(top, entry.top)?,
                adjustment: sub(self.kept(&entry, entry.top)?, self.kept(&entry, top)?)?,
                factor: entry.factor,
            });
            if top > entry.low {
                entry.top = top;
                stack.push(entry);
                break;
            }
        }
        Ok(origins)
    }

    fn history(&self, chain: &[RecognizedPeriod<'_>]) -> Result<Vec<Interval>, SuppressionError> {
        let mut stack: Vec<Interval> = Vec::new();
        for (origin, period) in chain.iter().enumerate() {
            let Some(row) = period.position.lines.iter().find(|l| l.id == self.line) else {
                continue;
            };
            let (from, to) = (
                row.previous.ok_or(SuppressionError::History)?,
                row.current.ok_or(SuppressionError::History)?,
            );
            if stack.last().map_or(ExactDecimal::ZERO, |entry| entry.top) != from {
                return Err(SuppressionError::History);
            }
            if to > from {
                let share = period.adjustment.amount_by_line()?.remove(self.line);
                stack.push(Interval {
                    origin,
                    low: from,
                    high: to,
                    top: to,
                    adjustment: share.map_or_else(zero, |s| s.amount),
                    factor: share.and_then(|s| s.factor),
                });
            } else if to < from {
                self.reduce(&mut stack, to, chain)?;
            }
        }
        Ok(stack)
    }
}

/// Prepara o lote sobre a última posição definitiva. As origens saem das mais
/// recentes para as mais antigas e conservam preço, competência e fator.
pub fn propose(
    basis: &MeasurementBasis,
    chain: &[RecognizedPeriod<'_>],
    measurement: EntityId,
    sequence: i64,
    inputs: &[SuppressionInput],
) -> Result<SuppressionLot, SuppressionError> {
    let last = chain.last().ok_or(SuppressionError::Items)?;
    let mut seen = BTreeSet::new();
    if inputs.is_empty() || inputs.len() > MAX_ITEMS {
        return Err(SuppressionError::Items);
    }
    let mut items = Vec::with_capacity(inputs.len());
    for input in inputs {
        if !valid_text(&input.reason, 2, 500) {
            return Err(SuppressionError::Reason);
        }
        let row = last
            .position
            .lines
            .iter()
            .find(|l| l.id == input.line)
            .ok_or(SuppressionError::Items)?;
        if row.mode == MeasurementMode::Incidence {
            return Err(SuppressionError::Incidence);
        }
        let before = row.current.ok_or(SuppressionError::History)?;
        if !seen.insert(input.line.as_str())
            || input.accumulated.is_negative()
            || input.accumulated.scale() > 6
            || input.accumulated >= before
        {
            return Err(SuppressionError::Items);
        }
        let memory = Memory {
            basis,
            line: &input.line,
        };
        let mut stack = memory.history(chain)?;
        let origins = memory.reduce(&mut stack, input.accumulated, chain)?;
        let service = origins
            .iter()
            .try_fold(zero(), |sum, o| add(sum, o.service))?;
        let adjustment = origins
            .iter()
            .try_fold(zero(), |sum, o| add(sum, o.adjustment))?;
        items.push(SuppressionItem {
            line: input.line.clone(),
            label: row.label.clone(),
            mode: row.mode,
            reason: input.reason.trim().to_owned(),
            before,
            after: input.accumulated,
            service: negative(service)?,
            adjustment: negative(adjustment)?,
            origins,
        });
    }
    finish(measurement, sequence, None, items)
}

fn finish(
    measurement: EntityId,
    sequence: i64,
    restores: Option<EntityId>,
    items: Vec<SuppressionItem>,
) -> Result<SuppressionLot, SuppressionError> {
    let service = items
        .iter()
        .try_fold(zero(), |sum, item| add(sum, item.service))?;
    let adjustment = items
        .iter()
        .try_fold(zero(), |sum, item| add(sum, item.adjustment))?;
    Ok(SuppressionLot {
        measurement,
        sequence,
        restores,
        items,
        service,
        adjustment,
    })
}

/// Anula um lote já consolidado em nova medição, com a mesma memória. Nenhum
/// índice novo é aplicado à execução restabelecida.
pub fn restore(
    basis: &MeasurementBasis,
    latest: &MeasurementResult,
    lot_id: EntityId,
    lot: &SuppressionLot,
    measurement: EntityId,
    sequence: i64,
    reason: &str,
) -> Result<SuppressionLot, SuppressionError> {
    if !valid_text(reason, 2, 500) {
        return Err(SuppressionError::Reason);
    }
    let items = lot
        .items
        .iter()
        .map(|item| {
            let row = latest
                .lines
                .iter()
                .find(|l| l.id == item.line)
                .ok_or(SuppressionError::History)?;
            let before = row.current.ok_or(SuppressionError::History)?;
            let after = before.checked_add(item.before.checked_sub(item.after)?)?;
            Ok(SuppressionItem {
                line: item.line.clone(),
                label: item.label.clone(),
                mode: item.mode,
                reason: reason.trim().to_owned(),
                before,
                after,
                service: sub(
                    basis.amount_at(&item.line, after)?,
                    basis.amount_at(&item.line, before)?,
                )?,
                adjustment: negative(item.adjustment)?,
                origins: item.origins.clone(),
            })
        })
        .collect::<Result<Vec<_>, SuppressionError>>()?;
    finish(measurement, sequence, Some(lot_id), items)
}

impl SuppressionLot {
    pub fn positions(&self) -> SuppressedPositions {
        self.items
            .iter()
            .map(|item| (item.line.clone(), item.after))
            .collect()
    }

    /// Valor bruto para alçada, sem compensar serviços e reajustes.
    pub fn authority_amount(&self) -> Result<Money, SuppressionError> {
        let absolute = |v: Money| {
            if v.value().is_negative() {
                negative(v)
            } else {
                Ok(v)
            }
        };
        Ok(add(absolute(self.service)?, absolute(self.adjustment)?)?)
    }

    pub fn reversals(&self, id: EntityId) -> Result<Vec<AdjustmentReversal>, SuppressionError> {
        let restoring = self.restores.is_some();
        self.items
            .iter()
            .flat_map(|item| item.origins.iter().map(move |origin| (item, origin)))
            .map(|(item, origin)| {
                let signed = |v: Money| if restoring { Ok(v) } else { negative(v) };
                Ok(AdjustmentReversal {
                    lot: id,
                    line: item.line.clone(),
                    origin: origin.measurement,
                    origin_version: origin.version,
                    factor: origin.factor,
                    service: signed(origin.service)?,
                    amount: signed(origin.adjustment)?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
