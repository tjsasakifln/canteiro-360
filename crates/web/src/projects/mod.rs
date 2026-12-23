//! Projetos, entregas e responsáveis (issue 13). A tela mostra somente os projetos que o
//! servidor liberou para a pessoa; os botões seguem os atos do vínculo no projeto, e o
//! servidor confere de novo cada ato.
mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Projects;
use views::{detail_tab, list_tab, project_editor};

#[component]
pub fn ProjectsPage() -> impl IntoView {
    let p = Projects::new();
    provide_context(p);
    Effect::new(move |_| p.load(false));
    #[cfg(feature = "hydrate")]
    {
        let leaving = window_event_listener(leptos::ev::beforeunload, move |event| {
            if p.dirty() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        on_cleanup(move || leaving.remove());
    }
    let company = move || {
        p.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    let admin = move || p.abilities().administer;
    let opened = move || p.detail().is_some();
    view! {
        <Title text="Projetos | Canteiro 360"/>
        <section class="prototype-shell parties-page projects-page" aria-labelledby="pj-heading"
            data-projects-ready=move || p.ready.get().to_string()
            data-projects-busy=move || p.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Escopo, entregas e responsáveis"</p><h1 id="pj-heading">"Projetos"</h1>
                    <p>"Acompanhe o escopo aprovado de cada projeto, quem responde por cada entrega, o que vence e o que já foi aceito. O projeto pode existir antes da obra e do contrato."</p></div>
                <a class="text-link" href="/permissoes">"Permissões"</a>
            </div>
            <div id="pj-feedback" tabindex="-1"
                class=move || if p.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if p.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || p.error.get().is_none() && p.message.get().is_empty()>
                <p>{move || p.error.get().map(|e| e.message).unwrap_or_else(|| p.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || p.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para consultar os projetos. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"Os projetos pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && company())>
                <div class="parties-tabs" role="group" aria-label="Área de projetos">
                    <button type="button" id="pj-tab-list" class="secondary-button parties-tab"
                        aria-pressed=move || (p.tab.get() == "list").to_string()
                        on:click=move |_| p.tab.set("list")>"Lista"</button>
                    <div class="parties-part" hidden=move || !opened()>
                        <button type="button" id="pj-tab-detail" class="secondary-button parties-tab"
                            aria-pressed=move || (p.tab.get() == "detail").to_string()
                            on:click=move |_| p.tab.set("detail")>"Projeto aberto"</button>
                    </div>
                    <div class="parties-part" hidden=move || !admin()>
                        <button type="button" id="pj-tab-new" class="secondary-button parties-tab"
                            on:click=move |_| { p.edit_project(None); model::later(|| focus("pj-name")); }>"Novo projeto"</button>
                    </div>
                </div>
                {project_editor()}
                <div class="parties-part" hidden=move || p.tab.get() != "list">{list_tab()}</div>
                <div class="parties-part" hidden=move || !(p.tab.get() == "detail" && opened())>{detail_tab()}</div>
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
