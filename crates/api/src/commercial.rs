use crate::{
    auth::{AuthHttp, application_failure, private_headers},
    commercial_pages,
    organizations::private_json,
    projects::{authenticated, bad_input, field, form_context, form_headers, html_page},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_contracts::{commercial::*, reliability::ReliabilityScope};
use canteiro_domain::{
    EntityId, EntityVersion,
    contracts::*,
    quotes::{OfferedItem, ProposalAttachment, SupplierInvitation},
};
use canteiro_web::commercial::CommercialPage;
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::BTreeMap, str::FromStr};

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/privado/contratacao", get(page))
        .route("/privado/contratacao/acao", post(form))
        .route("/api/commercial/context", get(context))
        .route("/api/commercial/command", post(command))
        .route("/api/commercial/quotes/{scope}/{id}", get(quote))
        .route(
            "/api/commercial/quotes/{scope}/{id}/services.csv",
            get(quote_csv),
        )
        .route(
            "/api/commercial/quotes/{scope}/{id}/attachments/{document}/{version}",
            get(quote_attachment),
        )
        .route("/api/commercial/contracts/{scope}", get(contract))
        .layer(DefaultBodyLimit::max(1_048_576))
}

async fn context(auth: Option<Extension<AuthHttp>>, headers: HeaderMap) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    match auth.service().commercial_context(&token).await {
        Ok(result) => private_json(result),
        Err(error) => application_failure(error),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<CommercialCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Ok(Json(input)) = input else {
        return bad_input();
    };
    match auth.service().commercial_execute(&token, input).await {
        Ok(result) => private_json(result),
        Err(error) => application_failure(error),
    }
}

