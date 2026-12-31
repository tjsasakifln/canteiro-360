use super::{
    Fixture, Person,
    contract_start_tests::{StartedFixture, accepted_pdf, scoped_grant, seed_started_for_progress},
    measurement_review_tests::{inspection, review_photo},
};
use crate::auth::AuthErrorKind;
use canteiro_contracts::{
    access::{AccessAction, AccessCommand},
    measurement_finalization::*,
    measurement_records::{MeasurementChange, MeasurementCommand, MeasurementScope},
    measurement_review::{ReviewChange, ReviewCommand, ReviewTarget},
    measurement_workbench::{AmountEdit, WorkbenchCommand, WorkbenchConfirmation},
    organizations::OrganizationRole,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId,
    calendar::execution_end,
    contracts::AdjustmentPolicy,
    measurement_calculation::{AccumulatedInput, MeasurementTerms},
    measurement_finalization::{FinancialDecision, ReleaseStatus},
    measurement_records::{
        Competence, ExecutionRhythm, HeaderInput, MeasurementKind, MeasurementPurpose,
        ScheduleStatus,
    },
    measurement_review::{CommissionAssignment, CommissionRole, Decision, EvidenceDocument},
    obligations::TechnicalActivity,
};
use uuid::Uuid;

fn id() -> EntityId {
    EntityId::from_uuid(Uuid::new_v4()).unwrap()
}
fn key() -> String {
    Uuid::new_v4().to_string()
}

async fn context(f: &Fixture, p: &Person) -> ReliabilityScope {
    let scope = f.current_scope(p).await;
    ReliabilityScope {
        organization_id: scope.organization_id,
        context_version: scope.context_version,
    }
}

pub(super) struct FinalFixture {
    pub(super) graph: StartedFixture,
    pub(super) owner_context: ReliabilityScope,
    pub(super) reviewer_context: ReliabilityScope,
    pub(super) fiscal: EntityId,
    pub(super) appointment: EntityId,
    pub(super) approvals: [(Person, ReliabilityScope, EntityId); 2],
}

pub(super) async fn seed_final_fixture(f: &Fixture) -> FinalFixture {
    seed_final_fixture_with_adjustment(f, |_| AdjustmentPolicy::None).await
}

pub(super) async fn seed_final_fixture_with_adjustment(
    f: &Fixture,
    adjustment: impl FnOnce(CivilDate) -> AdjustmentPolicy,
) -> FinalFixture {
    let graph = seed_started_for_progress(f, adjustment).await;
    let tenant = TenantId::from_uuid(graph.tenant).unwrap();
    scoped_grant(
        f,
        tenant,
        &graph.owner,
        &graph.owner,
        graph.work,
        (
            "technical_responsible",
            &[
                "view",
                "record_execution",
                "review_measurement",
                "technical_accept",
            ],
            0,
        ),
    )
    .await;
    scoped_grant(
        f,
        tenant,
        &graph.owner,
        &graph.approver,
        graph.work,
        (
            "technical_responsible",
            &["view", "review_measurement", "technical_accept"],
            0,
        ),
    )
    .await;
    let owner_context = context(f, &graph.owner).await;
    let reviewer_context = context(f, &graph.approver).await;
    let to = execution_end(graph.day, 8).unwrap();
    let fiscal = inspection(f, &graph, tenant, (graph.day, to), &owner_context).await;
    let appointment = accepted_pdf(
        f,
        tenant,
        &graph.owner,
        graph.work,
        "Designação de fiscalização de ensaio",
        "technical",
    )
    .await;
    let mut approvals = Vec::new();
    for label in ["med-fin-a", "med-fin-b"] {
        let decider = f.person(label, true).await;
        f.add(&graph.owner, &decider, OrganizationRole::Member)
            .await;
        f.select(&decider, &graph.tenant.to_string()).await;
        scoped_grant(
            f,
            tenant,
            &graph.owner,
            &decider,
            graph.contract,
            ("viewer", &["view"], 0),
        )
        .await;
        let grant = scoped_grant(
            f,
            tenant,
            &graph.owner,
            &decider,
            graph.work,
            ("approver", &["view", "approve_measurement"], 1000),
        )
        .await;
        let id = EntityId::from_uuid(grant).unwrap();
        let selected = context(f, &decider).await;
        approvals.push((decider, selected, id));
    }
    f.service
        .access_execute(
            &graph.owner.token,
            AccessCommand::SetPolicy {
                context: f.current_scope(&graph.owner).await,
                scope_id: graph.work.to_string(),
                action: AccessAction::ApproveMeasurement,
                threshold: "100".parse().unwrap(),
                approvals_above_threshold: 2,
                segregate_proposer: true,
                expected_version: None,
            },
        )
        .await
        .unwrap();
    FinalFixture {
        graph,
        owner_context,
        reviewer_context,
        fiscal,
        appointment,
        approvals: approvals.try_into().ok().unwrap(),
    }
}

