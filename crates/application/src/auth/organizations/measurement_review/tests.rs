//! Ensaio com PostgreSQL e papéis distintos, sem liberar efeitos financeiros.
use super::{
    Fixture,
    contract_start_tests::{StartedFixture, accepted_pdf, scoped_grant, seed_started},
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{
    measurement_records::{MeasurementChange, MeasurementCommand, MeasurementScope},
    measurement_review::{ReviewChange, ReviewCommand, ReviewTarget},
    measurement_workbench::{AmountEdit, WorkbenchCommand, WorkbenchConfirmation},
    obligations::ObligationCommand,
    parties::PartyCommand,
    reliability::ReliabilityScope,
    work_diary::{WorkDiaryChange, WorkDiaryCommand},
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId,
    calendar::execution_end,
    measurement_calculation::{AccumulatedInput, MeasurementTerms},
    measurement_records::{
        ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose, ScheduleStatus,
    },
    measurement_review::{
        CommissionAssignment, CommissionRole, Decision, EvidenceDocument, ReviewPhotoRef,
        ReviewStatus,
    },
    obligations::{ObligationKind, ObligationSpec, TechnicalActivity},
    parties::{Contact, PartyInput, PartyKind, PartyRole, Professional},
    work_diary::{DiaryInput, PhotoDetails},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn next_key() -> String {
    Uuid::new_v4().to_string()
}

pub(super) async fn inspection(
    f: &Fixture,
    g: &StartedFixture,
    tenant: TenantId,
    days: (CivilDate, CivilDate),
    ctx: &ReliabilityScope,
) -> EntityId {
    let (first, last) = days;
    let professional = f
        .service
        .parties_execute(
            &g.owner.token,
            PartyCommand::Save {
                context: f.current_scope(&g.owner).await,
                key: next_key(),
                id: None,
                expected_version: None,
                input: PartyInput {
                    kind: PartyKind::Person,
                    name: "Fiscalização de ensaio".into(),
                    tax_id: None,
                    roles: vec![PartyRole::Professional],
                    contacts: vec![Contact {
                        name: "Fiscalização de ensaio".into(),
                        email: g.approver.email.clone(),
                        phone: String::new(),
                    }],
                    address: String::new(),
                    active: true,
                    professional: Some(Professional {
                        council: "CREA".into(),
                        registration: "731422-9".into(),
                        uf: "SC".into(),
                        valid_from: Some(first),
                        valid_until: Some(last),
                    }),
                },
                reason: "Cadastrar a fiscalização de ensaio".into(),
            },
        )
        .await
        .unwrap()
        .ids[0]
        .parse()
        .unwrap();
    let pdf = accepted_pdf(
        f,
        tenant,
        &g.owner,
        g.work,
        "ART de fiscalização da medição",
        "technical",
    )
    .await;
    let result = f
        .service
        .obligations_execute(
            &g.owner.token,
            ObligationCommand {
                context: ctx.clone(),
                operation_key: next_key(),
                scope_id: g.work.to_string(),
                obligation_id: None,
                expected_version: None,
                reason: "Conferir responsabilidade da fiscalização de ensaio".into(),
                confirm: true,
                spec: ObligationSpec {
                    kind: ObligationKind::Art,
                    activity: TechnicalActivity::Inspection,
                    discipline: "Estruturas".into(),
                    description: "Fiscalização técnica da execução dos serviços do contrato."
                        .into(),
                    professional_id: Some(professional),
                    number: "2620260815346".into(),
                    issuer: "CREA-SC".into(),
                    valid_from: first,
                    valid_until: Some(last),
                    activity_on: first,
                    registered_on: Some(first),
                    rrt_timing: None,
                    document_id: Some(pdf),
                    document_version: Some(1),
                    exception: None,
                    replaces_id: None,
                },
            },
        )
        .await
        .unwrap();
    result.obligation.id.parse().unwrap()
}

async fn outside_photo(
    f: &Fixture,
    g: &StartedFixture,
    ctx: &ReliabilityScope,
    group: String,
) -> ReviewPhotoRef {
    let past = CivilDate::from_naive_date(g.day.as_naive_date().previous_day().unwrap()).unwrap();
    review_photo(f, g, ctx, group, (g.day, past)).await
}

pub(super) async fn review_photo(
    f: &Fixture,
    g: &StartedFixture,
    ctx: &ReliabilityScope,
    group: String,
    dates: (CivilDate, CivilDate),
) -> ReviewPhotoRef {
    let (diary_day, capture) = dates;
    let content = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../domain/src/work_diary/no_gps.jpg"
    ))
    .as_slice();
    let doc = Uuid::new_v4();
    let hash = format!("{:x}", Sha256::digest(content));
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO canteiro.documents(tenant_id,id,scope_id,active_version,created_by)
                 VALUES($1,$2,$3,1,$4)",
    )
    .bind(g.tenant)
    .bind(doc)
    .bind(g.work.as_uuid())
    .bind(g.owner.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO canteiro.document_versions(
                   tenant_id,document_id,version,sha256,content,content_type,file_name,description,category,created_by,scanner
                 ) VALUES($1,$2,1,$3,$4,'image/jpeg','foto-historica.jpg','Foto sintética de conferência',
                          'field_photo',$5,'clamav-instream')")
        .bind(g.tenant).bind(doc).bind(hash).bind(content).bind(g.owner.id).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let document_id = EntityId::from_uuid(doc).unwrap();
    let command = |v, change| WorkDiaryCommand {
        context: ctx.clone(),
        day: diary_day,
        work_id: g.work,
        contract_id: g.contract,
        expected_version: v,
        operation_key: next_key(),
        reason: "Registrar evidência histórica de ensaio".into(),
        change,
    };
    let first = f
        .service
        .work_diary_execute(
            &g.owner.token,
            command(
                0,
                WorkDiaryChange::Create {
                    input: DiaryInput {
                        responsible: "Fiscalização de ensaio".into(),
                        services: "Verificação de serviços".into(),
                        ..Default::default()
                    },
                },
            ),
        )
        .await
        .unwrap();
    f.service
        .work_diary_execute(
            &g.owner.token,
            command(
                first.revision,
                WorkDiaryChange::Attach {
                    document_id,
                    document_version: EntityVersion::INITIAL,
                    details: PhotoDetails {
                        caption: "Foto histórica de ensaio".into(),
                        place: "Setor em conferência".into(),
                        group,
                        service_id: String::new(),
                        captured_on: capture,
                    },
                },
            ),
        )
        .await
        .unwrap();
    let confirmed = f
        .service
        .work_diary_execute(&g.owner.token, command(2, WorkDiaryChange::Confirm))
        .await
        .unwrap();
    ReviewPhotoRef {
        diary: confirmed.diary_id,
        diary_version: EntityVersion::new(confirmed.revision).unwrap(),
        document: EvidenceDocument {
            id: document_id,
            version: EntityVersion::INITIAL,
        },
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn measurement_review_expiration_photos_glosa_and_acceptance_remain_technical() {
    let f = Fixture::new(8).await;
    let g = seed_started(&f).await;
    let t = TenantId::from_uuid(g.tenant).unwrap();
    scoped_grant(
        &f,
        t,
        &g.owner,
        &g.owner,
        g.work,
        (
            "technical_responsible",
            &["view", "record_execution", "technical_accept"],
            0,
        ),
    )
    .await;
    scoped_grant(
        &f,
        t,
        &g.owner,
        &g.approver,
        g.work,
        (
            "technical_responsible",
            &["view", "review_measurement", "technical_accept"],
            0,
        ),
    )
    .await;
    scoped_grant(
        &f,
        t,
        &g.owner,
        &g.approver,
        g.work,
        ("approver", &["view", "approve_technical_exception"], 0),
    )
    .await;

    let ctx = f
        .service
        .measurement_review_context(&g.owner.token, None, None, None)
        .await
        .unwrap()
        .context
        .unwrap();
    let approver_ctx = f
        .service
        .measurement_review_context(&g.approver.token, None, None, None)
        .await
        .unwrap()
        .context
        .unwrap();
    let period = g.day;
    let target = ReviewTarget {
        work: g.work,
        contract: g.contract,
        measurement: EntityId::from_uuid(Uuid::new_v4()).unwrap(),
    };
    let scope = MeasurementScope {
        work_id: g.work,
        contract_id: g.contract,
    };
    let created = f
        .service
        .measurement_execute(
            &g.owner.token,
            MeasurementCommand {
                context: ctx.clone(),
                scope,
                measurement_id: target.measurement,
                expected_version: 0,
                operation_key: next_key(),
                reason: "Capa de ensaio da conferência técnica".into(),
                change: MeasurementChange::Create {
                    header: HeaderInput {
                        starts_on: period,
                        ends_on: period,
                        competence: period.to_string()[..7].parse().unwrap(),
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
    let workspace = f
        .service
        .measurement_workbench(&g.owner.token, scope, target.measurement)
        .await
        .unwrap();
    let row = &workspace.basis.lines[0];
    let MeasurementTerms::Unit { unit, .. } = row.terms else {
        panic!("instrumento sintético unitário")
    };
    let calculate = WorkbenchCommand {
        context: ctx.clone(),
        scope,
        measurement: target.measurement,
        expected_version: created.version,
        operation_key: next_key(),
        reason: "Apurar ensaio de serviço executado".into(),
        edits: vec![AmountEdit {
            id: row.id.clone(),
            accumulated: Some(AccumulatedInput::Quantity {
                value: "1".parse().unwrap(),
                unit,
            }),
        }],
        group: None,
    };
    let preview = f
        .service
        .measurement_workbench_preview(&g.owner.token, &calculate)
        .await
        .unwrap();
    let initial_amount = preview.result.total;
    assert!(initial_amount > "0".parse().unwrap());
    let saved = f
        .service
        .measurement_workbench_confirm(
            &g.owner.token,
            WorkbenchConfirmation {
                command: calculate,
                confirmation: preview.confirmation,
            },
        )
        .await
        .unwrap();
    let version = EntityVersion::new(saved.version).unwrap();

    let available = f
        .service
        .measurement_review_context(&g.owner.token, None, Some(target), Some(version))
        .await
        .unwrap()
        .detail
        .unwrap();
    let group = available.items[0].group.clone();
    let item = available.items[0].id.clone();
    let contractor = available
        .responsibilities
        .iter()
        .find(|r| r.activity == TechnicalActivity::Execution)
        .unwrap()
        .id;
    let active_until = execution_end(period, 8).unwrap();
    let fiscal = inspection(&f, &g, t, (period, active_until), &ctx).await;
    let appointment = accepted_pdf(
        &f,
        t,
        &g.owner,
        g.work,
        "Designação privada da comissão",
        "technical",
    )
    .await;
    let photo = outside_photo(&f, &g, &ctx, group.clone()).await;
    let document = EvidenceDocument {
        id: appointment,
        version: EntityVersion::INITIAL,
    };
    let command = |c: &ReliabilityScope,
                   commission: Option<EntityVersion>,
                   review: Option<EntityVersion>,
                   change| ReviewCommand {
        context: c.clone(),
        target,
        measurement_version: version,
        expected_commission: commission,
        expected_review: review,
        operation_key: next_key(),
        change,
    };
    let commission = |end| ReviewChange::SetCommission {
        include_consultant: false,
        reason: "Designar representantes no período de ensaio".into(),
        members: [
            (
                CommissionRole::Oversight,
                Some(ActorId::from_uuid(g.approver.id).unwrap()),
                fiscal,
            ),
            (CommissionRole::Contractor, None, contractor),
        ]
        .into_iter()
        .map(|(role, account, responsibility)| CommissionAssignment {
            role,
            account,
            responsibility,
            responsibility_version: EntityVersion::INITIAL,
            appointment: document,
            starts_on: period,
            ends_on: end,
            function: role.label().into(),
        })
        .collect(),
    };
    let expired = f
        .service
        .measurement_review_execute(
            &g.owner.token,
            command(&ctx, None, None, commission(period)),
        )
        .await
        .unwrap();
    let mark = |reason: &str| ReviewChange::Evaluate {
        item: item.clone(),
        decision: Decision::Rejected,
        note: reason.into(),
    };
    let error = f
        .service
        .measurement_review_execute(
            &g.approver.token,
            command(
                &approver_ctx,
                Some(expired.recorded_version),
                None,
                mark("Execução em desconformidade com o detalhe de projeto."),
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), AuthErrorKind::InvalidInput);
    assert!(error.message().contains("período medido"));

    let now = f
        .service
        .measurement_review_execute(
            &g.owner.token,
            command(
                &ctx,
                Some(expired.recorded_version),
                None,
                commission(active_until),
            ),
        )
        .await
        .unwrap();
    let commission_v = Some(now.recorded_version);
    let error = f
        .service
        .measurement_review_execute(
            &g.approver.token,
            command(&approver_ctx, commission_v, None, mark("")),
        )
        .await
        .unwrap_err();
    assert!(error.message().contains("justificativa da reprovação"));
    let rejection = f
        .service
        .measurement_review_execute(
            &g.approver.token,
            command(
                &approver_ctx,
                commission_v,
                None,
                mark("Execução em desconformidade com o detalhe de projeto."),
            ),
        )
        .await
        .unwrap();
    let attachment = f
        .service
        .measurement_review_execute(
            &g.approver.token,
            command(
                &approver_ctx,
                commission_v,
                Some(rejection.recorded_version),
                ReviewChange::AttachPhoto { photo },
            ),
        )
        .await
        .unwrap();
    let review_v = Some(attachment.recorded_version);
    let current = f
        .service
        .measurement_review_context(&g.approver.token, None, Some(target), None)
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!((current.summary.rejected, current.summary.pending), (1, 0));
    assert_eq!(
        current.summary.groups_without_evidence.as_slice(),
        std::slice::from_ref(&group)
    );
    assert!(!current.state.photos[0].in_period(period, period));
    let conclude = || ReviewChange::Validate {
        note: "Conferência concluída com glosa do serviço.".into(),
    };
    assert!(
        f.service
            .measurement_review_execute(
                &g.approver.token,
                command(&approver_ctx, commission_v, review_v, conclude())
            )
            .await
            .unwrap_err()
            .message()
            .contains("Faltam fotos")
    );

    let alternate = accepted_pdf(
        &f,
        t,
        &g.owner,
        g.work,
        "Boletim de conferência independente",
        "technical",
    )
    .await;
    let proposal = f
        .service
        .measurement_review_execute(
            &g.owner.token,
            command(
                &ctx,
                commission_v,
                review_v,
                ReviewChange::ProposeException {
                    group: group.clone(),
                    document: EvidenceDocument {
                        id: alternate,
                        version: EntityVersion::INITIAL,
                    },
                    reason: "A conferência do grupo está documentada no boletim técnico.".into(),
                },
            ),
        )
        .await
        .unwrap();
    let decision = f
        .service
        .measurement_review_execute(
            &g.approver.token,
            command(
                &approver_ctx,
                commission_v,
                Some(proposal.recorded_version),
                ReviewChange::ApproveException {
                    group,
                    reason: "Boletim conferido, válido como prova técnica deste período.".into(),
                },
            ),
        )
        .await
        .unwrap();
    let confirm = command(
        &approver_ctx,
        commission_v,
        Some(decision.recorded_version),
        conclude(),
    );
    let (first, repeat) = tokio::join!(
        f.service
            .measurement_review_execute(&g.approver.token, confirm.clone()),
        f.service
            .measurement_review_execute(&g.approver.token, confirm)
    );
    let first = first.unwrap();
    let repeat = repeat.unwrap();
    assert_eq!(first.recorded_version, repeat.recorded_version);
    assert_ne!(first.repeated, repeat.repeated);
    let concluded = f
        .service
        .measurement_review_context(&g.approver.token, None, Some(target), Some(version))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(concluded.state.status, ReviewStatus::Validated);
    assert_eq!(
        concluded.state.base_after_glosas,
        Some("0".parse().unwrap())
    );
    let row:(String,i64,i64)=sqlx::query_as(
        "SELECT mv.state,h.current_version,(SELECT count(*) FROM canteiro.measurement_technical_positions p
              WHERE (p.tenant_id,p.contract_id,p.work_id,p.measurement_id,p.measurement_version)=
                    (mv.tenant_id,mv.contract_id,mv.work_id,mv.id,mv.version))
         FROM canteiro.measurement_records h JOIN canteiro.measurement_versions mv
              ON (mv.tenant_id,mv.contract_id,mv.work_id,mv.id,mv.version)=(h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)
         WHERE (h.tenant_id,h.contract_id,h.work_id,h.id)=($1,$2,$3,$4)"
    ).bind(g.tenant).bind(g.contract.as_uuid()).bind(g.work.as_uuid()).bind(target.measurement.as_uuid())
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(row, ("draft".into(), version.get(), 1));
    let workbench = f
        .service
        .measurement_workbench(&g.owner.token, scope, target.measurement)
        .await
        .unwrap();
    assert_eq!(workbench.saved.unwrap().result.total, initial_amount);
    f.close().await;
}
