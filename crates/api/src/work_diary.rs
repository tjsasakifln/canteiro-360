//! Sessão, origem, CSRF e escopo são validados antes de executar comandos privados.
use crate::{
    auth::{AuthHttp, application_failure, private_headers},
    organizations::private_json,
    projects::{authenticated, bad_input, field, form_context, form_headers, html_page},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Multipart, Path, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use canteiro_application::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    documents::{
        DocumentScope, DocumentUploadResult, RetryDocumentUpload, UploadDocument, UploadStatus,
    },
    reliability::ReliabilityScope,
    work_diary::*,
};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    documents::MAX_DOCUMENT_BYTES,
    work_diary::{DiaryInput, MAX_PHOTOS, PhotoDetails},
};
use canteiro_web::work_diary::{self as screen, NativeDiaryForm};
use serde::Deserialize;
use std::{collections::BTreeMap, str::FromStr};

type Fields = BTreeMap<String, String>;

// Quatro áreas de texto, 4.000 caracteres cada, podem chegar a três
// bytes codificados por byte UTF-8 em um formulário nativo.
const MAX_FORM_BYTES: usize = 256 * 1024;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/privado/diario", get(page))
        .route("/privado/diario/acao", post(form))
        .route(
            "/privado/diario/relatorio/{work}/{day}/{revision}",
            get(report),
        )
        .route(
            "/privado/diario/foto/{work}/{day}/{revision}/{document}",
            get(photo),
        )
        .route("/api/work-diary", get(json_page))
        .route("/api/work-diary/command", post(command))
        .layer(DefaultBodyLimit::max(MAX_FORM_BYTES))
        .merge(
            Router::new()
                .route("/privado/diario/foto", post(upload))
                .layer(DefaultBodyLimit::max(MAX_DOCUMENT_BYTES + 32 * 1024)),
        )
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiaryUrl {
    work_id: Option<EntityId>,
    day: Option<CivilDate>,
    revision: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    before: Option<CivilDate>,
    history_before: Option<i64>,
}

impl DiaryUrl {
    fn validated(self) -> Result<WorkDiaryQuery, String> {
        let optional = |value: Option<String>| {
            value
                .filter(|v| !v.is_empty())
                .map(|value| parse::<CivilDate>(&value, "uma data do período"))
                .transpose()
        };
        Ok(WorkDiaryQuery {
            work_id: self.work_id,
            day: self.day,
            revision: self.revision,
            from: optional(self.from)?,
            to: optional(self.to)?,
            before: self.before,
            history_before: self.history_before,
        })
    }
}

fn prepared_form() -> NativeDiaryForm {
    NativeDiaryForm {
        keys: (0..MAX_PHOTOS + 5)
            .map(|_| uuid::Uuid::new_v4().to_string())
            .collect(),
        ..Default::default()
    }
}

fn parse<T: FromStr>(value: &str, label: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("Confira {label}."))
}

async fn load(
    auth: &AuthHttp,
    token: &str,
    query: Result<Query<DiaryUrl>, QueryRejection>,
) -> Result<WorkDiaryPage, Box<Response>> {
    let Ok(Query(query)) = query else {
        return Err(Box::new(bad_input()));
    };
    let query = query.validated().map_err(|_| Box::new(bad_input()))?;
    auth.service()
        .work_diary_page(token, query)
        .await
        .map_err(|error| Box::new(application_failure(error)))
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<DiaryUrl>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    match load(&auth, &token, query).await {
        Ok(data) => html_page(screen::page(&data, &prepared_form()), StatusCode::OK),
        Err(response) => *response,
    }
}

async fn json_page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<DiaryUrl>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    match load(&auth, &token, query).await {
        Ok(data) => private_json(data),
        Err(response) => *response,
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<WorkDiaryCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Ok(Json(input)) = input else {
        return bad_input();
    };
    match auth.service().work_diary_execute(&token, input).await {
        Ok(receipt) => private_json(receipt),
        Err(error) => application_failure(error),
    }
}

