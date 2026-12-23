//! Issue 14 no navegador: exigência por atividade, atuação do orçamentista, ART de
//! orçamento que não atende a execução, número fictício recusado com os campos mantidos,
//! fundamento do SICOP indisponível como dispensa e exceção decidida por outra pessoa.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::{PartiesQuery, TechnicalQuery};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::parties::{PartiesContext, PartyCommand, ProfessionalInput};
use canteiro_contracts::{access::*, organizations::*};
use canteiro_domain::parties::{Capability, Council};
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
    let email = format!("technical-{label}-{}@example.invalid", nonce.to_lowercase());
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
    browser.wait("return document.querySelector('[data-technical-ready]')?.dataset.technicalReady==='true'&&document.querySelector('[data-technical-busy]')?.dataset.technicalBusy==='false';",WAIT).await
}

/// Entra como a pessoa indicada e abre a referência.
async fn enter(h: &Harness, browser: &Browser, person: &AccountFixture, scope: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser
        .navigate(&format!("{}/obrigacoes-tecnicas", h.app_url))
        .await?;
    ready(browser).await?;
    pick(browser, "#tc-scope", scope).await?;
    press(browser, "#tc-open").await?;
    browser
        .wait(
            "return !!document.getElementById('tc-opened')?.innerText.includes('Obra Fictícia');",
            WAIT,
        )
        .await
}

async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser.text("#tc-feedback").await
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

/// Campo de data: o valor ISO entra pelo setter nativo e dispara o evento de digitação.
async fn date(browser: &Browser, selector: &str, iso: &str) -> TestResult {
    browser
        .execute(&format!(
            "const e=document.querySelector({});Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(e,{});e.dispatchEvent(new Event('input',{{bubbles:true}}));",
            serde_json::to_string(selector)?,
            serde_json::to_string(iso)?
        ))
        .await?;
    assert_eq!(browser.property(selector, "value").await?, iso);
    Ok(())
}

async fn options(browser: &Browser, selector: &str) -> TestResult<Vec<String>> {
    let v = browser
        .execute(&format!(
            "return [...document.querySelector({}).options].map(o=>o.value);",
            serde_json::to_string(selector)?
        ))
        .await?;
    Ok(v.as_array()
        .ok_or("options")?
        .iter()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect())
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#tc-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.technical-page input,.technical-page select,.technical-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Technical page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled technical field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("technical-{label}-{width}.png")))
        .await?;
    Ok(report)
}

async fn work(h: &Harness, owner: &AccountFixture) -> TestResult<String> {
    let r = h.auth.access_context(&owner.session).await?;
    let created = h
        .auth
        .access_execute(
            &owner.session,
            AccessCommand::CreateScope {
                context: scope(&r.state),
                kind: ScopeKind::Work,
                name: "Obra Fictícia Técnica Navegador".into(),
                parent_id: None,
            },
        )
        .await?;
    Ok(created
        .state
        .scopes
        .into_iter()
        .find(|s| s.name == "Obra Fictícia Técnica Navegador")
        .ok_or("fixture scope missing")?
        .id)
}

