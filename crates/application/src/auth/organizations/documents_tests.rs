//! Issue 10: documentos com base isolada, armazenamento temporário real e papéis reais.
//! Cobre referência exata, versões, hash, quarentena, conflito, repetição, empresa
//! errada, direito revogado e acesso direto por identificador.
use super::*;
use crate::auth::organizations::documents::faults;
use crate::auth::organizations::documents::{
    HOLD_SECONDS, INSPECTION_QUEUE_SECONDS, PDF_UPLOADS_PER_COMPANY_HOUR,
    PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR, PDF_UPLOADS_PER_PERSON_HOUR, SERVER_RETRIES,
    ScanSummary,
};
use crate::files::{DocumentFiles, ObjectStore, Scanner};
use canteiro_contracts::documents::{
    ConflictDecision, DocumentCommand, DocumentsContext, DocumentsResponse,
};
use canteiro_domain::documents::{Rejection, samples};
use canteiro_persistence::documents::DocumentJobs;
use sha2::{Digest, Sha256};

struct Storage {
    root: std::path::PathBuf,
    files: DocumentFiles,
}
impl Storage {
    fn new(scanner: Scanner) -> Self {
        let root = std::env::temp_dir().join(format!("canteiro-doc-test-{}", Uuid::new_v4()));
        let store = ObjectStore::open(&root).unwrap();
        Self {
            root,
            files: DocumentFiles {
                store,
                scanner,
                pdf: crate::pdf_sandbox::built_for_tests(),
            },
        }
    }
    fn with(&self, scanner: Scanner) -> DocumentFiles {
        DocumentFiles {
            store: self.files.store.clone(),
            scanner,
            pdf: self.files.pdf.clone(),
        }
    }
    fn files_in(&self, area: &str) -> usize {
        fn count(path: &std::path::Path) -> usize {
            std::fs::read_dir(path).map_or(0, |entries| {
                entries
                    .flatten()
                    .map(|e| {
                        if e.path().is_dir() {
                            count(&e.path())
                        } else {
                            1
                        }
                    })
                    .sum()
            })
        }
        count(&self.root.join(area))
    }
}
impl Drop for Storage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn dcontext(r: &DocumentsResponse) -> DocumentsContext {
    DocumentsContext {
        organization_id: r.state.organization.as_ref().unwrap().id.clone(),
        context_version: r.state.context_version,
    }
}

/// Cópia segura que o servidor entrega no lugar do PDF enviado (determinística).
fn served(bytes: &[u8]) -> Vec<u8> {
    crate::pdf_copy::rewrite(bytes, &std::sync::atomic::AtomicBool::new(false)).unwrap()
}

fn sha_hex(bytes: &[u8]) -> String {
    canteiro_domain::documents::hex(&Sha256::digest(bytes))
}

fn refused_doc<T>(result: Result<T, AuthError>, code: &str) {
    match result {
        Err(e) => {
            assert_eq!(e.code(), code, "{e:?}");
            assert!(!e.message().contains("canteiro."));
            assert!(!e.message().contains('\u{2014}'));
        }
        Ok(_) => panic!("a operação deveria ser recusada com {code}"),
    }
}

/// Envio completo pela mesma sequência usada pela rota HTTP.
struct Send<'a> {
    scope: &'a str,
    document: Option<(&'a str, i64)>,
    name: &'a str,
    bytes: Vec<u8>,
    key: Option<Uuid>,
}

impl Fixture {
    async fn docs(&self, p: &Person, scope: Option<&str>, doc: Option<&str>) -> DocumentsResponse {
        self.service
            .documents_context(&p.token, scope, doc, None)
            .await
            .unwrap()
    }
    async fn doc_command(
        &self,
        p: &Person,
        files: &DocumentFiles,
        command: DocumentCommand,
        key: Option<Uuid>,
    ) -> Result<DocumentsResponse, AuthError> {
        self.service
            .documents_execute(&p.token, command, key, Some(files))
            .await
    }
    async fn start(
        &self,
        p: &Person,
        files: &DocumentFiles,
        send: &Send<'_>,
    ) -> Result<DocumentsResponse, AuthError> {
        let context = dcontext(&self.docs(p, None, None).await);
        self.doc_command(
            p,
            files,
            DocumentCommand::StartUpload {
                context,
                scope_id: send.scope.into(),
                document_id: send.document.map(|d| d.0.to_owned()),
                expected_version: send.document.map(|d| d.1),
                title: send
                    .document
                    .is_none()
                    .then(|| "Memorial descritivo".into()),
                category: send.document.is_none().then(|| "memorial".into()),
                description: "Arquivo fictício para teste".into(),
                file_name: send.name.into(),
                size: send.bytes.len() as u64,
            },
            send.key,
        )
        .await
    }
    async fn transfer(
        &self,
        p: &Person,
        files: &DocumentFiles,
        upload: &str,
        bytes: &[u8],
    ) -> Result<ReceiveOutcome, AuthError> {
        match self
            .service
            .document_receive_begin(&p.token, upload, Some(bytes.len() as u64), Some(files))
            .await?
        {
            ReceiveStart::Fresh(mut ticket) => {
                for chunk in bytes.chunks(4096) {
                    ticket.write(chunk).await.unwrap();
                }
                self.service.document_receive_finish(*ticket, files).await
            }
            ReceiveStart::Settled(_) => panic!("envio deveria aguardar arquivo"),
        }
    }
    async fn send(
        &self,
        p: &Person,
        files: &DocumentFiles,
        send: Send<'_>,
    ) -> Result<(String, ReceiveOutcome), AuthError> {
        let started = self.start(p, files, &send).await?;
        let upload = started.upload.unwrap().upload_id;
        let outcome = self.transfer(p, files, &upload, &send.bytes).await?;
        Ok((upload, outcome))
    }
    async fn link(
        &self,
        p: &Person,
        files: &DocumentFiles,
        version: &str,
        preview: bool,
    ) -> Result<String, AuthError> {
        let context = dcontext(&self.docs(p, None, None).await);
        Ok(self
            .doc_command(
                p,
                files,
                DocumentCommand::IssueLink {
                    context,
                    version_id: version.into(),
                    preview,
                },
                None,
            )
            .await?
            .link
            .unwrap()
            .url
            .trim_start_matches("/api/documentos/arquivo/")
            .to_owned())
    }
    async fn download(
        &self,
        p: &Person,
        files: &DocumentFiles,
        token: &str,
    ) -> Result<DownloadFile, AuthError> {
        self.service
            .document_download(&p.token, token, Some(files))
            .await
    }
    /// Empresa com dono gestor em duas obras.
    async fn document_company(&self, owner: &Person, name: &str) -> (String, String, String) {
        let (company, _) = self.create(owner, name).await;
        self.select(owner, &company).await;
        let aurora = self.access_scope(owner, "Obra Aurora", None).await;
        let boreal = self.access_scope(owner, "Obra Boreal", None).await;
        self.give_access(owner, owner, &aurora, Role::Manager, "1000", false)
            .await;
        (company, aurora, boreal)
    }
}

