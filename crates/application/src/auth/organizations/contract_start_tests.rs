//! Exercita a OS com autorização real do serviço e PostgreSQL sob papel restrito.
//! Instrumento, cronograma e arquivos representam etapas anteriores já conferidas.
use super::*;
use canteiro_contracts::{
    contract_start::{StartConfirm, StartDocumentRef, StartInput, StartLicenseExplanation},
    obligations::{ObligationCommand, ObligationKind, ObligationSpec, TechnicalActivity},
    parties::{Contact, PartyCommand, PartyInput, PartyKind, PartyRole, Professional},
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId, UtcInstant,
    budgets::{
        BudgetLine, BudgetRevision, BudgetSchedule, BudgetState, BudgetVariation, PeriodBasis,
    },
    calendar::{CalendarPolicy, execution_end},
    contracts::{
        AdjustmentPolicy, ApprovedBudgetSource, Contract, ContractDates, ContractDocument,
        ContractDocumentKind, ContractDraft, ContractKind, ContractParties, ContractPerspective,
        ContractPolicies, ContractRegime, ContractWork, ExecutionState, PlannedExecution,
        RetentionPolicy, SignaturePolicy, TenantRef, TermDuration, WorkAllocation,
    },
    decimal::CalculationPolicy,
    execution_planning::{PlanningSchedule, contract_groups},
    portfolio::{AssetOwnership, LocalityAllocation, WorkInput, WorkStatus},
};
use canteiro_persistence::{
    auth::AuthStore,
    budgets::{BudgetTransition, BudgetWrite},
    commercial::{CommercialKind, CommercialWrite, ContractBudgetBinding},
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn entity() -> EntityId {
    EntityId::from_uuid(Uuid::new_v4()).unwrap()
}

fn selection(value: OrganizationScope) -> ReliabilityScope {
    ReliabilityScope {
        organization_id: value.organization_id,
        context_version: value.context_version,
    }
}

fn scoped(tenant: TenantId, id: EntityId) -> TenantRef {
    TenantRef { tenant, id }
}

pub(super) async fn scoped_grant(
    f: &Fixture,
    tenant: TenantId,
    issuer: &Person,
    holder: &Person,
    scope: EntityId,
    rights: (&str, &[&str], i64),
) -> Uuid {
    let (role, actions, ceiling) = rights;
    let grant = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO canteiro.access_grants(
           tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by
         ) VALUES($1,$2,$3,$4,$5,$6,$7::BIGINT,clock_timestamp()-interval '1 minute',$8)",
    )
    .bind(tenant.as_uuid())
    .bind(grant)
    .bind(scope.as_uuid())
    .bind(holder.id)
    .bind(role)
    .bind(actions)
    .bind(ceiling)
    .bind(issuer.id)
    .execute(&f.admin)
    .await
    .unwrap();
    grant
}

pub(super) async fn party(
    f: &Fixture,
    owner: &Person,
    name: &str,
    role: PartyRole,
    registration: Option<(CivilDate, CivilDate)>,
    account: Option<&Person>,
) -> EntityId {
    let professional = registration.map(|(from, until)| Professional {
        council: "CREA".into(),
        registration: "123456-7".into(),
        uf: "SC".into(),
        valid_from: Some(from),
        valid_until: Some(until),
    });
    let result = f
        .service
        .parties_execute(
            &owner.token,
            PartyCommand::Save {
                context: f.current_scope(owner).await,
                key: Uuid::new_v4().to_string(),
                id: None,
                expected_version: None,
                input: PartyInput {
                    kind: if professional.is_some() {
                        PartyKind::Person
                    } else {
                        PartyKind::Company
                    },
                    name: name.into(),
                    tax_id: None,
                    roles: vec![role],
                    contacts: account
                        .map(|value| Contact {
                            name: "Contato de ensaio".into(),
                            email: value.email.clone(),
                            phone: String::new(),
                        })
                        .into_iter()
                        .collect(),
                    address: String::new(),
                    professional,
                    active: true,
                },
                reason: "Cadastrar parte de ensaio da ordem de serviço".into(),
            },
        )
        .await
        .unwrap();
    result.ids[0].parse().unwrap()
}

pub(super) async fn accepted_pdf(
    f: &Fixture,
    tenant: TenantId,
    author: &Person,
    scope: EntityId,
    label: &str,
    category: &str,
) -> EntityId {
    // Arquivo sintético pós-quarentena. A própria quarentena tem testes na issue #10.
    let document = entity();
    let mut pdf = lopdf::Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let page = pdf.add_object(lopdf::dictionary! {
        "Type"=>"Page", "Parent"=>pages, "MediaBox"=>vec![0.into(),0.into(),100.into(),100.into()]
    });
    pdf.objects.insert(
        pages,
        lopdf::dictionary! {"Type"=>"Pages", "Kids"=>vec![page.into()], "Count"=>1}.into(),
    );
    let catalog = pdf.add_object(lopdf::dictionary! {"Type"=>"Catalog", "Pages"=>pages});
    pdf.trailer.set("Root", catalog);
    let info = pdf.add_object(lopdf::dictionary! {
        "Title"=>lopdf::Object::string_literal(label.to_owned())
    });
    pdf.trailer.set("Info", info);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));

    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO canteiro.documents(tenant_id,id,scope_id,active_version,created_by)
         VALUES($1,$2,$3,1,$4)",
    )
    .bind(tenant.as_uuid())
    .bind(document.as_uuid())
    .bind(scope.as_uuid())
    .bind(author.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO canteiro.document_versions(
             tenant_id,document_id,version,sha256,content,content_type,file_name,
             description,category,created_by,scanner
         ) VALUES($1,$2,1,$3,$4,'application/pdf','origem.pdf',$5,$6,$7,'clamav-instream')",
    )
    .bind(tenant.as_uuid())
    .bind(document.as_uuid())
    .bind(hash)
    .bind(bytes)
    .bind(label)
    .bind(category)
    .bind(author.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    document
}

