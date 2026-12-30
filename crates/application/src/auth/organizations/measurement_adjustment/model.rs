use super::*;
use canteiro_domain::measurement_calculation::{MeasurementLine, MeasurementTerms};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Event {
    ServiceSeries {
        service: String,
        source: String,
    },
    Observation {
        input: ObservationInput,
    },
    Revision {
        input: ObservationInput,
    },
    Allocation {
        line: String,
        parts: Vec<DatedBase>,
    },
    Propose {
        manual: bool,
        amount: Money,
        basis: String,
    },
    Approve {
        grant: EntityId,
    },
    Complement {
        original_release: EntityId,
        grant: EntityId,
        recognized: Money,
        definitive: Money,
        difference: Money,
        memory: String,
    },
}

impl Event {
    pub fn key(&self) -> &'static str {
        match self {
            Self::ServiceSeries { .. } => "service_series",
            Self::Observation { .. } => "observation",
            Self::Revision { .. } => "revision",
            Self::Allocation { .. } => "allocation",
            Self::Propose { .. } => "propose",
            Self::Approve { .. } => "approve",
            Self::Complement { .. } => "complement",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::ServiceSeries { .. } => "Série do serviço vinculada",
            Self::Observation { input } if input.quality == IndexQuality::Published => {
                "Índice publicado registrado"
            }
            Self::Observation { .. } => "Índice provisório registrado",
            Self::Revision { .. } => "Índice publicado retificado",
            Self::Allocation { .. } => "Repartição comprovada da execução",
            Self::Propose { .. } => "Valor encaminhado para aprovação",
            Self::Approve { .. } => "Valor autorizado para o cálculo",
            Self::Complement { .. } => "Diferença registrada sem repetir o valor anterior",
        }
    }
}

pub(super) struct Ledger {
    pub rows: Vec<(StoredAdjustmentEvent, Event)>,
    pub mode: Option<AdjustmentMode>,
    pub terms: Option<IndexTerms>,
    pub services: BTreeMap<String, AdjustmentServiceChoice>,
    pub series: Series,
}

