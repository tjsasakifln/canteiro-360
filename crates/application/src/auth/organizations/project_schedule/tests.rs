//! #56 contra PostgreSQL real: previsão, linha de base e concorrência.
use super::{
    Fixture, contract_start_tests::scoped_grant, measurement_finalization_tests::seed_final_fixture,
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{project_schedule::*, projects::*};
use canteiro_domain::{EntityId, TenantId, project_schedule::*, projects::ProjectSpec};
use uuid::Uuid;

fn task(code: &str, duration: u32, after: &[&str]) -> Task {
    Task {
        code: code.into(),
        name: format!("Tarefa {code}"),
        duration,
        after: after
            .iter()
            .map(|t| Dependency {
                task: (*t).into(),
                lag: 0,
            })
            .collect(),
        not_before: None,
        resources: vec![],
        started_on: None,
        finished_on: None,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn forecast_moves_and_the_approved_baseline_stays() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let project: EntityId = f
        .service
        .projects_execute(
            &g.owner.token,
            ProjectCommand {
                context: x.owner_context.clone(),
                operation_key: Uuid::new_v4().to_string(),
                project_id: None,
                expected_version: None,
                reason: "Projeto de ensaio".into(),
                change: ProjectChange::Save {
                    spec: ProjectSpec {
                        title: "Projeto com prazo".into(),
                        discipline: "Estruturas".into(),
                        objective: "Planejar a entrega".into(),
                        scope: "Plantas e memoriais".into(),
                        external_reference: String::new(),
                        work_id: None,
                        stakeholder_ids: vec![],
                        deliveries: vec![],
                    },
                },
            },
        )
        .await
        .unwrap()
        .project
        .id
        .parse()
        .unwrap();
    let t = TenantId::from_uuid(g.tenant).unwrap();
    let (approver, approver_context, _) = &x.approvals[0];
    for (person, rights) in [
        (&g.owner, ("manager", &["view", "edit_project"][..], 0)),
        (
            &g.owner,
            ("approver", &["view", "approve_project_scope"][..], 0),
        ),
        (
            approver,
            ("approver", &["view", "approve_project_scope"][..], 0),
        ),
    ] {
        scoped_grant(&f, t, &g.owner, person, project, rights).await;
    }
    let command = |context: &canteiro_contracts::reliability::ReliabilityScope,
                   expected_version,
                   change| PlanCommand {
        context: context.clone(),
        project,
        expected_version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Planejamento de ensaio".into(),
        change,
    };
    let run = async |version, change| {
        f.service
            .plan_execute(&g.owner.token, command(&x.owner_context, version, change))
            .await
    };
    let page = async || {
        f.service
            .plan_page(&g.owner.token, None, Some(project))
            .await
            .unwrap()
            .detail
            .unwrap()
    };
    let start = "2026-01-05".parse().unwrap();
    let settings = |first| PlanChange::Settings {
        starts_on: start,
        status_on: start,
        calendar: WorkCalendar {
            working: [true, true, true, true, true, false, false],
            holidays: [].into(),
        },
        first,
    };
    let save = |replaces: Option<&str>, task| PlanChange::SaveTask {
        replaces: replaces.map(Into::into),
        task,
    };
    assert!(run(0, settings(None)).await.is_err());
    run(0, settings(Some(task("A", 2, &[])))).await.unwrap();
    // Duas edições da mesma versão: uma grava, a outra recebe conflito.
    let (one, two) = tokio::join!(
        run(1, save(None, task("B", 3, &["A"]))),
        run(1, save(None, task("C", 3, &["A"])))
    );
    assert_ne!(one.is_ok(), two.is_ok());
    let kept = if one.is_ok() { "B" } else { "C" };
    assert_eq!(one.and(two).unwrap_err().kind(), AuthErrorKind::Conflict);
    let p = page().await;
    assert_eq!(p.plan.as_ref().unwrap().working_days, 5);
    let cycle = run(2, save(Some("A"), task("A", 2, &[kept])))
        .await
        .unwrap_err();
    assert!(
        cycle.message().contains(&format!("A → {kept} → A")),
        "{cycle:?}"
    );
    assert_eq!(page().await.version, 2);
    let used = run(2, PlanChange::RemoveTask { code: "A".into() })
        .await
        .unwrap_err();
    assert!(used.message().contains(kept));

    // Aprovar cabe a outra pessoa, e o banco confere o mesmo.
    assert!(run(2, PlanChange::Approve).await.is_err());
    let forged = sqlx::query("INSERT INTO canteiro.project_schedule_baselines(tenant_id,project_id,sequence,schedule_version,ends_on,actor_id,operation_key,fingerprint,reason,payload) SELECT tenant_id,project_id,1,version,ends_on,actor_id,gen_random_uuid(),fingerprint,reason,'{}' FROM canteiro.project_schedule_versions WHERE project_id=$1 AND version=2")
        .bind(project.as_uuid()).execute(&f.admin).await.unwrap_err();
    assert_eq!(
        forged.as_database_error().unwrap().code().as_deref(),
        Some("CT360")
    );
    f.service
        .plan_execute(
            &approver.token,
            command(approver_context, 2, PlanChange::Approve),
        )
        .await
        .unwrap();

    // Atrasar A move a previsão. A linha de base conserva as datas aprovadas.
    let mut late = task("A", 2, &[]);
    late.started_on = Some(start);
    late.finished_on = Some("2026-01-12".parse().unwrap());
    let ahead = run(2, save(Some("A"), late.clone())).await.unwrap_err();
    assert!(ahead.message().contains("realizadas"));
    let PlanChange::Settings { calendar, .. } = settings(None) else {
        unreachable!()
    };
    run(
        2,
        PlanChange::Settings {
            starts_on: start,
            status_on: "2026-01-12".parse().unwrap(),
            calendar,
            first: None,
        },
    )
    .await
    .unwrap();
    run(3, save(Some("A"), late)).await.unwrap();
    let p = page().await;
    assert_eq!(
        p.plan.as_ref().unwrap().ends_on,
        "2026-01-15".parse().unwrap()
    );
    assert_eq!(p.baselines[0].plan.ends_on, "2026-01-09".parse().unwrap());
    assert_eq!((p.baselines.len(), p.history.len()), (1, 4));

    // Renomear uma tarefa preserva as dependências.
    let mut renamed = p.input.unwrap().tasks[0].clone();
    renamed.code = "A1".into();
    run(4, save(Some("A"), renamed)).await.unwrap();
    let tasks = page().await.input.unwrap().tasks;
    assert_eq!(tasks[1].after[0].task, "A1");
    assert!(
        f.service
            .plan_page(&g.supplier.token, None, Some(project))
            .await
            .is_err()
    );
    f.close().await;
}
