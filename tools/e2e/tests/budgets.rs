//! Issue 18 no navegador: planilha em consulta por padrão para quem só consulta; gestor
//! reserva a edição, monta grupo, etapa e serviços pelo teclado, vê o total exato e as
//! pendências, recebe erro claro sem perder o que digitou, define o cronograma de 90 dias
//! e lineariza em 33,34%/33,33%/33,33%, e conclui a edição.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::{BudgetQuery, PartiesQuery};
use canteiro_contracts::access::{AccessAction, AccessCommand, AccessRole, ScopeKind};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::budgets::*;
use canteiro_contracts::organizations::*;
use canteiro_contracts::parties::{PartiesContext, PartyCommand, ProfessionalInput};
use canteiro_domain::parties::Council;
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

/// Os testes deste arquivo rodam em paralelo e a fila de mensagens empresta cada mensagem
/// lida por 60 segundos: um teste que lesse a fila enquanto outro cadastra prenderia a
/// mensagem do outro. O cadastro e a leitura da própria mensagem ficam um de cada vez.
static MAIL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn account(h: &Harness, label: &str, mfa: bool) -> TestResult<AccountFixture> {
    let mail = MAIL.lock().await;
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
    // Cada teste só consome as próprias mensagens; se uma mensagem estiver emprestada a
    // outra leitura, espera o empréstimo vencer.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    while code.is_none() && std::time::Instant::now() < deadline {
        for message in h.auth.pending_mail(25).await? {
            if message.email != email {
                continue;
            }
            if message.kind == "verify_email" {
                code = Some(message.token.clone());
            }
            h.auth.mark_mail_delivered(&message.id).await?;
        }
        if code.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }
    drop(mail);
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
    grant_up_to(h, a, to, scope_id, role, actions, "0").await
}
async fn grant_up_to(
    h: &Harness,
    a: &AccountFixture,
    to: &AccountFixture,
    scope_id: &str,
    role: AccessRole,
    actions: Vec<AccessAction>,
    max_amount: &str,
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
                max_amount: max_amount.parse()?,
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

/// Marca o serviço pelo rótulo acessível da caixa de seleção, se ainda não estiver marcado.
async fn mark(browser: &Browser, code: &str) -> TestResult {
    let script = format!(
        "const c=document.querySelector('input[aria-label^=\"Marcar {code} \"]');if(c&&!c.checked){{c.click();}}return !!c&&c.checked;"
    );
    assert_eq!(browser.execute(&script).await?, true, "{code}");
    Ok(())
}
async fn total_is(browser: &Browser, total: &str) -> TestResult {
    browser
        .wait(
            &format!(
                "return (document.getElementById('ob-total')?.innerText||'')==={};",
                serde_json::to_string(total)?
            ),
            WAIT,
        )
        .await
}
async fn confirm_open(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('ob-confirm').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#ob-confirm").await
}
async fn has_code(browser: &Browser, code: &str) -> TestResult<bool> {
    Ok(browser
        .execute(&format!(
            "return !!document.querySelector('#ob-sheet tr[data-code=\"{code}\"]');"
        ))
        .await?
        == true)
}
async fn add_typed(browser: &Browser, code: &str, q: &str, pu: &str) -> TestResult {
    tool(browser, "Incluir serviço digitado").await?;
    pick_text(browser, "#ob-it-node", "Estacas").await?;
    browser.fill("#ob-it-code", code).await?;
    browser
        .fill("#ob-it-description", &format!("Serviço fictício {code}"))
        .await?;
    pick(browser, "#ob-it-unit", "m²").await?;
    browser.fill("#ob-it-quantity", q).await?;
    browser.fill("#ob-it-price", pu).await?;
    Ok(())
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
        Some(contract.clone()),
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

    eprintln!("orçamentos: passo 2b");
    // 2b. Revisão 018, B1: excluir serviço sem cópia mostra a prévia; cancelar não grava;
    // confirmar exclui e o total cai.
    add_typed(&browser, "EST-4", "1", "1,00").await?;
    press(&browser, "#ob-it-submit").await?;
    feedback(&browser).await?;
    total_is(&browser, "R$ 27,11").await?;
    mark(&browser, "EST-4").await?;
    press(&browser, "#ob-delete").await?;
    let preview = confirm_open(&browser).await?;
    assert!(
        preview.contains("Excluir 1 serviço(s) reduz o total da revisão em R$ 1,00")
            && preview.contains("Nada foi gravado")
            && browser.text("#ob-confirm-yes").await? == "Excluir",
        "{preview}"
    );
    let delete_preview = layout(&browser, &h, "exclusao-previa", 360).await?;
    layout(&browser, &h, "exclusao-previa", 1280).await?;
    browser
        .execute("[...document.querySelectorAll('#ob-confirm button')].find(b=>b.innerText==='Cancelar').click();return true;")
        .await?;
    browser
        .wait("return document.getElementById('ob-confirm').hidden;", WAIT)
        .await?;
    ready(&browser).await?;
    total_is(&browser, "R$ 27,11").await?;
    assert!(has_code(&browser, "EST-4").await?, "cancelar não exclui");
    mark(&browser, "EST-4").await?;
    press(&browser, "#ob-delete").await?;
    confirm_open(&browser).await?;
    press(&browser, "#ob-confirm-yes").await?;
    let deleted = feedback(&browser).await?;
    total_is(&browser, "R$ 26,11").await?;
    assert!(!has_code(&browser, "EST-4").await?, "{deleted}");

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

    eprintln!("orçamentos: passo 3b");
    // 3b. Revisão 018, B1: com cópia em outro orçamento, a prévia conta a cópia, e confirmar
    // exclui mantendo a cópia com seus valores.
    let a_state = h
        .auth
        .budgets_context(
            &e.session,
            &BudgetQuery {
                budget: Some(budget.clone()),
                ..BudgetQuery::default()
            },
        )
        .await?
        .state;
    let a_revision = a_state
        .budget
        .as_ref()
        .and_then(|b| b.revision.as_ref())
        .ok_or("revision")?
        .clone();
    let est2 = a_revision
        .rows
        .iter()
        .find(|r| r.code == "EST-2")
        .ok_or("EST-2")?
        .id
        .clone();
    let scope_b = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento fictício B do navegador",
        Some(contract.clone()),
    )
    .await?;
    grant(
        &h,
        &a,
        &e,
        &scope_b,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::EditBudget],
    )
    .await?;
    let budget_b = brun(
        &h,
        &a,
        BudgetCommand::CreateBudget {
            context: bcontext(&h, &a).await?,
            scope_id: scope_b.clone(),
            nature: "work".into(),
            title: "Ampliação fictícia com cópia".into(),
            work_id: work.clone(),
            variation_name: "Bloco único".into(),
        },
    )
    .await?
    .subject
    .ok_or("budget b")?;
    brun(
        &h,
        &a,
        BudgetCommand::AddManager {
            context: bcontext(&h, &a).await?,
            budget_id: budget_b.clone(),
            user_email: e.email.clone(),
        },
    )
    .await?;
    let b_query = BudgetQuery {
        budget: Some(budget_b.clone()),
        ..BudgetQuery::default()
    };
    let b_rev = |s: BudgetsState| s.budget.and_then(|b| b.revision).ok_or("revision b");
    let opened_b = h
        .auth
        .budgets_execute(
            &e.session,
            BudgetCommand::OpenEdit {
                context: bcontext(&h, &e).await?,
                revision_id: b_rev(h.auth.budgets_context(&e.session, &b_query).await?.state)?.id,
            },
            Some(uuid::Uuid::new_v4()),
            &b_query,
        )
        .await?;
    let rb = b_rev(opened_b.state)?;
    let lease_b = rb
        .allocation
        .as_ref()
        .and_then(|x| x.lease_id.clone())
        .ok_or("lease b")?;
    let group_id = h
        .auth
        .budgets_context(&a.session, &BudgetQuery::default())
        .await?
        .state
        .service_groups
        .first()
        .ok_or("service group")?
        .id
        .clone();
    let sheet_b =
        |context: BudgetsContext, rev: &RevisionDetail, change: SheetChange| BudgetCommand::Sheet {
            context,
            revision_id: rev.id.clone(),
            lease_id: lease_b.clone(),
            expected_version: rev.version,
            change,
        };
    let mut rb = rb;
    for (kind, title) in [("group", "Fundações B"), ("stage", "Estacas B")] {
        let parent = rb
            .rows
            .iter()
            .find(|r| r.title == "Fundações B")
            .map(|r| r.id.clone());
        let command = sheet_b(
            bcontext(&h, &e).await?,
            &rb,
            SheetChange::AddNode {
                kind: kind.into(),
                parent_id: if kind == "group" { None } else { parent },
                title: title.into(),
                service_group_id: (kind == "group").then(|| group_id.clone()),
            },
        );
        rb = b_rev(
            h.auth
                .budgets_execute(&e.session, command, Some(uuid::Uuid::new_v4()), &b_query)
                .await?
                .state,
        )?;
    }
    let stage_b = rb
        .rows
        .iter()
        .find(|r| r.title == "Estacas B")
        .ok_or("stage b")?
        .id
        .clone();
    let command = sheet_b(
        bcontext(&h, &e).await?,
        &rb,
        SheetChange::Paste {
            node_id: stage_b,
            mode: PasteMode::Copy,
            source_revision_id: a_revision.id.clone(),
            item_ids: vec![est2],
        },
    );
    h.auth
        .budgets_execute(&e.session, command, Some(uuid::Uuid::new_v4()), &b_query)
        .await?;
    open(&h, &browser, &e, &query).await?;
    mark(&browser, "EST-2").await?;
    press(&browser, "#ob-delete").await?;
    let copies = confirm_open(&browser).await?;
    assert!(
        copies.contains("reduz o total da revisão em R$ 25,00")
            && copies.contains("1 cópia(s) em outros orçamentos")
            && browser.text("#ob-confirm-yes").await? == "Excluir mantendo as cópias",
        "{copies}"
    );
    let copy_preview = layout(&browser, &h, "exclusao-com-copia", 360).await?;
    layout(&browser, &h, "exclusao-com-copia", 1280).await?;
    press(&browser, "#ob-confirm-yes").await?;
    let deleted_with_copy = feedback(&browser).await?;
    total_is(&browser, "R$ 1,11").await?;
    let kept = b_rev(h.auth.budgets_context(&e.session, &b_query).await?.state)?;
    assert!(
        kept.rows
            .iter()
            .any(|r| r.code == "EST-2" && r.total_text == "R$ 25,00"),
        "a cópia fica com seus valores"
    );

    eprintln!("orçamentos: passo 3c");
    // 3c. Revisão 018, critério 3: a reserva vence com o rascunho preenchido; o envio é
    // recusado, o rascunho continua, e depois de reabrir a edição ele é gravado.
    open(&h, &browser, &e, &query).await?;
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='true';",
            WAIT,
        )
        .await?;
    add_typed(&browser, "EST-5", "4", "1,50").await?;
    let lease = h
        .auth
        .budgets_context(
            &e.session,
            &BudgetQuery {
                budget: Some(budget.clone()),
                ..BudgetQuery::default()
            },
        )
        .await?
        .state
        .budget
        .and_then(|b| b.revision)
        .and_then(|r| r.allocation.and_then(|x| x.lease_id))
        .ok_or("lease")?;
    let me = h
        .auth
        .organizations_context(&e.session)
        .await?
        .state
        .current_user_id;
    let store = canteiro_persistence::auth::AuthStore::new(h.database.clone());
    let mut tx = store.begin().await.map_err(|_| "begin")?;
    tx.org_set_actor(me.parse()?).await.map_err(|_| "actor")?;
    tx.org_set_tenant(company_id.parse()?)
        .await
        .map_err(|_| "tenant")?;
    // A própria pessoa encurta a sua reserva para 30 segundos (o banco permite encurtar,
    // nunca prorrogar além de 300 s); a espera simula a aba esquecida aberta.
    assert!(
        tx.allocation_renew(
            company_id.parse()?,
            "budget_revision",
            a_revision.id.parse()?,
            lease.parse()?,
            30
        )
        .await
        .map_err(|_| "renew")?
    );
    tx.commit().await.map_err(|_| "commit")?;
    tokio::time::sleep(Duration::from_secs(32)).await;
    press(&browser, "#ob-it-submit").await?;
    let lost = feedback(&browser).await?;
    assert!(
        lost.contains("reserva de edição venceu") && lost.contains("rascunho continua"),
        "{lost}"
    );
    ready(&browser).await?;
    // A planilha volta à consulta (o formulário sai da tela) e nada foi gravado; os
    // valores digitados ficam guardados na página e voltam ao reabrir a edição.
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='false';",
            WAIT,
        )
        .await?;
    assert!(!has_code(&browser, "EST-5").await?);
    let expired = layout(&browser, &h, "reserva-vencida", 360).await?;
    layout(&browser, &h, "reserva-vencida", 1280).await?;
    press(&browser, "#ob-edit").await?;
    feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='true';",
            WAIT,
        )
        .await?;
    tool(&browser, "Incluir serviço digitado").await?;
    assert_eq!(browser.property("#ob-it-code", "value").await?, "EST-5");
    assert_eq!(browser.property("#ob-it-quantity", "value").await?, "4");
    assert_eq!(browser.property("#ob-it-price", "value").await?, "1,50");
    layout(&browser, &h, "rascunho-retomado", 360).await?;
    layout(&browser, &h, "rascunho-retomado", 1280).await?;
    press(&browser, "#ob-it-submit").await?;
    feedback(&browser).await?;
    total_is(&browser, "R$ 7,11").await?;
    assert!(has_code(&browser, "EST-5").await?);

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
            "messages":{"opened":opened,"refused":refused,"scheduled":scheduled,"released":released,
                "delete_preview":preview,"deleted":deleted,"copies":copies,"deleted_with_copy":deleted_with_copy,"lease_lost":lost},
            "delete_preview":delete_preview,"copy_preview":copy_preview,"expired":expired,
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

