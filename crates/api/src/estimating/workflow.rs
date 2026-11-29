use super::*;
use canteiro_contracts::reliability::ReliabilityScope;
use serde_json::from_str;

pub(super) fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/api/estimating/budget/workflow/approval",
            get(approval_artifact),
        )
        .route("/api/estimating/budget/workflow/preview", post(preview))
        .route("/api/estimating/budget/workflow/command", post(command))
        .route("/orcamentos/revisoes", get(page))
        .route("/orcamentos/revisoes/conferir", post(preview_form))
        .route("/orcamentos/revisoes/confirmar", post(command_form))
}

#[derive(Deserialize)]
struct ArtifactQuery {
    organization_id: String,
    context_version: i64,
    scope_id: String,
    version: i64,
}

async fn approval_artifact(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Query<ArtifactQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(input)) = input else {
        return bad_input();
    };
    let context = ReliabilityScope {
        organization_id: input.organization_id,
        context_version: input.context_version,
    };
    match auth
        .service()
        .estimating_budget_approval_artifact(&token, &context, &input.scope_id, input.version)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn preview(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<BudgetWorkflowPreviewInput>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(input)) = input else {
        return bad_input();
    };
    match auth
        .service()
        .estimating_budget_workflow_preview(&token, input)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Json<BudgetWorkflowCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(input)) = input else {
        return bad_input();
    };
    match auth
        .service()
        .estimating_budget_workflow_apply(&token, input)
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => application_failure(e),
    }
}

#[derive(Deserialize)]
struct WorkflowQuery {
    organization_id: String,
    context_version: i64,
    scope_id: String,
}
async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    input: Result<Query<WorkflowQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(input)) = input else {
        return bad_input();
    };
    let context = ReliabilityScope {
        organization_id: input.organization_id,
        context_version: input.context_version,
    };
    render_page(
        &auth,
        &token,
        &context,
        &input.scope_id,
        None,
        StatusCode::OK,
        None,
    )
    .await
}

async fn render_page(
    auth: &AuthHttp,
    token: &str,
    context: &ReliabilityScope,
    scope: &str,
    message: Option<String>,
    status: StatusCode,
    draft: Option<&BTreeMap<String, String>>,
) -> Response {
    let choices = match auth
        .service()
        .estimating_budget_workflow_choices(token, context, scope)
        .await
    {
        Ok(v) => v,
        Err(e) => return application_failure(e),
    };
    match auth.service().estimating_context(token).await {
        Ok(ctx) if ctx.context.as_ref() == Some(context) => html_page(
            canteiro_web::estimating::workflow::page(ctx, choices, message, draft),
            status,
        ),
        Ok(_) => bad_input(),
        Err(e) => application_failure(e),
    }
}

