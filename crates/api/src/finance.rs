use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, html_page},
    record_form::{Fields, Refusal, Submission, new_key, refusal, submission},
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
use canteiro_contracts::{finance::*, forms::DecimalKind};
use canteiro_domain::{
    EntityId,
    decimal::{Money, Percent},
    finance::{DeductionInput, DeductionKind, DirectCommitment, OriginAllocation, WorkShare},
};
use canteiro_web::finance::{ACTION, PAGE, RATES, SHARES, link, page as render};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PAGE, get(page))
        .route(ACTION, post(native))
        .route("/api/finance", get(view))
        .route("/api/finance/command", post(command))
        .layer(DefaultBodyLimit::max(200_000))
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    registro: Option<EntityId>,
    titulo: Option<EntityId>,
}

async fn load(
    auth: Option<Extension<AuthHttp>>,
    headers: &HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Result<(FinancePage, Option<EntityId>), Box<Response>> {
    let (auth, token) = authenticated(auth, headers, false)?;
    let Ok(Query(query)) = query else {
        return Err(Box::new(bad_input()));
    };
    let data = auth
        .service()
        .finance_page(&token, None, query.registro)
        .await
        .map_err(|e| Box::new(application_failure(e)))?;
    Ok((data, query.titulo))
}
async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    match load(auth, &headers, query).await {
        Ok((data, title)) => html_page(
            render(&data, title, &Fields::new(), None, &new_key),
            StatusCode::OK,
        ),
        Err(e) => *e,
    }
}
async fn view(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Selection>, QueryRejection>,
) -> Response {
    match load(auth, &headers, query).await {
        Ok((data, _)) => private_json(data),
        Err(e) => *e,
    }
}
async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    body: Result<Json<FinanceCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(command)) = body else {
        return bad_input();
    };
    match auth.service().finance_execute(&token, command).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn money(s: &Submission, name: &str, label: &str) -> Result<Money, String> {
    s.decimal(name, DecimalKind::Money, label)
}
fn blank(s: &Submission, name: &str) -> bool {
    s.text(name).trim().is_empty()
}

fn allocations(s: &Submission) -> Result<Vec<OriginAllocation>, String> {
    let mut out = Vec::new();
    for i in 0..s.count("origins", 500)? {
        let amount = format!("amount_{i}");
        if !blank(s, &amount) {
            out.push(OriginAllocation {
                origin: s.parse(&format!("origin_{i}"), "a origem")?,
                amount: money(s, &amount, "o valor usado de cada origem")?,
            });
        }
    }
    Ok(out)
}

fn deductions(s: &Submission) -> Result<Vec<DeductionInput>, String> {
    let mut out = Vec::new();
    for i in 0..RATES {
        let name = |part: &str| format!("rate_{part}_{i}");
        let parts = ["kind", "nature", "base", "rate"].map(|p| blank(s, &name(p)));
        if parts.iter().all(|b| *b) {
            continue;
        }
        if parts.iter().any(|b| *b) {
            return Err("Complete natureza, identificação, base e taxa de cada retenção.".into());
        }
        out.push(DeductionInput::Rate {
            kind: match s.text(&name("kind")) {
                "tax" => DeductionKind::Tax,
                "retention" => DeductionKind::Retention,
                _ => return Err("Escolha a natureza da retenção.".into()),
            },
            nature: s.owned(&name("nature")),
            base: money(s, &name("base"), "a base da retenção")?,
            rate: s.decimal(&name("rate"), DecimalKind::Percent, "a taxa da retenção")?,
        });
    }
    for i in 0..s.count("credits", 500)? {
        let amount = format!("credit_amount_{i}");
        if blank(s, &amount) {
            continue;
        }
        let (kind, source) = s
            .text(&format!("credit_{i}"))
            .split_once(':')
            .ok_or("Selecione o crédito novamente.")?;
        out.push(DeductionInput::Source {
            kind: match kind {
                "credit" => DeductionKind::Credit,
                "advance" => DeductionKind::Advance,
                _ => return Err("Selecione o crédito novamente.".into()),
            },
            source: source
                .parse()
                .map_err(|_| "Selecione o crédito novamente.")?,
            requested: money(s, &amount, "o valor a abater")?,
        });
    }
    Ok(out)
}

fn shares(s: &Submission) -> Result<Vec<WorkShare>, String> {
    let mut out = Vec::new();
    for i in 0..SHARES {
        let (work, percent) = (format!("share_work_{i}"), format!("share_percent_{i}"));
        if blank(s, &work) && blank(s, &percent) {
            continue;
        }
        out.push(WorkShare {
            work: s.parse(&work, "a obra do rateio")?,
            percent: s.decimal::<Percent>(
                &percent,
                DecimalKind::Percent,
                "o percentual do rateio",
            )?,
        });
    }
    Ok(out)
}

fn linked(s: &Submission) -> Result<Vec<OriginAllocationToTitle>, String> {
    let mut out = vec![OriginAllocationToTitle {
        title: s.parse("titulo", "o título")?,
        amount: money(s, "amount", "o valor do documento")?,
    }];
    for i in 0..s.count("titles", 500)? {
        let amount = format!("title_amount_{i}");
        if !blank(s, &amount) {
            out.push(OriginAllocationToTitle {
                title: s.parse(&format!("title_{i}"), "o título")?,
                amount: money(s, &amount, "o valor em cada título")?,
            });
        }
    }
    Ok(out)
}

