use super::*;
use crate::{
    contracts::{Contract, ContractWork, InstrumentState},
    execution_planning::{GlobalPlan, GlobalStage},
};

const MAX_LINES: usize = 100_000;
const MAX_STAGE_ITEMS: usize = 10_000;
const MAX_INSTRUMENTS: usize = 500;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplementalUnit {
    /// Identidade única e estável da linha no instrumento formal.
    pub segment_key: String,
    pub service_key: String,
    pub contracted: Quantity,
    pub unit_price: UnitPrice,
}

/// Efeitos econômicos de um aditivo, resolvidos contra a base vigente no ato
/// de formalização e guardados com ele.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case", deny_unknown_fields)]
pub enum AmendmentEffect {
    Unit(UnitAddition),
    Stage(StageAddition),
    Cancel {
        line: String,
        item: Option<String>,
        quantity: Option<Quantity>,
        amount: Money,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct UnitAddition {
    pub key: String,
    pub service_key: String,
    pub group: String,
    pub label: String,
    pub unit: MeasureUnit,
    pub quantity: Quantity,
    pub unit_price: UnitPrice,
    pub priced_on: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StageAddition {
    pub key: String,
    pub group: String,
    pub label: String,
    pub acceptance: String,
    pub base: Money,
    pub items: Vec<StageAllocationBasis>,
}

impl MeasurementBasis {
    /// Obter a versão do instrumento usada pela ordem de início e o plano
    /// correspondente, identificado no cronograma aprovado. Não usar última
    /// versão editável de orçamento ou decomposição, nem as que vierem do corpo HTTP.
    pub fn from_contract(
        contract: &Contract,
        work: EntityId,
        contract_version: i64,
        global_plan: Option<(i64, &GlobalPlan)>,
    ) -> Result<Self, MeasurementError> {
        if contract.instrument_state() != InstrumentState::Formalized || contract_version < 1 {
            return Err(MeasurementError::Instrument);
        }
        let work = contract
            .works()
            .get(&work)
            .ok_or(MeasurementError::Instrument)?;
        let scope = work.work();
        if scope.tenant != contract.tenant() || work.services().is_empty() {
            return Err(MeasurementError::Instrument);
        }
        let approval = work.budget_link();
        let mut basis = Self {
            policy: contract.draft().policies.calculation,
            reference: MeasurementReference {
                tenant_id: contract.tenant(),
                contract_id: contract.id(),
                work_id: scope.id,
                contract_version,
                global_plan_version: global_plan.map(|(version, _)| version),
                budget_approval_id: approval.approval_id,
                budget_revision: approval.revision,
            },
            regime: contract.draft().regime,
            instruments: vec![],
            lines: vec![],
            cancelled: vec![],
        };
        basis.lines = match (basis.regime, global_plan) {
            (ContractRegime::UnitPrice, None) => unit_lines(work),
            (ContractRegime::GlobalPrice, Some((version, plan))) if version > 0 => {
                if plan.calculation_policy != basis.policy {
                    return Err(MeasurementError::Plan);
                }
                global_lines(work, plan)?
            }
            (ContractRegime::DirectAdministration, _) => return Err(MeasurementError::Regime),
            _ => return Err(MeasurementError::Plan),
        };
        basis.validate_basis()?;
        let total = basis.lines.iter().try_fold(zero(), |sum, row| {
            let value = match &row.terms {
                MeasurementTerms::Unit {
                    contracted,
                    unit_price,
                    ..
                } => amount(*contracted, *unit_price)?,
                MeasurementTerms::Global { base, .. } => *base,
                MeasurementTerms::Incidence { contracted, .. } => *contracted,
            };
            add(sum, value)
        })?;
        if total != work.total() {
            return Err(MeasurementError::Reconciliation);
        }
        Ok(basis)
    }

    /// Ponto de integração para o futuro aditivo formal. Nenhuma identidade
    /// de segmento anterior é alterada: novo preço se aplica somente a sua
    /// própria quantidade, e o percentual físico pode ter outro denominador.
    pub fn with_unit_supplement(
        mut self,
        instrument: EconomicInstrument,
        measurement_from: CivilDate,
        changes: &[SupplementalUnit],
    ) -> Result<Self, MeasurementError> {
        self.validate_basis()?;
        if self.regime != ContractRegime::UnitPrice
            || measurement_from < instrument.effective_on
            || changes.is_empty()
            || self.lines.len().saturating_add(changes.len()) > MAX_LINES
            || self.instruments.len() >= MAX_INSTRUMENTS
            || self.instruments.iter().any(|x| x.id == instrument.id)
            || self
                .instruments
                .last()
                .is_some_and(|x| instrument.effective_on < x.effective_on)
        {
            return Err(MeasurementError::Supplement);
        }
        let mut lines = Vec::with_capacity(changes.len());
        let mut keys = BTreeSet::new();
        let services = self
            .lines
            .iter()
            .filter_map(|line| match &line.terms {
                MeasurementTerms::Unit {
                    service_key, unit, ..
                } if line.instrument.is_none() => Some((service_key.as_str(), (line, *unit))),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let used_titles = self
            .lines
            .iter()
            .filter_map(|line| match &line.terms {
                MeasurementTerms::Incidence {
                    eligible_titles, ..
                } => Some(eligible_titles),
                _ => None,
            })
            .flatten()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        for change in changes {
            if !valid_name(&change.segment_key, 120)
                || !keys.insert(change.segment_key.as_str())
                || change.contracted.value().is_zero()
            {
                return Err(MeasurementError::Supplement);
            }
            let (previous, unit) = services
                .get(change.service_key.as_str())
                .ok_or(MeasurementError::Supplement)?;
            // Suplementar a base de incidência exige outro segmento da própria
            // incidência, com taxa/títulos e valor contratual atualizados por ato.
            if used_titles.contains(previous.group.as_str()) {
                return Err(MeasurementError::Supplement);
            }
            lines.push(MeasurementBasisLine {
                id: format!(
                    "{}:supl:{}:{}",
                    self.reference.work_id, instrument.id, change.segment_key
                ),
                group: previous.group.clone(),
                label: previous.label.clone(),
                instrument: Some(instrument),
                terms: MeasurementTerms::Unit {
                    service_key: change.service_key.clone(),
                    contracted: change.contracted,
                    unit: *unit,
                    unit_price: change.unit_price,
                    priced_on: instrument.effective_on,
                },
            });
        }
        self.instruments.push(instrument);
        self.lines.extend(lines);
        self.validate_basis()?;
        Ok(self)
    }

    /// Aplica, na ordem do histórico formal, os efeitos congelados de um
    /// aditivo. Linhas, preços e percentuais anteriores não são reescritos.
    pub fn with_amendment(
        mut self,
        instrument: EconomicInstrument,
        measurement_from: CivilDate,
        effects: &[AmendmentEffect],
    ) -> Result<Self, MeasurementError> {
        self.validate_basis()?;
        if effects.is_empty() {
            return Ok(self);
        }
        if measurement_from < instrument.effective_on
            || self.lines.len().saturating_add(effects.len()) > MAX_LINES
            || self.instruments.len() >= MAX_INSTRUMENTS
            || self.instruments.iter().any(|x| x.id == instrument.id)
            || self
                .instruments
                .last()
                .is_some_and(|x| instrument.effective_on < x.effective_on)
        {
            return Err(MeasurementError::Supplement);
        }
        let mut lines = Vec::new();
        for effect in effects {
            let id = |key: &str| format!("{}:supl:{}:{key}", self.reference.work_id, instrument.id);
            match effect {
                AmendmentEffect::Unit(add) if self.regime == ContractRegime::UnitPrice => {
                    if add.quantity.value().is_zero() {
                        return Err(MeasurementError::Supplement);
                    }
                    lines.push(MeasurementBasisLine {
                        id: id(&add.key),
                        group: add.group.clone(),
                        label: add.label.clone(),
                        instrument: Some(instrument),
                        terms: MeasurementTerms::Unit {
                            service_key: add.service_key.clone(),
                            contracted: add.quantity,
                            unit: add.unit,
                            unit_price: add.unit_price,
                            priced_on: add.priced_on,
                        },
                    });
                }
                AmendmentEffect::Stage(stage) if self.regime == ContractRegime::GlobalPrice => {
                    if stage.base.value() <= ExactDecimal::ZERO {
                        return Err(MeasurementError::Supplement);
                    }
                    lines.push(MeasurementBasisLine {
                        id: id(&stage.key),
                        group: stage.group.clone(),
                        label: stage.label.clone(),
                        instrument: Some(instrument),
                        terms: MeasurementTerms::Global {
                            base: stage.base,
                            acceptance: stage.acceptance.clone(),
                            items: stage.items.clone(),
                        },
                    });
                }
                AmendmentEffect::Cancel {
                    line,
                    item,
                    quantity,
                    amount,
                } => self.cancelled.push(CancelledBalance {
                    line: line.clone(),
                    item: item.clone(),
                    quantity: *quantity,
                    amount: *amount,
                    instrument,
                }),
                _ => return Err(MeasurementError::Supplement),
            }
        }
        self.instruments.push(instrument);
        self.lines.extend(lines);
        self.validate_basis()?;
        self.contracted_total()?;
        Ok(self)
    }

    /// Percentual informativo para a base vigente. Não altera o percentual
    /// nem o valor exibido no documento definitivo anterior.
    pub fn relative_unit_progress(
        &self,
        result: &MeasurementResult,
        service_key: &str,
    ) -> Result<Percent, MeasurementError> {
        self.validate_basis()?;
        let terms = self
            .lines
            .iter()
            .map(|row| (row.id.as_str(), row))
            .collect();
        let history = self.previous_lines(&terms, Some(result))?;
        let (mut maximum, mut recognized) = (ExactDecimal::ZERO, ExactDecimal::ZERO);
        let mut found = false;
        for row in &self.lines {
            if let MeasurementTerms::Unit {
                service_key: key,
                contracted,
                unit_price,
                ..
            } = &row.terms
                && key == service_key
            {
                found = true;
                maximum =
                    maximum.checked_add(self.available_quantity(&row.id, *contracted)?.value())?;
                if let Some(saved) = history.get(row.id.as_str()) {
                    let current = Quantity::new(saved.current.ok_or(MeasurementError::History)?)?;
                    if current > *contracted
                        || amount(current, *unit_price)? != saved.current_amount
                    {
                        return Err(MeasurementError::History);
                    }
                    recognized = recognized.checked_add(current.value())?;
                }
            }
        }
        if !found {
            return Err(MeasurementError::InputLines);
        }
        physical_percent(Quantity::new(recognized)?, Quantity::new(maximum)?)
    }

    pub(super) fn validate_basis(&self) -> Result<(), MeasurementError> {
        if self.lines.is_empty()
            || self.lines.len() > MAX_LINES
            || self.reference.contract_version < 1
            || self.reference.budget_revision < 1
            || self.instruments.len() > MAX_INSTRUMENTS
            || self.regime == ContractRegime::DirectAdministration
            || match self.regime {
                ContractRegime::GlobalPrice => {
                    self.reference.global_plan_version.is_none_or(|v| v < 1)
                }
                _ => self.reference.global_plan_version.is_some(),
            }
        {
            return Err(MeasurementError::Instrument);
        }
        let mut instruments = BTreeSet::new();
        let mut last_date = None;
        for instrument in &self.instruments {
            if !instruments.insert(instrument.id)
                || last_date.is_some_and(|d| instrument.effective_on < d)
            {
                return Err(MeasurementError::Supplement);
            }
            last_date = Some(instrument.effective_on);
        }
        let (mut ids, mut stage_items, mut base_services) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let known_instruments = self
            .instruments
            .iter()
            .map(|x| (x.id, x))
            .collect::<BTreeMap<_, _>>();
        let mut applied_instruments = BTreeSet::new();
        for balance in &self.cancelled {
            if known_instruments.get(&balance.instrument.id) != Some(&&balance.instrument)
                || !self.lines.iter().any(|line| line.id == balance.line)
                || balance.amount.value().is_negative()
                || balance.quantity.is_some() == balance.item.is_some()
            {
                return Err(MeasurementError::Supplement);
            }
            applied_instruments.insert(balance.instrument.id);
        }
        for row in &self.lines {
            if !valid_name(&row.id, 1_000)
                || !valid_name(&row.group, 300)
                || !valid_name(&row.label, 900)
                || !ids.insert(row.id.as_str())
                || (row.terms.mode() == MeasurementMode::Global)
                    != (self.regime == ContractRegime::GlobalPrice)
                || row
                    .instrument
                    .as_ref()
                    .is_some_and(|i| known_instruments.get(&i.id) != Some(&i))
            {
                return Err(MeasurementError::Reconciliation);
            }
            if let Some(instrument) = row.instrument {
                applied_instruments.insert(instrument.id);
            }
            match &row.terms {
                MeasurementTerms::Unit { service_key, .. } => {
                    if !valid_name(service_key, 400)
                        || (row.instrument.is_none() && !base_services.insert(service_key.as_str()))
                    {
                        return Err(MeasurementError::Reconciliation);
                    }
                }
                MeasurementTerms::Global {
                    base,
                    acceptance,
                    items,
                } => {
                    if !valid_name(acceptance, 900)
                        || items.is_empty()
                        || items.len() > MAX_STAGE_ITEMS
                        || base.value().is_negative()
                    {
                        return Err(MeasurementError::Plan);
                    }
                    let total = items.iter().try_fold(zero(), |sum, part| {
                        if part.contracted.value().is_negative()
                            || !valid_name(&part.id, 400)
                            || !valid_name(&part.label, 900)
                            || !stage_items.insert(part.id.as_str())
                        {
                            return Err(MeasurementError::Plan);
                        }
                        add(sum, part.contracted)
                    })?;
                    if total != *base {
                        return Err(MeasurementError::Plan);
                    }
                }
                MeasurementTerms::Incidence {
                    contracted,
                    definition_version,
                    rate,
                    eligible_titles,
                    ..
                } => {
                    if *definition_version == 0
                        || checked_percent(*rate)?.is_zero()
                        || contracted.value().is_negative()
                        || eligible_titles.is_empty()
                        || eligible_titles.len() > 500
                    {
                        return Err(MeasurementError::Incidence);
                    }
                }
            }
        }
        if applied_instruments != instruments {
            return Err(MeasurementError::Supplement);
        }
        Ok(())
    }
}

pub fn physical_percent(
    recognized: Quantity,
    contracted: Quantity,
) -> Result<Percent, MeasurementError> {
    if recognized > contracted {
        return Err(DecimalError::InsufficientBalance.into());
    }
    if contracted.value().is_zero() {
        return Ok(Percent::new(ExactDecimal::ZERO)?);
    }
    Ok(Percent::new(
        recognized
            .value()
            .checked_mul(hundred())?
            .divide_rounded(contracted.value(), 6)?,
    )?)
}

pub fn unit_input(
    contracted: Quantity,
    unit: MeasureUnit,
    input: AccumulatedInput,
) -> Result<Quantity, MeasurementError> {
    match input {
        AccumulatedInput::Quantity {
            value,
            unit: input_unit,
        } if input_unit == unit => Ok(value),
        AccumulatedInput::Quantity { .. } => Err(MeasurementError::InputMode),
        AccumulatedInput::Percent { value } => {
            let factor = checked_percent(value)?.checked_div_exact(hundred())?;
            Quantity::new(contracted.value().checked_mul(factor)?).map_err(|err| {
                if matches!(err, DecimalError::Scale) {
                    MeasurementError::PercentageQuantity
                } else {
                    err.into()
                }
            })
        }
    }
}

fn valid_name(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.chars().count() <= max
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

fn unit_lines(work: &ContractWork) -> Vec<MeasurementBasisLine> {
    work.services()
        .iter()
        .map(|service| {
            let terms = if let Some(incidence) = &service.incidence {
                MeasurementTerms::Incidence {
                    contracted: incidence.amount,
                    definition_version: incidence.rule.version,
                    rate: incidence.rule.rate,
                    eligible_titles: incidence.rule.eligible_titles.clone(),
                    allow_percentage_bases: incidence.rule.allow_percentage_bases,
                }
            } else {
                MeasurementTerms::Unit {
                    service_key: service.budget_line_id.clone(),
                    contracted: service.quantity,
                    unit: service.unit,
                    unit_price: service.unit_price,
                    priced_on: service.priced_on,
                }
            };
            MeasurementBasisLine {
                id: format!("{}:servico:{}", work.work().id, service.budget_line_id),
                group: service.title.clone(),
                label: format!("{} · {}", service.item, service.description),
                instrument: None,
                terms,
            }
        })
        .collect()
}

fn global_lines(
    work: &ContractWork,
    plan: &GlobalPlan,
) -> Result<Vec<MeasurementBasisLine>, MeasurementError> {
    if work
        .services()
        .iter()
        .any(|service| service.incidence.is_some())
    {
        return Err(MeasurementError::MixedGlobalIncidence);
    }
    let services = work
        .services()
        .iter()
        .map(|s| (s.budget_line_id.as_str(), s))
        .collect::<BTreeMap<_, _>>();
    let mut used = BTreeSet::new();
    let mut stages = Vec::new();
    for (position, stage) in plan.stages.iter().enumerate() {
        if stage.group.work_id != work.work().id {
            continue;
        }
        if &stage.source != work.budget_link() || stage.items.is_empty() {
            return Err(MeasurementError::Plan);
        }
        let total = stage.items.iter().try_fold(zero(), |sum, item| {
            let service = services
                .get(item.service.id.as_str())
                .ok_or(MeasurementError::Plan)?;
            if !used.insert(item.service.id.as_str())
                || service.title != stage.group.group
                || service.item != item.service.code
                || service.description != item.service.description
                || service.stage != item.service.source_stage
                || service.amount != item.service.amount
            {
                return Err(MeasurementError::Plan);
            }
            add(sum, service.amount)
        })?;
        if total != stage.base_amount {
            return Err(MeasurementError::Plan);
        }
        stages.push(stage_basis(stage, position));
    }
    if stages.is_empty() || used.len() != services.len() {
        return Err(MeasurementError::Plan);
    }
    Ok(stages)
}

fn stage_basis(stage: &GlobalStage, position: usize) -> MeasurementBasisLine {
    MeasurementBasisLine {
        id: format!("{}:etapa:{}", stage.group.work_id, position),
        group: stage.group.group.clone(),
        label: stage.name.clone(),
        instrument: None,
        terms: MeasurementTerms::Global {
            base: stage.base_amount,
            acceptance: stage.acceptance.clone(),
            items: stage
                .items
                .iter()
                .map(|part| StageAllocationBasis {
                    id: part.service.id.clone(),
                    label: format!("{} · {}", part.service.code, part.service.description),
                    contracted: part.distributed_amount,
                })
                .collect(),
        },
    }
}