async fn technical_evidence(
    f: &Fixture,
    owner: &Person,
    work: EntityId,
    mut spec: ObligationSpec,
    document: EntityId,
) -> EntityId {
    spec.document_id = Some(document);
    spec.document_version = Some(1);
    f.service
        .obligations_execute(
            &owner.token,
            ObligationCommand {
                context: selection(f.current_scope(owner).await),
                operation_key: Uuid::new_v4().to_string(),
                scope_id: work.to_string(),
                obligation_id: None,
                expected_version: None,
                reason: "Conferência documental de ensaio".into(),
                spec,
                confirm: true,
            },
        )
        .await
        .unwrap()
        .obligation
        .id
        .parse()
        .unwrap()
}

// Aprovação sintética das etapas anteriores, sem desativar os guardas do banco.
async fn approved_budget_source(
    f: &Fixture,
    contract_context: (TenantId, EntityId),
    actors: (&Person, &Person),
    revision: &BudgetRevision,
) -> (EntityId, String) {
    let (tenant, budget) = contract_context;
    let (owner, approver) = actors;
    let approval_id = entity();
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(revision).unwrap())
    );
    let store = AuthStore::new(f.database.clone());
    for (offset, (actor, state, transition, evidence)) in [
        (owner, BudgetState::Draft, None, serde_json::json!({})),
        (
            owner,
            BudgetState::Review,
            Some(BudgetTransition::StartReview),
            serde_json::json!({}),
        ),
        (
            owner,
            BudgetState::Finalized,
            Some(BudgetTransition::Finalize),
            serde_json::json!({"proposer_id":owner.id}),
        ),
        (
            approver,
            BudgetState::Approved,
            Some(BudgetTransition::Approve),
            serde_json::json!({"approval_id":approval_id, "approved_hash":hash}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut copy = revision.clone();
        copy.revision = u32::try_from(offset + 1).unwrap();
        copy.status = state;
        let payload = serde_json::to_string(&copy).unwrap();
        let state_name = match state {
            BudgetState::Draft => "draft",
            BudgetState::Review => "review",
            BudgetState::Finalized => "finalized",
            BudgetState::Approved => "approved",
        };
        let mut tx = store.begin().await.unwrap();
        tx.org_set_actor(actor.id).await.unwrap();
        tx.org_set_tenant(tenant.as_uuid()).await.unwrap();
        let write = BudgetWrite {
            tenant: tenant.as_uuid(),
            scope: budget.as_uuid(),
            expected: (offset > 0).then(|| i64::try_from(offset).unwrap()),
            actor: actor.id,
            operation_key: Uuid::new_v4(),
            fingerprint: &[59; 32],
            reason: "Preparar fonte aprovada de ensaio",
            payload: &payload,
            state: state_name,
        };
        let stored = if let Some(transition) = transition {
            tx.budget_write_transition(&write, transition, &evidence.to_string())
                .await
        } else {
            tx.budget_write(&write).await
        }
        .unwrap()
        .unwrap();
        assert_eq!(stored.version, i64::from(copy.revision));
        tx.commit().await.unwrap();
    }
    (approval_id, hash)
}

const FORMAL_CONTRACT_VERSION: i64 = 3;

struct StartGraph {
    tenant: TenantId,
    owner: Person,
    approver: Person,
    supplier: Person,
    context: ReliabilityScope,
    grant: Uuid,
    work: EntityId,
    contract: EntityId,
    foreign_scope_document: EntityId,
    instrument_document: EntityId,
    order_document: EntityId,
    signed: CivilDate,
    issued: CivilDate,
    starts: CivilDate,
    ends: CivilDate,
    valid_to: CivilDate,
}

impl StartGraph {
    async fn seed(f: &Fixture) -> Self {
        Self::seed_instrument(f, ContractRegime::UnitPrice, true).await
    }

    async fn seed_instrument(f: &Fixture, regime: ContractRegime, with_baseline: bool) -> Self {
        Self::seed_instrument_with_adjustment(f, regime, with_baseline, |_| AdjustmentPolicy::None)
            .await
    }

    async fn seed_instrument_with_adjustment(
        f: &Fixture,
        regime: ContractRegime,
        with_baseline: bool,
        adjustment: impl FnOnce(CivilDate) -> AdjustmentPolicy,
    ) -> Self {
        Self::seed_instrument_priced(
            f,
            regime,
            with_baseline,
            adjustment,
            ("1", "123.45", "123.45", 500),
        )
        .await
    }

    async fn seed_instrument_priced(
        f: &Fixture,
        regime: ContractRegime,
        with_baseline: bool,
        adjustment: impl FnOnce(CivilDate) -> AdjustmentPolicy,
        (quantity, price, total, limit): (&str, &str, &str, i64),
    ) -> Self {
        let owner = f.person("os-manager", true).await;
        let approver = f.person("os-approver", true).await;
        let supplier = f.person("os-contractor-account", false).await;
        let (organization, _) = f.create(&owner, "Execução de obra sintética").await;
        f.select(&owner, &organization).await;
        f.add(&owner, &approver, OrganizationRole::Member).await;
        f.add(&owner, &supplier, OrganizationRole::Member).await;
        f.select(&supplier, &organization).await;
        let context = selection(f.select(&approver, &organization).await);
        let tenant: TenantId = organization.parse().unwrap();

        let work = entity();
        let other_work = entity();
        let contract = entity();
        let budget = entity();
        for (id, kind, parent) in [
            (work, "work", None),
            (other_work, "work", None),
            (contract, "contract", Some(work)),
            (budget, "budget", Some(contract)),
        ] {
            sqlx::query(
                "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by)
                 VALUES($1,$2,$3,'Referência sintética',$4,$5)",
            )
            .bind(tenant.as_uuid())
            .bind(id.as_uuid())
            .bind(kind)
            .bind(parent.map(EntityId::as_uuid))
            .bind(owner.id)
            .execute(&f.admin)
            .await
            .unwrap();
        }
        let portfolio = WorkInput {
            title: "Obra sintética".into(),
            development: String::new(),
            asset_name: String::new(),
            ownership: AssetOwnership::Owned,
            cost_center: String::new(),
            external_reference: String::new(),
            status: WorkStatus::Planned,
            address: String::new(),
            latitude: None,
            longitude: None,
            section: String::new(),
            dimension: "1".parse().unwrap(),
            unit: "un".into(),
            localities: vec![LocalityAllocation {
                municipality: "Florianópolis".into(),
                uf: "SC".into(),
                percentage: "100".parse().unwrap(),
                dimension: "1".parse().unwrap(),
            }],
            contract_ids: vec![contract.to_string()],
        }
        .validated()
        .unwrap();
        sqlx::query(
            "INSERT INTO canteiro.portfolio_works(tenant_id,id,title,status,data,created_by)
             VALUES($1,$2,'Obra sintética','planned',$4,$3)",
        )
        .bind(tenant.as_uuid())
        .bind(work.as_uuid())
        .bind(owner.id)
        .bind(serde_json::to_string(&portfolio).unwrap())
        .execute(&f.admin)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO canteiro.portfolio_contract_links(tenant_id,work_id,contract_id)
             VALUES($1,$2,$3)",
        )
        .bind(tenant.as_uuid())
        .bind(work.as_uuid())
        .bind(contract.as_uuid())
        .execute(&f.admin)
        .await
        .unwrap();

        scoped_grant(
            f,
            tenant,
            &owner,
            &owner,
            contract,
            ("manager", &["view", "edit_contract_record"], 0),
        )
        .await;
        scoped_grant(
            f,
            tenant,
            &owner,
            &owner,
            work,
            (
                "technical_responsible",
                &["view", "manage_technical_obligations"],
                0,
            ),
        )
        .await;
        scoped_grant(f, tenant, &owner, &approver, work, ("viewer", &["view"], 0)).await;
        let grant = scoped_grant(
            f,
            tenant,
            &owner,
            &approver,
            contract,
            ("approver", &["view", "authorize_contract_start"], limit),
        )
        .await;

        sqlx::query(
            "INSERT INTO canteiro.access_policies(
                tenant_id,scope_id,action,threshold,approvals_above_threshold,segregate_proposer
             ) VALUES($1,$2,'approve_change',500,1,true)",
        )
        .bind(tenant.as_uuid())
        .bind(contract.as_uuid())
        .execute(&f.admin)
        .await
        .unwrap();

        let schedule_today: time::Date =
            sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE")
                .fetch_one(&f.admin)
                .await
                .unwrap();
        let signed =
            CivilDate::from_naive_date(schedule_today - time::SignedDuration::days(15)).unwrap();
        let valid_from = execution_end(signed, 3).unwrap();
        let issued = execution_end(signed, 12).unwrap();
        let starts = execution_end(signed, 13).unwrap();
        let ends = execution_end(starts, 10).unwrap();
        let valid_to = execution_end(ends, 30).unwrap();
        let actor = ActorId::from_uuid(owner.id).unwrap();
        let instrument = accepted_pdf(
            f,
            tenant,
            &owner,
            contract,
            "Instrumento sintético",
            "contractual",
        )
        .await;
        let order_document = accepted_pdf(
            f,
            tenant,
            &owner,
            contract,
            "Ordem de serviço sintética",
            "contractual",
        )
        .await;
        let foreign_scope_document = accepted_pdf(
            f,
            tenant,
            &owner,
            other_work,
            "Documento de outra obra",
            "contractual",
        )
        .await;
        let client = party(
            f,
            &owner,
            "Contratante fictício",
            PartyRole::Customer,
            None,
            None,
        )
        .await;
        let contractor = party(
            f,
            &owner,
            "Contratada fictícia",
            PartyRole::Supplier,
            None,
            Some(&supplier),
        )
        .await;
        let schedule = BudgetSchedule::linear(starts, 10, PeriodBasis::Fixed30Days, 1).unwrap();
        let revision = BudgetRevision {
            budget_id: budget.to_string(),
            revision: 4,
            status: BudgetState::Approved,
            responsible_id: actor,
            variations: vec![BudgetVariation {
                id: "principal".into(),
                work_id: work,
                scope: "Serviço de ensaio de execução".into(),
            }],
            lines: vec![BudgetLine {
                id: "servico1".into(),
                variation_id: "principal".into(),
                group: "Infraestrutura".into(),
                stage: "Implantação".into(),
                substage: "Preparação".into(),
                code: "INF-001".into(),
                description: "Execução sintética".into(),
                unit: "un".parse().unwrap(),
                quantity: quantity.parse().unwrap(),
                price: price.parse().unwrap(),
                catalog_id: None,
                catalog_edition: None,
                price_adjustment: None,
            }],
            schedule: Some(schedule.clone()),
        };
        let (approval_id, approved_hash) =
            approved_budget_source(f, (tenant, budget), (&owner, &approver), &revision).await;
        let work_values = ContractWork::from_approved_budget(
            ApprovedBudgetSource {
                tenant,
                scope: budget,
                approval_id,
                approved_hash: approved_hash.clone(),
                revision: &revision,
            },
            "principal",
            signed,
            &BTreeMap::from([("servico1".into(), "Preço sintético conferido".into())]),
            vec![],
        )
        .unwrap();
        let mut instrument_state = Contract::create(
            tenant,
            contract,
            1,
            2026,
            actor,
            ContractDraft {
                external_reference: None,
                perspective: ContractPerspective::Expense,
                kind: ContractKind::Construction,
                regime,
                object: "Execução de ensaio de infraestrutura".into(),
                parties: ContractParties {
                    client: scoped(tenant, client),
                    contractor: Some(scoped(tenant, contractor)),
                },
                proposal: None,
                accepted_proposal_on: None,
                dates: ContractDates {
                    signed_on: Some(signed),
                    valid_from,
                    valid_to,
                    execution: PlannedExecution {
                        start_on: starts,
                        duration: TermDuration::Days(10),
                        formal_end_on: ends,
                    },
                },
                conditions: "Condições e prazos do instrumento sintético.".into(),
                documents: vec![ContractDocument {
                    document: scoped(tenant, instrument),
                    version: EntityVersion::INITIAL,
                    kind: ContractDocumentKind::Instrument,
                }],
                policies: ContractPolicies {
                    calendar: CalendarPolicy::FixedDays,
                    calculation: CalculationPolicy::default(),
                    authority: scoped(tenant, contract),
                    adjustment: adjustment(starts),
                    retention: RetentionPolicy::None,
                    signature: SignaturePolicy::Physical,
                },
                work_allocations: vec![WorkAllocation {
                    work: scoped(tenant, work),
                    declared_percent: "100".parse().unwrap(),
                }],
                declared_value: total.parse().unwrap(),
            },
        )
        .unwrap();
        let draft_data = serde_json::json!({"contract":instrument_state, "quote":null}).to_string();
        let mut tx = AuthStore::new(f.database.clone()).begin().await.unwrap();
        tx.org_set_actor(owner.id).await.unwrap();
        tx.org_set_tenant(tenant.as_uuid()).await.unwrap();
        assert!(
            tx.commercial_require_contract_manager(tenant.as_uuid(), contract.as_uuid())
                .await
                .unwrap()
        );
        let saved = tx
            .commercial_write(&CommercialWrite {
                tenant: tenant.as_uuid(),
                kind: CommercialKind::Contract,
                scope: contract.as_uuid(),
                id: contract.as_uuid(),
                expected: None,
                contract_number: Some((2026, 1)),
                actor: owner.id,
                operation_key: Uuid::new_v4(),
                fingerprint: &[57; 32],
                reason: "Preparar instrumento sintético",
                action: "create_contract",
                payload: &draft_data,
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.version, 1);
        instrument_state.attach_work(actor, work_values).unwrap();
        let binding = serde_json::json!({"contract":instrument_state, "quote":null}).to_string();
        let bound = tx
            .commercial_write(&CommercialWrite {
                tenant: tenant.as_uuid(),
                kind: CommercialKind::Contract,
                scope: contract.as_uuid(),
                id: contract.as_uuid(),
                expected: Some(saved.version),
                contract_number: Some((2026, 1)),
                actor: owner.id,
                operation_key: Uuid::new_v4(),
                fingerprint: &[60; 32],
                reason: "Vincular orçamento sintético aprovado",
                action: "bind_budget",
                payload: &binding,
            })
            .await
            .unwrap()
            .unwrap();
        assert!(
            tx.contract_budget_bind(&ContractBudgetBinding {
                tenant: tenant.as_uuid(),
                contract_scope: contract.as_uuid(),
                contract_id: contract.as_uuid(),
                contract_version: bound.version,
                work: work.as_uuid(),
                budget_scope: budget.as_uuid(),
                budget_version: i64::from(revision.revision),
                variation: "principal",
                approval_id: approval_id.as_uuid(),
                approved_hash: &approved_hash,
            })
            .await
            .unwrap()
        );
        let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&f.admin)
            .await
            .unwrap();
        instrument_state
            .formalize(actor, UtcInstant::from_datetime(now).unwrap())
            .unwrap();
        let formal = serde_json::json!({
            "contract":instrument_state, "quote":null, "formalization_policy":{
                "version":1, "rule":{"threshold":"500","approvals_above_threshold":1,"segregate_proposer":true}
            }
        }).to_string();
        let saved = tx
            .commercial_write(&CommercialWrite {
                tenant: tenant.as_uuid(),
                kind: CommercialKind::Contract,
                scope: contract.as_uuid(),
                id: contract.as_uuid(),
                expected: Some(bound.version),
                contract_number: Some((2026, 1)),
                actor: owner.id,
                operation_key: Uuid::new_v4(),
                fingerprint: &[58; 32],
                reason: "Formalizar instrumento sintético",
                action: "formalize",
                payload: &formal,
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.version, FORMAL_CONTRACT_VERSION);
        tx.commit().await.unwrap();

        if with_baseline {
            // O teste da OS começa de um cronograma zero aprovado por pessoa distinta.
            let schedule = PlanningSchedule::original(
                &contract_groups(&instrument_state).unwrap(),
                &BTreeMap::from([(work, schedule)]),
            )
            .unwrap();
            sqlx::query(
                "INSERT INTO canteiro.contract_execution_schedules(
                tenant_id,contract_id,version,contract_version,starts_on,ends_on,
                effective_on,actor_id,reason,payload
             ) VALUES($1,$2,0,$7,$3,$4,$3,$5,'Cronograma original sintético',$6::JSONB)",
            )
            .bind(tenant.as_uuid())
            .bind(contract.as_uuid())
            .bind(starts.as_naive_date())
            .bind(ends.as_naive_date())
            .bind(owner.id)
            .bind(serde_json::to_string(&schedule).unwrap())
            .bind(FORMAL_CONTRACT_VERSION)
            .execute(&f.admin)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO canteiro.contract_execution_schedule_approvals(
                tenant_id,contract_id,version,actor_id,reason
             ) VALUES($1,$2,0,$3,'Aprovação independente de ensaio')",
            )
            .bind(tenant.as_uuid())
            .bind(contract.as_uuid())
            .bind(approver.id)
            .execute(&f.admin)
            .await
            .unwrap();
        }
        Self {
            tenant,
            owner,
            approver,
            supplier,
            context,
            grant,
            work,
            contract,
            foreign_scope_document,
            instrument_document: instrument,
            order_document,
            signed,
            issued,
            starts,
            ends,
            valid_to,
        }
    }

    fn input(&self) -> StartInput {
        StartInput {
            context: self.context.clone(),
            contract_id: self.contract,
            contract_version: FORMAL_CONTRACT_VERSION,
            schedule_version: 0,
            operation_key: Uuid::new_v4().to_string(),
            number: "OS-001".into(),
            issued_on: self.issued,
            starts_on: self.starts,
            document: StartDocumentRef {
                id: self.order_document,
                version: 1,
            },
            reason: "Conferência e autorização de início da obra sintética".into(),
            license_explanations: vec![],
        }
    }

    fn art(&self, person: EntityId, expired: bool) -> ObligationSpec {
        ObligationSpec {
            kind: ObligationKind::Art,
            activity: TechnicalActivity::Execution,
            discipline: "Infraestrutura".into(),
            description: "Responsabilidade de execução da infraestrutura".into(),
            professional_id: Some(person),
            number: if expired {
                "2620191234567"
            } else {
                "2620201234567"
            }
            .into(),
            issuer: "CREA-SC".into(),
            valid_from: self.signed,
            valid_until: Some(if expired { self.issued } else { self.valid_to }),
            activity_on: if expired { self.issued } else { self.starts },
            registered_on: Some(self.signed),
            rrt_timing: None,
            document_id: None,
            document_version: None,
            exception: None,
            replaces_id: None,
        }
    }

    async fn stored_counts(&self, f: &Fixture) -> (i64, i64, i64) {
        sqlx::query_as(
            "SELECT
                (SELECT count(*) FROM canteiro.contract_start_orders WHERE tenant_id=$1 AND contract_id=$2),
                (SELECT count(*) FROM canteiro.contract_start_order_works WHERE tenant_id=$1 AND contract_id=$2),
                (SELECT count(*) FROM canteiro.user_notices WHERE tenant_id=$1 AND kind='contract_start' AND target_id=$2)
            ",
        )
        .bind(self.tenant.as_uuid())
        .bind(self.contract.as_uuid())
        .fetch_one(&f.admin)
        .await
        .unwrap()
    }
}

