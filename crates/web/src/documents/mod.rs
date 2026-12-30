//! Documentos da obra: envio com quarentena, versões imutáveis, hash, assinaturas
//! externas e download temporário. A tela só exibe o que o servidor autorizou.
mod model;
pub(crate) mod network;
mod views;

use leptos::prelude::*;
use leptos_meta::Title;
use model::Documents;
use views::{DetailPanel, DocumentsList, ScopePanel, UploadPanel, UploadsPanel};

#[component]
pub fn DocumentsPage() -> impl IntoView {
    let d = Documents::new();
    provide_context(d);
    Effect::new(move |_| d.load(None, false));
    #[cfg(feature = "hydrate")]
    {
        let shown = window_event_listener(leptos::ev::pageshow, move |_| {
            if !d.busy.get_untracked() {
                d.load(d.detail().map(|x| x.summary.id), false);
            }
        });
        let leaving = window_event_listener(leptos::ev::beforeunload, move |event| {
            if d.dirty() {
                event.prevent_default();
                event.set_return_value("");
            }
        });
        on_cleanup(move || {
            shown.remove();
            leaving.remove();
        });
    }
    let has_company = move || {
        d.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    view! {
        <Title text="Documentos | Canteiro 360"/>
        <section class="prototype-shell documents-page" aria-labelledby="documents-heading"
            data-documents-ready=move || d.ready.get().to_string()
            data-documents-busy=move || d.busy.get().to_string()>
            <div class="access-heading">
                <div><p class="eyebrow">"Arquivos da obra com versões preservadas"</p><h1 id="documents-heading">"Documentos"</h1>
                    <p>"Anexe memoriais, projetos, contratos e fotos. Cada substituição cria uma nova versão; as anteriores continuam disponíveis com o hash que comprova o conteúdo."</p></div>
                <a class="text-link" href="/permissoes">"Permissões"</a>
            </div>
            <div id="documents-feedback" tabindex="-1"
                class=move || if d.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if d.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true"
                hidden=move || d.error.get().is_none() && d.message.get().is_empty()>
                <p>{move || d.error.get().map(|e| e.message).unwrap_or_else(|| d.message.get())}</p>
            </div>
            <Show when=move || !d.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para consultar e enviar documentos. Nenhum arquivo é enviado enquanto a interação estiver indisponível."</p></noscript>
                </div>
            </Show>
            <Show when=move || d.ready.get() && !has_company()>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2>
                    <p>"Os documentos aparecem somente para a empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </Show>
            <Show when=move || d.ready.get() && has_company()>
                <ScopePanel/>
                <UploadsPanel/>
                <UploadPanel/>
                <DocumentsList/>
                <Show when=move || d.detail().is_some()><DetailPanel/></Show>
            </Show>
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
