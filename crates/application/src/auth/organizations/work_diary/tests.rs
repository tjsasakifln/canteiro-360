//! Um grafo contratual real chega à OS autorizada antes de usar o diário.
use super::{
    Fixture, Person,
    contract_start_tests::{scoped_grant, seed_started},
};
use crate::auth::{AuthErrorKind, AuthService};
use canteiro_contracts::{
    documents::{DocumentLinkRequest, DocumentScope},
    reliability::ReliabilityScope,
    work_diary::*,
};
use canteiro_domain::{
    EntityId, EntityVersion, TenantId,
    work_diary::{DiaryInput, DiaryState, PhotoDetails, jpeg},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const JPEG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../domain/src/work_diary/no_gps.jpg"
));

async fn verified_photo(f: &Fixture, tenant: Uuid, work: Uuid, actor: Uuid) -> EntityId {
    // O protocolo ClamAV é ensaiado separadamente; aqui semeamos um original
    // com bytes JPEG reais para verificar isolamento e vínculo entre revisões.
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
            'Foto de ensaio do diário','field_photo',$5,'clamav-instream')",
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

async fn other_work(f: &Fixture, tenant: Uuid, actor: Uuid) -> Uuid {
    let work = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by)
         VALUES($1,$2,'work','Obra não vinculada ao diário',$3)",
    )
    .bind(tenant)
    .bind(work)
    .bind(actor)
    .execute(&f.admin)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO canteiro.portfolio_works(tenant_id,id,title,status,data,created_by)
         VALUES($1,$2,'Obra distinta','planned','{}',$3)",
    )
    .bind(tenant)
    .bind(work)
    .bind(actor)
    .execute(&f.admin)
    .await
    .unwrap();
    work
}

async fn context(f: &Fixture, person: &Person) -> ReliabilityScope {
    f.service
        .work_diary_page(&person.token, WorkDiaryQuery::default())
        .await
        .unwrap()
        .context
        .unwrap()
}

