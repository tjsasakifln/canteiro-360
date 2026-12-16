//! Clientes, fornecedores e profissionais (issue 11). A tela consulta o documento antes
//! de cadastrar, adapta o formulário a pessoa ou empresa e só mostra o que o servidor
//! autorizou; contas bancárias aparecem apenas para quem tem a permissão própria.
mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Parties;
use views::{import_tab, parties_tab, permissions_tab, professionals_tab};

#[component]
pub fn PartiesPage() -> impl IntoView {
    let p = Parties::new();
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
    let tab = move |id: &'static str, label: &'static str| {
        view! {
            <button type="button" id=format!("parties-tab-{id}") class="secondary-button parties-tab"
                aria-pressed=move || (p.tab.get() == id).to_string()
                on:click=move |_| p.tab.set(id)>{label}</button>
        }
    };
    view! {
        <Title text="Cadastros | Canteiro 360"/>
        <section class="prototype-shell parties-page" aria-labelledby="parties-heading"
            data-parties-ready=move || p.ready.get().to_string()
            data-parties-busy=move || p.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Partes e profissionais da empresa"</p><h1 id="parties-heading">"Cadastros"</h1>
                    <p>"Consulte o CPF ou CNPJ antes de cadastrar: se já existir nesta empresa, reutilize o cadastro. Profissionais não são usuários; designar alguém não dá acesso ao sistema."</p></div>
                <a class="text-link" href="/permissoes">"Permissões"</a>
            </div>
            <div id="parties-feedback" tabindex="-1"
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
                    <noscript><p>"Ative os scripts do navegador para consultar e cadastrar. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"Os cadastros pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && company() && !p.permissions().view)>
                <div class="permission-empty"><h2>"Sem permissão para cadastros"</h2>
                    <p>"Sua conta não consulta os clientes, fornecedores e profissionais desta empresa. Peça ao administrador a permissão Consultar cadastros."</p></div>
            </div>
            <div class="parties-part" hidden=move || !(p.ready.get() && company() && p.permissions().view)>
                <div class="parties-tabs" role="group" aria-label="Área de cadastros">
                    {tab("parties", "Clientes e fornecedores")}
                    {tab("professionals", "Profissionais")}
                    <div class="parties-part" hidden=move || !p.permissions().manage>{tab("import", "Importar")}</div>
                    <div class="parties-part" hidden=move || !p.permissions().administer>{tab("permissions", "Quem pode usar")}</div>
                </div>
                <div class="parties-part" hidden=move || p.tab.get() != "parties">{parties_tab()}</div>
                <div class="parties-part" hidden=move || p.tab.get() != "professionals">{professionals_tab()}</div>
                <div class="parties-part" hidden=move || p.tab.get() != "import">{import_tab()}</div>
                <div class="parties-part" hidden=move || p.tab.get() != "permissions">{permissions_tab()}</div>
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
