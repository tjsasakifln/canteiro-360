//! Documentos com papel SQL real: isolamento por empresa, versões definitivas,
//! coerência entre envio e versão, concorrência na versão ativa e fila de verificação.
use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    documents::{
        DocumentJobs, NewDocument, NewSignature, NewUpload, NewVersion, ReceivedContent, SlotGrant,
    },
};

const TABLES: [&str; 4] = [
    "document_uploads",
    "documents",
    "document_versions",
    "document_signatures",
];

pub(super) struct Company {
    pub(super) tenant: Uuid,
    pub(super) owner: Uuid,
    pub(super) scope: Uuid,
}

pub(super) struct Accepted {
    pub(super) document: Uuid,
    pub(super) version: Uuid,
    pub(super) sha: Vec<u8>,
}

async fn person(fixture: &Fixture, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid"))
        .execute(&fixture.admin).await.unwrap();
    id
}

pub(super) async fn company(fixture: &Fixture, label: &str) -> Company {
    let owner = person(fixture, label).await;
    let tenant = Uuid::new_v4();
    let scope = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by) VALUES($1,$2,$3)")
        .bind(tenant)
        .bind(format!("Empresa fictícia {label}"))
        .bind(owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work',$3,$4)")
        .bind(tenant).bind(scope).bind(format!("Obra {label}")).bind(owner)
        .execute(&fixture.admin).await.unwrap();
    Company {
        tenant,
        owner,
        scope,
    }
}

async fn scoped(store: &AuthStore, tenant: Uuid, user: Uuid) -> AuthTransaction {
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(user).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx
}

fn sha(seed: u8) -> Vec<u8> {
    (0..32).map(|i| seed.wrapping_add(i)).collect()
}

/// Hash fictício da cópia segura correspondente a um original.
fn copy_hash(original: &[u8]) -> Vec<u8> {
    original.iter().map(|b| b ^ 0x5a).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn open_upload(
    tx: &mut AuthTransaction,
    company: &Company,
    document: Option<(Uuid, i64)>,
) -> Uuid {
    let id = Uuid::new_v4();
    tx.document_upload_insert(&NewUpload {
        tenant: company.tenant,
        id,
        scope_id: company.scope,
        document_id: document.map(|d| d.0),
        expected_document_version: document.map(|d| d.1),
        title: document.is_none().then_some("Memorial fictício"),
        category: document.is_none().then_some("memorial"),
        description: "Arquivo fictício de teste",
        original_name: "memorial.pdf",
        declared_size: 100,
        created_by: company.owner,
        valid_seconds: 1800,
    })
    .await
    .unwrap();
    assert!(
        tx.document_upload_begin_receive(company.tenant, id, Uuid::new_v4(), 600)
            .await
            .unwrap()
    );
    id
}

fn content(hash: &[u8]) -> ReceivedContent<'_> {
    ReceivedContent {
        size: 100,
        sha256: hash,
        media_type: Some("application/pdf"),
    }
}

