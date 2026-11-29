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
use canteiro_contracts::measurement_review::{ReviewChange, ReviewCommand, ReviewTarget};
use canteiro_domain::{
    EntityId, EntityVersion,
    measurement_review::{
        CommissionAssignment, CommissionRole, Decision, EvidenceDocument, ReviewPhotoRef,
    },
};
use canteiro_web::measurement_review::{ACTION, PAGE, PAGE_ITEMS, link, page as render};
use serde::Deserialize;
use std::{collections::BTreeMap, str::FromStr};

type Fields = BTreeMap<String, String>;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(form))
        .route("/api/measurement-review", get(view))
        .route("/api/measurement-review/command", post(command))
        .layer(DefaultBodyLimit::max(128 * 1024))
}

#[derive(Default, Deserialize)]
struct Selection {
    obra: Option<EntityId>,
    contrato: Option<EntityId>,
    medicao: Option<EntityId>,
    versao: Option<EntityVersion>,
    itens: Option<usize>,
}

impl Selection {
    fn target(&self) -> Result<Option<ReviewTarget>, ()> {
        match (self.obra, self.contrato, self.medicao, self.versao) {
            (None, None, None, None) => Ok(None),
            (Some(work), Some(contract), Some(measurement), _) => Ok(Some(ReviewTarget {
                work,
                contract,
                measurement,
            })),
            _ => Err(()),
        }
    }
}

