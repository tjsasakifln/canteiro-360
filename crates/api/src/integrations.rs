//! Rotas de integrações (#61): tela de gestão, API versionada só de leitura e
//! recebimento de avisos do provedor de assinatura.
use crate::{
    auth::{AuthHttp, application_failure, failure, private_headers},
    organizations::private_json,
    projects::{authenticated, bad_input, html_page},
    record_form::{Fields, Refusal, Submission, new_key, refusal, submission},
};
use axum::{
    Extension, Form, Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_application::auth::{
    AuthError, AuthErrorKind, AuthService, MailDelivery,
    organizations::integrations::{ApiRequest, WebhookHeaders},
};
use canteiro_contracts::integrations::*;
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    integrations::{ApiScope, ConnectionInput, ConnectionKind, WEBHOOK_MAX_BYTES},
    measurement_review::EvidenceDocument,
};
use canteiro_web::integrations::{
    INTEGRATIONS_ACTION, INTEGRATIONS_EXPORT, INTEGRATIONS_PAGE, integrations_link,
    integrations_page, scope_field,
};
use serde::Deserialize;

const API: &str = "/api/integracoes";
const COMMAND: &str = "/api/integracoes/command";

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    let manage = Router::new()
        .route(INTEGRATIONS_PAGE, get(page))
        .route(INTEGRATIONS_ACTION, post(native))
        .route(API, get(view))
        .route(COMMAND, post(command))
        .route(INTEGRATIONS_EXPORT, get(export_file))
        .layer(DefaultBodyLimit::max(32_000));
    let webhook = Router::new()
        .route("/api/v1/webhooks/{public_id}", post(webhook))
        .layer(DefaultBodyLimit::max(WEBHOOK_MAX_BYTES));
    Router::new()
        .route("/api/v1/contexto", get(api_context))
        .route("/api/v1/escopos", get(api_scopes))
        .route("/api/v1/escopos/{id}/documentos", get(api_documents))
        .route("/api/v1/operacoes/{id}", get(api_operation))
        .merge(manage)
        .merge(webhook)
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    registro: Option<EntityId>,
}