/// Escolhe o arquivo pelo campo do formulário, como a pessoa faria pelo seletor.
async fn choose_file(browser: &Browser, path: &std::path::Path) -> TestResult {
    let id = browser.element("#ob-imp-file").await?;
    browser
        .post(
            &format!("element/{id}/value"),
            json!({"text":path.to_string_lossy()}),
        )
        .await?;
    Ok(())
}

async fn preview_status(browser: &Browser, status: &str) -> TestResult {
    browser
        .wait(
            &format!(
                "return document.getElementById('ob-imp-preview')?.dataset.status==='{status}';"
            ),
            WAIT,
        )
        .await
}

/// Issue 19 no navegador: o gestor envia a planilha, sai da tela e volta para acompanhar a
/// leitura na fila; a prévia mostra a linha rejeitada com a célula e a causa e não deixa
/// importar; ao excluir a linha explicitamente, importa o lote de uma vez; a exportação
/// informa versão, filtro, total e data e sai como anexo.
#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn budget_sheet_files_work_in_the_browser() -> TestResult {
    let h = Harness::start("budget-sheet-files").await?;
    let a = account(&h, "admin", true).await?;
    let e = account(&h, "editor", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Planilha Navegador").await?;
    join(&h, &a, &e, &company_id).await?;
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra fictícia da planilha", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato fictício da planilha",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento fictício da planilha",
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
            title: "Reforma fictícia da planilha".into(),
            work_id: work,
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
    let files = h.evidence.join("sheet-files");
    std::fs::create_dir_all(&files)?;
    let file = files.join("orcamento-ficticio.csv");
    std::fs::write(
        &file,
        "Item;Nível;Código;Descrição;Unidade;Quantidade;Preço unitário (R$);Grupo de serviço\n\
         1;Grupo;;Fundações;;;;FUND\n\
         1.1;Etapa;;Estacas;;;;\n\
         1.1.1;Serviço;EST-1;Estaca fictícia;m;1.234,56;2,35;\n\
         1.1.2;Serviço;EST-2;=SOMA(A1) fictícia;m²;3;10,00;\n\
         1.1.3;Serviço;EST-3;Serviço com unidade errada;mt;1;1,00;\n",
    )?;

    let browser = Browser::start(&h).await?;
    let query = format!("?orcamento={budget}");
    eprintln!("planilha: passo 1");
    // 1. Envio: a prévia fica na fila e a pessoa pode sair.
    open(&h, &browser, &e, &query).await?;
    press(&browser, "#ob-edit").await?;
    feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='true';",
            WAIT,
        )
        .await?;
    browser
        .wait("return !!document.getElementById('ob-imp-file');", WAIT)
        .await?;
    choose_file(&browser, &file).await?;
    pick(&browser, "#ob-imp-convention", "pt_br").await?;
    press(&browser, "#ob-imp-send").await?;
    let queued = feedback(&browser).await?;
    preview_status(&browser, "queued").await?;
    let waiting = browser.text("#ob-imp-message").await?;
    assert!(waiting.contains("pode sair"), "{waiting}");
    let queue = layout(&browser, &h, "importacao-fila", 360).await?;
    layout(&browser, &h, "importacao-fila", 1280).await?;

    eprintln!("planilha: passo 2");
    // 2. Sai da tela; a fila lê o arquivo; ao voltar, a prévia está pronta.
    browser
        .navigate(&format!("{}/orcamentos", h.app_url))
        .await?;
    ready(&browser).await?;
    let read = canteiro_application::auth::organizations::BudgetSheetWorker::new(
        canteiro_persistence::budget_sheets::BudgetSheetJobs::new(h.database.clone()),
    )
    .run_once(10)
    .await
    .map_err(|_| "worker")?;
    assert!(read.ready >= 1, "{read:?}");
    browser
        .navigate(&format!("{}/orcamentos{query}", h.app_url))
        .await?;
    ready(&browser).await?;
    preview_status(&browser, "ready").await?;
    let rejected = browser.text("#ob-imp-lines").await?;
    assert!(
        rejected.contains("E6 (Unidade)") && rejected.contains("\"mt\" não está cadastrada"),
        "{rejected}"
    );
    let problems = browser.text("#ob-imp-problems").await?;
    assert!(
        problems.contains("Linha 6 (item 1.1.3): E6 (Unidade)"),
        "{problems}"
    );
    let effect = browser.text("#ob-imp-effect").await?;
    assert!(effect.starts_with("Nada será importado"), "{effect}");
    assert!(
        !browser.enabled("#ob-imp-confirm").await?,
        "importar bloqueado com rejeição"
    );
    // O motivo do bloqueio é o próprio efeito mostrado acima; o botão aponta para ele.
    let blocked = browser.property("#ob-imp-blocked", "textContent").await?;
    assert_eq!(blocked.as_str(), Some(effect.as_str()));
    let counts = browser.text("#ob-imp-counts").await?;
    let preview = layout(&browser, &h, "importacao-rejeitada", 360).await?;
    layout(&browser, &h, "importacao-rejeitada", 1280).await?;

    eprintln!("planilha: passo 3");
    // 3. A pessoa reabre a edição, exclui a linha explicitamente e importa de uma vez.
    if browser
        .execute("return document.getElementById('ob-allocation')?.dataset.editing==='true';")
        .await?
        != true
    {
        press(&browser, "#ob-edit").await?;
        feedback(&browser).await?;
    }
    press(&browser, "#ob-imp-exclude-rejected").await?;
    feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('ob-imp-rejected')?.innerText==='0';",
            WAIT,
        )
        .await?;
    browser
        .wait(
            "return !document.getElementById('ob-imp-confirm').disabled;",
            WAIT,
        )
        .await?;
    let ready_effect = browser.text("#ob-imp-effect").await?;
    assert!(
        ready_effect.contains("R$ 0,00 para R$ 2.931,21"),
        "{ready_effect}"
    );
    assert_eq!(
        browser.property("#ob-imp-convention", "value").await?,
        "pt_br"
    );
    // Revisão 019, M8: o relatório completo da prévia é oferecido para baixar.
    let report = browser.property("#ob-imp-report", "href").await?;
    assert!(
        report
            .as_str()
            .is_some_and(|r| r.contains("/api/orcamentos/planilha/previa?lote=")),
        "{report}"
    );
    layout(&browser, &h, "importacao-pronta", 360).await?;
    layout(&browser, &h, "importacao-pronta", 1280).await?;
    press(&browser, "#ob-imp-confirm").await?;
    let imported = feedback(&browser).await?;
    assert!(
        imported.contains("de uma vez") && imported.contains("de R$ 0,00 para R$ 2.931,21"),
        "{imported}"
    );
    total_is(&browser, "R$ 2.931,21").await?;
    assert!(has_code(&browser, "EST-1").await? && has_code(&browser, "EST-2").await?);
    assert!(!has_code(&browser, "EST-3").await?);
    let sheet = browser.text("#ob-sheet").await?;
    assert!(
        sheet.contains("1.234,56") && sheet.contains("=SOMA(A1) fictícia"),
        "{sheet}"
    );

    eprintln!("planilha: passo 4");
    // 4. Exportação: versão, filtro, total e data; o arquivo sai como anexo.
    let export = browser.text("#ob-export").await?;
    assert!(
        export.contains("versão 4") || export.contains("versão"),
        "{export}"
    );
    assert!(
        export.contains("R$ 2.931,21") && export.contains("Filtro"),
        "{export}"
    );
    let fetched = browser
        .execute("const a=document.getElementById('ob-export-xlsx');return fetch(a.href).then(r=>r.status+'|'+r.headers.get('content-disposition')+'|'+r.headers.get('content-type'));")
        .await?;
    let fetched = fetched.as_str().ok_or("fetch")?.to_owned();
    assert!(
        fetched.starts_with("200|attachment;") && fetched.ends_with("spreadsheetml.sheet"),
        "{fetched}"
    );
    let csv = browser
        .execute("const a=document.getElementById('ob-export-csv');return fetch(a.href).then(r=>r.text());")
        .await?;
    let csv = csv.as_str().ok_or("csv")?.to_owned();
    assert!(
        csv.contains("#Total (R$);2931,21") && csv.contains(";'=SOMA(A1) fictícia;"),
        "{csv}"
    );
    std::fs::write(files.join("exportado.csv"), &csv)?;
    let done = layout(&browser, &h, "importacao-concluida", 360).await?;
    layout(&browser, &h, "importacao-concluida", 1280).await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("budget-sheet-files.json"),
        &json!({"messages":{"queued":queued,"waiting":waiting,"effect":effect,"blocked":blocked,
                "ready":ready_effect,"imported":imported},
            "rejected":rejected,"problems":problems,"counts":counts,"export":export,"download":fetched,
            "layouts":{"queue":queue,"preview":preview,"done":done},"logs":logs}),
    )?;
    Ok(())
}

