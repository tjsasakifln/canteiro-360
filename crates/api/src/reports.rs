//! Rotas de busca, favoritos e relatórios (#59).
use crate::{
    auth::{AuthHttp, application_failure, private_headers},
    projects::{authenticated, bad_input},
    record_form::{Fields, Submission, new_key, parsed},
    record_page::{RecordPage, routes as record_routes},
};
use axum::{
    Extension, Router,
    extract::{Query, rejection::QueryRejection},
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};
use canteiro_application::auth::{AuthError, AuthService};
use canteiro_contracts::{reliability::ReliabilityScope, reports::*};
use canteiro_domain::{EntityId, reports::*};
use canteiro_web::reports::{
    FINDER_ACTION, FINDER_PAGE, REPORT_ACTION, REPORT_FILE, REPORT_PAGE, finder_link, finder_page,
    report_link, report_page,
};
use serde::Deserialize;
use std::str::FromStr;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    record_routes::<Finder, S>()
        .merge(record_routes::<Reports, S>())
        .route(REPORT_FILE, get(file))
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FinderSelection {
    #[serde(default)]
    q: String,
}

fn command(s: &Submission, change: DeskChange) -> DeskCommand {
    DeskCommand {
        context: s.context.clone(),
        operation_key: s.owned("operation_key"),
        change,
    }
}

struct Finder;
impl RecordPage for Finder {
    type Selection = FinderSelection;
    type Command = DeskCommand;
    type Receipt = DeskReceipt;
    type Page = FinderPage;
    const PAGE: &'static str = FINDER_PAGE;
    const ACTION: &'static str = FINDER_ACTION;
    const API: &'static str = "/api/finder";
    const COMMAND: &'static str = "/api/finder/command";
    const LIMIT: usize = 16_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        service.finder_page(token, context, &selection.q).await
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.desk_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        finder_page(page, fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        Some(FinderSelection { q: s.owned("q") })
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let change = match s.text("action") {
            "save_task" => DeskChange::SaveTask {
                task: s.owned("task"),
            },
            "save_record" => DeskChange::SaveRecord {
                scope: s.parse("scope", "o registro")?,
            },
            "remove" => DeskChange::Remove {
                item: s.parse("item", "o favorito")?,
            },
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(command(s, change))
    }
    fn next(selection: &Self::Selection, _: &Self::Receipt) -> String {
        finder_link(&selection.q)
    }
}

/// Campos vazios do formulário chegam como texto vazio.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ReportSelection {
    tipo: String,
    obra: String,
    municipio: String,
    de: String,
    ate: String,
    pedido: Option<EntityId>,
    pagina: Option<usize>,
}
fn given<T: FromStr>(value: &str, label: &str) -> Result<Option<T>, String> {
    let value = value.trim();
    if value.is_empty() {
        Ok(None)
    } else {
        parsed(value, label).map(Some)
    }
}
impl ReportSelection {
    fn filter(&self) -> Result<ReportFilter, String> {
        let kind = if self.tipo.is_empty() {
            ReportKind::Consistency
        } else {
            ReportKind::parse(&self.tipo).ok_or("Selecione um relatório da lista.")?
        };
        let place = self.municipio.trim();
        // Posição atual não tem período, e só a carteira tem município.
        let dated = !kind.positional();
        let placed = matches!(kind, ReportKind::Portfolio | ReportKind::Municipality);
        Ok(ReportFilter {
            kind,
            work: given(&self.obra, "a obra")?,
            municipality: (placed && !place.is_empty()).then(|| place.to_owned()),
            from: given(&self.de, "a data inicial")?.filter(|_| dated),
            to: given(&self.ate, "a data final")?.filter(|_| dated),
        })
    }
}

struct Reports;
impl RecordPage for Reports {
    type Selection = ReportSelection;
    type Command = DeskCommand;
    type Receipt = DeskReceipt;
    type Page = ReportPage;
    const PAGE: &'static str = REPORT_PAGE;
    const ACTION: &'static str = REPORT_ACTION;
    const API: &'static str = "/api/reports";
    const COMMAND: &'static str = "/api/reports/command";
    const LIMIT: usize = 16_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        let filter = selection.filter().map_err(AuthError::refused_input)?;
        service
            .report_page(
                token,
                context,
                filter,
                selection.pedido,
                selection.pagina.unwrap_or(1),
            )
            .await
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.desk_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        report_page(page, fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        let selection = ReportSelection {
            tipo: s.owned("tipo"),
            obra: s.owned("obra"),
            municipio: s.owned("municipio"),
            de: s.owned("de"),
            ate: s.owned("ate"),
            ..ReportSelection::default()
        };
        selection.filter().ok().map(|_| selection)
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let filter = || {
            Self::selection(s)
                .ok_or_else(|| "Confira o filtro do relatório.".to_owned())?
                .filter()
        };
        let change = match s.text("action") {
            "generate" => DeskChange::Generate { filter: filter()? },
            "save_filter" => DeskChange::SaveFilter {
                name: s.owned("name"),
                filter: filter()?,
            },
            "remove" => DeskChange::Remove {
                item: s.parse("item", "o filtro")?,
            },
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(command(s, change))
    }
    fn next(selection: &Self::Selection, _: &Self::Receipt) -> String {
        selection
            .filter()
            .map_or_else(|_| REPORT_PAGE.to_owned(), |f| report_link(&f, None, 1))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuery {
    pedido: EntityId,
    formato: ReportFormat,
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
    let (kind, disposition) = match q.formato {
        ReportFormat::Pdf => ("application/pdf", "attachment; filename=\"relatorio.pdf\""),
        ReportFormat::Xlsx => (
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "attachment; filename=\"relatorio.xlsx\"",
        ),
        ReportFormat::Csv => (
            "text/csv; charset=utf-8",
            "attachment; filename=\"relatorio.csv\"",
        ),
    };
    match auth
        .service()
        .report_download(&token, q.pedido, q.formato)
        .await
    {
        Ok(bytes) => {
            let mut response = bytes.into_response();
            private_headers(&mut response);
            let h = response.headers_mut();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
            h.insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static(disposition),
            );
            response
        }
        Err(e) => application_failure(e),
    }
}
