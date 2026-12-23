//! Issue 11 no navegador: consulta antes de cadastrar, CNPJ alfanumérico formatado com
//! letras, reutilização do cadastro existente, conta bancária com revisões depois de
//! conceder a permissão, profissional designado sem acesso e importação com prévia.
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
use support::{Browser, DOWN, ENTER, HOME, Harness, TestResult, write_json};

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
    let email = format!("parties-{}@example.invalid", nonce.to_lowercase());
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

/// Empresa selecionada e uma obra para a designação.
async fn workplace(h: &Harness, session: &str) -> TestResult {
    let name = "Construtora Fictícia Cadastros";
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
                name: "Obra Fictícia Horizonte".into(),
                parent_id: None,
            },
        )
        .await?;
    Ok(())
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-parties-ready]')?.dataset.partiesReady==='true'&&document.querySelector('[data-parties-busy]')?.dataset.partiesBusy==='false';",WAIT).await
}

/// Ativa o controle pelo teclado e espera o servidor responder.
async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser.text("#parties-feedback").await
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#parties-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.parties-page input,.parties-page textarea,.parties-page select')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!document.querySelector('label[for=\"'+e.id+'\"]')||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Parties overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled parties field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("parties-{label}-{width}.png")))
        .await?;
    Ok(report)
}

async fn check(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(" ").await?;
    Ok(())
}

/// Escolhe a primeira opção depois de "Escolha" pelo teclado, sem saber o valor.
async fn choose_first(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(" ").await?;
    browser.key(HOME).await?;
    browser.key(DOWN).await?;
    browser.key(ENTER).await?;
    let expression = format!(
        "return document.querySelector({})?.value.length>0;",
        serde_json::to_string(selector)?
    );
    browser.wait(&expression, WAIT).await
}