async fn report(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path((work, day, version)): Path<(EntityId, CivilDate, i64)>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let query = WorkDiaryQuery {
        work_id: Some(work),
        day: Some(day),
        revision: Some(version),
        ..Default::default()
    };
    match auth.service().work_diary_page(&token, query).await {
        Ok(data) => {
            screen::report(&data).map_or_else(bad_input, |html| html_page(html, StatusCode::OK))
        }
        Err(error) => application_failure(error),
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PhotoUrl {
    #[serde(default)]
    original: bool,
}

async fn photo(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path((work, day, revision, document)): Path<(EntityId, CivilDate, i64, EntityId)>,
    query: Result<Query<PhotoUrl>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .work_diary_photo_file(
            &token,
            WorkDiaryPhotoReference {
                work_id: work,
                day,
                revision,
                document_id: document,
                original: query.original,
            },
        )
        .await
    {
        Ok(data) => {
            let mut response = data.bytes.into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(data.content_type),
            );
            let filename = match (data.content_type, query.original) {
                ("image/jpeg", false) => "attachment; filename=\"foto-diario-sem-metadados.jpg\"",
                ("image/jpeg", true) => "attachment; filename=\"foto-diario-original.jpg\"",
                (_, false) => "attachment; filename=\"foto-diario-sem-metadados.png\"",
                (_, true) => "attachment; filename=\"foto-diario-original.png\"",
            };
            headers.insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static(filename),
            );
            headers.insert(
                "x-content-type-options",
                HeaderValue::from_static("nosniff"),
            );
            private_headers(&mut response);
            response
        }
        Err(error) => application_failure(error),
    }
}

fn target(fields: &Fields) -> Result<WorkDiaryPhotoTarget, String> {
    Ok(WorkDiaryPhotoTarget {
        work_id: parse(field(fields, "work_id"), "a obra")?,
        contract_id: parse(field(fields, "contract_id"), "o contrato")?,
        day: parse(field(fields, "day"), "a data do diário")?,
        expected_version: parse(field(fields, "expected_version"), "a versão salva")?,
    })
}

fn compose(fields: &Fields) -> Result<WorkDiaryCommand, String> {
    let target = target(fields)?;
    let data = || DiaryInput {
        responsible: field(fields, "responsible").into(),
        crews: field(fields, "crews").into(),
        services: field(fields, "services").into(),
        conditions: field(fields, "conditions").into(),
        impediments: field(fields, "impediments").into(),
    };
    let (change, reason) = match field(fields, "action") {
        "create" => (
            WorkDiaryChange::Create { input: data() },
            "Abertura do diário",
        ),
        "save" => (
            WorkDiaryChange::Save { input: data() },
            "Atualização do rascunho",
        ),
        "detach" => (
            WorkDiaryChange::Detach {
                document_id: parse(field(fields, "document_id"), "a foto")?,
            },
            "Remoção do vínculo com a foto",
        ),
        "confirm" => (WorkDiaryChange::Confirm, "Confirmação da revisão salva"),
        "revise" => (WorkDiaryChange::Revise, field(fields, "reason")),
        _ => return Err("Escolha uma ação do diário.".into()),
    };
    Ok(WorkDiaryCommand {
        context: form_context(fields)?,
        work_id: target.work_id,
        contract_id: target.contract_id,
        day: target.day,
        expected_version: target.expected_version,
        operation_key: field(fields, "operation_key").into(),
        reason: reason.into(),
        change,
    })
}

async fn redisplay(
    auth: &AuthHttp,
    token: &str,
    fields: Fields,
    notice: String,
    pending: Option<String>,
    status: StatusCode,
) -> Response {
    let query = WorkDiaryQuery {
        work_id: field(&fields, "work_id").parse().ok(),
        day: field(&fields, "day").parse().ok(),
        ..Default::default()
    };
    let result = auth.service().work_diary_page(token, query).await;
    let Ok(data) = result else {
        return bad_input();
    };
    let mut form = prepared_form();
    if form_context(&fields).ok().as_ref() == data.context.as_ref() {
        form.fields = fields;
        form.pending_upload = pending;
    }
    form.message = Some(notice);
    form.conflict = status == StatusCode::CONFLICT;
    html_page(screen::page(&data, &form), status)
}

fn redirect(receipt: WorkDiaryReceipt) -> Response {
    let mut response =
        Redirect::to(&screen::day_url(receipt.work_id, receipt.day, None)).into_response();
    private_headers(&mut response);
    response
}

