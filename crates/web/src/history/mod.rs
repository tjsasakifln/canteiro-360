//! Histórico da empresa, edição protegida do cadastro e comunicações.
//! A tela apenas exibe o que o servidor autorizou; toda decisão é revalidada nele.
mod model;
mod network;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::History;
use views::{
    CommunicationsPanel, ConflictPanel, EditPanel, NoticesPanel, RecordPanel, ReportPanel,
};

#[component]
pub fn HistoryPage() -> impl IntoView {
    let h = History::new();
    provide_context(h);
    Effect::new(move |_| h.load(None, false));
    #[cfg(feature = "hydrate")]
    {
        let renew = set_interval_with_handle(
            move || h.renew(),
            std::time::Duration::from_secs(canteiro_domain::concurrency::EDIT_RENEW_SECONDS as u64),
        )
        .ok();
        let shown = window_event_listener(leptos::ev::pageshow, move |_| {
            if !h.busy.get_untracked() {
                h.load(None, false);
            }
        });
        let leaving = window_event_listener(leptos::ev::beforeunload, move |event| {
            if h.dirty() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        on_cleanup(move || {
            if let Some(renew) = renew {
                renew.clear();
            }
            shown.remove();
            leaving.remove();
        });
    }
    let has_company = move || {
        h.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    view! {
        <Title text="Histórico e edição protegida | Canteiro 360"/>
        <section class="prototype-shell history-page" aria-labelledby="history-title"
            data-history-ready=move || h.ready.get().to_string()
            data-history-busy=move || h.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Quem fez, quando e por quê"</p><h1 id="history-title">"Histórico da empresa"</h1>
                    <p>"Consulte os atos registrados em ordem cronológica e altere o cadastro sem sobrescrever o trabalho de outra pessoa."</p></div>
                <a class="text-link" href="/organizacoes">"Empresas e equipe"</a>
            </div>
            <div id="history-feedback" tabindex="-1"
                class=move || if h.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if h.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || h.error.get().is_none() && h.message.get().is_empty()>
                <p>{move || h.error.get().map(|e| e.message).unwrap_or_else(|| h.message.get())}</p>
            </div>
            <div class="history-toolbar">
                <button id="history-refresh" type="button" class="secondary-button" disabled=move || h.busy.get()
                    on:click=move |_| h.load(None, true)>"Atualizar histórico"</button>
                <p role="status" aria-live="polite">{move || if h.busy.get() { "Aguarde a confirmação do servidor." } else { "" }}</p>
            </div>
            <Show when=move || !h.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize o histórico nesta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso" target="_blank" rel="noopener">"Abrir minha conta ↗"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para consultar o histórico. Nenhum formulário será enviado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </Show>
            <Show when=move || h.ready.get() && !has_company()>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"O histórico mostra somente a empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </Show>
            <Show when=move || h.ready.get() && has_company()>
                <RecordPanel/>
                <Show when=move || h.conflict.get().is_some()><ConflictPanel/></Show>
                <Show when=move || h.editing.get()><EditPanel/></Show>
                <ReportPanel/>
                <Show when=move || h.state.with(|s| s.as_ref().is_some_and(|s| s.full_history))><CommunicationsPanel/></Show>
                <NoticesPanel/>
            </Show>
        </section>
    }
    .into_any()
}

/// Data e hora no fuso de Brasília.
pub(super) fn instant(value: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|date| {
            date.with_timezone(&chrono_tz::America::Sao_Paulo)
                .format("%d/%m/%Y às %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| "Data indisponível".into())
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

#[cfg(test)]
mod tests {
    #[test]
    fn instants_are_shown_in_brasilia_time() {
        assert_eq!(
            super::instant("2026-11-14T12:30:00Z"),
            "14/11/2026 às 09:30"
        );
        assert_eq!(super::instant("x"), "Data indisponível");
    }
}
