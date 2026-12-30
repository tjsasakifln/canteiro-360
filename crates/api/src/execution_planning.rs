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
use canteiro_contracts::execution_planning::*;
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion,
    calendar::CalendarPolicy,
    decimal::Percent,
    execution_planning::{
        ExtensionMemo, GroupShares, Milestone, PlanningGroup, PlanningGroupKey,
        PlanningScheduleInput, StageInput, StageItemInput,
    },
};
use canteiro_web::execution_planning::{ACTION, CSV, PAGE, page as render};
use serde::Deserialize;
use std::collections::{BTreeMap, btree_map::Entry};

type Fields = BTreeMap<String, String>;

fn keys() -> [String; 4] {
    std::array::from_fn(|_| uuid::Uuid::new_v4().to_string())
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(form))
        .route(CSV, get(export))
        .route("/api/execution-planning", get(view))
        .route("/api/execution-planning/command", post(command))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
}

#[derive(Default, Deserialize)]
struct Selection {
    contract: Option<EntityId>,
    revision: Option<i64>,
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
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
        .execution_planning_view(&token, None, query.contract, query.revision)
        .await
    {
        Ok(v) => html_page(render(&v, &Fields::new(), None, &keys()), StatusCode::OK),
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
        Err(r) => return *r,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .execution_planning_view(&token, None, query.contract, query.revision)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Json<PlanningCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Ok(Json(input)) = data else {
        return bad_input();
    };
    match auth
        .service()
        .execution_planning_execute(&token, input)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

fn percent(text: &str) -> Result<Percent, String> {
    text.replace(',', ".")
        .parse()
        .map_err(|_| "Informe percentuais sem separador de milhar.".into())
}

fn version(raw: &str) -> Result<i64, String> {
    raw.parse()
        .map_err(|_| "Confira a versão de referência antes de salvar.".into())
}

fn civil_date(raw: &str) -> Result<CivilDate, String> {
    raw.parse()
        .map_err(|_| "Informe as datas do cronograma.".into())
}

fn stage_inputs(data: &Fields, groups: &[PlanningGroup]) -> Result<Vec<StageInput>, String> {
    let mut stages = BTreeMap::<(PlanningGroupKey, String), StageInput>::new();
    let mut i = 0;
    for g in groups {
        for item in &g.services {
            let stage = field(data, &format!("stage_{i}")).trim();
            if stage.is_empty() {
                return Err(format!(
                    "Indique a etapa de cada serviço. Falta preencher o serviço {}.",
                    item.code
                ));
            }
            let acceptance = field(data, &format!("acceptance_{i}")).trim();
            let weight = field(data, &format!("weight_{i}")).trim();
            let input = StageItemInput {
                service_id: item.id.clone(),
                internal_percent: if weight.is_empty() {
                    None
                } else {
                    Some(percent(weight)?)
                },
            };
            match stages.entry((g.key.clone(), stage.to_owned())) {
                Entry::Vacant(e) => {
                    e.insert(StageInput {
                        group: g.key.clone(),
                        name: stage.to_owned(),
                        acceptance: acceptance.to_owned(),
                        items: vec![input],
                    });
                }
                Entry::Occupied(mut e) => {
                    let e = e.get_mut();
                    if !acceptance.is_empty()
                        && !e.acceptance.is_empty()
                        && acceptance != e.acceptance
                    {
                        return Err(format!(
                            "A etapa {stage} precisa de um único critério de aceite no grupo {}.",
                            g.key.group
                        ));
                    }
                    if e.acceptance.is_empty() {
                        e.acceptance = acceptance.to_owned();
                    }
                    e.items.push(input);
                }
            }
            i += 1;
        }
    }
    Ok(stages.into_values().collect())
}

fn proposed_schedule(
    data: &Fields,
    groups: &[PlanningGroup],
) -> Result<PlanningScheduleInput, String> {
    let calendar = match field(data, "calendar") {
        "civil" => CalendarPolicy::Civil,
        "fixed" => CalendarPolicy::FixedDays,
        _ => return Err("Selecione a regra de calendário.".into()),
    };
    let doc = field(data, "extension_document").trim();
    let memo = field(data, "memory").trim();
    let extension = if doc.is_empty() && memo.is_empty() {
        None
    } else {
        let (d, v) = doc
            .split_once('@')
            .ok_or("Selecione a versão do documento formal.")?;
        Some(ExtensionMemo {
            document_id: d.parse().map_err(|_| "Selecione um documento válido.")?,
            document_version: v
                .parse::<i64>()
                .ok()
                .and_then(|n| EntityVersion::new(n).ok())
                .ok_or("Confira a versão do documento.")?,
            memory: memo.to_owned(),
        })
    };
    let milestones = field(data, "milestones")
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(|line| {
            let (on, name) = line
                .split_once(' ')
                .ok_or("Separe a data e o título de cada marco com espaço.")?;
            Ok(Milestone {
                name: name.trim().to_owned(),
                on: civil_date(on)?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(PlanningScheduleInput {
        starts_on: civil_date(field(data, "starts_on"))?,
        ends_on: civil_date(field(data, "ends_on"))?,
        effective_on: civil_date(field(data, "effective_on"))?,
        calendar,
        groups: groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                Ok(GroupShares {
                    group: g.key.clone(),
                    percentages: field(data, &format!("shares_{i}"))
                        .split_whitespace()
                        .map(percent)
                        .collect::<Result<_, String>>()?,
                })
            })
            .collect::<Result<_, String>>()?,
        milestones,
        extension,
    })
}

fn form_command(data: &Fields, detail: &PlanningDetail) -> Result<PlanningCommand, String> {
    let change = match field(data, "action") {
        "global" => PlanningChange::SaveGlobalPlan {
            expected_plan_version: {
                let v = field(data, "expected_plan_version");
                if v.is_empty() {
                    None
                } else {
                    Some(version(v)?)
                }
            },
            stages: stage_inputs(data, &detail.groups)?,
        },
        "original" => PlanningChange::CreateOriginalSchedule,
        "propose" => PlanningChange::ProposeSchedule {
            expected_schedule_version: version(field(data, "basis_revision"))?,
            schedule: proposed_schedule(data, &detail.groups)?,
        },
        "approve" => PlanningChange::ApproveSchedule {
            schedule_version: version(field(data, "basis_revision"))?,
        },
        _ => return Err("Escolha o que deseja fazer no planejamento.".into()),
    };
    Ok(PlanningCommand {
        context: form_context(data)?,
        contract_id: detail.id,
        expected_contract_version: version(field(data, "expected_contract_version"))?,
        operation_key: field(data, "operation_key").to_owned(),
        reason: field(data, "reason").to_owned(),
        change,
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(data)) = data else {
        return bad_input();
    };
    let headers = match form_headers(headers, &data) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Ok(contract) = field(&data, "contract_id").parse::<EntityId>() else {
        return bad_input();
    };
    let Ok(form_context) = form_context(&data) else {
        return bad_input();
    };
    let key = keys();
    // Primeiro carrega o contexto sem dados contratuais, para que uma mudança
    // de empresa preserve o preenchimento sem procurar o contrato na nova.
    let context = match auth
        .service()
        .execution_planning_view(&token, None, None, None)
        .await
    {
        Ok(c) => c,
        Err(e) => return application_failure(e),
    };
    if context.context.as_ref() != Some(&form_context) {
        return html_page(render(&context, &data, None, &key), StatusCode::CONFLICT);
    }
    let model = match auth
        .service()
        .execution_planning_view(&token, Some(&form_context), Some(contract), None)
        .await
    {
        Ok(v) => v,
        Err(e) => return application_failure(e),
    };
    let Some(detail) = model.detail.as_ref() else {
        return bad_input();
    };
    let input = match form_command(&data, detail) {
        Ok(v) => v,
        Err(e) => {
            return html_page(
                render(&model, &data, Some(&e), &key),
                StatusCode::UNPROCESSABLE_ENTITY,
            );
        }
    };
    match auth
        .service()
        .execution_planning_execute(&token, input)
        .await
    {
        Ok(_) => Redirect::to(&format!("{PAGE}?contract={contract}")).into_response(),
        Err(error) => {
            let status = match error.kind() {
                canteiro_application::auth::AuthErrorKind::InvalidInput => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
                canteiro_application::auth::AuthErrorKind::Conflict => StatusCode::CONFLICT,
                _ => return application_failure(error),
            };
            html_page(render(&model, &data, Some(error.message()), &key), status)
        }
    }
}

fn csv_text(value: &str) -> String {
    use canteiro_domain::budget_csv::safe;
    let value = if !safe(value) || value.starts_with(['\t', '\r', '\n']) {
        let quoted = format!("'{value}");
        if safe(&quoted) {
            quoted
        } else {
            // Mantém controles invisíveis legíveis sem entregá-los ativos à planilha.
            format!("'{}", value.escape_default())
        }
    } else {
        value.into()
    };
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn schedule_csv(detail: &PlanningDetail, selected: &ScheduleView) -> String {
    let schedule = &selected.schedule;
    let calendar = match schedule.calendar {
        CalendarPolicy::Civil => "Mensal civil",
        CalendarPolicy::FixedDays => "Blocos de 30 dias",
    };
    let mut out = String::from(
        "tipo,versao,situacao,calendario,obra,grupo,periodo,inicio,fim,percentual,valor,marco\r\n",
    );
    use std::fmt::Write;
    let status = if selected.approved_at.is_some() {
        "aprovado"
    } else {
        "proposta"
    };
    let calendar = csv_text(calendar);
    for g in &schedule.groups {
        for (i, (p, rates)) in schedule.periods.iter().zip(&g.periods).enumerate() {
            let _ = writeln!(
                out,
                "periodo,{},{},{},{},{},{},{},{},{},{},\r",
                selected.version,
                status,
                calendar,
                csv_text(
                    detail
                        .work_names
                        .get(&g.key.work_id)
                        .map(String::as_str)
                        .unwrap_or("Obra contratada")
                ),
                csv_text(&g.key.group),
                i + 1,
                p.starts_on,
                p.ends_on,
                rates.percentage,
                rates.amount
            );
        }
    }
    for milestone in &schedule.milestones {
        let _ = writeln!(
            out,
            "marco,{},{},{},,,,{},,,,{}\r",
            selected.version,
            status,
            calendar,
            milestone.on,
            csv_text(&milestone.name)
        );
    }
    out
}

async fn export(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Ok(Query(Selection {
        contract: Some(id),
        revision: Some(revision),
    })) = query
    else {
        return bad_input();
    };
    let model = match auth
        .service()
        .execution_planning_view(&token, None, Some(id), Some(revision))
        .await
    {
        Ok(v) => v,
        Err(e) => return application_failure(e),
    };
    let Some(detail) = model.detail else {
        return bad_input();
    };
    let Some(selected) = detail.selected_schedule.as_ref() else {
        return bad_input();
    };
    let mut response = schedule_csv(&detail, selected).into_response();
    private_headers(&mut response);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=cronograma-contratual.csv"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_do_not_execute_input_as_a_formula() {
        assert_eq!(csv_text(" =1+1"), "\"' =1+1\"");
        assert_eq!(csv_text("\u{200b}=1+1"), "\"'\\u{200b}=1+1\"");
        assert_eq!(csv_text("a,\"b"), "\"a,\"\"b\"");
        assert!(percent("7,123456").is_ok());
        assert!(percent("1.000,01").is_err());
    }
}
