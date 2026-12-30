//! AD-05 a AD-07, OMDEC02 e BR19. O instrumento formal aplica uma proposta
//! liberada uma única vez e conserva preços, percentuais e prazos anteriores.
use crate::{
    CivilDate, EntityId, EntityVersion,
    calendar::execution_end,
    contracts::ContractRegime,
    decimal::{DecimalError, ExactDecimal, Money, Quantity, UnitPrice},
    measurement_calculation::{
        AmendmentEffect, EconomicInstrument, MeasurementBasis, MeasurementError, MeasurementLine,
        MeasurementResult, MeasurementTerms, StageAddition, StageAllocationBasis, UnitAddition,
    },
    measurement_review::VerifiedDocument,
    pre_amendments::{LineMemory, ProposalCalculation},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum FormalAmendmentError {
    #[error(
        "Não há data elegível. O aditivo começa depois da última medição definitiva e do aditivo anterior, até o fim da vigência ou o dia do registro."
    )]
    NoWindow,
    #[error("Use uma data entre {0} e {1} para este aditivo.")]
    OutsideWindow(CivilDate, CivilDate),
    #[error(
        "A supressão alcança execução já reconhecida. Corrija primeiro a medição e concilie seus efeitos."
    )]
    Recognized,
    #[error("Informe o critério de aceite da etapa suplementar desta empreitada global.")]
    Acceptance,
    #[error(transparent)]
    Measurement(#[from] MeasurementError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AmendmentWindow {
    pub from: CivilDate,
    pub to: CivilDate,
}

impl AmendmentWindow {
    /// A janela começa no dia posterior à última medição definitiva e termina
    /// no menor entre o fim da vigência e o dia do registro (AD-05).
    pub fn new(
        valid_from: CivilDate,
        valid_to: CivilDate,
        last_definitive_end: Option<CivilDate>,
        previous_effective: Option<CivilDate>,
        today: CivilDate,
    ) -> Result<Self, FormalAmendmentError> {
        let mut from = valid_from;
        if let Some(end) = last_definitive_end {
            from = from.max(execution_end(end, 1).map_err(|_| FormalAmendmentError::NoWindow)?);
        }
        if let Some(previous) = previous_effective {
            from = from.max(previous);
        }
        let to = valid_to.min(today);
        if from > to {
            return Err(FormalAmendmentError::NoWindow);
        }
        Ok(Self { from, to })
    }

    pub fn require(self, on: CivilDate) -> Result<(), FormalAmendmentError> {
        if on < self.from || on > self.to {
            return Err(FormalAmendmentError::OutsideWindow(self.from, self.to));
        }
        Ok(())
    }
}

/// Diferença de centavos entre o valor aprovado e o segmento mensurável. Ela
/// fica identificada, sem ser cobrada nem escondida em outra linha.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SegmentResidual {
    pub work: EntityId,
    pub service: String,
    pub approved: Money,
    pub measurable: Money,
    pub difference: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkEffects {
    pub work: EntityId,
    pub effects: Vec<AmendmentEffect>,
}

/// Registro completo do ato. Só é lido de linhas gravadas pelo servidor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FormalAmendment {
    pub sequence: i64,
    pub instrument: EconomicInstrument,
    pub proposal: EntityId,
    pub proposal_version: EntityVersion,
    pub document: VerifiedDocument,
    pub title: String,
    pub calculation: ProposalCalculation,
    /// Fontes de índice dos serviços novos, com chave `obra/código`.
    pub index_sources: BTreeMap<String, String>,
    pub works: Vec<WorkEffects>,
    pub residuals: Vec<SegmentResidual>,
}

fn segment_amount(quantity: Quantity, price: UnitPrice) -> Result<Money, DecimalError> {
    Money::new(quantity.value().checked_mul(price.value())?.truncate(2)?)
}
fn less(a: Money, b: Money) -> Result<Money, DecimalError> {
    Money::new(a.value().checked_sub(b.value())?)
}
fn plus(a: Money, b: Money) -> Result<Money, DecimalError> {
    Money::new(a.value().checked_add(b.value())?)
}
fn zero() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero")
}

