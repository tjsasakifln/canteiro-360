//! Serviços contratados (issue 24). A tela mostra a fotografia, os totais, a participação e
//! as incidências que o servidor calculou, e monta os pedidos; taxa, base, valor, rateio e
//! prontidão são conferidos de novo no servidor e no banco.
use super::{K, button, input, k, select};
use canteiro_contracts::contracts::*;
use canteiro_contracts::forms::{DecimalKind, parse_decimal_pt_br};
use canteiro_contracts::parties::Choice;
use leptos::prelude::*;

/// Decimal digitado no formato brasileiro, em texto canônico; o que não for número segue
/// como está e o servidor explica a recusa.
fn canon(raw: String, kind: DecimalKind) -> String {
    parse_decimal_pt_br(&raw, kind)
        .map(|p| p.canonical)
        .unwrap_or(raw)
}

fn check(k: K, id: String, label: String, default: Signal<bool>) -> AnyView {
    let key = id.clone();
    let read = move || match k.get(&key).as_str() {
        "" => default.get(),
        v => v == "1",
    };
    let write = {
        let id = id.clone();
        move |e: leptos::ev::Event| {
            k.set(
                id.clone(),
                if event_target_checked(&e) { "1" } else { "0" }.into(),
            )
        }
    };
    let target = id.clone();
    view! { <label class="ct-check" for=target><input type="checkbox" id=id prop:checked=read on:change=write disabled=move || k.busy.get()/>{label}</label> }.into_any()
}

