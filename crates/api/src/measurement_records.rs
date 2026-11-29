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
use canteiro_contracts::measurement_records::*;
use canteiro_domain::{
    EntityId,
    decimal::Percent,
    measurement_records::{
        DiaryEvidence, ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose,
        ScheduleStatus,
    },
};
use canteiro_web::measurement_records::{
    ACTION, HUB, NativeMeasurementForm, measurement_url, page as render,
};
use std::collections::BTreeMap;

type Fields = BTreeMap<String, String>;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(HUB, get(page))
        .route(ACTION, post(form))
        .route("/api/measurement-records", get(view))
        .route("/api/measurement-records/command", post(command))
        .layer(DefaultBodyLimit::max(320_000))
}

fn keys() -> [String; 8] {
    std::array::from_fn(|_| uuid::Uuid::new_v4().to_string())
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<MeasurementQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth.service().measurement_page(&token, query).await {
        Ok(model) => html_page(
            render(
                &model,
                &NativeMeasurementForm {
                    keys: keys(),
                    ..Default::default()
                },
            ),
            StatusCode::OK,
        ),
        Err(error) => application_failure(error),
    }
}

async fn view(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<MeasurementQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth.service().measurement_page(&token, query).await {
        Ok(model) => private_json(model),
        Err(error) => application_failure(error),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Json<MeasurementCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = data else {
        return bad_input();
    };
    match auth.service().measurement_execute(&token, command).await {
        Ok(receipt) => private_json(receipt),
        Err(error) => application_failure(error),
    }
}

fn parse_header(fields: &Fields) -> Result<HeaderInput, String> {
    let kind = match field(fields, "kind") {
        "financial" => MeasurementKind::Financial,
        "no_progress" => MeasurementKind::NoProgress,
        _ => return Err("Selecione Medição financeira ou Sem avanço.".into()),
    };
    let purpose = match field(fields, "purpose") {
        "partial" => MeasurementPurpose::Partial,
        "final" => MeasurementPurpose::Final,
        _ => return Err("Selecione se o período é parcial ou final.".into()),
    };
    let rhythm = match field(fields, "rhythm") {
        "" => None,
        "regular" => Some(ExecutionRhythm::Regular),
        "slow" => Some(ExecutionRhythm::Slow),
        "accelerated" => Some(ExecutionRhythm::Accelerated),
        _ => return Err("Selecione o ritmo observado no período.".into()),
    };
    let schedule_status = match field(fields, "schedule_status") {
        "" => None,
        "on_schedule" => Some(ScheduleStatus::OnSchedule),
        "behind" => Some(ScheduleStatus::Behind),
        "ahead" => Some(ScheduleStatus::Ahead),
        _ => return Err("Selecione a situação do cronograma.".into()),
    };
    let physical = field(fields, "physical_percent").trim().replace(',', ".");
    let physical_percent = (!physical.is_empty())
        .then(|| {
            physical.parse::<Percent>().map_err(|_| {
                "Informe o percentual físico entre zero e cem, sem separador de milhar.".to_owned()
            })
        })
        .transpose()?;
    let evidence = fields
        .iter()
        .filter_map(|(k, v)| (v == "1").then(|| k.strip_prefix("evidence_")).flatten())
        .map(|key| {
            let (diary, version) = key
                .split_once('_')
                .ok_or_else(|| "Selecione uma revisão válida do diário.".to_owned())?;
            Ok(DiaryEvidence {
                diary_id: diary
                    .parse()
                    .map_err(|_| "Identificação inválida da revisão do diário.".to_owned())?,
                version: version
                    .parse()
                    .map_err(|_| "Número inválido da revisão do diário.".to_owned())?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(HeaderInput {
        starts_on: field(fields, "starts_on")
            .parse()
            .map_err(|_| "Informe a data inicial do período.".to_owned())?,
        ends_on: field(fields, "ends_on")
            .parse()
            .map_err(|_| "Informe a data final do período.".to_owned())?,
        competence: field(fields, "competence")
            .parse()
            .map_err(|_| "Informe a competência com ano e mês.".to_owned())?,
        kind,
        purpose,
        rhythm,
        schedule_status,
        physical_percent,
        explanation: field(fields, "explanation").trim().replace("\r\n", "\n"),
        evidence,
    })
}

fn parse_command(
    fields: &Fields,
    scope: MeasurementScope,
    id: EntityId,
) -> Result<MeasurementCommand, String> {
    let confirm_clear = field(fields, "confirm_clear") == "1";
    let change = match field(fields, "action") {
        "create" => MeasurementChange::Create {
            header: parse_header(fields)?,
        },
        "edit" => MeasurementChange::Edit {
            header: parse_header(fields)?,
            confirm_clear,
        },
        "transfer" => {
            let invalid_target = || "Selecione uma obra e contrato válidos no destino.".to_owned();
            let (work, contract) = field(fields, "target_scope")
                .split_once(':')
                .ok_or_else(invalid_target)?;
            MeasurementChange::Transfer {
                target: MeasurementScope {
                    work_id: work.parse().map_err(|_| invalid_target())?,
                    contract_id: contract.parse().map_err(|_| invalid_target())?,
                },
                new_measurement_id: field(fields, "new_medicao").parse().map_err(|_| {
                    "Atualize o formulário para iniciar uma nova transferência.".to_owned()
                })?,
                confirm_clear,
            }
        }
        "discard" => MeasurementChange::Discard,
        _ => return Err("Escolha a ação na página de medições.".into()),
    };
    Ok(MeasurementCommand {
        context: form_context(fields)?,
        scope,
        measurement_id: id,
        expected_version: field(fields, "expected_version")
            .parse()
            .map_err(|_| "Atualize a versão da medição antes de salvar.".to_owned())?,
        operation_key: field(fields, "operation_key").to_owned(),
        reason: field(fields, "reason").to_owned(),
        change,
    })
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
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(context) = form_context(&fields) else {
        return bad_input();
    };
    let (Ok(work_id), Ok(contract_id), Ok(id)) = (
        field(&fields, "obra").parse(),
        field(&fields, "contrato").parse(),
        field(&fields, "medicao").parse(),
    ) else {
        return bad_input();
    };
    let scope = MeasurementScope {
        work_id,
        contract_id,
    };
    let creating = field(&fields, "action") == "create";
    let response = match parse_command(&fields, scope, id) {
        Ok(command) => match auth.service().measurement_execute(&token, command).await {
            Ok(receipt) => {
                return Redirect::to(&measurement_url(receipt.scope, receipt.id, None))
                    .into_response();
            }
            Err(e) => match e.kind() {
                AuthErrorKind::InvalidInput => {
                    (StatusCode::UNPROCESSABLE_ENTITY, e.message().to_owned())
                }
                AuthErrorKind::Conflict => (StatusCode::CONFLICT, e.message().to_owned()),
                _ => return application_failure(e),
            },
        },
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, e),
    };
    let (status, message) = response;
    // Uma revisão desatualizada mantém os dados digitados visíveis na
    // versão que a pessoa consultou. Não reaproveitar a revisão corrente.
    let conflict = status == StatusCode::CONFLICT;
    let version = if conflict && !creating {
        field(&fields, "expected_version")
            .parse::<i64>()
            .ok()
            .filter(|v| *v > 0)
    } else {
        None
    };
    let query = MeasurementQuery {
        work_id: Some(work_id),
        contract_id: Some(contract_id),
        measurement_id: (!creating).then_some(id),
        version,
        before: None,
    };
    match auth
        .service()
        .measurement_page_with_context(&token, Some(&context), query)
        .await
    {
        Ok(model) => html_page(
            render(
                &model,
                &NativeMeasurementForm {
                    fields,
                    message: Some(message),
                    keys: keys(),
                    conflict,
                },
            ),
            status,
        ),
        Err(e) if e.kind() == AuthErrorKind::Conflict => {
            match auth
                .service()
                .measurement_page(&token, MeasurementQuery::default())
                .await
            {
                Ok(model) => html_page(
                    render(
                        &model,
                        &NativeMeasurementForm {
                            fields,
                            message: Some(e.message().to_owned()),
                            keys: keys(),
                            conflict: true,
                        },
                    ),
                    StatusCode::CONFLICT,
                ),
                Err(e) => application_failure(e),
            }
        }
        Err(e) => application_failure(e),
    }
}
