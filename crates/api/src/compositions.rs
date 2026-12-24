//! Composições, insumos, BDI e incidências (issue 17). Identidade pelo cookie validado;
//! mutações exigem origem, CSRF e chave de operação. Composição inexistente, de outra
//! empresa ou fora do acesso recebe a mesma resposta.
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
use canteiro_application::auth::{AuthError, organizations::CompositionQuery};
use canteiro_contracts::compositions::CompositionCommand;
use serde::Deserialize;

/// Até 200 componentes com textos curtos.
const COMMAND_LIMIT: usize = 256 * 1024;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/composicoes/contexto", get(context))
        .route(
            "/api/composicoes/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    composicao: Option<String>,
    #[serde(default)]
    item: Option<String>,
}

impl Params {
    fn into_query(self) -> CompositionQuery {
        let some = |v: Option<String>| v.filter(|v| !v.is_empty());
        CompositionQuery {
            composition: some(self.composicao),
            item_code: some(self.item),
        }
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira a composição e o código escolhidos.",
    )
}

fn composition_failure(error: AuthError) -> Response {
    match error.code() {
        "composition_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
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
        .compositions_context(&token, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => composition_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
    input: Result<Json<CompositionCommand>, JsonRejection>,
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
                "A composição passa do tamanho permitido. Uma composição tem no máximo 200 componentes. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos. Escolhas vêm das listas e a data-base usa mês e ano. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .compositions_execute(&token, command, key, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => composition_failure(e),
    }
}