pub(super) async fn accept_first(store: &AuthStore, company: &Company, seed: u8) -> Accepted {
    let mut tx = scoped(store, company.tenant, company.owner).await;
    let upload = open_upload(&mut tx, company, None).await;
    let hash = sha(seed);
    assert!(
        tx.document_upload_content(company.tenant, upload, content(&hash), "structural-1")
            .await
            .unwrap()
    );
    let document = Uuid::new_v4();
    let version = Uuid::new_v4();
    tx.document_insert(&NewDocument {
        tenant: company.tenant,
        id: document,
        scope_id: company.scope,
        title: "Memorial fictício",
        category: "memorial",
        version_id: version,
        created_by: company.owner,
    })
    .await
    .unwrap();
    let key = format!("objects/{}/{}", company.tenant, hex(&hash));
    let served = copy_hash(&hash);
    let served_key = format!("objects/{}/{}", company.tenant, hex(&served));
    tx.document_version_insert(&NewVersion {
        tenant: company.tenant,
        id: version,
        document_id: document,
        number: 1,
        upload_id: upload,
        sha256: &hash,
        size_bytes: 100,
        media_type: "application/pdf",
        original_name: "memorial.pdf",
        description: "Arquivo fictício de teste",
        storage_key: &key,
        served: Some((&served, 120, &served_key)),
        scanner: "structural-1",
        created_by: company.owner,
        received_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
    assert!(
        tx.document_upload_accept(company.tenant, upload, version)
            .await
            .unwrap()
    );
    tx.document_signature_insert(&NewSignature {
        tenant: company.tenant,
        id: Uuid::new_v4(),
        document_id: document,
        version_id: version,
        version_sha256: &hash,
        kind: "external_electronic",
        signer_name: "Pessoa Fictícia",
        signer_role: "Responsável técnico",
        signed_at: chrono::Utc::now() - chrono::Duration::hours(1),
        recorded_by: company.owner,
    })
    .await
    .unwrap();
    tx.commit().await.unwrap();
    Accepted {
        document,
        version,
        sha: hash,
    }
}

async fn denied(tx: &mut AuthTransaction, sql: String, state: &str) {
    sqlx::raw_sql("SAVEPOINT denied_statement")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let error = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
        .execute(&mut *tx.tx)
        .await
        .unwrap_err();
    assert_eq!(sql_state(&error), state, "{sql}");
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT denied_statement")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn documents_are_isolated_by_company_and_foreign_ids_are_invisible() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let b = company(&fixture, "Beta").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let doc_a = accept_first(&store, &a, 1).await;
    let doc_b = accept_first(&store, &b, 2).await;
    for (current, other, foreign) in [(&a, &b, &doc_b), (&b, &a, &doc_a)] {
        let mut tx = scoped(&store, current.tenant, current.owner).await;
        for table in TABLES {
            let sql = format!("SELECT count(*) FROM canteiro.{table}");
            let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_one(&mut *tx.tx)
                .await
                .unwrap();
            assert_eq!(count, 1, "somente a própria empresa: {table}");
        }
        assert!(
            tx.document(current.tenant, foreign.document, false)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            tx.document(other.tenant, foreign.document, false)
                .await
                .unwrap()
                .is_none(),
            "nem pedindo a empresa alheia explicitamente"
        );
        assert!(
            tx.document_version(other.tenant, foreign.version)
                .await
                .unwrap()
                .is_none()
        );
        let changed = sqlx::query("UPDATE canteiro.documents SET status='withdrawn',withdrawn_reason='Invasão fictícia',version=version+1 WHERE tenant_id=$1")
            .bind(other.tenant).execute(&mut *tx.tx).await.unwrap();
        assert_eq!(changed.rows_affected(), 0);
        let tenant = other.tenant;
        let owner = current.owner;
        let scope = other.scope;
        denied(
            &mut tx,
            format!(
                "INSERT INTO canteiro.document_uploads(tenant_id,id,scope_id,title,category,description,original_name,declared_size,created_by,expires_at) VALUES('{tenant}','{}','{scope}','Invasão','outro','Invasão fictícia','x.pdf',10,'{owner}',clock_timestamp()+interval '1 hour')",
                Uuid::new_v4()
            ),
            "42501",
        )
        .await;
        // Mesmo na própria empresa, o autor do envio é sempre o ator da transação.
        let own = current.tenant;
        let own_scope = current.scope;
        let stranger = other.owner;
        denied(
            &mut tx,
            format!(
                "INSERT INTO canteiro.document_uploads(tenant_id,id,scope_id,title,category,description,original_name,declared_size,created_by,expires_at) VALUES('{own}','{}','{own_scope}','Autor trocado','outro','Autoria fictícia','x.pdf',10,'{stranger}',clock_timestamp()+interval '1 hour')",
                Uuid::new_v4()
            ),
            "42501",
        )
        .await;
        tx.commit().await.unwrap();
    }
    let mut connection = database.pool.acquire().await.unwrap();
    for table in TABLES {
        let sql = format!("SELECT count(*) FROM canteiro.{table}");
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&mut *connection)
            .await
            .unwrap();
        assert_eq!(count, 0, "sem contexto não há dados: {table}");
    }
    drop(connection);
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn versions_and_signatures_are_permanent_even_for_the_schema_owner() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let accepted = accept_first(&store, &a, 3).await;
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let version = accepted.version;
    let document = accepted.document;
    for sql in [
        format!("UPDATE canteiro.document_versions SET description='Trocada' WHERE id='{version}'"),
        format!("DELETE FROM canteiro.document_versions WHERE id='{version}'"),
        format!(
            "UPDATE canteiro.document_signatures SET signer_name='Trocado' WHERE version_id='{version}'"
        ),
        format!("DELETE FROM canteiro.document_signatures WHERE version_id='{version}'"),
        format!("DELETE FROM canteiro.documents WHERE id='{document}'"),
        format!("UPDATE canteiro.documents SET scope_id=scope_id WHERE id='{document}'"),
        format!(
            "DELETE FROM canteiro.document_uploads WHERE tenant_id='{}'",
            a.tenant
        ),
        "TRUNCATE canteiro.document_versions".to_string(),
    ] {
        denied(&mut tx, sql, "42501").await;
    }
    // Retirada é definitiva; depois dela o documento não recebe versões nem nova retirada.
    assert!(
        tx.document_withdraw(a.tenant, document, 1, "Substituído por documento externo")
            .await
            .unwrap()
    );
    denied(
        &mut tx,
        format!("UPDATE canteiro.documents SET status='active',withdrawn_reason=NULL,version=version+1 WHERE id='{document}'"),
        "42501",
    )
    .await;
    tx.commit().await.unwrap();
    for sql in [
        format!("UPDATE canteiro.document_versions SET description='Trocada' WHERE id='{version}'"),
        format!("DELETE FROM canteiro.document_signatures WHERE version_id='{version}'"),
        "TRUNCATE canteiro.document_signatures CASCADE".to_string(),
    ] {
        let error = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&fixture.admin)
            .await
            .unwrap_err();
        assert_eq!(
            sql_state(&error),
            "42501",
            "administrador também é impedido"
        );
    }
    let stored: Vec<u8> =
        sqlx::query_scalar("SELECT sha256 FROM canteiro.document_versions WHERE id=$1")
            .bind(version)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_eq!(stored, accepted.sha);
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn versions_must_match_the_verified_upload_and_follow_the_sequence() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let first = accept_first(&store, &a, 4).await;
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let upload = open_upload(&mut tx, &a, Some((first.document, 1))).await;
    let hash = sha(40);
    assert!(
        tx.document_upload_content(a.tenant, upload, content(&hash), "structural-1")
            .await
            .unwrap()
    );
    let tenant = a.tenant;
    let owner = a.owner;
    let document = first.document;
    let good_key = format!("objects/{tenant}/{}", hex(&hash));
    let served = hex(&copy_hash(&hash));
    let attempts = [
        // Hash diferente do conteúdo recebido.
        (3, hex(&sha(41)), good_key.clone(), 2),
        // Numeração com lacuna.
        (3, hex(&hash), good_key.clone(), 3),
        // Local de armazenamento que não corresponde ao hash.
        (
            3,
            hex(&hash),
            format!("objects/{tenant}/{}", hex(&sha(42))),
            2,
        ),
    ];
    for (_, digest, key, number) in attempts {
        denied(
            &mut tx,
            format!(
                "INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at,served_sha256,served_size,served_storage_key) VALUES('{tenant}','{}','{document}',{number},'{upload}','\\x{digest}',100,'application/pdf','memorial.pdf','Arquivo fictício de teste','{key}','structural-1','{owner}',clock_timestamp(),'\\x{served}',120,'objects/{tenant}/{served}')",
                Uuid::new_v4()
            ),
            "23514",
        )
        .await;
    }
    // Revisão 3 (decisão 0007): PDF sem cópia segura, cópia com caminho de outro hash,
    // cópia incompleta e cópia grande demais são recusados pelo banco.
    let insert = |media: &str, served_columns: &str| {
        format!(
            "INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at,served_sha256,served_size,served_storage_key) VALUES('{tenant}','{}','{document}',2,'{upload}','\\x{}',100,'{media}','memorial.pdf','Arquivo fictício de teste','{good_key}','structural-1','{owner}',clock_timestamp(),{served_columns})",
            Uuid::new_v4(),
            hex(&hash)
        )
    };
    for columns in [
        "NULL,NULL,NULL".to_owned(),
        format!("'\\x{served}',120,'objects/{tenant}/{}'", hex(&sha(43))),
        format!("'\\x{served}',NULL,'objects/{tenant}/{served}'"),
        format!("NULL,120,'objects/{tenant}/{served}'"),
        format!("'\\x{served}',52428801,'objects/{tenant}/{served}'"),
    ] {
        denied(&mut tx, insert("application/pdf", &columns), "23514").await;
    }
    // Versão ativa só avança para a versão registrada com o número seguinte.
    denied(
        &mut tx,
        format!("UPDATE canteiro.documents SET current_version_id='{}',current_number=2,version=version+1 WHERE id='{document}'", Uuid::new_v4()),
        "42501",
    )
    .await;
    // Envio sem conteúdo verificado nunca vira versão, nem aceito.
    let empty = Uuid::new_v4();
    tx.document_upload_insert(&NewUpload {
        tenant,
        id: empty,
        scope_id: a.scope,
        document_id: Some(document),
        expected_document_version: Some(1),
        title: None,
        category: None,
        description: "Arquivo fictício de teste",
        original_name: "memorial.pdf",
        declared_size: 100,
        created_by: owner,
        valid_seconds: 1800,
    })
    .await
    .unwrap();
    denied(
        &mut tx,
        format!("UPDATE canteiro.document_uploads SET status='accepted',version_id='{}',finished_at=clock_timestamp() WHERE id='{empty}'", first.version),
        "42501",
    )
    .await;
    tx.commit().await.unwrap();
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn concurrent_replacements_lock_the_document_and_the_late_one_sees_a_stale_version() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let first = accept_first(&store, &a, 5).await;
    let mut prepared = Vec::new();
    for seed in [50_u8, 60] {
        let mut tx = scoped(&store, a.tenant, a.owner).await;
        let upload = open_upload(&mut tx, &a, Some((first.document, 1))).await;
        let hash = sha(seed);
        assert!(
            tx.document_upload_content(a.tenant, upload, content(&hash), "structural-1")
                .await
                .unwrap()
        );
        tx.commit().await.unwrap();
        prepared.push((upload, hash));
    }
    async fn replace(
        store: AuthStore,
        company: (Uuid, Uuid),
        document: Uuid,
        upload: Uuid,
        hash: Vec<u8>,
        hold: Duration,
    ) -> bool {
        let (tenant, owner) = company;
        let mut tx = scoped(&store, tenant, owner).await;
        let current = tx.document(tenant, document, true).await.unwrap().unwrap();
        tokio::time::sleep(hold).await;
        if current.version != 1 {
            tx.commit().await.unwrap();
            return false;
        }
        let version = Uuid::new_v4();
        let key = format!("objects/{tenant}/{}", hex(&hash));
        let served = copy_hash(&hash);
        let served_key = format!("objects/{tenant}/{}", hex(&served));
        tx.document_version_insert(&NewVersion {
            tenant,
            id: version,
            document_id: document,
            number: current.current_number + 1,
            upload_id: upload,
            sha256: &hash,
            size_bytes: 100,
            media_type: "application/pdf",
            original_name: "memorial.pdf",
            description: "Arquivo fictício de teste",
            storage_key: &key,
            served: Some((&served, 120, &served_key)),
            scanner: "structural-1",
            created_by: owner,
            received_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        assert!(
            tx.document_advance(tenant, document, 1, version, current.current_number + 1)
                .await
                .unwrap()
        );
        assert!(
            tx.document_upload_accept(tenant, upload, version)
                .await
                .unwrap()
        );
        tx.commit().await.unwrap();
        true
    }
    let first_task = tokio::spawn(replace(
        store.clone(),
        (a.tenant, a.owner),
        first.document,
        prepared[0].0,
        prepared[0].1.clone(),
        Duration::from_millis(300),
    ));
    tokio::time::sleep(Duration::from_millis(80)).await;
    let second_task = tokio::spawn(replace(
        store.clone(),
        (a.tenant, a.owner),
        first.document,
        prepared[1].0,
        prepared[1].1.clone(),
        Duration::ZERO,
    ));
    let outcomes = [first_task.await.unwrap(), second_task.await.unwrap()];
    assert_eq!(
        outcomes,
        [true, false],
        "somente a primeira substituição vale"
    );
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let document = tx
        .document(a.tenant, first.document, false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((document.current_number, document.version), (2, 2));
    let versions = tx
        .document_versions(a.tenant, first.document)
        .await
        .unwrap();
    assert_eq!(versions.len(), 2, "a versão anterior continua vinculada");
    assert_eq!(versions[1].sha256, first.sha);
    // A versão esperada antiga não avança o documento.
    assert!(
        !tx.document_advance(a.tenant, first.document, 1, versions[0].id, 3)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn scan_queue_is_claimed_once_and_stale_uploads_expire() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = DocumentJobs::new(database.clone());
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let upload = open_upload(&mut tx, &a, None).await;
    let hash = sha(70);
    assert!(
        tx.document_upload_quarantine(a.tenant, upload, content(&hash), 0, 1)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let ready = jobs.ready(10).await.unwrap();
    assert_eq!(ready, vec![(a.tenant, upload)]);
    assert!(
        jobs.claim(a.tenant, upload, Uuid::new_v4(), 60)
            .await
            .unwrap()
    );
    assert!(
        !jobs
            .claim(a.tenant, upload, Uuid::new_v4(), 60)
            .await
            .unwrap(),
        "outro verificador não pega o mesmo envio"
    );
    assert!(jobs.ready(10).await.unwrap().is_empty());
    // Envio em quarentena não aceita ser reaberto nem trocar de conteúdo.
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        !tx.document_upload_begin_receive(a.tenant, upload, Uuid::new_v4(), 60)
            .await
            .unwrap()
    );
    denied(
        &mut tx,
        format!(
            "UPDATE canteiro.document_uploads SET sha256='\\x{}' WHERE id='{upload}'",
            hex(&sha(71))
        ),
        "42501",
    )
    .await;
    tx.commit().await.unwrap();
    let late = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.document_uploads(tenant_id,id,scope_id,title,category,description,original_name,declared_size,created_by,created_at,expires_at) VALUES($1,$2,$3,'Atrasado','outro','Envio fictício atrasado','a.pdf',10,$4,clock_timestamp()-interval '2 hours',clock_timestamp()-interval '1 hour')")
        .bind(a.tenant).bind(late).bind(a.scope).bind(a.owner)
        .execute(&fixture.admin).await.unwrap();
    assert_eq!(jobs.expire(100).await.unwrap(), 1);
    let status: String =
        sqlx::query_scalar("SELECT status FROM canteiro.document_uploads WHERE id=$1")
            .bind(late)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_eq!(status, "expired");
    database.close().await;
    fixture.cleanup().await;
}

/// Executa a instrução num ponto de salvamento e devolve o código do erro, se houver.
async fn attempt(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT review_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT review_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| sql_state(&e))
}

/// Revisão da issue 10 (I3 e M1): o banco garante, mesmo diante de instruções diretas
/// do papel de execução, que a versão ativa pertence ao próprio documento com o número
/// registrado, que envio aceito aponta para a versão criada a partir dele, que envio de
/// criação não vira versão de documento existente e que título e categoria não mudam.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_current_version_accepted_upload_and_document_identity_are_bound() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let first = accept_first(&store, &a, 7).await;
    let (tenant, owner, scope, document) = (a.tenant, a.owner, a.scope, first.document);
    let mut wrong = Vec::new();

    // Documento novo cuja versão ativa é a de outro documento: recusado ao confirmar.
    let mut tx = scoped(&store, tenant, owner).await;
    let foreign = Uuid::new_v4();
    let inserted = attempt(
        &mut tx,
        &format!(
            "INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{tenant}','{foreign}','{scope}','Documento ficticio','memorial','{}',1,'{owner}')",
            first.version
        ),
    )
    .await;
    if inserted.is_none() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{tenant}','{foreign}','{scope}','Documento ficticio','memorial','{}',1,'{owner}')",
            first.version
        )))
        .execute(&mut *tx.tx)
        .await
        .unwrap();
        let committed = tx.tx.commit().await.err().map(|e| sql_state(&e));
        println!("documento com versão ativa alheia: {committed:?}");
        if committed.as_deref() != Some("23503") {
            wrong.push(format!("documento com versão ativa alheia: {committed:?}"));
        }
    } else {
        println!("documento com versão ativa alheia: {inserted:?}");
        drop(tx);
    }

    let mut tx = scoped(&store, tenant, owner).await;
    // Envio com conteúdo marcado como aceito sem versão própria.
    let loose = open_upload(&mut tx, &a, Some((document, 1))).await;
    let hash = sha(70);
    assert!(
        tx.document_upload_content(tenant, loose, content(&hash), "structural-1")
            .await
            .unwrap()
    );
    let creation = open_upload(&mut tx, &a, None).await;
    let other = sha(71);
    assert!(
        tx.document_upload_content(tenant, creation, content(&other), "structural-1")
            .await
            .unwrap()
    );
    let cases = [
        (
            "envio aceito com versão inexistente",
            format!(
                "UPDATE canteiro.document_uploads SET status='accepted',version_id='{}',receive_lease=NULL,receive_until=NULL,finished_at=clock_timestamp() WHERE id='{loose}'",
                Uuid::new_v4()
            ),
            "23503",
        ),
        (
            "envio aceito com versão de outro envio",
            format!(
                "UPDATE canteiro.document_uploads SET status='accepted',version_id='{}',receive_lease=NULL,receive_until=NULL,finished_at=clock_timestamp() WHERE id='{loose}'",
                first.version
            ),
            "23503",
        ),
        (
            "envio de criação usado como versão de documento existente",
            format!(
                "INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) VALUES('{tenant}','{}','{document}',2,'{creation}','\\x{}',100,'application/pdf','memorial.pdf','Arquivo fictício de teste','objects/{tenant}/{}','structural-1','{owner}',clock_timestamp())",
                Uuid::new_v4(),
                hex(&other),
                hex(&other)
            ),
            "23514",
        ),
        (
            "documento novo já retirado ou em versão posterior",
            format!(
                "INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,version,created_by) VALUES('{tenant}','{}','{scope}','Documento ficticio','memorial','{}',2,3,'{owner}')",
                Uuid::new_v4(),
                Uuid::new_v4()
            ),
            "23514",
        ),
        (
            "transferência dona do conteúdo trocada",
            format!(
                "UPDATE canteiro.document_uploads SET content_lease='{}' WHERE id='{loose}'",
                Uuid::new_v4()
            ),
            "42501",
        ),
        (
            "título alterado",
            format!(
                "UPDATE canteiro.documents SET title='Outro titulo',version=version+1 WHERE id='{document}'"
            ),
            "42501",
        ),
        (
            "categoria alterada",
            format!(
                "UPDATE canteiro.documents SET category='contrato',version=version+1 WHERE id='{document}'"
            ),
            "42501",
        ),
    ];
    for (label, sql, expected) in cases {
        let state = attempt(&mut tx, &sql).await;
        println!("{label}: {state:?}");
        if state.as_deref() != Some(expected) {
            wrong.push(format!("{label}: {state:?}, esperado {expected}"));
        }
    }
    drop(tx);
    // O proprietário do esquema também não troca título nem categoria.
    for column in ["title='Outro titulo'", "category='contrato'"] {
        let state = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE canteiro.documents SET {column},version=version+1 WHERE id='{document}'"
        )))
        .execute(&fixture.admin)
        .await
        .err()
        .map(|e| sql_state(&e));
        println!("administrador {column}: {state:?}");
        if state.as_deref() != Some("42501") {
            wrong.push(format!("administrador {column}: {state:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    database.close().await;
    fixture.cleanup().await;
}

/// Revisão 010-fix3 (m6): inspeção adiada deixa o envio em quarentena com o número de
/// inspeções sem conclusão, sem mexer no contador do verificador, e volta à fila só no
/// prazo pedido. O banco limita o contador.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn postponed_inspection_keeps_the_upload_quarantined_with_its_attempts() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Adiada").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = DocumentJobs::new(database.clone());
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let upload = open_upload(&mut tx, &a, None).await;
    let hash = sha(80);
    assert!(
        tx.document_upload_postpone(a.tenant, upload, content(&hash), 30, 1, 0, None)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let row = || {
        sqlx::query_as::<_, (String, i32, i32, bool, Option<String>)>(
            "SELECT status, inspection_attempts, scan_attempts, scan_available_at > clock_timestamp(), media_type FROM canteiro.document_uploads WHERE id=$1",
        )
        .bind(upload)
        .fetch_one(&fixture.admin)
    };
    assert_eq!(
        row().await.unwrap(),
        (
            "quarantined".into(),
            1,
            0,
            true,
            Some("application/pdf".into())
        )
    );
    assert!(
        jobs.ready(10).await.unwrap().is_empty(),
        "só volta no prazo"
    );
    // Nova inspeção adiada a partir da quarentena; contador limitado a 10.
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        tx.document_upload_postpone(a.tenant, upload, content(&hash), 0, 99, 0, None)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let (status, attempts, scans, _, _) = row().await.unwrap();
    assert_eq!((status.as_str(), attempts, scans), ("quarantined", 10, 0));
    assert_eq!(jobs.ready(10).await.unwrap(), vec![(a.tenant, upload)]);
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert_eq!(
        attempt(
            &mut tx,
            &format!(
                "UPDATE canteiro.document_uploads SET inspection_attempts=11 WHERE id='{upload}'"
            ),
        )
        .await
        .as_deref(),
        Some("23514")
    );
    tx.commit().await.unwrap();
    // Revisão 010-fix6 (I1): a quarentena comum não é descartada nem encerrada sem
    // inspeção; essas saídas são só da quarentena suspensa.
    for status in ["abandoned", "expired"] {
        let mut tx = scoped(&store, a.tenant, a.owner).await;
        assert!(!tx.document_upload_abandon(a.tenant, upload).await.unwrap());
        assert!(
            !tx.document_upload_expire_held(a.tenant, upload)
                .await
                .unwrap()
        );
        assert_eq!(
            attempt(
                &mut tx,
                &format!(
                    "UPDATE canteiro.document_uploads SET status='{status}', scan_available_at=NULL, finished_at=clock_timestamp() WHERE id='{upload}'"
                ),
            )
            .await
            .as_deref(),
            Some("42501"),
            "{status}"
        );
        drop(tx);
    }
    database.close().await;
    fixture.cleanup().await;
}

/// Outra empresa da mesma pessoa.
async fn company_of(fixture: &Fixture, owner: Uuid, label: &str) -> Company {
    let tenant = Uuid::new_v4();
    let scope = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by) VALUES($1,$2,$3)")
        .bind(tenant)
        .bind(format!("Empresa fictícia {label}"))
        .bind(owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work',$3,$4)")
        .bind(tenant).bind(scope).bind(format!("Obra {label}")).bind(owner)
        .execute(&fixture.admin).await.unwrap();
    Company {
        tenant,
        owner,
        scope,
    }
}

async fn upload_in(store: &AuthStore, company: &Company) -> Uuid {
    let mut tx = scoped(store, company.tenant, company.owner).await;
    let upload = open_upload(&mut tx, company, None).await;
    tx.commit().await.unwrap();
    upload
}

/// Rodadas 5 e 6 da issue 10 (revisões 010-fix4, I1, e 010-fix5, I3 e m5): vagas de
/// inspeção de PDF por empresa e por pessoa, somando todas as empresas. Uma por empresa
/// e uma por pessoa, comuns a todos os processos; as duas ou nenhuma; outra empresa de
/// outra pessoa não espera; a vaga vencida pode ser tomada; só quem a pegou a renova e a
/// devolve, e só na empresa da sessão; prazo fixo de 90 s; o servidor não toca as
/// tabelas diretamente.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn inspection_slots_are_one_per_company_and_person_and_expire() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    // Mesma pessoa dona de outra empresa.
    let b = company_of(&fixture, a.owner, "Beta da mesma pessoa").await;
    let c = company(&fixture, "Gama").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = DocumentJobs::new(database.clone());
    let api = store.inspection_slots();
    let worker = jobs.inspection_slots();
    let (a1, a2) = (upload_in(&store, &a).await, upload_in(&store, &a).await);
    let b1 = upload_in(&store, &b).await;
    let c1 = upload_in(&store, &c).await;
    let (first, second, third) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let held = |table: &'static str, tenant: Uuid| {
        let admin = fixture.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
                "SELECT count(*) FROM canteiro.{table} WHERE tenant_id=$1"
            )))
            .bind(tenant)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    // Envio de outra pessoa na empresa Alfa (gravado pelo administrador do teste).
    let other_in_a: Uuid = sqlx::query_scalar("INSERT INTO canteiro.document_uploads (tenant_id, id, scope_id, title, category, description, created_by, original_name, declared_size, expires_at) VALUES ($1, gen_random_uuid(), $2, 'Outro envio', 'memorial', 'Envio fictício de outra pessoa', $3, 'outro.pdf', 100, clock_timestamp() + interval '1 hour') RETURNING id")
        .bind(a.tenant).bind(a.scope).bind(c.owner).fetch_one(&fixture.admin).await.unwrap();
    assert_eq!(
        api.acquire(a.tenant, a1, first).await.unwrap(),
        SlotGrant::Granted
    );
    // Mesmo identificador continua com as vagas. Outro envio da mesma pessoa espera pela
    // própria pessoa (revisão 010-fix6, m5), na mesma empresa ou em outra; o de outra
    // pessoa na mesma empresa espera pela empresa.
    assert_eq!(
        api.acquire(a.tenant, a1, first).await.unwrap(),
        SlotGrant::Granted
    );
    assert_eq!(
        worker.acquire(a.tenant, a2, second).await.unwrap(),
        SlotGrant::PersonBusy
    );
    assert_eq!(
        worker
            .acquire(a.tenant, other_in_a, Uuid::new_v4())
            .await
            .unwrap(),
        SlotGrant::CompanyBusy
    );
    // Mesma pessoa em outra empresa espera, e a vaga da outra empresa não fica presa.
    assert_eq!(
        worker.acquire(b.tenant, b1, second).await.unwrap(),
        SlotGrant::PersonBusy
    );
    assert_eq!(held("document_inspection_slots", b.tenant).await, 0);
    // Outra pessoa em outra empresa não espera.
    assert_eq!(
        worker.acquire(c.tenant, c1, third).await.unwrap(),
        SlotGrant::Granted
    );
    // Envio de outra empresa não pega vaga nenhuma na empresa da sessão.
    assert_ne!(
        worker.acquire(a.tenant, b1, Uuid::new_v4()).await.unwrap(),
        SlotGrant::Granted
    );
    // Só quem pegou devolve, e só na empresa da sessão.
    assert!(!worker.release(a.tenant, second).await.unwrap());
    assert!(!worker.release(b.tenant, first).await.unwrap());
    assert_eq!(held("document_inspection_person_slots", a.tenant).await, 1);
    // Renovação só por quem pegou; prazo fixo de 90 s.
    assert!(api.renew(a.tenant, first).await.unwrap());
    assert!(!api.renew(a.tenant, second).await.unwrap());
    let until: f64 = sqlx::query_scalar("SELECT max(extract(epoch FROM held_until - clock_timestamp()))::float8 FROM canteiro.document_inspection_person_slots")
        .fetch_one(&fixture.admin).await.unwrap();
    assert!(until > 80.0 && until <= 90.0, "{until}");
    assert!(api.release(a.tenant, first).await.unwrap());
    assert_eq!(held("document_inspection_person_slots", a.tenant).await, 0);
    assert_eq!(
        worker.acquire(b.tenant, b1, second).await.unwrap(),
        SlotGrant::Granted
    );
    // Revisão 010-fix6 (m2): vaga da pessoa vencida e tomada por outra inspeção dela
    // (renovação atrasada): a renovação diz que a vaga foi perdida, mesmo com a da
    // empresa ainda sendo deste identificador.
    sqlx::query("UPDATE canteiro.document_inspection_person_slots SET holder=gen_random_uuid() WHERE holder=$1")
        .bind(second).execute(&fixture.admin).await.unwrap();
    assert!(!worker.renew(b.tenant, second).await.unwrap());
    assert!(worker.release(b.tenant, second).await.unwrap());
    sqlx::query("DELETE FROM canteiro.document_inspection_person_slots WHERE person_id=$1")
        .bind(a.owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    assert_eq!(
        worker.acquire(b.tenant, b1, second).await.unwrap(),
        SlotGrant::Granted
    );
    // Vaga vencida da pessoa (processo que caiu) é tomada em outra empresa.
    sqlx::query("UPDATE canteiro.document_inspection_person_slots SET held_until=clock_timestamp()-interval '1 second'")
        .execute(&fixture.admin).await.unwrap();
    assert_eq!(
        api.acquire(a.tenant, a1, first).await.unwrap(),
        SlotGrant::Granted
    );
    let until: f64 = sqlx::query_scalar("SELECT max(extract(epoch FROM held_until - clock_timestamp()))::float8 FROM canteiro.document_inspection_slots")
        .fetch_one(&fixture.admin).await.unwrap();
    assert!(until <= 90.0, "{until}");
    // O servidor não lê nem altera as tabelas diretamente, mesmo no contexto da empresa.
    for sql in [
        "SELECT count(*) FROM canteiro.document_inspection_slots",
        "DELETE FROM canteiro.document_inspection_slots",
        "SELECT count(*) FROM canteiro.document_inspection_person_slots",
        "DELETE FROM canteiro.document_inspection_person_slots",
    ] {
        let mut tx = scoped(&store, a.tenant, a.owner).await;
        assert!(
            sqlx::query(sql).execute(&mut *tx.tx).await.is_err(),
            "{sql}"
        );
        drop(tx);
    }
    // As funções antigas, que aceitavam qualquer empresa e prazo de até 600 s, não
    // existem mais.
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        sqlx::query("SELECT canteiro.document_inspection_acquire($1,$2,600)")
            .bind(a.tenant)
            .bind(Uuid::new_v4())
            .execute(&mut *tx.tx)
            .await
            .is_err()
    );
    drop(tx);
    database.close().await;
    fixture.cleanup().await;
}