/// Digita a data no campo como a pessoa faria, na ordem do idioma do navegador.
async fn type_date(browser: &Browser, selector: &str, iso: &str) -> TestResult {
    let (year, rest) = iso.split_once('-').ok_or("date")?;
    let (month, day) = rest.split_once('-').ok_or("date")?;
    let expected = format!(
        "return document.querySelector({})?.value==={};",
        serde_json::to_string(selector)?,
        serde_json::to_string(iso)?
    );
    for keys in [format!("{month}{day}{year}"), format!("{day}{month}{year}")] {
        browser.click(selector).await?;
        let id = browser.element(selector).await?;
        browser
            .post(&format!("element/{id}/value"), json!({"text":keys}))
            .await?;
        if browser
            .wait(&expected, Duration::from_secs(2))
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    Err(format!("date not accepted in {selector}").into())
}

async fn tab(browser: &Browser, name: &str) -> TestResult {
    press(browser, &format!("#parties-tab-{name}")).await
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn parties_lookup_reuse_bank_revisions_professionals_and_import_work_in_the_browser()
-> TestResult {
    let h = Harness::start("parties-interface").await?;
    let (email, session) = account(&h).await?;
    workplace(&h, &session).await?;

    // A página pública não revela dados antes da sessão.
    let html = h
        .http
        .get(format!("{}/cadastros", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Cadastros") && !html.contains(&email));

    let browser = Browser::start(&h).await?;
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":SESSION_COOKIE,"value":session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser
        .navigate(&format!("{}/cadastros", h.app_url))
        .await?;
    ready(&browser).await?;
    let empty = layout(&browser, &h, "empty", 360).await?;

    // 1. CNPJ inválido: recusado pela mesma validação do servidor, campo mantido.
    browser.fill("#parties-document", "12ABC34501DE36").await?;
    press(&browser, "#parties-check").await?;
    let invalid = feedback(&browser).await?;
    assert!(invalid.contains("CNPJ inválido"), "{invalid}");
    assert_eq!(
        browser.property("#parties-document", "value").await?,
        "12ABC34501DE36"
    );

    // 2. Consulta antes de cadastrar; minúsculas e pontuação viram o CNPJ com letras.
    browser
        .fill("#parties-document", "12.abc.345/01de-35")
        .await?;
    press(&browser, "#parties-check").await?;
    assert_eq!(
        browser.property("#parties-document", "value").await?,
        "12.ABC.345/01DE-35"
    );
    browser
        .wait(
            "return !document.getElementById('parties-name').closest('[hidden]');",
            WAIT,
        )
        .await?;
    browser
        .fill("#parties-name", "Fornecedora Fictícia de Aço Ltda")
        .await?;
    check(&browser, "#parties-supplier").await?;
    browser.fill("#parties-city", "Florianópolis").await?;
    browser.choose("#parties-uf", 24, "SC").await?;
    press(&browser, "#parties-save").await?;
    let created = feedback(&browser).await?;
    assert!(created.contains("criado"), "{created}");
    browser
        .wait(
            "return document.querySelectorAll('#parties-list > li').length===1;",
            WAIT,
        )
        .await?;
    let listed = browser.text("#parties-list").await?;
    assert!(listed.contains("12.ABC.345/01DE-35"), "{listed}");

    // 3. Mesmo documento de novo: a tela orienta reutilizar o cadastro existente.
    browser.fill("#parties-document", "12ABC34501DE35").await?;
    press(&browser, "#parties-check").await?;
    browser
        .wait(
            "return !document.getElementById('parties-existing').hidden;",
            WAIT,
        )
        .await?;
    let existing = browser.text("#parties-existing").await?;
    assert!(
        existing.contains("Fornecedora Fictícia de Aço"),
        "{existing}"
    );
    layout(&browser, &h, "existing", 1280).await?;
    press(&browser, ".parties-open-existing").await?;
    browser
        .wait(
            "return document.getElementById('parties-detail-title').innerText.includes('Aço');",
            WAIT,
        )
        .await?;

    // 4. Sem a permissão própria, a seção bancária não aparece, nem para o administrador.
    assert_eq!(
        browser
            .execute("return !!document.getElementById('parties-bank-title').closest('[hidden]');")
            .await?,
        true
    );
    tab(&browser, "permissions").await?;
    choose_first(&browser, "#parties-grant-user").await?;
    browser
        .choose("#parties-grant-capability", 4, "bank_manage")
        .await?;
    browser
        .fill("#parties-grant-reason", "Responsável pelo financeiro")
        .await?;
    press(&browser, "#parties-grant").await?;
    let granted = feedback(&browser).await?;
    assert!(granted.contains("concedida"), "{granted}");
    tab(&browser, "parties").await?;
    browser
        .wait(
            "return !document.getElementById('parties-bank-save').closest('[hidden]');",
            WAIT,
        )
        .await?;
    browser.fill("#parties-bank-code", "001").await?;
    browser.fill("#parties-bank-branch", "1234-5").await?;
    browser.fill("#parties-bank-number", "98765-4").await?;
    browser
        .fill("#parties-bank-reason", "Dados enviados pelo fornecedor")
        .await?;
    press(&browser, "#parties-bank-save").await?;
    let first = feedback(&browser).await?;
    assert!(first.contains("revisão 1"), "{first}");
    press(&browser, ".parties-bank-change").await?;
    browser.fill("#parties-bank-number", "55555-X").await?;
    browser
        .fill("#parties-bank-reason", "Troca informada por ofício")
        .await?;
    press(&browser, "#parties-bank-save").await?;
    let second = feedback(&browser).await?;
    assert!(second.contains("revisão anterior"), "{second}");
    let account = browser.text(".parties-account").await?;
    assert!(
        account.contains("Revisão 2") && account.contains("55555-X"),
        "{account}"
    );
    assert!(
        account.contains("Revisão 1") && account.contains("98765-4"),
        "{account}"
    );
    let bank_mobile = layout(&browser, &h, "bank", 360).await?;
    layout(&browser, &h, "bank", 1280).await?;

    // 5. Profissional sem login: consulta, cadastro e designação sem acesso automático.
    tab(&browser, "professionals").await?;
    browser
        .fill("#parties-pro-name", "Engenheira Fictícia Silva")
        .await?;
    browser.choose("#parties-pro-council", 1, "crea").await?;
    browser
        .fill("#parties-pro-registration", "sc-123456")
        .await?;
    browser.choose("#parties-pro-uf", 24, "SC").await?;
    press(&browser, "#parties-pro-save").await?;
    let checked = feedback(&browser).await?;
    assert!(checked.contains("Nenhum profissional"), "{checked}");
    press(&browser, "#parties-pro-save").await?;
    browser
        .wait(
            "return document.querySelectorAll('#parties-professionals > li').length===1;",
            WAIT,
        )
        .await?;
    choose_first(&browser, "#parties-designation-professional").await?;
    choose_first(&browser, "#parties-designation-scope").await?;
    type_date(&browser, "#parties-designation-start", "2026-03-01").await?;
    press(&browser, "#parties-designate").await?;
    let designated = feedback(&browser).await?;
    assert!(designated.contains("não dá acesso"), "{designated}");
    let professionals = browser.text("#parties-professionals").await?;
    assert!(
        professionals.contains("Responsável técnico")
            && professionals.contains("CREA SC-123456/SC"),
        "{professionals}"
    );
    layout(&browser, &h, "professionals", 360).await?;
    layout(&browser, &h, "professionals", 1280).await?;

    // 6. Importação: prévia sem efeito, depois somente as linhas novas.
    tab(&browser, "import").await?;
    browser
        .fill(
            "#parties-import-text",
            "PJ;12ABC34501DE35;Já existe;;cliente\nPF;012.345.678-90;Maria Fictícia;;cliente\nPJ;A1B2C3D4000194;Errada;;fornecedor",
        )
        .await?;
    press(&browser, "#parties-import-preview").await?;
    let summary = browser.text("#parties-import-summary").await?;
    assert_eq!(
        summary,
        "0 novos · 1 a conferir na confirmação · 1 já cadastrados · 1 com problema"
    );
    layout(&browser, &h, "import", 360).await?;
    press(&browser, ".parties-import-confirm").await?;
    let imported = feedback(&browser).await?;
    assert!(imported.contains("1 cadastros criados"), "{imported}");
    tab(&browser, "parties").await?;
    browser
        .wait(
            "return document.querySelectorAll('#parties-list > li').length===2;",
            WAIT,
        )
        .await?;
    let listed = browser.text("#parties-list").await?;
    assert!(listed.contains("***.345.678-**"), "CPF masked: {listed}");
    let desktop = layout(&browser, &h, "list", 1280).await?;

    // 7. Busca (revisão da issue 11): o início do CNPJ encontra a empresa; o início do
    // CPF não encontra a pessoa sem Ver CPF completo; o termo nunca vai ao endereço.
    browser.fill("#parties-search", "12abc").await?;
    press(&browser, "#parties-search-button").await?;
    browser
        .wait(
            "return document.querySelectorAll('#parties-list > li').length===1 && document.querySelector('#parties-list').textContent.includes('12.ABC.345/01DE-35');",
            WAIT,
        )
        .await?;
    browser.fill("#parties-search", "012.345").await?;
    press(&browser, "#parties-search-button").await?;
    browser
        .wait(
            "return document.querySelectorAll('#parties-list > li').length===0;",
            WAIT,
        )
        .await?;
    let address: String = serde_json::from_value(
        browser
            .execute("return window.location.href + ' ' + performance.getEntriesByType('resource').map(e => e.name).join(' ');")
            .await?,
    )?;
    assert!(
        !address.contains("busca") && !address.contains("012.345") && !address.contains("12abc"),
        "search term left in an address: {address}"
    );

    let logs = browser.logs().await?;
    let severe: Vec<&Value> = logs
        .as_array()
        .map(|l| l.iter().filter(|e| e["level"] == "SEVERE").collect())
        .unwrap_or_default();
    // A consulta do CNPJ inválido é recusada no navegador, sem chamada ao servidor.
    assert!(severe.is_empty(), "Browser errors: {severe:?}");
    write_json(
        &h.evidence.join("parties-interface.json"),
        &json!({
            "status":"passed",
            "environment":h.environment,
            "browser":browser.versions,
            "invalidMessage":invalid,
            "createdMessage":created,
            "existingCard":existing,
            "bankMessages":[first, second],
            "designationMessage":designated,
            "importSummary":summary,
            "importMessage":imported,
            "layout":{"empty360":empty,"bank360":bank_mobile,"list1280":desktop},
            "screenshots":["parties-empty-360.png","parties-existing-1280.png","parties-bank-360.png","parties-bank-1280.png","parties-professionals-360.png","parties-professionals-1280.png","parties-import-360.png","parties-list-1280.png"]
        }),
    )?;
    browser.close().await?;
    Ok(())
}