async fn rev_of(h: &Harness, p: &AccountFixture, budget: &str) -> TestResult<RevisionDetail> {
    Ok(h.auth
        .budgets_context(
            &p.session,
            &BudgetQuery {
                budget: Some(budget.to_owned()),
                ..BudgetQuery::default()
            },
        )
        .await?
        .state
        .budget
        .ok_or("budget")?
        .revision
        .ok_or("revision")?)
}
async fn on_sheet(
    h: &Harness,
    p: &AccountFixture,
    budget: &str,
    lease: &str,
    change: SheetChange,
) -> TestResult {
    let r = rev_of(h, p, budget).await?;
    brun(
        h,
        p,
        BudgetCommand::Sheet {
            context: bcontext(h, p).await?,
            revision_id: r.id,
            lease_id: lease.to_owned(),
            expected_version: r.version,
            change,
        },
    )
    .await?;
    Ok(())
}
async fn preview_open(browser: &Browser) -> TestResult<String> {
    browser
        .wait("return !!document.getElementById('ob-preview');", WAIT)
        .await?;
    browser.text("#ob-preview").await
}
async fn price_is(browser: &Browser, code: &str, price: &str) -> TestResult {
    browser
        .wait(
            &format!(
                "return [...document.querySelectorAll('#ob-sheet tr[data-code=\"{code}\"] td')].some(td=>td.innerText.trim()==={});",
                serde_json::to_string(price)?
            ),
            WAIT,
        )
        .await
}

