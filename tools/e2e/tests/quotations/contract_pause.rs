//! Issue 30 no navegador: com o contrato Em andamento, o gestor abre a ordem de paralisação
//! pelo teclado, vê a recusa sem a foto histórica com o que digitou mantido, prepara a
//! ordem do contrato inteiro; quem tem Formalizar contrato autoriza pelo teclado e a
//! situação passa para Paralisado; o gestor prepara a retomada (3 dias, de 10 a 7 dias
//! atrás) e quem formaliza autoriza; a frente mostra os dias, a projeção e a vigência sem
//! alteração; o gestor prepara o registro de ajuste de prazo; quem só consulta vê tudo sem
//! formulários. Capturas a 360 e 1280 px.
use super::*;
use crate::support::ENTER;
use canteiro_domain::field_diary::samples as photo;

const SESSION: &str = "__Host-canteiro-session";

/// Foto da categoria Fotografia do contrato, enviada pela API de documentos.
async fn photo_doc(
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
    let bytes = photo::jpeg_with_xmp();
    let opened = h
        .http
        .post(format!("{}/api/documentos/comando", h.app_url))
        .header("cookie", format!("{SESSION}={}", p.session))
        .header("origin", &h.app_url)
        .header("x-csrf-token", &state.csrf)
        .header("x-operation-key", uuid::Uuid::new_v4().to_string())
        .json(&json!({"command":"start_upload","context":context,"scope_id":scope_id,"document_id":null,"expected_version":null,
            "title":title,"category":"fotografia","description":"Foto fictícia da frente","file_name":"frente.jpg","size":bytes.len()}))
        .send()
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
    for _ in 0..60 {
        let s = h
            .auth
            .documents_context(&p.session, Some(scope_id), None, None)
            .await?;
        if let Some(d) = s.state.documents.iter().find(|d| d.title == title) {
            return Ok(d.id.clone());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err("foto não ficou disponível".into())
}

/// Leva o foco ao título da seção e chega ao controle só pelo teclado.
async fn tab_from_heading(browser: &Browser, target: &str) -> TestResult {
    browser
        .execute("const h=document.getElementById('pz-heading');h.setAttribute('tabindex','-1');h.focus();")
        .await?;
    browser.tab_to(target).await?;
    Ok(())
}

async fn visible(browser: &Browser, id: &str) -> TestResult<bool> {
    Ok(browser
        .execute(&format!(
            "const e=document.getElementById({});return !!e&&e.getClientRects().length>0;",
            serde_json::to_string(id)?
        ))
        .await?
        == json!(true))
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn contract_pause_works_in_the_browser() -> TestResult {
    // O futuro do ensaio é grande; fica no heap para não estourar a pilha da thread.
    Box::pin(contract_pause_works_in_the_browser_body()).await
}

#[allow(clippy::too_many_lines)]
async fn contract_pause_works_in_the_browser_body() -> TestResult {
    let h = Harness::start("contract-pause-interface").await?;
    let Ready {
        m,
        fo,
        r,
        contract,
        order_doc,
        ..
    } = ready(&h).await?;
    // Início autorizado pela API (a tela da ordem tem teste próprio).
    let d = detail(&h, &m, &contract).await?;
    cdo(
        &h,
        &m,
        ContractCommand::PrepareStartOrder {
            context: cctx(&h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            issued_on: cdate(-25),
            start_date: cdate(-20),
            document_id: order_doc,
        },
    )
    .await?;
    let d = detail(&h, &fo, &contract).await?;
    let order = d.start_order.orders.first().ok_or("order")?.clone();
    cdo(
        &h,
        &fo,
        ContractCommand::AuthorizeStartOrder {
            context: cctx(&h, &fo).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            order_id: order.id,
            order_version: order.version,
        },
    )
    .await?;
    signed(&h, &m, &contract, "Termo de paralisação fictício").await?;
    signed(&h, &m, &contract, "Ordem de retomada fictícia").await?;
    signed(&h, &m, &contract, "Registro de ajuste fictício").await?;
    photo_doc(&h, &m, &contract, "Foto fictícia da frente").await?;

    // Gestor: abre a ordem pelo teclado e envia sem foto; a tela explica e mantém o texto.
    let browser = Browser::start(&h).await?;
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('pz-heading');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(
        page.contains("Ir para a paralisação") && page.contains("Situação: Em andamento"),
        "{page}"
    );
    tab_from_heading(&browser, "#pz-p-open").await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return document.getElementById('pz-p-go').getClientRects().length>0;",
            WAIT,
        )
        .await?;
    put(&browser, "#pz-p-issued", &cdate(-10)).await?;
    put(&browser, "#pz-p-start", &cdate(-10)).await?;
    pick(&browser, "#pz-p-cause", "Condição climática").await?;
    let why = "Chuva fictícia contínua alagou a frente de fundação";
    put(&browser, "#pz-p-why", why).await?;
    pick(&browser, "#pz-p-who", "gestor").await?;
    put(&browser, "#pz-p-percent", "42,50").await?;
    put(
        &browser,
        "#pz-p-told",
        "Contratante avisado por ofício fictício nº 12",
    )
    .await?;
    pick(&browser, "#pz-p-doc", "Termo de paralisação fictício").await?;
    tab_from_heading(&browser, "#pz-p-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("foto"), "{said}");
    assert!(said.contains("Nada foi gravado"), "{said}");
    assert_eq!(
        browser
            .execute("return document.getElementById('pz-p-why').value;")
            .await?,
        json!(why),
        "o texto digitado continua na tela"
    );
    pick(&browser, "#pz-p-photo", "Foto fictícia da frente").await?;
    put(
        &browser,
        "#pz-p-caption",
        "Fundação fictícia antes da parada",
    )
    .await?;
    put(&browser, "#pz-p-taken", &cdate(-10)).await?;
    tab_from_heading(&browser, "#pz-p-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Paralisação nº 1 preparada"), "{said}");
    assert!(said.contains("A execução segue"), "{said}");
    browser
        .wait(
            "return !!document.querySelector('#paralisacao .so-order[data-state=draft]');",
            WAIT,
        )
        .await?;
    let section = browser.text("#paralisacao").await?;
    for part in [
        "Contrato inteiro",
        "42,50%",
        "Condição climática",
        "Termo de paralisação fictício",
        "Fundação fictícia antes da parada",
        "sem alteração pela paralisação",
    ] {
        assert!(section.contains(part), "{part}: {section}");
    }
    assert!(!section.contains("servidor"), "{section}");
    for width in [360, 1280] {
        clayout(&browser, &h, "paralisacao-preparada", width).await?;
    }

    // Quem formaliza: autoriza pelo teclado; a situação passa para Paralisado.
    copen(
        &h,
        &browser,
        &fo,
        &format!("/contratos?contrato={contract}"),
    )
    .await?;
    browser
        .wait(
            "return !!document.getElementById('pz-1-authorize_pause');",
            WAIT,
        )
        .await?;
    tab_from_heading(&browser, "#pz-1-authorize_pause").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("passou para Paralisado"), "{said}");
    assert!(said.contains("A vigência não mudou"), "{said}");
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("Situação: Paralisado"), "{page}");
    assert!(!visible(&browser, "pz-1-authorize_pause").await?);
    for width in [360, 1280] {
        clayout(&browser, &h, "paralisacao-autorizada", width).await?;
    }

    // Gestor: prepara a retomada; quem formaliza autoriza. São 3 dias corridos.
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('pz-1-r-go');", WAIT)
        .await?;
    put(&browser, "#pz-1-r-issued", &cdate(-7)).await?;
    put(&browser, "#pz-1-r-on", &cdate(-7)).await?;
    put(
        &browser,
        "#pz-1-r-why",
        "Frente fictícia drenada e liberada pela fiscalização",
    )
    .await?;
    pick(&browser, "#pz-1-r-doc", "Ordem de retomada fictícia").await?;
    tab_from_heading(&browser, "#pz-1-r-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("com 3 dias de paralisação"), "{said}");
    copen(
        &h,
        &browser,
        &fo,
        &format!("/contratos?contrato={contract}"),
    )
    .await?;
    browser
        .wait(
            "return !!document.getElementById('pz-1-authorize_resume');",
            WAIT,
        )
        .await?;
    tab_from_heading(&browser, "#pz-1-authorize_resume").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("durou 3 dias corridos"), "{said}");
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("Situação: Em andamento"), "{page}");

    // Gestor: prepara o registro de ajuste; a frente mostra os 3 dias a consolidar.
    copen(&h, &browser, &m, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('pz-1-a-go');", WAIT)
        .await?;
    let section = browser.text("#paralisacao").await?;
    assert!(section.contains("Dias ainda não consolidados"), "{section}");
    assert!(section.contains("3 dias"), "{section}");
    put(
        &browser,
        "#pz-1-a-why",
        "Consolidação fictícia dos dias parados pela chuva",
    )
    .await?;
    pick(&browser, "#pz-1-a-doc", "Registro de ajuste fictício").await?;
    tab_from_heading(&browser, "#pz-1-a-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("Registro de ajuste nº 1 preparado"), "{said}");
    assert!(said.contains("A vigência não muda"), "{said}");
    for width in [360, 1280] {
        clayout(&browser, &h, "paralisacao-ajuste", width).await?;
    }

    // Quem só consulta: a linha do tempo e os atos, sem formulários.
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('pz-heading');", WAIT)
        .await?;
    assert_eq!(
        browser
            .execute("return [...document.getElementById('paralisacao').querySelectorAll('input,textarea,select,button')].filter(e=>e.getClientRects().length).map(e=>e.id||e.innerText);")
            .await?,
        json!([])
    );
    let section = browser.text("#paralisacao").await?;
    assert!(section.contains("Paralisação nº 1"), "{section}");
    for width in [360, 1280] {
        clayout(&browser, &h, "paralisacao-consulta", width).await?;
    }
    write_json(
        &h.evidence.join("contract-pause.json"),
        &json!({"contract": "paralisação preparada, autorizada, retomada em 3 dias e ajuste preparado", "widths": [360, 1280], "keyboard": ["abrir ordem de paralisação", "preparar paralisação", "autorizar paralisação", "preparar retomada", "autorizar retomada", "preparar registro de ajuste"], "error_keeps_input": true}),
    )?;
    browser.close().await?;
    Ok(())
}
