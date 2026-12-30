//! #55 e #57. Revisões vigentes, solicitações, riscos, problemas e mudanças.
pub mod control;
pub mod revisions;

use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::project_control::*;
use canteiro_domain::{EntityId, project_control::*};
use leptos::prelude::*;

/// Uma das duas páginas que mostram os registros do projeto.
#[derive(Clone, Copy)]
pub struct Area {
    pub page: &'static str,
    pub action: &'static str,
    title: &'static str,
    lead: &'static str,
}

impl Area {
    pub fn link(self, project: EntityId, record: Option<EntityId>) -> String {
        record.map_or_else(
            || format!("{}?projeto={project}", self.page),
            |r| format!("{}?projeto={project}&registro={r}", self.page),
        )
    }
}

/// Página certa para cada tipo de registro.
pub fn area_of(kind: RecordKind) -> Area {
    match kind {
        RecordKind::Risk | RecordKind::Issue | RecordKind::Change => control::AREA,
        _ => revisions::AREA,
    }
}

fn people(d: &ControlDetail) -> Vec<(String, String)> {
    d.people
        .iter()
        .map(|(id, email)| (id.to_string(), email.clone()))
        .collect()
}
fn files(d: &ControlDetail) -> Vec<(String, String)> {
    document_options(&d.files)
}
fn when(day: Option<canteiro_domain::CivilDate>) -> String {
    day.map_or_else(|| "Sem prazo".into(), display_date)
}
fn late(d: &ControlDetail, r: &ControlRecord) -> bool {
    r.state == RecordState::Open && r.due_on.is_some_and(|due| due < d.today)
}

fn target(d: &ControlDetail, field: &str, r: &ControlRecord) -> AnyView {
    view! {{hidden_value("project", d.project)}{hidden_value("record", r.id)}{hidden_value(field, r.id)}{hidden_value("expected_version", r.version)}}
        .into_any()
}

/// Passagem simples de situação, com motivo.
struct Step<'a> {
    act: &'a str,
    field: &'a str,
    to: RecordState,
    title: &'a str,
    help: &'a str,
    button: &'a str,
}

fn step(
    form: &FormPage<'_>,
    d: &ControlDetail,
    r: &ControlRecord,
    s: &Step<'_>,
    extra: impl FnOnce(Draft<'_>) -> AnyView,
) -> AnyView {
    let mut f = form.draft_of(s.act, "to", s.to.key());
    if f.get(s.field, "") != r.id.to_string() {
        f = form.draft("");
    }
    form.section(
        f,
        s.act,
        s.title,
        s.help,
        s.button,
        view! {
            {target(d, s.field, r)}{hidden_value("to", s.to.key())}{extra(f)}
            {f.text("reason", "Motivo ou parecer", "", 500)}
        },
    )
}
fn nothing(_: Draft<'_>) -> AnyView {
    ().into_any()
}

fn history(d: &ControlDetail) -> AnyView {
    table(
        "Histórico deste registro",
        &["Situação", "Registro", "Quem", "Motivo ou parecer"],
        d.steps
            .iter()
            .map(|s| {
                vec![
                    s.state.label().into(),
                    display_instant(&s.recorded_at),
                    s.author.clone(),
                    s.reason.clone(),
                ]
            })
            .collect(),
    )
}

fn document(
    area: Area,
    data: &ControlPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
    content: impl Fn(&FormPage<'_>, &ControlDetail) -> AnyView,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: area.action, raw, key };
        let options = data.projects.iter().map(|(id, label)| (id.to_string(), label.clone())).collect();
        let current = data.detail.as_ref().map(|d| d.project.to_string()).unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let other = d
                .selected
                .and_then(|id| d.find(id))
                .map(|r| area_of(r.kind))
                .filter(|a| a.page != area.page);
            view! {
                <h2>{d.label.clone()}</h2>
                {d.external.then(|| view! {<p class="foundation-card">"Você consulta somente as disciplinas e os documentos concedidos."</p>})}
                {match other {
                    Some(a) => view! {<p><a class="primary-button" href=a.link(d.project, d.selected)>"Abrir este registro"</a></p>}.into_any(),
                    None => content(&form, d),
                }}
            }
        });
        view! {{picker(area.page, "projeto", "Projeto", &current, options)}{detail}}
    });
    crate::record_form::document(
        area.title,
        area.lead,
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
