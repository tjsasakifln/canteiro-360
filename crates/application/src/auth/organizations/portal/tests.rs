//! #58 contra PostgreSQL real: isolamento entre fornecedores, prazo e aceite.
use super::{
    Fixture, Person,
    contract_start_tests::{accepted_pdf, scoped_grant},
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{portal::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion, TenantId, measurement_review::EvidenceDocument, portal::*,
};
use uuid::Uuid;

struct Desk<'a> {
    f: &'a Fixture,
    x: &'a FinalFixture,
    supplier: ReliabilityScope,
    today: CivilDate,
}

fn uid(p: &Person) -> EntityId {
    EntityId::from_uuid(p.id).unwrap()
}

impl<'a> Desk<'a> {
    async fn new(f: &'a Fixture, x: &'a FinalFixture) -> Desk<'a> {
        scoped_grant(
            f,
            TenantId::from_uuid(x.graph.tenant).unwrap(),
            &x.graph.owner,
            &x.graph.owner,
            x.graph.work,
            ("manager", &["view", "manage_portfolio"][..], 0),
        )
        .await;
        let scope = f.current_scope(&x.graph.supplier).await;
        let today: time::Date =
            sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE")
                .fetch_one(&f.admin)
                .await
                .unwrap();
        Desk {
            f,
            x,
            supplier: ReliabilityScope {
                organization_id: scope.organization_id,
                context_version: scope.context_version,
            },
            today: CivilDate::from_naive_date(today).unwrap(),
        }
    }
    fn a(&self) -> (&Person, &ReliabilityScope) {
        (&self.x.graph.supplier, &self.supplier)
    }
    fn b(&self) -> (&Person, &ReliabilityScope) {
        (&self.x.approvals[1].0, &self.x.approvals[1].1)
    }
    async fn file(&self, label: &str) -> EvidenceDocument {
        let g = &self.x.graph;
        EvidenceDocument {
            id: accepted_pdf(
                self.f,
                TenantId::from_uuid(g.tenant).unwrap(),
                &g.owner,
                g.work,
                label,
                "technical",
            )
            .await,
            version: EntityVersion::INITIAL,
        }
    }
    async fn manage(
        &self,
        who: (&Person, &ReliabilityScope),
        key: Uuid,
        change: ShareChange,
    ) -> Result<PortalReceipt, AuthError> {
        self.f
            .service
            .share_execute(
                &who.0.token,
                ShareCommand {
                    context: who.1.clone(),
                    operation_key: key.to_string(),
                    reason: "Entrega de ensaio".into(),
                    change,
                },
            )
            .await
    }
    fn sharing(
        &self,
        to: &Person,
        purpose: SharePurpose,
        title: &str,
        document: Option<EvidenceDocument>,
    ) -> ShareChange {
        ShareChange::Share {
            scope: self.x.graph.work,
            recipient: uid(to),
            input: ShareInput {
                purpose,
                title: title.into(),
                message: "Confira e responda até o prazo".into(),
                expires_on: self.today,
            },
            document,
        }
    }
    async fn share(
        &self,
        to: &Person,
        purpose: SharePurpose,
        title: &str,
        document: Option<EvidenceDocument>,
    ) -> EntityId {
        self.manage(
            (&self.x.graph.owner, &self.x.owner_context),
            Uuid::new_v4(),
            self.sharing(to, purpose, title, document),
        )
        .await
        .unwrap()
        .id
    }
    async fn answer(
        &self,
        who: (&Person, &ReliabilityScope),
        share: EntityId,
        key: Uuid,
        answer: PortalAnswer,
    ) -> Result<PortalReceipt, AuthError> {
        self.f
            .service
            .portal_execute(
                &who.0.token,
                PortalCommand {
                    context: who.1.clone(),
                    share,
                    operation_key: key.to_string(),
                    reason: "Conferido na obra".into(),
                    answer,
                },
            )
            .await
    }
    async fn inbox(&self, who: &Person) -> PortalPage {
        self.f
            .service
            .portal_page(&who.token, None, None)
            .await
            .unwrap()
    }
    async fn open(&self, who: &Person, share: EntityId) -> Result<String, AuthErrorKind> {
        self.f
            .service
            .portal_file(&who.token, share)
            .await
            .map(|d| d.sha256)
            .map_err(|e| e.kind())
    }
    async fn sent(&self) -> Vec<ShareView> {
        self.f
            .service
            .share_page(&self.x.graph.owner.token, None, Some(self.x.graph.work))
            .await
            .unwrap()
            .detail
            .unwrap()
            .shares
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn each_recipient_sees_only_the_own_item_until_it_is_revoked_or_expires() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let d = Desk::new(&f, &x).await;
    let plan = d.file("Planta do fornecedor A").await;
    let first = d
        .share(d.a().0, SharePurpose::View, "Planta para A", Some(plan))
        .await;
    let second = d
        .share(d.b().0, SharePurpose::Propose, "Pedido para B", None)
        .await;

    // Cada pessoa recebe só o próprio item, sem saber quem mais participa.
    let inbox = d.inbox(d.a().0).await;
    assert_eq!(inbox.items.len(), 1);
    let json = serde_json::to_string(&inbox).unwrap();
    assert!(json.contains("Planta para A"));
    assert!(!json.contains("Pedido para B") && !json.contains(&d.b().0.email));
    assert!(inbox.items[0].recipient.is_none());
    assert_eq!(d.open(d.b().0, first).await, Err(AuthErrorKind::Forbidden));
    assert!(
        f.service
            .portal_page(&d.a().0.token, None, Some(second))
            .await
            .is_err()
    );
    assert_eq!(
        d.answer(
            d.a(),
            second,
            Uuid::new_v4(),
            PortalAnswer::Propose {
                input: Proposal {
                    description: "Proposta indevida".into(),
                    days: 5,
                    amount: None
                }
            }
        )
        .await
        .unwrap_err()
        .kind(),
        AuthErrorKind::Forbidden
    );

    // Quem compartilha vê a abertura. Quem recebe não vê o registro de origem.
    let sha = d.open(d.a().0, first).await.unwrap();
    let sent = d.sent().await;
    let seen = sent.iter().find(|s| s.id == first).unwrap();
    assert_eq!(seen.document.as_ref().unwrap().sha256, sha);
    assert_eq!(seen.events[0].kind, PortalEventKind::Opened);
    assert_eq!(seen.recipient.as_deref(), Some(d.a().0.email.as_str()));

    // Quem recebe não compartilha adiante, nem consulta o que foi enviado.
    let onward = d.sharing(d.b().0, SharePurpose::View, "Repasse", Some(plan));
    assert_eq!(
        d.manage(d.a(), Uuid::new_v4(), onward)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    assert!(
        f.service
            .share_page(&d.b().0.token, None, Some(x.graph.work))
            .await
            .is_err()
    );

    let owner = (&x.graph.owner, &x.owner_context);
    d.manage(owner, Uuid::new_v4(), ShareChange::Revoke { share: first })
        .await
        .unwrap();
    assert_eq!(d.open(d.a().0, first).await, Err(AuthErrorKind::Forbidden));
    assert!(d.inbox(d.a().0).await.items.is_empty());
    assert!(
        d.manage(owner, Uuid::new_v4(), ShareChange::Revoke { share: first })
            .await
            .is_err()
    );

    // O prazo vale na leitura. A linha é imutável, então o ensaio a grava vencida.
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("ALTER TABLE canteiro.portal_shares DISABLE TRIGGER USER")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.portal_shares SET expires_on=expires_on-1 WHERE id=$1")
        .bind(second.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE canteiro.portal_shares ENABLE TRIGGER USER")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(d.inbox(d.b().0).await.items.is_empty());
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn accepting_seals_the_exact_file_once_and_grants_no_role() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let d = Desk::new(&f, &x).await;
    let plan = d.file("Projeto para aceite").await;
    let grants = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM canteiro.access_grants")
            .fetch_one(&f.admin)
            .await
            .unwrap()
    };
    let before = grants().await;
    let share = d
        .share(d.b().0, SharePurpose::Accept, "Projeto R00", Some(plan))
        .await;

    // Duas respostas ao mesmo tempo: só uma vale.
    let (one, two) = tokio::join!(
        d.answer(d.b(), share, Uuid::new_v4(), PortalAnswer::Accept),
        d.answer(d.b(), share, Uuid::new_v4(), PortalAnswer::Decline)
    );
    assert_eq!(usize::from(one.is_ok()) + usize::from(two.is_ok()), 1);
    let sent = d.sent().await;
    let item = sent.iter().find(|s| s.id == share).unwrap();
    assert_eq!(item.events.len(), 1);
    assert_eq!(
        item.events[0].body["sha256"],
        item.document.as_ref().unwrap().sha256.as_str()
    );
    assert_eq!(grants().await, before);
    assert!(
        f.service
            .share_page(&d.b().0.token, None, Some(x.graph.work))
            .await
            .is_err()
    );

    // Repetir o mesmo envio não duplica. A chave não serve para outro conteúdo.
    let key = Uuid::new_v4();
    let offer = d
        .share(d.a().0, SharePurpose::Propose, "Calçada", None)
        .await;
    let propose = |days| PortalAnswer::Propose {
        input: Proposal {
            description: "Refazer a calçada".into(),
            days,
            amount: Some("1500.00".parse().unwrap()),
        },
    };
    assert!(
        !d.answer(d.a(), offer, key, propose(10))
            .await
            .unwrap()
            .repeated
    );
    assert!(
        d.answer(d.a(), offer, key, propose(10))
            .await
            .unwrap()
            .repeated
    );
    assert_eq!(
        d.answer(d.a(), offer, key, propose(11))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );
    assert!(
        d.answer(d.a(), offer, Uuid::new_v4(), PortalAnswer::Accept)
            .await
            .is_err()
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn an_upload_request_accepts_one_new_file_and_ends_with_the_share() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let d = Desk::new(&f, &x).await;
    let share = d
        .share(d.a().0, SharePurpose::Upload, "Certidão", None)
        .await;
    let send = |key: Uuid| {
        f.service.portal_upload(
            &d.a().0.token,
            d.a().1,
            share,
            Box::leak(key.to_string().into_boxed_str()),
            "Certidão da empresa",
            ("certidao.txt".into(), b"certidao de ensaio".to_vec()),
        )
    };
    let key = Uuid::new_v4();
    assert!(!send(key).await.unwrap().repeated);
    assert!(send(key).await.unwrap().repeated);
    let sent = d.sent().await;
    let events = &sent.iter().find(|s| s.id == share).unwrap().events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].body["file_name"], "certidao.txt");
    assert!(
        events[0].body["status"]
            .as_str()
            .unwrap()
            .contains("verificação")
    );
    let scope: Uuid =
        sqlx::query_scalar("SELECT scope_id FROM canteiro.document_uploads WHERE id=$1")
            .bind(
                events[0].body["upload"]
                    .as_str()
                    .unwrap()
                    .parse::<Uuid>()
                    .unwrap(),
            )
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(scope, x.graph.work.as_uuid());

    // O pedido de envio não abre os documentos do registro.
    let context = f.service.documents_context(&d.a().0.token).await.unwrap();
    assert!(
        !serde_json::to_string(&context)
            .unwrap()
            .contains(&x.graph.work.to_string())
    );
    d.manage(
        (&x.graph.owner, &x.owner_context),
        Uuid::new_v4(),
        ShareChange::Revoke { share },
    )
    .await
    .unwrap();
    assert!(send(Uuid::new_v4()).await.is_err());
}

// Regressões da revisão independente das etapas #50 a #59.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn a_guest_only_uploads_through_the_item() {
    use canteiro_contracts::documents::*;
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let d = Desk::new(&f, &x).await;
    let share = d
        .share(d.a().0, SharePurpose::Upload, "Certidão", None)
        .await;
    let sent = f
        .service
        .document_upload_new(
            &d.a().0.token,
            UploadDocument {
                scope: DocumentScope {
                    organization_id: d.a().1.organization_id.clone(),
                    context_version: d.a().1.context_version,
                    scope_id: x.graph.work.to_string(),
                },
                operation_key: Uuid::new_v4().to_string(),
                document_id: None,
                expected_version: 0,
                file_name: "outro.txt".into(),
                description: "Sem passar pelo item".into(),
                category: "evidence".into(),
                content_base64: "Y29udGV1ZG8=".into(),
            },
        )
        .await;
    assert!(sent.is_err());
    let events = d
        .sent()
        .await
        .into_iter()
        .find(|s| s.id == share)
        .unwrap()
        .events
        .len();
    assert_eq!(events, 0);
}
