//! #44 a #47 contra PostgreSQL real, com valores do caso de referência.
use super::{
    Fixture,
    contract_start_tests::{party, scoped_grant},
    formal_amendments_tests::pdf,
    measurement_corrections_tests::decide,
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    access::AccessCommand, authorized_requests::*, finance::*, parties::PartyRole,
};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion, TenantId,
    access::AccessAction,
    calendar::execution_end,
    decimal::Money,
    finance::{
        DeductionInput, DeductionKind, DirectCommitment, OriginAllocation, OriginKind, WorkShare,
    },
    measurement_records::MeasurementPurpose,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}

/// Registrador e aprovador financeiro distintos, no contrato e na obra.
pub(super) struct Finance<'a> {
    pub(super) f: &'a Fixture,
    pub(super) x: &'a FinalFixture,
    grants: [(Uuid, EntityId); 2],
}

pub(super) async fn seed_finance<'a>(f: &'a Fixture, x: &'a FinalFixture) -> Finance<'a> {
    let g = &x.graph;
    let t = TenantId::from_uuid(g.tenant).unwrap();
    let mut grants = Vec::new();
    for scope in [g.contract, g.work] {
        scoped_grant(
            f,
            t,
            &g.owner,
            &g.owner,
            scope,
            ("finance", &["view", "record_payment"], 0),
        )
        .await;
        let grant = scoped_grant(
            f,
            t,
            &g.owner,
            &x.approvals[0].0,
            scope,
            ("approver", &["view", "authorize_payment"], 2000),
        )
        .await;
        grants.push((scope.as_uuid(), EntityId::from_uuid(grant).unwrap()));
        f.service
            .access_execute(
                &g.owner.token,
                AccessCommand::SetPolicy {
                    context: f.current_scope(&g.owner).await,
                    scope_id: scope.to_string(),
                    action: AccessAction::AuthorizePayment,
                    threshold: money("5000"),
                    approvals_above_threshold: 2,
                    segregate_proposer: true,
                    expected_version: None,
                },
            )
            .await
            .unwrap();
    }
    Finance {
        f,
        x,
        grants: grants.try_into().ok().unwrap(),
    }
}

impl Finance<'_> {
    pub(super) fn command(&self, change: FinanceChange) -> FinanceCommand {
        FinanceCommand {
            context: self.x.owner_context.clone(),
            operation_key: Uuid::new_v4().to_string(),
            reason: "Registro financeiro de ensaio".into(),
            change,
        }
    }
    pub(super) async fn run(&self, change: FinanceChange) -> Result<EntityId, AuthError> {
        self.f
            .service
            .finance_execute(&self.x.graph.owner.token, self.command(change))
            .await
            .map(|r| r.id)
    }
    async fn refused(&self, change: FinanceChange) {
        let error = self.run(change).await.unwrap_err();
        assert!(
            matches!(
                error.kind(),
                AuthErrorKind::InvalidInput | AuthErrorKind::Conflict
            ),
            "{error:?}"
        );
    }
    pub(super) async fn page(&self, scope: EntityId) -> FinancePage {
        self.f
            .service
            .finance_page(&self.x.graph.owner.token, None, Some(scope))
            .await
            .unwrap()
    }
    pub(super) async fn detail(&self) -> FinanceDetail {
        self.page(self.x.graph.contract).await.detail.unwrap()
    }
    pub(super) async fn origin(&self, kind: OriginKind) -> OriginView {
        self.detail()
            .await
            .origins
            .into_iter()
            .find(|o| o.kind == kind)
            .unwrap()
    }
    pub(super) async fn title(&self, id: EntityId) -> TitleView {
        self.detail()
            .await
            .titles
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }
    pub(super) fn issue(
        &self,
        origin: EntityId,
        amount: &str,
        due_on: CivilDate,
        deductions: Vec<DeductionInput>,
    ) -> FinanceChange {
        FinanceChange::Title {
            scope: self.x.graph.contract,
            description: format!("Título de {amount}"),
            due_on,
            allocations: vec![OriginAllocation {
                origin,
                amount: money(amount),
            }],
            deductions,
        }
    }
    pub(super) async fn settle(
        &self,
        title: EntityId,
        open: &str,
        account: EntityId,
        amount: &str,
    ) -> Result<EntityId, AuthError> {
        self.run(FinanceChange::Settle {
            title,
            expected_open: money(open),
            account,
            on: self.x.graph.day,
            amount: money(amount),
            document: None,
        })
        .await
    }
    pub(super) async fn authorize(
        &self,
        kind: ContractAuthorizationKind,
        amount: &str,
    ) -> Result<EntityId, AuthError> {
        self.run(FinanceChange::Authorize {
            kind,
            contract: self.x.graph.contract,
            input: ContractAuthorization {
                description: "Autorização de ensaio".into(),
                amount: money(amount),
                on: self.x.graph.day,
            },
            document: None,
        })
        .await
    }
    pub(super) async fn approve(
        &self,
        scope: EntityId,
        request: EntityId,
    ) -> Result<(), AuthError> {
        let (person, context, _) = &self.x.approvals[0];
        let grant = self
            .grants
            .iter()
            .find(|g| g.0 == scope.as_uuid())
            .unwrap()
            .1;
        self.f
            .service
            .request_decide(
                &person.token,
                DecisionCommand {
                    context: context.clone(),
                    request,
                    operation_key: Uuid::new_v4().to_string(),
                    reason: "Obrigação conferida".into(),
                    decision: RequestDecision::Decide {
                        grant,
                        grant_version: EntityVersion::INITIAL,
                        approve: true,
                    },
                },
            )
            .await
            .map(|r| assert_eq!(r.outcome, RequestOutcome::Approved))
    }
}