impl FinalFixture {
    fn request(&self, target: ReviewTarget, revision: EntityVersion) -> FinalizationPreviewRequest {
        FinalizationPreviewRequest {
            context: self.owner_context.clone(),
            target,
            expected_version: revision,
            reason: "Memória recontada e conferida nas datas de ensaio.".into(),
        }
    }

    fn query(&self, target: ReviewTarget) -> FinalizationQuery {
        FinalizationQuery {
            work: Some(target.work),
            contract: Some(target.contract),
            measurement: Some(target.measurement),
            version: None,
        }
    }

    async fn calculate(
        &self,
        f: &Fixture,
        target: ReviewTarget,
        version: i64,
        quantity: &str,
    ) -> EntityVersion {
        let scope = MeasurementScope {
            work_id: target.work,
            contract_id: target.contract,
        };
        let basis = f
            .service
            .measurement_workbench(&self.graph.owner.token, scope, target.measurement)
            .await
            .unwrap();
        let line = &basis.basis.lines[0];
        let MeasurementTerms::Unit { unit, .. } = line.terms else {
            panic!("base unitária de ensaio")
        };
        let command = WorkbenchCommand {
            context: self.owner_context.clone(),
            scope,
            measurement: target.measurement,
            expected_version: version,
            operation_key: key(),
            reason: "Guardar apuração por acumulados do ensaio.".into(),
            edits: vec![AmountEdit {
                id: line.id.clone(),
                accumulated: Some(AccumulatedInput::Quantity {
                    value: quantity.parse().unwrap(),
                    unit,
                }),
            }],
            group: None,
        };
        let preview = f
            .service
            .measurement_workbench_preview(&self.graph.owner.token, &command)
            .await
            .unwrap();
        let saved = f
            .service
            .measurement_workbench_confirm(
                &self.graph.owner.token,
                WorkbenchConfirmation {
                    command,
                    confirmation: preview.confirmation,
                },
            )
            .await
            .unwrap();
        EntityVersion::new(saved.version).unwrap()
    }

