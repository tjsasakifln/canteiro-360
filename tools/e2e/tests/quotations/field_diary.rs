//! Issue 28 no navegador: com o contrato da obra Em andamento, quem registra abre a folha
//! do dia, vê a recusa de uma equipe inválida com o que digitou mantido, grava o rascunho,
//! envia uma foto com localização no próprio arquivo e outra sem (progresso visível; nada
//! é inventado), envia para conferência; quem confere confirma; quem registra abre nova
//! revisão com motivo e consulta a revisão 1 preservada; quem só consulta vê o diário sem
//! formulários. Obra e data ficam visíveis no topo. Capturas a 360 e 1280 px.
use super::*;
use canteiro_domain::field_diary::samples as photo;

async fn dready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-diary-ready]')?.dataset.diaryReady==='true'&&document.querySelector('[data-diary-busy]')?.dataset.diaryBusy==='false';", WAIT).await
}
async fn dfeedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('fd-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#fd-feedback").await
}
async fn dpress(browser: &Browser, selector: &str) -> TestResult<String> {
    browser.click(selector).await?;
    dready(browser).await?;
    dfeedback(browser).await
}
async fn dopen(h: &Harness, browser: &Browser, person: &AccountFixture, path: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}{path}", h.app_url)).await?;
    dready(browser).await
}
async fn dlayout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult {
    browser.viewport(width, 1000, width == 360).await?;
    dready(browser).await?;
    browser.execute("window.scrollTo(0,0);").await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.fd-page input,.fd-page select,.fd-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Diary page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled diary field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("field-diary-{label}-{width}.png")))
        .await?;
    Ok(())
}
/// A barra com obra e data continua na tela depois de rolar até o fim (360 px primeiro).
async fn bar_visible(browser: &Browser) -> TestResult<String> {
    browser
        .execute("window.scrollTo(0,document.body.scrollHeight);")
        .await?;
    let seen = browser
        .execute("const b=document.getElementById('fd-bar').getBoundingClientRect();return b.top>=0&&b.bottom<=innerHeight&&b.height>0;")
        .await?;
    assert_eq!(seen, json!(true), "barra com obra e data fora da tela");
    browser.text("#fd-bar").await
}
async fn choose_photo(browser: &Browser, path: &std::path::Path) -> TestResult {
    let id = browser.element("#fd-p-file").await?;
    browser
        .post(
            &format!("element/{id}/value"),
            json!({"text": path.to_string_lossy()}),
        )
        .await?;
    Ok(())
}

/// Espera a foto aparecer na lista; se o envio for recusado, mostra a mensagem da tela.
async fn photo_listed(browser: &Browser, n: usize) -> TestResult {
    browser
        .wait(&format!("return document.querySelectorAll('.fd-photo').length==={n}||document.querySelector('#fd-feedback.error:not([hidden])')!==null;"), Duration::from_secs(60))
        .await?;
    let count = browser
        .execute("return document.querySelectorAll('.fd-photo').length;")
        .await?;
    assert_eq!(count, json!(n), "{}", browser.text("#fd-feedback").await?);
    Ok(())
}

