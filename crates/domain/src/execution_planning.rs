//! EPG01/EPG02 e #26. A execução consulta uma versão aprovada do plano,
//! distinta do orçamento e do instrumento. Nenhuma posição é um lançamento.
use crate::{
    CivilDate, EntityId, EntityVersion,
    budgets::{BudgetSchedule, PeriodBasis},
    calendar::{Cadence, CalendarError, CalendarPolicy, schedule},
    contracts::{BudgetLink, Contract, ContractError, ContractRegime, InstrumentState},
    decimal::{
        AllocationWeight, CalculationPolicy, DecimalError, ExactDecimal, Money, Percent,
        allocate_money, allocate_percentages,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_PERIODS: usize = 10_000;

#[derive(Debug, thiserror::Error)]
pub enum PlanningError {
    #[error("Formalize o contrato e confira o orçamento de referência de cada obra.")]
    Contract,
    #[error("Configure etapas apenas para uma empreitada por preço global.")]
    Regime,
    #[error(
        "Crie uma etapa com critério de aceite e pelo menos um serviço para cada grupo. Inclua todos os serviços uma única vez."
    )]
    Structure,
    #[error(
        "Use o valor do contrato formalizado como base. O rateio interno não altera esse valor."
    )]
    Value,
    #[error(
        "A base já medida fica congelada. Use um instrumento formal para um suplemento separado."
    )]
    Frozen,
    #[error(
        "Concilie as datas e o calendário das propostas aprovadas. O cronograma original não pode reescrever essas informações."
    )]
    Original,
    #[error("Confira o intervalo, a quantidade de períodos mensais e a vigência do contrato.")]
    Periods,
    #[error("Preencha os percentuais de todos os períodos e feche 100% em cada grupo.")]
    Percentages,
    #[error("Informe um marco válido dentro do cronograma, sem repetir títulos.")]
    Milestones,
    #[error("Informe a memória de cálculo e o documento formal ao alterar o término planejado.")]
    Extension,
    #[error(
        "O primeiro período de cada grupo deve conter pelo menos o valor já executado. Distribua somente o saldo nos períodos seguintes."
    )]
    Executed,
    #[error(transparent)]
    Calendar(#[from] CalendarError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
    #[error(transparent)]
    ContractDomain(#[from] ContractError),
}

fn checked_text(value: &str, size: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.chars().count() <= size
        && !value.chars().any(char::is_control)
}

fn sum(items: impl IntoIterator<Item = ExactDecimal>) -> Result<ExactDecimal, DecimalError> {
    items
        .into_iter()
        .try_fold(ExactDecimal::ZERO, ExactDecimal::checked_add)
}

fn hundred() -> ExactDecimal {
    "100".parse().expect("constant")
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningGroupKey {
    pub work_id: EntityId,
    pub group: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningService {
    pub id: String,
    pub code: String,
    pub description: String,
    pub source_stage: String,
    pub amount: Money,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningGroup {
    pub key: PlanningGroupKey,
    pub source: BudgetLink,
    pub amount: Money,
    pub services: Vec<PlanningService>,
}

/// Extrai as bases do instrumento, nunca da edição corrente de um catálogo.
pub fn contract_groups(contract: &Contract) -> Result<Vec<PlanningGroup>, PlanningError> {
    if contract.instrument_state() != InstrumentState::Formalized {
        return Err(PlanningError::Contract);
    }
    let values = contract.values()?;
    if !values.all_works_linked || values.declared != values.calculated {
        return Err(PlanningError::Value);
    }
    let mut groups = BTreeMap::<PlanningGroupKey, PlanningGroup>::new();
    for (&work_id, work) in contract.works() {
        for service in work.services() {
            let key = PlanningGroupKey {
                work_id,
                group: service.title.clone(),
            };
            let group = groups.entry(key.clone()).or_insert_with(|| PlanningGroup {
                key,
                source: work.budget_link().clone(),
                amount: Money::new(ExactDecimal::ZERO).expect("constant"),
                services: Vec::new(),
            });
            group.amount = Money::new(group.amount.value().checked_add(service.amount.value())?)?;
            group.services.push(PlanningService {
                id: service.budget_line_id.clone(),
                code: service.item.clone(),
                description: service.description.clone(),
                source_stage: service.stage.clone(),
                amount: service.amount,
            });
        }
    }
    if groups.is_empty()
        || sum(groups.values().map(|g| g.amount.value()))? != values.declared.value()
    {
        return Err(PlanningError::Value);
    }
    Ok(groups.into_values().collect())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageInput {
    pub group: PlanningGroupKey,
    pub name: String,
    pub acceptance: String,
    pub items: Vec<StageItemInput>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageItemInput {
    pub service_id: String,
    /// Opcional; se preenchido, informar todos os pesos da etapa e fechar 100%.
    /// O peso é uma memória gerencial e não reprecifica o serviço.
    pub internal_percent: Option<Percent>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageItem {
    pub service: PlanningService,
    pub internal_percent: Option<Percent>,
    pub distributed_amount: Money,
    pub received_residual: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalStage {
    pub group: PlanningGroupKey,
    pub source: BudgetLink,
    pub name: String,
    pub acceptance: String,
    pub base_amount: Money,
    pub contract_percent: Option<Percent>,
    pub items: Vec<StageItem>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalPlan {
    pub calculation_policy: CalculationPolicy,
    pub amount: Money,
    pub stages: Vec<GlobalStage>,
}

impl GlobalPlan {
    pub fn prepare(
        regime: ContractRegime,
        groups: &[PlanningGroup],
        contract_value: Money,
        mut input: Vec<StageInput>,
    ) -> Result<Self, PlanningError> {
        if regime != ContractRegime::GlobalPrice {
            return Err(PlanningError::Regime);
        }
        if groups.is_empty() || groups.iter().any(|g| g.services.is_empty()) {
            return Err(PlanningError::Structure);
        }
        let mut unassigned: BTreeMap<_, BTreeMap<_, _>> = groups
            .iter()
            .map(|g| {
                (
                    &g.key,
                    g.services
                        .iter()
                        .enumerate()
                        .map(|(position, i)| (i.id.as_str(), (position as u32, i)))
                        .collect(),
                )
            })
            .collect();
        let sources: BTreeMap<_, _> = groups.iter().map(|g| (&g.key, &g.source)).collect();
        input.sort_by(|a, b| (&a.group, &a.name).cmp(&(&b.group, &b.name)));
        let mut names = BTreeSet::new();
        let mut stages = Vec::new();
        for stage in input {
            if !checked_text(&stage.name, 120)
                || !checked_text(&stage.acceptance, 500)
                || stage.items.is_empty()
                || !names.insert((stage.group.clone(), stage.name.clone()))
            {
                return Err(PlanningError::Structure);
            }
            let source = sources.get(&stage.group).ok_or(PlanningError::Structure)?;
            let group = unassigned
                .get_mut(&stage.group)
                .ok_or(PlanningError::Structure)?;
            let explicit = stage.items.iter().any(|i| i.internal_percent.is_some());
            let mut weights = Vec::new();
            let mut stage_services = BTreeMap::new();
            for item in stage.items {
                let (position, service) = group
                    .remove(item.service_id.as_str())
                    .ok_or(PlanningError::Structure)?;
                let weight = if explicit {
                    item.internal_percent
                        .ok_or(PlanningError::Percentages)?
                        .value()
                } else {
                    service.amount.value()
                };
                weights.push(AllocationWeight {
                    id: item.service_id,
                    position,
                    weight,
                });
                stage_services.insert(service.id.as_str(), (service, item.internal_percent));
            }
            let base_amount =
                Money::new(sum(stage_services.values().map(|(i, _)| i.amount.value()))?)?;
            let weight_total = sum(weights.iter().map(|w| w.weight))?;
            if explicit && weight_total != hundred() {
                return Err(PlanningError::Percentages);
            }
            if weight_total.is_zero() {
                // Uma etapa sem valor não tem proporção financeira; todas as parcelas são zero.
                weights
                    .iter_mut()
                    .for_each(|w| w.weight = ExactDecimal::ONE);
            }
            let items = allocate_money(base_amount, &weights)?
                .parts
                .into_iter()
                .map(|p| {
                    let (service, internal_percent) = stage_services[p.id.as_str()];
                    Ok(StageItem {
                        service: service.clone(),
                        internal_percent,
                        distributed_amount: Money::new(p.value)?,
                        received_residual: p.received_residual,
                    })
                })
                .collect::<Result<Vec<_>, DecimalError>>()?;
            stages.push(GlobalStage {
                group: stage.group,
                source: (*source).clone(),
                name: stage.name,
                acceptance: stage.acceptance,
                base_amount,
                contract_percent: None,
                items,
            });
        }
        if stages.is_empty() || unassigned.values().any(|items| !items.is_empty()) {
            return Err(PlanningError::Structure);
        }
        if sum(stages.iter().map(|st| st.base_amount.value()))? != contract_value.value() {
            return Err(PlanningError::Value);
        }
        if !contract_value.value().is_zero() {
            let weights = stages
                .iter()
                .enumerate()
                .map(|(i, stage)| AllocationWeight {
                    id: i.to_string(),
                    position: i as u32,
                    weight: stage.base_amount.value(),
                })
                .collect::<Vec<_>>();
            for (stage, weight) in stages.iter_mut().zip(allocate_percentages(&weights)?.parts) {
                stage.contract_percent = Some(Percent::new(weight.value)?);
            }
        }
        Ok(Self {
            calculation_policy: CalculationPolicy::default(),
            amount: contract_value,
            stages,
        })
    }

    /// A33 trocará a base disponível pelo snapshot identificado na primeira medição.
    pub fn freeze_for_measurement(self) -> FrozenGlobalPlan {
        FrozenGlobalPlan(self)
    }
}

/// A base usada para calcular um acumulado não é editável. A40 poderá adicionar
/// um lote suplementar distinto, sem trocar o denominador de uma etapa existente.
pub struct FrozenGlobalPlan(GlobalPlan);

/// Construção de uma camada adicional para a futura formalização da issue 40.
/// O identificador deve vir do instrumento autorizado, nunca do navegador.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalPlanSupplement {
    pub formal_instrument: EntityId,
    pub instrument_version: EntityVersion,
    pub plan: GlobalPlan,
}

impl FrozenGlobalPlan {
    pub fn base(&self) -> &GlobalPlan {
        &self.0
    }

    pub fn replace_base(&self, _: GlobalPlan) -> Result<(), PlanningError> {
        Err(PlanningError::Frozen)
    }

    pub fn supplemental_plan(
        &self,
        formal_instrument: EntityId,
        instrument_version: EntityVersion,
        supplement: GlobalPlan,
    ) -> Result<GlobalPlanSupplement, PlanningError> {
        let original: BTreeSet<_> = self.0.stages.iter().map(|s| (&s.group, &s.name)).collect();
        if supplement.stages.is_empty()
            || supplement
                .stages
                .iter()
                .any(|s| original.contains(&(&s.group, &s.name)))
        {
            return Err(PlanningError::Frozen);
        }
        Ok(GlobalPlanSupplement {
            formal_instrument,
            instrument_version,
            plan: supplement,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GroupShares {
    pub group: PlanningGroupKey,
    pub percentages: Vec<Percent>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Milestone {
    pub name: String,
    pub on: CivilDate,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionMemo {
    pub document_id: EntityId,
    pub document_version: EntityVersion,
    pub memory: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionEvidence {
    pub document_id: EntityId,
    pub document_version: EntityVersion,
    pub memory: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningScheduleInput {
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub effective_on: CivilDate,
    pub calendar: CalendarPolicy,
    pub groups: Vec<GroupShares>,
    pub milestones: Vec<Milestone>,
    pub extension: Option<ExtensionMemo>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningPeriod {
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub days: u32,
    pub residual_period: bool,
    pub amount: Money,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GroupPeriodShare {
    pub percentage: Percent,
    pub amount: Money,
    pub received_residual: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledGroup {
    pub key: PlanningGroupKey,
    pub source: BudgetLink,
    pub total: Money,
    pub periods: Vec<GroupPeriodShare>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningSchedule {
    pub calculation_policy: CalculationPolicy,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub effective_on: CivilDate,
    pub calendar: CalendarPolicy,
    pub total: Money,
    pub groups: Vec<ScheduledGroup>,
    pub periods: Vec<PlanningPeriod>,
    pub milestones: Vec<Milestone>,
    pub extension: Option<ExtensionEvidence>,
    /// Presente nas reprogramações com execução, aditivo ou pausa anteriores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reprogramming: Option<ReprogrammingMemory>,
}

/// CR-01. O que já aconteceu e foi formalizado antes de replanejar o saldo.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReprogrammingMemory {
    pub executed: Vec<ExecutedGroup>,
    pub amendments: Vec<AppliedAct>,
    pub pauses: Vec<AppliedAct>,
    /// Término formal por obra, com aditivos e pausas aplicados uma vez.
    pub formal_ends: Vec<(EntityId, CivilDate)>,
    pub valid_until: Option<CivilDate>,
    pub previous_version: i64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutedGroup {
    pub group: PlanningGroupKey,
    pub amount: Money,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AppliedAct {
    pub id: EntityId,
    pub label: String,
    pub added_days: u32,
}

impl ReprogrammingMemory {
    fn is_empty(&self) -> bool {
        self.executed.is_empty() && self.amendments.is_empty() && self.pauses.is_empty()
    }
}

impl PlanningSchedule {
    pub fn original(
        groups: &[PlanningGroup],
        schedules: &BTreeMap<EntityId, BudgetSchedule>,
    ) -> Result<Self, PlanningError> {
        let exemplar = schedules.values().next().ok_or(PlanningError::Original)?;
        let anchor = exemplar.starts_on;
        let deadline = exemplar.deadline_days;
        let basis = exemplar.basis;
        if schedules.values().any(|s| {
            s.starts_on != anchor
                || s.deadline_days != deadline
                || s.basis != basis
                || s.periods.len() > MAX_PERIODS
                || s.validate().is_err()
        }) {
            return Err(PlanningError::Original);
        }
        let calendar = match basis {
            PeriodBasis::Fixed30Days => CalendarPolicy::FixedDays,
            PeriodBasis::CivilMonths => CalendarPolicy::Civil,
        };
        let weights = groups
            .iter()
            .map(|group| {
                let source = schedules
                    .get(&group.key.work_id)
                    .ok_or(PlanningError::Original)?;
                let mut periods = source.periods.iter().collect::<Vec<_>>();
                periods.sort_by_key(|p| p.position);
                Ok(GroupShares {
                    group: group.key.clone(),
                    percentages: periods.into_iter().map(|p| p.percentage).collect(),
                })
            })
            .collect::<Result<Vec<_>, PlanningError>>()?;
        Self::build(
            groups,
            PlanningScheduleInput {
                starts_on: anchor,
                ends_on: crate::calendar::execution_end(anchor, deadline)?,
                effective_on: anchor,
                calendar,
                groups: weights,
                milestones: vec![],
                extension: None,
            },
            None,
        )
    }

    pub fn revised(
        groups: &[PlanningGroup],
        approved_base: &Self,
        is_original: bool,
        valid_from: CivilDate,
        valid_to: CivilDate,
        input: PlanningScheduleInput,
        authorized_document_sha256: Option<String>,
    ) -> Result<Self, PlanningError> {
        Self::reprogrammed(
            groups,
            (approved_base, is_original),
            (valid_from, valid_to),
            input,
            authorized_document_sha256,
            ReprogrammingMemory::default(),
        )
    }

    /// Reprogramação com execução reconhecida. `memory` vem do servidor.
    pub fn reprogrammed(
        groups: &[PlanningGroup],
        (approved_base, is_original): (&Self, bool),
        (valid_from, valid_to): (CivilDate, CivilDate),
        input: PlanningScheduleInput,
        authorized_document_sha256: Option<String>,
        memory: ReprogrammingMemory,
    ) -> Result<Self, PlanningError> {
        if input.starts_on < valid_from
            || input.ends_on > valid_to
            || input.effective_on < valid_from
            || (!is_original && input.effective_on < approved_base.effective_on)
        {
            return Err(PlanningError::Periods);
        }
        if input.ends_on != approved_base.ends_on && input.extension.is_none() {
            return Err(PlanningError::Extension);
        }
        let extension = match (&input.extension, authorized_document_sha256) {
            (None, None) => None,
            (Some(memo), Some(sha256))
                if checked_text(&memo.memory, 2_000)
                    && sha256.len() == 64
                    && sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                Some(ExtensionEvidence {
                    document_id: memo.document_id,
                    document_version: memo.document_version,
                    memory: memo.memory.clone(),
                    sha256,
                })
            }
            _ => return Err(PlanningError::Extension),
        };
        let mut schedule = Self::build(groups, input, extension)?;
        for executed in &memory.executed {
            let planned = schedule
                .groups
                .iter()
                .find(|g| g.key == executed.group)
                .and_then(|g| g.periods.first())
                .ok_or(PlanningError::Executed)?;
            // O executado ocupa o primeiro período. Não pode ser espalhado
            // de novo pelo saldo que ainda será produzido.
            if planned.amount < executed.amount {
                return Err(PlanningError::Executed);
            }
        }
        if !memory.is_empty() {
            schedule.reprogramming = Some(memory);
        }
        Ok(schedule)
    }

    fn build(
        groups: &[PlanningGroup],
        input: PlanningScheduleInput,
        extension: Option<ExtensionEvidence>,
    ) -> Result<Self, PlanningError> {
        if input.starts_on >= input.ends_on
            || input.effective_on > input.ends_on
            || input.ends_on
                > crate::calendar::advance(
                    input.starts_on,
                    input.calendar,
                    Cadence::Monthly,
                    MAX_PERIODS as u32,
                )
                .unwrap_or(input.ends_on)
        {
            return Err(PlanningError::Periods);
        }
        let mut periods = schedule(
            input.starts_on,
            input.ends_on,
            input.calendar,
            Cadence::Monthly,
        )?
        .into_iter()
        .map(|p| PlanningPeriod {
            starts_on: p.start,
            ends_on: p.end,
            days: p.days,
            residual_period: p.residual,
            amount: Money::new(ExactDecimal::ZERO).expect("constant"),
        })
        .collect::<Vec<_>>();
        if periods.len() > MAX_PERIODS || groups.is_empty() || groups.len() != input.groups.len() {
            return Err(PlanningError::Percentages);
        }
        let mut input_by_group = BTreeMap::new();
        for shares in input.groups {
            if input_by_group
                .insert(shares.group, shares.percentages)
                .is_some()
            {
                return Err(PlanningError::Percentages);
            }
        }
        let mut scheduled = Vec::new();
        for group in groups {
            let weights = input_by_group
                .remove(&group.key)
                .ok_or(PlanningError::Percentages)?;
            if weights.len() != periods.len()
                || sum(weights.iter().map(|v| v.value()))? != hundred()
            {
                return Err(PlanningError::Percentages);
            }
            let shares = weights
                .iter()
                .enumerate()
                .map(|(i, p)| AllocationWeight {
                    id: i.to_string(),
                    position: i as u32,
                    weight: p.value(),
                })
                .collect::<Vec<_>>();
            let parts = allocate_money(group.amount, &shares)?.parts;
            let mut group_periods = Vec::new();
            for ((period, part), percentage) in periods.iter_mut().zip(parts).zip(weights) {
                period.amount = Money::new(period.amount.value().checked_add(part.value)?)?;
                group_periods.push(GroupPeriodShare {
                    percentage,
                    amount: Money::new(part.value)?,
                    received_residual: part.received_residual,
                });
            }
            scheduled.push(ScheduledGroup {
                key: group.key.clone(),
                source: group.source.clone(),
                total: group.amount,
                periods: group_periods,
            });
        }
        let total = Money::new(sum(groups.iter().map(|g| g.amount.value()))?)?;
        if sum(periods.iter().map(|p| p.amount.value()))? != total.value() {
            return Err(PlanningError::Value);
        }
        let mut seen = BTreeSet::new();
        if input.milestones.len() > 200
            || input.milestones.iter().any(|m| {
                !checked_text(&m.name, 120)
                    || m.on < input.starts_on
                    || m.on > input.ends_on
                    || !seen.insert(m.name.as_str())
            })
        {
            return Err(PlanningError::Milestones);
        }
        Ok(Self {
            calculation_policy: CalculationPolicy::default(),
            starts_on: input.starts_on,
            ends_on: input.ends_on,
            effective_on: input.effective_on,
            calendar: input.calendar,
            groups: scheduled,
            periods,
            total,
            milestones: input.milestones,
            extension,
            reprogramming: None,
        })
    }
}

#[cfg(test)]
mod tests;