    pub(super) async fn verify(
        &self,
        f: &Fixture,
        target: ReviewTarget,
        measurement_version: EntityVersion,
        day: CivilDate,
        photo_from: Option<canteiro_domain::measurement_review::ReviewPhotoRef>,
    ) -> canteiro_domain::measurement_review::ReviewPhotoRef {
        let g = &self.graph;
        let available = f
            .service
            .measurement_review_context(
                &g.owner.token,
                None,
                Some(target),
                Some(measurement_version),
            )
            .await
            .unwrap()
            .detail
            .unwrap();
        let group = available.items[0].group.clone();
        let photo = match photo_from {
            Some(photo) => photo,
            None => review_photo(f, g, &self.owner_context, group, (day, day)).await,
        };
        let version = available.commission.as_ref().map(|c| c.version);
        let commission = if version.is_some() {
            version
        } else {
            let contractor = available
                .responsibilities
                .iter()
                .find(|r| r.activity == TechnicalActivity::Execution)
                .unwrap()
                .id;
            let command = ReviewCommand {
                context: self.owner_context.clone(),
                target,
                measurement_version,
                expected_commission: None,
                expected_review: None,
                operation_key: key(),
                change: ReviewChange::SetCommission {
                    include_consultant: false,
                    reason: "Designar a comissão do ensaio.".into(),
                    members: [
                        (
                            CommissionRole::Oversight,
                            Some(ActorId::from_uuid(g.approver.id).unwrap()),
                            self.fiscal,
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
                            id: self.appointment,
                            version: EntityVersion::INITIAL,
                        },
                        starts_on: g.day,
                        ends_on: execution_end(g.day, 7).unwrap(),
                        function: role.label().into(),
                    })
                    .collect(),
                },
            };
            Some(
                f.service
                    .measurement_review_execute(&g.owner.token, command)
                    .await
                    .unwrap()
                    .recorded_version,
            )
        };
        let mut review = None;
        let mut changes = vec![ReviewChange::AttachPhoto {
            photo: photo.clone(),
        }];
        changes.extend(available.items.iter().map(|item| ReviewChange::Evaluate {
            item: item.id.clone(),
            decision: Decision::Approved,
            note: "Execução conferida na obra.".into(),
        }));
        changes.push(ReviewChange::Validate {
            note: "Conferência concluída com foto e responsabilidade vigentes.".into(),
        });
        for change in changes {
            review = Some(
                f.service
                    .measurement_review_execute(
                        &g.approver.token,
                        ReviewCommand {
                            context: self.reviewer_context.clone(),
                            target,
                            measurement_version,
                            expected_commission: commission,
                            expected_review: review,
                            operation_key: key(),
                            change,
                        },
                    )
                    .await
                    .unwrap()
                    .recorded_version,
            );
        }
        photo
    }

    pub(super) async fn ready(
        &self,
        f: &Fixture,
        day: CivilDate,
        purpose: MeasurementPurpose,
        quantity: &str,
    ) -> (ReviewTarget, EntityVersion) {
        let (target, version, _) = self.ready_with_photo(f, day, purpose, quantity).await;
        (target, version)
    }

    async fn ready_with_photo(
        &self,
        f: &Fixture,
        day: CivilDate,
        purpose: MeasurementPurpose,
        quantity: &str,
    ) -> (
        ReviewTarget,
        EntityVersion,
        canteiro_domain::measurement_review::ReviewPhotoRef,
    ) {
        let (target, registered) = self.open(f, day, purpose).await;
        let version = self.calculate(f, target, registered, quantity).await;
        let photo = self.verify(f, target, version, day, None).await;
        (target, version, photo)
    }

    /// Somente a capa financeira, sem quantidade apurada.
    pub(super) async fn try_open(
        &self,
        f: &Fixture,
        day: CivilDate,
        purpose: MeasurementPurpose,
    ) -> Result<(ReviewTarget, i64), crate::auth::AuthError> {
        let g = &self.graph;
        let target = ReviewTarget {
            work: g.work,
            contract: g.contract,
            measurement: id(),
        };
        let registered = f
            .service
            .measurement_execute(
                &g.owner.token,
                MeasurementCommand {
                    context: self.owner_context.clone(),
                    scope: MeasurementScope {
                        work_id: g.work,
                        contract_id: g.contract,
                    },
                    measurement_id: target.measurement,
                    expected_version: 0,
                    operation_key: key(),
                    reason: "Capa financeira de ensaio no período registrado.".into(),
                    change: MeasurementChange::Create {
                        header: HeaderInput {
                            starts_on: day,
                            ends_on: day,
                            competence: Competence::for_day(day),
                            kind: MeasurementKind::Financial,
                            purpose,
                            rhythm: Some(ExecutionRhythm::Regular),
                            schedule_status: Some(ScheduleStatus::OnSchedule),
                            physical_percent: None,
                            explanation: String::new(),
                            evidence: vec![],
                        },
                    },
                },
            )
            .await?;
        Ok((target, registered.version))
    }

    pub(super) async fn open(
        &self,
        f: &Fixture,
        day: CivilDate,
        purpose: MeasurementPurpose,
    ) -> (ReviewTarget, i64) {
        self.try_open(f, day, purpose).await.unwrap()
    }

    pub(super) async fn confirmation(
        &self,
        f: &Fixture,
        target: ReviewTarget,
        version: EntityVersion,
    ) -> FinalizationCommand {
        let request = self.request(target, version);
        let preview = f
            .service
            .measurement_final_preview(&self.graph.owner.token, request.clone())
            .await
            .unwrap();
        FinalizationCommand {
            context: request.context,
            target,
            expected_version: version,
            operation_key: key(),
            reason: request.reason,
            change: FinalizationChange::Consolidate {
                confirmation: preview.confirmation,
            },
        }
    }

    pub(super) async fn consolidate(
        &self,
        f: &Fixture,
        target: ReviewTarget,
        version: EntityVersion,
    ) -> FinalizationReceipt {
        let command = self.confirmation(f, target, version).await;
        f.service
            .measurement_final_execute(&self.graph.owner.token, command)
            .await
            .unwrap()
    }

    fn approval(
        &self,
        target: ReviewTarget,
        receipt: &FinalizationReceipt,
        index: usize,
    ) -> FinalizationCommand {
        let (_, context, grant) = &self.approvals[index];
        FinalizationCommand {
            context: context.clone(),
            target,
            expected_version: receipt.version,
            operation_key: key(),
            reason: "Deliberar pelo valor exato da versão conferida.".into(),
            change: FinalizationChange::Decide {
                finalization: receipt.finalization,
                grant: *grant,
                grant_version: 1,
                approve: true,
            },
        }
    }

    pub(super) async fn approve(
        &self,
        f: &Fixture,
        target: ReviewTarget,
        receipt: &FinalizationReceipt,
    ) -> FinalizationReceipt {
        let first = f
            .service
            .measurement_final_execute(
                &self.approvals[0].0.token,
                self.approval(target, receipt, 0),
            )
            .await
            .unwrap();
        assert_eq!(first.decision, FinancialDecision::Pending);
        let second = f
            .service
            .measurement_final_execute(
                &self.approvals[1].0.token,
                self.approval(target, receipt, 1),
            )
            .await
            .unwrap();
        assert_eq!(second.decision, FinancialDecision::Approved);
        second
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn measurement_finalization_serial_accumulated_and_distinct_releases() {
    let f = Fixture::new(12).await;
    let instance = seed_final_fixture(&f).await;
    let graph = &instance.graph;
    let owner = &graph.owner.token;
    let (a, a_revision, saved) = instance
        .ready_with_photo(&f, graph.day, MeasurementPurpose::Partial, "20")
        .await;
    let stale = instance.confirmation(&f, a, a_revision).await;
    let edited = instance.calculate(&f, a, a_revision.get(), "20").await;
    assert_eq!(
        f.service
            .measurement_final_execute(owner, stale)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict,
    );
    let no_review = f
        .service
        .measurement_final_page(owner, instance.query(a))
        .await
        .unwrap()
        .detail
        .unwrap();
    assert!(!no_review.may_preview);
    instance.verify(&f, a, edited, graph.day, Some(saved)).await;
    let cmd = instance.confirmation(&f, a, edited).await;
    let (once, again) = tokio::join!(
        f.service.measurement_final_execute(owner, cmd.clone()),
        f.service.measurement_final_execute(owner, cmd),
    );
    let first = once.unwrap();
    let other = again.unwrap();
    assert_eq!(first.finalization, other.finalization);
    assert_ne!(first.repeated, other.repeated);
    assert_eq!(first.release, ReleaseStatus::NotReleased);
    let before = f
        .service
        .measurement_final_page(owner, instance.query(a))
        .await
        .unwrap()
        .detail
        .unwrap();
    let snapshot = before.consolidated.unwrap();
    assert_eq!(snapshot.totals.period, "200".parse().unwrap());
    assert_eq!(snapshot.position.accumulated, "200".parse().unwrap());
    assert_eq!(snapshot.totals.remaining, "800".parse().unwrap());
    assert!(before.release_id.is_none());
    assert!(before.can_reopen);
    assert!(
        !f.service
            .measurement_workbench(
                owner,
                MeasurementScope {
                    work_id: graph.work,
                    contract_id: graph.contract
                },
                a.measurement
            )
            .await
            .unwrap()
            .editable
    );
    let provisional = instance.approval(a, &first, 0);
    let mut stale = provisional.clone();
    stale.expected_version = a_revision;
    assert_eq!(
        f.service
            .measurement_final_execute(&instance.approvals[0].0.token, stale)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Conflict
    );

    let self_grant = EntityId::from_uuid(
        scoped_grant(
            &f,
            TenantId::from_uuid(graph.tenant).unwrap(),
            &graph.owner,
            &graph.owner,
            graph.work,
            ("approver", &["view", "approve_measurement"], 1000),
        )
        .await,
    )
    .unwrap();
    let self_approval = FinalizationCommand {
        context: instance.owner_context.clone(),
        target: a,
        expected_version: first.version,
        operation_key: key(),
        reason: "Tentar decidir a apuração que a própria pessoa fez.".into(),
        change: FinalizationChange::Decide {
            finalization: first.finalization,
            grant: self_grant,
            grant_version: 1,
            approve: true,
        },
    };
    assert_eq!(
        f.service
            .measurement_final_execute(owner, self_approval)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    assert_eq!(
        f.service
            .measurement_final_page(&graph.supplier.token, instance.query(a))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );

    let day = CivilDate::from_naive_date(graph.day.as_naive_date().next_day().unwrap()).unwrap();
    let (b, version) = instance
        .ready(&f, day, MeasurementPurpose::Final, "35")
        .await;
    let second = instance.consolidate(&f, b, version).await;
    assert_eq!(second.release, ReleaseStatus::AwaitingReception);
    let reopen = FinalizationCommand {
        context: instance.owner_context.clone(),
        target: a,
        expected_version: first.version,
        operation_key: key(),
        reason: "Tentar reabrir a primeira medição após sucessora.".into(),
        change: FinalizationChange::Reopen {
            finalization: first.finalization,
        },
    };
    assert!(
        f.service
            .measurement_final_execute(owner, reopen)
            .await
            .unwrap_err()
            .message()
            .contains("sucessora")
    );
    let approved = instance.approve(&f, a, &first).await;
    assert_eq!(approved.release, ReleaseStatus::Released);
    let approved = instance.approve(&f, b, &second).await;
    assert_eq!(approved.release, ReleaseStatus::AwaitingReception);
    let after = f
        .service
        .measurement_final_page(owner, instance.query(b))
        .await
        .unwrap()
        .detail
        .unwrap();
    let snapshot = after.consolidated.unwrap();
    assert_eq!(snapshot.totals.period, "150".parse().unwrap());
    assert_eq!(snapshot.totals.previous_accumulated, "200".parse().unwrap());
    assert_eq!(snapshot.totals.accumulated, "350".parse().unwrap());
    assert_eq!(snapshot.totals.remaining, "650".parse().unwrap());
    assert!(after.release_id.is_none());
    let amounts: Vec<String> = sqlx::query_scalar(
        "SELECT amount::TEXT FROM canteiro.measurement_final_releases WHERE tenant_id=$1",
    )
    .bind(graph.tenant)
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(amounts, vec!["200.00"]);
    f.close().await;
}
