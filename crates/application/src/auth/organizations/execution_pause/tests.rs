use super::{
    Fixture, Person,
    contract_start_tests::{accepted_pdf, scoped_grant, seed_started},
};
use crate::auth::{AuthErrorKind, AuthService};
use canteiro_contracts::{execution_pause::*, reliability::ReliabilityScope, work_diary::*};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId,
    calendar::execution_end,
    work_diary::{DiaryInput, PhotoDetails},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const JPEG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../domain/src/work_diary/no_gps.jpg"
));

async fn verified_photo(f: &Fixture, tenant: Uuid, work: Uuid, actor: Uuid) -> EntityId {
    let id = Uuid::new_v4();
    let hash = format!("{:x}", Sha256::digest(JPEG));
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO canteiro.documents(tenant_id,id,scope_id,active_version,created_by)
         VALUES($1,$2,$3,1,$4)",
    )
    .bind(tenant)
    .bind(id)
    .bind(work)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO canteiro.document_versions(
            tenant_id,document_id,version,sha256,content,content_type,file_name,
            description,category,created_by,scanner
        ) VALUES($1,$2,1,$3,$4,'image/jpeg','foto-sintetica.jpg',
            'Foto de ensaio da paralisação','field_photo',$5,'clamav-instream')",
    )
    .bind(tenant)
    .bind(id)
    .bind(hash)
    .bind(JPEG)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    EntityId::from_uuid(id).unwrap()
}

