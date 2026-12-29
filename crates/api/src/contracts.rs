//! Contratos privados (issue 23). Identidade pelo cookie validado; mutações exigem origem,
//! CSRF e chave de operação. Contrato fora do acesso responde 404, igual ao inexistente.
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
use canteiro_application::auth::{AuthError, organizations::ContractQuery};
use canteiro_contracts::contracts::ContractCommand;
use serde::Deserialize;

const COMMAND_LIMIT: usize = 65_536;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/contratos/contexto", get(context))
        // Issue 26: exportação de uma versão do cronograma, como anexo.
        .route("/api/contratos/cronograma/exportar", get(schedule_export))
        .route(
            "/api/contratos/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    contrato: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleParams {
    contrato: String,
    versao: String,
}

/// Exportação CSV de uma versão do cronograma (issue 26). Leitura com Consultar no
/// contrato; versão de outro contrato ou fora do acesso responde 404.
async fn schedule_export(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ScheduleParams>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(q)) = query else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira o contrato e a versão do cronograma.",
        );
    };
    match auth
        .service()
        .contract_schedule_export(&token, &q.contrato, &q.versao)
        .await
    {
        Ok(file) => crate::budgets::attachment(file),
        Err(e) => contract_failure(e),
    }
}

fn contract_failure(error: AuthError) -> Response {
    match error.code() {
        "contract_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

fn invalid_body(rejection: JsonRejection) -> Response {
    if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "O envio passa do limite de 64 KiB. Encurte os textos. Nada foi gravado.",
        );
    }
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira os campos. Valores vão com ponto decimal, datas no formato do calendário e as escolhas vêm das listas. Nada foi gravado.",
    )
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
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira o contrato escolhido.",
        );
    };
    let query = ContractQuery {
        contract: p.contrato.filter(|v| !v.is_empty()),
    };
    match auth.service().contract_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => contract_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<ContractCommand>, JsonRejection>,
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
    match auth.service().contract_execute(&token, command, key).await {
        Ok(v) => private_json(v),
        Err(e) => contract_failure(e),
    }
}
