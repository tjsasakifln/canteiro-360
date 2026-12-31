//! #55 e #57 contra PostgreSQL real: revisão vigente, concessão e efeitos.
use super::{
    Fixture, Person,
    contract_start_tests::{accepted_pdf, scoped_grant},
    formal_amendments_tests::{
        delta, detail as change_detail, formalize, release, request, seed_change,
    },
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    maintenance::Target, project_control::*, projects::*, reliability::ReliabilityScope,
};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion, TenantId, calendar::execution_end,
    measurement_records::MeasurementPurpose, measurement_review::EvidenceDocument,
    project_control::*, projects::ProjectSpec,
};
use uuid::Uuid;

struct Studio<'a> {
    f: &'a Fixture,
    x: &'a FinalFixture,
    project: EntityId,
    executor: ReliabilityScope,
    today: CivilDate,
}

#[derive(Clone, Copy, PartialEq)]
enum Who {
    Editor,
    Approver,
    Viewer,
    Supplier,
}

fn uid(p: &Person) -> EntityId {
    EntityId::from_uuid(p.id).unwrap()
}

impl<'a> Studio<'a> {
    async fn new(f: &'a Fixture, x: &'a FinalFixture) -> Studio<'a> {
        let g = &x.graph;
        let project = f
            .service
            .projects_execute(
                &g.owner.token,
                ProjectCommand {
                    context: x.owner_context.clone(),
                    operation_key: Uuid::new_v4().to_string(),
                    project_id: None,
                    expected_version: None,
                    reason: "Projeto de ensaio".into(),
                    change: ProjectChange::Save {
                        spec: ProjectSpec {
                            title: "Projeto executivo de ensaio".into(),
                            discipline: "Estruturas".into(),
                            objective: "Detalhar a ampliação".into(),
                            scope: "Plantas e memoriais".into(),
                            external_reference: String::new(),
                            work_id: Some(g.work),
                            stakeholder_ids: vec![],
                            deliveries: vec![],
                        },
                    },
                },
            )
            .await
            .unwrap()
            .project;
        let project: EntityId = project.id.parse().unwrap();
        let t = TenantId::from_uuid(g.tenant).unwrap();
        for (person, rights) in [
            (&g.owner, ("manager", &["view", "edit_project"][..], 0)),
            (
                &x.approvals[0].0,
                ("approver", &["view", "approve_project_scope"][..], 0),
            ),
            (&x.approvals[1].0, ("viewer", &["view"][..], 0)),
        ] {
            scoped_grant(f, t, &g.owner, person, project, rights).await;
        }
        let scope = f.current_scope(&g.supplier).await;
        let today: time::Date =
            sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE")
                .fetch_one(&f.admin)
                .await
                .unwrap();
        Studio {
            f,
            x,
            project,
            executor: ReliabilityScope {
                organization_id: scope.organization_id,
                context_version: scope.context_version,
            },
            today: CivilDate::from_naive_date(today).unwrap(),
        }
    }
    fn who(&self, who: Who) -> (&Person, &ReliabilityScope) {
        match who {
            Who::Editor => (&self.x.graph.owner, &self.x.owner_context),
            Who::Approver => (&self.x.approvals[0].0, &self.x.approvals[0].1),
            Who::Viewer => (&self.x.approvals[1].0, &self.x.approvals[1].1),
            Who::Supplier => (&self.x.graph.supplier, &self.executor),
        }
    }
    async fn act(&self, who: Who, change: ControlChange) -> Result<EntityId, AuthError> {
        let (person, context) = self.who(who);
        self.f
            .service
            .control_execute(
                &person.token,
                ControlCommand {
                    context: context.clone(),
                    project: self.project,
                    operation_key: Uuid::new_v4().to_string(),
                    reason: "Registro de projeto de ensaio".into(),
                    change,
                },
            )
            .await
            .map(|r| r.id)
    }
    async fn kind_of_refusal(&self, who: Who, change: ControlChange) -> AuthErrorKind {
        self.act(who, change).await.unwrap_err().kind()
    }
    async fn detail(&self, who: Who, record: Option<EntityId>) -> ControlDetail {
        self.f
            .service
            .control_page(&self.who(who).0.token, None, Some((self.project, record)))
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn target(&self, id: EntityId) -> Target {
        Target {
            id,
            expected_version: self
                .detail(Who::Editor, None)
                .await
                .find(id)
                .unwrap()
                .version,
        }
    }
    async fn state(&self, id: EntityId) -> RecordState {
        self.detail(Who::Editor, None).await.find(id).unwrap().state
    }
    async fn file(&self, label: &str) -> EvidenceDocument {
        EvidenceDocument {
            id: accepted_pdf(
                self.f,
                TenantId::from_uuid(self.x.graph.tenant).unwrap(),
                &self.x.graph.owner,
                self.project,
                label,
                "technical",
            )
            .await,
            version: EntityVersion::INITIAL,
        }
    }
    async fn design(&self, discipline: &str, code: &str) -> EntityId {
        self.act(
            Who::Editor,
            ControlChange::Design {
                design: None,
                input: DesignInput {
                    discipline: discipline.into(),
                    code: code.into(),
                    title: "Planta de ensaio".into(),
                },
            },
        )
        .await
        .unwrap()
    }
    async fn draft(&self, design: EntityId, label: &str) -> EntityId {
        self.act(
            Who::Editor,
            ControlChange::Revision {
                design,
                revision: None,
                input: RevisionInput {
                    label: label.into(),
                    changes: vec![format!("Alteração da {label}")],
                },
                file: self.file(label).await,
            },
        )
        .await
        .unwrap()
    }
    async fn step(
        &self,
        who: Who,
        revision: EntityId,
        to: RecordState,
    ) -> Result<EntityId, AuthError> {
        let revision = self.target(revision).await;
        self.act(who, ControlChange::MoveRevision { revision, to })
            .await
    }
    async fn issue(&self, design: EntityId, label: &str) -> EntityId {
        let id = self.draft(design, label).await;
        for (who, to) in [
            (Who::Editor, RecordState::Reviewing),
            (Who::Approver, RecordState::Approved),
            (Who::Editor, RecordState::Issued),
        ] {
            self.step(who, id, to).await.unwrap();
        }
        id
    }
    async fn download(&self, who: Who, revision: EntityId) -> Result<String, AuthError> {
        self.f
            .service
            .control_file(&self.who(who).0.token, self.project, revision)
            .await
            .map(|d| d.sha256)
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn revisions_replace_each_other_and_a_supplier_sees_only_what_was_granted() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let s = Studio::new(&f, &x).await;
    let structure = s.design("Estrutura", "EST-01").await;
    let plumbing = s.design("Hidráulica", "HID-01").await;
    let repeated = s
        .act(
            Who::Editor,
            ControlChange::Design {
                design: None,
                input: DesignInput {
                    discipline: "Estrutura".into(),
                    code: "est-01".into(),
                    title: "Outra planta".into(),
                },
            },
        )
        .await
        .unwrap_err();
    assert!(repeated.message().contains("código"));

    // Quem elabora não aprova, e a análise vale só para o arquivo enviado.
    let r0 = s.draft(structure, "R00").await;
    assert!(s.step(Who::Editor, r0, RecordState::Issued).await.is_err());
    s.step(Who::Editor, r0, RecordState::Reviewing)
        .await
        .unwrap();
    assert_eq!(
        s.step(Who::Editor, r0, RecordState::Approved)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    let replace = |target, file| ControlChange::Revision {
        design: structure,
        revision: Some(target),
        input: RevisionInput {
            label: "R00".into(),
            changes: vec!["Emissão inicial".into()],
        },
        file,
    };
    let other = s.file("Outro arquivo").await;
    assert!(
        s.act(Who::Editor, replace(s.target(r0).await, other))
            .await
            .is_err()
    );
    s.step(Who::Approver, r0, RecordState::Returned)
        .await
        .unwrap();
    s.act(Who::Editor, replace(s.target(r0).await, other))
        .await
        .unwrap();
    assert_eq!(s.state(r0).await, RecordState::Drafting);
    assert!(s.step(Who::Editor, r0, RecordState::Issued).await.is_err());
    // Nem com escrita direta a aprovação passa para outro arquivo.
    s.step(Who::Editor, r0, RecordState::Reviewing)
        .await
        .unwrap();
    s.step(Who::Approver, r0, RecordState::Approved)
        .await
        .unwrap();
    let forged = sqlx::query("INSERT INTO canteiro.project_records SELECT (jsonb_populate_record(r,jsonb_build_object('version',r.version+1,'state','issued','operation_key',gen_random_uuid(),'payload',jsonb_set(r.payload,'{label}','\"R99\"')))).* FROM canteiro.project_items r WHERE r.id=$1")
        .bind(r0.as_uuid()).execute(&f.admin).await.unwrap_err();
    assert_eq!(
        forged.as_database_error().unwrap().code().as_deref(),
        Some("CT360")
    );
    s.step(Who::Editor, r0, RecordState::Issued).await.unwrap();
    let water = s.issue(plumbing, "R00").await;

    // Sem concessão, a fornecedora não vê nada. Com ela, só a disciplina.
    let supplier = &x.graph.supplier;
    assert!(
        f.service
            .control_page(&supplier.token, None, Some((s.project, None)))
            .await
            .is_err()
    );
    let distribute = |revision| ControlChange::Distribute {
        revision,
        recipients: vec![uid(supplier)],
    };
    assert!(s.act(Who::Editor, distribute(r0)).await.is_err());
    let grant = s
        .act(
            Who::Editor,
            ControlChange::Grant {
                user: uid(supplier),
                until: s.today,
                input: GrantInput {
                    disciplines: ["estrutura".into()].into(),
                    designs: [].into(),
                },
            },
        )
        .await
        .unwrap();
    s.act(Who::Editor, distribute(r0)).await.unwrap();
    assert!(s.act(Who::Editor, distribute(water)).await.is_err());
    let seen = s.detail(Who::Supplier, None).await;
    assert!(seen.external && seen.files.is_empty() && !seen.may_edit);
    assert!(seen.find(structure).is_some() && seen.find(plumbing).is_none());
    assert!(seen.of(RecordKind::Grant).next().is_none());
    let old_file = s.download(Who::Supplier, r0).await.unwrap();
    assert!(s.download(Who::Supplier, water).await.is_err());
    let distribution = seen.of(RecordKind::Distribution).next().unwrap();
    let sent = Target {
        id: distribution.id,
        expected_version: distribution.version,
    };
    let acknowledge = || ControlChange::Acknowledge { distribution: sent };
    assert_eq!(
        s.kind_of_refusal(Who::Editor, acknowledge()).await,
        AuthErrorKind::Forbidden
    );
    s.act(Who::Supplier, acknowledge()).await.unwrap();

    // Emitir a R01 substitui a R00, conserva o arquivo e não herda o recebimento.
    let r1 = s.issue(structure, "R01").await;
    assert_eq!(s.state(r0).await, RecordState::Superseded);
    let seen = s.detail(Who::Supplier, Some(r0)).await;
    assert_eq!(seen.find(r0).unwrap().state, RecordState::Superseded);
    assert_eq!(seen.children(r1, RecordKind::Distribution).count(), 0);
    assert_eq!(s.download(Who::Supplier, r0).await.unwrap(), old_file);
    assert_ne!(s.download(Who::Supplier, r1).await.unwrap(), old_file);
    let told: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.user_notices WHERE recipient_id=$1 AND target_id=$2",
    )
    .bind(supplier.id)
    .bind(r1.as_uuid())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(told, 1);

    // A dúvida da fornecedora vai a quem elaborou. A resposta abre a decisão.
    let ask = |responsible, revision| ControlChange::Rfi {
        responsible,
        due_on: s.today,
        input: RfiInput {
            subject: "Cota da viga".into(),
            question: "A cota da viga V3 está ilegível".into(),
            revision: Some(revision),
            answer: None,
            change: None,
        },
    };
    let owner = uid(&x.graph.owner);
    assert!(s.act(Who::Supplier, ask(owner, water)).await.is_err());
    assert!(
        s.act(Who::Supplier, ask(uid(&x.approvals[0].0), r1))
            .await
            .is_err()
    );
    let rfi = s.act(Who::Supplier, ask(owner, r1)).await.unwrap();
    let contracts: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.commercial_versions")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    s.act(
        Who::Editor,
        ControlChange::Answer {
            rfi: s.target(rfi).await,
            answer: "Usar 50 cm. A viga ficará mais alta.".into(),
            affects_scope: true,
        },
    )
    .await
    .unwrap();
    let all = s.detail(Who::Editor, Some(rfi)).await;
    let answered: RfiInput = all.find(rfi).unwrap().read().unwrap();
    let opened = all.find(answered.change.unwrap()).unwrap();
    assert_eq!(opened.state, RecordState::Draft);
    assert_eq!(opened.read::<ChangeInput>().unwrap().origin, Some(rfi));
    assert_eq!(
        contracts,
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM canteiro.commercial_versions")
            .fetch_one(&f.admin)
            .await
            .unwrap()
    );
    assert!(
        s.detail(Who::Supplier, None)
            .await
            .of(RecordKind::Change)
            .next()
            .is_none()
    );

    // A revogação vale na abertura seguinte do mesmo endereço.
    s.act(
        Who::Editor,
        ControlChange::Revoke {
            grant: s.target(grant).await,
        },
    )
    .await
    .unwrap();
    assert!(s.download(Who::Supplier, r0).await.is_err());
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
#[allow(clippy::too_many_lines)]
async fn risks_and_changes_never_create_cost_or_amendment_and_problems_close_with_evidence() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let s = Studio::new(&f, &x).await;
    let owner = uid(&x.graph.owner);
    let viewer = uid(&x.approvals[1].0);
    let count = async || -> i64 {
        sqlx::query_scalar("SELECT (SELECT count(*) FROM canteiro.financial_origins)+(SELECT count(*) FROM canteiro.contract_amendments)+(SELECT count(*) FROM canteiro.authorized_requests)")
            .fetch_one(&f.admin).await.unwrap()
    };
    let before = count().await;
    let risk = s
        .act(
            Who::Editor,
            ControlChange::Risk {
                risk: None,
                responsible: viewer,
                due_on: s.today,
                input: RiskInput {
                    title: "Solo mole".into(),
                    cause: "Sondagem insuficiente".into(),
                    effect: "Troca da fundação".into(),
                    probability: 4,
                    impact: 5,
                    response: RiskResponse::Mitigate,
                    action: "Contratar nova sondagem".into(),
                    exposure: Some("50000".parse().unwrap()),
                },
            },
        )
        .await
        .unwrap();
    // Quem só consulta não recebe a avaliação financeira, nem na resposta JSON.
    let seen = s.detail(Who::Viewer, Some(risk)).await;
    assert!(!seen.sees_values);
    let shown: RiskInput = seen.find(risk).unwrap().read().unwrap();
    assert_eq!((shown.exposure, shown.score()), (None, 20));
    assert!(!serde_json::to_string(&seen).unwrap().contains("50000"));
    let seen = s.detail(Who::Editor, None).await;
    let shown: RiskInput = seen.find(risk).unwrap().read().unwrap();
    assert!(shown.exposure.is_some());

    // A responsável registra a ocorrência, sem lançar custo.
    s.act(
        Who::Viewer,
        ControlChange::MoveRisk {
            risk: s.target(risk).await,
            to: RecordState::Occurred,
        },
    )
    .await
    .unwrap();
    assert_eq!(count().await, before);
    let problem = s
        .act(
            Who::Editor,
            ControlChange::Issue {
                issue: None,
                responsible: viewer,
                due_on: s.today,
                input: IssueInput {
                    title: "Recalque no bloco B".into(),
                    description: "Trinca aberta na sapata S4".into(),
                    occurred_on: s.today,
                    decision: String::new(),
                    action: "Reforçar com estacas".into(),
                    risk: Some(risk),
                },
            },
        )
        .await
        .unwrap();
    let close = |issue, to, evidence| ControlChange::MoveIssue {
        issue,
        to,
        evidence,
    };
    let bare = close(s.target(problem).await, RecordState::Resolved, None);
    assert_eq!(
        s.kind_of_refusal(Who::Viewer, bare).await,
        AuthErrorKind::InvalidInput
    );
    let proof = s.file("Relatório do reforço").await;
    let done = close(s.target(problem).await, RecordState::Resolved, Some(proof));
    s.act(Who::Viewer, done).await.unwrap();
    s.act(
        Who::Editor,
        close(s.target(problem).await, RecordState::Open, None),
    )
    .await
    .unwrap();
    let kept = s.detail(Who::Editor, Some(problem)).await;
    assert_eq!(kept.steps.len(), 3);
    assert!(kept.find(problem).unwrap().document.is_some());

    // Mudança aprovada não vira aditivo. Com efeito em custo, a implantação espera por ele.
    let change = s
        .act(
            Who::Editor,
            ControlChange::Change {
                change: None,
                input: ChangeInput {
                    title: "Trocar fundação".into(),
                    motive: "O solo não suporta sapatas".into(),
                    scope_effect: "Estacas no bloco B".into(),
                    days: 0,
                    cost: Some("50".parse().unwrap()),
                    documents_effect: String::new(),
                    origin: Some(problem),
                    proposal: None,
                },
            },
        )
        .await
        .unwrap();
    let go = async |who, to, evidence, proposal| {
        let change = s.target(change).await;
        s.act(
            who,
            ControlChange::MoveChange {
                change,
                to,
                evidence,
                proposal,
            },
        )
        .await
    };
    go(Who::Editor, RecordState::Submitted, None, None)
        .await
        .unwrap();
    assert!(
        go(Who::Editor, RecordState::Approved, None, None)
            .await
            .is_err()
    );
    go(Who::Approver, RecordState::Approved, None, None)
        .await
        .unwrap();
    assert_eq!(count().await, before);
    let waiting = go(Who::Editor, RecordState::Implemented, Some(proof), None)
        .await
        .unwrap_err();
    assert!(waiting.message().contains("aditivo"), "{waiting:?}");

    // Com o instrumento próprio formalizado, a implantação registra o vínculo.
    let g = &x.graph;
    let seeded = seed_change(&f, &x).await;
    let service = change_detail(&f, &x).await.works[0].services[0].id.clone();
    let (first, version) = x.ready(&f, g.day, MeasurementPurpose::Partial, "20").await;
    let receipt = x.consolidate(&f, first, version).await;
    x.approve(&f, first, &receipt).await;
    let proposal = release(&f, &x, &seeded, vec![delta(&service, "5")], None).await;
    assert!(
        go(
            Who::Editor,
            RecordState::Implemented,
            Some(proof),
            Some(proposal.0)
        )
        .await
        .is_err()
    );
    let next = execution_end(g.day, 1).unwrap();
    let command = formalize(&f, &x, request(&f, &x, proposal, next).await).await;
    f.service
        .formal_amendment_execute(&g.owner.token, command)
        .await
        .unwrap();
    go(
        Who::Editor,
        RecordState::Implemented,
        Some(proof),
        Some(proposal.0),
    )
    .await
    .unwrap();
    let last = s.detail(Who::Editor, Some(change)).await;
    let input: ChangeInput = last.find(change).unwrap().read().unwrap();
    assert_eq!(input.proposal, Some(proposal.0));

    // Diário e proposta das obras do projeto podem citar a revisão emitida.
    let design = s.design("Estrutura", "EST-01").await;
    let revision = s.issue(design, "R00").await;
    let usable = s.detail(Who::Editor, None).await.usable;
    assert!(usable.iter().any(|u| u.kind == RevisionUse::Diary));
    assert!(usable.iter().any(|u| u.kind == RevisionUse::Amendment));
    for u in &usable {
        s.act(
            Who::Editor,
            ControlChange::LinkRevision {
                revision,
                kind: u.kind,
                target: u.target,
            },
        )
        .await
        .unwrap();
    }
    assert_eq!(
        s.detail(Who::Editor, Some(revision)).await.links.len(),
        usable.len()
    );
    assert!(
        s.act(
            Who::Editor,
            ControlChange::LinkRevision {
                revision,
                kind: RevisionUse::Diary,
                target: owner,
            },
        )
        .await
        .is_err()
    );
    f.close().await;
}

