//! Cotações privadas e seleção de fornecedores (issue 22). A tela mostra somente o que o
//! servidor liberou: quem conduz vê as propostas depois do encerramento, quem responde por
//! fornecedor vê só o próprio convite. Cada ato é conferido de novo no servidor.
pub(crate) mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Q;

fn page(supplier: bool) -> AnyView {
    let q = Q::new(supplier);
    provide_context(q);
    if !supplier {
        let query = leptos_router::hooks::use_query_map();
        if let Some(budget) = query.with_untracked(|m| m.get("orcamento"))
            && budget.len() == 36
        {
            q.budget.set(budget);
        }
    }
    Effect::new(move |_| q.load(false));
    #[cfg(feature = "hydrate")]
    {
        let leaving = window_event_listener(leptos::ev::beforeunload, move |event| {
            if q.dirty() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        on_cleanup(move || leaving.remove());
    }
    let (title, eyebrow, heading, intro) = if supplier {
        (
            "Convites de cotação | Canteiro 360",
            "Fornecedor",
            "Convites de cotação",
            "Responda aos convites em que você representa um fornecedor. Você vê só o seu convite e as suas propostas; os demais fornecedores não aparecem.",
        )
    } else {
        (
            "Cotações | Canteiro 360",
            "Compras privadas",
            "Cotações",
            "Peça propostas a fornecedores a partir de uma revisão do orçamento, compare escopo, preço e prazo no mesmo quadro e registre a escolha com os motivos. A escolha aprovada não cria contrato: ele exige ato próprio.",
        )
    };
    view! {
        <Title text=title/>
        <section class="prototype-shell parties-page quotations-page" aria-labelledby="qt-heading"
            data-quotation-ready=move || q.ready.get().to_string()
            data-quotation-busy=move || q.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">{eyebrow}</p><h1 id="qt-heading">{heading}</h1><p>{intro}</p></div>
                <a class="text-link" href=if supplier { "/cotacoes" } else { "/fornecedor/cotacoes" }>{if supplier { "Cotações que conduzo" } else { "Convites como fornecedor" }}</a>
            </div>
            <div id="qt-feedback" tabindex="-1"
                class=move || if q.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if q.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || q.error.get().is_none() && q.message.get().is_empty()>
                <p>{move || q.error.get().map(|e| e.message).unwrap_or_else(|| q.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || q.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para usar as cotações. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(q.ready.get() && !q.company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"As cotações pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(q.ready.get() && q.company())>
                {if supplier { views::supplier_body() } else { views::buyer_body() }}
            </div>
        </section>
    }
    .into_any()
}

#[component]
pub fn QuotationsPage() -> impl IntoView {
    page(false)
}

#[component]
pub fn SupplierQuotationsPage() -> impl IntoView {
    page(true)
}

pub(crate) fn focus(id: &str) {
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
