//! #40. Diferencia proposta liberada de alteração formal já eficaz.
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::formal_amendments::*;
use canteiro_domain::{
    EntityId, formal_amendments::FormalAmendment, measurement_calculation::AmendmentEffect,
};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/aditivos";
pub const ACTION: &str = "/privado/aditivos/acao";

pub fn link(contract: EntityId) -> String {
    format!("{PAGE}?contrato={contract}")
}

fn effects(act: &FormalAmendment) -> AnyView {
    let c = &act.calculation;
    let lines = c
        .lines
        .iter()
        .map(|l| {
            vec![
                format!("{} · {}", l.service, l.label),
                format!("{} {}", number(l.before_quantity), l.unit),
                format!("{} {}", number(l.after_quantity), l.unit),
                money(l.delta),
            ]
        })
        .collect();
    let deadlines = c
        .deadlines
        .iter()
        .map(|d| {
            view! {<li>{format!(
                "Execução: término original {}, anterior {}, novo {}. Prazo original de {} dias, acumulado de {} e acréscimo de {}.",
                display_date(d.original_end), display_date(d.previous_end), display_date(d.proposed_end),
                d.original_days, d.previous_days, d.added_days
            )}</li>}
        })
        .collect_view();
    let (mut added, mut cancelled) = (0_usize, 0_usize);
    for effect in act.works.iter().flat_map(|w| &w.effects) {
        if matches!(effect, AmendmentEffect::Cancel { .. }) {
            cancelled += 1;
        } else {
            added += 1;
        }
    }
    let residuals = act
        .residuals
        .iter()
        .map(|r| {
            view! {<li>{format!(
                "{}: aprovado {}, mensurável {}. Diferença identificada de {}.",
                r.service, money(r.approved), money(r.measurable), money(r.difference)
            )}</li>}
        })
        .collect_view();
    let has_residual = !act.residuals.is_empty();
    view! {
        {facts(vec![
            ("Data de eficácia", display_date(act.instrument.effective_on)),
            ("Valor anterior", money(c.current_total)),
            ("Efeito líquido", money(c.net_change)),
            ("Valor vigente após o ato", money(c.proposed_total)),
            ("Vigência anterior", display_date(c.previous_valid_until)),
            ("Vigência após o ato", display_date(c.proposed_valid_until)),
            ("Segmentos novos", added.to_string()),
            ("Saldos retirados", cancelled.to_string()),
        ])}
        {table("Serviços alterados", &["Serviço", "Quantidade anterior", "Quantidade vigente", "Diferença"], lines)}
        <ul>{deadlines}</ul>
        {has_residual.then(|| view! {<h4>"Diferenças de centavos identificadas"</h4><ul>{residuals}</ul>})}
    }
    .into_any()
}

fn request_fields(d: &FormalAmendmentDetail, f: Draft<'_>) -> AnyView {
    let proposals = d
        .released
        .iter()
        .map(|p| (format!("{}:{}", p.id, p.version), p.title.clone()))
        .collect();
    view! {
        {hidden_value("contract", d.id)}
        {hidden_value("contract_version", d.version)}
        {f.select("proposal", "Proposta liberada", "", proposals, true)}
        {f.select("document", "Aditivo assinado em PDF", "", document_options(&d.documents), true)}
        {f.date("effective_on", "Data do aditivo", "", true)}
        {d.global.then(|| f.optional("acceptance", "Critério de aceite da etapa suplementar", "", 900))}
        {f.text("reason", "Motivo do registro", "", 500)}
    }
    .into_any()
}

