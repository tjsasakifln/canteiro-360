//! Chamadas ao servidor. Nada aqui decide autorização: o servidor revalida tudo.
use canteiro_contracts::documents::{DocumentCommand, DocumentsResponse};
use serde::Deserialize;

/// Falha pública devolvida pelo servidor, já em português.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

pub(super) fn unavailable() -> Failure {
    Failure {
        code: "network_unavailable".into(),
        message: "Não foi possível confirmar a resposta do servidor. Os campos continuam preenchidos; tente de novo. A mesma operação não é registrada duas vezes.".into(),
    }
}

#[cfg(feature = "hydrate")]
pub(super) fn interrupted() -> Failure {
    Failure {
        code: "document_interrupted".into(),
        message: "A transferência foi interrompida antes do fim. Nada foi registrado; envie o arquivo novamente pelo mesmo envio.".into(),
    }
}

pub async fn context(
    scope: Option<String>,
    document: Option<String>,
) -> Result<DocumentsResponse, Failure> {
    let mut path = "/api/documentos/contexto".to_owned();
    let mut separator = '?';
    for (key, value) in [("referencia", scope), ("documento", document)] {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            path.push(separator);
            path.push_str(key);
            path.push('=');
            // Identificadores vêm do servidor e só contêm hexadecimais e hífens.
            path.extend(value.chars().filter(|c| c.is_ascii_hexdigit() || *c == '-'));
            separator = '&';
        }
    }
    request(&path, None, None, None).await
}

pub async fn command(
    command: &DocumentCommand,
    csrf: &str,
    key: Option<&str>,
) -> Result<DocumentsResponse, Failure> {
    let body = serde_json::to_string(command).map_err(|_| unavailable())?;
    request("/api/documentos/comando", Some(body), Some(csrf), key).await
}

/// Identificação única da operação, gerada pelo navegador.
pub(super) fn new_key() -> Option<String> {
    #[cfg(feature = "hydrate")]
    {
        web_sys::window()
            .and_then(|w| w.crypto().ok())
            .map(|c| c.random_uuid())
    }
    #[cfg(not(feature = "hydrate"))]
    {
        None
    }
}

async fn request(
    path: &str,
    body: Option<String>,
    csrf: Option<&str>,
    key: Option<&str>,
) -> Result<DocumentsResponse, Failure> {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::{JsCast, JsValue};
        use wasm_bindgen_futures::JsFuture;
        let window = web_sys::window().ok_or_else(unavailable)?;
        let options = web_sys::RequestInit::new();
        options.set_method(if body.is_some() { "POST" } else { "GET" });
        options.set_credentials(web_sys::RequestCredentials::SameOrigin);
        options.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(20_000)));
        let headers = web_sys::Headers::new().map_err(|_| unavailable())?;
        headers
            .set("Accept", "application/json")
            .map_err(|_| unavailable())?;
        if let Some(body) = &body {
            options.set_body(&JsValue::from_str(body));
            headers
                .set("Content-Type", "application/json")
                .map_err(|_| unavailable())?;
        }
        if let Some(csrf) = csrf {
            headers
                .set("X-CSRF-Token", csrf)
                .map_err(|_| unavailable())?;
        }
        if let Some(key) = key {
            headers
                .set("Idempotency-Key", key)
                .map_err(|_| unavailable())?;
        }
        options.set_headers(&headers);
        let response = JsFuture::from(window.fetch_with_str_and_init(path, &options))
            .await
            .map_err(|_| unavailable())?
            .dyn_into::<web_sys::Response>()
            .map_err(|_| unavailable())?;
        let text = JsFuture::from(response.text().map_err(|_| unavailable())?)
            .await
            .map_err(|_| unavailable())?
            .as_string()
            .ok_or_else(unavailable)?;
        if response.ok() {
            serde_json::from_str(&text).map_err(|_| unavailable())
        } else {
            Err(serde_json::from_str(&text).unwrap_or_else(|_| unavailable()))
        }
    }
    #[cfg(not(feature = "hydrate"))]
    {
        let _ = (path, body, csrf, key);
        Err(unavailable())
    }
}