async fn apply(service: &AuthService, person: &Person, cmd: ExecutionPauseCommand) -> PauseReply {
    service
        .execution_pause_execute(&person.token, cmd)
        .await
        .unwrap()
}
fn link(document: EntityId) -> PauseDocumentRef {
    PauseDocumentRef {
        document,
        version: 1,
    }
}
fn diary_input() -> DiaryInput {
    DiaryInput {
        responsible: "Responsável fictício".into(),
        services: "Verificação do terreno".into(),
        ..Default::default()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, migrações e papel de execução distinto"]
async fn execution_pause_half_open_irregular_and_adjustment_are_independently_audited() {
    let f = Fixture::new(8).await;
    let g = seed_started(&f).await;
    let tenant = TenantId::from_uuid(g.tenant).unwrap();
    scoped_grant(
        &f,
        tenant,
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
        tenant,
        &g.owner,
        &g.approver,
        g.contract,
        ("approver", &["view", "approve_change"], 500),
    )
    .await;
    let owner = f
        .service
        .execution_pause_page(&g.owner.token, None, Some(g.contract), None)
        .await
        .unwrap();
    let person = f
        .service
        .execution_pause_page(&g.approver.token, None, Some(g.contract), None)
        .await
        .unwrap();
    let owner_ctx = owner.context.unwrap();
    let approver_ctx = person.context.unwrap();
    let detail = owner.detail.unwrap();
    let baseline = detail.contract_projection;
    let cmd = |context: &ReliabilityScope, change| ExecutionPauseCommand {
        context: context.clone(),
        contract_id: g.contract,
        expected_contract_version: detail.contract_version,
        operation_key: Uuid::new_v4().to_string(),
        change,
    };
    let diary = |day: CivilDate, version, change| WorkDiaryCommand {
        context: owner_ctx.clone(),
        work_id: g.work,
        contract_id: g.contract,
        day,
        expected_version: version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Ato de ensaio fictício".into(),
        change,
    };
    let start = g.day;
    let end = execution_end(start, 1).unwrap();
    let initial = diary(
        start,
        0,
        WorkDiaryChange::Create {
            input: diary_input(),
        },
    );
    f.service
        .work_diary_execute(&g.owner.token, initial.clone())
        .await
        .unwrap();
    let picture = verified_photo(&f, g.tenant, g.work.as_uuid(), g.owner.id).await;
    for (v, change) in [
        (
            1,
            WorkDiaryChange::Attach {
                document_id: picture,
                document_version: EntityVersion::INITIAL,
                details: PhotoDetails {
                    caption: "Registro anterior à parada".into(),
                    place: "Pátio".into(),
                    captured_on: start,
                    group: String::new(),
                    service_id: String::new(),
                },
            },
        ),
        (2, WorkDiaryChange::Confirm),
    ] {
        f.service
            .work_diary_execute(&g.owner.token, diary(start, v, change))
            .await
            .unwrap();
    }
    let stop = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.contract,
        "Ordem de suspensão de ensaio",
        "contractual",
    )
    .await;
    let stop_notice = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.contract,
        "Comunicação de suspensão de ensaio",
        "evidence",
    )
    .await;
    let restart = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.contract,
        "Ordem de reinício de ensaio",
        "contractual",
    )
    .await;
    let restart_notice = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.contract,
        "Comunicação de reinício de ensaio",
        "evidence",
    )
    .await;
    let adjustment = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.contract,
        "Instrumento de ajuste de ensaio",
        "contractual",
    )
    .await;
    let schedule = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.work,
        "Cronograma atualizado desta frente de ensaio",
        "technical",
    )
    .await;
    let responsible = ActorId::from_uuid(g.owner.id).unwrap();
    let stopping = |work_id, on, percent: &str| PauseChange::Pause {
        work_id,
        on,
        estimated_restart: None,
        responsible,
        physical_percent: percent.parse().unwrap(),
        reason: "Ausência fictícia de condições".into(),
        instrument: link(stop),
        communication: link(stop_notice),
        photos: vec![link(picture)],
    };
    let assert_kind =
        |e: crate::auth::AuthError, kind| assert_eq!(e.kind(), kind, "{}", e.message());
    assert_kind(
        f.service
            .execution_pause_execute(
                &g.approver.token,
                cmd(&approver_ctx, stopping(Some(g.work), start, "101")),
            )
            .await
            .unwrap_err(),
        AuthErrorKind::InvalidInput,
    );
    assert_kind(
        f.service
            .execution_pause_execute(
                &g.owner.token,
                cmd(&owner_ctx, stopping(Some(g.work), start, "40")),
            )
            .await
            .unwrap_err(),
        AuthErrorKind::Forbidden,
    );
    let stop_cmd = cmd(&approver_ctx, stopping(Some(g.work), start, "40"));
    let (first, repeated) = tokio::join!(
        apply(&f.service, &g.approver, stop_cmd.clone()),
        apply(&f.service, &g.approver, stop_cmd)
    );
    assert_eq!(first.id, repeated.id);
    assert_ne!(first.repeated, repeated.repeated);
    let id = first.id;
    let overlap = f
        .service
        .execution_pause_execute(
            &g.approver.token,
            cmd(&approver_ctx, stopping(None, start, "40")),
        )
        .await
        .unwrap_err();
    assert!(overlap.message().contains("coincide"));
    assert_kind(
        f.service
            .work_diary_execute(&g.owner.token, diary(start, 3, WorkDiaryChange::Revise))
            .await
            .unwrap_err(),
        AuthErrorKind::InvalidInput,
    );
    // A mesma tentativa já gravada permanece idempotente e a revisão confirmada não muda.
    assert_eq!(
        f.service
            .work_diary_execute(&g.owner.token, initial)
            .await
            .unwrap()
            .revision,
        1
    );
    assert_eq!(
        f.service
            .work_diary_page(
                &g.owner.token,
                WorkDiaryQuery {
                    work_id: Some(g.work),
                    day: Some(start),
                    ..Default::default()
                }
            )
            .await
            .unwrap()
            .view
            .unwrap()
            .reference
            .revision,
        3
    );
    let occurred = cmd(
        &owner_ctx,
        PauseChange::RecordIrregular {
            work_id: g.work,
            on: start,
            description: "Foi observada uma intervenção fictícia durante a pausa.".into(),
        },
    );
    assert!(
        apply(&f.service, &g.owner, occurred.clone())
            .await
            .irregular
    );
    assert!(apply(&f.service, &g.owner, occurred).await.repeated);

    let resuming = |pause_id, on, expected_version| PauseChange::Resume {
        pause_id,
        on,
        expected_version,
        responsible,
        reason: "Condições reestabelecidas no ensaio".into(),
        instrument: link(restart),
        communication: link(restart_notice),
        photos: vec![],
    };
    let resumed = apply(
        &f.service,
        &g.approver,
        cmd(&approver_ctx, resuming(id, end, 1)),
    )
    .await;
    assert_eq!(resumed.version, 2);
    assert_eq!(
        f.service
            .work_diary_execute(
                &g.owner.token,
                diary(
                    end,
                    0,
                    WorkDiaryChange::Create {
                        input: diary_input()
                    }
                )
            )
            .await
            .unwrap()
            .revision,
        1
    );

    let prepared = apply(
        &f.service,
        &g.owner,
        cmd(
            &owner_ctx,
            PauseChange::Propose {
                pause_id: id,
                expected_version: 2,
                reason: "Fixar apenas o prazo da frente fictícia".into(),
                instrument: link(adjustment),
                schedule: PauseScheduleRef::WorkInstrument {
                    document: link(schedule),
                },
            },
        ),
    )
    .await;
    assert_eq!(prepared.version, 3);
    let approved = apply(
        &f.service,
        &g.approver,
        cmd(
            &approver_ctx,
            PauseChange::Approve {
                pause_id: id,
                expected_version: 3,
                reason: "Cronograma e memória conferidos".into(),
            },
        ),
    )
    .await;
    assert_eq!(approved.version, 4);
    let application = cmd(
        &owner_ctx,
        PauseChange::Apply {
            pause_id: id,
            expected_version: 4,
        },
    );
    assert_eq!(
        apply(&f.service, &g.owner, application.clone())
            .await
            .version,
        5
    );
    assert!(apply(&f.service, &g.owner, application).await.repeated);
    let after = f
        .service
        .execution_pause_page(&g.owner.token, None, Some(g.contract), Some(id))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(after.history.len(), 5);
    assert_eq!(after.facts.len(), 1);
    assert_eq!(after.contract_projection.formal_end, baseline.formal_end);
    assert_eq!(
        after.works[0].projection.formal_end,
        execution_end(baseline.formal_end, 1).unwrap()
    );
    assert_eq!(after.works[0].projection.valid_to, baseline.valid_to);

    // O prazo global projetado caberia, mas a frente já ganhou um dia de pausa
    // parcial. A retomada global deve levar esse dia em conta e ser recusada.
    let global = apply(
        &f.service,
        &g.approver,
        cmd(&approver_ctx, stopping(None, baseline.original_end, "50")),
    )
    .await;
    let blocked = f
        .service
        .execution_pause_execute(
            &g.approver.token,
            cmd(&approver_ctx, resuming(global.id, baseline.valid_to, 1)),
        )
        .await
        .unwrap_err();
    assert!(blocked.message().contains("ultrapassa a vigência"));
    let persisted = sqlx::query_scalar::<_,i64>(
        "SELECT COUNT(*) FROM canteiro.execution_pause_events WHERE tenant_id=$1 AND action='apply'"
    ).bind(g.tenant).fetch_one(&f.admin).await.unwrap();
    assert_eq!(persisted, 1);
    super::reports_tests::assert_listed(
        &f,
        &g.approver,
        &[canteiro_domain::reports::ReportKind::Pauses],
    )
    .await;
    f.close().await;
}
