//! #60. Rotas da implantação assistida: página, formulário, envio de arquivo,
//! exportação de controle e interface JSON. Tudo é conferido no servidor.
use crate::{
    auth::{AuthHttp, application_failure, private_headers},
    organizations::private_json,
    projects::{authenticated, bad_input, field, form_context, form_headers, html_page},
    record_form::{Fields, Refusal, Submission, new_key, refusal, submission},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Multipart, Query,
        multipart::MultipartRejection,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_contracts::implantation::*;
use canteiro_domain::{EntityId, implantation::MAX_BYTES};
use canteiro_web::implantation::{ACTION, EXPORT, PAGE, UPLOAD, link, page as render};
use serde::Deserialize;
use std::collections::BTreeMap;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(EXPORT, get(export))
        .route(
            ACTION,
            post(native).layer(DefaultBodyLimit::max(MAX_BYTES * 3 + 16_384)),
        )
        .route(
            UPLOAD,
            post(upload).layer(DefaultBodyLimit::max(MAX_BYTES + 16_384)),
        )
        .route("/api/implantations", get(view))
        .route(
            "/api/implantations/command",
            post(command).layer(DefaultBodyLimit::max(MAX_BYTES * 2 + 16_384)),
        )
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    obra_contrato: Option<String>,
    contrato: Option<EntityId>,
    obra: Option<EntityId>,
    lote: Option<EntityId>,
}

impl Selection {
    fn scope(&self) -> Result<Option<ImplantationScope>, ()> {
        if let Some(pair) = self.obra_contrato.as_deref().filter(|v| !v.is_empty()) {
            let (c, w) = pair.split_once(':').ok_or(())?;
            return Ok(Some(ImplantationScope {
                contract: c.parse().map_err(|_| ())?,
                work: w.parse().map_err(|_| ())?,
            }));
        }
        match (self.contrato, self.obra) {
            (Some(contract), Some(work)) => Ok(Some(ImplantationScope { contract, work })),
            (None, None) => Ok(None),
            _ => Err(()),
        }
    }
}

async fn load(
    auth: Option<Extension<AuthHttp>>,
    headers: &HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Result<ImplantationPage, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let Ok(Query(query)) = query else {
        return Err(Box::new(bad_input()));
    };
    let Ok(scope) = query.scope() else {
        return Err(Box::new(bad_input()));
    };
    auth.service()
        .implantation_page(&token, None, scope, query.lote)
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

async fn export(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    let (Ok(Some(scope)), Some(batch)) = (query.scope(), query.lote) else {
        return bad_input();
    };
    match auth
        .service()
        .implantation_export(&token, scope, batch)
        .await
    {
        Ok(csv) => {
            let mut response = csv.into_response();
            private_headers(&mut response);
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            );
            response.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=implantacao-controle.csv"),
            );
            response
        }
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<ImplantationCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().implantation_execute(&token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn scope_of(fields: &Fields) -> Option<ImplantationScope> {
    Some(ImplantationScope {
        contract: field(fields, "contract").parse().ok()?,
        work: field(fields, "work").parse().ok()?,
    })
}

fn read(s: &Submission, scope: ImplantationScope) -> Result<ImplantationCommand, String> {
    let batch = || s.parse::<EntityId>("batch", "o lote");
    let change = match s.text("action") {
        "load" => ImplantationChange::Load {
            content: s.text("content").replace("\r\n", "\n"),
        },
        "simulate" => ImplantationChange::Simulate { batch: batch()? },
        "approve_difference" => ImplantationChange::ApproveDifference {
            batch: batch()?,
            line: s.parse("line", "a linha com diferença")?,
        },
        "accept" => ImplantationChange::Accept { batch: batch()? },
        "revert" => ImplantationChange::Revert { batch: batch()? },
        "discard" => ImplantationChange::Discard { batch: batch()? },
        _ => return Err("Escolha uma etapa disponível.".into()),
    };
    Ok(ImplantationCommand {
        context: s.context.clone(),
        scope,
        operation_key: s.owned("operation_key"),
        expected_version: s.parse("expected_version", "a versão do lote")?,
        reason: s.owned("reason"),
        change,
    })
}

/// Executa e volta à página; numa recusa, mantém o preenchimento.
async fn finish(
    s: Submission,
    scope: ImplantationScope,
    command: Result<ImplantationCommand, String>,
) -> Response {
    let service = s.auth.service();
    let refused = match command {
        Ok(command) => match service.implantation_execute(&s.token, command).await {
            Ok(receipt) => return Redirect::to(&link(scope, Some(receipt.batch))).into_response(),
            Err(e) => match refusal(e) {
                Ok(r) => r,
                Err(r) => return *r,
            },
        },
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    let batch = s.fields.get("batch").and_then(|b| b.parse().ok());
    match service
        .implantation_page(&s.token, Some(&s.context), Some(scope), batch)
        .await
    {
        Ok(data) => html_page(render(&data, &s.fields, Some(&message), &new_key), status),
        Err(e) => application_failure(e),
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
    let Some(scope) = scope_of(&s.fields) else {
        return bad_input();
    };
    let command = read(&s, scope);
    finish(s, scope, command).await
}

/// Envio do arquivo. Os campos curtos vêm antes do arquivo, que é o último.
async fn upload(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Multipart, MultipartRejection>,
) -> Response {
    let Ok(mut multipart) = input else {
        return bad_input();
    };
    let allowed = [
        "organization_id",
        "context_version",
        "csrf",
        "operation_key",
        "contract",
        "work",
        "reason",
    ];
    let mut data = BTreeMap::new();
    let file = loop {
        let Ok(Some(mut part)) = multipart.next_field().await else {
            return bad_input();
        };
        let Some(name) = part.name().map(str::to_owned) else {
            return bad_input();
        };
        if name == "arquivo" {
            if data.len() != allowed.len() {
                return bad_input();
            }
            break part;
        }
        if !allowed.contains(&name.as_str())
            || data.contains_key(&name)
            || part.file_name().is_some()
        {
            return bad_input();
        }
        let mut bytes = Vec::new();
        loop {
            match part.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() <= 1_024 => {
                    bytes.extend_from_slice(&chunk)
                }
                Ok(None) => break,
                _ => return bad_input(),
            }
        }
        let Ok(value) = String::from_utf8(bytes) else {
            return bad_input();
        };
        data.insert(name, value);
    };
    let headers = match form_headers(headers, &data) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(context) = form_context(&data) else {
        return bad_input();
    };
    let Some(scope) = scope_of(&data) else {
        return bad_input();
    };
    let bytes = match file.bytes().await {
        Ok(v) if v.len() <= MAX_BYTES => v,
        _ => {
            let mut response = StatusCode::PAYLOAD_TOO_LARGE.into_response();
            private_headers(&mut response);
            return response;
        }
    };
    if !matches!(multipart.next_field().await, Ok(None)) {
        return bad_input();
    }
    let s = Submission {
        auth,
        token,
        context,
        fields: data,
    };
    // Texto que não é UTF-8 chega ao domínio como está e recebe a recusa própria.
    let content = match String::from_utf8(bytes.to_vec()) {
        Ok(text) => Ok(text),
        Err(_) => Err("O arquivo precisa estar em texto UTF-8. Salve a planilha como CSV UTF-8 e envie de novo.".to_owned()),
    };
    let command = content.map(|content| ImplantationCommand {
        context: s.context.clone(),
        scope,
        operation_key: s.owned("operation_key"),
        expected_version: 0,
        reason: s.owned("reason"),
        change: ImplantationChange::Load { content },
    });
    finish(s, scope, command).await
}
