use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, html_page},
    record_form::{Fields, Refusal, Submission, new_key, pair, refusal, submission},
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
use canteiro_contracts::{authorized_requests::*, forms::DecimalKind};
use canteiro_domain::{
    EntityId,
    measurement_suppression::{MAX_ITEMS, SuppressionInput},
};
use canteiro_web::measurement_corrections::{ACTION, PAGE, link, page as render};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route("/api/measurement-corrections", get(view))
        .route("/api/measurement-corrections/command", post(command))
        .layer(DefaultBodyLimit::max(400_000))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    registro: Option<String>,
}

async fn load(
    auth: Option<Extension<AuthHttp>>,
    headers: &HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Result<CorrectionPage, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let selected = match query {
        Ok(Query(Selection { registro: None })) => None,
        Ok(Query(Selection {
            registro: Some(value),
        })) => Some(pair(&value, "a obra").map_err(|_| Box::new(bad_input()))?),
        Err(_) => return Err(Box::new(bad_input())),
    };
    auth.service()
        .correction_page(&token, None, selected)
        .await
        .map_err(|e| Box::new(application_failure(e)))
}
async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    match load(auth, &headers, query).await {
        Ok(data) => html_page(
            render(&data, &Fields::new(), None, &new_key),
            StatusCode::OK,
        ),
        Err(e) => *e,
    }
}
async fn view(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    match load(auth, &headers, query).await {
        Ok(data) => private_json(data),
        Err(e) => *e,
    }
}
async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<CorrectionCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().correction_execute(&token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn items(s: &Submission) -> Result<Vec<SuppressionInput>, String> {
    // A obra pode ter muitas linhas; o limite vale para as preenchidas.
    let mut out = Vec::new();
    for i in 0..s.count("rows", 20_000)? {
        let (value, why) = (s.text(&format!("value_{i}")), s.text(&format!("why_{i}")));
        if value.trim().is_empty() {
            if !why.trim().is_empty() {
                return Err("Informe o novo acumulado do item justificado.".into());
            }
            continue;
        }
        out.push(SuppressionInput {
            line: s.owned(&format!("line_{i}")),
            accumulated: s.decimal(
                &format!("value_{i}"),
                DecimalKind::Quantity,
                "o novo acumulado",
            )?,
            reason: why.trim().to_owned(),
        });
    }
    if out.len() > MAX_ITEMS {
        return Err("Divida o lote em até 200 itens.".into());
    }
    Ok(out)
}

fn change(s: &Submission) -> Result<CorrectionChange, String> {
    Ok(match s.text("action") {
        "suppress" => CorrectionChange::Suppress {
            measurement: s.parse("measurement", "a medição")?,
            measurement_version: s.parse("measurement_version", "a versão da medição")?,
            items: items(s)?,
            document: s.optional_document("document", "o documento")?,
        },
        "annul" => CorrectionChange::Annul {
            lot: s.parse("lot", "o lote")?,
            document: s.optional_document("document", "o documento")?,
        },
        "adjust" => CorrectionChange::CorrectAdjustment {
            measurement: s.parse("measurement", "a medição")?,
            measurement_version: s.parse("measurement_version", "a versão da medição")?,
            expected_difference: s.parse("expected_difference", "a diferença conferida")?,
            document: s.document("document", "o documento que comprova a correção")?,
        },
        _ => return Err("Escolha uma operação disponível.".into()),
    })
}

async fn native(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let s = match submission(auth, headers, data) {
        Ok(s) => s,
        Err(e) => return *e,
    };
    let (Ok(contract), Ok(work)) = (
        s.parse::<EntityId>("contract", "o contrato"),
        s.parse::<EntityId>("work", "a obra"),
    ) else {
        return bad_input();
    };
    let service = s.auth.service();
    let refused = match change(&s) {
        Ok(change) => {
            let command = CorrectionCommand {
                context: s.context.clone(),
                contract,
                work,
                operation_key: s.owned("operation_key"),
                reason: s.owned("reason"),
                change,
            };
            match service.correction_execute(&s.token, command).await {
                Ok(_) => return Redirect::to(&link(contract, work)).into_response(),
                Err(e) => match refusal(e) {
                    Ok(r) => r,
                    Err(r) => return *r,
                },
            }
        }
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    match service
        .correction_page(&s.token, Some(&s.context), Some((contract, work)))
        .await
    {
        Ok(data) => html_page(render(&data, &s.fields, Some(&message), &new_key), status),
        Err(e) => application_failure(e),
    }
}
