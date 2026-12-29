//! Issue 26 no navegador: com o contrato formalizado, o gestor abre o cronograma zero e o
//! distribui só pelo teclado, vê o calendário antes das datas, a tabela e o gráfico
//! equivalentes e os marcos; quem aprova alterações aprova; o gestor abre a reprogramação
//! com instrumento assinado e vê a comparação entre original, vigente e proposta; quem só
//! consulta vê as versões sem formulários e sem o motivo. Capturas a 360 e 1280 px.
use super::*;
use crate::support::ENTER;
use canteiro_application::auth::organizations::ContractQuery;
use canteiro_contracts::contracts::{ContractCommand, ContractContext, ContractDetail, CoverInput};
use canteiro_domain::documents::samples;

const SESSION: &str = "__Host-canteiro-session";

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

async fn detail(h: &Harness, p: &AccountFixture, contract: &str) -> TestResult<ContractDetail> {
    Ok(h.auth
        .contract_context(
            &p.session,
            &ContractQuery {
                contract: Some(contract.into()),
            },
        )
        .await?
        .state
        .detail
        .ok_or("detail")?)
}

async fn cdo(h: &Harness, p: &AccountFixture, command: ContractCommand) -> TestResult<String> {
    Ok(h.auth
        .contract_execute(&p.session, command, Some(uuid::Uuid::new_v4()))
        .await?
        .message)
}

