//! Issue 29 no navegador: em contrato formalizado em que a empresa contrata, quem confere
//! abre a não conformidade só pelo teclado; o responsável anexa a evidência e informa a
//! correção, recebe a recusa por versão antiga com o texto digitado mantido e reenvia; quem
//! confere encerra com aceite (definitiva). O gestor prepara a advertência com destinatário
//! e anexo; outro gestor emite pelo teclado; a fila entrega e a ficha mostra o comprovante;
//! o fornecedor vê só a advertência recebida, sem rascunho, e responde. Capturas a 360 e
//! 1280 px.
use super::*;
use canteiro_application::auth::organizations::QualityQuery;
use canteiro_application::jobs::{Dispatcher, DispatcherConfig, InternalCourier};
use canteiro_contracts::quality::{QualityCommand, QualityContext};
use canteiro_persistence::history::OutboxWorker;

async fn qready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-quality-ready]')?.dataset.qualityReady==='true'&&document.querySelector('[data-quality-busy]')?.dataset.qualityBusy==='false';", WAIT).await
}
async fn qfeedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('qa-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#qa-feedback").await
}
async fn qpress(browser: &Browser, selector: &str) -> TestResult<String> {
    browser.click(selector).await?;
    qready(browser).await?;
    qfeedback(browser).await
}
/// Tecla Enter no botão alcançado por Tab a partir do título da página.
async fn qkeys(browser: &Browser, selector: &str) -> TestResult<String> {
    browser
        .execute("const h=document.getElementById('qa-heading');h.setAttribute('tabindex','-1');h.focus();")
        .await?;
    browser.tab_to(selector).await?;
    browser.key(crate::support::ENTER).await?;
    qready(browser).await?;
    qfeedback(browser).await
}
async fn qopen(h: &Harness, browser: &Browser, person: &AccountFixture, path: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}{path}", h.app_url)).await?;
    qready(browser).await
}
async fn qlayout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult {
    browser.viewport(width, 1000, width == 360).await?;
    qready(browser).await?;
    browser.execute("window.scrollTo(0,0);").await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.qa-page input,.qa-page select,.qa-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Quality page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled quality field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("quality-{label}-{width}.png")))
        .await?;
    Ok(())
}
/// Escolhe a opção pela posição (a primeira depois de "Escolha").
async fn pick_first(browser: &Browser, selector: &str) -> TestResult {
    let script = format!(
        "const s=document.querySelector({});if(s.options.length<2)return false;s.selectedIndex=1;s.dispatchEvent(new Event('change',{{bubbles:true}}));return true;",
        serde_json::to_string(selector)?
    );
    browser.wait(&script, WAIT).await
}
async fn drain(h: &Harness) -> TestResult {
    // O banco de desenvolvimento pode ter fila de execuções anteriores: esvazia por lotes.
    let dispatcher = Dispatcher::new(
        OutboxWorker::new(h.database.clone()),
        InternalCourier::new(OutboxWorker::new(h.database.clone())),
        DispatcherConfig::default(),
    );
    for _ in 0..200 {
        let run = dispatcher.run_once().await.map_err(|_| "dispatch")?;
        if run.delivered + run.retrying + run.failed + run.skipped == 0 {
            break;
        }
    }
    Ok(())
}
/// Outra pessoa altera a mesma não conformidade em outra sessão (pela API, com a própria
/// sessão): anexa a evidência da constatação. Devolve a mensagem do servidor.
async fn other_change(
    h: &Harness,
    p: &AccountFixture,
    work: &str,
    nc: &str,
    doc: &str,
) -> TestResult<String> {
    let state = Box::pin(h.auth.quality_context(
        &p.session,
        &QualityQuery {
            work: Some(work.into()),
            nc: Some(nc.into()),
            warning: None,
        },
    ))
    .await?
    .state;
    let detail = state.detail.ok_or("ficha")?;
    let command = QualityCommand {
        context: QualityContext {
            organization_id: state.organization.ok_or("empresa")?.id,
            context_version: state.context_version,
        },
        action: "nc_evidence".into(),
        work_id: work.into(),
        target_id: nc.into(),
        expected_version: detail.version,
        fields: [
            ("document".to_owned(), doc.to_owned()),
            (
                "caption".to_owned(),
                "Constatação fictícia vista em outra sessão".to_owned(),
            ),
        ]
        .into_iter()
        .collect(),
    };
    Ok(Box::pin(
        h.auth
            .quality_execute(&p.session, command, Some(uuid::Uuid::new_v4())),
    )
    .await?
    .message)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn quality_works_in_the_browser() -> TestResult {
    Box::pin(quality_works_in_the_browser_body()).await
}

#[allow(clippy::too_many_lines)]
async fn quality_works_in_the_browser_body() -> TestResult {
    let h = Harness::start("quality-interface").await?;
    let Ready {
        a,
        m,
        company_id,
        work,
        contract,
        ..
    } = Box::pin(ready_as(&h, "expense")).await?;
    let m2 = account(&h, "gestor2", true).await?;
    let w = account(&h, "resp", true).await?;
    let v = account(&h, "confere", true).await?;
    let s = account(&h, "forn", true).await?;
    for x in [&m2, &w, &v, &s] {
        join(&h, &a, x, &company_id).await?;
    }
    grant(
        &h,
        &a,
        &m2,
        &contract,
        AccessRole::Manager,
        vec![AccessAction::View, AccessAction::ManageContract],
    )
    .await?;
    for x in [&m, &m2] {
        grant(
            &h,
            &a,
            x,
            &work,
            AccessRole::Viewer,
            vec![AccessAction::View],
        )
        .await?;
    }
    let d = detail(&h, &m, &contract).await?;
    cdo(
        &h,
        &m,
        ContractCommand::AddManager {
            context: cctx(&h, &m).await?,
            contract_id: contract.clone(),
            expected_version: d.version,
            email: m2.email.clone(),
        },
    )
    .await?;
    grant(
        &h,
        &a,
        &w,
        &work,
        AccessRole::Inspector,
        vec![
            AccessAction::View,
            AccessAction::RecordExecution,
            AccessAction::AttachDocument,
        ],
    )
    .await?;
    grant(
        &h,
        &a,
        &v,
        &work,
        AccessRole::Inspector,
        vec![AccessAction::View, AccessAction::ReviewMeasurement],
    )
    .await?;
    grant(
        &h,
        &a,
        &s,
        &contract,
        AccessRole::Supplier,
        vec![AccessAction::View],
    )
    .await?;
    signed(&h, &w, &work, "Relatório fictício da correção").await?;
    // Revisão 029, I5: cada arquivo entra uma vez na NC; a constatação vista na outra
    // sessão usa arquivo próprio.
    let finding = signed(&h, &w, &work, "Registro fictício da constatação").await?;
    // Revisão 029, I2: o anexo da advertência é documento da obra.
    signed(&h, &w, &work, "Registro fictício da ocorrência").await?;

    // Quem confere: abre a não conformidade só pelo teclado.
    let browser = Browser::start(&h).await?;
    browser.viewport(360, 1000, true).await?;
    qopen(&h, &browser, &v, &format!("/qualidade?obra={work}")).await?;
    browser
        .wait("return !!document.getElementById('qa-do-nc_open');", WAIT)
        .await?;
    put(
        &browser,
        "#qa-nc_open-requirement",
        "Entrada do canteiro livre de entulho, conforme plano fictício.",
    )
    .await?;
    put(
        &browser,
        "#qa-nc_open-finding",
        "Entulho fictício acumulado junto ao portão de entrada.",
    )
    .await?;
    pick_first(&browser, "#qa-nc_open-responsible").await?;
    put(&browser, "#qa-nc_open-due", &cdate(5)).await?;
    let said = qkeys(&browser, "#qa-do-nc_open").await?;
    assert!(
        said.contains("aberta") && said.contains("evidência da correção"),
        "{said}"
    );
    browser
        .wait("return !!document.getElementById('qa-detail');", WAIT)
        .await?;
    let page = browser.text(".qa-page").await?;
    assert!(page.contains("não calcula multa"), "{page}");
    for width in [360, 1280] {
        qlayout(&browser, &h, "nc-aberta", width).await?;
    }
    let nc_id = h
        .auth
        .quality_context(
            &v.session,
            &QualityQuery {
                work: Some(work.clone()),
                nc: None,
                warning: None,
            },
        )
        .await?
        .state
        .work
        .ok_or("obra")?
        .items
        .into_iter()
        .find(|i| i.kind == "nc")
        .ok_or("nc")?
        .id;

    // Responsável: anexa a evidência; outra sessão altera a ficha; a correção digitada é
    // recusada por versão antiga e continua no formulário; reenviar grava.
    browser.viewport(360, 1000, true).await?;
    qopen(
        &h,
        &browser,
        &w,
        &format!("/qualidade?obra={work}&nc={nc_id}"),
    )
    .await?;
    browser
        .wait(
            "return !!document.getElementById('qa-do-nc_evidence');",
            WAIT,
        )
        .await?;
    pick(
        &browser,
        "#qa-nc_evidence-document",
        "Relatório fictício da correção",
    )
    .await?;
    put(
        &browser,
        "#qa-nc_evidence-caption",
        "Relatório fictício da limpeza",
    )
    .await?;
    let said = qpress(&browser, "#qa-do-nc_evidence").await?;
    assert!(said.contains("Evidência da correção anexada"), "{said}");
    browser
        .wait(
            "return !!document.getElementById('qa-do-nc_correct');",
            WAIT,
        )
        .await?;
    put(
        &browser,
        "#qa-nc_correct-correction",
        "Entulho fictício removido e área varrida.",
    )
    .await?;
    let other = Box::pin(other_change(&h, &v, &work, &nc_id, &finding)).await?;
    assert!(
        other.contains("Evidência da constatação anexada"),
        "{other}"
    );
    let said = qpress(&browser, "#qa-do-nc_correct").await?;
    assert!(
        said.contains("alterado por outra pessoa")
            && said.contains("Nada foi gravado")
            && said.contains("continua no formulário"),
        "{said}"
    );
    assert_eq!(
        browser
            .execute("return document.getElementById('qa-nc_correct-correction').value;")
            .await?,
        json!("Entulho fictício removido e área varrida.")
    );
    let page = browser.text("#qa-detail").await?;
    assert!(
        page.contains("mantém o que você digitou") && page.contains("outra sessão"),
        "{page}"
    );
    for width in [360, 1280] {
        qlayout(&browser, &h, "versao-antiga", width).await?;
    }
    browser.viewport(360, 1000, true).await?;
    let said = qpress(&browser, "#qa-do-nc_correct").await?;
    assert!(said.contains("Correção informada"), "{said}");
    // Quem informou não encerra: nenhuma ação de aceite na ficha.
    assert_eq!(
        browser
            .execute("return !!document.getElementById('qa-do-nc_close');")
            .await?,
        json!(false)
    );

    // Quem confere: encerra com aceite; a ficha fica definitiva.
    qopen(
        &h,
        &browser,
        &v,
        &format!("/qualidade?obra={work}&nc={nc_id}"),
    )
    .await?;
    browser
        .wait("return !!document.getElementById('qa-do-nc_close');", WAIT)
        .await?;
    put(
        &browser,
        "#qa-nc_close-note",
        "Área conferida em visita fictícia; correção aceita.",
    )
    .await?;
    let said = qkeys(&browser, "#qa-do-nc_close").await?;
    assert!(
        said.contains("encerrada com aceite") && said.contains("definitiva"),
        "{said}"
    );
    assert_eq!(
        browser
            .execute("return [...document.querySelectorAll('#qa-detail form')].length;")
            .await?,
        json!(0)
    );
    let page = browser.text("#qa-detail").await?;
    assert!(
        page.contains("Histórico da não conformidade")
            && page.contains("Entulho fictício removido"),
        "{page}"
    );
    for width in [360, 1280] {
        qlayout(&browser, &h, "nc-encerrada", width).await?;
    }

    // Gestor: prepara a advertência com destinatário e anexo; não a emite.
    browser.viewport(360, 1000, true).await?;
    qopen(&h, &browser, &m, &format!("/qualidade?obra={work}")).await?;
    browser
        .wait(
            "return !!document.getElementById('qa-do-warning_create');",
            WAIT,
        )
        .await?;
    pick_first(&browser, "#qa-warning_create-contract").await?;
    put(
        &browser,
        "#qa-warning_create-subject",
        "Entulho fictício no acesso da obra",
    )
    .await?;
    put(
        &browser,
        "#qa-warning_create-facts",
        "Em visita fictícia, o acesso da obra estava obstruído por entulho do fornecedor.",
    )
    .await?;
    let said = qpress(&browser, "#qa-do-warning_create").await?;
    assert!(said.contains("preparada em rascunho"), "{said}");
    browser
        .wait(
            "return !!document.getElementById('qa-do-warning_save');",
            WAIT,
        )
        .await?;
    pick(&browser, "#qa-warning_save-recipient", &s.email).await?;
    let said = qpress(&browser, "#qa-do-warning_save").await?;
    assert!(
        said.contains("Rascunho gravado") && said.contains("Nada foi enviado"),
        "{said}"
    );
    browser
        .wait(
            "return !!document.getElementById('qa-do-warning_attach');",
            WAIT,
        )
        .await?;
    pick(
        &browser,
        "#qa-warning_attach-document",
        "Registro fictício da ocorrência",
    )
    .await?;
    put(
        &browser,
        "#qa-warning_attach-caption",
        "Registro fictício da visita",
    )
    .await?;
    let said = qpress(&browser, "#qa-do-warning_attach").await?;
    assert!(said.contains("Anexo incluído"), "{said}");
    assert_eq!(
        browser
            .execute("return !!document.getElementById('qa-do-warning_issue');")
            .await?,
        json!(false)
    );
    let page = browser.text("#qa-detail").await?;
    assert!(page.contains("não a emite"), "{page}");
    for width in [360, 1280] {
        qlayout(&browser, &h, "advertencia-rascunho", width).await?;
    }
    let warning = h
        .auth
        .quality_context(
            &m.session,
            &QualityQuery {
                work: Some(work.clone()),
                nc: None,
                warning: None,
            },
        )
        .await?
        .state
        .work
        .ok_or("obra")?
        .items
        .into_iter()
        .find(|i| i.kind == "warning")
        .ok_or("advertência")?
        .id;

    // Outro gestor: emite pelo teclado; a fila entrega e a ficha mostra o comprovante.
    browser.viewport(360, 1000, true).await?;
    qopen(
        &h,
        &browser,
        &m2,
        &format!("/qualidade?obra={work}&advertencia={warning}"),
    )
    .await?;
    browser
        .wait(
            "return !!document.getElementById('qa-do-warning_issue');",
            WAIT,
        )
        .await?;
    let said = qkeys(&browser, "#qa-do-warning_issue").await?;
    assert!(said.contains("emitida e enviada"), "{said}");
    drain(&h).await?;
    qopen(
        &h,
        &browser,
        &m2,
        &format!("/qualidade?obra={work}&advertencia={warning}"),
    )
    .await?;
    let page = browser.text("#qa-detail").await?;
    assert!(
        page.contains("Envio 1") && page.contains("entregue") && page.contains("SHA-256"),
        "{page}"
    );
    // Revisão 029, I1 e I7: a cópia por e-mail aparece na ficha; quem escreveu aparece
    // como função para outro gestor.
    assert!(page.contains("Cópia por e-mail"), "{page}");
    assert!(!page.contains(&m.email), "{page}");
    for width in [360, 1280] {
        qlayout(&browser, &h, "advertencia-emitida", width).await?;
    }

    // Fornecedor: vê só a advertência recebida, sem obra nem rascunho, e responde.
    browser.viewport(360, 1000, true).await?;
    qopen(&h, &browser, &s, "/qualidade").await?;
    browser
        .wait("return !!document.getElementById('qa-received-h');", WAIT)
        .await?;
    let page = browser.text(".qa-page").await?;
    assert!(
        page.contains("Advertências recebidas") && !page.contains("Entulho fictício acumulado"),
        "{page}"
    );
    browser
        .execute(
            "document.querySelector('[aria-label=\"Advertências recebidas\"] button').click();",
        )
        .await?;
    browser
        .wait(
            "return !!document.getElementById('qa-do-warning_respond');",
            WAIT,
        )
        .await?;
    qready(&browser).await?;
    put(
        &browser,
        "#qa-warning_respond-body",
        "Resposta fictícia: o entulho foi retirado no mesmo dia.",
    )
    .await?;
    let said = qpress(&browser, "#qa-do-warning_respond").await?;
    assert!(said.contains("Resposta registrada"), "{said}");
    assert_eq!(
        browser.execute("return ['qa-do-warning_issue','qa-do-warning_revise','qa-do-warning_save','qa-do-nc_open'].filter(i=>document.getElementById(i));").await?,
        json!([])
    );
    for width in [360, 1280] {
        qlayout(&browser, &h, "fornecedor", width).await?;
    }
    write_json(
        &h.evidence.join("quality.json"),
        &json!({"quality": "NC aberta pelo teclado, evidência, versão antiga com texto mantido, correção, aceite definitivo, advertência preparada, emitida por outro gestor pelo teclado, entregue pela fila e respondida pelo fornecedor", "widths": [360, 1280]}),
    )?;
    browser.close().await?;
    Ok(())
}
