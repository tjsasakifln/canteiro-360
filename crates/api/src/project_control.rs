//! Rotas de revisões (#55) e de riscos, problemas e mudanças (#57).
use crate::{
    auth::{AuthHttp, application_failure},
    documents::download_response,
    projects::{authenticated, bad_input},
    record_form::{Fields, Submission, new_key, parsed},
    record_page::{RecordPage, routes as record_routes},
};
use axum::{
    Extension, Router,
    extract::{Query, rejection::QueryRejection},
    http::HeaderMap,
    response::Response,
    routing::get,
};
use canteiro_application::auth::{AuthError, AuthService};
use canteiro_contracts::{
    forms::DecimalKind, maintenance::Target, project_control::*, reliability::ReliabilityScope,
};
use canteiro_domain::{EntityId, decimal::Money, project_control::*};
use canteiro_web::project_control::{
    Area, control,
    revisions::{self, FILE, RECIPIENTS, SCOPES},
};
use serde::Deserialize;
use std::collections::BTreeSet;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    record_routes::<Revisions, S>()
        .merge(record_routes::<Control, S>())
        .route(FILE, get(file))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuery {
    projeto: EntityId,
    revisao: EntityId,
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
    match auth
        .service()
        .control_file(&token, q.projeto, q.revisao)
        .await
    {
        Ok(data) => download_response(data),
        Err(e) => application_failure(e),
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectSelection {
    projeto: Option<EntityId>,
    registro: Option<EntityId>,
    #[serde(skip)]
    created: bool,
}

fn select(s: &Submission) -> Option<ProjectSelection> {
    let registro = s.optional("record", "o registro").ok()?;
    Some(ProjectSelection {
        projeto: Some(s.parse("project", "o projeto").ok()?),
        registro,
        created: registro.is_none(),
    })
}
fn follow(area: Area, selection: &ProjectSelection, receipt: &ControlReceipt) -> String {
    let Some(project) = selection.projeto else {
        return area.page.to_owned();
    };
    // Um registro novo abre em seguida. Os demais voltam ao que estava aberto.
    area.link(
        project,
        if selection.created {
            Some(receipt.id)
        } else {
            selection.registro
        },
    )
}

fn target(s: &Submission, field: &str) -> Result<Target, String> {
    Ok(Target {
        id: s.parse(field, "o registro")?,
        expected_version: s.parse("expected_version", "a versão do registro")?,
    })
}
fn existing(s: &Submission, field: &str) -> Result<Option<Target>, String> {
    if s.text(field).is_empty() {
        Ok(None)
    } else {
        target(s, field).map(Some)
    }
}
fn state(s: &Submission) -> Result<RecordState, String> {
    RecordState::parse(s.text("to")).ok_or_else(|| "Escolha a ação.".into())
}
fn value(s: &Submission, name: &str, label: &str) -> Result<Option<Money>, String> {
    if s.text(name).trim().is_empty() {
        Ok(None)
    } else {
        s.decimal(name, DecimalKind::Money, label).map(Some)
    }
}
fn paragraph(s: &Submission, name: &str) -> String {
    s.text(name).replace("\r\n", "\n").trim().to_owned()
}
fn chosen(s: &Submission, prefix: &str, count: usize) -> Result<Vec<EntityId>, String> {
    (0..count)
        .map(|i| format!("{prefix}_{i}"))
        .filter(|name| !s.text(name).is_empty())
        .map(|name| s.parse(&name, "a seleção"))
        .collect()
}

fn read(s: &Submission) -> Result<ControlCommand, String> {
    let change = match s.text("action") {
        "design" => ControlChange::Design {
            design: existing(s, "design")?,
            input: DesignInput {
                discipline: s.owned("discipline"),
                code: s.owned("code"),
                title: s.owned("title"),
            },
        },
        "revision" => ControlChange::Revision {
            design: s.parse("design", "o documento")?,
            revision: existing(s, "revision")?,
            input: RevisionInput {
                label: s.owned("label"),
                changes: s
                    .text("changes")
                    .lines()
                    .map(|l| l.trim().to_owned())
                    .filter(|l| !l.is_empty())
                    .collect(),
            },
            file: s.document("file", "o arquivo")?,
        },
        "move_revision" => ControlChange::MoveRevision {
            revision: target(s, "revision")?,
            to: state(s)?,
        },
        "distribute" => ControlChange::Distribute {
            revision: s.parse("revision", "a revisão")?,
            recipients: chosen(s, "recipient", RECIPIENTS)?
                .into_iter()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        },
        "acknowledge" => ControlChange::Acknowledge {
            distribution: target(s, "distribution")?,
        },
        "grant" => ControlChange::Grant {
            user: s.parse("user", "a pessoa")?,
            until: s.parse("until", "o prazo")?,
            input: GrantInput {
                disciplines: (0..SCOPES)
                    .map(|i| s.text(&format!("discipline_{i}")).trim().to_owned())
                    .filter(|d| !d.is_empty())
                    .collect(),
                designs: chosen(s, "design", SCOPES)?.into_iter().collect(),
            },
        },
        "revoke" => ControlChange::Revoke {
            grant: target(s, "grant")?,
        },
        "rfi" => ControlChange::Rfi {
            responsible: s.parse("responsible", "quem responde")?,
            due_on: s.parse("due_on", "o prazo")?,
            input: RfiInput {
                subject: s.owned("subject"),
                question: paragraph(s, "question"),
                revision: s.optional("about", "a revisão")?,
                answer: None,
                change: None,
            },
        },
        "answer" => ControlChange::Answer {
            rfi: target(s, "rfi")?,
            answer: paragraph(s, "answer"),
            affects_scope: s.yes("affects_scope"),
        },
        "move_rfi" => ControlChange::MoveRfi {
            rfi: target(s, "rfi")?,
            to: state(s)?,
        },
        "link_revision" => {
            let (kind, id) = s
                .text("use")
                .split_once(':')
                .ok_or("Selecione o registro.")?;
            ControlChange::LinkRevision {
                revision: s.parse("revision", "a revisão")?,
                kind: RevisionUse::parse(kind).ok_or("Selecione o registro.")?,
                target: parsed(id, "o registro")?,
            }
        }
        "risk" => ControlChange::Risk {
            risk: existing(s, "risk")?,
            responsible: s.parse("responsible", "o responsável")?,
            due_on: s.parse("due_on", "o prazo")?,
            input: RiskInput {
                title: s.owned("title"),
                cause: s.owned("cause"),
                effect: s.owned("effect"),
                probability: s.parse("probability", "a probabilidade")?,
                impact: s.parse("impact", "o impacto")?,
                response: RiskResponse::parse(s.text("response")).ok_or("Selecione a resposta.")?,
                action: s.owned("act"),
                exposure: value(s, "exposure", "a exposição")?,
            },
        },
        "move_risk" => ControlChange::MoveRisk {
            risk: target(s, "risk")?,
            to: state(s)?,
        },
        "issue" => ControlChange::Issue {
            issue: existing(s, "issue")?,
            responsible: s.parse("responsible", "o responsável")?,
            due_on: s.parse("due_on", "o prazo")?,
            input: IssueInput {
                title: s.owned("title"),
                description: paragraph(s, "description"),
                occurred_on: s.parse("occurred_on", "a data")?,
                decision: s.text("decision").trim().to_owned(),
                action: s.owned("act"),
                risk: s.optional("origin", "o risco")?,
            },
        },
        "move_issue" => ControlChange::MoveIssue {
            issue: target(s, "issue")?,
            to: state(s)?,
            evidence: s.optional_document("evidence", "a evidência")?,
        },
        "change" => ControlChange::Change {
            change: existing(s, "change")?,
            input: ChangeInput {
                title: s.owned("title"),
                motive: paragraph(s, "motive"),
                scope_effect: paragraph(s, "scope_effect"),
                days: s.parse("days", "o efeito em dias")?,
                cost: value(s, "cost", "o efeito no custo")?,
                documents_effect: s.text("documents_effect").trim().to_owned(),
                origin: s.optional("origin", "a origem")?,
                proposal: None,
            },
        },
        "move_change" => ControlChange::MoveChange {
            change: target(s, "change")?,
            to: state(s)?,
            evidence: s.optional_document("evidence", "a evidência")?,
            proposal: s.optional("proposal", "a proposta")?,
        },
        _ => return Err("Escolha uma operação disponível.".into()),
    };
    Ok(ControlCommand {
        context: s.context.clone(),
        project: s.parse("project", "o projeto")?,
        operation_key: s.owned("operation_key"),
        reason: s.owned("reason"),
        change,
    })
}

macro_rules! project_page {
    ($name:ident, $module:ident, $api:literal, $command:literal) => {
        struct $name;
        impl RecordPage for $name {
            type Selection = ProjectSelection;
            type Command = ControlCommand;
            type Receipt = ControlReceipt;
            type Page = ControlPage;
            const PAGE: &'static str = $module::AREA.page;
            const ACTION: &'static str = $module::AREA.action;
            const API: &'static str = $api;
            const COMMAND: &'static str = $command;
            const LIMIT: usize = 120_000;
            async fn load(
                service: &AuthService,
                token: &str,
                context: Option<&ReliabilityScope>,
                selection: Self::Selection,
            ) -> Result<Self::Page, AuthError> {
                service
                    .control_page(
                        token,
                        context,
                        selection.projeto.map(|p| (p, selection.registro)),
                    )
                    .await
            }
            async fn execute(
                service: &AuthService,
                token: &str,
                command: Self::Command,
            ) -> Result<Self::Receipt, AuthError> {
                service.control_execute(token, command).await
            }
            fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
                $module::page(page, fields, message, &new_key)
            }
            fn selection(s: &Submission) -> Option<Self::Selection> {
                select(s)
            }
            fn read(s: &Submission) -> Result<Self::Command, String> {
                read(s)
            }
            fn next(selection: &Self::Selection, receipt: &Self::Receipt) -> String {
                follow($module::AREA, selection, receipt)
            }
        }
    };
}
project_page!(
    Revisions,
    revisions,
    "/api/project-revisions",
    "/api/project-revisions/command"
);
project_page!(
    Control,
    control,
    "/api/project-control",
    "/api/project-control/command"
);
