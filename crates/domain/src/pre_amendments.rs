//! RT-03 e AD-01 a AD-04. A memória da proposta não altera o contrato.
use crate::{
    CivilDate, EntityId, EntityVersion,
    access::MonetaryImpact,
    calendar::days_between,
    contracts::{AdjustmentMode, AdjustmentPolicy, Contract, ContractRegime, InstrumentState},
    decimal::{DecimalError, ExactDecimal, Money, Percent, Quantity, UnitPrice},
    measurement_review::{EvidenceDocument, valid_text},
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_WORKS: usize = 24;
const MAX_GROUPS: usize = 100;
const MAX_LINES: usize = 500;
const MAX_DOCUMENTS: usize = 30;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Deadline,
    Reduction,
    Increase,
    Mixed,
}

impl Route {
    pub const ALL: [Self; 4] = [Self::Deadline, Self::Reduction, Self::Increase, Self::Mixed];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Deadline => "Somente prazo",
            Self::Reduction => "Supressão",
            Self::Increase => "Acréscimo",
            Self::Mixed => "Mista com acréscimo",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Deadline => "deadline",
            Self::Reduction => "reduction",
            Self::Increase => "increase",
            Self::Mixed => "mixed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmendmentState {
    Review,
    Pending,
    Released,
    Rejected,
    Inactive,
    Incorporated,
}

