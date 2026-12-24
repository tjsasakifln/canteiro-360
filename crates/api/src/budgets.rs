//! Orçamentos, variações e estrutura de serviços (issue 18). Identidade pelo cookie
//! validado; mutações exigem origem, CSRF e chave de operação. Orçamento inexistente, de
//! outra empresa ou fora do acesso recebe a mesma resposta.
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
use canteiro_application::auth::{AuthError, organizations::BudgetQuery};
use canteiro_contracts::budgets::BudgetCommand;
use serde::Deserialize;

/// Colagem de até 500 linhas com textos curtos.
const COMMAND_LIMIT: usize = 256 * 1024;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/orcamentos/contexto", get(context))
        .route(
            "/api/orcamentos/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    orcamento: Option<String>,
    #[serde(default)]
    revisao: Option<String>,
    #[serde(default)]
    busca: Option<String>,
    #[serde(default)]
    origem: Option<String>,
}

impl Params {
    fn into_query(self) -> BudgetQuery {
        let some = |v: Option<String>| v.filter(|v| !v.is_empty());
        BudgetQuery {
            budget: some(self.orcamento),
            revision: some(self.revisao),
            find: some(self.busca),
            source: some(self.origem),
        }
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira o orçamento, a revisão e o texto da busca.",
    )
}

fn budget_failure(error: AuthError) -> Response {
    match error.code() {
        "budget_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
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
        .budgets_context(&token, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => budget_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
    input: Result<Json<BudgetCommand>, JsonRejection>,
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
                "O pedido passa do tamanho permitido. Cole no máximo 500 linhas por vez. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos do formulário. Escolhas vêm das listas. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .budgets_execute(&token, command, key, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => budget_failure(e),
    }
}