async fn parties_context(h: &Harness, owner: &AccountFixture) -> TestResult<PartiesContext> {
    let s = h.auth.organizations_context(&owner.session).await?.state;
    Ok(PartiesContext {
        organization_id: s.active.ok_or("company")?.organization.id,
        context_version: s.context_version,
    })
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn technical_obligations_work_in_the_browser() -> TestResult {
    let h = Harness::start("technical-interface").await?;
    let a = account(&h, "admin", true).await?;
    let g = account(&h, "manager", true).await?;
    let r = account(&h, "approver", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Técnica Navegador").await?;
    for p in [&g, &r] {
        join(&h, &a, p, &company_id).await?;
    }
    let scope_id = work(&h, &a).await?;
    fixture_grant(
        &h,
        &a,
        &g,
        &scope_id,
        AccessRole::Manager,
        vec![AccessAction::View, AccessAction::ManageTechnical],
    )
    .await?;
    fixture_grant(
        &h,
        &a,
        &r,
        &scope_id,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveTechnicalException],
    )
    .await?;
    let member = h
        .auth
        .organizations_context(&a.session)
        .await?
        .state
        .active
        .ok_or("company")?
        .members
        .into_iter()
        .find(|m| m.email == g.email)
        .ok_or("member")?
        .id;
    h.auth
        .parties_execute(
            &a.session,
            PartyCommand::SetCapability {
                context: parties_context(&h, &a).await?,
                user_id: member,
                capability: Capability::PartiesView,
                granted: true,
                reason: "Escolhe profissionais das obrigações técnicas".into(),
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?;
    h.auth
        .parties_execute(
            &a.session,
            PartyCommand::CreateProfessional {
                context: parties_context(&h, &a).await?,
                professional: ProfessionalInput {
                    name: "Engenheira Fictícia Navegador".into(),
                    council: Some(Council::Crea),
                    registration: "SC765432".into(),
                    registration_uf: "SC".into(),
                    profession: "Engenharia civil".into(),
                    ..ProfessionalInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?;
    let professional = h
        .auth
        .technical_context(
            &g.session,
            &TechnicalQuery {
                scope: Some(scope_id.clone()),
                ..TechnicalQuery::default()
            },
        )
        .await?
        .state
        .detail
        .ok_or("detail")?
        .professionals
        .into_iter()
        .find(|p| p.label.contains("Engenheira Fictícia Navegador"))
        .ok_or("professional option")?
        .value;

    // A página pública não revela dados antes da sessão.
    let html = h
        .http
        .get(format!("{}/obrigacoes-tecnicas", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Obrigações técnicas") && !html.contains(&a.email));

    let browser = Browser::start(&h).await?;
    enter(&h, &browser, &g, &scope_id).await?;
    let empty = layout(&browser, &h, "empty", 360).await?;

    // 1. Exigência: ART ou RRT da execução, conferida no início da execução.
    press(&browser, "#tc-tab-obligations").await?;
    pick(&browser, "#tc-obl-requirement", "art_or_rrt").await?;
    pick(&browser, "#tc-obl-activity", "execution").await?;
    pick(&browser, "#tc-obl-gate", "execution_start").await?;
    pick(&browser, "#tc-obl-origin", "internal_policy").await?;
    browser
        .fill("#tc-obl-location", "Política técnica fictícia, item 3.1")
        .await?;
    press(&browser, "#tc-obl-save").await?;
    let defined = feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('tc-obligations')?.innerText.includes('ART ou RRT de execução');",
            WAIT,
        )
        .await?;

    // 2. Atuação do orçamentista; o relatório separa responsável e quem digitou (ORC24).
    press(&browser, "#tc-tab-designations").await?;
    pick(&browser, "#tc-des-professional", &professional).await?;
    pick(&browser, "#tc-des-activity", "budget").await?;
    date(&browser, "#tc-des-starts", "2026-01-05").await?;
    press(&browser, "#tc-des-save").await?;
    let designated = feedback(&browser).await?;
    browser.wait("return document.getElementById('tc-report')?.innerText.includes('Engenheira Fictícia Navegador');", WAIT).await?;
    let report = browser.text("#tc-report").await?;
    assert!(
        report.contains("SC765432") && report.contains(&g.email),
        "{report}"
    );

    // 3. Número de teste recusado com os campos mantidos; depois, ART do orçamento.
    press(&browser, "#tc-tab-records").await?;
    pick(&browser, "#tc-rec-kind", "art").await?;
    browser.fill("#tc-rec-number", "0000000").await?;
    pick(&browser, "#tc-rec-professional", &professional).await?;
    pick(&browser, "#tc-rec-uf", "SC").await?;
    date(&browser, "#tc-rec-registered", "2026-01-05").await?;
    date(&browser, "#tc-rec-from", "2026-01-05").await?;
    browser.click("#tc-rec-activity-budget").await?;
    press(&browser, "#tc-rec-save").await?;
    let fictitious = feedback(&browser).await?;
    assert!(fictitious.to_lowercase().contains("número"), "{fictitious}");
    assert_eq!(
        browser.property("#tc-rec-number", "value").await?,
        "0000000"
    );
    browser.fill("#tc-rec-number", "SC2026/0012345-6").await?;
    press(&browser, "#tc-rec-save").await?;
    let recorded = feedback(&browser).await?;
    assert!(
        recorded.contains("não é consulta ao conselho"),
        "{recorded}"
    );
    browser
        .wait(
            "return document.getElementById('tc-records')?.innerText.includes('SC2026/0012345-6');",
            WAIT,
        )
        .await?;

    // 4. Critério 1: a ART do orçamento não atende a execução.
    press(&browser, "#tc-tab-pending").await?;
    pick(&browser, "#tc-eval-gate", "execution_start").await?;
    press(&browser, "#tc-evaluate").await?;
    browser
        .wait(
            "return document.getElementById('tc-pending')?.innerText.includes('não substitui');",
            WAIT,
        )
        .await?;
    let pending = browser.text("#tc-pending").await?;
    assert!(pending.contains("Gerir obrigações técnicas"), "{pending}");
    let summary = browser.text("#tc-gate-summary").await?;
    assert!(summary.contains("bloqueado"), "{summary}");
    let blocked = layout(&browser, &h, "pending-blocked", 360).await?;
    layout(&browser, &h, "pending-blocked", 1280).await?;

    // 5. Critério 3: fundamento em norma só oferece normas; o SICOP não aparece.
    press(&browser, "#tc-tab-obligations").await?;
    let legal = options(&browser, "#tc-exc-source").await?;
    assert!(legal.iter().all(|v| !v.starts_with("SIC-")), "{legal:?}");
    let obligation = options(&browser, "#tc-exc-obligation")
        .await?
        .into_iter()
        .find(|v| !v.is_empty())
        .ok_or("obligation option")?;
    pick(&browser, "#tc-exc-obligation", &obligation).await?;
    pick(&browser, "#tc-exc-kind", "private_exception").await?;
    browser
        .fill("#tc-exc-justification", "Não se aplica.")
        .await?;
    press(&browser, "#tc-exc-save").await?;
    let short = feedback(&browser).await?;
    assert!(short.contains("40"), "{short}");
    browser.fill("#tc-exc-justification", "A execução desta etapa fictícia é feita por equipe própria do contratante, conforme política técnica interna.").await?;
    press(&browser, "#tc-exc-save").await?;
    let requested = feedback(&browser).await?;
    browser.wait("return document.getElementById('tc-exceptions')?.innerText.includes('Pedida')||document.getElementById('tc-exceptions')?.innerText.includes('Aguardando');", WAIT).await?;
    assert!(
        browser
            .execute(
                "return !document.querySelector(\"#tc-exceptions button[aria-label^='Decidir']\");"
            )
            .await?
            == true
    );

    // 6. Outra pessoa decide; a pendência passa a dispensada com fundamento.
    enter(&h, &browser, &r, &scope_id).await?;
    assert!(browser.execute("return !document.querySelector('#tc-obl-save')&&!document.querySelector('#tc-rec-save')||[...document.querySelectorAll('#tc-obl-save,#tc-rec-save')].every(e=>!e.getClientRects().length);").await? == true);
    press(&browser, "#tc-tab-obligations").await?;
    press(&browser, "#tc-exceptions button[aria-label^='Decidir']").await?;
    browser
        .wait("return document.activeElement?.id==='tc-act-title';", WAIT)
        .await?;
    press(&browser, "#tc-act-confirm").await?;
    let decided = feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('tc-exceptions')?.innerText.includes('Aprovada');",
            WAIT,
        )
        .await?;
    let approved = layout(&browser, &h, "exception-approved", 1280).await?;
    layout(&browser, &h, "exception-approved", 360).await?;
    press(&browser, "#tc-tab-pending").await?;
    pick(&browser, "#tc-eval-gate", "execution_start").await?;
    press(&browser, "#tc-evaluate").await?;
    let after = browser.text("#tc-pending").await?;
    assert!(after.contains("exceção aprovada"), "{after}");
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("technical-interface.json"),
        &json!({"empty":empty,"blocked":blocked,"approved":approved,
            "messages":{"defined":defined,"designated":designated,"fictitious":fictitious,"recorded":recorded,
                "summary":summary,"short":short,"requested":requested,"decided":decided},
            "pending":pending,"after":after,"logs":logs}),
    )?;
    Ok(())
}
