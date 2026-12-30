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
use canteiro_contracts::execution_pause::*;
use canteiro_domain::EntityId;
use serde::Deserialize;
use std::{collections::BTreeMap, str::FromStr};

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/privado/paralisacoes", get(page))
        .route("/privado/paralisacoes/acao", post(form))
        .route("/api/execution-pauses", get(context).post(command))
        .layer(DefaultBodyLimit::max(300_000))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    contrato: Option<EntityId>,
    ordem: Option<EntityId>,
}

type Fields = BTreeMap<String, String>;

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    selection: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = selection else {
        return bad_input();
    };
    match auth
        .service()
        .execution_pause_page(&token, None, q.contrato, q.ordem)
        .await
    {
        Ok(value) => private_json(value),
        Err(error) => application_failure(error),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<ExecutionPauseCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(input)) = input else {
        return bad_input();
    };
    match auth.service().execution_pause_execute(&token, input).await {
        Ok(value) => private_json(value),
        Err(error) => application_failure(error),
    }
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    selection: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(selection)) = selection else {
        return bad_input();
    };
    render(
        &auth,
        &token,
        selection,
        &Fields::new(),
        None,
        StatusCode::OK,
    )
    .await
}

async fn render(
    auth: &AuthHttp,
    token: &str,
    q: Selection,
    draft: &Fields,
    message: Option<String>,
    status: StatusCode,
) -> Response {
    match auth
        .service()
        .execution_pause_page(token, None, q.contrato, q.ordem)
        .await
    {
        Ok(value) => {
            let size = value
                .detail
                .as_ref()
                .map_or(3, |d| d.entries.len().saturating_mul(3).saturating_add(3));
            let keys: Vec<_> = (0..size)
                .map(|_| uuid::Uuid::new_v4().to_string())
                .collect();
            html_page(
                canteiro_web::execution_pause::page(&value, draft, message, &keys),
                status,
            )
        }
        Err(e) => application_failure(e),
    }
}

fn parse<T: FromStr>(fields: &Fields, key: &str, label: &str) -> Result<T, String> {
    field(fields, key)
        .trim()
        .parse()
        .map_err(|_| format!("Confira o campo {label}."))
}

fn optional<T: FromStr>(fields: &Fields, key: &str, label: &str) -> Result<Option<T>, String> {
    if field(fields, key).trim().is_empty() {
        Ok(None)
    } else {
        parse(fields, key, label).map(Some)
    }
}

fn document(s: &str) -> Result<PauseDocumentRef, String> {
    let (document, version) = s
        .split_once(':')
        .ok_or("Selecione a versão correta do arquivo.")?;
    Ok(PauseDocumentRef {
        document: document
            .parse()
            .map_err(|_| "Selecione o documento correto.")?,
        version: version
            .parse()
            .map_err(|_| "Selecione a versão correta do arquivo.")?,
    })
}

fn photos(fields: &Fields) -> Result<Vec<PauseDocumentRef>, String> {
    (1..=12)
        .map(|i| field(fields, &format!("photo_{i}")))
        .filter(|v| !v.trim().is_empty())
        .map(document)
        .collect()
}

fn parse_input(fields: &Fields) -> Result<ExecutionPauseCommand, String> {
    let change = match field(fields, "action") {
        "pause" => {
            let value = field(fields, "physical_percent").trim().replace(',', ".");
            PauseChange::Pause {
                work_id: if field(fields, "work") == "whole" {
                    None
                } else {
                    Some(parse(fields, "work", "frente")?)
                },
                on: parse(fields, "on", "início da paralisação")?,
                estimated_restart: optional(fields, "estimated", "previsão de reinício")?,
                responsible: parse(fields, "responsible", "responsável")?,
                physical_percent: value
                    .parse()
                    .map_err(|_| "Informe o percentual físico entre 0 e 100.")?,
                reason: field(fields, "reason").to_owned(),
                instrument: document(field(fields, "instrument"))?,
                communication: document(field(fields, "communication"))?,
                photos: photos(fields)?,
            }
        }
        "resume" => PauseChange::Resume {
            pause_id: parse(fields, "pause", "ordem de paralisação")?,
            expected_version: parse(fields, "expected", "versão da ordem")?,
            on: parse(fields, "on", "data de reinício")?,
            responsible: parse(fields, "responsible", "responsável")?,
            reason: field(fields, "reason").to_owned(),
            instrument: document(field(fields, "instrument"))?,
            communication: document(field(fields, "communication"))?,
            photos: photos(fields)?,
        },
        "propose" => PauseChange::Propose {
            pause_id: parse(fields, "pause", "ordem de paralisação")?,
            expected_version: parse(fields, "expected", "versão da ordem")?,
            reason: field(fields, "reason").to_owned(),
            instrument: document(field(fields, "instrument"))?,
            schedule: if field(fields, "work_schedule").trim().is_empty() {
                PauseScheduleRef::ContractVersion {
                    version: parse(fields, "schedule_version", "cronograma aprovado")?,
                }
            } else {
                PauseScheduleRef::WorkInstrument {
                    document: document(field(fields, "work_schedule"))?,
                }
            },
        },
        "approve" => PauseChange::Approve {
            pause_id: parse(fields, "pause", "ordem de paralisação")?,
            expected_version: parse(fields, "expected", "versão da ordem")?,
            reason: field(fields, "reason").to_owned(),
        },
        "apply" => PauseChange::Apply {
            pause_id: parse(fields, "pause", "ordem de paralisação")?,
            expected_version: parse(fields, "expected", "versão da ordem")?,
        },
        "record_irregular" => PauseChange::RecordIrregular {
            work_id: parse(fields, "work", "frente")?,
            on: parse(fields, "on", "data do fato")?,
            description: field(fields, "description").to_owned(),
        },
        _ => return Err("Escolha a ação pretendida.".into()),
    };
    Ok(ExecutionPauseCommand {
        context: form_context(fields)?,
        contract_id: parse(fields, "contract", "contrato")?,
        expected_contract_version: parse(fields, "contract_version", "versão do instrumento")?,
        operation_key: field(fields, "operation_key").to_owned(),
        change,
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(fields)) = input else {
        return bad_input();
    };
    let headers = match form_headers(headers, &fields) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let q = Selection {
        contrato: field(&fields, "contract").parse().ok(),
        ordem: None,
    };
    let parsed = match parse_input(&fields) {
        Ok(p) => p,
        Err(e) => {
            return render(
                &auth,
                &token,
                q,
                &fields,
                Some(e),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await;
        }
    };
    let contract = parsed.contract_id;
    match auth.service().execution_pause_execute(&token, parsed).await {
        Ok(result) => {
            let location = if result.irregular {
                format!("/privado/paralisacoes?contrato={contract}")
            } else {
                format!(
                    "/privado/paralisacoes?contrato={contract}&ordem={}",
                    result.id
                )
            };
            Redirect::to(&location).into_response()
        }
        Err(e) => {
            let code = match e.kind() {
                AuthErrorKind::Conflict => StatusCode::CONFLICT,
                AuthErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
                _ => return application_failure(e),
            };
            render(
                &auth,
                &token,
                q,
                &fields,
                Some(e.message().to_owned()),
                code,
            )
            .await
        }
    }
}
