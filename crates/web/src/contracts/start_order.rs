//! Ordem de início e autorização da execução (issue 27). A tela mostra o resumo final (o que
//! será autorizado, início, término, valor e pendências corrigíveis) e monta os pedidos;
//! prazo, término, escopo, partes, quem pode autorizar e as pendências vêm prontos do
//! servidor, que confere tudo de novo em cada ato.
use super::{button, input, k};
use canteiro_contracts::contracts::*;
use leptos::prelude::*;

fn order(o: &StartOrderItemView) -> AnyView {
    let k = k();
    let (oid, ov) = (o.id.clone(), o.version);
    let oid2 = oid.clone();
    let authorize = move || {
        let order_id = oid.clone();
        k.act(
            move |context, contract_id, expected_version| ContractCommand::AuthorizeStartOrder {
                context,
                contract_id,
                expected_version,
                order_id,
                order_version: ov,
            },
            "so-a-",
        )
    };
    let discard = move || {
        let order_id = oid2.clone();
        let reason = k.take("so-a-discard");
        k.act(
            move |context, contract_id, expected_version| ContractCommand::DiscardStartOrder {
                context,
                contract_id,
                expected_version,
                order_id,
                order_version: ov,
                reason,
            },
            "so-a-",
        )
    };
    let draft = o.state == "draft";
    let item = |t: &'static str, d: String| {
        view! { <div hidden=d.is_empty()><dt>{t}</dt><dd>{d.clone()}</dd></div> }
    };
    let p = format!("so-{}-", o.number);
    view! {
        <article class="so-order" data-state=o.state.clone() data-number=o.number.to_string() aria-labelledby=format!("{p}h")>
            <h4 id=format!("{p}h")>{o.title.clone()}<span class="sc-badge">{o.state_label.clone()}</span></h4>
            <p hidden=!draft class="status-line">"Resumo do que será autorizado"</p>
            <dl class="summary-list">
                {item("Escopo", o.scope.clone())}
                {item("Partes", o.parties.join("; "))}
                {item("Emissão", o.issued_on.clone())}
                {item("Início da execução", o.start.clone())}
                {item("Término previsto", o.end.clone())}
                {item("Prazo pactuado", o.term.clone())}
                {item("Valor do contrato", o.value.clone())}
                {item("Vigência", o.validity.clone())}
                {item("Documento formal", o.document.clone())}
                {item("Preparação", o.prepared.clone())}
                {item("Decisão", o.decided.clone())}
                {item("Motivo do descarte", o.discard_reason.clone())}
            </dl>
            <div class="permission-notice" hidden=o.pending.is_empty()><h5>"Pendências a resolver antes de autorizar"</h5>
                <ul>{o.pending.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul></div>
            {draft.then(|| view! {
                <div class="form-grid">
                    <p hidden=o.authorize_blocker.is_empty()>{o.authorize_blocker.clone()}</p>
                    <p hidden=!o.can_authorize>"Autorizar passa a situação do contrato para Em andamento a partir do início, uma única vez. A vigência não muda e o prazo não é duplicado se o pedido for repetido."</p>
                    <div class="form-actions" hidden=!o.can_authorize>{button("so-a-authorize", "Autorizar início da execução", true, authorize)}</div>
                    <div hidden=!o.can_discard>
                        {input("so-a-discard", "Motivo para descartar esta ordem", "text", String::new())}
                        <div class="form-actions">{button("so-a-discard-go", "Descartar ordem", false, discard)}</div>
                    </div>
                </div>
            })}
        </article>
    }
    .into_any()
}

pub(super) fn start_order(d: &ContractDetail) -> AnyView {
    let k = k();
    let s = (*d.start_order).clone();
    if !s.available {
        return view! {
            <section id="ordem-inicio" class="parties-part" aria-labelledby="so-heading">
                <h3 id="so-heading">"Ordem de início"</h3>
                <p id="so-note">{s.note.clone()}</p>
            </section>
        }
        .into_any();
    }
    let (start0, today0) = (s.planned_start.clone(), s.today.clone());
    let prepare = move || {
        let or = |id: &str, d: &str| {
            let v = k.take(id);
            if v.is_empty() { d.to_owned() } else { v }
        };
        let (issued_on, start_date, document_id) = (
            or("so-p-issued", &today0),
            or("so-p-start", &start0),
            k.take("so-p-doc"),
        );
        k.act(
            move |context, contract_id, expected_version| ContractCommand::PrepareStartOrder {
                context,
                contract_id,
                expected_version,
                issued_on,
                start_date,
                document_id,
            },
            "so-p-",
        )
    };
    let docs = s
        .documents
        .iter()
        .map(|c| canteiro_contracts::parties::Choice {
            value: c.id.clone(),
            label: c.label.clone(),
        })
        .collect();
    view! {
        <section id="ordem-inicio" class="parties-part" aria-labelledby="so-heading">
            <h3 id="so-heading">"Ordem de início"</h3>
            <p id="so-note">{s.note.clone()}</p>
            <p hidden=s.can_prepare || s.prepare_blocker.is_empty()>{s.prepare_blocker.clone()}</p>
            <div hidden=!s.can_prepare class="form-grid">
                <p>{format!("Prazo pactuado no contrato: {}. O término é calculado pelo sistema: em dias, início mais o prazo; em meses, o mesmo dia do mês final (ou o último dia, se não existir), sem converter mês em 30 dias.", s.term)}</p>
                {input("so-p-issued", "Emissão da ordem", "date", s.today.clone())}
                {input("so-p-start", "Início da execução", "date", s.planned_start.clone())}
                {super::select("so-p-doc", "Documento formal assinado da ordem", docs, String::new())}
                <div class="form-actions">{button("so-p-go", "Preparar ordem de início", true, prepare)}</div>
                <p>"Preparar não inicia a execução: a ordem segue para quem tem Formalizar contrato autorizar."</p>
            </div>
            {s.orders.iter().map(order).collect_view()}
        </section>
    }
    .into_any()
}
