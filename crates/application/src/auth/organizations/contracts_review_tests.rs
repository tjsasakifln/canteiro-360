//! Revisões 022-fix e 023: o que as correções passaram a garantir, cada regra no próprio
//! teste. Funções do dono expostas ao papel de execução conferem quem chama (I1); cada
//! condição da formalização recusa sozinha no banco (I2); base de contrato formalizado
//! não é desfeita (I3); o administrador indica gestor quando não resta gestor efetivo
//! (I4); obra e base de outra empresa não entram (I5); numeração anual com limite (I7);
//! motivos e justificativas só para quem gere ou formaliza (M1); quem registrou a
//! assinatura não formaliza (M2); e, nas cotações, registro de proposta, restrição de
//! promoção e nova rodada sem mudança de escopo (I-1 a I-4, m1).
use super::*;

/// Contrato de receita pronto, com a revisão aprovada como base, enviado pelo gestor.
async fn submitted(f: &Fixture, d: &Desk2) -> (String, String) {
    let s = &d.b.d.s;
    let c = s.contract.clone();
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    f.ct_x(
        &d.mgr,
        ContractCommand::Create {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            perspective: "revenue".into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Construção fictícia do bloco B".into(),
        },
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    let option = det
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .unwrap()
        .clone();
    f.ct_x(
        &d.mgr,
        ContractCommand::AddWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            work_id: option.work_id.clone(),
            budget_id: option.budget_id.clone(),
            base_kind: option.base_kind.clone(),
            base_id: option.base_id.clone(),
        },
    )
    .await
    .unwrap();
    f.ct_save(&d.mgr, &c, f.ready_cover(d, &option.amount).await)
        .await
        .unwrap();
    f.ct_justify(&d.mgr, &c).await;
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    (c, option.base_id)
}

/// Vínculo vigente da pessoa com a ação, na referência.
async fn grant_with(f: &Fixture, p: &Person, scope: &str, action: &str) -> String {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{scope}' AND revoked_at IS NULL AND '{action}' = ANY(actions) ORDER BY created_at DESC LIMIT 1",
        p.id
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap()
}

/// Formalização direta, como a própria pessoa, com o vínculo indicado.
fn formalize_sql(c: &str, by: &Person, grant: &str) -> String {
    format!(
        "UPDATE canteiro.contracts SET state='formalized', execution_status='not_started', formalized_by='{0}', formalization_grant_id='{grant}', formalization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant}'), version=version+1, updated_by='{0}' WHERE id='{c}'",
        by.id
    )
}

/// Vínculo da pessoa na empresa, como o administrador vê.
async fn member_of(
    f: &Fixture,
    admin: &Person,
    p: &Person,
) -> canteiro_contracts::organizations::MemberSummary {
    f.context(admin)
        .await
        .state
        .active
        .unwrap()
        .members
        .into_iter()
        .find(|m| m.id == p.id.to_string())
        .unwrap()
}

/// Trilha como a pessoa a lê.
async fn trail(f: &Fixture, p: &Person) -> String {
    format!(
        "{:?}",
        f.service
            .history_context(&p.token, None, false)
            .await
            .unwrap()
    )
}

