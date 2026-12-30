use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, field, form_context, form_headers, html_page},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_application::auth::AuthErrorKind;
use canteiro_contracts::{measurement_finalization::*, measurement_review::ReviewTarget};
use canteiro_domain::{EntityId, EntityVersion};
use std::{collections::BTreeMap, str::FromStr};

const PATH: &str = "/privado/medicoes/definitiva";
type Fields = BTreeMap<String, String>;

pub(crate) fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PATH, get(page))
        .route("/privado/medicoes/definitiva/acao", post(form))
        .route("/api/privado/medicoes/definitiva", get(state))
        .route("/api/privado/medicoes/definitiva/previa", post(preview))
        .route("/api/privado/medicoes/definitiva/acao", post(execute))
        .layer(DefaultBodyLimit::max(24_000))
}

async fn state(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<FinalizationQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = query else {
        return bad_input();
    };
    match auth.service().measurement_final_page(&token, q).await {
        Ok(state) => private_json(state),
        Err(err) => application_failure(err),
    }
}
async fn preview(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<FinalizationPreviewRequest>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(request)) = body else {
        return bad_input();
    };
    match auth
        .service()
        .measurement_final_preview(&token, request)
        .await
    {
        Ok(result) => private_json(result),
        Err(err) => application_failure(err),
    }
}
async fn execute(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<FinalizationCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(request)) = body else {
        return bad_input();
    };
    match auth
        .service()
        .measurement_final_execute(&token, request)
        .await
    {
        Ok(result) => private_json(result),
        Err(err) => application_failure(err),
    }
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<FinalizationQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = query else {
        return bad_input();
    };
    render(
        &auth,
        &token,
        q,
        &Fields::new(),
        None,
        (None, StatusCode::OK),
    )
    .await
}

async fn render(
    auth: &AuthHttp,
    token: &str,
    q: FinalizationQuery,
    raw: &Fields,
    preview: Option<&FinalizationPreview>,
    response: (Option<String>, StatusCode),
) -> Response {
    match auth.service().measurement_final_page(token, q).await {
        Ok(state) => {
            let eligible = state.detail.as_ref().is_some_and(|d| {
                d.current
                    && d.may_preview
                    && field(raw, "expected_version").parse::<EntityVersion>().ok()
                        == Some(d.version)
            });
            let ctx = state
                .context
                .as_ref()
                .zip(form_context(raw).ok())
                .is_some_and(|(c, submitted)| {
                    c.organization_id == submitted.organization_id
                        && c.context_version == submitted.context_version
                });
            html_page(
                canteiro_web::measurement_finalization::page(
                    &state,
                    raw,
                    preview.filter(|_| eligible && ctx),
                    response.0.as_deref(),
                    &uuid::Uuid::new_v4().to_string(),
                ),
                response.1,
            )
        }
        Err(err) => application_failure(err),
    }
}

fn parse<T: FromStr>(values: &Fields, name: &str) -> Result<T, String> {
    field(values, name)
        .trim()
        .parse()
        .map_err(|_| "Confira a medição, a revisão e a ação indicadas.".into())
}
fn target(values: &Fields) -> Result<ReviewTarget, String> {
    Ok(ReviewTarget {
        work: parse(values, "obra")?,
        contract: parse(values, "contrato")?,
        measurement: parse(values, "medicao")?,
    })
}
fn change(raw: &Fields, wanted: &str) -> Result<FinalizationChange, String> {
    Ok(match wanted {
        "consolidate" => FinalizationChange::Consolidate {
            confirmation: field(raw, "confirmation").to_owned(),
        },
        "approve" | "reject" => {
            let (id, grant_version) = field(raw, "grant")
                .split_once(':')
                .ok_or("Selecione a concessão de alçada usada para a decisão.")?;
            FinalizationChange::Decide {
                finalization: parse(raw, "finalization")?,
                grant: id
                    .parse::<EntityId>()
                    .map_err(|_| "Confira a concessão de alçada selecionada.")?,
                grant_version: grant_version
                    .parse()
                    .map_err(|_| "Confira a revisão da concessão selecionada.")?,
                approve: wanted == "approve",
            }
        }
        "reopen" => FinalizationChange::Reopen {
            finalization: parse(raw, "finalization")?,
        },
        _ => return Err("Escolha uma ação disponível para esta medição.".into()),
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(raw)) = body else {
        return bad_input();
    };
    let headers = match form_headers(headers, &raw) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(target) = target(&raw) else {
        return bad_input();
    };
    let q = FinalizationQuery {
        work: Some(target.work),
        contract: Some(target.contract),
        measurement: Some(target.measurement),
        version: None,
    };
    let context = match form_context(&raw) {
        Ok(v) => v,
        Err(e) => {
            return render(
                &auth,
                &token,
                q,
                &raw,
                None,
                (Some(e), StatusCode::UNPROCESSABLE_ENTITY),
            )
            .await;
        }
    };
    let expected_version = match parse(&raw, "expected_version") {
        Ok(v) => v,
        Err(e) => {
            return render(
                &auth,
                &token,
                q,
                &raw,
                None,
                (Some(e), StatusCode::UNPROCESSABLE_ENTITY),
            )
            .await;
        }
    };
    let wanted = field(&raw, "action");
    let reason = field(&raw, "reason").to_owned();
    let error = if wanted == "preview" {
        match auth
            .service()
            .measurement_final_preview(
                &token,
                FinalizationPreviewRequest {
                    context,
                    target,
                    expected_version,
                    reason,
                },
            )
            .await
        {
            Ok(result) => {
                return render(
                    &auth,
                    &token,
                    q,
                    &raw,
                    Some(&result),
                    (None, StatusCode::OK),
                )
                .await;
            }
            Err(e) => e,
        }
    } else {
        let change = match change(&raw, wanted) {
            Ok(v) => v,
            Err(e) => {
                return render(
                    &auth,
                    &token,
                    q,
                    &raw,
                    None,
                    (Some(e), StatusCode::UNPROCESSABLE_ENTITY),
                )
                .await;
            }
        };
        match auth
            .service()
            .measurement_final_execute(
                &token,
                FinalizationCommand {
                    context,
                    target,
                    expected_version,
                    operation_key: field(&raw, "operation_key").to_owned(),
                    reason,
                    change,
                },
            )
            .await
        {
            Ok(result) => {
                return Redirect::to(&format!(
                    "{PATH}?obra={}&contrato={}&medicao={}&versao={}",
                    target.work, target.contract, target.measurement, result.version
                ))
                .into_response();
            }
            Err(e) => e,
        }
    };
    let status = match error.kind() {
        AuthErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
        AuthErrorKind::Conflict => StatusCode::CONFLICT,
        AuthErrorKind::Forbidden => StatusCode::FORBIDDEN,
        _ => return application_failure(error),
    };
    render(
        &auth,
        &token,
        q,
        &raw,
        None,
        (Some(error.message().to_owned()), status),
    )
    .await
}