async fn save(
    service: &AuthService,
    person: &Person,
    command: WorkDiaryCommand,
) -> WorkDiaryReceipt {
    service
        .work_diary_execute(&person.token, command)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, migrações e papel de execução distinto"]
async fn diary_retries_preserve_confirmed_history_and_photo_scope() {
    let f = Fixture::new(8).await;
    let graph = seed_started(&f).await;
    let tenant = TenantId::from_uuid(graph.tenant).unwrap();
    scoped_grant(
        &f,
        tenant,
        &graph.owner,
        &graph.owner,
        graph.work,
        (
            "technical_responsible",
            &["view", "record_execution", "technical_accept"],
            0,
        ),
    )
    .await;
    let scope = context(&f, &graph.owner).await;
    let building = WorkDiaryQuery {
        work_id: Some(graph.work),
        day: Some(graph.day),
        ..Default::default()
    };
    let command = |version, change| WorkDiaryCommand {
        context: scope.clone(),
        work_id: graph.work,
        contract_id: graph.contract,
        day: graph.day,
        expected_version: version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Registro de ensaio do diário".into(),
        change,
    };
    let baseline = DiaryInput {
        responsible: "Fiscal fictício".into(),
        services: "Conferência de montagem".into(),
        ..Default::default()
    };
    let create = command(
        0,
        WorkDiaryChange::Create {
            input: baseline.clone(),
        },
    );
    let (first, repeat) = tokio::join!(
        save(&f.service, &graph.owner, create.clone()),
        save(&f.service, &graph.owner, create.clone()),
    );
    assert_eq!(first, repeat);
    assert_eq!(first.revision, 1);

    // Different key, same natural identity: cannot create another diary.
    let duplicate = command(
        0,
        WorkDiaryChange::Create {
            input: baseline.clone(),
        },
    );
    assert_eq!(
        f.service
            .work_diary_execute(&graph.owner.token, duplicate)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );
    let mut altered = create;
    altered.change = WorkDiaryChange::Create {
        input: DiaryInput::default(),
    };
    assert_eq!(
        f.service
            .work_diary_execute(&graph.owner.token, altered)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );

    let other = other_work(&f, graph.tenant, graph.owner.id).await;
    let cross = verified_photo(&f, graph.tenant, other, graph.owner.id).await;
    let photo = verified_photo(&f, graph.tenant, graph.work.as_uuid(), graph.owner.id).await;
    let attached = |document_id| WorkDiaryChange::Attach {
        document_id,
        document_version: EntityVersion::INITIAL,
        details: PhotoDetails {
            caption: "Frente de serviço vistoriada".into(),
            place: "Pátio da obra".into(),
            captured_on: graph.day,
            group: String::new(),
            service_id: String::new(),
        },
    };
    assert_eq!(
        f.service
            .work_diary_execute(&graph.owner.token, command(1, attached(cross)))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    let attach = command(1, attached(photo));
    let (photo_first, photo_repeat) = tokio::join!(
        save(&f.service, &graph.owner, attach.clone()),
        save(&f.service, &graph.owner, attach.clone()),
    );
    assert_eq!(photo_first, photo_repeat);
    assert_eq!(photo_first.revision, 2);

    let current = f
        .service
        .work_diary_page(&graph.owner.token, building.clone())
        .await
        .unwrap();
    let view = current.view.unwrap();
    assert_eq!(view.body.photos.len(), 1);
    assert_eq!(view.body.photos[0].document_id, photo);
    assert_eq!(view.body.photos[0].coordinates, None);
    assert!(
        f.service
            .document_download_link(
                &graph.owner.token,
                DocumentLinkRequest {
                    scope: DocumentScope {
                        organization_id: scope.organization_id.clone(),
                        context_version: scope.context_version,
                        scope_id: graph.work.to_string()
                    },
                    document_id: photo.to_string(),
                    version: 1,
                    preview: false,
                }
            )
            .await
            .is_err()
    );

    let confirmed = save(
        &f.service,
        &graph.owner,
        command(2, WorkDiaryChange::Confirm),
    )
    .await;
    assert_eq!(
        (confirmed.revision, confirmed.state),
        (3, DiaryState::Confirmed)
    );
    assert!(
        f.service
            .work_diary_execute(&graph.owner.token, command(2, WorkDiaryChange::Revise))
            .await
            .is_err()
    );
    assert!(
        f.service
            .work_diary_execute(
                &graph.owner.token,
                command(
                    3,
                    WorkDiaryChange::Save {
                        input: DiaryInput::default()
                    }
                )
            )
            .await
            .is_err()
    );
    save(
        &f.service,
        &graph.owner,
        command(3, WorkDiaryChange::Revise),
    )
    .await;
    save(
        &f.service,
        &graph.owner,
        command(
            4,
            WorkDiaryChange::Save {
                input: DiaryInput {
                    services: "Complemento não confirmado".into(),
                    ..baseline.clone()
                },
            },
        ),
    )
    .await;

    let preserved = f
        .service
        .work_diary_page(
            &graph.owner.token,
            WorkDiaryQuery {
                revision: Some(3),
                ..building.clone()
            },
        )
        .await
        .unwrap()
        .view
        .unwrap();
    assert_eq!(preserved.body.input, baseline);
    assert_eq!(preserved.reference.diary_id, first.diary_id);
    assert_eq!(preserved.body.photos.len(), 1);
    let project_view = f
        .service
        .work_diary_page(&graph.approver.token, building)
        .await
        .unwrap()
        .view
        .unwrap();
    assert_eq!(project_view.reference.revision, 3);
    assert!(project_view.body.photos[0].sha256.is_empty());
    let reference = WorkDiaryPhotoReference {
        work_id: graph.work,
        day: graph.day,
        revision: 3,
        document_id: photo,
        original: true,
    };
    assert_eq!(
        f.service
            .work_diary_photo_file(&graph.owner.token, reference)
            .await
            .unwrap()
            .bytes,
        JPEG
    );
    assert!(
        f.service
            .work_diary_photo_file(&graph.approver.token, reference)
            .await
            .is_err()
    );
    let copy = f
        .service
        .work_diary_photo_file(
            &graph.approver.token,
            WorkDiaryPhotoReference {
                original: false,
                ..reference
            },
        )
        .await
        .unwrap();
    assert_eq!(copy.bytes, jpeg::without_metadata(JPEG).unwrap());
    assert!(
        f.service
            .work_diary_photo_file(
                &graph.approver.token,
                WorkDiaryPhotoReference {
                    original: false,
                    revision: 5,
                    ..reference
                }
            )
            .await
            .is_err(),
        "grants of consulta do not disclose a correction draft"
    );
    assert!(
        f.service
            .work_diary_photo_file(
                &graph.owner.token,
                WorkDiaryPhotoReference {
                    document_id: cross,
                    ..reference
                }
            )
            .await
            .is_err()
    );

    let counts: (i64,i64,i64)=sqlx::query_as(
        "SELECT (SELECT count(*) FROM canteiro.work_diaries WHERE tenant_id=$1),
                (SELECT count(*) FROM canteiro.work_diary_versions WHERE tenant_id=$1),
                (SELECT count(*) FROM canteiro.work_diary_photo_links WHERE tenant_id=$1 AND version=2)",
    ).bind(graph.tenant).fetch_one(&f.admin).await.unwrap();
    assert_eq!(counts, (1, 5, 1));
    super::reports_tests::assert_listed(
        &f,
        &graph.approver,
        &[canteiro_domain::reports::ReportKind::Diary],
    )
    .await;
    f.close().await;
}