/// Grafo compartilhado pelos testes das etapas. O fornecedor não recebe acesso à obra.
pub(super) struct StartedFixture {
    pub(super) tenant: Uuid,
    pub(super) work: EntityId,
    pub(super) contract: EntityId,
    pub(super) day: CivilDate,
    pub(super) owner: Person,
    pub(super) approver: Person,
    pub(super) supplier: Person,
}

impl From<StartGraph> for StartedFixture {
    fn from(graph: StartGraph) -> Self {
        Self {
            tenant: graph.tenant.as_uuid(),
            work: graph.work,
            contract: graph.contract,
            day: graph.starts,
            owner: graph.owner,
            approver: graph.approver,
            supplier: graph.supplier,
        }
    }
}

/// Este grafo tem contrato formalizado e orçamento aprovado, sem cronograma
/// contratual. A issue #26 cria e aprova o cronograma pelo serviço real.
pub(super) async fn seed_planned(f: &Fixture) -> StartedFixture {
    StartGraph::seed_instrument(f, ContractRegime::UnitPrice, false)
        .await
        .into()
}

/// Variante global com a mesma origem econômica e sem decomposição pré-criada.
pub(super) async fn seed_global_planned(f: &Fixture) -> StartedFixture {
    StartGraph::seed_instrument(f, ContractRegime::GlobalPrice, false)
        .await
        .into()
}