/// Documento da categoria Contrato enviado pela API, inspecionado pelo servidor e com a
/// assinatura externa registrada, como a pessoa faria na tela de documentos.
async fn signed(
    h: &Harness,
    p: &AccountFixture,
    scope_id: &str,
    title: &str,
) -> TestResult<String> {
    let state = h
        .auth
        .documents_context(&p.session, Some(scope_id), None, None)
        .await?;
    let org = state.state.organization.as_ref().ok_or("organization")?;
    let context =
        json!({"organization_id": org.id, "context_version": state.state.context_version});
    let bytes = samples::pdf(title);
    let post = |body: Value, csrf: String| {
        h.http
            .post(format!("{}/api/documentos/comando", h.app_url))
            .header("cookie", format!("{SESSION}={}", p.session))
            .header("origin", &h.app_url)
            .header("x-csrf-token", csrf)
            .header("x-operation-key", uuid::Uuid::new_v4().to_string())
            .json(&body)
            .send()
    };
    let opened = post(
        json!({"command":"start_upload","context":context,"scope_id":scope_id,"document_id":null,"expected_version":null,
            "title":title,"category":"contrato","description":"Instrumento fictício assinado","file_name":"instrumento.pdf","size":bytes.len()}),
        state.csrf.clone(),
    )
    .await?;
    assert_eq!(opened.status(), 200, "{}", opened.text().await?);
    let opened: Value = opened.json().await?;
    let upload = opened["upload"]["upload_id"]
        .as_str()
        .ok_or("upload")?
        .to_owned();
    let sent = h
        .http
        .put(format!(
            "{}/api/documentos/envios/{upload}/conteudo",
            h.app_url
        ))
        .header("cookie", format!("{SESSION}={}", p.session))
        .header("origin", &h.app_url)
        .header("x-csrf-token", &state.csrf)
        .header("content-length", bytes.len().to_string())
        .body(bytes.clone())
        .send()
        .await?;
    assert!(sent.status().is_success(), "{}", sent.text().await?);
    let mut found = None;
    for _ in 0..60 {
        let s = h
            .auth
            .documents_context(&p.session, Some(scope_id), None, None)
            .await?;
        if let Some(d) = s.state.documents.iter().find(|d| d.title == title) {
            found = Some(d.id.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let document = found.ok_or("documento não ficou disponível")?;
    let s = h
        .auth
        .documents_context(&p.session, Some(scope_id), Some(&document), None)
        .await?;
    let v = s.state.detail.as_ref().ok_or("detail")?.versions[0].clone();
    let signed = post(
        json!({"command":"register_signature","context":{"organization_id": org.id, "context_version": s.state.context_version},
            "document_id":document,"version_id":v.id,"sha256":v.sha256,"kind":"external_electronic",
            "signer_name":"Signatária Fictícia","signer_role":"Representante","signed_on":cdate(-30)}),
        s.csrf.clone(),
    )
    .await?;
    assert_eq!(signed.status(), 200, "{}", signed.text().await?);
    Ok(document)
}

async fn chart_matches_table(browser: &Browser) -> TestResult {
    // O gráfico tem rótulo próprio e a tabela ao lado tem os mesmos períodos.
    let r = browser
        .execute("const v=document.querySelector('.sc-version');const s=v.querySelector('svg[role=img]');const pts=s.querySelector('polyline').getAttribute('points').trim().split(' ').length;const rows=v.querySelectorAll('.sc-table tbody tr').length;return [!!s.getAttribute('aria-label'),pts-1===rows,rows];")
        .await?;
    assert_eq!(r[0], json!(true), "{r}");
    assert_eq!(r[1], json!(true), "{r}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
#[allow(clippy::too_many_lines)]
async fn contract_schedule_works_in_the_browser() -> TestResult {
    let h = Harness::start("contract-schedule-interface").await?;
    let a = account(&h, "admin", true).await?;
    let e = account(&h, "editor", true).await?;
    let c = account(&h, "conf", true).await?;
    let ap = account(&h, "aprova", true).await?;
    let m = account(&h, "gestor", true).await?;
    let fo = account(&h, "formaliza", true).await?;
    let ch = account(&h, "altera", true).await?;
    let r = account(&h, "leitura", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Cronograma").await?;
    for x in [&e, &c, &ap, &m, &fo, &ch, &r] {
        join(&h, &a, x, &company_id).await?;
    }
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra Fictícia Cronograma", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato Fictício Cronograma",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento Fictício Cronograma",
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
        vec![
            AccessAction::View,
            AccessAction::ManageContract,
            AccessAction::AttachDocument,
        ],
    )
    .await?;
    grant_up_to(
        &h,
        &a,
        &fo,
        &contract,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::FormalizeContract],
        "100000",
    )
    .await?;
    grant_up_to(
        &h,
        &a,
        &ch,
        &contract,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveChange],
        "100000",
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
    for (scope_id, action, threshold) in [
        (&budget_scope, AccessAction::ApproveBudget, "100000"),
        (&contract, AccessAction::ApproveChange, "0"),
        (&contract, AccessAction::AuthorizePayment, "0"),
    ] {
        h.auth
            .access_execute(
                &a.session,
                AccessCommand::SetPolicy {
                    context: scope(&h, &a).await?,
                    scope_id: scope_id.clone(),
                    action,
                    threshold: threshold.parse()?,
                    approvals_above_threshold: 1,
                    segregate_proposer: true,
                    expected_version: None,
                },
            )
            .await?;
    }
    // Outra parte do cadastro, escolhida pelo gestor que consulta os cadastros.
    let member = h
        .auth
        .organizations_context(&a.session)
        .await?
        .state
        .active
        .ok_or("company")?
        .members
        .into_iter()
        .find(|x| x.email == m.email)
        .ok_or("member")?
        .id;
    h.auth
        .parties_execute(
            &a.session,
            PartyCommand::SetCapability {
                context: pctx(&h, &a).await?,
                user_id: member,
                capability: Capability::PartiesView,
                granted: true,
                reason: "Escolhe a outra parte dos contratos".into(),
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?;
    let client = h
        .auth
        .parties_execute(
            &a.session,
            PartyCommand::CreateParty {
                context: pctx(&h, &a).await?,
                kind: PartyKind::Company,
                tax_id: "22333444000181".into(),
                party: PartyInput {
                    name: "Cliente Fictício Cronograma".into(),
                    client: true,
                    supplier: false,
                    ..PartyInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?
        .state
        .parties
        .into_iter()
        .find(|x| x.name == "Cliente Fictício Cronograma")
        .ok_or("party")?
        .id;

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
            title: "Reforma fictícia programada".into(),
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
                    name: "Engenheira Fictícia Cronograma".into(),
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
        .find(|x| x.name == "Engenheira Fictícia Cronograma")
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

    // Contrato formalizado: rascunho, obra, capa com instrumento assinado, envio e
    // formalização por outra pessoa.
    let original = signed(&h, &m, &contract, "Contrato assinado fictício").await?;
    cdo(
        &h,
        &m,
        ContractCommand::Create {
            context: cctx(&h, &m).await?,
            contract_id: contract.clone(),
            perspective: "revenue".into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Reforma fictícia com cronograma".into(),
        },
    )
    .await?;
    let d = detail(&h, &m, &contract).await?;
    let base = d
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .ok_or("base")?
        .clone();
    cdo(
        &h,
        &m,
        ContractCommand::AddWork {
            context: cctx(&h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            work_id: base.work_id.clone(),
            budget_id: base.budget_id,
            base_kind: base.base_kind,
            base_id: base.base_id,
        },
    )
    .await?;
    let d = detail(&h, &m, &contract).await?;
    let cover = CoverInput {
        perspective: "revenue".into(),
        kind: "construction".into(),
        regime: "unit_price".into(),
        object: "Reforma fictícia com cronograma".into(),
        counterparty_id: client,
        proposal_date: cdate(-40),
        signature_date: cdate(-30),
        valid_from: cdate(-30),
        valid_to: cdate(400),
        execution_start: cdate(-20),
        term_quantity: "6".into(),
        term_unit: "months".into(),
        declared_value: d
            .values
            .calculated
            .replace("R$ ", "")
            .replace('.', "")
            .replace(',', "."),
        readjust_kind: "none".into(),
        calendar_policy: "DIAS_FIXOS_SICOP".into(),
        retention_percent: "5".into(),
        retention_basis: "Sobre cada medição aprovada".into(),
        document_id: original.clone(),
        ..CoverInput::default()
    };
    cdo(
        &h,
        &m,
        ContractCommand::SaveCover {
            context: cctx(&h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            cover: Box::new(cover),
        },
    )
    .await?;
    let d = detail(&h, &m, &contract).await?;
    if !d.services.pending_notes.is_empty() {
        cdo(
            &h,
            &m,
            ContractCommand::JustifyOrigins {
                context: cctx(&h, &m).await?,
                contract_id: contract.clone(),
                expected_version: d.version,
                service_ids: d.services.pending_notes.clone(),
                note: "Preços digitados conferidos com a proposta fictícia".into(),
            },
        )
        .await?;
    }
    let d = detail(&h, &m, &contract).await?;
    assert!(d.missing.is_empty(), "{:?}", d.missing);
    cdo(
        &h,
        &m,
        ContractCommand::Submit {
            context: cctx(&h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
        },
    )
    .await?;
    let d = detail(&h, &fo, &contract).await?;
    cdo(
        &h,
        &fo,
        ContractCommand::Formalize {
            context: cctx(&h, &fo).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
        },
    )
    .await?;

    // Gestor: calendário antes das datas; abre o cronograma zero e distribui pelo teclado.
    let browser = Browser::start(&h).await?;
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('sc-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("Cronograma contratual") && page.contains("Mensal de 30 dias"),
        "{page}"
    );
    browser
        .execute("document.getElementById('sc-heading').scrollIntoView();")
        .await?;
    browser
        .execute("document.getElementById('sc-heading').setAttribute('tabindex','-1');document.getElementById('sc-heading').focus();")
        .await?;
    browser.tab_to("#sc-o-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Cronograma zero aberto"), "{said}");
    browser
        .wait(
            "return !!document.querySelector('.sc-version[data-role=zero_draft]');",
            WAIT,
        )
        .await?;
    // Primeiro período digitado com vírgula; o restante pelos dias.
    let first = browser
        .execute("return document.querySelector('.sc-version input.sc-in').id;")
        .await?;
    let first = first.as_str().ok_or("cell")?.to_owned();
    put(&browser, &format!("#{first}"), "110,5").await?;
    let save = browser
        .execute("return [...document.querySelectorAll('.sc-groups button')].findIndex(b=>b.innerText.startsWith('Gravar'));")
        .await?;
    assert_eq!(save, json!(0));
    browser
        .execute(&format!("document.getElementById('{first}').focus();"))
        .await?;
    browser.key("\u{e004}").await?;
    browser
        .execute("document.querySelector('.sc-groups button').focus();")
        .await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Nada foi gravado"), "{said}");
    assert_eq!(
        browser
            .execute(&format!("return document.getElementById('{first}').value;"))
            .await?,
        json!("110,5")
    );
    browser
        .execute("[...document.querySelectorAll('.sc-groups button')].find(b=>b.innerText.startsWith('Distribuir')).focus();")
        .await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Fecha 100%"), "{said}");
    // O percentual gravado volta ao campo com vírgula, como a pessoa digita.
    let shown = browser
        .execute(&format!("return document.getElementById('{first}').value;"))
        .await?;
    assert!(
        shown
            .as_str()
            .is_some_and(|v| v.contains(',') && !v.contains('.')),
        "{shown}"
    );
    let page = browser.text(".contracts-page").await?;
    for part in [
        "Cronograma zero em preparação",
        "Início da execução",
        "Término do cronograma",
        "100,00%",
        "Exportar Cronograma zero (CSV)",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    chart_matches_table(&browser).await?;
    for width in [360, 1280] {
        clayout(&browser, &h, "cronograma-proposta", width).await?;
    }

    // Quem aprova alterações aprova pelo teclado.
    copen(
        &h,
        &browser,
        &ch,
        &format!("/contratos?contrato={contract}"),
    )
    .await?;
    browser
        .wait("return !!document.getElementById('sc-a-approve');", WAIT)
        .await?;
    browser
        .execute("document.getElementById('sc-heading').setAttribute('tabindex','-1');document.getElementById('sc-heading').focus();")
        .await?;
    browser.tab_to("#sc-a-approve").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("original e o vigente"), "{said}");

    // Reprogramação com término maior: instrumento assinado próprio e memória.
    let addendum = signed(&h, &m, &contract, "Termo aditivo de prazo fictício").await?;
    let current = detail(&h, &m, &contract).await?.schedule.current_end;
    let offset = (0..400).find(|k| cdate(*k) == current).ok_or("término")?;
    let longer = cdate(offset + 30);
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('sc-o-reason');", WAIT)
        .await?;
    put(&browser, "#sc-o-end", &longer).await?;
    put(&browser, "#sc-o-from", &cdate(15)).await?;
    put(
        &browser,
        "#sc-o-reason",
        "Chuvas fictícias acima da média atrasaram a fundação",
    )
    .await?;
    pick(&browser, "#sc-o-doc", "Termo aditivo de prazo fictício").await?;
    put(
        &browser,
        "#sc-o-memory",
        "Trinta dias a mais pelo atraso fictício da fundação",
    )
    .await?;
    browser.tab_to("#sc-o-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Reprogramação 1 aberta"), "{said}");
    let page = browser.text(".contracts-page").await?;
    for part in [
        "Comparação entre a versão original, a vigente e a proposta",
        "Proposta de revisão",
        "Original e vigente",
        "Termo aditivo de prazo fictício",
        "encerrado, fica como estava",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    let _ = addendum;
    for width in [360, 1280] {
        clayout(&browser, &h, "cronograma-reprogramacao", width).await?;
    }

    // Quem só consulta: versões, tabela e gráfico, sem formulários e sem o motivo.
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('sc-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("Registrado; visível a quem gere ou formaliza o contrato")
            && !page.contains("Chuvas fictícias")
            && page.contains("Exportar Cronograma zero (CSV)"),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return [...document.getElementById('sc-heading').closest('section').querySelectorAll('input,textarea,select,button')].filter(e=>e.getClientRects().length).map(e=>e.id||e.innerText);")
            .await?,
        json!([])
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "cronograma-consulta", width).await?;
    }
    // Exportação pela mesma sessão: anexo CSV com a versão e o calendário.
    let v0 = detail(&h, &r, &contract)
        .await?
        .schedule
        .versions
        .iter()
        .find(|v| v.number == 0)
        .ok_or("v0")?
        .id
        .clone();
    let file = h
        .http
        .get(format!(
            "{}/api/contratos/cronograma/exportar?contrato={contract}&versao={v0}",
            h.app_url
        ))
        .header("cookie", format!("{SESSION}={}", r.session))
        .send()
        .await?;
    assert_eq!(file.status(), 200);
    assert!(
        file.headers()["content-disposition"]
            .to_str()?
            .contains("attachment"),
        "{:?}",
        file.headers()
    );
    let text = file.text().await?;
    assert!(
        text.contains("Cronograma zero") && text.contains("Mensal de 30 dias"),
        "{text}"
    );
    write_json(
        &h.evidence.join("contract-schedule.json"),
        &json!({"contract": "cronograma zero, aprovação, reprogramação e consulta", "widths": [360, 1280], "keyboard": ["abrir cronograma zero", "gravar grupo", "distribuir pelos dias", "aprovar cronograma", "abrir reprogramação"]}),
    )?;
    browser.close().await?;
    Ok(())
}