#[track_caller]
fn refused_with(r: Option<String>, part: &str) {
    let r = r.expect("o banco devia recusar");
    assert!(r.contains(part), "{part}: {r}");
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_database_functions_answer_only_to_who_has_a_link() {
    Box::pin(contract_database_functions_answer_only_to_who_has_a_link_body()).await;
}

async fn contract_database_functions_answer_only_to_who_has_a_link_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("ctr1")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let (c, base) = Box::pin(submitted(&f, &d)).await;
    let budget = d.b.d.budget.clone();
    let stranger = f.person("ctr1-outra", true).await;
    let (other, _) = f.create(&stranger, "Outra Construtora Fictícia").await;
    f.select(&stranger, &other).await;

    let version: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT current_version_id::text FROM canteiro.documents WHERE id='{}'",
        d.doc
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    // Revisão 023, I1: pelo papel de execução, quem é de outra empresa, quem não tem
    // vínculo no contrato e quem só consulta não recebem valores, bases nem pessoas.
    let exposed = [
        format!("SELECT count(*) FROM canteiro.contract_base_options('{t}','{c}')"),
        format!(
            "SELECT count(*) FROM canteiro.contract_checks('{t}','{c}') WHERE ready OR bases_current OR operable"
        ),
        format!("SELECT count(*) FROM unnest(canteiro.contract_choice_people('{t}','{c}'))"),
        format!("SELECT count(*) FROM unnest(canteiro.contract_signers('{t}','{c}'))"),
        format!(
            "SELECT count(*) WHERE canteiro.contract_document_signed('{t}','{c}','{}','{version}',decode('{}','hex'))",
            d.doc,
            "ab".repeat(32)
        ),
        format!("SELECT count(*) WHERE canteiro.contract_choice_party('{t}','{base}') IS NOT NULL"),
        format!("SELECT count(*) FROM canteiro.budgets WHERE id='{budget}'"),
        format!("SELECT count(*) FROM canteiro.budget_revisions WHERE budget_id='{budget}'"),
    ];
    // O orçamentista consulta o orçamento pelo próprio vínculo; quem só consulta o
    // contrato recebe a conferência e a assinatura do instrumento, que a ficha já mostra.
    for (who, hidden) in [
        (&stranger, vec![0, 1, 2, 3, 4, 5, 6, 7]),
        (&s.viewer, vec![0, 1, 2, 3, 4, 5]),
        (&d.reader, vec![0, 2, 3, 5, 6, 7]),
    ] {
        for i in hidden {
            let sql = &exposed[i];
            assert_eq!(f.ct_seen(&t, who, sql).await, 0, "{} {sql}", who.email);
        }
    }
    assert_eq!(f.ct_seen(&t, &d.reader, &exposed[1]).await, 1);
    // A marca de leitura ligada pela própria sessão não abre o orçamento fora das funções
    // do dono.
    let marked = format!(
        "SELECT count(*) FROM (SELECT set_config('canteiro.owner_reads_budget','on',true)) m, canteiro.budgets b WHERE b.id='{budget}'"
    );
    assert_eq!(f.ct_seen(&t, &d.reader, &marked).await, 0);
    // Revisão 023-fix, m1: com a marca ligada antes, as funções expostas continuam sem
    // responder a quem é de outra empresa.
    for sql in &exposed {
        let mut tx = Box::pin(f.ct_runtime(&t, &stranger)).await;
        sqlx::query("SELECT set_config('canteiro.owner_reads_budget','on',true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.clone()))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let _ = tx.rollback().await;
        assert_eq!(n, 0, "marca ligada: {sql}");
    }
    // Quem gere vê as bases que pode usar e a conferência; quem formaliza, a conferência.
    assert!(f.ct_seen(&t, &d.mgr, &exposed[0]).await >= 1);
    assert_eq!(f.ct_seen(&t, &d.formal, &exposed[1]).await, 1);
    // Funções internas deixaram de ser executáveis pelo papel de execução.
    for sql in [
        format!(
            "SELECT canteiro.contract_base_amount('{t}','budget_revision','{base}','{budget}','{}')",
            s.work
        ),
        format!("SELECT canteiro.contract_ready('{t}','{c}')"),
        format!("SELECT canteiro.contract_bases_current('{t}','{c}')"),
        format!("SELECT canteiro.contract_manager('{c}')"),
        format!(
            "SELECT canteiro.contract_base_value('{t}','budget_revision','{base}','{budget}','{}')",
            s.work
        ),
    ] {
        refused_with(f.ct_statement(&t, &d.mgr, &sql).await, "42501");
    }
    // A leitura do orçamento por quem tem vínculo nele não mudou.
    assert_eq!(
        f.ct_seen(&t, &d.b.d.first, &exposed[6]).await,
        1,
        "aprovador do orçamento"
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_formalization_refuses_each_condition_alone_in_the_database() {
    Box::pin(contract_formalization_refuses_each_condition_alone_in_the_database_body()).await;
}

async fn contract_formalization_refuses_each_condition_alone_in_the_database_body() {
    let f = Fixture::new(12).await;
    let d = Box::pin(f.contract_desk("ctr2")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let (c, base) = Box::pin(submitted(&f, &d)).await;

    // Revisão 023, I2: alçada abaixo do valor, sozinha.
    let low = grant_with(&f, &d.low, &c, "formalize_contract").await;
    refused_with(
        f.ct_direct(&t, &d.low, &formalize_sql(&c, &d.low, &low))
            .await,
        "A alçada do vínculo usado",
    );
    // Gestor que também tem Formalizar contrato, com alçada: impedido por gerir.
    f.grant_on(
        s,
        &c,
        &d.mgr,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    let own = grant_with(&f, &d.mgr, &c, "formalize_contract").await;
    refused_with(
        f.ct_direct(&t, &d.mgr, &formalize_sql(&c, &d.mgr, &own))
            .await,
        "Quem editou, gere ou enviou",
    );
    // Delegação a partir do gestor: quem recebe não formaliza, nem pelo serviço.
    let deputy = f.person("ctr2-delegada", true).await;
    f.join_access_company(&s.admin, &deputy, &s.company).await;
    let source = f
        .access(&d.mgr)
        .await
        .state
        .grants
        .into_iter()
        .find(|g| g.id == own && !g.revoked && g.actions.contains(&Action::FormalizeContract))
        .unwrap();
    f.access_command(
        &d.mgr,
        AccessCommand::Delegate {
            context: f.current_scope(&d.mgr).await,
            source_grant_id: source.id.clone(),
            source_version: source.version,
            user_email: deputy.email.clone(),
            actions: vec![Action::View, Action::FormalizeContract],
            max_amount: source.max_amount,
            valid_from: source.valid_from.clone(),
            valid_until: "2098-01-01T00:00:00Z".into(),
            substitution: false,
            reason: DELEGATION_REASON.into(),
        },
    )
    .await
    .unwrap();
    // O vínculo delegado responde pelo titular, que gere o contrato.
    let delegated = grant_with(&f, &deputy, &c, "formalize_contract").await;
    refused_with(
        f.ct_direct(&t, &deputy, &formalize_sql(&c, &deputy, &delegated))
            .await,
        "Quem editou, gere ou enviou",
    );
    error(
        f.ct_simple(&deputy, &c, formalize).await,
        "contract_conflict",
    );
    // Delegação sozinha: quem delegou Formalizar contrato ao gestor, com vínculo próprio,
    // está ligado a ele e não formaliza.
    let peer = f.person("ctr2-origem", true).await;
    f.join_access_company(&s.admin, &peer, &s.company).await;
    f.grant_on(
        s,
        &c,
        &peer,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    let peer_grant = grant_with(&f, &peer, &c, "formalize_contract").await;
    let source = f
        .access(&peer)
        .await
        .state
        .grants
        .into_iter()
        .find(|g| g.id == peer_grant)
        .unwrap();
    f.access_command(
        &peer,
        AccessCommand::Delegate {
            context: f.current_scope(&peer).await,
            source_grant_id: source.id.clone(),
            source_version: source.version,
            user_email: d.mgr.email.clone(),
            actions: vec![Action::View, Action::FormalizeContract],
            max_amount: source.max_amount,
            valid_from: source.valid_from.clone(),
            valid_until: "2098-01-01T00:00:00Z".into(),
            substitution: false,
            reason: DELEGATION_REASON.into(),
        },
    )
    .await
    .unwrap();
    refused_with(
        f.ct_direct(&t, &peer, &formalize_sql(&c, &peer, &peer_grant))
            .await,
        "ligado por delegação",
    );
    error(f.ct_simple(&peer, &c, formalize).await, "contract_conflict");
    // Revisão 023, M2: quem registrou a assinatura do instrumento não formaliza.
    f.grant_on(
        s,
        &c,
        &s.admin,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    let signer = grant_with(&f, &s.admin, &c, "formalize_contract").await;
    refused_with(
        f.ct_direct(&t, &s.admin, &formalize_sql(&c, &s.admin, &signer))
            .await,
        "registrou a assinatura",
    );
    error(
        f.ct_simple(&s.admin, &c, formalize).await,
        "contract_conflict",
    );
    assert!(
        f.ct_detail(&s.admin, &c)
            .await
            .formalize_blocker
            .contains("registrou a assinatura")
    );

    // Revisão 023, M1: o motivo da devolução aparece a quem gere ou formaliza; a quem só
    // consulta, apenas que existe.
    let v = f.ct_detail(&d.formal, &c).await.version;
    let reason = "Conferir a data de assinatura com o cliente";
    f.ct_x(
        &d.formal,
        ContractCommand::Return {
            context: f.ct_ctx(&d.formal).await,
            contract_id: c.clone(),
            expected_version: v,
            reason: reason.into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(f.ct_detail(&d.mgr, &c).await.return_reason, reason);
    let seen = f.ct_detail(&d.reader, &c).await.return_reason;
    assert!(
        !seen.contains("Conferir") && seen.starts_with("Registrado"),
        "{seen}"
    );
    let events = trail(&f, &d.reader).await;
    assert!(!events.contains("Conferir a data"));
    assert!(trail(&f, &d.mgr).await.contains("Conferir a data"));
    // M4: no rascunho, o gestor não reescreve o motivo da devolução por instrução direta.
    refused_with(
        f.ct_statement(
            &s.company,
            &d.mgr,
            &format!(
                "UPDATE canteiro.contracts SET return_reason='Outro motivo', version=version+1, updated_by='{}' WHERE id='{c}'",
                d.mgr.id
            ),
        )
        .await,
        "Motivo da devolução",
    );
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();

    // Quem não participou formaliza; a base fica travada (I3).
    f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    let e = f
        .rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Unapprove {
                reason: "Valor revisto pelo cliente fictício".into(),
            },
        )
        .await
        .unwrap_err();
    // Revisão 024, m3: a trava responde antes da regra da situação, com a saída por
    // aditivo, também com a revisão já marcada como vinculada.
    assert_eq!(e.code(), "revision_in_contract", "{}", e.message());
    assert!(e.message().contains("aditivo"), "{}", e.message());
    // Revisão 023-fix, m9: direto no banco, pelo papel de execução, em nome do aprovador,
    // antes de qualquer outra conferência do ato.
    refused_with(
        f.ct_statement(
            &t,
            &d.b.d.first,
            &format!(
                "INSERT INTO canteiro.budget_review_acts(tenant_id,id,budget_id,revision_id,action,revision_version,reason,actor_id) VALUES('{t}','{}','{}','{base}','unapprove',1,'Tentativa direta de desaprovar','{}')",
                Uuid::new_v4(),
                d.b.d.budget,
                d.b.d.first.id
            ),
        )
        .await,
        "sustenta contrato formalizado",
    );
    assert!(
        f.ct_detail(&d.formal, &c).await.base_warning.is_empty(),
        "base vigente não gera aviso"
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_admin_designates_manager_sequence_rolls_over_and_other_company_stays_out() {
    Box::pin(
        contract_admin_designates_manager_sequence_rolls_over_and_other_company_stays_out_body(),
    )
    .await;
}

async fn contract_admin_designates_manager_sequence_rolls_over_and_other_company_stays_out_body() {
    let f = Fixture::new(12).await;
    let d = Box::pin(f.contract_desk("ctr3")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let c = s.contract.clone();
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    let create = |ctx: ContractContext, id: &str| ContractCommand::Create {
        context: ctx,
        contract_id: id.into(),
        perspective: "revenue".into(),
        kind: "construction".into(),
        regime: "unit_price".into(),
        object: "Construção fictícia do bloco C".into(),
    };
    f.ct_x(&d.mgr, create(f.ct_ctx(&d.mgr).await, &c))
        .await
        .unwrap();

    // Revisão 023, I5: obra e base de outra empresa não entram no contrato.
    let stranger = f.person("ctr3-outra", true).await;
    let (other, _) = f.create(&stranger, "Outra Construtora Fictícia").await;
    f.select(&stranger, &other).await;
    let foreign_work = f
        .bscope(&stranger, ScopeKind::Work, "Obra da outra empresa", None)
        .await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let option = det
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .unwrap()
        .clone();
    let add = |work: &str, budget: &str, base: &str, v: i64, ctx: ContractContext| {
        ContractCommand::AddWork {
            context: ctx,
            contract_id: c.clone(),
            expected_version: v,
            work_id: work.into(),
            budget_id: budget.into(),
            base_kind: "budget_revision".into(),
            base_id: base.into(),
        }
    };
    for (work, budget, base) in [
        (
            foreign_work.as_str(),
            option.budget_id.as_str(),
            option.base_id.as_str(),
        ),
        (
            option.work_id.as_str(),
            &*Uuid::new_v4().to_string(),
            option.base_id.as_str(),
        ),
        (
            option.work_id.as_str(),
            option.budget_id.as_str(),
            &*Uuid::new_v4().to_string(),
        ),
    ] {
        let e = f
            .ct_x(
                &d.mgr,
                add(work, budget, base, det.version, f.ct_ctx(&d.mgr).await),
            )
            .await
            .unwrap_err();
        assert!(
            [
                "contract_base_invalid",
                "contract_base_denied",
                "contract_unavailable",
                "invalid_input"
            ]
            .contains(&e.code()),
            "{}: {}",
            e.code(),
            e.message()
        );
    }
    assert!(f.ct_detail(&d.mgr, &c).await.works.is_empty());
    // Revisão 023-fix, m10: orçamento e revisão aprovada reais de outra empresa recebem a
    // mesma resposta, de indisponível, e nada entra.
    let d2 = Box::pin(f.contract_desk("ctr3b")).await;
    assert_ne!(d2.b.d.s.company, s.company);
    f.budget_policy(&d2.b.d.s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d2.b)).await;
    let mut codes = Vec::new();
    for (work, budget, base) in [
        (
            option.work_id.as_str(),
            d2.b.d.budget.as_str(),
            d2.b.revision.as_str(),
        ),
        (
            option.work_id.as_str(),
            option.budget_id.as_str(),
            d2.b.revision.as_str(),
        ),
        (
            d2.b.d.s.work.as_str(),
            d2.b.d.budget.as_str(),
            d2.b.revision.as_str(),
        ),
    ] {
        let e = f
            .ct_x(
                &d.mgr,
                add(work, budget, base, det.version, f.ct_ctx(&d.mgr).await),
            )
            .await
            .unwrap_err();
        codes.push((e.code().to_owned(), e.message().to_owned()));
    }
    assert!(
        codes.windows(2).all(|w| w[0] == w[1]),
        "mesma resposta: {codes:?}"
    );
    assert!(f.ct_detail(&d.mgr, &c).await.works.is_empty());

    // Revisão 023, I4: com gestor efetivo, o administrador não indica outro.
    f.grant_on(s, &c, &s.admin, Role::Viewer, vec![], "0").await;
    assert!(!f.ct_detail(&s.admin, &c).await.can_add_manager);
    let add_manager = |ctx: ContractContext, v: i64, email: &str| ContractCommand::AddManager {
        context: ctx,
        contract_id: c.clone(),
        expected_version: v,
        email: email.into(),
    };
    let v = f.ct_detail(&s.admin, &c).await.version;
    error(
        f.ct_x(
            &s.admin,
            add_manager(f.ct_ctx(&s.admin).await, v, &d.mgr2.email),
        )
        .await,
        "contract_manager_denied",
    );
    // Sem gestor efetivo (o vínculo de Gerir contrato acabou), o administrador com segundo
    // fator indica o sucessor pela ficha.
    f.sql(&format!(
        "UPDATE canteiro.access_grants SET revoked_at = clock_timestamp() WHERE tenant_id='{t}' AND scope_id='{c}' AND user_id='{}'",
        d.mgr.id
    ))
    .await;
    let det = f.ct_detail(&s.admin, &c).await;
    assert!(det.can_add_manager);
    f.ct_x(
        &s.admin,
        add_manager(f.ct_ctx(&s.admin).await, det.version, &d.mgr2.email),
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr2, &c).await;
    assert!(
        det.managers
            .iter()
            .any(|m| m.active && m.user_id == d.mgr2.id.to_string())
    );
    assert!(!f.ct_detail(&s.admin, &c).await.can_add_manager);
    let trail = trail(&f, &s.admin).await;
    assert!(
        trail.contains("Gestor do contrato indicado pelo administrador"),
        "{trail}"
    );

    // Revisão 023, I7: numeração anual com limite e mensagem própria.
    let year: i32 = day(0)[..4].parse().unwrap();
    let r = f
        .ct_statement(
            &t,
            &d.mgr2,
            &format!(
                "UPDATE canteiro.contract_sequences SET last = last + 1 WHERE tenant_id='{t}'"
            ),
        )
        .await;
    refused_with(r, "42501");
    let next = f
        .bscope(
            &s.admin,
            ScopeKind::Contract,
            "Contrato fictício quatro",
            Some(&s.work),
        )
        .await;
    f.grant_on(
        s,
        &next,
        &d.mgr2,
        Role::Manager,
        vec![Action::ManageContract],
        "0",
    )
    .await;
    f.sql(&format!(
        "UPDATE canteiro.contract_sequences SET last = 99999 WHERE tenant_id='{t}' AND year={year}"
    ))
    .await;
    let e = f
        .ct_x(&d.mgr2, create(f.ct_ctx(&d.mgr2).await, &next))
        .await
        .unwrap_err();
    assert_eq!(e.code(), "contract_sequence_full");
    assert!(e.message().contains("ano seguinte"), "{}", e.message());
    // O banco recusa sozinho, com o mesmo motivo.
    refused_with(
        f.ct_statement(&t, &d.mgr2, &format!("INSERT INTO canteiro.contracts(tenant_id,id,perspective,kind,regime,object,created_by,updated_by) VALUES('{t}','{next}','revenue','construction','unit_price','Objeto direto','{0}','{0}')", d.mgr2.id)).await,
        "99.999",
    );
    // Virada do ano: a sequência anterior não conta; o próximo código é o primeiro do ano.
    f.sql(&format!(
        "UPDATE canteiro.contract_sequences SET year = {0} WHERE tenant_id='{t}' AND year={year}; UPDATE canteiro.contracts SET code = replace(code, '/{year}', '/{0}'), year = {0} WHERE tenant_id='{t}'",
        year - 1
    ))
    .await;
    f.ct_x(&d.mgr2, create(f.ct_ctx(&d.mgr2).await, &next))
        .await
        .unwrap();
    assert_eq!(
        f.ct_detail(&d.mgr2, &next).await.code,
        format!("CT-00001/{year}")
    );
    // Teto do valor informado com motivo e saída.
    let mut cover = f.ready_cover(&d, "1000000000000000000").await;
    cover.counterparty_id = String::new();
    let e = f.ct_save(&d.mgr2, &next, cover).await.unwrap_err();
    assert!(
        e.message().contains("passa do limite aceito"),
        "{}",
        e.message()
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quotation_review_fixes_close_promotion_registrar_and_scope() {
    Box::pin(quotation_review_fixes_close_promotion_registrar_and_scope_body()).await;
}

async fn quotation_review_fixes_close_promotion_registrar_and_scope_body() {
    let f = Fixture::new(12).await;
    let b = f.bench("qtr1").await;
    let s = &b.d.s;
    let t = s.company.clone();
    let id = Box::pin(f.opened(&b, false)).await;

    // m1: datas de abertura e encerramento vêm do banco; direto, não se escolhe a data.
    refused_with(
        f.ct_statement(&t, &b.buyer, &format!("UPDATE canteiro.quotation_requests SET opened_at = '2001-01-01', version=version+1, updated_by='{}' WHERE id='{id}'", b.buyer.id)).await,
        "Abertura e encerramento só são gravados",
    );
    let opened: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT opened_at > clock_timestamp() - interval '1 hour' FROM canteiro.quotation_requests WHERE id='{id}'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert!(opened);

    // I-3: durante o recebimento, quem responde por fornecedor não vira administradora.
    let promote = |m: canteiro_contracts::organizations::MemberSummary,
                   scope: OrganizationScope| {
        OrganizationCommand::ChangeMember {
            scope,
            user_id: m.id,
            member_version: m.version,
            role: OrganizationRole::Administrator,
            valid_until: None,
        }
    };
    let Err(e) = f
        .execute(
            &s.admin,
            promote(
                member_of(&f, &s.admin, &b.r1).await,
                f.current_scope(&s.admin).await,
            ),
        )
        .await
    else {
        panic!("a promoção devia ser recusada");
    };
    assert!(
        e.message().contains("preços internos do orçamento"),
        "{}",
        e.message()
    );

    // I-1 e I-2: proposta registrada por quem conduz não encerra antes do prazo; o banco
    // também recusa.
    let full = |a: &str, c2: &str| {
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, a),
                ("SRV-2", LineStatus::Quoted, c2),
            ],
            30,
        )
    };
    f.qsubmit(&b.r1, 0, full("100", "9")).await.unwrap();
    // I-1 no banco: com um convidado sem resposta, quem conduz não encerra antes do prazo
    // (revisão 023-fix, m3: com a data de encerramento enviada, a recusa é a desta regra).
    refused_with(
        f.ct_statement(&t, &b.buyer, &format!("UPDATE canteiro.quotation_requests SET state='closed', closed_at=clock_timestamp(), version=version+1, updated_by='{}' WHERE id='{id}'", b.buyer.id)).await,
        "enviaram pelo sistema",
    );
    f.qsubmit(&b.r2, 0, full("90", "8")).await.unwrap();
    f.close_request(&b, &id).await;
    let dates: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT closed_at >= opened_at FROM canteiro.quotation_requests WHERE id='{id}'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert!(dates, "encerramento depois da abertura");
    // Revisão 023-fix, I-B: encerrado o recebimento, a cotação ainda vale (a escolha é
    // decidida depois) e a promoção continua recusada, na aplicação e no banco.
    let Err(e) = f
        .execute(
            &s.admin,
            promote(
                member_of(&f, &s.admin, &b.r1).await,
                f.current_scope(&s.admin).await,
            ),
        )
        .await
    else {
        panic!("a promoção devia continuar recusada depois do encerramento");
    };
    // Revisão 024-fix, I-2: a mensagem só oferece saídas que funcionam.
    assert!(
        e.message().contains(
            "encerrada sem escolha de fornecedor pendente ou aprovada, cancele a cotação"
        ),
        "{}",
        e.message()
    );
    refused_with(
        f.ct_statement(
            &t,
            &s.admin,
            &format!(
                "UPDATE canteiro.organization_members SET role='administrator' WHERE tenant_id='{t}' AND user_id='{}'",
                b.r1.id
            ),
        )
        .await,
        "não vira administradora",
    );
    // A conferência exposta responde só ao administrador da empresa.
    let blocked = format!(
        "SELECT count(*) WHERE canteiro.quotation_responder_admin_block('{t}','{}')",
        b.r1.id
    );
    assert_eq!(f.ct_seen(&t, &s.admin, &blocked).await, 1);
    assert_eq!(f.ct_seen(&t, &b.buyer, &blocked).await, 0);

    // I-4: escolha aprovada não cai por nova rodada a partir de revisão sem mudança.
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    f.qx(
        &b.buyer,
        QuotationCommand::Confirm {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    let low = cmp.columns.iter().find(|x| x.lowest).unwrap().clone();
    f.qx(
        &b.buyer,
        QuotationCommand::Propose {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
            proposal_id: low.proposal_id.clone(),
            criteria: vec![Criterion::Price],
            reasons: "Menor preço comparável".into(),
            not_lowest_reason: String::new(),
            single_reason: String::new(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    let dec = det.decisions[0].clone();
    // I-2: quem digitou proposta recebida (aqui marcada direto no teste) não aprova a escolha.
    let mark = |source: &str, by: &Person| {
        format!(
            "UPDATE canteiro.quotation_proposals p SET source='{source}', submitted_by='{}' FROM canteiro.quotation_invitations i WHERE i.id=p.invitation_id AND i.request_id='{id}' AND i.responder_id='{}'",
            by.id, b.r1.id
        )
    };
    f.sql(&mark("buyer", &b.chooser)).await;
    let decide = |ctx: QuotationContext| QuotationCommand::Decide {
        context: ctx,
        request_id: id.clone(),
        decision_id: dec.id.clone(),
        expected_version: dec.version,
        approve: true,
        reason: String::new(),
        comparison_hash: cmp.hash.clone(),
    };
    assert!(
        f.qx(&b.chooser, decide(f.qctx(&b.chooser).await))
            .await
            .is_err()
    );
    assert_eq!(
        f.qdetail(&b.chooser, &id).await.decisions[0].state,
        "pending"
    );
    f.sql(&mark("supplier", &b.r1)).await;
    f.qx(
        &b.chooser,
        QuotationCommand::Decide {
            context: f.qctx(&b.chooser).await,
            request_id: id.clone(),
            decision_id: dec.id.clone(),
            expected_version: dec.version,
            approve: true,
            reason: String::new(),
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    // Revisão 024-fix, I-2: com a escolha aprovada, a cotação não é cancelada e a promoção
    // continua recusada, na aplicação e no banco; a mensagem diz que a restrição pode não
    // ter prazo e não oferece o cancelamento como saída.
    let det = f.qdetail(&b.buyer, &id).await;
    // Revisão 025-fix, m5: confere o código e a saída dita, não só que houve erro.
    let Err(e) = f
        .qx(
            &b.buyer,
            QuotationCommand::Cancel {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                reason: "Cancelamento fictício depois da escolha".into(),
            },
        )
        .await
    else {
        panic!("o cancelamento devia ser recusado com escolha aprovada");
    };
    assert_eq!(e.code(), "decision_exists");
    assert!(
        e.message().contains("Há escolha aprovada")
            && e.message().contains("crie uma nova cotação")
            && !e.message().contains("recusada antes"),
        "{}",
        e.message()
    );
    let Err(e) = f
        .execute(
            &s.admin,
            promote(
                member_of(&f, &s.admin, &b.r1).await,
                f.current_scope(&s.admin).await,
            ),
        )
        .await
    else {
        panic!("a promoção devia continuar recusada depois da escolha aprovada");
    };
    assert!(
        e.message()
            .contains("Com escolha aprovada, a cotação não é cancelada")
            && e.message().contains("pode não ter prazo"),
        "{}",
        e.message()
    );
    refused_with(
        f.ct_statement(
            &t,
            &s.admin,
            &format!(
                "UPDATE canteiro.organization_members SET role='administrator' WHERE tenant_id='{t}' AND user_id='{}'",
                b.r1.id
            ),
        )
        .await,
        "não vira administradora",
    );
    // Revisão nova copiada da aprovada, sem mudar serviço nem quantidade: o escopo é o
    // mesmo, embora a cotação passe a apontar revisão mais nova.
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&b)).await;
    let approved = f.revision(&s.editor, &b.d.budget).await;
    let mut hash = String::new();
    for _ in 0..2 {
        let context = f.bctx(&s.editor).await;
        let out = f
            .service
            .budgets_execute(
                &s.editor.token,
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id: approved.id.clone(),
                    expected_version: approved.version,
                    mode: "duplicate".into(),
                    edition_id: String::new(),
                    reason: "Revisão fictícia sem mudança de escopo".into(),
                    preview_hash: hash.clone(),
                },
                Some(Uuid::new_v4()),
                &none(),
            )
            .await
            .unwrap();
        if let Some(p) = out.preview {
            hash = p.hash.clone();
        }
    }
    let newest: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT r.id::text FROM canteiro.budget_revisions r WHERE r.budget_id='{}' ORDER BY r.sequence DESC LIMIT 1",
        b.d.budget
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_ne!(newest, approved.id);
    // Quem cria a revisão recebe a edição; libera sem alterar nada.
    let rev2 = f
        .bstate(
            &s.editor,
            &BudgetQuery {
                budget: Some(b.d.budget.clone()),
                revision: Some(newest.clone()),
                ..BudgetQuery::default()
            },
        )
        .await
        .unwrap()
        .budget
        .unwrap()
        .revision
        .unwrap();
    let lease = rev2
        .allocation
        .as_ref()
        .and_then(|a| a.lease_id.clone())
        .expect("edição de quem criou");
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::ReleaseEdit {
            context,
            revision_id: newest.clone(),
            lease_id: lease,
        },
    )
    .await
    .unwrap();
    let (rev, step) = f.seen_rev(&s.second, &b.d.budget, &newest, false).await;
    f.rx_at(&s.second, &rev, step).await.unwrap();
    let same = rev;
    assert!(f.qdetail(&b.buyer, &id).await.stale);
    let det = f.qdetail(&b.buyer, &id).await;
    let e = f
        .qx(
            &b.buyer,
            QuotationCommand::NewRound {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                revision_id: same.id.clone(),
                reason: "Rodada nova sem mudança de escopo".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.code(), "approved_selection", "{}", e.message());
    assert_eq!(
        f.qdetail(&b.chooser, &id).await.decisions[0].state,
        "approved"
    );
    // Revisão 023-fix, m2: maiúsculas e espaços na descrição não mudam o escopo; os
    // serviços da revisão nova são os que sucedem os cotados, pela cadeia das revisões.
    f.sql(&format!(
        "UPDATE canteiro.budget_items SET description = '  ' || upper(description) || '  ' WHERE revision_id='{}' AND code='SRV-1'",
        same.id
    ))
    .await;
    let successors = format!(
        "SELECT count(*) FROM canteiro.quotation_successors('{t}','{id}','{}')",
        same.id
    );
    assert_eq!(f.ct_seen(&t, &b.buyer, &successors).await, 2);
    // Direto no banco, mesmo com a rodada nova gravada (aqui, sem as conferências), a
    // escolha aprovada não é anulada quando o conteúdo do escopo é o mesmo.
    let round = Uuid::new_v4();
    f.sql(&format!(
        "INSERT INTO canteiro.quotation_requests SELECT (jsonb_populate_record(NULL::canteiro.quotation_requests, to_jsonb(x) || jsonb_build_object('id','{round}','previous_id','{id}','revision_id','{0}','revision_sequence',x.revision_sequence+1,'scope_hash',canteiro.quotation_scope_hash(x.tenant_id,'{0}'::uuid),'round',2,'round_reason','Rodada gravada direto no teste','state','draft','deadline_at',NULL,'opened_at',NULL,'closed_at',NULL,'comparison_hash',NULL,'comparison_by',NULL,'comparison_at',NULL,'version',1))).* FROM canteiro.quotation_requests x WHERE x.id='{id}'",
        same.id
    ))
    .await;
    refused_with(
        f.ct_statement(&t, &b.buyer, &format!("UPDATE canteiro.quotation_decisions SET state='invalidated', decision_reason='Anulação direta de teste', decision_grant_id=NULL, decision_grant_version=NULL, decided_by='{}', version=version+1 WHERE id='{}'", b.buyer.id, dec.id)).await,
        "escopo diferente do aprovado",
    );
    // Revisão 024-fix, m4: rodada gravada a partir de revisão sem serviço que suceda os
    // cotados (aqui, um identificador sem itens, gravado direto no teste): o resumo é nulo
    // e não conta como escopo diferente; antes, o resumo do conjunto vazio anulava a
    // escolha aprovada.
    let orphan = Uuid::new_v4();
    let nulls = format!(
        "SELECT count(*) WHERE canteiro.quotation_scope_signature('{t}','{id}','{orphan}') IS NULL"
    );
    assert_eq!(f.ct_seen(&t, &b.buyer, &nulls).await, 1);
    let same_null = format!(
        "SELECT count(*) WHERE canteiro.quotation_scope_signature('{t}','{id}','{}') IS NULL",
        same.id
    );
    assert_eq!(f.ct_seen(&t, &b.buyer, &same_null).await, 0);
    f.sql(&format!(
        "UPDATE canteiro.quotation_requests SET revision_id='{orphan}' WHERE id='{round}'"
    ))
    .await;
    refused_with(
        f.ct_statement(&t, &b.buyer, &format!("UPDATE canteiro.quotation_decisions SET state='invalidated', decision_reason='Anulação direta de teste', decision_grant_id=NULL, decision_grant_version=NULL, decided_by='{}', version=version+1 WHERE id='{}'", b.buyer.id, dec.id)).await,
        "escopo diferente do aprovado",
    );
    // Com a descrição de um serviço da cotação mudada (aqui, direto no teste), a nova
    // rodada anula a escolha. Quem respondia pelo fornecedor um virou administrador (aqui
    // gravado direto, porque a aplicação e o banco recusam a promoção): o convite dele não
    // é copiado, a recusa não derruba a operação e a resposta diz qual ficou de fora
    // (revisão 023-fix, m6).
    f.sql(&format!(
        "DELETE FROM canteiro.quotation_requests WHERE id='{round}'; UPDATE canteiro.budget_items SET description = description || ' revisto' WHERE revision_id='{}' AND code='SRV-1'; UPDATE canteiro.organization_members SET role='administrator' WHERE tenant_id='{t}' AND user_id='{}'",
        same.id, b.r1.id
    ))
    .await;
    let det = f.qdetail(&b.buyer, &id).await;
    let done = f
        .qx(
            &b.buyer,
            QuotationCommand::NewRound {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                revision_id: same.id.clone(),
                reason: "Quantidade do canteiro revista".into(),
            },
        )
        .await
        .unwrap();
    assert!(done.message.contains("1 convite(s)"), "{}", done.message);
    assert!(
        done.message
            .contains("Não copiados: Fornecedor Fictício Um"),
        "{}",
        done.message
    );
    assert_eq!(
        f.qdetail(&b.chooser, &id).await.decisions[0].state,
        "invalidated"
    );
    // Revisão 023-fix, I-B: quem responde pelo fornecedor dois foi convidado de novo na
    // rodada em preparação e continua sem virar administrador; cancelada a rodada, a
    // restrição termina e a promoção segue.
    let promote_r2 = |m: canteiro_contracts::organizations::MemberSummary,
                      scope: OrganizationScope| {
        OrganizationCommand::ChangeMember {
            scope,
            user_id: m.id,
            member_version: m.version,
            role: OrganizationRole::Administrator,
            valid_until: None,
        }
    };
    let Err(e) = f
        .execute(
            &s.admin,
            promote_r2(
                member_of(&f, &s.admin, &b.r2).await,
                f.current_scope(&s.admin).await,
            ),
        )
        .await
    else {
        panic!("a promoção devia ser recusada com a rodada em preparação");
    };
    assert!(
        e.message().contains("preços internos do orçamento"),
        "{}",
        e.message()
    );
    let next = done.subject.clone().expect("rodada nova");
    let v = f.qdetail(&b.buyer, &next).await.version;
    f.qx(
        &b.buyer,
        QuotationCommand::Cancel {
            context: f.qctx(&b.buyer).await,
            request_id: next,
            expected_version: v,
            reason: "Rodada fictícia cancelada no teste".into(),
        },
    )
    .await
    .unwrap();
    f.execute(
        &s.admin,
        promote_r2(
            member_of(&f, &s.admin, &b.r2).await,
            f.current_scope(&s.admin).await,
        ),
    )
    .await
    .unwrap();
    f.close().await;
}

// Issue 24: serviços contratados e orçamento de referência.
#[path = "contract_services_tests.rs"]
mod contract_services_tests;
