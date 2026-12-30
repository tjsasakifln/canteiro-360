//! Congelamento de serviços e incidências da revisão aprovada (CT-07 a CT-09).
use super::{ContractError, TenantRef, hundred, text_is_valid};
use crate::{
    CivilDate, EntityId, TenantId,
    budget_lifecycle::PriceAdjustment,
    budgets::{BudgetLine, BudgetRevision, BudgetState},
    decimal::{CalculationPolicy, ExactDecimal, Money, Percent, Quantity, UnitPrice},
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_INCIDENCES: usize = 500;
const MAX_ELIGIBLE_TITLES: usize = 500;

/// O serviço carrega a aprovação efetiva, sua revisão e seu hash do banco,
/// com autorização de empresa, obra e escopo. Não aceitar esses dados do cliente.
#[derive(Clone, Debug)]
pub struct ApprovedBudgetSource<'a> {
    pub tenant: TenantId,
    pub scope: EntityId,
    pub approval_id: EntityId,
    pub approved_hash: String,
    pub revision: &'a BudgetRevision,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetLink {
    pub scope: EntityId,
    pub budget_id: String,
    pub revision: u32,
    pub variation_id: String,
    pub approval_id: EntityId,
    pub approved_hash: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ServicePriceOrigin {
    PublishedCatalog { catalog_id: String, edition: u32 },
    JustifiedBudgetPrice { justification: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidenceInput {
    pub service_id: String,
    pub version: u32,
    pub rate: Percent,
    pub eligible_titles: Vec<String>,
    /// Só inclui outras incidências se os títulos que as contêm forem
    /// explicitamente selecionados e a dependência for acíclica.
    pub allow_percentage_bases: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidenceExclusion {
    OwnIncidence,
    Adjustments,
    Taxes,
    Retentions,
    Advances,
    UnrecognizedAmounts,
    NonSelectedTitles,
    OtherPercentageServices,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidenceTitle {
    pub title: String,
    pub base_value: Money,
    pub included_incidence_services: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncidenceCalculation {
    pub rule: IncidenceInput,
    pub ordered_position: u32,
    pub base: Vec<IncidenceTitle>,
    pub excluded: BTreeSet<IncidenceExclusion>,
    pub base_value: Money,
    pub amount: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractService {
    pub budget_line_id: String,
    pub title: String,
    pub stage: String,
    pub substage: String,
    pub item: String,
    pub description: String,
    pub quantity: Quantity,
    pub unit: MeasureUnit,
    pub unit_price: UnitPrice,
    pub priced_on: CivilDate,
    pub origin: ServicePriceOrigin,
    pub price_adjustment: Option<PriceAdjustment>,
    pub amount: Money,
    pub incidence: Option<IncidenceCalculation>,
}

/// Uma cópia materializada e não editável da fonte aprovada, dentro da obra.
/// Deserializar unicamente informações persistidas por comandos autorizados.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractWork {
    work: TenantRef,
    budget_link: BudgetLink,
    scope_description: String,
    calculation_policy: CalculationPolicy,
    pub(super) services: Vec<ContractService>,
    pub(super) total: Money,
}

/// Insumos para cálculo no mesmo título de um orçamento. Bases comuns e
/// componentes percentuais ficam separados para não incluir estes por padrão.
#[derive(Default)]
struct TitleBase<'a> {
    ordinary: Option<ExactDecimal>,
    percentages: BTreeSet<&'a str>,
}

impl ContractWork {
    pub fn from_approved_budget(
        source: ApprovedBudgetSource<'_>,
        variation_id: &str,
        priced_on: CivilDate,
        origins: &BTreeMap<String, String>,
        incidences: Vec<IncidenceInput>,
    ) -> Result<Self, ContractError> {
        let revision = source.revision;
        if revision.status != BudgetState::Approved
            || revision.budget_id != source.scope.to_string()
            || source.approved_hash.len() != 64
            || !source
                .approved_hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(ContractError::Budget);
        }
        revision.validate().map_err(|_| ContractError::Budget)?;
        let variation = revision
            .variations
            .iter()
            .find(|variation| variation.id == variation_id)
            .ok_or(ContractError::Budget)?;
        let lines = revision
            .lines
            .iter()
            .filter(|line| line.variation_id == variation_id)
            .map(|line| (line.id.as_str(), line))
            .collect::<BTreeMap<_, _>>();
        if lines.is_empty() || origins.len() > lines.len() {
            return Err(ContractError::Services);
        }
        let mut calculation = calculate_incidences(&lines, incidences)?;
        let mut services = Vec::with_capacity(lines.len());
        let mut total = ExactDecimal::ZERO;
        let mut used_origins = 0;
        for line in lines.values() {
            let origin = match (&line.catalog_id, line.catalog_edition) {
                (Some(id), Some(edition)) if text_is_valid(id, 120) => {
                    ServicePriceOrigin::PublishedCatalog {
                        catalog_id: id.clone(),
                        edition,
                    }
                }
                (None, None) => {
                    let reason = origins
                        .get(&line.id)
                        .filter(|reason| text_is_valid(reason, 800))
                        .ok_or(ContractError::Services)?;
                    used_origins += 1;
                    ServicePriceOrigin::JustifiedBudgetPrice {
                        justification: reason.clone(),
                    }
                }
                _ => return Err(ContractError::Services),
            };
            let incidence = calculation.remove(line.id.as_str());
            let amount = line.total().map_err(|_| ContractError::Services)?;
            total = total.checked_add(amount.value())?;
            services.push(ContractService {
                budget_line_id: line.id.clone(),
                title: line.group.clone(),
                stage: line.stage.clone(),
                substage: line.substage.clone(),
                item: line.code.clone(),
                description: line.description.clone(),
                quantity: line.quantity,
                unit: line.unit,
                unit_price: line.price,
                priced_on,
                origin,
                price_adjustment: line.price_adjustment.clone(),
                amount,
                incidence,
            });
        }
        if used_origins != origins.len() {
            return Err(ContractError::Services);
        }
        Ok(Self {
            work: TenantRef {
                tenant: source.tenant,
                id: variation.work_id,
            },
            budget_link: BudgetLink {
                scope: source.scope,
                budget_id: revision.budget_id.clone(),
                revision: revision.revision,
                variation_id: variation.id.clone(),
                approval_id: source.approval_id,
                approved_hash: source.approved_hash,
            },
            scope_description: variation.scope.clone(),
            calculation_policy: CalculationPolicy::default(),
            services,
            total: Money::new(total)?,
        })
    }

    pub const fn work(&self) -> TenantRef {
        self.work
    }

    pub fn budget_link(&self) -> &BudgetLink {
        &self.budget_link
    }

    pub fn scope_description(&self) -> &str {
        &self.scope_description
    }

    pub fn services(&self) -> &[ContractService] {
        &self.services
    }

    pub const fn total(&self) -> Money {
        self.total
    }
}

fn calculate_incidences(
    lines: &BTreeMap<&str, &BudgetLine>,
    incidences: Vec<IncidenceInput>,
) -> Result<BTreeMap<String, IncidenceCalculation>, ContractError> {
    if incidences.len() > MAX_INCIDENCES {
        return Err(ContractError::Incidence);
    }
    if incidences.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut rules = BTreeMap::new();
    for rule in incidences {
        let id = lines
            .get_key_value(rule.service_id.as_str())
            .map(|(id, _)| *id)
            .ok_or(ContractError::Incidence)?;
        if rule.version == 0
            || rule.rate.value().is_zero()
            || rule.rate.value() > hundred()
            || rule.eligible_titles.is_empty()
            || rule.eligible_titles.len() > MAX_ELIGIBLE_TITLES
            || rules.insert(id, rule).is_some()
        {
            return Err(ContractError::Incidence);
        }
    }
    let mut titles = BTreeMap::<&str, TitleBase<'_>>::new();
    for (&id, line) in lines {
        let title = titles.entry(line.group.as_str()).or_default();
        if rules.contains_key(id) {
            title.percentages.insert(id);
        } else {
            let amount = line.total().map_err(|_| ContractError::Services)?;
            title.ordinary = Some(
                title
                    .ordinary
                    .unwrap_or(ExactDecimal::ZERO)
                    .checked_add(amount.value())?,
            );
        }
    }
    let mut outgoing = BTreeMap::<&str, Vec<&str>>::new();
    let mut incoming = BTreeMap::<&str, usize>::new();
    for (&id, rule) in &rules {
        let mut count = 0;
        let mut visited_titles = BTreeSet::new();
        for title in &rule.eligible_titles {
            let records = titles.get(title.as_str()).ok_or(ContractError::Incidence)?;
            if !visited_titles.insert(title.as_str())
                || (records.ordinary.is_none()
                    && (!rule.allow_percentage_bases
                        || records.percentages.iter().all(|&service| service == id)))
            {
                return Err(ContractError::Incidence);
            }
            if rule.allow_percentage_bases {
                for &dependency in &records.percentages {
                    if dependency != id {
                        outgoing.entry(dependency).or_default().push(id);
                        count += 1;
                    }
                }
            }
        }
        incoming.insert(id, count);
    }
    let mut ready = incoming
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some(id))
        .collect::<BTreeSet<_>>();
    let mut calculated = BTreeMap::<String, IncidenceCalculation>::new();
    while let Some(id) = ready.pop_first() {
        let rule = rules.remove(id).ok_or(ContractError::Incidence)?;
        let mut base = Vec::with_capacity(rule.eligible_titles.len());
        let mut base_total = ExactDecimal::ZERO;
        for name in &rule.eligible_titles {
            let entries = &titles[name.as_str()];
            let mut value = entries.ordinary.unwrap_or(ExactDecimal::ZERO);
            let mut included = Vec::new();
            if rule.allow_percentage_bases {
                for &service in &entries.percentages {
                    if service != id {
                        let row = calculated.get(service).ok_or(ContractError::Incidence)?;
                        value = value.checked_add(row.amount.value())?;
                        included.push(service.to_owned());
                    }
                }
            }
            base_total = base_total.checked_add(value)?;
            base.push(IncidenceTitle {
                title: name.clone(),
                base_value: Money::new(value)?,
                included_incidence_services: included,
            });
        }
        let factor = rule.rate.value().checked_div_exact(hundred())?;
        let amount = Money::new(base_total.checked_mul(factor)?.truncate(2)?)?;
        let budget_value = lines[id].total().map_err(|_| ContractError::Services)?;
        if budget_value != amount {
            return Err(ContractError::IncidenceTotal);
        }
        let mut excluded = BTreeSet::from([
            IncidenceExclusion::OwnIncidence,
            IncidenceExclusion::Adjustments,
            IncidenceExclusion::Taxes,
            IncidenceExclusion::Retentions,
            IncidenceExclusion::Advances,
            IncidenceExclusion::UnrecognizedAmounts,
            IncidenceExclusion::NonSelectedTitles,
        ]);
        if !rule.allow_percentage_bases {
            excluded.insert(IncidenceExclusion::OtherPercentageServices);
        }
        calculated.insert(
            id.to_owned(),
            IncidenceCalculation {
                rule,
                ordered_position: u32::try_from(calculated.len())
                    .map_err(|_| ContractError::Incidence)?,
                base,
                excluded,
                base_value: Money::new(base_total)?,
                amount,
            },
        );
        if let Some(dependents) = outgoing.get(id) {
            for &dependent in dependents {
                let count = incoming
                    .get_mut(dependent)
                    .ok_or(ContractError::Incidence)?;
                *count = count.checked_sub(1).ok_or(ContractError::Incidence)?;
                if *count == 0 {
                    ready.insert(dependent);
                }
            }
        }
    }
    if !rules.is_empty() {
        return Err(ContractError::Incidence);
    }
    Ok(calculated)
}
