//! Issue 15 no navegador: caixa priorizada com o motivo de cada item, aprovação essencial
//! que não é silenciada, link que só lê e recusa item de fora, encaminhamento só para
//! quem já pode agir, aviso não essencial silenciado, preferência por categoria, conflito
//! de versão comunicado e a ação de resolver na tela de origem.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::TechnicalQuery;
use canteiro_application::jobs::{Dispatcher, DispatcherConfig, InternalCourier};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::inbox::{InboxCommand, InboxContext};
use canteiro_contracts::technical::{ExceptionInput, ObligationInput, TechnicalCommand};
use canteiro_contracts::{access::*, organizations::*};
use canteiro_domain::technical::{Activity, BasisKind, Gate, Origin, Requirement};
use canteiro_persistence::history::OutboxWorker;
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
    let email = format!("inbox-{label}-{}@example.invalid", nonce.to_lowercase());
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
async fn work(h: &Harness, owner: &AccountFixture) -> TestResult<String> {
    let r = h.auth.access_context(&owner.session).await?;
    let created = h
        .auth
        .access_execute(
            &owner.session,
            AccessCommand::CreateScope {
                context: scope(&r.state),
                kind: ScopeKind::Work,
                name: "Obra Fictícia Pendências Navegador".into(),
                parent_id: None,
            },
        )
        .await?;
    Ok(created
        .state
        .scopes
        .into_iter()
        .find(|s| s.name == "Obra Fictícia Pendências Navegador")
        .ok_or("fixture scope missing")?
        .id)
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-inbox-ready]')?.dataset.inboxReady==='true'&&document.querySelector('[data-inbox-busy]')?.dataset.inboxBusy==='false';",WAIT).await
}

async fn enter(h: &Harness, browser: &Browser, person: &AccountFixture, path: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser.navigate(&format!("{}{path}", h.app_url)).await?;
    ready(browser).await
}

async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#inbox-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.inbox-page input,.inbox-page select,.inbox-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i),small:[...document.querySelectorAll('.inbox-page button,.inbox-page a.primary-button')].filter(e=>e.getClientRects().length&&e.getBoundingClientRect().height<44).map(e=>e.innerText)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Inbox page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled inbox field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    assert_eq!(report["small"], json!([]), "Small targets: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("inbox-{label}-{width}.png")))
        .await?;
    Ok(report)
}

