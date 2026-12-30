//! Rotas de compartilhamento e do portal de quem recebe (#58).
use crate::{
    auth::{AuthHttp, application_failure},
    documents::download_response,
    projects::{authenticated, bad_input, form_context, form_headers, html_page},
    record_form::{Fields, Refusal, Submission, new_key, refusal},
    record_page::{RecordPage, routes as record_routes},
};
use axum::{
    Extension, Router,
    extract::{DefaultBodyLimit, Multipart, Query, rejection::QueryRejection},
    http::HeaderMap,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_application::auth::{AuthError, AuthService};
use canteiro_contracts::{forms::DecimalKind, portal::*, reliability::ReliabilityScope};
use canteiro_domain::{EntityId, documents::MAX_DOCUMENT_BYTES, portal::*};
use canteiro_web::portal::{
    PORTAL_ACTION, PORTAL_FILE, PORTAL_PAGE, PORTAL_UPLOAD, SHARE_ACTION, SHARE_PAGE, portal_link,
    portal_page, share_link, share_page,
};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    let sending = Router::new()
        .route(PORTAL_UPLOAD, post(upload))
        .layer(DefaultBodyLimit::max(MAX_DOCUMENT_BYTES + 32 * 1024));
    record_routes::<Shares, S>()
        .merge(record_routes::<Portal, S>())
        .route(PORTAL_FILE, get(file))
        .merge(sending)
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeSelection {
    registro: Option<EntityId>,
}
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemSelection {
    item: Option<EntityId>,
}

struct Shares;
impl RecordPage for Shares {
    type Selection = ScopeSelection;
    type Command = ShareCommand;
    type Receipt = PortalReceipt;
    type Page = SharePage;
    const PAGE: &'static str = SHARE_PAGE;
    const ACTION: &'static str = SHARE_ACTION;
    const API: &'static str = "/api/portal-shares";
    const COMMAND: &'static str = "/api/portal-shares/command";
    const LIMIT: usize = 32_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        service.share_page(token, context, selection.registro).await
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.share_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        share_page(page, fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        s.optional("scope", "o registro")
            .ok()
            .map(|registro| ScopeSelection { registro })
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let change = match s.text("action") {
            "share" => ShareChange::Share {
                scope: s.parse("scope", "o registro")?,
                recipient: s.parse("recipient", "quem recebe")?,
                input: ShareInput {
                    purpose: SharePurpose::parse(s.text("purpose"))
                        .ok_or("Selecione o que a pessoa fará.")?,
                    title: s.owned("title"),
                    message: s.text("message").replace("\r\n", "\n").trim().to_owned(),
                    expires_on: s.parse("expires_on", "o prazo")?,
                },
                document: s.optional_document("document", "o arquivo")?,
            },
            "revoke" => ShareChange::Revoke {
                share: s.parse("share", "o item")?,
            },
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(ShareCommand {
            context: s.context.clone(),
            operation_key: s.owned("operation_key"),
            reason: s.owned("reason"),
            change,
        })
    }
    fn next(selection: &Self::Selection, _: &Self::Receipt) -> String {
        selection
            .registro
            .map_or_else(|| SHARE_PAGE.to_owned(), share_link)
    }
}

struct Portal;
impl RecordPage for Portal {
    type Selection = ItemSelection;
    type Command = PortalCommand;
    type Receipt = PortalReceipt;
    type Page = PortalPage;
    const PAGE: &'static str = PORTAL_PAGE;
    const ACTION: &'static str = PORTAL_ACTION;
    const API: &'static str = "/api/portal";
    const COMMAND: &'static str = "/api/portal/command";
    const LIMIT: usize = 48_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        service.portal_page(token, context, selection.item).await
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.portal_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        portal_page(page, fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        s.parse("share", "o item")
            .ok()
            .map(|item| ItemSelection { item: Some(item) })
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let answer = match s.text("action") {
            "accept" => PortalAnswer::Accept,
            "decline" => PortalAnswer::Decline,
            "propose" => PortalAnswer::Propose {
                input: Proposal {
                    description: s
                        .text("description")
                        .replace("\r\n", "\n")
                        .trim()
                        .to_owned(),
                    days: s.parse("days", "o prazo em dias")?,
                    amount: if s.text("amount").trim().is_empty() {
                        None
                    } else {
                        Some(s.decimal("amount", DecimalKind::Money, "o valor")?)
                    },
                },
            },
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(PortalCommand {
            context: s.context.clone(),
            share: s.parse("share", "o item")?,
            operation_key: s.owned("operation_key"),
            reason: s.owned("reason"),
            answer,
        })
    }
    fn next(_: &Self::Selection, receipt: &Self::Receipt) -> String {
        portal_link(receipt.id)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuery {
    item: EntityId,
}
async fn file(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<FileQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = query else {
        return bad_input();
    };
    match auth.service().portal_file(&token, q.item).await {
        Ok(data) => download_response(data),
        Err(e) => application_failure(e),
    }
}

async fn upload(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    mut parts: Multipart,
) -> Response {
    if let Err(e) = authenticated(auth.clone(), &headers, false) {
        return *e;
    }
    let mut fields = Fields::new();
    // O arquivo é o último campo. Destino e CSRF são conferidos antes dele.
    loop {
        let Ok(Some(part)) = parts.next_field().await else {
            return bad_input();
        };
        let Some(name) = part.name().map(str::to_owned) else {
            return bad_input();
        };
        if name != "file" {
            if fields.len() >= 8 || fields.contains_key(&name) {
                return bad_input();
            }
            let Ok(value) = part.text().await else {
                return bad_input();
            };
            fields.insert(name, value);
            continue;
        }
        let headers = match form_headers(headers, &fields) {
            Ok(h) => h,
            Err(e) => return *e,
        };
        let (auth, token) = match authenticated(auth, &headers, true) {
            Ok(v) => v,
            Err(e) => return *e,
        };
        let Ok(context) = form_context(&fields) else {
            return bad_input();
        };
        let s = Submission {
            auth,
            token,
            context,
            fields,
        };
        let Ok(share) = s.parse::<EntityId>("share", "o item") else {
            return bad_input();
        };
        let file_name = part.file_name().unwrap_or_default().to_owned();
        let refused = match part.bytes().await {
            Err(_) => Refusal::from("O arquivo deve ter até 5 MB.".to_owned()),
            Ok(content) if content.is_empty() => {
                Refusal::from("Selecione o arquivo novamente.".to_owned())
            }
            Ok(content) => match s
                .auth
                .service()
                .portal_upload(
                    &s.token,
                    &s.context,
                    share,
                    s.text("operation_key"),
                    s.text("reason"),
                    (file_name, content.to_vec()),
                )
                .await
            {
                Ok(_) => return Redirect::to(&portal_link(share)).into_response(),
                Err(e) => match refusal(e) {
                    Ok(r) => r,
                    Err(r) => return *r,
                },
            },
        };
        return match s
            .auth
            .service()
            .portal_page(&s.token, Some(&s.context), Some(share))
            .await
        {
            Ok(data) => html_page(
                portal_page(&data, &s.fields, Some(&refused.0), &new_key),
                refused.1,
            ),
            Err(e) => application_failure(e),
        };
    }
}
