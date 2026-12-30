//! #40 e #42 contra PostgreSQL real: instrumento, medição e cronograma.
use super::{
    Fixture,
    contract_start_tests::{accepted_pdf, scoped_grant},
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{
    execution_planning::*, formal_amendments::*, measurement_records::MeasurementScope,
    measurement_workbench::*, pre_amendments::*,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId,
    calendar::execution_end,
    contracts::ContractRegime,
    decimal::Money,
    execution_planning::{GroupShares, PlanningScheduleInput},
    measurement_calculation::AccumulatedInput,
    measurement_records::MeasurementPurpose,
    measurement_review::{CommissionAssignment, CommissionRole, EvidenceDocument},
    obligations::TechnicalActivity,
    pre_amendments::*,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}
fn key() -> String {
    Uuid::new_v4().to_string()
}

/// Alçada de alteração concedida a quem não propõe.
pub(super) struct ChangeFixture {
    pub(super) grant: EntityId,
}

pub(super) async fn seed_change(f: &Fixture, x: &FinalFixture) -> ChangeFixture {
    let g = &x.graph;
    let t = TenantId::from_uuid(g.tenant).unwrap();
    for (scope, role) in [(g.contract, "manager"), (g.work, "technical_responsible")] {
        scoped_grant(
            f,
            t,
            &g.owner,
            &g.owner,
            scope,
            (role, &["view", "propose_change"], 5000),
        )
        .await;
    }
    let grant = scoped_grant(
        f,
        t,
        &g.owner,
        &x.approvals[0].0,
        g.contract,
        ("approver", &["view", "approve_change"], 5000),
    )
    .await;
    f.service
        .pre_amendment_execute(
            &g.owner.token,
            AmendmentCommand {
                context: x.owner_context.clone(),
                contract: g.contract,
                contract_version: detail(f, x).await.version,
                operation_key: key(),
                change: AmendmentChange::Configure {
                    expected: None,
                    policy: ChangePolicy {
                        regime: ContractRegime::UnitPrice,
                        rules: Route::ALL
                            .into_iter()
                            .map(|route| RouteRule {
                                route,
                                second_from_amount: None,
                                second_from_percent: None,
                                second_from_days: None,
                                always_two: false,
                            })
                            .collect(),
                    },
                    reason: "Política privada de ensaio".into(),
                },
            },
        )
        .await
        .unwrap();
    ChangeFixture {
        grant: EntityId::from_uuid(grant).unwrap(),
    }
}

pub(super) async fn detail(f: &Fixture, x: &FinalFixture) -> AmendmentContract {
    f.service
        .pre_amendment_page(&x.graph.owner.token, None, Some(x.graph.contract), None)
        .await
        .unwrap()
        .detail
        .unwrap()
}

/// Propõe, envia e libera. Reaproveita a comissão da medição, se já existir.
pub(super) async fn release(
    f: &Fixture,
    x: &FinalFixture,
    c: &ChangeFixture,
    lines: Vec<LineChange>,
    time: Option<TimeChange>,
) -> (EntityId, EntityVersion) {
    let g = &x.graph;
    let d = detail(f, x).await;
    let run = |change| {
        f.service.pre_amendment_execute(
            &g.owner.token,
            AmendmentCommand {
                context: x.owner_context.clone(),
                contract: g.contract,
                contract_version: d.version,
                operation_key: key(),
                change,
            },
        )
    };
    let setup = d.works[0].commission.as_ref().unwrap();
    if setup.version.is_none() {
        let contractor = setup
            .responsibilities
            .iter()
            .find(|r| r.activity == TechnicalActivity::Execution)
            .unwrap()
            .id;
        run(AmendmentChange::ConfigureCommission {
            work: g.work,
            expected: None,
            include_consultant: false,
            reason: "Comissão do ensaio".into(),
            members: [
                (
                    CommissionRole::Oversight,
                    Some(ActorId::from_uuid(g.approver.id).unwrap()),
                    x.fiscal,
                ),
                (CommissionRole::Contractor, None, contractor),
            ]
            .into_iter()
            .map(|(role, account, responsibility)| CommissionAssignment {
                role,
                account,
                responsibility,
                responsibility_version: EntityVersion::INITIAL,
                appointment: EvidenceDocument {
                    id: x.appointment,
                    version: EntityVersion::INITIAL,
                },
                starts_on: g.day,
                ends_on: execution_end(g.day, 7).unwrap(),
                function: role.label().into(),
            })
            .collect(),
        })
        .await
        .unwrap();
    }
    let today = f
        .service
        .pre_amendment_page(&g.owner.token, None, None, None)
        .await
        .unwrap()
        .today;
    let group = d.works[0].services[0].group.clone();
    let groups = if lines.is_empty() {
        vec![]
    } else {
        vec![GroupChange {
            work: g.work,
            group,
            location: "Frente única".into(),
            reason: "Ajuste técnico".into(),
            solution: "Revisar quantidades".into(),
            consequences: "Efeito só no saldo".into(),
            lines,
        }]
    };
    let created = run(AmendmentChange::Open {
        proposal: ProposalInput {
            on: today,
            title: "Alteração de ensaio".into(),
            reason: "Compatibilização de projeto".into(),
            declared_delta: money("0"),
            groups,
            time,
            documents: vec![],
        },
    })
    .await
    .unwrap();
    let id = created.id.unwrap();
    let sent = run(AmendmentChange::Submit {
        id,
        expected: created.version,
    })
    .await
    .unwrap();
    let (person, context, _) = &x.approvals[0];
    let done = f
        .service
        .pre_amendment_execute(
            &person.token,
            AmendmentCommand {
                context: context.clone(),
                contract: g.contract,
                contract_version: d.version,
                operation_key: key(),
                change: AmendmentChange::Decide {
                    id,
                    expected: sent.version,
                    grant: c.grant,
                    grant_version: EntityVersion::INITIAL,
                    approve: true,
                    reason: "Efeitos conferidos".into(),
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(done.state, Some(AmendmentState::Released));
    (id, done.version)
}

pub(super) fn delta(service: &str, v: &str) -> LineChange {
    LineChange::Quantity {
        service: service.into(),
        entry: QuantityEntry::Delta(v.parse().unwrap()),
    }
}

pub(super) async fn pdf(
    f: &Fixture,
    x: &FinalFixture,
    scope: EntityId,
    label: &str,
) -> EvidenceDocument {
    EvidenceDocument {
        id: accepted_pdf(
            f,
            TenantId::from_uuid(x.graph.tenant).unwrap(),
            &x.graph.owner,
            scope,
            label,
            "contractual",
        )
        .await,
        version: EntityVersion::INITIAL,
    }
}

pub(super) async fn request(
    f: &Fixture,
    x: &FinalFixture,
    proposal: (EntityId, EntityVersion),
    on: CivilDate,
) -> FormalizeRequest {
    FormalizeRequest {
        context: x.owner_context.clone(),
        contract: x.graph.contract,
        contract_version: detail(f, x).await.version,
        proposal: proposal.0,
        proposal_version: proposal.1,
        effective_on: on,
        document: pdf(f, x, x.graph.contract, "Aditivo assinado de ensaio").await,
        stage_acceptance: String::new(),
        reason: "Instrumento assinado pelas partes".into(),
    }
}

pub(super) async fn formalize(
    f: &Fixture,
    x: &FinalFixture,
    request: FormalizeRequest,
) -> FormalizeCommand {
    let preview = f
        .service
        .formal_amendment_preview(&x.graph.owner.token, &request)
        .await
        .unwrap();
    FormalizeCommand {
        request,
        operation_key: key(),
        confirmation: preview.confirmation,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn formal_amendment_applies_once_after_the_last_definitive_and_keeps_history() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let owner = &g.owner.token;
    let c = seed_change(&f, &x).await;
    let service = detail(&f, &x).await.works[0].services[0].id.clone();
    let (first, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "20").await;
    let receipt = x.consolidate(&f, first, version).await;
    x.approve(&f, first, &receipt).await;

    let proposal = release(&f, &x, &c, vec![delta(&service, "50")], None).await;
    let next = execution_end(g.day, 1).unwrap();
    // A data final da última medição definitiva não é elegível.
    let early = request(&f, &x, proposal, g.day).await;
    assert_eq!(
        f.service
            .formal_amendment_preview(owner, &early)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::InvalidInput
    );
    let command = formalize(
        &f,
        &x,
        FormalizeRequest {
            effective_on: next,
            ..early
        },
    )
    .await;
    let mut forged = command.clone();
    forged.confirmation = "x".repeat(43);
    assert_eq!(
        f.service
            .formal_amendment_execute(owner, forged)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );

    // Duas tentativas simultâneas do mesmo ato aplicam uma única vez.
    let (a, b) = tokio::join!(
        f.service.formal_amendment_execute(owner, command.clone()),
        f.service.formal_amendment_execute(owner, command.clone()),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!((a.id, a.sequence), (b.id, 1));
    assert_ne!(a.repeated, b.repeated);
    let again = request(&f, &x, proposal, next).await;
    let error = f
        .service
        .formal_amendment_preview(owner, &again)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), AuthErrorKind::Conflict);
    let page = f
        .service
        .formal_amendment_page(owner, None, Some(g.contract))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(
        (page.original_value, page.current_value),
        (money("1000"), money("1500"))
    );
    assert!(page.released.is_empty());
    assert_eq!(
        detail(&f, &x).await.proposals[0].state,
        AmendmentState::Incorporated
    );

    // A próxima medição enxerga o segmento novo, e a anterior não muda.
    let old = f
        .service
        .measurement_workbench(
            owner,
            MeasurementScope {
                work_id: g.work,
                contract_id: g.contract,
            },
            first.measurement,
        )
        .await
        .unwrap();
    assert_eq!(old.basis.lines.len(), 1);
    let (second, revision) = x.ready(&f, next, MeasurementPurpose::Partial, "30").await;
    let scope = MeasurementScope {
        work_id: g.work,
        contract_id: g.contract,
    };
    let bench = f
        .service
        .measurement_workbench(owner, scope, second.measurement)
        .await
        .unwrap();
    assert_eq!(bench.basis.lines.len(), 2);
    assert_eq!(
        bench.saved.as_ref().unwrap().result.remaining,
        money("1200")
    );
    let extra = WorkbenchCommand {
        context: x.owner_context.clone(),
        scope,
        measurement: second.measurement,
        expected_version: revision.get(),
        operation_key: key(),
        reason: "Medir o segmento aditado".into(),
        group: None,
        edits: vec![AmountEdit {
            id: bench.basis.lines[1].id.clone(),
            accumulated: Some(AccumulatedInput::Quantity {
                value: "5".parse().unwrap(),
                unit: canteiro_domain::units::MeasureUnit::Unit,
            }),
        }],
    };
    let preview = f.service.measurement_workbench_preview(owner, &extra).await;
    let preview = match preview {
        Ok(p) => p,
        Err(e) => panic!("{}", e.message()),
    };
    // 10 unidades na base original e 5 no segmento aditado, a R$ 10,00.
    assert_eq!(preview.result.total, money("150"));

    // O papel de execução não consegue reescrever nem duplicar o instrumento.
    let direct = sqlx::query("UPDATE canteiro.contract_amendments SET reason='x'")
        .execute(&f.admin)
        .await;
    assert!(direct.is_err());
    super::reports_tests::assert_listed(
        &f,
        &x.graph.owner,
        &[
            canteiro_domain::reports::ReportKind::Amendments,
            canteiro_domain::reports::ReportKind::PreAmendments,
        ],
    )
    .await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn reduction_below_execution_is_refused_and_deadline_reaches_schedule_and_window() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let owner = &g.owner.token;
    let c = seed_change(&f, &x).await;
    let service = detail(&f, &x).await.works[0].services[0].id.clone();
    let reduce = release(&f, &x, &c, vec![delta(&service, "-85")], None).await;
    let (first, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "20").await;
    x.consolidate(&f, first, version).await;
    let next = execution_end(g.day, 1).unwrap();
    // Liberada antes da medição, a redução já não cabe no saldo executado.
    let stale = request(&f, &x, reduce, next).await;
    let error = f
        .service
        .formal_amendment_preview(owner, &stale)
        .await
        .unwrap_err();
    assert!(
        error.message().contains("reconhecida"),
        "{}",
        error.message()
    );

    let before = f
        .service
        .formal_amendment_page(owner, None, Some(g.contract))
        .await
        .unwrap()
        .detail
        .unwrap();
    let end = before.works[0].current_end;
    let validity = before.current_valid_until;
    let new_end = execution_end(end, 40).unwrap();
    let new_validity = execution_end(validity.max(new_end), 10).unwrap();
    let time = TimeChange {
        execution: vec![DeadlineChange {
            work: g.work,
            new_execution_end: new_end,
        }],
        new_valid_until: Some(new_validity),
        reason: "Chuvas acima do previsto".into(),
        memory: pdf(&f, &x, g.contract, "Memória de prazo").await,
        updated_schedule: Some(pdf(&f, &x, g.contract, "Cronograma atualizado").await),
    };
    let proposal = release(&f, &x, &c, vec![], Some(time)).await;
    let command = formalize(&f, &x, request(&f, &x, proposal, next).await).await;
    f.service
        .formal_amendment_execute(owner, command.clone())
        .await
        .unwrap();
    assert!(
        f.service
            .formal_amendment_execute(owner, command)
            .await
            .unwrap()
            .repeated
    );
    let after = f
        .service
        .formal_amendment_page(owner, None, Some(g.contract))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(
        (after.works[0].original_end, after.works[0].current_end),
        (before.works[0].original_end, new_end)
    );
    assert_eq!(after.current_valid_until, new_validity);
    assert_eq!(after.current_value, before.current_value);

    // #42: a reprogramação preserva os 20% executados no primeiro período.
    let plan = f
        .service
        .execution_planning_view(owner, None, Some(g.contract), None)
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(plan.valid_to, new_validity);
    assert_eq!(plan.memory.executed[0].amount, money("200"));
    assert_eq!(plan.memory.amendments.len(), 1);
    assert_eq!(plan.memory.formal_ends, vec![(g.work, new_end)]);
    let base = &plan.selected_schedule.as_ref().unwrap().schedule;
    let evidence = pdf(&f, &x, g.contract, "Cronograma formal").await;
    let propose = |starts: CivilDate, shares: &[&str]| PlanningCommand {
        context: x.owner_context.clone(),
        contract_id: g.contract,
        expected_contract_version: plan.contract_version,
        operation_key: key(),
        reason: "Reprogramar o saldo".into(),
        change: PlanningChange::ProposeSchedule {
            expected_schedule_version: plan.latest_schedule_version.unwrap(),
            schedule: PlanningScheduleInput {
                starts_on: starts,
                ends_on: new_end,
                effective_on: next,
                calendar: base.calendar,
                groups: plan
                    .groups
                    .iter()
                    .map(|p| GroupShares {
                        group: p.key.clone(),
                        percentages: shares.iter().map(|v| v.parse().unwrap()).collect(),
                    })
                    .collect(),
                milestones: vec![],
                extension: Some(canteiro_domain::execution_planning::ExtensionMemo {
                    document_id: evidence.id,
                    document_version: evidence.version,
                    memory: "Aditivo de prazo de 5 dias.".into(),
                }),
            },
        },
    };
    let periods = canteiro_domain::calendar::schedule(
        base.starts_on,
        new_end,
        base.calendar,
        canteiro_domain::calendar::Cadence::Monthly,
    )
    .unwrap()
    .len();
    assert!(periods >= 2, "o ensaio precisa de dois períodos");
    let mut low = vec!["0"; periods];
    low[0] = "19";
    low[periods - 1] = "81";
    let error = f
        .service
        .execution_planning_execute(owner, propose(base.starts_on, &low))
        .await
        .unwrap_err();
    assert!(
        error.message().contains("já executado"),
        "{}",
        error.message()
    );
    low[0] = "20";
    low[periods - 1] = "80";
    f.service
        .execution_planning_execute(owner, propose(base.starts_on, &low))
        .await
        .unwrap();
    let saved = f
        .service
        .execution_planning_view(owner, None, Some(g.contract), None)
        .await
        .unwrap()
        .detail
        .unwrap();
    let schedule = &saved.selected_schedule.unwrap().schedule;
    assert_eq!(schedule.total, money("1000"));
    assert_eq!(
        schedule.reprogramming.as_ref().unwrap().executed[0].amount,
        money("200")
    );
    assert_eq!(saved.original.unwrap().ends_on, base.ends_on);
}
