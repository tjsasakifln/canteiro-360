use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, form_headers, html_page},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_application::auth::{AuthService, MailDelivery};
use canteiro_contracts::{
    reliability::ReliabilityScope,
    work_quality::{QualityCommand, QualityContext},
};
use canteiro_domain::{EntityId, EntityVersion};
use serde::Deserialize;
use std::{collections::BTreeMap, future::Future};

mod forms;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/privado/qualidade", get(page))
        .route("/privado/qualidade/acao", post(form))
        .route("/api/work-quality/context", get(context))
        .route("/api/work-quality/command", post(command))
        .route("/api/work-quality/{work}/{contract}/{occurrence}/{version}/attachments/{document}/{document_version}",get(attachment))
        .layer(DefaultBodyLimit::max(120_000))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct QualityQuery {
    obra: Option<EntityId>,
    contrato: Option<EntityId>,
    ocorrencia: Option<EntityId>,
    revisao: Option<EntityVersion>,
}

impl QualityQuery {
    async fn load(
        &self,
        service: &AuthService,
        token: &str,
    ) -> Result<QualityContext, canteiro_application::auth::AuthError> {
        service
            .work_quality_context(
                token,
                self.obra,
                self.contrato,
                self.ocorrencia,
                self.revisao,
            )
            .await
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<QualityQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match query.load(auth.service(), &token).await {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<QualityCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(input)) = input else {
        return bad_input();
    };
    match auth.service().work_quality_execute(&token, input).await {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn attachment(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path((work, contract, occurrence, version, document, document_version)): Path<(
        EntityId,
        EntityId,
        EntityId,
        EntityVersion,
        EntityId,
        EntityVersion,
    )>,
    query: Result<Query<ReliabilityScope>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .work_quality_attachment(
            &token,
            &query,
            work,
            contract,
            occurrence,
            version,
            document,
            document_version,
        )
        .await
    {
        Ok(file) => crate::documents::download_response(file),
        Err(error) => application_failure(error),
    }
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<QualityQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match query.load(auth.service(), &token).await {
        Ok(ctx) => render(&query, ctx, None, BTreeMap::new(), StatusCode::OK),
        Err(error) => application_failure(error),
    }
}

fn render(
    query: &QualityQuery,
    ctx: QualityContext,
    error: Option<String>,
    draft: BTreeMap<String, String>,
    status: StatusCode,
) -> Response {
    let operation_keys = (0..5 * (ctx.rows.len() + 1))
        .map(|_| uuid::Uuid::new_v4().to_string())
        .collect();
    html_page(
        canteiro_web::work_quality::render(canteiro_web::work_quality::QualityPage {
            context: ctx,
            work: query.obra,
            contract: query.contrato,
            occurrence: query.ocorrencia,
            new_occurrence: uuid::Uuid::new_v4().to_string(),
            operation_keys,
            error,
            draft,
        }),
        status,
    )
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<BTreeMap<String, String>>, FormRejection>,
) -> Response {
    let Ok(Form(data)) = data else {
        return bad_input();
    };
    let headers = match form_headers(headers, &data) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let mut query = QualityQuery {
        obra: crate::projects::field(&data, "work_id").parse().ok(),
        contrato: crate::projects::field(&data, "contract_id").parse().ok(),
        ocorrencia: (crate::projects::field(&data, "form_stage") != "create")
            .then(|| crate::projects::field(&data, "occurrence_id").parse().ok())
            .flatten(),
        revisao: None,
    };
    let (error, status) = match forms::parse(&data) {
        Ok(input) => {
            let work = input.work_id;
            let contract = input.contract_id;
            let exact_reply = matches!(
                input.change,
                canteiro_contracts::work_quality::QualityChange::Reply { .. }
            );
            match auth.service().work_quality_execute(&token, input).await {
                Ok(result) => {
                    let rev = if exact_reply {
                        format!("&revisao={}", result.version.get())
                    } else {
                        String::new()
                    };
                    return Redirect::to(&format!(
                        "/privado/qualidade?obra={work}&contrato={contract}&ocorrencia={}{rev}",
                        result.occurrence_id
                    ))
                    .into_response();
                }
                Err(e) => (e.message().to_owned(), application_failure(e).status()),
            }
        }
        Err(e) => (e, StatusCode::UNPROCESSABLE_ENTITY),
    };
    if crate::projects::field(&data, "action") == "reply" {
        query.revisao = crate::projects::field(&data, "expected_version")
            .parse()
            .ok();
    }
    match query.load(auth.service(), &token).await {
        Ok(ctx) => render(&query, ctx, Some(error), data, status),
        Err(e) if e.kind() == canteiro_application::auth::AuthErrorKind::Forbidden => {
            html_page(canteiro_web::work_quality::rescued_form(data), status)
        }
        Err(e) => application_failure(e),
    }
}

/// Trabalhador chamado unicamente quando um transporte foi configurado.
/// Registra recibo exato ou falha inconclusiva, sem logar destinatário ou corpo.
pub(crate) async fn deliver_queued<F, Fut>(service: &AuthService, send: F)
where
    F: FnOnce(MailDelivery) -> Fut,
    Fut: Future<Output = Option<String>>,
{
    match service.work_quality_pending_mail().await {
        Ok(Some((lease, message))) => {
            let receipt = send(message).await;
            if service
                .work_quality_mail_result(lease, receipt.as_deref())
                .await
                .is_err()
            {
                tracing::warn!(
                    "Não foi possível registrar o resultado da tentativa de advertência."
                );
            }
        }
        Ok(None) => {}
        Err(_) => tracing::warn!("Não foi possível consultar a fila de advertências."),
    }
}