fn change(s: &Submission) -> Result<FinanceChange, String> {
    let title = || s.parse::<EntityId>("titulo", "o título");
    let scope = || s.parse::<EntityId>("registro", "o contrato ou a obra");
    Ok(match s.text("action") {
        "commit" => {
            let scope = scope()?;
            let shares = shares(s)?;
            // O registro aberto é uma obra quando ela própria é rateada.
            let contract = (!shares.iter().any(|x| x.work == scope)).then_some(scope);
            FinanceChange::Commit {
                contract,
                commitment: DirectCommitment {
                    description: s.owned("description"),
                    party: s.parse("party", "o fornecedor")?,
                    cost_centre: s.owned("cost_centre"),
                    on: s.parse("on", "a data do compromisso")?,
                    amount: money(s, "amount", "o valor")?,
                    shares,
                    covered_by_contract: s.yes("covered"),
                },
                document: s.optional_document("document", "o documento")?,
            }
        }
        "authorize" => FinanceChange::Authorize {
            kind: match s.text("kind") {
                "advance" => ContractAuthorizationKind::Advance,
                "retention_release" => ContractAuthorizationKind::RetentionRelease,
                "credit" => ContractAuthorizationKind::Credit,
                _ => return Err("Escolha a autorização.".into()),
            },
            contract: scope()?,
            input: ContractAuthorization {
                description: s.owned("description"),
                amount: money(s, "amount", "o valor")?,
                on: s.parse("on", "a data")?,
            },
            document: s.optional_document("document", "o documento")?,
        },
        "title" => FinanceChange::Title {
            scope: scope()?,
            description: s.owned("description"),
            due_on: s.parse("due_on", "o vencimento")?,
            allocations: allocations(s)?,
            deductions: deductions(s)?,
        },
        "due" => FinanceChange::Due {
            title: title()?,
            expected_version: s.parse("expected_version", "a versão do título")?,
            due_on: s.parse("due_on", "o vencimento")?,
        },
        "cancel" => FinanceChange::CancelTitle {
            title: title()?,
            expected_version: s.parse("expected_version", "a versão do título")?,
        },
        "document" => FinanceChange::Document {
            scope: scope()?,
            issuer: s.parse("issuer", "o emitente")?,
            nature: FiscalNature::parse(s.text("nature"))
                .ok_or("Escolha a natureza do documento.")?,
            series: s.owned("series"),
            number: s.owned("number"),
            issued_on: s.parse("issued_on", "a data de emissão")?,
            external_reference: s.owned("external_reference"),
            document: s.optional_document("document", "o PDF")?,
            titles: linked(s)?,
        },
        "annul_document" => FinanceChange::AnnulDocument {
            document: s.parse("document", "o documento")?,
        },
        "account" => FinanceChange::Account {
            name: s.owned("name"),
        },
        "statement" => FinanceChange::Statement {
            account: s.parse("account", "a conta")?,
            text: s.owned("text"),
        },
        "settle" => FinanceChange::Settle {
            title: title()?,
            expected_open: s.parse("expected_open", "o saldo aberto")?,
            account: s.parse("account", "a conta")?,
            on: s.parse("on", "a data efetiva")?,
            amount: money(s, "amount", "o valor da baixa")?,
            document: s.optional_document("document", "o comprovante")?,
        },
        "settle_entry" => FinanceChange::SettleEntry {
            title: title()?,
            expected_open: s.parse("expected_open", "o saldo aberto")?,
            entry: s.parse("entry", "a linha do extrato")?,
        },
        "reverse" => FinanceChange::Reverse {
            settlement: s.parse("settlement", "a baixa")?,
            on: s.parse("on", "a data do estorno")?,
        },
        "reconcile" => FinanceChange::Reconcile {
            settlement: s.parse("settlement", "a baixa")?,
            entry: s.optional("entry", "a linha do extrato")?,
        },
        "estimate" => FinanceChange::Estimate {
            work: s.parse("work", "a obra")?,
            expected_version: s.parse("expected_version", "a versão da estimativa")?,
            amount: money(s, "amount", "a estimativa")?,
        },
        _ => return Err("Escolha uma operação disponível.".into()),
    })
}

enum Next {
    Done,
    /// Baixa conferida, ainda não registrada.
    Check(Money),
    Refused(Refusal),
}

async fn act(s: &Submission) -> Result<Next, Box<Response>> {
    let change = match change(s) {
        Ok(change) => change,
        Err(e) => return Ok(Next::Refused(e.into())),
    };
    if let FinanceChange::Settle { amount, .. } = &change
        && s.text("confirmed").parse() != Ok(*amount)
    {
        return Ok(Next::Check(*amount));
    }
    let command = FinanceCommand {
        context: s.context.clone(),
        operation_key: s.owned("operation_key"),
        reason: s.owned("reason"),
        change,
    };
    match s.auth.service().finance_execute(&s.token, command).await {
        Ok(_) => Ok(Next::Done),
        Err(e) => refusal(e).map(Next::Refused),
    }
}

async fn native(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Response {
    let s = match submission(auth, headers, data) {
        Ok(s) => s,
        Err(e) => return *e,
    };
    let (Ok(scope), Ok(title)) = (
        s.optional::<EntityId>("registro", "o registro"),
        s.optional::<EntityId>("titulo", "o título"),
    ) else {
        return bad_input();
    };
    let mut fields = s.fields.clone();
    let (notice, status) = match act(&s).await {
        Ok(Next::Done) => return Redirect::to(&link(scope, title)).into_response(),
        Ok(Next::Check(amount)) => {
            fields.insert("checked_amount".into(), amount.to_string());
            (None, StatusCode::OK)
        }
        Ok(Next::Refused(Refusal(message, status))) => {
            fields.remove("checked_amount");
            (Some(message), status)
        }
        Err(e) => return *e,
    };
    match s
        .auth
        .service()
        .finance_page(&s.token, Some(&s.context), scope)
        .await
    {
        Ok(data) => html_page(
            render(&data, title, &fields, notice.as_deref(), &new_key),
            status,
        ),
        Err(e) => application_failure(e),
    }
}