/// Empreitada por preço global iniciada: decomposição 1 e cronograma zero
/// aprovados pelo serviço real, por pessoas distintas, antes da OS.
pub(super) async fn seed_global_started(f: &Fixture) -> StartedFixture {
    use canteiro_contracts::execution_planning::{PlanningChange, PlanningCommand};
    use canteiro_domain::execution_planning::{StageInput, StageItemInput};
    let graph = StartGraph::seed_instrument(f, ContractRegime::GlobalPrice, false).await;
    let owner = &graph.owner.token;
    let view = f
        .service
        .execution_planning_view(owner, None, Some(graph.contract), None)
        .await
        .unwrap();
    let detail = view.detail.unwrap();
    let group = &detail.groups[0];
    let base = PlanningCommand {
        context: view.context.unwrap(),
        contract_id: graph.contract,
        expected_contract_version: detail.contract_version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Planejar o escopo contratado".into(),
        change: PlanningChange::SaveGlobalPlan {
            expected_plan_version: None,
            stages: vec![StageInput {
                group: group.key.clone(),
                name: "Fundação".into(),
                acceptance: "Medição de campo".into(),
                items: group
                    .services
                    .iter()
                    .map(|s| StageItemInput {
                        service_id: s.id.clone(),
                        internal_percent: None,
                    })
                    .collect(),
            }],
        },
    };
    f.service
        .execution_planning_execute(owner, base.clone())
        .await
        .unwrap();
    f.service
        .execution_planning_execute(
            owner,
            PlanningCommand {
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::CreateOriginalSchedule,
                ..base.clone()
            },
        )
        .await
        .unwrap();
    scoped_grant(
        f,
        graph.tenant,
        &graph.owner,
        &graph.approver,
        graph.contract,
        ("approver", &["view", "approve_change"], 0),
    )
    .await;
    let approver = &graph.approver.token;
    let context = f
        .service
        .execution_planning_view(approver, None, Some(graph.contract), Some(0))
        .await
        .unwrap()
        .context
        .unwrap();
    f.service
        .execution_planning_execute(
            approver,
            PlanningCommand {
                context,
                operation_key: Uuid::new_v4().to_string(),
                change: PlanningChange::ApproveSchedule {
                    schedule_version: 0,
                },
                ..base
            },
        )
        .await
        .unwrap();
    start_seeded(f, graph).await
}