/// Arquivo escolhido no formulário, lido somente pelo navegador.
#[cfg(feature = "hydrate")]
pub(super) fn chosen_file(id: &str) -> Option<web_sys::File> {
    use wasm_bindgen::JsCast;
    web_sys::window()?
        .document()?
        .get_element_by_id(id)?
        .dyn_into::<web_sys::HtmlInputElement>()
        .ok()?
        .files()?
        .get(0)
}

/// Limpa a escolha de arquivo depois de um registro concluído.
#[cfg(feature = "hydrate")]
pub(super) fn clear_file(id: &str) {
    {
        use wasm_bindgen::JsCast;
        if let Some(input) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(id))
            .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        {
            input.set_value("");
        }
    }
}

/// Transferência do arquivo com progresso. O conteúdo vai como está; o servidor
/// decide o tipo pelo conteúdo e devolve a situação do envio.
#[cfg(feature = "hydrate")]
pub async fn transfer(
    url: &str,
    file: &web_sys::File,
    csrf: &str,
    progress: impl Fn(u32) + 'static,
) -> Result<(u16, canteiro_contracts::documents::UploadReceipt), Failure> {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::JsFuture;
    let xhr = web_sys::XmlHttpRequest::new().map_err(|_| unavailable())?;
    xhr.open_with_async("PUT", url, true)
        .map_err(|_| unavailable())?;
    xhr.set_request_header("X-CSRF-Token", csrf)
        .map_err(|_| unavailable())?;
    xhr.set_request_header("Content-Type", "application/octet-stream")
        .map_err(|_| unavailable())?;
    xhr.set_timeout(15 * 60 * 1000);
    let mut resolver = None;
    let finished = js_sys::Promise::new(&mut |resolve, _| resolver = Some(resolve));
    let resolve = resolver.ok_or_else(unavailable)?;
    let done = Closure::<dyn FnMut()>::new(move || {
        let _ = resolve.call0(&JsValue::NULL);
    });
    for event in ["load", "error", "abort", "timeout"] {
        xhr.add_event_listener_with_callback(event, done.as_ref().unchecked_ref())
            .map_err(|_| unavailable())?;
    }
    let moved =
        Closure::<dyn FnMut(web_sys::ProgressEvent)>::new(move |e: web_sys::ProgressEvent| {
            if e.length_computable() && e.total() > 0.0 {
                let loaded = e.loaded() as u64;
                let total = e.total() as u64;
                progress(
                    u32::try_from(loaded.saturating_mul(100) / total.max(1))
                        .unwrap_or(100)
                        .min(100),
                );
            }
        });
    if let Ok(upload) = xhr.upload() {
        let _ = upload.add_event_listener_with_callback("progress", moved.as_ref().unchecked_ref());
    }
    xhr.send_with_opt_blob(Some(file))
        .map_err(|_| interrupted())?;
    let _ = JsFuture::from(finished).await;
    drop(done);
    drop(moved);
    let status = xhr.status().unwrap_or(0);
    let text = xhr.response_text().ok().flatten().unwrap_or_default();
    if status == 0 {
        return Err(interrupted());
    }
    match serde_json::from_str::<canteiro_contracts::documents::UploadReceipt>(&text) {
        Ok(receipt) => Ok((status, receipt)),
        Err(_) => Err(serde_json::from_str(&text).unwrap_or_else(|_| unavailable())),
    }
}

/// Abre o endereço temporário no próprio navegador (download como anexo).
pub(super) fn open(url: &str) {
    #[cfg(feature = "hydrate")]
    {
        if let Some(window) = web_sys::window() {
            let _ = window.location().set_href(url);
        }
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = url;
}