pub(super) fn services(d: &ContractDetail) -> AnyView {
    let k = k();
    let sv = d.services.clone();
    if sv.works.is_empty() {
        return ().into_any();
    }
    let edit = d.can_edit;
    let units: Vec<Choice> = sv
        .units
        .iter()
        .map(|u| Choice {
            value: u.clone(),
            label: u.clone(),
        })
        .collect();
    let works = sv
        .works
        .iter()
        .map(|w| {
            let rows = w
                .items
                .iter()
                .map(|i| {
                    let origin = if i.note.is_empty() {
                        i.origin.clone()
                    } else {
                        format!("{}. Justificativa: {}", i.origin, i.note)
                    };
                    view! { <tr><td>{i.title.clone()}</td><td>{format!("{} {}", i.code, i.description)}</td><td>{i.unit.clone()}</td>
                        <td class="ct-price">{i.quantity.clone()}</td><td class="ct-price">{i.unit_price.clone()}</td><td class="ct-price">{i.total.clone()}</td>
                        <td>{i.price_date.clone()}</td><td>{origin}</td><td>{i.issues.join("; ")}</td></tr> }
                })
                .collect_view();
            let dims = w
                .dimensions
                .iter()
                .map(|x| format!("{} {}", x.quantity, x.unit))
                .collect::<Vec<_>>()
                .join("; ");
            view! {
                <h4>{w.work.clone()}</h4>
                <p>{format!("Itens: {} de {} da base ({}). Participação no valor: {}{}.", w.total, w.base,
                    if w.reconciled { "confere" } else { "não confere" }, w.participation,
                    if w.participation_residual { ", com o resíduo do arredondamento" } else { "" })}</p>
                <div class="tc-table-wrap" tabindex="0"><table class="tc-table cs-table"><caption class="visually-hidden">{format!("Itens contratados da obra {}", w.work)}</caption>
                    <thead><tr><th scope="col">"Título"</th><th scope="col">"Item"</th><th scope="col">"Unidade"</th><th scope="col">"Quantidade"</th><th scope="col">"Preço unitário"</th><th scope="col">"Total"</th><th scope="col">"Data do preço"</th><th scope="col">"Origem"</th><th scope="col">"Pendência"</th></tr></thead>
                    <tbody>{rows}</tbody></table></div>
                <p>{if dims.is_empty() { "Sem dimensões registradas.".to_owned() } else { format!("Dimensões: {dims}.") }}</p>
            }
        })
        .collect_view();
    let links: Vec<Choice> = sv
        .works
        .iter()
        .map(|w| Choice {
            value: w.link_id.clone(),
            label: w.work.clone(),
        })
        .collect();
    let only = if links.len() == 1 {
        links[0].value.clone()
    } else {
        String::new()
    };
    let fallback = only.clone();
    let save_dimension = move || {
        let (unit, quantity) = (k.take("ct-d-unit"), k.take("ct-d-qty"));
        let link_id = match k.take("ct-d-work") {
            v if v.is_empty() => fallback.clone(),
            v => v,
        };
        k.act(
            move |context, contract_id, expected_version| ContractCommand::SaveDimension {
                context,
                contract_id,
                expected_version,
                link_id,
                unit,
                quantity: canon(quantity, DecimalKind::Quantity),
            },
            "ct-d-",
        )
    };
    let pending = sv.pending_notes.clone();
    let justify = move || {
        let note = k.take("ct-j-note");
        let service_ids = pending.clone();
        k.act(
            move |context, contract_id, expected_version| ContractCommand::JustifyOrigins {
                context,
                contract_id,
                expected_version,
                service_ids,
                note,
            },
            "ct-j-",
        )
    };
    let incidences = sv
        .incidences
        .iter()
        .map(|i| {
            let id = i.id.clone();
            let remove = move |_| {
                let incidence_id = id.clone();
                k.act(
                    move |context, contract_id, expected_version| {
                        ContractCommand::RemoveIncidence {
                            context,
                            contract_id,
                            expected_version,
                            incidence_id,
                        }
                    },
                    "",
                )
            };
            let shares = i
                .shares
                .iter()
                .map(|s| format!("{} {} ({}{})", s.work, s.percent, s.amount,
                    if s.residual { ", com o centavo do arredondamento" } else { "" }))
                .collect::<Vec<_>>()
                .join("; ");
            view! { <tr><td>{format!("{} {}", i.input.code, i.input.description)}</td><td class="ct-price">{i.rate_label.clone()}</td>
                <td class="ct-price">{i.base.clone()}</td><td class="ct-price">{i.total.clone()}</td><td>{shares}</td>
                <td>{format!("Versão {} da lista. {}", i.list_version, i.issues.join("; "))}</td>
                <td><button type="button" class="secondary-button" hidden=!edit disabled=move || k.busy.get() on:click=remove>"Retirar"</button></td></tr> }
        })
        .collect_view();
    view! {
        <section class="parties-part" aria-labelledby="ct-sv-heading">
            <h3 id="ct-sv-heading">"Serviços contratados"</h3>
            <p>"Cópia da base de cada obra no momento da inclusão. Mudanças posteriores no orçamento ou no catálogo não alteram estes itens; depois do envio, nada muda aqui."</p>
            <dl class="summary-list">
                <div><dt>"Total dos serviços"</dt><dd>{sv.total.clone()}</dd></div>
                <div><dt>"Executado"</dt><dd>{sv.executed.clone()}</dd></div>
                <div><dt>"Saldo sem execução"</dt><dd>{sv.balance.clone()}</dd></div>
                <div hidden=sv.dimension_totals.is_empty()><dt>"Dimensões por unidade"</dt><dd>{sv.dimension_totals.join("; ")}</dd></div>
            </dl>
            {works}
            <div hidden=!edit class="form-grid">
                {select("ct-d-work", "Obra da dimensão", links, only)}
                {select("ct-d-unit", "Unidade da dimensão", units, String::new())}
                {input("ct-d-qty", "Quantidade (vazio retira)", "text", String::new())}
                <div class="form-actions">{button("ct-d-save", "Gravar dimensão", false, save_dimension)}</div>
            </div>
            <div hidden=!(edit && !sv.pending_notes.is_empty()) class="form-grid">
                {input("ct-j-note", "Justificativa da origem dos preços digitados", "text", String::new())}
                <div class="form-actions">{button("ct-j-save", "Justificar origem", false, justify)}</div>
            </div>
            <h4>"Incidências percentuais"</h4>
            <div class="tc-table-wrap" tabindex="0" hidden=sv.incidences.is_empty()><table class="tc-table cs-table"><caption class="visually-hidden">"Incidências percentuais"</caption>
                <thead><tr><th scope="col">"Item"</th><th scope="col">"Taxa"</th><th scope="col">"Base"</th><th scope="col">"Valor"</th><th scope="col">"Rateio"</th><th scope="col">"Lista"</th><th scope="col">"Ação"</th></tr></thead>
                <tbody>{incidences}</tbody></table></div>
            <p hidden=!d.stages.global>"Contrato por preço global não recebe incidência percentual: o preço global é a soma das etapas."</p>
            {if edit && !d.stages.global { incidence_form(&sv) } else { ().into_any() }}
        </section>
    }
    .into_any()
}

