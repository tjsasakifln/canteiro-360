use super::contract_start_tests::{scoped_grant, seed_global_planned, seed_planned};
use super::*;
use canteiro_contracts::execution_planning::{PlanningChange, PlanningCommand};
use canteiro_domain::{
    EntityId, EntityVersion, TenantId,
    execution_planning::{
        ExtensionMemo, GroupShares, Milestone, PlanningScheduleInput, StageInput, StageItemInput,
    },
};

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, migrações e papel de execução distinto"]
async fn global_stages_close_the_budget_and_retain_the_version_pinned_by_approval() {
    let f = Fixture::new(8).await;
    let graph = seed_global_planned(&f).await;
    let owner = &graph.owner.token;
    let view = f
        .service
        .execution_planning_view(owner, None, Some(graph.contract), None)
        .await
        .unwrap();
    let detail = view.detail.unwrap();
    let initial = PlanningCommand {
        context: view.context.unwrap(),
        contract_id: graph.contract,
        expected_contract_version: detail.contract_version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Planejar o escopo contratado".into(),
        change: PlanningChange::CreateOriginalSchedule,
    };
    assert_eq!(
        f.service
            .execution_planning_execute(owner, initial.clone())
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let group = &detail.groups[0];
    let item = StageItemInput {
        service_id: group.services[0].id.clone(),
        internal_percent: None,
    };
    let make_stage = |acceptance: &str, items| StageInput {
        group: group.key.clone(),
        name: "Fundação".into(),
        acceptance: acceptance.into(),
        items,
    };
    let empty = PlanningCommand {
        operation_key: Uuid::new_v4().to_string(),
        change: PlanningChange::SaveGlobalPlan {
            expected_plan_version: None,
            stages: vec![make_stage("Medição de campo", vec![])],
        },
        ..initial.clone()
    };
    assert_eq!(
        f.service
            .execution_planning_execute(owner, empty)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let version_one = PlanningCommand {
        operation_key: Uuid::new_v4().to_string(),
        change: PlanningChange::SaveGlobalPlan {
            expected_plan_version: None,
            stages: vec![make_stage("Medição de campo", vec![item.clone()])],
        },
        ..initial.clone()
    };
    assert_eq!(
        f.service
            .execution_planning_execute(owner, version_one.clone())
            .await
            .unwrap()
            .version,
        1
    );
    assert!(
        f.service
            .execution_planning_execute(owner, version_one)
            .await
            .unwrap()
            .repeated
    );
    assert_eq!(
        f.service
            .execution_planning_execute(owner, initial.clone())
            .await
            .unwrap()
            .version,
        0
    );
    let tenant = TenantId::from_uuid(graph.tenant).unwrap();
    scoped_grant(
        &f,
        tenant,
        &graph.owner,
        &graph.approver,
        graph.contract,
        ("approver", &["view", "approve_change"], 0),
    )
    .await;
    let approver = &graph.approver.token;
    let approval_context = f
        .service
        .execution_planning_view(approver, None, Some(graph.contract), Some(0))
        .await
        .unwrap()
        .context
        .unwrap();
    f.service
        .execution_planning_execute(
            approver,
            PlanningCommand {
                context: approval_context,
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::ApproveSchedule {
                    schedule_version: 0,
                },
                ..initial.clone()
            },
        )
        .await
        .unwrap();
    let altered = PlanningCommand {
        operation_key: Uuid::new_v4().to_string(),
        change: PlanningChange::SaveGlobalPlan {
            expected_plan_version: Some(1),
            stages: vec![make_stage("Medição e vistoria conjunta", vec![item])],
        },
        ..initial
    };
    assert_eq!(
        f.service
            .execution_planning_execute(owner, altered)
            .await
            .unwrap()
            .version,
        2
    );
    let result = f
        .service
        .execution_planning_view(owner, None, Some(graph.contract), Some(0))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(
        result.selected_schedule.unwrap().global_plan_version,
        Some(1)
    );
    let latest = result.current_global_plan.unwrap();
    let previous = result.pinned_global_plan.unwrap();
    assert_eq!((latest.version, previous.version), (2, 1));
    assert_eq!(previous.plan.stages[0].acceptance, "Medição de campo");
    assert_eq!(latest.plan.amount.to_string(), "123.45");
    assert_eq!(
        latest.plan.stages[0].items[0].distributed_amount,
        latest.plan.stages[0].base_amount
    );
    assert!(sqlx::query("UPDATE canteiro.contract_global_plans SET payload=payload WHERE tenant_id=$1 AND contract_id=$2 AND version=1")
        .bind(graph.tenant).bind(graph.contract.as_uuid()).execute(&f.admin).await.is_err());
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, migrações e papel de execução distinto"]
async fn approved_zero_remains_immutable_and_work_grants_cover_reads_writes_and_replays() {
    let f = Fixture::new(8).await;
    let started = seed_planned(&f).await;
    let tenant = TenantId::from_uuid(started.tenant).unwrap();
    let owner_token = &started.owner.token;
    let owner = f
        .service
        .execution_planning_view(owner_token, None, Some(started.contract), None)
        .await
        .unwrap();
    let detail = owner.detail.unwrap();
    assert!(detail.selected_schedule.is_none());
    let context = owner.context.unwrap();
    let initial = PlanningCommand {
        reason: "Copiar a proposta contratada".into(),
        context: context.clone(),
        contract_id: started.contract,
        operation_key: Uuid::new_v4().to_string(),
        expected_contract_version: detail.contract_version,
        change: PlanningChange::CreateOriginalSchedule,
    };
    let served = f
        .service
        .execution_planning_execute(owner_token, initial.clone())
        .await
        .unwrap();
    assert_eq!(served.version, 0);
    assert!(!served.repeated);
    let repeated = f
        .service
        .execution_planning_execute(owner_token, initial.clone())
        .await
        .unwrap();
    assert!(repeated.repeated);

    for actor in [&started.owner, &started.approver] {
        scoped_grant(
            &f,
            tenant,
            &started.owner,
            actor,
            started.contract,
            ("approver", &["view", "approve_change"], 0),
        )
        .await;
    }
    let approver_token = &started.approver.token;
    let proposed_orig = f
        .service
        .execution_planning_view(approver_token, None, Some(started.contract), Some(0))
        .await
        .unwrap();
    assert!(
        proposed_orig
            .detail
            .as_ref()
            .unwrap()
            .selected_schedule
            .as_ref()
            .unwrap()
            .approved_at
            .is_none()
    );
    let self_approval = f
        .service
        .execution_planning_execute(
            owner_token,
            PlanningCommand {
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::ApproveSchedule {
                    schedule_version: 0,
                },
                ..initial.clone()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(self_approval.kind(), AuthErrorKind::InvalidInput);
    f.service
        .execution_planning_execute(
            approver_token,
            PlanningCommand {
                context: proposed_orig.context.unwrap(),
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::ApproveSchedule {
                    schedule_version: 0,
                },
                ..initial
            },
        )
        .await
        .unwrap();
    let original = f
        .service
        .execution_planning_view(owner_token, Some(&context), Some(started.contract), Some(0))
        .await
        .unwrap()
        .detail
        .unwrap()
        .selected_schedule
        .unwrap();
    assert_eq!(original.version, 0);
    assert!(original.approved_at.is_some());
    let original_value = original.schedule.clone();
    let start = original_value.starts_on;
    assert_eq!(start, started.day);
    assert_eq!(original_value.total.to_string(), "123.45");
    let future = canteiro_domain::calendar::execution_end(start, 6).unwrap();

    scoped_grant(
        &f,
        tenant,
        &started.owner,
        &started.supplier,
        started.contract,
        ("viewer", &["view"], 0),
    )
    .await;
    let denied = f
        .service
        .execution_planning_view(&started.supplier.token, None, Some(started.contract), None)
        .await
        .unwrap_err();
    assert_eq!(denied.kind(), AuthErrorKind::Forbidden);
    scoped_grant(
        &f,
        tenant,
        &started.owner,
        &started.supplier,
        started.work,
        ("viewer", &["view"], 0),
    )
    .await;
    assert!(
        f.service
            .execution_planning_view(
                &started.supplier.token,
                None,
                Some(started.contract),
                Some(0)
            )
            .await
            .unwrap()
            .detail
            .unwrap()
            .selected_schedule
            .is_some()
    );

    let proposal = PlanningScheduleInput {
        starts_on: start,
        ends_on: original_value.ends_on,
        effective_on: future,
        calendar: original_value.calendar,
        groups: original_value
            .groups
            .iter()
            .map(|g| GroupShares {
                group: g.key.clone(),
                percentages: g.periods.iter().map(|p| p.percentage).collect(),
            })
            .collect(),
        milestones: vec![Milestone {
            name: "Inspeção de ensaio".into(),
            on: future,
        }],
        extension: None,
    };
    let input = PlanningCommand {
        reason: "Planejar vistoria futura".into(),
        context: context.clone(),
        contract_id: started.contract,
        operation_key: Uuid::new_v4().to_string(),
        expected_contract_version: detail.contract_version,
        change: PlanningChange::ProposeSchedule {
            expected_schedule_version: 0,
            schedule: proposal.clone(),
        },
    };
    let mut wrong_document = proposal.clone();
    wrong_document.ends_on =
        canteiro_domain::calendar::execution_end(wrong_document.ends_on, 1).unwrap();
    wrong_document.extension = Some(ExtensionMemo {
        document_id: EntityId::from_uuid(Uuid::new_v4()).unwrap(),
        document_version: EntityVersion::INITIAL,
        memory: "Memória fictícia para prorrogar o prazo".into(),
    });
    let rejected = f
        .service
        .execution_planning_execute(
            owner_token,
            PlanningCommand {
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::ProposeSchedule {
                    expected_schedule_version: 0,
                    schedule: wrong_document,
                },
                ..input.clone()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(rejected.kind(), AuthErrorKind::InvalidInput);
    let (one, two) = tokio::join!(
        f.service
            .execution_planning_execute(owner_token, input.clone()),
        f.service
            .execution_planning_execute(owner_token, input.clone()),
    );
    let one = one.unwrap();
    let two = two.unwrap();
    assert_eq!((one.version, two.version), (1, 1));
    assert_ne!(one.repeated, two.repeated);
    let obsolete = f
        .service
        .execution_planning_execute(
            owner_token,
            PlanningCommand {
                operation_key: Uuid::new_v4().to_string(),
                ..input.clone()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(obsolete.kind(), AuthErrorKind::Conflict);

    let view = f
        .service
        .execution_planning_view(approver_token, None, Some(started.contract), Some(1))
        .await
        .unwrap();
    assert_eq!(view.detail.unwrap().effective_schedule_version, Some(0));
    let approved = f
        .service
        .execution_planning_execute(
            approver_token,
            PlanningCommand {
                context: view.context.unwrap(),
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::ApproveSchedule {
                    schedule_version: 1,
                },
                ..input.clone()
            },
        )
        .await
        .unwrap();
    assert_eq!(approved.version, 1);
    let old = f
        .service
        .execution_planning_view(owner_token, Some(&context), Some(started.contract), Some(0))
        .await
        .unwrap()
        .detail
        .unwrap()
        .selected_schedule
        .unwrap();
    assert_eq!(old.schedule, original_value);

    sqlx::query(
        "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(),version=version+1
                  WHERE tenant_id=$1 AND scope_id=$2 AND user_id=$3 AND revoked_at IS NULL",
    )
    .bind(started.tenant)
    .bind(started.work.as_uuid())
    .bind(started.owner.id)
    .execute(&f.admin)
    .await
    .unwrap();
    assert_eq!(
        f.service
            .execution_planning_execute(owner_token, input)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    assert_eq!(
        f.service
            .execution_planning_view(owner_token, Some(&context), Some(started.contract), Some(1))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
}
