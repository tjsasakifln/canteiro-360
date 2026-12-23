//! Catálogos de custos e preços de referência (issue 16). Identidade pelo cookie validado;
//! mutações exigem origem, CSRF e chave de operação. Catálogo, edição ou importação
//! inexistente, de outra empresa ou fora do acesso recebe a mesma resposta.
use crate::{
    auth::{AuthHttp, application_failure, failure, unavailable},
    organizations::{authorize_http, operation_key, private_json},
};
use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Query,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use canteiro_application::auth::{AuthError, organizations::CatalogQuery};
use canteiro_contracts::catalogs::CatalogCommand;
use serde::Deserialize;

/// Arquivo de até 4 MiB em base64 (cerca de 5,4 MiB) mais os campos do comando.
const COMMAND_LIMIT: usize = 6 * 1024 * 1024;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/catalogos/contexto", get(context))
        .route(
            "/api/catalogos/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct CatalogParams {
    #[serde(default)]
    catalogo: Option<String>,
    #[serde(default)]
    edicao: Option<String>,
    #[serde(default)]
    busca: Option<String>,
    #[serde(default)]
    categoria: Option<String>,
    #[serde(default)]
    pagina: Option<u32>,
    #[serde(default)]
    de: Option<String>,
    #[serde(default)]
    para: Option<String>,
    #[serde(default)]
    codigo: Option<String>,
}

impl CatalogParams {
    fn into_query(self) -> CatalogQuery {
        let some = |v: Option<String>| v.filter(|v| !v.is_empty());
        CatalogQuery {
            catalog: some(self.catalogo),
            edition: some(self.edicao),
            text: self.busca.unwrap_or_default(),
            category: some(self.categoria),
            page: self.pagina.unwrap_or(0),
            compare_from: some(self.de),
            compare_to: some(self.para),
            code: some(self.codigo),
        }
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira o catálogo, a edição e os filtros escolhidos.",
    )
}

fn catalog_failure(error: AuthError) -> Response {
    match error.code() {
        "catalog_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<CatalogParams>, QueryRejection>,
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
        .catalogs_context(&token, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => catalog_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<CatalogParams>, QueryRejection>,
    input: Result<Json<CatalogCommand>, JsonRejection>,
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
    let Ok(Query(query)) = query else {
        return invalid_query();
    };
    let command = match input {
        Ok(Json(command)) => command,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return failure(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "O arquivo passa do limite de 4 MiB. Divida a base em edições menores. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos. Competência no formato AAAA-MM e escolhas vindas das listas. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .catalogs_execute(&token, command, key, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => catalog_failure(e),
    }
}