impl AmendmentState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Review => "Em conferência",
            Self::Pending => "Em aprovação",
            Self::Released => "Proposta liberada",
            Self::Rejected => "Rejeitada",
            Self::Inactive => "Inativa",
            Self::Incorporated => "Incorporada",
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::Pending => "pending",
            Self::Released => "released",
            Self::Rejected => "rejected",
            Self::Inactive => "inactive",
            Self::Incorporated => "incorporated",
        }
    }
    /// O instrumento da etapa 40 precisa ainda vincular a versão vigente.
    pub const fn eligible_for_instrument(self) -> bool {
        matches!(self, Self::Released)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum QuantityEntry {
    Delta(ExactDecimal),
    Result(Quantity),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceComponent {
    pub label: String,
    pub unit_amount: UnitPrice,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewService {
    pub code: String,
    pub description: String,
    pub unit: MeasureUnit,
    pub quantity: Quantity,
    pub unit_price: UnitPrice,
    pub priced_on: CivilDate,
    pub index_source: Option<String>,
    pub components: Vec<PriceComponent>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LineChange {
    Quantity {
        service: String,
        entry: QuantityEntry,
    },
    NewService(NewService),
    Continuous {
        service: String,
        /// Base monetária e dias são demonstrados pela memória anexada e
        /// reconciliaremos a base contra o próprio serviço contratual.
        basis_from: CivilDate,
        basis_to: CivilDate,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupChange {
    pub work: EntityId,
    pub group: String,
    pub location: String,
    pub reason: String,
    pub solution: String,
    pub consequences: String,
    pub lines: Vec<LineChange>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeadlineChange {
    pub work: EntityId,
    pub new_execution_end: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeChange {
    pub execution: Vec<DeadlineChange>,
    pub new_valid_until: Option<CivilDate>,
    pub reason: String,
    pub memory: EvidenceDocument,
    pub updated_schedule: Option<EvidenceDocument>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalInput {
    pub on: CivilDate,
    pub title: String,
    pub reason: String,
    pub declared_delta: Money,
    pub groups: Vec<GroupChange>,
    pub time: Option<TimeChange>,
    pub documents: Vec<EvidenceDocument>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeadlineBase {
    pub starts: CivilDate,
    pub original_end: CivilDate,
    pub formal_end: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeadlineMemory {
    pub work: EntityId,
    pub starts: CivilDate,
    pub original_end: CivilDate,
    pub previous_end: CivilDate,
    pub proposed_end: CivilDate,
    pub original_days: u32,
    pub previous_days: u32,
    pub added_days: u32,
    pub proposed_days: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LineMemory {
    pub work: EntityId,
    pub group: String,
    pub service: String,
    pub label: String,
    pub mode: String,
    pub unit: MeasureUnit,
    pub price_on: CivilDate,
    pub unit_price: UnitPrice,
    pub before_quantity: Quantity,
    pub after_quantity: Quantity,
    pub delta_quantity: ExactDecimal,
    pub before: Money,
    pub after: Money,
    pub delta: Money,
    pub recognized_floor: ExactDecimal,
    pub proportional_days: Option<(u32, u32)>,
    pub proportional_quantity: Option<Quantity>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProposalCalculation {
    pub route: Route,
    pub impact: MonetaryImpact,
    pub current_total: Money,
    pub proposed_total: Money,
    pub net_change: Money,
    pub declared_delta: Money,
    pub declared_difference: Money,
    pub increase_percent: Option<Percent>,
    pub reduction_percent: Option<Percent>,
    pub previous_valid_until: CivilDate,
    pub proposed_valid_until: CivilDate,
    pub validity_added_days: u32,
    pub works: BTreeSet<EntityId>,
    pub deadlines: Vec<DeadlineMemory>,
    pub lines: Vec<LineMemory>,
}

impl ProposalCalculation {
    pub fn authority_days(&self) -> u32 {
        self.deadlines
            .iter()
            .map(|end| end.added_days)
            .chain([self.validity_added_days])
            .max()
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRule {
    pub route: Route,
    pub second_from_amount: Option<Money>,
    pub second_from_percent: Option<Percent>,
    pub second_from_days: Option<u32>,
    pub always_two: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangePolicy {
    pub regime: ContractRegime,
    pub rules: Vec<RouteRule>,
}

impl ChangePolicy {
    pub fn valid(&self) -> bool {
        self.rules.len() == Route::ALL.len()
            && self.rules.iter().all(|r| {
                r.second_from_amount
                    .is_none_or(|v| !v.value().is_negative())
            })
            && self.rules.iter().map(|r| r.route).collect::<BTreeSet<_>>()
                == BTreeSet::from(Route::ALL)
    }

    pub fn required(
        &self,
        regime: ContractRegime,
        calc: &ProposalCalculation,
    ) -> Result<u8, ChangeError> {
        if self.regime != regime || !self.valid() {
            return Err(ChangeError::Policy);
        }
        let rule = self
            .rules
            .iter()
            .find(|r| r.route == calc.route)
            .ok_or(ChangeError::Policy)?;
        let percent = calc.increase_percent.max(calc.reduction_percent);
        let percentage_exceeded = rule.second_from_percent.is_some_and(|threshold| {
            percent.is_some_and(|p| p >= threshold)
                || (percent.is_none() && !calc.impact.authority_amount().value().is_zero())
        });
        Ok(
            if rule.always_two
                || percentage_exceeded
                || rule
                    .second_from_amount
                    .is_some_and(|v| calc.impact.authority_amount() >= v)
                || rule
                    .second_from_days
                    .is_some_and(|v| calc.authority_days() >= v)
            {
                2
            } else {
                1
            },
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ChangeError {
    #[error("Selecione o instrumento formalizado e as obras vinculadas.")]
    Contract,
    #[error("Informe assunto, motivo, data e pelo menos uma alteração ou prorrogação.")]
    Header,
    #[error("Cada grupo alterado precisa de local, motivo, solução e consequências.")]
    Group,
    #[error(
        "Use o serviço da própria obra e grupo. Uma mesma base não pode ser contada como quantidade e também como prorrogação."
    )]
    Service,
    #[error(
        "Use uma única alteração por serviço. Quantidade resultante e delta devem ser compatíveis."
    )]
    Quantity,
    #[error(
        "A supressão não pode reduzir a quantidade abaixo da execução reconhecida. Trate primeiro a medição pelo procedimento de correção."
    )]
    Recognized,
    #[error("Confira código, descrição, composição, quantidade e data do preço do novo serviço.")]
    NewService,
    #[error(
        "A base contém incidência vinculada. A alteração desta base exige proposta sem recalcular ou cobrar duas vezes o percentual."
    )]
    Incidence,
    #[error(
        "Confira os prazos anteriores, as novas datas, o cronograma atualizado e a memória proporcional."
    )]
    Time,
    #[error(
        "Configure as quatro rotas da política para o regime deste contrato antes de solicitar aprovação."
    )]
    Policy,
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

fn zero() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero")
}

fn line_total(quantity: Quantity, unit_price: UnitPrice) -> Result<Money, DecimalError> {
    Money::new(
        quantity
            .value()
            .checked_mul(unit_price.value())?
            .truncate(2)?,
    )
}

fn ratio_percent(value: Money, base: Money) -> Result<Option<Percent>, ChangeError> {
    if base.value().is_zero() {
        return Ok(None);
    }
    let hundred: ExactDecimal = "100".parse()?;
    Ok(Some(Percent::new(
        value
            .value()
            .checked_mul(hundred)?
            .divide_rounded(base.value(), 6)?,
    )?))
}

fn duration(from: CivilDate, to: CivilDate) -> Result<u32, ChangeError> {
    days_between(from, to).map_err(|_| ChangeError::Time)
}

fn group_valid(group: &GroupChange) -> bool {
    valid_text(&group.group, 1, 180)
        && [
            (&group.location, 300),
            (&group.reason, 800),
            (&group.solution, 800),
            (&group.consequences, 800),
        ]
        .into_iter()
        .all(|(v, limit)| valid_text(v, 2, limit))
        && !group.lines.is_empty()
}

fn line_id(change: &LineChange) -> &str {
    match change {
        LineChange::Quantity { service, .. } | LineChange::Continuous { service, .. } => service,
        LineChange::NewService(v) => &v.code,
    }
}

pub fn proposed_works(
    input: &ProposalInput,
    contract: &Contract,
) -> Result<BTreeSet<EntityId>, ChangeError> {
    let mut works = input.groups.iter().map(|g| g.work).collect::<BTreeSet<_>>();
    if let Some(time) = &input.time {
        works.extend(time.execution.iter().map(|v| v.work));
        if time.new_valid_until.is_some() {
            works.extend(contract.draft().work_allocations.iter().map(|w| w.work.id));
        }
    }
    let linked = contract
        .draft()
        .work_allocations
        .iter()
        .map(|w| w.work.id)
        .collect::<BTreeSet<_>>();
    if works.is_empty() || works.len() > MAX_WORKS || !works.is_subset(&linked) {
        return Err(ChangeError::Contract);
    }
    Ok(works)
}

fn time_memory(
    time: Option<&TimeChange>,
    baseline: &BTreeMap<EntityId, DeadlineBase>,
    validity: CivilDate,
) -> Result<(CivilDate, u32, Vec<DeadlineMemory>), ChangeError> {
    let Some(t) = time else {
        return Ok((validity, 0, vec![]));
    };
    let new_validity = t.new_valid_until.unwrap_or(validity);
    if new_validity < validity
        || (t.execution.is_empty() && new_validity == validity)
        || !valid_text(&t.reason, 2, 1000)
        || (t.new_valid_until.is_some() && new_validity == validity)
        || (!t.execution.is_empty() && t.updated_schedule.is_none())
        || (t.execution.is_empty() && t.updated_schedule.is_some())
        || t.updated_schedule == Some(t.memory)
    {
        return Err(ChangeError::Time);
    }
    let mut result = BTreeMap::new();
    for change in &t.execution {
        let base = baseline.get(&change.work).ok_or(ChangeError::Time)?;
        let days = duration(base.formal_end, change.new_execution_end)?;
        if days == 0 || change.new_execution_end > new_validity {
            return Err(ChangeError::Time);
        }
        let next = DeadlineMemory {
            work: change.work,
            starts: base.starts,
            original_end: base.original_end,
            previous_end: base.formal_end,
            proposed_end: change.new_execution_end,
            original_days: duration(base.starts, base.original_end)?,
            previous_days: duration(base.starts, base.formal_end)?,
            added_days: days,
            proposed_days: duration(base.starts, change.new_execution_end)?,
        };
        if result.insert(change.work, next).is_some() {
            return Err(ChangeError::Time);
        }
    }
    Ok((
        new_validity,
        duration(validity, new_validity)?,
        result.into_values().collect(),
    ))
}

/// `recognized` vem exclusivamente do último snapshot definitivo do servidor.
pub fn calculate(
    contract: &Contract,
    input: &ProposalInput,
    deadlines: &BTreeMap<EntityId, DeadlineBase>,
    recognized: &BTreeMap<(EntityId, String), ExactDecimal>,
) -> Result<ProposalCalculation, ChangeError> {
    let draft = contract.draft();
    if contract.instrument_state() != InstrumentState::Formalized {
        return Err(ChangeError::Contract);
    }
    if !valid_text(&input.title, 2, 180)
        || !valid_text(&input.reason, 2, 1000)
        || input.on < draft.dates.valid_from
        || input.on > draft.dates.valid_to
        || input.groups.len() > MAX_GROUPS
        || input.documents.len() > MAX_DOCUMENTS
        || input.groups.iter().map(|p| p.lines.len()).sum::<usize>() > MAX_LINES
    {
        return Err(ChangeError::Header);
    }
    let works = proposed_works(input, contract)?;
    let (proposed_valid_until, validity_added_days, new_deadlines) =
        time_memory(input.time.as_ref(), deadlines, draft.dates.valid_to)?;
    let mut seen_groups = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    let mut increase = ExactDecimal::ZERO;
    let mut decrease = ExactDecimal::ZERO;
    let mut has_increase = false;
    let mut has_reduction = false;
    for group in &input.groups {
        if !group_valid(group) || !seen_groups.insert((group.work, group.group.as_str())) {
            return Err(ChangeError::Group);
        }
        let work = contract
            .works()
            .get(&group.work)
            .ok_or(ChangeError::Contract)?;
        // Não usar preço de uma linha percentual como preço unitário. Uma
        // mudança em título ligado a incidência precisa tratar essas bases
        // em conjunto, que é parte do instrumento econômico posterior.
        if work.services().iter().any(|s| {
            s.incidence
                .as_ref()
                .is_some_and(|i| i.rule.eligible_titles.contains(&group.group))
        }) {
            return Err(ChangeError::Incidence);
        }
        for change in &group.lines {
            let id = line_id(change);
            if !valid_text(id, 1, 120) || !seen.insert((group.work, id.to_lowercase())) {
                return Err(ChangeError::Service);
            }
            let old = work.services().iter().find(|s| s.budget_line_id == id);
            let recognized_floor = recognized
                .get(&(group.work, id.to_owned()))
                .copied()
                .unwrap_or(ExactDecimal::ZERO);
            let mut line = match change {
                LineChange::NewService(new) => {
                    if old.is_some()
                        || work.services().iter().any(|s| {
                            s.item.eq_ignore_ascii_case(&new.code)
                                || s.budget_line_id.eq_ignore_ascii_case(&new.code)
                        })
                    {
                        return Err(ChangeError::NewService);
                    }
                    let sum = new
                        .components
                        .iter()
                        .try_fold(ExactDecimal::ZERO, |total, c| {
                            total.checked_add(c.unit_amount.value())
                        })?;
                    if !valid_text(&new.description, 2, 400)
                        || new.quantity.value().is_zero()
                        || new.priced_on > input.on
                        || new.components.is_empty()
                        || new.components.len() > 25
                        || new
                            .index_source
                            .as_ref()
                            .is_some_and(|s| !valid_text(s, 2, 180))
                        || (new.index_source.is_none()
                            && matches!(
                                draft.policies.adjustment,
                                AdjustmentPolicy::Index {
                                    mode: AdjustmentMode::PerService,
                                    ..
                                }
                            ))
                        || new.components.iter().any(|c| !valid_text(&c.label, 2, 120))
                        || sum != new.unit_price.value()
                    {
                        return Err(ChangeError::NewService);
                    }
                    let amount = line_total(new.quantity, new.unit_price)?;
                    has_increase = true;
                    LineMemory {
                        work: group.work,
                        group: group.group.clone(),
                        service: new.code.clone(),
                        label: new.description.clone(),
                        mode: "novo serviço".into(),
                        unit: new.unit,
                        price_on: new.priced_on,
                        unit_price: new.unit_price,
                        before_quantity: Quantity::new(ExactDecimal::ZERO)?,
                        after_quantity: new.quantity,
                        delta_quantity: new.quantity.value(),
                        before: zero(),
                        after: amount,
                        delta: amount,
                        recognized_floor,
                        proportional_days: None,
                        proportional_quantity: None,
                    }
                }
                other => {
                    let old = old
                        .filter(|s| s.title == group.group && s.incidence.is_none())
                        .ok_or(ChangeError::Service)?;
                    let mut line = LineMemory {
                        work: group.work,
                        group: group.group.clone(),
                        service: id.to_owned(),
                        label: old.description.clone(),
                        mode: "alteração de quantidade".into(),
                        unit: old.unit,
                        price_on: old.priced_on,
                        unit_price: old.unit_price,
                        before_quantity: old.quantity,
                        after_quantity: old.quantity,
                        delta_quantity: ExactDecimal::ZERO,
                        before: old.amount,
                        after: old.amount,
                        delta: zero(),
                        recognized_floor,
                        proportional_days: None,
                        proportional_quantity: None,
                    };
                    match other {
                        LineChange::Quantity { entry, .. } => {
                            line.after_quantity = match *entry {
                                QuantityEntry::Delta(v) => {
                                    if v.scale() > 6 {
                                        return Err(ChangeError::Quantity);
                                    }
                                    Quantity::new(old.quantity.value().checked_add(v)?)?
                                }
                                QuantityEntry::Result(v) => v,
                            };
                            line.delta_quantity = line
                                .after_quantity
                                .value()
                                .checked_sub(old.quantity.value())?;
                            if line.delta_quantity.is_zero() {
                                return Err(ChangeError::Quantity);
                            }
                            if line.after_quantity.value() < recognized_floor {
                                return Err(ChangeError::Recognized);
                            }
                            has_reduction |= line.delta_quantity.is_negative();
                            has_increase |= !line.delta_quantity.is_negative();
                            line.after = line_total(line.after_quantity, line.unit_price)?;
                        }
                        LineChange::Continuous {
                            basis_from,
                            basis_to,
                            ..
                        } => {
                            let end = new_deadlines
                                .iter()
                                .find(|e| e.work == group.work)
                                .ok_or(ChangeError::Time)?;
                            let from = duration(*basis_from, *basis_to)?;
                            if *basis_from != end.starts
                                || *basis_to != end.previous_end
                                || from == 0
                            {
                                return Err(ChangeError::Time);
                            }
                            let days: ExactDecimal = end.added_days.to_string().parse()?;
                            let base_days: ExactDecimal = from.to_string().parse()?;
                            let amount = old
                                .amount
                                .value()
                                .checked_mul(days)?
                                .divide_truncated(base_days, 2)?;
                            line.after = Money::new(old.amount.value().checked_add(amount)?)?;
                            line.mode = "prorrogação de serviço contínuo".into();
                            line.proportional_days = Some((from, end.added_days));
                            line.proportional_quantity = Some(Quantity::new(
                                old.quantity
                                    .value()
                                    .checked_mul(days)?
                                    .divide_truncated(base_days, 6)?,
                            )?);
                            has_increase |= !amount.is_zero()
                                || line
                                    .proportional_quantity
                                    .is_some_and(|q| !q.value().is_zero());
                        }
                        LineChange::NewService(_) => unreachable!(),
                    }
                    line
                }
            };
            line.delta = Money::new(line.after.value().checked_sub(line.before.value())?)?;
            if line.delta.value().is_negative() {
                decrease = decrease.checked_sub(line.delta.value())?;
            } else {
                increase = increase.checked_add(line.delta.value())?;
            }
            result.push(line);
        }
    }
    let route = match (has_increase, has_reduction) {
        (false, false) => Route::Deadline,
        (true, false) => Route::Increase,
        (false, true) => Route::Reduction,
        (true, true) => Route::Mixed,
    };
    if result.is_empty() && new_deadlines.is_empty() && validity_added_days == 0 {
        return Err(ChangeError::Header);
    }
    let increase = Money::new(increase)?;
    let decrease = Money::new(decrease)?;
    let impact = MonetaryImpact::new(increase, decrease).map_err(|_| ChangeError::Policy)?;
    // O valor do instrumento vigente é a base de alçada. As parcelas
    // calculadas são os deltas em seus próprios serviços, não nova contratação.
    let current_total = draft.declared_value;
    let net_change = Money::new(increase.value().checked_sub(decrease.value())?)?;
    let proposed_total = Money::new(current_total.value().checked_add(net_change.value())?)?;
    if proposed_total.value().is_negative() {
        return Err(ChangeError::Quantity);
    }
    Ok(ProposalCalculation {
        route,
        impact,
        current_total,
        proposed_total,
        net_change,
        declared_delta: input.declared_delta,
        declared_difference: Money::new(
            input
                .declared_delta
                .value()
                .checked_sub(net_change.value())?,
        )?,
        increase_percent: ratio_percent(increase, current_total)?,
        reduction_percent: ratio_percent(decrease, current_total)?,
        previous_valid_until: draft.dates.valid_to,
        proposed_valid_until,
        validity_added_days,
        works,
        deadlines: new_deadlines,
        lines: result,
    })
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PolicyProof {
    pub version: EntityVersion,
    pub route: Route,
    pub required: u8,
}

#[cfg(test)]
mod tests;
