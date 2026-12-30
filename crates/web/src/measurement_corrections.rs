//! #41 e #43. Correção do que já foi medido, sem reduzir escopo futuro.
use crate::{projects::display_instant, record_form::*};
use canteiro_contracts::authorized_requests::*;
use canteiro_domain::EntityId;
use leptos::prelude::*;

pub const PAGE: &str = "/privado/correcoes";
pub const ACTION: &str = "/privado/correcoes/acao";

pub fn link(contract: EntityId, work: EntityId) -> String {
    format!("{PAGE}?registro={contract}:{work}")
}

fn scope(d: &CorrectionDetail) -> AnyView {
    view! {{hidden_value("contract", d.contract)}{hidden_value("work", d.work)}}.into_any()
}

fn suppress(form: &FormPage<'_>, d: &CorrectionDetail, m: &DraftMeasurement) -> AnyView {
    let f = form.draft("suppress");
    let rows = d
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            view! {
                <fieldset class="record-form"><legend>{format!("{} · {}", l.group, l.label)}</legend>
                    <p>{format!("Reconhecido até agora: {} {} no valor de {}.", number(l.accumulated), l.unit, money(l.amount))}</p>
                    {hidden_value(&format!("line_{i}"), &l.id)}
                    {f.optional(&format!("value_{i}"), "Novo acumulado correto", "", 48)}
                    {f.optional(&format!("why_{i}"), "Justificativa deste item", "", 500)}
                </fieldset>
            }
        })
        .collect_view();
    form.section(
        f,
        "suppress",
        "Propor supressão de serviço já medido",
        "Preencha somente os itens medidos a maior. O lote segue inteiro para decisão e só muda o rascunho atual depois de aprovado. O escopo do contrato não diminui.",
        "Enviar lote para decisão",
        view! {
            {scope(d)}{hidden_value("measurement", m.id)}{hidden_value("measurement_version", m.version)}
            {hidden_value("rows", d.lines.len())}
            {rows}
            {f.select("document", "Documento de suporte, se houver", "", document_options(&d.documents), false)}
            {f.text("reason", "Motivo do lote", "", 500)}
        },
    )
}

fn lots(form: &FormPage<'_>, d: &CorrectionDetail) -> AnyView {
    let none = d.lots.is_empty();
    let cards = d
        .lots
        .iter()
        .map(|l| {
            let f = form.draft_of("annul", "lot", l.id);
            let effect = if l.consolidated {
                "Este lote já integra uma medição definitiva. A anulação devolve a execução na medição em conferência, com preço, fator e centavos originais. Títulos e baixas existentes não mudam; a diferença entra na próxima parcela."
            } else {
                "Este lote ainda não foi consolidado. A anulação devolve a posição anterior ao rascunho, que precisará ser salvo e conferido de novo."
            };
            let annul = (l.active && d.may_propose && d.draft.is_some()).then(|| form.section(
                f, "annul", "Propor anulação deste lote", effect, "Enviar anulação para decisão",
                view! {
                    {scope(d)}{hidden_value("lot", l.id)}
                    {f.select("document", "Documento de suporte, se houver", "", document_options(&d.documents), false)}
                    {f.text("reason", "Justificativa da anulação", "", 500)}
                },
            ));
            let state = if l.outcome == RequestOutcome::Approved && !l.active && l.kind != RequestKind::SuppressionAnnulment {
                "Anulado"
            } else {
                l.outcome.label()
            };
            view! {
                <details class="foundation-card">
                    <summary>{format!("{} · medição {} · {state}", l.kind.label(), l.lot.sequence)}</summary>
                    <p>{format!("Proposto em {}", display_instant(&l.recorded_at))}</p>
                    {crate::authorized_requests::lot(&l.lot)}{annul}
                </details>
            }
        })
        .collect_view();
    view! {
        <section><h2>"Lotes e anulações"</h2>
            {none.then(|| view! {<p class="foundation-card">"Nenhuma correção de quantidade foi proposta nesta obra."</p>})}
            {cards}
        </section>
    }
    .into_any()
}

