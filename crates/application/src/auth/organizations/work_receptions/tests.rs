//! #48 e #49 contra PostgreSQL real, com e sem medição final.
use super::{
    Fixture,
    finance_tests::seed_finance,
    formal_amendments_tests::pdf,
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    measurement_book::{BookFormat, BookPayment, BookRequest, BookRevision},
    work_receptions::*,
};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion, calendar::execution_end, contracts::ExecutionState,
    decimal::Money, finance::OriginKind, measurement_finalization::ReleaseStatus,
    measurement_records::MeasurementPurpose, work_reception::*,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}

struct Delivery<'a> {
    f: &'a Fixture,
    x: &'a FinalFixture,
}

impl Delivery<'_> {
    async fn page(&self) -> ReceptionDetail {
        self.f
            .service
            .reception_page(
                &self.x.graph.owner.token,
                None,
                Some((self.x.graph.contract, self.x.graph.work)),
            )
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn command(&self, change: ReceptionChange) -> ReceptionCommand {
        ReceptionCommand {
            context: self.x.owner_context.clone(),
            contract: self.x.graph.contract,
            work: self.x.graph.work,
            expected_version: self.page().await.version,
            operation_key: Uuid::new_v4().to_string(),
            reason: "Vistoria de ensaio registrada".into(),
            change,
        }
    }
    async fn run(&self, change: ReceptionChange) -> Result<EntityId, AuthError> {
        let command = self.command(change).await;
        self.f
            .service
            .reception_execute(&self.x.graph.owner.token, command)
            .await
            .map(|r| r.id)
    }
    async fn refused(&self, change: ReceptionChange) -> String {
        let error = self.run(change).await.unwrap_err();
        assert!(
            matches!(
                error.kind(),
                AuthErrorKind::InvalidInput | AuthErrorKind::Conflict
            ),
            "{error:?}"
        );
        error.message().to_owned()
    }
    async fn provisional(&self, on: CivilDate) -> ReceptionChange {
        ReceptionChange::Provisional {
            completion: self.page().await.completion.unwrap(),
            on,
            document: pdf(self.f, self.x, self.x.graph.contract, "Termo assinado").await,
            signed: true,
            representatives: people(),
        }
    }
    async fn definitive(&self, on: CivilDate) -> ReceptionChange {
        let file = pdf(self.f, self.x, self.x.graph.work, "Documento de entrega").await;
        ReceptionChange::Definitive {
            on,
            document: file,
            signed: true,
            representatives: people(),
            documents: DeliveryDocumentKind::ALL
                .into_iter()
                .map(|kind| {
                    (
                        kind,
                        if kind == DeliveryDocumentKind::OccupancyPermit {
                            DeliveryDocumentInput::NotApplicable {
                                reason: "Intervenção sem alteração de área".into(),
                                decided_by: "Responsável técnico de ensaio".into(),
                            }
                        } else {
                            DeliveryDocumentInput::Attached { document: file }
                        },
                    )
                })
                .collect(),
            warranties: vec![Warranty {
                component: "Impermeabilização".into(),
                responsible: "Executora de ensaio".into(),
                basis: "Cláusula contratual de ensaio".into(),
                starts_on: on,
                ends_on: execution_end(on, 365).unwrap(),
            }],
            pending: vec![PendingItem {
                description: "Refazer rejunte".into(),
                responsible: "Executora de ensaio".into(),
                due_on: execution_end(on, 10).unwrap(),
            }],
            observations: String::new(),
        }
    }
}