async fn load(
    auth: &AuthHttp,
    token: &str,
    context: Option<&canteiro_contracts::reliability::ReliabilityScope>,
    selection: Option<EntityId>,
) -> Result<IntegrationsPage, AuthError> {
    auth.service()
        .integration_page(token, context, selection)
        .await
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
    match load(&auth, &token, None, q.registro).await {
        Ok(data) => html_page(
            integrations_page(&data, &Fields::new(), None, None, &new_key),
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
    match load(&auth, &token, None, q.registro).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<IntegrationCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().integration_execute(&token, command).await {
        Ok(receipt) => private_json(receipt),
        Err(e) => application_failure(e),
    }
}

fn read(s: &Submission) -> Result<IntegrationCommand, String> {
    let version = || s.parse::<i64>("expected_version", "a versão");
    let connection = || s.parse::<EntityId>("connection", "a conexão");
    let change = match s.text("action") {
        "create" => {
            let kind =
                ConnectionKind::parse(s.text("kind")).ok_or("Selecione o tipo da conexão.")?;
            let destination = s.text("destination_url").trim();
            IntegrationChange::Create {
                input: ConnectionInput {
                    kind,
                    label: s.owned("label"),
                    account_ref: s.text("account_ref").trim().to_owned(),
                    scopes: ApiScope::ALL
                        .iter()
                        .copied()
                        .filter(|p| s.yes(&scope_field(*p)))
                        .collect(),
                    scope_ids: s
                        .fields
                        .iter()
                        .filter(|(k, v)| k.starts_with("obra_") && v.as_str() == "yes")
                        .map(|(k, _)| {
                            k["obra_".len()..]
                                .parse()
                                .map_err(|_| "Confira as obras marcadas.".to_owned())
                        })
                        .collect::<Result<_, String>>()?,
                    destination_url: (!destination.is_empty()).then(|| destination.to_owned()),
                    expires_on: s.parse::<CivilDate>("expires_on", "a validade")?,
                },
            }
        }
        "rotate" => IntegrationChange::Rotate {
            connection: connection()?,
            expected_version: version()?,
        },
        "suspend" => IntegrationChange::Suspend {
            connection: connection()?,
            expected_version: version()?,
        },
        "reactivate" => IntegrationChange::Reactivate {
            connection: connection()?,
            expected_version: version()?,
        },
        "revoke" => IntegrationChange::Revoke {
            connection: connection()?,
            expected_version: version()?,
        },
        "request_signature" => {
            let mut parts = s.text("document").splitn(3, ':');
            let (Some(id), Some(version), Some(sha)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err("Selecione o arquivo e a revisão.".into());
            };
            IntegrationChange::RequestSignature {
                connection: connection()?,
                scope: s.parse("scope", "a obra ou contrato")?,
                document: EvidenceDocument {
                    id: id.parse().map_err(|_| "Selecione o arquivo e a revisão.")?,
                    version: version
                        .parse::<i64>()
                        .ok()
                        .and_then(|v| EntityVersion::new(v).ok())
                        .ok_or("Selecione o arquivo e a revisão.")?,
                },
                sha256: sha.to_owned(),
                signer_name: s.owned("signer_name"),
                signer_email: s.owned("signer_email"),
            }
        }
        "export" => IntegrationChange::Export {
            purpose: s.owned("purpose"),
            destination: s.optional("destination", "o destino")?,
        },
        _ => return Err("Escolha uma operação disponível.".into()),
    };
    Ok(IntegrationCommand {
        context: s.context.clone(),
        operation_key: s.owned("operation_key"),
        reason: s.owned("reason"),
        change,
    })
}

/// Formulário nativo. Criar e trocar segredo respondem com a própria página,
/// que mostra o segredo uma vez; as demais ações voltam para a lista.
async fn native(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let s = match submission(auth, headers, data) {
        Ok(s) => s,
        Err(e) => return *e,
    };
    let Ok(selected) = s.optional::<EntityId>("scope", "a obra") else {
        return bad_input();
    };
    let refused = match read(&s) {
        Ok(command) => match s
            .auth
            .service()
            .integration_execute(&s.token, command)
            .await
        {
            Ok(receipt) => {
                let Some(secret) = receipt.secret else {
                    return Redirect::to(
                        &selected.map_or_else(|| INTEGRATIONS_PAGE.to_owned(), integrations_link),
                    )
                    .into_response();
                };
                return match load(&s.auth, &s.token, Some(&s.context), None).await {
                    Ok(data) => html_page(
                        integrations_page(
                            &data,
                            &Fields::new(),
                            Some("Conexão gravada. Copie o segredo abaixo agora."),
                            Some(&secret),
                            &new_key,
                        ),
                        StatusCode::OK,
                    ),
                    Err(e) => application_failure(e),
                };
            }
            Err(e) => match refusal(e) {
                Ok(r) => r,
                Err(r) => return *r,
            },
        },
        Err(e) => e.into(),
    };
    let Refusal(message, status) = refused;
    match load(&s.auth, &s.token, Some(&s.context), selected).await {
        Ok(data) => html_page(
            integrations_page(&data, &s.fields, Some(&message), None, &new_key),
            status,
        ),
        Err(e) => application_failure(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportQuery {
    exportacao: EntityId,
}

async fn export_file(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ExportQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .integration_export_file(&token, q.exportacao)
        .await
    {
        Ok(archive) => {
            let mut response = archive.content.into_response();
            private_headers(&mut response);
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/zip"),
            );
            if let Ok(value) = HeaderValue::from_str(&format!(
                "attachment; filename=\"canteiro-exportacao-{}.zip\"",
                archive.id
            )) {
                headers.insert(header::CONTENT_DISPOSITION, value);
            }
            if let Ok(value) = HeaderValue::from_str(&archive.sha256) {
                headers.insert("x-canteiro-sha256", value);
            }
            response
        }
        Err(e) => application_failure(e),
    }
}

/// Falha da API versionada: 404 para registro ausente ou alheio e espera de
/// um minuto no limite de taxa.
fn api_failure(error: AuthError) -> Response {
    if error.code() == "api_not_found" {
        return failure(StatusCode::NOT_FOUND, error.code(), error.message());
    }
    // A espera vem da janela que estourou: um minuto ou o que falta da hora.
    let wait =
        (error.kind() == AuthErrorKind::RateLimited).then(|| error.retry_after().unwrap_or(60));
    let mut response = application_failure(error);
    if let Some(wait) = wait {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(wait));
    }
    response
}

/// Aviso por e-mail ao responsável de uma operação de integração que terminou
/// sem sucesso. Chamado só quando há transporte de e-mail configurado.
pub(crate) async fn deliver_queued_mail<F, Fut>(service: &AuthService, send: F)
where
    F: FnOnce(MailDelivery) -> Fut,
    Fut: std::future::Future<Output = Option<String>>,
{
    match service.integration_pending_mail().await {
        Ok(Some((lease, message))) => {
            let receipt = send(message).await;
            if service
                .integration_mail_result(lease, receipt.as_deref())
                .await
                .is_err()
            {
                tracing::warn!("Não foi possível registrar o aviso de integração por e-mail.");
            }
        }
        Ok(None) => {}
        Err(_) => tracing::warn!("Não foi possível consultar a fila de avisos de integração."),
    }
}

async fn api(
    uri: Uri,
    headers: HeaderMap,
    auth: Option<Extension<AuthHttp>>,
    request: ApiRequest,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return crate::auth::unavailable();
    };
    // Credencial nunca vai no endereço; a API não aceita parâmetros.
    if uri.query().is_some() {
        return failure(
            StatusCode::BAD_REQUEST,
            "api_query_refused",
            "Esta consulta não aceita parâmetros no endereço. Envie a credencial só no cabeçalho Authorization.",
        );
    }
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    match auth.service().api_v1(authorization, request).await {
        Ok(value) => private_json(value),
        Err(e) => api_failure(e),
    }
}

async fn api_context(uri: Uri, headers: HeaderMap, auth: Option<Extension<AuthHttp>>) -> Response {
    api(uri, headers, auth, ApiRequest::Context).await
}
async fn api_scopes(uri: Uri, headers: HeaderMap, auth: Option<Extension<AuthHttp>>) -> Response {
    api(uri, headers, auth, ApiRequest::Scopes).await
}
async fn api_documents(
    uri: Uri,
    headers: HeaderMap,
    auth: Option<Extension<AuthHttp>>,
    id: Result<Path<EntityId>, axum::extract::rejection::PathRejection>,
) -> Response {
    let Ok(Path(id)) = id else {
        return failure(
            StatusCode::NOT_FOUND,
            "api_not_found",
            "Registro não encontrado para esta credencial.",
        );
    };
    api(uri, headers, auth, ApiRequest::Documents(id)).await
}
async fn api_operation(
    uri: Uri,
    headers: HeaderMap,
    auth: Option<Extension<AuthHttp>>,
    id: Result<Path<EntityId>, axum::extract::rejection::PathRejection>,
) -> Response {
    let Ok(Path(id)) = id else {
        return failure(
            StatusCode::NOT_FOUND,
            "api_not_found",
            "Registro não encontrado para esta credencial.",
        );
    };
    api(uri, headers, auth, ApiRequest::Operation(id)).await
}

async fn webhook(
    auth: Option<Extension<AuthHttp>>,
    Path(public_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return crate::auth::unavailable();
    };
    let text = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let (event, timestamp, signature) = (
        text("x-canteiro-evento"),
        text("x-canteiro-tempo"),
        text("x-canteiro-assinatura"),
    );
    match auth
        .service()
        .webhook_receive(
            &public_id,
            WebhookHeaders {
                event: &event,
                timestamp: &timestamp,
                signature: &signature,
            },
            &body,
        )
        .await
    {
        Ok(result) => private_json(result),
        Err(e) => api_failure(e),
    }
}
