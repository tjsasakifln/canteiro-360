//! Lê os bytes da posição PostgreSQL e conserva a revisão mesmo após novo ato.
use super::{Fixture, OrganizationRole, Uuid, measurement_finalization_tests::seed_final_fixture};
use crate::measurement_book::run_next;
use canteiro_contracts::measurement_book::{
    BookFormat, BookPayment, BookRequest, BookRevision, BookStage,
};
use canteiro_domain::{
    EntityVersion, calendar::execution_end, measurement_records::MeasurementPurpose,
};
use canteiro_persistence::{
    auth::AuthStore,
    measurement_book::{BookJobWrite, BookKey},
};

fn text(bytes: &[u8]) -> String {
    let pdf = lopdf::Document::load_mem(bytes).unwrap();
    pdf.extract_text(&pdf.get_pages().keys().copied().collect::<Vec<_>>())
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL local para executar a fila de cadernos e as medições definitivas reais"]
async fn measurement_book_keeps_review_cut_resumes_lease_and_blocks_final_payment_text() {
    let f = Fixture::new(10).await;
    let fixture = seed_final_fixture(&f).await;
    let owner = &fixture.graph.owner;
    let service = &f.service;

    let (partial, version) = fixture
        .ready(&f, fixture.graph.day, MeasurementPurpose::Partial, "20")
        .await;
    let before = BookRevision {
        target: partial,
        version,
    };
    assert!(
        service
            .measurement_book_context(&owner.token, Some(before))
            .await
            .unwrap()
            .preview
            .is_none()
    );
    let request = |revision| BookRequest {
        context: fixture.owner_context.clone(),
        revision,
        retry_of: None,
        operation_key: Uuid::new_v4().to_string(),
    };
    assert!(
        service
            .measurement_book_request(&owner.token, request(before))
            .await
            .is_err()
    );
    let approved_record = fixture.consolidate(&f, partial, version).await;
    let original = BookRevision {
        target: partial,
        version: approved_record.version,
    };
    let cmd = request(original);
    let (one, two) = tokio::join!(
        service.measurement_book_request(&owner.token, cmd.clone()),
        service.measurement_book_request(&owner.token, request(original))
    );
    let pending = one.unwrap();
    assert_eq!(pending.id, two.unwrap().id);
    assert_eq!(pending.stage, BookStage::Queued);
    assert_eq!(pending.payment, BookPayment::Pending);
    assert!(
        service
            .measurement_book_download(&owner.token, original, pending.id, BookFormat::Pdf)
            .await
            .is_err()
    );

    // Simula encerramento do processo sem ACK. Somente a próxima reserva pode gravar.
    let interrupted = f.database.measurement_book_claim().await.unwrap().unwrap();
    sqlx::query("UPDATE canteiro_meta.measurement_book_queue SET leased_until=clock_timestamp()-interval '1 second' WHERE job_id=$1")
        .bind(pending.id.as_uuid()).execute(&f.admin).await.unwrap();
    assert!(
        !f.database
            .measurement_book_finish(&interrupted, None, None, Some("render"))
            .await
            .unwrap()
    );
    let (left, right) = tokio::join!(run_next(&f.database), run_next(&f.database));
    assert_ne!(left.unwrap(), right.unwrap());
    let original_pdf = service
        .measurement_book_download(&owner.token, original, pending.id, BookFormat::Pdf)
        .await
        .unwrap();
    assert!(!text(&original_pdf).contains("Solicitação de pagamento"));
    assert!(text(&original_pdf).contains("200,00"));
    let original_xlsx = service
        .measurement_book_download(&owner.token, original, pending.id, BookFormat::Xlsx)
        .await
        .unwrap();
    assert!(original_xlsx.starts_with(b"PK\x03\x04"));
    let completed = service
        .measurement_book_request(&owner.token, cmd.clone())
        .await
        .unwrap();
    assert_eq!(completed.stage, BookStage::Ready);
    assert_eq!(completed.attempt, 2);
    assert_eq!(completed.id, pending.id);

    fixture.approve(&f, partial, &approved_record).await;
    let after = service
        .measurement_book_context(&owner.token, Some(original))
        .await
        .unwrap();
    assert_eq!(after.preview.unwrap().payment, BookPayment::Released);
    assert_eq!(after.jobs[0].payment, BookPayment::Pending);
    let released = service
        .measurement_book_request(&owner.token, request(original))
        .await
        .unwrap();
    assert_eq!(released.payment, BookPayment::Released);
    assert_ne!(released.id, pending.id);
    assert!(run_next(&f.database).await.unwrap());
    let can_request = service
        .measurement_book_download(&owner.token, original, released.id, BookFormat::Pdf)
        .await
        .unwrap();
    assert!(text(&can_request).contains("Solicitação de pagamento"));

    // Ter vínculo na empresa não é o mesmo que ter as duas concessões da obra.
    let outsider = f.person("caderno-sem-escopo", false).await;
    f.add(owner, &outsider, OrganizationRole::Member).await;
    f.select(&outsider, &fixture.graph.tenant.to_string()).await;
    assert!(
        service
            .measurement_book_download(&outsider.token, original, pending.id, BookFormat::Pdf)
            .await
            .is_err()
    );

    let day2 = execution_end(fixture.graph.day, 1).unwrap();
    let (last, last_version) = fixture
        .ready(&f, day2, MeasurementPurpose::Final, "35")
        .await;
    let final_record = fixture.consolidate(&f, last, last_version).await;
    fixture.approve(&f, last, &final_record).await;
    let final_book = BookRevision {
        target: last,
        version: final_record.version,
    };
    let final_job = service
        .measurement_book_request(&owner.token, request(final_book))
        .await
        .unwrap();
    assert_eq!(final_job.payment, BookPayment::AwaitingFinalReceipt);
    let k = BookKey {
        tenant: fixture.graph.tenant,
        work: last.work.as_uuid(),
        contract: last.contract.as_uuid(),
        measurement: last.measurement.as_uuid(),
        version: final_book.version.get(),
    };
    let mut runtime = AuthStore::new(f.database.clone()).begin().await.unwrap();
    runtime.org_set_actor(owner.id).await.unwrap();
    runtime.org_set_tenant(k.tenant).await.unwrap();
    assert!(
        runtime
            .measurement_book_insert(BookJobWrite {
                key: k,
                id: Uuid::new_v4(),
                actor: owner.id,
                organization_name: "Empresa sintética",
                release: Some(Uuid::new_v4()),
                release_state: "released",
                retry_of: None,
            })
            .await
            .is_err()
    );
    drop(runtime);

    // Erro de renderização não vira percentual de sucesso nem cria outro pedido
    // com a mesma chave. Uma nova tentativa explícita substitui apenas a geração.
    let lease = f.database.measurement_book_claim().await.unwrap().unwrap();
    assert!(
        f.database
            .measurement_book_finish(&lease, None, None, Some("render"))
            .await
            .unwrap()
    );
    let failed = service
        .measurement_book_context(&owner.token, Some(final_book))
        .await
        .unwrap()
        .jobs
        .remove(0);
    assert_eq!(failed.stage, BookStage::Failed);
    assert!(failed.reason.is_some());
    let repaired = service
        .measurement_book_request(
            &owner.token,
            BookRequest {
                retry_of: Some(failed.id),
                ..request(final_book)
            },
        )
        .await
        .unwrap();
    assert_ne!(repaired.id, failed.id);
    assert!(run_next(&f.database).await.unwrap());
    let actual = service
        .measurement_book_download(&owner.token, final_book, repaired.id, BookFormat::Pdf)
        .await
        .unwrap();
    let final_text = text(&actual);
    assert!(
        final_text.contains("Aguardando recebimento final")
            && final_text.contains("150,00")
            && final_text.contains("350,00")
    );
    assert!(!final_text.contains("Solicitação de pagamento"));
    assert_eq!(
        service
            .measurement_book_download(&owner.token, original, pending.id, BookFormat::Pdf)
            .await
            .unwrap(),
        original_pdf
    );
    let wrong = BookRevision {
        version: EntityVersion::INITIAL,
        ..original
    };
    assert!(
        service
            .measurement_book_download(&owner.token, wrong, pending.id, BookFormat::Pdf)
            .await
            .is_err()
    );
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.measurement_book_artifacts WHERE tenant_id=$1",
    )
    .bind(k.tenant)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(stored, 3);
    f.close().await;
}
