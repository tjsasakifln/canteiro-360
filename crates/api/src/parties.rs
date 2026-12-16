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

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    #[serde(default)]
    busca: String,
    #[serde(default)]
    papel: Option<String>,
    #[serde(default)]
    inativos: bool,
    #[serde(default)]
    cadastro: Option<String>,
    #[serde(default)]
    inicio: i64,
}

impl ListQuery {
    fn into_query(self) -> Option<PartiesQuery> {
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
            text: self.busca,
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
    let Some(query) = query.ok().and_then(|Query(q)| q.into_query()) else {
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
    let Some(query) = query.ok().and_then(|Query(q)| q.into_query()) else {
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
