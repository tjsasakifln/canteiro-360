//! Issue 18 no navegador: planilha em consulta por padrão para quem só consulta; gestor
//! reserva a edição, monta grupo, etapa e serviços pelo teclado, vê o total exato e as
//! pendências, recebe erro claro sem perder o que digitou, define o cronograma de 90 dias
//! e lineariza em 33,34%/33,33%/33,33%, e conclui a edição.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::BudgetQuery;
use canteiro_contracts::access::{AccessAction, AccessCommand, AccessRole, ScopeKind};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::budgets::*;
use canteiro_contracts::organizations::*;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{Browser, ENTER, HOME, Harness, TestResult, write_json};

const WAIT: Duration = Duration::from_secs(30);

struct AccountFixture {
    email: String,
    session: String,
}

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

async fn account(h: &Harness, label: &str, mfa: bool) -> TestResult<AccountFixture> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| "Unable to generate fixture credentials")?;
    let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random);
    let email = format!("budgets-{label}-{}@example.invalid", nonce.to_lowercase());
    let password = format!("Acesso isolado {nonce}");
    let mut result = h.auth.context(None).await?;
    result = h
        .auth
        .execute(
            &result.session_token,
            AuthCommand::Register {
                email: email.clone(),
                password: password.clone(),
            },
            &email,
        )
        .await?;
    let mut code = None;
    for message in h.auth.pending_mail(25).await? {
        if message.email == email && message.kind == "verify_email" {
            code = Some(message.token.clone());
        }
        h.auth.mark_mail_delivered(&message.id).await?;
    }
    result = h
        .auth
        .execute(
            &result.session_token,
            AuthCommand::VerifyEmail {
                token: code.ok_or("Missing verification fixture")?,
                password: password.clone(),
            },
            &email,
        )
        .await?;
    result = h
        .auth
        .execute(
            &result.session_token,
            AuthCommand::Login {
                email: email.clone(),
                password: password.clone(),
            },
            &email,
        )
        .await?;
    if mfa {
        result = h
            .auth
            .execute(
                &result.session_token,
                AuthCommand::StartMfa { password },
                &email,
            )
            .await?;
        let setup = result
            .mfa_setup
            .as_ref()
            .ok_or("Missing MFA enrollment fixture")?;
        let code = totp(setup)?;
        result = h
            .auth
            .execute(
                &result.session_token,
                AuthCommand::ConfirmMfa { code },
                &email,
            )
            .await?;
    }
    Ok(AccountFixture {
        email,
        session: result.session_token,
    })
}

async fn company(h: &Harness, owner: &AccountFixture, name: &str) -> TestResult<String> {
    let r = h
        .auth
        .organizations_execute(
            &owner.session,
            OrganizationCommand::Create { name: name.into() },
        )
        .await?;
    let id = r
        .state
        .organizations
        .into_iter()
        .find(|o| o.name == name)
        .ok_or("fixture company missing")?
        .id;
    h.auth
        .organizations_execute(
            &owner.session,
            OrganizationCommand::Select {
                organization_id: id.clone(),
                expected_context_version: r.state.context_version,
            },
        )
        .await?;
    Ok(id)
}
async fn join(
    h: &Harness,
    owner: &AccountFixture,
    person: &AccountFixture,
    id: &str,
) -> TestResult {
    let state = h.auth.organizations_context(&owner.session).await?.state;
    let org = state
        .active
        .ok_or("fixture company not selected")?
        .organization;
    let invitation = h
        .auth
        .organizations_execute(
            &owner.session,
            OrganizationCommand::Invite {
                scope: OrganizationScope {
                    organization_id: org.id,
                    organization_version: org.version,
                    context_version: state.context_version,
                },
                email: person.email.clone(),
                role: OrganizationRole::Member,
                valid_for_hours: 24,
                membership_valid_until: None,
            },
        )
        .await?;
    let response = h
        .auth
        .organizations_execute(
            &person.session,
            OrganizationCommand::AcceptInvitation {
                token: invitation
                    .invitation_code
                    .ok_or("fixture invitation missing")?,
            },
        )
        .await?;
    h.auth
        .organizations_execute(
            &person.session,
            OrganizationCommand::Select {
                organization_id: id.into(),
                expected_context_version: response.state.context_version,
            },
        )
        .await?;
    Ok(())
}

