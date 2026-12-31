//! #51 a #54 contra PostgreSQL real: saldo, corrida, papéis e medição única.
use super::{
    Fixture, Person,
    contract_start_tests::{party, scoped_grant},
    finance_tests::seed_finance,
    formal_amendments_tests::pdf,
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    contract_closure::ClosureCommand, maintenance::*, parties::PartyRole,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion, TenantId,
    calendar::execution_end,
    contract_closure::{ClosureKind, TerminationForm},
    decimal::Money,
    finance::OriginKind,
    maintenance::*,
    measurement_review::EvidenceDocument,
};
use uuid::Uuid;

fn money(v: &str) -> Money {
    v.parse().unwrap()
}
fn qty(code: &str, v: &str) -> ServiceQuantity {
    ServiceQuantity {
        code: code.into(),
        quantity: v.parse().unwrap(),
    }
}

struct Field<'a> {
    f: &'a Fixture,
    x: &'a FinalFixture,
    supplier: EntityId,
    executor: ReliabilityScope,
    today: CivilDate,
}

/// Edição publicada com dois serviços: A custa 100 e B custa 10,999999.
async fn catalog(f: &Fixture, x: &FinalFixture, edition: i32, codes: &[(&str, &str)]) {
    let g = &x.graph;
    sqlx::query("INSERT INTO canteiro.cost_catalogs(tenant_id,catalog_id,scope_id,title,created_by) VALUES($1,'BASE',$2,'Base de ensaio',$3) ON CONFLICT DO NOTHING")
        .bind(g.tenant).bind(g.contract.as_uuid()).bind(g.owner.id).execute(&f.admin).await.unwrap();
    sqlx::query("INSERT INTO canteiro.cost_catalog_editions(tenant_id,catalog_id,edition,source_title,source_organization,license,locality,tax_regime,competence,published_on,expected_items,created_by) VALUES($1,'BASE',$2,'Base de ensaio','Entidade fictícia','Uso em teste','SC','Sem desoneração',make_date(2026,$2,1),make_date(2026,$2,10),$3,$4)")
        .bind(g.tenant).bind(edition).bind(i32::try_from(codes.len()).unwrap()).bind(g.owner.id).execute(&f.admin).await.unwrap();
    for (code, price) in codes {
        sqlx::query("INSERT INTO canteiro.cost_catalog_items(tenant_id,catalog_id,edition,code,description,category,unit,price) VALUES($1,'BASE',$2,$3,'Serviço de ensaio','service','un',$4::NUMERIC)")
            .bind(g.tenant).bind(edition).bind(code).bind(price).execute(&f.admin).await.unwrap();
    }
    sqlx::query("UPDATE canteiro.cost_catalog_editions SET state='published',published_at=clock_timestamp() WHERE tenant_id=$1 AND edition=$2")
        .bind(g.tenant).bind(edition).execute(&f.admin).await.unwrap();
}

async fn photo(f: &Fixture, x: &FinalFixture, scope: EntityId) -> EvidenceDocument {
    let id = Uuid::new_v4();
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("INSERT INTO canteiro.documents(tenant_id,id,scope_id,active_version,created_by) VALUES($1,$2,$3,1,$4)")
        .bind(x.graph.tenant).bind(id).bind(scope.as_uuid()).bind(x.graph.owner.id).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO canteiro.document_versions(tenant_id,document_id,version,sha256,content,content_type,file_name,description,category,created_by,scanner) VALUES($1,$2,1,encode(sha256($3),'hex'),$3,'image/png','foto.png','Foto de ensaio','evidence',$4,'clamav-instream')")
        .bind(x.graph.tenant).bind(id).bind(id.as_bytes().to_vec()).bind(x.graph.owner.id).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    EvidenceDocument {
        id: EntityId::from_uuid(id).unwrap(),
        version: EntityVersion::INITIAL,
    }
}

