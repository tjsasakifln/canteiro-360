//! Empreitada global por etapas (issue 25). A tela mostra o regime antes de qualquer
//! percentual, a estrutura que o servidor fotografou e conferiu (grupos, etapas, valor-base,
//! peso e critério de entrega) e monta o pedido do critério; o servidor e o banco conferem
//! estado, gestão, versão e prontidão de novo.
use super::k;
use canteiro_contracts::contracts::*;
use leptos::prelude::*;

fn stage_row(edit: bool, s: &StageView) -> AnyView {
    let k = k();
    let field = format!("ct-st-c-{}", s.id);
    let server = s.criterion.clone();
    let read = {
        let field = field.clone();
        move || {
            k.vals
                .with(|m| m.get(&field).cloned().unwrap_or_else(|| server.clone()))
        }
    };
    let write = {
        let field = field.clone();
        move |e: leptos::ev::Event| k.set(field.clone(), event_target_value(&e))
    };
    let (id, version) = (s.id.clone(), s.version);
    let take = field.clone();
    let save = move || {
        let criterion = k.take(&take);
        let stage_id = id.clone();
        k.act(
            move |context, contract_id, expected_version| ContractCommand::SaveStageCriterion {
                context,
                contract_id,
                expected_version,
                stage_id,
                stage_version: version,
                criterion,
            },
            "ct-st-",
        )
    };
    let items = s
        .items
        .iter()
        .map(|i| {
            let share = if i.share_residual {
                format!("{} (com o resíduo do arredondamento)", i.share)
            } else {
                i.share.clone()
            };
            view! { <tr><td>{format!("{} {}", i.code, i.description)}</td><td class="ct-price">{i.total.clone()}</td><td class="ct-price">{share}</td></tr> }
        })
        .collect_view();
    let weight = if s.weight_residual {
        format!("{} (com o resíduo do arredondamento)", s.weight)
    } else {
        s.weight.clone()
    };
    let label = format!("Critério de entrega da etapa {}", s.title);
    let criterion_text = if s.criterion.is_empty() {
        "Sem critério de entrega.".to_owned()
    } else {
        format!("Critério de entrega: {}", s.criterion)
    };
    view! {
        <div class="st-stage" data-stage=s.id.clone()>
            <h5>{s.title.clone()}</h5>
            <p>{format!("Valor-base {}. Peso no preço global: {}.", s.base, weight)}
                {if s.issues.is_empty() { String::new() } else { format!(" Pendência: {}.", s.issues.join("; ")) }}</p>
            <p hidden=edit>{criterion_text}</p>
            <div hidden=!edit class="form-grid">
                <div class="field"><label for=field.clone()>{label}</label>
                    <input id=field.clone() type="text" maxlength="1000" prop:value=read on:input=write disabled=move || k.busy.get()/></div>
                <div class="form-actions">{button_owned(format!("{field}-save"), "Gravar critério", save)}</div>
            </div>
            <div class="tc-table-wrap" tabindex="0" hidden=s.items.is_empty()><table class="tc-table st-table">
                <caption class="visually-hidden">{format!("Itens da etapa {}", s.title)}</caption>
                <thead><tr><th scope="col">"Item"</th><th scope="col">"Total"</th><th scope="col">"Participação na etapa (informativa)"</th></tr></thead>
                <tbody>{items}</tbody></table></div>
        </div>
    }
    .into_any()
}

fn button_owned(id: String, label: &'static str, act: impl Fn() + 'static) -> AnyView {
    let k = k();
    view! { <button type="button" id=id class="secondary-button" disabled=move || k.busy.get() on:click=move |_| act()>{label}</button> }.into_any()
}

pub(super) fn stages(d: &ContractDetail) -> AnyView {
    let formalized = d.state == "formalized";
    let st = d.stages.clone();
    if d.services.works.is_empty() && !st.global {
        return ().into_any();
    }
    let edit = st.can_edit;
    let groups = st
        .groups
        .iter()
        .map(|g| {
            let loose = g.loose_items.join("; ");
            view! {
                <div class="st-group">
                    <h4>{if g.work.is_empty() { g.title.clone() } else { format!("{}: {}", g.work, g.title) }}</h4>
                    <p>{format!("Valor do grupo {}. Peso: {}.", g.base, if g.weight.is_empty() { "sem etapa".to_owned() } else { g.weight.clone() })}</p>
                    <p class="ct-warning" role="note" hidden=!g.stages.is_empty()>"Grupo sem etapa: não pode ser medido por etapa."</p>
                    <p class="ct-warning" role="note" hidden=loose.is_empty()>{format!("Itens fora de etapa: {loose}.")}</p>
                    {g.stages.iter().map(|s| stage_row(edit, s)).collect_view()}
                </div>
            }
        })
        .collect_view();
    view! {
        <section class="parties-part" aria-labelledby="ct-st-heading" data-regime=if st.global { "global" } else { "unit" }>
            <h3 id="ct-st-heading">{if st.global { "Etapas do preço global" } else { "Regime de medição" }}</h3>
            <p id="ct-st-regime" class="status-line">{st.regime_note.clone()}</p>
            <div hidden=!st.global>
                <dl class="summary-list">
                    <div><dt>"Soma das etapas"</dt><dd>{st.total.clone()}</dd></div>
                    <div><dt>"Total dos serviços"</dt><dd>{st.contract_total.clone()}</dd></div>
                    <div><dt>"Fechamento"</dt><dd>{if st.closes { "A soma das etapas fecha o preço global." } else { "Ainda não fecha: veja o que falta." }}</dd></div>
                </dl>
                <div class="permission-notice" hidden=st.issues.is_empty()><h4>"O que impede medir por etapa"</h4>
                    <ul>{st.issues.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul></div>
                {groups}
                <p>{st.freeze_note.clone()}</p>
                // Revisão 025, m5: o suplemento só existe para contrato formalizado.
                <div hidden=!formalized>
                    <div class="form-actions"><button type="button" class="secondary-button" disabled=true aria-describedby="ct-st-supplement">"Propor suplemento formal"</button></div>
                    <p id="ct-st-supplement">"O suplemento formal de etapa chega com os aditivos. Até lá, nenhuma etapa medida muda de valor."</p>
                </div>
            </div>
        </section>
    }
    .into_any()
}
