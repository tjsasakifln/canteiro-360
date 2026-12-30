//! Rotas do cronograma de projeto (#56).
use crate::{
    record_form::{Fields, Submission, new_key},
    record_page::{RecordPage, routes as record_routes},
};
use axum::Router;
use canteiro_application::auth::{AuthError, AuthService};
use canteiro_contracts::{
    forms::{DecimalKind, parse_decimal_pt_br},
    project_schedule::*,
    reliability::ReliabilityScope,
};
use canteiro_domain::{CivilDate, EntityId, project_schedule::*};
use canteiro_web::project_schedule::{ACTION, PAGE, WEEK, link, page as render};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    record_routes::<Plan, S>()
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanSelection {
    projeto: Option<EntityId>,
    tarefa: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Shown {
    #[serde(flatten)]
    page: PlanPage,
    #[serde(skip)]
    task: Option<String>,
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty())
}
/// Aceita `dd/mm/aaaa` e `aaaa-mm-dd`.
fn holiday(line: &str) -> Result<CivilDate, String> {
    let parts = line.split('/').collect::<Vec<_>>();
    let iso = match parts.as_slice() {
        [d, m, y] => format!("{y}-{m:0>2}-{d:0>2}"),
        _ => line.to_owned(),
    };
    iso.parse()
        .map_err(|_| format!("Confira a data \"{line}\" na lista de feriados."))
}
fn after(text: &str) -> Result<Vec<Dependency>, String> {
    lines(text)
        .map(|line| {
            let (task, lag) = line.rsplit_once(';').unwrap_or((line, "0"));
            Ok(Dependency {
                task: task.trim().to_owned(),
                lag: lag
                    .trim()
                    .parse()
                    .map_err(|_| format!("Confira a espera na linha \"{line}\"."))?,
            })
        })
        .collect()
}
fn resources(text: &str) -> Result<Vec<Assignment>, String> {
    lines(text)
        .map(|line| {
            let (name, share) = line.rsplit_once(';').unwrap_or((line, "100"));
            let share = parse_decimal_pt_br(share.trim(), DecimalKind::Percent)
                .ok()
                .and_then(|v| v.canonical.parse().ok())
                .ok_or_else(|| format!("Confira o percentual na linha \"{line}\"."))?;
            Ok(Assignment {
                resource: name.trim().to_owned(),
                share,
            })
        })
        .collect()
}
fn task(s: &Submission) -> Result<Task, String> {
    Ok(Task {
        code: s.text("code").trim().to_owned(),
        name: s.text("name").trim().to_owned(),
        duration: s.parse("duration", "a duração em dias")?,
        after: after(s.text("after"))?,
        not_before: s.optional("not_before", "a data mínima")?,
        resources: resources(s.text("resources"))?,
        started_on: s.optional("started_on", "o início realizado")?,
        finished_on: s.optional("finished_on", "o fim realizado")?,
    })
}

struct Plan;
impl RecordPage for Plan {
    type Selection = PlanSelection;
    type Command = PlanCommand;
    type Receipt = PlanReceipt;
    type Page = Shown;
    const PAGE: &'static str = PAGE;
    const ACTION: &'static str = ACTION;
    const API: &'static str = "/api/project-schedules";
    const COMMAND: &'static str = "/api/project-schedules/command";
    const LIMIT: usize = 120_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        Ok(Shown {
            page: service.plan_page(token, context, selection.projeto).await?,
            task: selection.tarefa,
        })
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.plan_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        render(&page.page, page.task.as_deref(), fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        let old = s.text("replaces");
        let code = s.text("code");
        let task = match s.text("action") {
            "save_task" if !old.is_empty() => Some(old),
            "remove_task" => Some(code),
            _ => None,
        };
        Some(PlanSelection {
            projeto: Some(s.parse("project", "o projeto").ok()?),
            tarefa: task.map(ToOwned::to_owned),
        })
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let change = match s.text("action") {
            "settings" => {
                let mut working = [false; 7];
                for (slot, (key, _)) in working.iter_mut().zip(WEEK) {
                    *slot = s.yes(key);
                }
                PlanChange::Settings {
                    starts_on: s.parse("starts_on", "o início do projeto")?,
                    status_on: s.parse("status_on", "a data de corte")?,
                    calendar: WorkCalendar {
                        working,
                        holidays: lines(s.text("holidays"))
                            .map(holiday)
                            .collect::<Result<BTreeSet<_>, _>>()?,
                    },
                    first: if s.fields.contains_key("code") {
                        Some(task(s)?)
                    } else {
                        None
                    },
                }
            }
            "save_task" => PlanChange::SaveTask {
                replaces: Some(s.owned("replaces")).filter(|v| !v.is_empty()),
                task: task(s)?,
            },
            "remove_task" => PlanChange::RemoveTask {
                code: s.owned("code"),
            },
            "approve" => PlanChange::Approve,
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(PlanCommand {
            context: s.context.clone(),
            project: s.parse("project", "o projeto")?,
            expected_version: s.parse("expected_version", "a versão do cronograma")?,
            operation_key: s.owned("operation_key"),
            reason: s.owned("reason"),
            change,
        })
    }
    fn next(selection: &Self::Selection, _: &Self::Receipt) -> String {
        selection
            .projeto
            .map_or_else(|| PAGE.to_owned(), |p| link(p, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_lines_become_dates_dependencies_and_resources() {
        assert_eq!(holiday("7/9/2030").unwrap(), "2030-09-07".parse().unwrap());
        assert_eq!(
            holiday("2030-09-07").unwrap(),
            "2030-09-07".parse().unwrap()
        );
        assert!(holiday("31/02/2030").is_err());
        let deps = after("A-1;2\nB\n").unwrap();
        assert_eq!((deps[0].lag, deps[1].lag), (2, 0));
        assert!(after("A;x").is_err());
        let r = resources("Equipe 1;50,5\nGrua").unwrap();
        assert_eq!(r[0].share, "50.5".parse().unwrap());
        assert_eq!(r[1].share, "100".parse().unwrap());
    }
}