/// Instrução de manutenção com a credencial de operação (dona do esquema), como o
/// operador faria; o administrador do teste não é dono do esquema.
async fn as_owner(fixture: &Fixture, sql: &'static str, id: Uuid) {
    let mut tx = fixture.admin.begin().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SET LOCAL ROLE {}",
        quoted_identifier(&fixture.owner_role)
    )))
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(sql).bind(id).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

/// Rodadas 6 e 7 da issue 10 (revisões 010-fix5, I1, e 010-fix6, I1): envio suspenso
/// por falhas do servidor sai da inspeção até o prazo fixo de 7 dias, conta nos envios em
/// andamento da pessoa, só volta por comando do operador (com a credencial de operação;
/// o papel de execução não lista nem retoma suspensos), pode ser descartado e, no fim do
/// prazo, volta à fila só para ser encerrado sem recusa do arquivo.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn held_uploads_count_wait_for_the_operator_and_expire() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Suspensa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = DocumentJobs::new(database.clone());
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let upload = open_upload(&mut tx, &a, None).await;
    let discarded = open_upload(&mut tx, &a, None).await;
    let hash = sha(90);
    assert_eq!(
        tx.document_uploads_pending(a.tenant, a.owner)
            .await
            .unwrap(),
        2
    );
    for id in [upload, discarded] {
        assert!(
            tx.document_upload_postpone(a.tenant, id, content(&hash), 0, 0, 4, Some(7 * 86_400))
                .await
                .unwrap()
        );
    }
    // Suspensos continuam contando no limite da pessoa.
    assert_eq!(
        tx.document_uploads_pending(a.tenant, a.owner)
            .await
            .unwrap(),
        2
    );
    tx.commit().await.unwrap();
    assert!(jobs.ready(10).await.unwrap().is_empty());
    let row = || {
        sqlx::query_as::<_, (String, i32, bool, f64, f64)>(
            "SELECT status, inspection_failures, inspection_held_at IS NOT NULL, extract(epoch FROM scan_available_at - clock_timestamp())::float8, extract(epoch FROM inspection_hold_deadline - clock_timestamp())::float8 FROM canteiro.document_uploads WHERE id=$1",
        )
        .bind(upload)
        .fetch_one(&fixture.admin)
    };
    let (status, failures, held, available, deadline) = row().await.unwrap();
    assert_eq!((status.as_str(), failures, held), ("quarantined", 4, true));
    let week = 7.0 * 86_400.0;
    assert!(deadline > week - 60.0 && deadline <= week, "{deadline}");
    assert!(
        (available - deadline).abs() < 1.0,
        "fora da fila até o prazo"
    );
    // Suspensão só em quarentena: o banco recusa outra situação com a marca.
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert_eq!(
        attempt(
            &mut tx,
            &format!(
                "UPDATE canteiro.document_uploads SET status='rejected', rejection='uninspectable', finished_at=clock_timestamp(), scan_available_at=NULL WHERE id='{upload}'"
            ),
        )
        .await
        .as_deref(),
        Some("23514")
    );
    drop(tx);
    // O papel de execução não tem mais a lista de suspensos de todas as empresas.
    let mut tx = jobs.begin(a.tenant).await.unwrap();
    assert!(
        sqlx::query("SELECT * FROM canteiro.document_inspections_held(10)")
            .execute(&mut *tx.tx)
            .await
            .is_err()
    );
    drop(tx);
    // A pessoa descarta um dos suspensos: sai da quarentena e do limite.
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        tx.document_upload_abandon(a.tenant, discarded)
            .await
            .unwrap()
    );
    assert!(
        !tx.document_upload_abandon(a.tenant, discarded)
            .await
            .unwrap()
    );
    assert_eq!(
        tx.document_uploads_pending(a.tenant, a.owner)
            .await
            .unwrap(),
        1
    );
    // Antes do prazo, o encerramento não acontece.
    assert!(
        !tx.document_upload_expire_held(a.tenant, upload)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    // Revisão 010-fix7 (m2): o papel de execução, com SQL direto, não retoma, não muda o
    // prazo, não encerra antes do prazo, não descarta o envio de outra pessoa e não
    // suspende uma quarentena comum sem as falhas do servidor.
    let regular = upload_in(&store, &a).await;
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        tx.document_upload_postpone(a.tenant, regular, content(&hash), 3600, 0, 0, None)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let intruder = person(&fixture, "intrusa").await;
    let finish = "status='{s}', inspection_held_at=NULL, scan_available_at=NULL, finished_at=clock_timestamp()";
    for (actor, sql, state) in [
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET inspection_held_at=NULL, inspection_failures=0, scan_available_at=clock_timestamp() WHERE id='{upload}'"
            ),
            Some("42501"),
        ),
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET inspection_hold_deadline=inspection_hold_deadline + interval '1 day' WHERE id='{upload}'"
            ),
            Some("42501"),
        ),
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET {} WHERE id='{upload}'",
                finish.replace("{s}", "expired")
            ),
            Some("42501"),
        ),
        (
            intruder,
            format!(
                "UPDATE canteiro.document_uploads SET {} WHERE id='{upload}'",
                finish.replace("{s}", "abandoned")
            ),
            Some("42501"),
        ),
        // A própria autora descarta (o caminho da aplicação).
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET {} WHERE id='{upload}'",
                finish.replace("{s}", "abandoned")
            ),
            None,
        ),
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET inspection_held_at=clock_timestamp(), inspection_hold_deadline=clock_timestamp()+interval '1 day', scan_available_at=clock_timestamp()+interval '1 day' WHERE id='{regular}'"
            ),
            Some("42501"),
        ),
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET inspection_failures=4, inspection_held_at=clock_timestamp(), inspection_hold_deadline=clock_timestamp()+interval '31 days', scan_available_at=clock_timestamp()+interval '31 days' WHERE id='{regular}'"
            ),
            Some("42501"),
        ),
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET inspection_failures=4, inspection_held_at=clock_timestamp(), inspection_hold_deadline=clock_timestamp(), scan_available_at=clock_timestamp() WHERE id='{regular}'"
            ),
            Some("42501"),
        ),
        (
            a.owner,
            format!(
                "UPDATE canteiro.document_uploads SET inspection_hold_deadline=clock_timestamp()+interval '1 day' WHERE id='{regular}'"
            ),
            Some("42501"),
        ),
    ] {
        let mut tx = scoped(&store, a.tenant, actor).await;
        assert_eq!(attempt(&mut tx, &sql).await.as_deref(), state, "{sql}");
        drop(tx);
    }
    // O serviço de tarefas (sem pessoa na sessão) também não descarta.
    let mut tx = jobs.begin(a.tenant).await.unwrap();
    assert_eq!(
        attempt(
            &mut tx,
            &format!(
                "UPDATE canteiro.document_uploads SET {} WHERE id='{upload}'",
                finish.replace("{s}", "abandoned")
            )
        )
        .await
        .as_deref(),
        Some("42501")
    );
    drop(tx);
    // Retomada pelo operador: motivo e operador obrigatórios, credencial de operação,
    // auditoria com origem de operação e o operador, aviso à pessoa (revisão 010-fix7,
    // m3). Empresa ou envio opcionais limitam o alcance.
    let resume = |operator: &'static str,
                  reason: &'static str,
                  company: Option<Uuid>,
                  only: Option<Uuid>| {
        let migrator = fixture.migrator.clone();
        async move {
            crate::documents::resume_held_inspections(
                &migrator,
                &crate::documents::ResumeRequest {
                    operator,
                    reason,
                    company,
                    upload: only,
                },
            )
            .await
        }
    };
    assert!(resume("Operação Fictícia", " ", None, None).await.is_err());
    assert!(resume(" ", "leitor reinstalado", None, None).await.is_err());
    let elsewhere = company(&fixture, "Outra empresa").await;
    assert_eq!(
        resume(
            "Operação Fictícia",
            "leitor reinstalado",
            Some(elsewhere.tenant),
            None
        )
        .await
        .unwrap(),
        0,
        "outra empresa"
    );
    assert_eq!(
        resume(
            "Operação Fictícia",
            "leitor reinstalado",
            None,
            Some(regular)
        )
        .await
        .unwrap(),
        0,
        "envio que não está suspenso"
    );
    assert_eq!(
        resume(
            "Operação Fictícia",
            "leitor reinstalado",
            Some(a.tenant),
            Some(upload)
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        resume("Operação Fictícia", "leitor reinstalado", None, None)
            .await
            .unwrap(),
        0
    );
    let (status, failures, held, available, after) = row().await.unwrap();
    assert_eq!((status.as_str(), failures, held), ("quarantined", 0, false));
    assert!(available <= 0.0);
    assert!(
        (after - deadline).abs() < 5.0,
        "o prazo da suspensão não recomeça"
    );
    assert_eq!(jobs.ready(10).await.unwrap(), vec![(a.tenant, upload)]);
    let recorded: (String, String, Option<String>, Option<String>, i64) = sqlx::query_as(
        "SELECT reason, origin, after->>'origem', after->>'operador', sequence FROM canteiro.audit_events WHERE tenant_id=$1 AND entity_id=$2 AND action='document_inspection_resumed'",
    )
    .bind(a.tenant)
    .bind(upload)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        (
            recorded.0.as_str(),
            recorded.1.as_str(),
            recorded.2.as_deref(),
            recorded.3.as_deref()
        ),
        (
            "leitor reinstalado",
            "migration",
            Some("canteiro-jobs --retomar-suspensos"),
            Some("Operação Fictícia")
        )
    );
    let notice: (String, String) = sqlx::query_as(
        "SELECT payload->>'topic', payload->>'recipient_id' FROM canteiro.outbox WHERE tenant_id=$1 AND dedup_key=$2",
    )
    .bind(a.tenant)
    .bind(format!("audit:{}:{}", recorded.4, a.owner))
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        notice,
        ("document_inspection_resumed".into(), a.owner.to_string())
    );
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let chain = tx.audit_verify(a.tenant).await.unwrap();
    assert_eq!(chain.first_break, None, "cadeia da auditoria íntegra");
    drop(tx);
    // Suspenso de novo: mantém o prazo original. Vencido o prazo, volta à fila só para o
    // encerramento como "não foi possível inspecionar" (expired com o conteúdo descrito).
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        tx.document_upload_postpone(a.tenant, upload, content(&hash), 0, 0, 4, Some(7 * 86_400))
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let (_, _, held, _, again) = row().await.unwrap();
    assert!(held && (again - deadline).abs() < 5.0, "{again} {deadline}");
    // Só a credencial de operação muda o prazo (revisão 010-fix7, m2).
    as_owner(&fixture, "UPDATE canteiro.document_uploads SET inspection_hold_deadline=clock_timestamp()-interval '1 second', scan_available_at=clock_timestamp()-interval '1 second' WHERE id=$1", upload).await;
    assert_eq!(
        resume("Operação Fictícia", "leitor reinstalado", None, None)
            .await
            .unwrap(),
        0,
        "o operador não retoma suspenso vencido"
    );
    assert_eq!(jobs.ready(10).await.unwrap(), vec![(a.tenant, upload)]);
    let mut tx = jobs.begin(a.tenant).await.unwrap();
    assert!(
        tx.document_upload_expire_held(a.tenant, upload)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let (status, sha_kept): (String, bool) = sqlx::query_as(
        "SELECT status, sha256 IS NOT NULL AND rejection IS NULL FROM canteiro.document_uploads WHERE id=$1",
    )
    .bind(upload)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert_eq!((status.as_str(), sha_kept), ("expired", true));
    assert!(jobs.ready(10).await.unwrap().is_empty());
    database.close().await;
    fixture.cleanup().await;
}

