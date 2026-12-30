use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, html_page},
    record_form::{Fields, Refusal, Submission, new_key, refusal, submission},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit,
        rejection::{FormRejection, JsonRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_contracts::authorized_requests::*;
use canteiro_web::authorized_requests::{ACTION, PAGE, page as render};

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route("/api/authorized-requests", get(view))
        .route("/api/authorized-requests/decision", post(command))
        .layer(DefaultBodyLimit::max(20_000))
}

async fn load(
    auth: Option<Extension<AuthHttp>>,
    headers: &HeaderMap,
) -> Result<RequestPage, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    auth.service()
        .request_page(&token, None)
        .await
        .map_err(|e| Box::new(application_failure(e)))
}
async fn page(auth: Option<Extension<AuthHttp>>, headers: HeaderMap) -> Response {
    match load(auth, &headers).await {
        Ok(data) => html_page(
            render(&data, &Fields::new(), None, &new_key),
            StatusCode::OK,
        ),
        Err(e) => *e,
    }
}
async fn view(auth: Option<Extension<AuthHttp>>, headers: HeaderMap) -> Response {
    match load(auth, &headers).await {
        Ok(data) => private_json(data),
        Err(e) => *e,
    }
}
async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<DecisionCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().request_decide(&token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn read(s: &Submission) -> Result<DecisionCommand, String> {
    let decision = match s.text("action") {
        "withdraw" => RequestDecision::Withdraw,
        "decide" => {
            let (grant, grant_version) = s.pair("grant", "o vínculo de aprovação")?;
            RequestDecision::Decide {
                grant,
                grant_version,
                approve: match s.text("approve") {
                    "yes" => true,
                    "no" => false,
                    _ => return Err("Escolha aprovar ou rejeitar o pedido inteiro.".into()),
                },
            }
        }
        _ => return Err("Escolha uma operação disponível.".into()),
    };
    Ok(DecisionCommand {
        context: s.context.clone(),
        request: s.parse("request", "o pedido")?,
        operation_key: s.owned("operation_key"),
        reason: s.owned("reason"),
        decision,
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
    let service = s.auth.service();
    let refused = match read(&s) {
        Ok(command) => match service.request_decide(&s.token, command).await {
            Ok(_) => return Redirect::to(PAGE).into_response(),
            Err(e) => match refusal(e) {
                Ok(r) => r,
                Err(r) => return *r,
            },
        },
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    match service.request_page(&s.token, Some(&s.context)).await {
        Ok(data) => html_page(render(&data, &s.fields, Some(&message), &new_key), status),
        Err(e) => application_failure(e),
    }
}
