//! Issue 27 no navegador: com o contrato formalizado e o cronograma zero aprovado, o gestor
//! prepara a ordem de início só pelo teclado (emissão, início e documento assinado próprio)
//! e vê o resumo final (o que será autorizado, início, término, valor e pendências); quem
//! tem Formalizar contrato confere e autoriza pelo teclado; a situação passa para Em
//! andamento uma única vez; quem só consulta vê a ordem sem formulários. Capturas a 360 e
//! 1280 px.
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

/// Pessoas e referências de um contrato formalizado com cronograma zero aprovado e a ordem
/// de início assinada já enviada, pronto para preparar e autorizar o início (issues 27 e 28).
pub(super) struct Ready {
    pub a: AccountFixture,
    pub m: AccountFixture,
    pub fo: AccountFixture,
    pub r: AccountFixture,
    pub company_id: String,
    pub work: String,
    pub contract: String,
    pub order_doc: String,
}

pub(super) async fn ready(h: &Harness) -> TestResult<Ready> {
    Box::pin(ready_as(h, "revenue")).await
}

/// Contrato formalizado da obra. Em `expense` a empresa contrata (issue 29: advertência ao
/// fornecedor); a outra parte do cadastro é então também fornecedora.
#[allow(clippy::too_many_lines)]
pub(super) async fn ready_as(h: &Harness, perspective: &str) -> TestResult<Ready> {
    let a = account(h, "admin", true).await?;
    let e = account(h, "editor", true).await?;
    let c = account(h, "conf", true).await?;
    let ap = account(h, "aprova", true).await?;
    let m = account(h, "gestor", true).await?;
    let fo = account(h, "formaliza", true).await?;
    let ch = account(h, "altera", true).await?;
    let r = account(h, "leitura", true).await?;
    let company_id = company(h, &a, "Construtora Fictícia Ordem de Início").await?;
    for x in [&e, &c, &ap, &m, &fo, &ch, &r] {
        join(h, &a, x, &company_id).await?;
    }
    let work = new_scope(
        h,
        &a,
        ScopeKind::Work,
        "Obra Fictícia Ordem de Início",
        None,
    )
    .await?;
    let contract = new_scope(
        h,
        &a,
        ScopeKind::Contract,
        "Contrato Fictício Ordem de Início",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        h,
        &a,
        ScopeKind::Budget,
        "Orçamento Fictício Ordem de Início",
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
        grant(h, &a, who, &budget_scope, role, all).await?;
    }
    grant_up_to(
        h,
        &a,
        &ap,
        &budget_scope,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveBudget],
        "100000",
    )
    .await?;
    grant(
        h,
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
        h,
        &a,
        &fo,
        &contract,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::FormalizeContract],
        "100000",
    )
    .await?;
    grant_up_to(
        h,
        &a,
        &ch,
        &contract,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveChange],
        "100000",
    )
    .await?;
    grant(
        h,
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
                    context: scope(h, &a).await?,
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
                context: pctx(h, &a).await?,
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
                context: pctx(h, &a).await?,
                kind: PartyKind::Company,
                tax_id: "22333444000181".into(),
                party: PartyInput {
                    name: "Cliente Fictício Ordem de Início".into(),
                    client: true,
                    supplier: perspective == "expense",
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
        .find(|x| x.name == "Cliente Fictício Ordem de Início")
        .ok_or("party")?
        .id;

    // Orçamento com dois serviços de preço digitado, finalizado e aprovado.
    let kind = brun(
        h,
        &a,
        BudgetCommand::CreateServiceGroup {
            context: bcontext(h, &a).await?,
            code: "SRV".into(),
            name: "Serviços fictícios".into(),
        },
    )
    .await?
    .subject
    .ok_or("group")?;
    let budget = brun(
        h,
        &a,
        BudgetCommand::CreateBudget {
            context: bcontext(h, &a).await?,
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
        h,
        &a,
        BudgetCommand::AddManager {
            context: bcontext(h, &a).await?,
            budget_id: budget.clone(),
            user_email: e.email.clone(),
        },
    )
    .await?;
    let r1 = rev_of(h, &e, &budget).await?;
    brun(
        h,
        &e,
        BudgetCommand::OpenEdit {
            context: bcontext(h, &e).await?,
            revision_id: r1.id.clone(),
        },
    )
    .await?;
    let lease = rev_of(h, &e, &budget)
        .await?
        .allocation
        .and_then(|x| x.lease_id)
        .ok_or("lease")?;
    on_sheet(
        h,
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
    let group = rev_of(h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Serviços")
        .ok_or("group row")?
        .id;
    on_sheet(
        h,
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
    let stage = rev_of(h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Fundação")
        .ok_or("stage row")?
        .id;
    for (code, q, pu) in [("P-01", "2", "100"), ("P-02", "1", "50")] {
        on_sheet(
            h,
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
        h,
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
        h,
        &e,
        &budget,
        &lease,
        SheetChange::Linearize { group_ids: vec![] },
    )
    .await?;
    let org = scope(h, &a).await?;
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
                    name: "Engenheira Fictícia Ordem de Início".into(),
                    council: Some(Council::Crea),
                    registration: "SC765497".into(),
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
        .find(|x| x.name == "Engenheira Fictícia Ordem de Início")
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
        h,
        &e,
        BudgetCommand::UpdateHeader {
            context: bcontext(h, &e).await?,
            budget_id: budget.clone(),
            expected_version: header.version,
            title: header.title.clone(),
            nature: header.nature.clone(),
            technical_professional_id: Some(professional),
        },
    )
    .await?;
    brun(
        h,
        &e,
        BudgetCommand::ReleaseEdit {
            context: bcontext(h, &e).await?,
            revision_id: r1.id.clone(),
            lease_id: lease,
        },
    )
    .await?;
    for (who, approve) in [(&c, false), (&ap, true)] {
        let rev = rev_of(h, who, &budget).await?;
        let review = rev.review.as_ref().ok_or("review")?;
        let (review_hash, sections) = (
            review.hash.clone(),
            review.sections.iter().map(|s| s.hash.clone()).collect(),
        );
        brun(
            h,
            who,
            BudgetCommand::Review {
                context: bcontext(h, who).await?,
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
    let original = signed(h, &m, &contract, "Contrato assinado fictício").await?;
    cdo(
        h,
        &m,
        ContractCommand::Create {
            context: cctx(h, &m).await?,
            contract_id: contract.clone(),
            perspective: perspective.into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Reforma fictícia com cronograma".into(),
        },
    )
    .await?;
    let d = detail(h, &m, &contract).await?;
    let base = d
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .ok_or("base")?
        .clone();
    cdo(
        h,
        &m,
        ContractCommand::AddWork {
            context: cctx(h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            work_id: base.work_id.clone(),
            budget_id: base.budget_id,
            base_kind: base.base_kind,
            base_id: base.base_id,
        },
    )
    .await?;
    let d = detail(h, &m, &contract).await?;
    let cover = CoverInput {
        perspective: perspective.into(),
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
        h,
        &m,
        ContractCommand::SaveCover {
            context: cctx(h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            cover: Box::new(cover),
        },
    )
    .await?;
    let d = detail(h, &m, &contract).await?;
    if !d.services.pending_notes.is_empty() {
        cdo(
            h,
            &m,
            ContractCommand::JustifyOrigins {
                context: cctx(h, &m).await?,
                contract_id: contract.clone(),
                expected_version: d.version,
                service_ids: d.services.pending_notes.clone(),
                note: "Preços digitados conferidos com a proposta fictícia".into(),
            },
        )
        .await?;
    }
    let d = detail(h, &m, &contract).await?;
    assert!(d.missing.is_empty(), "{:?}", d.missing);
    cdo(
        h,
        &m,
        ContractCommand::Submit {
            context: cctx(h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
        },
    )
    .await?;
    let d = detail(h, &fo, &contract).await?;
    cdo(
        h,
        &fo,
        ContractCommand::Formalize {
            context: cctx(h, &fo).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
        },
    )
    .await?;

    // Cronograma zero aprovado por quem aprova alterações (fora do navegador; a tela do
    // cronograma tem teste próprio).
    let d = detail(h, &m, &contract).await?;
    cdo(
        h,
        &m,
        ContractCommand::OpenSchedule {
            context: cctx(h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            end_date: String::new(),
            effective_from: String::new(),
            reason: String::new(),
            document_id: String::new(),
            memory: String::new(),
        },
    )
    .await?;
    let d = detail(h, &m, &contract).await?;
    let zero = d.schedule.versions.first().ok_or("zero")?.clone();
    cdo(
        h,
        &m,
        ContractCommand::SaveScheduleGroup {
            context: cctx(h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            schedule_id: zero.id.clone(),
            schedule_version: zero.version,
            group_id: zero.groups[0].id.clone(),
            percents: vec![],
            linear: true,
        },
    )
    .await?;
    let d = detail(h, &ch, &contract).await?;
    let zero = d.schedule.versions.first().ok_or("zero")?.clone();
    cdo(
        h,
        &ch,
        ContractCommand::ApproveSchedule {
            context: cctx(h, &ch).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            schedule_id: zero.id.clone(),
            schedule_version: zero.version,
        },
    )
    .await?;
    let order_doc = signed(h, &m, &contract, "Ordem de início fictícia assinada").await?;
    let planned = detail(h, &m, &contract).await?.start_order.planned_start;
    assert_eq!(planned, cdate(-20));
    Ok(Ready {
        a,
        m,
        fo,
        r,
        company_id,
        work,
        contract,
        order_doc,
    })
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
#[allow(clippy::too_many_lines)]
async fn contract_start_order_works_in_the_browser() -> TestResult {
    let h = Harness::start("contract-start-order-interface").await?;
    let Ready {
        m, fo, r, contract, ..
    } = ready(&h).await?;

    // Gestor: prepara a ordem pelo teclado; a situação continua A iniciar.
    let browser = Browser::start(&h).await?;
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('so-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("Ir para a ordem de início") && page.contains("Situação: A iniciar"),
        "{page}"
    );
    // Revisão 027, M6: o texto da tela não expõe detalhe de implementação.
    let section = browser.text("#ordem-inicio").await?;
    assert!(
        section.contains("O término é calculado pelo sistema") && !section.contains("servidor"),
        "{section}"
    );
    put(&browser, "#so-p-issued", &cdate(-25)).await?;
    pick(&browser, "#so-p-doc", "Ordem de início fictícia assinada").await?;
    browser
        .execute("document.getElementById('so-heading').setAttribute('tabindex','-1');document.getElementById('so-heading').focus();")
        .await?;
    browser.tab_to("#so-p-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Ordem de início nº 1 preparada"), "{said}");
    assert!(said.contains("continua A iniciar"), "{said}");
    browser
        .wait(
            "return !!document.querySelector('.so-order[data-state=draft]');",
            WAIT,
        )
        .await?;
    let page = browser.text(".contracts-page").await?;
    for part in [
        "Resumo do que será autorizado",
        "Início da execução",
        "Término previsto",
        "6 meses",
        "Valor do contrato",
        "sem alteração pela ordem",
        "Ordem de início fictícia assinada",
        "Você preparou esta ordem",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    for width in [360, 1280] {
        clayout(&browser, &h, "ordem-inicio-preparada", width).await?;
    }

    // Quem formaliza: confere o resumo e autoriza pelo teclado.
    copen(
        &h,
        &browser,
        &fo,
        &format!("/contratos?contrato={contract}"),
    )
    .await?;
    browser
        .wait("return !!document.getElementById('so-a-authorize');", WAIT)
        .await?;
    for width in [360, 1280] {
        clayout(&browser, &h, "ordem-inicio-autorizar", width).await?;
    }
    browser
        .execute("document.getElementById('so-heading').setAttribute('tabindex','-1');document.getElementById('so-heading').focus();")
        .await?;
    browser.tab_to("#so-a-authorize").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Em andamento"), "{said}");
    assert!(said.contains("A vigência do contrato não mudou"), "{said}");
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("Situação: Em andamento"), "{page}");
    assert!(
        page.contains("Execução iniciada pela ordem de início nº 1"),
        "{page}"
    );
    assert!(
        detail(&h, &fo, &contract).await?.execution_status == "in_progress",
        "situação"
    );
    assert_eq!(
        browser
            .execute("return !!document.getElementById('so-a-authorize') && document.getElementById('so-a-authorize').getClientRects().length>0;")
            .await?,
        json!(false)
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "ordem-inicio-autorizada", width).await?;
    }

    // Quem só consulta: a ordem autorizada, sem formulários.
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('so-heading');", WAIT)
        .await?;
    assert_eq!(
        browser
            .execute("return [...document.getElementById('so-heading').closest('section').querySelectorAll('input,textarea,select,button')].filter(e=>e.getClientRects().length).map(e=>e.id||e.innerText);")
            .await?,
        json!([])
    );
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("Autorizada"), "{page}");
    write_json(
        &h.evidence.join("contract-start-order.json"),
        &json!({"contract": "ordem de início preparada, autorizada e consultada", "widths": [360, 1280], "keyboard": ["preparar ordem de início", "autorizar início da execução"]}),
    )?;
    browser.close().await?;
    Ok(())
}

// Issue 28: diário de obra, fotos e registros de campo.
#[path = "field_diary.rs"]
mod field_diary;
#[path = "quality.rs"]
mod quality;
// Issue 30: paralisação, retomada e ajuste de prazo.
#[path = "contract_pause.rs"]
mod contract_pause;
// Issue 31: capa e cronologia das medições.
#[path = "contract_measurement.rs"]
mod contract_measurement;