fn detail(
    form: &FormPage<'_>,
    d: &FormalAmendmentDetail,
    preview: Option<&FormalizePreview>,
) -> AnyView {
    let works = d
        .works
        .iter()
        .map(|w| {
            vec![
                w.name.clone(),
                display_date(w.original_end),
                display_date(w.current_end),
            ]
        })
        .collect();
    let window = d.window.map_or_else(
        || "Ainda não há data elegível. O aditivo precisa ser posterior à última medição definitiva e caber na vigência.".to_owned(),
        |w| format!("Datas admitidas: de {} a {}.", display_date(w.from), display_date(w.to)),
    );
    let confirm = preview.map(|p| {
        let raw = form.raw;
        let repeated = ["contract", "contract_version", "proposal", "document", "effective_on", "acceptance", "reason"]
            .into_iter()
            .filter_map(|name| raw.get(name).map(|v| hidden_value(name, v)))
            .collect_view();
        view! {
            <section class="foundation-card"><h2>"Confira antes de aplicar"</h2>
                <p>"Nada foi alterado até aqui. Ao aplicar, o valor, o saldo e os prazos abaixo passam a valer para as próximas medições. O que já foi medido permanece como está."</p>
                <p>{format!("{} · {}", p.act.title, p.act.document.name)}</p>
                {effects(&p.act)}
                {form.form("apply", "Aplicar aditivo", "Aplicar aditivo ao contrato", view! {
                    {repeated}{hidden_value("confirmation", &p.confirmation)}
                })}
            </section>
        }
    });
    let f = form.draft("preview");
    let history = d
        .history
        .iter()
        .map(|item| {
            let title = format!("Aditivo {} · {}", item.act.sequence, item.act.title);
            let detail = format!(
                "{} · registrado em {} · {}",
                item.act.document.name,
                display_instant(&item.recorded_at),
                item.reason
            );
            view! {<details class="record-summary"><summary>{title}</summary><p>{detail}</p>{effects(&item.act)}</details>}
        })
        .collect_view();
    let none = d.history.is_empty();
    view! {
        <section class="foundation-card"><h2>{d.name.clone()}</h2>
            {facts(vec![
                ("Valor original", money(d.original_value)),
                ("Valor vigente", money(d.current_value)),
                ("Vigência original", display_date(d.original_valid_until)),
                ("Vigência atual", display_date(d.current_valid_until)),
            ])}
            {table("Prazo de execução por obra", &["Obra", "Término original", "Término formal vigente"], works)}
            <p>{window}</p>
        </section>
        {confirm}
        {(d.may_formalize && d.released.is_empty()).then(|| view! {<p class="foundation-card">"Não há proposta liberada aguardando formalização. Prepare e aprove a alteração em Pré-aditivos."</p>})}
        {(d.may_formalize && !d.released.is_empty() && d.window.is_some()).then(|| view! {
            <section class="foundation-card"><h2>"Formalizar proposta liberada"</h2>
                <p>"A proposta liberada ainda não muda o contrato. Selecione o instrumento assinado para conferir os efeitos."</p>
                {form.form("preview", "Conferir efeitos do aditivo", "Conferir efeitos", request_fields(d, f))}
            </section>
        })}
        {(!d.may_formalize).then(|| view! {<p class="foundation-card">"Para formalizar, use uma conta com segundo fator, permissão de editar o contrato e contrato com ordem de início."</p>})}
        <section class="foundation-card"><h2>"Alterações formais eficazes"</h2>
            {none.then(|| view! {<p>"Nenhum aditivo foi formalizado neste contrato."</p>})}
            {history}
        </section>
    }
    .into_any()
}

pub fn page(
    data: &FormalAmendmentPage,
    preview: Option<&FormalizePreview>,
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
            .contracts
            .iter()
            .map(|(id, name)| (id.to_string(), name.clone()))
            .collect();
        let current = data
            .detail
            .as_ref()
            .map(|d| d.id.to_string())
            .unwrap_or_default();
        view! {
            {picker(PAGE, "contrato", "Contrato formalizado", &current, options)}
            {data.detail.as_ref().map(|d| detail(&form, d, preview))}
        }
    });
    crate::record_form::document(
        "Aditivos",
        "Aplique ao contrato uma alteração já liberada, com o instrumento assinado e a data de eficácia.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
