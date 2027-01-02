//! MED04. Posição de abertura vinda de implantação aprovada. É montada pelo
//! mesmo cálculo das medições e depois recebe o acumulado informado no sistema
//! anterior, sem fabricar medições nem recalcular o histórico.
use super::*;

/// Saldo acumulado aprovado de uma linha na data de corte.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningBalance {
    pub line: String,
    /// Quantidade para preço unitário, pontos percentuais para etapa global.
    pub position: ExactDecimal,
    pub informed: Money,
}

impl MeasurementBasis {
    /// Valor que a política atual reconheceria para a posição informada.
    pub fn opening_calculated(
        &self,
        line: &str,
        position: ExactDecimal,
    ) -> Result<Money, MeasurementError> {
        let row = self
            .lines
            .iter()
            .find(|row| row.id == line)
            .ok_or(MeasurementError::OpeningLine)?;
        match &row.terms {
            MeasurementTerms::Unit { contracted, .. } => {
                if position > self.available_quantity(line, *contracted)?.value() {
                    return Err(MeasurementError::OpeningLine);
                }
            }
            MeasurementTerms::Global { .. } => {
                checked_percent(Percent::new(position)?)?;
            }
            MeasurementTerms::Incidence { .. } => return Err(MeasurementError::OpeningIncidence),
        }
        self.amount_at(line, position)
    }

    /// Valor contratado vigente de uma linha, limite do acumulado informado.
    pub fn line_limit(&self, line: &str) -> Result<Money, MeasurementError> {
        let row = self
            .lines
            .iter()
            .find(|row| row.id == line)
            .ok_or(MeasurementError::OpeningLine)?;
        match &row.terms {
            MeasurementTerms::Unit {
                contracted,
                unit_price,
                ..
            } => amount(self.available_quantity(line, *contracted)?, *unit_price),
            MeasurementTerms::Global { base, items, .. } => {
                Ok(self.available_stage(line, *base, items)?.0)
            }
            MeasurementTerms::Incidence { .. } => Err(MeasurementError::OpeningIncidence),
        }
    }

    /// Resultado anterior equivalente à implantação. As linhas ausentes ficam
    /// em zero. Só serve de referência para a primeira medição nova.
    pub fn opening_position(
        &self,
        balances: &[OpeningBalance],
    ) -> Result<MeasurementResult, MeasurementError> {
        self.validate_basis()?;
        if self
            .lines
            .iter()
            .any(|line| line.terms.mode() == MeasurementMode::Incidence)
        {
            return Err(MeasurementError::OpeningIncidence);
        }
        let mut lines = Vec::with_capacity(balances.len());
        let mut seen = BTreeSet::new();
        for balance in balances {
            let basis = self
                .lines
                .iter()
                .find(|line| line.id == balance.line)
                .ok_or(MeasurementError::OpeningLine)?;
            if !seen.insert(balance.line.as_str()) || balance.informed.value().is_negative() {
                return Err(MeasurementError::OpeningLine);
            }
            let accumulated = match &basis.terms {
                MeasurementTerms::Unit { unit, .. } => AccumulatedInput::Quantity {
                    value: Quantity::new(balance.position)?,
                    unit: *unit,
                },
                MeasurementTerms::Global { .. } => AccumulatedInput::Percent {
                    value: Percent::new(balance.position)?,
                },
                MeasurementTerms::Incidence { .. } => {
                    return Err(MeasurementError::OpeningIncidence);
                }
            };
            lines.push(MeasurementInputLine {
                id: balance.line.clone(),
                accumulated,
            });
        }
        let mut result = self.calculate(&MeasurementInput { lines }, None)?;
        for balance in balances {
            let row = result
                .lines
                .iter_mut()
                .find(|row| row.id == balance.line)
                .ok_or(MeasurementError::OpeningLine)?;
            let limit = self.line_limit(&row.id)?;
            if balance.informed > limit {
                return Err(MeasurementError::OpeningLine);
            }
            let calculated = row.current_amount;
            row.current_amount = balance.informed;
            row.period_amount = balance.informed;
            row.remaining_amount = minus(limit, balance.informed)?;
            row.informed = true;
            row.technically_assessable = false;
            if calculated != balance.informed && !row.stage_allocations.is_empty() {
                adjust_allocations(&mut row.stage_allocations, calculated, balance.informed)?;
            }
        }
        let (mut total, mut accumulated, mut remaining) = (zero(), zero(), zero());
        let mut groups: BTreeMap<String, GroupMeasurement> = BTreeMap::new();
        for line in &result.lines {
            let group = groups
                .entry(line.group.clone())
                .or_insert_with(|| GroupMeasurement {
                    group: line.group.clone(),
                    previous_amount: zero(),
                    current_amount: zero(),
                    period_amount: zero(),
                    remaining_amount: zero(),
                });
            group.current_amount = add(group.current_amount, line.current_amount)?;
            group.period_amount = add(group.period_amount, line.period_amount)?;
            group.remaining_amount = add(group.remaining_amount, line.remaining_amount)?;
            total = add(total, line.period_amount)?;
            accumulated = add(accumulated, line.current_amount)?;
            remaining = add(remaining, line.remaining_amount)?;
        }
        result.groups = groups.into_values().collect();
        result.total = total;
        result.accumulated = accumulated;
        result.remaining = remaining;
        Ok(result)
    }
}

/// Leva a diferença de centavos para uma parcela interna que a comporte, sem
/// criar saldo negativo nem ultrapassar o contratado da parcela.
fn adjust_allocations(
    parts: &mut [StageAllocation],
    calculated: Money,
    informed: Money,
) -> Result<(), MeasurementError> {
    let delta = informed.value().checked_sub(calculated.value())?;
    let mut order = (0..parts.len()).collect::<Vec<_>>();
    order.sort_by_key(|i| (!parts[*i].received_residual, std::cmp::Reverse(*i)));
    for index in order {
        let part = &mut parts[index];
        let current = part.current_amount.value().checked_add(delta)?;
        let remaining = part.remaining_amount.value().checked_sub(delta)?;
        if !current.is_negative() && !remaining.is_negative() {
            part.current_amount = Money::new(current)?;
            part.period_amount = Money::new(current)?;
            part.remaining_amount = Money::new(remaining)?;
            return Ok(());
        }
    }
    Err(MeasurementError::OpeningLine)
}
