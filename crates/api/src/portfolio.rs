//! Carteira de empreendimentos, obras e ativos (issue 12). Identidade pelo cookie
//! validado; mutações exigem origem, CSRF e chave de operação. O servidor calcula as obras
//! visíveis; obra inexistente, de outra empresa ou fora do acesso recebe a mesma resposta.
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
use canteiro_application::auth::{AuthError, organizations::PortfolioQuery};
use canteiro_contracts::portfolio::{PortfolioCommand, PortfolioFilters};
use canteiro_domain::portfolio::WorkNature;
use serde::Deserialize;

/// Rateio e trechos com até 200 linhas cada.
const COMMAND_LIMIT: usize = 65_536;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/carteira/contexto", get(context))
        .route(
            "/api/carteira/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
        .route("/api/carteira/municipios", get(municipalities))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    #[serde(default)]
    busca: String,
    #[serde(default)]
    natureza: Option<String>,
    #[serde(default)]
    uf: String,
    #[serde(default)]
    empreendimento: String,
    #[serde(default)]
    ativo: String,
    #[serde(default)]
    sem_localizacao: bool,
    #[serde(default)]
    pendentes: bool,
    #[serde(default)]
    obra: Option<String>,
    #[serde(default)]
    inicio: i64,
}

impl ListQuery {
    fn into_query(self) -> Option<PortfolioQuery> {
        let nature = match self.natureza.as_deref().filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => Some(WorkNature::parse(v)?),
        };
        Some(PortfolioQuery {
            filters: PortfolioFilters {
                text: self.busca,
                nature,
                uf: self.uf,
                enterprise_id: self.empreendimento,
                asset_id: self.ativo,
                unlocated: self.sem_localizacao,
                pending: self.pendentes,
                offset: self.inicio,
            },
            work: self.obra.filter(|v| !v.is_empty()),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MunicipalityQuery {
    uf: String,
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira os filtros da carteira.",
    )
}

fn portfolio_failure(error: AuthError) -> Response {
    match error.code() {
        "work_unavailable" | "record_unavailable" => {
            failure(StatusCode::NOT_FOUND, error.code(), error.message())
        }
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
    match auth.service().portfolio_context(&token, &query).await {
        Ok(v) => private_json(v),
        Err(e) => portfolio_failure(e),
    }
}

async fn municipalities(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<MunicipalityQuery>, QueryRejection>,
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
        .portfolio_municipalities(&token, &query.uf)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => portfolio_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ListQuery>, QueryRejection>,
    input: Result<Json<PortfolioCommand>, JsonRejection>,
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
                "O envio passa do limite de 64 KiB. Grave trechos e rateio com até 200 linhas cada. Nada foi gravado.",
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos da carteira. Números e coordenadas vão como texto. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .portfolio_execute(&token, command, key, &query)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => portfolio_failure(e),
    }
}
