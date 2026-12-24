//! Orçamentos, variações e estrutura de serviços (issue 18). A planilha abre em consulta;
//! alterar exige clicar em Editar planilha, que reserva a edição em nome da pessoa e é
//! renovada enquanto a página estiver aberta. O servidor calcula, confere e registra; o
//! navegador só exibe e envia.
mod model;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Budgets;
use views::{detail_panel, list_panel};

#[component]
pub fn BudgetsPage() -> impl IntoView {
    let t = Budgets::new();
    provide_context(t);
    let query = leptos_router::hooks::use_query_map();
    let opened = query
        .with_untracked(|q| q.get("orcamento"))
        .filter(|v| v.len() == 36);
    // O lote de importação continua no servidor: o endereço reabre a prévia depois.
    let import = query
        .with_untracked(|q| q.get("importacao"))
        .filter(|v| v.len() == 36);
    // A revisão aberta também vem do endereço (issue 20: link para a nova revisão).
    let revision = query
        .with_untracked(|q| q.get("revisao"))
        .filter(|v| v.len() == 36);
    t.view.update(|v| {
        v.import = import.filter(|_| opened.is_some());
        v.revision = revision.filter(|_| opened.is_some());
        v.budget = opened;
    });
    Effect::new(move |_| t.load(false));
    #[cfg(feature = "hydrate")]
    {
        let leaving = window_event_listener(leptos::ev::beforeunload, move |event| {
            if t.dirty() || t.lease().is_some() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        // Renova a reserva própria a cada 2 minutos; ela vale 5.
        let renew = set_interval_with_handle(
            move || {
                if t.lease().is_some() && !t.busy.get_untracked() {
                    t.renew_edit();
                }
            },
            std::time::Duration::from_secs(120),
        )
        .ok();
        on_cleanup(move || {
            leaving.remove();
            if let Some(handle) = renew {
                handle.clear();
            }
        });
    }
    let company = move || t.with(|s| s.organization.is_some()).unwrap_or(false);
    view! {
        <Title text="Orçamentos | Canteiro 360"/>
        <section class="prototype-shell parties-page budgets-page" aria-labelledby="ob-heading"
            data-budgets-ready=move || t.ready.get().to_string()
            data-budgets-busy=move || t.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Orçamento de obra"</p><h1 id="ob-heading">"Orçamentos"</h1>
                    <p>{move || format!("Planilha por variação de obra, com grupos, etapas e subetapas, total exato e cronograma por período. Política de cálculo: {}.", t.with(|s| s.policy.clone()).unwrap_or_default())}</p>
                    <p id="ob-company" class="history-meta" hidden=move || !company()>{move || format!("Empresa ativa: {}", t.with(|s| s.organization.as_ref().map(|o| o.name.clone())).flatten().unwrap_or_default())}</p></div>
                <a class="text-link" href="/permissoes">"Permissões"</a>
            </div>
            <div id="ob-feedback" tabindex="-1"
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
                    <noscript><p>"Ative os scripts do navegador para consultar os orçamentos. Nada é gravado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"Os orçamentos pertencem à empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(t.ready.get() && company())>
                {detail_panel()}
                <div class="parties-part" hidden=move || t.detail().is_some()>
                    {list_panel()}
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