/// Quantidade acrescida ao serviço, inclusive a parcela proporcional de uma
/// prorrogação de serviço contínuo, que o pré-aditivo demonstra à parte.
fn quantity_delta(line: &LineMemory) -> Result<ExactDecimal, DecimalError> {
    match line.proportional_quantity {
        Some(q) => line.delta_quantity.checked_add(q.value()),
        None => Ok(line.delta_quantity),
    }
}

struct Resolver<'a> {
    basis: &'a MeasurementBasis,
    recognized: BTreeMap<&'a str, &'a MeasurementLine>,
    instrument: EconomicInstrument,
}

impl Resolver<'_> {
    fn cancelled(
        &self,
        line: &str,
        item: Option<&str>,
    ) -> Result<(ExactDecimal, Money), DecimalError> {
        self.basis
            .cancelled
            .iter()
            .filter(|c| c.line == line && c.item.as_deref() == item)
            .try_fold((ExactDecimal::ZERO, zero()), |(q, m), c| {
                Ok((
                    q.checked_add(c.quantity.map_or(ExactDecimal::ZERO, Quantity::value))?,
                    plus(m, c.amount)?,
                ))
            })
    }

    /// Retira o saldo dos segmentos mais recentes primeiro, nunca a parte que
    /// já foi reconhecida em cada um deles.
    fn cancel_units(
        &self,
        service: &str,
        mut left: ExactDecimal,
        out: &mut Vec<AmendmentEffect>,
    ) -> Result<Money, FormalAmendmentError> {
        let mut total = zero();
        for line in self.basis.lines.iter().rev() {
            let MeasurementTerms::Unit {
                service_key,
                contracted,
                unit_price,
                ..
            } = &line.terms
            else {
                continue;
            };
            if service_key != service || left.is_zero() {
                continue;
            }
            let available = contracted
                .value()
                .checked_sub(self.cancelled(&line.id, None)?.0)?;
            let recognized = self
                .recognized
                .get(line.id.as_str())
                .and_then(|row| row.current)
                .unwrap_or(ExactDecimal::ZERO);
            let take = available.checked_sub(recognized)?.min(left);
            if take <= ExactDecimal::ZERO {
                continue;
            }
            let after = Quantity::new(available.checked_sub(take)?)?;
            let amount = less(
                segment_amount(Quantity::new(available)?, *unit_price)?,
                segment_amount(after, *unit_price)?,
            )?;
            out.push(AmendmentEffect::Cancel {
                line: line.id.clone(),
                item: None,
                quantity: Some(Quantity::new(take)?),
                amount,
            });
            total = plus(total, amount)?;
            left = left.checked_sub(take)?;
        }
        if !left.is_zero() {
            return Err(FormalAmendmentError::Recognized);
        }
        Ok(total)
    }

    fn cancel_stage_items(
        &self,
        service: &str,
        mut left: Money,
        out: &mut Vec<AmendmentEffect>,
    ) -> Result<Money, FormalAmendmentError> {
        let mut total = zero();
        let supplement = format!("{service}:supl:");
        for line in self.basis.lines.iter().rev() {
            let MeasurementTerms::Global { items, .. } = &line.terms else {
                continue;
            };
            // Etapa com avanço conserva seu denominador e seus itens.
            if self
                .recognized
                .get(line.id.as_str())
                .and_then(|row| row.current)
                .is_some_and(|v| !v.is_zero())
            {
                continue;
            }
            for item in items
                .iter()
                .filter(|i| i.id == service || i.id.starts_with(&supplement))
            {
                let available = less(item.contracted, self.cancelled(&line.id, Some(&item.id))?.1)?;
                let take = available.min(left);
                if take.value() <= ExactDecimal::ZERO {
                    continue;
                }
                out.push(AmendmentEffect::Cancel {
                    line: line.id.clone(),
                    item: Some(item.id.clone()),
                    quantity: None,
                    amount: take,
                });
                total = plus(total, take)?;
                left = less(left, take)?;
            }
        }
        if !left.value().is_zero() {
            return Err(FormalAmendmentError::Recognized);
        }
        Ok(total)
    }
}

