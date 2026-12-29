//! Orçamentos, variações e estrutura de serviços (issue 18). Identidade pelo cookie
//! validado; mutações exigem origem, CSRF e chave de operação. Orçamento inexistente, de
//! outra empresa ou fora do acesso recebe a mesma resposta.
use crate::{
    auth::{AuthHttp, application_failure, failure, unavailable},
    organizations::{authorize_http, operation_key, private_json},
};
use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Query,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use canteiro_application::auth::{AuthError, organizations::BudgetQuery};
use canteiro_contracts::budgets::BudgetCommand;
use serde::Deserialize;

/// Colagem de até 500 linhas com textos curtos.
const COMMAND_LIMIT: usize = 256 * 1024;
/// Arquivo de até 10 MiB em base64, com folga para o restante do comando (issue 19).
const FILE_COMMAND_LIMIT: usize = 14 * 1024 * 1024 + 256 * 1024;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/api/orcamentos/contexto", get(context))
        .route(
            "/api/orcamentos/comando",
            post(command).layer(DefaultBodyLimit::max(COMMAND_LIMIT)),
        )
        .route(
            "/api/orcamentos/planilha/comando",
            post(file_command).layer(DefaultBodyLimit::max(FILE_COMMAND_LIMIT)),
        )
        .route("/api/orcamentos/planilha/exportar", get(export))
        .route("/api/orcamentos/planilha/previa", get(report))
        .route("/api/orcamentos/aprovacao", get(approved))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    orcamento: Option<String>,
    #[serde(default)]
    revisao: Option<String>,
    #[serde(default)]
    busca: Option<String>,
    #[serde(default)]
    origem: Option<String>,
    #[serde(default)]
    importacao: Option<String>,
}

impl Params {
    fn into_query(self) -> BudgetQuery {
        let some = |v: Option<String>| v.filter(|v| !v.is_empty());
        BudgetQuery {
            budget: some(self.orcamento),
            revision: some(self.revisao),
            find: some(self.busca),
            source: some(self.origem),
            import: some(self.importacao),
        }
    }
}

fn invalid_query() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_input",
        "Confira o orçamento, a revisão e o texto da busca.",
    )
}

fn budget_failure(error: AuthError) -> Response {
    match error.code() {
        "budget_unavailable" => failure(StatusCode::NOT_FOUND, error.code(), error.message()),
        _ => application_failure(error),
    }
}

async fn context(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(query)) = query else {
        return invalid_query();
    };
    match auth
        .service()
        .budgets_context(&token, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => budget_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
    input: Result<Json<BudgetCommand>, JsonRejection>,
) -> Response {
    execute(auth, headers, query, input, false).await
}

/// Envio de arquivo de planilha: só comandos de importação.
async fn file_command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
    input: Result<Json<BudgetCommand>, JsonRejection>,
) -> Response {
    if let Ok(Json(command)) = &input
        && !matches!(command, BudgetCommand::Import { .. })
    {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Este endereço só recebe arquivos de planilha para importação. Nada foi gravado.",
        );
    }
    execute(auth, headers, query, input, true).await
}

async fn execute(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<Params>, QueryRejection>,
    input: Result<Json<BudgetCommand>, JsonRejection>,
    file: bool,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, true) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let key = match operation_key(&headers) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(query)) = query else {
        return invalid_query();
    };
    let command = match input {
        Ok(Json(command)) => command,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return failure(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                if file {
                    "O arquivo passa de 10 MiB. Divida a planilha ou remova abas e imagens que não fazem parte do orçamento. Nada foi gravado."
                } else {
                    "O pedido passa do tamanho permitido. Cole no máximo 500 linhas por vez. Nada foi gravado."
                },
            );
        }
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Confira os campos do formulário. Escolhas vêm das listas. Nada foi gravado.",
            );
        }
    };
    match auth
        .service()
        .budgets_execute(&token, command, key, &query.into_query())
        .await
    {
        Ok(v) => private_json(v),
        Err(e) => budget_failure(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportParams {
    orcamento: String,
    revisao: String,
    formato: String,
    #[serde(default)]
    convencao: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedParams {
    orcamento: String,
    revisao: String,
}

/// Resumo aprovado vigente da revisão (issue 21), como anexo, sem cache.
async fn approved(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ApprovedParams>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(q)) = query else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira o orçamento e a revisão.",
        );
    };
    match auth
        .service()
        .budget_approved_summary(&token, &q.orcamento, &q.revisao)
        .await
    {
        Ok(file) => attachment(file),
        Err(e) => budget_failure(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportParams {
    lote: String,
}

/// Relatório completo da prévia de um lote, em CSV, como anexo, sem cache.
async fn report(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ReportParams>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(q)) = query else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira o lote do relatório da prévia.",
        );
    };
    match auth
        .service()
        .budget_sheet_import_report(&token, &q.lote)
        .await
    {
        Ok(file) => attachment(file),
        Err(e) => budget_failure(e),
    }
}

pub(crate) fn attachment(
    file: canteiro_application::auth::organizations::SheetExportFile,
) -> Response {
    let Ok(disposition) =
        HeaderValue::from_str(&crate::documents::disposition(&file.file_name, false))
    else {
        return unavailable();
    };
    let mut response = (StatusCode::OK, file.bytes).into_response();
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(file.media_type),
    );
    h.insert(header::CONTENT_DISPOSITION, disposition);
    crate::documents::sandboxed(response)
}

/// Exportação da revisão em XLSX ou CSV, como anexo, sem cache.
async fn export(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<ExportParams>, QueryRejection>,
) -> Response {
    let Some(Extension(auth)) = auth else {
        return unavailable();
    };
    let token = match authorize_http(&auth, &headers, false) {
        Ok(v) => v,
        Err(r) => return r.into_response(),
    };
    let Ok(Query(q)) = query else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Confira o orçamento, a revisão e o formato da exportação.",
        );
    };
    match auth
        .service()
        .budget_sheet_export(
            &token,
            &q.orcamento,
            &q.revisao,
            &q.formato,
            q.convencao.as_deref().unwrap_or("pt_br"),
        )
        .await
    {
        Ok(file) => attachment(file),
        Err(e) => budget_failure(e),
    }
}
