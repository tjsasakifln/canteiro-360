//! #41 e #43 contra PostgreSQL real: lote integral, anulação e diferença.
use super::{
    Fixture,
    formal_amendments_tests::{delta, formalize, release, request, seed_change},
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{
    authorized_requests::*, measurement_records::MeasurementScope,
    measurement_review::ReviewTarget, measurement_workbench::*,
};
use canteiro_domain::{
    EntityId, EntityVersion, calendar::execution_end, decimal::Money,
    measurement_calculation::AccumulatedInput, measurement_records::MeasurementPurpose,
    measurement_suppression::SuppressionInput, units::MeasureUnit,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}
fn key() -> String {
    Uuid::new_v4().to_string()
}
fn scope(x: &FinalFixture) -> MeasurementScope {
    MeasurementScope {
        work_id: x.graph.work,
        contract_id: x.graph.contract,
    }
}

async fn bench(f: &Fixture, x: &FinalFixture, target: ReviewTarget) -> WorkbenchWorkspace {
    f.service
        .measurement_workbench(&x.graph.owner.token, scope(x), target.measurement)
        .await
        .unwrap()
}

/// Salva acumulados por linha. Lista vazia apenas reconfere os totais.
async fn save(
    f: &Fixture,
    x: &FinalFixture,
    target: ReviewTarget,
    version: i64,
    edits: &[(String, &str)],
) -> i64 {
    let command = WorkbenchCommand {
        context: x.owner_context.clone(),
        scope: scope(x),
        measurement: target.measurement,
        expected_version: version,
        operation_key: key(),
        reason: "Apuração de ensaio com correção".into(),
        group: None,
        edits: edits
            .iter()
            .map(|(id, value)| AmountEdit {
                id: id.clone(),
                accumulated: Some(AccumulatedInput::Quantity {
                    value: value.parse().unwrap(),
                    unit: MeasureUnit::Unit,
                }),
            })
            .collect(),
    };
    let preview = f
        .service
        .measurement_workbench_preview(&x.graph.owner.token, &command)
        .await
        .unwrap_or_else(|e| panic!("{}", e.message()));
    f.service
        .measurement_workbench_confirm(
            &x.graph.owner.token,
            WorkbenchConfirmation {
                command,
                confirmation: preview.confirmation,
            },
        )
        .await
        .unwrap()
        .version
}

pub(super) fn correction(x: &FinalFixture, change: CorrectionChange) -> CorrectionCommand {
    CorrectionCommand {
        context: x.owner_context.clone(),
        contract: x.graph.contract,
        work: x.graph.work,
        operation_key: key(),
        reason: "Correção conferida no ensaio".into(),
        change,
    }
}

pub(super) async fn decide(
    f: &Fixture,
    x: &FinalFixture,
    request: EntityId,
    index: usize,
    approve: bool,
) -> Result<RequestReceipt, crate::auth::AuthError> {
    let (person, context, grant) = &x.approvals[index];
    f.service
        .request_decide(
            &person.token,
            DecisionCommand {
                context: context.clone(),
                request,
                operation_key: key(),
                reason: "Decisão do lote inteiro".into(),
                decision: RequestDecision::Decide {
                    grant: *grant,
                    grant_version: EntityVersion::INITIAL,
                    approve,
                },
            },
        )
        .await
}

pub(super) async fn page(f: &Fixture, x: &FinalFixture) -> CorrectionDetail {
    f.service
        .correction_page(
            &x.graph.owner.token,
            None,
            Some((x.graph.contract, x.graph.work)),
        )
        .await
        .unwrap()
        .detail
        .unwrap()
}

fn suppress(target: ReviewTarget, version: i64, line: &str, to: &str) -> CorrectionChange {
    CorrectionChange::Suppress {
        measurement: target.measurement,
        measurement_version: EntityVersion::new(version).unwrap(),
        items: vec![SuppressionInput {
            line: line.into(),
            accumulated: to.parse().unwrap(),
            reason: "Quantidade medida a maior".into(),
        }],
        document: None,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn suppression_lot_is_decided_whole_and_annulled_with_original_memory() {
    let f = Fixture::new(13).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let owner = &g.owner.token;
    let (first, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "20").await;
    let receipt = x.consolidate(&f, first, version).await;
    x.approve(&f, first, &receipt).await;

    // O serviço B é o segmento acrescido por aditivo, a R$ 10.
    let c = seed_change(&f, &x).await;
    let line = bench(&f, &x, first).await.basis.lines[0].id.clone();
    let service = page(&f, &x).await.lines[0].id.clone();
    assert_eq!(service, line);
    let code = f
        .service
        .pre_amendment_page(owner, None, Some(g.contract), None)
        .await
        .unwrap()
        .detail
        .unwrap()
        .works[0]
        .services[0]
        .id
        .clone();
    let next = execution_end(g.day, 1).unwrap();
    let proposal = release(&f, &x, &c, vec![delta(&code, "50")], None).await;
    let act = request(&f, &x, proposal, next).await;
    let act = formalize(&f, &x, act).await;
    f.service
        .formal_amendment_execute(owner, act)
        .await
        .unwrap();

    let (second, opened) = x.open(&f, next, MeasurementPurpose::Partial).await;
    let lines = bench(&f, &x, second).await.basis.lines;
    let added = lines.iter().find(|l| l.id != line).unwrap().id.clone();

    // Sem execução nova, a correção isolada não fecha uma medição.
    let command = correction(&x, suppress(second, opened, &line, "15"));
    assert_eq!(
        f.service
            .correction_execute(&g.supplier.token, command.clone())
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    let stale = correction(&x, suppress(second, opened + 1, &line, "15"));
    assert_eq!(
        f.service
            .correction_execute(owner, stale)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );
    for wrong in ["20", "25"] {
        let bad = correction(&x, suppress(second, opened, &line, wrong));
        assert_eq!(
            f.service
                .correction_execute(owner, bad)
                .await
                .unwrap_err()
                .kind(),
            AuthErrorKind::InvalidInput
        );
    }
    let (a, b) = tokio::join!(
        f.service.correction_execute(owner, command.clone()),
        f.service.correction_execute(owner, command),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.id, b.id);
    assert_ne!(a.repeated, b.repeated);
    // Antes da decisão nada muda.
    assert!(bench(&f, &x, second).await.corrections.is_empty());
    let (p, q) = tokio::join!(decide(&f, &x, a.id, 0, true), decide(&f, &x, a.id, 1, true));
    assert_ne!(p.is_ok(), q.is_ok());
    assert_eq!(bench(&f, &x, second).await.corrections.len(), 1);
    let version = save(&f, &x, second, opened, &[]).await;
    let only = bench(&f, &x, second).await.saved.unwrap().result;
    assert_eq!(only.total, money("-50"));
    let blocked = f
        .service
        .measurement_final_page(
            owner,
            canteiro_contracts::measurement_finalization::FinalizationQuery {
                work: Some(second.work),
                contract: Some(second.contract),
                measurement: Some(second.measurement),
                version: None,
            },
        )
        .await
        .unwrap()
        .detail
        .unwrap();
    assert!(!blocked.may_preview);

    // Anulação antes de consolidar: nova decisão e base restaurada.
    let undo = f
        .service
        .correction_execute(
            owner,
            correction(
                &x,
                CorrectionChange::Annul {
                    lot: a.id,
                    document: None,
                },
            ),
        )
        .await
        .unwrap();
    assert_eq!(bench(&f, &x, second).await.corrections.len(), 1);
    decide(&f, &x, undo.id, 1, true).await.unwrap();
    assert!(bench(&f, &x, second).await.corrections.is_empty());

    // B acrescenta 200. A rejeição conserva o período de 200.
    let version = save(&f, &x, second, version, &[(added.clone(), "20")]).await;
    let refused = f
        .service
        .correction_execute(
            owner,
            correction(&x, suppress(second, version, &line, "15")),
        )
        .await
        .unwrap();
    decide(&f, &x, refused.id, 0, false).await.unwrap();
    assert!(decide(&f, &x, refused.id, 1, true).await.is_err());
    assert_eq!(
        bench(&f, &x, second).await.saved.unwrap().result.total,
        money("200")
    );
    let lot = f
        .service
        .correction_execute(
            owner,
            correction(&x, suppress(second, version, &line, "15")),
        )
        .await
        .unwrap();
    decide(&f, &x, lot.id, 0, true).await.unwrap();
    let version = save(&f, &x, second, version, &[]).await;
    let saved = bench(&f, &x, second).await.saved.unwrap().result;
    assert_eq!(
        (saved.total, saved.accumulated),
        (money("150"), money("350"))
    );
    let target = EntityVersion::new(version).unwrap();
    x.verify(&f, second, target, next, None).await;
    let receipt = x.consolidate(&f, second, target).await;
    x.approve(&f, second, &receipt).await;

    // Depois de definitiva, a anulação devolve a execução na medição seguinte.
    let annul = CorrectionChange::Annul {
        lot: lot.id,
        document: None,
    };
    assert_eq!(
        f.service
            .correction_execute(owner, correction(&x, annul.clone()))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let later = execution_end(g.day, 2).unwrap();
    let (third, opened) = x.open(&f, later, MeasurementPurpose::Partial).await;
    let back = f
        .service
        .correction_execute(owner, correction(&x, annul.clone()))
        .await
        .unwrap();
    decide(&f, &x, back.id, 0, true).await.unwrap();
    let version = save(&f, &x, third, opened, &[(added.clone(), "25")]).await;
    let saved = bench(&f, &x, third).await.saved.unwrap().result;
    assert_eq!(
        (saved.total, saved.accumulated),
        (money("100"), money("450"))
    );
    let target = EntityVersion::new(version).unwrap();
    x.verify(&f, third, target, later, None).await;
    x.consolidate(&f, third, target).await;

    let detail = page(&f, &x).await;
    assert_eq!(detail.lines[0].accumulated, "20".parse().unwrap());
    // Cada tentativa e cada decisão continuam no histórico.
    assert_eq!(detail.lots.len(), 5);
    let first_lot = detail.lots.iter().find(|l| l.id == lot.id).unwrap();
    assert_eq!(
        first_lot.lot.items[0].origins[0].measurement,
        first.measurement
    );
    assert_eq!(first_lot.lot.service, money("-50"));
    let restored = detail.lots.iter().find(|l| l.id == back.id).unwrap();
    assert_eq!(restored.lot.service, money("50"));
    f.close().await;
}
