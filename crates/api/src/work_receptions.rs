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
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_contracts::work_receptions::*;
use canteiro_domain::{
    EntityId,
    work_reception::{
        DeliveryDocumentInput, DeliveryDocumentKind, PendingItem, Representative, Warranty,
    },
};
use canteiro_web::work_receptions::{
    ACTION, DOSSIER, PAGE, PEOPLE, ROWS, TERM, dossier, link, page as render, term,
};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route(DOSSIER, get(export))
        .route(TERM, get(draft))
        .route("/api/work-receptions", get(view))
        .route("/api/work-receptions/command", post(command))
        .layer(DefaultBodyLimit::max(80_000))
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
) -> Result<ReceptionPage, Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let Ok(Query(query)) = query else {
        return Err(Box::new(bad_input()));
    };
    let selected = query
        .registro
        .map(|v| pair(&v, "a obra"))
        .transpose()
        .map_err(|_| Box::new(bad_input()))?;
    auth.service()
        .reception_page(&token, None, selected)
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

fn download(html: String, name: &'static str) -> Response {
    let mut response = html_page(html, StatusCode::OK);
    response
        .headers_mut()
        .insert(header::CONTENT_DISPOSITION, HeaderValue::from_static(name));
    response
}
async fn export(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    match load(auth, &headers, query).await {
        Ok(data) => match &data.detail {
            Some(d) => download(
                dossier(&data.organization, d),
                "attachment; filename=dossie-da-entrega.html",
            ),
            None => bad_input(),
        },
        Err(e) => *e,
    }
}
async fn draft(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    match load(auth, &headers, query).await {
        Ok(data) => match data
            .detail
            .as_ref()
            .and_then(|d| term(&data.organization, d))
        {
            Some(html) => download(html, "attachment; filename=minuta-termo-provisorio.html"),
            None => bad_input(),
        },
        Err(e) => *e,
    }
}
async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<ReceptionCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().reception_execute(&token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn trimmed(s: &Submission, name: &str) -> String {
    s.text(name).trim().to_owned()
}

fn people(s: &Submission) -> Vec<Representative> {
    (0..PEOPLE)
        .map(|i| Representative {
            name: trimmed(s, &format!("person_name_{i}")),
            role: trimmed(s, &format!("person_role_{i}")),
        })
        .filter(|p| !(p.name.is_empty() && p.role.is_empty()))
        .collect()
}

fn documents(s: &Submission) -> Result<Vec<(DeliveryDocumentKind, DeliveryDocumentInput)>, String> {
    DeliveryDocumentKind::ALL
        .into_iter()
        .map(|kind| {
            let key = kind.key();
            let (reason, decided_by) = (
                trimmed(s, &format!("reason_{key}")),
                trimmed(s, &format!("decided_{key}")),
            );
            let file = s.optional_document(&format!("file_{key}"), "o documento da entrega")?;
            let blank = reason.is_empty() && decided_by.is_empty();
            match (file, blank) {
                (Some(document), true) => Ok((kind, DeliveryDocumentInput::Attached { document })),
                (None, false) => Ok((
                    kind,
                    DeliveryDocumentInput::NotApplicable { reason, decided_by },
                )),
                _ => Err(format!(
                    "{}: anexe o PDF ou informe o fundamento e quem decidiu que não se aplica.",
                    kind.label()
                )),
            }
        })
        .collect()
}

fn warranties(s: &Submission) -> Result<Vec<Warranty>, String> {
    let mut out = Vec::new();
    for i in 0..ROWS {
        let name = |part: &str| format!("w_{part}_{i}");
        if ["component", "responsible", "basis", "from", "to"]
            .iter()
            .all(|p| s.text(&name(p)).trim().is_empty())
        {
            continue;
        }
        out.push(Warranty {
            component: trimmed(s, &name("component")),
            responsible: trimmed(s, &name("responsible")),
            basis: trimmed(s, &name("basis")),
            starts_on: s.parse(&name("from"), "o início da garantia")?,
            ends_on: s.parse(&name("to"), "o fim da garantia")?,
        });
    }
    Ok(out)
}

fn pending(s: &Submission) -> Result<Vec<PendingItem>, String> {
    let mut out = Vec::new();
    for i in 0..ROWS {
        let name = |part: &str| format!("p_{part}_{i}");
        if ["text", "responsible", "due"]
            .iter()
            .all(|p| s.text(&name(p)).trim().is_empty())
        {
            continue;
        }
        out.push(PendingItem {
            description: trimmed(s, &name("text")),
            responsible: trimmed(s, &name("responsible")),
            due_on: s.parse(&name("due"), "o prazo da pendência")?,
        });
    }
    Ok(out)
}

fn change(s: &Submission) -> Result<ReceptionChange, String> {
    let on = || s.parse("on", "a data");
    Ok(match s.text("action") {
        "close" => ReceptionChange::Close {
            completed_on: s.parse("completed_on", "a data da conclusão")?,
        },
        "provisional" => ReceptionChange::Provisional {
            completion: serde_json::from_str(s.text("completion"))
                .map_err(|_| "Atualize a página e confira a conclusão da obra.")?,
            on: on()?,
            document: s.document("document", "o termo assinado")?,
            signed: s.yes("signed"),
            representatives: people(s),
        },
        "cancel" => ReceptionChange::CancelProvisional,
        "release" => ReceptionChange::Release {
            finalization: s.parse("finalization", "a medição final")?,
        },
        "definitive" => ReceptionChange::Definitive {
            on: on()?,
            document: s.document("document", "o termo assinado")?,
            signed: s.yes("signed"),
            representatives: people(s),
            documents: documents(s)?,
            warranties: warranties(s)?,
            pending: pending(s)?,
            observations: s.owned("observations"),
        },
        "pending_done" => ReceptionChange::PendingDone {
            item: s.parse("item", "a pendência")?,
            on: on()?,
        },
        "call_open" => ReceptionChange::CallOpen {
            on: on()?,
            due_on: s.parse("due_on", "o prazo")?,
            responsible: s.owned("responsible"),
        },
        "call_done" => ReceptionChange::CallDone {
            call: s.parse("call", "o chamado")?,
            on: on()?,
        },
        _ => return Err("Escolha uma operação disponível.".into()),
    })
}

fn read(s: &Submission, contract: EntityId, work: EntityId) -> Result<ReceptionCommand, String> {
    Ok(ReceptionCommand {
        context: s.context.clone(),
        contract,
        work,
        expected_version: s.parse("expected_version", "a versão da entrega")?,
        operation_key: s.owned("operation_key"),
        reason: s.owned("reason"),
        change: change(s)?,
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
    let refused = match read(&s, contract, work) {
        Ok(command) => match service.reception_execute(&s.token, command).await {
            Ok(_) => return Redirect::to(&link(contract, work)).into_response(),
            Err(e) => match refusal(e) {
                Ok(r) => r,
                Err(r) => return *r,
            },
        },
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    match service
        .reception_page(&s.token, Some(&s.context), Some((contract, work)))
        .await
    {
        Ok(data) => html_page(render(&data, &s.fields, Some(&message), &new_key), status),
        Err(e) => application_failure(e),
    }
}