pub(super) async fn seed_started(f: &Fixture) -> StartedFixture {
    seed_started_with_adjustment(f, |_| AdjustmentPolicy::None).await
}

pub(super) async fn seed_started_with_adjustment(
    f: &Fixture,
    adjustment: impl FnOnce(CivilDate) -> AdjustmentPolicy,
) -> StartedFixture {
    let graph =
        StartGraph::seed_instrument_with_adjustment(f, ContractRegime::UnitPrice, true, adjustment)
            .await;
    start_seeded(f, graph).await
}

pub(super) async fn seed_started_for_progress(
    f: &Fixture,
    adjustment: impl FnOnce(CivilDate) -> AdjustmentPolicy,
) -> StartedFixture {
    let graph = StartGraph::seed_instrument_priced(
        f,
        ContractRegime::UnitPrice,
        true,
        adjustment,
        ("100", "10", "1000", 2000),
    )
    .await;
    start_seeded(f, graph).await
}

async fn start_seeded(f: &Fixture, graph: StartGraph) -> StartedFixture {
    let professional = party(
        f,
        &graph.owner,
        "Responsável técnico de ensaio",
        PartyRole::Professional,
        Some((graph.signed, graph.valid_to)),
        None,
    )
    .await;
    let pdf = accepted_pdf(
        f,
        graph.tenant,
        &graph.owner,
        graph.work,
        "ART de execução sintética",
        "technical",
    )
    .await;
    technical_evidence(
        f,
        &graph.owner,
        graph.work,
        graph.art(professional, false),
        pdf,
    )
    .await;
    let mut input = graph.input();
    input.license_explanations.push(StartLicenseExplanation {
        work_id: graph.work,
        reason: "Manutenção interna sintética, sem intervenção que exija licença adicional.".into(),
    });
    let preview = f
        .service
        .contract_start_preview(&graph.approver.token, &input)
        .await
        .unwrap();
    let issued = f
        .service
        .contract_start_confirm(
            &graph.approver.token,
            StartConfirm {
                input,
                confirmation: preview.confirmation,
            },
        )
        .await
        .unwrap();
    assert!(!issued.repeated);
    graph.into()
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, migrações e papel de execução distinto"]
async fn contract_start_checks_evidence_and_authority_and_confirms_at_most_once() {
    let f = Fixture::new(8).await;
    let graph = StartGraph::seed(&f).await;
    let input = graph.input();
    let actor = &graph.approver;
    let before = f
        .service
        .contract_start_workspace(&actor.token, Some(graph.contract))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(before.status, ExecutionState::NotStarted);
    assert_eq!(before.schedule.unwrap().version, 0);
    assert!(before.order.is_none());

    let license = accepted_pdf(
        &f,
        graph.tenant,
        &graph.owner,
        graph.work,
        "Licença sintética de execução",
        "technical",
    )
    .await;
    technical_evidence(
        &f,
        &graph.owner,
        graph.work,
        ObligationSpec {
            kind: ObligationKind::License,
            activity: TechnicalActivity::Execution,
            discipline: "Infraestrutura".into(),
            description: "Licença de execução da infraestrutura".into(),
            professional_id: None,
            number: "LIC-1234".into(),
            issuer: "Órgão licenciador".into(),
            valid_from: graph.signed,
            valid_until: Some(graph.valid_to),
            activity_on: graph.starts,
            registered_on: Some(graph.signed),
            rrt_timing: None,
            document_id: None,
            document_version: None,
            exception: None,
            replaces_id: None,
        },
        license,
    )
    .await;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &input)
            .await
            .is_err(),
        "instrumento formalizado, cronograma e licença não substituem o responsável"
    );

    let old = party(
        &f,
        &graph.owner,
        "Responsável de cadastro vencido",
        PartyRole::Professional,
        Some((graph.signed, graph.issued)),
        None,
    )
    .await;
    let old_art_doc = accepted_pdf(
        &f,
        graph.tenant,
        &graph.owner,
        graph.work,
        "ART anterior sintética",
        "technical",
    )
    .await;
    let old_art = technical_evidence(
        &f,
        &graph.owner,
        graph.work,
        graph.art(old, true),
        old_art_doc,
    )
    .await;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &input)
            .await
            .is_err(),
        "ART cujo prazo e profissional não cobrem o início não autorizam a obra"
    );

    let current = party(
        &f,
        &graph.owner,
        "Responsável vigente",
        PartyRole::Professional,
        Some((graph.signed, graph.valid_to)),
        None,
    )
    .await;
    let new_art_doc = accepted_pdf(
        &f,
        graph.tenant,
        &graph.owner,
        graph.work,
        "ART vigente sintética",
        "technical",
    )
    .await;
    let mut current_art = graph.art(current, false);
    current_art.replaces_id = Some(old_art);
    technical_evidence(&f, &graph.owner, graph.work, current_art, new_art_doc).await;

    let mut no_document = input.clone();
    no_document.document.id = entity();
    assert!(
        f.service
            .contract_start_preview(&actor.token, &no_document)
            .await
            .is_err()
    );
    let mut wrong_scope = input.clone();
    wrong_scope.document.id = graph.foreign_scope_document;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &wrong_scope)
            .await
            .is_err()
    );
    let mut instrument_as_order = input.clone();
    instrument_as_order.document.id = graph.instrument_document;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &instrument_as_order)
            .await
            .is_err(),
        "o PDF do contrato não substitui a ordem formal de início",
    );
    let mut premature = input.clone();
    premature.issued_on = graph.signed;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &premature)
            .await
            .is_err(),
        "assinatura anterior ao início da vigência não libera a emissão antecipada",
    );
    let mut outside_validity = input.clone();
    outside_validity.starts_on = graph.valid_to;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &outside_validity)
            .await
            .is_err(),
        "a ordem não pode estender a execução para fora da vigência",
    );
    let mut stale = input.clone();
    stale.contract_version -= 1;
    assert!(
        f.service
            .contract_start_preview(&actor.token, &stale)
            .await
            .is_err()
    );
    let mut owner_request = input.clone();
    owner_request.context = selection(f.current_scope(&graph.owner).await);
    assert!(
        f.service
            .contract_start_preview(&graph.owner.token, &owner_request)
            .await
            .is_err(),
        "gestor que não tem a autorização de início não pode assinar a ordem"
    );

    let limited = f.person("os-alcada-insuficiente", true).await;
    f.add(&graph.owner, &limited, OrganizationRole::Member)
        .await;
    let limited_context = selection(f.select(&limited, &graph.context.organization_id).await);
    scoped_grant(
        &f,
        graph.tenant,
        &graph.owner,
        &limited,
        graph.contract,
        ("approver", &["view", "authorize_contract_start"], 100),
    )
    .await;
    scoped_grant(
        &f,
        graph.tenant,
        &graph.owner,
        &limited,
        graph.work,
        ("viewer", &["view"], 0),
    )
    .await;
    let mut outside_ceiling = input.clone();
    outside_ceiling.context = limited_context;
    let insufficient = f
        .service
        .contract_start_preview(&limited.token, &outside_ceiling)
        .await;
    assert_eq!(insufficient.unwrap_err().code(), "record_unavailable");

    let other_company = f.person("os-outra-empresa", true).await;
    let (tenant, _) = f.create(&other_company, "Outra empresa de ensaio").await;
    let different_context = selection(f.select(&other_company, &tenant).await);
    let mut from_other_tenant = input.clone();
    from_other_tenant.context = different_context;
    assert!(
        f.service
            .contract_start_preview(&other_company.token, &from_other_tenant)
            .await
            .is_err(),
        "a identidade do contrato em outra empresa não autoriza a leitura ou a ordem",
    );

    let preview = f
        .service
        .contract_start_preview(&actor.token, &input)
        .await
        .unwrap();
    assert_eq!(preview.order.window.starts_on, graph.starts);
    assert_eq!(preview.order.window.ends_on, graph.ends);
    assert_eq!(preview.order.value.to_string(), "123.45");
    assert_eq!(preview.order.works.len(), 1);
    assert_eq!(
        preview.order.works[0].responsibilities[0]
            .professional
            .as_ref()
            .unwrap()
            .id,
        current,
    );
    assert_eq!(graph.stored_counts(&f).await, (0, 0, 0));

    let reviewed = StartConfirm {
        input: input.clone(),
        confirmation: preview.confirmation,
    };
    // A revisão válida na prévia não dispensa a revalidação de responsabilidade
    // pelo servidor na hora da confirmação.
    let set_professional_active = |active| {
        sqlx::query(
            "UPDATE canteiro.parties SET active=$3, version=version+1,
               data=jsonb_set(data::JSONB,'{active}',to_jsonb($3::BOOLEAN))::TEXT
             WHERE tenant_id=$1 AND id=$2",
        )
        .bind(graph.tenant.as_uuid())
        .bind(current.as_uuid())
        .bind(active)
        .execute(&f.admin)
    };
    set_professional_active(false).await.unwrap();
    let outdated_evidence = f
        .service
        .contract_start_confirm(&actor.token, reviewed.clone())
        .await;
    assert_eq!(outdated_evidence.unwrap_err().code(), "invalid_input");
    assert_eq!(graph.stored_counts(&f).await, (0, 0, 0));
    set_professional_active(true).await.unwrap();

    let (one, two) = tokio::join!(
        f.service
            .contract_start_confirm(&actor.token, reviewed.clone()),
        f.service
            .contract_start_confirm(&actor.token, reviewed.clone()),
    );
    let (one, two) = (one.unwrap(), two.unwrap());
    assert_ne!(
        one.repeated, two.repeated,
        "uma confirmação e um recibo repetido"
    );
    assert_eq!(one.order.window, two.order.window);
    assert_eq!(one.order.document.reference.id, graph.order_document);
    assert_eq!(one.order.number, two.order.number);

    let (orders, works, notices) = graph.stored_counts(&f).await;
    assert_eq!((orders, works, notices), (1, 1, 3));
    let mut inbox = AuthStore::new(f.database.clone()).begin().await.unwrap();
    let tenant = graph.tenant.as_uuid();
    let scope = [graph.contract.as_uuid()];
    inbox.org_set_actor(actor.id).await.unwrap();
    inbox.org_set_tenant(tenant).await.unwrap();
    let issuer_notices = inbox
        .user_notice_list(tenant, actor.id, &scope)
        .await
        .unwrap();
    assert_eq!(
        issuer_notices
            .iter()
            .filter(|notice| notice.kind == "contract_start")
            .count(),
        1
    );
    assert!(
        inbox
            .user_notice_list(tenant, graph.owner.id, &scope)
            .await
            .unwrap()
            .is_empty(),
        "publicar para o gestor não concede acesso à caixa do gestor"
    );
    inbox.commit().await.unwrap();
    let now_running = f
        .service
        .contract_start_workspace(&actor.token, Some(graph.contract))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(now_running.status, ExecutionState::InProgress);
    assert_eq!(
        now_running.contract_version, FORMAL_CONTRACT_VERSION,
        "OS não é alteração de instrumento"
    );
    assert_eq!(
        now_running.valid_to, graph.valid_to,
        "OS não estende vigência"
    );
    assert_eq!(now_running.schedule.unwrap().version, 0);

    let mut changed = reviewed.clone();
    changed.input.reason = "Conteúdo diferente na mesma tentativa".into();
    assert!(
        f.service
            .contract_start_confirm(&actor.token, changed)
            .await
            .is_err()
    );
    assert_eq!(graph.stored_counts(&f).await, (1, 1, notices));

    sqlx::query(
        "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(),version=version+1
         WHERE tenant_id=$1 AND id=$2",
    )
    .bind(graph.tenant.as_uuid())
    .bind(graph.grant)
    .execute(&f.admin)
    .await
    .unwrap();
    assert!(
        f.service
            .contract_start_confirm(&actor.token, reviewed)
            .await
            .is_err(),
        "reenvio depois da revogação não devolve o recibo como se ainda tivesse alçada"
    );
    assert_eq!(graph.stored_counts(&f).await, (1, 1, notices));
    f.close().await;
}