async fn redisplay_failure(
    auth: &AuthHttp,
    token: &str,
    fields: Fields,
    pending: Option<String>,
    error: AuthError,
) -> Response {
    let status = match error.kind() {
        AuthErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
        AuthErrorKind::Conflict => StatusCode::CONFLICT,
        _ => return application_failure(error),
    };
    redisplay(
        auth,
        token,
        fields,
        error.message().to_owned(),
        pending,
        status,
    )
    .await
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(fields)) = data else {
        return bad_input();
    };
    let headers = match form_headers(headers, &fields) {
        Ok(h) => h,
        Err(r) => return *r,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    match compose(&fields) {
        Ok(input) => match auth.service().work_diary_execute(&token, input).await {
            Ok(receipt) => redirect(receipt),
            Err(error) => redisplay_failure(&auth, &token, fields, None, error).await,
        },
        Err(message) => {
            redisplay(
                &auth,
                &token,
                fields,
                message,
                None,
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await
        }
    }
}

struct PhotoUpload {
    context: ReliabilityScope,
    target: WorkDiaryPhotoTarget,
    key: String,
    details: PhotoDetails,
}

impl PhotoUpload {
    fn input(fields: &Fields) -> Result<Self, String> {
        if field(fields, "action") != "upload" {
            return Err("Escolha uma foto para o diário.".into());
        }
        let details = PhotoDetails {
            caption: field(fields, "caption").into(),
            place: field(fields, "place").into(),
            captured_on: parse(field(fields, "captured_on"), "a data da foto")?,
            group: field(fields, "group").into(),
            service_id: field(fields, "service_id").into(),
        };
        // Valide antes de receber uma foto. O serviço valida também na gravação.
        let _ = details.validated().map_err(|error| error.to_string())?;
        Ok(Self {
            context: form_context(fields)?,
            target: target(fields)?,
            key: field(fields, "operation_key").into(),
            details,
        })
    }

    fn document_scope(&self) -> DocumentScope {
        DocumentScope {
            organization_id: self.context.organization_id.clone(),
            context_version: self.context.context_version,
            scope_id: self.target.work_id.to_string(),
        }
    }
}

async fn finish_photo(
    auth: &AuthHttp,
    token: &str,
    fields: Fields,
    upload: PhotoUpload,
    checked: DocumentUploadResult,
) -> Response {
    if checked.status != UploadStatus::Accepted {
        let pending = (checked.status == UploadStatus::Quarantine).then_some(checked.upload_id);
        let status = if pending.is_some() {
            StatusCode::ACCEPTED
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        };
        return redisplay(auth, token, fields, checked.message, pending, status).await;
    }
    let (Some(document), Some(version)) = (checked.document_id, checked.version) else {
        return bad_input();
    };
    let (Ok(document_id), Ok(document_version)) = (document.parse(), EntityVersion::new(version))
    else {
        return bad_input();
    };
    let input = WorkDiaryCommand {
        context: upload.context,
        work_id: upload.target.work_id,
        contract_id: upload.target.contract_id,
        day: upload.target.day,
        expected_version: upload.target.expected_version,
        operation_key: upload.key,
        reason: "Vínculo com foto original verificada".into(),
        change: WorkDiaryChange::Attach {
            document_id,
            document_version,
            details: upload.details,
        },
    };
    match auth.service().work_diary_execute(token, input).await {
        Ok(receipt) => redirect(receipt),
        Err(error) => redisplay_failure(auth, token, fields, Some(checked.upload_id), error).await,
    }
}

fn allowed_photo_field(name: &str) -> bool {
    matches!(
        name,
        "organization_id"
            | "context_version"
            | "csrf"
            | "operation_key"
            | "work_id"
            | "contract_id"
            | "day"
            | "expected_version"
            | "action"
            | "caption"
            | "place"
            | "captured_on"
            | "group"
            | "service_id"
            | "upload_id"
    )
}

async fn upload(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let (auth, token) = match authenticated(auth.clone(), &headers, false) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let mut fields = Fields::new();
    loop {
        let part = match multipart.next_field().await {
            Ok(part) => part,
            Err(_) => return bad_input(),
        };
        let Some(mut part) = part else {
            let headers = match form_headers(headers, &fields) {
                Ok(h) => h,
                Err(r) => return *r,
            };
            if let Err(r) = authenticated(Some(Extension(auth.clone())), &headers, true) {
                return *r;
            }
            let meta = match PhotoUpload::input(&fields) {
                Ok(meta) => meta,
                Err(message) => {
                    return redisplay(
                        &auth,
                        &token,
                        fields,
                        message,
                        None,
                        StatusCode::UNPROCESSABLE_ENTITY,
                    )
                    .await;
                }
            };
            let id = field(&fields, "upload_id");
            if id.is_empty() {
                return bad_input();
            }
            if let Err(error) = auth
                .service()
                .work_diary_photo_preflight(&token, &meta.context, meta.target, &meta.key)
                .await
            {
                let pending = Some(id.to_owned());
                return redisplay_failure(&auth, &token, fields, pending, error).await;
            }
            let result = auth
                .service()
                .document_upload_retry(
                    &token,
                    RetryDocumentUpload {
                        scope: meta.document_scope(),
                        upload_id: id.into(),
                    },
                )
                .await;
            return match result {
                Ok(checked) => finish_photo(&auth, &token, fields, meta, checked).await,
                Err(error) => {
                    let pending = Some(id.to_owned());
                    redisplay_failure(&auth, &token, fields, pending, error).await
                }
            };
        };
        let Some(name) = part.name().map(str::to_owned) else {
            return bad_input();
        };
        if name == "file" {
            // O formulário envia o arquivo por último. O destino e o CSRF são
            // validados antes de aceitar seus bytes.
            let headers = match form_headers(headers, &fields) {
                Ok(h) => h,
                Err(r) => return *r,
            };
            if let Err(r) = authenticated(Some(Extension(auth.clone())), &headers, true) {
                return *r;
            }
            let meta = match PhotoUpload::input(&fields) {
                Ok(meta) => meta,
                Err(message) => {
                    return redisplay(
                        &auth,
                        &token,
                        fields,
                        message,
                        None,
                        StatusCode::UNPROCESSABLE_ENTITY,
                    )
                    .await;
                }
            };
            if fields.contains_key("upload_id") {
                return bad_input();
            }
            if let Err(error) = auth
                .service()
                .work_diary_photo_preflight(&token, &meta.context, meta.target, &meta.key)
                .await
            {
                return redisplay_failure(&auth, &token, fields, None, error).await;
            }
            let Some(filename) = part
                .file_name()
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
            else {
                return bad_input();
            };
            let mut bytes = Vec::new();
            loop {
                match part.chunk().await {
                    Ok(Some(chunk)) if chunk.len() <= MAX_DOCUMENT_BYTES - bytes.len() => {
                        bytes.extend_from_slice(&chunk)
                    }
                    Ok(None) => break,
                    _ => {
                        return redisplay(
                            &auth,
                            &token,
                            fields,
                            "Selecione uma foto de até 5 MiB e tente novamente.".into(),
                            None,
                            StatusCode::UNPROCESSABLE_ENTITY,
                        )
                        .await;
                    }
                }
            }
            drop(part);
            if !matches!(multipart.next_field().await, Ok(None)) {
                return bad_input();
            }
            let document = UploadDocument {
                scope: meta.document_scope(),
                operation_key: meta.key.clone(),
                document_id: None,
                expected_version: 0,
                file_name: filename,
                description: "Original fotográfico do diário".into(),
                category: "field_photo".into(),
                content_base64: STANDARD.encode(bytes),
            };
            return match auth.service().document_upload_new(&token, document).await {
                Ok(checked) => finish_photo(&auth, &token, fields, meta, checked).await,
                Err(error) => redisplay_failure(&auth, &token, fields, None, error).await,
            };
        }
        if !allowed_photo_field(&name) || fields.contains_key(&name) || part.file_name().is_some() {
            return bad_input();
        }
        let mut collected = Vec::new();
        loop {
            match part.chunk().await {
                Ok(Some(chunk)) if chunk.len() <= 4_096 - collected.len() => {
                    collected.extend_from_slice(&chunk)
                }
                Ok(None) => break,
                _ => return bad_input(),
            }
        }
        let Ok(text) = String::from_utf8(collected) else {
            return bad_input();
        };
        fields.insert(name, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_period_bound_and_reversed_period_do_not_silently_change_dates() {
        let filter = DiaryUrl {
            from: Some("".into()),
            to: Some("2026-08-01".into()),
            ..Default::default()
        }
        .validated()
        .unwrap();
        assert_eq!(filter.from, None);
        assert_eq!(filter.to.unwrap().to_string(), "2026-08-01");
        assert!(
            DiaryUrl {
                from: Some("not-a-date".into()),
                ..Default::default()
            }
            .validated()
            .is_err()
        );
    }
}
