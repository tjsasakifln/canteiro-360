//! Issue 14: ART, RRT, licenças e obrigações técnicas com base isolada, documentos reais
//! e papéis reais. Cobre os quatro critérios de aceite, empresa errada, acesso direto por
//! identificador, versão antiga, duplicidade, arquivo reutilizado, chave repetida,
//! repetição depois de perder o acesso, segregação por delegação e concorrência.
use super::*;
use canteiro_contracts::parties::{PartiesContext, PartyCommand, ProfessionalInput};
use canteiro_contracts::technical::*;
use canteiro_domain::parties::{Capability, Council};
use canteiro_domain::technical::{
    Activity, BasisKind, ExceptionStatus, Gate, Origin, RecordKind, RecordStatus, Relation,
    Requirement,
};

fn shift(day: &str, days: i64) -> String {
    (chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap() + chrono::Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

fn refused_tc<T: std::fmt::Debug>(result: Result<T, AuthError>, code: &str) -> AuthError {
    match result {
        Err(e) => {
            assert_eq!(e.code(), code, "{e:?}");
            assert!(!e.message().contains("canteiro."), "{e:?}");
            assert!(!e.message().contains('\u{2014}') && !e.message().contains('\u{2013}'));
            e
        }
        Ok(v) => panic!("a operação deveria ser recusada com {code}: {v:?}"),
    }
}

impl Fixture {
    async fn tcctx(&self, p: &Person) -> TechnicalContext {
        let s = self.current_scope(p).await;
        TechnicalContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn tc_state(
        &self,
        p: &Person,
        scope: Option<&str>,
        on: Option<&str>,
        gate: Option<Gate>,
    ) -> Result<TechnicalState, AuthError> {
        self.service
            .technical_context(
                &p.token,
                &TechnicalQuery {
                    scope: scope.map(str::to_owned),
                    on: on.map(str::to_owned),
                    gate,
                },
            )
            .await
            .map(|r| r.state)
    }
    async fn tc_detail(
        &self,
        p: &Person,
        scope: &str,
        on: Option<&str>,
        gate: Option<Gate>,
    ) -> TechnicalDetail {
        self.tc_state(p, Some(scope), on, gate)
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn tc(
        &self,
        p: &Person,
        command: TechnicalCommand,
    ) -> Result<TechnicalResponse, AuthError> {
        self.tc_keyed(p, command, Uuid::new_v4()).await
    }
    async fn tc_keyed(
        &self,
        p: &Person,
        command: TechnicalCommand,
        key: Uuid,
    ) -> Result<TechnicalResponse, AuthError> {
        self.service
            .technical_execute(&p.token, command, Some(key), &TechnicalQuery::default())
            .await
    }
    async fn grant_tc(
        &self,
        owner: &Person,
        person: &Person,
        scope: &str,
        role: Role,
        actions: Vec<Action>,
    ) -> GrantView {
        self.access_command(
            owner,
            AccessCommand::Grant {
                context: self.current_scope(owner).await,
                scope_id: scope.into(),
                user_email: person.email.clone(),
                role,
                actions: actions.clone(),
                max_amount: money("0"),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await
        .unwrap()
        .state
        .grants
        .into_iter()
        .find(|g| {
            g.scope_id == scope
                && g.user_id == person.id.to_string()
                && g.actions == actions
                && !g.revoked
        })
        .unwrap()
    }
    async fn registry(&self, owner: &Person, person: &Person) {
        let s = self.current_scope(owner).await;
        self.service
            .parties_execute(
                &owner.token,
                PartyCommand::SetCapability {
                    context: PartiesContext {
                        organization_id: s.organization_id,
                        context_version: s.context_version,
                    },
                    user_id: person.id.to_string(),
                    capability: Capability::PartiesView,
                    granted: true,
                    reason: "Escolhe profissionais das obrigações técnicas".into(),
                },
                Some(Uuid::new_v4()),
                &PartiesQuery::default(),
            )
            .await
            .unwrap();
    }
    async fn engineer(
        &self,
        owner: &Person,
        name: &str,
        council: Council,
        registration: &str,
    ) -> String {
        let s = self.current_scope(owner).await;
        self.service
            .parties_execute(
                &owner.token,
                PartyCommand::CreateProfessional {
                    context: PartiesContext {
                        organization_id: s.organization_id,
                        context_version: s.context_version,
                    },
                    professional: ProfessionalInput {
                        name: name.into(),
                        council: Some(council),
                        registration: registration.into(),
                        registration_uf: "SC".into(),
                        profession: "Engenharia civil".into(),
                        ..ProfessionalInput::default()
                    },
                },
                Some(Uuid::new_v4()),
                &PartiesQuery::default(),
            )
            .await
            .unwrap()
            .state
            .professionals
            .into_iter()
            .find(|p| p.name == name)
            .unwrap()
            .id
    }
    /// Envia um PDF aceito na referência e devolve a versão.
    async fn technical_pdf(
        &self,
        p: &Person,
        files: &DocumentFiles,
        scope: &str,
        text: &str,
    ) -> String {
        let versions = |docs: Vec<canteiro_contracts::documents::DocumentSummary>| -> Vec<String> {
            docs.into_iter().map(|d| d.current_version_id).collect()
        };
        let before = versions(self.docs(p, Some(scope), None).await.state.documents);
        let (_, outcome) = self.send(p, files, pdf_send(scope, text)).await.unwrap();
        assert!(matches!(outcome.settled, Settled::Accepted { .. }));
        versions(self.docs(p, Some(scope), None).await.state.documents)
            .into_iter()
            .find(|v| !before.contains(v))
            .unwrap()
    }
    #[allow(clippy::too_many_arguments)]
    async fn record(
        &self,
        p: &Person,
        scope: &str,
        kind: RecordKind,
        number: &str,
        professional: &str,
        activities: &[Activity],
        from: &str,
        until: &str,
        document: &str,
    ) -> Result<TechnicalResponse, AuthError> {
        self.tc(
            p,
            TechnicalCommand::CreateRecord {
                context: self.tcctx(p).await,
                scope_id: scope.into(),
                record: RecordInput {
                    kind: Some(kind),
                    number: number.into(),
                    council_uf: if kind.professional() {
                        "SC".into()
                    } else {
                        String::new()
                    },
                    professional_id: professional.into(),
                    issuer: if kind.professional() {
                        String::new()
                    } else {
                        "Prefeitura Fictícia".into()
                    },
                    activities: activities.to_vec(),
                    valid_from: from.into(),
                    valid_until: until.into(),
                    document_version_id: document.into(),
                    ..RecordInput::default()
                },
            },
        )
        .await
    }
    async fn obligation(
        &self,
        p: &Person,
        scope: &str,
        requirement: Requirement,
        activity: Activity,
        gate: Gate,
    ) -> String {
        self.tc(
            p,
            TechnicalCommand::DefineObligation {
                context: self.tcctx(p).await,
                scope_id: scope.into(),
                obligation: ObligationInput {
                    requirement: Some(requirement),
                    activity: Some(activity),
                    gate: Some(gate),
                    origin: Some(Origin::InternalPolicy),
                    source_location: "Política técnica fictícia, item 4.2".into(),
                    ..ObligationInput::default()
                },
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn designate(
        &self,
        p: &Person,
        scope: &str,
        professional: &str,
        activity: Activity,
        starts: &str,
    ) -> Result<TechnicalResponse, AuthError> {
        self.tc(
            p,
            TechnicalCommand::Designate {
                context: self.tcctx(p).await,
                scope_id: scope.into(),
                designation: DesignationInput {
                    professional_id: professional.into(),
                    activity: Some(activity),
                    position: "Engenheiro responsável".into(),
                    starts_on: starts.into(),
                    ..DesignationInput::default()
                },
            },
        )
        .await
    }
    async fn ask_exception(
        &self,
        p: &Person,
        scope: &str,
        obligation: &str,
        basis: BasisKind,
        source: &str,
        justification: &str,
    ) -> Result<TechnicalResponse, AuthError> {
        let version = self
            .tc_detail(p, scope, None, None)
            .await
            .obligations
            .into_iter()
            .find(|o| o.id == obligation)
            .unwrap()
            .version;
        self.tc(
            p,
            TechnicalCommand::RequestException {
                context: self.tcctx(p).await,
                scope_id: scope.into(),
                exception: ExceptionInput {
                    obligation_id: obligation.into(),
                    obligation_version: version,
                    basis_kind: Some(basis),
                    basis_source_code: source.into(),
                    basis_location: if source.is_empty() {
                        String::new()
                    } else {
                        "pp. 1-2".into()
                    },
                    justification: justification.into(),
                    ..ExceptionInput::default()
                },
            },
        )
        .await
    }
    async fn decide_exception(
        &self,
        p: &Person,
        scope: &str,
        exception: &str,
        approve: bool,
    ) -> Result<TechnicalResponse, AuthError> {
        let version = self
            .tc_detail(p, scope, None, None)
            .await
            .exceptions
            .into_iter()
            .find(|e| e.id == exception)
            .unwrap()
            .version;
        self.tc(
            p,
            TechnicalCommand::DecideException {
                context: self.tcctx(p).await,
                scope_id: scope.into(),
                exception_id: exception.into(),
                expected_version: version,
                approve,
                note: if approve {
                    String::new()
                } else {
                    "Fundamento insuficiente para a atividade".into()
                },
            },
        )
        .await
    }
    async fn technical_rows(&self) -> (i64, i64, i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM canteiro.technical_records),(SELECT count(*) FROM canteiro.technical_designations),(SELECT count(*) FROM canteiro.technical_exceptions),(SELECT count(*) FROM canteiro.audit_events WHERE action LIKE 'technical_%')")
            .fetch_one(&self.admin).await.unwrap()
    }
}

const GOOD: &str = "A fiscalização desta obra é feita pela equipe própria do contratante, sem profissional externo, conforme a política técnica da empresa.";

fn pending_of<'a>(d: &'a TechnicalDetail, obligation: &str) -> &'a PendingRow {
    d.pending
        .iter()
        .find(|p| p.obligation_id == obligation)
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn technical_criteria_activity_designation_sicop_and_substitution() {
    let f = Fixture::new(6).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let a = f.person("tc-admin", true).await;
    let g = f.person("tc-gestor", true).await;
    let v = f.person("tc-consulta", true).await;
    let (company, _) = f.create(&a, "Construtora Técnica Fictícia").await;
    f.select(&a, &company).await;
    for p in [&g, &v] {
        f.join_access_company(&a, p, &company).await;
    }
    let work = f.access_scope(&a, "Obra Fictícia Técnica", None).await;
    f.grant_tc(
        &a,
        &g,
        &work,
        Role::Manager,
        vec![
            Action::View,
            Action::AttachDocument,
            Action::ManageTechnical,
        ],
    )
    .await;
    f.grant_tc(&a, &v, &work, Role::Viewer, vec![Action::View])
        .await;
    let pro = f
        .engineer(&a, "Engenheira Fictícia Lima", Council::Crea, "SC123456")
        .await;
    let arch = f
        .engineer(&a, "Arquiteto Fictício Reis", Council::Cau, "A99887-7")
        .await;
    let state = f.tc_state(&g, Some(&work), None, None).await.unwrap();
    let today = state.today.clone();
    // Sem a capacidade de cadastros, o gestor não recebe nem escolhe profissionais.
    assert!(state.detail.as_ref().unwrap().professionals.is_empty());
    refused_tc(
        f.designate(&g, &work, &pro, Activity::Budget, "2026-01-01")
            .await,
        "technical_registry_denied",
    );
    f.registry(&a, &g).await;
    assert_eq!(
        f.tc_detail(&g, &work, None, None).await.professionals.len(),
        2
    );

    let doc1 = f
        .technical_pdf(&g, files, &work, "ART de orcamento ficticia")
        .await;
    let doc2 = f
        .technical_pdf(&g, files, &work, "ART de execucao ficticia")
        .await;
    let doc3 = f.technical_pdf(&g, files, &work, "Licenca ficticia").await;
    let doc4 = f
        .technical_pdf(&g, files, &work, "Licenca renovada ficticia")
        .await;

    // Critério 1: ART de orçamento não satisfaz a exigência de execução.
    let start = f
        .obligation(
            &g,
            &work,
            Requirement::ArtOrRrt,
            Activity::Execution,
            Gate::ExecutionStart,
        )
        .await;
    f.designate(&g, &work, &pro, Activity::Budget, "2026-01-01")
        .await
        .unwrap();
    f.designate(&g, &work, &pro, Activity::Execution, "2026-01-01")
        .await
        .unwrap();
    let budget_art = f
        .record(
            &g,
            &work,
            RecordKind::Art,
            "SC2026/0004321-1",
            &pro,
            &[Activity::Budget],
            "2026-01-01",
            "",
            &doc1,
        )
        .await
        .unwrap();
    assert!(
        budget_art.message.contains("não é consulta ao conselho"),
        "{}",
        budget_art.message
    );
    let d = f
        .tc_detail(&g, &work, None, Some(Gate::ExecutionStart))
        .await;
    let row = pending_of(&d, &start);
    assert_eq!(row.state, "pending");
    assert!(
        row.missing
            .iter()
            .any(|m| m.contains("orçamento") && m.contains("uma atividade não substitui a outra")),
        "{:?}",
        row.missing
    );
    assert!(
        row.resolver.contains("Gerir obrigações técnicas") && row.resolver.contains(&g.email),
        "{}",
        row.resolver
    );
    assert!(d.gate_summary.contains("bloqueado"), "{}", d.gate_summary);
    // Quem só consulta vê o que falta, sem e-mails nem listas de escolha.
    let seen = f
        .tc_detail(&v, &work, None, Some(Gate::ExecutionStart))
        .await;
    assert!(!pending_of(&seen, &start).resolver.contains('@'));
    assert!(seen.professionals.is_empty() && seen.documents.is_empty() && seen.parties.is_empty());
    assert!(
        seen.designations
            .iter()
            .all(|x| !x.recorded_by.contains('@'))
    );
    assert!(!seen.abilities.manage && !seen.abilities.approve);
    refused_tc(
        f.record(
            &v,
            &work,
            RecordKind::License,
            "LIC-2026-0451",
            "",
            &[Activity::Execution],
            "2026-01-01",
            "",
            "",
        )
        .await,
        "technical_manage_denied",
    );

    // Documento fictício: número de teste, número repetido e arquivo de outro número.
    let rows = f.technical_rows().await;
    for number in ["0000000", "123456", "TESTE-01", "ART 0000000001"] {
        refused_tc(
            f.record(
                &g,
                &work,
                RecordKind::Art,
                number,
                &pro,
                &[Activity::Execution],
                "2026-01-01",
                "",
                "",
            )
            .await,
            "invalid_input",
        );
    }
    refused_tc(
        f.record(
            &g,
            &work,
            RecordKind::Art,
            "SC20260004321-1",
            &pro,
            &[Activity::Execution],
            "2026-01-01",
            "",
            "",
        )
        .await,
        "technical_duplicate",
    );
    refused_tc(
        f.record(
            &g,
            &work,
            RecordKind::Art,
            "SC2026/0007777-2",
            &pro,
            &[Activity::Execution],
            "2026-01-01",
            "",
            &doc1,
        )
        .await,
        "technical_document_reused",
    );
    // RRT exige profissional do CAU; ART, do CREA.
    refused_tc(
        f.record(
            &g,
            &work,
            RecordKind::Rrt,
            "RRT-0008888-1",
            &pro,
            &[Activity::Execution],
            "2026-01-01",
            "",
            "",
        )
        .await,
        "invalid_input",
    );
    refused_tc(
        f.record(
            &g,
            &work,
            RecordKind::Art,
            "SC2026/0008888-3",
            &arch,
            &[Activity::Execution],
            "2026-01-01",
            "",
            "",
        )
        .await,
        "invalid_input",
    );
    assert_eq!(f.technical_rows().await, rows, "recusas não gravam nada");

    let exec = f
        .record(
            &g,
            &work,
            RecordKind::Art,
            "SC2026/0005555-5",
            &pro,
            &[Activity::Execution],
            "2026-01-01",
            "",
            "",
        )
        .await
        .unwrap();
    let exec_id = exec.subject.unwrap();
    // Sem documento anexado, o registro não comprova.
    let row = pending_of(
        &f.tc_detail(&g, &work, None, Some(Gate::ExecutionStart))
            .await,
        &start,
    )
    .clone();
    assert!(
        row.missing.iter().any(|m| m.contains("sem o documento")),
        "{:?}",
        row.missing
    );
    f.tc(
        &g,
        TechnicalCommand::AttachDocument {
            context: f.tcctx(&g).await,
            scope_id: work.clone(),
            record_id: exec_id.clone(),
            expected_version: 1,
            document_version_id: doc2.clone(),
        },
    )
    .await
    .unwrap();
    // Versão antiga é recusada.
    refused_tc(
        f.tc(
            &g,
            TechnicalCommand::AttachDocument {
                context: f.tcctx(&g).await,
                scope_id: work.clone(),
                record_id: exec_id.clone(),
                expected_version: 1,
                document_version_id: doc3.clone(),
            },
        )
        .await,
        "version_conflict",
    );
    let d = f
        .tc_detail(&g, &work, Some(&today), Some(Gate::ExecutionStart))
        .await;
    assert_eq!(pending_of(&d, &start).state, "satisfied");
    assert!(
        pending_of(&d, &start)
            .satisfied_by
            .contains("SC2026/0005555-5")
    );
    // Relatório ORC24: responsável técnico separado de quem digitou.
    let report = d.report.iter().find(|r| r.activity == "Orçamento").unwrap();
    assert_eq!(report.professional, "Engenheira Fictícia Lima");
    assert!(report.records.contains("SC2026/0004321-1"));
    assert_eq!(report.recorded_by, g.email);

    // Critério 2: atuação expirada não compõe evento futuro sem novo vínculo.
    let designation = d
        .designations
        .iter()
        .find(|x| x.activity == "Execução" && x.open)
        .unwrap()
        .clone();
    refused_tc(
        f.tc(
            &g,
            TechnicalCommand::EndDesignation {
                context: f.tcctx(&g).await,
                scope_id: work.clone(),
                designation_id: designation.id.clone(),
                expected_version: designation.version,
                ends_on: shift(&today, -1),
                reason: "Troca de responsável".into(),
            },
        )
        .await,
        "invalid_input",
    );
    f.tc(
        &g,
        TechnicalCommand::EndDesignation {
            context: f.tcctx(&g).await,
            scope_id: work.clone(),
            designation_id: designation.id.clone(),
            expected_version: designation.version,
            ends_on: today.clone(),
            reason: "Troca de responsável".into(),
        },
    )
    .await
    .unwrap();
    let tomorrow = shift(&today, 1);
    let d = f
        .tc_detail(&g, &work, Some(&tomorrow), Some(Gate::ExecutionStart))
        .await;
    let row = pending_of(&d, &start);
    assert_eq!(row.state, "pending");
    assert!(
        row.missing.iter().any(|m| m.contains("terminou")),
        "{:?}",
        row.missing
    );
    assert_eq!(
        pending_of(
            &f.tc_detail(&g, &work, Some(&today), Some(Gate::ExecutionStart))
                .await,
            &start
        )
        .state,
        "satisfied"
    );
    f.designate(&g, &work, &pro, Activity::Execution, &shift(&today, 5))
        .await
        .unwrap();
    assert_eq!(
        pending_of(
            &f.tc_detail(
                &g,
                &work,
                Some(&shift(&today, 3)),
                Some(Gate::ExecutionStart)
            )
            .await,
            &start
        )
        .state,
        "pending"
    );
    assert_eq!(
        pending_of(
            &f.tc_detail(
                &g,
                &work,
                Some(&shift(&today, 10)),
                Some(Gate::ExecutionStart)
            )
            .await,
            &start
        )
        .state,
        "satisfied"
    );
    refused_tc(
        f.designate(&g, &work, &pro, Activity::Execution, &shift(&today, 6))
            .await,
        "technical_duplicate",
    );

    // Critério 3: a ausência do campo no formulário do SICOP não é dispensa legal.
    let supervision = f
        .obligation(
            &g,
            &work,
            Requirement::ArtOrRrt,
            Activity::Supervision,
            Gate::Measurement,
        )
        .await;
    let e = refused_tc(
        f.ask_exception(
            &g,
            &work,
            &supervision,
            BasisKind::LegalNotApplicable,
            "SIC-012",
            GOOD,
        )
        .await,
        "invalid_input",
    );
    assert!(
        e.message().contains("SICOP") && e.message().contains("não dispensa"),
        "{}",
        e.message()
    );
    refused_tc(
        f.ask_exception(
            &g,
            &work,
            &supervision,
            BasisKind::PrivateException,
            "SIC-048",
            GOOD,
        )
        .await,
        "invalid_input",
    );
    refused_tc(
        f.ask_exception(
            &g,
            &work,
            &supervision,
            BasisKind::PrivateException,
            "",
            "Não se aplica. Dispensado conforme SICOP, isento.",
        )
        .await,
        "invalid_input",
    );
    let requested = f
        .ask_exception(
            &g,
            &work,
            &supervision,
            BasisKind::PrivateException,
            "",
            GOOD,
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    refused_tc(
        f.ask_exception(
            &g,
            &work,
            &supervision,
            BasisKind::PrivateException,
            "",
            GOOD,
        )
        .await,
        "technical_duplicate",
    );
    // Quem gere não decide.
    refused_tc(
        f.decide_exception(&g, &work, &requested, true).await,
        "technical_approve_denied",
    );
    let d = f.tc_detail(&v, &work, None, None).await;
    assert_eq!(
        pending_of(&d, &supervision).state,
        "pending",
        "pedido sem decisão não dispensa"
    );
    let sources = f.tc_state(&v, None, None, None).await.unwrap().sources;
    assert!(
        sources
            .iter()
            .filter(|s| s.code.starts_with("SIC-"))
            .all(|s| !s.legal_basis)
    );
    assert!(
        sources
            .iter()
            .filter(|s| s.code.starts_with("CONFEA") || s.code.starts_with("CAU"))
            .all(|s| !s.verified)
    );

    // Critério 4: substituição conserva vigência e responsável do anterior.
    let license = f
        .obligation(
            &g,
            &work,
            Requirement::License,
            Activity::Execution,
            Gate::Measurement,
        )
        .await;
    let l1 = f
        .record(
            &g,
            &work,
            RecordKind::License,
            "LIC-2026-0451",
            "",
            &[Activity::Execution],
            "2026-01-01",
            &shift(&today, 20),
            &doc3,
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let l2 = f
        .record(
            &g,
            &work,
            RecordKind::License,
            "LIC-2026-0452",
            "",
            &[Activity::Execution],
            &today,
            &shift(&today, 400),
            &doc4,
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let effective = shift(&today, 2);
    f.tc(
        &g,
        TechnicalCommand::RelateRecords {
            context: f.tcctx(&g).await,
            scope_id: work.clone(),
            from_record: l2.clone(),
            to_record: l1.clone(),
            relation: Relation::Substitutes,
            effective_on: effective.clone(),
            reason: "Licença renovada pela prefeitura fictícia".into(),
        },
    )
    .await
    .unwrap();
    refused_tc(
        f.tc(
            &g,
            TechnicalCommand::RelateRecords {
                context: f.tcctx(&g).await,
                scope_id: work.clone(),
                from_record: l2.clone(),
                to_record: l1.clone(),
                relation: Relation::Substitutes,
                effective_on: shift(&today, 3),
                reason: "Licença renovada pela prefeitura fictícia".into(),
            },
        )
        .await,
        "technical_duplicate",
    );
    let before = f
        .tc_detail(&g, &work, Some(&shift(&today, 1)), Some(Gate::Measurement))
        .await;
    assert!(
        pending_of(&before, &license)
            .satisfied_by
            .contains("LIC-2026-0451")
    );
    let after = f
        .tc_detail(&g, &work, Some(&shift(&today, 3)), Some(Gate::Measurement))
        .await;
    assert!(
        pending_of(&after, &license)
            .satisfied_by
            .contains("LIC-2026-0452")
    );
    let old = after.records.iter().find(|r| r.id == l1).unwrap();
    assert_eq!(old.status, RecordStatus::Active);
    assert!(old.period.contains("01/01/2026"), "{}", old.period);
    assert!(
        old.notes
            .iter()
            .any(|n| n.contains("Substituído por") && n.contains("LIC-2026-0452")),
        "{:?}",
        old.notes
    );
    assert!(
        after.alerts.iter().any(|a| a.contains("substitui")),
        "{:?}",
        after.alerts
    );
    // Invalidar reabre a pendência e não apaga o registro.
    let version = after.records.iter().find(|r| r.id == l2).unwrap().version;
    refused_tc(
        f.tc(
            &g,
            TechnicalCommand::InvalidateRecord {
                context: f.tcctx(&g).await,
                scope_id: work.clone(),
                record_id: l2.clone(),
                expected_version: version,
                reason: "errado".into(),
            },
        )
        .await,
        "invalid_input",
    );
    f.tc(
        &g,
        TechnicalCommand::InvalidateRecord {
            context: f.tcctx(&g).await,
            scope_id: work.clone(),
            record_id: l2.clone(),
            expected_version: version,
            reason: "Número digitado não corresponde ao documento da prefeitura".into(),
        },
    )
    .await
    .unwrap();
    let after = f
        .tc_detail(&g, &work, Some(&shift(&today, 3)), Some(Gate::Measurement))
        .await;
    assert_eq!(pending_of(&after, &license).state, "pending");
    assert_eq!(
        after.records.iter().find(|r| r.id == l2).unwrap().status,
        RecordStatus::Invalidated
    );
    // Ao finalizar o orçamento, a ART da aprovação aparece como aviso (ORC25).
    let approve = f
        .obligation(
            &g,
            &work,
            Requirement::Rrt,
            Activity::Budget,
            Gate::BudgetApprove,
        )
        .await;
    let finalize = f
        .tc_detail(&g, &work, None, Some(Gate::BudgetFinalize))
        .await;
    assert!(!pending_of(&finalize, &approve).blocking);
    assert!(
        finalize.gate_summary.contains("aviso"),
        "{}",
        finalize.gate_summary
    );
    assert!(
        pending_of(
            &f.tc_detail(&g, &work, None, Some(Gate::BudgetApprove))
                .await,
            &approve
        )
        .blocking
    );

    // Histórico guarda os atos com nomes legíveis.
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.audit_events WHERE action LIKE 'technical_%'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert!(audited >= 14, "{audited}");
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn technical_exceptions_segregation_wrong_company_replay_and_concurrency() {
    let f = Fixture::new(8).await;
    let a = f.person("te-admin", true).await;
    let g = f.person("te-gestor", true).await;
    let t = f.person("te-tecnico", true).await;
    let d = f.person("te-delegado", true).await;
    let r = f.person("te-aprovador", true).await;
    let s = f.person("te-segundo", true).await;
    let b = f.person("te-outra", true).await;
    let (company, _) = f.create(&a, "Construtora Exceções Fictícia").await;
    f.select(&a, &company).await;
    for p in [&g, &t, &d, &r, &s] {
        f.join_access_company(&a, p, &company).await;
    }
    let (other, _) = f.create(&b, "Outra Construtora Fictícia").await;
    f.select(&b, &other).await;
    let work = f.access_scope(&a, "Obra Fictícia Exceções", None).await;
    let contract = f
        .access_scope(&a, "Contrato Fictício 01", Some(&work))
        .await;
    let foreign = f.access_scope(&b, "Obra de Outra Empresa", None).await;
    f.grant_tc(
        &b,
        &b,
        &foreign,
        Role::Manager,
        vec![Action::View, Action::ManageTechnical],
    )
    .await;
    let gm = f
        .grant_tc(
            &a,
            &g,
            &work,
            Role::Manager,
            vec![Action::View, Action::ManageTechnical],
        )
        .await;
    f.grant_tc(
        &a,
        &g,
        &contract,
        Role::Manager,
        vec![Action::View, Action::ManageTechnical],
    )
    .await;
    let tt = f
        .grant_tc(
            &a,
            &t,
            &work,
            Role::TechnicalResponsible,
            vec![
                Action::View,
                Action::ManageTechnical,
                Action::ApproveTechnicalException,
            ],
        )
        .await;
    f.grant_tc(
        &a,
        &r,
        &work,
        Role::Approver,
        vec![Action::View, Action::ApproveTechnicalException],
    )
    .await;
    f.grant_tc(
        &a,
        &s,
        &work,
        Role::Approver,
        vec![Action::View, Action::ApproveTechnicalException],
    )
    .await;
    // Atos novos só nos papéis previstos.
    refused_tc(
        f.access_command(
            &a,
            AccessCommand::Grant {
                context: f.current_scope(&a).await,
                scope_id: work.clone(),
                user_email: d.email.clone(),
                role: Role::Viewer,
                actions: vec![Action::View, Action::ManageTechnical],
                max_amount: money("0"),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await,
        "invalid_input",
    );
    // O administrador vê a referência sem direito técnico automático.
    let admin = f.tc_detail(&a, &work, None, None).await;
    assert!(admin.abilities.administer && !admin.abilities.manage && !admin.abilities.approve);

    // Empresa errada e acesso direto por identificador recebem a mesma resposta.
    let o1 = f
        .obligation(
            &g,
            &work,
            Requirement::ArtOrRrt,
            Activity::Supervision,
            Gate::Measurement,
        )
        .await;
    refused_tc(
        f.tc_state(&b, Some(&work), None, None).await,
        "technical_unavailable",
    );
    refused_tc(
        f.tc_state(&d, Some(&work), None, None).await,
        "technical_unavailable",
    );
    refused_tc(
        f.tc_state(&g, Some(&foreign), None, None).await,
        "technical_unavailable",
    );
    refused_tc(
        f.tc(
            &b,
            TechnicalCommand::RetireObligation {
                context: f.tcctx(&b).await,
                scope_id: work.clone(),
                obligation_id: o1.clone(),
                expected_version: 1,
                reason: "Tentativa de outra empresa".into(),
            },
        )
        .await,
        "technical_unavailable",
    );
    // Exigência de uma referência não é alcançada pela outra.
    refused_tc(
        f.tc(
            &g,
            TechnicalCommand::RetireObligation {
                context: f.tcctx(&g).await,
                scope_id: contract.clone(),
                obligation_id: o1.clone(),
                expected_version: 1,
                reason: "Referência trocada".into(),
            },
        )
        .await,
        "invalid_input",
    );
    assert!(
        f.tc_detail(&g, &contract, None, None)
            .await
            .obligations
            .is_empty(),
        "sem herança entre referências"
    );

    // Quem pede não decide; nem quem recebeu dele, por delegação, Aprovar exceção técnica.
    let e1 = f
        .ask_exception(&t, &work, &o1, BasisKind::PrivateException, "", GOOD)
        .await
        .unwrap()
        .subject
        .unwrap();
    refused_tc(
        f.decide_exception(&t, &work, &e1, true).await,
        "conflict_of_interest",
    );
    f.access_command(
        &t,
        AccessCommand::Delegate {
            context: f.current_scope(&t).await,
            source_grant_id: tt.id.clone(),
            source_version: tt.version,
            user_email: d.email.clone(),
            actions: vec![Action::View, Action::ApproveTechnicalException],
            max_amount: tt.max_amount,
            valid_from: tt.valid_from.clone(),
            valid_until: "2098-01-01T00:00:00Z".into(),
            substitution: false,
            reason: DELEGATION_REASON.into(),
        },
    )
    .await
    .unwrap();
    refused_tc(
        f.decide_exception(&d, &work, &e1, true).await,
        "conflict_of_interest",
    );
    // Quem delegou Gerir obrigações técnicas a quem pediu também não decide.
    let o2 = f
        .obligation(
            &g,
            &work,
            Requirement::License,
            Activity::Supervision,
            Gate::Measurement,
        )
        .await;
    f.grant_tc(
        &a,
        &g,
        &work,
        Role::TechnicalResponsible,
        vec![Action::View, Action::ApproveTechnicalException],
    )
    .await;
    f.access_command(
        &g,
        AccessCommand::Delegate {
            context: f.current_scope(&g).await,
            source_grant_id: gm.id.clone(),
            source_version: gm.version,
            user_email: s.email.clone(),
            actions: vec![Action::View, Action::ManageTechnical],
            max_amount: gm.max_amount,
            valid_from: gm.valid_from.clone(),
            valid_until: "2098-01-01T00:00:00Z".into(),
            substitution: false,
            reason: DELEGATION_REASON.into(),
        },
    )
    .await
    .unwrap_or_else(|e| panic!("{e:?}"));
    let e2 = f
        .ask_exception(&s, &work, &o2, BasisKind::PrivateException, "", GOOD)
        .await
        .unwrap()
        .subject
        .unwrap();
    refused_tc(
        f.decide_exception(&g, &work, &e2, true).await,
        "conflict_of_interest",
    );

    // Aprovador independente decide; a exigência passa a "não se aplica" com fundamento.
    let version = f
        .tc_detail(&r, &work, None, None)
        .await
        .exceptions
        .iter()
        .find(|x| x.id == e1)
        .unwrap()
        .version;
    let command = |ctx: TechnicalContext| TechnicalCommand::DecideException {
        context: ctx,
        scope_id: work.clone(),
        exception_id: e1.clone(),
        expected_version: version,
        approve: true,
        note: String::new(),
    };
    // Concorrência: dois aprovadores decidem o mesmo pedido ao mesmo tempo; um vale.
    let (cr, cs) = (f.tcctx(&r).await, f.tcctx(&s).await);
    let key = Uuid::new_v4();
    let (first, second) = tokio::join!(
        f.tc_keyed(&r, command(cr.clone()), key),
        f.tc_keyed(&s, command(cs), Uuid::new_v4()),
    );
    let results = [first.is_ok(), second.is_ok()];
    assert_eq!(
        results.iter().filter(|ok| **ok).count(),
        1,
        "{first:?} {second:?}"
    );
    let failed = if first.is_ok() { second } else { first };
    let code = failed.unwrap_err().code().to_owned();
    assert!(
        [
            "technical_state",
            "version_conflict",
            "conflict_of_interest"
        ]
        .contains(&code.as_str()),
        "{code}"
    );
    let d1 = f.tc_detail(&g, &work, None, Some(Gate::Measurement)).await;
    assert_eq!(pending_of(&d1, &o1).state, "excepted");
    let approved = d1.exceptions.iter().find(|x| x.id == e1).unwrap();
    assert_eq!(approved.status, ExceptionStatus::Approved);
    assert!(approved.decision.contains('@'), "quem gere vê quem decidiu");
    // Quem pediu recebe aviso da decisão.
    let notices: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.outbox WHERE payload->>'topic'='technical_exception_decided' AND payload->>'recipient_id'=$1",
    )
    .bind(t.id.to_string())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(notices, 1, "quem pediu recebe um aviso da decisão");

    // Repetição com a mesma chave devolve o mesmo resultado; outro conteúdo é recusado.
    if results[0] {
        let again = f.tc_keyed(&r, command(cr.clone()), key).await.unwrap();
        assert!(again.replayed);
        let mut other = command(cr.clone());
        if let TechnicalCommand::DecideException { note, .. } = &mut other {
            *note = "Outro conteúdo".into();
        }
        refused_tc(f.tc_keyed(&r, other, key).await, "operation_key_reused");
    }

    // Repetição depois de perder o acesso não devolve nada.
    let key = Uuid::new_v4();
    let o3 = f
        .obligation(
            &g,
            &contract,
            Requirement::Cno,
            Activity::Execution,
            Gate::ExecutionStart,
        )
        .await;
    let retire = TechnicalCommand::RetireObligation {
        context: f.tcctx(&g).await,
        scope_id: contract.clone(),
        obligation_id: o3.clone(),
        expected_version: 1,
        reason: "O contrato não prevê o cadastro".into(),
    };
    f.tc_keyed(&g, retire.clone(), key).await.unwrap();
    // Versão antiga, depois da retirada.
    refused_tc(f.tc(&g, retire.clone()).await, "version_conflict");
    let grant = f
        .access(&a)
        .await
        .state
        .grants
        .into_iter()
        .find(|x| x.scope_id == contract && x.user_id == g.id.to_string())
        .unwrap();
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
    refused_tc(f.tc_keyed(&g, retire, key).await, "technical_unavailable");

    // Revogar a exceção faz a exigência voltar a valer.
    let v = f
        .tc_detail(&g, &work, None, None)
        .await
        .exceptions
        .iter()
        .find(|x| x.id == e1)
        .unwrap()
        .version;
    f.tc(
        &g,
        TechnicalCommand::RevokeException {
            context: f.tcctx(&g).await,
            scope_id: work.clone(),
            exception_id: e1.clone(),
            expected_version: v,
            reason: "Equipe própria deixou a obra".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        pending_of(
            &f.tc_detail(&g, &work, None, Some(Gate::Measurement)).await,
            &o1
        )
        .state,
        "pending"
    );
    f.close().await;
}
