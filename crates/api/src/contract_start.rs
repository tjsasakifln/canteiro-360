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
use canteiro_contracts::contract_start::*;
use canteiro_domain::{CivilDate, EntityId};
use serde::Deserialize;
use std::{collections::BTreeMap, str::FromStr};

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/privado/inicio", get(page))
        .route("/privado/inicio/acao", post(form))
        .route("/api/contract-start", get(context))
        .route("/api/contract-start/preview", post(preview))
        .route("/api/contract-start/confirm", post(confirm))
        .layer(DefaultBodyLimit::max(300_000))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    contrato: Option<EntityId>,
    inicio: Option<CivilDate>,
}
type Fields = BTreeMap<String, String>;

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    q: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = q else { return bad_input() };
    match auth
        .service()
        .contract_start_workspace_at(&token, q.contrato, q.inicio)
        .await
    {
        Ok(value) => private_json(value),
        Err(e) => application_failure(e),
    }
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    q: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = q else { return bad_input() };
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
    q: Selection,
    draft: &Fields,
    preview: Option<&StartPreview>,
    outcome: (Option<String>, StatusCode),
) -> Response {
    match auth
        .service()
        .contract_start_workspace_at(token, q.contrato, q.inicio)
        .await
    {
        Ok(ctx) => {
            let preview = preview.filter(|p| {
                ctx.context.as_ref().is_some_and(|active| {
                    form_context(draft).is_ok_and(|posted| {
                        posted.organization_id == active.organization_id
                            && posted.context_version == active.context_version
                    })
                }) && ctx.detail.as_ref().is_some_and(|d| {
                    d.can_authorize
                        && d.contract_id == p.order.contract.id
                        && d.contract_version == p.order.contract_version
                        && d.schedule
                            .as_ref()
                            .is_some_and(|s| s.version == p.order.schedule_version)
                })
            });
            html_page(
                canteiro_web::contract_start::page(
                    &ctx,
                    draft,
                    preview,
                    outcome.0,
                    &uuid::Uuid::new_v4().to_string(),
                ),
                outcome.1,
            )
        }
        Err(e) => application_failure(e),
    }
}

async fn preview(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<StartInput>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(input)) = body else {
        return bad_input();
    };
    match auth.service().contract_start_preview(&token, &input).await {
        Ok(value) => private_json(value),
        Err(e) => application_failure(e),
    }
}

async fn confirm(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<StartConfirm>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(input)) = body else {
        return bad_input();
    };
    match auth.service().contract_start_confirm(&token, input).await {
        Ok(value) => private_json(value),
        Err(e) => application_failure(e),
    }
}

fn parse<T: FromStr>(s: &str, label: &str) -> Result<T, String> {
    s.trim().parse().map_err(|_| format!("Confira {label}."))
}

fn parse_fields(data: &Fields) -> Result<StartInput, String> {
    let get = |key| field(data, key);
    let (document, version) = get("document")
        .split_once(':')
        .ok_or_else(|| "Escolha uma versão do PDF da ordem.".to_string())?;
    let mut license_explanations = Vec::new();
    for (key, value) in data {
        if let Some(work) = key.strip_prefix("license_")
            && !value.trim().is_empty()
        {
            license_explanations.push(StartLicenseExplanation {
                work_id: parse(work, "a obra da licença")?,
                reason: value.clone(),
            });
        }
    }
    Ok(StartInput {
        context: form_context(data)?,
        contract_id: parse(get("contract"), "o contrato")?,
        contract_version: parse(get("contract_version"), "a versão do contrato")?,
        schedule_version: parse(get("schedule_version"), "a versão do cronograma")?,
        operation_key: get("operation_key").to_owned(),
        number: get("number").to_owned(),
        issued_on: parse(get("issued_on"), "a data de emissão")?,
        starts_on: parse(get("starts_on"), "a data autorizada de início")?,
        document: StartDocumentRef {
            id: parse(document, "o PDF da ordem")?,
            version: parse(version, "a versão do PDF")?,
        },
        reason: get("reason").to_owned(),
        license_explanations,
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(data)) = body else {
        return bad_input();
    };
    let headers = match form_headers(headers, &data) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let q = Selection {
        contrato: field(&data, "contract").parse().ok(),
        inicio: field(&data, "starts_on").parse().ok(),
    };
    let input = match parse_fields(&data) {
        Ok(v) => v,
        Err(e) => {
            return render(
                &auth,
                &token,
                q,
                &data,
                None,
                (Some(e), StatusCode::UNPROCESSABLE_ENTITY),
            )
            .await;
        }
    };
    let result = match field(&data, "action") {
        "preview" => match auth.service().contract_start_preview(&token, &input).await {
            Ok(value) => {
                return render(
                    &auth,
                    &token,
                    q,
                    &data,
                    Some(&value),
                    (None, StatusCode::OK),
                )
                .await;
            }
            Err(e) => e,
        },
        "authorize" => {
            let scope = input.contract_id;
            let command = StartConfirm {
                input,
                confirmation: field(&data, "confirmation").to_owned(),
            };
            match auth.service().contract_start_confirm(&token, command).await {
                Ok(_) => {
                    return Redirect::to(&format!("/privado/inicio?contrato={scope}"))
                        .into_response();
                }
                Err(e) => e,
            }
        }
        _ => return bad_input(),
    };
    let status = match result.kind() {
        AuthErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
        AuthErrorKind::Conflict => StatusCode::CONFLICT,
        _ => return application_failure(result),
    };
    render(
        &auth,
        &token,
        q,
        &data,
        None,
        (Some(result.message().to_owned()), status),
    )
    .await
}
