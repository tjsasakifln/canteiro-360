use canteiro_contracts::history::{HistoryCommand, HistoryFailure, HistoryResponse};

pub async fn context(offset: Option<i64>, verify: bool) -> Result<HistoryResponse, HistoryFailure> {
    request(&context_path(offset, verify), None, None, None).await
}

fn context_path(offset: Option<i64>, verify: bool) -> String {
    let mut query = vec![];
    if let Some(value) = offset {
        query.push(format!("offset={value}"));
    }
    if verify {
        query.push("verify=true".to_owned());
    }
    if query.is_empty() {
        "/api/history/context".into()
    } else {
        format!("/api/history/context?{}", query.join("&"))
    }
}

pub async fn command(
    command: &HistoryCommand,
    csrf: &str,
    key: Option<&str>,
) -> Result<HistoryResponse, HistoryFailure> {
    let body = serde_json::to_string(command).map_err(|_| unavailable())?;
    request("/api/history/command", Some(body), Some(csrf), key).await
}

pub(super) fn unavailable() -> HistoryFailure {
    HistoryFailure {
        code: "network_unavailable".into(),
        message: "Não foi possível confirmar a resposta. Seu rascunho continua nesta aba. Salve de novo: a mesma operação não será gravada duas vezes.".into(),
        current: None,
    }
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
) -> Result<HistoryResponse, HistoryFailure> {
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

#[cfg(test)]
mod tests {
    use super::context_path;

    #[test]
    fn chain_verification_is_requested_only_explicitly() {
        assert_eq!(context_path(None, false), "/api/history/context");
        assert_eq!(
            context_path(Some(50), false),
            "/api/history/context?offset=50"
        );
        assert_eq!(
            context_path(Some(0), true),
            "/api/history/context?offset=0&verify=true"
        );
        assert_eq!(context_path(None, true), "/api/history/context?verify=true");
    }
}
