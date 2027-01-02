//! MED05, MED12, MED13, EPG03 e AD-08. O cálculo é uma projeção pura:
//! quantidade e preço vêm de um segmento contratado, e só a cadeia autenticada
//! decide qual versão anterior está definitivamente reconhecida.
use crate::{
    CivilDate, EntityId, EntityVersion, TenantId,
    contracts::ContractRegime,
    decimal::{
        AllocationWeight, CalculationPolicy, DecimalError, ExactDecimal, Money, Percent, Quantity,
        UnitPrice, allocate_money, global_measurement, unit_measurement_with_previous,
    },
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod basis;
mod incidence;
mod opening;

pub use basis::{
    AmendmentEffect, StageAddition, SupplementalUnit, UnitAddition, physical_percent, unit_input,
};
pub use opening::OpeningBalance;
#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum MeasurementError {
    #[error("Confira o instrumento formalizado, a obra e sua referência econômica.")]
    Instrument,
    #[error("Este regime não tem preços de medição financeira neste fluxo.")]
    Regime,
    #[error("Confira a decomposição global aprovada, com todas as etapas e serviços da obra.")]
    Plan,
    #[error(
        "O plano global já inclui o serviço de incidência. Separe formalmente as bases antes de medir, para não somar o mesmo valor duas vezes."
    )]
    MixedGlobalIncidence,
    #[error("A referência econômica anterior está congelada e não pode ser substituída.")]
    FrozenReference,
    #[error("O histórico definitivo está incompleto ou incoerente com a base contratada.")]
    History,
    #[error("O suplemento exige referência ao instrumento formal e linhas econômicas distintas.")]
    Supplement,
    #[error(
        "Confira as linhas da medição. Cada item precisa existir na obra e ocorrer uma só vez."
    )]
    InputLines,
    #[error("Informe quantidade na unidade contratada ou percentual acumulado compatível.")]
    InputMode,
    #[error("Informe uma quantidade equivalente com até seis casas após aplicar o percentual.")]
    PercentageQuantity,
    #[error("O acumulado deve ficar entre zero e 100% para este item ou etapa.")]
    PercentRange,
    #[error("Confira taxa e títulos-base. A incidência exige seleção explícita sem circularidade.")]
    Incidence,
    #[error(
        "Há aditivo com efeito em {0}, dentro deste período. Encerre a medição no dia anterior e abra outra a partir dessa data."
    )]
    AmendmentInsidePeriod(CivilDate),
    #[error(
        "Confira a supressão. O novo acumulado deve ser menor que o reconhecido, sem outra execução da mesma linha no período."
    )]
    Suppression,
    #[error("O valor calculado não concilia com o limite contratado.")]
    Reconciliation,
    #[error(
        "Este contrato tem serviço por incidência percentual. A implantação de saldos ainda não cobre esse tipo de serviço."
    )]
    OpeningIncidence,
    #[error(
        "Confira o saldo de implantação. Cada serviço deve existir na obra, aparecer uma só vez e respeitar o contratado."
    )]
    OpeningLine,
    #[error(
        "O novo acumulado ainda não alcança o valor informado no sistema anterior para este serviço. Meça a posição quando ela superar esse valor."
    )]
    OpeningAbsorption,
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementReference {
    pub tenant_id: TenantId,
    pub contract_id: EntityId,
    pub work_id: EntityId,
    pub contract_version: i64,
    pub global_plan_version: Option<i64>,
    pub budget_approval_id: EntityId,
    pub budget_revision: u32,
}

/// Identidade fornecida pelo futuro fluxo de formalização, não por campos de uma
/// medição. Usar um suplemento não dá permissão para aprová-lo.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EconomicInstrument {
    pub id: EntityId,
    pub version: EntityVersion,
    pub effective_on: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementBasis {
    pub policy: CalculationPolicy,
    pub reference: MeasurementReference,
    pub regime: ContractRegime,
    pub instruments: Vec<EconomicInstrument>,
    pub lines: Vec<MeasurementBasisLine>,
    /// Saldo retirado por aditivo formal. Os termos da linha, inclusive o
    /// denominador já usado em medições, permanecem congelados.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<CancelledBalance>,
}