/// Inclui incidência nova ou grava nova versão da escolhida.
fn incidence_form(sv: &ServicesView) -> AnyView {
    let k = k();
    let all = sv.incidences.clone();
    let current = {
        let all = all.clone();
        move || {
            let id = k.get("ct-i-target");
            all.iter().find(|i| i.id == id).map(|i| i.input.clone())
        }
    };
    let targets: Vec<Choice> = all
        .iter()
        .map(|i| Choice {
            value: i.id.clone(),
            label: format!("Alterar {}", i.input.code),
        })
        .collect();
    let field = |id: &'static str, label: &'static str, pick: fn(&IncidenceInput) -> String| {
        let current = current.clone();
        let fallback = Signal::derive(move || current().map(|i| pick(&i)).unwrap_or_default());
        let read = move || {
            k.vals
                .with(|m| m.get(id).cloned())
                .unwrap_or_else(|| fallback.get())
        };
        view! { <div class="field"><label for=id>{label}</label>
        <input id=id type="text" prop:value=read on:input=move |e| k.set(id.into(), event_target_value(&e)) disabled=move || k.busy.get()/></div> }
    };
    let titles = sv
        .titles
        .iter()
        .map(|t| {
            let (code, current) = (t.value.clone(), current.clone());
            let on = Signal::derive(move || current().is_some_and(|i| i.titles.contains(&code)));
            check(k, format!("ct-i-t-{}", t.value), t.label.clone(), on)
        })
        .collect_view();
    let excl = sv
        .works
        .iter()
        .flat_map(|w| w.items.iter())
        .map(|i| {
            let (id, current) = (i.id.clone(), current.clone());
            let on = Signal::derive(move || current().is_some_and(|c| c.excluded.contains(&id)));
            check(
                k,
                format!("ct-i-x-{}", i.id),
                format!("Excluir {} {}", i.code, i.description),
                on,
            )
        })
        .collect_view();
    let incl = all
        .iter()
        .map(|i| {
            let (id, current) = (i.id.clone(), current.clone());
            let on = Signal::derive(move || current().is_some_and(|c| c.included.contains(&id)));
            check(
                k,
                format!("ct-i-n-{}", i.id),
                format!("Incluir na base a incidência {}", i.input.code),
                on,
            )
        })
        .collect_view();
    let shares = sv
        .works
        .iter()
        .map(|w| {
            let (wid, current) = (w.work_id.clone(), current.clone());
            let id = format!("ct-i-s-{}", w.work_id);
            let key = id.clone();
            let read = move || {
                let typed = k.get(&key);
                if typed.is_empty() {
                    current()
                        .and_then(|c| c.shares.into_iter().find(|s| s.work_id == wid))
                        .map(|s| canteiro_contracts::forms::format_decimal_pt_br(&s.percent))
                        .unwrap_or_default()
                } else {
                    typed
                }
            };
            let write = {
                let id = id.clone();
                move |e| k.set(id.clone(), event_target_value(&e))
            };
            view! { <div class="field"><label for=id.clone()>{format!("Rateio para {} (%)", w.work)}</label>
                <input id=id type="text" prop:value=read on:input=write disabled=move || k.busy.get()/></div> }
        })
        .collect_view();
    let sv2 = sv.clone();
    let now = current.clone();
    let save = move || {
        let base = now().unwrap_or_default();
        let pick = |id: String, server: bool| match k.take(&id).as_str() {
            "" => server,
            v => v == "1",
        };
        let text = |id: &str, server: String| {
            let v = k.take(id);
            if v.is_empty() { server } else { v }
        };
        let input = IncidenceInput {
            title_code: text("ct-i-tcode", base.title_code.clone()),
            title_name: text("ct-i-tname", base.title_name.clone()),
            code: text("ct-i-code", base.code.clone()),
            description: text("ct-i-desc", base.description.clone()),
            unit: text("ct-i-unit", base.unit.clone()),
            rate: canon(text("ct-i-rate", base.rate.clone()), DecimalKind::Percent),
            titles: sv2
                .titles
                .iter()
                .filter(|t| {
                    pick(
                        format!("ct-i-t-{}", t.value),
                        base.titles.contains(&t.value),
                    )
                })
                .map(|t| t.value.clone())
                .collect(),
            excluded: sv2
                .works
                .iter()
                .flat_map(|w| w.items.iter())
                .filter(|i| pick(format!("ct-i-x-{}", i.id), base.excluded.contains(&i.id)))
                .map(|i| i.id.clone())
                .collect(),
            included: sv2
                .incidences
                .iter()
                .filter(|i| pick(format!("ct-i-n-{}", i.id), base.included.contains(&i.id)))
                .map(|i| i.id.clone())
                .collect(),
            shares: sv2
                .works
                .iter()
                .map(|w| {
                    let server = base
                        .shares
                        .iter()
                        .find(|s| s.work_id == w.work_id)
                        .map(|s| s.percent.clone())
                        .unwrap_or_default();
                    ShareInput {
                        work_id: w.work_id.clone(),
                        percent: canon(
                            text(&format!("ct-i-s-{}", w.work_id), server),
                            DecimalKind::Percent,
                        ),
                    }
                })
                .collect(),
        };
        let incidence_id = k.take("ct-i-target");
        k.act(
            move |context, contract_id, expected_version| ContractCommand::SaveIncidence {
                context,
                contract_id,
                expected_version,
                incidence_id,
                incidence: Box::new(input),
            },
            "ct-i-",
        )
    };
    let units: Vec<Choice> = sv
        .units
        .iter()
        .map(|u| Choice {
            value: u.clone(),
            label: u.clone(),
        })
        .collect();
    view! {
        <fieldset class="form-grid"><legend>"Incidência percentual"</legend>
            <p>"Base: itens com preço dos títulos marcados, menos os excluídos, mais as incidências marcadas. A própria incidência nunca entra; ciclos são recusados. Cada gravação abre nova versão da lista."</p>
            {select("ct-i-target", "Incidência (Escolha inclui nova)", targets, String::new())}
            {field("ct-i-tcode", "Código do título", |i| i.title_code.clone())}
            {field("ct-i-tname", "Nome do título", |i| i.title_name.clone())}
            {field("ct-i-code", "Código do item", |i| i.code.clone())}
            {field("ct-i-desc", "Descrição do item", |i| i.description.clone())}
            {select("ct-i-unit", "Unidade", units, String::new())}
            {field("ct-i-rate", "Taxa (%)", |i| canteiro_contracts::forms::format_decimal_pt_br(&i.rate))}
            <div class="field-group"><p>"Títulos elegíveis"</p>{titles}</div>
            <div class="field-group"><p>"Exclusões"</p>{excl}</div>
            <div class="field-group" hidden=all.is_empty()><p>"Outras incidências"</p>{incl}</div>
            {shares}
            <div class="form-actions">{button("ct-i-save", "Gravar incidência", false, save)}</div>
        </fieldset>
    }
    .into_any()
}
