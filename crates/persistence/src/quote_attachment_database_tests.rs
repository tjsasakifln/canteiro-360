use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    commercial::{CommercialKind, CommercialWrite},
};
use chrono::Duration as ChronoDuration;
use serde_json::json;

async fn transaction(store: &AuthStore, tenant: Uuid, actor: Uuid) -> AuthTransaction {
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(actor).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn private_quote_attachment_survives_generic_grants_and_old_tickets() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(TransactionLimits::default()).await;
    let store = AuthStore::new(database.clone());
    let [
        tenant,
        supplier,
        rival,
        buyer,
        outsider,
        work,
        contract,
        budget,
        quote,
        doc,
        session,
    ] = std::array::from_fn(|_| Uuid::new_v4());
    for user in [supplier, rival, buyer, outsider] {
        sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'test-only',true)")
            .bind(user).bind(format!("{user}@example.invalid")).execute(&fixture.admin).await.unwrap();
    }
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by,access_code_hash) VALUES($1,'Empresa fictícia',$2,$3)")
        .bind(tenant).bind(buyer).bind([9_u8;32].as_slice()).execute(&fixture.admin).await.unwrap();
    for user in [supplier, rival, buyer, outsider] {
        sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'member')")
            .bind(tenant).bind(user).execute(&fixture.admin).await.unwrap();
    }
    for (id, kind, parent) in [
        (work, "work", None),
        (contract, "contract", Some(work)),
        (budget, "budget", Some(contract)),
    ] {
        sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES($1,$2,$3,'Escopo de teste',$4,$5)")
            .bind(tenant).bind(id).bind(kind).bind(parent).bind(buyer).execute(&fixture.admin).await.unwrap();
    }
    // O concorrente recebe até mesmo vínculo interno neste teste, para provar
    // que o isolamento comercial continua prevalecendo sobre a concessão.
    for user in [rival, buyer] {
        sqlx::query("INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by) VALUES($1,$2,$3,$4,'budgeter',ARRAY['view'],0,clock_timestamp()-interval '1 hour',$4)")
            .bind(tenant).bind(Uuid::new_v4()).bind(budget).bind(user).execute(&fixture.admin).await.unwrap();
    }
    let mut seed = fixture.admin.begin().await.unwrap();
    sqlx::query("INSERT INTO canteiro.documents(tenant_id,id,scope_id,active_version,created_by) VALUES($1,$2,$3,2,$4)")
        .bind(tenant).bind(doc).bind(work).bind(supplier).execute(&mut *seed).await.unwrap();
    let hash = "a".repeat(64);
    for (version, content) in [
        (1_i64, b"versao-um".as_slice()),
        (2, b"versao-dois".as_slice()),
    ] {
        sqlx::query("INSERT INTO canteiro.document_versions(tenant_id,document_id,version,sha256,content,content_type,file_name,description,category,created_by,scanner) VALUES($1,$2,$3,$4,$5,'text/plain; charset=utf-8','proposta.txt','Documento de teste','contractual',$6,'clamav-instream')")
            .bind(tenant).bind(doc).bind(version).bind(&hash).bind(content).bind(supplier).execute(&mut *seed).await.unwrap();
    }
    sqlx::query("INSERT INTO canteiro.document_signatures(tenant_id,document_id,version,sha256,evidence_key,signer,signed_at,evidence,actor_id) VALUES($1,$2,1,$3,$4,'Assinatura fictícia',clock_timestamp(),'Evidência fictícia',$5)")
        .bind(tenant).bind(doc).bind(&hash).bind([13_u8;32].as_slice()).bind(supplier).execute(&mut *seed).await.unwrap();
    sqlx::query("INSERT INTO canteiro_auth.sessions(id,token_hash,user_id,password_version,stage,expires_at) VALUES($1,$2,$3,1,'authenticated',clock_timestamp()+interval '1 hour')")
        .bind(session).bind([11_u8;32].as_slice()).bind(rival).execute(&mut *seed).await.unwrap();
    seed.commit().await.unwrap();

    let request = json!({"invitations":[{"actor_id":supplier},{"actor_id":rival}]});
    let payload = json!({"request":request,"proposals":[]}).to_string();
    let mut create = transaction(&store, tenant, buyer).await;
    assert!(
        create
            .commercial_write(&CommercialWrite {
                tenant,
                kind: CommercialKind::Quote,
                scope: budget,
                id: quote,
                expected: None,
                actor: buyer,
                operation_key: Uuid::new_v4(),
                fingerprint: &[17; 32],
                reason: "Criar solicitação fictícia",
                action: "create_quote",
                payload: &payload,
                contract_number: None,
            })
            .await
            .unwrap()
            .is_some()
    );
    create.commit().await.unwrap();

    let ticket_hash = [19_u8; 32];
    let mut prior = transaction(&store, tenant, rival).await;
    assert!(
        prior
            .document_version(tenant, doc, 1)
            .await
            .unwrap()
            .is_some()
    );
    let expiry = prior.now().await.unwrap() + ChronoDuration::minutes(5);
    prior
        .issue_document_ticket(tenant, &ticket_hash, doc, 1, session, rival, expiry, false)
        .await
        .unwrap();
    assert!(
        !prior
            .commercial_protect_attachment(tenant, doc, 1, supplier)
            .await
            .unwrap()
    );
    assert!(
        !prior
            .commercial_protect_attachment(tenant, doc, 1, rival)
            .await
            .unwrap()
    );
    prior.commit().await.unwrap();

    let mut submit = transaction(&store, tenant, supplier).await;
    assert!(
        submit
            .commercial_protect_attachment(tenant, doc, 1, supplier)
            .await
            .unwrap()
    );
    assert!(
        submit
            .commercial_protect_attachment(tenant, doc, 1, supplier)
            .await
            .unwrap()
    );
    let payload = json!({"request":request,"proposals":[{
        "supplier":{"actor_id":supplier},"terms":{"attachments":[{"document_id":doc,"version":"1"}]}
    }]})
    .to_string();
    assert!(
        submit
            .commercial_write(&CommercialWrite {
                tenant,
                kind: CommercialKind::Quote,
                scope: budget,
                id: quote,
                expected: Some(1),
                actor: supplier,
                operation_key: Uuid::new_v4(),
                fingerprint: &[23; 32],
                reason: "Enviar proposta fictícia",
                action: "submit_proposal",
                payload: &payload,
                contract_number: None,
            })
            .await
            .unwrap()
            .is_some()
    );
    submit.commit().await.unwrap();

    let mut competitor = transaction(&store, tenant, rival).await;
    sqlx::query("SELECT set_config('canteiro.quote_attachment_read',$1,true)")
        .bind(format!("{tenant}:{doc}:1"))
        .execute(&mut *competitor.tx)
        .await
        .unwrap();
    assert!(
        competitor
            .document_metadata(tenant, work, None)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        competitor
            .document_signatures(tenant, doc, 1)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        competitor
            .document_ticket(tenant, &ticket_hash, session, rival)
            .await
            .unwrap()
            .is_none()
    );
    for version in [1, 2] {
        assert!(
            competitor
                .document_version(tenant, doc, version)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(
        competitor
            .commercial_attachment_for_buyer(tenant, budget, quote, doc, 1)
            .await
            .unwrap()
            .is_none()
    );
    competitor.commit().await.unwrap();

    let mut staff = transaction(&store, tenant, buyer).await;
    assert!(
        staff
            .document_version(tenant, doc, 1)
            .await
            .unwrap()
            .is_none()
    );
    let approved = staff
        .commercial_attachment_for_buyer(tenant, budget, quote, doc, 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(approved.content, b"versao-um");
    assert_eq!(approved.created_by, supplier);
    assert!(
        staff
            .commercial_attachment_for_buyer(tenant, budget, quote, doc, 2)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        staff
            .commercial_attachment_for_buyer(tenant, budget, Uuid::new_v4(), doc, 1)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        staff
            .commercial_attachment_for_buyer(tenant, work, quote, doc, 1)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        staff
            .document_version(tenant, doc, 1)
            .await
            .unwrap()
            .is_none()
    );
    staff.commit().await.unwrap();

    let mut unprivileged = transaction(&store, tenant, outsider).await;
    assert!(
        unprivileged
            .commercial_attachment_for_buyer(tenant, budget, quote, doc, 1)
            .await
            .unwrap()
            .is_none()
    );
    unprivileged.commit().await.unwrap();
    let mut author = transaction(&store, tenant, supplier).await;
    assert_eq!(
        author
            .document_metadata(tenant, work, None)
            .await
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        author
            .document_signatures(tenant, doc, 1)
            .await
            .unwrap()
            .len(),
        1
    );
    author.commit().await.unwrap();
    drop(store);
    database.close().await;
    fixture.cleanup().await;
}