fn people() -> Vec<Representative> {
    ["Contratante", "Executora"]
        .map(|role| Representative {
            name: format!("Pessoa da {role}"),
            role: role.into(),
        })
        .to_vec()
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn final_measurement_waits_for_the_signed_term_of_its_own_version() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let d = Delivery { f: &f, x: &x };
    let fin = seed_finance(&f, &x).await;
    let next = execution_end(g.day, 1).unwrap();

    // Final com saldo remanescente não simula 100%.
    let (target, version) = x.ready(&f, next, MeasurementPurpose::Final, "60").await;
    assert!(d.page().await.completion.is_none());
    let receipt = x.consolidate(&f, target, version).await;
    let page = d.page().await;
    assert_eq!(page.contract_state, ExecutionState::Completed);
    let done = page.completion.unwrap();
    assert_eq!(done.scope_balance, money("400"));
    let release = ReceptionChange::Release {
        finalization: receipt.finalization,
    };
    d.refused(release.clone()).await;

    let early = d.provisional(g.day).await;
    d.refused(early).await;
    let mut unsigned = d.provisional(next).await;
    if let ReceptionChange::Provisional { signed, .. } = &mut unsigned {
        *signed = false;
    }
    d.refused(unsigned).await;
    let mut other = d.provisional(next).await;
    if let ReceptionChange::Provisional { completion, .. } = &mut other {
        completion.reference = CompletionReference::FinalMeasurement {
            finalization: receipt.finalization,
            measurement: target.measurement,
            version: EntityVersion::new(receipt.version.get() + 1).unwrap(),
        };
    }
    d.refused(other).await;
    d.refused(d.definitive(next).await).await;

    let change = d.provisional(next).await;
    let command = d.command(change).await;
    let owner = &g.owner.token;
    let (a, b) = tokio::join!(
        f.service.reception_execute(owner, command.clone()),
        f.service.reception_execute(owner, command),
    );
    assert_ne!(a.unwrap().repeated, b.unwrap().repeated);
    // O termo não substitui a aprovação do valor.
    d.refused(release.clone()).await;
    d.run(ReceptionChange::CancelProvisional).await.unwrap();
    let change = d.provisional(next).await;
    d.run(change).await.unwrap();
    let approved = x.approve(&f, target, &receipt).await;
    assert_eq!(approved.release, ReleaseStatus::AwaitingReception);
    assert!(
        fin.detail()
            .await
            .origins
            .iter()
            .all(|o| o.kind != OriginKind::Measurement)
    );
    assert_eq!(
        f.service
            .reception_execute(&g.supplier.token, d.command(release.clone()).await)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    d.run(release.clone()).await.unwrap();
    d.refused(release).await;
    let page = d.page().await;
    assert_eq!(
        page.final_measurement.unwrap().release,
        ReleaseStatus::Released
    );
    assert_eq!(page.financial.unwrap().to_invoice, money("600"));
    let origin = fin.origin(OriginKind::Measurement).await;
    assert_eq!(origin.open, money("600"));
    // O cálculo definitivo também reconhece a liberação feita aqui.
    let shown = f
        .service
        .measurement_final_page(
            owner,
            canteiro_contracts::measurement_finalization::FinalizationQuery {
                work: Some(target.work),
                contract: Some(target.contract),
                measurement: Some(target.measurement),
                version: None,
            },
        )
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(shown.release, ReleaseStatus::Released);
    assert!(!shown.can_reopen);
    // Um caderno pedido depois da liberação sai com a solicitação de pagamento.
    let revision = BookRevision {
        target,
        version: receipt.version,
    };
    let book = f
        .service
        .measurement_book_request(
            owner,
            BookRequest {
                context: x.owner_context.clone(),
                revision,
                retry_of: None,
                operation_key: Uuid::new_v4().to_string(),
            },
        )
        .await
        .unwrap();
    assert_eq!(book.payment, BookPayment::Released);
    assert!(
        crate::measurement_book::run_next(&f.database)
            .await
            .unwrap()
    );
    f.service
        .measurement_book_download(owner, revision, book.id, BookFormat::Pdf)
        .await
        .unwrap();
    let message = d.refused(ReceptionChange::CancelProvisional).await;
    assert!(message.contains("liberada"));
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn fully_measured_work_closes_without_new_charge_and_keeps_open_balances() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let d = Delivery { f: &f, x: &x };
    let next = execution_end(g.day, 1).unwrap();
    d.refused(ReceptionChange::Close { completed_on: next })
        .await;
    let (target, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "100").await;
    let receipt = x.consolidate(&f, target, version).await;
    x.approve(&f, target, &receipt).await;
    let fin = seed_finance(&f, &x).await;
    let origin = fin.origin(OriginKind::Measurement).await;
    let due = execution_end(g.day, 30).unwrap();
    let title = fin
        .run(fin.issue(origin.id, "500", due, vec![]))
        .await
        .unwrap();

    let future = execution_end(g.day, 20).unwrap();
    d.refused(ReceptionChange::Close {
        completed_on: future,
    })
    .await;
    d.run(ReceptionChange::Close { completed_on: next })
        .await
        .unwrap();
    d.refused(ReceptionChange::Close { completed_on: next })
        .await;
    let page = d.page().await;
    assert_eq!(page.contract_state, ExecutionState::Completed);
    let completion = page.completion.unwrap();
    assert!(completion.scope_balance.value().is_zero());
    assert_eq!(completion.completed_on, next);
    // Encerrar não fabrica medição, parcela ou baixa.
    let measured: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.measurement_records WHERE tenant_id=$1")
            .bind(g.tenant)
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(measured, 1);
    let balance = page.financial.unwrap();
    assert_eq!(
        (balance.to_invoice, balance.open),
        (money("500"), money("500"))
    );

    d.refused(d.provisional(g.day).await).await;
    let change = d.provisional(next).await;
    d.run(change).await.unwrap();
    d.refused(d.definitive(g.day).await).await;
    let mut missing = d.definitive(next).await;
    if let ReceptionChange::Definitive { documents, .. } = &mut missing {
        documents.pop();
    }
    d.refused(missing).await;
    let mut unfounded = d.definitive(next).await;
    if let ReceptionChange::Definitive { documents, .. } = &mut unfounded {
        documents[1].1 = DeliveryDocumentInput::NotApplicable {
            reason: String::new(),
            decided_by: "Alguém".into(),
        };
    }
    d.refused(unfounded).await;
    let change = d.definitive(next).await;
    d.run(change).await.unwrap();

    let message = d.refused(ReceptionChange::CancelProvisional).await;
    assert!(message.contains("definitivo") && message.contains(&next.to_string()[..4]));
    // O banco também protege o termo que sustenta o definitivo.
    let direct = sqlx::query("DELETE FROM canteiro.work_receptions WHERE tenant_id=$1")
        .bind(g.tenant)
        .execute(&f.admin)
        .await;
    assert!(direct.is_err());

    let page = d.page().await;
    let balance = page.financial.unwrap();
    assert_eq!(
        (balance.to_invoice, balance.open),
        (money("500"), money("500"))
    );
    assert_eq!(fin.title(title).await.settled, money("0"));
    let record = page.definitive.unwrap().record;
    assert_eq!((record.documents.len(), record.warranties.len()), (5, 1));

    let item = record.pending[0].id;
    d.run(ReceptionChange::PendingDone { item, on: next })
        .await
        .unwrap();
    d.refused(ReceptionChange::PendingDone { item, on: next })
        .await;
    let call = d
        .run(ReceptionChange::CallOpen {
            on: next,
            due_on: execution_end(next, 5).unwrap(),
            responsible: "Executora de ensaio".into(),
        })
        .await
        .unwrap();
    d.refused(ReceptionChange::CallDone { call, on: g.day })
        .await;
    d.run(ReceptionChange::CallDone { call, on: next })
        .await
        .unwrap();
    let page = d.page().await;
    assert_eq!(page.done.len(), 1);
    assert!(page.calls[0].done.is_some());
    super::reports_tests::assert_listed(
        &f,
        &x.graph.owner,
        &[canteiro_domain::reports::ReportKind::Receptions],
    )
    .await;
    f.close().await;
}
