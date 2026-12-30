use super::{
    Fixture, Person, Uuid,
    contract_start_tests::{accepted_pdf, scoped_grant, seed_started_with_adjustment},
    measurement_corrections_tests::{correction, decide, page as corrections},
    measurement_finalization_tests::seed_final_fixture_with_adjustment,
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{
    authorized_requests::CorrectionChange,
    measurement_adjustment::{
        AdjustmentChange, AdjustmentCommand, AdjustmentQuery, DocumentReference,
    },
    measurement_records::{MeasurementChange, MeasurementCommand},
    measurement_workbench::{AmountEdit, WorkbenchCommand, WorkbenchConfirmation},
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    CivilDate, EntityId, TenantId,
    contracts::{AdjustmentMode, AdjustmentPolicy},
    measurement_adjustment::{AdjustmentStatus, IndexQuality, ObservationInput, competence},
    measurement_calculation::AccumulatedInput,
    measurement_records::{
        Competence, ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose,
        ScheduleStatus,
    },
};

fn anniversary_anchor(day: CivilDate, back: u16) -> CivilDate {
    let text = day.to_string();
    let year = text[..4].parse::<u16>().unwrap() - back;
    format!("{year:04}-{}-01", &text[5..7]).parse().unwrap()
}
fn operation() -> String {
    Uuid::new_v4().to_string()
}

async fn context(f: &Fixture, p: &Person) -> ReliabilityScope {
    let scope = f.current_scope(p).await;
    ReliabilityScope {
        organization_id: scope.organization_id,
        context_version: scope.context_version,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local e usuários de migração e aplicação distintos"]
async fn measurement_adjustment_published_source_isolated_frozen_and_recomputed_on_edit() {
    let f = Fixture::new(10).await;
    let g = seed_started_with_adjustment(&f, |day| AdjustmentPolicy::Index {
        mode: AdjustmentMode::PerService,
        source: "Série prevista na cláusula".into(),
        price_base_on: anniversary_anchor(day, 2),
        reference_on: anniversary_anchor(day, 1),
        interval_months: 12,
        allow_negative: false,
    })
    .await;
    let tenant = TenantId::from_uuid(g.tenant).unwrap();
    scoped_grant(
        &f,
        tenant,
        &g.owner,
        &g.owner,
        g.work,
        ("inspector", &["view", "record_execution"], 0),
    )
    .await;
    let document = DocumentReference {
        id: accepted_pdf(
            &f,
            tenant,
            &g.owner,
            g.work,
            "Memória e fonte da série do ensaio",
            "technical",
        )
        .await,
        version: 1,
    };
    let token = &g.owner.token;
    let context = context(&f, &g.owner).await;
    let query = AdjustmentQuery {
        obra: g.work,
        contrato: g.contract,
        medicao: None,
        versao: None,
    };
    let basis = f.service.adjustment_page(token, query).await.unwrap();
    assert_eq!(basis.mode, Some(AdjustmentMode::PerService));
    assert_eq!(basis.revision, 0);
    assert!(!basis.frozen);
    assert!(
        f.service
            .adjustment_page(&g.supplier.token, query)
            .await
            .is_err()
    );
    let service = basis.services[0].id.clone();
    let source = "Série alternativa documentada".to_owned();
    let choose = AdjustmentCommand {
        context: context.clone(),
        query,
        expected_revision: 0,
        operation_key: operation(),
        reason: "Preservar a série assinada do serviço sintético".into(),
        change: AdjustmentChange::ServiceSeries {
            service: service.clone(),
            source: source.clone(),
            document,
        },
    };
    let (first, second) = tokio::join!(
        f.service.adjustment_execute(token, choose.clone()),
        f.service.adjustment_execute(token, choose.clone())
    );
    let (first, second) = (first.unwrap(), second.unwrap());
    assert_eq!(first.revision, 1);
    assert_eq!(first.revision, second.revision);
    assert_ne!(first.repeated, second.repeated);
    let base = AdjustmentCommand {
        context: context.clone(),
        query,
        expected_revision: 1,
        operation_key: operation(),
        reason: "Publicar o índice de base do ensaio".into(),
        change: AdjustmentChange::Observation {
            input: ObservationInput {
                source: source.clone(),
                competence: anniversary_anchor(g.day, 2),
                value: "100".parse().unwrap(),
                quality: IndexQuality::Published,
                published_on: anniversary_anchor(g.day, 2),
            },
            document,
        },
    };
    assert_eq!(
        f.service
            .adjustment_execute(token, base)
            .await
            .unwrap()
            .revision,
        2
    );
    let id = EntityId::from_uuid(Uuid::new_v4()).unwrap();
    let head = f
        .service
        .measurement_execute(
            token,
            MeasurementCommand {
                context: context.clone(),
                scope: query.scope(),
                measurement_id: id,
                expected_version: 0,
                operation_key: operation(),
                reason: "Abrir capa de medição com reajuste".into(),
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
    let after = AdjustmentQuery {
        medicao: Some(id),
        ..query
    };
    assert!(
        f.service
            .adjustment_page(token, after)
            .await
            .unwrap()
            .frozen
    );
    let mut changing = choose;
    changing.expected_revision = 2;
    changing.operation_key = operation();
    let err = f
        .service
        .adjustment_execute(token, changing)
        .await
        .unwrap_err();
    assert!(err.message().contains("congelados"));

    let calculate = |version: i64, line: String, percent: &str| WorkbenchCommand {
        context: context.clone(),
        scope: query.scope(),
        measurement: id,
        expected_version: version,
        operation_key: operation(),
        reason: "Registrar quantitativo de ensaio".into(),
        edits: vec![AmountEdit {
            id: line,
            accumulated: Some(AccumulatedInput::Percent {
                value: percent.parse().unwrap(),
            }),
        }],
        group: None,
    };
    let workspace = f
        .service
        .measurement_workbench(token, query.scope(), id)
        .await
        .unwrap();
    let line = workspace.basis.lines[0].id.clone();
    let command = calculate(head.version, line.clone(), "100");
    let preview = f
        .service
        .measurement_workbench_preview(token, &command)
        .await
        .unwrap();
    let saved = f
        .service
        .measurement_workbench_confirm(
            token,
            WorkbenchConfirmation {
                command,
                confirmation: preview.confirmation,
            },
        )
        .await
        .unwrap();

    let without = f.service.adjustment_page(token, after).await.unwrap();
    let pending = without.calculation.unwrap();
    assert_eq!(pending.status, AdjustmentStatus::Pending);
    assert_eq!(pending.lines[0].index_current_on, Some(competence(g.day)));
    assert!(pending.lines[0].amount.is_none());
    assert!(!without.technically_checked);

    let publication = AdjustmentCommand {
        context: context.clone(),
        query: AdjustmentQuery {
            versao: Some(saved.version),
            ..after
        },
        expected_revision: 2,
        operation_key: operation(),
        reason: "Anexar publicação do aniversário vigente".into(),
        change: AdjustmentChange::Observation {
            input: ObservationInput {
                source,
                competence: competence(g.day),
                value: "105".parse().unwrap(),
                quality: IndexQuality::Published,
                published_on: g.day,
            },
            document,
        },
    };
    assert_eq!(
        f.service
            .adjustment_execute(token, publication.clone())
            .await
            .unwrap()
            .revision,
        3
    );
    let recovered = f
        .service
        .adjustment_page(token, after)
        .await
        .unwrap()
        .calculation
        .unwrap();
    assert_eq!(recovered.status, AdjustmentStatus::Definitive);
    assert_eq!(recovered.amount, "6.17".parse().unwrap());
    assert_eq!(recovered.window.measurement_version, saved.version);
    let mut trying_overwrite = publication;
    trying_overwrite.expected_revision = 3;
    trying_overwrite.operation_key = operation();
    let err = f
        .service
        .adjustment_execute(token, trying_overwrite)
        .await
        .unwrap_err();
    assert!(err.message().contains("publicação definitiva"));

    let command = calculate(saved.version, line, "75");
    let preview = f
        .service
        .measurement_workbench_preview(token, &command)
        .await
        .unwrap();
    let edited = f
        .service
        .measurement_workbench_confirm(
            token,
            WorkbenchConfirmation {
                command,
                confirmation: preview.confirmation,
            },
        )
        .await
        .unwrap();
    let current = f
        .service
        .adjustment_page(token, after)
        .await
        .unwrap()
        .calculation
        .unwrap();
    assert_eq!(current.window.measurement_version, edited.version);
    assert_eq!(current.amount, "4.62".parse().unwrap());
    assert_ne!(current.amount, recovered.amount);
    let old = f
        .service
        .adjustment_page(
            token,
            AdjustmentQuery {
                versao: Some(saved.version),
                ..after
            },
        )
        .await
        .unwrap();
    assert!(!old.may_manage && !old.draft);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local e política de aprovação assinada para o ensaio"]
async fn measurement_adjustment_only_complements_provisional_amount_after_real_release() {
    let f = Fixture::new(10).await;
    let source = "Série de ensaio da obra".to_owned();
    let fixture = seed_final_fixture_with_adjustment(&f, |day| AdjustmentPolicy::Index {
        mode: AdjustmentMode::PerWork,
        source: source.clone(),
        price_base_on: anniversary_anchor(day, 2),
        reference_on: anniversary_anchor(day, 1),
        interval_months: 12,
        allow_negative: false,
    })
    .await;
    let g = &fixture.graph;
    let tenant = TenantId::from_uuid(g.tenant).unwrap();
    scoped_grant(
        &f,
        tenant,
        &g.owner,
        &g.approver,
        g.contract,
        ("approver", &["view", "approve_change"], 500),
    )
    .await;
    let document = DocumentReference {
        id: accepted_pdf(
            &f,
            tenant,
            &g.owner,
            g.work,
            "Série e memória do reajuste reconhecido",
            "technical",
        )
        .await,
        version: 1,
    };
    let scope = AdjustmentQuery {
        obra: g.work,
        contrato: g.contract,
        medicao: None,
        versao: None,
    };
    let owner_context = fixture.owner_context.clone();
    let oversight = context(&f, &g.approver).await;
    let index = |expect, competence, value: &str, quality| AdjustmentCommand {
        context: owner_context.clone(),
        query: scope,
        expected_revision: expect,
        operation_key: operation(),
        reason: "Conservar publicação sintética com sua data e competência".into(),
        change: AdjustmentChange::Observation {
            input: ObservationInput {
                source: source.clone(),
                competence,
                value: value.parse().unwrap(),
                quality,
                published_on: g.day,
            },
            document,
        },
    };
    let mutate = |expected_revision, query, reason: &str, change, context: ReliabilityScope| {
        AdjustmentCommand {
            context,
            query,
            expected_revision,
            operation_key: operation(),
            reason: reason.into(),
            change,
        }
    };
    for cmd in [
        index(
            0,
            anniversary_anchor(g.day, 2),
            "100",
            IndexQuality::Published,
        ),
        index(1, competence(g.day), "110", IndexQuality::Provisional),
    ] {
        f.service
            .adjustment_execute(&g.owner.token, cmd)
            .await
            .unwrap();
    }
    let (target, v) = fixture
        .ready(&f, g.day, MeasurementPurpose::Partial, "80")
        .await;
    let query = AdjustmentQuery {
        medicao: Some(target.measurement),
        versao: Some(v.get()),
        ..scope
    };
    let pending = f
        .service
        .adjustment_page(&g.owner.token, query)
        .await
        .unwrap();
    assert_eq!(
        pending.calculation.as_ref().unwrap().status,
        AdjustmentStatus::Provisional
    );
    assert_eq!(pending.calculation.unwrap().amount, "80".parse().unwrap());
    assert!(pending.technically_checked);
    let propose = mutate(
        2,
        query,
        "Propor estimativa comprovada de oitenta reais",
        AdjustmentChange::Propose {
            manual_amount: None,
            document,
        },
        owner_context.clone(),
    );
    assert_eq!(
        f.service
            .adjustment_execute(&g.owner.token, propose)
            .await
            .unwrap()
            .revision,
        3
    );
    let approval = mutate(
        3,
        query,
        "Autorizar a estimativa para esta revisão e memória",
        AdjustmentChange::Approve {
            proposed_revision: 3,
        },
        oversight.clone(),
    );
    assert!(
        f.service
            .adjustment_execute(&g.owner.token, approval.clone())
            .await
            .is_err()
    );
    assert_eq!(
        f.service
            .adjustment_execute(&g.approver.token, approval)
            .await
            .unwrap()
            .revision,
        4
    );
    let final_record = fixture.consolidate(&f, target, v).await;
    let finalized = AdjustmentQuery {
        versao: Some(final_record.version.get()),
        ..query
    };
    let prior = f
        .service
        .adjustment_page(&g.owner.token, finalized)
        .await
        .unwrap();
    assert!(prior.complement.is_none());
    assert_eq!(prior.calculation.unwrap().amount, "80".parse().unwrap());

    let mut publication = index(4, competence(g.day), "111.875", IndexQuality::Published);
    if let AdjustmentChange::Observation { input, .. } = &mut publication.change {
        input.published_on = canteiro_domain::calendar::execution_end(g.day, 1).unwrap();
    }
    assert_eq!(
        f.service
            .adjustment_execute(&g.owner.token, publication)
            .await
            .unwrap()
            .revision,
        5
    );
    assert!(
        f.service
            .adjustment_page(&g.owner.token, finalized)
            .await
            .unwrap()
            .complement
            .is_none()
    );
    fixture.approve(&f, target, &final_record).await;
    let delta = f
        .service
        .adjustment_page(&g.approver.token, finalized)
        .await
        .unwrap()
        .complement
        .unwrap();
    assert_eq!(delta.recognized, "80".parse().unwrap());
    assert_eq!(delta.definitive, "95".parse().unwrap());
    assert_eq!(delta.difference, "15".parse().unwrap());
    let add = mutate(
        5,
        finalized,
        "Registrar somente a diferença da mesma competência",
        AdjustmentChange::Complement { document },
        oversight,
    );
    let (left, right) = tokio::join!(
        f.service.adjustment_execute(&g.approver.token, add.clone()),
        f.service.adjustment_execute(&g.approver.token, add)
    );
    let (left, right) = (left.unwrap(), right.unwrap());
    assert_eq!((left.revision, right.revision), (6, 6));
    assert_ne!(left.repeated, right.repeated);
    let stored = f
        .service
        .adjustment_page(&g.owner.token, finalized)
        .await
        .unwrap();
    assert_eq!(stored.calculation.unwrap().amount, "80".parse().unwrap());
    assert_eq!(stored.complement.unwrap().recorded_revision, Some(6));
    let counts:(i64,i64)=sqlx::query_as("SELECT
        (SELECT count(*) FROM canteiro.measurement_adjustment_events WHERE tenant_id=$1 AND event='complement'),
        (SELECT count(*) FROM canteiro.measurement_final_releases WHERE tenant_id=$1)")
        .bind(g.tenant).fetch_one(&f.admin).await.unwrap();
    assert_eq!(counts, (1, 1));

    // #43. Só a diferença segue para decisão, e uma única vez.
    let proof = canteiro_domain::measurement_review::EvidenceDocument {
        id: document.id,
        version: canteiro_domain::EntityVersion::INITIAL,
    };
    let difference = |value: &str| {
        correction(
            &fixture,
            CorrectionChange::CorrectAdjustment {
                measurement: target.measurement,
                measurement_version: final_record.version,
                expected_difference: value.parse().unwrap(),
                document: proof,
            },
        )
    };
    let owner = &g.owner.token;
    let preview = corrections(&f, &fixture).await.adjustments.remove(0);
    assert_eq!(
        preview.preview,
        Some(("95".parse().unwrap(), "15".parse().unwrap()))
    );
    assert_eq!(
        f.service
            .correction_execute(owner, difference("95"))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );
    let request = f
        .service
        .correction_execute(owner, difference("15"))
        .await
        .unwrap();
    // Mesmo fato com outra tentativa, ainda pendente.
    assert!(
        f.service
            .correction_execute(owner, difference("15"))
            .await
            .is_err()
    );
    decide(&f, &fixture, request.id, 0, true).await.unwrap();
    assert_eq!(
        f.service
            .correction_execute(owner, difference("15"))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let financial = |f: &Fixture| {
        let (pool, tenant) = (f.admin.clone(), g.tenant);
        async move {
            sqlx::query_as::<_, (Vec<String>, Vec<String>)>(
                "SELECT ARRAY(SELECT amount::TEXT FROM canteiro.financial_origins WHERE tenant_id=$1 AND kind='adjustment'),
                        ARRAY(SELECT amount::TEXT FROM canteiro.financial_credits WHERE tenant_id=$1)",
            )
            .bind(tenant)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(financial(&f).await, (vec!["15.00".into()], vec![]));

    // Índice publicado só muda por retificação formal, com novo documento.
    let mut direct = index(6, competence(g.day), "108", IndexQuality::Published);
    assert!(
        f.service
            .adjustment_execute(owner, direct.clone())
            .await
            .is_err()
    );
    let AdjustmentChange::Observation {
        mut input,
        document,
    } = direct.change
    else {
        unreachable!()
    };
    input.published_on = canteiro_domain::calendar::execution_end(g.day, 1).unwrap();
    direct.change = AdjustmentChange::Revise { input, document };
    direct.operation_key = operation();
    f.service.adjustment_execute(owner, direct).await.unwrap();
    let preview = corrections(&f, &fixture).await.adjustments.remove(0);
    assert_eq!(preview.recognized, "80".parse().unwrap());
    assert_eq!(preview.corrected, "15".parse().unwrap());
    assert_eq!(
        preview.preview,
        Some(("64".parse().unwrap(), "-31".parse().unwrap()))
    );
    let request = f
        .service
        .correction_execute(owner, difference("-31"))
        .await
        .unwrap();
    decide(&f, &fixture, request.id, 1, true).await.unwrap();
    // Valor menor vira crédito identificado, nunca cobrança positiva.
    assert_eq!(
        financial(&f).await,
        (vec!["15.00".into()], vec!["31.00".into()])
    );
    let frozen = f.service.adjustment_page(owner, finalized).await.unwrap();
    assert_eq!(frozen.calculation.unwrap().amount, "80".parse().unwrap());
    f.close().await;
}
