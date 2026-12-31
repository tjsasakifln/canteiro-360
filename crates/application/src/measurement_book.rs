//! Um único conjunto de valores da revisão definitiva alimenta PDF e XLSX.
//! Não recalcula os itens, não usa a posição corrente nem cria parcela.
use canteiro_contracts::measurement_book::BookPayment;
use canteiro_contracts::measurement_finalization::FinalizationSnapshot;
use canteiro_domain::{
    decimal::{CalculationPolicy, ExactDecimal, Money, POLICY_ID},
    measurement_adjustment::AdjustmentStatus,
    measurement_calculation::MeasurementTerms,
    measurement_review::{ReviewEvent, ReviewPhoto},
};
use std::collections::BTreeMap;

pub use crate::auth::organizations::measurement_book::{BookWorkerError, run_next};

mod pdf;
mod xlsx;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RenderError {
    Snapshot,
    Photo,
    Limit,
    Render,
}

impl RenderError {
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Photo => "photo",
            Self::Limit => "limit",
            Self::Render => "render",
        }
    }
}

pub(crate) struct BookSource {
    pub snapshot: FinalizationSnapshot,
    pub organization: String,
    pub requested_at: String,
    pub payment: BookPayment,
    pub release: Option<(String, Money)>,
    pub images: Vec<BookImage>,
}

pub(crate) struct BookImage {
    pub photo: ReviewPhoto,
    pub kind: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
enum Cell {
    Text(String),
    Number(String, bool),
}

impl Cell {
    fn raw(&self) -> &str {
        match self {
            Self::Text(value) | Self::Number(value, _) => value,
        }
    }

    fn shown(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Number(value, false) => canteiro_contracts::forms::format_decimal_pt_br(value),
            Self::Number(value, true) => format!(
                "R$ {}",
                canteiro_contracts::forms::format_decimal_pt_br(value)
            ),
        }
    }
}

fn text(v: impl std::fmt::Display) -> Cell {
    Cell::Text(v.to_string())
}
fn number(v: impl std::fmt::Display) -> Cell {
    Cell::Number(v.to_string(), false)
}
fn optional(v: Option<impl std::fmt::Display>) -> Cell {
    v.map_or_else(|| text(""), number)
}
fn money(v: Money) -> Cell {
    Cell::Number(v.to_string(), true)
}
fn optional_money(v: Option<Money>) -> Cell {
    v.map_or_else(|| text(""), money)
}

struct Sheet {
    tab: &'static str,
    title: &'static str,
    cols: &'static [&'static str],
    rows: Vec<Vec<Cell>>,
}

