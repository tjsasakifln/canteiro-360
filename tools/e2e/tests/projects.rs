//! Issue 13 no navegador: projeto criado pelo administrador, rascunho do escopo com
//! bloqueio explicado, aprovação por outra pessoa, execução, aceite com critérios e
//! devolução que exige motivo, cada pessoa vendo só os botões dos seus atos.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::ProjectQuery;
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::{access::*, organizations::*};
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
    let email = format!("projects-{label}-{}@example.invalid", nonce.to_lowercase());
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

fn scope(state: &AccessState) -> OrganizationScope {
    let org = state
        .organization
        .as_ref()
        .expect("selected fixture company");
    OrganizationScope {
        organization_id: org.id.clone(),
        organization_version: org.version,
        context_version: state.context_version,
    }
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
async fn fixture_grant(
    h: &Harness,
    owner: &AccountFixture,
    person: &AccountFixture,
    scope_id: &str,
    role: AccessRole,
    actions: Vec<AccessAction>,
) -> TestResult {
    let r = h.auth.access_context(&owner.session).await?;
    h.auth
        .access_execute(
            &owner.session,
            AccessCommand::Grant {
                context: scope(&r.state),
                scope_id: scope_id.into(),
                user_email: person.email.clone(),
                role,
                actions,
                max_amount: "1000.00".parse()?,
                valid_from: "2020-01-01T00:00:00Z".into(),
                valid_until: Some("2090-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await?;
    Ok(())
}
async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-projects-ready]')?.dataset.projectsReady==='true'&&document.querySelector('[data-projects-busy]')?.dataset.projectsBusy==='false';",WAIT).await
}

/// Entra como a pessoa indicada e abre o projeto pela lista.
async fn enter(h: &Harness, browser: &Browser, person: &AccountFixture, open: bool) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}/projetos", h.app_url)).await?;
    ready(browser).await?;
    if open {
        press(browser, "#pj-list .pj-open").await?;
        browser
            .wait(
                "return document.activeElement?.id==='pj-detail-title';",
                WAIT,
            )
            .await?;
    }
    Ok(())
}

async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser.text("#pj-feedback").await
}

