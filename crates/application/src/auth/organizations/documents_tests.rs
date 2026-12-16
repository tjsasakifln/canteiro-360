//! Issue 10: documentos com base isolada, armazenamento temporário real e papéis reais.
//! Cobre referência exata, versões, hash, quarentena, conflito, repetição, empresa
//! errada, direito revogado e acesso direto por identificador.
use super::*;
use crate::auth::organizations::documents::faults;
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
            files: DocumentFiles { store, scanner },
        }
    }
    fn with(&self, scanner: Scanner) -> DocumentFiles {
        DocumentFiles {
            store: self.files.store.clone(),
            scanner,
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
        "SELECT count(*) FROM canteiro.outbox WHERE payload->>'topic'='document_accepted'",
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