async fn scope(h: &Harness, p: &AccountFixture) -> TestResult<OrganizationScope> {
    let c = h.auth.organizations_context(&p.session).await?;
    let a = c.state.active.ok_or("company")?.organization;
    Ok(OrganizationScope {
        organization_id: a.id,
        context_version: c.state.context_version,
        organization_version: a.version,
    })
}
async fn new_scope(
    h: &Harness,
    a: &AccountFixture,
    kind: ScopeKind,
    name: &str,
    parent: Option<String>,
) -> TestResult<String> {
    let r = h
        .auth
        .access_execute(
            &a.session,
            AccessCommand::CreateScope {
                context: scope(h, a).await?,
                kind,
                name: name.into(),
                parent_id: parent,
            },
        )
        .await?;
    Ok(r.state
        .scopes
        .into_iter()
        .find(|s| s.name == name)
        .ok_or("scope")?
        .id)
}
async fn grant(
    h: &Harness,
    a: &AccountFixture,
    to: &AccountFixture,
    scope_id: &str,
    role: AccessRole,
    actions: Vec<AccessAction>,
) -> TestResult {
    h.auth
        .access_execute(
            &a.session,
            AccessCommand::Grant {
                context: scope(h, a).await?,
                scope_id: scope_id.into(),
                user_email: to.email.clone(),
                role,
                actions,
                max_amount: "0".parse()?,
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await?;
    Ok(())
}
async fn bcontext(h: &Harness, p: &AccountFixture) -> TestResult<BudgetsContext> {
    let s = h
        .auth
        .budgets_context(&p.session, &BudgetQuery::default())
        .await?
        .state;
    Ok(BudgetsContext {
        organization_id: s.organization.ok_or("company")?.id,
        context_version: s.context_version,
    })
}
async fn brun(
    h: &Harness,
    p: &AccountFixture,
    command: BudgetCommand,
) -> TestResult<BudgetsResponse> {
    Ok(h.auth
        .budgets_execute(
            &p.session,
            command,
            Some(uuid::Uuid::new_v4()),
            &BudgetQuery::default(),
        )
        .await?)
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-budgets-ready]')?.dataset.budgetsReady==='true'&&document.querySelector('[data-budgets-busy]')?.dataset.budgetsBusy==='false';",WAIT).await
}
async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}
async fn feedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('ob-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#ob-feedback").await
}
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
/// Opção cujo texto contém o trecho dado.
async fn pick_text(browser: &Browser, selector: &str, text: &str) -> TestResult {
    let expression = format!(
        "return [...document.querySelector({}).options].find(o=>o.text.includes({}))?.value||'';",
        serde_json::to_string(selector)?,
        serde_json::to_string(text)?
    );
    browser
        .wait(&expression.replace("return ", "return '' !== "), WAIT)
        .await?;
    let value = browser
        .execute(&expression)
        .await?
        .as_str()
        .ok_or("option")?
        .to_owned();
    pick(browser, selector, &value).await
}
async fn open(h: &Harness, browser: &Browser, person: &AccountFixture, query: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser
        .navigate(&format!("{}/orcamentos{query}", h.app_url))
        .await?;
    ready(browser).await
}
async fn tool(browser: &Browser, summary: &str) -> TestResult {
    let script = format!(
        "const s=[...document.querySelectorAll('summary')].find(e=>e.innerText.includes({}));if(s&&!s.parentElement.open){{s.click();}}return !!s;",
        serde_json::to_string(summary)?
    );
    assert_eq!(browser.execute(&script).await?, true, "{summary}");
    Ok(())
}
async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#ob-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    // Nome acessível: rótulo ligado ao campo ou aria-label (marcar linha, percentual).
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.budgets-page input,.budgets-page select,.budgets-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')||!!e.getAttribute('aria-label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Budget page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled budget field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("budgets-{label}-{width}.png")))
        .await?;
    Ok(report)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn budgets_work_in_the_browser() -> TestResult {
    let h = Harness::start("budgets-interface").await?;
    let a = account(&h, "admin", true).await?;
    let e = account(&h, "editor", true).await?;
    let v = account(&h, "view", false).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Orçamentos Navegador").await?;
    for x in [&e, &v] {
        join(&h, &a, x, &company_id).await?;
    }
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra fictícia do navegador", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato fictício do navegador",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento fictício do navegador",
        Some(contract),
    )
    .await?;
    grant(
        &h,
        &a,
        &e,
        &budget_scope,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::EditBudget],
    )
    .await?;
    grant(
        &h,
        &a,
        &v,
        &budget_scope,
        AccessRole::Viewer,
        vec![AccessAction::View],
    )
    .await?;
    brun(
        &h,
        &a,
        BudgetCommand::CreateServiceGroup {
            context: bcontext(&h, &a).await?,
            code: "FUND".into(),
            name: "Fundações fictícias".into(),
        },
    )
    .await?;
    let budget = brun(
        &h,
        &a,
        BudgetCommand::CreateBudget {
            context: bcontext(&h, &a).await?,
            scope_id: budget_scope.clone(),
            nature: "work".into(),
            title: "Reforma fictícia pelo navegador".into(),
            work_id: work.clone(),
            variation_name: "Bloco único".into(),
        },
    )
    .await?
    .subject
    .ok_or("budget")?;
    brun(
        &h,
        &a,
        BudgetCommand::AddManager {
            context: bcontext(&h, &a).await?,
            budget_id: budget.clone(),
            user_email: e.email.clone(),
        },
    )
    .await?;

    let html = h
        .http
        .get(format!("{}/orcamentos", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Orçamentos") && !html.contains("Reforma fictícia pelo navegador"));

    let browser = Browser::start(&h).await?;
    let query = format!("?orcamento={budget}");
    eprintln!("orçamentos: passo 1");
    // 1. Quem só consulta vê a planilha em consulta, sem botão de edição.
    open(&h, &browser, &v, &query).await?;
    let summary = browser.text(".ob-summary").await?;
    assert!(
        summary.contains("R$ 0,00") && summary.contains("Em consulta"),
        "{summary}"
    );
    assert_eq!(
        browser
            .execute("return document.getElementById('ob-edit').hidden;")
            .await?,
        true
    );
    let pending = browser.text("#ob-pending").await?;
    assert!(
        pending.contains("responsável técnico") && pending.contains("grupo"),
        "{pending}"
    );
    let viewer = layout(&browser, &h, "consulta", 360).await?;
    layout(&browser, &h, "consulta", 1280).await?;

    eprintln!("orçamentos: passo 2");
    // 2. O gestor clica em Editar planilha pelo teclado e monta grupo, etapa e serviços.
    open(&h, &browser, &e, &query).await?;
    press(&browser, "#ob-edit").await?;
    let opened = feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='true';",
            WAIT,
        )
        .await?;
    tool(&browser, "Incluir grupo, etapa").await?;
    pick(&browser, "#ob-nd-kind", "group").await?;
    browser.fill("#ob-nd-title", "Fundações").await?;
    pick_text(&browser, "#ob-nd-group", "FUND").await?;
    press(&browser, "#ob-nd-submit").await?;
    feedback(&browser).await?;
    tool(&browser, "Incluir grupo, etapa").await?;
    pick(&browser, "#ob-nd-kind", "stage").await?;
    pick_text(&browser, "#ob-nd-parent", "Fundações").await?;
    browser.fill("#ob-nd-title", "Estacas").await?;
    press(&browser, "#ob-nd-submit").await?;
    feedback(&browser).await?;
    for (code, q, pu) in [("EST-1", "3,333333", "0,335"), ("EST-2", "10", "2,50")] {
        tool(&browser, "Incluir serviço digitado").await?;
        pick_text(&browser, "#ob-it-node", "Estacas").await?;
        browser.fill("#ob-it-code", code).await?;
        browser
            .fill("#ob-it-description", &format!("Serviço fictício {code}"))
            .await?;
        pick(&browser, "#ob-it-unit", "m²").await?;
        browser.fill("#ob-it-quantity", q).await?;
        browser.fill("#ob-it-price", pu).await?;
        press(&browser, "#ob-it-submit").await?;
        feedback(&browser).await?;
    }
    browser
        .wait(
            "return (document.getElementById('ob-total')?.innerText||'')==='R$ 26,11';",
            WAIT,
        )
        .await?;
    let sheet = browser.text("#ob-sheet").await?;
    assert!(
        sheet.contains("1.1.1")
            && sheet.contains("R$ 1,11")
            && sheet.contains("R$ 25,00")
            && sheet.contains("R$ 2,50")
            && sheet.contains("R$ 0,335"),
        "{sheet}"
    );
    // Quantidade ambígua: erro claro e o que foi digitado continua.
    tool(&browser, "Incluir serviço digitado").await?;
    pick_text(&browser, "#ob-it-node", "Estacas").await?;
    browser.fill("#ob-it-code", "EST-3").await?;
    browser
        .fill(
            "#ob-it-description",
            "Serviço fictício com quantidade ambígua",
        )
        .await?;
    pick(&browser, "#ob-it-unit", "m²").await?;
    browser.fill("#ob-it-quantity", "1.234").await?;
    browser.fill("#ob-it-price", "1,00").await?;
    press(&browser, "#ob-it-submit").await?;
    let refused = feedback(&browser).await?;
    assert!(
        refused.contains("Nada foi gravado") && !refused.contains("invalid_input"),
        "{refused}"
    );
    assert_eq!(browser.property("#ob-it-quantity", "value").await?, "1.234");
    assert_eq!(browser.property("#ob-it-code", "value").await?, "EST-3");
    let error = layout(&browser, &h, "erro-mantido", 360).await?;
    layout(&browser, &h, "erro-mantido", 1280).await?;

    eprintln!("orçamentos: passo 3");
    // 3. Cronograma de 90 dias em três períodos de 30 e linearização.
    tool(&browser, "Definir início, prazo").await?;
    type_date(&browser, "#ob-sc-start", "2027-01-01").await?;
    browser.fill("#ob-sc-days", "90").await?;
    press(&browser, "#ob-sc-submit").await?;
    let scheduled = feedback(&browser).await?;
    assert!(scheduled.contains("3 períodos"), "{scheduled}");
    press(&browser, "#ob-linearize").await?;
    feedback(&browser).await?;
    browser.wait("return (document.getElementById('ob-schedule')?.innerText||'').includes('Fecha 100%');", WAIT).await?;
    let cells: Value = browser
        .execute("return [...document.querySelectorAll('#ob-schedule .ob-cell')].map(e=>e.value);")
        .await?;
    assert_eq!(cells, json!(["33,34", "33,33", "33,33"]));
    let schedule = browser.text("#ob-schedule").await?;
    let editing = layout(&browser, &h, "edicao-cronograma", 360).await?;
    layout(&browser, &h, "edicao-cronograma", 1280).await?;

    eprintln!("orçamentos: passo 4");
    // 4. Concluir a edição devolve a planilha à consulta.
    press(&browser, "#ob-release").await?;
    let released = feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='false';",
            WAIT,
        )
        .await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("budgets-interface.json"),
        &json!({"viewer":viewer,"error":error,"editing":editing,
            "messages":{"opened":opened,"refused":refused,"scheduled":scheduled,"released":released},
            "summary":summary,"pending":pending,"sheet":sheet,"schedule":schedule,"logs":logs}),
    )?;
    Ok(())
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
