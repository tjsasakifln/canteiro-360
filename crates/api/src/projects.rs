//! Projetos, entregas e responsáveis (issue 13). Identidade pelo cookie validado; mutações
//! exigem origem, CSRF e chave de operação. O servidor calcula os projetos visíveis;
//! projeto inexistente, de outra empresa ou fora do acesso recebe a mesma resposta.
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
use canteiro_application::auth::{AuthError, organizations::ProjectQuery};
use canteiro_contracts::projects::{ProjectCommand, ProjectFilters};
use canteiro_domain::projects::{Discipline, ProjectStatus};
use serde::Deserialize;

/// Escopo com até 200 entregas e 20 critérios cada.
const COMMAND_LIMIT: usize = 1_048_576;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/projetos/contexto", get(context))
        .route(
            "/api/projetos/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    #[serde(default)]
    busca: String,
    #[serde(default)]
    situacao: Option<String>,
    #[serde(default)]
    disciplina: Option<String>,
    #[serde(default)]
    projeto: Option<String>,
    #[serde(default)]
    revisao: Option<i64>,
}

impl ListQuery {
    fn into_query(self) -> Option<ProjectQuery> {
        let status = match self.situacao.as_deref().filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => Some(ProjectStatus::parse(v)?),
        };
        let discipline = match self.disciplina.as_deref().filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => Some(Discipline::parse(v)?),
        };
        Some(ProjectQuery {
            filters: ProjectFilters {
                text: self.busca,
                status,
                discipline,
            },
            project: self.projeto.filter(|v| !v.is_empty()),
            revision: self.revisao,
        })
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira os filtros da lista de projetos.",
    )
}

fn project_failure(error: AuthError) -> Response {
    match error.code() {
        "project_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ListQuery>, QueryRejection>,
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
    match auth.service().projects_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => project_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ListQuery>, QueryRejection>,
    input: Result<Json<ProjectCommand>, JsonRejection>,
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
                "O envio passa do limite de 1 MiB. Divida o escopo em menos entregas ou textos mais curtos. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos do projeto. Datas vão no formato do calendário. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .projects_execute(&token, command, key, &query)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => project_failure(e),
    }
}