/// Campo de linha do escopo: preenche e sai do campo, como a pessoa faria.
async fn row(browser: &Browser, selector: &str, text: &str) -> TestResult {
    browser.fill(selector, text).await?;
    browser.click("#pj-scope-editor-title").await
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

fn visible(selector: &str) -> String {
    format!(
        "return [...document.querySelectorAll({})].some(e=>e.getClientRects().length>0);",
        serde_json::to_string(selector).unwrap_or_default()
    )
}

async fn shown(browser: &Browser, selector: &str) -> TestResult<bool> {
    Ok(browser.execute(&visible(selector)).await? == true)
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#pj-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.projects-page input,.projects-page select,.projects-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Projects overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled project field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("projects-{label}-{width}.png")))
        .await?;
    Ok(report)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn project_scope_approval_and_acceptance_work_in_the_browser() -> TestResult {
    let h = Harness::start("projects-interface").await?;
    let a = account(&h, "admin", true).await?;
    let g = account(&h, "manager", true).await?;
    let r = account(&h, "approver", true).await?;
    let t = account(&h, "checker", true).await?;
    let company_id = company(&h, &a, "Projetista Fictícia Navegador").await?;
    for p in [&g, &r, &t] {
        join(&h, &a, p, &company_id).await?;
    }

    // A página pública não revela dados antes da sessão.
    let html = h
        .http
        .get(format!("{}/projetos", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Projetos") && !html.contains(&a.email));

    // 1. O administrador cadastra pela tela; criar não dá direito técnico.
    let browser = Browser::start(&h).await?;
    enter(&h, &browser, &a, false).await?;
    let empty = layout(&browser, &h, "empty", 360).await?;
    press(&browser, "#pj-tab-new").await?;
    browser
        .wait("return document.activeElement?.id==='pj-name';", WAIT)
        .await?;
    browser
        .fill("#pj-name", "Projeto Fictício Sede Norte")
        .await?;
    browser.fill("#pj-code", "prj-010").await?;
    press(&browser, "#pj-save").await?;
    let refused = feedback(&browser).await?;
    assert!(refused.contains("disciplina"), "{refused}");
    assert_eq!(
        browser.property("#pj-name", "value").await?,
        "Projeto Fictício Sede Norte"
    );
    pick(&browser, "#pj-discipline", "architecture").await?;
    browser
        .fill(
            "#pj-objective",
            "Projeto legal e executivo da sede fictícia",
        )
        .await?;
    press(&browser, "#pj-save").await?;
    browser
        .wait(
            "return document.getElementById('pj-detail-title')?.innerText.includes('PRJ-010');",
            WAIT,
        )
        .await?;
    let created = feedback(&browser).await?;
    assert!(created.contains("direito técnico"), "{created}");
    assert!(!shown(&browser, "#pj-edit-scope").await?);
    assert!(!shown(&browser, "#pj-approve").await?);
    layout(&browser, &h, "created", 1280).await?;
    let project = h
        .auth
        .projects_context(&a.session, &ProjectQuery::default())
        .await?
        .state
        .projects[0]
        .id
        .clone();

    // Atos concedidos no projeto, separados por pessoa.
    fixture_grant(
        &h,
        &a,
        &g,
        &project,
        AccessRole::Manager,
        vec![AccessAction::View, AccessAction::ManageProject],
    )
    .await?;
    fixture_grant(
        &h,
        &a,
        &r,
        &project,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveChange],
    )
    .await?;
    fixture_grant(
        &h,
        &a,
        &t,
        &project,
        AccessRole::TechnicalResponsible,
        vec![
            AccessAction::View,
            AccessAction::RecordExecution,
            AccessAction::TechnicalAccept,
        ],
    )
    .await?;

    // 2. O gestor grava um rascunho incompleto: grava, e o bloqueio diz o que falta.
    enter(&h, &browser, &g, true).await?;
    assert!(!shown(&browser, "#pj-approve").await?);
    press(&browser, "#pj-edit-scope").await?;
    browser
        .wait("return document.activeElement?.id==='pj-scope-text';", WAIT)
        .await?;
    browser
        .fill(
            "#pj-scope-text",
            "Projeto de arquitetura da sede fictícia, com aprovação municipal",
        )
        .await?;
    press(&browser, "#pj-add-deliverable").await?;
    press(&browser, "#pj-add-deliverable").await?;
    row(&browser, "#pj-d-title-0", "Planta baixa fictícia").await?;
    row(&browser, "#pj-d-title-1", "Memorial descritivo fictício").await?;
    // Navegação pelo teclado entre os campos da linha mantém o foco.
    browser.tab_to("#pj-d-title-0").await?;
    browser.key("\u{e004}").await?;
    browser
        .wait(
            "return document.activeElement?.id==='pj-d-discipline-0';",
            WAIT,
        )
        .await?;
    pick(
        &browser,
        "#pj-d-responsible-0",
        &format!("membro:{}", member_id(&h, &a, &g.email).await?),
    )
    .await?;
    row(
        &browser,
        "#pj-d-criteria-0",
        "Planta conferida com o programa\nCotas legíveis",
    )
    .await?;
    let check = browser.text("#pj-scope-check").await?;
    assert!(check.contains("1 de 2"), "{check}");
    press(&browser, "#pj-save-scope").await?;
    let saved = feedback(&browser).await?;
    assert!(saved.contains("1 de 2"), "{saved}");
    let blockers = browser.text("#pj-blockers").await?;
    assert!(blockers.contains("E-02"), "{blockers}");
    let blocked = layout(&browser, &h, "draft-blocked", 360).await?;
    layout(&browser, &h, "draft-blocked", 1280).await?;

    // 3. O aprovador vê o bloqueio e é recusado; depois do ajuste, aprova.
    enter(&h, &browser, &r, true).await?;
    assert!(!shown(&browser, "#pj-edit-scope").await?);
    press(&browser, "#pj-approve").await?;
    let denied = feedback(&browser).await?;
    assert!(denied.contains("E-02"), "{denied}");
    enter(&h, &browser, &g, true).await?;
    press(&browser, "#pj-edit-scope").await?;
    pick(
        &browser,
        "#pj-d-responsible-1",
        &format!("membro:{}", member_id(&h, &a, &t.email).await?),
    )
    .await?;
    row(&browser, "#pj-d-criteria-1", "Memorial revisado").await?;
    press(&browser, "#pj-save-scope").await?;
    browser
        .wait(
            "return document.getElementById('pj-blockers')?.innerText.includes('atende');",
            WAIT,
        )
        .await?;
    enter(&h, &browser, &r, true).await?;
    press(&browser, "#pj-approve").await?;
    let approved = feedback(&browser).await?;
    assert!(approved.contains("Revisão 1"), "{approved}");
    let current = browser.text("#pj-current-title").await?;
    assert!(current.contains("Escopo vigente"), "{current}");
    layout(&browser, &h, "approved", 1280).await?;

    // 4. O gestor inicia a execução e registra a E-01; o técnico registra a E-02.
    enter(&h, &browser, &g, true).await?;
    press(&browser, "#pj-start-execution").await?;
    let started = feedback(&browser).await?;
    assert!(started.contains("Execução iniciada"), "{started}");
    press(&browser, "li[data-code='E-01'] .pj-deliver").await?;
    assert!(!shown(&browser, "li[data-code='E-01'] .pj-accept").await?);
    enter(&h, &browser, &t, true).await?;
    press(&browser, "li[data-code='E-02'] .pj-deliver").await?;
    let delivered = feedback(&browser).await?;
    assert!(delivered.contains("E-02"), "{delivered}");
    // 5. Técnico responsável pela E-02 não vê a decisão da própria entrega, e o motivo
    // aparece no lugar (o servidor também recusa, conferido nos testes da aplicação).
    assert!(!shown(&browser, "li[data-code='E-02'] .pj-accept").await?);
    let own = browser.text("li[data-code='E-02'] .pj-own").await?;
    assert!(own.contains("outra pessoa"), "{own}");
    // Aceite da E-01 sem conferir todos os critérios: explicado, nada gravado.
    browser.click("li[data-code='E-01'] .pj-check").await?;
    press(&browser, "li[data-code='E-01'] .pj-accept").await?;
    let partial = feedback(&browser).await?;
    assert!(partial.contains("critério"), "{partial}");
    let partial_shot = layout(&browser, &h, "acceptance", 360).await?;
    layout(&browser, &h, "acceptance", 1280).await?;
    // Devolução sem motivo: recusada; com motivo, gravada.
    press(&browser, "li[data-code='E-01'] .pj-return").await?;
    let reason = feedback(&browser).await?;
    assert!(
        reason.contains("motivo") || reason.contains("observação"),
        "{reason}"
    );
    let boxes = browser
        .execute(
            "return [...document.querySelectorAll(\"li[data-code='E-01'] .pj-check\")].length;",
        )
        .await?;
    for i in 0..boxes.as_u64().ok_or("boxes")? {
        let checked = browser
            .execute(&format!(
                "return document.querySelectorAll(\"li[data-code='E-01'] .pj-check\")[{i}].checked;"
            ))
            .await?;
        if checked != true {
            browser.execute(&format!("document.querySelectorAll(\"li[data-code='E-01'] .pj-check\")[{i}].scrollIntoView();")).await?;
            browser
                .click(&format!(
                    "li[data-code='E-01'] label:nth-of-type({}) .pj-check",
                    i + 1
                ))
                .await?;
        }
    }
    press(&browser, "li[data-code='E-01'] .pj-accept").await?;
    let accepted = feedback(&browser).await?;
    assert!(accepted.contains("não gera medição"), "{accepted}");
    browser
        .wait("return document.querySelector(\"li[data-code='E-01']\")?.innerText.includes('Aceita');", WAIT)
        .await?;
    let done = layout(&browser, &h, "accepted", 1280).await?;
    layout(&browser, &h, "accepted", 360).await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("projects-interface.json"),
        &json!({"empty":empty,"blocked":blocked,"partial":partial_shot,"done":done,
            "messages":{"refused":refused,"created":created,"saved":saved,"denied":denied,"approved":approved,
                "started":started,"own":own,"partial":partial,"reason":reason,"accepted":accepted},"logs":logs}),
    )?;
    Ok(())
}

/// Identificador de membro da pessoa, como aparece na escolha do responsável.
async fn member_id(h: &Harness, owner: &AccountFixture, email: &str) -> TestResult<String> {
    let state = h
        .auth
        .projects_context(&owner.session, &ProjectQuery::default())
        .await?
        .state;
    Ok(state
        .responsibles
        .iter()
        .find(|o| o.label.contains(email))
        .map(|o| o.value.trim_start_matches("membro:").to_owned())
        .ok_or("responsible option missing")?)
}
