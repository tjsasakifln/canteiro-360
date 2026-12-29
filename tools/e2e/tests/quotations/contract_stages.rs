//! Issue 25 no navegador: o gestor abre o contrato por preço global com a revisão aprovada
//! como base, vê o regime explicado antes de qualquer percentual, a etapa com valor-base,
//! peso e itens, e o que impede medir; grava o critério de entrega só pelo teclado e vê a
//! soma das etapas fechar o preço global; quem só consulta vê a estrutura sem formulários.
//! Capturas a 360 e 1280 px.
use super::*;
use canteiro_application::auth::organizations::ContractQuery;
use canteiro_contracts::contracts::{ContractCommand, ContractContext};

async fn typing(browser: &Browser, text: &str) -> TestResult {
    for c in text.chars() {
        browser.key(&c.to_string()).await?;
    }
    Ok(())
}

async fn cctx(h: &Harness, p: &AccountFixture) -> TestResult<ContractContext> {
    let s = h
        .auth
        .contract_context(&p.session, &ContractQuery::default())
        .await?
        .state;
    Ok(ContractContext {
        organization_id: s.organization.ok_or("company")?.id,
        context_version: s.context_version,
    })
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
#[allow(clippy::too_many_lines)]
async fn contract_global_stages_work_in_the_browser() -> TestResult {
    let h = Harness::start("contract-stages-interface").await?;
    let a = account(&h, "admin", true).await?;
    let e = account(&h, "editor", true).await?;
    let c = account(&h, "conf", true).await?;
    let ap = account(&h, "aprova", true).await?;
    let m = account(&h, "gestor", true).await?;
    let r = account(&h, "leitura", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Etapas Globais").await?;
    for x in [&e, &c, &ap, &m, &r] {
        join(&h, &a, x, &company_id).await?;
    }
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra Fictícia Etapas", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato Fictício Etapas",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento Fictício Etapas",
        Some(contract.clone()),
    )
    .await?;
    for (who, role, actions) in [
        (&e, AccessRole::Budgeter, vec![AccessAction::EditBudget]),
        (&c, AccessRole::Budgeter, vec![AccessAction::ReviewBudget]),
        (&m, AccessRole::Viewer, vec![]),
    ] {
        let mut all = vec![AccessAction::View];
        all.extend(actions);
        grant(&h, &a, who, &budget_scope, role, all).await?;
    }
    grant_up_to(
        &h,
        &a,
        &ap,
        &budget_scope,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveBudget],
        "100000",
    )
    .await?;
    grant(
        &h,
        &a,
        &m,
        &contract,
        AccessRole::Manager,
        vec![AccessAction::View, AccessAction::ManageContract],
    )
    .await?;
    grant(
        &h,
        &a,
        &r,
        &contract,
        AccessRole::Viewer,
        vec![AccessAction::View],
    )
    .await?;
    h.auth
        .access_execute(
            &a.session,
            AccessCommand::SetPolicy {
                context: scope(&h, &a).await?,
                scope_id: budget_scope.clone(),
                action: AccessAction::ApproveBudget,
                threshold: "100000".parse()?,
                approvals_above_threshold: 1,
                segregate_proposer: true,
                expected_version: None,
            },
        )
        .await?;

    // Orçamento com dois serviços de preço digitado, finalizado e aprovado.
    let kind = brun(
        &h,
        &a,
        BudgetCommand::CreateServiceGroup {
            context: bcontext(&h, &a).await?,
            code: "SRV".into(),
            name: "Serviços fictícios".into(),
        },
    )
    .await?
    .subject
    .ok_or("group")?;
    let budget = brun(
        &h,
        &a,
        BudgetCommand::CreateBudget {
            context: bcontext(&h, &a).await?,
            scope_id: budget_scope.clone(),
            nature: "work".into(),
            title: "Reforma fictícia contratada".into(),
            work_id: work.clone(),
            variation_name: "Bloco único".into(),
        },
    )
    .await?
    .subject
    .ok_or("budget")?;
    brun(
        &h,
        &a,
        BudgetCommand::AddManager {
            context: bcontext(&h, &a).await?,
            budget_id: budget.clone(),
            user_email: e.email.clone(),
        },
    )
    .await?;
    let r1 = rev_of(&h, &e, &budget).await?;
    brun(
        &h,
        &e,
        BudgetCommand::OpenEdit {
            context: bcontext(&h, &e).await?,
            revision_id: r1.id.clone(),
        },
    )
    .await?;
    let lease = rev_of(&h, &e, &budget)
        .await?
        .allocation
        .and_then(|x| x.lease_id)
        .ok_or("lease")?;
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Serviços".into(),
            service_group_id: Some(kind),
        },
    )
    .await?;
    let group = rev_of(&h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Serviços")
        .ok_or("group row")?
        .id;
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "stage".into(),
            parent_id: Some(group),
            title: "Fundação".into(),
            service_group_id: None,
        },
    )
    .await?;
    let stage = rev_of(&h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Fundação")
        .ok_or("stage row")?
        .id;
    for (code, q, pu) in [("P-01", "2", "100"), ("P-02", "1", "50")] {
        on_sheet(
            &h,
            &e,
            &budget,
            &lease,
            SheetChange::AddItem {
                node_id: stage.clone(),
                code: code.into(),
                description: format!("Serviço fictício {code}"),
                unit: "m²".into(),
                quantity: q.into(),
                unit_price: pu.into(),
            },
        )
        .await?;
    }
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::SetSchedule {
            start: "2027-03-01".into(),
            duration_days: "30".into(),
            policy: "DIAS_FIXOS_SICOP".into(),
            civil_reason: String::new(),
            confirm_reset: false,
        },
    )
    .await?;
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::Linearize { group_ids: vec![] },
    )
    .await?;
    let org = scope(&h, &a).await?;
    let professional = h
        .auth
        .parties_execute(
            &a.session,
            PartyCommand::CreateProfessional {
                context: PartiesContext {
                    organization_id: org.organization_id,
                    context_version: org.context_version,
                },
                professional: ProfessionalInput {
                    name: "Engenheira Fictícia Etapas".into(),
                    council: Some(Council::Crea),
                    registration: "SC765499".into(),
                    registration_uf: "SC".into(),
                    profession: "Engenharia civil".into(),
                    ..ProfessionalInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?
        .state
        .professionals
        .into_iter()
        .find(|x| x.name == "Engenheira Fictícia Etapas")
        .ok_or("professional")?
        .id;
    let header = h
        .auth
        .budgets_context(
            &e.session,
            &BudgetQuery {
                budget: Some(budget.clone()),
                ..BudgetQuery::default()
            },
        )
        .await?
        .state
        .budget
        .ok_or("budget")?;
    brun(
        &h,
        &e,
        BudgetCommand::UpdateHeader {
            context: bcontext(&h, &e).await?,
            budget_id: budget.clone(),
            expected_version: header.version,
            title: header.title.clone(),
            nature: header.nature.clone(),
            technical_professional_id: Some(professional),
        },
    )
    .await?;
    brun(
        &h,
        &e,
        BudgetCommand::ReleaseEdit {
            context: bcontext(&h, &e).await?,
            revision_id: r1.id.clone(),
            lease_id: lease,
        },
    )
    .await?;
    for (who, approve) in [(&c, false), (&ap, true)] {
        let rev = rev_of(&h, who, &budget).await?;
        let review = rev.review.as_ref().ok_or("review")?;
        let (review_hash, sections) = (
            review.hash.clone(),
            review.sections.iter().map(|s| s.hash.clone()).collect(),
        );
        brun(
            &h,
            who,
            BudgetCommand::Review {
                context: bcontext(&h, who).await?,
                revision_id: rev.id.clone(),
                expected_version: rev.version,
                step: if approve {
                    ReviewStep::Approve {
                        review_hash,
                        sections,
                    }
                } else {
                    ReviewStep::Finalize {
                        review_hash,
                        sections,
                    }
                },
            },
        )
        .await?;
    }

    // Contrato em rascunho com a revisão aprovada como base da obra.
    h.auth
        .contract_execute(
            &m.session,
            ContractCommand::Create {
                context: cctx(&h, &m).await?,
                contract_id: contract.clone(),
                perspective: "revenue".into(),
                kind: "construction".into(),
                regime: "global_price".into(),
                object: "Reforma fictícia por etapas".into(),
            },
            Some(uuid::Uuid::new_v4()),
        )
        .await?;
    let detail = h
        .auth
        .contract_context(
            &m.session,
            &ContractQuery {
                contract: Some(contract.clone()),
            },
        )
        .await?
        .state
        .detail
        .ok_or("detail")?;
    let base = detail
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .ok_or("base")?
        .clone();
    h.auth
        .contract_execute(
            &m.session,
            ContractCommand::AddWork {
                context: cctx(&h, &m).await?,
                contract_id: contract.clone(),
                expected_version: detail.version,
                work_id: base.work_id.clone(),
                budget_id: base.budget_id,
                base_kind: base.base_kind,
                base_id: base.base_id,
            },
            Some(uuid::Uuid::new_v4()),
        )
        .await?;

    let browser = Browser::start(&h).await?;
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('ct-st-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    for part in [
        "Etapas do preço global",
        "Preço global: a medição é por percentual acumulado de cada etapa",
        "Fundação",
        "Valor-base R$ 250,00. Peso no preço global: 100,00%",
        "80,00%",
        "20,00%",
        "Participação na etapa (informativa)",
        "O que impede medir por etapa",
        "está sem critério de entrega",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    // Revisão 025, m5: no rascunho não há suplemento a propor.
    assert!(!page.contains("Propor suplemento formal"), "{page}");
    // O regime aparece antes da tabela de etapas.
    assert_eq!(
        browser
            .execute("const r=document.getElementById('ct-st-regime'),t=document.querySelector('.st-table');return !!(r&&t&&(r.compareDocumentPosition(t)&Node.DOCUMENT_POSITION_FOLLOWING));")
            .await?,
        json!(true)
    );
    let stage = h
        .auth
        .contract_context(
            &m.session,
            &ContractQuery {
                contract: Some(contract.clone()),
            },
        )
        .await?
        .state
        .detail
        .ok_or("detail")?
        .stages
        .groups[0]
        .stages[0]
        .id
        .clone();
    let field = format!("#ct-st-c-{stage}");
    // Critério curto: recusa explicada, texto mantido.
    browser
        .execute(&format!(
            "document.getElementById('ct-st-c-{stage}').focus();"
        ))
        .await?;
    typing(&browser, "Fundação").await?;
    browser.tab_to(&format!("{field}-save")).await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("de 10 a 1.000 caracteres"), "{said}");
    assert_eq!(
        browser
            .execute(&format!(
                "return document.getElementById('ct-st-c-{stage}').value;"
            ))
            .await?,
        json!("Fundação")
    );
    // Só pelo teclado: volta ao campo, completa o critério, Tab até o botão, Enter.
    browser
        .execute(&format!(
            "document.getElementById('ct-st-c-{stage}').focus();"
        ))
        .await?;
    typing(&browser, " concretada e vistoriada").await?;
    browser.tab_to(&format!("{field}-save")).await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(
        said.contains("Critério de entrega da etapa Fundação gravado")
            && said.contains("não mudaram"),
        "{said}"
    );
    browser
        .wait("return document.activeElement?.id==='ct-feedback';", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("A soma das etapas fecha o preço global.")
            && !page.contains("está sem critério de entrega"),
        "{page}"
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "etapas", width).await?;
    }

    // Quem só consulta vê etapas e peso, sem formulários; o texto do critério fica
    // registrado e visível a quem gere ou formaliza (revisão 025, m4; S15).
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('ct-st-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("Registrado; visível a quem gere ou formaliza o contrato")
            && !page.contains("Fundação concretada e vistoriada")
            && page.contains("Peso no preço global: 100,00%"),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return [...document.querySelectorAll('[id^=ct-st-c-]')].some(e=>e.getClientRects().length);")
            .await?,
        json!(false)
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "etapas-consulta", width).await?;
    }
    write_json(
        &h.evidence.join("contract-stages.json"),
        &json!({"contract": "etapas do preço global, gestor e consulta", "widths": [360, 1280], "keyboard": ["critério de entrega"]}),
    )?;
    browser.close().await?;
    Ok(())
}