async fn quote(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path((scope, id)): Path<(EntityId, EntityId)>,
    query: Result<Query<ReliabilityScope>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Ok(Query(ctx)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .commercial_quote(&token, &ctx, scope, id)
        .await
    {
        Ok(result) => private_json(result),
        Err(error) => application_failure(error),
    }
}

async fn quote_csv(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path((scope, id)): Path<(EntityId, EntityId)>,
    query: Result<Query<ReliabilityScope>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Ok(Query(ctx)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .commercial_quote(&token, &ctx, scope, id)
        .await
    {
        Ok(QuoteView::Supplier(supplier)) => match supplier.quote.export_csv() {
            Ok(csv) => {
                let mut response = csv.into_response();
                private_headers(&mut response);
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/csv; charset=utf-8"),
                );
                response.headers_mut().insert(
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=servicos-cotacao.csv"),
                );
                response
            }
            Err(_) => bad_input(),
        },
        Ok(QuoteView::Buyer(_)) => bad_input(),
        Err(error) => application_failure(error),
    }
}

async fn quote_attachment(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path((scope, id, document, version)): Path<(EntityId, EntityId, EntityId, EntityVersion)>,
    query: Result<Query<ReliabilityScope>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Ok(Query(ctx)) = query else {
        return bad_input();
    };
    let attachment = ProposalAttachment {
        document_id: document,
        version,
    };
    match auth
        .service()
        .commercial_attachment(&token, &ctx, scope, id, attachment)
        .await
    {
        Ok(download) => crate::documents::download_response(download),
        Err(error) => application_failure(error),
    }
}

async fn contract(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Path(scope): Path<EntityId>,
    query: Result<Query<ReliabilityScope>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Ok(Query(ctx)) = query else {
        return bad_input();
    };
    match auth
        .service()
        .commercial_contract(&token, &ctx, scope)
        .await
    {
        Ok(result) => private_json(result),
        Err(error) => application_failure(error),
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PageQuery {
    kind: Option<CommercialRecordKind>,
    scope_id: Option<EntityId>,
    id: Option<EntityId>,
    table_page: Option<usize>,
}

async fn build_page(
    auth: &AuthHttp,
    token: &str,
    q: PageQuery,
) -> Result<CommercialPage, Box<Response>> {
    let ctx = auth
        .service()
        .commercial_context(token)
        .await
        .map_err(|error| Box::new(application_failure(error)))?;
    match (q.kind, q.scope_id, q.id, &ctx.context) {
        (None, None, None, _) => Ok(commercial_pages::hub(ctx)),
        (Some(CommercialRecordKind::Quote), Some(scope), Some(id), Some(active)) => {
            let view = auth
                .service()
                .commercial_quote(token, active, scope, id)
                .await
                .map_err(|e| Box::new(application_failure(e)))?;
            Ok(commercial_pages::quote(
                ctx,
                scope,
                id,
                view,
                q.table_page.unwrap_or(1),
            ))
        }
        (Some(CommercialRecordKind::Contract), Some(scope), Some(id), Some(active))
            if id == scope =>
        {
            let view = auth
                .service()
                .commercial_contract(token, active, scope)
                .await
                .map_err(|e| Box::new(application_failure(e)))?;
            Ok(commercial_pages::contract(
                ctx,
                scope,
                view,
                q.table_page.unwrap_or(1),
            ))
        }
        _ => Err(Box::new(bad_input())),
    }
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    q: Result<Query<PageQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Ok(Query(q)) = q else {
        return bad_input();
    };
    match build_page(&auth, &token, q).await {
        Ok(page) => html_page(canteiro_web::commercial::page(&page), StatusCode::OK),
        Err(response) => *response,
    }
}

type Fields = BTreeMap<String, String>;
type ParseResult<T> = Result<T, String>;

fn parse<T: FromStr>(s: &str, label: &str) -> ParseResult<T> {
    s.trim()
        .parse()
        .map_err(|_| format!("Confira o campo {label}."))
}
fn required<T: FromStr>(fields: &Fields, key: &str, label: &str) -> ParseResult<T> {
    parse(field(fields, key), label)
}
fn optional<T: FromStr>(fields: &Fields, key: &str, label: &str) -> ParseResult<Option<T>> {
    let s = field(fields, key).trim();
    if s.is_empty() {
        Ok(None)
    } else {
        parse(s, label).map(Some)
    }
}
fn choice<T: DeserializeOwned>(fields: &Fields, key: &str, label: &str) -> ParseResult<T> {
    serde_json::from_value(serde_json::Value::String(field(fields, key).to_owned()))
        .map_err(|_| format!("Selecione uma opção no campo {label}."))
}
fn checked(fields: &Fields, key: &str) -> bool {
    matches!(field(fields, key), "on" | "true" | "1")
}
fn decimal<T: FromStr>(value: &str, label: &str) -> ParseResult<T> {
    // Aceita vírgula decimal ou ponto canônico. Não aceita agrupamentos.
    if value.contains(',') && value.contains('.') {
        return Err(format!("Informe {label} sem separador de milhar."));
    }
    parse(&value.trim().replace(',', "."), label)
}
fn rows<T>(
    value: &str,
    cols: usize,
    limit: usize,
    label: &str,
    row: impl Fn(&[&str]) -> ParseResult<T>,
) -> ParseResult<Vec<T>> {
    let mut out = vec![];
    for (i, line) in value.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<_> = line.split(';').map(str::trim).collect();
        if parts.len() != cols || out.len() >= limit {
            return Err(format!(
                "Confira {label}, linha {}. Use {cols} campos por linha, até {limit} linhas.",
                i + 1
            ));
        }
        out.push(row(&parts).map_err(|e| format!("{label}, linha {}. {e}", i + 1))?);
    }
    Ok(out)
}

fn contract_draft(
    fields: &Fields,
    authority: EntityId,
    ctx: &ReliabilityScope,
) -> ParseResult<ContractDraft> {
    let tenant = parse(&ctx.organization_id, "empresa")?;
    let reference = |id| TenantRef { tenant, id };
    let n = required(fields, "duration", "prazo de execução")?;
    let duration = match field(fields, "term_unit") {
        "days" => TermDuration::Days(n),
        "months" => TermDuration::Months(n),
        "years" => TermDuration::Years(n),
        _ => return Err("Selecione dias, meses ou anos.".into()),
    };
    let retention = field(fields, "retention_percent").trim();
    let adjustment = match field(fields, "adjustment_mode") {
        "none" => AdjustmentPolicy::None,
        mode @ ("per_work" | "per_service") => AdjustmentPolicy::Index {
            mode: if mode == "per_work" {
                AdjustmentMode::PerWork
            } else {
                AdjustmentMode::PerService
            },
            source: field(fields, "index_source").trim().to_owned(),
            price_base_on: required(fields, "price_base_on", "data-base de preço")?,
            reference_on: required(fields, "reference_on", "referência do reajuste")?,
            interval_months: required(fields, "interval_months", "periodicidade do reajuste")?,
            allow_negative: checked(fields, "allow_negative"),
        },
        _ => return Err("Selecione uma política de reajuste.".into()),
    };
    Ok(ContractDraft {
        external_reference: optional(fields, "external_reference", "referência externa")?,
        perspective: choice(fields, "perspective", "receita ou despesa")?,
        kind: choice(fields, "contract_kind", "tipo")?,
        regime: choice(fields, "regime", "regime")?,
        object: field(fields, "object").trim().to_owned(),
        parties: ContractParties {
            client: reference(required(fields, "client_id", "contratante")?),
            contractor: optional(fields, "contractor_id", "contratada")?.map(reference),
        },
        proposal: None,
        accepted_proposal_on: optional(fields, "accepted_proposal_on", "aceite da proposta")?,
        dates: ContractDates {
            signed_on: optional(fields, "signed_on", "assinatura")?,
            valid_from: required(fields, "valid_from", "início da vigência")?,
            valid_to: required(fields, "valid_to", "fim da vigência")?,
            execution: PlannedExecution {
                start_on: required(fields, "start_on", "início da execução prevista")?,
                duration,
                formal_end_on: required(fields, "formal_end_on", "fim da execução prevista")?,
            },
        },
        conditions: field(fields, "conditions").trim().to_owned(),
        documents: rows(field(fields, "documents"), 3, 100, "Documentos", |r| {
            Ok(ContractDocument {
                document: reference(parse(r[0], "identificador do documento")?),
                version: parse(r[1], "versão")?,
                kind: serde_json::from_value(serde_json::Value::String(r[2].to_owned()))
                    .map_err(|_| "Informe um tipo de documento válido.".to_owned())?,
            })
        })?,
        policies: ContractPolicies {
            calendar: choice(fields, "calendar", "calendário")?,
            calculation: Default::default(),
            authority: reference(authority),
            adjustment,
            retention: if retention.is_empty() {
                RetentionPolicy::None
            } else {
                RetentionPolicy::Contractual {
                    percent: decimal(retention, "retenção")?,
                }
            },
            signature: choice(fields, "signature", "assinatura")?,
        },
        work_allocations: rows(field(fields, "works"), 2, 100, "Obras e rateios", |r| {
            Ok(WorkAllocation {
                work: reference(parse(r[0], "obra")?),
                declared_percent: decimal(r[1], "percentual")?,
            })
        })?,
        declared_value: decimal(field(fields, "declared_value"), "valor informado")?,
    })
}

fn input(fields: &Fields) -> ParseResult<CommercialCommand> {
    let context = form_context(fields)?;
    let action = field(fields, "action");
    let scope_id = required(fields, "scope_id", "escopo")?;
    let entity_id = if action == "create_contract" {
        scope_id
    } else {
        required(fields, "entity_id", "registro")?
    };
    let expected_version = optional(fields, "expected_version", "versão atual")?;
    let change = match action {
        "create_quote" => CommercialChange::CreateQuote {
            budget_version: required(fields, "budget_version", "revisão do orçamento")?,
            variation_id: field(fields, "variation_id").trim().to_owned(),
            opens_on: required(fields, "opens_on", "abertura")?,
            closes_on: required(fields, "closes_on", "encerramento")?,
            invitations: rows(
                field(fields, "invitations"),
                2,
                50,
                "Fornecedores convidados",
                |r| {
                    Ok(SupplierInvitation {
                        supplier_id: parse(r[0], "fornecedor")?,
                        actor_id: parse(r[1], "conta do fornecedor")?,
                    })
                },
            )?,
            publish_reference_prices: checked(fields, "publish_reference_prices"),
        },
        "reconfirm_quote" => CommercialChange::ReconfirmQuote {
            budget_version: required(fields, "budget_version", "revisão do orçamento")?,
            opens_on: required(fields, "opens_on", "abertura")?,
            closes_on: required(fields, "closes_on", "encerramento")?,
        },
        "submit_proposal" => CommercialChange::SubmitProposal {
            valid_until: required(fields, "valid_until", "validade da proposta")?,
            lead_time_days: required(fields, "lead_time_days", "prazo em dias")?,
            items: rows(field(fields, "items"), 2, 1000, "Serviços cotados", |r| {
                Ok(OfferedItem {
                    item_id: r[0].into(),
                    unit_price: decimal(r[1], "preço unitário")?,
                })
            })?,
            exclusions: field(fields, "exclusions")
                .lines()
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(str::to_owned)
                .collect(),
            attachments: rows(
                field(fields, "attachments"),
                2,
                20,
                "Documentos anexos",
                |r| {
                    Ok(ProposalAttachment {
                        document_id: parse(r[0], "documento")?,
                        version: parse(r[1], "versão")?,
                    })
                },
            )?,
        },
        "propose_supplier" => CommercialChange::ProposeSupplier {
            proposal_id: required(fields, "proposal_id", "proposta")?,
            acknowledged_exclusions: checked(fields, "acknowledged_exclusions"),
        },
        "select_supplier" => CommercialChange::SelectSupplier,
        "create_contract" => {
            let draft = Box::new(contract_draft(fields, scope_id, &context)?);
            let quote = rows(
                field(fields, "quote_origin"),
                3,
                1,
                "Cotação de origem",
                |r| {
                    Ok(SelectedQuoteRef {
                        scope_id: parse(r[0], "escopo da cotação")?,
                        id: parse(r[1], "cotação")?,
                        version: parse(r[2], "versão")?,
                    })
                },
            )?
            .pop();
            CommercialChange::CreateContract { draft, quote }
        }
        "update_contract" => CommercialChange::UpdateContract {
            draft: Box::new(contract_draft(fields, scope_id, &context)?),
        },
        "bind_budget" => {
            let entries = rows(
                field(fields, "origins"),
                2,
                10000,
                "Origens dos preços",
                |r| Ok((r[0].to_owned(), r[1].to_owned())),
            )?;
            let count = entries.len();
            let origins: BTreeMap<_, _> = entries.into_iter().collect();
            if origins.len() != count {
                return Err("Informe uma origem por serviço.".into());
            }
            let incidences = rows(field(fields, "incidences"), 5, 500, "Incidências", |r| {
                Ok(IncidenceInput {
                    service_id: r[0].into(),
                    version: parse(r[1], "versão da incidência")?,
                    rate: decimal(r[2], "taxa")?,
                    eligible_titles: r[3].split('|').map(str::trim).map(str::to_owned).collect(),
                    allow_percentage_bases: parse(
                        r[4],
                        "inclusão de outras incidências (true ou false)",
                    )?,
                })
            })?;
            CommercialChange::BindBudget {
                budget_scope: required(fields, "budget_scope", "orçamento aprovado")?,
                budget_version: required(fields, "budget_version", "revisão aprovada")?,
                variation_id: field(fields, "variation_id").trim().to_owned(),
                priced_on: required(fields, "priced_on", "data do preço")?,
                origins,
                incidences,
            }
        }
        "formalize" => CommercialChange::Formalize,
        "record_pending" => CommercialChange::RecordPending {
            effective_on: required(fields, "effective_on", "data da pendência")?,
        },
        _ => return Err("A ação não está disponível. Atualize a página.".into()),
    };
    Ok(CommercialCommand {
        context,
        scope_id,
        entity_id,
        expected_version,
        operation_key: field(fields, "operation_key").to_owned(),
        reason: field(fields, "reason").to_owned(),
        change,
    })
}

fn form_page(fields: &Fields) -> PageQuery {
    match field(fields, "action") {
        "create_quote" | "create_contract" => PageQuery::default(),
        action => PageQuery {
            table_page: None,
            kind: Some(match action {
                "reconfirm_quote" | "submit_proposal" | "propose_supplier" | "select_supplier" => {
                    CommercialRecordKind::Quote
                }
                _ => CommercialRecordKind::Contract,
            }),
            scope_id: field(fields, "scope_id").parse().ok(),
            id: field(fields, "entity_id").parse().ok(),
        },
    }
}

async fn redisplay(
    auth: &AuthHttp,
    token: &str,
    fields: &Fields,
    message: String,
    status: StatusCode,
) -> Response {
    let Ok(mut model) = build_page(auth, token, form_page(fields)).await else {
        return bad_input();
    };
    if model.scope.as_ref() == form_context(fields).ok().as_ref()
        && let Some(form) = model
            .forms
            .iter_mut()
            .find(|f| f.action == field(fields, "action"))
    {
        for f in &mut form.fields {
            if let Some(old) = fields.get(&f.name) {
                f.value = old.clone();
            }
        }
        // Não promover uma versão desatualizada a uma confirmação válida.
        form.expected_version = field(fields, "expected_version").parse().ok();
        form.operation_key = field(fields, "operation_key").to_owned();
        if let Ok(entity_id) = field(fields, "entity_id").parse::<EntityId>() {
            form.entity_id = Some(entity_id.to_string());
        }
    }
    model.notice = Some(message);
    html_page(canteiro_web::commercial::page(&model), status)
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
        Ok(h) => h,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let command = match input(&data) {
        Ok(value) => value,
        Err(e) => {
            return redisplay(&auth, &token, &data, e, StatusCode::UNPROCESSABLE_ENTITY).await;
        }
    };
    let scope = command.scope_id;
    let entity = command.entity_id;
    let kind = match command.change {
        CommercialChange::CreateQuote { .. }
        | CommercialChange::ReconfirmQuote { .. }
        | CommercialChange::SubmitProposal { .. }
        | CommercialChange::ProposeSupplier { .. }
        | CommercialChange::SelectSupplier => "quote",
        _ => "contract",
    };
    match auth.service().commercial_execute(&token, command).await {
        Ok(_) => Redirect::to(&format!(
            "/privado/contratacao?kind={kind}&scope_id={scope}&id={entity}"
        ))
        .into_response(),
        Err(error) => {
            let status = match error.kind() {
                canteiro_application::auth::AuthErrorKind::InvalidInput => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
                canteiro_application::auth::AuthErrorKind::Conflict => StatusCode::CONFLICT,
                _ => return application_failure(error),
            };
            redisplay(&auth, &token, &data, error.message().to_owned(), status).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_single_decimal_separator_and_never_guesses_grouping() {
        type Price = canteiro_domain::decimal::UnitPrice;
        for separator in ["11,55", "11.55"] {
            let price = decimal::<Price>(separator, "preço").unwrap();
            assert_eq!(price, "11.55".parse::<Price>().unwrap());
            assert_eq!(serde_json::to_value(price).unwrap(), "11.550000");
        }
        assert_eq!(
            decimal::<Price>("11,550001", "preço").unwrap().to_string(),
            "11.550001"
        );
        assert!(decimal::<Price>("11,5500001", "preço").is_err());
        assert!(decimal::<Price>("1.234,56", "preço").is_err());
        assert!(decimal::<Price>("1,234.56", "preço").is_err());
    }

    #[test]
    fn rejects_invalid_rows_without_applying_an_earlier_row() {
        let result = rows("a;9\nb\nc;6", 2, 5, "Itens", |r| {
            parse::<u32>(r[1], "preço")
        });
        assert!(result.unwrap_err().contains("linha 2"));
        assert!(rows("a;9\nb;8", 2, 1, "Itens", |r| parse::<u32>(r[1], "preço")).is_err());
    }
}