fn parse_action(data: &BTreeMap<String, String>) -> Option<BudgetWorkflowAction> {
    Some(match field(data, "action") {
        "duplicate" => BudgetWorkflowAction::Duplicate,
        "refresh" => BudgetWorkflowAction::Refresh {
            editions: vec![from_str(field(data, "edition")).ok()?],
        },
        "index" => {
            let selection = match field(data, "reach") {
                "selected" => BudgetIndexSelection::Selected {
                    line_ids: field(data, "line_ids")
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect(),
                },
                "all" => BudgetIndexSelection::All,
                _ => return None,
            };
            BudgetWorkflowAction::Index {
                source: field(data, "source").trim().to_owned(),
                competence: field(data, "competence").trim().to_owned(),
                factor: field(data, "factor")
                    .trim()
                    .replace(',', ".")
                    .parse()
                    .ok()?,
                selection,
            }
        }
        "variation" => BudgetWorkflowAction::CreateVariation {
            variation: canteiro_domain::budgets::BudgetVariation {
                id: field(data, "variation_id").trim().to_owned(),
                work_id: field(data, "work_id").parse().ok()?,
                scope: field(data, "variation_scope").trim().to_owned(),
            },
        },
        "begin_review" => BudgetWorkflowAction::BeginReview {
            responsible_professional: field(data, "professional").parse().ok()?,
        },
        "finalize" => BudgetWorkflowAction::Finalize,
        "request_approval" => BudgetWorkflowAction::RequestApproval {
            obligation_id: field(data, "obligation").parse().ok()?,
        },
        "approve" => BudgetWorkflowAction::Approve {
            obligation_id: field(data, "obligation").parse().ok()?,
        },
        "return_to_review" => BudgetWorkflowAction::ReturnToReview,
        "deapprove" => BudgetWorkflowAction::Deapprove,
        _ => return None,
    })
}
async fn preview_form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Form(data): Form<BTreeMap<String, String>>,
) -> Response {
    let headers = match form_headers(headers, &data) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(context) = form_context(&data) else {
        return bad_input();
    };
    let scope = field(&data, "scope_id");
    let (Ok(expected_version), Some(change)) = (
        field(&data, "expected_version").parse(),
        parse_action(&data),
    ) else {
        return render_page(
            &auth,
            &token,
            &context,
            scope,
            Some("Confira os campos da ação. Nenhuma alteração foi gravada.".into()),
            StatusCode::BAD_REQUEST,
            Some(&data),
        )
        .await;
    };
    let input = BudgetWorkflowPreviewInput {
        context: context.clone(),
        scope_id: scope.to_owned(),
        expected_version,
        change,
    };
    match auth
        .service()
        .estimating_budget_workflow_preview(&token, input)
        .await
    {
        Ok(preview) => {
            let Ok(serialized) = serde_json::to_string(&preview.input) else {
                return bad_input();
            };
            html_page(
                canteiro_web::estimating::workflow::preview_page(
                    preview,
                    serialized,
                    &auth.service().csrf(&token),
                    &uuid::Uuid::new_v4().to_string(),
                ),
                StatusCode::OK,
            )
        }
        Err(e) => {
            render_page(
                &auth,
                &token,
                &context,
                scope,
                Some(e.message().to_owned()),
                StatusCode::UNPROCESSABLE_ENTITY,
                Some(&data),
            )
            .await
        }
    }
}
async fn command_form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    Form(data): Form<BTreeMap<String, String>>,
) -> Response {
    let headers = match form_headers(headers, &data) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    if field(&data, "confirmed") != "yes" {
        return bad_input();
    }
    let raw = field(&data, "preview");
    let Ok(preview) = from_str::<BudgetWorkflowPreviewInput>(raw) else {
        return bad_input();
    };
    let context = preview.context.clone();
    let scope = preview.scope_id.clone();
    let command = BudgetWorkflowCommand {
        preview: preview.clone(),
        preview_digest: field(&data, "preview_digest").to_owned(),
        operation_key: field(&data, "operation_key").to_owned(),
        reason: field(&data, "reason").to_owned(),
    };
    match auth
        .service()
        .estimating_budget_workflow_apply(&token, command)
        .await
    {
        Ok(result) => {
            let message = if let Some(request) = result.approval_request_id {
                format!(
                    "Pedido de alçada {request} disponível em Acessos e decisões. A aprovação do orçamento ainda precisa ser confirmada nesta página."
                )
            } else {
                format!("Revisão {} registrada com sucesso.", result.budget.version)
            };
            render_page(
                &auth,
                &token,
                &context,
                &scope,
                Some(message),
                StatusCode::OK,
                None,
            )
            .await
        }
        Err(e) => {
            let message = e.message().to_owned();
            if let Ok(fresh) = auth
                .service()
                .estimating_budget_workflow_preview(&token, preview)
                .await
                && fresh.preview_digest == field(&data, "preview_digest")
            {
                return html_page(
                    canteiro_web::estimating::workflow::preview_error_page(
                        fresh,
                        raw.to_owned(),
                        &auth.service().csrf(&token),
                        field(&data, "operation_key"),
                        field(&data, "reason"),
                        &message,
                    ),
                    StatusCode::UNPROCESSABLE_ENTITY,
                );
            }
            render_page(
                &auth,
                &token,
                &context,
                &scope,
                Some(message),
                StatusCode::CONFLICT,
                None,
            )
            .await
        }
    }
}