fn adjustments(form: &FormPage<'_>, d: &CorrectionDetail) -> AnyView {
    if d.adjustments.is_empty() {
        return ().into_any();
    }
    let cards = d
        .adjustments
        .iter()
        .map(|p| {
            let f = form.draft_of("adjust", "measurement", p.measurement);
            let mut rows = vec![
                ("Situação na consolidação", p.status.clone()),
                ("Reconhecido na medição", money(p.recognized)),
                ("Diferenças já aprovadas", money(p.corrected)),
            ];
            if let Some((total, difference)) = p.preview {
                rows.push(("Novo total devido", money(total)));
                rows.push(("Diferença a registrar", money(difference)));
            }
            let send = p.preview.filter(|v| !v.1.value().is_zero() && !p.pending && d.may_propose).map(|(_, difference)| {
                let effect = if difference.value().is_negative() {
                    "A diferença é negativa. Depois de aprovada, vira crédito a compensar e nunca nova cobrança."
                } else {
                    "Depois de aprovada, somente a diferença fica disponível para faturamento."
                };
                form.section(f, "adjust", "Enviar diferença para decisão", effect, "Enviar diferença", view! {
                    {scope(d)}{hidden_value("measurement", p.measurement)}{hidden_value("measurement_version", p.version)}
                    {hidden_value("expected_difference", difference)}
                    {f.select("document", "Documento que comprova o índice ou a correção", "", document_options(&d.documents), true)}
                    {f.text("reason", "Motivo da diferença", "", 500)}
                })
            });
            view! {
                <article class="foundation-card"><h3>{format!("Medição {}", p.sequence)}</h3>
                    {facts(rows)}
                    {p.pending.then(|| view! {<p>"Há uma diferença aguardando decisão."</p>})}
                    {p.impediment.clone().map(|m| view! {<p>{m}</p>})}
                    {send}
                </article>
            }
        })
        .collect_view();
    view! {
        <section><h2>"Diferenças de reajuste"</h2>
            <p>"O valor reconhecido e o fator congelado permanecem no histórico. Registre o índice definitivo ou sua retificação em Reajuste e envie aqui somente a diferença."</p>
            {cards}
        </section>
    }
    .into_any()
}

pub fn page(
    data: &CorrectionPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage {
            context,
            csrf: &data.csrf,
            action: ACTION,
            raw,
            key,
        };
        let options = data
            .choices
            .iter()
            .map(|c| (format!("{}:{}", c.contract, c.work), c.label.clone()))
            .collect();
        let current = data
            .detail
            .as_ref()
            .map(|d| format!("{}:{}", d.contract, d.work))
            .unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let propose = match &d.draft {
                Some(m) if d.may_propose && !d.lines.is_empty() => suppress(&form, d, m),
                Some(_) if d.may_propose => view! {<p class="foundation-card">"Ainda não há execução reconhecida em medição definitiva para corrigir."</p>}.into_any(),
                None => view! {<p class="foundation-card">"Abra a próxima medição para propor a supressão. A correção entra no período em conferência."</p>}.into_any(),
                _ => view! {<p class="foundation-card">"Para propor, use uma conta com segundo fator e permissão de conferir medições."</p>}.into_any(),
            };
            view! {
                <section><h2>{d.label.clone()}</h2>
                    <p>"Aqui se corrige execução medida a maior. Para retirar serviço ainda não executado, use "<a href="/privado/pre-aditivos">"Pré-aditivos"</a>". As decisões ficam em "<a href="/privado/decisoes">"Decisões"</a>"."</p>
                    {propose}
                </section>
                {lots(&form, d)}
                {adjustments(&form, d)}
            }
        });
        view! {{picker(PAGE, "registro", "Obra e contrato", &current, options)}{detail}}
    });
    crate::record_form::document(
        "Correções de medição",
        "Corrija quantidade ou reajuste já reconhecido por decisão inteira e rastreável.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
