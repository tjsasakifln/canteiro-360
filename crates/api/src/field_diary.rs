//! Diário de obra, fotos e registros de campo (issue 28). Identidade pelo cookie validado;
//! mutações exigem origem, CSRF e chave de operação. Obra inexistente, de outra empresa ou
//! fora do acesso recebe a mesma resposta. O relatório sai como anexo, sem cache.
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
use canteiro_application::{
    auth::{AuthError, organizations::FieldDiaryQuery},
    files::DocumentFiles,
};
use canteiro_contracts::field_diary::DiaryCommand;
use serde::Deserialize;

const COMMAND_LIMIT: usize = 65_536;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/diario-obra/contexto", get(context))
        .route("/api/diario-obra/relatorio", get(report))
        .route(
            "/api/diario-obra/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DiaryParams {
    #[serde(default)]
    obra: Option<String>,
    #[serde(default)]
    diario: Option<String>,
    #[serde(default)]
    revisao: Option<String>,
    #[serde(default)]
    em: Option<String>,
}

impl DiaryParams {
    fn into_query(self) -> Option<FieldDiaryQuery> {
        let revision = match self.revisao.as_deref().filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => Some(v.parse::<i32>().ok()?),
        };
        Some(FieldDiaryQuery {
            work: self.obra.filter(|v| !v.is_empty()),
            diary: self.diario.filter(|v| !v.is_empty()),
            revision,
            at: self.em.filter(|v| !v.is_empty()),
        })
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira a obra, o dia, a revisão e o instante escolhidos.",
    )
}

fn diary_failure(error: AuthError) -> Response {
    match error.code() {
        "field_diary_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<DiaryParams>, QueryRejection>,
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
    match auth.service().field_diary_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => diary_failure(e),
    }
}

async fn report(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<DiaryParams>, QueryRejection>,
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
    match auth.service().field_diary_report(&token, &query).await {
        Ok(file) => crate::budgets::attachment(file),
        Err(e) => diary_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    files: Option<Extension<DocumentFiles>>,
    headers: HeaderMap,
    input: Result<Json<DiaryCommand>, JsonRejection>,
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
                "Confira os campos. A data vai no formato do calendário e as escolhas vêm das listas. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .field_diary_execute(&token, command, key, files.as_ref().map(|f| &f.0))
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => diary_failure(e),
    }
}
