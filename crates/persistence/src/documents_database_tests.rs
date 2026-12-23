//! Documentos com papel SQL real: isolamento por empresa, versões definitivas,
//! coerência entre envio e versão, concorrência na versão ativa e fila de verificação.
use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    documents::{DocumentJobs, NewDocument, NewSignature, NewUpload, NewVersion, ReceivedContent},
};

const TABLES: [&str; 4] = [
    "document_uploads",
    "documents",
    "document_versions",
    "document_signatures",
];

struct Company {
    tenant: Uuid,
    owner: Uuid,
    scope: Uuid,
}

struct Accepted {
    document: Uuid,
    version: Uuid,
    sha: Vec<u8>,
}

async fn person(fixture: &Fixture, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid"))
        .execute(&fixture.admin).await.unwrap();
    id
}

async fn company(fixture: &Fixture, label: &str) -> Company {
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

async fn accept_first(store: &AuthStore, company: &Company, seed: u8) -> Accepted {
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
        tx.document_upload_postpone(a.tenant, upload, content(&hash), 30, 1, 0, false)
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
        tx.document_upload_postpone(a.tenant, upload, content(&hash), 0, 99, 0, false)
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
    assert!(api.acquire(a.tenant, a1, first).await.unwrap());
    // Mesmo identificador continua com as vagas; outro envio da mesma empresa espera.
    assert!(api.acquire(a.tenant, a1, first).await.unwrap());
    assert!(!worker.acquire(a.tenant, a2, second).await.unwrap());
    // Mesma pessoa em outra empresa espera, e a vaga da outra empresa não fica presa.
    assert!(!worker.acquire(b.tenant, b1, second).await.unwrap());
    assert_eq!(held("document_inspection_slots", b.tenant).await, 0);
    // Outra pessoa em outra empresa não espera.
    assert!(worker.acquire(c.tenant, c1, third).await.unwrap());
    // Envio de outra empresa não pega vaga nenhuma na empresa da sessão.
    assert!(!worker.acquire(a.tenant, b1, Uuid::new_v4()).await.unwrap());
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
    assert!(worker.acquire(b.tenant, b1, second).await.unwrap());
    // Vaga vencida da pessoa (processo que caiu) é tomada em outra empresa.
    sqlx::query("UPDATE canteiro.document_inspection_person_slots SET held_until=clock_timestamp()-interval '1 second'")
        .execute(&fixture.admin).await.unwrap();
    assert!(api.acquire(a.tenant, a1, first).await.unwrap());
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

/// Rodada 6 da issue 10 (revisão 010-fix5, I1): envio suspenso por falhas do servidor
/// sai da fila, não ocupa vaga da pessoa e volta para a fila sem falhas acumuladas.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn held_uploads_leave_the_queue_and_the_person_limit() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Suspensa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = DocumentJobs::new(database.clone());
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let upload = open_upload(&mut tx, &a, None).await;
    let hash = sha(90);
    assert_eq!(
        tx.document_uploads_pending(a.tenant, a.owner)
            .await
            .unwrap(),
        1
    );
    assert!(
        tx.document_upload_postpone(a.tenant, upload, content(&hash), 0, 0, 4, true)
            .await
            .unwrap()
    );
    assert_eq!(
        tx.document_uploads_pending(a.tenant, a.owner)
            .await
            .unwrap(),
        0
    );
    tx.commit().await.unwrap();
    assert!(jobs.ready(10).await.unwrap().is_empty());
    assert_eq!(jobs.held(10).await.unwrap(), vec![(a.tenant, upload)]);
    let row = || {
        sqlx::query_as::<_, (String, i32, bool, bool)>(
            "SELECT status, inspection_failures, inspection_held_at IS NOT NULL, scan_available_at = 'infinity' FROM canteiro.document_uploads WHERE id=$1",
        )
        .bind(upload)
        .fetch_one(&fixture.admin)
    };
    assert_eq!(row().await.unwrap(), ("quarantined".into(), 4, true, true));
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
    let mut tx = jobs.begin(a.tenant).await.unwrap();
    let resumed = tx.document_upload_resume(a.tenant, upload).await.unwrap();
    assert!(resumed.is_some_and(|u| !u.inspection_held && u.inspection_failures == 0));
    assert!(
        tx.document_upload_resume(a.tenant, upload)
            .await
            .unwrap()
            .is_none()
    );
    tx.commit().await.unwrap();
    assert_eq!(
        row().await.unwrap(),
        ("quarantined".into(), 0, false, false)
    );
    assert_eq!(jobs.ready(10).await.unwrap(), vec![(a.tenant, upload)]);
    assert!(jobs.held(10).await.unwrap().is_empty());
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