fn reconcile(data: &BookSource) -> Result<(), RenderError> {
    let s = &data.snapshot;
    let t = &s.totals;
    let sum = |a: &[Money]| {
        a.iter()
            .try_fold(ExactDecimal::ZERO, |v, m| v.checked_add(m.value()))
            .map_err(|_| RenderError::Snapshot)
    };
    let adjustment_valid = match s.adjustment.status {
        AdjustmentStatus::NotApplicable => {
            s.adjustment.lines.is_empty() && t.adjustment.value() == ExactDecimal::ZERO
        }
        AdjustmentStatus::Definitive | AdjustmentStatus::Provisional => {
            let proven = s
                .adjustment
                .lines
                .iter()
                .try_fold(ExactDecimal::ZERO, |v, entry| {
                    let amount = entry.amount.ok_or(RenderError::Snapshot)?;
                    v.checked_add(amount.value())
                        .map_err(|_| RenderError::Snapshot)
                })?;
            proven == t.adjustment.value()
                && (s.adjustment.status == AdjustmentStatus::Definitive
                    || s.adjustment.approval.is_some())
        }
        AdjustmentStatus::Manual => s.adjustment.approval.is_some(),
        AdjustmentStatus::Pending => false,
    };
    if !adjustment_valid {
        return Err(RenderError::Snapshot);
    }
    let mut groups = BTreeMap::<&str, [ExactDecimal; 4]>::new();
    let mut line_totals = [ExactDecimal::ZERO; 4];
    for r in &s.position.lines {
        let group = groups.entry(&r.group).or_insert([ExactDecimal::ZERO; 4]);
        for ((balance, consolidated), delta) in group.iter_mut().zip(line_totals.iter_mut()).zip([
            r.previous_amount,
            r.current_amount,
            r.period_amount,
            r.remaining_amount,
        ]) {
            *balance = balance
                .checked_add(delta.value())
                .map_err(|_| RenderError::Snapshot)?;
            *consolidated = consolidated
                .checked_add(delta.value())
                .map_err(|_| RenderError::Snapshot)?;
        }
    }
    if groups.len() != s.position.groups.len()
        || s.position.groups.iter().any(|g| {
            groups.remove(g.group.as_str())
                != Some([
                    g.previous_amount.value(),
                    g.current_amount.value(),
                    g.period_amount.value(),
                    g.remaining_amount.value(),
                ])
        })
        || !groups.is_empty()
        || line_totals
            != [
                s.position
                    .accumulated
                    .value()
                    .checked_sub(t.base.value())
                    .map_err(|_| RenderError::Snapshot)?,
                s.position.accumulated.value(),
                t.base.value(),
                t.remaining.value(),
            ]
        || sum(&[t.base, t.adjustment])? != t.period.value()
        || sum(&[t.previous_accumulated, t.period])? != t.accumulated.value()
        || (s.position.total, s.position.remaining, s.adjustment.amount)
            != (t.base, t.remaining, t.adjustment)
        || data.release.as_ref().is_some_and(|(_, v)| *v != t.period)
        || (data.payment == BookPayment::Released) != data.release.is_some()
        || (s.header.purpose == canteiro_domain::measurement_records::MeasurementPurpose::Final)
            && data.payment == BookPayment::Pending
        || (s.header.purpose == canteiro_domain::measurement_records::MeasurementPurpose::Partial)
            && data.payment == BookPayment::AwaitingFinalReceipt
    {
        return Err(RenderError::Snapshot);
    }
    Ok(())
}

pub(crate) fn book_photos(snapshot: &FinalizationSnapshot) -> Vec<ReviewPhoto> {
    let mut photos = BTreeMap::new();
    for source in &snapshot.review_events {
        if let ReviewEvent::PhotoAttached { photo } = &source.event {
            photos.insert(
                (
                    photo.reference.document.id,
                    photo.reference.document.version,
                ),
                photo.clone(),
            );
        }
    }
    photos.into_values().collect()
}

