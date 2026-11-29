use super::{
    contract_start_tests::{StartedFixture, scoped_grant, seed_started},
    *,
};
use canteiro_contracts::{measurement_records::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId, TenantId,
    measurement_records::{
        Competence, ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose,
        MeasurementState, ScheduleStatus,
    },
};
use canteiro_persistence::{auth::AuthStore, measurement_records::MeasurementVersionWrite};

fn entity() -> EntityId {
    EntityId::from_uuid(Uuid::new_v4()).unwrap()
}

async fn selection(f: &Fixture, person: &Person) -> ReliabilityScope {
    let scope = f.current_scope(person).await;
    ReliabilityScope {
        organization_id: scope.organization_id,
        context_version: scope.context_version,
    }
}

fn header(day: CivilDate, kind: MeasurementKind) -> HeaderInput {
    let financial = kind == MeasurementKind::Financial;
    HeaderInput {
        starts_on: day,
        ends_on: day,
        competence: Competence::for_day(day),
        kind,
        purpose: MeasurementPurpose::Partial,
        rhythm: financial.then_some(ExecutionRhythm::Regular),
        schedule_status: financial.then_some(ScheduleStatus::OnSchedule),
        physical_percent: None,
        explanation: if financial {
            String::new()
        } else {
            "Frente sem serviço executado no dia.".into()
        },
        evidence: vec![],
    }
}

fn command(
    context: ReliabilityScope,
    scope: MeasurementScope,
    day: CivilDate,
    kind: MeasurementKind,
) -> MeasurementCommand {
    MeasurementCommand {
        context,
        scope,
        measurement_id: entity(),
        expected_version: 0,
        reason: "Abrir período sintético da frente.".into(),
        operation_key: Uuid::new_v4().to_string(),
        change: MeasurementChange::Create {
            header: header(day, kind),
        },
    }
}