// Regressões da revisão independente das etapas #50 a #59.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado"]
async fn many_distributions_do_not_hide_revisions_or_grants() {
    let f = Fixture::new(12).await;
    let x = seed_final_fixture(&f).await;
    let s = Studio::new(&f, &x).await;
    let design = s.design("Estrutura", "EST-01").await;
    let r0 = s.issue(design, "R00").await;
    s.act(
        Who::Editor,
        ControlChange::Grant {
            user: uid(&x.graph.supplier),
            until: s.today,
            input: GrantInput {
                disciplines: ["estrutura".into()].into(),
                designs: [].into(),
            },
        },
    )
    .await
    .unwrap();
    assert!(s.download(Who::Supplier, r0).await.is_ok());
    // Equivale a 20 revisões distribuídas a 100 pessoas (limite de cada ato).
    let mut tx = f.admin.begin().await.unwrap();
    for sql in [
        "ALTER TABLE canteiro.project_records DISABLE TRIGGER USER",
        "INSERT INTO canteiro.project_records SELECT (jsonb_populate_record(r,jsonb_build_object('id',gen_random_uuid(),'version',1,'kind','distribution','sequence',n,'state','sent','parent_id',r.id,'holder_id',r.author_id,'operation_key',gen_random_uuid(),'payload','{}'::JSONB))).* FROM canteiro.project_items r CROSS JOIN generate_series(1,2000) n WHERE r.kind='revision'",
        "ALTER TABLE canteiro.project_records ENABLE TRIGGER USER",
    ] {
        sqlx::query(sql).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let d = s.detail(Who::Editor, None).await;
    let n = |k| d.records.iter().filter(|r| r.kind == k).count();
    assert_eq!((n(RecordKind::Revision), n(RecordKind::Grant)), (1, 1));
    assert!(s.download(Who::Supplier, r0).await.is_ok());
    assert!(s.download(Who::Editor, r0).await.is_ok());
}
