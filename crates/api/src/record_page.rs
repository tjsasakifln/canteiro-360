//! Rotas comuns de uma página de registro: consulta, JSON e formulário nativo.
use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, html_page},
    record_form::{Fields, Refusal, Submission, refusal, submission},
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
use canteiro_application::auth::{AuthError, AuthService};
use canteiro_contracts::reliability::ReliabilityScope;
use serde::{Serialize, de::DeserializeOwned};
use std::future::Future;

pub(crate) trait RecordPage: Send + 'static {
    type Selection: DeserializeOwned + Default + Clone + Send + Sync;
    type Command: DeserializeOwned + Send;
    type Receipt: Serialize + Send;
    type Page: Serialize + Send;
    const PAGE: &'static str;
    const ACTION: &'static str;
    const API: &'static str;
    const COMMAND: &'static str;
    const LIMIT: usize;

    fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> impl Future<Output = Result<Self::Page, AuthError>> + Send;
    fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> impl Future<Output = Result<Self::Receipt, AuthError>> + Send;
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String;
    /// Registro ao qual o formulário pertence. Nulo recusa o envio.
    fn selection(s: &Submission) -> Option<Self::Selection>;
    fn read(s: &Submission) -> Result<Self::Command, String>;
    fn next(selection: &Self::Selection, receipt: &Self::Receipt) -> String;
}

pub(crate) fn routes<P: RecordPage, S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(P::PAGE, get(page::<P>))
        .route(P::ACTION, post(native::<P>))
        .route(P::API, get(view::<P>))
        .route(P::COMMAND, post(command::<P>))
        .layer(DefaultBodyLimit::max(P::LIMIT))
}

async fn load<P: RecordPage>(
    auth: Option<Extension<AuthHttp>>,
    headers: &HeaderMap,
    query: Result<Query<P::Selection>, QueryRejection>,
) -> Result<P::Page, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let Ok(Query(selection)) = query else {
        return Err(Box::new(bad_input()));
    };
    P::load(auth.service(), &token, None, selection)
        .await
        .map_err(|e| Box::new(application_failure(e)))
}

async fn page<P: RecordPage>(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<P::Selection>, QueryRejection>,
) -> Response {
    match load::<P>(auth, &headers, query).await {
        Ok(data) => html_page(P::render(&data, &Fields::new(), None), StatusCode::OK),
        Err(e) => *e,
    }
}

async fn view<P: RecordPage>(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<P::Selection>, QueryRejection>,
) -> Response {
    match load::<P>(auth, &headers, query).await {
        Ok(data) => private_json(data),
        Err(e) => *e,
    }
}

async fn command<P: RecordPage>(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<P::Command>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match P::execute(auth.service(), &token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

async fn native<P: RecordPage>(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let s = match submission(auth, headers, data) {
        Ok(s) => s,
        Err(e) => return *e,
    };
    let Some(selection) = P::selection(&s) else {
        return bad_input();
    };
    let refused = match P::read(&s) {
        Ok(command) => match P::execute(s.auth.service(), &s.token, command).await {
            Ok(receipt) => {
                return Redirect::to(&P::next(&selection, &receipt)).into_response();
            }
            Err(e) => match refusal(e) {
                Ok(r) => r,
                Err(r) => return *r,
            },
        },
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    match P::load(s.auth.service(), &s.token, Some(&s.context), selection).await {
        Ok(data) => html_page(P::render(&data, &s.fields, Some(&message)), status),
        Err(e) => application_failure(e),
    }
}
