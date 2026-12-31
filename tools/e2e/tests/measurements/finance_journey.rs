//! Jornada das etapas #40 a #49 por formulários nativos, sem script próprio.
//! A compra direta percorre pedido, decisão, título, baixa e estorno.
use super::{
    A, AccessCommand, Browser, CONTRACT, ENTER, Graph, Harness, R, SERVICE, TestResult, Uuid,
    Value, WAIT, WORK, authenticate, fixture_grant, geometry, graph, json, reliability, scope,
    scroll_for_full_capture, write_json,
};

const REPORT: &str = "financial-delivery";
const FINANCE: &str = "/privado/financeiro";
const DECISIONS: &str = "/privado/decisoes";

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn direct_purchase_needs_decision_before_title_and_cash() -> TestResult {
    let h = Harness::start(REPORT).await?;
    match exercise(&h).await {
        Ok((layouts, browser)) => write_json(
            &h.evidence.join(format!("{REPORT}.json")),
            &json!({"status":"passed","environment":h.environment,"browser":browser,
                "scope":"aditivos, correções, decisões, financeiro e entrega por formulário nativo; compra direta decidida por outra pessoa, título, baixa conferida e estorno",
                "layouts":layouts}),
        ),
        Err(error) => {
            write_json(
                &h.evidence.join(format!("{REPORT}.json")),
                &json!({"status":"failed"}),
            )?;
            Err(error)
        }
    }
}

/// Abre o formulário pelo teclado, preenche e envia com Enter no botão.
pub(super) async fn submit(browser: &Browser, form: &str, fields: &[(&str, &str)]) -> TestResult {
    let selector = format!("form[aria-label={}]", serde_json::to_string(form)?);
    let summary = format!("details:has(> {selector}) > summary");
    let closed = browser
        .execute(&format!(
            "const f=document.querySelector({}); if(!f) return null; return !!f.closest('details:not([open])');",
            serde_json::to_string(&selector)?
        ))
        .await?;
    if closed.is_null() {
        return Err(format!("Formulário ausente: {form}").into());
    }
    if closed == true {
        browser.tab_to(&summary).await?;
        browser.key(ENTER).await?;
    }
    for (name, value) in fields {
        let field = format!("{selector} [name='{name}']");
        let native = browser
            .execute(&format!(
                "const e=document.querySelector({}); return e ? (e.type==='checkbox' ? 'check' : e.tagName==='SELECT'||e.type==='date' ? 'set' : 'text') : null;",
                serde_json::to_string(&field)?
            ))
            .await?;
        match native.as_str() {
            Some("check") => browser.click(&field).await?,
            Some("text") => browser.fill(&field, value).await?,
            Some(_) => {
                // Data e lista: valor nativo, por texto visível ou valor.
                let chosen = browser
                    .execute(&format!(
                        "const e=document.querySelector({}), v={}; e.value=e.tagName==='SELECT' ? ([...e.options].find(o=>o.value===v||o.textContent.includes(v))?.value ?? '') : v; return e.value!=='';",
                        serde_json::to_string(&field)?,
                        serde_json::to_string(value)?
                    ))
                    .await?;
                assert_eq!(chosen, true, "Opção {value} ausente em {name}");
            }
            None => return Err(format!("Campo {name} ausente em {form}").into()),
        }
    }
    browser.execute("window.__antes=true; return true;").await?;
    browser
        .tab_to(&format!("{selector} button[type='submit']"))
        .await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return !window.__antes && document.readyState==='complete';",
            WAIT,
        )
        .await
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
            .full_screenshot(&h.evidence.join(format!("financeiro-{stem}-{width}.png")))
            .await?;
        layouts.push(json!({"route":path,"state":stem,"width":width,"layout":layout}));
    }
    Ok(())
}

