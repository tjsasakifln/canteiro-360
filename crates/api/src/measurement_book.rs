//! Respostas de caderno e download vinculadas à sessão e à revisão pedida.
use crate::{
    auth::{AuthHttp, application_failure, private_headers},
    organizations::private_json,
    projects::{authenticated, bad_input, field, form_context, form_headers, html_page},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_application::auth::AuthErrorKind;
use canteiro_contracts::{measurement_book::*, measurement_review::ReviewTarget};
use canteiro_domain::{EntityId, EntityVersion};
use canteiro_web::measurement_book::{ACTION, DOWNLOAD, PAGE, page as render, revision_url};
use serde::Deserialize;
use std::collections::BTreeMap;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(form))
        .route(DOWNLOAD, get(download))
        .route("/api/measurement-book", get(view))
        .route("/api/measurement-book/request", post(request))
        .route("/api/measurement-book/file", get(download))
        .layer(DefaultBodyLimit::max(8192))
}

#[derive(Deserialize)]
struct Selection {
    obra: Option<EntityId>,
    contrato: Option<EntityId>,
    medicao: Option<EntityId>,
    versao: Option<EntityVersion>,
}

impl Selection {
    fn revision(&self) -> Result<Option<BookRevision>, ()> {
        match (self.obra, self.contrato, self.medicao, self.versao) {
            (None, None, None, None) => Ok(None),
            (Some(work), Some(contract), Some(measurement), Some(version)) => {
                Ok(Some(BookRevision {
                    target: ReviewTarget {
                        work,
                        contract,
                        measurement,
                    },
                    version,
                }))
            }
            _ => Err(()),
        }
    }
}

#[derive(Deserialize)]
struct FileQuery {
    obra: EntityId,
    contrato: EntityId,
    medicao: EntityId,
    versao: EntityVersion,
    pedido: EntityId,
    formato: BookFormat,
}

fn keys(data: &BookPage) -> Vec<String> {
    (0..data.jobs.len() + 1)
        .map(|_| uuid::Uuid::new_v4().to_string())
        .collect()
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(selection)) = query else {
        return bad_input();
    };
    let Ok(revision) = selection.revision() else {
        return bad_input();
    };
    match auth
        .service()
        .measurement_book_context(&token, revision)
        .await
    {
        Ok(data) => html_page(render(&data, None, &keys(&data)), StatusCode::OK),
        Err(e) => application_failure(e),
    }
}

async fn view(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(selection)) = query else {
        return bad_input();
    };
    let Ok(revision) = selection.revision() else {
        return bad_input();
    };
    match auth
        .service()
        .measurement_book_context(&token, revision)
        .await
    {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

async fn request(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<BookRequest>, JsonRejection>,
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
        .measurement_book_request(&token, command)
        .await
    {
        Ok(receipt) => private_json(receipt),
        Err(e) => application_failure(e),
    }
}

fn native(raw: &BTreeMap<String, String>) -> Result<BookRequest, ()> {
    let rev = BookRevision {
        target: ReviewTarget {
            work: field(raw, "obra").parse().map_err(|_| ())?,
            contract: field(raw, "contrato").parse().map_err(|_| ())?,
            measurement: field(raw, "medicao").parse().map_err(|_| ())?,
        },
        version: field(raw, "versao").parse().map_err(|_| ())?,
    };
    let retry = field(raw, "retry_of");
    Ok(BookRequest {
        context: form_context(raw).map_err(|_| ())?,
        revision: rev,
        retry_of: if retry.is_empty() {
            None
        } else {
            Some(retry.parse().map_err(|_| ())?)
        },
        operation_key: field(raw, "operation_key").to_owned(),
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Form<BTreeMap<String, String>>, FormRejection>,
) -> Response {
    let Ok(Form(raw)) = body else {
        return bad_input();
    };
    let headers = match form_headers(headers, &raw) {
        Ok(h) => h,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(command) = native(&raw) else {
        return bad_input();
    };
    let revision = command.revision;
    match auth
        .service()
        .measurement_book_request(&token, command)
        .await
    {
        Ok(_) => {
            let mut response = Redirect::to(&revision_url(revision)).into_response();
            private_headers(&mut response);
            response
        }
        Err(error)
            if matches!(
                error.kind(),
                AuthErrorKind::Conflict | AuthErrorKind::InvalidInput
            ) =>
        {
            match auth
                .service()
                .measurement_book_context(&token, Some(revision))
                .await
            {
                Ok(data) => html_page(
                    render(&data, Some(error.message()), &keys(&data)),
                    StatusCode::CONFLICT,
                ),
                Err(e) => application_failure(e),
            }
        }
        Err(error) => application_failure(error),
    }
}

async fn download(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<FileQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    let rev = BookRevision {
        target: ReviewTarget {
            work: query.obra,
            contract: query.contrato,
            measurement: query.medicao,
        },
        version: query.versao,
    };
    match auth
        .service()
        .measurement_book_download(&token, rev, query.pedido, query.formato)
        .await
    {
        Ok(bytes) => {
            let mut response = bytes.into_response();
            let name = format!(
                "attachment; filename=\"caderno-medicao-v{}.{}\"",
                rev.version,
                query.formato.key()
            );
            let Ok(name) = HeaderValue::from_str(&name) else {
                return bad_input();
            };
            response
                .headers_mut()
                .insert(header::CONTENT_DISPOSITION, name);
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(query.formato.content_type()),
            );
            private_headers(&mut response);
            response
        }
        Err(error) => application_failure(error),
    }
}
