//! Composições recursivas sem ciclos. BDI, descontos e incidências têm uma aplicação.
use crate::{
    catalogs::{
        CatalogError, CatalogLibrary, CostCategory, UnitConversion, require_matching_units,
    },
    decimal::{DecimalError, ExactDecimal, Percent, Quantity, UnitPrice, negotiated_unit_price},
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ComponentSource {
    Catalog {
        catalog_id: String,
        edition: u32,
        code: String,
    },
    Composition {
        code: String,
    },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentLine {
    pub id: String,
    pub source: ComponentSource,
    pub coefficient: Quantity,
    /// Unidade da parcela resultante, diferente da fonte somente com conversão documentada.
    pub unit: MeasureUnit,
    pub conversion: Option<UnitConversion>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostIncidence {
    pub id: String,
    pub percent: Percent,
    /// A base contém apenas linhas de insumo, nunca outra incidência.
    pub base_lines: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum CostMode {
    Formula,
    Informed { cost: UnitPrice, reason: String },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    pub code: String,
    pub description: String,
    pub unit: MeasureUnit,
    pub cost_mode: CostMode,
    pub lines: Vec<ComponentLine>,
    pub incidences: Vec<CostIncidence>,
    pub bdi: Percent,
    pub discount: Percent,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostMemory {
    pub code: String,
    pub unit: MeasureUnit,
    pub bdi: Percent,
    pub discount: Percent,
    /// Fundamento registrado quando o custo não é calculado por insumos.
    pub informed_reason: Option<String>,
    pub base_cost: UnitPrice,
    pub incidence_cost: UnitPrice,
    pub direct_cost: UnitPrice,
    pub selling_price: UnitPrice,
    pub free_item: bool,
    pub informed: bool,
    /// Memória discriminada da revisão; valores de insumos não são preços de venda.
    pub line_details: Vec<CostLineMemory>,
    pub incidence_details: Vec<CostIncidenceMemory>,
    pub category_totals: Vec<CostCategoryMemory>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CostLineMemory {
    pub id: String,
    pub source: ComponentSource,
    pub category: CostCategory,
    pub coefficient: Quantity,
    pub unit: MeasureUnit,
    /// Preço e unidade da edição histórica, antes da conversão explícita.
    pub source_unit: MeasureUnit,
    pub source_price: UnitPrice,
    pub conversion: Option<UnitConversion>,
    pub unit_cost: UnitPrice,
    pub amount: UnitPrice,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CostIncidenceMemory {
    pub id: String,
    pub base_lines: Vec<String>,
    pub percent: Percent,
    pub basis: UnitPrice,
    pub amount: UnitPrice,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CostCategoryMemory {
    pub category: CostCategory,
    pub amount: UnitPrice,
}
#[derive(Clone, Debug, Default)]
pub struct CompositionBook {
    compositions: BTreeMap<String, Composition>,
}
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum CompositionError {
    #[error("Identificação, coeficiente ou referência inválida.")]
    Invalid,
    #[error("Composição ou item de catálogo inexistente: {0}.")]
    Missing(String),
    #[error("Composição circular: {0}.")]
    Cycle(String),
    #[error("A incidência deve apontar apenas para linhas existentes, sem repetição.")]
    Incidence,
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}
fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.trim() == s
        && s.len() <= max
        && !s.chars().any(char::is_control)
        && crate::budget_csv::safe(s)
}
fn unit_price(value: ExactDecimal) -> Result<UnitPrice, CompositionError> {
    Ok(UnitPrice::new(value.round_away(6)?)?)
}
impl Composition {
    // An informed direct cost is known even when the reference is inactive.
    // Formula prices are resolved during calculation, not graph validation.
    fn known_link_price(&self) -> Result<UnitPrice, CompositionError> {
        match &self.cost_mode {
            CostMode::Informed { cost, .. } => Ok(*cost),
            CostMode::Formula => Ok(UnitPrice::new(ExactDecimal::ZERO)?),
        }
    }

    pub fn validate(&self) -> Result<(), CompositionError> {
        if !text(&self.code, 80)
            || !text(&self.description, 800)
            || self.lines.len() > 10000
            || self.incidences.len() > 1000
        {
            return Err(CompositionError::Invalid);
        }
        // Validate negotiated percentages even when this composition is only
        // a reference of an informed cost and its formula will not be evaluated.
        // A zero cost exercises the same percentage policy without overflow.
        negotiated_unit_price(UnitPrice::new(ExactDecimal::ZERO)?, self.bdi, self.discount)?;
        if let CostMode::Informed { reason, .. } = &self.cost_mode
            && !text(reason, 500)
        {
            return Err(CompositionError::Invalid);
        }
        let mut ids = BTreeSet::new();
        for line in &self.lines {
            if !text(&line.id, 80) || !ids.insert(line.id.as_str()) {
                return Err(CompositionError::Invalid);
            }
            match &line.source {
                ComponentSource::Composition { code } if !text(code, 80) => {
                    return Err(CompositionError::Invalid);
                }
                ComponentSource::Catalog {
                    catalog_id,
                    edition,
                    code,
                } if !text(catalog_id, 128) || !text(code, 128) || *edition == 0 => {
                    return Err(CompositionError::Invalid);
                }
                _ => {}
            }
        }
        let mut incidence_ids = BTreeSet::new();
        for incidence in &self.incidences {
            if !text(&incidence.id, 80)
                || ids.contains(incidence.id.as_str())
                || !incidence_ids.insert(incidence.id.as_str())
                || incidence.base_lines.is_empty()
                || incidence.percent.value().is_negative()
            {
                return Err(CompositionError::Incidence);
            }
            let mut bases = BTreeSet::new();
            for base in &incidence.base_lines {
                if !ids.contains(base.as_str()) || !bases.insert(base) {
                    return Err(CompositionError::Incidence);
                }
            }
        }
        Ok(())
    }
}
impl CompositionBook {
    /// Valida a árvore de referências mesmo quando o custo é informado.
    /// A travessia iterativa impede estouro de pilha em cadeias profundas.
    pub fn validate_composition_links(&self, code: &str) -> Result<(), CompositionError> {
        self.validate_links(code, None)
    }

    fn validate_links(
        &self,
        code: &str,
        catalogs: Option<&CatalogLibrary>,
    ) -> Result<(), CompositionError> {
        let mut status = BTreeMap::<String, u8>::new();
        let mut path = Vec::<String>::new();
        let mut pending = vec![(code.to_owned(), false)];
        while let Some((current, closing)) = pending.pop() {
            if closing {
                status.insert(current, 2);
                path.pop();
                continue;
            }
            match status.get(&current) {
                Some(&2) => continue,
                Some(&1) => {
                    let start = path.iter().position(|entry| entry == &current).unwrap_or(0);
                    let mut cycle = path[start..].to_vec();
                    cycle.push(current);
                    return Err(CompositionError::Cycle(cycle.join(" -> ")));
                }
                _ => {}
            }
            let item = self
                .compositions
                .get(&current)
                .ok_or_else(|| CompositionError::Missing(current.clone()))?;
            let mut children = Vec::new();
            for line in &item.lines {
                if let ComponentSource::Composition { code: dependency } = &line.source {
                    let source = self
                        .compositions
                        .get(dependency)
                        .ok_or_else(|| CompositionError::Missing(dependency.clone()))?;
                    require_matching_units(
                        source.unit,
                        line.unit,
                        line.conversion.as_ref(),
                        source.known_link_price()?,
                    )?;
                    children.push(dependency.clone());
                } else if let ComponentSource::Catalog {
                    catalog_id,
                    edition,
                    code,
                } = &line.source
                    && let Some(catalogs) = catalogs
                {
                    let source = catalogs
                        .edition(catalog_id, *edition)?
                        .get(code)
                        .ok_or_else(|| CompositionError::Missing(code.clone()))?;
                    require_matching_units(
                        source.unit,
                        line.unit,
                        line.conversion.as_ref(),
                        source.price,
                    )?;
                }
            }
            path.push(current.clone());
            status.insert(current.clone(), 1);
            pending.push((current, true));
            for dependency in children.into_iter().rev() {
                pending.push((dependency, false));
            }
        }
        Ok(())
    }
    /// Fontes históricas da composição e de suas dependências transitivas.
    /// Inclui vínculos declarados no custo informado, mas não fontes de
    /// composições independentes do mesmo orçamento.
    pub fn catalog_dependencies(
        &self,
        code: &str,
    ) -> Result<BTreeSet<(String, u32)>, CompositionError> {
        Ok(self
            .catalog_item_dependencies(code)?
            .into_iter()
            .map(|(catalog, edition, _)| (catalog, edition))
            .collect())
    }

    /// Identifica os códigos históricos efetivamente usados no grafo.
    pub fn catalog_item_dependencies(
        &self,
        code: &str,
    ) -> Result<BTreeSet<(String, u32, String)>, CompositionError> {
        self.validate_composition_links(code)?;
        let mut visited = BTreeSet::new();
        let mut sources = BTreeSet::new();
        let mut pending = vec![code];
        while let Some(current) = pending.pop() {
            if !visited.insert(current) {
                continue;
            }
            let item = self
                .compositions
                .get(current)
                .ok_or_else(|| CompositionError::Missing(current.into()))?;
            for line in &item.lines {
                match &line.source {
                    ComponentSource::Catalog {
                        catalog_id,
                        edition,
                        code,
                    } => {
                        sources.insert((catalog_id.clone(), *edition, code.clone()));
                    }
                    ComponentSource::Composition { code } => pending.push(code.as_str()),
                }
            }
        }
        Ok(sources)
    }

    /// Mudanças em uma composição também precisam preservar as unidades dos
    /// vínculos que outras composições mantêm com ela, inclusive de custo informado.
    /// Uma revisão do insumo não deve invalidar serviços já cadastrados.
    pub fn validate_dependents_of(&self, code: &str) -> Result<(), CompositionError> {
        let source = self
            .compositions
            .get(code)
            .ok_or_else(|| CompositionError::Missing(code.into()))?;
        self.validate_dependent_conversions(code, source.known_link_price()?)
    }

    /// Confere conversões de referências existentes com o custo direto
    /// calculado, inclusive quando a fonte utiliza fórmula.
    pub fn validate_dependent_conversions(
        &self,
        code: &str,
        direct_cost: UnitPrice,
    ) -> Result<(), CompositionError> {
        let source = self
            .compositions
            .get(code)
            .ok_or_else(|| CompositionError::Missing(code.into()))?;
        for composition in self.compositions.values() {
            for line in &composition.lines {
                if let ComponentSource::Composition { code: dependency } = &line.source
                    && dependency == code
                {
                    let converted = require_matching_units(
                        source.unit,
                        line.unit,
                        line.conversion.as_ref(),
                        direct_cost,
                    )?;
                    if matches!(&composition.cost_mode, CostMode::Formula) {
                        // A valid unit price can still overflow the line when
                        // multiplied by an existing dependent's coefficient.
                        unit_price(converted.value().checked_mul(line.coefficient.value())?)?;
                    }
                }
            }
        }
        Ok(())
    }
    /// Fórmulas cujo custo direto pode mudar após a revisão de uma fonte.
    /// Um custo informado interrompe a propagação monetária, mas seus
    /// vínculos de entrada continuam sujeitos à validação de conversões.
    pub fn formula_dependents(&self, code: &str) -> BTreeSet<String> {
        let mut reverse = BTreeMap::<&str, Vec<&str>>::new();
        for composition in self.compositions.values() {
            if !matches!(&composition.cost_mode, CostMode::Formula) {
                continue;
            }
            for line in &composition.lines {
                if let ComponentSource::Composition { code } = &line.source {
                    reverse
                        .entry(code.as_str())
                        .or_default()
                        .push(composition.code.as_str());
                }
            }
        }
        let mut affected = BTreeSet::new();
        let mut pending = vec![code];
        while let Some(current) = pending.pop() {
            if let Some(parents) = reverse.get(current) {
                for &parent in parents {
                    if parent != code && affected.insert(parent.to_owned()) {
                        pending.push(parent);
                    }
                }
            }
        }
        affected
    }

    /// Recalcula fórmulas afetadas, incluindo totais e incidências, antes
    /// de aceitar uma revisão que poderia invalidar serviços dependentes.
    pub fn validate_affected_costs(
        &self,
        code: &str,
        catalogs: &CatalogLibrary,
    ) -> Result<(), CompositionError> {
        for dependent in self.formula_dependents(code) {
            let memory = self.calculate(&dependent, catalogs)?;
            self.validate_dependent_conversions(&dependent, memory.direct_cost)?;
        }
        Ok(())
    }

    pub fn insert(&mut self, composition: Composition) -> Result<(), CompositionError> {
        composition.validate()?;
        if self.compositions.contains_key(&composition.code) {
            return Err(CompositionError::Invalid);
        }
        self.compositions
            .insert(composition.code.clone(), composition);
        Ok(())
    }
    pub fn calculate(
        &self,
        code: &str,
        catalogs: &CatalogLibrary,
    ) -> Result<CostMemory, CompositionError> {
        // Validate all declared links, including those of informed costs,
        // before evaluating only the formulas that contribute to the price.
        self.validate_links(code, Some(catalogs))?;
        // Evaluate each reachable formula once, in dependency order. An
        // explicit stack avoids call-stack overflow and repeated expansion of
        // shared subcompositions. Only the root needs its full cost memory.
        let mut costs = BTreeMap::<String, UnitPrice>::new();
        let mut active = BTreeSet::new();
        let mut path = Vec::<String>::new();
        let mut pending = vec![(code.to_owned(), false)];
        while let Some((current, closing)) = pending.pop() {
            let item = self
                .compositions
                .get(&current)
                .ok_or_else(|| CompositionError::Missing(current.clone()))?;
            if closing {
                let memory = self.calculate_one(item, catalogs, &costs)?;
                if current == code {
                    return Ok(memory);
                }
                costs.insert(current.clone(), memory.direct_cost);
                active.remove(&current);
                path.pop();
                continue;
            }
            if costs.contains_key(&current) {
                continue;
            }
            if !active.insert(current.clone()) {
                let start = path.iter().position(|entry| entry == &current).unwrap_or(0);
                let mut cycle = path[start..].to_vec();
                cycle.push(current);
                return Err(CompositionError::Cycle(cycle.join(" -> ")));
            }
            path.push(current.clone());
            pending.push((current, true));
            if matches!(&item.cost_mode, CostMode::Formula) {
                for line in item.lines.iter().rev() {
                    if let ComponentSource::Composition { code } = &line.source {
                        pending.push((code.clone(), false));
                    }
                }
            }
        }
        Err(CompositionError::Missing(code.into()))
    }
    fn calculate_one(
        &self,
        item: &Composition,
        catalogs: &CatalogLibrary,
        costs: &BTreeMap<String, UnitPrice>,
    ) -> Result<CostMemory, CompositionError> {
        let mut amounts = BTreeMap::new();
        let mut line_details = Vec::new();
        let mut incidence_details = Vec::new();
        let mut category_amounts = [ExactDecimal::ZERO; 5];
        let (base_exact, incidence_exact, informed) = match &item.cost_mode {
            CostMode::Informed { cost, .. } => (cost.value(), ExactDecimal::ZERO, true),
            CostMode::Formula => {
                let mut base = ExactDecimal::ZERO;
                for line in &item.lines {
                    let (price, unit, category) = match &line.source {
                        ComponentSource::Catalog {
                            catalog_id,
                            edition,
                            code,
                        } => {
                            let source = catalogs
                                .edition(catalog_id, *edition)?
                                .get(code)
                                .ok_or_else(|| CompositionError::Missing(code.clone()))?;
                            (source.price, source.unit, source.category)
                        }
                        ComponentSource::Composition { code } => {
                            let source = self
                                .compositions
                                .get(code)
                                .ok_or_else(|| CompositionError::Missing(code.clone()))?;
                            (
                                *costs
                                    .get(code)
                                    .ok_or_else(|| CompositionError::Missing(code.clone()))?,
                                source.unit,
                                CostCategory::Service,
                            )
                        }
                    };
                    let unit_cost =
                        require_matching_units(unit, line.unit, line.conversion.as_ref(), price)?;
                    let amount = unit_cost.value().checked_mul(line.coefficient.value())?;
                    base = base.checked_add(amount)?;
                    let index = match category {
                        CostCategory::Material => 0,
                        CostCategory::Labor => 1,
                        CostCategory::Equipment => 2,
                        CostCategory::Service => 3,
                        CostCategory::Transport => 4,
                    };
                    category_amounts[index] = category_amounts[index].checked_add(amount)?;
                    line_details.push(CostLineMemory {
                        id: line.id.clone(),
                        source: line.source.clone(),
                        category,
                        coefficient: line.coefficient,
                        unit: line.unit,
                        source_unit: unit,
                        source_price: price,
                        conversion: line.conversion.clone(),
                        unit_cost,
                        amount: unit_price(amount)?,
                    });
                    amounts.insert(line.id.clone(), amount);
                }
                let mut incidences = ExactDecimal::ZERO;
                for incidence in &item.incidences {
                    let mut basis = ExactDecimal::ZERO;
                    for id in &incidence.base_lines {
                        basis = basis
                            .checked_add(*amounts.get(id).ok_or(CompositionError::Incidence)?)?;
                    }
                    let part = basis
                        .checked_mul(incidence.percent.value())?
                        .checked_div_exact("100".parse()?)?;
                    incidences = incidences.checked_add(part)?;
                    incidence_details.push(CostIncidenceMemory {
                        id: incidence.id.clone(),
                        base_lines: incidence.base_lines.clone(),
                        percent: incidence.percent,
                        basis: unit_price(basis)?,
                        amount: unit_price(part)?,
                    });
                }
                (base, incidences, false)
            }
        };
        // Round the combined exact cost once; rounded display subtotals may
        // differ by a micro-unit from the combined amount.
        let direct = unit_price(base_exact.checked_add(incidence_exact)?)?;
        let base = unit_price(base_exact)?;
        let incidence = unit_price(incidence_exact)?;
        let selling = negotiated_unit_price(direct, item.bdi, item.discount)?;
        let category_totals = if informed {
            Vec::new()
        } else {
            [
                CostCategory::Material,
                CostCategory::Labor,
                CostCategory::Equipment,
                CostCategory::Service,
                CostCategory::Transport,
            ]
            .into_iter()
            .zip(category_amounts)
            .map(|(category, amount)| {
                Ok(CostCategoryMemory {
                    category,
                    amount: unit_price(amount)?,
                })
            })
            .collect::<Result<Vec<_>, CompositionError>>()?
        };
        Ok(CostMemory {
            code: item.code.clone(),
            unit: item.unit,
            bdi: item.bdi,
            discount: item.discount,
            informed_reason: match &item.cost_mode {
                CostMode::Informed { reason, .. } => Some(reason.clone()),
                CostMode::Formula => None,
            },
            base_cost: base,
            incidence_cost: incidence,
            direct_cost: direct,
            selling_price: selling,
            free_item: selling.value().is_zero(),
            informed,
            line_details,
            incidence_details,
            category_totals,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn c(code: &str) -> Composition {
        Composition {
            code: code.into(),
            description: "Serviço fictício".into(),
            unit: MeasureUnit::SquareMetre,
            cost_mode: CostMode::Informed {
                cost: "100".parse().unwrap(),
                reason: "Custo informado pelo orçamentista".into(),
            },
            lines: vec![],
            incidences: vec![],
            bdi: "20".parse().unwrap(),
            discount: "10".parse().unwrap(),
        }
    }
    #[test]
    fn cost_memory_preserves_the_parameters_even_when_prices_are_equal() {
        let mut first = c("A");
        first.discount = "100".parse().unwrap();
        let mut second = first.clone();
        second.bdi = "30".parse().unwrap();
        second.cost_mode = CostMode::Informed {
            cost: "100".parse().unwrap(),
            reason: "Nova justificativa técnica".into(),
        };
        let mut original = CompositionBook::default();
        original.insert(first.clone()).unwrap();
        let mut revised = CompositionBook::default();
        revised.insert(second.clone()).unwrap();
        let catalogs = CatalogLibrary::default();
        let before = original.calculate("A", &catalogs).unwrap();
        let after = revised.calculate("A", &catalogs).unwrap();
        assert_eq!(before.selling_price, after.selling_price);
        assert_eq!(after.unit, second.unit);
        assert_eq!(after.bdi, second.bdi);
        assert_eq!(after.discount, second.discount);
        assert_eq!(
            after.informed_reason.as_deref(),
            Some("Nova justificativa técnica")
        );
        assert_ne!(before, after);
    }

    #[test]
    fn catalog_dependencies_exclude_unrelated_compositions_and_keep_informed_links() {
        let catalog = |id: &str, edition: u32| ComponentLine {
            id: id.into(),
            source: ComponentSource::Catalog {
                catalog_id: id.into(),
                edition,
                code: "X".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        };
        let link = |id: &str, code: &str| ComponentLine {
            id: id.into(),
            source: ComponentSource::Composition { code: code.into() },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        };
        let mut root = c("ROOT");
        root.lines = vec![catalog("base", 1), link("sub", "SUB"), link("same", "SUB")];
        let mut sub = c("SUB");
        sub.lines = vec![catalog("base", 1), catalog("base2", 3)];
        if let ComponentSource::Catalog { code, .. } = &mut sub.lines[0].source {
            *code = "Y".into();
        }
        let mut unrelated = c("OTHER");
        unrelated.lines = vec![catalog("unrelated", 9)];
        let mut book = CompositionBook::default();
        book.insert(root).unwrap();
        book.insert(sub).unwrap();
        book.insert(unrelated).unwrap();
        assert_eq!(
            book.catalog_dependencies("ROOT").unwrap(),
            BTreeSet::from([("base".into(), 1), ("base2".into(), 3)])
        );
        assert_eq!(
            book.catalog_item_dependencies("ROOT").unwrap(),
            BTreeSet::from([
                ("base".into(), 1, "X".into()),
                ("base".into(), 1, "Y".into()),
                ("base2".into(), 3, "X".into()),
            ])
        );
        assert_eq!(
            book.catalog_dependencies("OTHER").unwrap(),
            BTreeSet::from([("unrelated".into(), 9)])
        );
        assert_eq!(
            book.catalog_dependencies("MISSING"),
            Err(CompositionError::Missing("MISSING".into()))
        );
    }
    #[test]
    fn informed_compositions_still_require_existing_acyclic_compatible_dependencies() {
        let link = |source: &str| ComponentLine {
            id: "base".into(),
            source: ComponentSource::Composition {
                code: source.into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        };
        let mut a = c("A");
        a.lines.push(link("B"));
        let b = c("B");
        let mut valid = CompositionBook::default();
        valid.insert(a.clone()).unwrap();
        valid.insert(b.clone()).unwrap();
        assert!(valid.validate_composition_links("A").is_ok());
        assert!(
            valid
                .calculate("A", &CatalogLibrary::default())
                .unwrap()
                .informed
        );

        let mut missing = CompositionBook::default();
        missing.insert(a.clone()).unwrap();
        assert_eq!(
            missing.validate_composition_links("A"),
            Err(CompositionError::Missing("B".into()))
        );
        assert_eq!(
            missing.calculate("A", &CatalogLibrary::default()),
            Err(CompositionError::Missing("B".into()))
        );

        let mut circular = CompositionBook::default();
        let mut recursive = b.clone();
        recursive.lines.push(link("A"));
        circular.insert(a.clone()).unwrap();
        circular.insert(recursive).unwrap();
        assert_eq!(
            circular.validate_composition_links("A"),
            Err(CompositionError::Cycle("A -> B -> A".into()))
        );
        assert_eq!(
            circular.calculate("A", &CatalogLibrary::default()),
            Err(CompositionError::Cycle("A -> B -> A".into()))
        );

        let mut incompatible = CompositionBook::default();
        let mut b_wrong_unit = b;
        b_wrong_unit.unit = MeasureUnit::Kilogram;
        incompatible.insert(a).unwrap();
        incompatible.insert(b_wrong_unit).unwrap();
        assert!(matches!(
            incompatible.validate_composition_links("A"),
            Err(CompositionError::Catalog(_))
        ));
        assert!(matches!(
            incompatible.calculate("A", &CatalogLibrary::default()),
            Err(CompositionError::Catalog(CatalogError::UnitMismatch))
        ));
    }

    #[test]
    fn editing_a_source_unit_must_preserve_existing_dependent_links() {
        let mut dependent = c("SERVICO");
        dependent.lines.push(ComponentLine {
            id: "parte".into(),
            source: ComponentSource::Composition {
                code: "INSUMO".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut revised = c("INSUMO");
        revised.unit = MeasureUnit::Kilogram;
        let mut book = CompositionBook::default();
        book.insert(dependent).unwrap();
        book.insert(revised).unwrap();
        // Verificar apenas os vínculos de saída da revisão não detectaria
        // uma referência de entrada tornada inválida por troca de unidade.
        assert!(book.validate_composition_links("INSUMO").is_ok());
        assert!(matches!(
            book.validate_dependents_of("INSUMO"),
            Err(CompositionError::Catalog(_))
        ));

        let mut compatible = c("INSUMO");
        compatible.unit = MeasureUnit::SquareMetre;
        let mut valid = CompositionBook::default();
        valid.insert(c("OUTRA")).unwrap();
        valid.insert(compatible).unwrap();
        assert!(valid.validate_dependents_of("INSUMO").is_ok());
        assert_eq!(
            valid.validate_dependents_of("AUSENTE"),
            Err(CompositionError::Missing("AUSENTE".into()))
        );
    }

    #[test]
    fn revised_source_price_must_fit_existing_dependent_line_amount() {
        let mut dependent = c("SERVICO");
        dependent.cost_mode = CostMode::Formula;
        dependent.lines.push(ComponentLine {
            id: "parte".into(),
            source: ComponentSource::Composition {
                code: "INSUMO".into(),
            },
            coefficient: "2".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut book = CompositionBook::default();
        book.insert(dependent).unwrap();
        book.insert(c("INSUMO")).unwrap();

        assert!(
            book.validate_dependent_conversions("INSUMO", "49999999999999".parse().unwrap())
                .is_ok()
        );
        assert!(matches!(
            book.validate_dependent_conversions("INSUMO", "99999999999999".parse().unwrap()),
            Err(CompositionError::Decimal(_))
        ));
    }

    #[test]
    fn revised_source_must_preserve_transitive_formula_totals() {
        let mut source = c("INSUMO");
        source.cost_mode = CostMode::Informed {
            cost: "30000000000000".parse().unwrap(),
            reason: "Revisão de preço".into(),
        };
        let formula = |code: &str, dependency: &str| {
            let mut item = c(code);
            item.cost_mode = CostMode::Formula;
            item.bdi = "0".parse().unwrap();
            item.discount = "0".parse().unwrap();
            item.lines.push(ComponentLine {
                id: "parte".into(),
                source: ComponentSource::Composition {
                    code: dependency.into(),
                },
                coefficient: "2".parse().unwrap(),
                unit: MeasureUnit::SquareMetre,
                conversion: None,
            });
            item
        };
        let middle = formula("INTERMEDIARIA", "INSUMO");
        let top = formula("SERVICO", "INTERMEDIARIA");
        let mut fixed = formula("FIXA", "INSUMO");
        fixed.cost_mode = c("FIXA").cost_mode;
        let mut book = CompositionBook::default();
        for item in [source, middle, top, fixed, formula("OUTRA", "FIXA")] {
            book.insert(item).unwrap();
        }
        let catalogs = CatalogLibrary::default();
        assert_eq!(
            book.formula_dependents("INSUMO"),
            BTreeSet::from(["INTERMEDIARIA".into(), "SERVICO".into()])
        );
        let memory = book.calculate("INSUMO", &catalogs).unwrap();
        assert!(
            book.validate_dependent_conversions("INSUMO", memory.direct_cost)
                .is_ok()
        );
        assert!(book.calculate("INTERMEDIARIA", &catalogs).is_ok());
        assert!(matches!(
            book.validate_affected_costs("INSUMO", &catalogs),
            Err(CompositionError::Decimal(_))
        ));
        book.compositions.get_mut("INSUMO").unwrap().cost_mode = CostMode::Informed {
            cost: "20000000000000".parse().unwrap(),
            reason: "Revisão compatível".into(),
        };
        assert!(book.validate_affected_costs("INSUMO", &catalogs).is_ok());
    }

    #[test]
    fn revised_source_must_preserve_dependent_negotiated_price() {
        let mut source = c("INSUMO");
        source.cost_mode = CostMode::Informed {
            cost: "60000000000000".parse().unwrap(),
            reason: "Revisão de preço".into(),
        };
        source.bdi = "0".parse().unwrap();
        source.discount = "0".parse().unwrap();
        let mut service = c("SERVICO");
        service.cost_mode = CostMode::Formula;
        service.bdi = "100".parse().unwrap();
        service.discount = "0".parse().unwrap();
        service.lines.push(ComponentLine {
            id: "parte".into(),
            source: ComponentSource::Composition {
                code: "INSUMO".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut book = CompositionBook::default();
        book.insert(source).unwrap();
        book.insert(service).unwrap();
        let catalogs = CatalogLibrary::default();
        let memory = book.calculate("INSUMO", &catalogs).unwrap();
        assert!(
            book.validate_dependent_conversions("INSUMO", memory.direct_cost)
                .is_ok()
        );
        assert!(matches!(
            book.validate_affected_costs("INSUMO", &catalogs),
            Err(CompositionError::Decimal(_))
        ));

        book.compositions.get_mut("SERVICO").unwrap().discount = "50".parse().unwrap();
        assert!(book.validate_affected_costs("INSUMO", &catalogs).is_ok());
        assert_eq!(
            book.calculate("SERVICO", &catalogs)
                .unwrap()
                .selling_price
                .to_string(),
            "60000000000000.000000"
        );
    }

    #[test]
    fn bdi_and_discount_apply_once_and_free_item_is_explicit() {
        let mut book = CompositionBook::default();
        book.insert(c("A")).unwrap();
        let a = book.calculate("A", &CatalogLibrary::default()).unwrap();
        assert_eq!(a.selling_price.to_string(), "108.000000");
        assert!(a.informed);
        let mut free = c("B");
        free.discount = "100".parse().unwrap();
        book.insert(free).unwrap();
        assert!(
            book.calculate("B", &CatalogLibrary::default())
                .unwrap()
                .free_item
        );
        let mut excessive = c("C");
        excessive.discount = "150".parse().unwrap();
        assert!(matches!(
            excessive.validate(),
            Err(CompositionError::Decimal(DecimalError::Range))
        ));
        assert!(book.insert(excessive).is_err());
        assert!("-1".parse::<Quantity>().is_err());
        assert!("-1".parse::<UnitPrice>().is_err());
    }

    #[test]
    fn invalid_percentages_cannot_enter_the_book_as_inactive_references() {
        let mut parent = c("A");
        parent.lines.push(ComponentLine {
            id: "base".into(),
            source: ComponentSource::Composition { code: "B".into() },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut book = CompositionBook::default();
        book.insert(parent).unwrap();
        for (bdi, discount) in [("1000.000001", "0"), ("0", "100.000001")] {
            let mut child = c("B");
            child.cost_mode = CostMode::Formula;
            child.bdi = bdi.parse().unwrap();
            child.discount = discount.parse().unwrap();
            assert!(matches!(
                book.insert(child),
                Err(CompositionError::Decimal(DecimalError::Range))
            ));
            assert_eq!(
                book.calculate("A", &CatalogLibrary::default()),
                Err(CompositionError::Missing("B".into()))
            );
        }
        let mut child = c("B");
        child.bdi = "1000".parse().unwrap();
        child.discount = "100".parse().unwrap();
        book.insert(child).unwrap();
        assert_eq!(
            book.calculate("A", &CatalogLibrary::default())
                .unwrap()
                .selling_price
                .to_string(),
            "108.000000"
        );
    }
    #[test]
    fn direct_composition_payload_rejects_unsafe_text() {
        for value in ["=1+1", "Código\u{202e} oculto"] {
            let mut item = c(value);
            assert_eq!(item.validate(), Err(CompositionError::Invalid));
            item = c("A");
            item.description = value.into();
            assert_eq!(item.validate(), Err(CompositionError::Invalid));
            item = c("A");
            if let CostMode::Informed { reason, .. } = &mut item.cost_mode {
                *reason = value.into();
            }
            assert_eq!(item.validate(), Err(CompositionError::Invalid));

            let mut item = c("A");
            item.lines.push(ComponentLine {
                id: "insumo".into(),
                source: ComponentSource::Composition { code: value.into() },
                coefficient: "1".parse().unwrap(),
                unit: MeasureUnit::Unit,
                conversion: None,
            });
            assert_eq!(item.validate(), Err(CompositionError::Invalid));
            item.lines[0].source = ComponentSource::Catalog {
                catalog_id: "fonte".into(),
                edition: 1,
                code: value.into(),
            };
            assert_eq!(item.validate(), Err(CompositionError::Invalid));
            item.lines[0].source = ComponentSource::Catalog {
                catalog_id: "fonte".into(),
                edition: 1,
                code: "COD-1".into(),
            };
            assert!(item.validate().is_ok());
            item.incidences.push(CostIncidence {
                id: value.into(),
                percent: "10".parse().unwrap(),
                base_lines: vec!["insumo".into()],
            });
            assert_eq!(item.validate(), Err(CompositionError::Incidence));
        }
    }
    #[test]
    fn informed_cost_still_requires_well_formed_catalog_references() {
        let mut item = c("A");
        item.lines.push(ComponentLine {
            id: "insumo".into(),
            source: ComponentSource::Catalog {
                catalog_id: "fonte".into(),
                edition: 1,
                code: "COD-1".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::Unit,
            conversion: None,
        });
        assert!(item.validate().is_ok());
        let mut book = CompositionBook::default();
        book.insert(item.clone()).unwrap();
        assert_eq!(
            book.calculate("A", &CatalogLibrary::default()),
            Err(CompositionError::Catalog(CatalogError::MissingEdition))
        );
        item.lines[0].source = ComponentSource::Catalog {
            catalog_id: "".into(),
            edition: 1,
            code: "COD-1".into(),
        };
        assert_eq!(item.validate(), Err(CompositionError::Invalid));
        item.lines[0].source = ComponentSource::Catalog {
            catalog_id: "fonte".into(),
            edition: 0,
            code: "COD-1".into(),
        };
        assert_eq!(item.validate(), Err(CompositionError::Invalid));
        item.lines[0].source = ComponentSource::Catalog {
            catalog_id: "fonte".into(),
            edition: 1,
            code: " ".into(),
        };
        assert_eq!(item.validate(), Err(CompositionError::Invalid));
    }
    #[test]
    fn informed_dependencies_validate_conversion_against_the_historical_price() {
        use crate::catalogs::{CatalogEdition, CatalogItem, CostSource};

        let edition = CatalogEdition::assemble(
            "ref".into(),
            1,
            "2026-11-01".parse().unwrap(),
            CostSource {
                title: "Tabela exemplo".into(),
                organization: "Origem".into(),
                license: "Uso autorizado".into(),
                locality: "SC".into(),
                tax_regime: "Direto".into(),
                competence: "2026-11".into(),
            },
            vec![CatalogItem {
                code: "X".into(),
                description: "Material exemplo".into(),
                category: CostCategory::Material,
                unit: MeasureUnit::Unit,
                price: "99999999999999".parse().unwrap(),
            }],
        )
        .unwrap();
        let mut catalogs = CatalogLibrary::default();
        catalogs.publish(edition).unwrap();

        let mut root = c("ROOT");
        root.lines.push(ComponentLine {
            id: "sub".into(),
            source: ComponentSource::Composition { code: "SUB".into() },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut child = c("SUB");
        child.lines.push(ComponentLine {
            id: "material".into(),
            source: ComponentSource::Catalog {
                catalog_id: "ref".into(),
                edition: 1,
                code: "X".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::Kilogram,
            conversion: Some(UnitConversion {
                from: MeasureUnit::Unit,
                to: MeasureUnit::Kilogram,
                factor: "2".parse().unwrap(),
                reference: "Fator declarado".into(),
            }),
        });
        let mut invalid = CompositionBook::default();
        invalid.insert(root.clone()).unwrap();
        invalid.insert(child.clone()).unwrap();
        assert!(matches!(
            invalid.calculate("ROOT", &catalogs),
            Err(CompositionError::Catalog(CatalogError::Decimal(_)))
        ));
        assert!(matches!(
            invalid.calculate("SUB", &catalogs),
            Err(CompositionError::Catalog(CatalogError::Decimal(_)))
        ));

        child.lines[0].conversion.as_mut().unwrap().factor = "0.5".parse().unwrap();

        // A formula source can have a valid direct cost that overflows only
        // when converted by an existing dependent, even an informed one.
        let mut formula_child = child.clone();
        formula_child.cost_mode = CostMode::Formula;
        formula_child.bdi = "0".parse().unwrap();
        formula_child.discount = "0".parse().unwrap();
        let mut dependent = root.clone();
        dependent.lines[0].unit = MeasureUnit::Kilogram;
        dependent.lines[0].conversion = Some(UnitConversion {
            from: MeasureUnit::SquareMetre,
            to: MeasureUnit::Kilogram,
            factor: "3".parse().unwrap(),
            reference: "Fator declarado".into(),
        });
        let mut revised = CompositionBook::default();
        revised.insert(dependent.clone()).unwrap();
        revised.insert(formula_child.clone()).unwrap();
        let memory = revised.calculate("SUB", &catalogs).unwrap();
        assert!(revised.validate_dependents_of("SUB").is_ok());
        assert!(matches!(
            revised.validate_dependent_conversions("SUB", memory.direct_cost),
            Err(CompositionError::Catalog(CatalogError::Decimal(_)))
        ));

        dependent.lines[0].conversion.as_mut().unwrap().factor = "1".parse().unwrap();
        let mut compatible = CompositionBook::default();
        compatible.insert(dependent).unwrap();
        compatible.insert(formula_child).unwrap();
        assert!(
            compatible
                .validate_dependent_conversions("SUB", memory.direct_cost)
                .is_ok()
        );

        let mut valid = CompositionBook::default();
        valid.insert(root).unwrap();
        valid.insert(child).unwrap();
        let result = valid.calculate("ROOT", &catalogs).unwrap();
        assert!(result.informed);
        assert_eq!(result.direct_cost.to_string(), "100.000000");
    }

    #[test]
    fn informed_subcomposition_price_is_used_in_forward_and_reverse_links() {
        let mut root = c("ROOT");
        root.lines.push(ComponentLine {
            id: "sub".into(),
            source: ComponentSource::Composition { code: "SUB".into() },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::Kilogram,
            conversion: Some(UnitConversion {
                from: MeasureUnit::SquareMetre,
                to: MeasureUnit::Kilogram,
                factor: "2".parse().unwrap(),
                reference: "Fator declarado".into(),
            }),
        });
        let mut child = c("SUB");
        child.cost_mode = CostMode::Informed {
            cost: "99999999999999".parse().unwrap(),
            reason: "Custo informado pelo orçamentista".into(),
        };
        child.bdi = "0".parse().unwrap();
        child.discount = "0".parse().unwrap();
        let mut invalid = CompositionBook::default();
        invalid.insert(root.clone()).unwrap();
        invalid.insert(child.clone()).unwrap();
        assert!(matches!(
            invalid.validate_composition_links("ROOT"),
            Err(CompositionError::Catalog(CatalogError::Decimal(_)))
        ));
        assert!(matches!(
            invalid.calculate("ROOT", &CatalogLibrary::default()),
            Err(CompositionError::Catalog(CatalogError::Decimal(_)))
        ));
        assert!(matches!(
            invalid.validate_dependents_of("SUB"),
            Err(CompositionError::Catalog(CatalogError::Decimal(_)))
        ));

        root.lines[0].conversion.as_mut().unwrap().factor = "0.5".parse().unwrap();
        let mut valid = CompositionBook::default();
        valid.insert(root.clone()).unwrap();
        valid.insert(child.clone()).unwrap();
        assert!(valid.validate_dependents_of("SUB").is_ok());
        assert_eq!(
            valid
                .calculate("ROOT", &CatalogLibrary::default())
                .unwrap()
                .direct_cost
                .to_string(),
            "100.000000"
        );

        root.cost_mode = CostMode::Formula;
        root.bdi = "0".parse().unwrap();
        root.discount = "0".parse().unwrap();
        let mut formula = CompositionBook::default();
        formula.insert(root).unwrap();
        formula.insert(child).unwrap();
        assert_eq!(
            formula
                .calculate("ROOT", &CatalogLibrary::default())
                .unwrap()
                .direct_cost
                .to_string(),
            "49999999999999.500000"
        );
    }

    #[test]
    fn linked_composition_contributes_direct_cost_without_repeated_bdi_or_discount() {
        let mut child = c("SUB");
        child.bdi = "50".parse().unwrap();
        child.discount = "20".parse().unwrap();
        let mut root = c("ROOT");
        root.cost_mode = CostMode::Formula;
        root.lines.push(ComponentLine {
            id: "sub".into(),
            source: ComponentSource::Composition { code: "SUB".into() },
            coefficient: "2".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut book = CompositionBook::default();
        book.insert(child).unwrap();
        book.insert(root).unwrap();
        let catalogs = CatalogLibrary::default();
        let child = book.calculate("SUB", &catalogs).unwrap();
        let root = book.calculate("ROOT", &catalogs).unwrap();
        assert_eq!(child.selling_price.to_string(), "120.000000");
        assert_eq!(root.line_details[0].source_price, child.direct_cost);
        assert_eq!(root.direct_cost.to_string(), "200.000000");
        assert_eq!(root.selling_price.to_string(), "216.000000");
    }

    #[test]
    fn mutually_recursive_compositions_report_complete_cycle() {
        let mut a = c("A");
        a.cost_mode = CostMode::Formula;
        a.lines.push(ComponentLine {
            id: "a".into(),
            source: ComponentSource::Composition { code: "B".into() },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut b = c("B");
        b.cost_mode = CostMode::Formula;
        b.lines.push(ComponentLine {
            id: "b".into(),
            source: ComponentSource::Composition { code: "A".into() },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        let mut book = CompositionBook::default();
        book.insert(a).unwrap();
        book.insert(b).unwrap();
        assert_eq!(
            book.calculate("A", &CatalogLibrary::default()),
            Err(CompositionError::Cycle("A -> B -> A".into()))
        );
    }
    #[test]
    fn deep_compositions_do_not_use_the_call_stack() {
        let mut book = CompositionBook::default();
        book.insert(c("BASE")).unwrap();
        let mut dependency = "BASE".to_owned();
        for index in 0..10_000 {
            let code = format!("C{index}");
            let mut item = c(&code);
            item.cost_mode = CostMode::Formula;
            item.lines.push(ComponentLine {
                id: "base".into(),
                source: ComponentSource::Composition { code: dependency },
                coefficient: "1".parse().unwrap(),
                unit: MeasureUnit::SquareMetre,
                conversion: None,
            });
            book.insert(item).unwrap();
            dependency = code;
        }
        let result = book
            .calculate(&dependency, &CatalogLibrary::default())
            .unwrap();
        assert_eq!(result.direct_cost.to_string(), "100.000000");
        assert_eq!(result.selling_price.to_string(), "108.000000");
    }

    #[test]
    fn shared_compositions_are_evaluated_without_exponential_expansion() {
        let mut book = CompositionBook::default();
        book.insert(c("BASE")).unwrap();
        let mut dependency = "BASE".to_owned();
        for index in 0..40 {
            let code = format!("C{index}");
            let mut item = c(&code);
            item.cost_mode = CostMode::Formula;
            for id in ["A", "B"] {
                item.lines.push(ComponentLine {
                    id: id.into(),
                    source: ComponentSource::Composition {
                        code: dependency.clone(),
                    },
                    coefficient: "0.5".parse().unwrap(),
                    unit: MeasureUnit::SquareMetre,
                    conversion: None,
                });
            }
            book.insert(item).unwrap();
            dependency = code;
        }
        let result = book
            .calculate(&dependency, &CatalogLibrary::default())
            .unwrap();
        assert_eq!(result.direct_cost.to_string(), "100.000000");
        assert_eq!(result.selling_price.to_string(), "108.000000");
        assert_eq!(result.line_details.len(), 2);
        assert_eq!(result.line_details[0].amount.to_string(), "50.000000");
        assert_eq!(result.line_details[1].amount.to_string(), "50.000000");
    }

    #[test]
    fn incidence_identity_cannot_alias_a_component_or_its_own_basis() {
        let mut item = c("A");
        item.lines.push(ComponentLine {
            id: "material".into(),
            source: ComponentSource::Catalog {
                catalog_id: "ref".into(),
                edition: 1,
                code: "X".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::SquareMetre,
            conversion: None,
        });
        item.incidences.push(CostIncidence {
            id: "material".into(),
            percent: "10".parse().unwrap(),
            base_lines: vec!["material".into()],
        });
        for mode in [item.cost_mode.clone(), CostMode::Formula] {
            item.cost_mode = mode;
            assert_eq!(item.validate(), Err(CompositionError::Incidence));
            assert_eq!(
                CompositionBook::default().insert(item.clone()),
                Err(CompositionError::Incidence)
            );
        }
        item.incidences[0].id = "encargo".into();
        assert!(item.validate().is_ok());
        item.incidences[0].base_lines = vec!["encargo".into()];
        assert_eq!(item.validate(), Err(CompositionError::Incidence));
    }

    #[test]
    fn direct_cost_rounds_combined_exact_subtotals_once() {
        let mut source = c("source");
        source.cost_mode = CostMode::Informed {
            cost: "0.000001".parse().unwrap(),
            reason: "Preço unitário de teste".into(),
        };
        let mut book = CompositionBook::default();
        book.insert(source).unwrap();
        for (code, coefficient, subtotal, expected) in [
            ("small", "0.4", "0.000000", "0.000001"),
            ("large", "0.6", "0.000001", "0.000001"),
        ] {
            let mut formula = c(code);
            formula.cost_mode = CostMode::Formula;
            formula.bdi = "0".parse().unwrap();
            formula.discount = "0".parse().unwrap();
            formula.lines = vec![ComponentLine {
                id: "line".into(),
                source: ComponentSource::Composition {
                    code: "source".into(),
                },
                coefficient: coefficient.parse().unwrap(),
                unit: MeasureUnit::SquareMetre,
                conversion: None,
            }];
            formula.incidences = vec![CostIncidence {
                id: "encargo".into(),
                percent: "100".parse().unwrap(),
                base_lines: vec!["line".into()],
            }];
            book.insert(formula).unwrap();
            let memory = book.calculate(code, &CatalogLibrary::default()).unwrap();
            assert_eq!(memory.base_cost.to_string(), subtotal);
            assert_eq!(memory.incidence_cost.to_string(), subtotal);
            assert_eq!(memory.direct_cost.to_string(), expected);
            assert_eq!(memory.selling_price.to_string(), expected);
            assert!(!memory.free_item);
        }
    }

    #[test]
    fn incidence_uses_only_its_declared_basis() {
        use crate::catalogs::{CatalogEdition, CatalogItem, CostCategory, CostSource};
        let catalog = CatalogEdition::assemble(
            "ref".into(),
            1,
            "2021-04-01".parse().unwrap(),
            CostSource {
                title: "Tabela exemplo".into(),
                organization: "Origem".into(),
                license: "Uso autorizado".into(),
                locality: "SC".into(),
                tax_regime: "Direto".into(),
                competence: "2021-04".into(),
            },
            vec![CatalogItem {
                code: "X".into(),
                description: "Material exemplo".into(),
                category: CostCategory::Material,
                unit: MeasureUnit::Unit,
                price: "100".parse().unwrap(),
            }],
        )
        .unwrap();
        let mut lib = CatalogLibrary::default();
        lib.publish(catalog).unwrap();
        let mut a = c("A");
        a.cost_mode = CostMode::Formula;
        a.unit = MeasureUnit::Unit;
        a.bdi = "0".parse().unwrap();
        a.discount = "0".parse().unwrap();
        a.lines = vec![ComponentLine {
            id: "material".into(),
            source: ComponentSource::Catalog {
                catalog_id: "ref".into(),
                edition: 1,
                code: "X".into(),
            },
            coefficient: "1".parse().unwrap(),
            unit: MeasureUnit::Unit,
            conversion: None,
        }];
        a.incidences = vec![CostIncidence {
            id: "encargo".into(),
            percent: "10".parse().unwrap(),
            base_lines: vec!["material".into()],
        }];
        let mut book = CompositionBook::default();
        let mut converted = a.clone();
        converted.code = "B".into();
        converted.lines[0].unit = MeasureUnit::Kilogram;
        let conversion = UnitConversion {
            from: MeasureUnit::Unit,
            to: MeasureUnit::Kilogram,
            factor: "0.5".parse().unwrap(),
            reference: "Embalagem de 2 kg".into(),
        };
        converted.lines[0].conversion = Some(conversion.clone());
        book.insert(a).unwrap();
        book.insert(converted).unwrap();
        let converted = book.calculate("B", &lib).unwrap();
        let detail = &converted.line_details[0];
        assert_eq!(detail.source_unit, MeasureUnit::Unit);
        assert_eq!(detail.source_price.to_string(), "100.000000");
        assert_eq!(detail.unit, MeasureUnit::Kilogram);
        assert_eq!(detail.conversion.as_ref(), Some(&conversion));
        assert_eq!(detail.unit_cost.to_string(), "50.000000");
        assert_eq!(converted.selling_price.to_string(), "55.000000");
        let result = book.calculate("A", &lib).unwrap();
        assert_eq!(result.base_cost.to_string(), "100.000000");
        assert_eq!(result.incidence_cost.to_string(), "10.000000");
        assert_eq!(result.selling_price.to_string(), "110.000000");
        assert_eq!(result.line_details.len(), 1);
        assert_eq!(result.line_details[0].category, CostCategory::Material);
        assert_eq!(result.line_details[0].source_unit, MeasureUnit::Unit);
        assert_eq!(
            result.line_details[0].source_price.to_string(),
            "100.000000"
        );
        assert!(result.line_details[0].conversion.is_none());
        assert_eq!(result.line_details[0].amount.to_string(), "100.000000");
        assert_eq!(result.incidence_details.len(), 1);
        assert_eq!(result.incidence_details[0].basis.to_string(), "100.000000");
        assert_eq!(result.incidence_details[0].amount.to_string(), "10.000000");
        assert_eq!(result.category_totals[0].category, CostCategory::Material);
        assert_eq!(result.category_totals[0].amount.to_string(), "100.000000");
        assert_eq!(result.category_totals[2].category, CostCategory::Equipment);
        assert_eq!(result.category_totals[4].category, CostCategory::Transport);
        assert_eq!(result.category_totals[4].amount.to_string(), "0.000000");
    }
}
