//! Qualidade, advertências e ações corretivas (issue 29). Identidade pelo cookie validado;
//! mutações exigem origem, CSRF e chave de operação. Obra, não conformidade ou advertência
//! inexistente, de outra empresa ou fora do acesso recebe a mesma resposta. Arquivos saem
//! como anexo, sem cache; imagens sem dados de localização.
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
    auth::{
        AuthError,
        organizations::{QualityFileTarget, QualityQuery},
    },
    files::DocumentFiles,
};
use canteiro_contracts::quality::QualityCommand;
use serde::Deserialize;
use uuid::Uuid;

const COMMAND_LIMIT: usize = 65_536;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/qualidade/contexto", get(context))
        .route("/api/qualidade/arquivo", get(file))
        .route(
            "/api/qualidade/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct QualityParams {
    #[serde(default)]
    obra: Option<String>,
    #[serde(default)]
    nc: Option<String>,
    #[serde(default)]
    advertencia: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FileParams {
    #[serde(default)]
    nc: Option<Uuid>,
    #[serde(default)]
    evidencia: Option<Uuid>,
    #[serde(default)]
    advertencia: Option<Uuid>,
    #[serde(default)]
    anexo: Option<Uuid>,
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira a obra e o registro de qualidade escolhidos.",
    )
}

fn quality_failure(error: AuthError) -> Response {
    match error.code() {
        "quality_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<QualityParams>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(q)) = query else {
        return invalid_query();
    };
    let query = QualityQuery {
        work: q.obra.filter(|v| !v.is_empty()),
        nc: q.nc.filter(|v| !v.is_empty()),
        warning: q.advertencia.filter(|v| !v.is_empty()),
    };
    match auth.service().quality_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => quality_failure(e),
    }
}

async fn file(
    auth: Option<Extension<AuthHttp>>,
    files: Option<Extension<DocumentFiles>>,
    headers: HeaderMap,
    query: Result<Query<FileParams>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let target = match query {
        Ok(Query(FileParams {
            nc: Some(nc),
            evidencia: Some(evidence),
            advertencia: None,
            anexo: None,
        })) => QualityFileTarget::Evidence { nc, evidence },
        Ok(Query(FileParams {
            nc: None,
            evidencia: None,
            advertencia: Some(warning),
            anexo: Some(attachment),
        })) => QualityFileTarget::Attachment {
            warning,
            attachment,
        },
        _ => return invalid_query(),
    };
    let Some(Extension(files)) = files else {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "document_storage_unavailable",
            "O armazenamento de arquivos não está disponível agora. Tente novamente mais tarde.",
        );
    };
    match auth.service().quality_file(&token, &files, target).await {
        Ok(file) => crate::budgets::attachment(file),
        Err(e) => quality_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<QualityCommand>, JsonRejection>,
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
    match auth.service().quality_execute(&token, command, key).await {
        Ok(v) => private_json(v),
        Err(e) => quality_failure(e),
    }
}