impl Ledger {
    pub fn read(
        contract: &Contract,
        work: EntityId,
        rows: Vec<StoredAdjustmentEvent>,
        own_sources: &BTreeMap<String, String>,
    ) -> Result<Self, AuthError> {
        if rows.len() > 10_000 {
            return Err(invalid(
                "O histórico de reajustes precisa ser conferido antes de continuar.",
            ));
        }
        let (mode, terms) = match &contract.draft().policies.adjustment {
            AdjustmentPolicy::None => (None, None),
            AdjustmentPolicy::Index {
                mode,
                source,
                price_base_on,
                reference_on,
                interval_months,
                allow_negative,
            } => (
                Some(*mode),
                Some(IndexTerms {
                    source: source.clone(),
                    price_base_on: *price_base_on,
                    reference_on: *reference_on,
                    interval_months: *interval_months,
                    allow_negative: *allow_negative,
                }),
            ),
        };
        let work = contract.works().get(&work).ok_or_else(record_denied)?;
        let mut services =
            work.services()
                .iter()
                .map(|s| {
                    let key = s.budget_line_id.clone();
                    (
                        key.clone(),
                        AdjustmentServiceChoice {
                            id: key,
                            label: format!("{} · {}", s.item, s.description),
                            source: own_sources.get(&s.budget_line_id).cloned().unwrap_or_else(
                                || {
                                    terms
                                        .as_ref()
                                        .map_or_else(String::new, |t| t.source.clone())
                                },
                            ),
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>();
        let mut series = Series::new();
        let rows = rows
            .into_iter()
            .map(|row| {
                let event: Event = decode(&row.payload)?;
                match &event {
                    Event::ServiceSeries { service, source } => {
                        if mode != Some(AdjustmentMode::PerService) {
                            return Err(AuthError::unavailable());
                        }
                        services
                            .get_mut(service)
                            .ok_or_else(AuthError::unavailable)?
                            .source
                            .clone_from(source);
                    }
                    Event::Observation { input } | Event::Revision { input } => {
                        input.validate().map_err(adjustment_error)?;
                        let reference = (input.source.clone(), input.competence);
                        let snapshot = Observation {
                            value: input.clone(),
                            revision: row.revision,
                            document: doc_from_row(&row)?,
                        };
                        let published = series
                            .get(&reference)
                            .is_some_and(|s| s.value.quality == IndexQuality::Published);
                        // Só a retificação formal substitui uma publicação.
                        if published != matches!(event, Event::Revision { .. }) {
                            return Err(AuthError::unavailable());
                        }
                        series.insert(reference, snapshot);
                    }
                    _ => {}
                }
                Ok((row, event))
            })
            .collect::<Result<_, AuthError>>()?;
        Ok(Self {
            mode,
            terms,
            rows,
            services,
            series,
        })
    }

    pub fn sources(&self) -> BTreeSet<String> {
        match self.mode {
            Some(AdjustmentMode::PerWork) => self.terms.iter().map(|t| t.source.clone()).collect(),
            Some(AdjustmentMode::PerService) => self
                .terms
                .iter()
                .map(|t| t.source.clone())
                .chain(self.services.values().map(|s| s.source.clone()))
                .collect(),
            None => BTreeSet::new(),
        }
    }

    fn line_part(
        &self,
        line: &MeasurementLine,
        service: Option<&str>,
        price_origin: Option<CivilDate>,
        label: String,
        base: Money,
    ) -> Result<AdjustmentBase, AuthError> {
        let mut terms = self.terms.clone().ok_or_else(AuthError::unavailable)?;
        if self.mode == Some(AdjustmentMode::PerService)
            && let Some(s) = service
            && let Some(set) = self.services.get(s)
        {
            terms.source.clone_from(&set.source);
        }
        if let Some(own) = price_origin {
            terms.price_base_on = own;
            terms.reference_on = own;
        }
        let service_id = (self.mode == Some(AdjustmentMode::PerService))
            .then(|| service.unwrap_or(&line.id).to_owned());
        Ok(AdjustmentBase {
            id: service.map_or_else(|| line.id.clone(), |s| format!("{}:ajuste:{s}", line.id)),
            label,
            service_id,
            terms,
            base,
        })
    }

    pub fn bases(&self, position: &MeasurementResult) -> Result<Vec<AdjustmentBase>, AuthError> {
        let mut out = Vec::new();
        let mut corrections = zero();
        for line in &position.lines {
            if corrected(line) {
                // Execução corrigida usa a memória da origem, não este ciclo.
                corrections = add(corrections, line.period_amount).map_err(adjustment_error)?;
                continue;
            }
            if line.excluded_current_progress || line.period_amount.value().is_zero() {
                continue;
            }
            match &line.terms {
                MeasurementTerms::Unit {
                    service_key,
                    priced_on,
                    ..
                } => {
                    // Quantidade acrescida ao preço original segue o ciclo do
                    // contrato. Só preço novo tem aniversário próprio.
                    let same_price = position.lines.iter().any(|base| {
                        base.instrument.is_none()
                            && matches!(&base.terms, MeasurementTerms::Unit { service_key: key, priced_on: on, .. }
                                if key == service_key && on == priced_on)
                    });
                    let own = (line.instrument.is_some() && !same_price).then_some(*priced_on);
                    out.push(self.line_part(
                        line,
                        Some(service_key),
                        own,
                        line.label.clone(),
                        line.period_amount,
                    )?);
                }
                MeasurementTerms::Global { .. }
                    if self.mode == Some(AdjustmentMode::PerService) =>
                {
                    if line.stage_allocations.is_empty() {
                        return Err(AuthError::unavailable());
                    }
                    let sum = line
                        .stage_allocations
                        .iter()
                        .try_fold(zero(), |sum, p| add(sum, p.period_amount))
                        .map_err(adjustment_error)?;
                    if sum != line.period_amount {
                        return Err(AuthError::unavailable());
                    }
                    for part in &line.stage_allocations {
                        if !part.period_amount.value().is_zero() {
                            out.push(self.line_part(
                                line,
                                Some(&part.id),
                                None,
                                part.label.clone(),
                                part.period_amount,
                            )?);
                        }
                    }
                }
                MeasurementTerms::Incidence { .. } => {
                    let service = line.id.split_once(":servico:").map(|(_, s)| s);
                    out.push(self.line_part(
                        line,
                        service,
                        None,
                        line.label.clone(),
                        line.period_amount,
                    )?);
                }
                _ => out.push(self.line_part(
                    line,
                    None,
                    None,
                    line.label.clone(),
                    line.period_amount,
                )?),
            }
        }
        let sum = out
            .iter()
            .try_fold(corrections, |sum, p| add(sum, p.base))
            .map_err(adjustment_error)?;
        if sum != position.total {
            return Err(AuthError::unavailable());
        }
        Ok(out)
    }

    pub fn compute(
        &self,
        row: &StoredMeasurementVersion,
        review: Option<i64>,
        position: &MeasurementResult,
    ) -> Result<AdjustmentCalculation, AuthError> {
        if position.reference.contract_id.as_uuid() != row.contract_id
            || position.reference.tenant_id.as_uuid() != row.tenant_id
            || position.reference.work_id.as_uuid() != row.work_id
            || position.reference.contract_version != row.contract_version
        {
            return Err(AuthError::unavailable());
        }
        let window = period(row, review)?;
        self.mode.map_or_else(
            || Ok(AdjustmentCalculation::not_applicable(window.clone())),
            |mode| {
                let allocations = self
                    .rows
                    .iter()
                    .filter(|(r, _)| same_position(r, row, review))
                    .filter_map(|(r, e)| match e {
                        Event::Allocation { line, parts } => {
                            Some(doc_from_row(r).map(|document| {
                                (
                                    line.clone(),
                                    AllocationEvidence {
                                        parts: parts.clone(),
                                        document,
                                    },
                                )
                            }))
                        }
                        _ => None,
                    })
                    .collect::<Result<BTreeMap<_, _>, _>>()?;
                calculate(
                    mode,
                    window.clone(),
                    &self.bases(position)?,
                    &self.series,
                    &allocations,
                )
                .map_err(adjustment_error)
            },
        )
    }

    pub fn proposals<'a>(
        &'a self,
        row: &'a StoredMeasurementVersion,
        review: Option<i64>,
    ) -> impl Iterator<Item = &'a (StoredAdjustmentEvent, Event)> {
        self.rows.iter().rev().filter(move |(candidate, e)| {
            same_position(candidate, row, review) && matches!(e, Event::Propose { .. })
        })
    }

    pub fn approval(&self, proposal: i64) -> Option<&(StoredAdjustmentEvent, Event)> {
        self.rows.iter().find(|(r, e)| {
            r.related_revision == Some(proposal) && matches!(e, Event::Approve { .. })
        })
    }

    pub fn recorded_complement(
        &self,
        row: &StoredMeasurementVersion,
    ) -> Option<(i64, AdjustmentComplementView)> {
        self.rows.iter().rev().find_map(|(r, e)| match e {
            Event::Complement {
                recognized,
                definitive,
                difference,
                ..
            } if r.measurement_id == Some(row.id) && r.measurement_version == Some(row.version) => {
                Some((
                    r.revision,
                    AdjustmentComplementView {
                        recognized: *recognized,
                        definitive: *definitive,
                        difference: *difference,
                        recorded_revision: Some(r.revision),
                    },
                ))
            }
            _ => None,
        })
    }
}

/// Linha com posição fixada por lote aprovado (#41).
fn corrected(line: &MeasurementLine) -> bool {
    !matches!(line.terms, MeasurementTerms::Incidence { .. })
        && !line.technically_assessable
        && line.difference.is_some_and(|d| !d.is_zero())
}

pub(super) fn same_position(
    saved: &StoredAdjustmentEvent,
    row: &StoredMeasurementVersion,
    review: Option<i64>,
) -> bool {
    saved.contract_id == row.contract_id
        && saved.work_id == row.work_id
        && saved.measurement_id == Some(row.id)
        && saved.measurement_version == Some(row.version)
        && saved.review_version == review
}
