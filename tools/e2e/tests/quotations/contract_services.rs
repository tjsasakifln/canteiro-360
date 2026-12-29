//! Issue 24 no navegador: o gestor abre o contrato com a revisão aprovada como base da
//! obra, vê os itens copiados com origem e pendências, justifica a origem dos preços
//! digitados só pelo teclado, grava uma incidência percentual com rateio e uma dimensão
//! da obra; quem só consulta vê os serviços sem formulários. Capturas a 360 e 1280 px.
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
async fn contract_services_work_in_the_browser() -> TestResult {
    let h = Harness::start("contract-services-interface").await?;
    let a = account(&h, "admin", true).await?;
    let e = account(&h, "editor", true).await?;
    let c = account(&h, "conf", true).await?;
    let ap = account(&h, "aprova", true).await?;
    let m = account(&h, "gestor", true).await?;
    let r = account(&h, "leitura", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Serviços Contratados").await?;
    for x in [&e, &c, &ap, &m, &r] {
        join(&h, &a, x, &company_id).await?;
    }
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra Fictícia Serviços", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato Fictício Serviços",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento Fictício Serviços",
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
            title: "Etapa única".into(),
            service_group_id: None,
        },
    )
    .await?;
    let stage = rev_of(&h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Etapa única")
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
                    name: "Engenheira Fictícia Serviços".into(),
                    council: Some(Council::Crea),
                    registration: "SC765498".into(),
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
        .find(|x| x.name == "Engenheira Fictícia Serviços")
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
                regime: "unit_price".into(),
                object: "Reforma fictícia contratada".into(),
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
        .wait("return !!document.getElementById('ct-sv-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    for part in [
        "Serviços contratados",
        "P-01 Serviço fictício P-01",
        "R$ 200,00",
        "R$ 250,00",
        "origem sem justificativa",
        "revisão 1",
        "Saldo sem execução",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    // Só pelo teclado: Tab até a justificativa, digita, Tab até o botão, Enter; o foco vai
    // para a mensagem.
    browser
        .execute("document.getElementById('ct-w-add').focus();")
        .await?;
    browser.tab_to("#ct-j-note").await?;
    typing(&browser, "Proposta avulsa de fornecedor arquivada na obra").await?;
    browser.tab_to("#ct-j-save").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Origem de 2 item(ns) justificada"), "{said}");
    browser
        .wait("return document.activeElement?.id==='ct-feedback';", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("Justificativa: Proposta avulsa")
            && !page.contains("origem sem justificativa"),
        "{page}"
    );

    // Taxa acima do limite: recusa explicada, campos mantidos.
    browser
        .execute("document.getElementById('ct-i-tcode').focus();")
        .await?;
    typing(&browser, "ADM").await?;
    for (id, text) in [
        ("#ct-i-tname", "Despesas indiretas"),
        ("#ct-i-code", "INC-1"),
        ("#ct-i-desc", "Despesas indiretas da obra"),
        ("#ct-i-rate", "1001"),
    ] {
        browser.tab_to(id).await?;
        typing(&browser, text).await?;
    }
    pick(&browser, "#ct-i-unit", "un").await?;
    browser.tab_to("#ct-i-t-SRV").await?;
    browser.key(" ").await?;
    let share = format!("#ct-i-s-{}", base.work_id);
    browser.tab_to(&share).await?;
    typing(&browser, "100").await?;
    browser.tab_to("#ct-i-save").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("até 1.000%"), "{said}");
    assert_eq!(
        browser
            .execute("return [document.getElementById('ct-i-code').value, document.getElementById('ct-i-t-SRV').checked];")
            .await?,
        json!(["INC-1", true])
    );
    put(&browser, "#ct-i-rate", "10").await?;
    cpress(&browser, "#ct-i-save").await?;
    let said = cfeedback(&browser).await?;
    assert!(
        said.contains("valor R$ 25,00") && said.contains("versão 1"),
        "{said}"
    );
    pick(&browser, "#ct-d-unit", "km").await?;
    put(&browser, "#ct-d-qty", "2,5").await?;
    cpress(&browser, "#ct-d-save").await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("2,5 km"), "{said}");
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("R$ 275,00") && page.contains("Versão 1 da lista"),
        "{page}"
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "servicos", width).await?;
    }

    // Quem só consulta vê os serviços, sem formulários.
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('ct-sv-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("P-02 Serviço fictício P-02") && page.contains("R$ 25,00"),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return [!!document.getElementById('ct-j-note'), !!document.getElementById('ct-i-save'), !!document.getElementById('ct-d-save')].some(Boolean) && [...document.querySelectorAll('#ct-i-save,#ct-d-save,#ct-j-save')].some(e=>e.getClientRects().length);")
            .await?,
        json!(false)
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "servicos-consulta", width).await?;
    }
    write_json(
        &h.evidence.join("contract-services.json"),
        &json!({"contract": "serviços contratados, gestor e consulta", "widths": [360, 1280], "keyboard": ["justificativa", "incidência"]}),
    )?;
    browser.close().await?;
    Ok(())
}