async fn ictx(h: &Harness, p: &AccountFixture) -> TestResult<InboxContext> {
    let s = h.auth.inbox_context(&p.session).await?.state;
    Ok(InboxContext {
        organization_id: s.organization.ok_or("company")?.id,
        context_version: s.context_version,
    })
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn inbox_works_in_the_browser() -> TestResult {
    let h = Harness::start("inbox-interface").await?;
    let a = account(&h, "admin", true).await?;
    let g = account(&h, "gestor", true).await?;
    let t = account(&h, "aprov", true).await?;
    let r = account(&h, "aprov2", true).await?;
    let v = account(&h, "leitor", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Pendências Navegador").await?;
    for p in [&g, &t, &r, &v] {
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
    for p in [&t, &r] {
        fixture_grant(
            &h,
            &a,
            p,
            &scope_id,
            AccessRole::Approver,
            vec![AccessAction::View, AccessAction::ApproveTechnicalException],
        )
        .await?;
    }
    fixture_grant(
        &h,
        &a,
        &v,
        &scope_id,
        AccessRole::Viewer,
        vec![AccessAction::View],
    )
    .await?;
    // O gestor define uma exigência e pede exceção: os dois aprovadores recebem a cobrança.
    let query = TechnicalQuery {
        scope: Some(scope_id.clone()),
        ..TechnicalQuery::default()
    };
    let tcctx = |s: &str| {
        let s = s.to_owned();
        let h = &h;
        async move {
            let st = h
                .auth
                .technical_context(&s, &TechnicalQuery::default())
                .await?
                .state;
            TestResult::<canteiro_contracts::technical::TechnicalContext>::Ok(
                canteiro_contracts::technical::TechnicalContext {
                    organization_id: st.organization.ok_or("company")?.id,
                    context_version: st.context_version,
                },
            )
        }
    };
    let defined = h
        .auth
        .technical_execute(
            &g.session,
            TechnicalCommand::DefineObligation {
                context: tcctx(&g.session).await?,
                scope_id: scope_id.clone(),
                obligation: ObligationInput {
                    requirement: Some(Requirement::ArtOrRrt),
                    activity: Some(Activity::Execution),
                    gate: Some(Gate::ExecutionStart),
                    origin: Some(Origin::InternalPolicy),
                    source_location: "Política técnica fictícia, item 4.2".into(),
                    ..ObligationInput::default()
                },
            },
            Some(uuid::Uuid::new_v4()),
            &query,
        )
        .await?;
    let obligation = defined
        .state
        .detail
        .ok_or("detail")?
        .obligations
        .into_iter()
        .next()
        .ok_or("obligation")?;
    h.auth.technical_execute(&g.session, TechnicalCommand::RequestException {
        context: tcctx(&g.session).await?,
        scope_id: scope_id.clone(),
        exception: ExceptionInput {
            obligation_id: obligation.id,
            obligation_version: obligation.version,
            basis_kind: Some(BasisKind::PrivateException),
            justification: "A fiscalização desta obra fictícia é feita pela equipe própria do contratante, sem profissional externo.".into(),
            ..ExceptionInput::default()
        },
    }, Some(uuid::Uuid::new_v4()), &query).await?;
    // Entrega pela fila: a tela distingue registrado de comunicado.
    // O banco de desenvolvimento pode ter fila de execuções anteriores: esvazia por lotes.
    let dispatcher = Dispatcher::new(
        OutboxWorker::new(h.database.clone()),
        InternalCourier::new(OutboxWorker::new(h.database.clone())),
        DispatcherConfig::default(),
    );
    for _ in 0..200 {
        let run = dispatcher.run_once().await.map_err(|_| "dispatch")?;
        if run.delivered + run.retrying + run.failed + run.skipped == 0 {
            break;
        }
    }

    // Convite ainda não aceito: acompanhamento não essencial para quem convidou.
    let org = h.auth.organizations_context(&a.session).await?.state;
    let active = org.active.ok_or("company")?.organization;
    h.auth
        .organizations_execute(
            &a.session,
            OrganizationCommand::Invite {
                scope: OrganizationScope {
                    organization_id: active.id,
                    organization_version: active.version,
                    context_version: org.context_version,
                },
                email: format!(
                    "convite-pendente-{}@example.invalid",
                    uuid::Uuid::new_v4().simple()
                ),
                role: OrganizationRole::Member,
                valid_for_hours: 24,
                membership_valid_until: None,
            },
        )
        .await?;
    // Página pública sem sessão: nada da caixa.
    let html = h
        .http
        .get(format!("{}/pendencias", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(
        !html.contains("Exceção técnica aguardando"),
        "SSR leaked inbox data"
    );

    let browser = Browser::start(&h).await?;
    enter(&h, &browser, &t, "/pendencias").await?;
    browser
        .wait(
            "return !!document.querySelector('[data-category=\"approval\"]');",
            WAIT,
        )
        .await?;
    let card = browser.text("[data-category='approval']").await?;
    for expected in [
        "Exceção técnica aguardando sua decisão",
        "Obra Fictícia Pendências Navegador",
        "Essencial",
        "não pediu a exceção",
        "Aviso entregue",
    ] {
        assert!(card.contains(expected), "{expected}: {card}");
    }
    assert!(
        !card.contains("fiscalização desta obra"),
        "justification leaked: {card}"
    );
    let mute = browser
        .execute(
            "return !!document.querySelector('[data-category=\"approval\"] [data-act=\"mute\"]');",
        )
        .await?;
    assert_eq!(mute, json!(false), "essential approval offered mute");
    let destination = browser.execute("return document.querySelector('[data-category=\"approval\"] [data-act=\"open\"]').getAttribute('href');").await?;
    assert_eq!(
        destination,
        json!(format!("/obrigacoes-tecnicas?referencia={scope_id}"))
    );
    let approval = layout(&browser, &h, "approval", 1280).await?;
    layout(&browser, &h, "approval", 360).await?;

    // Link do item: só lê. A versão e a comunicação não mudam ao abrir duas vezes.
    let before = h.auth.inbox_context(&t.session).await?.state;
    let item = before
        .groups
        .iter()
        .flat_map(|g| g.items.iter())
        .find(|i| i.category == "approval")
        .ok_or("item")?
        .clone();
    for _ in 0..2 {
        browser
            .navigate(&format!("{}{}", h.app_url, item.link))
            .await?;
        ready(&browser).await?;
        browser.wait("return !!document.querySelector('#inbox-linked-heading:not([hidden])')&&!document.querySelector('.inbox-linked')?.hidden;", WAIT).await?;
    }
    let after = h.auth.inbox_context(&t.session).await?.state;
    assert_eq!(
        before.groups, after.groups,
        "opening the link changed the item"
    );
    // Link de outro item ou de outra pessoa: indisponível, sem dados.
    browser
        .navigate(&format!(
            "{}/pendencias/{company_id}/{}",
            h.app_url,
            uuid::Uuid::new_v4()
        ))
        .await?;
    ready(&browser).await?;
    browser
        .wait(
            "return !document.getElementById('inbox-linked-missing').hidden;",
            WAIT,
        )
        .await?;
    let missing = browser.text("#inbox-linked-missing").await?;
    assert!(missing.contains("não está disponível"), "{missing}");
    layout(&browser, &h, "link-unavailable", 360).await?;
    let viewer_link = {
        enter(&h, &browser, &v, &item.link).await?;
        browser
            .wait(
                "return !document.getElementById('inbox-linked-missing').hidden;",
                WAIT,
            )
            .await?;
        browser.text(".inbox-page").await?
    };
    assert!(
        !viewer_link.contains("Exceção técnica aguardando"),
        "viewer saw the item: {viewer_link}"
    );
    assert!(
        viewer_link.contains("Nenhuma pendência aberta"),
        "{viewer_link}"
    );

    // Encaminhar: só aparece quem já pode decidir; o item sai da caixa de t.
    enter(&h, &browser, &t, "/pendencias").await?;
    press(&browser, "[data-category='approval'] [data-act='forward']").await?;
    browser
        .wait(
            "return document.activeElement?.id==='inbox-forward-heading';",
            WAIT,
        )
        .await?;
    let choices = browser.execute("return [...document.querySelector('#inbox-forward-to').options].map(o=>o.textContent);").await?;
    let choices = choices
        .as_array()
        .ok_or("choices")?
        .iter()
        .filter_map(|c| c.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(choices.contains(&r.email), "{choices}");
    for absent in [&g.email, &v.email, &a.email] {
        assert!(
            !choices.contains(absent.as_str()),
            "{absent} offered: {choices}"
        );
    }
    // Sem pessoa escolhida: o erro aparece e o foco vai ao campo.
    press(&browser, "#inbox-forward-submit").await?;
    browser
        .wait(
            "return document.activeElement?.id==='inbox-forward-to';",
            WAIT,
        )
        .await?;
    let local = browser.text("#inbox-feedback").await?;
    assert!(local.contains("Escolha a pessoa"), "{local}");
    let forward_form = layout(&browser, &h, "forward", 360).await?;
    let index = browser.execute(&format!("return [...document.querySelector('#inbox-forward-to').options].findIndex(o=>o.textContent==={});", serde_json::to_string(&r.email)?)).await?.as_u64().ok_or("index")?;
    let value = browser
        .execute(&format!(
            "return document.querySelector('#inbox-forward-to').options[{index}].value;"
        ))
        .await?;
    browser
        .choose(
            "#inbox-forward-to",
            usize::try_from(index)?,
            value.as_str().ok_or("value")?,
        )
        .await?;
    press(&browser, "#inbox-forward-submit").await?;
    browser
        .wait(
            "return !document.querySelector('[data-category=\"approval\"]');",
            WAIT,
        )
        .await?;
    let forwarded = browser.text("#inbox-feedback").await?;

    // r recebe o item com quem encaminhou e resolve na tela de origem.
    enter(&h, &browser, &r, "/pendencias").await?;
    browser
        .wait(
            "return !!document.querySelector('[data-category=\"approval\"]');",
            WAIT,
        )
        .await?;
    let received = browser.text("[data-category='approval']").await?;
    assert!(received.contains("Encaminhado por"), "{received}");
    browser
        .tab_to("[data-category='approval'] [data-act='open']")
        .await?;
    browser.key(ENTER).await?;
    browser.wait("return document.querySelector('[data-technical-ready]')?.dataset.technicalReady==='true'&&!!document.getElementById('tc-opened')?.innerText.includes('Obra Fictícia Pendências');", WAIT).await?;

    // Quem convidou: acompanhamentos não essenciais podem ser silenciados.
    enter(&h, &browser, &a, "/pendencias").await?;
    browser
        .wait(
            "return !!document.querySelector('[data-category=\"deadline\"] [data-act=\"mute\"]');",
            WAIT,
        )
        .await?;
    let first = browser
        .execute("return document.querySelector('[data-category=\"deadline\"]').dataset.inboxItem;")
        .await?;
    let first = first.as_str().ok_or("first")?.to_owned();
    press(&browser, &format!("#inbox-item-{first} [data-act='mute']")).await?;
    browser
        .wait(
            &format!(
                "return !!document.querySelector('#inbox-item-{first} [data-act=\"unmute\"]');"
            ),
            WAIT,
        )
        .await?;
    let muted = browser.text("#inbox-feedback").await?;
    // Preferência por categoria: só afeta o que não é essencial.
    browser.tab_to("#inbox-quiet-deadline").await?;
    browser.key(" ").await?;
    ready(&browser).await?;
    browser
        .wait(
            "return document.getElementById('inbox-quiet-deadline').checked===true;",
            WAIT,
        )
        .await?;
    let quiet = browser.text("#inbox-feedback").await?;
    assert_eq!(
        browser
            .execute("return !!document.getElementById('inbox-quiet-approval');")
            .await?,
        json!(false),
        "approval preference has no effect and must not be offered"
    );
    let admin = layout(&browser, &h, "admin", 1280).await?;
    layout(&browser, &h, "admin", 360).await?;

    // Versão antiga: outra aba já mudou o item; a tela avisa e mostra a situação atual.
    let state = h.auth.inbox_context(&a.session).await?.state;
    let current = state
        .groups
        .iter()
        .flat_map(|g| g.items.iter())
        .find(|i| i.id == first)
        .ok_or("muted item")?;
    h.auth
        .inbox_execute(
            &a.session,
            InboxCommand::Unmute {
                context: ictx(&h, &a).await?,
                item_id: first.clone(),
                item_version: current.version,
            },
            Some(uuid::Uuid::new_v4()),
        )
        .await?;
    press(
        &browser,
        &format!("#inbox-item-{first} [data-act='unmute']"),
    )
    .await?;
    browser
        .wait(
            "return document.getElementById('inbox-feedback')?.getAttribute('role')==='alert';",
            WAIT,
        )
        .await?;
    let conflict = browser.text("#inbox-feedback").await?;
    assert!(
        conflict.contains("mudou")
            || conflict.contains("alterad")
            || conflict.contains("atualizad"),
        "{conflict}"
    );
    browser
        .wait(
            &format!("return !!document.querySelector('#inbox-item-{first} [data-act=\"mute\"]');"),
            WAIT,
        )
        .await?;
    let conflict_view = layout(&browser, &h, "conflict", 360).await?;

    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("inbox-interface.json"),
        &json!({"approval":approval,"forward":forward_form,"admin":admin,"conflict":conflict_view,
            "messages":{"local":local,"forwarded":forwarded,"muted":muted,"quiet":quiet,"conflict":conflict,"missing":missing},
            "card":card,"received":received,"logs":logs}),
    )?;
    Ok(())
}
