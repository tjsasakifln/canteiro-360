//! Cadastros de clientes, fornecedores e profissionais. Identidade pelo cookie validado;
//! mutações exigem origem, CSRF e chave de operação. Documento revalidado no servidor.
use crate::{
    auth::{AuthHttp, application_failure, failure, private_headers, unavailable},
    organizations::{authorize_http, operation_key, private_json},
};
use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Query,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use canteiro_application::auth::{AuthError, organizations::PartiesQuery};
use canteiro_contracts::parties::PartyCommand;
use serde::Deserialize;

/// Texto de importação (até 256 KiB) mais a estrutura do comando.
const COMMAND_LIMIT: usize = 300_000;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/cadastros/contexto", get(context))
        .route(
            "/api/cadastros/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
        .route("/api/cadastros/exportar.tsv", get(export))
}

/// Termo de busca: vai em cabeçalho próprio, codificado em percentual, para que um CPF
/// ou CNPJ digitado não fique no endereço, no histórico do navegador nem em registros
/// de acesso. O endereço não aceita `busca`.
const SEARCH_HEADER: &str = "x-canteiro-busca";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    #[serde(default)]
    papel: Option<String>,
    #[serde(default)]
    inativos: bool,
    #[serde(default)]
    cadastro: Option<String>,
    #[serde(default)]
    inicio: i64,
}

/// Lê o termo do cabeçalho: um único valor, percentual válido e UTF-8.
fn search_text(headers: &HeaderMap) -> Option<String> {
    let mut values = headers.get_all(SEARCH_HEADER).iter();
    let Some(value) = values.next() else {
        return Some(String::new());
    };
    if values.next().is_some() {
        return None;
    }
    let raw = value.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = std::str::from_utf8(raw.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8(bytes).ok()
}

impl ListQuery {
    fn into_query(self, text: Option<String>) -> Option<PartiesQuery> {
        let text = text?;
        let role = match self.papel.as_deref().filter(|v| !v.is_empty()) {
            None => None,
            Some("cliente") => Some("client".to_owned()),
            Some("fornecedor") => Some("supplier".to_owned()),
            Some(_) => return None,
        };
        if self.inicio < 0 || self.inicio > 1_000_000 {
            return None;
        }
        Some(PartiesQuery {
            text,
            role,
            inactive: self.inativos,
            party: self.cadastro.filter(|v| !v.is_empty()),
            offset: self.inicio,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportQuery {
    organization_id: String,
    context_version: i64,
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira os filtros da lista de cadastros.",
    )
}

/// Cadastro inexistente ou de outra empresa recebem a mesma resposta.
fn parties_failure(error: AuthError) -> Response {
    match error.code() {
        "party_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Some(query) = query
        .ok()
        .and_then(|Query(q)| q.into_query(search_text(&headers)))
    else {
        return invalid_query();
    };
    match auth.service().parties_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => parties_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ListQuery>, QueryRejection>,
    input: Result<Json<PartyCommand>, JsonRejection>,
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
    let Some(query) = query
        .ok()
        .and_then(|Query(q)| q.into_query(search_text(&headers)))
    else {
        return invalid_query();
    };
    let command = match input {
        Ok(Json(command)) => command,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return failure(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "O texto enviado passa do limite de 256 KiB. Divida a importação em partes menores. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos do cadastro. Documentos vão como texto. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .parties_execute(&token, command, key, &query)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => parties_failure(e),
    }
}

async fn export(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ExportQuery>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(query)) = query else {
        return invalid_query();
    };
    match auth
        .service()
        .parties_export(&token, &query.organization_id, query.context_version)
        .await
    {
        Ok(output) => {
            let mut response = output.into_response();
            private_headers(&mut response);
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/tab-separated-values; charset=utf-8"),
            );
            response.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"cadastros.tsv\""),
            );
            response
        }
        Err(e) => parties_failure(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_comes_only_from_one_percent_encoded_header() {
        let mut headers = HeaderMap::new();
        assert_eq!(search_text(&headers).as_deref(), Some(""));
        headers.insert(SEARCH_HEADER, HeaderValue::from_static("%C3%A1gua%20fria"));
        assert_eq!(search_text(&headers).as_deref(), Some("água fria"));
        for bad in ["%C3", "%G1", "%FF%FE", "%4"] {
            headers.insert(SEARCH_HEADER, HeaderValue::from_static(bad));
            assert_eq!(search_text(&headers), None, "{bad}");
        }
        headers.insert(SEARCH_HEADER, HeaderValue::from_static("a"));
        headers.append(SEARCH_HEADER, HeaderValue::from_static("b"));
        assert_eq!(search_text(&headers), None);
        // O endereço não aceita mais o termo de busca.
        let uri: axum::http::Uri = "/api/cadastros/contexto?busca=01234567890".parse().unwrap();
        assert!(Query::<ListQuery>::try_from_uri(&uri).is_err());
    }
}
