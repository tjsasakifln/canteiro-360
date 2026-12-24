//! Composições, insumos, BDI e incidências (issue 17). Toda composição mostra a edição do
//! catálogo de onde vêm os preços, a memória por categoria e o preço com cada conjunto de
//! parâmetros publicado. O servidor calcula, confere e registra; o navegador só exibe.
mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Compositions;
use views::{detail_panel, list_panel, sets_panel};

#[component]
pub fn CompositionsPage() -> impl IntoView {
    let t = Compositions::new();
    provide_context(t);
    let query = leptos_router::hooks::use_query_map();
    let opened = query
        .with_untracked(|q| q.get("composicao"))
        .filter(|v| v.len() == 36);
    t.view.update(|v| v.composition = opened);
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
        <Title text="Composições e preços | Canteiro 360"/>
        <section class="prototype-shell parties-page compositions-page" aria-labelledby="cp-heading"
            data-compositions-ready=move || t.ready.get().to_string()
            data-compositions-busy=move || t.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Custos e preços de serviços"</p><h1 id="cp-heading">"Composições"</h1>
                    <p>{move || format!("Monte serviços com insumos, equipe, transporte, incidências e outras composições. Cada preço mostra a memória por categoria e o conjunto de parâmetros usado. Política de cálculo: {}.", t.with(|s| s.policy.clone()).unwrap_or_default())}</p></div>
                <a class="text-link" href="/catalogos">"Catálogos"</a>
            </div>
            <div id="cp-feedback" tabindex="-1"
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
                    <noscript><p>"Ative os scripts do navegador para consultar as composições. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"As composições pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && company())>
                <div id="cp-no-access" class="permission-empty" hidden=reader>
                    <h2>"Sem acesso às composições"</h2>
                    <p>"Composições usam as permissões de catálogo. Peça ao administrador da empresa Consultar catálogos para ver; Preparar edições de catálogo para montar rascunhos; Revisar e disponibilizar edições para publicar o que outra pessoa preparou."</p>
                </div>
                <div class="parties-part" hidden=move || !reader()>
                    {detail_panel()}
                    <div class="parties-part" hidden=move || t.detail().is_some()>
                        {list_panel()}
                        {sets_panel()}
                    </div>
                </div>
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
