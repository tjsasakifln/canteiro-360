
/// Rodada 4 (I1), adaptado ao código anterior: sem o ponto de pausa novo, usa um PDF
/// lento de ler e observa a base enquanto a conclusão do envio inspeciona.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn antes_i1_connection_held_while_inspecting() {
    let f = Fixture::new(1).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Sem Espera").await;
    let mut objects = samples::page_objects_for_tests();
    let mut list = b"[".to_vec();
    list.extend(std::iter::repeat_n(b"0 ".as_slice(), 2_500_000).flatten());
    list.push(b']');
    objects.push(list);
    let bytes = samples::pdf_from(&objects, "");
    let upload = f
        .start(&owner, files, &Send { bytes: bytes.clone(), ..pdf_send(&aurora, "") })
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ReceiveStart::Fresh(mut ticket) = f
        .service
        .document_receive_begin(&owner.token, &upload, Some(bytes.len() as u64), Some(files))
        .await
        .unwrap()
    else {
        panic!("envio deveria aguardar arquivo");
    };
    ticket.write(&bytes).await.unwrap();
    let started = std::time::Instant::now();
    let finish = f.service.document_receive_finish(*ticket, files);
    let observe = async {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity WHERE usename=$1 AND datname=current_database() AND xact_start IS NOT NULL",
        )
        .bind(&f.runtime)
        .fetch_one(&f.admin)
        .await
        .unwrap();
        let read = matches!(
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                f.service.documents_context(&owner.token, None, None, None),
            )
            .await,
            Ok(Ok(_))
        );
        (open, read, started.elapsed())
    };
    let (finished, (open, read, at)) = tokio::join!(finish, observe);
    println!(
        "conclusão em {:?} ({:?}); aos 0,7 s: transações abertas {open}; leitura de outra tela respondeu: {read} (terminou aos {at:?})",
        started.elapsed(),
        finished.as_ref().map(|o| o.settled)
    );
    assert_eq!((open, read), (0, true));
    f.close().await;
}

/// Rodada 4 (I4), adaptado ao código anterior: mensagem de aceite de PDF com marcações.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn antes_i4_markups_are_not_announced() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Pranchas").await;
    let mut objects = samples::page_objects_for_tests();
    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R 7 0 R 8 0 R] >>".to_vec();
    objects.push(b"<< /Type /Annot /Subtype /Square /Rect [10 10 50 50] /Contents (nuvem de revisao) >>".to_vec());
    objects.push(b"<< /Type /Annot /Subtype /Stamp /Rect [60 60 90 90] /Name /Approved >>".to_vec());
    objects.push(b"<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] >>".to_vec());
    objects.push(b"<< /Type /Sig /Filter /Adobe.PPKLite /Contents <00> >>".to_vec());
    let (_, outcome) = f
        .send(&owner, files, Send { bytes: samples::pdf_from(&objects, ""), ..pdf_send(&aurora, "") })
        .await
        .unwrap();
    println!("mensagem de aceite: {}", outcome.receipt.message);
    assert!(outcome.receipt.message.contains("2 marcações de revisão"));
    f.close().await;
}


/// Versão em PDF gravada antes da migração 0012, sem cópia segura: o estado das linhas
/// anteriores é reproduzido retirando a cópia de uma versão (com a restrição suspensa e
/// recolocada como `NOT VALID`, exatamente como a 0012 a deixa), numa única transação.
const LEGACY_PDF_SQL: &str = "ALTER TABLE canteiro.document_versions NO FORCE ROW LEVEL SECURITY; \
    ALTER TABLE canteiro.document_versions DISABLE TRIGGER USER; \
    ALTER TABLE canteiro.document_versions DROP CONSTRAINT document_versions_pdf_copy_check; \
    UPDATE canteiro.document_versions SET served_sha256=NULL, served_size=NULL, served_storage_key=NULL WHERE id='{version}'; \
    ALTER TABLE canteiro.document_versions ADD CONSTRAINT document_versions_pdf_copy_check CHECK (media_type <> 'application/pdf' OR served_sha256 IS NOT NULL) NOT VALID; \
    ALTER TABLE canteiro.document_versions ENABLE TRIGGER USER; \
    ALTER TABLE canteiro.document_versions FORCE ROW LEVEL SECURITY";

/// Revisão 010-fix3 (m4): PDF antigo sem cópia, com banco real: endereço novo recusado,
/// endereço emitido antes recusado no download, versão marcada como não baixável e a
/// restrição continua valendo para versões novas.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn antes_m4_legacy_pdf_without_copy_is_never_delivered() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Antiga").await;
    f.send(&owner, files, pdf_send(&aurora, "Versao antiga"))
        .await
        .unwrap();
    let document = f.docs(&owner, None, None).await.state.documents[0].clone();
    let earlier = f
        .link(&owner, files, &document.current_version_id, false)
        .await
        .unwrap();
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        LEGACY_PDF_SQL.replace(
            "{version}",
            &Uuid::parse_str(&document.current_version_id)
                .unwrap()
                .to_string(),
        ),
    ))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    refused_doc(
        f.download(&owner, files, &earlier).await,
        "document_copy_missing",
    );
    refused_doc(
        f.link(&owner, files, &document.current_version_id, false)
            .await,
        "document_copy_missing",
    );
    let detail = f
        .docs(&owner, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap();
    assert!(!detail.versions[0].downloadable);
    assert_eq!(detail.versions[0].served_sha256, None);
    // A restrição continua valendo para inserções novas.
    let inserted = sqlx::query("INSERT INTO canteiro.document_versions SELECT * FROM canteiro.document_versions WHERE id=$1::uuid")
        .bind(&document.current_version_id)
        .execute(&f.admin)
        .await;
    assert!(inserted.is_err());
    // Novo envio como nova versão volta a ter cópia e download.
    f.send(
        &owner,
        files,
        Send {
            document: Some((&document.id, document.version)),
            ..pdf_send(&aurora, "Versao nova")
        },
    )
    .await
    .unwrap();
    assert_eq!(f.active_hashes(&owner, files).await.len(), 1);
    f.close().await;
}
