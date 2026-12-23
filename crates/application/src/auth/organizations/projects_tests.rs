//! Issue 13: projetos com base isolada e papéis reais. Cobre o projeto sem herança de
//! acesso da obra, empresa errada e acesso direto por identificador, criação só pelo
//! administrador, aprovação de escopo por outra pessoa, revisão aprovada imutável, aceite
//! segregado e sem efeito financeiro, versão antiga, repetição e concorrência.
use super::*;
use canteiro_contracts::parties::{PartiesContext, PartyCommand, ProfessionalInput};
use canteiro_contracts::projects::*;
use canteiro_domain::parties::Council;
use canteiro_domain::projects::{
    ClosureKind, DeliverableInput, DeliverableStatus, Discipline, MilestoneInput, ProjectStatus,
    ScopeInput,
};

fn input(code: &str) -> ProjectInput {
    ProjectInput {
        code: code.into(),
        discipline: Some(Discipline::Architecture),
        objective: "Projeto legal e executivo de edificação fictícia".into(),
        ..ProjectInput::default()
    }
}

fn deliverable(code: &str, responsible: &str, criteria: &[&str]) -> DeliverableInput {
    DeliverableInput {
        code: code.into(),
        title: format!("Entrega fictícia {code}"),
        responsible: responsible.into(),
        due_date: "2030-03-10".into(),
        criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
        ..DeliverableInput::default()
    }
}

fn scope(deliverables: Vec<DeliverableInput>, reason: &str) -> ScopeInput {
    ScopeInput {
        scope_text: "Projeto de arquitetura da sede fictícia".into(),
        exclusions: "Projeto de interiores".into(),
        change_reason: reason.into(),
        deliverables,
        milestones: vec![MilestoneInput {
            code: "M-01".into(),
            name: "Aprovação na prefeitura fictícia".into(),
            target_date: "2030-04-01".into(),
        }],
    }
}

fn member(p: &Person) -> String {
    format!("membro:{}", p.id)
}