/// Rodada 8 da issue 10 (revisão 010-fix7, I1): a 0020 aplica sobre uma base que já tem
/// envios suspensos pela 0017. Os suspensos recebem o prazo de 7 dias contado da suspensão
/// registrada e saem da fila até esse prazo; o vencido volta só para ser encerrado.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn hold_migration_applies_over_uploads_already_held() {
    use sqlx::migrate::Migrator;
    use std::borrow::Cow;
    let fixture = Fixture::new().await;
    let partial = |count: usize| Migrator {
        migrations: Cow::Owned(MIGRATOR.migrations[..count].to_vec()),
        ignore_missing: MIGRATOR.ignore_missing,
        locking: MIGRATOR.locking,
        no_tx: MIGRATOR.no_tx,
        table_name: MIGRATOR.table_name.clone(),
        create_schemas: MIGRATOR.create_schemas.clone(),
    };
    let mut connection = PgConnection::connect_with(&fixture.migrator.options())
        .await
        .unwrap();
    sqlx::raw_sql("SET search_path = public")
        .execute(&mut connection)
        .await
        .unwrap();
    initialize_environment(&mut connection, DatabaseEnvironment::Test)
        .await
        .unwrap();
    // Base na versão 0019, com dois envios suspensos como a 0017 os deixava (fora da fila
    // sem prazo): um suspenso há 8 dias e outro há 1 dia.
    partial(19).run(&mut connection).await.unwrap();
    connection.close().await.unwrap();
    let a = company(&fixture, "Suspensa antes").await;
    let held = |days: i32| {
        let admin = fixture.admin.clone();
        let (tenant, scope, owner) = (a.tenant, a.scope, a.owner);
        async move {
            sqlx::query_scalar::<_, Uuid>("INSERT INTO canteiro.document_uploads (tenant_id, id, scope_id, title, category, description, created_by, original_name, declared_size, expires_at, status, received_size, sha256, media_type, scan_available_at, inspection_failures, inspection_held_at) VALUES ($1, gen_random_uuid(), $2, 'Memorial fictício', 'memorial', 'Envio fictício suspenso', $3, 'memorial.pdf', 100, clock_timestamp() + interval '1 hour', 'quarantined', 100, $4, 'application/pdf', 'infinity', 4, clock_timestamp() - make_interval(days => $5)) RETURNING id")
                .bind(tenant).bind(scope).bind(owner).bind(sha(70)).bind(days)
                .fetch_one(&admin).await.unwrap()
        }
    };
    let (old, recent) = (held(8).await, held(1).await);
    // Migração completa, como numa implantação: 0020 e as seguintes.
    migrate(
        &fixture.migrator,
        &fixture.runtime,
        DatabaseEnvironment::Test,
    )
    .await
    .expect("a 0020 aplica sobre envios já suspensos");
    for id in [old, recent] {
        let (deadline_ok, queue_ok, still_held): (bool, bool, bool) = sqlx::query_as(
            "SELECT inspection_hold_deadline = inspection_held_at + interval '7 days', scan_available_at = inspection_hold_deadline, inspection_held_at IS NOT NULL AND status='quarantined' FROM canteiro.document_uploads WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(deadline_ok && queue_ok && still_held, "{id}");
    }
    let validated: bool = sqlx::query_scalar(
        "SELECT convalidated FROM pg_constraint WHERE conname='document_uploads_inspection_hold_deadline'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(
        validated,
        "a restrição fica validada depois do preenchimento"
    );
    // O vencido entra na fila para ser encerrado; o recente continua fora até o prazo.
    let database = fixture.database(limits()).await;
    let jobs = DocumentJobs::new(database.clone());
    assert_eq!(jobs.ready(10).await.unwrap(), vec![(a.tenant, old)]);
    let mut tx = jobs.begin(a.tenant).await.unwrap();
    assert!(tx.document_upload_expire_held(a.tenant, old).await.unwrap());
    assert!(
        !tx.document_upload_expire_held(a.tenant, recent)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    assert!(jobs.ready(10).await.unwrap().is_empty());
    database.close().await;
    fixture.cleanup().await;
}

/// Rodada 6 da issue 10 (revisão 010-fix5, I3 e m6): cota de PDF da pessoa somando todas
/// as empresas, só da pessoa da sessão, e o momento real em que a próxima abertura cabe.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn pdf_quota_counts_the_person_in_every_company_and_tells_when() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Cota A").await;
    let b = company_of(&fixture, a.owner, "Cota B").await;
    let other = company(&fixture, "Cota de outra pessoa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let fill = |c: &Company, minutes_ago: i64| {
        let admin = fixture.admin.clone();
        let (tenant, scope, owner) = (c.tenant, c.scope, c.owner);
        async move {
            sqlx::query("INSERT INTO canteiro.document_uploads (tenant_id, id, scope_id, title, category, description, created_by, original_name, declared_size, status, expires_at, rejection, finished_at, created_at) VALUES ($1, gen_random_uuid(), $2, 'Envio antigo', 'memorial', 'Envio fictício anterior', $3, 'antigo.pdf', 100, 'rejected', clock_timestamp() + interval '1 hour', 'uninspectable', clock_timestamp(), clock_timestamp() - ($4::bigint * interval '1 minute'))")
                .bind(tenant).bind(scope).bind(owner).bind(minutes_ago).execute(&admin).await.unwrap();
        }
    };
    fill(&a, 50).await;
    fill(&a, 40).await;
    fill(&b, 30).await;
    fill(&b, 90).await; // fora da janela
    fill(&other, 10).await;
    let quotas = crate::documents::PdfQuotas {
        person: 10,
        company: 10,
        everywhere: 2,
    };
    let mut tx = scoped(&store, b.tenant, b.owner).await;
    let usage = tx
        .document_pdf_uploads_last_hour(b.tenant, b.owner, quotas)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(usage.person.0, 1, "na empresa B");
    assert_eq!(usage.company.0, 1);
    assert_eq!(usage.everywhere.0, 3, "A e B somadas, sem a outra pessoa");
    // Com cota 2 e 3 envios, a abertura volta quando o segundo mais antigo (40 min)
    // sair da janela: daqui a uns 20 minutos.
    let wait = usage.everywhere.1.unwrap() - chrono::Utc::now();
    assert!(
        (19 * 60..=20 * 60).contains(&wait.num_seconds()),
        "{wait:?}"
    );
    // A função conta só a pessoa da sessão: outra pessoa não vê a contagem desta.
    let mut tx = scoped(&store, other.tenant, other.owner).await;
    let theirs = tx
        .document_pdf_uploads_last_hour(other.tenant, other.owner, quotas)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(theirs.everywhere.0, 1);
    database.close().await;
    fixture.cleanup().await;
}
