//! Issue 12 no navegador: obra criada pela tela com coordenada recusada e depois
//! corrigida sem perder campos, rateio por município com soma ao vivo e cálculo pelas
//! dimensões, mapa privado navegável pelo teclado e obra sem localização listada à parte.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_contracts::access::{AccessCommand, ScopeKind};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::organizations::*;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{Browser, ENTER, HOME, Harness, TestResult, write_json};

const WAIT: Duration = Duration::from_secs(30);
const SESSION_COOKIE: &str = "__Host-canteiro-session";

fn totp(secret: &str) -> TestResult<String> {
    let bytes = data_encoding::BASE32_NOPAD.decode(secret.as_bytes())?;
    let counter = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() / 30;
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&bytes)?;
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 15);
    let value = u32::from_be_bytes(digest[offset..offset + 4].try_into()?) & 0x7fff_ffff;
    Ok(format!("{:06}", value % 1_000_000))
}

/// Conta fictícia com verificação em duas etapas; devolve e-mail e sessão.
async fn account(h: &Harness) -> TestResult<(String, String)> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| "Unable to generate fixture credentials")?;
    let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random);
    let email = format!("portfolio-{}@example.invalid", nonce.to_lowercase());
    let password = format!("Acesso isolado {nonce}");
    let mut result = h.auth.context(None).await?;
    for command in [AuthCommand::Register {
        email: email.clone(),
        password: password.clone(),
    }] {
        result = h
            .auth
            .execute(&result.session_token, command, &email)
            .await?;
    }
    let mut code = None;
    for message in h.auth.pending_mail(25).await? {
        if message.email == email && message.kind == "verify_email" {
            code = Some(message.token.clone());
        }
        h.auth.mark_mail_delivered(&message.id).await?;
    }
    for command in [
        AuthCommand::VerifyEmail {
            token: code.ok_or("Missing verification fixture")?,
            password: password.clone(),
        },
        AuthCommand::Login {
            email: email.clone(),
            password: password.clone(),
        },
        AuthCommand::StartMfa {
            password: password.clone(),
        },
    ] {
        result = h
            .auth
            .execute(&result.session_token, command, &email)
            .await?;
    }
    let setup = result.mfa_setup.clone().ok_or("Missing MFA fixture")?;
    result = h
        .auth
        .execute(
            &result.session_token,
            AuthCommand::ConfirmMfa {
                code: totp(&setup)?,
            },
            &email,
        )
        .await?;
    Ok((email, result.session_token))
}

/// Empresa selecionada e uma obra criada antes, ainda sem cadastro na carteira.
async fn workplace(h: &Harness, session: &str) -> TestResult {
    let name = "Construtora Fictícia Carteira";
    let created = h
        .auth
        .organizations_execute(session, OrganizationCommand::Create { name: name.into() })
        .await?;
    let id = created
        .state
        .organizations
        .iter()
        .find(|o| o.name == name)
        .ok_or("fixture company missing")?
        .id
        .clone();
    let selected = h
        .auth
        .organizations_execute(
            session,
            OrganizationCommand::Select {
                organization_id: id.clone(),
                expected_context_version: created.state.context_version,
            },
        )
        .await?;
    let active = selected.state.active.ok_or("company not selected")?;
    h.auth
        .access_execute(
            session,
            AccessCommand::CreateScope {
                context: OrganizationScope {
                    organization_id: id,
                    organization_version: active.organization.version,
                    context_version: selected.state.context_version,
                },
                kind: ScopeKind::Work,
                name: "Obra Fictícia Sem Cadastro".into(),
                parent_id: None,
            },
        )
        .await?;
    Ok(())
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-portfolio-ready]')?.dataset.portfolioReady==='true'&&document.querySelector('[data-portfolio-busy]')?.dataset.portfolioBusy==='false';",WAIT).await
}

/// Ativa o controle pelo teclado e espera o servidor responder.
async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser.text("#pf-feedback").await
}

