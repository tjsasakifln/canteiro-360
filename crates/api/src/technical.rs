//! ART, RRT, licenças e obrigações técnicas (issue 14). Identidade pelo cookie validado;
//! mutações exigem origem, CSRF e chave de operação. O servidor calcula as referências
//! visíveis; referência inexistente, de outra empresa ou fora do acesso recebe a mesma
//! resposta.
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
use canteiro_application::auth::{AuthError, organizations::TechnicalQuery};
use canteiro_contracts::technical::TechnicalCommand;
use canteiro_domain::technical::Gate;
use serde::Deserialize;

const COMMAND_LIMIT: usize = 65_536;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/obrigacoes-tecnicas/contexto", get(context))
        .route(
            "/api/obrigacoes-tecnicas/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct TechnicalParams {
    #[serde(default)]
    referencia: Option<String>,
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    evento: Option<String>,
}

impl TechnicalParams {
    fn into_query(self) -> Option<TechnicalQuery> {
        let gate = match self.evento.as_deref().filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => Some(Gate::parse(v)?),
        };
        Some(TechnicalQuery {
            scope: self.referencia.filter(|v| !v.is_empty()),
            on: self.data.filter(|v| !v.is_empty()),
            gate,
        })
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira a referência, a data e o evento escolhidos.",
    )
}

fn technical_failure(error: AuthError) -> Response {
    match error.code() {
        "technical_unavailable" | "technical_record_unavailable" => {
            failure(StatusCode::NOT_FOUND, error.code(), error.message())
        }
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<TechnicalParams>, QueryRejection>,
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
    match auth.service().technical_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => technical_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<TechnicalParams>, QueryRejection>,
    input: Result<Json<TechnicalCommand>, JsonRejection>,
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
                "O envio passa do limite de 64 KiB. Encurte os textos. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos. Datas vão no formato do calendário e as escolhas vêm das listas. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .technical_execute(&token, command, key, &query)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => technical_failure(e),
    }
}