pub(super) async fn expect(browser: &Browser, tokens: &[&str]) -> TestResult {
    let content = browser.text("main").await?;
    for token in tokens {
        assert!(content.contains(token), "Falta {token} em:\n{content}");
    }
    Ok(())
}

async fn prepare(h: &Harness, g: &Graph) -> TestResult {
    for (person, role, acts) in [
        (&g.owner, R::Finance, vec![A::View, A::RecordPayment]),
        (&g.approver, R::Approver, vec![A::View, A::AuthorizePayment]),
    ] {
        for target in [&g.work, &g.contract] {
            fixture_grant(h, &g.owner, person, target, role, acts.clone()).await?;
        }
    }
    let access = h.auth.access_context(&g.owner.session).await?.state;
    h.auth
        .access_execute(
            &g.owner.session,
            AccessCommand::SetPolicy {
                context: scope(&access),
                scope_id: g.work.clone(),
                action: A::AuthorizePayment,
                threshold: "1000".parse()?,
                approvals_above_threshold: 1,
                segregate_proposer: true,
                expected_version: None,
            },
        )
        .await?;
    Ok(())
}

pub(super) async fn isolated(h: &Harness, g: &Graph, url: &str) -> TestResult {
    assert!(!h.http.get(url).send().await?.status().is_success());
    let body = h
        .http
        .get(url)
        .header(
            "Cookie",
            format!("__Host-canteiro-session={}", g.stranger.session),
        )
        .send()
        .await?
        .text()
        .await?;
    assert!(
        !body.contains(CONTRACT) && !body.contains(WORK) && !body.contains(SERVICE),
        "Dados de outro escopo expostos em {url}"
    );
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult<(Vec<Value>, Value)> {
    let g = graph(h).await?;
    prepare(h, &g).await?;
    let mut layouts = Vec::new();
    let browser = Browser::start(h).await?;
    authenticate(h, &browser, &g.owner).await?;
    browser.viewport(1280, 900, false).await?;
    let pair = format!("{}:{}", g.contract, g.work);
    for (path, query, heading, stem) in [
        (
            "/privado/aditivos",
            format!("contrato={}", g.contract),
            "Aditivos",
            "aditivos",
        ),
        (
            "/privado/correcoes",
            format!("registro={pair}"),
            "Correções de medição",
            "correcoes",
        ),
        (
            "/privado/entrega",
            format!("registro={pair}"),
            "Entrega da obra",
            "entrega",
        ),
    ] {
        let url = format!("{}{path}?{query}", h.app_url);
        isolated(h, &g, &url).await?;
        browser.navigate(&format!("{}{FINANCE}", h.app_url)).await?;
        browser
            .tab_to(&format!("nav[aria-label='Áreas'] a[href='{path}']"))
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                &format!(
                    "return location.pathname==={};",
                    serde_json::to_string(path)?
                ),
                WAIT,
            )
            .await?;
        assert_eq!(browser.text("main h1").await?, heading);
        browser.navigate(&url).await?;
        capture(h, &browser, path, stem, &mut layouts).await?;
    }

    let work = format!("{}{FINANCE}?registro={}", h.app_url, g.work);
    isolated(h, &g, &work).await?;
    browser.navigate(&work).await?;
    let purchase = [
        ("description", "Compra direta de ensaio"),
        ("party", "Contratada sintética"),
        ("cost_centre", "Canteiro"),
        ("on", g.start.as_str()),
        ("amount", "valor"),
        ("reason", "Material fora de medição"),
    ];
    let propose = "Propor compra ou despesa direta";
    submit(&browser, propose, &purchase).await?;
    // A recusa conserva o preenchimento e reabre o formulário.
    expect(&browser, &["Confira o valor"]).await?;
    let kept = format!("form[aria-label='{propose}'] [name='description']");
    assert_eq!(
        browser.property(&kept, "value").await?,
        "Compra direta de ensaio"
    );
    capture(h, &browser, FINANCE, "recusa", &mut layouts).await?;
    submit(&browser, propose, &[("amount", "900,00")]).await?;
    expect(&browser, &["Nenhuma parcela liberada"]).await?;

    // Quem propôs vê o pedido, mas não recebe o formulário de decisão.
    let decisions = format!("{}{DECISIONS}", h.app_url);
    assert!(!h.http.get(&decisions).send().await?.status().is_success());
    browser.navigate(&decisions).await?;
    expect(&browser, &["Compra ou despesa direta", "900,00"]).await?;
    let absent = "return !document.querySelector(\"form[aria-label='Decidir pedido']\");";
    assert_eq!(browser.execute(absent).await?, true);
    let other = Browser::start(h).await?;
    authenticate(h, &other, &g.approver).await?;
    other.navigate(&decisions).await?;
    capture(h, &other, DECISIONS, "decisao", &mut layouts).await?;
    submit(
        &other,
        "Decidir pedido",
        &[("approve", "yes"), ("reason", "Compra conferida")],
    )
    .await?;
    expect(&other, &["Nenhum pedido aguarda decisão"]).await?;
    other.close().await?;

    browser.navigate(&format!("{}{FINANCE}", h.app_url)).await?;
    submit(
        &browser,
        "Criar conta de controle",
        &[("name", "Conta de ensaio"), ("reason", "Controle interno")],
    )
    .await?;
    browser.navigate(&work).await?;
    submit(
        &browser,
        "Emitir título",
        &[
            ("description", "Título da compra direta"),
            ("due_on", g.measurement_end.as_str()),
            ("amount_0", "900,00"),
            ("reason", "Compra aprovada"),
        ],
    )
    .await?;
    expect(&browser, &["Título da compra direta", "Vencido"]).await?;
    browser.tab_to("a[href*='titulo=']").await?;
    browser.key(ENTER).await?;
    browser
        .wait("return location.search.includes('titulo=');", WAIT)
        .await?;
    capture(h, &browser, FINANCE, "titulo", &mut layouts).await?;
    submit(
        &browser,
        "Registrar baixa",
        &[
            ("account", "Conta de ensaio"),
            ("on", g.measurement_end.as_str()),
            ("amount", "600,00"),
            ("reason", "Transferência conferida"),
        ],
    )
    .await?;
    // O primeiro envio só mostra o efeito.
    expect(&browser, &["Confira o efeito", "300,00"]).await?;
    assert!(!browser.text("main").await?.contains("por conciliar"));
    capture(h, &browser, FINANCE, "baixa", &mut layouts).await?;
    submit(&browser, "Registrar baixa", &[]).await?;
    expect(&browser, &["por conciliar"]).await?;
    submit(
        &browser,
        "Estornar",
        &[
            ("on", g.measurement_end.as_str()),
            ("reason", "Transferência devolvida"),
        ],
    )
    .await?;
    expect(&browser, &["Estornada depois", "Estorno de"]).await?;
    browser.navigate(&format!("{}{FINANCE}", h.app_url)).await?;
    expect(&browser, &["Previsão de custo final", "1.900,00"]).await?;
    capture(h, &browser, FINANCE, "quadro", &mut layouts).await?;

    // Mesmo com sessão válida, o corpo não aceita empresa ou origem trocada.
    let mut context = reliability(h, &g.owner).await?;
    context.organization_id = Uuid::new_v4().to_string();
    let forged = h
        .http
        .post(format!("{}/api/finance/command", h.app_url))
        .header(
            "Cookie",
            format!("__Host-canteiro-session={}", g.owner.session),
        )
        .json(
            &json!({"context":context,"operation_key":Uuid::new_v4(),"reason":"Ensaio",
            "change":{"action":"account","name":"Outra conta"}}),
        )
        .send()
        .await?;
    assert!(!forged.status().is_success());
    let versions = browser.versions.clone();
    browser.close().await?;
    Ok((layouts, versions))
}
