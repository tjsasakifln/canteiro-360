//! Jornada das etapas #50 a #59 por formulários nativos e teclado.
//! Risco e tarefa de projeto, proposta de fornecedor, busca e relatório gerado.
use super::{
    A, Browser, ENTER, Graph, Harness, R, TestResult, Uuid, Value, WAIT, WORK, authenticate,
    database,
    finance_journey::{expect, isolated, submit},
    fixture_grant, geometry, graph, json, reliability, scroll_for_full_capture, write_json,
};
use canteiro_contracts::projects::ProjectCommand;

const REPORT: &str = "collaboration-reports";

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn project_supplier_and_report_work_by_keyboard() -> TestResult {
    let h = Harness::start(REPORT).await?;
    let result = exercise(&h).await;
    write_json(
        &h.evidence.join(format!("{REPORT}.json")),
        &match &result {
            Ok((layouts, browser)) => {
                json!({"status":"passed","environment":h.environment,"browser":browser,
                "scope":"risco e tarefa de projeto, proposta por item compartilhado e revogação, busca, favorito, relatório ao vivo e arquivo gerado",
                "layouts":layouts})
            }
            Err(_) => json!({"status":"failed"}),
        },
    )?;
    result.map(|_| ())
}

async fn capture(
    h: &Harness,
    browser: &Browser,
    path: &str,
    stem: &str,
    layouts: &mut Vec<Value>,
) -> TestResult {
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        let layout = geometry(browser, path, width).await?;
        scroll_for_full_capture(browser).await?;
        browser
            .full_screenshot(&h.evidence.join(format!("colaboracao-{stem}-{width}.png")))
            .await?;
        layouts.push(json!({"route":path,"state":stem,"width":width,"layout":layout}));
    }
    Ok(())
}

async fn project(h: &Harness, g: &Graph) -> TestResult<String> {
    let context = reliability(h, &g.owner).await?;
    let id = h
        .auth
        .projects_execute(
            &g.owner.session,
            serde_json::from_value::<ProjectCommand>(json!({
                "context":context,"operation_key":Uuid::new_v4(),"project_id":null,"expected_version":null,
                "reason":"Projeto de ensaio","change":{"action":"save","spec":{
                    "title":"Projeto executivo de ensaio","discipline":"Pavimentação","objective":"Detalhar a obra",
                    "scope":"Plantas e memoriais","external_reference":"","work_id":g.work,"stakeholder_ids":[],"deliveries":[]}}
            }))?,
        )
        .await?
        .project
        .id;
    fixture_grant(
        h,
        &g.owner,
        &g.owner,
        &id,
        R::Manager,
        vec![A::View, A::EditProject],
    )
    .await?;
    Ok(id)
}

async fn follow(browser: &Browser, selector: &str, path: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.execute("window.__antes=true; return true;").await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            &format!(
                "return !window.__antes && location.pathname==={} && document.readyState==='complete';",
                serde_json::to_string(path)?
            ),
            WAIT,
        )
        .await
}

