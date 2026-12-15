#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::{history::*, organizations::*};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{Browser, ENTER, HOME, Harness, TestResult, write_json};

const WAIT: Duration = Duration::from_secs(30);

struct AccountFixture {
    email: String,
    password: String,
    secret: Option<String>,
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
    let email = format!("history-{label}-{}@example.invalid", nonce.to_lowercase());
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
    let mut secret = None;
    if mfa {
        result = h
            .auth
            .execute(
                &result.session_token,
                AuthCommand::StartMfa {
                    password: password.clone(),
                },
                &email,
            )
            .await?;
        let setup = result
            .mfa_setup
            .clone()
            .ok_or("Missing MFA enrollment fixture")?;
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
        secret = Some(setup);
    }
    Ok(AccountFixture {
        email,
        password,
        secret,
        session: result.session_token,
    })
}

/// Segunda sessão da mesma pessoa, como em outro aparelho. O código de verificação
/// não pode repetir o intervalo já usado, então espera o próximo.
async fn second_session(h: &Harness, person: &AccountFixture) -> TestResult<String> {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() % 30;
    tokio::time::sleep(Duration::from_secs(31 - elapsed)).await;
    let start = h.auth.context(None).await?;
    let login = h
        .auth
        .execute(
            &start.session_token,
            AuthCommand::Login {
                email: person.email.clone(),
                password: person.password.clone(),
            },
            &person.email,
        )
        .await?;
    let verified = h
        .auth
        .execute(
            &login.session_token,
            AuthCommand::VerifyMfa {
                code: totp(person.secret.as_deref().ok_or("MFA fixture missing")?)?,
            },
            &person.email,
        )
        .await?;
    Ok(verified.session_token)
}

async fn select(h: &Harness, session: &str, id: &str) -> TestResult {
    let state = h.auth.organizations_context(session).await?.state;
    h.auth
        .organizations_execute(
            session,
            OrganizationCommand::Select {
                organization_id: id.into(),
                expected_context_version: state.context_version,
            },
        )
        .await?;
    Ok(())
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
    select(h, &owner.session, &id).await?;
    Ok(id)
}

fn scope(state: &OrganizationState) -> TestResult<OrganizationScope> {
    let org = &state
        .active
        .as_ref()
        .ok_or("company not selected")?
        .organization;
    Ok(OrganizationScope {
        organization_id: org.id.clone(),
        organization_version: org.version,
        context_version: state.context_version,
    })
}

async fn join(
    h: &Harness,
    owner: &AccountFixture,
    person: &AccountFixture,
    id: &str,
    role: OrganizationRole,
) -> TestResult {
    let state = h.auth.organizations_context(&owner.session).await?.state;
    let invitation = h
        .auth
        .organizations_execute(
            &owner.session,
            OrganizationCommand::Invite {
                scope: scope(&state)?,
                email: person.email.clone(),
                role,
                valid_for_hours: 24,
                membership_valid_until: None,
            },
        )
        .await?;
    h.auth
        .organizations_execute(
            &person.session,
            OrganizationCommand::AcceptInvitation {
                token: invitation
                    .invitation_code
                    .ok_or("fixture invitation missing")?,
            },
        )
        .await?;
    select(h, &person.session, id).await
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-history-ready]')?.dataset.historyReady==='true'&&document.querySelector('[data-history-busy]')?.dataset.historyBusy==='false';",WAIT).await
}

async fn cookie(browser: &Browser, session: &str) -> TestResult {
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    Ok(())
}

async fn enter(h: &Harness, browser: &Browser, session: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    cookie(browser, session).await?;
    browser
        .navigate(&format!("{}/historico", h.app_url))
        .await?;
    ready(browser).await
}

async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser.text("#history-feedback").await
}