fn sheets(data: &BookSource) -> Vec<Sheet> {
    let s = &data.snapshot;
    let t = &s.totals;
    let r = &s.position.reference;
    let mut cover = vec![
        vec![text("Empresa"), text(&data.organization)],
        vec![text("Obra"), text(&s.work_label)],
        vec![text("Contrato"), text(&s.contract_label)],
        vec![text("Medição"), number(s.sequence)],
        vec![
            text("Revisão financeira definitiva"),
            number(s.definitive_version),
        ],
        vec![text("Revisão dos quantitativos"), number(s.source_version)],
        vec![text("Revisão da conferência"), number(s.review_version)],
        vec![text("Versão da comissão"), number(s.commission_version)],
        vec![text("Versão do contrato"), number(r.contract_version)],
        vec![
            text("Versão do cronograma aprovado"),
            number(s.schedule_version),
        ],
        vec![
            text("Versão da regra de aprovação"),
            number(s.authority.version),
        ],
        vec![
            text("Versão do orçamento aprovado"),
            number(r.budget_revision),
        ],
        vec![
            text("Versão das etapas globais"),
            optional(r.global_plan_version),
        ],
        vec![text("Período inicial"), text(s.header.starts_on)],
        vec![text("Período final"), text(s.header.ends_on)],
        vec![text("Competência"), text(s.header.competence)],
        vec![text("Tipo"), text(s.header.purpose.label())],
        vec![
            text("Ritmo informado"),
            text(s.header.rhythm.map_or("", |r| r.label())),
        ],
        vec![
            text("Situação do cronograma"),
            text(s.header.schedule_status.map_or("", |r| r.label())),
        ],
        vec![
            text("Avanço físico informado (%)"),
            optional(s.header.physical_percent),
        ],
        vec![text("Justificativa da capa"), text(&s.header.explanation)],
        vec![text("Definitivo registrado em UTC"), text(&s.recorded_at)],
        vec![
            text("Corte da posição técnica em UTC"),
            text(&s.position_as_of),
        ],
        vec![text("Corte deste caderno em UTC"), text(&data.requested_at)],
        vec![
            text("Política de cálculo"),
            text(match s.position.policy {
                CalculationPolicy::C360Decimal1 => POLICY_ID,
            }),
        ],
        vec![text("Valor base do período após glosas"), money(t.base)],
        vec![text("Reajuste desta medição"), money(t.adjustment)],
        vec![text("Valor bruto do período"), money(t.period)],
        vec![
            text("Acumulado bruto anterior"),
            money(t.previous_accumulated),
        ],
        vec![text("Acumulado bruto atual"), money(t.accumulated)],
        vec![
            text("Acumulado base atual sem reajuste"),
            money(s.position.accumulated),
        ],
        vec![text("Saldo base restante"), money(t.remaining)],
        vec![text("Situação da parcela"), text(data.payment.label())],
        vec![
            text("Precisão na planilha"),
            text(
                "Decimais com mais de 15 algarismos significativos são preservados em texto, sem arredondamento do Excel.",
            ),
        ],
    ];
    if let Some((id, amount)) = &data.release {
        cover.extend([
            vec![
                text("Solicitação de pagamento: parcela liberada"),
                money(*amount),
            ],
            vec![text("Identificação da parcela liberada"), text(id)],
            vec![
                text("Observação"),
                text("Este documento não é fatura, baixa, recibo nem prova de recebimento."),
            ],
        ]);
    }
    let groups = s
        .position
        .groups
        .iter()
        .map(|g| {
            vec![
                text(&g.group),
                money(g.previous_amount),
                money(g.current_amount),
                money(g.period_amount),
                money(g.remaining_amount),
            ]
        })
        .collect();
    let lines = s
        .position
        .lines
        .iter()
        .map(|line| {
            let (kind, unit, ceiling, price, detail) = match &line.terms {
                MeasurementTerms::Unit {
                    contracted,
                    unit,
                    unit_price,
                    priced_on,
                    ..
                } => (
                    "Preço unitário",
                    text(unit),
                    number(contracted),
                    number(unit_price),
                    text(format!("Data do preço: {priced_on}")),
                ),
                MeasurementTerms::Global {
                    base, acceptance, ..
                } => (
                    "Etapa global",
                    text("%"),
                    number(100),
                    money(*base),
                    text(acceptance),
                ),
                MeasurementTerms::Incidence {
                    contracted,
                    rate,
                    eligible_titles,
                    ..
                } => (
                    "Incidência",
                    text("%"),
                    money(*contracted),
                    number(rate),
                    text(eligible_titles.join(", ")),
                ),
            };
            vec![
                text(&line.id),
                text(&line.group),
                text(&line.label),
                text(kind),
                unit,
                ceiling,
                price,
                optional(line.previous),
                optional(line.current),
                optional(line.difference),
                optional(line.remaining),
                money(line.previous_amount),
                money(line.current_amount),
                money(line.period_amount),
                money(line.remaining_amount),
                text(if line.excluded_current_progress {
                    "Glosado"
                } else {
                    ""
                }),
                detail,
            ]
        })
        .collect();
    let mut details = Vec::new();
    for line in &s.position.lines {
        if let Some(incidence) = &line.incidence {
            for title in &incidence.titles {
                details.push(vec![
                    text(&line.id),
                    text("Base explícita da incidência"),
                    text(&title.title),
                    money(title.previous_base),
                    money(title.current_base),
                    text(""),
                    text(title.included_incidence_ids.join(", ")),
                ]);
            }
        }
        for item in &line.stage_allocations {
            details.push(vec![
                text(&line.id),
                text("Rateio informativo da etapa"),
                text(format!("{} · {}", item.id, item.label)),
                money(item.previous_amount),
                money(item.current_amount),
                money(item.period_amount),
                text(if item.received_residual {
                    "Resíduo de centavo atribuído"
                } else {
                    "Não somar à etapa"
                }),
            ]);
        }
    }
    let mut adjustment = vec![vec![
        text("Total desta revisão"),
        text(s.adjustment.status.label()),
        text(""),
        text(""),
        text(""),
        text(""),
        text(""),
        text(""),
        text(""),
        text(""),
        money(t.adjustment),
        text(""),
    ]];
    for seg in &s.adjustment.lines {
        let source = |i: &canteiro_domain::measurement_adjustment::Observation| {
            format!(
                "Publicação {} · revisão {} · documento {} v{}",
                i.value.published_on, i.revision, i.document.id, i.document.version
            )
        };
        let proofs = [seg.index_base.as_ref(), seg.index_current.as_ref()]
            .into_iter()
            .flatten()
            .map(source)
            .collect::<Vec<_>>()
            .join(" | ");
        adjustment.push(vec![
            text(seg.service_id.as_deref().unwrap_or("Obra")),
            text(&seg.terms.source),
            text(seg.terms.price_base_on),
            text(
                seg.cycle_starts_on
                    .map_or_else(|| "Antes da carência".into(), |d| d.to_string()),
            ),
            text(seg.index_base_on),
            text(
                seg.index_current_on
                    .map_or_else(String::new, |d| d.to_string()),
            ),
            optional(seg.index_base.as_ref().map(|i| i.value.value)),
            optional(seg.index_current.as_ref().map(|i| i.value.value)),
            money(seg.base),
            optional(seg.factor),
            optional_money(seg.amount),
            text(proofs),
        ]);
        for part in &seg.basis {
            let day = part.performed_on.map_or_else(
                || "Período íntegro no mesmo ciclo".to_owned(),
                |d| format!("Execução em {d}"),
            );
            let record = part.evidence.as_ref().map_or(day.clone(), |e| {
                format!("{day} · documento {} v{}", e.id, e.version)
            });
            details.push(vec![
                text(&part.id),
                text("Base documentada do reajuste"),
                text(&part.label),
                text(""),
                money(part.base),
                text(""),
                text(record),
            ]);
        }
    }
    if let Some(approval) = &s.adjustment.approval {
        adjustment.push(vec![
            text("Aprovação documentada"),
            text(&approval.reason),
            text(""),
            text(""),
            text(""),
            text(""),
            text(""),
            text(""),
            text(""),
            text(""),
            text(""),
            text(format!(
                "{} v{}",
                approval.document.id, approval.document.version
            )),
        ]);
    }
    if s.adjustment.status == AdjustmentStatus::Manual {
        adjustment.push(vec![text("Valor reconhecido"),text("Prevalece o valor manual da capa. Índices e cálculos dos segmentos ficam apenas como memória."),text(""),text(""),text(""),text(""),text(""),text(""),text(""),text(""),text(""),text("")]);
    }
    let mut evidence = Vec::new();
    for member in &s.commission.members {
        evidence.push(vec![
            text("Comissão"),
            text(&member.name),
            text(member.assignment.role.label()),
            text(format!(
                "{} a {}",
                member.assignment.starts_on, member.assignment.ends_on
            )),
            text(format!(
                "{} · Designação {} v{}",
                member.responsibility_number,
                member.appointment.reference.id,
                member.appointment.reference.version
            )),
            text(&member.assignment.function),
        ]);
    }
    for item in &s.header.evidence {
        evidence.push(vec![
            text("Diário confirmado"),
            text(item.diary_id),
            text(""),
            text(""),
            number(item.version),
            text(""),
        ]);
    }
    for row in &s.review_events {
        let row = match &row.event {
            ReviewEvent::Evaluated { item, evaluation } => vec![
                text("Avaliação"),
                text(item),
                text(evaluation.decision.label()),
                text(""),
                text(evaluation.commission_version),
                text(&evaluation.note),
            ],
            ReviewEvent::PhotoAttached { photo } => vec![
                text("Foto"),
                text(&photo.name),
                text(&photo.group),
                text(photo.captured_on),
                text(format!(
                    "Diário {} v{} · Documento {} v{}",
                    photo.reference.diary,
                    photo.reference.diary_version,
                    photo.reference.document.id,
                    photo.reference.document.version
                )),
                text(format!("SHA-256 {}", photo.sha256)),
            ],
            ReviewEvent::ExceptionProposed { group, proposal } => vec![
                text("Exceção proposta"),
                text(&proposal.document.name),
                text(group),
                text(""),
                text(format!(
                    "{} v{}",
                    proposal.document.reference.id, proposal.document.reference.version
                )),
                text(&proposal.reason),
            ],
            ReviewEvent::ExceptionApproved { group, approval } => vec![
                text("Exceção aprovada"),
                text(""),
                text(group),
                text(""),
                text(""),
                text(&approval.reason),
            ],
            ReviewEvent::Returned { reason } => vec![
                text("Devolução"),
                text(""),
                text(""),
                text(""),
                text(""),
                text(reason),
            ],
            ReviewEvent::Validated { on, note, .. } => vec![
                text("Validação técnica"),
                text(""),
                text(""),
                text(on),
                text(""),
                text(note),
            ],
        };
        evidence.push(row);
    }
    vec![
        Sheet {
            tab: "Capa",
            title: "Capa e situação financeira",
            cols: &["Campo", "Valor"],
            rows: cover,
        },
        Sheet {
            tab: "Grupos",
            title: "Resumo por grupo",
            cols: &[
                "Grupo",
                "Anterior",
                "Acumulado atual",
                "Valor no período",
                "Saldo",
            ],
            rows: groups,
        },
        Sheet {
            tab: "Quantitativos",
            title: "Quantitativos · contratado e executado",
            cols: &[
                "Código",
                "Grupo",
                "Serviço ou etapa",
                "Regime",
                "Unidade",
                "Contratado ou limite",
                "Preço ou fator",
                "Quantidade anterior",
                "Quantidade atual",
                "Diferença do período",
                "Saldo físico",
                "Valor anterior",
                "Valor atual",
                "Valor no período",
                "Saldo em valor",
                "Glosa",
                "Referência ou critério de entrega",
            ],
            rows: lines,
        },
        Sheet {
            tab: "Reajuste",
            title: "Reajuste e índices",
            cols: &[
                "Escopo",
                "Série ou estado",
                "Data-base do preço",
                "Aniversário do ciclo",
                "Competência I0",
                "Competência do índice",
                "I0",
                "Índice do ciclo",
                "Base",
                "Fator",
                "Valor calculado no segmento",
                "Publicações e comprovantes",
            ],
            rows: adjustment,
        },
        Sheet {
            tab: "Memoria",
            title: "Memória de cálculo, rateios e incidências",
            cols: &[
                "Código",
                "Tipo",
                "Origem",
                "Base anterior",
                "Base atual",
                "Valor no período",
                "Observação",
            ],
            rows: details,
        },
        Sheet {
            tab: "Evidencias",
            title: "Comissão e evidências",
            cols: &[
                "Tipo",
                "Identificação",
                "Grupo ou função",
                "Data",
                "Versão ou documento",
                "Observação",
            ],
            rows: evidence,
        },
    ]
}

