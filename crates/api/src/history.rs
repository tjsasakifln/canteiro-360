//! Histórico, edição protegida e comunicações. A identidade deriva do cookie validado;
//! a chave de operação vem do cabeçalho `Idempotency-Key`.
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
use canteiro_application::auth::{AuthErrorKind, organizations::HistoryError};
use canteiro_contracts::history::{HistoryCommand, HistoryFailure};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/history/context", get(context))
        .route("/api/history/command", post(command))
        .route("/api/history/report.tsv", get(export))
        .layer(DefaultBodyLimit::max(8_192))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContextQuery {
    #[serde(default)]
    offset: Option<i64>,
    /// Confere o encadeamento completo somente quando pedido.
    #[serde(default)]
    verify: bool,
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
        "Confira a empresa e a página do histórico solicitadas.",
    )
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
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
        return invalid_query();
    };
    match auth
        .service()
        .history_context(&token, query.offset, query.verify)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

fn history_failure(failure: HistoryError) -> Response {
    let Some(current) = failure.current else {
        return application_failure(failure.error);
    };
    let status = match failure.error.kind() {
        AuthErrorKind::Conflict => StatusCode::CONFLICT,
        AuthErrorKind::Forbidden => StatusCode::FORBIDDEN,
        _ => StatusCode::BAD_REQUEST,
    };
    let mut response = (
        status,
        Json(HistoryFailure {
            code: failure.error.code().into(),
            message: failure.error.message().into(),
            current: Some(current),
        }),
    )
        .into_response();
    private_headers(&mut response);
    response
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<HistoryCommand>, JsonRejection>,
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
    match auth.service().history_execute(&token, command, key).await {
        Ok(v) => private_json(v),
        Err(e) => history_failure(e),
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
        .history_export(&token, &query.organization_id, query.context_version)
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
                HeaderValue::from_static("attachment; filename=\"historico.tsv\""),
            );
            response
        }
        Err(e) => application_failure(e),
    }
}