async fn recorder(f: &Fixture, started: &StartedFixture) -> ReliabilityScope {
    scoped_grant(
        f,
        TenantId::from_uuid(started.tenant).unwrap(),
        &started.owner,
        &started.owner,
        started.work,
        ("inspector", &["view", "record_execution"], 0),
    )
    .await;
    selection(f, &started.owner).await
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado e papéis distintos"]
async fn measurement_records_concurrent_independent_headers_and_zero_receipts() {
    let f = Fixture::new(8).await;
    let started = seed_started(&f).await;
    let context = recorder(&f, &started).await;
    let scope = MeasurementScope {
        contract_id: started.contract,
        work_id: started.work,
    };
    let command_a = command(
        context.clone(),
        scope,
        started.day,
        MeasurementKind::Financial,
    );
    let command_b = command(
        context.clone(),
        scope,
        started.day,
        MeasurementKind::Financial,
    );
    let token = &started.owner.token;
    let (a, b) = tokio::join!(
        f.service.measurement_execute(token, command_a.clone()),
        f.service.measurement_execute(token, command_b.clone()),
    );
    let (receipt, original) = match (a, b) {
        (Ok(receipt), Err(error)) => {
            assert_eq!(error.kind(), AuthErrorKind::InvalidInput);
            (receipt, command_a)
        }
        (Err(error), Ok(receipt)) => {
            assert_eq!(error.kind(), AuthErrorKind::InvalidInput);
            (receipt, command_b)
        }
        _ => panic!("apenas uma capa concorrente deve receber o primeiro número"),
    };
    assert_eq!(receipt.state, MeasurementState::Draft);
    assert_eq!((receipt.sequence, receipt.version), (1, 1));
    assert_eq!(
        f.service
            .measurement_execute(token, original.clone())
            .await
            .unwrap(),
        receipt
    );
    let reused = MeasurementCommand {
        reason: "Modificou o conteúdo após a primeira tentativa.".into(),
        ..original.clone()
    };
    assert_eq!(
        f.service
            .measurement_execute(token, reused)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );

    let zero = command(
        context.clone(),
        scope,
        started.day,
        MeasurementKind::NoProgress,
    );
    assert_eq!(
        f.service
            .measurement_execute(token, zero.clone())
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let discarded = f
        .service
        .measurement_execute(
            token,
            MeasurementCommand {
                context: context.clone(),
                scope,
                measurement_id: receipt.id,
                expected_version: 1,
                reason: "Retirada auditada antes do reconhecimento.".into(),
                operation_key: Uuid::new_v4().to_string(),
                change: MeasurementChange::Discard,
            },
        )
        .await
        .unwrap();
    assert_eq!(discarded.state, MeasurementState::Superseded);
    assert_eq!(discarded.version, 2);
    let zero = f.service.measurement_execute(token, zero).await.unwrap();
    assert_eq!(
        (zero.sequence, zero.state),
        (2, MeasurementState::NoProgress)
    );
    let overlap = command(
        context.clone(),
        scope,
        started.day,
        MeasurementKind::Financial,
    );
    assert_eq!(
        f.service
            .measurement_execute(token, overlap)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let tomorrow =
        CivilDate::from_naive_date(started.day.as_naive_date().succ_opt().unwrap()).unwrap();
    let subsequent = f
        .service
        .measurement_execute(
            token,
            command(context, scope, tomorrow, MeasurementKind::Financial),
        )
        .await
        .unwrap();
    assert_eq!(subsequent.sequence, 3);
    let page = f
        .service
        .measurement_page(
            token,
            MeasurementQuery {
                work_id: Some(scope.work_id),
                contract_id: Some(scope.contract_id),
                measurement_id: Some(zero.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let detail = page.detail.unwrap();
    assert_eq!(detail.header.kind, MeasurementKind::NoProgress);
    assert_eq!(detail.header.competence, Competence::for_day(started.day));
    assert!(!detail.has_calculation);
    assert!(detail.previous_definitive.is_none());
    assert!(page.last_definitive.is_none());
    let substitute = command(
        selection(&f, &started.owner).await,
        MeasurementScope {
            work_id: entity(),
            ..scope
        },
        started.day,
        MeasurementKind::NoProgress,
    );
    assert_eq!(
        f.service
            .measurement_execute(token, substitute)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado e papéis distintos"]
async fn measurement_records_financial_zero_and_reopen_after_successor_blocked_under_lock() {
    let f = Fixture::new(8).await;
    let started = seed_started(&f).await;
    let context = recorder(&f, &started).await;
    let scope = MeasurementScope {
        contract_id: started.contract,
        work_id: started.work,
    };
    let token = &started.owner.token;
    let draft = f
        .service
        .measurement_execute(
            token,
            command(
                context.clone(),
                scope,
                started.day,
                MeasurementKind::Financial,
            ),
        )
        .await
        .unwrap();
    let (tenant, contract, work, id, actor) = (
        started.tenant,
        scope.contract_id.as_uuid(),
        scope.work_id.as_uuid(),
        draft.id.as_uuid(),
        started.owner.id,
    );
    let store = AuthStore::new(f.database.clone());
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(actor).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx.measurement_chain_lock(tenant, contract, work)
        .await
        .unwrap();
    let current = tx
        .measurement_current(tenant, contract, work, id)
        .await
        .unwrap()
        .unwrap();
    // São posições sintéticas para testar a restrição de uma evolução posterior.
    // Nenhuma rota dessa etapa permite gravar os atos definitivos abaixo.
    let zero_result = r#"{"input":{"lines":[]},"result":{"total":"0.00"}}"#;
    let write = MeasurementVersionWrite::calculation(
        &current,
        actor,
        "Prévia financeira sintética inválida.",
        zero_result,
    );
    assert!(tx.measurement_append(&write).await.unwrap());
    let current = tx
        .measurement_current(tenant, contract, work, id)
        .await
        .unwrap()
        .unwrap();
    let mut write = MeasurementVersionWrite::calculation(
        &current,
        actor,
        "Simular cálculo definitivo em ensaio.",
        zero_result,
    );
    write.action = "definitive";
    write.state = "definitive";
    assert!(tx.measurement_append(&write).await.is_err());
    drop(tx);

    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(actor).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx.measurement_chain_lock(tenant, contract, work)
        .await
        .unwrap();
    let current = tx
        .measurement_current(tenant, contract, work, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current.version, 1);
    let positive = r#"{"input":{"lines":[]},"result":{"total":"20.00"}}"#;
    let write = MeasurementVersionWrite::calculation(
        &current,
        actor,
        "Posição sintética antes da sucessora.",
        positive,
    );
    assert!(tx.measurement_append(&write).await.unwrap());
    let current = tx
        .measurement_current(tenant, contract, work, id)
        .await
        .unwrap()
        .unwrap();
    let mut write = MeasurementVersionWrite::calculation(
        &current,
        actor,
        "Consolidar apenas no cenário sintético.",
        positive,
    );
    write.action = "definitive";
    write.state = "definitive";
    assert!(tx.measurement_append(&write).await.unwrap());
    tx.commit().await.unwrap();

    let next_day =
        CivilDate::from_naive_date(started.day.as_naive_date().succ_opt().unwrap()).unwrap();
    let zero = f
        .service
        .measurement_execute(
            token,
            command(context, scope, next_day, MeasurementKind::NoProgress),
        )
        .await
        .unwrap();
    let page = f
        .service
        .measurement_page(
            token,
            MeasurementQuery {
                work_id: Some(scope.work_id),
                contract_id: Some(scope.contract_id),
                measurement_id: Some(zero.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let prior = page.detail.unwrap().previous_definitive.unwrap();
    assert_eq!(
        (prior.id, prior.version, prior.state),
        (draft.id, 3, MeasurementState::Definitive)
    );

    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(actor).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx.measurement_chain_lock(tenant, contract, work)
        .await
        .unwrap();
    let current = tx
        .measurement_current(tenant, contract, work, id)
        .await
        .unwrap()
        .unwrap();
    let mut write = MeasurementVersionWrite::calculation(
        &current,
        actor,
        "Tentar reabrir após o período sucessor.",
        positive,
    );
    write.action = "reopen";
    write.state = "draft";
    write.calculation = None;
    assert!(tx.measurement_append(&write).await.is_err());
    drop(tx);
    let page = f
        .service
        .measurement_page(
            token,
            MeasurementQuery {
                work_id: Some(scope.work_id),
                contract_id: Some(scope.contract_id),
                measurement_id: Some(draft.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(page.detail.unwrap().summary.receipt.version, 3);
    f.close().await;
}
