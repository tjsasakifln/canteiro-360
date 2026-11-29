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
    pre_amendments::*,
};
use canteiro_domain::{
    EntityId, EntityVersion,
    contracts::ContractRegime,
    measurement_review::{CommissionAssignment, CommissionRole, EvidenceDocument},
    pre_amendments::*,
};
use canteiro_web::pre_amendments::{ACTION, PAGE, link, page as render};
use serde::Deserialize;
use std::{collections::BTreeMap, str::FromStr};
type Fields = BTreeMap<String, String>;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route("/api/pre-amendments", get(view))
        .route("/api/pre-amendments/command", post(command))
        .layer(DefaultBodyLimit::max(480_000))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    contrato: Option<EntityId>,
    proposta: Option<EntityId>,
}

async fn page(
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
        .pre_amendment_page(&token, None, q.contrato, q.proposta)
        .await
    {
        Ok(data) => html_page(render(&data, &Fields::new(), None, &keys()), StatusCode::OK),
        Err(e) => application_failure(e),
    }
}

async fn view(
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
        .pre_amendment_page(&token, None, q.contrato, q.proposta)
        .await
    {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}
async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    c: Result<Json<AmendmentCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(c)) = c else { return bad_input() };
    match auth.service().pre_amendment_execute(&token, c).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}
