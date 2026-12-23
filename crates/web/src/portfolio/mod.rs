//! Carteira de empreendimentos, obras e ativos (issue 12). A tela mostra somente as obras
//! que o servidor liberou para a pessoa: lista, busca, mapa privado e totais vêm do
//! mesmo conjunto. Nada é estimado: obra sem coordenada fica fora do mapa.
mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Portfolio;
use views::{base_tab, new_work_tab, panel_tab, work_editor, works_tab};

#[component]
pub fn PortfolioPage() -> impl IntoView {
    let p = Portfolio::new();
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
    let admin = move || p.permissions().administer;
    let tab = move |id: &'static str, label: &'static str| {
        view! {
            <button type="button" id=format!("pf-tab-{id}") class="secondary-button parties-tab"
                aria-pressed=move || (p.tab.get() == id).to_string()
                on:click=move |_| p.tab.set(id)>{label}</button>
        }
    };
    view! {
        <Title text="Carteira | Canteiro 360"/>
        <section class="prototype-shell parties-page portfolio-page" aria-labelledby="pf-heading"
            data-portfolio-ready=move || p.ready.get().to_string()
            data-portfolio-busy=move || p.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Empreendimentos, obras e ativos"</p><h1 id="pf-heading">"Carteira"</h1>
                    <p>"Veja onde estão as obras que você acompanha, o que falta no cadastro e como cada obra se divide entre municípios. O mapa é privado e mostra só as obras do seu acesso."</p></div>
                <a class="text-link" href="/permissoes">"Permissões"</a>
            </div>
            <div id="pf-feedback" tabindex="-1"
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
                    <noscript><p>"Ative os scripts do navegador para consultar a carteira. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"A carteira pertence à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && company())>
                <div class="parties-tabs" role="group" aria-label="Área da carteira">
                    {tab("panel", "Painel e mapa")}
                    {tab("works", "Obras")}
                    <div class="parties-part" hidden=move || !admin()>{tab("new", "Nova obra")}</div>
                    <div class="parties-part" hidden=move || !admin()>{tab("base", "Empreendimentos e ativos")}</div>
                </div>
                <div class="parties-part" hidden=move || p.tab.get() != "panel">{panel_tab()}</div>
                <div class="parties-part" hidden=move || p.tab.get() != "works">{works_tab()}</div>
                <div class="parties-part" hidden=move || p.tab.get() != "new">{new_work_tab()}</div>
                <div class="parties-part" hidden=move || p.tab.get() != "base">{base_tab()}</div>
                {work_editor()}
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