pub(super) async fn released<'a>(
    f: &'a Fixture,
    x: &'a FinalFixture,
    quantity: &str,
) -> Finance<'a> {
    let (target, version) = x
        .ready(f, x.graph.day, MeasurementPurpose::Partial, quantity)
        .await;
    let receipt = x.consolidate(f, target, version).await;
    x.approve(f, target, &receipt).await;
    seed_finance(f, x).await
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn invoices_split_a_released_amount_and_never_become_extra_cost() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let fin = released(&f, &x, "60").await;
    let g = &x.graph;
    let due = execution_end(g.day, 40).unwrap();
    let origin = fin.origin(OriginKind::Measurement).await;
    assert_eq!((origin.amount, origin.open), (money("600"), money("600")));

    // Duas emissões simultâneas não ultrapassam a parcela.
    let (a, b) = tokio::join!(
        fin.run(fin.issue(origin.id, "400", due, vec![])),
        fin.run(fin.issue(origin.id, "400", due, vec![])),
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let first = a.or(b).unwrap();
    let second = fin
        .run(fin.issue(origin.id, "200", due, vec![]))
        .await
        .unwrap();
    fin.refused(fin.issue(origin.id, "0.01", due, vec![])).await;

    let page = fin.page(g.contract).await;
    let work = page.works.iter().find(|w| w.work == g.work).unwrap();
    let stages = if page.detail.as_ref().unwrap().scope.direction
        == Some(canteiro_domain::finance::Direction::Payable)
    {
        work.figures.cost
    } else {
        work.figures.revenue
    };
    assert_eq!(stages.committed, money("1000"));
    assert_eq!(stages.measured, money("600"));
    assert_eq!(stages.invoiced, money("600"));
    assert_eq!((stages.settled, stages.open), (money("0"), money("600")));

    // Documento fiscal: identidade completa e nenhum efeito de caixa.
    let issuer = party(
        &f,
        &g.owner,
        "Emitente de ensaio",
        PartyRole::Supplier,
        None,
        None,
    )
    .await;
    let document = |number: &str, series: &str, title, amount: &str| FinanceChange::Document {
        scope: g.contract,
        issuer,
        nature: FiscalNature::ServiceInvoice,
        series: series.into(),
        number: number.into(),
        issued_on: g.day,
        external_reference: String::new(),
        document: None,
        titles: vec![OriginAllocationToTitle {
            title,
            amount: money(amount),
        }],
    };
    let invoice = fin.run(document("a-10", "1", first, "300")).await.unwrap();
    fin.refused(document("A-10", "1", second, "100")).await;
    fin.run(document("A-10", "2", second, "100")).await.unwrap();
    fin.refused(document("A-11", "1", first, "100.01")).await;
    let version = fin.title(first).await.version;
    fin.refused(FinanceChange::CancelTitle {
        title: first,
        expected_version: version,
    })
    .await;
    fin.run(FinanceChange::AnnulDocument { document: invoice })
        .await
        .unwrap();
    fin.run(document("A-10", "1", first, "400")).await.unwrap();
    assert_eq!(fin.title(first).await.settled, money("0"));

    // Vencimento muda a previsão. Caixa realizado conserva sua data.
    let account = fin
        .run(FinanceChange::Account {
            name: "Conta de obras".into(),
        })
        .await
        .unwrap();
    let paid = fin.settle(first, "400", account, "400").await.unwrap();
    fin.run(FinanceChange::Reconcile {
        settlement: paid,
        entry: None,
    })
    .await
    .unwrap();
    let before = fin.page(g.contract).await.cash;
    let row = fin.title(second).await;
    let later = execution_end(g.day, 80).unwrap();
    fin.run(FinanceChange::Due {
        title: second,
        expected_version: row.version,
        due_on: later,
    })
    .await
    .unwrap();
    fin.refused(FinanceChange::Due {
        title: second,
        expected_version: row.version,
        due_on: due,
    })
    .await;
    let page = fin.page(g.contract).await;
    let realized = |c: &[CashMonth]| {
        c.iter()
            .filter(|m| !(m.paid.value().is_zero() && m.received.value().is_zero()))
            .map(|m| (m.year, m.month, m.paid, m.received))
            .collect::<Vec<_>>()
    };
    let forecast = |c: &[CashMonth]| {
        c.iter()
            .filter(|m| !(m.to_pay.value().is_zero() && m.to_receive.value().is_zero()))
            .map(|m| (m.year, m.month))
            .collect::<Vec<_>>()
    };
    assert_eq!(realized(&before), realized(&page.cash));
    assert_eq!(realized(&page.cash).len(), 1);
    assert_ne!(forecast(&before), forecast(&page.cash));

    // Etapas da mesma despesa não se somam. Compra própria soma, coberta não.
    for (covered, contract) in [(true, Some(g.contract)), (false, None)] {
        let request = fin
            .run(FinanceChange::Commit {
                contract,
                commitment: DirectCommitment {
                    description: "Compra direta de ensaio".into(),
                    party: issuer,
                    cost_centre: "Canteiro".into(),
                    on: g.day,
                    amount: money("1200"),
                    shares: vec![WorkShare {
                        work: g.work,
                        percent: "100".parse().unwrap(),
                    }],
                    covered_by_contract: covered,
                },
                document: None,
            })
            .await;
        let scope = contract.unwrap_or(g.work);
        let direction = page.detail.as_ref().unwrap().scope.direction;
        if covered && direction == Some(canteiro_domain::finance::Direction::Receivable) {
            assert!(request.is_err());
            continue;
        }
        let request = request.unwrap();
        // Quem propôs não decide, e sem decisão não há origem a faturar.
        assert_eq!(
            decide(&f, &x, request, 1, true).await.unwrap_err().kind(),
            AuthErrorKind::Forbidden
        );
        let open = fin.page(scope).await.detail.unwrap().origins;
        assert!(!open.iter().any(|o| o.kind == OriginKind::Commitment));
        fin.approve(scope, request).await.unwrap();
        assert!(fin.approve(scope, request).await.is_err());
    }
    fin.run(FinanceChange::Estimate {
        work: g.work,
        expected_version: 0,
        amount: money("100"),
    })
    .await
    .unwrap();
    let page = fin.page(g.work).await;
    let work = page.works.iter().find(|w| w.work == g.work).unwrap();
    let own = page.detail.unwrap().origins;
    assert_eq!((own.len(), own[0].amount), (1, money("1200")));
    let base = if page.scopes.iter().any(|s| {
        s.id == g.contract && s.direction == Some(canteiro_domain::finance::Direction::Payable)
    }) {
        "2300"
    } else {
        "1300"
    };
    assert_eq!(work.figures.final_forecast, money(base));
    assert_eq!(page.portfolio, work.figures);

    // Compra direta sem medição: título, baixa parcial e conciliação.
    let title = fin
        .run(FinanceChange::Title {
            scope: g.work,
            description: "Compra direta".into(),
            due_on: due,
            allocations: vec![OriginAllocation {
                origin: own[0].id,
                amount: money("1200"),
            }],
            deductions: vec![],
        })
        .await
        .unwrap();
    let half = fin.settle(title, "1200", account, "500").await.unwrap();
    fin.run(FinanceChange::Reconcile {
        settlement: half,
        entry: None,
    })
    .await
    .unwrap();
    let detail = fin.page(g.work).await.detail.unwrap();
    assert_eq!(detail.titles[0].open, money("700"));
    assert!(detail.titles[0].settlements[0].reconciled);

    // Pessoa sem papel financeiro não consulta nem registra.
    let outsider = &g.supplier.token;
    assert!(
        f.service
            .finance_page(outsider, None, Some(g.contract))
            .await
            .is_err()
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn deductions_settlements_and_statement_keep_separate_balances() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let g = &x.graph;
    let due = execution_end(g.day, 30).unwrap();
    let fin = seed_finance(&f, &x).await;

    // Adiantamento existe antes de qualquer medição.
    let request = fin
        .authorize(ContractAuthorizationKind::Advance, "100")
        .await
        .unwrap();
    fin.approve(g.contract, request).await.unwrap();
    let advance = fin.origin(OriginKind::Advance).await;
    let paid_first = fin
        .run(fin.issue(advance.id, "100", due, vec![]))
        .await
        .unwrap();
    let (target, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "100").await;
    let receipt = x.consolidate(&f, target, version).await;
    x.approve(&f, target, &receipt).await;
    let origin = fin.origin(OriginKind::Measurement).await;
    let retention = |base: &str, rate: &str| DeductionInput::Rate {
        kind: DeductionKind::Retention,
        nature: "Retenção contratual".into(),
        base: money(base),
        rate: rate.parse().unwrap(),
    };
    let amortize = |amount: &str| DeductionInput::Source {
        kind: DeductionKind::Advance,
        source: advance.id,
        requested: money(amount),
    };
    // Sem baixa, o adiantamento ainda não circulou e não abate.
    fin.refused(fin.issue(origin.id, "1000", due, vec![amortize("100")]))
        .await;
    let account = fin
        .run(FinanceChange::Account {
            name: "Conta de ensaio".into(),
        })
        .await
        .unwrap();
    let advanced = fin.settle(paid_first, "100", account, "100").await.unwrap();
    for wrong in [retention("1000", "101"), retention("1000.01", "5")] {
        fin.refused(fin.issue(origin.id, "1000", due, vec![wrong]))
            .await;
    }
    let title = fin
        .run(fin.issue(
            origin.id,
            "1000",
            due,
            vec![amortize("100"), retention("1000", "5")],
        ))
        .await
        .unwrap();
    let view = fin.title(title).await;
    assert_eq!((view.gross, view.net), (money("1000"), money("850")));
    // Amortizar não cria outra saída, e o adiantamento usado não é estornado.
    assert_eq!(fin.detail().await.credits[0].open, money("0"));
    fin.refused(FinanceChange::Reverse {
        settlement: advanced,
        on: g.day,
    })
    .await;

    let six = fin.settle(title, "850", account, "600").await.unwrap();
    assert_eq!(fin.title(title).await.open, money("250"));
    fin.refused(FinanceChange::Settle {
        title,
        expected_open: money("250"),
        account,
        on: g.day,
        amount: money("250.01"),
        document: None,
    })
    .await;
    fin.refused(FinanceChange::Settle {
        title,
        expected_open: money("850"),
        account,
        on: g.day,
        amount: money("1"),
        document: None,
    })
    .await;
    fin.run(FinanceChange::Reverse {
        settlement: six,
        on: g.day,
    })
    .await
    .unwrap();
    fin.refused(FinanceChange::Reverse {
        settlement: six,
        on: g.day,
    })
    .await;
    let view = fin.title(title).await;
    assert_eq!((view.open, view.settlements.len()), (money("850"), 2));

    // O mesmo evento do extrato entra uma vez e baixa uma vez.
    let sign = if view.direction == canteiro_domain::finance::Direction::Payable {
        "-"
    } else {
        ""
    };
    let day = g.day.to_string();
    let text = |value: &str| {
        format!("data;identificador;descrição;valor\n{day};EV-1;Liquidação de ensaio;{sign}{value}")
    };
    for value in ["850,00", "850,00"] {
        fin.run(FinanceChange::Statement {
            account,
            text: text(value),
        })
        .await
        .unwrap();
    }
    fin.refused(FinanceChange::Statement {
        account,
        text: text("851,00"),
    })
    .await;
    let entries = fin.page(g.contract).await.entries;
    assert_eq!(entries.len(), 1);
    let command = fin.command(FinanceChange::SettleEntry {
        title,
        expected_open: money("850"),
        entry: entries[0].id,
    });
    let owner = &g.owner.token;
    let (a, b) = tokio::join!(
        f.service.finance_execute(owner, command.clone()),
        f.service.finance_execute(owner, command),
    );
    assert_ne!(a.unwrap().repeated, b.unwrap().repeated);
    let detail = fin.page(g.contract).await;
    assert!(detail.entries.is_empty());
    assert_eq!(fin.title(title).await.open, money("0"));
    // Quitar não elimina a retenção, que tem saldo próprio.
    assert_eq!(detail.detail.unwrap().retention_open, money("50"));

    fin.refused_authorization("50.01").await;
    let release = fin
        .authorize(ContractAuthorizationKind::RetentionRelease, "50")
        .await
        .unwrap();
    fin.refused_authorization("50").await;
    fin.approve(g.contract, release).await.unwrap();
    fin.refused_authorization("0.01").await;
    let page = fin.page(g.contract).await;
    let work = page.works.iter().find(|w| w.work == g.work).unwrap();
    let stages = if sign == "-" {
        work.figures.cost
    } else {
        work.figures.revenue
    };
    // Liberar cria exigibilidade própria, sem aumentar execução ou compromisso.
    assert_eq!(
        (stages.measured, stages.committed, stages.retained),
        (money("1000"), money("1000"), money("0"))
    );
    assert_eq!(stages.settled, money("950"));
    assert_eq!(
        fin.origin(OriginKind::RetentionRelease).await.open,
        money("50")
    );
    // Anexo inexistente nesta empresa não serve de comprovante.
    let mut foreign = pdf(&f, &x, g.contract, "Comprovante").await;
    foreign.id = EntityId::from_uuid(Uuid::new_v4()).unwrap();
    let last = fin
        .run(fin.issue(
            fin.origin(OriginKind::RetentionRelease).await.id,
            "50",
            due,
            vec![],
        ))
        .await
        .unwrap();
    fin.refused(FinanceChange::Settle {
        title: last,
        expected_open: money("50"),
        account,
        on: g.day,
        amount: money("50"),
        document: Some(foreign),
    })
    .await;

    // Título de outra empresa não é alcançado, nem pelo identificador.
    let stranger = f.person("fin-outra", true).await;
    let (tenant, _) = f.create(&stranger, "Outra empresa").await;
    let selected = f.select(&stranger, &tenant).await;
    let mut other = fin.command(FinanceChange::CancelTitle {
        title: last,
        expected_version: EntityVersion::INITIAL,
    });
    other.context = canteiro_contracts::reliability::ReliabilityScope {
        organization_id: selected.organization_id,
        context_version: selected.context_version,
    };
    assert_eq!(
        f.service
            .finance_execute(&stranger.token, other)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    f.close().await;
}

impl Finance<'_> {
    async fn refused_authorization(&self, amount: &str) {
        assert_eq!(
            self.authorize(ContractAuthorizationKind::RetentionRelease, amount)
                .await
                .unwrap_err()
                .kind(),
            AuthErrorKind::InvalidInput
        );
    }
}
