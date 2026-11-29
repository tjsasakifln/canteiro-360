use super::{
    Fixture, Uuid,
    contract_start_tests::{scoped_grant, seed_started},
};
use canteiro_contracts::{
    measurement_records::{
        MeasurementChange, MeasurementCommand, MeasurementQuery, MeasurementScope,
    },
    measurement_workbench::{AmountEdit, GroupEntry, WorkbenchCommand, WorkbenchConfirmation},
};
use canteiro_domain::{
    EntityId, TenantId,
    measurement_calculation::AccumulatedInput,
    measurement_records::{
        Competence, ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose,
        ScheduleStatus,
    },
};

#[tokio::test]
#[ignore = "requer PostgreSQL de teste local e papéis distintos"]
async fn exact_calculation_confirmation_is_serial_and_only_writes_draft() {
    let f = Fixture::new(10).await;
    let g = seed_started(&f).await;
    scoped_grant(
        &f,
        TenantId::from_uuid(g.tenant).unwrap(),
        &g.owner,
        &g.owner,
        g.work,
        ("inspector", &["view", "record_execution"], 1000),
    )
    .await;
    let token = &g.owner.token;
    let context = f
        .service
        .measurement_page(token, MeasurementQuery::default())
        .await
        .unwrap()
        .context
        .unwrap();
    let scope = MeasurementScope {
        contract_id: g.contract,
        work_id: g.work,
    };
    let measurement = EntityId::from_uuid(Uuid::new_v4()).unwrap();
    let header = f
        .service
        .measurement_execute(
            token,
            MeasurementCommand {
                context: context.clone(),
                scope,
                measurement_id: measurement,
                expected_version: 0,
                operation_key: Uuid::new_v4().to_string(),
                reason: "Medição sintética do quantitativo".into(),
                change: MeasurementChange::Create {
                    header: HeaderInput {
                        starts_on: g.day,
                        ends_on: g.day,
                        competence: g.day.to_string()[..7].parse::<Competence>().unwrap(),
                        kind: MeasurementKind::Financial,
                        purpose: MeasurementPurpose::Partial,
                        rhythm: Some(ExecutionRhythm::Regular),
                        schedule_status: Some(ScheduleStatus::OnSchedule),
                        physical_percent: None,
                        explanation: String::new(),
                        evidence: vec![],
                    },
                },
            },
        )
        .await
        .unwrap();
    let before = f
        .service
        .measurement_workbench(token, scope, measurement)
        .await
        .unwrap();
    assert!(before.saved.is_none());
    let line = &before.basis.lines[0];
    let edit = AmountEdit {
        id: line.id.clone(),
        accumulated: Some(AccumulatedInput::Percent {
            value: "50".parse().unwrap(),
        }),
    };
    let command = WorkbenchCommand {
        context,
        scope,
        measurement,
        expected_version: header.version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Checagem sintética da memória acumulada".into(),
        edits: vec![edit],
        group: None,
    };
    let mut bad = command.clone();
    bad.edits[0].accumulated = Some(AccumulatedInput::Percent {
        value: "101".parse().unwrap(),
    });
    assert!(
        f.service
            .measurement_workbench_preview(token, &bad)
            .await
            .is_err()
    );
    let preview = f
        .service
        .measurement_workbench_preview(token, &command)
        .await
        .unwrap();
    assert_eq!(preview.result.total, "61.72".parse().unwrap());
    let mut group = command.clone();
    group.edits.clear();
    group.group = Some(GroupEntry {
        group: line.group.clone(),
        accumulated: "50".parse().unwrap(),
    });
    assert_eq!(
        f.service
            .measurement_workbench_preview(token, &group)
            .await
            .unwrap()
            .result,
        preview.result
    );
    let unchanged = f
        .service
        .measurement_workbench(token, scope, measurement)
        .await
        .unwrap();
    assert!(unchanged.saved.is_none());
    assert_eq!(unchanged.version, header.version);
    let forged = WorkbenchConfirmation {
        command: command.clone(),
        confirmation: "resultado alterado".into(),
    };
    assert!(
        f.service
            .measurement_workbench_confirm(token, forged)
            .await
            .is_err()
    );
    let valid = WorkbenchConfirmation {
        command,
        confirmation: preview.confirmation,
    };
    let (left, right) = tokio::join!(
        f.service
            .measurement_workbench_confirm(token, valid.clone()),
        f.service
            .measurement_workbench_confirm(token, valid.clone()),
    );
    let (left, right) = (left.unwrap(), right.unwrap());
    assert_eq!(left.version, header.version + 1);
    assert_eq!(left.version, right.version);
    assert_ne!(left.repeated, right.repeated);
    let states:Vec<String>=sqlx::query_scalar(
        "SELECT state FROM canteiro.measurement_versions WHERE tenant_id=$1 AND id=$2 ORDER BY version",
    ).bind(g.tenant).bind(measurement.as_uuid()).fetch_all(&f.admin).await.unwrap();
    assert_eq!(states, ["draft", "draft"]);
    let after = f
        .service
        .measurement_workbench(token, scope, measurement)
        .await
        .unwrap();
    assert_eq!(after.saved.unwrap().result, preview.result);
    let mut reuse = valid;
    reuse.command.reason = "Outro conteúdo com chave já utilizada".into();
    assert!(
        f.service
            .measurement_workbench_confirm(token, reuse)
            .await
            .is_err()
    );
    assert!(
        f.service
            .measurement_workbench(&g.supplier.token, scope, measurement)
            .await
            .is_err()
    );
    f.close().await;
}
