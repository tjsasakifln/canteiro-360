//! Issue 22 no navegador: quem conduz cria a cotação a partir da revisão finalizada,
//! convida dois fornecedores e abre; quem responde pelo fornecedor envia a proposta na
//! própria tela, sem ver o outro; o quadro mostra a proposta que omite item fora da
//! classificação, com alerta; a escolha é proposta com motivos e aprovada por outra pessoa
//! com alçada, e fica pronta para contrato sem criar contrato. Capturas a 360 e 1280 px.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::{BudgetQuery, PartiesQuery};
use canteiro_contracts::access::{AccessAction, AccessCommand, AccessRole, ScopeKind};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::budgets::*;
use canteiro_contracts::organizations::*;
use canteiro_contracts::parties::{PartiesContext, PartyCommand, PartyInput, ProfessionalInput};
use canteiro_contracts::quotations::*;
use canteiro_domain::parties::{Capability, Council, PartyKind};
use canteiro_domain::quotation::LineStatus;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{Browser, HOME, Harness, TestResult, write_json};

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
    let email = format!(
        "quotations-{label}-{}@example.invalid",
        nonce.to_lowercase()
    );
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
    browser.wait("return document.querySelector('[data-quotation-ready]')?.dataset.quotationReady==='true'&&document.querySelector('[data-quotation-busy]')?.dataset.quotationBusy==='false';", WAIT).await
}
async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.click(selector).await?;
    ready(browser).await
}
async fn feedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('qt-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#qt-feedback").await
}
/// Valor de campo de data ou data e hora, com o evento que a tela escuta.
async fn put(browser: &Browser, selector: &str, value: &str) -> TestResult {
    let script = format!(
        "const e=document.querySelector({});e.value={};e.dispatchEvent(new Event('input',{{bubbles:true}}));return e.value;",
        serde_json::to_string(selector)?,
        serde_json::to_string(value)?
    );
    assert_eq!(browser.execute(&script).await?, json!(value), "{selector}");
    Ok(())
}
async fn pick(browser: &Browser, selector: &str, text: &str) -> TestResult {
    let expression = format!(
        "return [...document.querySelector({}).options].findIndex(o=>o.text.includes({}));",
        serde_json::to_string(selector)?,
        serde_json::to_string(text)?
    );
    browser
        .wait(&expression.replace("return ", "return -1 !== "), WAIT)
        .await?;
    let index = browser
        .execute(&expression)
        .await?
        .as_u64()
        .ok_or("option")?;
    let value = browser
        .execute(&format!(
            "return document.querySelector({}).options[{index}].value;",
            serde_json::to_string(selector)?
        ))
        .await?;
    browser
        .choose(
            selector,
            usize::try_from(index)?,
            value.as_str().ok_or("value")?,
        )
        .await
}
async fn open(h: &Harness, browser: &Browser, person: &AccountFixture, path: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}{path}", h.app_url)).await?;
    ready(browser).await
}
async fn summary(browser: &Browser, text: &str) -> TestResult {
    let script = format!(
        "const s=[...document.querySelectorAll('summary')].find(e=>e.innerText.includes({}));if(s&&!s.parentElement.open){{s.click();}}return !!s;",
        serde_json::to_string(text)?
    );
    assert_eq!(browser.execute(&script).await?, true, "{text}");
    Ok(())
}
async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#qt-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.quotations-page input,.quotations-page select,.quotations-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')||!!e.getAttribute('aria-label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Quotation page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled quotation field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("quotations-{label}-{width}.png")))
        .await?;
    Ok(report)
}
fn brasilia(days: i64) -> String {
    let at = SystemTime::now() + Duration::from_secs(u64::try_from(days).unwrap_or(0) * 86_400);
    let secs = at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() - 3 * 3600;
    let day = secs / 86_400;
    let (y, m, d) = civil(i64::try_from(day).unwrap_or(0));
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}",
        (secs % 86_400) / 3600,
        (secs % 3600) / 60
    )
}
fn date(days: i64) -> String {
    brasilia(days)[..10].to_owned()
}
/// Dias desde 1970-01-01 para ano, mês e dia (algoritmo civil de Howard Hinnant).
fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}
async fn pctx(h: &Harness, owner: &AccountFixture) -> TestResult<PartiesContext> {
    let s = h.auth.organizations_context(&owner.session).await?.state;
    Ok(PartiesContext {
        organization_id: s.active.ok_or("company")?.organization.id,
        context_version: s.context_version,
    })
}
async fn supplier(h: &Harness, a: &AccountFixture, tax_id: &str, name: &str) -> TestResult {
    h.auth
        .parties_execute(
            &a.session,
            PartyCommand::CreateParty {
                context: pctx(h, a).await?,
                kind: PartyKind::Company,
                tax_id: tax_id.into(),
                party: PartyInput {
                    name: name.into(),
                    client: false,
                    supplier: true,
                    ..PartyInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn quotations_work_in_the_browser() -> TestResult {
    let h = Harness::start("quotations-interface").await?;
    let a = account(&h, "admin", true).await?;
    let e = account(&h, "editor", true).await?;
    let c = account(&h, "conf", false).await?;
    let b = account(&h, "compras", true).await?;
    let ch = account(&h, "aprova", true).await?;
    let s1 = account(&h, "forn1", false).await?;
    let s2 = account(&h, "forn2", false).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Cotações Navegador").await?;
    for x in [&e, &c, &b, &ch, &s1, &s2] {
        join(&h, &a, x, &company_id).await?;
    }
    let work = new_scope(&h, &a, ScopeKind::Work, "Obra fictícia de cotações", None).await?;
    let contract = new_scope(
        &h,
        &a,
        ScopeKind::Contract,
        "Contrato fictício de cotações",
        Some(work.clone()),
    )
    .await?;
    let budget_scope = new_scope(
        &h,
        &a,
        ScopeKind::Budget,
        "Orçamento fictício de cotações",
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
        &c,
        &budget_scope,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::ReviewBudget],
    )
    .await?;
    grant(
        &h,
        &a,
        &b,
        &budget_scope,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::ManageQuotation],
    )
    .await?;
    grant_up_to(
        &h,
        &a,
        &ch,
        &budget_scope,
        AccessRole::Approver,
        vec![AccessAction::View, AccessAction::ApproveSupplierSelection],
        "100000",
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
        .find(|m| m.email == b.email)
        .ok_or("member")?
        .id;
    h.auth
        .parties_execute(
            &a.session,
            PartyCommand::SetCapability {
                context: pctx(&h, &a).await?,
                user_id: member,
                capability: Capability::PartiesView,
                granted: true,
                reason: "Convida fornecedores nas cotações".into(),
            },
            Some(uuid::Uuid::new_v4()),
            &PartiesQuery::default(),
        )
        .await?;
    supplier(&h, &a, "11222333000181", "Fornecedor Fictício Alfa").await?;
    supplier(&h, &a, "11444777000161", "Fornecedor Fictício Beta").await?;

    // Orçamento com dois serviços, cronograma e responsável, finalizado pelo conferente.
    let kind = brun(
        &h,
        &a,
        BudgetCommand::CreateServiceGroup {
            context: bcontext(&h, &a).await?,
            code: "COT".into(),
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
            title: "Reforma fictícia com cotação".into(),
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
            service_group_id: Some(kind),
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
    for (code, q, pu) in [("P-01", "2", "100"), ("P-02", "1", "50")] {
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
                quantity: q.into(),
                unit_price: pu.into(),
            },
        )
        .await?;
    }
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
                    name: "Engenheira Fictícia Cotação".into(),
                    council: Some(Council::Crea),
                    registration: "SC765499".into(),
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
        .find(|x| x.name == "Engenheira Fictícia Cotação")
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
    brun(
        &h,
        &e,
        BudgetCommand::ReleaseEdit {
            context: bcontext(&h, &e).await?,
            revision_id: r1.id.clone(),
            lease_id: lease,
        },
    )
    .await?;
    let rev = rev_of(&h, &c, &budget).await?;
    let review = rev.review.as_ref().ok_or("review")?;
    brun(
        &h,
        &c,
        BudgetCommand::Review {
            context: bcontext(&h, &c).await?,
            revision_id: rev.id.clone(),
            expected_version: rev.version,
            step: ReviewStep::Finalize {
                review_hash: review.hash.clone(),
                sections: review.sections.iter().map(|s| s.hash.clone()).collect(),
            },
        },
    )
    .await?;

    let browser = Browser::start(&h).await?;
    eprintln!("cotações: passo 1, criar, convidar e abrir");
    open(&h, &browser, &b, &format!("/cotacoes?orcamento={budget}")).await?;
    summary(&browser, "Nova cotação").await?;
    pick(&browser, "#qt-new-revision", "revisão 1").await?;
    ready(&browser).await?;
    browser
        .fill("#qt-new-title", "Cotação fictícia de serviços")
        .await?;
    browser.fill("#qt-new-days", "30").await?;
    press(&browser, "#qt-create").await?;
    let created = feedback(&browser).await?;
    assert!(created.contains("Cotação criada"), "{created}");
    for (name, who) in [("Alfa", &s1), ("Beta", &s2)] {
        pick(&browser, "#qt-inv-supplier", name).await?;
        browser.fill("#qt-inv-email", &who.email).await?;
        press(&browser, "#qt-invite").await?;
        let invited = feedback(&browser).await?;
        assert!(invited.contains("convidado"), "{invited}");
    }
    put(&browser, "#qt-deadline", &brasilia(2)).await?;
    layout(&browser, &h, "preparacao", 360).await?;
    layout(&browser, &h, "preparacao", 1280).await?;
    press(&browser, "#qt-open").await?;
    let opened = feedback(&browser).await?;
    assert!(opened.contains("Cotação aberta"), "{opened}");

    eprintln!("cotações: passo 2, fornecedor envia na própria tela");
    let supplier_browser = Browser::start(&h).await?;
    open(&h, &supplier_browser, &s1, "/fornecedor/cotacoes").await?;
    let page = supplier_browser.text(".quotations-page").await?;
    assert!(
        page.contains("Fornecedor Fictício Alfa") && !page.contains("Beta"),
        "{page}"
    );
    let inv = supplier_browser
        .attribute("[data-invitation]", "data-invitation")
        .await?;
    let inv = inv.as_str().ok_or("invitation")?.to_owned();
    let items = h
        .auth
        .supplier_context(&s1.session)
        .await?
        .state
        .invitations[0]
        .items
        .clone();
    for (item, price) in items.iter().zip(["95", "40"]) {
        supplier_browser
            .fill(&format!("#sp-{inv}-pu-{}", item.id), price)
            .await?;
    }
    put(&supplier_browser, &format!("#sp-{inv}-valid"), &date(30)).await?;
    supplier_browser
        .fill(&format!("#sp-{inv}-days"), "25")
        .await?;
    layout(&supplier_browser, &h, "fornecedor", 360).await?;
    layout(&supplier_browser, &h, "fornecedor", 1280).await?;
    press(&supplier_browser, &format!("#sp-send-{inv}")).await?;
    let sent = feedback(&supplier_browser).await?;
    assert!(sent.contains("Proposta enviada"), "{sent}");
    assert!(
        supplier_browser
            .text(".quotations-page")
            .await?
            .contains("R$ 230,00")
    );
    supplier_browser.close().await?;
    // O segundo fornecedor omite P-02 pelo serviço: total menor, escopo incompleto.
    let st2 = h.auth.supplier_context(&s2.session).await?.state;
    let i2 = &st2.invitations[0];
    let org2 = st2.organization.as_ref().ok_or("company")?;
    h.auth
        .supplier_execute(
            &s2.session,
            SupplierCommand::Submit {
                context: QuotationContext {
                    organization_id: org2.id.clone(),
                    context_version: st2.context_version,
                },
                invitation_id: i2.invitation_id.clone(),
                expected_number: 0,
                proposal: ProposalInput {
                    valid_until: date(30),
                    execution_days: "20".into(),
                    lines: i2
                        .items
                        .iter()
                        .map(|i| LineInput {
                            item_id: i.id.clone(),
                            status: if i.code == "P-01" {
                                LineStatus::Quoted
                            } else {
                                LineStatus::Omitted
                            },
                            unit_price: if i.code == "P-01" {
                                "80".into()
                            } else {
                                String::new()
                            },
                            note: String::new(),
                        })
                        .collect(),
                    ..ProposalInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
        )
        .await?;

    eprintln!("cotações: passo 3, encerrar e comparar");
    open(&h, &browser, &b, &format!("/cotacoes?orcamento={budget}")).await?;
    browser.click(".qt-requests button").await?;
    ready(&browser).await?;
    press(&browser, "#qt-close").await?;
    let board = browser.text(".qt-board").await?;
    assert!(
        board.contains("Item não cotado") && board.contains("Fora da classificação"),
        "{board}"
    );
    assert!(
        board.contains("R$ 160,00") && board.contains("Menor total comparável: R$ 230,00"),
        "{board}"
    );
    layout(&browser, &h, "quadro", 360).await?;
    layout(&browser, &h, "quadro", 1280).await?;
    press(&browser, "#qt-confirm").await?;
    let confirmed = feedback(&browser).await?;
    assert!(confirmed.contains("Comparação confirmada"), "{confirmed}");
    pick(&browser, "#qt-pick", "Alfa").await?;
    browser.click("#qt-crit-complete_scope").await?;
    browser
        .fill(
            "#qt-pick-reasons",
            "Cotou todos os serviços no prazo pedido",
        )
        .await?;
    // Uma só proposta comparável: a escolha exige o motivo próprio.
    press(&browser, "#qt-propose").await?;
    let single = feedback(&browser).await?;
    assert!(single.contains("única proposta comparável"), "{single}");
    assert_eq!(
        browser.property("#qt-pick-reasons", "value").await?,
        json!("Cotou todos os serviços no prazo pedido")
    );
    browser
        .fill(
            "#qt-pick-single",
            "O outro fornecedor não cotou o serviço P-02",
        )
        .await?;
    press(&browser, "#qt-propose").await?;
    let proposed = feedback(&browser).await?;
    assert!(proposed.contains("aguardando aprovação"), "{proposed}");

    eprintln!("cotações: passo 4, aprovação por outra pessoa");
    open(&h, &browser, &ch, &format!("/cotacoes?orcamento={budget}")).await?;
    browser.click(".qt-requests button").await?;
    ready(&browser).await?;
    press(&browser, "#qt-approve").await?;
    let approved = feedback(&browser).await?;
    assert!(
        approved.contains("pronta para formalizar o contrato"),
        "{approved}"
    );
    assert!(
        browser
            .text(".qt-decisions")
            .await?
            .contains("Pronta para formalizar o contrato")
    );
    layout(&browser, &h, "aprovada", 360).await?;
    layout(&browser, &h, "aprovada", 1280).await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("quotations-interface.json"),
        &json!({"status":"passed","logs":logs}),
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

#[path = "quotations/contracts.rs"]
mod contracts;
