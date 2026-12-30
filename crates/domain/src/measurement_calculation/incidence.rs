use super::*;

struct TitleBase<'a> {
    ordinary: u32,
    prior: Money,
    current: Money,
    full: Money,
    incidences: Vec<&'a str>,
}

impl Default for TitleBase<'_> {
    fn default() -> Self {
        Self {
            ordinary: 0,
            prior: zero(),
            current: zero(),
            full: zero(),
            incidences: vec![],
        }
    }
}

fn derived(base: Money, rate: Percent) -> Result<Money, MeasurementError> {
    let factor = checked_percent(rate)?.checked_div_exact(hundred())?;
    Ok(Money::new(base.value().checked_mul(factor)?.truncate(2)?)?)
}

pub(super) fn apply<'a>(
    basis: &'a MeasurementBasis,
    previous: &BTreeMap<&str, &MeasurementLine>,
    projected: &mut BTreeMap<&'a str, MeasurementLine>,
) -> Result<(), MeasurementError> {
    let rules = basis
        .lines
        .iter()
        .filter(|row| row.terms.mode() == MeasurementMode::Incidence)
        .map(|row| (row.id.as_str(), row))
        .collect::<BTreeMap<_, _>>();
    if rules.is_empty() {
        return Ok(());
    }
    let mut titles = BTreeMap::<&str, TitleBase<'_>>::new();
    for line in &basis.lines {
        let title = titles.entry(line.group.as_str()).or_default();
        match &line.terms {
            MeasurementTerms::Unit {
                contracted,
                unit_price,
                ..
            } => {
                let row = projected
                    .get(line.id.as_str())
                    .ok_or(MeasurementError::Incidence)?;
                title.ordinary += 1;
                title.prior = add(title.prior, row.previous_amount)?;
                title.current = add(title.current, row.current_amount)?;
                title.full = add(title.full, amount(*contracted, *unit_price)?)?;
            }
            MeasurementTerms::Incidence { .. } => title.incidences.push(line.id.as_str()),
            MeasurementTerms::Global { .. } => return Err(MeasurementError::MixedGlobalIncidence),
        }
    }
    let mut incoming = BTreeMap::<&str, usize>::new();
    let mut outgoing = BTreeMap::<&str, Vec<&str>>::new();
    for (&id, rule) in &rules {
        let MeasurementTerms::Incidence {
            eligible_titles,
            allow_percentage_bases,
            ..
        } = &rule.terms
        else {
            return Err(MeasurementError::Incidence);
        };
        let mut selected = BTreeSet::new();
        let mut dependencies = 0;
        for label in eligible_titles {
            let title = titles
                .get(label.as_str())
                .ok_or(MeasurementError::Incidence)?;
            if !selected.insert(label.as_str())
                || (title.ordinary == 0
                    && (!allow_percentage_bases
                        || title.incidences.iter().all(|&other| other == id)))
            {
                return Err(MeasurementError::Incidence);
            }
            if *allow_percentage_bases {
                for &dependency in &title.incidences {
                    if dependency != id {
                        outgoing.entry(dependency).or_default().push(id);
                        dependencies += 1;
                    }
                }
            }
        }
        incoming.insert(id, dependencies);
    }
    let mut ready = incoming
        .iter()
        .filter_map(|(&id, &count)| (count == 0).then_some(id))
        .collect::<BTreeSet<_>>();
    let mut visited = 0;
    while let Some(id) = ready.pop_first() {
        let line = rules[id];
        let MeasurementTerms::Incidence {
            contracted,
            rate,
            eligible_titles,
            allow_percentage_bases,
            ..
        } = &line.terms
        else {
            return Err(MeasurementError::Incidence);
        };
        let let_history = previous.get(id).copied();
        let mut row = primary_amount(line, let_history);
        let mut previous_base = zero();
        let mut current_base = zero();
        let mut contractual_base = zero();
        let mut components = Vec::with_capacity(eligible_titles.len());
        for label in eligible_titles {
            let title = &titles[label.as_str()];
            let (mut prior, mut current, mut full) = (title.prior, title.current, title.full);
            let mut dependencies = Vec::new();
            if *allow_percentage_bases {
                for &dep in &title.incidences {
                    if dep == id {
                        continue;
                    }
                    let other = projected.get(dep).ok_or(MeasurementError::Incidence)?;
                    prior = add(prior, other.previous_amount)?;
                    current = add(current, other.current_amount)?;
                    let MeasurementTerms::Incidence { contracted, .. } = &other.terms else {
                        return Err(MeasurementError::Incidence);
                    };
                    full = add(full, *contracted)?;
                    dependencies.push(dep.to_owned());
                }
            }
            previous_base = add(previous_base, prior)?;
            current_base = add(current_base, current)?;
            contractual_base = add(contractual_base, full)?;
            components.push(IncidenceTitleMeasurement {
                title: label.clone(),
                previous_base: prior,
                current_base: current,
                ordinary_line_count: title.ordinary,
                included_incidence_ids: dependencies,
            });
        }
        // A taxa aplica-se apenas aos componentes contratuais elegíveis, já
        // livres de glosa, reajuste, tributos, retenção, adiantamento e de si.
        if derived(contractual_base, *rate)? != *contracted {
            return Err(MeasurementError::Reconciliation);
        }
        if derived(previous_base, *rate)? != row.previous_amount
            || let_history.is_some_and(|old| {
                old.incidence
                    .as_ref()
                    .is_none_or(|memory| memory.current_base != previous_base)
            })
        {
            return Err(MeasurementError::History);
        }
        let current = derived(current_base, *rate)?;
        row.current_amount = current;
        row.period_amount = minus(current, row.previous_amount)?;
        row.remaining_amount = minus(*contracted, current)?;
        row.incidence = Some(IncidenceMemory {
            previous_base,
            current_base,
            titles: components,
        });
        projected.insert(id, row);
        visited += 1;
        if let Some(dependents) = outgoing.get(id) {
            for &dep in dependents {
                let count = incoming.get_mut(dep).ok_or(MeasurementError::Incidence)?;
                *count = count.checked_sub(1).ok_or(MeasurementError::Incidence)?;
                if *count == 0 {
                    ready.insert(dep);
                }
            }
        }
    }
    if visited != rules.len() {
        return Err(MeasurementError::Incidence);
    }
    Ok(())
}