impl<'a> Field<'a> {
    async fn new(f: &'a Fixture, x: &'a FinalFixture) -> Field<'a> {
        let g = &x.graph;
        let t = TenantId::from_uuid(g.tenant).unwrap();
        for (person, rights) in [
            (&g.owner, ("manager", &["view", "manage_portfolio"][..], 0)),
            (&x.approvals[0].0, ("viewer", &["view"][..], 0)),
            (&x.approvals[1].0, ("viewer", &["view"][..], 0)),
            (&g.supplier, ("viewer", &["view"][..], 0)),
        ] {
            scoped_grant(f, t, &g.owner, person, g.work, rights).await;
        }
        scoped_grant(
            f,
            t,
            &g.owner,
            &g.owner,
            g.contract,
            ("manager", &["view", "edit_contract_record"], 0),
        )
        .await;
        let supplier = party(
            f,
            &g.owner,
            "Mantenedora de ensaio",
            PartyRole::Supplier,
            None,
            None,
        )
        .await;
        let scope = f.current_scope(&g.supplier).await;
        catalog(f, x, 1, &[("A", "100"), ("B", "10.999999")]).await;
        let today: time::Date =
            sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE")
                .fetch_one(&f.admin)
                .await
                .unwrap();
        Field {
            f,
            x,
            supplier,
            executor: ReliabilityScope {
                organization_id: scope.organization_id,
                context_version: scope.context_version,
            },
            today: CivilDate::from_naive_date(today).unwrap(),
        }
    }
    fn who(&self, role: MaintenanceRole) -> (&Person, &ReliabilityScope) {
        match role {
            MaintenanceRole::Requester => (&self.x.approvals[0].0, &self.x.approvals[0].1),
            MaintenanceRole::Coordinator => (&self.x.approvals[1].0, &self.x.approvals[1].1),
            MaintenanceRole::Inspector => (&self.x.graph.owner, &self.x.owner_context),
            MaintenanceRole::Executor => (&self.x.graph.supplier, &self.executor),
        }
    }
    async fn staff(&self, limit: &str) {
        for role in MaintenanceRole::ALL.iter().copied() {
            self.act(
                MaintenanceRole::Inspector,
                MaintenanceChange::Link {
                    user: EntityId::from_uuid(self.who(role).0.id).unwrap(),
                    role,
                    starts_on: self.today,
                    ends_on: None,
                    approval_limit: (role == MaintenanceRole::Coordinator).then(|| money(limit)),
                },
            )
            .await
            .unwrap();
        }
    }
    fn command(&self, role: MaintenanceRole, change: MaintenanceChange) -> MaintenanceCommand {
        MaintenanceCommand {
            context: self.who(role).1.clone(),
            work: self.x.graph.work,
            operation_key: Uuid::new_v4().to_string(),
            reason: "Registro de manutenção de ensaio".into(),
            change,
        }
    }
    async fn send(
        &self,
        role: MaintenanceRole,
        command: MaintenanceCommand,
    ) -> Result<MaintenanceReceipt, AuthError> {
        self.f
            .service
            .maintenance_execute(&self.who(role).0.token, command)
            .await
    }
    async fn act(
        &self,
        role: MaintenanceRole,
        change: MaintenanceChange,
    ) -> Result<EntityId, AuthError> {
        self.send(role, self.command(role, change))
            .await
            .map(|r| r.id)
    }
    async fn refused(&self, role: MaintenanceRole, change: MaintenanceChange) -> String {
        let error = self.act(role, change).await.unwrap_err();
        assert!(
            matches!(
                error.kind(),
                AuthErrorKind::InvalidInput | AuthErrorKind::Conflict
            ),
            "{error:?}"
        );
        error.message().to_owned()
    }
    async fn detail(&self, role: MaintenanceRole, request: Option<EntityId>) -> MaintenanceDetail {
        self.f
            .service
            .maintenance_page(
                &self.who(role).0.token,
                None,
                Some((self.x.graph.work, request)),
            )
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn order(&self, request: EntityId) -> OrderView {
        self.detail(MaintenanceRole::Inspector, Some(request))
            .await
            .trail
            .unwrap()
            .orders
            .remove(0)
    }
    async fn agreement(&self, change: AgreementChange) -> Result<EntityId, AuthError> {
        self.f
            .service
            .agreement_execute(
                &self.x.graph.owner.token,
                AgreementCommand {
                    context: self.x.owner_context.clone(),
                    contract: self.x.graph.contract,
                    operation_key: Uuid::new_v4().to_string(),
                    reason: "Acordo de ensaio".into(),
                    change,
                },
            )
            .await
            .map(|r| r.id)
    }
    async fn lot(&self, id: EntityId) -> LotView {
        self.f
            .service
            .agreement_page(&self.x.graph.owner.token, None, Some(self.x.graph.contract))
            .await
            .unwrap()
            .detail
            .unwrap()
            .lots
            .into_iter()
            .find(|l| l.id == id)
            .unwrap()
    }
    fn terms(&self, name: &str, limit: &str, bdi: &str) -> LotTerms {
        LotTerms {
            name: name.into(),
            supplier: self.supplier,
            regime: LotRegime::Value,
            limit: money(limit),
            bdi: bdi.parse().unwrap(),
            discount: "0".parse().unwrap(),
        }
    }
    async fn load(&self, lot: EntityId, edition: i32) -> Result<EntityId, AuthError> {
        self.agreement(AgreementChange::Load {
            lot,
            expected_version: self.lot(lot).await.version,
            catalog: "BASE".into(),
            edition,
            quantities: vec![],
        })
        .await
    }
    async fn ready_lot(&self, name: &str, limit: &str) -> EntityId {
        let lot = self
            .agreement(AgreementChange::SaveLot {
                lot: None,
                expected_version: 0,
                terms: self.terms(name, limit, "0"),
            })
            .await
            .unwrap();
        self.load(lot, 1).await.unwrap();
        self.agreement(AgreementChange::Activate {
            lot,
            expected_version: 1,
        })
        .await
        .unwrap();
        lot
    }
    async fn approved_request(&self) -> EntityId {
        let photo = photo(self.f, self.x, self.x.graph.work).await;
        let id = self
            .act(
                MaintenanceRole::Requester,
                MaintenanceChange::SaveRequest {
                    request: None,
                    input: RequestInput {
                        kind: RequestKind::Corrective,
                        priority: Priority::High,
                        observed_on: self.today,
                        description: "Infiltração na sala de reunião".into(),
                        photos: vec![photo],
                    },
                },
            )
            .await
            .unwrap();
        for (role, version, to) in [
            (MaintenanceRole::Requester, 1, RequestState::Forwarded),
            (MaintenanceRole::Coordinator, 2, RequestState::Approved),
        ] {
            self.act(role, move_request(id, version, to)).await.unwrap();
        }
        id
    }
    fn draft(
        &self,
        request: EntityId,
        lot: EntityId,
        items: Vec<ServiceQuantity>,
    ) -> MaintenanceChange {
        MaintenanceChange::SaveOrder {
            request,
            order: None,
            lot,
            due_on: self.today,
            items,
        }
    }
    async fn move_order(&self, request: EntityId, to: OrderState) -> Result<EntityId, AuthError> {
        let order = self.order(request).await;
        let role = match to {
            OrderState::Submitted | OrderState::Concluded => MaintenanceRole::Inspector,
            _ => MaintenanceRole::Coordinator,
        };
        self.act(
            role,
            MaintenanceChange::MoveOrder {
                order: Target {
                    id: order.id,
                    expected_version: order.version,
                },
                to,
            },
        )
        .await
    }
    async fn report(
        &self,
        order: EntityId,
        code: &str,
        quantity: &str,
    ) -> Result<EntityId, AuthError> {
        let evidence = vec![photo(self.f, self.x, self.x.graph.work).await];
        self.act(
            MaintenanceRole::Executor,
            MaintenanceChange::Report {
                order,
                performed_on: self.today,
                items: vec![qty(code, quantity)],
                evidence,
            },
        )
        .await
    }
}

