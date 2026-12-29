//! Cotações privadas (issue 22). Identidade pelo cookie validado; mutações exigem origem,
//! CSRF e chave de operação. Quem conduz ou aprova usa `/api/cotacoes`; quem responde por
//! fornecedor usa `/api/fornecedor/cotacoes`, que devolve a mesma resposta 404 para todo
//! pedido fora do próprio convite.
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
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use canteiro_application::auth::{
    AuthError,
    organizations::{QuotationQuery, QuotationSheetFile},
};
use canteiro_contracts::quotations::{QuotationCommand, SupplierCommand};
use serde::Deserialize;

/// Proposta com até 2.000 linhas cabe neste limite.
const COMMAND_LIMIT: usize = 1_048_576;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/cotacoes/contexto", get(context))
        .route(
            "/api/cotacoes/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
        .route("/api/cotacoes/planilha", get(sheet))
        .route("/api/fornecedor/cotacoes/contexto", get(supplier_context))
        .route(
            "/api/fornecedor/cotacoes/comando",
            post(supplier_command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
        .route("/api/fornecedor/cotacoes/planilha", get(supplier_sheet))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    orcamento: Option<String>,
    #[serde(default)]
    cotacao: Option<String>,
    #[serde(default)]
    revisao: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SheetParams {
    cotacao: String,
}

fn quotation_failure(error: AuthError) -> Response {
    match error.code() {
        "quotation_unavailable" | "quotation_not_found" => {
            failure(StatusCode::NOT_FOUND, error.code(), error.message())
        }
        _ => application_failure(error),
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira o orçamento, a cotação e a revisão escolhidos.",
    )
}

fn invalid_body(rejection: JsonRejection) -> Response {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "O envio passa do limite de 1 MiB. Encurte os textos. Nada foi gravado.",
        );
    }
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira os campos. Valores vão com ponto decimal, datas no formato do calendário e as escolhas vêm das listas. Nada foi gravado.",
    )
}

fn attachment(file: QuotationSheetFile) -> Response {
    let Ok(disposition) =
        HeaderValue::from_str(&crate::documents::disposition(&file.file_name, false))
    else {
        return unavailable();
    };
    let mut response = (StatusCode::OK, file.bytes).into_response();
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(file.media_type),
    );
    h.insert(header::CONTENT_DISPOSITION, disposition);
    crate::documents::sandboxed(response)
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
    let Ok(Query(p)) = query else {
        return invalid_query();
    };
    let query = QuotationQuery {
        budget: p.orcamento.filter(|v| !v.is_empty()),
        request: p.cotacao.filter(|v| !v.is_empty()),
        revision: p.revisao.filter(|v| !v.is_empty()),
    };
    match auth.service().quotation_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => quotation_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<QuotationCommand>, JsonRejection>,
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
    let command = match input {
        Ok(Json(c)) => c,
        Err(r) => return invalid_body(r),
    };
    match auth.service().quotation_execute(&token, command, key).await {
        Ok(v) => private_json(v),
        Err(e) => quotation_failure(e),
    }
}

async fn sheet(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<SheetParams>, QueryRejection>,
) -> Response {
    sheet_for(auth, headers, query, false).await
}

async fn supplier_sheet(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<SheetParams>, QueryRejection>,
) -> Response {
    sheet_for(auth, headers, query, true).await
}

async fn sheet_for(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<SheetParams>, QueryRejection>,
    supplier: bool,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(p)) = query else {
        return invalid_query();
    };
    match auth
        .service()
        .quotation_sheet(&token, &p.cotacao, supplier)
        .await
    {
        Ok(file) => attachment(file),
        Err(e) => quotation_failure(e),
    }
}

async fn supplier_context(auth: Option<Extension<AuthHttp>>, headers: HeaderMap) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    match auth.service().supplier_context(&token).await {
        Ok(v) => private_json(v),
        Err(e) => quotation_failure(e),
    }
}

async fn supplier_command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<SupplierCommand>, JsonRejection>,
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
    let command = match input {
        Ok(Json(c)) => c,
        Err(r) => return invalid_body(r),
    };
    match auth.service().supplier_execute(&token, command, key).await {
        Ok(v) => private_json(v),
        Err(e) => quotation_failure(e),
    }
}
