//! #50. Consequências do encerramento e obrigações que continuam.
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::contract_closure::*;
use canteiro_domain::{
    EntityId,
    contract_closure::{ClosureBalances, ClosureKind, TerminationForm},
};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/encerramento";
pub const ACTION: &str = "/privado/encerramento/acao";

pub fn link(contract: EntityId) -> String {
    format!("{PAGE}?contrato={contract}")
}

fn state_text(d: &ClosureDetail) -> String {
    match (d.situation.closed_on, d.history.last()) {
        (Some(on), Some(act)) => {
            format!("Encerrado em {}. {}.", display_date(on), act.kind.label())
        }
        _ if d.situation.completed => "Execução concluída. O encerramento antecipado não se aplica; siga para o recebimento da obra.".into(),
        _ if !d.situation.formalized => "Rascunho, ainda sem formalização.".into(),
        _ if d.situation.today > d.situation.valid_until => {
            "A vigência terminou sem a conclusão da execução.".into()
        }
        _ => "Contrato em vigor.".into(),
    }
}

fn balance_rows(b: &ClosureBalances) -> AnyView {
    facts(vec![
        ("Valor vigente do contrato", money(b.contracted)),
        ("Medido em definitivo", money(b.measured)),
        ("Saldo não executado", money(b.unexecuted)),
        ("A faturar", money(b.to_invoice)),
        ("Títulos em aberto", money(b.open_titles)),
        ("Retenção contratual", money(b.retained)),
        ("Adiantamento a amortizar", money(b.advances)),
        ("Créditos a compensar", money(b.credits)),
    ])
}

/// O que ainda precisa de ação própria. Nada aqui é quitado pelo encerramento.
fn remaining(d: &ClosureDetail) -> AnyView {
    let mut items = vec![(
        "Medir o serviço executado até a data do encerramento".to_owned(),
        "/privado/medicoes",
        "Abrir medições",
    )];
    if d.pending > 0 {
        items.push((
            format!("Recusar ou retirar {} pedido(s) de compromisso que o encerramento impede de aprovar", d.pending),
            "/privado/decisoes",
            "Abrir decisões",
        ));
    }
    if let Some(b) = &d.balances {
        let mut push = |value: canteiro_domain::decimal::Money, text: &str| {
            if !value.value().is_zero() {
                items.push((
                    format!("{text}: {}", money(value)),
                    "/privado/financeiro",
                    "Abrir financeiro",
                ));
            }
        };
        push(b.to_invoice, "Emitir título para o valor a faturar");
        push(b.open_titles, "Baixar ou cancelar títulos em aberto");
        push(b.retained, "Decidir a liberação da retenção");
        push(
            b.advances,
            "Amortizar ou acertar a devolução do adiantamento",
        );
        push(b.credits, "Compensar créditos aprovados");
    }
    items.push((
        "Registrar o recebimento do que foi executado, quando couber".to_owned(),
        "/privado/entrega",
        "Abrir entrega",
    ));
    let rows = items
        .into_iter()
        .map(|(text, href, label)| view! {<li>{text}". "<a href=href>{label}</a></li>})
        .collect_view();
    view! {
        <section class="foundation-card"><h2>"Obrigações que continuam"</h2>
            <p>"O encerramento não calcula multa, indenização ou acerto e não quita valores. Cada item abaixo precisa do próprio ato."</p>
            <ul>{rows}</ul>
        </section>
    }
    .into_any()
}

fn consequences(kind: ClosureKind) -> &'static str {
    match kind {
        ClosureKind::Termination => {
            "Depois da data informada, o contrato não aceita novos serviços, prazos, aditivos ou compromissos. Medições, títulos e documentos permanecem."
        }
        ClosureKind::Expiry => {
            "Registra que a vigência terminou sem conclusão. A data é o último dia da vigência, já com os aditivos. Os efeitos são os mesmos da rescisão."
        }
        ClosureKind::Cancellation => {
            "O rascunho deixa de ser editável e não poderá ser formalizado. O número e o histórico permanecem. Um contrato já assinado exige rescisão."
        }
        ClosureKind::Reinstatement => {
            "O contrato volta a aceitar atos a partir do registro. O encerramento anterior permanece no histórico."
        }
    }
}