fn move_request(id: EntityId, version: i64, to: RequestState) -> MaintenanceChange {
    MaintenanceChange::MoveRequest {
        request: Target {
            id,
            expected_version: version,
        },
        to,
    }
}
fn decide(report: EntityId, version: i64, outcome: ReportOutcome) -> MaintenanceChange {
    MaintenanceChange::Decide {
        report,
        expected_version: version,
        outcome,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn agreement_freezes_prices_after_release_and_updates_never_change_orders() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let c = Field::new(&f, &x).await;
    c.staff("5000").await;
    let save = |lot, version, terms| AgreementChange::SaveLot {
        lot,
        expected_version: version,
        terms,
    };
    let over = c
        .agreement(save(None, 0, c.terms("Lote grande", "1000.01", "20")))
        .await
        .unwrap_err();
    assert!(over.message().contains("valor vigente"), "{over:?}");
    let lot = c
        .agreement(save(None, 0, c.terms("Predial", "600", "20")))
        .await
        .unwrap();
    // Sem base de preços não há o que liberar.
    let activate = |version| AgreementChange::Activate {
        lot,
        expected_version: version,
    };
    assert!(c.agreement(activate(1)).await.is_err());
    c.load(lot, 1).await.unwrap();
    let view = c.lot(lot).await;
    assert_eq!(view.prices[0].unit_price, "120".parse().unwrap());
    assert_eq!(view.prices[1].unit_price, "13.199999".parse().unwrap());
    assert!(view.prices[0].available.is_none());

    // Mudar o BDI antes da liberação retira a base anterior de uso e a conserva.
    c.agreement(save(Some(lot), 1, c.terms("Predial", "600", "10")))
        .await
        .unwrap();
    let view = c.lot(lot).await;
    assert!(view.prices.is_empty() && !view.loads[0].current);
    assert!(c.agreement(activate(2)).await.is_err());
    c.load(lot, 1).await.unwrap();
    c.agreement(activate(2)).await.unwrap();
    let late = c
        .agreement(save(Some(lot), 3, c.terms("Predial", "600", "15")))
        .await
        .unwrap_err();
    assert!(late.message().contains("não mudam"), "{late:?}");
    c.agreement(save(Some(lot), 3, c.terms("Predial", "500", "10")))
        .await
        .unwrap();

    // Base nova amplia a escolha, sem entrar em ordem nem reajustar a existente.
    let request = c.approved_request().await;
    c.act(
        MaintenanceRole::Inspector,
        c.draft(request, lot, vec![qty("A", "1")]),
    )
    .await
    .unwrap();
    catalog(&f, &x, 2, &[("A", "200"), ("C", "5")]).await;
    c.load(lot, 2).await.unwrap();
    let order = c.order(request).await;
    assert_eq!((order.items.len(), order.total), (1, money("110")));
    assert_eq!(c.lot(lot).await.price_count, 3);
    let missing = c
        .refused(
            MaintenanceRole::Inspector,
            MaintenanceChange::SaveOrder {
                request,
                order: Some(Target {
                    id: order.id,
                    expected_version: 1,
                }),
                lot,
                due_on: c.today,
                items: vec![qty("Z", "1")],
            },
        )
        .await;
    assert!(missing.contains('Z'));
    c.act(
        MaintenanceRole::Inspector,
        MaintenanceChange::SaveOrder {
            request,
            order: Some(Target {
                id: order.id,
                expected_version: 1,
            }),
            lot,
            due_on: c.today,
            items: vec![qty("C", "2")],
        },
    )
    .await
    .unwrap();
    assert_eq!(c.order(request).await.total, money("11"));

    // No regime por quantidade, o saldo físico existe e limita a ordem.
    let mut terms = c.terms("Por quantidade", "400", "0");
    terms.regime = LotRegime::Quantity;
    let counted = c.agreement(save(None, 0, terms)).await.unwrap();
    assert!(c.load(counted, 1).await.is_err());
    c.agreement(AgreementChange::Load {
        lot: counted,
        expected_version: 1,
        catalog: "BASE".into(),
        edition: 1,
        quantities: vec![qty("A", "2")],
    })
    .await
    .unwrap();
    c.agreement(AgreementChange::Activate {
        lot: counted,
        expected_version: 1,
    })
    .await
    .unwrap();
    let request = c.approved_request().await;
    c.act(
        MaintenanceRole::Inspector,
        c.draft(request, counted, vec![qty("A", "3")]),
    )
    .await
    .unwrap();
    let error = c
        .move_order(request, OrderState::Submitted)
        .await
        .unwrap_err();
    assert!(
        error.message().contains("quantidade contratada"),
        "{error:?}"
    );
    assert_eq!(
        c.lot(counted).await.prices[0].available,
        Some("2".parse().unwrap())
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn demand_needs_link_photo_and_decision_and_keeps_its_history() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let c = Field::new(&f, &x).await;
    let input = |photos| RequestInput {
        kind: RequestKind::Corrective,
        priority: Priority::Normal,
        observed_on: c.today,
        description: "Porta emperrada no acesso principal".into(),
        photos,
    };
    let save = |request, photos| MaintenanceChange::SaveRequest {
        request,
        input: input(photos),
    };
    // Consultar a obra não basta: o papel vem do vínculo com o ativo.
    let error = c
        .act(MaintenanceRole::Requester, save(None, vec![]))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), AuthErrorKind::Forbidden);
    assert!(
        f.service
            .maintenance_page(
                &c.who(MaintenanceRole::Requester).0.token,
                None,
                Some((x.graph.work, None)),
            )
            .await
            .is_err()
    );
    c.staff("50").await;
    let id = c
        .act(MaintenanceRole::Requester, save(None, vec![]))
        .await
        .unwrap();
    // O rascunho é só de quem o escreveu.
    assert!(
        c.detail(MaintenanceRole::Coordinator, None)
            .await
            .requests
            .is_empty()
    );
    let message = c
        .refused(
            MaintenanceRole::Requester,
            move_request(id, 1, RequestState::Forwarded),
        )
        .await;
    assert!(message.contains("foto"));
    let kept = c.detail(MaintenanceRole::Requester, Some(id)).await;
    assert_eq!(kept.trail.unwrap().request.state, RequestState::Draft);

    let foreign = photo(&f, &x, x.graph.contract).await;
    let target = |version| {
        Some(Target {
            id,
            expected_version: version,
        })
    };
    c.refused(MaintenanceRole::Requester, save(target(1), vec![foreign]))
        .await;
    let own = photo(&f, &x, x.graph.work).await;
    c.act(MaintenanceRole::Requester, save(target(1), vec![own]))
        .await
        .unwrap();
    let stale = c
        .act(MaintenanceRole::Requester, save(target(1), vec![own]))
        .await
        .unwrap_err();
    assert_eq!(stale.kind(), AuthErrorKind::Conflict);
    let send = c.command(
        MaintenanceRole::Requester,
        move_request(id, 2, RequestState::Forwarded),
    );
    let (a, b) = tokio::join!(
        c.send(MaintenanceRole::Requester, send.clone()),
        c.send(MaintenanceRole::Requester, send)
    );
    assert_ne!(a.unwrap().repeated, b.unwrap().repeated);
    for change in [
        move_request(id, 3, RequestState::Discarded),
        save(target(3), vec![own]),
    ] {
        c.refused(MaintenanceRole::Requester, change).await;
    }
    let notices: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.user_notices WHERE kind='maintenance' AND recipient_id=$1 AND target_id=$2",
    )
    .bind(c.who(MaintenanceRole::Coordinator).0.id)
    .bind(id.as_uuid())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(notices, 1);

    // Quem solicita não decide a própria demanda.
    assert_eq!(
        c.act(
            MaintenanceRole::Requester,
            move_request(id, 3, RequestState::Approved)
        )
        .await
        .unwrap_err()
        .kind(),
        AuthErrorKind::Forbidden
    );
    c.act(
        MaintenanceRole::Coordinator,
        move_request(id, 3, RequestState::Cancelled),
    )
    .await
    .unwrap();
    let kept = c
        .detail(MaintenanceRole::Requester, Some(id))
        .await
        .trail
        .unwrap();
    assert_eq!(kept.request.photos, vec![own]);
    assert_eq!(kept.steps.len(), 4);
    assert_eq!(kept.steps[3].reason, "Registro de manutenção de ensaio");

    // Encerrado o vínculo, o papel termina no mesmo dia.
    let link = c
        .detail(MaintenanceRole::Inspector, None)
        .await
        .links
        .into_iter()
        .find(|l| l.role == MaintenanceRole::Requester)
        .unwrap();
    c.act(
        MaintenanceRole::Inspector,
        MaintenanceChange::EndLink {
            link: link.id,
            on: c.today,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        c.act(MaintenanceRole::Requester, save(None, vec![]))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );

    // Alçada: a coordenação autoriza até o valor do seu vínculo.
    c.act(
        MaintenanceRole::Inspector,
        MaintenanceChange::Link {
            user: link.user,
            role: MaintenanceRole::Requester,
            starts_on: c.today,
            ends_on: None,
            approval_limit: None,
        },
    )
    .await
    .unwrap();
    let lot = c.ready_lot("Lote", "300").await;
    let request = c.approved_request().await;
    assert!(
        c.detail(MaintenanceRole::Inspector, None)
            .await
            .totals
            .is_some()
    );
    assert_eq!(c.lot(lot).await.balance.reserved, money("0"));
    c.act(
        MaintenanceRole::Inspector,
        c.draft(request, lot, vec![qty("A", "1")]),
    )
    .await
    .unwrap();
    c.move_order(request, OrderState::Submitted).await.unwrap();
    let error = c.move_order(request, OrderState::Issued).await.unwrap_err();
    assert!(error.message().contains("alçada"), "{error:?}");
    // Quem só solicita não vê valores da ordem.
    let seen = c.detail(MaintenanceRole::Requester, Some(request)).await;
    assert!(seen.trail.unwrap().orders.is_empty() && seen.lots.is_empty());
    let seen = c.detail(MaintenanceRole::Executor, Some(request)).await;
    assert!(seen.trail.unwrap().orders.is_empty());
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn reserve_execution_measure_and_billing_debit_the_limit_only_once() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let fin = seed_finance(&f, &x).await;
    let c = Field::new(&f, &x).await;
    c.staff("5000").await;

    // Duas ordens de 200 e 150 disputam um lote de 300.
    let race = c.ready_lot("Disputa", "300").await;
    let (first, second) = (c.approved_request().await, c.approved_request().await);
    for (request, quantity) in [(first, "2"), (second, "1.5")] {
        c.act(
            MaintenanceRole::Inspector,
            c.draft(request, race, vec![qty("A", quantity)]),
        )
        .await
        .unwrap();
    }
    assert_eq!(c.lot(race).await.balance.reserved, money("0"));
    let (a, b) = tokio::join!(
        c.move_order(first, OrderState::Submitted),
        c.move_order(second, OrderState::Submitted),
    );
    assert_ne!(a.is_ok(), b.is_ok());
    assert!(c.lot(race).await.balance.reserved <= money("200"));

    // Caso de referência: limite 100, ordem 80, execução 50, cancelamento 30.
    let lot = c.ready_lot("Referência", "100").await;
    let request = c.approved_request().await;
    c.act(
        MaintenanceRole::Inspector,
        c.draft(request, lot, vec![qty("A", "0.8")]),
    )
    .await
    .unwrap();
    let order = c.order(request).await;
    assert!(c.report(order.id, "A", "0.1").await.is_err());
    c.move_order(request, OrderState::Submitted).await.unwrap();
    assert!(c.report(order.id, "A", "0.1").await.is_err());
    c.move_order(request, OrderState::Issued).await.unwrap();
    assert!(c.report(order.id, "A", "0.81").await.is_err());
    let report = c.report(order.id, "A", "0.5").await.unwrap();
    // A soma do que está em conferência também respeita a ordem.
    assert!(c.report(order.id, "A", "0.31").await.is_err());
    assert_eq!(
        c.act(
            MaintenanceRole::Executor,
            decide(report, 0, ReportOutcome::Confirmed)
        )
        .await
        .unwrap_err()
        .kind(),
        AuthErrorKind::Forbidden
    );
    c.act(
        MaintenanceRole::Inspector,
        decide(report, 0, ReportOutcome::Divergent),
    )
    .await
    .unwrap();
    assert_eq!(c.lot(lot).await.balance.reserved, money("80"));
    // A divergência aberta protege o saldo contra cancelamento.
    let error = c
        .move_order(request, OrderState::Cancelled)
        .await
        .unwrap_err();
    assert!(error.message().contains("divergência"), "{error:?}");
    let confirm = c.command(
        MaintenanceRole::Inspector,
        decide(report, 1, ReportOutcome::Confirmed),
    );
    let (a, b) = tokio::join!(
        c.send(MaintenanceRole::Inspector, confirm.clone()),
        c.send(MaintenanceRole::Inspector, confirm)
    );
    assert_ne!(a.unwrap().repeated, b.unwrap().repeated);
    let view = c.lot(lot).await;
    assert_eq!(
        (view.balance.consumed, view.balance.reserved, view.available),
        (money("50"), money("30"), money("20"))
    );

    // Revisão posterior exige nova decisão e não reduz o que já foi feito.
    let current = c.order(request).await;
    let revise = |quantity: &str| MaintenanceChange::SaveOrder {
        request,
        order: Some(Target {
            id: order.id,
            expected_version: current.version,
        }),
        lot,
        due_on: c.today,
        items: vec![qty("A", quantity)],
    };
    let error = c.refused(MaintenanceRole::Inspector, revise("0.4")).await;
    assert!(error.contains("já executados"));
    c.act(MaintenanceRole::Inspector, revise("0.9"))
        .await
        .unwrap();
    assert_eq!(c.lot(lot).await.balance.reserved, money("30"));
    c.move_order(request, OrderState::Submitted).await.unwrap();
    assert_eq!(c.lot(lot).await.balance.reserved, money("40"));
    // Até a decisão, a executora segue a versão autorizada.
    assert!(c.report(order.id, "A", "0.31").await.is_err());

    let before = c.order(request).await;
    let cancel = c.command(
        MaintenanceRole::Coordinator,
        MaintenanceChange::MoveOrder {
            order: Target {
                id: before.id,
                expected_version: before.version,
            },
            to: OrderState::Cancelled,
        },
    );
    assert!(
        !c.send(MaintenanceRole::Coordinator, cancel.clone())
            .await
            .unwrap()
            .repeated
    );
    assert!(
        c.send(MaintenanceRole::Coordinator, cancel)
            .await
            .unwrap()
            .repeated
    );
    let view = c.lot(lot).await;
    assert_eq!(
        (view.balance.consumed, view.balance.reserved, view.available),
        (money("50"), money("0"), money("50"))
    );
    let next = c.approved_request().await;
    c.act(
        MaintenanceRole::Inspector,
        c.draft(next, lot, vec![qty("A", "0.6")]),
    )
    .await
    .unwrap();
    let error = c.move_order(next, OrderState::Submitted).await.unwrap_err();
    assert!(error.message().contains("saldo"), "{error:?}");

    // A mesma execução não entra em duas medições, nem em corrida.
    let measure = || MaintenanceChange::Measure {
        reports: vec![report],
    };
    let (a, b) = tokio::join!(
        c.act(MaintenanceRole::Inspector, measure()),
        c.act(MaintenanceRole::Inspector, measure())
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let measurement = a.or(b).unwrap();
    let step = |version, to| MaintenanceChange::MoveMeasurement {
        measurement: Target {
            id: measurement,
            expected_version: version,
        },
        to,
    };
    c.act(
        MaintenanceRole::Executor,
        step(1, MeasurementState::Divergent),
    )
    .await
    .unwrap();
    let bill = |version| MaintenanceChange::Bill {
        measurement: Target {
            id: measurement,
            expected_version: version,
        },
        cost_centre: "Manutenção".into(),
    };
    c.refused(MaintenanceRole::Inspector, bill(2)).await;
    let shown = c.detail(MaintenanceRole::Inspector, None).await;
    assert_eq!(shown.measurements[0].state, MeasurementState::Divergent);
    c.act(
        MaintenanceRole::Inspector,
        step(2, MeasurementState::Conference),
    )
    .await
    .unwrap();
    c.act(
        MaintenanceRole::Executor,
        step(3, MeasurementState::Validated),
    )
    .await
    .unwrap();

    // Encerrar o contrato não impede cobrar o que já foi executado.
    let signed = pdf(&f, &x, x.graph.contract, "Rescisão").await;
    f.service
        .closure_execute(
            &x.graph.owner.token,
            ClosureCommand {
                context: x.owner_context.clone(),
                contract: x.graph.contract,
                expected_version: 0,
                operation_key: Uuid::new_v4().to_string(),
                kind: ClosureKind::Termination,
                form: Some(TerminationForm::Mutual),
                effective_on: c.today,
                document: Some(signed),
                reason: "Rescisão de ensaio".into(),
            },
        )
        .await
        .unwrap();
    assert!(
        c.agreement(AgreementChange::SaveLot {
            lot: None,
            expected_version: 0,
            terms: c.terms("Tardio", "10", "0"),
        })
        .await
        .is_err()
    );
    let origins = fin.detail().await.origins.len();
    c.act(MaintenanceRole::Inspector, bill(4)).await.unwrap();
    // Enviar não cria título nem caixa antes da autorização.
    assert_eq!(fin.detail().await.origins.len(), origins);
    let billing: Uuid = sqlx::query_scalar(
        "SELECT billing_id FROM canteiro.maintenance_measurements WHERE measurement_id=$1",
    )
    .bind(measurement.as_uuid())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    fin.approve(x.graph.contract, EntityId::from_uuid(billing).unwrap())
        .await
        .unwrap();
    let origin = fin.origin(OriginKind::Commitment).await;
    assert_eq!(origin.amount, money("50"));
    fin.run(fin.issue(origin.id, "50", execution_end(c.today, 30).unwrap(), vec![]))
        .await
        .unwrap();
    let view = c.lot(lot).await;
    assert_eq!(
        (view.balance.consumed, view.available, view.measured),
        (money("50"), money("50"), money("50"))
    );
    let totals = c
        .detail(MaintenanceRole::Inspector, None)
        .await
        .totals
        .unwrap();
    assert_eq!(
        (totals.executed, totals.measured, totals.billed),
        (money("50"), money("50"), money("50"))
    );
    super::reports_tests::assert_listed(
        &f,
        &x.graph.owner,
        &[canteiro_domain::reports::ReportKind::Maintenance],
    )
    .await;
    f.close().await;
}