pub(crate) fn render(data: BookSource) -> Result<(Vec<u8>, Vec<u8>), RenderError> {
    reconcile(&data)?;
    let sheets = sheets(&data);
    let xlsx = xlsx::write(&sheets)?;
    let pdf = pdf::write(&data, &sheets)?;
    Ok((pdf, xlsx))
}

/// Relatórios usam os mesmos arquivos do caderno, com outra origem de dados.
pub(crate) fn render_report(
    title: &str,
    footer: &str,
    cover: Vec<(String, String)>,
    columns: &'static [&'static str],
    rows: Vec<Vec<ReportValue>>,
) -> Result<(Vec<u8>, Vec<u8>), RenderError> {
    let sheets = [
        Sheet {
            tab: "Capa",
            title: "Posição",
            cols: &["Campo", "Conteúdo"],
            rows: cover
                .into_iter()
                .map(|(name, value)| vec![text(name), text(value)])
                .collect(),
        },
        Sheet {
            tab: "Dados",
            title: "Registros",
            cols: columns,
            rows: rows
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|v| match v {
                            ReportValue::Text(value) => Cell::Text(value),
                            ReportValue::Number(value) => Cell::Number(value, false),
                            ReportValue::Money(value) => money(value),
                        })
                        .collect()
                })
                .collect(),
        },
    ];
    let xlsx = xlsx::write(&sheets)?;
    Ok((pdf::listing(title, footer, &sheets)?, xlsx))
}

pub(crate) enum ReportValue {
    Text(String),
    Number(String),
    Money(Money),
}

#[cfg(test)]
mod tests;