/// Converte a memória liberada em segmentos próprios desta obra. `basis` já
/// inclui os aditivos anteriores; `recognized` é a última posição definitiva.
pub fn resolve_effects(
    basis: &MeasurementBasis,
    recognized: Option<&MeasurementResult>,
    lines: &[LineMemory],
    instrument: EconomicInstrument,
    acceptance: &str,
) -> Result<(Vec<AmendmentEffect>, Vec<SegmentResidual>), FormalAmendmentError> {
    let resolver = Resolver {
        basis,
        recognized: recognized
            .into_iter()
            .flat_map(|r| r.lines.iter().map(|l| (l.id.as_str(), l)))
            .collect(),
        instrument,
    };
    let mut effects = Vec::new();
    let mut residuals = Vec::new();
    let mut stages = BTreeMap::<&str, Vec<StageAllocationBasis>>::new();
    for (position, line) in lines
        .iter()
        .filter(|line| line.work == basis.reference.work_id)
        .enumerate()
    {
        let label = basis
            .lines
            .iter()
            .find_map(|row| match &row.terms {
                MeasurementTerms::Unit { service_key, .. } if *service_key == line.service => {
                    Some(row.label.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| format!("{} · {}", line.service, line.label));
        let measurable = match basis.regime {
            ContractRegime::UnitPrice => {
                let delta = quantity_delta(line)?;
                if delta.is_negative() {
                    let cancelled = resolver.cancel_units(
                        &line.service,
                        ExactDecimal::ZERO.checked_sub(delta)?,
                        &mut effects,
                    )?;
                    less(zero(), cancelled)?
                } else if delta.is_zero() {
                    zero()
                } else {
                    let quantity = Quantity::new(delta)?;
                    effects.push(AmendmentEffect::Unit(UnitAddition {
                        key: (position + 1).to_string(),
                        service_key: line.service.clone(),
                        group: line.group.clone(),
                        label,
                        unit: line.unit,
                        quantity,
                        unit_price: line.unit_price,
                        priced_on: line.price_on,
                    }));
                    segment_amount(quantity, line.unit_price)?
                }
            }
            ContractRegime::GlobalPrice => {
                if line.delta.value().is_negative() {
                    let cancelled = resolver.cancel_stage_items(
                        &line.service,
                        less(zero(), line.delta)?,
                        &mut effects,
                    )?;
                    less(zero(), cancelled)?
                } else {
                    if !line.delta.value().is_zero() {
                        stages
                            .entry(&line.group)
                            .or_default()
                            .push(StageAllocationBasis {
                                id: format!("{}:supl:{}", line.service, resolver.instrument.id),
                                label,
                                contracted: line.delta,
                            });
                    }
                    line.delta
                }
            }
            ContractRegime::DirectAdministration => line.delta,
        };
        if measurable != line.delta {
            residuals.push(SegmentResidual {
                work: line.work,
                service: line.service.clone(),
                approved: line.delta,
                measurable,
                difference: less(line.delta, measurable)?,
            });
        }
    }
    for (position, (group, items)) in stages.into_iter().enumerate() {
        if !crate::measurement_review::valid_text(acceptance, 2, 900) {
            return Err(FormalAmendmentError::Acceptance);
        }
        let base = items
            .iter()
            .try_fold(zero(), |sum, item| plus(sum, item.contracted))?;
        effects.push(AmendmentEffect::Stage(StageAddition {
            key: format!("etapa-{}", position + 1),
            group: group.to_owned(),
            label: format!("Etapa suplementar de {group}"),
            acceptance: acceptance.trim().to_owned(),
            base,
            items,
        }));
    }
    Ok((effects, residuals))
}

/// Base de uma medição com os aditivos eficazes. Um período que atravessa a
/// data de um aditivo econômico precisa ser separado.
pub fn amended_basis(
    mut basis: MeasurementBasis,
    amendments: &[FormalAmendment],
    starts_on: CivilDate,
    ends_on: CivilDate,
) -> Result<MeasurementBasis, MeasurementError> {
    let work = basis.reference.work_id;
    for act in amendments {
        let Some(changes) = act
            .works
            .iter()
            .find(|w| w.work == work && !w.effects.is_empty())
        else {
            continue;
        };
        if act.instrument.effective_on > ends_on {
            continue;
        }
        if act.instrument.effective_on > starts_on {
            return Err(MeasurementError::AmendmentInsidePeriod(
                act.instrument.effective_on,
            ));
        }
        basis = basis.with_amendment(act.instrument, starts_on, &changes.effects)?;
    }
    Ok(basis)
}

#[cfg(test)]
mod tests;