impl Fixture {
    async fn pjctx(&self, p: &Person) -> ProjectContext {
        let s = self.current_scope(p).await;
        ProjectContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn projects(&self, p: &Person, project: Option<&str>) -> Result<ProjectState, AuthError> {
        self.service
            .projects_context(
                &p.token,
                &ProjectQuery {
                    project: project.map(str::to_owned),
                    ..ProjectQuery::default()
                },
            )
            .await
            .map(|r| r.state)
    }
    async fn detail(&self, p: &Person, project: &str) -> ProjectDetail {
        self.projects(p, Some(project))
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn pj(&self, p: &Person, command: ProjectCommand) -> Result<ProjectResponse, AuthError> {
        self.pj_keyed(p, command, Uuid::new_v4()).await
    }
    async fn pj_keyed(
        &self,
        p: &Person,
        command: ProjectCommand,
        key: Uuid,
    ) -> Result<ProjectResponse, AuthError> {
        self.service
            .projects_execute(&p.token, command, Some(key), &ProjectQuery::default())
            .await
    }
    async fn new_project(&self, p: &Person, name: &str, project: ProjectInput) -> String {
        self.pj(
            p,
            ProjectCommand::CreateProject {
                context: self.pjctx(p).await,
                name: name.into(),
                project,
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn grant_project(
        &self,
        owner: &Person,
        person: &Person,
        scope: &str,
        role: Role,
        actions: Vec<Action>,
    ) -> Result<AccessResponse, AuthError> {
        self.access_command(
            owner,
            AccessCommand::Grant {
                context: self.current_scope(owner).await,
                scope_id: scope.into(),
                user_email: person.email.clone(),
                role,
                actions,
                max_amount: money("0"),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await
    }
    async fn save_draft(
        &self,
        p: &Person,
        project: &str,
        version: i64,
        content: ScopeInput,
    ) -> Result<ProjectResponse, AuthError> {
        self.pj(
            p,
            ProjectCommand::SaveScopeDraft {
                context: self.pjctx(p).await,
                project_id: project.into(),
                draft_version: version,
                scope: content,
            },
        )
        .await
    }
    async fn approve(&self, p: &Person, project: &str) -> Result<ProjectResponse, AuthError> {
        let d = self.detail(p, project).await;
        let draft = d.draft.unwrap();
        self.pj(
            p,
            ProjectCommand::ApproveScope {
                context: self.pjctx(p).await,
                project_id: project.into(),
                revision: draft.number,
                draft_version: draft.version,
            },
        )
        .await
    }
    async fn project_rows(&self) -> (i64, i64, i64, i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM canteiro.projects),(SELECT count(*) FROM canteiro.project_scope_revisions),(SELECT count(*) FROM canteiro.project_deliverable_decisions),(SELECT count(*) FROM canteiro.outbox),(SELECT count(*) FROM canteiro.access_requests)")
            .fetch_one(&self.admin).await.unwrap()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn projects_are_visible_only_by_exact_grant_and_never_cross_companies() {
    let f = Fixture::new(6).await;
    let a = f.person("pj-admin", true).await;
    let b = f.person("pj-other", true).await;
    let v = f.person("pj-viewer", true).await;
    let g = f.person("pj-manager", true).await;
    let (company, _) = f.create(&a, "Projetista Fictícia Alfa").await;
    let (other, _) = f.create(&b, "Projetista Fictícia Beta").await;
    f.select(&a, &company).await;
    f.select(&b, &other).await;
    f.join_access_company(&a, &v, &company).await;
    f.join_access_company(&a, &g, &company).await;
    let work = f.access_scope(&a, "Obra Fictícia Sede", None).await;
    let p1 = f
        .new_project(
            &a,
            "Projeto Fictício Sede",
            ProjectInput {
                work_id: work.clone(),
                responsible: member(&g),
                ..input("PRJ-001")
            },
        )
        .await;
    let p2 = f
        .new_project(&a, "Projeto Fictício Anexo", input("PRJ-002"))
        .await;
    let foreign = f.new_project(&b, "Projeto de Beta", input("PRJ-001")).await;

    // Administrador vê todos da empresa, sem direito técnico automático.
    let all = f.projects(&a, None).await.unwrap();
    assert!(all.abilities.administer);
    assert_eq!(all.total, 2);
    assert!(all.projects.iter().all(|r| r.id != foreign));
    let d = f.detail(&a, &p1).await;
    assert!(!d.abilities.manage && !d.abilities.approve && !d.abilities.accept);
    assert_eq!(d.row.status, ProjectStatus::Drafting);
    assert_eq!(d.work, "Obra Fictícia Sede");
    assert_eq!(d.row.pending, "Sem escopo aprovado");
    error(
        f.save_draft(&a, &p1, 0, scope(vec![], "")).await,
        "project_manage_denied",
    );
    // Código repetido na mesma empresa; outra empresa pode usar o mesmo código.
    error(
        f.pj(
            &a,
            ProjectCommand::CreateProject {
                context: f.pjctx(&a).await,
                name: "Projeto Fictício Repetido".into(),
                project: input("prj-001"),
            },
        )
        .await,
        "project_duplicate",
    );

    // Membro sem acesso: lista vazia e acesso direto igual a inexistente.
    let none = f.projects(&v, None).await.unwrap();
    assert_eq!((none.total, none.projects.len()), (0, 0));
    error(f.projects(&v, Some(&p1)).await, "project_unavailable");
    error(
        f.projects(&v, Some(&Uuid::new_v4().to_string())).await,
        "project_unavailable",
    );
    // Acesso à obra não dá acesso ao projeto ligado a ela.
    f.grant_project(&a, &v, &work, Role::Viewer, vec![Action::View])
        .await
        .unwrap();
    assert_eq!(f.projects(&v, None).await.unwrap().total, 0);
    error(f.projects(&v, Some(&p1)).await, "project_unavailable");
    f.grant_project(&a, &v, &p2, Role::Viewer, vec![Action::View])
        .await
        .unwrap();
    let seen = f.projects(&v, None).await.unwrap();
    assert_eq!(seen.total, 1);
    assert_eq!(seen.projects[0].id, p2);
    assert!(seen.responsibles.is_empty() && seen.enterprises.is_empty());
    // A busca não encontra o nome da obra que a pessoa não vê.
    let searched = f
        .service
        .projects_context(
            &v.token,
            &ProjectQuery {
                filters: ProjectFilters {
                    text: "Sede".into(),
                    ..ProjectFilters::default()
                },
                ..ProjectQuery::default()
            },
        )
        .await
        .unwrap()
        .state;
    assert_eq!(searched.total, 0);

    // Outra empresa: leitura e escrita por identificador recebem a mesma resposta.
    error(f.projects(&b, Some(&p1)).await, "project_unavailable");
    error(
        f.pj(
            &b,
            ProjectCommand::UpdateProject {
                context: f.pjctx(&b).await,
                project_id: p1.clone(),
                expected_version: 1,
                project: input("PRJ-001"),
            },
        )
        .await,
        "project_unavailable",
    );
    // Projeto de outra empresa não pode ser alvo de concessão.
    assert!(
        f.grant_project(&a, &v, &foreign, Role::Viewer, vec![Action::View])
            .await
            .is_err()
    );

    // Só o administrador cria; Gerir projeto só em projeto e só para gestor ou técnico.
    f.grant_project(
        &a,
        &g,
        &p1,
        Role::Manager,
        vec![Action::View, Action::ManageProject],
    )
    .await
    .unwrap();
    error(
        f.pj(
            &g,
            ProjectCommand::CreateProject {
                context: f.pjctx(&g).await,
                name: "Projeto Fictício do Gestor".into(),
                project: input("PRJ-009"),
            },
        )
        .await,
        "project_admin_only",
    );
    error(
        f.grant_project(
            &a,
            &g,
            &work,
            Role::Manager,
            vec![Action::View, Action::ManageProject],
        )
        .await,
        "invalid_input",
    );
    assert!(
        f.grant_project(
            &a,
            &v,
            &p2,
            Role::Viewer,
            vec![Action::View, Action::ManageProject]
        )
        .await
        .is_err()
    );
    // Projeto não é criado em Permissões.
    error(
        f.access_command(
            &a,
            AccessCommand::CreateScope {
                context: f.current_scope(&a).await,
                kind: ScopeKind::Project,
                name: "Projeto Fictício Solto".into(),
                parent_id: None,
            },
        )
        .await,
        "invalid_input",
    );
    // Obra fora do acesso do gestor: ele vê o aviso, não o nome, e o vínculo continua.
    let gd = f.detail(&g, &p1).await;
    assert!(gd.abilities.manage);
    assert_eq!(gd.work, "Obra vinculada fora do seu acesso");
    assert!(gd.input.work_id.is_empty());
    f.pj(
        &g,
        ProjectCommand::UpdateProject {
            context: f.pjctx(&g).await,
            project_id: p1.clone(),
            expected_version: gd.version,
            project: ProjectInput {
                objective: "Objetivo revisto pelo gestor fictício".into(),
                ..gd.input.clone()
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(f.detail(&a, &p1).await.work, "Obra Fictícia Sede");
    // Versão antiga e código alterado são recusados sem gravar.
    error(
        f.pj(
            &g,
            ProjectCommand::UpdateProject {
                context: f.pjctx(&g).await,
                project_id: p1.clone(),
                expected_version: gd.version,
                project: gd.input.clone(),
            },
        )
        .await,
        "version_conflict",
    );
    let now = f.detail(&g, &p1).await;
    error(
        f.pj(
            &g,
            ProjectCommand::UpdateProject {
                context: f.pjctx(&g).await,
                project_id: p1.clone(),
                expected_version: now.version,
                project: ProjectInput {
                    code: "PRJ-777".into(),
                    ..now.input.clone()
                },
            },
        )
        .await,
        "invalid_input",
    );
    // Obra escolhida tem que estar no acesso de quem grava.
    error(
        f.pj(
            &g,
            ProjectCommand::UpdateProject {
                context: f.pjctx(&g).await,
                project_id: p1.clone(),
                expected_version: now.version,
                project: ProjectInput {
                    work_id: work.clone(),
                    ..now.input.clone()
                },
            },
        )
        .await,
        "invalid_input",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn scope_revisions_need_another_approver_and_approved_content_never_changes() {
    let f = Fixture::new(6).await;
    let a = f.person("pj-owner", true).await;
    let g = f.person("pj-editor", true).await;
    let r = f.person("pj-approver", true).await;
    let s = f.person("pj-second-approver", true).await;
    let (company, _) = f.create(&a, "Projetista Fictícia Gama").await;
    f.select(&a, &company).await;
    for p in [&g, &r, &s] {
        f.join_access_company(&a, p, &company).await;
    }
    let p = f
        .new_project(&a, "Projeto Fictício Revisões", input("PRJ-100"))
        .await;
    f.grant_project(
        &a,
        &g,
        &p,
        Role::Manager,
        vec![Action::View, Action::ManageProject],
    )
    .await
    .unwrap();
    // O editor também tem um vínculo de aprovador: ainda assim não aprova o que editou.
    f.grant_project(
        &a,
        &g,
        &p,
        Role::Approver,
        vec![Action::View, Action::ApproveChange],
    )
    .await
    .unwrap();
    for approver in [&r, &s] {
        f.grant_project(
            &a,
            approver,
            &p,
            Role::Approver,
            vec![Action::View, Action::ApproveChange],
        )
        .await
        .unwrap();
    }

    // Rascunho com entrega sem responsável nem critério: grava, mas não aprova.
    let saved = f
        .save_draft(&g, &p, 0, scope(vec![deliverable("E-01", "", &[])], ""))
        .await
        .unwrap();
    assert!(saved.message.contains("0 de 1 entregas prontas"));
    let d = f.detail(&r, &p).await;
    assert!(d.blockers.contains("E-01"));
    assert!(d.draft.as_ref().unwrap().deliverables[0].status.is_none());
    error(f.approve(&r, &p).await, "scope_blocked");
    // Abrir outro rascunho com versão 0 enquanto há um aberto: versão antiga.
    error(
        f.save_draft(&g, &p, 0, scope(vec![], "")).await,
        "version_conflict",
    );
    let draft = f.detail(&g, &p).await.draft.unwrap();
    let content = scope(
        vec![
            deliverable(
                "E-01",
                &member(&g),
                &["Planta aprovada pelo cliente fictício"],
            ),
            deliverable("E-02", &member(&r), &["Memorial entregue"]),
        ],
        "",
    );
    f.save_draft(&g, &p, draft.version, content.clone())
        .await
        .unwrap();
    // Versão do rascunho antiga: recusa sem gravar.
    error(
        f.save_draft(&g, &p, draft.version, content.clone()).await,
        "version_conflict",
    );
    error(f.approve(&g, &p).await, "conflict_of_interest");
    let before = f.project_rows().await;
    let d = f.detail(&r, &p).await;
    let draft = d.draft.unwrap();
    let approve = ProjectCommand::ApproveScope {
        context: f.pjctx(&r).await,
        project_id: p.clone(),
        revision: draft.number,
        draft_version: draft.version,
    };
    let key = Uuid::new_v4();
    let first = f.pj_keyed(&r, approve.clone(), key).await.unwrap();
    assert!(first.message.contains("Revisão 1 do escopo aprovada"));
    // Repetição da mesma chave: mesma resposta, sem nova revisão.
    let again = f.pj_keyed(&r, approve.clone(), key).await.unwrap();
    assert!(again.replayed);
    // Outro aprovador com a versão já aprovada: recusado.
    let late = ProjectCommand::ApproveScope {
        context: f.pjctx(&s).await,
        project_id: p.clone(),
        revision: draft.number,
        draft_version: draft.version,
    };
    error(f.pj(&s, late).await, "version_conflict");
    let after = f.project_rows().await;
    assert_eq!(after.1, before.1);
    let d = f.detail(&a, &p).await;
    let current = d.current.unwrap();
    assert_eq!(current.number, 1);
    assert_eq!(
        current.deliverables[0].status,
        Some(DeliverableStatus::Planned)
    );
    assert!(d.draft.is_none());
    assert_eq!(d.decisions[0].kind_label, "Escopo aprovado");
    assert_eq!(d.row.pending, "2 de 2 entregas pendentes");

    // Revisão aprovada não muda, nem por instrução direta ao banco (aqui com o superusuário
    // da instalação de teste, que ignora concessões e políticas: a recusa vem do gatilho; o
    // papel de execução é exercitado em `projects_database_tests`).
    let direct = sqlx::query("UPDATE canteiro.project_scope_revisions SET scope_text='alterado', version=version+1 WHERE project_id=$1 AND number=1")
        .bind(Uuid::parse_str(&p).unwrap())
        .execute(&f.admin)
        .await;
    assert!(direct.is_err());

    // Segunda revisão: exige motivo, mantém a primeira como substituída.
    f.save_draft(&g, &p, 0, {
        let mut c = content.clone();
        c.deliverables
            .push(deliverable("E-03", &member(&g), &["Detalhe aprovado"]));
        c.deliverables.retain(|d| d.code != "E-02");
        c
    })
    .await
    .unwrap();
    let d = f.detail(&r, &p).await;
    assert!(d.blockers.contains("motivo"));
    let diff = d.diff.unwrap();
    assert_eq!(diff.added, ["E-03"]);
    assert_eq!(diff.removed, ["E-02"]);
    error(f.approve(&r, &p).await, "scope_blocked");
    let draft = d.draft.unwrap();
    f.save_draft(&g, &p, draft.version, {
        let mut c = draft.scope.clone();
        c.change_reason = "Inclusão do detalhamento pedido pelo cliente fictício".into();
        c
    })
    .await
    .unwrap();
    // Duas aprovações simultâneas da mesma versão: só uma vale.
    let d = f.detail(&r, &p).await;
    let draft = d.draft.unwrap();
    let cmd = |ctx: ProjectContext| ProjectCommand::ApproveScope {
        context: ctx,
        project_id: p.clone(),
        revision: draft.number,
        draft_version: draft.version,
    };
    let (rc, sc) = (f.pjctx(&r).await, f.pjctx(&s).await);
    let (x, y) = tokio::join!(f.pj(&r, cmd(rc)), f.pj(&s, cmd(sc)));
    assert_eq!(x.is_ok() as u8 + y.is_ok() as u8, 1, "{x:?} {y:?}");
    let failed = if x.is_err() { x } else { y };
    error(failed, "version_conflict");
    let d = f.detail(&a, &p).await;
    assert_eq!(d.current.as_ref().unwrap().number, 2);
    let codes: Vec<_> = d
        .current
        .as_ref()
        .unwrap()
        .deliverables
        .iter()
        .map(|x| x.code.clone())
        .collect();
    assert_eq!(codes, ["E-01", "E-03"]);
    assert_eq!(d.revisions.len(), 1);
    assert_eq!(d.revisions[0].status_label, "Substituída");
    // Revisão anterior consultada continua igual ao que foi aprovado.
    let old = f
        .service
        .projects_context(
            &a.token,
            &ProjectQuery {
                project: Some(p.clone()),
                revision: Some(1),
                ..ProjectQuery::default()
            },
        )
        .await
        .unwrap()
        .state
        .detail
        .unwrap()
        .viewed
        .unwrap();
    assert_eq!(old.deliverables.len(), 2);
    assert!(old.scope.change_reason.is_empty());
    // A entrega retirada fica cancelada e o código não volta.
    f.save_draft(&g, &p, 0, {
        let mut c = d.current.unwrap().scope;
        c.change_reason = "Tentativa de reaproveitar código cancelado".into();
        c.deliverables
            .push(deliverable("E-02", &member(&g), &["Outro"]));
        c
    })
    .await
    .map(|_| ())
    .expect_err("código cancelado não volta");
    // Descartar exige motivo e preserva o rascunho.
    f.save_draft(&g, &p, 0, scope(vec![], "Rascunho para descarte"))
        .await
        .unwrap();
    let draft = f.detail(&g, &p).await.draft.unwrap();
    error(
        f.pj(
            &g,
            ProjectCommand::DiscardScopeDraft {
                context: f.pjctx(&g).await,
                project_id: p.clone(),
                revision: draft.number,
                draft_version: draft.version,
                reason: "".into(),
            },
        )
        .await,
        "invalid_input",
    );
    f.pj(
        &g,
        ProjectCommand::DiscardScopeDraft {
            context: f.pjctx(&g).await,
            project_id: p.clone(),
            revision: draft.number,
            draft_version: draft.version,
            reason: "Escopo substituído por decisão do cliente".into(),
        },
    )
    .await
    .unwrap();
    // O descartado fica visível a quem gere ou aprova (revisão 013, M-4).
    let d = f.detail(&g, &p).await;
    assert!(d.draft.is_none());
    assert!(d.revisions.iter().any(|x| x.status_label == "Descartada"));
    // Rascunhos simultâneos a partir da revisão vigente: só um abre.
    let c1 = scope(
        vec![deliverable(
            "E-01",
            &member(&g),
            &["Planta aprovada pelo cliente fictício"],
        )],
        "Motivo A",
    );
    let (gc1, gc2) = (f.pjctx(&g).await, f.pjctx(&g).await);
    let open = |ctx: ProjectContext, content: ScopeInput| ProjectCommand::SaveScopeDraft {
        context: ctx,
        project_id: p.clone(),
        draft_version: 0,
        scope: content,
    };
    let (x, y) = tokio::join!(
        f.pj(&g, open(gc1, c1.clone())),
        f.pj(
            &g,
            open(
                gc2,
                ScopeInput {
                    change_reason: "Motivo B".into(),
                    ..c1.clone()
                }
            )
        )
    );
    assert_eq!(x.is_ok() as u8 + y.is_ok() as u8, 1, "{x:?} {y:?}");
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn acceptance_is_segregated_keeps_the_revision_and_has_no_financial_effect() {
    let f = Fixture::new(6).await;
    let a = f.person("pj-chief", true).await;
    let g = f.person("pj-lead", true).await;
    let r = f.person("pj-boss", true).await;
    let t = f.person("pj-checker", true).await;
    let (company, _) = f.create(&a, "Projetista Fictícia Delta").await;
    f.select(&a, &company).await;
    for p in [&g, &r, &t] {
        f.join_access_company(&a, p, &company).await;
    }
    let pro = f
        .service
        .parties_execute(
            &a.token,
            PartyCommand::CreateProfessional {
                context: PartiesContext {
                    organization_id: f.current_scope(&a).await.organization_id,
                    context_version: f.current_scope(&a).await.context_version,
                },
                professional: ProfessionalInput {
                    name: "Arquiteta Fictícia Souza".into(),
                    council: Some(Council::Cau),
                    registration: "A12345-6".into(),
                    registration_uf: "SC".into(),
                    profession: "Arquiteta".into(),
                    ..ProfessionalInput::default()
                },
            },
            Some(Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await
        .unwrap()
        .state
        .professionals[0]
        .id
        .clone();
    let p = f
        .new_project(&a, "Projeto Fictício Aceites", input("PRJ-200"))
        .await;
    f.grant_project(
        &a,
        &g,
        &p,
        Role::Manager,
        vec![Action::View, Action::ManageProject],
    )
    .await
    .unwrap();
    f.grant_project(
        &a,
        &r,
        &p,
        Role::Approver,
        vec![Action::View, Action::ApproveChange],
    )
    .await
    .unwrap();
    f.grant_project(
        &a,
        &t,
        &p,
        Role::TechnicalResponsible,
        vec![
            Action::View,
            Action::RecordExecution,
            Action::TechnicalAccept,
        ],
    )
    .await
    .unwrap();
    let professional = format!("profissional:{pro}");
    // Escolher um profissional como responsável exige consultar cadastros (revisão 013, I-2).
    f.service
        .parties_execute(
            &a.token,
            PartyCommand::SetCapability {
                context: PartiesContext {
                    organization_id: f.current_scope(&a).await.organization_id,
                    context_version: f.current_scope(&a).await.context_version,
                },
                user_id: g.id.to_string(),
                capability: canteiro_domain::parties::Capability::PartiesView,
                granted: true,
                reason: "Gestor do projeto escolhe profissionais".into(),
            },
            Some(Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await
        .unwrap();
    f.save_draft(
        &g,
        &p,
        0,
        scope(
            vec![
                deliverable(
                    "E-01",
                    &member(&g),
                    &["Planta conferida", "Cortes conferidos"],
                ),
                deliverable("E-02", &member(&t), &["Memorial conferido"]),
                deliverable("E-03", &professional, &["Detalhe conferido"]),
            ],
            "",
        ),
    )
    .await
    .unwrap();
    f.approve(&r, &p).await.unwrap();
    let d = f.detail(&t, &p).await;
    assert!(d.current.as_ref().unwrap().deliverables[2].responsible_without_login);
    // Andamento só com a execução iniciada.
    let e1 = d.current.as_ref().unwrap().deliverables[0].clone();
    let progress = |ctx: ProjectContext, x: &DeliverableView, to: Progress| {
        ProjectCommand::SetDeliverableProgress {
            context: ctx,
            project_id: p.clone(),
            deliverable_id: x.id.clone(),
            expected_version: x.version,
            to,
        }
    };
    error(
        f.pj(&g, progress(f.pjctx(&g).await, &e1, Progress::Deliver))
            .await,
        "project_state",
    );
    // Quem só aprova não inicia a execução.
    error(
        f.pj(
            &r,
            ProjectCommand::StartExecution {
                context: f.pjctx(&r).await,
                project_id: p.clone(),
                expected_version: d.version,
            },
        )
        .await,
        "project_manage_denied",
    );
    f.pj(
        &g,
        ProjectCommand::StartExecution {
            context: f.pjctx(&g).await,
            project_id: p.clone(),
            expected_version: d.version,
        },
    )
    .await
    .unwrap();
    let d = f.detail(&g, &p).await;
    let list = d.current.as_ref().unwrap().deliverables.clone();
    for x in &list {
        f.pj(&g, progress(f.pjctx(&g).await, x, Progress::Deliver))
            .await
            .unwrap();
    }
    let rows = f.project_rows().await;
    let d = f.detail(&t, &p).await;
    let current = d.current.unwrap();
    let decide =
        |ctx: ProjectContext, x: &DeliverableView, accept: bool, checks: Vec<bool>, note: &str| {
            ProjectCommand::DecideDeliverable {
                context: ctx,
                project_id: p.clone(),
                deliverable_id: x.id.clone(),
                expected_version: x.version,
                revision: current.number,
                accept,
                criteria_checks: checks,
                note: note.into(),
            }
        };
    let [e1, e2, e3] = [0, 1, 2].map(|i| current.deliverables[i].clone());
    // A tela sabe quem não decide: o responsável (E-02) e quem registrou a entrega.
    assert!(!e1.own && e2.own && !e3.own);
    assert!(f.detail(&g, &p).await.current.unwrap().deliverables[0].own);
    // Quem registrou a entrega não aceita (g também não tem o ato).
    error(
        f.pj(
            &g,
            decide(f.pjctx(&g).await, &e1, true, vec![true, true], ""),
        )
        .await,
        "project_accept_denied",
    );
    // O responsável pela entrega não aceita a própria.
    error(
        f.pj(&t, decide(f.pjctx(&t).await, &e2, true, vec![true], ""))
            .await,
        "conflict_of_interest",
    );
    // Critério não atendido não aceita; lista de critérios diferente da revisão também não.
    error(
        f.pj(
            &t,
            decide(f.pjctx(&t).await, &e1, true, vec![true, false], ""),
        )
        .await,
        "invalid_input",
    );
    error(
        f.pj(&t, decide(f.pjctx(&t).await, &e1, true, vec![true], ""))
            .await,
        "invalid_input",
    );
    // Revisão diferente da vigente.
    let mut wrong = decide(f.pjctx(&t).await, &e1, true, vec![true, true], "");
    if let ProjectCommand::DecideDeliverable { revision, .. } = &mut wrong {
        *revision = 9;
    }
    error(f.pj(&t, wrong).await, "project_state");
    // Devolução exige motivo.
    error(
        f.pj(&t, decide(f.pjctx(&t).await, &e3, false, vec![false], ""))
            .await,
        "invalid_input",
    );
    assert_eq!(f.project_rows().await, rows);
    // Aceites e devolução válidos; dois aceites simultâneos da mesma entrega: um vale.
    let (c1, c2) = (f.pjctx(&t).await, f.pjctx(&t).await);
    let (x, y) = tokio::join!(
        f.pj(&t, decide(c1, &e1, true, vec![true, true], "")),
        f.pj(&t, decide(c2, &e1, true, vec![true, true], ""))
    );
    assert_eq!(x.is_ok() as u8 + y.is_ok() as u8, 1, "{x:?} {y:?}");
    let ok = if x.is_ok() { x } else { y };
    assert!(ok.unwrap().message.contains("não gera medição"));
    f.pj(
        &t,
        decide(
            f.pjctx(&t).await,
            &e3,
            false,
            vec![false],
            "Faltam cotas no detalhe",
        ),
    )
    .await
    .unwrap();
    let after = f.project_rows().await;
    // Uma decisão de aceite e uma de devolução; nenhum aviso, pedido de alçada ou outro
    // efeito financeiro.
    assert_eq!(after.2, rows.2 + 2);
    assert_eq!((after.3, after.4), (rows.3, rows.4));
    let d = f.detail(&a, &p).await;
    let cur = d.current.unwrap();
    assert_eq!(
        cur.deliverables[0].status,
        Some(DeliverableStatus::Accepted)
    );
    assert!(cur.deliverables[0].decision.contains("revisão 1"));
    assert_eq!(
        cur.deliverables[2].status,
        Some(DeliverableStatus::InProgress)
    );
    assert!(cur.deliverables[2].decision.contains("Faltam cotas"));
    let stored: (String, Option<Uuid>, String) = sqlx::query_as("SELECT decision, responsible_member_id, criteria::text FROM canteiro.project_deliverable_decisions WHERE decision='accepted'")
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(stored.1, Some(g.id));
    assert!(stored.2.contains("Cortes conferidos"));
    // Entrega aceita não muda em nova revisão.
    f.save_draft(&g, &p, 0, {
        let mut c = cur.scope.clone();
        c.change_reason = "Ajuste de critérios".into();
        c.deliverables[0].criteria = vec!["Outro critério".into()];
        c
    })
    .await
    .map(|_| ())
    .expect_err("entrega aceita não muda");
    // Decisão permanente: não se altera nem se exclui.
    assert!(
        sqlx::query("DELETE FROM canteiro.project_deliverable_decisions")
            .execute(&f.admin)
            .await
            .is_err()
    );
    // Encerrar: exige motivo; pendências ficam registradas como estavam.
    let d = f.detail(&g, &p).await;
    error(
        f.pj(
            &g,
            ProjectCommand::CloseProject {
                context: f.pjctx(&g).await,
                project_id: p.clone(),
                expected_version: d.version,
                kind: ClosureKind::Completed,
                reason: "".into(),
            },
        )
        .await,
        "invalid_input",
    );
    let closed = f
        .pj(
            &g,
            ProjectCommand::CloseProject {
                context: f.pjctx(&g).await,
                project_id: p.clone(),
                expected_version: d.version,
                kind: ClosureKind::Completed,
                reason: "Contrato fictício concluído".into(),
            },
        )
        .await
        .unwrap();
    assert!(closed.message.contains("E-02"));
    let d = f.detail(&g, &p).await;
    assert_eq!(d.row.status, ProjectStatus::Closed);
    error(
        f.pj(
            &g,
            ProjectCommand::RecordDecision {
                context: f.pjctx(&g).await,
                project_id: p.clone(),
                summary: "Decisão depois do encerramento".into(),
                decided_on: "2030-05-01".into(),
            },
        )
        .await,
        "project_state",
    );
    f.close().await;
}

impl Fixture {
    async fn search_total(&self, p: &Person, text: &str) -> i64 {
        self.service
            .projects_context(
                &p.token,
                &ProjectQuery {
                    filters: ProjectFilters {
                        text: text.into(),
                        ..ProjectFilters::default()
                    },
                    ..ProjectQuery::default()
                },
            )
            .await
            .unwrap()
            .state
            .total
    }
    async fn grant_of(&self, p: &Person, project: &str, action: Action) -> GrantView {
        self.access(p)
            .await
            .state
            .grants
            .into_iter()
            .find(|g| {
                g.scope_id == project
                    && g.user_id == p.id.to_string()
                    && !g.revoked
                    && g.actions.contains(&action)
            })
            .unwrap()
    }
    async fn delegate(
        &self,
        from: &Person,
        to: &Person,
        project: &str,
        action: Action,
    ) -> Result<AccessResponse, AuthError> {
        let source = self.grant_of(from, project, action).await;
        self.access_command(
            from,
            AccessCommand::Delegate {
                context: self.current_scope(from).await,
                source_grant_id: source.id.clone(),
                source_version: source.version,
                user_email: to.email.clone(),
                actions: vec![Action::View, action],
                max_amount: source.max_amount,
                valid_from: source.valid_from.clone(),
                valid_until: "2098-01-01T00:00:00Z".into(),
                substitution: false,
                reason: DELEGATION_REASON.into(),
            },
        )
        .await
    }
    async fn decide(
        &self,
        p: &Person,
        project: &str,
        code: &str,
        accept: bool,
    ) -> Result<ProjectResponse, AuthError> {
        let current = self.detail(p, project).await.current.unwrap();
        let x = current
            .deliverables
            .iter()
            .find(|d| d.code == code)
            .unwrap();
        self.pj(
            p,
            ProjectCommand::DecideDeliverable {
                context: self.pjctx(p).await,
                project_id: project.into(),
                deliverable_id: x.id.clone(),
                expected_version: x.version,
                revision: current.number,
                accept,
                criteria_checks: vec![accept; x.criteria.len()],
                note: if accept {
                    String::new()
                } else {
                    "Faltam cotas fictícias".into()
                },
            },
        )
        .await
    }
    async fn deliver(&self, p: &Person, project: &str, code: &str) {
        let x = self
            .detail(p, project)
            .await
            .current
            .unwrap()
            .deliverables
            .into_iter()
            .find(|d| d.code == code)
            .unwrap();
        self.pj(
            p,
            ProjectCommand::SetDeliverableProgress {
                context: self.pjctx(p).await,
                project_id: project.into(),
                deliverable_id: x.id,
                expected_version: x.version,
                to: Progress::Deliver,
            },
        )
        .await
        .unwrap();
    }
}

/// Revisão 013, I-1 e I-4: a segregação da aprovação e do aceite vale também por
/// delegação, nos dois sentidos, e por qualquer vínculo da mesma pessoa; mesma chave com
/// outros dados é recusada e a repetição depois da revogação revalida o acesso.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn delegation_never_bypasses_segregation_and_replays_recheck_access() {
    let f = Fixture::new(6).await;
    let a = f.person("pjd-admin", true).await;
    let g = f.person("pjd-holder", true).await;
    let d = f.person("pjd-delegate", true).await;
    let y = f.person("pjd-approval-delegate", true).await;
    let r = f.person("pjd-approver", true).await;
    let t = f.person("pjd-technical", true).await;
    let x = f.person("pjd-accept-delegate", true).await;
    let u = f.person("pjd-independent", true).await;
    let (company, _) = f.create(&a, "Projetista Fictícia Delegações").await;
    f.select(&a, &company).await;
    for p in [&g, &d, &y, &r, &t, &x, &u] {
        f.join_access_company(&a, p, &company).await;
    }
    let p = f
        .new_project(&a, "Projeto Fictício Delegações", input("PRJ-300"))
        .await;
    let manage = vec![Action::View, Action::ManageProject];
    let approve = vec![Action::View, Action::ApproveChange];
    f.grant_project(&a, &g, &p, Role::Manager, manage.clone())
        .await
        .unwrap();
    f.grant_project(&a, &g, &p, Role::Approver, approve.clone())
        .await
        .unwrap();
    f.grant_project(&a, &d, &p, Role::Approver, approve.clone())
        .await
        .unwrap();
    f.grant_project(&a, &r, &p, Role::Approver, approve.clone())
        .await
        .unwrap();
    f.grant_project(
        &a,
        &t,
        &p,
        Role::TechnicalResponsible,
        vec![
            Action::View,
            Action::RecordExecution,
            Action::TechnicalAccept,
        ],
    )
    .await
    .unwrap();
    // g delega Gerir projeto a d; d edita.
    f.delegate(&g, &d, &p, Action::ManageProject).await.unwrap();
    f.save_draft(
        &d,
        &p,
        0,
        scope(
            vec![
                deliverable("E-01", &member(&t), &["Planta conferida"]),
                // Responsável sem ligação com g, d ou quem decide: a recusa de g no aceite
                // de E-02 vem só da delegação a quem entregou (revisão 014, N-1 da 013).
                deliverable("E-02", &member(&r), &["Memorial conferido"]),
            ],
            "",
        ),
    )
    .await
    .unwrap();
    // Quem concedeu Gerir projeto a quem editou não aprova.
    error(f.approve(&g, &p).await, "conflict_of_interest");
    // Quem recebeu Aprovar alteração de quem editou também não.
    f.delegate(&d, &y, &p, Action::ApproveChange).await.unwrap();
    error(f.approve(&y, &p).await, "conflict_of_interest");
    let draft = f.detail(&r, &p).await.draft.unwrap();
    let command = |version: i64, ctx: ProjectContext| ProjectCommand::ApproveScope {
        context: ctx,
        project_id: p.clone(),
        revision: draft.number,
        draft_version: version,
    };
    let key = Uuid::new_v4();
    f.pj_keyed(&r, command(draft.version, f.pjctx(&r).await), key)
        .await
        .unwrap();
    // Mesma chave com outros dados: recusada sem gravar; com os mesmos, repetida.
    error(
        f.pj_keyed(&r, command(draft.version + 7, f.pjctx(&r).await), key)
            .await,
        "operation_key_reused",
    );
    assert!(
        f.pj_keyed(&r, command(draft.version, f.pjctx(&r).await), key)
            .await
            .unwrap()
            .replayed
    );
    // Repetição depois de revogar o Consultar de quem aprovou: a mesma recusa de quem
    // não vê o projeto, sem devolver o resultado guardado.
    let replay = command(draft.version, f.pjctx(&r).await);
    for grant in f
        .access(&a)
        .await
        .state
        .grants
        .into_iter()
        .filter(|x| x.scope_id == p && x.user_id == r.id.to_string() && !x.revoked)
    {
        f.access_command(
            &a,
            AccessCommand::RevokeGrant {
                context: f.current_scope(&a).await,
                grant_id: grant.id,
                grant_version: grant.version,
            },
        )
        .await
        .unwrap();
    }
    error(f.pj_keyed(&r, replay, key).await, "project_unavailable");

    // Aceite: t registra e tem Dar aceite técnico; a recusa vem da segregação.
    let dm = f.detail(&d, &p).await;
    f.pj(
        &d,
        ProjectCommand::StartExecution {
            context: f.pjctx(&d).await,
            project_id: p.clone(),
            expected_version: dm.version,
        },
    )
    .await
    .unwrap();
    f.deliver(&t, &p, "E-01").await;
    error(f.decide(&t, &p, "E-01", true).await, "conflict_of_interest");
    // Também por um segundo vínculo da mesma pessoa.
    f.grant_project(
        &a,
        &t,
        &p,
        Role::TechnicalResponsible,
        vec![Action::View, Action::TechnicalAccept],
    )
    .await
    .unwrap();
    error(f.decide(&t, &p, "E-01", true).await, "conflict_of_interest");
    // Quem recebeu de t o ato de aceite não aceita o que t entregou.
    f.delegate(&t, &x, &p, Action::TechnicalAccept)
        .await
        .unwrap();
    error(
        f.decide(&x, &p, "E-01", false).await,
        "conflict_of_interest",
    );
    // d registra E-02 com o Gerir projeto que recebeu de g: g não aceita.
    f.grant_project(
        &a,
        &g,
        &p,
        Role::TechnicalResponsible,
        vec![Action::View, Action::TechnicalAccept],
    )
    .await
    .unwrap();
    f.deliver(&d, &p, "E-02").await;
    error(f.decide(&g, &p, "E-02", true).await, "conflict_of_interest");
    // Uma pessoa sem ligação aceita.
    f.grant_project(
        &a,
        &u,
        &p,
        Role::TechnicalResponsible,
        vec![Action::View, Action::TechnicalAccept],
    )
    .await
    .unwrap();
    f.decide(&u, &p, "E-01", true).await.unwrap();
    f.decide(&u, &p, "E-02", false).await.unwrap();
    f.close().await;
}

/// Revisão 013, I-2, M-1, M-3, M-4 e M-5: listas de pessoas e cadastros restritas a quem
/// gere, e-mails de quem editou e decidiu só para quem gere, aprova ou aceita, rascunho
/// descartado fora do alcance de quem só consulta, empreendimento só entre os oferecidos e
/// busca pelo nome da obra só com a obra no acesso.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn people_lists_emails_discarded_drafts_and_enterprises_are_restricted() {
    let f = Fixture::new(6).await;
    let a = f.person("pjl-admin", true).await;
    let g = f.person("pjl-manager", true).await;
    let r = f.person("pjl-approver", true).await;
    let v = f.person("pjl-viewer", true).await;
    let o = f.person("pjl-outsider", true).await;
    let (company, _) = f.create(&a, "Projetista Fictícia Listas").await;
    f.select(&a, &company).await;
    for p in [&g, &r, &v, &o] {
        f.join_access_company(&a, p, &company).await;
    }
    let tenant = Uuid::parse_str(&company).unwrap();
    let enterprise = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro.enterprises(tenant_id,id,title,created_by,updated_by) VALUES($1,$2,'Empreendimento Fictício Reservado',$3,$3)")
        .bind(tenant).bind(enterprise).bind(a.id).execute(&f.admin).await.unwrap();
    let work = f.access_scope(&a, "Obra Fictícia Bloco Leste", None).await;
    let p = f
        .new_project(
            &a,
            "Projeto Fictício Torre",
            ProjectInput {
                work_id: work.clone(),
                ..input("PRJ-400")
            },
        )
        .await;
    f.grant_project(
        &a,
        &g,
        &p,
        Role::Manager,
        vec![Action::View, Action::ManageProject],
    )
    .await
    .unwrap();
    f.grant_project(
        &a,
        &r,
        &p,
        Role::Approver,
        vec![Action::View, Action::ApproveChange],
    )
    .await
    .unwrap();
    f.grant_project(&a, &v, &p, Role::Viewer, vec![Action::View])
        .await
        .unwrap();
    // O administrador também gere este projeto, por vínculo próprio.
    f.grant_project(
        &a,
        &a,
        &p,
        Role::Manager,
        vec![Action::View, Action::ManageProject],
    )
    .await
    .unwrap();
    // O administrador recebe todos os membros; quem só gere, só quem consulta o projeto.
    let all = f.projects(&a, Some(&p)).await.unwrap();
    assert!(all.responsibles.iter().any(|c| c.label == o.email));
    let managed = f.projects(&g, Some(&p)).await.unwrap();
    let labels: Vec<_> = managed
        .responsibles
        .iter()
        .map(|c| c.label.clone())
        .collect();
    assert!(
        labels.contains(&v.email) && labels.contains(&r.email),
        "{labels:?}"
    );
    assert!(!labels.contains(&o.email), "{labels:?}");
    assert!(managed.parties.is_empty() && managed.enterprises.is_empty());
    // Responsável fora da lista oferecida é recusado.
    error(
        f.save_draft(
            &g,
            &p,
            0,
            scope(vec![deliverable("E-01", &member(&o), &["Critério"])], ""),
        )
        .await,
        "invalid_input",
    );
    // Empreendimento que não foi oferecido: recusado.
    let d = f.detail(&g, &p).await;
    error(
        f.pj(
            &g,
            ProjectCommand::UpdateProject {
                context: f.pjctx(&g).await,
                project_id: p.clone(),
                expected_version: d.version,
                project: ProjectInput {
                    enterprise_id: enterprise.to_string(),
                    ..d.input.clone()
                },
            },
        )
        .await,
        "invalid_input",
    );
    // Vinculado pelo administrador, o identificador não sai a quem não vê o empreendimento
    // e a gravação do gestor mantém o vínculo.
    let ad = f.detail(&a, &p).await;
    f.pj(
        &a,
        ProjectCommand::UpdateProject {
            context: f.pjctx(&a).await,
            project_id: p.clone(),
            expected_version: ad.version,
            project: ProjectInput {
                enterprise_id: enterprise.to_string(),
                ..ad.input.clone()
            },
        },
    )
    .await
    .unwrap();
    let d = f.detail(&g, &p).await;
    assert!(d.input.enterprise_id.is_empty());
    assert_eq!(d.enterprise, "Empreendimento fora do seu acesso");
    f.pj(
        &g,
        ProjectCommand::UpdateProject {
            context: f.pjctx(&g).await,
            project_id: p.clone(),
            expected_version: d.version,
            project: ProjectInput {
                objective: "Objetivo revisto".into(),
                ..d.input.clone()
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(
        f.detail(&a, &p).await.input.enterprise_id,
        enterprise.to_string()
    );
    // Rascunho aprovado: quem só consulta não vê e-mails de quem editou e aprovou.
    f.save_draft(
        &g,
        &p,
        0,
        scope(vec![deliverable("E-01", &member(&v), &["Critério"])], ""),
    )
    .await
    .unwrap();
    f.approve(&r, &p).await.unwrap();
    let seen = f.detail(&v, &p).await;
    let current = seen.current.unwrap();
    assert!(current.editors.is_empty());
    assert!(!current.summary.contains(&r.email), "{}", current.summary);
    assert!(seen.decisions.iter().all(|x| !x.author.contains('@')));
    let managed = f.detail(&g, &p).await.current.unwrap();
    assert_eq!(managed.editors, std::slice::from_ref(&g.email));
    assert!(managed.summary.contains(&r.email));
    // Rascunho descartado: fora do alcance de quem só consulta.
    f.save_draft(&g, &p, 0, scope(vec![], "Rascunho interno fictício"))
        .await
        .unwrap();
    let draft = f.detail(&g, &p).await.draft.unwrap();
    f.pj(
        &g,
        ProjectCommand::DiscardScopeDraft {
            context: f.pjctx(&g).await,
            project_id: p.clone(),
            revision: draft.number,
            draft_version: draft.version,
            reason: "Descartado em reunião interna".into(),
        },
    )
    .await
    .unwrap();
    let query = ProjectQuery {
        project: Some(p.clone()),
        revision: Some(draft.number),
        ..ProjectQuery::default()
    };
    let hidden = f
        .service
        .projects_context(&v.token, &query)
        .await
        .unwrap()
        .state
        .detail
        .unwrap();
    assert!(hidden.viewed.is_none() && hidden.revisions.is_empty());
    let open = f
        .service
        .projects_context(&g.token, &query)
        .await
        .unwrap()
        .state
        .detail
        .unwrap();
    assert!(open.viewed.is_some() && open.revisions.len() == 1);
    // Busca pelo nome da obra: zero sem a obra no acesso, um depois de concedê-la.
    assert_eq!(f.projects(&v, None).await.unwrap().total, 1);
    assert_eq!(f.search_total(&v, "Leste").await, 0);
    f.grant_project(&a, &v, &work, Role::Viewer, vec![Action::View])
        .await
        .unwrap();
    assert_eq!(f.search_total(&v, "Leste").await, 1);
    f.close().await;
}