/// Issue 20 no navegador: atualizar preço por fator só nos serviços marcados, com prévia;
/// todos os serviços com confirmação própria; revisão aprovada travada; nova revisão
/// duplicando preços, com origem visível e e-mail do autor oculto para quem só consulta.
#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn budget_revisions_and_price_updates_work_in_the_browser() -> TestResult {
    let h = Harness::start("budget-revisions-interface").await?;
    let a = account(&h, "rev-admin", true).await?;
    let e = account(&h, "rev-editor", true).await?;
    let v = account(&h, "rev-view", false).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Revisões Navegador").await?;
    for x in [&e, &v] {
        join(&h, &a, x, &company_id).await?;
    }
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra fictícia de revisões", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato fictício de revisões",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento fictício de revisões",
        Some(contract.clone()),
    )
    .await?;
    grant(
        &h,
        &a,
        &e,
        &budget_scope,
        AccessRole::Budgeter,
        vec![
            AccessAction::View,
            AccessAction::EditBudget,
            AccessAction::ReviewBudget,
        ],
    )
    .await?;
    // Revisão 021 (I2): quem alterou a revisão não finaliza; o conferente é outra pessoa.
    let c = account(&h, "rev-conf", false).await?;
    join(&h, &a, &c, &company_id).await?;
    grant(
        &h,
        &a,
        &c,
        &budget_scope,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::ReviewBudget],
    )
    .await?;
    // Issue 21: aprovador com alçada e regra de aprovação na referência do orçamento.
    let ap = account(&h, "rev-aprov", true).await?;
    join(&h, &a, &ap, &company_id).await?;
    grant_up_to(
        &h,
        &a,
        &ap,
        &budget_scope,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveBudget],
        "100000",
    )
    .await?;
    h.auth
        .access_execute(
            &a.session,
            AccessCommand::SetPolicy {
                context: scope(&h, &a).await?,
                scope_id: budget_scope.clone(),
                action: AccessAction::ApproveBudget,
                threshold: "1000000".parse()?,
                approvals_above_threshold: 2,
                segregate_proposer: true,
                expected_version: None,
            },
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
    let group_kind = brun(
        &h,
        &a,
        BudgetCommand::CreateServiceGroup {
            context: bcontext(&h, &a).await?,
            code: "REV".into(),
            name: "Serviços fictícios".into(),
        },
    )
    .await?
    .subject
    .ok_or("group")?;
    let budget = brun(
        &h,
        &a,
        BudgetCommand::CreateBudget {
            context: bcontext(&h, &a).await?,
            scope_id: budget_scope.clone(),
            nature: "work".into(),
            title: "Reforma fictícia com revisões".into(),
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
    // Planilha montada pelo serviço: grupo, etapa e três serviços de R$ 100,00.
    let r1 = rev_of(&h, &e, &budget).await?;
    brun(
        &h,
        &e,
        BudgetCommand::OpenEdit {
            context: bcontext(&h, &e).await?,
            revision_id: r1.id.clone(),
        },
    )
    .await?;
    let lease = rev_of(&h, &e, &budget)
        .await?
        .allocation
        .and_then(|x| x.lease_id)
        .ok_or("lease")?;
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Serviços".into(),
            service_group_id: Some(group_kind),
        },
    )
    .await?;
    let group = rev_of(&h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Serviços")
        .ok_or("group row")?
        .id;
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "stage".into(),
            parent_id: Some(group),
            title: "Etapa única".into(),
            service_group_id: None,
        },
    )
    .await?;
    let stage = rev_of(&h, &e, &budget)
        .await?
        .rows
        .into_iter()
        .find(|x| x.title == "Etapa única")
        .ok_or("stage row")?
        .id;
    for code in ["P-01", "P-02", "P-03"] {
        on_sheet(
            &h,
            &e,
            &budget,
            &lease,
            SheetChange::AddItem {
                node_id: stage.clone(),
                code: code.into(),
                description: format!("Serviço fictício {code}"),
                unit: "m²".into(),
                quantity: "1".into(),
                unit_price: "100".into(),
            },
        )
        .await?;
    }
    // Cronograma de 30 dias distribuído e responsável técnico: a revisão fica completa
    // para a conferência (issue 21).
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::SetSchedule {
            start: "2027-03-01".into(),
            duration_days: "30".into(),
            policy: "DIAS_FIXOS_SICOP".into(),
            civil_reason: String::new(),
            confirm_reset: false,
        },
    )
    .await?;
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::Linearize { group_ids: vec![] },
    )
    .await?;
    let org = scope(&h, &a).await?;
    let professional = h
        .auth
        .parties_execute(
            &a.session,
            PartyCommand::CreateProfessional {
                context: PartiesContext {
                    organization_id: org.organization_id,
                    context_version: org.context_version,
                },
                professional: ProfessionalInput {
                    name: "Engenheira Fictícia Prado".into(),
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
        .await?
        .state
        .professionals
        .into_iter()
        .find(|x| x.name == "Engenheira Fictícia Prado")
        .ok_or("professional")?
        .id;
    let header = h
        .auth
        .budgets_context(
            &e.session,
            &BudgetQuery {
                budget: Some(budget.clone()),
                ..BudgetQuery::default()
            },
        )
        .await?
        .state
        .budget
        .ok_or("budget")?;
    brun(
        &h,
        &e,
        BudgetCommand::UpdateHeader {
            context: bcontext(&h, &e).await?,
            budget_id: budget.clone(),
            expected_version: header.version,
            title: header.title.clone(),
            nature: header.nature.clone(),
            technical_professional_id: Some(professional),
        },
    )
    .await?;
    let browser = Browser::start(&h).await?;
    let query = format!("?orcamento={budget}");
    eprintln!("revisões: passo 1");
    // 1. Fator 1,10 só nos dois serviços marcados, com prévia antes de gravar.
    open(&h, &browser, &e, &query).await?;
    browser
        .wait(
            "return document.getElementById('ob-allocation')?.dataset.editing==='true';",
            WAIT,
        )
        .await?;
    total_is(&browser, "R$ 300,00").await?;
    mark(&browser, "P-01").await?;
    mark(&browser, "P-02").await?;
    tool(&browser, "Atualizar preços por fator ou índice").await?;
    browser.fill("#ob-pu-factor", "1,10").await?;
    browser.fill("#ob-pu-month", "03/2026").await?;
    browser
        .fill("#ob-pu-reason", "Reajuste fictício combinado")
        .await?;
    press(&browser, "#ob-pu-submit").await?;
    let selection = preview_open(&browser).await?;
    assert!(
        selection.contains("R$ 200,00 para R$ 220,00") && selection.contains("Nada foi gravado"),
        "{selection}"
    );
    assert_eq!(
        browser
            .execute("return document.querySelectorAll('#ob-preview-lines tbody tr').length;")
            .await?,
        2
    );
    total_is(&browser, "R$ 300,00").await?;
    let preview_report = layout(&browser, &h, "revisoes-previa-fator", 360).await?;
    layout(&browser, &h, "revisoes-previa-fator", 1280).await?;
    // Revisão 020, M3: a planilha muda depois da prévia (outro ato do mesmo gestor, como
    // em outra aba). A confirmação é recusada, nada é gravado e a prévia é refeita com a
    // versão atual, com as confirmações desmarcadas.
    on_sheet(
        &h,
        &e,
        &budget,
        &lease,
        SheetChange::RenameNode {
            node_id: stage.clone(),
            title: "Etapa única revista".into(),
        },
    )
    .await?;
    press(&browser, "#ob-preview-confirm").await?;
    browser
        .wait(
            "return (document.getElementById('ob-feedback')?.innerText||'').includes('A prévia foi refeita');",
            WAIT,
        )
        .await?;
    let redone = preview_open(&browser).await?;
    assert!(
        redone.contains("R$ 200,00 para R$ 220,00") && redone.contains("Nada foi gravado"),
        "{redone}"
    );
    total_is(&browser, "R$ 300,00").await?;
    price_is(&browser, "P-01", "R$ 100,00").await?;
    let redone_feedback = browser.text("#ob-feedback").await?;
    eprintln!("revisões: prévia refeita: {redone_feedback}");
    layout(&browser, &h, "revisoes-previa-refeita", 1280).await?;
    press(&browser, "#ob-preview-confirm").await?;
    let updated = feedback(&browser).await?;
    assert!(updated.contains("2 serviço(s)"), "{updated}");
    total_is(&browser, "R$ 320,00").await?;
    price_is(&browser, "P-01", "R$ 110,00").await?;
    price_is(&browser, "P-03", "R$ 100,00").await?;
    eprintln!("revisões: passo 2");
    // 2. Todos os serviços: a prévia pede confirmação própria e do acúmulo.
    tool(&browser, "Atualizar preços por fator ou índice").await?;
    pick(&browser, "#ob-pu-scope", "all").await?;
    browser.fill("#ob-pu-factor", "1,10").await?;
    browser.fill("#ob-pu-month", "04/2026").await?;
    browser
        .fill("#ob-pu-reason", "Reajuste fictício geral")
        .await?;
    press(&browser, "#ob-pu-submit").await?;
    let all = preview_open(&browser).await?;
    assert!(
        all.contains("todos os 3 serviços") && all.contains("já atualizado"),
        "{all}"
    );
    press(&browser, "#ob-preview-confirm").await?;
    let refused = feedback(&browser).await?;
    assert!(
        refused.contains("exige confirmação própria") && refused.contains("Nada foi gravado"),
        "{refused}"
    );
    assert!(
        browser
            .execute("return !!document.getElementById('ob-preview');")
            .await?
            == true,
        "a prévia continua na tela"
    );
    total_is(&browser, "R$ 320,00").await?;
    browser.click("#ob-pv-all").await?;
    browser.click("#ob-pv-acc").await?;
    layout(&browser, &h, "revisoes-previa-todos", 360).await?;
    layout(&browser, &h, "revisoes-previa-todos", 1280).await?;
    press(&browser, "#ob-preview-confirm").await?;
    feedback(&browser).await?;
    total_is(&browser, "R$ 352,00").await?;
    price_is(&browser, "P-01", "R$ 121,00").await?;
    let history = browser.text("#ob-pu-history").await?;
    assert!(
        history.contains("Todos os serviços da revisão: 3 linha(s)"),
        "{history}"
    );
    eprintln!("revisões: passo 3");
    // 3. Conferência e aprovação pelo caminho real (issue 21): o gestor, que alterou a
    // revisão, não finaliza (revisão 021, I2); o conferente finaliza pelo teclado; o
    // aprovador vê escopo, preço, cronograma e pendências e aprova pelo botão que descreve
    // o ato.
    let _ = &r1;
    browser
        .wait(
            "return (document.getElementById('ob-review-notes')?.innerText||'').includes('outra pessoa com Conferir orçamento finaliza');",
            WAIT,
        )
        .await?;
    assert_eq!(
        browser
            .execute("const b=document.getElementById('ob-finalize');return !b||b.hidden;")
            .await?,
        true,
        "quem alterou não finaliza"
    );
    // O gestor conclui a edição; com a reserva vigente, o conferente não finaliza.
    press(&browser, "#ob-release").await?;
    browser
        .wait(
            "const b=document.getElementById('ob-release');return !b||b.hidden;",
            WAIT,
        )
        .await?;
    open(&h, &browser, &c, &query).await?;
    browser
        .wait(
            "const b=document.getElementById('ob-finalize');return !!b&&!b.hidden;",
            WAIT,
        )
        .await?;
    let finalize_label = browser.text("#ob-finalize").await?;
    assert!(
        finalize_label.contains("Finalizar conferência da revisão 1"),
        "{finalize_label}"
    );
    let review_report = layout(&browser, &h, "revisoes-conferencia", 360).await?;
    layout(&browser, &h, "revisoes-conferencia", 1280).await?;
    press(&browser, "#ob-finalize").await?;
    let finalized = feedback(&browser).await?;
    assert!(finalized.contains("finalizada"), "{finalized}");
    open(&h, &browser, &ap, &query).await?;
    browser
        .wait(
            "const b=document.getElementById('ob-approve');return !!b&&!b.hidden;",
            WAIT,
        )
        .await?;
    let approve_label = browser.text("#ob-approve").await?;
    assert!(
        approve_label.contains("Aprovar revisão 1 de R$ 352,00"),
        "{approve_label}"
    );
    let summary = browser.text("#ob-review-summary").await?;
    assert!(
        summary.contains("R$ 352,00") && summary.contains("Engenheira Fictícia Prado"),
        "{summary}"
    );
    layout(&browser, &h, "revisoes-aprovacao", 360).await?;
    layout(&browser, &h, "revisoes-aprovacao", 1280).await?;
    press(&browser, "#ob-approve").await?;
    let approved = feedback(&browser).await?;
    assert!(approved.contains("aprovada"), "{approved}");
    browser
        .wait("return !!document.getElementById('ob-approved-sha');", WAIT)
        .await?;
    let sha = browser.text("#ob-approved-sha").await?;
    assert_eq!(sha.trim().len(), 64, "{sha}");
    layout(&browser, &h, "revisoes-aprovada", 360).await?;
    layout(&browser, &h, "revisoes-aprovada", 1280).await?;
    // Revisão aprovada fica travada e oferece nova revisão; duplicar mantém os preços.
    open(&h, &browser, &e, &query).await?;
    let locked = browser.text(".ob-summary").await?;
    assert!(locked.contains("crie uma nova revisão"), "{locked}");
    assert_eq!(
        browser
            .execute("return document.getElementById('ob-edit').hidden;")
            .await?,
        true
    );
    browser
        .fill("#ob-nr-reason", "Nova rodada fictícia de preços")
        .await?;
    press(&browser, "#ob-nr-duplicate").await?;
    let copy = preview_open(&browser).await?;
    assert!(
        copy.contains("Nova revisão 2") && copy.contains("A revisão 1 não muda"),
        "{copy}"
    );
    let copy_report = layout(&browser, &h, "revisoes-previa-nova", 360).await?;
    layout(&browser, &h, "revisoes-previa-nova", 1280).await?;
    press(&browser, "#ob-preview-confirm").await?;
    let created = feedback(&browser).await?;
    assert!(
        created.contains("Revisão 2 criada") && created.contains("continua como estava"),
        "{created}"
    );
    browser.wait("return (document.getElementById('ob-sheet-title')?.innerText||'').includes('revisão 2');", WAIT).await?;
    total_is(&browser, "R$ 352,00").await?;
    let lineage = browser.text("#ob-lineage").await?;
    assert!(
        lineage.contains("revisão 1") && lineage.contains(&e.email),
        "{lineage}"
    );
    layout(&browser, &h, "revisoes-nova", 360).await?;
    layout(&browser, &h, "revisoes-nova", 1280).await?;
    // ORC20 no navegador: serviço com quantidade zero vira pendência que impede finalizar,
    // e o atalho leva o foco à linha exata; corrigida a linha, a pendência some.
    let editing = browser
        .execute("return document.getElementById('ob-allocation')?.dataset.editing==='true';")
        .await?;
    if editing != true {
        press(&browser, "#ob-edit").await?;
    }
    tool(&browser, "Incluir serviço digitado").await?;
    pick_text(&browser, "#ob-it-node", "Etapa única").await?;
    browser.fill("#ob-it-code", "P-ZERO").await?;
    browser
        .fill("#ob-it-description", "Serviço fictício sem quantidade")
        .await?;
    pick(&browser, "#ob-it-unit", "m²").await?;
    browser.fill("#ob-it-quantity", "0").await?;
    browser.fill("#ob-it-price", "10,00").await?;
    press(&browser, "#ob-it-submit").await?;
    feedback(&browser).await?;
    browser
        .wait(
            "return !!document.querySelector('ul[data-level=\"finalize\"] li[data-code=\"item_quantity_zero\"] button');",
            WAIT,
        )
        .await?;
    let pending = browser.text("ul[data-level=\"finalize\"]").await?;
    assert!(pending.contains("P-ZERO"), "{pending}");
    assert_eq!(
        browser
            .execute("const b=document.getElementById('ob-finalize');return !b||b.hidden;")
            .await?,
        true,
        "com pendência não se finaliza"
    );
    layout(&browser, &h, "revisoes-pendencia", 360).await?;
    layout(&browser, &h, "revisoes-pendencia", 1280).await?;
    // Revisão 021 (M6): o atalho é acionado por foco e Enter, como no teclado.
    browser
        .tab_to("ul[data-level=\"finalize\"] li[data-code=\"item_quantity_zero\"] button")
        .await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "const t=document.querySelector('ul[data-level=\"finalize\"] li[data-code=\"item_quantity_zero\"]')?.dataset.target;return !!t&&document.activeElement?.id==='ob-row-'+t;",
            WAIT,
        )
        .await?;
    let focused = browser
        .execute("return document.activeElement?.innerText||'';")
        .await?;
    assert!(
        focused.as_str().unwrap_or_default().contains("P-ZERO"),
        "{focused}"
    );
    eprintln!("revisões: passo 4");
    // 4. Quem só consulta vê a origem sem o e-mail de quem criou.
    let r2 = h
        .auth
        .budgets_context(
            &e.session,
            &BudgetQuery {
                budget: Some(budget.clone()),
                ..BudgetQuery::default()
            },
        )
        .await?
        .state
        .budget
        .ok_or("budget")?
        .variations[0]
        .revisions
        .iter()
        .find(|x| x.sequence == 2)
        .ok_or("r2")?
        .id
        .clone();
    open(
        &h,
        &browser,
        &v,
        &format!("?orcamento={budget}&revisao={r2}"),
    )
    .await?;
    let seen = browser.text("#ob-lineage").await?;
    assert!(
        seen.contains("Gestor do orçamento") && !seen.contains(&e.email),
        "{seen}"
    );
    // Revisão 020, M1 e M2: em nenhum ponto da tela (lista de gestores, aviso de edição,
    // origem, atualizações) quem só consulta lê o e-mail de gestor ou o motivo livre.
    let page = browser.text("main").await?;
    assert!(
        !page.contains(&e.email) && !page.contains(&a.email),
        "e-mail na tela de consulta: {page}"
    );
    assert!(
        !page.contains("Reajuste fictício combinado")
            && !page.contains("Nova rodada fictícia de preços"),
        "{page}"
    );
    assert_eq!(
        browser
            .execute("return !!document.getElementById('ob-nr-title');")
            .await?,
        false
    );
    layout(&browser, &h, "revisoes-consulta", 360).await?;
    layout(&browser, &h, "revisoes-consulta", 1280).await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("budget-revisions-interface.json"),
        &json!({"messages":{"updated":updated,"refused":refused,"created":created,"preview_redone":redone_feedback,"finalized":finalized,"approved":approved},"approve_label":approve_label,"review_summary":summary,"review":review_report,"selection":selection,"all":all,
            "copy":copy,"history":history,"lineage":lineage,"viewer_lineage":seen,"preview":preview_report,"copy_layout":copy_report,"logs":logs}),
    )?;
    Ok(())
}