async fn layout(
    browser: &Browser,
    h: &Harness,
    label: &str,
    width: u32,
    anchor: &str,
) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#history-title").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.history-page input,.history-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!document.querySelector('label[for=\"'+e.id+'\"]')}))};").await?;
    assert!(
        report["scroll"].as_u64().unwrap() <= report["width"].as_u64().unwrap(),
        "History overflow at {width}"
    );
    assert!(
        report["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled history field"
    );
    browser
        .full_screenshot(&h.evidence.join(format!("history-{label}-{width}.png")))
        .await?;
    let _ = anchor;
    Ok(report)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn protected_edit_conflict_comparison_and_chronological_history_work_in_the_browser()
-> TestResult {
    let h = Harness::start("history-interface").await?;
    let owner = account(&h, "owner", true).await?;
    let second = account(&h, "second", true).await?;
    let member = account(&h, "member", false).await?;
    let id = company(&h, &owner, "Construtora Fictícia Histórico").await?;
    join(&h, &owner, &second, &id, OrganizationRole::Administrator).await?;
    join(&h, &owner, &member, &id, OrganizationRole::Member).await?;
    // Alteração de vínculo gera um aviso na saída transacional, ainda sem consumidor.
    let state = h.auth.organizations_context(&owner.session).await?.state;
    let target = state
        .active
        .as_ref()
        .ok_or("company not selected")?
        .members
        .iter()
        .find(|m| m.email == member.email)
        .ok_or("member fixture missing")?
        .clone();
    h.auth
        .organizations_execute(
            &owner.session,
            OrganizationCommand::ChangeMember {
                scope: scope(&state)?,
                user_id: target.id,
                member_version: target.version,
                role: OrganizationRole::Member,
                valid_until: Some("2090-01-01T00:00:00Z".into()),
            },
        )
        .await?;
    // A mesma pessoa terá outra sessão, como em outro aparelho, para retomar depois da queda.
    let owner_again = second_session(&h, &owner).await?;
    select(&h, &owner_again, &id).await?;

    let html = h
        .http
        .get(format!("{}/historico", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Histórico da empresa") && !html.contains(&owner.email));

    let browser = Browser::start(&h).await?;
    let colleague = Browser::start(&h).await?;
    enter(&h, &browser, &owner.session).await?;
    // A cadeia não é percorrida a cada leitura; a conferência é pedida pela pessoa.
    assert_eq!(
        browser
            .execute("return document.querySelector('#history-chain').hidden&&!document.querySelector('#history-chain-pending').hidden;")
            .await?,
        true
    );
    press(&browser, "#history-verify").await?;
    browser
        .wait(
            "return !document.querySelector('#history-chain').hidden;",
            WAIT,
        )
        .await?;
    assert_eq!(
        browser.attribute("#history-chain", "data-intact").await?,
        "true"
    );
    assert!(
        browser
            .execute("return document.querySelector('#history-chain-pending').hidden;")
            .await?
            == true
    );
    let base_version: i64 = browser.text("#history-version").await?.trim().parse()?;
    press(&browser, "#history-edit").await?;
    browser
        .wait("return !!document.querySelector('#history-name');", WAIT)
        .await?;
    assert_eq!(
        browser.property("#history-name", "value").await?,
        "Construtora Fictícia Histórico"
    );
    browser
        .fill("#history-name", "Construtora Fictícia Norte")
        .await?;
    browser
        .fill("#history-reason", "Nome comercial fictício revisado")
        .await?;

    // A colega vê quem está editando e não consegue reservar ao mesmo tempo.
    enter(&h, &colleague, &second.session).await?;
    assert!(
        colleague
            .text("#history-allocation")
            .await?
            .contains(&owner.email)
    );
    assert!(!colleague.enabled("#history-edit").await?);
    let busy = h
        .auth
        .history_execute(
            &second.session,
            HistoryCommand::StartEdit {
                context: context(&h.auth.history_context(&second.session, None, false).await?),
            },
            None,
        )
        .await;
    assert_eq!(
        busy.err()
            .ok_or("allocation was not exclusive")?
            .error
            .code(),
        "edit_allocated"
    );

    // Queda da sessão do navegador: a reserva deixa de valer e a colega assume e salva.
    let sessions = h.auth.context(Some(&owner_again)).await?.context.sessions;
    let dropped = sessions
        .iter()
        .find(|s| !s.current)
        .ok_or("browser session missing")?
        .id
        .clone();
    h.auth
        .execute(
            &owner_again,
            AuthCommand::RevokeSession {
                session_id: dropped,
            },
            &owner.email,
        )
        .await?;
    let started = h
        .auth
        .history_execute(
            &second.session,
            HistoryCommand::StartEdit {
                context: context(&h.auth.history_context(&second.session, None, false).await?),
            },
            None,
        )
        .await
        .map_err(|e| e.error)?;
    let lease = started
        .state
        .allocation
        .and_then(|a| a.lease_id)
        .ok_or("takeover failed")?;
    let saved = h
        .auth
        .history_execute(
            &second.session,
            HistoryCommand::SaveOrganization {
                context: context(&h.auth.history_context(&second.session, None, false).await?),
                lease_id: lease,
                expected_version: base_version,
                name: "Construtora Fictícia Sul".into(),
                reason: "Nome fictício conforme contrato social".into(),
            },
            None,
        )
        .await
        .map_err(|e| e.error)?;
    let saved_version = saved.state.record.as_ref().ok_or("record missing")?.version;
    assert_eq!(saved_version, base_version + 1);

    // A pessoa entra de novo (nova sessão) com o rascunho ainda na aba.
    cookie(&browser, &owner_again).await?;
    // A primeira tentativa pode ser recusada pela troca de sessão (proteção e contexto);
    // a tela atualiza o acesso, mantém o rascunho e a seguinte mostra a reserva perdida.
    let reopen_visible = "return !!document.querySelector('#history-reopen')&&!document.querySelector('#history-reopen').closest('[hidden]');";
    let mut refusals = vec![];
    for _ in 0..3 {
        press(&browser, "#history-save").await?;
        refusals.push(feedback(&browser).await?);
        if browser.execute(reopen_visible).await? == true {
            break;
        }
    }
    assert_eq!(browser.execute(reopen_visible).await?, true, "{refusals:?}");
    assert_eq!(
        browser.property("#history-name", "value").await?,
        "Construtora Fictícia Norte"
    );
    press(&browser, "#history-reopen").await?;
    press(&browser, "#history-save").await?;
    browser
        .wait(
            "return !!document.querySelector('#history-conflict');",
            WAIT,
        )
        .await?;
    let conflict = browser.text("#history-conflict").await?;
    assert!(conflict.contains(&second.email));
    assert!(conflict.contains("Construtora Fictícia Sul"));
    assert!(conflict.contains("Construtora Fictícia Norte"));
    assert!(conflict.contains("Construtora Fictícia Histórico"));
    assert!(conflict.contains("Valores diferentes"));
    assert!(conflict.contains("Nada do seu rascunho foi gravado"));
    assert_eq!(
        browser.property("#history-reason", "value").await?,
        "Nome comercial fictício revisado"
    );
    assert_eq!(
        browser
            .execute("return document.activeElement?.id;")
            .await?,
        "history-conflict-title"
    );
    let mut layouts = vec![];
    for width in [360, 1280] {
        layouts.push(layout(&browser, &h, "conflict", width, "#history-conflict").await?);
    }
    // Salvar sem decidir é recusado localmente, sem enviar nada.
    browser.click("#history-save").await?;
    assert!(feedback(&browser).await?.contains("escolha abaixo"));
    press(&browser, "#history-keep").await?;
    assert!(
        browser
            .text("#history-draft-base")
            .await?
            .contains(&format!("versão {saved_version}"))
    );
    press(&browser, "#history-save").await?;
    browser
        .wait(
            "return document.querySelector('#history-saved-name')?.textContent==='Construtora Fictícia Norte';",
            WAIT,
        )
        .await?;
    assert!(
        feedback(&browser)
            .await?
            .contains(&format!("versão {}", saved_version + 1))
    );
    let report = browser.text("#history-events").await?;
    assert!(report.contains("Nome da empresa alterado"));
    assert!(report.contains("Nome comercial fictício revisado"));
    assert!(report.contains(&format!(
        "Versão {saved_version} para {}",
        saved_version + 1
    )));
    assert!(report.contains("Construtora Fictícia Sul para Construtora Fictícia Norte"));
    let sequences = browser
        .execute("return [...document.querySelectorAll('#history-events [data-sequence]')].map(e=>Number(e.dataset.sequence));")
        .await?;
    let sequences: Vec<i64> = serde_json::from_value(sequences)?;
    assert!(sequences.windows(2).all(|w| w[1] == w[0] + 1));
    assert!(
        browser
            .text("#history-communications")
            .await?
            .contains("Aguardando envio")
    );
    for width in [360, 1280] {
        layouts.push(
            layout(
                &browser,
                &h,
                "administrator",
                width,
                "#history-report-title",
            )
            .await?,
        );
    }

    // Quem não administra não vê edição nem comunicações e não acessa a exportação completa.
    enter(&h, &colleague, &member.session).await?;
    assert_eq!(
        colleague
            .execute("return !document.querySelector('#history-edit')?.offsetParent&&!document.querySelector('#history-communications')&&!document.querySelector('#history-chain:not([hidden])')&&!document.querySelector('#history-chain-pending:not([hidden])');")
            .await?,
        true
    );
    for width in [360, 1280] {
        layouts.push(layout(&colleague, &h, "member", width, "#history-report-title").await?);
    }
    let storage = browser.execute("return {local:Object.keys(localStorage),session:Object.keys(sessionStorage),url:location.pathname+location.search};").await?;
    assert!(
        storage["local"].as_array().unwrap().is_empty()
            && storage["session"].as_array().unwrap().is_empty()
    );
    assert_eq!(storage["url"], "/historico");
    for b in [&browser, &colleague] {
        let logs = b.logs().await?;
        assert!(!logs.to_string().contains("panicked") && !logs.to_string().contains("Hydration"));
    }
    write_json(
        &h.evidence.join("history-interface.json"),
        &json!({"status":"passed","environment":h.environment,"layouts":layouts,"scenarios":["public SSR without private data","exclusive edit allocation shown to colleague","session drop releases allocation to another administrator","old reservation refused with draft preserved","reopen keeps draft and original base version","conflict comparison names saved version author and keeps draft","local refusal before deciding the conflict","keep draft over saved version and save","chronological gapless report with versions, reason and changes","pending communication visible to administrator","chain verified only on request","member sees no edit, communications or chain","no private browser storage"]}),
    )?;
    browser.close().await?;
    colleague.close().await?;
    Ok(())
}

fn context(response: &HistoryResponse) -> HistoryContext {
    HistoryContext {
        organization_id: response
            .state
            .organization
            .as_ref()
            .map(|o| o.id.clone())
            .unwrap_or_default(),
        context_version: response.state.context_version,
    }
}