#[allow(clippy::too_many_lines)]
async fn exercise(h: &Harness) -> TestResult<(Vec<Value>, Value)> {
    let g = graph(h).await?;
    let project = project(h, &g).await?;
    for (target, role, acts) in [
        (&g.work, R::Manager, vec![A::View, A::ManagePortfolio]),
        (&g.contract, R::Finance, vec![A::View, A::RecordPayment]),
    ] {
        fixture_grant(h, &g.owner, &g.owner, target, role, acts).await?;
    }
    let mut layouts = Vec::new();
    let browser = Browser::start(h).await?;
    authenticate(h, &browser, &g.owner).await?;
    browser.viewport(1280, 900, false).await?;
    let start = format!("{}/privado/busca", h.app_url);
    for (path, query, heading, stem) in [
        (
            "/privado/encerramento",
            format!("contrato={}", g.contract),
            "Encerramento do contrato",
            "encerramento",
        ),
        (
            "/privado/manutencao",
            format!("ativo={}", g.work),
            "Manutenção",
            "manutencao",
        ),
        (
            "/privado/manutencao/acordos",
            format!("contrato={}", g.contract),
            "Acordos de manutenção",
            "acordos",
        ),
        (
            "/privado/revisoes",
            format!("projeto={project}"),
            "Revisões de projeto",
            "revisoes",
        ),
        (
            "/privado/riscos",
            format!("projeto={project}"),
            "Riscos, problemas e mudanças",
            "riscos",
        ),
        (
            "/privado/cronograma-projeto",
            format!("projeto={project}"),
            "Cronograma do projeto",
            "cronograma",
        ),
    ] {
        let url = format!("{}{path}?{query}", h.app_url);
        isolated(h, &g, &url).await?;
        browser.navigate(&url).await?;
        assert!(browser.text("main h1").await?.contains(heading), "{path}");
        capture(h, &browser, path, stem, &mut layouts).await?;
    }

    let page = |path: &str| format!("{}{path}?projeto={project}", h.app_url);
    browser.navigate(&page("/privado/riscos")).await?;
    submit(
        &browser,
        "Registrar risco",
        &[
            ("title", "Chuva acima da média"),
            ("cause", "Período chuvoso"),
            ("effect", "Atraso na terraplenagem"),
            ("probability", "4"),
            ("impact", "3"),
            ("response", "Reduzir"),
            ("act", "Antecipar a drenagem"),
            ("responsible", &g.owner.email),
            ("due_on", &g.measurement_end),
            ("exposure", "1.500,00"),
            ("reason", "Análise inicial"),
        ],
    )
    .await?;
    expect(&browser, &["Chuva acima da média", "Antecipar a drenagem"]).await?;
    capture(h, &browser, "/privado/riscos", "risco", &mut layouts).await?;

    // Um item com prazo leva a tarefa a outra pessoa, sem abrir a obra.
    let share = format!("{}/privado/compartilhar?registro={}", h.app_url, g.work);
    isolated(h, &g, &share).await?;
    browser.navigate(&share).await?;
    let sharing = [
        ("recipient", g.approver.email.as_str()),
        ("purpose", "Consultar o documento"),
        ("title", "Recuperação do acesso"),
        ("message", "Informe prazo e valor para refazer o acesso."),
        ("expires_on", "2099-01-01"),
        ("reason", "Consulta de preço"),
    ];
    submit(&browser, "Compartilhar um item", &sharing).await?;
    expect(&browser, &["prazo entre hoje e um ano"]).await?;
    let kept = "form[aria-label='Compartilhar um item'] [name='title']";
    assert_eq!(
        browser.property(kept, "value").await?,
        "Recuperação do acesso"
    );
    let today = browser
        .execute("return new Date(Date.now()+864e5).toISOString().slice(0,10);")
        .await?;
    submit(
        &browser,
        "Compartilhar um item",
        &[
            ("purpose", "Propor execução"),
            ("expires_on", today.as_str().ok_or("Data ausente")?),
        ],
    )
    .await?;
    expect(&browser, &["Recuperação do acesso", "Ativo"]).await?;
    capture(
        h,
        &browser,
        "/privado/compartilhar",
        "compartilhar",
        &mut layouts,
    )
    .await?;

    let supplier = Browser::start(h).await?;
    authenticate(h, &supplier, &g.approver).await?;
    let portal = format!("{}/privado/portal", h.app_url);
    assert!(!h.http.get(&portal).send().await?.status().is_success());
    supplier.navigate(&portal).await?;
    follow(&supplier, ".portal-list a", "/privado/portal").await?;
    submit(
        &supplier,
        "Propor execução",
        &[
            ("description", "Refazer o acesso com pavimento intertravado"),
            ("days", "15"),
            ("amount", "4.250,00"),
            ("reason", "Proposta conferida"),
        ],
    )
    .await?;
    expect(&supplier, &["Proposta enviada", "4.250,00"]).await?;
    capture(h, &supplier, "/privado/portal", "portal", &mut layouts).await?;
    browser.navigate(&share).await?;
    expect(&browser, &["4.250,00", "Prazo de 15 dias"]).await?;
    submit(
        &browser,
        "Revogar acesso",
        &[("reason", "Consulta encerrada")],
    )
    .await?;
    expect(&browser, &["Revogado"]).await?;
    supplier.navigate(&portal).await?;
    assert!(
        !supplier
            .text("main")
            .await?
            .contains("Recuperação do acesso")
    );
    supplier.close().await?;

    // Palavra familiar encontra a tarefa. O favorito volta ao mesmo lugar.
    browser.navigate(&start).await?;
    submit_search(&browser, "medicao").await?;
    expect(&browser, &["Medições"]).await?;
    submit(&browser, "Favoritar Medições", &[]).await?;
    expect(&browser, &["Favoritos"]).await?;
    submit_search(&browser, WORK).await?;
    expect(&browser, &[WORK, "Obra"]).await?;
    capture(h, &browser, "/privado/busca", "busca", &mut layouts).await?;

    let reports = format!("{}/privado/relatorios", h.app_url);
    assert!(!h.http.get(&reports).send().await?.status().is_success());
    browser.navigate(&reports).await?;
    expect(&browser, &["Pendências e consistência", "Situação"]).await?;
    capture(
        h,
        &browser,
        "/privado/relatorios",
        "pendencias",
        &mut layouts,
    )
    .await?;
    browser
        .navigate(&format!("{reports}?tipo=portfolio"))
        .await?;
    expect(&browser, &["Carteira por obra", "1.000,00"]).await?;
    submit(&browser, "Gerar PDF e planilhas", &[]).await?;
    expect(&browser, &["Em geração"]).await?;
    let database = database().await?;
    while canteiro_application::report_queue::run_next(&database).await? {}
    browser
        .navigate(&format!("{reports}?tipo=portfolio"))
        .await?;
    capture(h, &browser, "/privado/relatorios", "carteira", &mut layouts).await?;
    let file = browser.attribute("a[href*='formato=csv']", "href").await?;
    let url = format!("{}{}", h.app_url, file.as_str().ok_or("Arquivo ausente")?);
    let get = |session: &str| {
        h.http
            .get(&url)
            .header("Cookie", format!("__Host-canteiro-session={session}"))
            .send()
    };
    let body = get(&g.owner.session).await?;
    assert_eq!(body.headers()["cache-control"], "no-store");
    assert!(body.text().await?.contains("1.000,00"));
    assert!(!get(&g.stranger.session).await?.status().is_success());
    follow(&browser, "a[href*='pedido=']", "/privado/relatorios").await?;
    expect(&browser, &["Este é o arquivo gerado", "1.000,00"]).await?;
    follow(
        &browser,
        "table.commercial-table tbody a",
        "/privado/financeiro",
    )
    .await?;
    expect(&browser, &[WORK]).await?;
    let versions = browser.versions.clone();
    browser.close().await?;
    Ok((layouts, versions))
}

async fn submit_search(browser: &Browser, query: &str) -> TestResult {
    browser.fill("[name='q'][type='search']", query).await?;
    browser.execute("window.__antes=true; return true;").await?;
    browser
        .tab_to("form[role='search'] button[type='submit']")
        .await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return !window.__antes && document.readyState==='complete';",
            WAIT,
        )
        .await
}