/// Parcela não executada retirada do contrato. `item` identifica o serviço
/// interno de uma etapa global ainda sem avanço.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelledBalance {
    pub line: String,
    pub item: Option<String>,
    pub quantity: Option<Quantity>,
    pub amount: Money,
    pub instrument: EconomicInstrument,
}

/// Nova posição acumulada de uma linha já medida, vinda de lote aprovado por
/// inteiro no servidor. Nunca é aceita do formulário de quantidades.
pub type SuppressedPositions = BTreeMap<String, ExactDecimal>;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementBasisLine {
    pub id: String,
    pub group: String,
    pub label: String,
    pub terms: MeasurementTerms,
    pub instrument: Option<EconomicInstrument>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeasurementTerms {
    Unit {
        service_key: String,
        contracted: Quantity,
        unit: MeasureUnit,
        unit_price: UnitPrice,
        priced_on: CivilDate,
    },
    Global {
        base: Money,
        acceptance: String,
        items: Vec<StageAllocationBasis>,
    },
    Incidence {
        contracted: Money,
        definition_version: u32,
        rate: Percent,
        eligible_titles: Vec<String>,
        allow_percentage_bases: bool,
    },
}

impl MeasurementTerms {
    pub fn mode(&self) -> MeasurementMode {
        match self {
            Self::Unit { .. } => MeasurementMode::Unit,
            Self::Global { .. } => MeasurementMode::Global,
            Self::Incidence { .. } => MeasurementMode::Incidence,
        }
    }
}

/// A parcela interna tem apenas função informativa. Ela nunca é somada à etapa.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageAllocationBasis {
    pub id: String,
    pub label: String,
    pub contracted: Money,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementMode {
    Unit,
    Global,
    Incidence,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementInput {
    pub lines: Vec<MeasurementInputLine>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementInputLine {
    pub id: String,
    pub accumulated: AccumulatedInput,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccumulatedInput {
    Quantity { value: Quantity, unit: MeasureUnit },
    Percent { value: Percent },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementResult {
    pub policy: CalculationPolicy,
    pub reference: MeasurementReference,
    pub instruments: Vec<EconomicInstrument>,
    pub lines: Vec<MeasurementLine>,
    pub groups: Vec<GroupMeasurement>,
    /// Valor do período, sem reajuste, tributos ou parcelas de pagamento.
    pub total: Money,
    pub accumulated: Money,
    pub remaining: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupMeasurement {
    pub group: String,
    pub previous_amount: Money,
    pub current_amount: Money,
    pub period_amount: Money,
    pub remaining_amount: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasurementLine {
    pub id: String,
    pub group: String,
    pub label: String,
    pub terms: MeasurementTerms,
    pub instrument: Option<EconomicInstrument>,
    pub mode: MeasurementMode,
    /// Quantidade para Unit, pontos percentuais para Global e None para Incidence.
    pub previous: Option<ExactDecimal>,
    pub current: Option<ExactDecimal>,
    pub difference: Option<ExactDecimal>,
    pub remaining: Option<ExactDecimal>,
    pub previous_amount: Money,
    pub current_amount: Money,
    pub period_amount: Money,
    pub remaining_amount: Money,
    /// MED04. O acumulado veio do sistema anterior, aprovado na implantação,
    /// e não da truncagem da posição atual. Vale até a linha avançar.
    #[serde(default, skip_serializing_if = "is_false")]
    pub informed: bool,
    /// Positivo mesmo para execução que ainda não representou um centavo, ou
    /// execução de um item gratuito. Incidências e rateios não são votados.
    pub technically_assessable: bool,
    pub excluded_current_progress: bool,
    pub stage_allocations: Vec<StageAllocation>,
    pub incidence: Option<IncidenceMemory>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageAllocation {
    pub id: String,
    pub label: String,
    pub previous_amount: Money,
    pub current_amount: Money,
    pub period_amount: Money,
    pub remaining_amount: Money,
    pub received_residual: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidenceMemory {
    pub previous_base: Money,
    pub current_base: Money,
    pub titles: Vec<IncidenceTitleMeasurement>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidenceTitleMeasurement {
    pub title: String,
    pub previous_base: Money,
    pub current_base: Money,
    pub ordinary_line_count: u32,
    pub included_incidence_ids: Vec<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

pub(super) fn zero() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero dentro da escala monetária")
}
pub(super) fn hundred() -> ExactDecimal {
    "100".parse().expect("cem dentro da política decimal")
}
pub(super) fn checked_percent(value: Percent) -> Result<ExactDecimal, MeasurementError> {
    (value.value() <= hundred())
        .then_some(value.value())
        .ok_or(MeasurementError::PercentRange)
}
pub(super) fn add(left: Money, right: Money) -> Result<Money, MeasurementError> {
    Ok(Money::new(left.value().checked_add(right.value())?)?)
}
pub(super) fn minus(left: Money, right: Money) -> Result<Money, MeasurementError> {
    if left < right {
        return Err(MeasurementError::Reconciliation);
    }
    Ok(Money::new(left.value().checked_sub(right.value())?)?)
}
pub(super) fn amount(value: Quantity, price: UnitPrice) -> Result<Money, MeasurementError> {
    Ok(Money::new(
        value.value().checked_mul(price.value())?.truncate(2)?,
    )?)
}

impl MeasurementBasis {
    /// Expande a ação MED12 em entradas de serviço. Quem chama exibe as linhas
    /// a serem afetadas antes de aceitar; percentual e quantidade não se somam.
    pub fn group_input(
        &self,
        group: &str,
        accumulated: Percent,
    ) -> Result<MeasurementInput, MeasurementError> {
        checked_percent(accumulated)?;
        let lines = self
            .lines
            .iter()
            .filter(|line| line.group == group && line.terms.mode() != MeasurementMode::Incidence)
            .map(|line| MeasurementInputLine {
                id: line.id.clone(),
                accumulated: AccumulatedInput::Percent { value: accumulated },
            })
            .collect::<Vec<_>>();
        if lines.is_empty() {
            return Err(MeasurementError::InputLines);
        }
        Ok(MeasurementInput { lines })
    }

    pub fn calculate(
        &self,
        input: &MeasurementInput,
        previous: Option<&MeasurementResult>,
    ) -> Result<MeasurementResult, MeasurementError> {
        self.calculate_excluding(input, previous, &BTreeSet::new())
    }

    /// As glosas são decisões técnicas vindas de uma revisão do servidor.
    /// Sem candidato aceito, conserva o acumulado já reconhecido e retira só a
    /// nova execução da incidência. Não estorna fatos anteriores.
    pub fn calculate_excluding(
        &self,
        input: &MeasurementInput,
        previous: Option<&MeasurementResult>,
        glosed: &BTreeSet<String>,
    ) -> Result<MeasurementResult, MeasurementError> {
        self.calculate_corrected(input, previous, glosed, &SuppressedPositions::new())
    }

    /// Supressões são posições finais aprovadas. A linha suprimida não recebe
    /// outra execução no mesmo período, para que a reversão conserve sua origem.
    pub fn calculate_corrected(
        &self,
        input: &MeasurementInput,
        previous: Option<&MeasurementResult>,
        glosed: &BTreeSet<String>,
        suppressed: &SuppressedPositions,
    ) -> Result<MeasurementResult, MeasurementError> {
        self.validate_basis()?;
        let terms = self
            .lines
            .iter()
            .map(|line| (line.id.as_str(), line))
            .collect::<BTreeMap<_, _>>();
        if input.lines.len() > terms.len() || glosed.len() > terms.len() {
            return Err(MeasurementError::InputLines);
        }
        let mut submitted = BTreeMap::new();
        for row in &input.lines {
            let basis = terms
                .get(row.id.as_str())
                .ok_or(MeasurementError::InputLines)?;
            if basis.terms.mode() == MeasurementMode::Incidence
                || submitted.insert(row.id.as_str(), row.accumulated).is_some()
            {
                return Err(MeasurementError::InputLines);
            }
        }
        if glosed.iter().any(|id| {
            terms
                .get(id.as_str())
                .is_none_or(|line| line.terms.mode() == MeasurementMode::Incidence)
        }) {
            return Err(MeasurementError::InputLines);
        }
        let previous = self.previous_lines(&terms, previous)?;
        if !suppressed.is_empty() {
            let incidence_titles = self
                .lines
                .iter()
                .filter_map(|line| match &line.terms {
                    MeasurementTerms::Incidence {
                        eligible_titles, ..
                    } => Some(eligible_titles),
                    _ => None,
                })
                .flatten()
                .collect::<BTreeSet<_>>();
            for id in suppressed.keys() {
                let line = terms
                    .get(id.as_str())
                    .ok_or(MeasurementError::Suppression)?;
                let same_position = submitted.get(id.as_str()).is_none_or(|given| {
                    let prior = previous.get(id.as_str()).and_then(|row| row.current);
                    match given {
                        AccumulatedInput::Quantity { value, .. } => {
                            prior == Some(value.value()) || suppressed[id] == value.value()
                        }
                        AccumulatedInput::Percent { value } => {
                            prior == Some(value.value()) || suppressed[id] == value.value()
                        }
                    }
                });
                if line.terms.mode() == MeasurementMode::Incidence
                    || incidence_titles.contains(&line.group)
                    || glosed.contains(id)
                    || !same_position
                {
                    return Err(MeasurementError::Suppression);
                }
            }
        }
        let mut projected = BTreeMap::new();
        for line in &self.lines {
            if line.terms.mode() == MeasurementMode::Incidence {
                continue;
            }
            let history = previous.get(line.id.as_str()).copied();
            let given = submitted.get(line.id.as_str()).copied();
            let row = if let Some(position) = suppressed.get(&line.id) {
                self.suppress(line, history, *position)?
            } else {
                calculate_primary(self, line, history, given, glosed.contains(&line.id))?
            };
            projected.insert(line.id.as_str(), row);
        }
        incidence::apply(self, &previous, &mut projected)?;
        let lines = self
            .lines
            .iter()
            .map(|line| {
                projected
                    .remove(line.id.as_str())
                    .ok_or(MeasurementError::Reconciliation)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut groups: BTreeMap<&str, GroupMeasurement> = BTreeMap::new();
        let (mut total, mut accumulated, mut remaining) = (zero(), zero(), zero());
        for line in &lines {
            let group = groups
                .entry(&line.group)
                .or_insert_with(|| GroupMeasurement {
                    group: line.group.clone(),
                    previous_amount: zero(),
                    current_amount: zero(),
                    period_amount: zero(),
                    remaining_amount: zero(),
                });
            group.previous_amount = add(group.previous_amount, line.previous_amount)?;
            group.current_amount = add(group.current_amount, line.current_amount)?;
            group.period_amount = add(group.period_amount, line.period_amount)?;
            group.remaining_amount = add(group.remaining_amount, line.remaining_amount)?;
            total = add(total, line.period_amount)?;
            accumulated = add(accumulated, line.current_amount)?;
            remaining = add(remaining, line.remaining_amount)?;
        }
        let groups = groups.into_values().collect();
        Ok(MeasurementResult {
            policy: self.policy,
            reference: self.reference,
            instruments: self.instruments.clone(),
            lines,
            groups,
            total,
            accumulated,
            remaining,
        })
    }

    fn previous_lines<'a>(
        &self,
        terms: &BTreeMap<&str, &MeasurementBasisLine>,
        previous: Option<&'a MeasurementResult>,
    ) -> Result<BTreeMap<&'a str, &'a MeasurementLine>, MeasurementError> {
        let Some(previous) = previous else {
            return Ok(BTreeMap::new());
        };
        if previous.reference != self.reference
            || previous.policy != self.policy
            || !self.instruments.starts_with(&previous.instruments)
        {
            return Err(MeasurementError::FrozenReference);
        }
        let mut previous_lines = BTreeMap::new();
        for line in &previous.lines {
            let basis = terms
                .get(line.id.as_str())
                .ok_or(MeasurementError::FrozenReference)?;
            if line.terms != basis.terms
                || line.instrument != basis.instrument
                || line.group != basis.group
                || line.label != basis.label
                || line.mode != line.terms.mode()
                || line
                    .instrument
                    .is_some_and(|i| !previous.instruments.contains(&i))
            {
                return Err(MeasurementError::FrozenReference);
            }
            if previous_lines.insert(line.id.as_str(), line).is_some() {
                return Err(MeasurementError::History);
            }
        }
        if self.lines.iter().any(|line| {
            line.instrument
                .is_none_or(|i| previous.instruments.contains(&i))
                && !previous_lines.contains_key(line.id.as_str())
        }) {
            return Err(MeasurementError::History);
        }
        let recognized = previous
            .lines
            .iter()
            .try_fold(zero(), |sum, row| add(sum, row.current_amount))?;
        if recognized != previous.accumulated {
            return Err(MeasurementError::History);
        }
        Ok(previous_lines)
    }
}

impl MeasurementBasis {
    fn available_quantity(
        &self,
        line: &str,
        contracted: Quantity,
    ) -> Result<Quantity, MeasurementError> {
        let left = self
            .cancelled
            .iter()
            .filter(|c| c.line == line)
            .filter_map(|c| c.quantity)
            .try_fold(contracted.value(), |sum, q| sum.checked_sub(q.value()))?;
        if left.is_negative() {
            return Err(MeasurementError::Reconciliation);
        }
        Ok(Quantity::new(left)?)
    }

    fn available_stage(
        &self,
        line: &str,
        base: Money,
        items: &[StageAllocationBasis],
    ) -> Result<(Money, Vec<StageAllocationBasis>), MeasurementError> {
        let mut base = base;
        let mut items = items.to_vec();
        for balance in self.cancelled.iter().filter(|c| c.line == line) {
            let item = items
                .iter_mut()
                .find(|i| Some(&i.id) == balance.item.as_ref())
                .ok_or(MeasurementError::Reconciliation)?;
            item.contracted = minus(item.contracted, balance.amount)?;
            base = minus(base, balance.amount)?;
        }
        Ok((base, items))
    }

    /// Cópia para exibição, com o saldo contratual já reduzido por aditivos.
    /// Não serve de referência para novo cálculo nem para conferir histórico.
    pub fn for_display(&self) -> Result<Self, MeasurementError> {
        let mut copy = self.clone();
        for line in &mut copy.lines {
            match &mut line.terms {
                MeasurementTerms::Unit { contracted, .. } => {
                    *contracted = self.available_quantity(&line.id, *contracted)?;
                }
                MeasurementTerms::Global { base, items, .. } => {
                    (*base, *items) = self.available_stage(&line.id, *base, items)?;
                }
                MeasurementTerms::Incidence { .. } => {}
            }
        }
        copy.cancelled.clear();
        Ok(copy)
    }

    /// Valor reconhecido de uma linha em uma posição acumulada, pela mesma
    /// truncagem usada nas medições.
    pub fn amount_at(&self, line: &str, position: ExactDecimal) -> Result<Money, MeasurementError> {
        let row = self
            .lines
            .iter()
            .find(|row| row.id == line)
            .ok_or(MeasurementError::Suppression)?;
        match &row.terms {
            MeasurementTerms::Unit { unit_price, .. } => {
                amount(Quantity::new(position)?, *unit_price)
            }
            MeasurementTerms::Global { base, items, .. } => Ok(global_measurement(
                self.available_stage(line, *base, items)?.0,
                Percent::new(ExactDecimal::ZERO)?,
                Percent::new(position)?,
            )?
            .current_accumulated),
            MeasurementTerms::Incidence { .. } => Err(MeasurementError::Suppression),
        }
    }

    /// Valor contratual vigente da base, já descontado o saldo retirado.
    pub fn contracted_total(&self) -> Result<Money, MeasurementError> {
        self.lines.iter().try_fold(zero(), |sum, line| {
            let value = match &line.terms {
                MeasurementTerms::Unit {
                    contracted,
                    unit_price,
                    ..
                } => amount(self.available_quantity(&line.id, *contracted)?, *unit_price)?,
                MeasurementTerms::Global { base, items, .. } => {
                    self.available_stage(&line.id, *base, items)?.0
                }
                MeasurementTerms::Incidence { contracted, .. } => *contracted,
            };
            add(sum, value)
        })
    }

    fn suppress(
        &self,
        line: &MeasurementBasisLine,
        history: Option<&MeasurementLine>,
        position: ExactDecimal,
    ) -> Result<MeasurementLine, MeasurementError> {
        let mut row = primary_amount(line, history);
        let prior = previous_position(history)?;
        if position.is_negative() || position == prior {
            return Err(MeasurementError::Suppression);
        }
        let (current_amount, limit, remaining) = match &line.terms {
            MeasurementTerms::Unit {
                contracted,
                unit_price,
                ..
            } => {
                let contracted = self.available_quantity(&line.id, *contracted)?;
                let current = Quantity::new(position)?;
                (
                    amount(current, *unit_price)?,
                    amount(contracted, *unit_price)?,
                    contracted.value().checked_sub(position)?,
                )
            }
            MeasurementTerms::Global { base, items, .. } => {
                let (base, items) = self.available_stage(&line.id, *base, items)?;
                let current = global_measurement(
                    base,
                    Percent::new(ExactDecimal::ZERO)?,
                    Percent::new(position)?,
                )?
                .current_accumulated;
                let period = Money::new(current.value().checked_sub(row.previous_amount.value())?)?;
                row.stage_allocations = stage_allocation(&items, history, period)?;
                (current, base, hundred().checked_sub(position)?)
            }
            MeasurementTerms::Incidence { .. } => return Err(MeasurementError::Suppression),
        };
        row.previous = Some(prior);
        row.current = Some(position);
        row.difference = Some(position.checked_sub(prior)?);
        row.remaining = Some(remaining);
        row.current_amount = current_amount;
        row.period_amount = Money::new(
            current_amount
                .value()
                .checked_sub(row.previous_amount.value())?,
        )?;
        row.remaining_amount = minus(limit, current_amount)?;
        // O lote é decidido por inteiro. Uma avaliação por linha não pode
        // aceitar ou recusar parte de uma supressão já aprovada.
        row.technically_assessable = false;
        Ok(row)
    }
}

fn previous_position(history: Option<&MeasurementLine>) -> Result<ExactDecimal, MeasurementError> {
    history.map_or(Ok(ExactDecimal::ZERO), |row| {
        row.current.ok_or(MeasurementError::History)
    })
}

fn primary_amount(
    line: &MeasurementBasisLine,
    history: Option<&MeasurementLine>,
) -> MeasurementLine {
    MeasurementLine {
        id: line.id.clone(),
        group: line.group.clone(),
        label: line.label.clone(),
        terms: line.terms.clone(),
        instrument: line.instrument,
        mode: line.terms.mode(),
        previous: None,
        current: None,
        difference: None,
        remaining: None,
        previous_amount: history.map_or_else(zero, |row| row.current_amount),
        current_amount: zero(),
        period_amount: zero(),
        remaining_amount: zero(),
        informed: false,
        technically_assessable: false,
        excluded_current_progress: false,
        stage_allocations: vec![],
        incidence: None,
    }
}

fn calculate_primary(
    basis: &MeasurementBasis,
    line: &MeasurementBasisLine,
    history: Option<&MeasurementLine>,
    given: Option<AccumulatedInput>,
    glosed: bool,
) -> Result<MeasurementLine, MeasurementError> {
    let mut row = primary_amount(line, history);
    let prior = previous_position(history)?;
    let informed = history.is_some_and(|h| h.informed);
    match &line.terms {
        MeasurementTerms::Unit {
            contracted,
            unit,
            unit_price,
            ..
        } => {
            let previous = Quantity::new(prior)?;
            let contracted = basis.available_quantity(&line.id, *contracted)?;
            let candidate =
                given.map_or(Ok(previous), |input| unit_input(contracted, *unit, input))?;
            // MED04: o acumulado informado na implantação é o anterior, mesmo
            // quando difere da truncagem da posição. Não se recalcula.
            let recognized = if informed {
                amount(previous, *unit_price)?
            } else {
                row.previous_amount
            };
            let wanted = unit_measurement_with_previous(
                contracted,
                previous,
                candidate,
                *unit_price,
                recognized,
            )?;
            let current = if glosed { previous } else { candidate };
            row.current = Some(current.value());
            row.difference = Some(if glosed {
                ExactDecimal::ZERO
            } else {
                wanted.quantity.value()
            });
            row.remaining = Some(contracted.value().checked_sub(current.value())?);
            row.current_amount = if glosed || (informed && current == previous) {
                row.informed = informed;
                row.previous_amount
            } else {
                wanted.current_accumulated
            };
            if informed && row.current_amount < row.previous_amount {
                return Err(MeasurementError::OpeningAbsorption);
            }
            row.period_amount = minus(row.current_amount, row.previous_amount)?;
            row.remaining_amount = minus(amount(contracted, *unit_price)?, row.current_amount)?;
            row.excluded_current_progress = glosed && candidate > previous;
        }
        MeasurementTerms::Global { base, items, .. } => {
            let (base, items) = basis.available_stage(&line.id, *base, items)?;
            let previous = Percent::new(prior)?;
            let candidate = match given {
                None => previous,
                Some(AccumulatedInput::Percent { value }) => value,
                Some(AccumulatedInput::Quantity { .. }) => return Err(MeasurementError::InputMode),
            };
            checked_percent(candidate)?;
            checked_percent(previous)?;
            let wanted = global_measurement(base, previous, candidate)?;
            if !informed && wanted.previous_accumulated != row.previous_amount {
                return Err(MeasurementError::History);
            }
            let current = if glosed { previous } else { candidate };
            row.current = Some(current.value());
            row.difference = Some(current.value().checked_sub(prior)?);
            row.remaining = Some(hundred().checked_sub(current.value())?);
            row.current_amount = if glosed || (informed && current == previous) {
                row.informed = informed;
                row.previous_amount
            } else {
                wanted.current_accumulated
            };
            if informed && row.current_amount < row.previous_amount {
                return Err(MeasurementError::OpeningAbsorption);
            }
            row.period_amount = minus(row.current_amount, row.previous_amount)?;
            row.remaining_amount = minus(base, row.current_amount)?;
            row.excluded_current_progress = glosed && candidate > previous;
            row.stage_allocations = stage_allocation(&items, history, row.period_amount)?;
        }
        MeasurementTerms::Incidence { .. } => return Err(MeasurementError::InputMode),
    }
    row.previous = Some(prior);
    row.technically_assessable = row.difference.is_some_and(|delta| !delta.is_zero());
    Ok(row)
}

fn stage_allocation(
    items: &[StageAllocationBasis],
    previous: Option<&MeasurementLine>,
    period: Money,
) -> Result<Vec<StageAllocation>, MeasurementError> {
    let mut recognized = BTreeMap::new();
    if let Some(other) = previous {
        for row in &other.stage_allocations {
            if recognized
                .insert(row.id.as_str(), row.current_amount)
                .is_some()
            {
                return Err(MeasurementError::History);
            }
        }
        let total = recognized
            .values()
            .try_fold(zero(), |sum, value| add(sum, *value))?;
        if total != other.current_amount || recognized.len() != items.len() {
            return Err(MeasurementError::History);
        }
    }
    let mut weights = Vec::with_capacity(items.len());
    for (position, item) in items.iter().enumerate() {
        let prior = if previous.is_some() {
            *recognized
                .get(item.id.as_str())
                .ok_or(MeasurementError::History)?
        } else {
            zero()
        };
        if prior.value().is_negative() || item.contracted < prior {
            return Err(MeasurementError::History);
        }
        // Usar os saldos de centavos da distribuição congelada. Isso não
        // reatribui centavos históricos quando muda o total da etapa.
        weights.push(AllocationWeight {
            id: position.to_string(),
            position: position as u32,
            weight: item.contracted.value().checked_sub(prior.value())?,
        });
    }
    let negative = period.value().is_negative();
    if negative {
        // Reverter a partir do que cada parte já recebeu, sem criar saldo.
        for (weight, item) in weights.iter_mut().zip(items) {
            weight.weight = recognized
                .get(item.id.as_str())
                .copied()
                .unwrap_or_else(zero)
                .value();
        }
    }
    let period = if negative {
        Money::new(ExactDecimal::ZERO.checked_sub(period.value())?)?
    } else {
        period
    };
    let parts = if period == zero() {
        None
    } else {
        Some(allocate_money(period, &weights)?.parts)
    };
    items
        .iter()
        .enumerate()
        .map(|(position, item)| {
            let prior = recognized
                .get(item.id.as_str())
                .copied()
                .unwrap_or_else(zero);
            let variant = parts
                .as_ref()
                .map(|parts| (&parts[position].value, parts[position].received_residual));
            let value = variant.map_or(ExactDecimal::ZERO, |(v, _)| *v);
            let value = Money::new(if negative {
                ExactDecimal::ZERO.checked_sub(value)?
            } else {
                value
            })?;
            let current_amount = add(prior, value)?;
            Ok(StageAllocation {
                id: item.id.clone(),
                label: item.label.clone(),
                previous_amount: prior,
                current_amount,
                period_amount: value,
                remaining_amount: minus(item.contracted, current_amount)?,
                received_residual: variant.is_some_and(|(_, flag)| flag),
            })
        })
        .collect()
}