fn keys() -> Vec<String> {
    (0..126).map(|_| uuid::Uuid::new_v4().to_string()).collect()
}
fn parsed<T: FromStr>(text: &str, label: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("Confira {label}."))
}
fn optional<T: FromStr>(text: &str, label: &str) -> Result<Option<T>, String> {
    if text.is_empty() {
        Ok(None)
    } else {
        parsed(text, label).map(Some)
    }
}
fn num<T: FromStr>(text: &str, kind: DecimalKind, label: &str, signed: bool) -> Result<T, String> {
    let (negative, body) = if signed {
        (
            text.starts_with('-'),
            text.strip_prefix('-').unwrap_or(text),
        )
    } else {
        (false, text)
    };
    let v =
        parse_decimal_pt_br(body, kind).map_err(|e| format!("Confira {label}. {}", e.message))?;
    parsed(
        &format!("{}{}", if negative { "-" } else { "" }, v.canonical),
        label,
    )
}
fn doc(raw: &str) -> Result<EvidenceDocument, String> {
    let (id, v) = raw
        .split_once(':')
        .ok_or_else(|| "Selecione a versão do documento.".to_owned())?;
    Ok(EvidenceDocument {
        id: parsed(id, "o documento")?,
        version: parsed(v, "a revisão do documento")?,
    })
}
fn limit(raw: &str, max: usize) -> Result<usize, String> {
    let value = parsed::<usize>(raw, "as linhas do formulário")?;
    if value > max {
        Err("Divida a alteração em grupos menores e confira o preenchimento.".into())
    } else {
        Ok(value)
    }
}
fn parse_policy(f: &Fields) -> Result<ChangePolicy, String> {
    let regime = match field(f, "regime") {
        "unit_price" => ContractRegime::UnitPrice,
        "global_price" => ContractRegime::GlobalPrice,
        "direct_administration" => ContractRegime::DirectAdministration,
        _ => return Err("Confira o regime do contrato.".into()),
    };
    let rules = Route::ALL
        .into_iter()
        .map(|route| {
            let value = |key| field(f, &format!("{}_{}", route.key(), key));
            let amount = value("amount");
            let percent = value("percent");
            Ok(RouteRule {
                route,
                second_from_amount: if amount.is_empty() {
                    None
                } else {
                    Some(num(
                        amount,
                        DecimalKind::Money,
                        "o valor de nova alçada",
                        false,
                    )?)
                },
                second_from_percent: if percent.is_empty() {
                    None
                } else {
                    Some(num(
                        percent,
                        DecimalKind::Percent,
                        "o percentual de nova alçada",
                        false,
                    )?)
                },
                second_from_days: optional(value("days"), "os dias de nova alçada")?,
                always_two: value("two") == "yes",
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(ChangePolicy { regime, rules })
}

fn group(f: &Fields, i: usize) -> Result<Option<GroupChange>, String> {
    let prefix = format!("g_{i}");
    let value = |key| field(f, &format!("{prefix}_{key}"));
    let rows = limit(value("count"), 500)?;
    let mut lines = Vec::new();
    for j in 0..rows {
        let prefix = format!("{prefix}_{j}");
        let line = |key| field(f, &format!("{prefix}_{key}"));
        let kind = line("kind");
        if kind.is_empty() {
            continue;
        }
        let service = line("service").to_owned();
        lines.push(match kind {
            "delta" => LineChange::Quantity {
                service,
                entry: QuantityEntry::Delta(num(
                    line("amount"),
                    DecimalKind::Quantity,
                    "o delta da quantidade",
                    true,
                )?),
            },
            "result" => LineChange::Quantity {
                service,
                entry: QuantityEntry::Result(num(
                    line("amount"),
                    DecimalKind::Quantity,
                    "a quantidade resultante",
                    false,
                )?),
            },
            "continuous" => LineChange::Continuous {
                service,
                basis_from: parsed(line("from"), "o início da base contínua")?,
                basis_to: parsed(line("to"), "o fim da base contínua")?,
            },
            _ => return Err("Informe como a quantidade ou o prazo deve mudar.".into()),
        });
    }
    for n in 0..limit(value("new_count"), 30)? {
        if let Some(service) = new_service(f, &format!("{prefix}_new_{n}"))? {
            lines.push(LineChange::NewService(service));
        }
    }
    if lines.is_empty() {
        return Ok(None);
    }
    Ok(Some(GroupChange {
        work: parsed(value("work"), "a obra do grupo")?,
        group: value("name").to_owned(),
        location: value("location").to_owned(),
        reason: value("reason").to_owned(),
        solution: value("solution").to_owned(),
        consequences: value("consequences").to_owned(),
        lines,
    }))
}

fn new_service(f: &Fields, prefix: &str) -> Result<Option<NewService>, String> {
    let new = |key: &str| field(f, &format!("{prefix}_{key}"));
    let code = new("code");
    if code.is_empty()
        && new("description").is_empty()
        && new("quantity").is_empty()
        && new("price").is_empty()
    {
        return Ok(None);
    }
    let mut components = Vec::new();
    let count = limit(new("components"), 25)?;
    for n in 0..count {
        let label = new(&format!("component_label_{n}"));
        let amount = new(&format!("component_amount_{n}"));
        if !label.is_empty() || !amount.is_empty() {
            components.push(PriceComponent {
                label: label.to_owned(),
                unit_amount: num(
                    amount,
                    DecimalKind::UnitPrice,
                    "o valor do componente",
                    false,
                )?,
            });
        }
    }
    Ok(Some(NewService {
        code: code.into(),
        description: new("description").into(),
        unit: parsed(new("unit"), "a unidade")?,
        quantity: num(
            new("quantity"),
            DecimalKind::Quantity,
            "a quantidade do novo serviço",
            false,
        )?,
        unit_price: num(
            new("price"),
            DecimalKind::UnitPrice,
            "o preço unitário",
            false,
        )?,
        priced_on: parsed(new("on"), "a data do preço do novo serviço")?,
        index_source: (!new("index").is_empty()).then(|| new("index").to_owned()),
        components,
    }))
}

fn proposal(f: &Fields) -> Result<ProposalInput, String> {
    let mut groups = Vec::new();
    for i in 0..limit(field(f, "group_count"), 600)? {
        if let Some(g) = group(f, i)? {
            groups.push(g);
        }
    }
    let mut execution = Vec::new();
    for i in 0..limit(field(f, "work_count"), 120)? {
        let date = field(f, &format!("term_to_{i}"));
        if !date.is_empty() {
            execution.push(DeadlineChange {
                work: parsed(field(f, &format!("term_work_{i}")), "a obra do novo prazo")?,
                new_execution_end: parsed(date, "o término proposto")?,
            });
        }
    }
    let validity = optional(field(f, "validity"), "a nova data de fim da vigência")?;
    let time = if !execution.is_empty() || validity.is_some() {
        let schedule = field(f, "schedule");
        Some(TimeChange {
            execution,
            new_valid_until: validity,
            reason: field(f, "term_reason").to_owned(),
            memory: doc(field(f, "term_memory"))?,
            updated_schedule: if schedule.is_empty() {
                None
            } else {
                Some(doc(schedule)?)
            },
        })
    } else {
        None
    };
    let documents = (0..limit(field(f, "document_count"), 30)?)
        .filter_map(|i| {
            let value = field(f, &format!("document_{i}"));
            (!value.is_empty()).then(|| doc(value))
        })
        .collect::<Result<_, _>>()?;
    Ok(ProposalInput {
        on: parsed(field(f, "on"), "a data da proposta")?,
        title: field(f, "title").to_owned(),
        reason: field(f, "reason").to_owned(),
        declared_delta: num(
            field(f, "declared"),
            DecimalKind::Money,
            "o saldo informado",
            true,
        )?,
        groups,
        time,
        documents,
    })
}

fn native_change(f: &Fields, id: Option<EntityId>) -> Result<AmendmentChange, String> {
    let expected = || parsed(field(f, "expected"), "a revisão da proposta");
    let target = || id.ok_or_else(|| "Selecione a proposta.".to_owned());
    Ok(match field(f, "action") {
        "open" => AmendmentChange::Open {
            proposal: proposal(f)?,
        },
        "edit" => AmendmentChange::Edit {
            id: target()?,
            expected: expected()?,
            proposal: proposal(f)?,
        },
        "vary" => AmendmentChange::Vary {
            id: target()?,
            expected: expected()?,
        },
        "submit" => AmendmentChange::Submit {
            id: target()?,
            expected: expected()?,
        },
        "approve" | "reject" => {
            let (grant, ver) = field(f, "grant")
                .split_once(':')
                .ok_or_else(|| "Selecione o vínculo autorizado.".to_owned())?;
            AmendmentChange::Decide {
                id: target()?,
                expected: expected()?,
                grant: parsed(grant, "o vínculo")?,
                grant_version: parsed(ver, "a revisão do vínculo")?,
                approve: field(f, "action") == "approve",
                reason: field(f, "decision_reason").to_owned(),
            }
        }
        "configure" => AmendmentChange::Configure {
            expected: optional(field(f, "policy_version"), "a revisão da política")?,
            policy: parse_policy(f)?,
            reason: field(f, "policy_reason").to_owned(),
        },
        "commission" => {
            let include_consultant = field(f, "include_consultant") == "yes";
            let contractor = if field(f, "commission_direct") == "yes" {
                CommissionRole::DirectExecution
            } else {
                CommissionRole::Contractor
            };
            let roles = [
                Some(CommissionRole::Oversight),
                Some(contractor),
                include_consultant.then_some(CommissionRole::Consultant),
            ];
            let members = roles
                .into_iter()
                .flatten()
                .map(|role| commission_seat(f, role))
                .collect::<Result<_, _>>()?;
            AmendmentChange::ConfigureCommission {
                work: parsed(field(f, "commission_work"), "a obra da comissão")?,
                expected: optional(field(f, "commission_version"), "a revisão da comissão")?,
                include_consultant,
                members,
                reason: field(f, "commission_reason").to_owned(),
            }
        }
        _ => return Err("Selecione a ação desta proposta.".into()),
    })
}

fn commission_seat(f: &Fields, role: CommissionRole) -> Result<CommissionAssignment, String> {
    let at = |s| field(f, &format!("seat_{}_{s}", role.key()));
    let (id, v) = at("art")
        .split_once(':')
        .ok_or_else(|| format!("Informe a responsabilidade para {}.", role.label()))?;
    Ok(CommissionAssignment {
        role,
        account: optional(at("account"), "a conta da pessoa designada")?,
        responsibility: parsed(id, "a responsabilidade da função")?,
        responsibility_version: parsed(v, "a revisão da responsabilidade")?,
        appointment: doc(at("appointment"))?,
        starts_on: parsed(at("start"), "o início da atuação")?,
        ends_on: parsed(at("end"), "o fim da atuação")?,
        function: at("function").to_owned(),
    })
}

async fn native(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(f)) = data else {
        return bad_input();
    };
    let headers = match form_headers(headers, &f) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(context) = form_context(&f) else {
        return bad_input();
    };
    let Ok(contract) = parsed::<EntityId>(field(&f, "contract"), "o contrato") else {
        return bad_input();
    };
    let Ok(id) = optional::<EntityId>(field(&f, "id"), "a proposta") else {
        return bad_input();
    };
    let data = (|| {
        Ok(AmendmentCommand {
            context: context.clone(),
            contract,
            contract_version: parsed::<EntityVersion>(
                field(&f, "contract_version"),
                "a revisão do contrato",
            )?,
            operation_key: field(&f, "operation_key").into(),
            change: native_change(&f, id)?,
        })
    })();
    let (message, status) = match data {
        Ok(command) => match auth.service().pre_amendment_execute(&token, command).await {
            Ok(out) => return Redirect::to(&link(contract, out.id)).into_response(),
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
        .pre_amendment_page(&token, Some(&context), Some(contract), id)
        .await
    {
        Ok(data) => html_page(render(&data, &f, Some(&message), &keys()), status),
        Err(e) => application_failure(e),
    }
}