/// Escolhe pelo teclado a opção com o valor indicado.
async fn pick(browser: &Browser, selector: &str, value: &str) -> TestResult {
    let expression = format!(
        "return [...document.querySelector({}).options].findIndex(o=>o.value==={});",
        serde_json::to_string(selector)?,
        serde_json::to_string(value)?
    );
    browser
        .wait(&expression.replace("return ", "return -1 !== "), WAIT)
        .await?;
    let index = browser
        .execute(&expression)
        .await?
        .as_u64()
        .ok_or("option")?;
    browser
        .choose(selector, usize::try_from(index)?, value)
        .await
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#pf-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.portfolio-page input,.portfolio-page select')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!document.querySelector('label[for=\"'+e.id+'\"]')||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Portfolio overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled portfolio field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("portfolio-{label}-{width}.png")))
        .await?;
    Ok(report)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn portfolio_work_allocation_and_private_map_work_in_the_browser() -> TestResult {
    let h = Harness::start("portfolio-interface").await?;
    let (email, session) = account(&h).await?;
    workplace(&h, &session).await?;

    // A página pública não revela dados antes da sessão.
    let html = h
        .http
        .get(format!("{}/carteira", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Carteira") && !html.contains(&email));
    assert!(!html.contains("Obra Fictícia Sem Cadastro"));

    let browser = Browser::start(&h).await?;
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":SESSION_COOKIE,"value":session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}/carteira", h.app_url)).await?;
    ready(&browser).await?;
    // A obra criada antes aparece como incompleta e fora do mapa, sem posição estimada.
    let unlocated = browser.text("#pf-unlocated").await?;
    assert!(
        unlocated.contains("Obra Fictícia Sem Cadastro"),
        "{unlocated}"
    );
    assert_eq!(
        browser
            .execute("return document.querySelectorAll('#pf-map .pf-map-point').length;")
            .await?,
        0
    );
    let empty = layout(&browser, &h, "panel-empty", 360).await?;

    // 1. Nova obra linear com latitude e longitude trocadas: recusada, campos mantidos.
    press(&browser, "#pf-tab-new").await?;
    press(&browser, "#pf-new").await?;
    browser.fill("#pf-name", "Obra Fictícia Via Norte").await?;
    pick(&browser, "#pf-nature", "linear").await?;
    browser.fill("#pf-code", "vn-01").await?;
    browser.fill("#pf-road", "Via Fictícia 101").await?;
    browser.fill("#pf-dimension", "1000,5").await?;
    pick(&browser, "#pf-unit", "m").await?;
    pick(&browser, "#pf-uf", "SC").await?;
    pick(&browser, "#pf-municipality", "4299001").await?;
    browser.fill("#pf-latitude", "-148,5").await?;
    browser.fill("#pf-longitude", "-27,6").await?;
    pick(&browser, "#pf-origin", "survey").await?;
    press(&browser, "#pf-save").await?;
    let swapped = feedback(&browser).await?;
    assert!(swapped.contains("invertidas"), "{swapped}");
    assert_eq!(
        browser.property("#pf-name", "value").await?,
        "Obra Fictícia Via Norte"
    );
    assert_eq!(
        browser.property("#pf-road", "value").await?,
        "Via Fictícia 101"
    );
    let refused = layout(&browser, &h, "refused", 360).await?;

    // 2. Coordenada corrigida: a obra é gravada e o detalhe abre.
    browser.fill("#pf-latitude", "-27,5954").await?;
    browser.fill("#pf-longitude", "-48,548").await?;
    press(&browser, "#pf-save").await?;
    let created = feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('pf-detail-title')?.innerText.includes('Via Norte');",
            WAIT,
        )
        .await?;
    ready(&browser).await?;
    let detail = browser.text("#pf-detail-title").await?;
    assert!(
        detail.contains("Obra Fictícia Via Norte"),
        "{created} {detail}"
    );

    // 3. Rateio aberto mostra o que falta; o cálculo pelas dimensões fecha 100%.
    pick(&browser, "#pf-towns-uf", "SC").await?;
    press(&browser, "#pf-line-add").await?;
    press(&browser, "#pf-line-add").await?;
    pick(&browser, "#pf-line-0-municipality", "4299001").await?;
    pick(&browser, "#pf-line-1-municipality", "4299002").await?;
    browser.fill("#pf-line-0-dimension", "600").await?;
    browser.fill("#pf-line-1-dimension", "400").await?;
    browser.fill("#pf-line-0-percent", "60").await?;
    browser.fill("#pf-line-1-percent", "30").await?;
    let open = browser.text("#pf-allocation-status").await?;
    assert!(
        open.contains("faltam 10%") && open.contains("0,5 m"),
        "{open}"
    );
    press(&browser, "#pf-line-save").await?;
    let blocked = feedback(&browser).await?;
    assert!(blocked.contains("não fecha"), "{blocked}");
    browser.fill("#pf-line-1-dimension", "400,5").await?;
    press(&browser, "#pf-line-suggest").await?;
    let percents = (
        browser.property("#pf-line-0-percent", "value").await?,
        browser.property("#pf-line-1-percent", "value").await?,
    );
    let closed = browser.text("#pf-allocation-status").await?;
    assert!(closed.contains("O rateio fecha"), "{closed} {percents:?}");
    press(&browser, "#pf-line-save").await?;
    let saved = feedback(&browser).await?;
    assert!(saved.contains("ateio"), "{saved}");
    let allocation = layout(&browser, &h, "allocation", 360).await?;
    layout(&browser, &h, "allocation", 1280).await?;

    // 4. Mapa privado: um ponto por obra com coordenada, aberto pelo teclado.
    press(&browser, "#pf-tab-panel").await?;
    browser
        .wait(
            "return document.querySelectorAll('#pf-map .pf-map-point').length===1;",
            WAIT,
        )
        .await?;
    let summary = browser
        .text("#pf-summary")
        .await?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(summary.contains("2 obras no seu acesso"), "{summary}");
    let panel = layout(&browser, &h, "panel", 1280).await?;
    layout(&browser, &h, "panel", 360).await?;
    browser.tab_to("#pf-map .pf-map-point").await?;
    browser.key(ENTER).await?;
    ready(&browser).await?;
    browser
        .wait(
            "return !document.getElementById('pf-detail-title').closest('[hidden]') && document.activeElement?.id==='pf-detail-title';",
            WAIT,
        )
        .await?;

    let logs = browser.logs().await?;
    let severe: Vec<&Value> = logs
        .as_array()
        .map(|l| l.iter().filter(|e| e["level"] == "SEVERE").collect())
        .unwrap_or_default();
    assert!(severe.is_empty(), "Browser errors: {severe:?}");
    write_json(
        &h.evidence.join("portfolio-interface.json"),
        &json!({
            "status":"passed",
            "environment":h.environment,
            "browser":browser.versions,
            "swappedMessage":swapped,
            "createdMessage":created,
            "openAllocation":open,
            "blockedMessage":blocked,
            "suggested":[percents.0, percents.1],
            "closedAllocation":closed,
            "savedMessage":saved,
            "summary":summary,
            "layout":{"empty360":empty,"refused360":refused,"allocation360":allocation,"panel1280":panel},
            "screenshots":["portfolio-panel-empty-360.png","portfolio-refused-360.png","portfolio-allocation-360.png","portfolio-allocation-1280.png","portfolio-panel-1280.png","portfolio-panel-360.png"]
        }),
    )?;
    browser.close().await?;
    Ok(())
}
