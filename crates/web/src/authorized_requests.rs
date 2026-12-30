//! Decisões integrais de correções de medição e autorizações financeiras.
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::authorized_requests::*;
use canteiro_domain::measurement_suppression::SuppressionLot;
use leptos::prelude::*;

pub const PAGE: &str = "/privado/decisoes";
pub const ACTION: &str = "/privado/decisoes/acao";

/// Memória do lote por item e por medição de origem.
pub fn lot(lot: &SuppressionLot) -> AnyView {
    let items = lot
        .items
        .iter()
        .map(|i| {
            vec![
                i.label.clone(),
                number(i.before),
                number(i.after),
                money(i.service),
                money(i.adjustment),
                i.reason.clone(),
            ]
        })
        .collect();
    let origins = lot
        .items
        .iter()
        .flat_map(|i| {
            i.origins.iter().map(move |o| {
                vec![
                    format!("Medição {} · {}", o.sequence, i.label),
                    display_date(o.ends_on),
                    number(o.quantity),
                    money(o.service),
                    money(o.adjustment),
                    o.factor.map_or_else(|| "Sem reajuste".into(), number),
                ]
            })
        })
        .collect();
    view! {
        {facts(vec![
            ("Efeito em serviços", money(lot.service)),
            ("Efeito em reajuste", money(lot.adjustment)),
        ])}
        {table("Itens do lote", &["Serviço", "Acumulado anterior", "Novo acumulado", "Serviços", "Reajuste", "Motivo"], items)}
        {table("Reconhecimento original", &["Origem", "Fim do período", "Quantidade", "Serviços", "Reajuste", "Fator original"], origins)}
    }
    .into_any()
}

fn memory(m: &RequestMemory) -> AnyView {
    match m {
        RequestMemory::Suppression(value) => lot(value),
        RequestMemory::Correction(c) => facts(vec![
            ("Medição", c.sequence.to_string()),
            ("Já reconhecido", money(c.already_recognized)),
            ("Novo total devido", money(c.revised_total)),
            ("Diferença", money(c.difference)),
        ]),
        RequestMemory::Commitment(c) => facts(vec![
            ("Descrição", c.description.clone()),
            ("Data", display_date(c.on)),
            ("Centro de custo", c.cost_centre.clone()),
            (
                "Relação com contrato",
                if c.covered_by_contract {
                    "Já incluída no valor do contrato"
                } else {
                    "Custo próprio da obra"
                }
                .into(),
            ),
            (
                "Rateio",
                c.shares
                    .iter()
                    .map(|s| format!("{}%", number(s.percent)))
                    .collect::<Vec<_>>()
                    .join(" + "),
            ),
        ]),
        RequestMemory::Contract(c) => facts(vec![
            ("Descrição", c.description.clone()),
            ("Data", display_date(c.on)),
        ]),
    }
}

fn card(form: &FormPage<'_>, r: &RequestView) -> AnyView {
    let draft = form.draft_of("decide", "request", r.id);
    let decide = r.grants.first().map(|_| {
        let grants = r
            .grants
            .iter()
            .enumerate()
            .map(|(i, (id, v))| {
                (
                    format!("{id}:{v}"),
                    format!("Vínculo de aprovação {}", i + 1),
                )
            })
            .collect::<Vec<_>>();
        let grant = if let [(only, _)] = grants.as_slice() {
            hidden_value("grant", only)
        } else {
            draft.select("grant", "Vínculo usado", "", grants, true)
        };
        view! {
            <p>"A decisão vale para o pedido inteiro. Não é possível decidir um item isolado."</p>
            {form.form("decide", "Decidir pedido", "Registrar decisão", view! {
                {hidden_value("request", r.id)}{grant}
                {draft.select("approve", "Decisão", "", vec![
                    ("yes".into(), "Aprovar o pedido inteiro".into()),
                    ("no".into(), "Rejeitar o pedido inteiro".into()),
                ], true)}
                {draft.text("reason", "Fundamento da decisão", "", 500)}
            })}
        }
    });
    let withdraw = r.may_withdraw.then(|| {
        let d = form.draft_of("withdraw", "request", r.id);
        form.section(
            d,
            "withdraw",
            "Retirar meu pedido",
            "O pedido continua no histórico, sem efeito.",
            "Retirar pedido",
            view! {
                {hidden_value("request", r.id)}{d.text("reason", "Motivo da retirada", "", 500)}
            },
        )
    });
    let decisions = r
        .decisions
        .iter()
        .map(|d| {
            let act = if d.outcome == RequestOutcome::Withdrawn {
                "Retirada"
            } else if d.approved {
                "Voto favorável"
            } else {
                "Rejeição"
            };
            view! {<li>{format!("{act} em {}. {}", display_instant(&d.recorded_at), d.reason)}</li>}
        })
        .collect_view();
    let pending = r.outcome == RequestOutcome::Pending;
    let body = view! {
        <p>{format!("{} · proposto em {}", r.scope_name, display_instant(&r.recorded_at))}</p>
        <p>{r.reason.clone()}</p>
        {facts(vec![("Valor para alçada", money(r.amount)), ("Aprovações exigidas", r.approvals_required.to_string())])}
        {memory(&r.memory)}
        <ul>{decisions}</ul>
        {decide}{withdraw}
    };
    let title = format!("{} · {}", r.kind.label(), r.outcome.label());
    if pending {
        view! {<article class="foundation-card"><h3>{title}</h3>{body}</article>}.into_any()
    } else {
        view! {<details class="foundation-card"><summary>{title}</summary>{body}</details>}
            .into_any()
    }
}

pub fn page(
    data: &RequestPage,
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
        let split = |pending: bool| {
            data.requests
                .iter()
                .filter(|r| (r.outcome == RequestOutcome::Pending) == pending)
                .map(|r| card(&form, r))
                .collect::<Vec<_>>()
        };
        let (open, closed) = (split(true), split(false));
        let none = open.is_empty();
        view! {
            <section><h2>"Aguardando decisão"</h2>
                {none.then(|| view! {<p class="foundation-card">"Nenhum pedido aguarda decisão nos registros que você pode consultar."</p>})}
                {open}
            </section>
            <section><h2>"Decididos"</h2>{closed}</section>
        }
    });
    crate::record_form::document(
        "Decisões",
        "Confira a memória e decida o pedido inteiro. Quem propôs ou preparou o fato não participa da decisão.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