/// Outra pessoa grava a folha aberta em outra sessão (pela API, com a própria sessão),
/// mudando só as observações; devolve a mensagem do servidor.
async fn stale_save(h: &Harness, p: &AccountFixture, work: &str) -> TestResult<String> {
    use canteiro_application::auth::organizations::FieldDiaryQuery;
    use canteiro_contracts::field_diary::{DiaryCommand, DiaryContext};
    let state = Box::pin(h.auth.field_diary_context(
        &p.session,
        &FieldDiaryQuery {
            work: Some(work.into()),
            ..FieldDiaryQuery::default()
        },
    ))
    .await?
    .state;
    let id = state
        .work
        .as_ref()
        .and_then(|w| w.diaries.first())
        .map(|d| d.id.clone())
        .ok_or("dia")?;
    let state = Box::pin(h.auth.field_diary_context(
        &p.session,
        &FieldDiaryQuery {
            work: Some(work.into()),
            diary: Some(id.clone()),
            ..FieldDiaryQuery::default()
        },
    ))
    .await?
    .state;
    let detail = state.work.and_then(|w| w.detail).ok_or("folha")?;
    let mut content = detail.shown.content;
    content.notes = "Gravado por outra sessão.".into();
    let command = DiaryCommand::Save {
        context: DiaryContext {
            organization_id: state.organization.ok_or("empresa")?.id,
            context_version: state.context_version,
        },
        work_id: work.into(),
        diary_id: id,
        expected_version: detail.version,
        content,
    };
    Ok(Box::pin(
        h.auth
            .field_diary_execute(&p.session, command, Some(uuid::Uuid::new_v4()), None),
    )
    .await?
    .message)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn field_diary_works_in_the_browser() -> TestResult {
    // O futuro do ensaio é grande; fica no heap para não estourar a pilha da thread.
    Box::pin(field_diary_works_in_the_browser_body()).await
}

#[allow(clippy::too_many_lines)]
async fn field_diary_works_in_the_browser_body() -> TestResult {
    let h = Harness::start("field-diary-interface").await?;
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
    assert_eq!(
        detail(&h, &fo, &contract).await?.execution_status,
        "in_progress"
    );
    let w = account(&h, "registra", true).await?;
    let w2 = account(&h, "reg2", true).await?;
    let v = account(&h, "confere", true).await?;
    for x in [&w, &w2, &v] {
        join(&h, &a, x, &company_id).await?;
    }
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
        &w2,
        &work,
        AccessRole::Inspector,
        vec![AccessAction::View, AccessAction::RecordExecution],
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
        &r,
        &work,
        AccessRole::Viewer,
        vec![AccessAction::View],
    )
    .await?;
    let files = std::env::temp_dir().join(format!("canteiro-diario-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&files)?;
    let with_gps = files.join("foto-com-local.jpg");
    std::fs::write(&with_gps, photo::jpeg_with_exif(&photo::sea()))?;
    let without = files.join("foto-sem-local.png");
    std::fs::write(&without, canteiro_domain::documents::samples::png(6, 6))?;

    // Quem registra: abre a folha de hoje.
    let browser = Browser::start(&h).await?;
    browser.viewport(360, 1000, true).await?;
    dopen(&h, &browser, &w, &format!("/diario-obra?obra={work}")).await?;
    browser
        .wait("return !!document.getElementById('fd-new');", WAIT)
        .await?;
    let page = browser.text(".fd-page").await?;
    assert!(
        page.contains("Diário a partir de") && page.contains("Nenhum dia registrado"),
        "{page}"
    );
    let said = dpress(&browser, "#fd-new").await?;
    assert!(said.contains("aberta em rascunho"), "{said}");
    let top = browser.text("#fd-bar").await?;
    assert!(
        top.contains("Obra Fictícia Ordem de Início") && top.contains("Revisão 1"),
        "{top}"
    );

    // Equipe inválida: o servidor recusa e o que foi digitado continua na tela.
    pick(&browser, "#fd-c-wm", "Bom").await?;
    pick(&browser, "#fd-c-wa", "Chuva fraca").await?;
    pick(&browser, "#fd-c-site", "Seco e praticável").await?;
    browser.click("#fd-t-add").await?;
    put(&browser, "#fd-t-role-0", "Pedreiro").await?;
    put(&browser, "#fd-t-qty-0", "0").await?;
    browser.click("#fd-s-add").await?;
    browser
        .execute("const s=document.getElementById('fd-s-item-0');s.selectedIndex=1;s.dispatchEvent(new Event('change',{bubbles:true}));")
        .await?;
    put(&browser, "#fd-s-note-0", "Fundação do bloco A").await?;
    put(&browser, "#fd-c-notes", "Concretagem fictícia da sapata 3.").await?;
    browser.click("#fd-r-0").await?;
    let said = dpress(&browser, "#fd-save").await?;
    assert!(
        said.contains("Equipe 1") && said.contains("1 a 999") && said.contains("Nada foi gravado"),
        "{said}"
    );
    assert_eq!(
        browser.execute("return [document.getElementById('fd-t-role-0').value,document.getElementById('fd-t-qty-0').value,document.getElementById('fd-c-notes').value,document.getElementById('fd-r-0').checked];").await?,
        json!(["Pedreiro", "0", "Concretagem fictícia da sapata 3.", true])
    );
    put(&browser, "#fd-t-qty-0", "3").await?;
    let said = dpress(&browser, "#fd-save").await?;
    assert!(said.contains("Rascunho do diário gravado"), "{said}");

    // Foto com localização no arquivo: progresso visível e coordenada lida do arquivo.
    put(&browser, "#fd-p-caption", "Sapata 3 concretada").await?;
    put(&browser, "#fd-p-place", "Bloco A, fundação").await?;
    choose_photo(&browser, &with_gps).await?;
    browser.execute("window.__p=[];const p=document.getElementById('fd-p-progress');new MutationObserver(()=>window.__p.push(Number(p.value))).observe(p,{attributes:true});new MutationObserver(()=>window.__p.push(p.closest('.fd-progress').hidden?'fim':'vis')).observe(p.closest('.fd-progress'),{attributes:true});").await?;
    browser.click("#fd-p-send").await?;
    photo_listed(&browser, 1).await?;
    dready(&browser).await?;
    let seen = browser.execute("return window.__p;").await?;
    assert!(
        seen.as_array().is_some_and(|p| p.contains(&json!("vis"))),
        "progresso não apareceu: {seen}"
    );
    let photos = browser.text(".fd-photos").await?;
    assert!(
        photos.contains("Lida do próprio arquivo: -30.2584722, -40.5042361"),
        "{photos}"
    );
    // Foto sem localização: nada é preenchido.
    put(&browser, "#fd-p-caption", "Vista geral do canteiro").await?;
    put(&browser, "#fd-p-place", "Portão de entrada").await?;
    choose_photo(&browser, &without).await?;
    browser.click("#fd-p-send").await?;
    photo_listed(&browser, 2).await?;
    dready(&browser).await?;
    let photos = browser.text(".fd-photos").await?;
    assert!(photos.contains("Sem coordenada no arquivo"), "{photos}");
    assert_eq!(photos.matches("-30.2584722").count(), 1, "{photos}");
    let top = bar_visible(&browser).await?;
    assert!(top.contains("Dia ") && top.contains("Rascunho"), "{top}");
    for width in [360, 1280] {
        dlayout(&browser, &h, "rascunho", width).await?;
    }
    browser.viewport(360, 1000, true).await?;
    // Revisão 028-fix, m-B: enviar com alteração não gravada avisa e mantém o digitado;
    // o segundo clique envia o gravado.
    put(
        &browser,
        "#fd-c-notes",
        "Alteração fictícia ainda não gravada.",
    )
    .await?;
    let said = dpress(&browser, "#fd-submit").await?;
    assert!(
        said.contains("alterações não gravadas") && said.contains("Gravar rascunho"),
        "{said}"
    );
    assert_eq!(
        browser
            .execute("return document.getElementById('fd-c-notes').value;")
            .await?,
        json!("Alteração fictícia ainda não gravada.")
    );
    for width in [360, 1280] {
        dlayout(&browser, &h, "envio-sem-gravar", width).await?;
    }
    browser.viewport(360, 1000, true).await?;
    let said = dpress(&browser, "#fd-submit").await?;
    assert!(said.contains("enviada para conferência"), "{said}");
    let notes = browser.text("body").await?;
    assert!(
        !notes.contains("Alteração fictícia ainda não gravada"),
        "{notes}"
    );
    assert_eq!(
        browser
            .execute("return !!document.getElementById('fd-confirm');")
            .await?,
        json!(false)
    );

    // Quem confere: confirma.
    dopen(&h, &browser, &v, &format!("/diario-obra?obra={work}")).await?;
    browser
        .execute("const b=document.querySelector('.fd-days button');b&&b.click();")
        .await?;
    browser
        .wait("return !!document.getElementById('fd-confirm');", WAIT)
        .await?;
    dready(&browser).await?;
    let said = dpress(&browser, "#fd-confirm").await?;
    assert!(
        said.contains("Revisão 1 confirmada") && said.contains("definitiva"),
        "{said}"
    );
    let page = browser.text(".fd-page").await?;
    assert!(page.contains("Equipe: Pedreiro, 3 pessoa(s)."), "{page}");
    assert!(page.contains("Baixar relatório da revisão 1"), "{page}");
    // O botão Imprimir voltou (cabe no orçamento depois da troca do fuso completo).
    assert_eq!(
        browser
            .execute("return document.getElementById('fd-print')?.innerText;")
            .await?,
        json!("Imprimir")
    );
    for width in [360, 1280] {
        dlayout(&browser, &h, "confirmada", width).await?;
    }

    // Quem registra: nova revisão com motivo; a revisão 1 continua consultável.
    browser.viewport(360, 1000, true).await?;
    dopen(&h, &browser, &w, &format!("/diario-obra?obra={work}")).await?;
    browser
        .execute("const b=document.querySelector('.fd-days button');b&&b.click();")
        .await?;
    browser
        .wait("return !!document.getElementById('fd-revise');", WAIT)
        .await?;
    dready(&browser).await?;
    put(
        &browser,
        "#fd-a-reason",
        "Faltou registrar o servente da tarde",
    )
    .await?;
    let said = dpress(&browser, "#fd-revise").await?;
    assert!(
        said.contains("Revisão 2 aberta") && said.contains("preservada"),
        "{said}"
    );
    put(&browser, "#fd-t-qty-0", "4").await?;
    let said = dpress(&browser, "#fd-save").await?;
    assert!(said.contains("Rascunho do diário gravado"), "{said}");

    // Revisão 028, B1: outra pessoa grava a mesma folha em outra sessão enquanto esta tela
    // está aberta. A gravação daqui é recusada; o que foi digitado continua no formulário e
    // o conteúdo gravado agora aparece à parte; gravar de novo substitui.
    put(&browser, "#fd-c-notes", "Texto digitado na tela antiga.").await?;
    let other = Box::pin(stale_save(&h, &w2, &work)).await?;
    assert!(other.contains("Rascunho do diário gravado"), "{other}");
    let said = dpress(&browser, "#fd-save").await?;
    assert!(
        said.contains("alterada por outra pessoa")
            && said.contains("Nada foi gravado")
            && said.contains("Gravado agora na folha"),
        "{said}"
    );
    assert_eq!(
        browser.execute("return [document.getElementById('fd-c-notes').value,document.getElementById('fd-t-qty-0').value,document.getElementById('fd-theirs').hidden];").await?,
        json!(["Texto digitado na tela antiga.", "4", false])
    );
    let theirs = browser.text(".fd-summary").await?;
    assert!(theirs.contains("Gravado por outra sessão."), "{theirs}");
    for width in [360, 1280] {
        dlayout(&browser, &h, "versao-antiga", width).await?;
    }
    browser.viewport(360, 1000, true).await?;
    let said = dpress(&browser, "#fd-save").await?;
    assert!(said.contains("Rascunho do diário gravado"), "{said}");
    assert_eq!(
        browser
            .execute("return document.getElementById('fd-theirs').hidden;")
            .await?,
        json!(true)
    );
    let mine = browser.text(".fd-summary").await?;
    assert!(mine.contains("Texto digitado na tela antiga."), "{mine}");
    assert!(!mine.contains("Gravado por outra sessão."), "{mine}");
    browser
        .execute("const s=document.getElementById('fd-rev');s.value='1';s.dispatchEvent(new Event('change',{bubbles:true}));")
        .await?;
    browser
        .wait(
            "return document.getElementById('fd-detail-h')?.innerText.includes('Revisão 1');",
            WAIT,
        )
        .await?;
    dready(&browser).await?;
    let page = browser.text(".fd-detail").await?;
    assert!(
        page.contains("Confirmada") && page.contains("Equipe: Pedreiro, 3 pessoa(s)."),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return !!document.getElementById('fd-save');")
            .await?,
        json!(false)
    );
    for width in [360, 1280] {
        dlayout(&browser, &h, "revisao-anterior", width).await?;
    }

    // Quem só consulta: vê o diário sem formulários nem coordenadas escondidas em botões.
    browser.viewport(360, 1000, true).await?;
    dopen(&h, &browser, &r, &format!("/diario-obra?obra={work}")).await?;
    browser
        .execute("const b=document.querySelector('.fd-days button');b&&b.click();")
        .await?;
    browser
        .wait("return !!document.getElementById('fd-detail-h');", WAIT)
        .await?;
    dready(&browser).await?;
    assert_eq!(
        browser.execute("return ['fd-save','fd-submit','fd-confirm','fd-revise','fd-new','fd-p-send','fd-p-attach'].filter(i=>document.getElementById(i));").await?,
        json!([])
    );
    let page = browser.text(".fd-page").await?;
    assert!(
        !page.contains(&w.email) && !page.contains(&v.email),
        "{page}"
    );
    for width in [360, 1280] {
        dlayout(&browser, &h, "consulta", width).await?;
    }
    let _ = std::fs::remove_dir_all(&files);
    write_json(
        &h.evidence.join("field-diary.json"),
        &json!({"diary": "folha aberta, recusa com campos mantidos, fotos com e sem localização, conferência, confirmação, nova revisão e consulta", "widths": [360, 1280]}),
    )?;
    browser.close().await?;
    Ok(())
}
