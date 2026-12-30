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
use canteiro_contracts::{
    forms::{DecimalKind, parse_decimal_pt_br},
    measurement_records::MeasurementScope,
    measurement_workbench::*,
};
use canteiro_domain::{EntityId, measurement_calculation::AccumulatedInput};
use leptos::prelude::LeptosOptions;
use serde::Deserialize;
use std::{collections::BTreeMap, str::FromStr};

const PATH: &str = "/privado/medicoes/quantidades";
type Fields = BTreeMap<String, String>;

#[derive(Clone)]
struct BrowserOptions(LeptosOptions);

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    obra: EntityId,
    contrato: EntityId,
    medicao: EntityId,
    pagina: Option<usize>,
}

impl Selection {
    fn scope(self) -> MeasurementScope {
        MeasurementScope {
            work_id: self.obra,
            contract_id: self.contrato,
        }
    }
    fn url(self) -> String {
        format!(
            "{PATH}?contrato={}&obra={}&medicao={}&pagina={}#resultado",
            self.contrato,
            self.obra,
            self.medicao,
            self.pagina.unwrap_or(1)
        )
    }
}

pub(crate) fn routes<S: Clone + Send + Sync + 'static>(options: LeptosOptions) -> Router<S> {
    Router::new()
        .route(PATH, get(page))
        .route("/privado/medicoes/quantidades/acao", post(form))
        .route("/api/measurements/workbench", get(workspace))
        .route("/api/measurements/workbench/preview", post(preview))
        .route("/api/measurements/workbench/confirm", post(confirm))
        .layer(Extension(BrowserOptions(options)))
        .layer(DefaultBodyLimit::max(256_000))
}

