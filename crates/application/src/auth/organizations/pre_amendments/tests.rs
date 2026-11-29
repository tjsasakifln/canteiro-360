//! Proposta, comissão e alçada exercitadas no serviço contra PostgreSQL real.
use super::{
    Fixture, Person,
    contract_start_tests::{StartedFixture, accepted_pdf, scoped_grant, seed_started},
    measurement_review_tests::inspection,
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{
    organizations::OrganizationRole, pre_amendments::*, reliability::ReliabilityScope,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId,
    calendar::execution_end,
    contracts::ContractRegime,
    decimal::Money,
    measurement_review::{CommissionAssignment, CommissionRole, EvidenceDocument},
    obligations::TechnicalActivity,
    pre_amendments::*,
    units::MeasureUnit,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}
async fn page(f: &Fixture, p: &Person, g: &StartedFixture, id: Option<EntityId>) -> AmendmentPage {
    f.service
        .pre_amendment_page(&p.token, None, Some(g.contract), id)
        .await
        .unwrap()
}
async fn context(f: &Fixture, p: &Person) -> ReliabilityScope {
    let v = f.current_scope(p).await;
    ReliabilityScope {
        organization_id: v.organization_id,
        context_version: v.context_version,
    }
}
fn policy() -> ChangePolicy {
    ChangePolicy {
        regime: ContractRegime::UnitPrice,
        rules: Route::ALL
            .into_iter()
            .map(|route| RouteRule {
                route,
                second_from_amount: (route == Route::Mixed).then_some(money("100")),
                second_from_percent: None,
                second_from_days: None,
                always_two: false,
            })
            .collect(),
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn pre_amendments_versions_mixed_commission_and_release_do_not_apply_contract() {
    let f = Fixture::new(8).await;
    let g = seed_started(&f).await;
    let t = TenantId::from_uuid(g.tenant).unwrap();
    let owner = context(&f, &g.owner).await;
    let first = f.person("ad-review", true).await;
    let second = f.person("ad-second", true).await;
    let insufficient = f.person("ad-low", true).await;
    for p in [&first, &second, &insufficient] {
        f.add(&g.owner, p, OrganizationRole::Member).await;
        f.select(p, &g.tenant.to_string()).await;
        scoped_grant(&f, t, &g.owner, p, g.work, ("viewer", &["view"], 0)).await;
    }
    scoped_grant(
        &f,
        t,
        &g.owner,
        &g.owner,
        g.contract,
        ("manager", &["view", "propose_change"], 500),
    )
    .await;
    scoped_grant(
        &f,
        t,
        &g.owner,
        &g.owner,
        g.work,
        ("technical_responsible", &["view", "propose_change"], 500),
    )
    .await;
    scoped_grant(
        &f,
        t,
        &g.owner,
        &g.approver,
        g.work,
        ("inspector", &["view", "review_measurement"], 0),
    )
    .await;
    let mut grants = Vec::new();
    for (holder, max) in [
        (&g.owner, 500),
        (&first, 500),
        (&second, 500),
        (&insufficient, 100),
    ] {
        grants.push(
            EntityId::from_uuid(
                scoped_grant(
                    &f,
                    t,
                    &g.owner,
                    holder,
                    g.contract,
                    ("approver", &["view", "approve_change"], max),
                )
                .await,
            )
            .unwrap(),
        );
    }
    let page0 = page(&f, &g.owner, &g, None).await;
    let now = page0.today;
    let d = page0.detail.unwrap();
    let v = d.version;
    let service = &d.works[0].services[0];
    assert_eq!(service.amount, money("123.45"));
    let end = execution_end(g.day, 8).unwrap();
    let inspector = inspection(&f, &g, t, (g.day, end), &owner).await;
    let appointment = accepted_pdf(
        &f,
        t,
        &g.owner,
        g.work,
        "Designação da comissão de alteração",
        "technical",
    )
    .await;
    let pdf = EvidenceDocument {
        id: appointment,
        version: EntityVersion::INITIAL,
    };
    let current = page(&f, &g.owner, &g, None).await.detail.unwrap();
    let contractor = current.works[0]
        .commission
        .as_ref()
        .unwrap()
        .responsibilities
        .iter()
        .find(|r| r.activity == TechnicalActivity::Execution)
        .unwrap();
    let seat = |role, responsibility, account, end| CommissionAssignment {
        role,
        responsibility,
        responsibility_version: EntityVersion::INITIAL,
        appointment: pdf,
        starts_on: g.day,
        ends_on: end,
        account,
        function: role.label().to_owned(),
    };
    let configure = |expected, ends: CivilDate| AmendmentChange::ConfigureCommission {
        work: g.work,
        expected,
        include_consultant: false,
        reason: "Designar comissão para a revisão do contrato".into(),
        members: vec![
            seat(
                CommissionRole::Oversight,
                inspector,
                Some(ActorId::from_uuid(g.approver.id).unwrap()),
                ends,
            ),
            seat(CommissionRole::Contractor, contractor.id, None, ends),
        ],
    };
    let command = |context: &ReliabilityScope, change| AmendmentCommand {
        context: context.clone(),
        contract: g.contract,
        contract_version: v,
        operation_key: Uuid::new_v4().to_string(),
        change,
    };
    let run = |c| {
        f.service
            .pre_amendment_execute(&g.owner.token, command(&owner, c))
    };
    let expired = run(configure(None, g.day)).await.unwrap().version;
    let proposal = ProposalInput {
        on: now,
        title: "Adequar acesso sintético".into(),
        reason: "Proteger circulação durante obra".into(),
        declared_delta: money("0"),
        groups: vec![GroupChange {
            work: g.work,
            group: service.group.clone(),
            location: "Pátio norte".into(),
            reason: "Incompatibilidade de locação".into(),
            solution: "Trocar elemento previsto por solução compatível".into(),
            consequences: "Saldo líquido nulo; alteração geométrica da área".into(),
            lines: vec![
                LineChange::Quantity {
                    service: service.id.clone(),
                    entry: QuantityEntry::Result("0".parse().unwrap()),
                },
                LineChange::NewService(NewService {
                    code: "NOVO-38".into(),
                    description: "Novo serviço sem reprecificar o anterior".into(),
                    unit: MeasureUnit::Unit,
                    quantity: "1".parse().unwrap(),
                    unit_price: "123.45".parse().unwrap(),
                    priced_on: now,
                    index_source: None,
                    components: vec![PriceComponent {
                        label: "Base sintética de preço".into(),
                        unit_amount: "123.45".parse().unwrap(),
                    }],
                }),
            ],
        }],
        time: None,
        documents: vec![pdf],
    };
    let policy_result = run(AmendmentChange::Configure {
        expected: None,
        policy: policy(),
        reason: "Configurar rota e limite privados".into(),
    })
    .await
    .unwrap();
    assert_eq!(policy_result.version, EntityVersion::INITIAL);
    let open = command(
        &owner,
        AmendmentChange::Open {
            proposal: proposal.clone(),
        },
    );
    let (created, retry) = tokio::join!(
        f.service
            .pre_amendment_execute(&g.owner.token, open.clone()),
        f.service.pre_amendment_execute(&g.owner.token, open),
    );
    let created = created.unwrap();
    assert_eq!(created.id, retry.unwrap().id);
    let id = created.id.unwrap();
    let confirm = AmendmentChange::Submit {
        id,
        expected: created.version,
    };
    let error = run(confirm.clone()).await.unwrap_err();
    assert!(error.message().contains("atuação"));
    run(configure(Some(expired), end)).await.unwrap();
    let submitted = run(confirm).await.unwrap();
    assert_eq!(submitted.state, Some(AmendmentState::Pending));

    let d = page(&f, &g.owner, &g, Some(id))
        .await
        .detail
        .unwrap()
        .selected
        .unwrap();
    let calculation = &d.snapshot.calculation;
    assert_eq!(
        (calculation.route, calculation.net_change),
        (Route::Mixed, money("0"))
    );
    assert_eq!(
        (calculation.impact.increase(), calculation.impact.decrease()),
        (money("123.45"), money("123.45"))
    );
    assert_eq!(d.snapshot.policy.unwrap().required, 2);
    assert!(
        run(AmendmentChange::Edit {
            id,
            expected: submitted.version,
            proposal
        })
        .await
        .is_err()
    );

    let decide = |p: EntityId, expected, grant, approve| AmendmentChange::Decide {
        id: p,
        expected,
        grant,
        grant_version: EntityVersion::INITIAL,
        approve,
        reason: if approve {
            "Verifiquei as bases da proposta".into()
        } else {
            "Ajustar a justificativa de solução proposta".into()
        },
    };
    assert_eq!(
        run(decide(id, submitted.version, grants[0], true))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    let lowctx = context(&f, &insufficient).await;
    assert_eq!(
        f.service
            .pre_amendment_execute(
                &insufficient.token,
                command(&lowctx, decide(id, submitted.version, grants[3], true))
            )
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );

    let cfirst = context(&f, &first).await;
    let csecond = context(&f, &second).await;
    let rejected = f
        .service
        .pre_amendment_execute(
            &first.token,
            command(&cfirst, decide(id, submitted.version, grants[1], false)),
        )
        .await
        .unwrap();
    let rejection = page(&f, &first, &g, Some(id))
        .await
        .detail
        .unwrap()
        .selected
        .unwrap();
    assert_eq!(rejected.state, Some(AmendmentState::Rejected));
    assert!(!rejection.summary.state.eligible_for_instrument());
    let varied = run(AmendmentChange::Vary {
        id,
        expected: rejected.version,
    })
    .await
    .unwrap();
    let variant = varied.id.unwrap();
    let new = page(&f, &g.owner, &g, Some(variant))
        .await
        .detail
        .unwrap()
        .selected
        .unwrap();
    assert_eq!(new.summary.variation, 2);
    assert_eq!(new.prior, Some(id));
    assert_eq!(new.snapshot.documents, rejection.snapshot.documents);
    assert!(
        new.snapshot.decisions.is_empty()
            && new.snapshot.commissions.is_empty()
            && new.snapshot.policy.is_none()
    );
    assert_eq!(rejection.snapshot.decisions.len(), 1);

    let waiting = run(AmendmentChange::Submit {
        id: variant,
        expected: varied.version,
    })
    .await
    .unwrap();
    let first_yes = f
        .service
        .pre_amendment_execute(
            &first.token,
            command(&cfirst, decide(variant, waiting.version, grants[1], true)),
        )
        .await
        .unwrap();
    assert_eq!(first_yes.state, Some(AmendmentState::Pending));
    let stale = f
        .service
        .pre_amendment_execute(
            &second.token,
            command(&csecond, decide(variant, waiting.version, grants[2], true)),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.kind(), AuthErrorKind::Conflict);

    let replacement = run(AmendmentChange::Vary {
        id: variant,
        expected: first_yes.version,
    })
    .await
    .unwrap();
    let archived = page(&f, &g.owner, &g, Some(variant))
        .await
        .detail
        .unwrap()
        .selected
        .unwrap();
    assert_eq!(archived.summary.state, AmendmentState::Inactive);
    assert_eq!(archived.snapshot.decisions.len(), 1);
    let stale = f
        .service
        .pre_amendment_execute(
            &second.token,
            command(
                &csecond,
                decide(variant, first_yes.version, grants[2], true),
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.kind(), AuthErrorKind::Conflict);
    let variant = replacement.id.unwrap();
    let replacement_page = page(&f, &g.owner, &g, Some(variant))
        .await
        .detail
        .unwrap()
        .selected
        .unwrap();
    assert!(replacement_page.snapshot.decisions.is_empty());
    let mut changed = replacement_page.snapshot.input;
    let LineChange::NewService(service) = &mut changed.groups[0].lines[1] else {
        panic!("Novo serviço esperado")
    };
    service.code = "NOVO-38-V3".into();
    let edited = run(AmendmentChange::Edit {
        id: variant,
        expected: replacement.version,
        proposal: changed,
    })
    .await
    .unwrap();
    let waiting = run(AmendmentChange::Submit {
        id: variant,
        expected: edited.version,
    })
    .await
    .unwrap();
    let first_yes = f
        .service
        .pre_amendment_execute(
            &first.token,
            command(&cfirst, decide(variant, waiting.version, grants[1], true)),
        )
        .await
        .unwrap();
    assert_eq!(first_yes.state, Some(AmendmentState::Pending));

    let released = f
        .service
        .pre_amendment_execute(
            &second.token,
            command(
                &csecond,
                decide(variant, first_yes.version, grants[2], true),
            ),
        )
        .await
        .unwrap();
    assert_eq!(released.state, Some(AmendmentState::Released));
    let d = page(&f, &g.owner, &g, Some(variant)).await.detail.unwrap();
    assert_eq!(d.version, v);
    assert_eq!(d.works[0].services.len(), 1);
    assert_eq!(d.works[0].services[0].quantity.to_string(), "1");
    assert_eq!(d.works[0].services[0].amount, money("123.45"));
    let end = d.selected.unwrap();
    assert_eq!(end.snapshot.decisions.len(), 2);
    assert!(end.summary.state.eligible_for_instrument());
    let rows:(i64,i64,i64)=sqlx::query_as("SELECT
        (SELECT count(*) FROM canteiro.pre_amendment_versions WHERE tenant_id=$1 AND action='open'),
        (SELECT count(*) FROM canteiro.pre_amendment_versions WHERE tenant_id=$1 AND state='released'),
        (SELECT count(*) FROM canteiro.measurement_records WHERE tenant_id=$1)")
      .bind(g.tenant).fetch_one(&f.admin).await.unwrap();
    assert_eq!(rows, (1, 1, 0));
    f.close().await;
}