fn act(form: &FormPage<'_>, d: &ClosureDetail, kind: ClosureKind) -> AnyView {
    let f = form.draft(kind.key());
    let forms = TerminationForm::ALL
        .into_iter()
        .map(|v| (v.key().to_owned(), v.label().to_owned()))
        .collect();
    let date = if kind == ClosureKind::Expiry {
        d.situation.valid_until.to_string()
    } else {
        String::new()
    };
    let required = kind != ClosureKind::Cancellation;
    form.section(
        f,
        kind.key(),
        kind.label(),
        consequences(kind),
        &format!("Registrar {}", kind.label().to_lowercase()),
        view! {
            {hidden_value("contract", d.contract)}{hidden_value("expected_version", d.version)}
            {(kind == ClosureKind::Termination).then(|| f.select("form", "Forma", "", forms, true))}
            {f.date("effective_on", "Data do ato", date, true)}
            {f.select("document", if required {"Documento assinado em PDF"} else {"Documento em PDF, se houver"}, "", document_options(&d.documents), required)}
            {f.text("reason", "Motivo e justificativa", "", 500)}
        },
    )
}

fn history(d: &ClosureDetail) -> AnyView {
    let show = d.balances.is_some();
    d.history
        .iter()
        .rev()
        .map(|h| {
            view! {
                <details class="foundation-card">
                    <summary>{format!("{} em {}", h.kind.label(), display_date(h.effective_on))}</summary>
                    <p>{h.reason.clone()}</p>
                    {h.record.form.map(|v| view! {<p>{format!("Forma: {}", v.label())}</p>})}
                    {h.record.document.as_ref().map(|v| view! {<p>{format!("Documento: {} · revisão {}", v.name, v.reference.version)}</p>})}
                    {show.then(|| view! {<h3>"Saldos no dia do registro"</h3>{balance_rows(&h.record.balances)}})}
                    <p>{format!("Registrado em {}", display_instant(&h.recorded_at))}</p>
                </details>
            }
        })
        .collect_view()
        .into_any()
}

pub fn page(
    data: &ClosurePage,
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
            .map(|(id, label)| (id.to_string(), label.clone()))
            .collect();
        let current = data
            .detail
            .as_ref()
            .map(|d| d.contract.to_string())
            .unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let acts = d
                .may_close
                .then(|| d.available.iter().map(|k| act(&form, d, *k)).collect_view());
            view! {
                <h2>{d.label.clone()}</h2>
                <section class="foundation-card"><h2>"Situação"</h2>
                    <p>{state_text(d)}</p>
                    <p>{format!("Vigência até {}.", display_date(d.situation.valid_until))}</p>
                    {match &d.balances {
                        Some(b) => balance_rows(b),
                        None => view! {<p>"Os saldos aparecem para quem tem papel financeiro no contrato."</p>}.into_any(),
                    }}
                </section>
                {d.situation.closed_on.is_some().then(|| remaining(d))}
                {acts}
                {(!d.may_close).then(|| view! {<p class="foundation-card">"Encerrar ou restabelecer exige permissão para editar o contrato e verificação em duas etapas."</p>})}
                <section><h2>"Histórico"</h2>
                    {d.history.is_empty().then(|| view! {<p>"Nenhum encerramento registrado."</p>})}
                    {history(d)}
                </section>
            }
        });
        view! {{picker(PAGE, "contrato", "Contrato", &current, options)}{detail}}
    });
    crate::record_form::document(
        "Encerramento do contrato",
        "Registre rescisão, vencimento sem conclusão ou cancelamento e acompanhe o que continua em aberto.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
