//! Caixa de pendências (issue 15). Rotas GET só leem; o único POST exige origem, CSRF e
//! chave de operação, e nenhum deles executa ato de negócio.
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
use canteiro_application::auth::AuthError;
use canteiro_contracts::inbox::InboxCommand;
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/pendencias/contexto", get(context))
        .route("/api/pendencias/resumo", get(summary))
        .route("/api/pendencias/item", get(item))
        .route("/api/pendencias/comando", post(command))
        .layer(DefaultBodyLimit::max(8_192))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemQuery {
    empresa: String,
    item: String,
}

fn inbox_failure(error: AuthError) -> Response {
    match error.code() {
        "inbox_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        "forward_not_eligible" | "essential_cannot_be_muted" | "only_notices_dismissed" => failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            error.code(),
            error.message(),
        ),
        _ => application_failure(error),
    }
}

async fn context(auth: Option<Extension<AuthHttp>>, headers: HeaderMap) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    match auth.service().inbox_context(&token).await {
        Ok(v) => private_json(v),
        Err(e) => inbox_failure(e),
    }
}

async fn summary(auth: Option<Extension<AuthHttp>>, headers: HeaderMap) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    match auth.service().inbox_summary(&token).await {
        Ok(v) => private_json(v),
        Err(e) => inbox_failure(e),
    }
}

async fn item(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ItemQuery>, QueryRejection>,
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
            "Confira o endereço do item.",
        );
    };
    match auth
        .service()
        .inbox_item(&token, &query.empresa, &query.item)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => inbox_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<InboxCommand>, JsonRejection>,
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
    match auth.service().inbox_execute(&token, command, key).await {
        Ok(v) => private_json(v),
        Err(e) => inbox_failure(e),
    }
}
