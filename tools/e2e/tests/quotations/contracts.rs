//! Issue 23 no navegador: o gestor abre o rascunho na referência de contrato, recebe o
//! código, vê a recusa da execução fora da vigência com os campos mantidos, grava a capa
//! com a outra parte do cadastro e vê o que falta para enviar; quem só consulta vê o
//! contrato sem documento nem e-mail da outra parte e sem formulários. Capturas a 360 e
//! 1280 px. Desde a revisão 023 (I6), a gravação da capa também é feita só pelo teclado,
//! com o foco levado à mensagem e os campos mantidos.
use super::*;
use crate::support::ENTER;

async fn cready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-contract-ready]')?.dataset.contractReady==='true'&&document.querySelector('[data-contract-busy]')?.dataset.contractBusy==='false';", WAIT).await
}
async fn cpress(browser: &Browser, selector: &str) -> TestResult {
    browser.click(selector).await?;
    cready(browser).await
}
async fn cfeedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('ct-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#ct-feedback").await
}
async fn copen(h: &Harness, browser: &Browser, person: &AccountFixture, path: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}{path}", h.app_url)).await?;
    cready(browser).await
}
async fn clayout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    cready(browser).await?;
    browser.click("#ct-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.contracts-page input,.contracts-page select,.contracts-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Contract page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled contract field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("contracts-{label}-{width}.png")))
        .await?;
    Ok(report)
}

/// Data AAAA-MM-DD em Brasília, deslocada em dias (aceita dias no passado).
fn cdate(days: i64) -> String {
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
    .unwrap_or(0);
    let (y, m, d) = civil((now - 3 * 3600).div_euclid(86_400) + days);
    format!("{y:04}-{m:02}-{d:02}")
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn contracts_work_in_the_browser() -> TestResult {
    let h = Harness::start("contracts-interface").await?;
    let a = account(&h, "admin", true).await?;
    let m = account(&h, "gestor", true).await?;
    let r = account(&h, "leitura", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Contratos").await?;
    join(&h, &a, &m, &company_id).await?;
    join(&h, &a, &r, &company_id).await?;
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra Fictícia Contrato", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato Fictício Bloco A",
        Some(work),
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
    h.auth
        .parties_execute(
            &a.session,
            PartyCommand::CreateParty {
                context: pctx(&h, &a).await?,
                kind: PartyKind::Company,
                tax_id: "22333444000181".into(),
                party: PartyInput {
                    name: "Cliente Fictício Ômega".into(),
                    client: true,
                    supplier: false,
                    email: "contato@omega.example.test".into(),
                    ..PartyInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?;

    let browser = Browser::start(&h).await?;
    copen(&h, &browser, &m, "/contratos").await?;
    pick(&browser, "#ct-n-ref", "Contrato Fictício Bloco A").await?;
    pick(&browser, "#ct-n-perspective", "Receita").await?;
    pick(&browser, "#ct-n-kind", "Construção").await?;
    pick(&browser, "#ct-n-regime", "Preço unitário").await?;
    put(&browser, "#ct-n-object", "Construção fictícia do bloco A").await?;
    cpress(&browser, "#ct-n-save").await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("não autoriza execução"), "{said}");
    browser.wait("return /CT-\\d{5}\\/\\d{4}/.test(document.getElementById('ct-detail-heading')?.innerText||'');", WAIT).await?;

    // Execução antes da vigência: recusa explicada e campos mantidos.
    pick(&browser, "#ct-f-counterparty", "Cliente Fictício Ômega").await?;
    for (id, value) in [
        ("#ct-f-proposal", cdate(-40)),
        ("#ct-f-signature", cdate(-30)),
        ("#ct-f-valid_from", cdate(-30)),
        ("#ct-f-valid_to", cdate(400)),
        ("#ct-f-execution_start", cdate(-35)),
        ("#ct-f-term_quantity", "12".into()),
        ("#ct-f-declared", "1.000,00".into()),
        ("#ct-f-retention", "5,00".into()),
        (
            "#ct-f-retention_basis",
            "Sobre cada medição aprovada".into(),
        ),
    ] {
        put(&browser, id, &value).await?;
    }
    pick(&browser, "#ct-f-term_unit", "Meses").await?;
    pick(&browser, "#ct-f-readjust_kind", "Sem reajuste").await?;
    cpress(&browser, "#ct-f-save").await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("antes do início da vigência"), "{said}");
    assert_eq!(
        browser
            .execute("return document.getElementById('ct-f-execution_start').value;")
            .await?,
        json!(cdate(-35))
    );
    put(&browser, "#ct-f-execution_start", &cdate(-20)).await?;
    cpress(&browser, "#ct-f-save").await?;
    let said = cfeedback(&browser).await?;
    assert!(!said.contains("Nada foi gravado"), "{said}");
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("O que falta para enviar"), "{page}");
    assert!(
        page.contains("R$ 1.000,00") && !page.contains("R$ R$"),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return document.getElementById('ct-f-declared').value;")
            .await?,
        json!("1.000,00")
    );
    assert!(
        page.contains("22.333.444/0001-81"),
        "o gestor com consulta ao cadastro vê o documento"
    );
    // Revisão 023, I6: só pelo teclado. Tab até gravar, Enter, o foco vai para a mensagem
    // com o motivo e os campos ficam como estavam.
    put(&browser, "#ct-f-execution_start", &cdate(-35)).await?;
    browser
        .execute("document.getElementById('ct-f-object').focus();")
        .await?;
    browser.tab_to("#ct-f-save").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("antes do início da vigência"), "{said}");
    browser
        .wait("return document.activeElement?.id==='ct-feedback';", WAIT)
        .await?;
    assert_eq!(
        browser
            .execute("return [document.getElementById('ct-f-execution_start').value, document.getElementById('ct-f-declared').value];")
            .await?,
        json!([cdate(-35), "1.000,00"])
    );
    put(&browser, "#ct-f-execution_start", &cdate(-20)).await?;
    browser.tab_to("#ct-f-save").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(!said.contains("Nada foi gravado"), "{said}");
    for width in [360, 1280] {
        clayout(&browser, &h, "rascunho", width).await?;
    }

    // Quem só consulta o contrato: sem documento, e-mail nem formulário.
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait(
            "return !!document.getElementById('ct-detail-heading');",
            WAIT,
        )
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("Cliente Fictício Ômega"), "{page}");
    assert!(
        !page.contains("O que falta para enviar") && page.contains("365 dias corridos)"),
        "{page}"
    );
    assert!(
        !page.contains("22.333.444") && !page.contains("contato@omega"),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return !!document.getElementById('ct-f-object');")
            .await?,
        json!(false)
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "consulta", width).await?;
    }
    write_json(
        &h.evidence.join("contracts.json"),
        &json!({"contract": "rascunho e consulta", "widths": [360, 1280]}),
    )?;
    browser.close().await?;
    Ok(())
}

// Issue 24: serviços contratados.
#[path = "contract_services.rs"]
mod contract_services;

// Issue 25: empreitada global por etapas.
#[path = "contract_stages.rs"]
mod contract_stages;

// Issue 26: cronograma contratual e versões de planejamento.
#[path = "contract_schedule.rs"]
mod contract_schedule;

// Issue 27: autorização de início e ordem de serviço.
#[path = "contract_start_order.rs"]
mod contract_start_order;
