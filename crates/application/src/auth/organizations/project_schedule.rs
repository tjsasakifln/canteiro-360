//! #56. Previsão calculada no servidor, separada da linha de base aprovada.
use super::{
    authorized_requests::entity,
    contract_start::today,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{project_schedule::*, reliability::ReliabilityScope};
use canteiro_domain::{EntityId, access::AccessAction, project_schedule::ScheduleInput};
use canteiro_persistence::project_schedule::PlanWrite;
use serde::de::DeserializeOwned;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn read<T: DeserializeOwned>(raw: &str) -> Result<T, AuthError> {
    serde_json::from_str(raw).map_err(|_| AuthError::unavailable())
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}

const fn needs(change: &PlanChange) -> AccessAction {
    match change {
        PlanChange::Approve => AccessAction::ApproveProjectScope,
        _ => AccessAction::EditProject,
    }
}

fn apply(current: Option<ScheduleInput>, change: &PlanChange) -> Result<ScheduleInput, AuthError> {
    let missing = || invalid("Crie o cronograma com o calendário e a primeira tarefa.");
    Ok(match change {
        PlanChange::Settings {
            starts_on,
            status_on,
            calendar,
            first,
        } => ScheduleInput {
            starts_on: *starts_on,
            status_on: *status_on,
            calendar: calendar.clone(),
            tasks: match (current, first) {
                (Some(s), None) => s.tasks,
                (None, Some(task)) => vec![task.clone()],
                _ => return Err(missing()),
            },
        },
        PlanChange::SaveTask { replaces, task } => {
            let mut s = current.ok_or_else(missing)?;
            match replaces {
                Some(old) => {
                    let slot = s
                        .tasks
                        .iter_mut()
                        .find(|t| t.code == *old)
                        .ok_or_else(record_conflict)?;
                    *slot = task.clone();
                    if *old != task.code {
                        for dep in s
                            .tasks
                            .iter_mut()
                            .flat_map(|t| &mut t.after)
                            .filter(|d| d.task == *old)
                        {
                            dep.task.clone_from(&task.code);
                        }
                    }
                }
                None => s.tasks.push(task.clone()),
            }
            s
        }
        PlanChange::RemoveTask { code } => {
            let mut s = current.ok_or_else(missing)?;
            if let Some(user) = s
                .tasks
                .iter()
                .find(|t| t.after.iter().any(|d| d.task == *code))
            {
                return Err(invalid(format!(
                    "A tarefa {} depende desta. Mude a dependência antes de retirar.",
                    user.code
                )));
            }
            let before = s.tasks.len();
            s.tasks.retain(|t| t.code != *code);
            if s.tasks.len() == before {
                return Err(record_conflict());
            }
            s
        }
        PlanChange::Approve => current.ok_or_else(missing)?,
    })
}

impl AuthService {
    pub async fn plan_execute(
        &self,
        token: &str,
        command: PlanCommand,
    ) -> Result<PlanReceipt, AuthError> {
        self.limit("project-schedule", token, 90, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("project-schedule-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let project = command.project.as_uuid();
        let action = needs(&command.change);
        let approves = matches!(command.change, PlanChange::Approve);
        if approves {
            require_mfa(&a.actor)?;
        }
        a.require(project, action, tx.now().await?)?;
        tx.project_record_lock(a.tenant, project).await?;
        if let Some((actor, print, version)) =
            tx.project_schedule_operation(a.tenant, operation).await?
        {
            if actor != a.actor.id || print != fingerprint {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(PlanReceipt {
                version,
                repeated: true,
            });
        }
        let stored = tx.project_schedule(a.tenant, project).await?;
        let version = stored.as_ref().map_or(0, |s| s.0);
        if version != command.expected_version {
            return Err(record_conflict());
        }
        let author = stored.as_ref().map(|s| s.1);
        let current = stored.map(|s| read::<ScheduleInput>(&s.2)).transpose()?;
        let input = apply(current, &command.change)?;
        if input.status_on > today(tx.now().await?)? {
            return Err(invalid("A data de corte não pode estar no futuro."));
        }
        let plan = input.plan().map_err(failure)?;
        self.record_revalidate(&mut tx, token, &a, project, action)
            .await?;
        let write = PlanWrite {
            tenant: a.tenant,
            project,
            version: if approves { version } else { version + 1 },
            ends_on: plan.ends_on.as_naive_date(),
            payload: &if approves {
                json(&plan)?
            } else {
                json(&input)?
            },
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
            reason: why,
        };
        let note = if approves {
            if author == Some(a.actor.id) {
                return Err(invalid(
                    "Quem salvou esta versão do cronograma não a aprova como linha de base.",
                ));
            }
            let baselines = tx.project_baselines(a.tenant, project).await?;
            if baselines
                .iter()
                .map(|b| read::<Baseline>(b))
                .collect::<Result<Vec<_>, _>>()?
                .iter()
                .any(|b| b.schedule_version == version)
            {
                return Err(invalid("Esta versão já é uma linha de base."));
            }
            tx.project_baseline_insert(&write).await?;
            format!("Linha de base aprovada, com fim em {}.", plan.ends_on)
        } else {
            tx.project_schedule_insert(&write).await?;
            format!(
                "Previsão versão {}, com fim em {}. Linha de base mantida.",
                write.version, plan.ends_on
            )
        };
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "cronograma_projeto",
            Some(project),
            &note,
        )
        .await?;
        let version = write.version;
        tx.commit().await?;
        Ok(PlanReceipt {
            version,
            repeated: false,
        })
    }

    pub async fn plan_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<PlanPage, AuthError> {
        self.limit("project-schedule-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = PlanPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            projects: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let now = tx.now().await?;
        page.projects = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "project" && a.permits(s.id, AccessAction::View, now))
            .map(|s| Ok((entity(s.id)?, s.name.clone())))
            .collect::<Result<_, AuthError>>()?;
        if let Some(project) = selected {
            let label = page
                .projects
                .iter()
                .find(|p| p.0 == project)
                .map(|p| p.1.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(detail(&mut tx, &a, project, label).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    project: EntityId,
    label: String,
) -> Result<PlanDetail, AuthError> {
    let id = project.as_uuid();
    let now = tx.now().await?;
    let stored = tx.project_schedule(a.tenant, id).await?;
    let version = stored.as_ref().map_or(0, |s| s.0);
    let mine = stored.as_ref().is_some_and(|s| s.1 == a.actor.id);
    let input = stored.map(|s| read::<ScheduleInput>(&s.2)).transpose()?;
    let plan = input
        .as_ref()
        .map(ScheduleInput::plan)
        .transpose()
        .map_err(|_| AuthError::unavailable())?;
    let baselines = tx
        .project_baselines(a.tenant, id)
        .await?
        .iter()
        .map(|b| read::<Baseline>(b))
        .collect::<Result<Vec<_>, _>>()?;
    let approved = baselines.iter().any(|b| b.schedule_version == version);
    Ok(PlanDetail {
        project,
        label,
        today: today(now)?,
        version,
        history: tx
            .project_schedule_history(a.tenant, id)
            .await?
            .iter()
            .map(|r| read(r))
            .collect::<Result<_, _>>()?,
        may_edit: a.permits(id, AccessAction::EditProject, now),
        may_approve: a.actor.mfa
            && !mine
            && !approved
            && input.is_some()
            && a.permits(id, AccessAction::ApproveProjectScope, now),
        input,
        plan,
        baselines,
    })
}
