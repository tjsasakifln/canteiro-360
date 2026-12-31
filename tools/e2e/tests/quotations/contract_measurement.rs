//! Issue 31 no navegador: com o contrato Em andamento, quem registra a execução na obra
//! prepara a capa pelo teclado; a recusa da justificativa curta mantém o que foi digitado;
//! a capa Sem avanço aparece em rascunho com valor zero e sem parcela faturável; quem
//! confere a medição vê o registro (ou o dia a partir do qual ele é possível); quem só
//! consulta vê a cronologia sem formulários. Capturas a 360 e 1280 px.
use super::*;
use crate::support::ENTER;

const WHY: &str = "Chuva fictícia contínua impediu qualquer serviço no período";

async fn tab_from_heading(browser: &Browser, target: &str) -> TestResult {
    browser
        .execute("const h=document.getElementById('md-heading');h.setAttribute('tabindex','-1');h.focus();")
        .await?;
    browser.tab_to(target).await?;
    Ok(())
}

async fn controls(browser: &Browser) -> TestResult<Value> {
    browser
        .execute("return [...document.getElementById('medicoes').querySelectorAll('input,textarea,select,button')].filter(e=>e.getClientRects().length).map(e=>e.id||e.innerText);")
        .await
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn contract_measurement_works_in_the_browser() -> TestResult {
    // O futuro do ensaio é grande; fica no heap para não estourar a pilha da thread.
    Box::pin(contract_measurement_works_in_the_browser_body()).await
}

#[allow(clippy::too_many_lines)]
async fn contract_measurement_works_in_the_browser_body() -> TestResult {
    let h = Harness::start("contract-measurement-interface").await?;
    let Ready {
        a,
        m,
        fo,
        r,
        company_id,
        work,
        contract,
        order_doc,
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
    let w = account(&h, "registra", true).await?;
    let v = account(&h, "confere", true).await?;
    for (x, action) in [
        (&w, AccessAction::RecordExecution),
        (&v, AccessAction::ReviewMeasurement),
    ] {
        join(&h, &a, x, &company_id).await?;
        grant(
            &h,
            &a,
            x,
            &work,
            AccessRole::Inspector,
            vec![AccessAction::View, action],
        )
        .await?;
        grant(
            &h,
            &a,
            x,
            &contract,
            AccessRole::Viewer,
            vec![AccessAction::View],
        )
        .await?;
    }

    // Quem registra: prepara pelo teclado; a recusa explica e mantém o texto digitado.
    let browser = Browser::start(&h).await?;
    copen(&h, &browser, &w, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('md-go');", WAIT)
        .await?;
    let page = browser.text(".contracts-page").await?;
    assert!(page.contains("Ir para as medições"), "{page}");
    let section = browser.text("#medicoes").await?;
    assert!(
        section.contains("Próximo período da cronologia"),
        "{section}"
    );
    assert!(
        section.contains("Nenhuma medição desta versão libera faturamento"),
        "{section}"
    );
    pick(&browser, "#md-kind", "Sem avanço").await?;
    put(&browser, "#md-why", "Chuva curta").await?;
    tab_from_heading(&browser, "#md-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(said.contains("justificativa"), "{said}");
    assert!(said.contains("Nada foi gravado"), "{said}");
    assert_eq!(
        browser
            .execute("return document.getElementById('md-why').value;")
            .await?,
        json!("Chuva curta"),
        "o texto digitado continua na tela"
    );
    put(&browser, "#md-why", WHY).await?;
    tab_from_heading(&browser, "#md-go").await?;
    browser.key(ENTER).await?;
    cready(&browser).await?;
    let said = cfeedback(&browser).await?;
    assert!(
        said.contains("preparada em rascunho como Sem avanço"),
        "{said}"
    );
    assert!(
        said.contains("Nada foi liberado para faturamento"),
        "{said}"
    );
    browser
        .wait(
            "return !!document.querySelector('#medicoes .so-order[data-state=draft]');",
            WAIT,
        )
        .await?;
    let section = browser.text("#medicoes").await?;
    for part in [
        "Medição nº 1",
        "Rascunho",
        "Sem avanço",
        "R$ 0,00, sem parcela faturável",
        "Primeira medição do contrato",
        "Rascunho da medição",
    ] {
        assert!(section.contains(part), "{part}: {section}");
    }
    assert!(
        !section.contains("servidor") && !section.contains("canteiro."),
        "{section}"
    );
    for width in [360, 1280] {
        clayout(&browser, &h, "medicao-rascunho", width).await?;
    }

    // Quem confere: registra se o período já terminou; antes disso, a ficha diz quando.
    copen(&h, &browser, &v, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('md-heading');", WAIT)
        .await?;
    let ended = browser
        .execute("const b=document.getElementById('md-1-register');return !!b&&b.getClientRects().length>0;")
        .await?
        == json!(true);
    let registered = if ended {
        tab_from_heading(&browser, "#md-1-register").await?;
        browser.key(ENTER).await?;
        cready(&browser).await?;
        let said = cfeedback(&browser).await?;
        assert!(said.contains("registrada sem avanço"), "{said}");
        assert!(said.contains("nenhuma parcela faturável"), "{said}");
        true
    } else {
        let section = browser.text("#medicoes").await?;
        assert!(section.contains("Disponível a partir de"), "{section}");
        false
    };
    for width in [360, 1280] {
        clayout(&browser, &h, "medicao-conferencia", width).await?;
    }

    // Quem só consulta: a cronologia, sem formulários.
    copen(&h, &browser, &r, &format!("/contratos?contrato={contract}")).await?;
    browser
        .wait("return !!document.getElementById('md-heading');", WAIT)
        .await?;
    assert_eq!(controls(&browser).await?, json!([]));
    let section = browser.text("#medicoes").await?;
    assert!(section.contains("Medição nº 1"), "{section}");
    for width in [360, 1280] {
        clayout(&browser, &h, "medicao-consulta", width).await?;
    }
    write_json(
        &h.evidence.join("contract-measurement.json"),
        &json!({"contract": "capa Sem avanço preparada e conferida", "registered": registered, "widths": [360, 1280], "keyboard": ["preparar capa (recusa)", "preparar capa", "registrar sem avanço quando o período terminou"], "error_keeps_input": true}),
    )?;
    browser.close().await?;
    Ok(())
}