fn keys() -> Vec<String> {
    (0..PAGE_ITEMS + 12)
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
    let Ok(Query(q)) = query else {
        return bad_input();
    };
    let Ok(target) = q.target() else {
        return bad_input();
    };
    match auth
        .service()
        .measurement_review_context(&token, None, target, q.versao)
        .await
    {
        Ok(page) => html_page(
            render(&page, &Fields::new(), None, q.itens.unwrap_or(1), &keys()),
            StatusCode::OK,
        ),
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
    let Ok(Query(q)) = query else {
        return bad_input();
    };
    let Ok(target) = q.target() else {
        return bad_input();
    };
    match auth
        .service()
        .measurement_review_context(&token, None, target, q.versao)
        .await
    {
        Ok(page) => private_json(page),
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<ReviewCommand>, JsonRejection>,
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
        .measurement_review_execute(&token, command)
        .await
    {
        Ok(receipt) => private_json(receipt),
        Err(e) => application_failure(e),
    }
}

fn parse<T: FromStr>(text: &str, label: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("Confira {label}."))
}
fn optional<T: FromStr>(text: &str, label: &str) -> Result<Option<T>, String> {
    if text.is_empty() {
        Ok(None)
    } else {
        parse(text, label).map(Some)
    }
}

fn reference(value: &str) -> Result<EvidenceDocument, String> {
    let (id, version) = value
        .split_once(':')
        .ok_or_else(|| "Selecione a versão do documento.".to_owned())?;
    Ok(EvidenceDocument {
        id: parse(id, "o documento")?,
        version: parse(version, "a versão do documento")?,
    })
}

fn assignment(f: &Fields, role: CommissionRole) -> Result<CommissionAssignment, String> {
    let value = |part: &str| field(f, &format!("{}_{part}", role.key()));
    let (id, ver) = value("responsibility")
        .split_once(':')
        .ok_or_else(|| format!("Selecione a responsabilidade da função {}.", role.label()))?;
    Ok(CommissionAssignment {
        role,
        account: optional(value("account"), "a conta designada")?,
        responsibility: parse(id, "a responsabilidade da função")?,
        responsibility_version: parse(ver, "a versão da responsabilidade")?,
        appointment: reference(value("appointment"))?,
        starts_on: parse(value("starts_on"), "o início da atuação")?,
        ends_on: parse(value("ends_on"), "o fim da atuação")?,
        function: value("function").to_owned(),
    })
}

fn form_change(f: &Fields) -> Result<ReviewChange, String> {
    let reason = || field(f, "reason").to_owned();
    let group = || field(f, "group").to_owned();
    Ok(match field(f, "action") {
        "commission" => {
            let include_consultant = field(f, "include_consultant") == "yes";
            let execution = if field(f, "direct_execution") == "yes" {
                CommissionRole::DirectExecution
            } else {
                CommissionRole::Contractor
            };
            let mut members = vec![
                assignment(f, CommissionRole::Oversight)?,
                assignment(f, execution)?,
            ];
            if include_consultant {
                members.push(assignment(f, CommissionRole::Consultant)?);
            }
            ReviewChange::SetCommission {
                include_consultant,
                members,
                reason: reason(),
            }
        }
        "evaluate" => {
            let decision = match field(f, "decision") {
                "approve" => Decision::Approved,
                "reject" => Decision::Rejected,
                "pending" => Decision::Pending,
                _ => return Err("Escolha aprovar, reprovar ou manter pendente.".into()),
            };
            ReviewChange::Evaluate {
                item: field(f, "item").to_owned(),
                decision,
                note: field(f, "note").to_owned(),
            }
        }
        "attach_photo" => {
            let mut v = field(f, "photo").splitn(3, ':');
            let error = || "Escolha uma foto vinculada a uma revisão confirmada.".to_owned();
            ReviewChange::AttachPhoto {
                photo: ReviewPhotoRef {
                    diary: parse(v.next().ok_or_else(error)?, "o diário da foto")?,
                    diary_version: parse(v.next().ok_or_else(error)?, "a revisão do diário")?,
                    document: reference(v.next().ok_or_else(error)?)?,
                },
            }
        }
        "propose_exception" => ReviewChange::ProposeException {
            group: group(),
            document: reference(field(f, "document"))?,
            reason: reason(),
        },
        "approve_exception" => ReviewChange::ApproveException {
            group: group(),
            reason: reason(),
        },
        "return" => ReviewChange::Return { reason: reason() },
        "validate" => ReviewChange::Validate { note: reason() },
        _ => return Err("Escolha uma ação de conferência válida.".into()),
    })
}

fn native_command(
    f: &Fields,
    target: ReviewTarget,
    version: EntityVersion,
) -> Result<ReviewCommand, String> {
    Ok(ReviewCommand {
        context: form_context(f)?,
        target,
        measurement_version: version,
        expected_commission: optional(field(f, "expected_commission"), "a versão da comissão")?,
        expected_review: optional(field(f, "expected_review"), "a versão da conferência")?,
        operation_key: field(f, "operation_key").to_owned(),
        change: form_change(f)?,
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(raw)) = data else {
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
    let selection: Result<(ReviewTarget, EntityVersion), String> = (|| {
        Ok((
            ReviewTarget {
                work: parse(field(&raw, "work"), "a obra")?,
                contract: parse(field(&raw, "contract"), "o contrato")?,
                measurement: parse(field(&raw, "measurement"), "a medição")?,
            },
            parse(field(&raw, "measurement_version"), "a revisão da medição")?,
        ))
    })();
    let Ok((target, version)) = selection else {
        return bad_input();
    };
    let Ok(expected) = form_context(&raw) else {
        return bad_input();
    };
    let p = field(&raw, "item_page").parse::<usize>().unwrap_or(1);
    let (message, status) = match native_command(&raw, target, version) {
        Ok(command) => match auth
            .service()
            .measurement_review_execute(&token, command)
            .await
        {
            Ok(_) => return Redirect::to(&link(target, Some(version), p)).into_response(),
            Err(e) => match e.kind() {
                AuthErrorKind::InvalidInput => {
                    (e.message().to_owned(), StatusCode::UNPROCESSABLE_ENTITY)
                }
                AuthErrorKind::Conflict => (e.message().to_owned(), StatusCode::CONFLICT),
                _ => return application_failure(e),
            },
        },
        Err(e) => (e, StatusCode::UNPROCESSABLE_ENTITY),
    };
    match auth
        .service()
        .measurement_review_context(&token, Some(&expected), Some(target), Some(version))
        .await
    {
        Ok(page) => html_page(render(&page, &raw, Some(&message), p, &keys()), status),
        Err(e) => application_failure(e),
    }
}
