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
use canteiro_contracts::contract_closure::*;
use canteiro_domain::{
    EntityId,
    contract_closure::{ClosureKind, TerminationForm},
};
use canteiro_web::contract_closure::{ACTION, PAGE, link, page as render};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route("/api/contract-closures", get(view))
        .route("/api/contract-closures/command", post(command))
        .layer(DefaultBodyLimit::max(20_000))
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
) -> Result<ClosurePage, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let Ok(Query(query)) = query else {
        return Err(Box::new(bad_input()));
    };
    auth.service()
        .closure_page(&token, None, query.contrato)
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
    body: Result<Json<ClosureCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().closure_execute(&token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn read(s: &Submission, contract: EntityId) -> Result<ClosureCommand, String> {
    let form = s.text("form");
    Ok(ClosureCommand {
        context: s.context.clone(),
        contract,
        expected_version: s.parse("expected_version", "a versão do contrato")?,
        operation_key: s.owned("operation_key"),
        kind: ClosureKind::parse(s.text("action")).ok_or("Escolha uma operação disponível.")?,
        form: if form.is_empty() {
            None
        } else {
            Some(TerminationForm::parse(form).ok_or("Selecione a forma da rescisão.")?)
        },
        effective_on: s.parse("effective_on", "a data do ato")?,
        document: s.optional_document("document", "o documento assinado")?,
        reason: s.owned("reason"),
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
    let Ok(contract) = s.parse::<EntityId>("contract", "o contrato") else {
        return bad_input();
    };
    let service = s.auth.service();
    let refused = match read(&s, contract) {
        Ok(command) => match service.closure_execute(&s.token, command).await {
            Ok(_) => return Redirect::to(&link(contract)).into_response(),
            Err(e) => match refusal(e) {
                Ok(r) => r,
                Err(r) => return *r,
            },
        },
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    match service
        .closure_page(&s.token, Some(&s.context), Some(contract))
        .await
    {
        Ok(data) => html_page(render(&data, &s.fields, Some(&message), &new_key), status),
        Err(e) => application_failure(e),
    }
}
