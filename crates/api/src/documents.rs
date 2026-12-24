//! Documentos: contexto, comandos, transferência do arquivo e download temporário.
//! Identidade pelo cookie validado; mutações exigem origem e CSRF; o tipo do conteúdo
//! entregue vem do registro no servidor, nunca do nome enviado.
use crate::{
    auth::{AuthHttp, application_failure, failure, private_headers, unavailable},
    organizations::{authorize_http, operation_key, private_json},
};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{
        DefaultBodyLimit, Path, Query,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use canteiro_application::{
    auth::{
        AuthError,
        organizations::{ReceiveStart, Settled},
    },
    files::DocumentFiles,
};
use canteiro_contracts::documents::DocumentCommand;
use http_body_util::BodyExt;
use serde::Deserialize;

/// Prazo para ler a repetição de uma transferência já concluída.
const REPEAT_READ_LIMIT: std::time::Duration = std::time::Duration::from_secs(600);

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/documentos/contexto", get(context))
        .route(
            "/api/documentos/comando",
            post(command).layer(DefaultBodyLimit::max(8_192)),
        )
        .route("/api/documentos/envios/{id}/conteudo", put(content))
        .route("/api/documentos/arquivo/{token}", get(download))
}

/// Nenhuma resposta desta área executa conteúdo no domínio da aplicação.
pub(crate) fn sandboxed(mut response: Response) -> Response {
    private_headers(&mut response);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContextQuery {
    #[serde(default)]
    referencia: Option<String>,
    #[serde(default)]
    documento: Option<String>,
}

fn document_failure(error: AuthError) -> Response {
    let response = match error.code() {
        "document_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        "document_link_expired" => failure(StatusCode::GONE, error.code(), error.message()),
        "document_rejected" => failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            error.code(),
            error.message(),
        ),
        _ => application_failure(error),
    };
    sandboxed(response)
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    files: Option<Extension<DocumentFiles>>,
    headers: HeaderMap,
    query: Result<Query<ContextQuery>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(query)) = query else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira a obra ou o documento solicitado.",
        );
    };
    match auth
        .service()
        .documents_context(
            &token,
            query.referencia.as_deref().filter(|v| !v.is_empty()),
            query.documento.as_deref().filter(|v| !v.is_empty()),
            files.as_ref().map(|f| &f.0),
        )
        .await
    {
        Ok(v) => sandboxed(private_json(v)),
        Err(e) => document_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    files: Option<Extension<DocumentFiles>>,
    headers: HeaderMap,
    input: Result<Json<DocumentCommand>, JsonRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let key = match operation_key(&headers) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Json(command)) = input else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira os campos informados. A operação não foi gravada.",
        );
    };
    match auth
        .service()
        .documents_execute(&token, command, key, files.as_ref().map(|f| &f.0))
        .await
    {
        Ok(v) => sandboxed(private_json(v)),
        Err(e) => document_failure(e),
    }
}

fn content_length(headers: &HeaderMap) -> Option<u64> {
    let mut values = headers.get_all(header::CONTENT_LENGTH).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()?.trim().parse().ok()
}

async fn content(
    auth: Option<Extension<AuthHttp>>,
    files: Option<Extension<DocumentFiles>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let files = files.map(|f| f.0);
    let service = auth.service();
    let start = match service
        .document_receive_begin(&token, &id, content_length(&headers), files.as_ref())
        .await
    {
        Ok(v) => v,
        Err(e) => return document_failure(e),
    };
    let mut body = body;
    match start {
        ReceiveStart::Settled(mut settled) => {
            // Repetição após a conclusão: mesmo conteúdo recebe a situação atual. Tamanho
            // declarado diferente do recebido é recusado sem ler o corpo; a leitura para
            // ao passar do tamanho registrado e tem prazo.
            if settled.accepts_length(content_length(&headers)) {
                let read = async {
                    while let Some(Ok(frame)) = body.frame().await {
                        if let Some(data) = frame.data_ref()
                            && !settled.write(data)
                        {
                            break;
                        }
                    }
                };
                // Corpo incompleto no prazo não confere com o conteúdo registrado.
                let _ = tokio::time::timeout(REPEAT_READ_LIMIT, read).await;
            }
            match settled.same_content() {
                Ok(receipt) => sandboxed((StatusCode::OK, Json(receipt)).into_response()),
                Err(e) => document_failure(e),
            }
        }
        ReceiveStart::Fresh(mut ticket) => {
            loop {
                match body.frame().await {
                    None => break,
                    Some(Ok(frame)) => {
                        if let Some(data) = frame.data_ref()
                            && ticket.write(data).await.is_err()
                        {
                            return document_failure(service.document_receive_abort(*ticket).await);
                        }
                    }
                    Some(Err(_)) => {
                        return document_failure(service.document_receive_abort(*ticket).await);
                    }
                }
            }
            let Some(files) = files.as_ref() else {
                return document_failure(service.document_receive_abort(*ticket).await);
            };
            match service.document_receive_finish(*ticket, files).await {
                Ok(outcome) => {
                    let status = match outcome.settled {
                        Settled::Accepted { .. } => StatusCode::OK,
                        Settled::Quarantined => StatusCode::ACCEPTED,
                        Settled::Conflict => StatusCode::CONFLICT,
                        Settled::Rejected(_) => StatusCode::UNPROCESSABLE_ENTITY,
                        // Só o serviço de tarefas encerra suspensos; não ocorre aqui.
                        Settled::Expired => StatusCode::CONFLICT,
                    };
                    sandboxed((status, Json(outcome.receipt)).into_response())
                }
                Err(e) => document_failure(e),
            }
        }
    }
}

fn ascii_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.trim_matches(['_', '.']).is_empty() {
        "documento".into()
    } else {
        clean
    }
}

fn percent(name: &str) -> String {
    let mut out = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Disposição sempre definida pelo servidor: anexo, salvo prévia de imagem.
pub(crate) fn disposition(name: &str, inline: bool) -> String {
    format!(
        "{}; filename=\"{}\"; filename*=UTF-8''{}",
        if inline { "inline" } else { "attachment" },
        ascii_name(name),
        percent(name)
    )
}

async fn download(
    auth: Option<Extension<AuthHttp>>,
    files: Option<Extension<DocumentFiles>>,
    Path(link): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return sandboxed(r.into_response()),
    };
    match auth
        .service()
        .document_download(&token, &link, files.as_ref().map(|f| &f.0))
        .await
    {
        Ok(file) => {
            let Ok(disposition) = HeaderValue::from_str(&disposition(&file.file_name, file.inline))
            else {
                return unavailable();
            };
            let mut response = (StatusCode::OK, file.bytes).into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(file.media_type),
            );
            headers.insert(header::CONTENT_DISPOSITION, disposition);
            sandboxed(response)
        }
        Err(e) => document_failure(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_never_break_the_header_or_choose_inline() {
        assert_eq!(
            disposition("Memorial Ação.pdf", false),
            "attachment; filename=\"Memorial_A__o.pdf\"; filename*=UTF-8''Memorial%20A%C3%A7%C3%A3o.pdf"
        );
        let hostile = disposition("x\".pdf\"; inline", false);
        assert!(hostile.starts_with("attachment; filename=\"x_.pdf___inline\""));
        assert!(HeaderValue::from_str(&hostile).is_ok());
        assert!(disposition("foto.png", true).starts_with("inline;"));
        assert_eq!(ascii_name("...."), "documento");
    }
}
