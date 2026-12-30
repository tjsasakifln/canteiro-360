use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, html_page},
    record_form::{Fields, Refusal, Submission, new_key, refusal, submission},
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
use canteiro_contracts::formal_amendments::*;
use canteiro_domain::EntityId;
use canteiro_web::formal_amendments::{ACTION, PAGE, link, page as render};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route("/api/formal-amendments", get(view))
        .route("/api/formal-amendments/preview", post(preview))
        .route("/api/formal-amendments/command", post(command))
        .layer(DefaultBodyLimit::max(40_000))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    contrato: Option<EntityId>,
}

async fn load(
    auth: Option<Extension<AuthHttp>>,
    headers: &HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Result<FormalAmendmentPage, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let Ok(Query(query)) = query else {
        return Err(Box::new(bad_input()));
    };
    auth.service()
        .formal_amendment_page(&token, None, query.contrato)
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
            render(&data, None, &Fields::new(), None, &new_key),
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
async fn preview(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<FormalizeRequest>, JsonRejection>,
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
        .formal_amendment_preview(&token, &request)
        .await
    {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}
async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<FormalizeCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth
        .service()
        .formal_amendment_execute(&token, command)
        .await
    {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn request(s: &Submission, contract: EntityId) -> Result<FormalizeRequest, String> {
    let (proposal, proposal_version) = s.pair("proposal", "a proposta liberada")?;
    Ok(FormalizeRequest {
        context: s.context.clone(),
        contract,
        contract_version: s.parse("contract_version", "a versão do contrato")?,
        proposal,
        proposal_version,
        effective_on: s.parse("effective_on", "a data do aditivo")?,
        document: s.document("document", "o PDF do aditivo assinado")?,
        stage_acceptance: s.owned("acceptance"),
        reason: s.owned("reason"),
    })
}

enum Step {
    Applied,
    Preview(Box<FormalizePreview>),
}

async fn act(s: &Submission, contract: EntityId) -> Result<Step, Result<Refusal, Box<Response>>> {
    let request = request(s, contract).map_err(|e| Ok(e.into()))?;
    let service = s.auth.service();
    match s.text("action") {
        "preview" => service
            .formal_amendment_preview(&s.token, &request)
            .await
            .map(|p| Step::Preview(Box::new(p)))
            .map_err(refusal),
        "apply" => service
            .formal_amendment_execute(
                &s.token,
                FormalizeCommand {
                    request,
                    operation_key: s.owned("operation_key"),
                    confirmation: s.owned("confirmation"),
                },
            )
            .await
            .map(|_| Step::Applied)
            .map_err(refusal),
        _ => Err(Err(Box::new(bad_input()))),
    }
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
    let Ok(contract) = s.parse::<EntityId>("contract", "o contrato") else {
        return bad_input();
    };
    let (step, notice, status) = match act(&s, contract).await {
        Ok(Step::Applied) => return Redirect::to(&link(contract)).into_response(),
        Ok(Step::Preview(p)) => (Some(p), None, StatusCode::OK),
        Err(Ok(Refusal(message, status))) => (None, Some(message), status),
        Err(Err(response)) => return *response,
    };
    match s
        .auth
        .service()
        .formal_amendment_page(&s.token, Some(&s.context), Some(contract))
        .await
    {
        Ok(data) => {
            // Uma recusa na confirmação devolve o preenchimento da conferência.
            let mut fields = s.fields.clone();
            fields.insert("action".into(), "preview".into());
            html_page(
                render(&data, step.as_deref(), &fields, notice.as_deref(), &new_key),
                status,
            )
        }
        Err(e) => application_failure(e),
    }
}