async fn workspace(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    q: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = q else { return bad_input() };
    match auth
        .service()
        .measurement_workbench(&token, q.scope(), q.medicao)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn preview(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<WorkbenchCommand>, JsonRejection>,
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
        .measurement_workbench_preview(&token, &command)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn confirm(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<WorkbenchConfirmation>, JsonRejection>,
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
        .measurement_workbench_confirm(&token, command)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    Extension(options): Extension<BrowserOptions>,
    headers: HeaderMap,
    q: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(q)) = q else { return bad_input() };
    render(
        (&auth, &token),
        q,
        options,
        &Fields::new(),
        None,
        (None, StatusCode::OK),
    )
    .await
}

async fn render(
    (auth, token): (&AuthHttp, &str),
    q: Selection,
    options: BrowserOptions,
    data: &Fields,
    preview: Option<&WorkbenchPreview>,
    outcome: (Option<String>, StatusCode),
) -> Response {
    match auth
        .service()
        .measurement_workbench(token, q.scope(), q.medicao)
        .await
    {
        Ok(c) => {
            let preview = preview.filter(|_| {
                c.editable
                    && field(data, "expected_version").parse::<i64>().ok() == Some(c.version)
                    && form_context(data).is_ok_and(|p| {
                        p.organization_id == c.context.organization_id
                            && p.context_version == c.context.context_version
                    })
            });
            let entry = canteiro_web::measurement_workbench::PageInput {
                page: q.pagina.unwrap_or(1),
                fields: data,
                notice: outcome.0,
                preview,
                fresh_key: &uuid::Uuid::new_v4().to_string(),
                group_key: &uuid::Uuid::new_v4().to_string(),
            };
            html_page(
                canteiro_web::measurement_workbench::page(&c, entry, options.0),
                outcome.1,
            )
        }
        Err(e) => application_failure(e),
    }
}

fn parse<T: FromStr>(input: &str, label: &str) -> Result<T, String> {
    input
        .trim()
        .parse()
        .map_err(|_| format!("Confira {label}."))
}

fn amount<T: FromStr>(input: &str, kind: DecimalKind, label: &str) -> Result<T, String> {
    let v = parse_decimal_pt_br(input, kind).map_err(|e| e.message)?;
    parse(&v.canonical, label)
}

fn selection(data: &Fields) -> Result<Selection, String> {
    Ok(Selection {
        obra: parse(field(data, "obra"), "a obra")?,
        contrato: parse(field(data, "contrato"), "o contrato")?,
        medicao: parse(field(data, "medicao"), "a medição")?,
        pagina: Some(parse(field(data, "pagina"), "a página")?),
    })
}

fn command(data: &Fields, q: Selection) -> Result<WorkbenchCommand, String> {
    let mut edits = Vec::new();
    let group = match field(data, "mode") {
        "group" => Some(GroupEntry {
            group: field(data, "group").to_owned(),
            accumulated: amount(
                field(data, "group_pct"),
                DecimalKind::Percent,
                "o percentual do grupo",
            )?,
        }),
        "lines" => {
            for (key, id) in data {
                let Some(suffix) = key.strip_prefix("id_") else {
                    continue;
                };
                let index: usize = parse(suffix, "a posição da linha")?;
                if index >= canteiro_web::measurement_workbench::DRAFT_PAGE_SIZE {
                    return Err("Confira as linhas da página atual.".into());
                }
                let qty = field(data, &format!("qty_{index}")).trim();
                let pct = field(data, &format!("pct_{index}")).trim();
                let accumulated = match (qty.is_empty(), pct.is_empty()) {
                    (true, true) => None,
                    (false, false) => {
                        return Err(
                            "Preencha quantidade ou percentual em cada linha, nunca os dois."
                                .into(),
                        );
                    }
                    (false, true) => Some(AccumulatedInput::Quantity {
                        value: amount(qty, DecimalKind::Quantity, "a quantidade acumulada")?,
                        unit: parse(
                            field(data, &format!("unit_{index}")),
                            "a unidade do serviço",
                        )?,
                    }),
                    (true, false) => Some(AccumulatedInput::Percent {
                        value: amount(pct, DecimalKind::Percent, "o percentual acumulado")?,
                    }),
                };
                edits.push(AmountEdit {
                    id: id.clone(),
                    accumulated,
                });
            }
            None
        }
        _ => return Err("Escolha edição por item ou por grupo.".into()),
    };
    Ok(WorkbenchCommand {
        context: form_context(data)?,
        scope: q.scope(),
        measurement: q.medicao,
        expected_version: parse(field(data, "expected_version"), "a revisão da medição")?,
        operation_key: field(data, "operation_key").to_owned(),
        reason: field(data, "reason").to_owned(),
        edits,
        group,
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    Extension(options): Extension<BrowserOptions>,
    headers: HeaderMap,
    body: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(data)) = body else {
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
    let Ok(q) = selection(&data) else {
        return bad_input();
    };
    let cmd = match command(&data, q) {
        Ok(v) => v,
        Err(e) => {
            return render(
                (&auth, &token),
                q,
                options,
                &data,
                None,
                (Some(e), StatusCode::UNPROCESSABLE_ENTITY),
            )
            .await;
        }
    };
    let error = match field(&data, "action") {
        "preview" => match auth
            .service()
            .measurement_workbench_preview(&token, &cmd)
            .await
        {
            Ok(value) => {
                return render(
                    (&auth, &token),
                    q,
                    options,
                    &data,
                    Some(&value),
                    (None, StatusCode::OK),
                )
                .await;
            }
            Err(e) => e,
        },
        "save" => match auth
            .service()
            .measurement_workbench_confirm(
                &token,
                WorkbenchConfirmation {
                    command: cmd,
                    confirmation: field(&data, "confirmation").to_owned(),
                },
            )
            .await
        {
            Ok(_) => return Redirect::to(&q.url()).into_response(),
            Err(e) => e,
        },
        _ => return bad_input(),
    };
    let status = match error.kind() {
        AuthErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
        AuthErrorKind::Conflict => StatusCode::CONFLICT,
        _ => return application_failure(error),
    };
    render(
        (&auth, &token),
        q,
        options,
        &data,
        None,
        (Some(error.message().to_owned()), status),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_never_guesses_mode_or_rounds() {
        let identifier = "12cae090-aa02-4c41-8125-d1252653ed30";
        let q = Selection {
            obra: identifier.parse().unwrap(),
            contrato: identifier.parse().unwrap(),
            medicao: identifier.parse().unwrap(),
            pagina: Some(1),
        };
        let mut fields = BTreeMap::from([
            ("mode".into(), "lines".into()),
            ("id_0".into(), "E-01".into()),
            ("qty_0".into(), "2,000001".into()),
            ("unit_0".into(), "un".into()),
            ("expected_version".into(), "2".into()),
            ("organization_id".into(), identifier.into()),
            ("context_version".into(), "1".into()),
        ]);
        assert!(matches!(
            command(&fields, q).unwrap().edits[0].accumulated,
            Some(AccumulatedInput::Quantity { .. })
        ));
        fields.insert("pct_0".into(), "20".into());
        assert!(command(&fields, q).is_err());
        fields.remove("pct_0");
        fields.insert("qty_0".into(), "2,0000001".into());
        assert!(command(&fields, q).is_err());
    }
}