fn pdf_send<'a>(scope: &'a str, text: &str) -> Send<'a> {
    Send {
        scope,
        document: None,
        name: "memorial.pdf",
        bytes: samples::pdf(text),
        key: None,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn documents_versions_keep_history_hash_and_exact_scope_access() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let viewer = f.person("leitor", false).await;
    let outsider = f.person("sem-acesso", false).await;
    let foreign = f.person("outra-empresa", true).await;
    let (company, aurora, boreal) = f.document_company(&owner, "Construtora Documentos").await;
    for p in [&viewer, &outsider] {
        f.join_access_company(&owner, p, &company).await;
    }
    f.give_access(&owner, &viewer, &aurora, Role::Viewer, "0", false)
        .await;
    let (foreign_company, _) = f.create(&foreign, "Outra Construtora").await;
    f.select(&foreign, &foreign_company).await;

    // Sem direito na obra Boreal, o dono não anexa lá; leitor nunca anexa.
    refused_doc(
        f.send(&owner, files, pdf_send(&boreal, "x")).await,
        "document_unavailable",
    );
    refused_doc(
        f.send(&viewer, files, pdf_send(&aurora, "x")).await,
        "document_attach_denied",
    );

    let first = samples::pdf("Memorial versao 1");
    let (upload, outcome) = f
        .send(
            &owner,
            files,
            Send {
                bytes: first.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap();
    assert_eq!(
        outcome.settled,
        Settled::Accepted {
            number: 1,
            copied: true
        }
    );
    assert_eq!(outcome.receipt.upload.status, "accepted");
    let state = f.docs(&viewer, Some(&aurora), None).await.state;
    assert_eq!(state.documents.len(), 1);
    let document = state.documents[0].clone();
    assert!(state.scopes.iter().all(|s| !s.can_attach));
    let detail = f
        .docs(&viewer, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap();
    assert_eq!(detail.versions[0].sha256, sha_hex(&first));
    // Decisão 0007: o hash do original e o da cópia segura ficam na versão; a cópia é o
    // arquivo entregue.
    assert_eq!(
        detail.versions[0].served_sha256.as_deref(),
        Some(sha_hex(&served(&first)).as_str())
    );
    assert!(detail.versions[0].downloadable);
    assert_eq!(storage.files_in("quarantine"), 0, "quarentena esvaziada");

    // Leitor baixa; tipo vem do servidor; prévia de PDF não existe.
    let token = f
        .link(&viewer, files, &detail.versions[0].id, false)
        .await
        .unwrap();
    let file = f.download(&viewer, files, &token).await.unwrap();
    assert_eq!(file.bytes, served(&first));
    assert_ne!(file.bytes, first, "o original nunca é entregue");
    assert_eq!((file.media_type, file.inline), ("application/pdf", false));
    refused_doc(
        f.link(&viewer, files, &detail.versions[0].id, true).await,
        "invalid_input",
    );
    // Endereço de outra pessoa, ou adulterado, não entrega nada.
    refused_doc(
        f.download(&outsider, files, &token).await,
        "document_unavailable",
    );
    refused_doc(
        f.download(&foreign, files, &token).await,
        "document_unavailable",
    );
    let forged = token.replacen(".d.", ".p.", 1);
    refused_doc(
        f.download(&viewer, files, &forged).await,
        "document_unavailable",
    );
    // Quem conhece o identificador, sem direito, não obtém endereço.
    refused_doc(
        f.link(&outsider, files, &detail.versions[0].id, false)
            .await,
        "document_unavailable",
    );
    refused_doc(
        f.link(&foreign, files, &detail.versions[0].id, false).await,
        "document_unavailable",
    );
    assert!(
        f.docs(&outsider, None, Some(&document.id))
            .await
            .state
            .detail
            .is_none()
    );
    assert!(
        f.docs(&foreign, None, Some(&document.id))
            .await
            .state
            .detail
            .is_none()
    );
    assert!(
        f.docs(&outsider, None, None)
            .await
            .state
            .documents
            .is_empty()
    );

    // Substituição cria versão 2 e mantém a 1.
    let second = samples::pdf("Memorial versao 2");
    let (_, outcome) = f
        .send(
            &owner,
            files,
            Send {
                document: Some((&document.id, document.version)),
                bytes: second.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap();
    assert_eq!(
        outcome.settled,
        Settled::Accepted {
            number: 2,
            copied: true
        }
    );
    let detail = f
        .docs(&owner, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap();
    assert_eq!(detail.versions.len(), 2);
    assert!(detail.versions[0].active && !detail.versions[1].active);
    assert_eq!(detail.versions[1].sha256, sha_hex(&first));
    let old = f
        .link(&owner, files, &detail.versions[1].id, false)
        .await
        .unwrap();
    assert_eq!(
        f.download(&owner, files, &old).await.unwrap().bytes,
        served(&first)
    );

    // Versão antiga consultada: nada é aberto.
    refused_doc(
        f.start(
            &owner,
            files,
            &Send {
                document: Some((&document.id, document.version)),
                ..pdf_send(&aurora, "v3")
            },
        )
        .await,
        "version_conflict",
    );
    // Conteúdo idêntico ao ativo é recusado sem nova versão.
    let current = detail.summary.version;
    let (_, outcome) = f
        .send(
            &owner,
            files,
            Send {
                document: Some((&document.id, current)),
                bytes: second.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap();
    assert_eq!(outcome.settled, Settled::Rejected(Rejection::Identical));

    // Assinatura presa ao hash exato; hash diferente é recusado.
    let context = dcontext(&f.docs(&owner, None, None).await);
    let signature = |sha: String| DocumentCommand::RegisterSignature {
        context: context.clone(),
        document_id: document.id.clone(),
        version_id: detail.versions[1].id.clone(),
        sha256: sha,
        kind: "external_electronic".into(),
        signer_name: "Pessoa Fictícia".into(),
        signer_role: "Responsável técnico".into(),
        signed_on: "2026-01-10".into(),
    };
    refused_doc(
        f.doc_command(&owner, files, signature(sha_hex(&second)), None)
            .await,
        "invalid_input",
    );
    let signed = f
        .doc_command(&owner, files, signature(sha_hex(&first)), None)
        .await
        .unwrap();
    let signatures = signed.state.detail.unwrap().signatures;
    assert_eq!(signatures.len(), 1);
    assert!(
        !signatures[0].applies_to_active,
        "assinou a versão 1, ativa é a 2"
    );

    // O original fica guardado com o hash registrado, mas não é lido para entrega:
    // alterá-lo não muda o arquivo baixado.
    let original = format!("objects/{}/{}", company, detail.versions[1].sha256);
    assert_eq!(
        std::fs::read(files.store.object_file(&original).unwrap()).unwrap(),
        first
    );
    std::fs::write(
        files.store.object_file(&original).unwrap(),
        b"%PDF-1.7 trocado",
    )
    .unwrap();
    let old = f
        .link(&owner, files, &detail.versions[1].id, false)
        .await
        .unwrap();
    assert_eq!(
        f.download(&owner, files, &old).await.unwrap().bytes,
        served(&first)
    );
    // Alteração de bytes da cópia entregue: download bloqueado e auditado.
    let key = format!(
        "objects/{}/{}",
        company,
        detail.versions[1].served_sha256.clone().unwrap()
    );
    std::fs::write(files.store.object_file(&key).unwrap(), b"%PDF-1.7 trocado").unwrap();
    let old = f
        .link(&owner, files, &detail.versions[1].id, false)
        .await
        .unwrap();
    refused_doc(f.download(&owner, files, &old).await, "document_integrity");
    let blocked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.audit_events WHERE action='document_integrity_failed'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(blocked, 1);

    // Retirada exige versão atual; documento continua consultável e sem novas versões.
    let summary = f
        .docs(&owner, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap()
        .summary;
    let withdraw = |version: i64| DocumentCommand::Withdraw {
        context: context.clone(),
        document_id: document.id.clone(),
        expected_version: version,
        reason: "Substituído por documento do contrato".into(),
    };
    refused_doc(
        f.doc_command(&owner, files, withdraw(summary.version - 1), None)
            .await,
        "version_conflict",
    );
    let done = f
        .doc_command(&owner, files, withdraw(summary.version), None)
        .await
        .unwrap();
    assert!(!done.state.detail.unwrap().summary.active);
    refused_doc(
        f.start(
            &owner,
            files,
            &Send {
                document: Some((&document.id, summary.version + 1)),
                ..pdf_send(&aurora, "v4")
            },
        )
        .await,
        "document_withdrawn",
    );
    let token = f
        .link(&viewer, files, &detail.versions[0].id, false)
        .await
        .unwrap();
    assert_eq!(
        f.download(&viewer, files, &token).await.unwrap().bytes,
        served(&second)
    );
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM canteiro.audit_events WHERE action LIKE 'document%' ORDER BY sequence",
    )
    .fetch_all(&f.admin)
    .await
    .unwrap();
    for expected in [
        "document_upload_started",
        "document_version_accepted",
        "document_downloaded",
        "document_upload_rejected",
        "document_signature_recorded",
        "document_withdrawn",
    ] {
        assert!(actions.iter().any(|a| a == expected), "{expected}");
    }
    let _ = upload;
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn rejected_and_quarantined_files_are_never_reachable_by_any_url() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Quarentena").await;

    for (name, bytes, expected) in [
        ("senha.pdf", samples::pdf_encrypted(), Rejection::Encrypted),
        (
            "reconstrucao.pdf",
            samples::pdf_reconstruction(samples::Hidden::Comment),
            Rejection::Uninspectable,
        ),
        ("virus.pdf", samples::pdf_with_eicar(), Rejection::Malware),
        ("pagina.pdf", samples::html(), Rejection::ForbiddenContent),
        ("foto.pdf", samples::png(4, 4), Rejection::FormatMismatch),
    ] {
        let (upload, outcome) = f
            .send(
                &owner,
                files,
                Send {
                    name,
                    bytes,
                    ..pdf_send(&aurora, "")
                },
            )
            .await
            .unwrap();
        assert_eq!(outcome.settled, Settled::Rejected(expected), "{name}");
        assert_eq!(outcome.receipt.upload.status, "rejected");
        assert_eq!(outcome.receipt.message, expected.message());
        // O identificador do envio não é versão: nenhum endereço é emitido.
        refused_doc(
            f.link(&owner, files, &upload, false).await,
            "document_unavailable",
        );
        let forged = format!("{upload}.d.{}.AAAA", i64::MAX);
        refused_doc(
            f.download(&owner, files, &forged).await,
            "document_unavailable",
        );
    }
    assert_eq!(storage.files_in("quarantine"), 0, "recusados são apagados");
    assert_eq!(storage.files_in("objects"), 0, "nada recusado vira objeto");
    assert!(f.docs(&owner, None, None).await.state.documents.is_empty());

    // Verificador fora do ar: o arquivo fica em quarentena, sem versão e sem endereço.
    let offline = storage.with(Scanner::Unavailable);
    let (upload, outcome) = f
        .send(
            &owner,
            &offline,
            pdf_send(&aurora, "Aguardando verificacao"),
        )
        .await
        .unwrap();
    assert_eq!(outcome.settled, Settled::Quarantined);
    assert_eq!(storage.files_in("quarantine"), 1);
    refused_doc(
        f.link(&owner, files, &upload, false).await,
        "document_unavailable",
    );
    let versions: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.document_versions")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    assert_eq!(versions, 0);
    // Repetir a transferência não substitui o conteúdo em quarentena.
    match f
        .service
        .document_receive_begin(&owner.token, &upload, Some(10), Some(files))
        .await
        .unwrap()
    {
        ReceiveStart::Settled(mut settled) => {
            assert!(
                !settled.accepts_length(Some(10)),
                "tamanho diferente do recebido"
            );
            settled.write(b"0123456789");
            refused_doc(settled.same_content(), "upload_not_waiting");
        }
        ReceiveStart::Fresh(_) => panic!("quarentena não aceita outro arquivo"),
    }

    // Processo automático: ainda indisponível mantém; depois aprova e avisa o autor.
    sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
        .bind(&upload).execute(&f.admin).await.unwrap();
    let jobs = DocumentJobs::new(f.database.clone());
    let worker = DocumentWorker::new(jobs.clone(), offline);
    assert_eq!(worker.run_once(10).await.unwrap().quarantined, 1);
    sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
        .bind(&upload).execute(&f.admin).await.unwrap();
    let worker = DocumentWorker::new(jobs, storage.with(Scanner::Structural));
    let summary = worker.run_once(10).await.unwrap();
    assert_eq!(summary.accepted, 1, "{summary:?}");
    assert_eq!(storage.files_in("quarantine"), 0);
    let state = f.docs(&owner, None, None).await.state;
    assert_eq!(state.documents.len(), 1);
    let upload_view = state.uploads.iter().find(|u| u.id == upload).unwrap();
    assert_eq!(upload_view.status, "accepted");
    let origin: String = sqlx::query_scalar(
        "SELECT origin FROM canteiro.audit_events WHERE action='document_version_accepted'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(origin, "job");
    let notices: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.outbox WHERE payload->>'topic'='document_pdf_accepted'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(notices, 1);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn concurrent_replacements_conflict_repeat_and_revoked_author_are_safe() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let editor = f.person("editor", false).await;
    let (company, aurora, _) = f.document_company(&owner, "Construtora Concorrente").await;
    f.join_access_company(&owner, &editor, &company).await;
    let editor_grant = f
        .give_access(&owner, &editor, &aurora, Role::Inspector, "0", false)
        .await;
    f.send(&owner, files, pdf_send(&aurora, "Base"))
        .await
        .unwrap();
    let document = f.docs(&owner, None, None).await.state.documents[0].clone();

    // Repetição: mesma chave e conteúdo devolve o mesmo envio; dados diferentes, recusa.
    let key = Uuid::new_v4();
    let replacement = |text: &str| Send {
        document: Some((&document.id, document.version)),
        bytes: samples::pdf(text),
        key: Some(key),
        ..pdf_send(&aurora, "")
    };
    let first = f.start(&owner, files, &replacement("A")).await.unwrap();
    let again = f.start(&owner, files, &replacement("A")).await.unwrap();
    assert!(again.replayed);
    assert_eq!(
        first.upload.as_ref().unwrap().upload_id,
        again.upload.as_ref().unwrap().upload_id
    );
    refused_doc(
        f.start(&owner, files, &replacement("Outro arquivo maior"))
            .await,
        "operation_key_reused",
    );

    // Duas substituições sobre a mesma versão, concluídas ao mesmo tempo.
    let a_bytes = samples::pdf("A");
    let b_bytes = samples::pdf("Bravo");
    let a = first.upload.unwrap().upload_id;
    let b = f
        .start(
            &editor,
            files,
            &Send {
                document: Some((&document.id, document.version)),
                bytes: b_bytes.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let (ra, rb) = tokio::join!(
        f.transfer(&owner, files, &a, &a_bytes),
        f.transfer(&editor, files, &b, &b_bytes)
    );
    let mut outcomes = [ra.unwrap().settled, rb.unwrap().settled];
    outcomes.sort_by_key(|s| matches!(s, Settled::Conflict));
    assert_eq!(
        outcomes,
        [
            Settled::Accepted {
                number: 2,
                copied: true
            },
            Settled::Conflict
        ]
    );
    let loser = if f
        .docs(&owner, None, None)
        .await
        .state
        .uploads
        .iter()
        .any(|u| u.id == a && u.conflict)
    {
        (&owner, a.clone())
    } else {
        (&editor, b.clone())
    };
    let current = f
        .docs(loser.0, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap();
    assert_eq!(current.versions.len(), 2);
    let context = dcontext(&f.docs(loser.0, None, None).await);
    let resolve = |version: i64| DocumentCommand::ResolveConflict {
        context: context.clone(),
        upload_id: loser.1.clone(),
        decision: ConflictDecision::Register,
        expected_version: version,
    };
    refused_doc(
        f.doc_command(loser.0, files, resolve(document.version), None)
            .await,
        "version_conflict",
    );
    let other = if loser.0.id == owner.id {
        &editor
    } else {
        &owner
    };
    refused_doc(
        f.doc_command(other, files, resolve(current.summary.version), None)
            .await,
        "document_unavailable",
    );
    let registered = f
        .doc_command(loser.0, files, resolve(current.summary.version), None)
        .await
        .unwrap();
    assert!(
        registered.message.contains("versão 3"),
        "{}",
        registered.message
    );
    assert_eq!(registered.state.detail.unwrap().versions.len(), 3);

    // Direito revogado durante a transferência: arquivo recusado, nada registrado.
    let summary = f
        .docs(&editor, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap()
        .summary;
    let late = f
        .start(
            &editor,
            files,
            &Send {
                document: Some((&document.id, summary.version)),
                bytes: samples::pdf("Tardio"),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let bytes = samples::pdf("Tardio");
    let ticket = match f
        .service
        .document_receive_begin(&editor.token, &late, Some(bytes.len() as u64), Some(files))
        .await
        .unwrap()
    {
        ReceiveStart::Fresh(ticket) => ticket,
        ReceiveStart::Settled(_) => panic!("envio aberto"),
    };
    let mut ticket = ticket;
    ticket.write(&bytes).await.unwrap();
    f.access_command(
        &owner,
        AccessCommand::RevokeGrant {
            context: f.current_scope(&owner).await,
            grant_id: editor_grant.id.clone(),
            grant_version: editor_grant.version,
        },
    )
    .await
    .unwrap();
    let outcome = f
        .service
        .document_receive_finish(*ticket, files)
        .await
        .unwrap();
    assert_eq!(outcome.settled, Settled::Rejected(Rejection::AccessRevoked));
    // Sem direito, nem a lista nem endereços ficam disponíveis.
    assert!(f.docs(&editor, None, None).await.state.documents.is_empty());
    refused_doc(
        f.link(&editor, files, &current.versions[0].id, false).await,
        "document_unavailable",
    );

    // Transferência interrompida: nada guardado e o mesmo envio aceita nova tentativa.
    let summary = f
        .docs(&owner, None, Some(&document.id))
        .await
        .state
        .detail
        .unwrap()
        .summary;
    let bytes = samples::pdf("Interrompido");
    let upload = f
        .start(
            &owner,
            files,
            &Send {
                document: Some((&document.id, summary.version)),
                bytes: bytes.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    refused_doc(
        f.service
            .document_receive_begin(&owner.token, &upload, Some(3), Some(files))
            .await,
        "invalid_input",
    );
    match f
        .service
        .document_receive_begin(&owner.token, &upload, Some(bytes.len() as u64), Some(files))
        .await
        .unwrap()
    {
        ReceiveStart::Fresh(mut ticket) => {
            ticket.write(&bytes[..10]).await.unwrap();
            let error = f.service.document_receive_abort(*ticket).await;
            assert_eq!(error.code(), "document_interrupted");
        }
        ReceiveStart::Settled(_) => panic!("envio aberto"),
    }
    assert_eq!(storage.files_in("tmp"), 0);
    let outcome = f.transfer(&owner, files, &upload, &bytes).await.unwrap();
    assert_eq!(
        outcome.settled,
        Settled::Accepted {
            number: 4,
            copied: true
        }
    );
    // Repetição da mesma transferência após a conclusão devolve a situação, sem efeito.
    let repeat = || async {
        match f
            .service
            .document_receive_begin(&owner.token, &upload, Some(bytes.len() as u64), Some(files))
            .await
            .unwrap()
        {
            ReceiveStart::Settled(settled) => settled,
            ReceiveStart::Fresh(_) => panic!("envio concluído não reabre"),
        }
    };
    let mut settled = repeat().await;
    let length = bytes.len() as u64;
    assert!(settled.accepts_length(Some(length)));
    assert!(settled.write(&bytes));
    assert_eq!(settled.same_content().unwrap().upload.status, "accepted");
    // Revisão M2: tamanho declarado diferente é recusado antes de ler; corpo maior que
    // o registrado interrompe a leitura e não confere.
    let mut settled = repeat().await;
    assert!(!settled.accepts_length(Some(length + 1)));
    assert!(!settled.accepts_length(None));
    assert!(settled.write(&bytes));
    assert!(!settled.write(b"mais"));
    refused_doc(settled.same_content(), "upload_not_waiting");
    let mut settled = repeat().await;
    assert!(settled.write(&bytes[..10]));
    refused_doc(settled.same_content(), "upload_not_waiting");
    f.close().await;
}

// Revisão da issue 10: falha depois da promoção, transferências sobrepostas,
// quarentena sem dono, rodada do verificador e nova verificação no conflito.

fn upload_uuid(id: &str) -> Uuid {
    Uuid::parse_str(id).unwrap()
}

impl Fixture {
    /// Baixa a versão ativa de cada documento e devolve o hash de cada arquivo entregue.
    async fn active_hashes(&self, p: &Person, files: &DocumentFiles) -> Vec<String> {
        let mut hashes = Vec::new();
        for doc in self.docs(p, None, None).await.state.documents {
            let token = self
                .link(p, files, &doc.current_version_id, false)
                .await
                .unwrap();
            let file = self.download(p, files, &token).await.unwrap();
            hashes.push(sha_hex(&file.bytes));
        }
        hashes.sort();
        hashes
    }
    /// Envio de substituição que termina em conflito: outra versão entra antes.
    async fn conflicted(
        &self,
        p: &Person,
        files: &DocumentFiles,
        scope: &str,
        late_text: &str,
    ) -> (String, Vec<u8>) {
        let document = self.docs(p, None, None).await.state.documents[0].clone();
        let late_bytes = samples::pdf(late_text);
        let late = self
            .start(
                p,
                files,
                &Send {
                    document: Some((&document.id, document.version)),
                    bytes: late_bytes.clone(),
                    ..pdf_send(scope, "")
                },
            )
            .await
            .unwrap()
            .upload
            .unwrap()
            .upload_id;
        self.send(
            p,
            files,
            Send {
                document: Some((&document.id, document.version)),
                ..pdf_send(scope, &format!("Antes de {late_text}"))
            },
        )
        .await
        .unwrap();
        let outcome = self.transfer(p, files, &late, &late_bytes).await.unwrap();
        assert_eq!(outcome.settled, Settled::Conflict);
        (late, late_bytes)
    }
    async fn resolve(
        &self,
        p: &Person,
        files: &DocumentFiles,
        upload: &str,
    ) -> Result<DocumentsResponse, AuthError> {
        let state = self.docs(p, None, None).await;
        let version = state.state.documents[0].version;
        self.doc_command(
            p,
            files,
            DocumentCommand::ResolveConflict {
                context: dcontext(&state),
                upload_id: upload.into(),
                decision: ConflictDecision::Register,
                expected_version: version,
            },
            None,
        )
        .await
    }
}

/// I1 e M4: a rodada do verificador falha depois de promover o arquivo; o envio continua
/// em quarentena, os demais envios da rodada seguem, e a nova rodada aceita o arquivo.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_worker_failure_after_promotion_retries_without_false_refusal() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Promocao").await;
    let offline = storage.with(Scanner::Unavailable);
    let (first, _) = f
        .send(&owner, &offline, pdf_send(&aurora, "Primeiro"))
        .await
        .unwrap();
    let (second, _) = f
        .send(&owner, &offline, pdf_send(&aurora, "Segundo"))
        .await
        .unwrap();
    for (upload, seconds) in [(&first, 2), (&second, 1)] {
        sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-($2::integer * interval '1 second') WHERE id=$1::uuid")
            .bind(upload).bind(seconds).execute(&f.admin).await.unwrap();
    }
    faults::arm(upload_uuid(&first), "after_promote");
    let jobs = DocumentJobs::new(f.database.clone());
    let worker = DocumentWorker::new(jobs, storage.with(Scanner::Structural));
    let summary = worker
        .run_once(10)
        .await
        .expect("a falha de um envio não interrompe a rodada");
    assert_eq!((summary.accepted, summary.failed), (1, 1), "{summary:?}");
    // O envio que falhou segue em quarentena, com o arquivo; a nova rodada o aceita.
    let state = f.docs(&owner, None, None).await.state;
    let pending = state.uploads.iter().find(|u| u.id == first).unwrap();
    assert_eq!(pending.status, "quarantined");
    sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second',scan_lease=NULL,scan_until=NULL WHERE id=$1::uuid")
        .bind(&first).execute(&f.admin).await.unwrap();
    let summary = worker.run_once(10).await.unwrap();
    assert_eq!((summary.accepted, summary.rejected), (1, 0), "{summary:?}");
    assert_eq!(f.active_hashes(&owner, &storage.files).await, {
        let mut expected = vec![
            sha_hex(&served(&samples::pdf("Primeiro"))),
            sha_hex(&served(&samples::pdf("Segundo"))),
        ];
        expected.sort();
        expected
    });
    assert_eq!(storage.files_in("quarantine"), 0);
    f.close().await;
}

/// I1 e M3: falha depois da promoção ao resolver conflito e ao transferir; falha antes
/// da promoção na transferência. Nada fica preso nem na quarentena.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_failure_in_conflict_resolution_and_transfer_recovers() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Retomada").await;
    f.send(&owner, files, pdf_send(&aurora, "Base"))
        .await
        .unwrap();
    let (late, late_bytes) = f.conflicted(&owner, files, &aurora, "Tardio").await;
    faults::arm(upload_uuid(&late), "after_promote");
    refused_doc(f.resolve(&owner, files, &late).await, "unavailable");
    let registered = f.resolve(&owner, files, &late).await.unwrap();
    assert!(
        registered.message.contains("versão 3"),
        "{}",
        registered.message
    );
    assert_eq!(
        f.active_hashes(&owner, files).await,
        vec![sha_hex(&served(&late_bytes))]
    );

    // Transferência: falha depois da promoção e falha antes dela.
    for (number, point) in [(4, "after_promote"), (5, "settle")] {
        let document = f.docs(&owner, None, None).await.state.documents[0].clone();
        let bytes = samples::pdf(&format!("Versao {number}"));
        let upload = f
            .start(
                &owner,
                files,
                &Send {
                    document: Some((&document.id, document.version)),
                    bytes: bytes.clone(),
                    ..pdf_send(&aurora, "")
                },
            )
            .await
            .unwrap()
            .upload
            .unwrap()
            .upload_id;
        faults::arm(upload_uuid(&upload), point);
        refused_doc(
            f.transfer(&owner, files, &upload, &bytes).await,
            "unavailable",
        );
        assert_eq!(
            storage.files_in("quarantine"),
            0,
            "{point}: quarentena limpa"
        );
        assert_eq!(storage.files_in("tmp"), 0, "{point}: nada temporário");
        // O mesmo envio aceita nova transferência imediatamente.
        let outcome = f.transfer(&owner, files, &upload, &bytes).await.unwrap();
        assert_eq!(
            outcome.settled,
            Settled::Accepted {
                number,
                copied: true
            },
            "{point}"
        );
        assert_eq!(
            f.active_hashes(&owner, files).await,
            vec![sha_hex(&served(&bytes))]
        );
    }
    f.close().await;
}

/// I2: transferência antiga, com reserva vencida, termina enquanto a nova promove o
/// arquivo. A versão guarda exatamente os bytes verificados da transferência vencedora.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_overlapping_transfers_never_swap_bytes() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Sobreposta").await;
    let bytes_a = samples::pdf("Transferencia AAAA");
    let bytes_b = samples::pdf("Transferencia BBBB");
    assert_eq!(bytes_a.len(), bytes_b.len());
    let upload = f
        .start(
            &owner,
            files,
            &Send {
                bytes: bytes_b.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let begin = || async {
        match f
            .service
            .document_receive_begin(
                &owner.token,
                &upload,
                Some(bytes_b.len() as u64),
                Some(files),
            )
            .await
            .unwrap()
        {
            ReceiveStart::Fresh(ticket) => ticket,
            ReceiveStart::Settled(_) => panic!("envio deveria aguardar arquivo"),
        }
    };
    let mut a = begin().await;
    a.write(&bytes_a).await.unwrap();
    // A reserva da transferência A vence; B começa e recebe o arquivo completo.
    sqlx::query("UPDATE canteiro.document_uploads SET receive_until=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
        .bind(&upload).execute(&f.admin).await.unwrap();
    let mut b = begin().await;
    b.write(&bytes_b).await.unwrap();
    let (reached, proceed) = faults::pause(upload_uuid(&upload));
    let finish_b = f.service.document_receive_finish(*b, files);
    let finish_a = async {
        // A termina enquanto B está parada antes de promover.
        reached.notified().await;
        let (result, ()) = tokio::join!(f.service.document_receive_finish(*a, files), async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            proceed.notify_one();
        });
        result
    };
    let (b_result, a_result) = tokio::join!(finish_b, finish_a);
    assert_eq!(
        b_result.unwrap().settled,
        Settled::Accepted {
            number: 1,
            copied: true
        }
    );
    refused_doc(a_result, "upload_not_waiting");
    assert_eq!(
        f.active_hashes(&owner, files).await,
        vec![sha_hex(&served(&bytes_b))]
    );
    assert_eq!(storage.files_in("quarantine"), 0);
    assert_eq!(storage.files_in("tmp"), 0);
    // Um envio novo com o conteúdo B reaproveita o objeto íntegro.
    let (_, outcome) = f
        .send(
            &owner,
            files,
            Send {
                bytes: bytes_b.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap();
    assert_eq!(
        outcome.settled,
        Settled::Accepted {
            number: 1,
            copied: true
        }
    );
    f.close().await;
}

/// M5: registrar um envio em conflito passa de novo pelo verificador configurado.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_conflict_resolution_rechecks_with_the_configured_scanner() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Reverifica").await;
    f.send(&owner, files, pdf_send(&aurora, "Base"))
        .await
        .unwrap();
    let (late, _) = f.conflicted(&owner, files, &aurora, "Tardio").await;
    let offline = storage.with(Scanner::Unavailable);
    refused_doc(
        f.resolve(&owner, &offline, &late).await,
        "document_scan_unavailable",
    );
    let state = f.docs(&owner, None, None).await.state;
    assert!(state.uploads.iter().any(|u| u.id == late && u.conflict));
    assert_eq!(state.documents[0].current_number, 2);
    let registered = f.resolve(&owner, files, &late).await.unwrap();
    assert!(
        registered.message.contains("versão 3"),
        "{}",
        registered.message
    );
    f.close().await;
}

/// Revisão 3 (decisão 0007): PDFs de geradores comuns com `/Length` indireto, fluxo de
/// objetos e tabela em fluxo são aceitos; construções hostis são recusadas ou viram
/// cópia sem conteúdo ativo. O arquivo baixado é sempre a cópia; o original fica
/// guardado sem rota de entrega.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_round3_pdfs_are_served_only_as_safe_copies() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (company, aurora, _) = f.document_company(&owner, "Construtora Copia").await;
    let cases = [
        (
            "mac.pdf",
            samples::pdf_generator_style(samples::Generator::Quartz, "Memorial Mac"),
        ),
        (
            "writer.pdf",
            samples::pdf_generator_style(samples::Generator::LibreOffice, "Memorial Writer"),
        ),
        (
            "cairo.pdf",
            samples::pdf_generator_style(samples::Generator::Cairo, "Memorial cairo"),
        ),
        (
            "startxref.pdf",
            samples::pdf_reconstruction(samples::Hidden::FalseStartxref),
        ),
        ("javascript.pdf", samples::pdf_compressed_javascript()),
    ];
    for (name, bytes) in cases {
        let (_, outcome) = f
            .send(
                &owner,
                files,
                Send {
                    name,
                    bytes: bytes.clone(),
                    ..pdf_send(&aurora, "")
                },
            )
            .await
            .unwrap();
        assert_eq!(
            outcome.settled,
            Settled::Accepted {
                number: 1,
                copied: true
            },
            "{name}"
        );
        assert!(outcome.receipt.message.contains("cópia segura"), "{name}");
        assert!(
            outcome.receipt.message.contains("Assinaturas digitais"),
            "{name}"
        );
    }
    let state = f.docs(&owner, Some(&aurora), None).await.state;
    assert_eq!(state.documents.len(), 5);
    for doc in state.documents {
        let detail = f
            .docs(&owner, None, Some(&doc.id))
            .await
            .state
            .detail
            .unwrap();
        let version = &detail.versions[0];
        let token = f.link(&owner, files, &version.id, false).await.unwrap();
        let file = f.download(&owner, files, &token).await.unwrap();
        assert_eq!(
            Some(sha_hex(&file.bytes)),
            version.served_sha256,
            "hash da cópia"
        );
        assert_ne!(
            sha_hex(&file.bytes),
            version.sha256,
            "o original nunca é entregue"
        );
        assert!(file.bytes.starts_with(b"%PDF-1.7\n1 0 obj\n"));
        for word in [
            &b"JavaScript"[..],
            b"OpenAction",
            b"/JS",
            b"/AA",
            b"ObjStm",
            b"/Info",
        ] {
            assert!(!file.bytes.windows(word.len()).any(|w| w == word));
        }
        // O original está guardado, conferível pelo hash, sem endereço de entrega.
        let original = format!("objects/{}/{}", company, version.sha256);
        let stored = std::fs::read(files.store.object_file(&original).unwrap()).unwrap();
        assert_eq!(sha_hex(&stored), version.sha256);
    }
    let audited: Vec<String> = sqlx::query_scalar(
        "SELECT after::text FROM canteiro.audit_events WHERE action='document_version_accepted' ORDER BY sequence",
    )
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(audited.len(), 5);
    for after in audited {
        let after: serde_json::Value = serde_json::from_str(&after).unwrap();
        assert!(
            after
                .get("hash_copia_segura")
                .is_some_and(|h| h.is_string()),
            "{after}"
        );
    }
    f.close().await;
}

/// Transações abertas do usuário de execução da base isolada deste teste.
async fn open_transactions(f: &Fixture) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE usename=$1 AND datname=current_database() AND xact_start IS NOT NULL",
    )
    .bind(&f.runtime)
    .fetch_one(&f.admin)
    .await
    .unwrap()
}

/// Revisão 010-fix3 (I1): a inspeção roda sem transação aberta e sem conexão emprestada.
/// Com uma única conexão no conjunto, outra pessoa consegue usar o sistema enquanto a
/// inspeção está parada, na conclusão do envio e no serviço de tarefas.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review4_no_connection_is_held_while_inspecting() {
    let f = Fixture::new(1).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Sem Espera").await;
    let bytes = samples::pdf("Sem conexao presa");
    let upload = f
        .start(&owner, files, &pdf_send(&aurora, "Sem conexao presa"))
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
    let during = |reached: std::sync::Arc<tokio::sync::Notify>,
                  proceed: std::sync::Arc<tokio::sync::Notify>| {
        let (f, owner) = (&f, &owner);
        async move {
            reached.notified().await;
            let open = open_transactions(f).await;
            let read = matches!(
                tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    f.service.documents_context(&owner.token, None, None, None),
                )
                .await,
                Ok(Ok(_))
            );
            proceed.notify_one();
            (open, read)
        }
    };
    let (reached, proceed) = faults::hold_inspection();
    let (finished, (open, read)) = tokio::join!(
        f.service.document_receive_finish(*ticket, files),
        during(reached, proceed)
    );
    println!("conclusão do envio: transações abertas durante a inspeção {open}, leitura {read}");
    assert_eq!((open, read), (0, true));
    assert_eq!(
        finished.unwrap().settled,
        Settled::Accepted {
            number: 1,
            copied: true
        }
    );

    // Serviço de tarefas: envio em quarentena inspecionado de novo.
    let offline = storage.with(Scanner::Unavailable);
    let (queued, _) = f
        .send(&owner, &offline, pdf_send(&aurora, "Na fila"))
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
        .bind(&queued).execute(&f.admin).await.unwrap();
    let worker = DocumentWorker::new(
        DocumentJobs::new(f.database.clone()),
        storage.with(Scanner::Structural),
    );
    let (reached, proceed) = faults::hold_inspection();
    let (summary, (open, read)) = tokio::join!(worker.run_once(10), during(reached, proceed));
    println!("serviço de tarefas: transações abertas durante a inspeção {open}, leitura {read}");
    assert_eq!((open, read), (0, true));
    assert_eq!(summary.unwrap().accepted, 1);
    f.close().await;
}

/// Revisões 010-fix3 (m6) e 010-fix4 (I3): só a inspeção que não termina no prazo conta
/// contra o arquivo, e o envio é recusado na terceira. Falha do servidor (leitor isolado
/// que cai, ausente ou de outra versão) deixa o envio em quarentena sem contar tentativa,
/// com o motivo certo na auditoria, e o envio é aceito quando o leitor volta.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review4_failed_inspection_is_retried_then_refused() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let broken = DocumentFiles {
        pdf: crate::pdf_sandbox::Sandbox::new("/bin/false").unwrap(),
        ..storage.files.clone()
    };
    // Leitor que nunca responde: só comandos internos do interpretador, porque o filho
    // não pode criar processos.
    let dir = std::env::temp_dir().join(format!("canteiro-lento-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let slow_program = dir.join("lento");
    std::fs::write(&slow_program, "#!/bin/bash\nwhile :; do :; done\n").unwrap();
    std::fs::set_permissions(&slow_program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let slow = DocumentFiles {
        pdf: crate::pdf_sandbox::Sandbox::new(&slow_program)
            .unwrap()
            .with_limits(canteiro_pdf::sandbox::Limits {
                wall: std::time::Duration::from_millis(500),
                ..Default::default()
            }),
        ..storage.files.clone()
    };
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Tentativas").await;
    let attempts = |upload: &str| {
        let upload = upload.to_owned();
        let admin = f.admin.clone();
        async move {
            sqlx::query_as::<_, (String, i32, i32)>("SELECT status, inspection_attempts, scan_attempts FROM canteiro.document_uploads WHERE id=$1::uuid")
                .bind(upload).fetch_one(&admin).await.unwrap()
        }
    };
    let due = |upload: &str| {
        let upload = upload.to_owned();
        let admin = f.admin.clone();
        async move {
            sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
                .bind(upload).execute(&admin).await.unwrap();
        }
    };
    let reasons = |upload: &str| {
        let upload = upload.to_owned();
        let admin = f.admin.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "SELECT after->>'motivo' FROM canteiro.audit_events WHERE action='document_quarantined' AND entity_id=$1::uuid ORDER BY sequence",
            )
            .bind(upload)
            .fetch_all(&admin)
            .await
            .unwrap()
        }
    };
    let jobs = DocumentJobs::new(f.database.clone());
    let broken_worker = DocumentWorker::new(jobs.clone(), broken.clone());
    let slow_worker = DocumentWorker::new(jobs.clone(), slow.clone());
    let worker = DocumentWorker::new(jobs, storage.files.clone());

    // Falha do servidor repetida: não conta contra o arquivo; aceito quando o leitor volta.
    // Desde a rodada 6 a auditoria registra só a primeira volta (e a suspensão, no teste
    // `r6_server_failures_are_limited_then_held_and_resumed`).
    let (recovers, outcome) = f
        .send(&owner, &broken, pdf_send(&aurora, "Recupera"))
        .await
        .unwrap();
    assert_eq!(outcome.settled, Settled::Quarantined);
    assert_eq!(outcome.receipt.upload.status, "quarantined");
    assert_eq!(attempts(&recovers).await, ("quarantined".into(), 0, 0));
    for _ in 0..2 {
        due(&recovers).await;
        assert_eq!(broken_worker.run_once(10).await.unwrap().quarantined, 1);
    }
    assert_eq!(attempts(&recovers).await, ("quarantined".into(), 0, 0));
    assert_eq!(
        reasons(&recovers).await,
        vec!["leitor isolado de PDF terminou de forma anormal"]
    );
    due(&recovers).await;
    assert_eq!(worker.run_once(10).await.unwrap().accepted, 1);

    // Prazo vencido repetido: conta, e a recusa vem só na terceira tentativa.
    let (fails, outcome) = f
        .send(&owner, &slow, pdf_send(&aurora, "Falha sempre"))
        .await
        .unwrap();
    assert_eq!(outcome.settled, Settled::Quarantined);
    assert_eq!(attempts(&fails).await, ("quarantined".into(), 1, 0));
    due(&fails).await;
    assert_eq!(slow_worker.run_once(10).await.unwrap().quarantined, 1);
    assert_eq!(attempts(&fails).await, ("quarantined".into(), 2, 0));
    due(&fails).await;
    assert_eq!(slow_worker.run_once(10).await.unwrap().rejected, 1);
    let (status, tries, _) = attempts(&fails).await;
    assert_eq!((status.as_str(), tries), ("rejected", 2));
    let rejection: String =
        sqlx::query_scalar("SELECT rejection FROM canteiro.document_uploads WHERE id=$1::uuid")
            .bind(&fails)
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(rejection, "uninspectable");
    assert_eq!(
        reasons(&fails).await,
        vec!["inspeção não terminou no prazo"; 2]
    );
    let notices: Vec<String> = sqlx::query_scalar(
        "SELECT payload->>'topic' FROM canteiro.outbox WHERE payload->>'topic' LIKE 'document_%' ORDER BY 1",
    )
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(notices, vec!["document_pdf_accepted", "document_rejected"]);
    // Imagens não passam pelo leitor isolado e são aceitas com o leitor quebrado.
    let (_, outcome) = f
        .send(
            &owner,
            &broken,
            Send {
                name: "foto.png",
                bytes: samples::png(8, 8),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        outcome.settled,
        Settled::Accepted { copied: false, .. }
    ));
    std::fs::remove_dir_all(&dir).unwrap();
    f.close().await;
}

/// Revisão 010-fix3 (I4): marcações de revisão e assinaturas do original que a cópia não
/// tem são contadas e avisadas para este arquivo, e ficam no histórico.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review4_markups_removed_from_this_file_are_announced() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Pranchas").await;
    let mut objects = samples::page_objects_for_tests();
    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R 7 0 R 8 0 R] >>".to_vec();
    objects.push(
        b"<< /Type /Annot /Subtype /Square /Rect [10 10 50 50] /Contents (nuvem de revisao) >>"
            .to_vec(),
    );
    objects
        .push(b"<< /Type /Annot /Subtype /Stamp /Rect [60 60 90 90] /Name /Approved >>".to_vec());
    objects.push(b"<< /Type /Annot /Subtype /Link /Rect [0 0 1 1] >>".to_vec());
    objects.push(b"<< /Type /Sig /Filter /Adobe.PPKLite /Contents <00> >>".to_vec());
    let (_, outcome) = f
        .send(
            &owner,
            files,
            Send {
                bytes: samples::pdf_from(&objects, ""),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap();
    let message = outcome.receipt.message;
    println!("{message}");
    assert!(message.contains("2 marcações de revisão"), "{message}");
    assert!(
        message.contains("1 assinatura digital embutida"),
        "{message}"
    );
    let (markups, signatures): (String, String) = sqlx::query_as(
        "SELECT after->>'marcacoes_retiradas', after->>'assinaturas_retiradas' FROM canteiro.audit_events WHERE action='document_version_accepted'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!((markups.as_str(), signatures.as_str()), ("2", "1"));
    // Arquivo sem marcações: nenhum aviso específico.
    let (_, outcome) = f
        .send(&owner, files, pdf_send(&aurora, "Limpo"))
        .await
        .unwrap();
    assert!(!outcome.receipt.message.contains("Este PDF tinha"));
    f.close().await;
}

/// Versão em PDF gravada antes da migração 0012, sem cópia segura: o estado das linhas
/// anteriores é reproduzido retirando a cópia de uma versão (com a restrição suspensa e
/// recolocada como `NOT VALID`, exatamente como a 0012 a deixa), numa única transação.
pub(crate) const LEGACY_PDF_SQL: &str = "ALTER TABLE canteiro.document_versions NO FORCE ROW LEVEL SECURITY; \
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
async fn review4_legacy_pdf_without_copy_is_never_delivered() {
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

/// Fecha o arquivo e devolve o recebimento pronto para concluir.
async fn written_ticket(
    f: &Fixture,
    p: &Person,
    files: &DocumentFiles,
    upload: &str,
    bytes: &[u8],
) -> Box<crate::auth::organizations::documents::ReceiveTicket> {
    let ReceiveStart::Fresh(mut ticket) = f
        .service
        .document_receive_begin(&p.token, upload, Some(bytes.len() as u64), Some(files))
        .await
        .unwrap()
    else {
        panic!("envio deveria aguardar arquivo");
    };
    ticket.write(bytes).await.unwrap();
    ticket
}

/// Rodada 5 (revisão 010-fix4, I1): uma inspeção de PDF por empresa de cada vez, em
/// qualquer processo; outra empresa não espera. A vaga vencida (processo que caiu) não
/// prende a empresa.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r5_one_inspection_per_company_and_other_companies_proceed() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let a = f.person("dono-a", true).await;
    let b = f.person("dono-b", true).await;
    let (alfa, aurora_a, _) = f.document_company(&a, "Construtora Alfa").await;
    let (_, aurora_b, _) = f.document_company(&b, "Construtora Beta").await;
    let bytes = samples::pdf("Primeiro da Alfa");
    let upload = f
        .start(&a, files, &pdf_send(&aurora_a, "Primeiro da Alfa"))
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ticket = written_ticket(&f, &a, files, &upload, &bytes).await;
    let (reached, proceed) = faults::hold_inspection();
    let others = async {
        reached.notified().await;
        let started = std::time::Instant::now();
        let second = f
            .send(&a, files, pdf_send(&aurora_a, "Segundo da Alfa"))
            .await
            .unwrap();
        let waited = started.elapsed();
        let other = f
            .send(&b, files, pdf_send(&aurora_b, "Primeiro da Beta"))
            .await
            .unwrap()
            .1
            .settled;
        proceed.notify_one();
        (second, waited, other)
    };
    let (held, ((second, second_outcome), waited, other)) =
        tokio::join!(f.service.document_receive_finish(*ticket, files), others);
    println!(
        "durante a inspeção do primeiro da Alfa: segundo da Alfa {:?} depois de {waited:?}, primeiro da Beta {other:?}",
        second_outcome.settled
    );
    assert!(matches!(held.unwrap().settled, Settled::Accepted { .. }));
    assert!(matches!(other, Settled::Accepted { .. }));
    assert_eq!(second_outcome.settled, Settled::Quarantined);
    assert!(waited >= std::time::Duration::from_secs(INSPECTION_QUEUE_SECONDS));
    let reason: String = sqlx::query_scalar(
        "SELECT after->>'motivo' FROM canteiro.audit_events WHERE action='document_quarantined' AND entity_id=$1::uuid",
    )
    .bind(&second)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    // O segundo envio da Alfa é da mesma pessoa: desde a rodada 7 (revisão 010-fix6, m5)
    // a espera pela vaga dela é a fila da pessoa, não "servidor ocupado". A vaga da
    // empresa com outra pessoa (`CompanyBusy`) é conferida no teste de persistência
    // `inspection_slots_are_one_per_company_and_person_and_expire`.
    assert_eq!(
        reason,
        "inspeção na fila: outro PDF da mesma pessoa está sendo inspecionado"
    );
    let tries: i32 = sqlx::query_scalar(
        "SELECT inspection_attempts FROM canteiro.document_uploads WHERE id=$1::uuid",
    )
    .bind(&second)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(tries, 0, "vaga ocupada não conta contra o arquivo");
    // A vaga foi devolvida: nenhuma fica presa depois da inspeção.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let held_slots: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.document_inspection_slots")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(held_slots, 0);
    let held_people: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.document_inspection_person_slots")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(held_people, 0);

    // Vaga de um processo que caiu: presa por outro identificador, só até vencer.
    let tenant: Uuid = Uuid::parse_str(&alfa).unwrap();
    sqlx::query("INSERT INTO canteiro.document_inspection_slots VALUES ($1, $2, clock_timestamp() + interval '1 hour')")
        .bind(tenant).bind(Uuid::new_v4()).execute(&f.admin).await.unwrap();
    let (blocked_id, blocked) = f
        .send(&a, files, pdf_send(&aurora_a, "Terceiro da Alfa"))
        .await
        .unwrap();
    assert_eq!(blocked.settled, Settled::Quarantined);
    // Revisão 010-fix7 (m4): a espera pela vaga da empresa grava uma linha na chegada e
    // nenhuma a cada adiamento do serviço de tarefas.
    let waits = || {
        let (admin, id) = (f.admin.clone(), blocked_id.clone());
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM canteiro.audit_events WHERE action='document_quarantined' AND entity_id=$1::uuid")
                .bind(id).fetch_one(&admin).await.unwrap()
        }
    };
    assert_eq!(waits().await, 1);
    let worker = DocumentWorker::new(DocumentJobs::new(f.database.clone()), files.clone());
    for _ in 0..2 {
        sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
            .bind(&blocked_id).execute(&f.admin).await.unwrap();
        worker.run_once(10).await.unwrap();
    }
    assert_eq!(waits().await, 1, "uma linha por espera, não por adiamento");
    let still: (String, i32) = sqlx::query_as(
        "SELECT status, inspection_attempts FROM canteiro.document_uploads WHERE id=$1::uuid",
    )
    .bind(&blocked_id)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(still, ("quarantined".into(), 0));
    sqlx::query("UPDATE canteiro.document_inspection_slots SET held_until=clock_timestamp()-interval '1 second' WHERE tenant_id=$1")
        .bind(tenant).execute(&f.admin).await.unwrap();
    let (_, freed) = f
        .send(&a, files, pdf_send(&aurora_a, "Quarto da Alfa"))
        .await
        .unwrap();
    assert!(matches!(freed.settled, Settled::Accepted { .. }));

    // Fila do serviço de tarefas justa entre empresas: a primeira de cada empresa vem antes.
    sqlx::query("UPDATE canteiro.document_uploads SET status='quarantined', scan_available_at=clock_timestamp()-interval '1 minute' WHERE status='quarantined'")
        .execute(&f.admin).await.unwrap();
    for n in 0..3 {
        f.send(
            &a,
            &storage.with(Scanner::Unavailable),
            pdf_send(&aurora_a, &format!("Fila Alfa {n}")),
        )
        .await
        .unwrap();
    }
    f.send(
        &b,
        &storage.with(Scanner::Unavailable),
        pdf_send(&aurora_b, "Fila Beta"),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE status='quarantined'")
        .execute(&f.admin).await.unwrap();
    let order: Vec<Uuid> =
        sqlx::query_scalar("SELECT tenant_id FROM canteiro.document_scans_ready(2)")
            .fetch_all(&f.admin)
            .await
            .unwrap();
    assert_eq!(order.len(), 2);
    assert_ne!(order[0], order[1], "fila tomada por uma empresa");
    f.close().await;
}

/// Rodada 5 (revisão 010-fix4, I1): cota de envios de PDF por pessoa e por empresa,
/// conferida no servidor ao abrir o envio. Imagens não entram na cota de PDF.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r5_pdf_upload_quota_per_person_and_company() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let a = f.person("dono-a", true).await;
    let (company, aurora, _) = f.document_company(&a, "Construtora Cota").await;
    let tenant = Uuid::parse_str(&company).unwrap();
    // Envios antigos da mesma pessoa, já concluídos, simulados diretamente.
    let fill = |count: i64, author: Option<Uuid>| {
        let admin = f.admin.clone();
        let scope = Uuid::parse_str(&aurora).unwrap();
        async move {
            let owner: Uuid = match author {
                Some(id) => id,
                None => sqlx::query_scalar(
                    "SELECT created_by FROM canteiro.document_uploads WHERE tenant_id=$1 LIMIT 1",
                )
                .bind(tenant)
                .fetch_one(&admin)
                .await
                .unwrap(),
            };
            sqlx::query("INSERT INTO canteiro.document_uploads (tenant_id, id, scope_id, title, category, description, created_by, original_name, declared_size, status, expires_at, rejection, finished_at) SELECT $1, gen_random_uuid(), $2, 'Envio antigo', 'memorial', 'Envio fictício anterior', $3, 'antigo.pdf', 100, 'rejected', clock_timestamp() + interval '1 hour', 'uninspectable', clock_timestamp() FROM generate_series(1, $4::bigint)")
                .bind(tenant).bind(scope).bind(owner).bind(count).execute(&admin).await.unwrap();
        }
    };
    f.send(&a, files, pdf_send(&aurora, "Primeiro"))
        .await
        .unwrap();
    fill(PDF_UPLOADS_PER_PERSON_HOUR - 2, None).await;
    // Mesma chave de operação repetida não conta duas vezes.
    let key = Uuid::new_v4();
    let keyed = |text: &str| Send {
        key: Some(key),
        ..pdf_send(&aurora, text)
    };
    f.start(&a, files, &keyed("Ultimo")).await.unwrap();
    assert!(f.start(&a, files, &keyed("Ultimo")).await.unwrap().replayed);
    let refused = f
        .start(&a, files, &pdf_send(&aurora, "Excedente"))
        .await
        .unwrap_err();
    println!(
        "cota por pessoa: {} / {}",
        refused.code(),
        refused.message()
    );
    assert_eq!(refused.code(), "document_pdf_quota");
    assert!(refused.message().contains("limite por pessoa"));
    assert!(!refused.message().contains('\u{2014}') && !refused.message().contains('\u{2013}'));
    // Imagem não entra na cota de PDF.
    f.start(
        &a,
        files,
        &Send {
            name: "foto.png",
            bytes: samples::png(4, 4),
            ..pdf_send(&aurora, "")
        },
    )
    .await
    .unwrap();
    // Cota da empresa: outra pessoa, já com a empresa no limite.
    let c = f.person("colega", false).await;
    f.join_access_company(&a, &c, &company).await;
    f.give_access(&a, &c, &aurora, Role::Inspector, "0", false)
        .await;
    let author: Uuid = sqlx::query_scalar(
        "SELECT created_by FROM canteiro.document_uploads WHERE tenant_id=$1 LIMIT 1",
    )
    .bind(tenant)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    fill(
        PDF_UPLOADS_PER_COMPANY_HOUR - PDF_UPLOADS_PER_PERSON_HOUR,
        Some(author),
    )
    .await;
    let refused = f
        .start(&c, files, &pdf_send(&aurora, "Da colega"))
        .await
        .unwrap_err();
    println!(
        "cota da empresa: {} / {}",
        refused.code(),
        refused.message()
    );
    assert_eq!(refused.code(), "document_pdf_quota");
    assert!(refused.message().contains("limite da empresa"));
    // Outra empresa não é afetada.
    let b = f.person("dono-b", true).await;
    let (_, aurora_b, _) = f.document_company(&b, "Construtora Livre").await;
    f.start(&b, files, &pdf_send(&aurora_b, "Livre"))
        .await
        .unwrap();
    f.close().await;
}

/// Rodada 5 (revisão 010-fix4, m6): o que muda durante a inspeção vence a inspeção.
/// Envio descartado, reserva vencida e retomada por outra transferência, e outra versão
/// registrada antes do fim: nenhum registra versão com dados antigos.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r5_changes_during_inspection_win() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Durante").await;
    f.send(&owner, files, pdf_send(&aurora, "Base"))
        .await
        .unwrap();

    // Descarte durante a inspeção do registro de um envio em conflito.
    let (late, _) = f.conflicted(&owner, files, &aurora, "Descartado").await;
    let (reached, proceed) = faults::hold_inspection();
    let abandon = async {
        reached.notified().await;
        let state = f.docs(&owner, None, None).await;
        let result = f
            .doc_command(
                &owner,
                files,
                DocumentCommand::ResolveConflict {
                    context: dcontext(&state),
                    upload_id: late.clone(),
                    decision: ConflictDecision::Abandon,
                    expected_version: state.state.documents[0].version,
                },
                None,
            )
            .await;
        proceed.notify_one();
        result
    };
    let (registered, abandoned) = tokio::join!(f.resolve(&owner, files, &late), abandon);
    println!(
        "descarte durante a inspeção: registro {:?}, descarte {:?}",
        registered.as_ref().err().map(|e| e.code()),
        abandoned.as_ref().map(|r| r.message.clone())
    );
    abandoned.unwrap();
    refused_doc(registered, "upload_not_waiting");
    let version = f.docs(&owner, None, None).await.state.documents[0].version;

    // Reserva vencida durante a inspeção e retomada por outra transferência.
    let bytes = samples::pdf("Reserva vencida");
    let document = f.docs(&owner, None, None).await.state.documents[0].clone();
    let upload = f
        .start(
            &owner,
            files,
            &Send {
                document: Some((&document.id, document.version)),
                bytes: bytes.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ticket = written_ticket(&f, &owner, files, &upload, &bytes).await;
    let (reached, proceed) = faults::hold_inspection();
    let retake = async {
        reached.notified().await;
        sqlx::query("UPDATE canteiro.document_uploads SET receive_until=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
            .bind(&upload).execute(&f.admin).await.unwrap();
        let again = written_ticket(&f, &owner, files, &upload, &bytes).await;
        proceed.notify_one();
        again
    };
    let (first, again) = tokio::join!(f.service.document_receive_finish(*ticket, files), retake);
    println!(
        "reserva vencida durante a inspeção: primeira transferência {:?}",
        first.as_ref().err().map(|e| e.code())
    );
    refused_doc(first.map(|_| ()), "upload_not_waiting");
    assert_eq!(
        f.docs(&owner, None, None).await.state.documents[0].version,
        version
    );
    let second = f
        .service
        .document_receive_finish(*again, files)
        .await
        .unwrap();
    assert!(matches!(second.settled, Settled::Accepted { .. }));

    // Outra versão registrada durante a inspeção: este envio vira conflito.
    let document = f.docs(&owner, None, None).await.state.documents[0].clone();
    let slow_bytes = samples::pdf("Mais lento");
    let slow = f
        .start(
            &owner,
            files,
            &Send {
                document: Some((&document.id, document.version)),
                bytes: slow_bytes.clone(),
                ..pdf_send(&aurora, "")
            },
        )
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ticket = written_ticket(&f, &owner, files, &slow, &slow_bytes).await;
    let (reached, proceed) = faults::hold_inspection();
    let quicker = async {
        reached.notified().await;
        // Imagem não usa a vaga de PDF da empresa, presa pela inspeção parada.
        let outcome = f
            .send(
                &owner,
                files,
                Send {
                    document: Some((&document.id, document.version)),
                    name: "foto.png",
                    bytes: samples::png(6, 6),
                    ..pdf_send(&aurora, "")
                },
            )
            .await
            .unwrap()
            .1
            .settled;
        proceed.notify_one();
        outcome
    };
    let (held, quick) = tokio::join!(f.service.document_receive_finish(*ticket, files), quicker);
    println!(
        "outra versão durante a inspeção: rápida {quick:?}, parada {:?}",
        held.as_ref().map(|o| o.settled)
    );
    assert!(matches!(quick, Settled::Accepted { .. }));
    assert_eq!(held.unwrap().settled, Settled::Conflict);
    f.close().await;
}

/// Rodada 5 (revisão 010-fix4, m7): no registro de um envio em conflito, versão antiga
/// falha antes de gastar inspeção, e prazo vencido conta tentativa; na terceira o envio
/// não pode mais ser registrado e a mensagem diz o que fazer.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r5_conflict_registration_counts_attempts_and_checks_version_first() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Conflito").await;
    f.send(&owner, files, pdf_send(&aurora, "Base"))
        .await
        .unwrap();
    let (late, _) = f.conflicted(&owner, files, &aurora, "Lento").await;
    let dir = std::env::temp_dir().join(format!("canteiro-lento-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = dir.join("lento");
    std::fs::write(&program, "#!/bin/bash\nwhile :; do :; done\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let slow = DocumentFiles {
        pdf: crate::pdf_sandbox::Sandbox::new(&program)
            .unwrap()
            .with_limits(canteiro_pdf::sandbox::Limits {
                wall: std::time::Duration::from_millis(500),
                ..Default::default()
            }),
        ..storage.files.clone()
    };
    let tries = || async {
        sqlx::query_scalar::<_, i32>(
            "SELECT inspection_attempts FROM canteiro.document_uploads WHERE id=$1::uuid",
        )
        .bind(&late)
        .fetch_one(&f.admin)
        .await
        .unwrap()
    };
    // Versão antiga: recusa sem inspeção.
    let state = f.docs(&owner, None, None).await;
    let stale = f
        .doc_command(
            &owner,
            &slow,
            DocumentCommand::ResolveConflict {
                context: dcontext(&state),
                upload_id: late.clone(),
                decision: ConflictDecision::Register,
                expected_version: state.state.documents[0].version - 1,
            },
            None,
        )
        .await;
    refused_doc(stale, "version_conflict");
    assert_eq!(tries().await, 0);
    for n in 1..=3 {
        let error = f.resolve(&owner, &slow, &late).await.unwrap_err();
        println!(
            "registro {n} com leitor lento: {} / {}",
            error.code(),
            error.message()
        );
        let expected = if n < 3 {
            "document_inspection_pending"
        } else {
            "document_inspection_exhausted"
        };
        assert_eq!(error.code(), expected);
        assert_eq!(tries().await, n);
    }
    // Mesmo com o leitor normal, o envio esgotado não é inspecionado de novo.
    let error = f.resolve(&owner, files, &late).await.unwrap_err();
    assert_eq!(tries().await, 3);
    println!("depois de 3 prazos: {} / {}", error.code(), error.message());
    assert_eq!(error.code(), "document_inspection_exhausted");
    assert!(error.message().contains("Descarte este envio"));
    std::fs::remove_dir_all(&dir).unwrap();
    f.close().await;
}

/// Leitor de teste executável pelo usuário de serviço do filho.
fn reader_script(name: &str, body: &str) -> (std::path::PathBuf, crate::pdf_sandbox::Sandbox) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("canteiro-{name}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = dir.join(name);
    std::fs::write(&program, format!("#!/bin/bash\n{body}\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let sandbox = crate::pdf_sandbox::Sandbox::new(&program).unwrap();
    (dir, sandbox)
}

/// Rodadas 6 e 7 (revisões 010-fix5, I1 e I2, e 010-fix6, I1 e m4): leitor encerrado
/// pelo sistema (SIGKILL sem pedido do servidor, como o limitador de memória do núcleo)
/// não conta contra o arquivo. A falha do servidor volta com espera crescente e limite:
/// depois de `SERVER_RETRIES` voltas o envio fica suspenso, continua em quarentena, sai
/// da inspeção, conta nos envios em andamento da pessoa e grava só duas linhas de
/// auditoria. Nem o serviço de tarefas iniciando de novo nem rodadas seguidas o
/// retomam: só o comando do operador, auditado com o motivo.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r6_server_failures_are_limited_then_held_and_resumed() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let (dir, killed) = reader_script("morto", "kill -KILL $$");
    let killed = DocumentFiles {
        pdf: killed,
        ..storage.files.clone()
    };
    let owner = f.person("dono", true).await;
    let (_, aurora, _) = f.document_company(&owner, "Construtora Suspensa").await;
    let row = |upload: &str| {
        let upload = upload.to_owned();
        let admin = f.admin.clone();
        async move {
            sqlx::query_as::<_, (String, i32, i32, bool, f64)>(
                "SELECT status, inspection_attempts, inspection_failures, inspection_held_at IS NOT NULL, CASE WHEN scan_available_at = 'infinity' THEN -1 ELSE COALESCE(extract(epoch FROM scan_available_at - clock_timestamp())::float8, -2) END FROM canteiro.document_uploads WHERE id=$1::uuid",
            )
            .bind(upload)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    let due = |upload: &str| {
        let upload = upload.to_owned();
        let admin = f.admin.clone();
        async move {
            sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid AND scan_available_at <> 'infinity'")
                .bind(upload).execute(&admin).await.unwrap();
        }
    };
    let audits = |upload: &str| {
        let upload = upload.to_owned();
        let admin = f.admin.clone();
        async move {
            sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT action, after->>'motivo' FROM canteiro.audit_events WHERE entity_id=$1::uuid AND action <> 'document_upload_started' ORDER BY sequence",
            )
            .bind(upload)
            .fetch_all(&admin)
            .await
            .unwrap()
        }
    };
    let jobs = DocumentJobs::new(f.database.clone());
    let killed_worker = DocumentWorker::new(jobs.clone(), killed.clone());
    let worker = DocumentWorker::new(jobs, storage.files.clone());
    let (upload, outcome) = f
        .send(&owner, &killed, pdf_send(&aurora, "Encerrado pelo sistema"))
        .await
        .unwrap();
    assert_eq!(outcome.settled, Settled::Quarantined);
    let (status, tries, failures, held, wait) = row(&upload).await;
    println!(
        "primeira falha: {status}, tentativas {tries}, falhas {failures}, nova inspeção em {wait:.0} s"
    );
    assert_eq!(
        (status.as_str(), tries, failures, held),
        ("quarantined", 0, 1, false)
    );
    assert!(wait > 290.0 && wait <= 300.0, "{wait}");
    // Voltas com espera crescente (15 e 45 minutos), sem contar contra o arquivo.
    for (n, expected) in [(2, 900.0), (3, 2700.0)] {
        due(&upload).await;
        assert_eq!(killed_worker.run_once(10).await.unwrap().quarantined, 1);
        let (status, tries, failures, held, wait) = row(&upload).await;
        println!(
            "volta {n}: {status}, tentativas {tries}, falhas {failures}, nova inspeção em {wait:.0} s"
        );
        assert_eq!((tries, failures, held), (0, n, false));
        assert!(wait > expected - 10.0 && wait <= expected, "{wait}");
    }
    // Passado o limite: suspenso, fora da fila, sem recusa.
    due(&upload).await;
    assert_eq!(killed_worker.run_once(10).await.unwrap().quarantined, 1);
    let (status, tries, failures, held, wait) = row(&upload).await;
    println!(
        "depois de {SERVER_RETRIES} voltas: {status}, tentativas {tries}, falhas {failures}, suspenso {held}"
    );
    assert_eq!(
        (status.as_str(), tries, failures, held),
        ("quarantined", 0, SERVER_RETRIES + 1, true)
    );
    // Fora da fila até o fim do prazo de 7 dias.
    let week = f64::from(HOLD_SECONDS);
    assert!(wait > week - 60.0 && wait <= week, "{wait}");
    assert_eq!(killed_worker.run_once(10).await.unwrap().quarantined, 0);
    let recorded = audits(&upload).await;
    println!("auditoria: {recorded:?}");
    let reason = canteiro_pdf::sandbox::Failure::Killed.reason().to_owned();
    assert_eq!(
        recorded,
        vec![
            ("document_quarantined".to_owned(), Some(reason.clone())),
            ("document_inspection_held".to_owned(), Some(reason)),
        ]
    );
    // A pessoa vê o motivo e o envio suspenso não ocupa vaga de envio em andamento.
    let state = f.docs(&owner, Some(&aurora), None).await.state;
    let view = state
        .uploads
        .iter()
        .find(|u| u.id == upload)
        .expect("envio listado");
    println!("{}", view.explanation);
    assert!(
        view.explanation
            .contains("leitor de PDF do servidor falhou repetidamente")
    );
    assert!(view.explanation.contains("conta no seu limite"));
    assert!(view.discardable);
    // Revisão 010-fix6 (I1): conta nos envios em andamento da pessoa.
    let tenant =
        Uuid::parse_str(&dcontext(&f.docs(&owner, None, None).await).organization_id).unwrap();
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.document_uploads WHERE tenant_id=$1 AND created_by=$2 AND status IN ('open','receiving','quarantined')")
        .bind(tenant).bind(owner.id).fetch_one(&f.admin).await.unwrap();
    assert_eq!(pending, 1);
    // Um serviço de tarefas novo com o leitor bom, em rodadas seguidas (como `--once`),
    // não retoma o suspenso.
    let fresh = DocumentWorker::new(DocumentJobs::new(f.database.clone()), storage.files.clone());
    for _ in 0..2 {
        assert_eq!(fresh.run_once(10).await.unwrap(), ScanSummary::default());
    }
    assert!(row(&upload).await.3, "continua suspenso");
    // Só o operador retoma, com a credencial de operação e o motivo na auditoria.
    assert_eq!(
        canteiro_persistence::documents::resume_held_inspections(
            &f.migrator,
            &canteiro_persistence::documents::ResumeRequest {
                operator: "Operação Fictícia",
                reason: "leitor de PDF reinstalado",
                company: Some(tenant),
                upload: None,
            }
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        canteiro_persistence::documents::resume_held_inspections(
            &f.migrator,
            &canteiro_persistence::documents::ResumeRequest {
                operator: "Operação Fictícia",
                reason: "leitor de PDF reinstalado",
                company: Some(tenant),
                upload: None,
            }
        )
        .await
        .unwrap(),
        0
    );
    assert_eq!(worker.run_once(10).await.unwrap().accepted, 1);
    let recorded = audits(&upload).await;
    assert_eq!(recorded.len(), 3, "{recorded:?}");
    assert_eq!(recorded[2].0, "document_inspection_resumed");
    // Revisão 010-fix7 (m3): a pessoa autora é avisada de que a inspeção recomeçou.
    let resumed_notice: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.outbox WHERE tenant_id=$1 AND payload->>'topic'='document_inspection_resumed' AND payload->>'recipient_id'=$2",
    )
    .bind(tenant)
    .bind(owner.id.to_string())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(resumed_notice, 1);
    assert_eq!(row(&upload).await.0, "accepted");
    std::fs::remove_dir_all(&dir).unwrap();
    f.close().await;
}

/// Rodada 7 (revisão 010-fix6, I1): a pessoa descarta o envio suspenso (com repetição
/// segura e sem alcance de outra empresa), e o suspenso sem retomada é encerrado no fim
/// do prazo como "não foi possível inspecionar", sem recusa por defeito, com aviso à
/// pessoa, auditoria e o arquivo apagado da quarentena.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r7_held_uploads_are_discarded_by_the_person_or_expire() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let (dir, killed) = reader_script("morto", "kill -KILL $$");
    let killed = DocumentFiles {
        pdf: killed,
        ..storage.files.clone()
    };
    let owner = f.person("dono", true).await;
    let stranger = f.person("estranho", true).await;
    let editor = f.person("editor", false).await;
    let (company, aurora, _) = f.document_company(&owner, "Construtora Suspensa").await;
    f.document_company(&stranger, "Construtora de Outra Pessoa")
        .await;
    f.join_access_company(&owner, &editor, &company).await;
    let editor_grant = f
        .give_access(&owner, &editor, &aurora, Role::Inspector, "0", false)
        .await;
    let jobs = DocumentJobs::new(f.database.clone());
    let killed_worker = DocumentWorker::new(jobs.clone(), killed.clone());
    let worker = DocumentWorker::new(jobs, storage.files.clone());
    let hold_by = |name: &'static str, author: &'static str| {
        let (f, killed, killed_worker, aurora) = (&f, &killed, &killed_worker, &aurora);
        let author = if author == "editor" { &editor } else { &owner };
        async move {
            let (upload, _) = f
                .send(author, killed, pdf_send(aurora, name))
                .await
                .unwrap();
            sqlx::query("UPDATE canteiro.document_uploads SET inspection_failures=$2, scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
                .bind(&upload).bind(SERVER_RETRIES).execute(&f.admin).await.unwrap();
            assert_eq!(killed_worker.run_once(10).await.unwrap().quarantined, 1);
            let held: bool = sqlx::query_scalar("SELECT inspection_held_at IS NOT NULL FROM canteiro.document_uploads WHERE id=$1::uuid")
                .bind(&upload).fetch_one(&f.admin).await.unwrap();
            assert!(held);
            upload
        }
    };
    let hold = |name: &'static str| hold_by(name, "dono");
    let discarded = hold("Suspenso descartado").await;
    let lapsed = hold("Suspenso vencido").await;
    let editors = hold_by("Suspenso de quem perdeu o acesso", "editor").await;
    assert_eq!(storage.files_in("quarantine"), 3);
    let discard = |upload: &str, state: &DocumentsResponse| DocumentCommand::DiscardUpload {
        context: dcontext(state),
        upload_id: upload.to_owned(),
    };
    // Outra pessoa, de outra empresa, não alcança o envio.
    let theirs = f.docs(&stranger, None, None).await;
    refused_doc(
        f.doc_command(
            &stranger,
            &storage.files,
            discard(&discarded, &theirs),
            None,
        )
        .await,
        "document_unavailable",
    );
    // Envio que não está suspenso não é descartado por este comando: nem o aceito nem o
    // que está em quarentena aguardando nova inspeção.
    let (accepted, _) = f
        .send(&owner, &storage.files, pdf_send(&aurora, "Aceito"))
        .await
        .unwrap();
    let (waiting, _) = f
        .send(
            &owner,
            &killed,
            pdf_send(&aurora, "Em quarentena sem suspensão"),
        )
        .await
        .unwrap();
    let state = f.docs(&owner, Some(&aurora), None).await;
    for upload in [&accepted, &waiting] {
        refused_doc(
            f.doc_command(&owner, &storage.files, discard(upload, &state), None)
                .await,
            "upload_not_waiting",
        );
    }
    let key = Uuid::new_v4();
    let done = f
        .doc_command(
            &owner,
            &storage.files,
            discard(&discarded, &state),
            Some(key),
        )
        .await
        .unwrap();
    println!("descarte: {}", done.message);
    assert!(done.message.contains("Envio descartado"));
    let again = f
        .doc_command(
            &owner,
            &storage.files,
            discard(&discarded, &state),
            Some(key),
        )
        .await
        .unwrap();
    assert_eq!(again.message, done.message, "repetição segura");
    let status = |upload: &str| {
        let (upload, admin) = (upload.to_owned(), f.admin.clone());
        async move {
            sqlx::query_as::<_, (String, bool, bool)>("SELECT status, inspection_held_at IS NOT NULL, rejection IS NOT NULL FROM canteiro.document_uploads WHERE id=$1::uuid")
                .bind(upload).fetch_one(&admin).await.unwrap()
        }
    };
    assert_eq!(status(&discarded).await, ("abandoned".into(), false, false));
    assert_eq!(status(&waiting).await, ("quarantined".into(), false, false));
    assert_eq!(storage.files_in("quarantine"), 3);
    // Revisão 010-fix7 (m5): quem perdeu o ato Anexar documentos (e até a consulta da
    // referência) ainda vê e descarta o próprio envio suspenso. Outra pessoa da mesma
    // empresa, mesmo com todos os atos, não descarta o envio dela.
    refused_doc(
        f.doc_command(&owner, &storage.files, discard(&editors, &state), None)
            .await,
        "document_unavailable",
    );
    f.access_command(
        &owner,
        AccessCommand::RevokeGrant {
            context: f.current_scope(&owner).await,
            grant_id: editor_grant.id.clone(),
            grant_version: editor_grant.version,
        },
    )
    .await
    .unwrap();
    let editor_state = f.docs(&editor, None, None).await;
    assert!(
        editor_state.state.scopes.is_empty(),
        "sem consulta à referência"
    );
    let listed = editor_state
        .state
        .uploads
        .iter()
        .find(|u| u.id == editors)
        .expect("o próprio suspenso continua listado");
    assert!(listed.discardable);
    let gone = f
        .doc_command(
            &editor,
            &storage.files,
            discard(&editors, &editor_state),
            Some(Uuid::new_v4()),
        )
        .await
        .unwrap();
    assert!(
        gone.message.contains("Envio descartado"),
        "{}",
        gone.message
    );
    assert_eq!(status(&editors).await, ("abandoned".into(), false, false));
    assert_eq!(storage.files_in("quarantine"), 2);
    // Antes do prazo, o serviço de tarefas não toca o suspenso (o outro envio em
    // quarentena só volta em 5 minutos).
    assert_eq!(worker.run_once(10).await.unwrap(), ScanSummary::default());
    // Fim do prazo: encerrado sem inspeção. Só a credencial de operação muda o prazo
    // (revisão 010-fix7, m2).
    let mut owner_tx = f.admin.begin().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("SET LOCAL ROLE {}", f.owner)))
        .execute(&mut *owner_tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.document_uploads SET inspection_hold_deadline=clock_timestamp()-interval '1 second', scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
        .bind(&lapsed).execute(&mut *owner_tx).await.unwrap();
    owner_tx.commit().await.unwrap();
    let summary = worker.run_once(10).await.unwrap();
    println!("rodada no fim do prazo: {summary:?}");
    assert_eq!(summary.held_expired, 1);
    assert_eq!(summary.rejected + summary.accepted, 0);
    assert_eq!(status(&lapsed).await, ("expired".into(), false, false));
    assert_eq!(
        storage.files_in("quarantine"),
        1,
        "sobra só o envio aguardando inspeção"
    );
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM canteiro.audit_events WHERE entity_id=$1::uuid ORDER BY sequence",
    )
    .bind(&lapsed)
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(
        actions.last().map(String::as_str),
        Some("document_inspection_expired")
    );
    let topics: Vec<String> = sqlx::query_scalar(
        "SELECT payload->>'topic' FROM canteiro.outbox WHERE payload->>'topic'='document_inspection_expired'",
    )
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(topics.len(), 1);
    let view = f
        .docs(&owner, Some(&aurora), None)
        .await
        .state
        .uploads
        .into_iter()
        .find(|u| u.id == lapsed)
        .expect("envio listado");
    println!("{}", view.explanation);
    assert!(view.explanation.contains("Não foi possível inspecionar"));
    assert!(view.explanation.contains("não foi considerado defeituoso"));
    assert!(!view.discardable);
    std::fs::remove_dir_all(&dir).unwrap();
    f.close().await;
}

/// Rodada 6 (revisão 010-fix5, I3): uma pessoa não ocupa mais de uma vaga de inspeção de
/// PDF ao mesmo tempo, mesmo em empresas diferentes. Outra pessoa não espera.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r6_one_inspection_per_person_across_companies() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let a = f.person("dono-a", true).await;
    let c = f.person("dono-c", true).await;
    let (alfa, aurora_a, _) = f.document_company(&a, "Construtora Alfa da pessoa A").await;
    let (beta, aurora_b, _) = f.document_company(&a, "Construtora Beta da pessoa A").await;
    let (_, aurora_c, _) = f.document_company(&c, "Construtora Gama").await;
    f.select(&a, &alfa).await;
    let bytes = samples::pdf("Primeiro da pessoa A");
    let upload = f
        .start(&a, files, &pdf_send(&aurora_a, "Primeiro da pessoa A"))
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ticket = written_ticket(&f, &a, files, &upload, &bytes).await;
    let (reached, proceed) = faults::hold_inspection();
    let others = async {
        reached.notified().await;
        f.select(&a, &beta).await;
        let started = std::time::Instant::now();
        let (same_person, outcome) = f
            .send(
                &a,
                files,
                pdf_send(&aurora_b, "Segundo da pessoa A na Beta"),
            )
            .await
            .unwrap();
        let waited = started.elapsed();
        let other = f
            .send(&c, files, pdf_send(&aurora_c, "Primeiro da pessoa C"))
            .await
            .unwrap()
            .1
            .settled;
        // Revisão 010-fix6 (m5): o segundo PDF da mesma pessoa espera na fila dela, com
        // mensagem própria; uma segunda espera não grava outra linha na auditoria.
        assert!(
            outcome.receipt.message.contains("entrou na fila"),
            "{}",
            outcome.receipt.message
        );
        sqlx::query("UPDATE canteiro.document_uploads SET scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1::uuid")
            .bind(&same_person).execute(&f.admin).await.unwrap();
        let again = DocumentWorker::new(DocumentJobs::new(f.database.clone()), files.clone())
            .run_once(10)
            .await
            .unwrap();
        assert_eq!(again.quarantined, 1, "{again:?}");
        proceed.notify_one();
        (same_person, outcome.settled, waited, other)
    };
    let (held, (same_person, outcome, waited, other)) =
        tokio::join!(f.service.document_receive_finish(*ticket, files), others);
    println!(
        "durante a inspeção do PDF da pessoa A na Alfa: dela na Beta {outcome:?} depois de {waited:?}; da pessoa C {other:?}"
    );
    assert!(matches!(held.unwrap().settled, Settled::Accepted { .. }));
    assert_eq!(outcome, Settled::Quarantined);
    assert!(waited >= std::time::Duration::from_secs(INSPECTION_QUEUE_SECONDS));
    assert!(matches!(other, Settled::Accepted { .. }));
    let reasons: Vec<String> = sqlx::query_scalar(
        "SELECT after->>'motivo' FROM canteiro.audit_events WHERE action='document_quarantined' AND entity_id=$1::uuid",
    )
    .bind(&same_person)
    .fetch_all(&f.admin)
    .await
    .unwrap();
    println!("auditoria do envio na fila da pessoa: {reasons:?}");
    assert_eq!(
        reasons,
        vec!["inspeção na fila: outro PDF da mesma pessoa está sendo inspecionado".to_owned()]
    );
    let tries: i32 = sqlx::query_scalar(
        "SELECT inspection_attempts FROM canteiro.document_uploads WHERE id=$1::uuid",
    )
    .bind(&same_person)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(tries, 0, "espera na fila não conta como tentativa");
    // Depois da inspeção, a mesma pessoa volta a ter vaga.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let (_, freed) = f
        .send(
            &a,
            files,
            pdf_send(&aurora_b, "Terceiro da pessoa A na Beta"),
        )
        .await
        .unwrap();
    assert!(matches!(freed.settled, Settled::Accepted { .. }));
    f.close().await;
}

/// Rodada 6 (revisão 010-fix5, I3 e m6): cota de PDF da pessoa somando todas as empresas,
/// conferida na abertura com trava; dois envios simultâneos no limite não passam juntos;
/// a mensagem diz a partir de quando o próximo envio será aceito.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r6_pdf_quota_per_person_everywhere_with_race_and_real_deadline() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let a = f.person("dono-a", true).await;
    let mut companies = Vec::new();
    for name in ["Alfa", "Beta", "Gama"] {
        companies.push(
            f.document_company(&a, &format!("Construtora {name} da cota"))
                .await,
        );
    }
    let fill = |count: i64, company: &str, scope: &str| {
        let admin = f.admin.clone();
        let tenant = Uuid::parse_str(company).unwrap();
        let scope = Uuid::parse_str(scope).unwrap();
        async move {
            let owner: Uuid = sqlx::query_scalar(
                "SELECT created_by FROM canteiro.organizations WHERE tenant_id=$1",
            )
            .bind(tenant)
            .fetch_one(&admin)
            .await
            .unwrap();
            sqlx::query("INSERT INTO canteiro.document_uploads (tenant_id, id, scope_id, title, category, description, created_by, original_name, declared_size, status, expires_at, rejection, finished_at, created_at) SELECT $1, gen_random_uuid(), $2, 'Envio antigo', 'memorial', 'Envio fictício anterior', $3, 'antigo.pdf', 100, 'rejected', clock_timestamp() + interval '1 hour', 'uninspectable', clock_timestamp(), clock_timestamp() - interval '30 minutes' FROM generate_series(1, $4::bigint)")
                .bind(tenant).bind(scope).bind(owner).bind(count).execute(&admin).await.unwrap();
        }
    };
    // Abaixo da cota por pessoa em cada empresa, mas a um envio da cota somada.
    let per_company = (PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR - 1) / 3;
    let rest = PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR - 1 - 2 * per_company;
    assert!(rest < PDF_UPLOADS_PER_PERSON_HOUR && per_company < PDF_UPLOADS_PER_PERSON_HOUR);
    fill(per_company, &companies[0].0, &companies[0].1).await;
    fill(per_company, &companies[1].0, &companies[1].1).await;
    fill(rest, &companies[2].0, &companies[2].1).await;
    f.select(&a, &companies[2].0).await;
    let aurora = companies[2].1.clone();
    // Dois envios simultâneos com uma vaga na cota: só um passa.
    let (first, second) = (
        pdf_send(&aurora, "Corrida 1"),
        pdf_send(&aurora, "Corrida 2"),
    );
    let (one, two) = tokio::join!(f.start(&a, files, &first), f.start(&a, files, &second));
    let refused: Vec<_> = [&one, &two].into_iter().filter(|r| r.is_err()).collect();
    println!(
        "corrida no limite: {} aceito(s), recusa {:?}",
        2 - refused.len(),
        refused.first().map(|r| r.as_ref().unwrap_err().code())
    );
    assert_eq!(refused.len(), 1, "um só passa");
    assert_eq!(
        refused[0].as_ref().unwrap_err().code(),
        "document_pdf_quota"
    );
    // Em outra empresa da mesma pessoa, ainda abaixo da cota da empresa, a cota somada vale.
    f.select(&a, &companies[0].0).await;
    let refused = f
        .start(&a, files, &pdf_send(&companies[0].1, "Na Alfa"))
        .await
        .unwrap_err();
    println!("cota somada: {} / {}", refused.code(), refused.message());
    assert_eq!(refused.code(), "document_pdf_quota");
    assert!(refused.message().contains("somando todas as empresas"));
    assert!(refused.message().contains("a partir de"));
    assert!(refused.message().contains("horário de Brasília"));
    assert!(!refused.message().contains('\u{2014}') && !refused.message().contains('\u{2013}'));
    // O momento dito é o real: os envios mais antigos entraram há 30 minutos.
    let expected = (chrono::Utc::now() + chrono::Duration::minutes(30))
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .format("%H:")
        .to_string();
    assert!(
        refused.message().contains(&expected),
        "{}",
        refused.message()
    );
    // Outra pessoa não é afetada.
    let b = f.person("dono-b", true).await;
    let (_, aurora_b, _) = f.document_company(&b, "Construtora Livre da cota").await;
    f.start(&b, files, &pdf_send(&aurora_b, "Livre"))
        .await
        .unwrap();
    f.close().await;
}

/// Rodada 6 (revisão 010-fix5, m4): o pedido de vaga abandonado depois de o banco
/// conceder a vaga (pedido HTTP interrompido) devolve a vaga em vez de prendê-la até
/// vencer, e a vaga em uso é renovada enquanto a inspeção corre.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn r6_abandoned_slot_request_is_released_and_held_slot_is_renewed() {
    let f = Fixture::new(4).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let a = f.person("dono-a", true).await;
    let (company, aurora, _) = f.document_company(&a, "Construtora Abandono").await;
    let tenant = Uuid::parse_str(&company).unwrap();
    let slots = |table: &'static str| {
        let admin = f.admin.clone();
        async move {
            sqlx::query_as::<_, (i64, f64)>(sqlx::AssertSqlSafe(format!(
                "SELECT count(*), COALESCE(max(extract(epoch FROM held_until - clock_timestamp()))::float8, 0) FROM canteiro.{table} WHERE tenant_id=$1"
            )))
            .bind(tenant)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    let bytes = samples::pdf("Abandonado");
    let upload = f
        .start(&a, files, &pdf_send(&aurora, "Abandonado"))
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ticket = written_ticket(&f, &a, files, &upload, &bytes).await;
    let (reached, _proceed) = faults::hold_slot();
    tokio::select! {
        _ = f.service.document_receive_finish(*ticket, files) => panic!("a inspeção deveria parar na vaga"),
        _ = reached.notified() => {}
    }
    let granted = slots("document_inspection_slots").await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let after = (
        slots("document_inspection_slots").await,
        slots("document_inspection_person_slots").await,
    );
    println!("vaga concedida e pedido abandonado: antes {granted:?}, depois {after:?}");
    assert_eq!(granted.0, 1);
    assert_eq!(
        (after.0.0, after.1.0),
        (0, 0),
        "vaga presa depois do abandono"
    );

    // Vaga em uso renovada durante a inspeção.
    let bytes = samples::pdf("Renovado");
    let upload = f
        .start(&a, files, &pdf_send(&aurora, "Renovado"))
        .await
        .unwrap()
        .upload
        .unwrap()
        .upload_id;
    let ticket = written_ticket(&f, &a, files, &upload, &bytes).await;
    let (reached, proceed) = faults::hold_inspection();
    let observe = async {
        reached.notified().await;
        let first = slots("document_inspection_slots").await;
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        let later = (
            slots("document_inspection_slots").await,
            slots("document_inspection_person_slots").await,
        );
        proceed.notify_one();
        (first, later)
    };
    let (finished, (first, later)) =
        tokio::join!(f.service.document_receive_finish(*ticket, files), observe);
    println!("vaga em uso: no início {first:?}, 2,5 s depois {later:?}");
    assert!(matches!(
        finished.unwrap().settled,
        Settled::Accepted { .. }
    ));
    assert!(later.0.1 > 88.5 && later.1.1 > 88.5, "{later:?}");
    f.close().await;
}

#[path = "technical_tests.rs"]
mod technical_tests;
