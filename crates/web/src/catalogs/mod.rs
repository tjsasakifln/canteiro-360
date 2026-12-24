//! Catálogos de custos e preços de referência (issue 16). Todo preço aparece com a origem,
//! a competência e o local da edição escolhida; não há "preço atual". A conferência do
//! arquivo, a comparação e o que cada pessoa pode fazer vêm prontos do servidor, que
//! confere de novo cada ato.
pub(crate) mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Catalogs;
use views::{
    act_panel, catalog_panel, catalogs_list, comparison_panel, edition_panel, history_panel,
    people_panel,
};

#[component]
pub fn CatalogsPage() -> impl IntoView {
    let t = Catalogs::new();
    provide_context(t);
    let query = leptos_router::hooks::use_query_map();
    let pick = |name: &str| {
        query
            .with_untracked(|q| q.get(name))
            .filter(|v| v.len() == 36)
    };
    let (catalog, edition) = (pick("catalogo"), pick("edicao"));
    t.view.update(|v| {
        v.catalog = catalog;
        v.edition = edition;
    });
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
    let company = move || t.with(|s| s.organization.is_some()).unwrap_or(false);
    let reader = move || t.can().view;
    view! {
        <Title text="Catálogos de custos | Canteiro 360"/>
        <section class="prototype-shell parties-page catalogs-page" aria-labelledby="ct-heading"
            data-catalogs-ready=move || t.ready.get().to_string()
            data-catalogs-busy=move || t.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Custos e preços de referência"</p><h1 id="ct-heading">"Catálogos"</h1>
                    <p>"Consulte preços sempre pela edição: origem, mês de referência, local e regime aparecem com cada valor. Uma edição só fica disponível depois que outra pessoa confere o arquivo inteiro, e não muda depois disso."</p></div>
                <a class="text-link" href="/historico">"Histórico"</a>
            </div>
            <div id="ct-feedback" tabindex="-1"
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
                    <noscript><p>"Ative os scripts do navegador para consultar os catálogos. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"Os catálogos pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && company())>
                <div id="ct-no-access" class="permission-empty" hidden=reader>
                    <h2>"Sem acesso aos catálogos"</h2>
                    <p>"Peça ao administrador da empresa a permissão Consultar catálogos. Quem prepara edições precisa de Preparar edições de catálogo; quem disponibiliza, de Revisar e disponibilizar edições."</p>
                </div>
                {act_panel()}
                <div class="parties-part" hidden=move || !reader()>
                    {catalogs_list()}
                    {catalog_panel()}
                    {edition_panel()}
                    {comparison_panel()}
                    {history_panel()}
                </div>
                {people_panel()}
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
