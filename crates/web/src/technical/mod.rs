//! ART, RRT, licenças e obrigações técnicas (issue 14). A tela mostra somente as referências
//! que o servidor liberou; a avaliação das exigências vem pronta do servidor, e cada ato é
//! conferido de novo no servidor.
mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Technical;
use views::{
    act_panel, designations_tab, obligations_tab, pending_tab, records_tab, scope_picker,
    sources_tab,
};

const TABS: [(&str, &str, &str); 5] = [
    ("pending", "tc-tab-pending", "Pendências"),
    ("records", "tc-tab-records", "Documentos técnicos"),
    ("designations", "tc-tab-designations", "Atuações"),
    ("obligations", "tc-tab-obligations", "Exigências e exceções"),
    ("sources", "tc-tab-sources", "Fontes"),
];

#[component]
pub fn TechnicalPage() -> impl IntoView {
    let t = Technical::new();
    provide_context(t);
    // A caixa de pendências abre esta tela já na referência do item (issue 15). O
    // servidor confere o acesso como em qualquer consulta.
    let query = leptos_router::hooks::use_query_map();
    if let Some(reference) = query.with_untracked(|q| q.get("referencia"))
        && reference.len() == 36
    {
        t.open.set(Some(reference));
    }
    Effect::new(move |_| t.load(false));
    #[cfg(feature = "hydrate")]
    {
        let leaving = window_event_listener(leptos::ev::beforeunload, move |event| {
            if t.dirty() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        on_cleanup(move || leaving.remove());
    }
    let company = move || {
        t.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    let opened = move || t.detail().is_some();
    let tabs = TABS
        .into_iter()
        .map(|(tab, id, label)| {
            view! {
                <button type="button" id=id class="secondary-button parties-tab"
                    aria-pressed=move || (t.tab.get() == tab).to_string()
                    on:click=move |_| t.tab.set(tab)>{label}</button>
            }
        })
        .collect_view();
    let part = move |tab: &'static str, body: AnyView| {
        view! { <div class="parties-part" hidden=move || t.tab.get() != tab>{body}</div> }
    };
    view! {
        <Title text="Obrigações técnicas | Canteiro 360"/>
        <section class="prototype-shell parties-page technical-page" aria-labelledby="tc-heading"
            data-technical-ready=move || t.ready.get().to_string()
            data-technical-busy=move || t.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"ART, RRT, licenças e responsáveis"</p><h1 id="tc-heading">"Obrigações técnicas"</h1>
                    <p>"Veja o que cada atividade exige, quem responde por ela e o que falta antes de finalizar ou aprovar um orçamento, iniciar a execução, medir ou aceitar. O sistema confere datas, atividades e documentos anexados; ele não autentica documentos no conselho."</p></div>
                <a class="text-link" href="/permissoes">"Permissões"</a>
            </div>
            <div id="tc-feedback" tabindex="-1"
                class=move || if t.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if t.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || t.error.get().is_none() && t.message.get().is_empty()>
                <p>{move || t.error.get().map(|e| e.message).unwrap_or_else(|| t.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || t.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para consultar as obrigações técnicas. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"As obrigações técnicas pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && company())>
                {scope_picker()}
                <div class="parties-part" hidden=move || !opened()>
                    <p id="tc-opened" class="tc-summary">{move || t.detail().map(|d| format!("Referência aberta: {}", d.scope_label)).unwrap_or_default()}</p>
                    <div class="parties-tabs" role="group" aria-label="Área de obrigações técnicas">{tabs}</div>
                    {act_panel()}
                    {part("pending", pending_tab())}
                    {part("records", records_tab())}
                    {part("designations", designations_tab())}
                    {part("obligations", obligations_tab())}
                </div>
                <div class="parties-part" hidden=move || opened() && t.tab.get() != "sources">{sources_tab()}</div>
            </div>
        </section>
    }
    .into_any()
}

pub(super) fn focus(id: &str) {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::JsCast;
        if let Some(e) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(id))
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = e.focus();
        }
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = id;
}
