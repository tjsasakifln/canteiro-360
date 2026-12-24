//! Issue 16 no navegador: arquivo com problemas listados por linha e nada consultável,
//! arquivo corrigido pronto para revisão, disponibilização por outra pessoa com origem,
//! mês de referência e aviso de desatualizada, comparação entre duas edições escolhidas e
//! conflito quando a importação mudou enquanto a tela estava aberta.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::CatalogQuery;
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::catalogs::*;
use canteiro_contracts::organizations::*;
use canteiro_domain::catalog::{CatalogCapability, LicenseKind, PayrollRegime};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::path::Path;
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
    let email = format!("catalogs-{label}-{}@example.invalid", nonce.to_lowercase());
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

const HEAD: &str = "codigo;descricao;categoria;unidade;preco_unitario\n";

async fn context(h: &Harness, p: &AccountFixture) -> TestResult<CatalogsContext> {
    let s = h
        .auth
        .catalogs_context(&p.session, &CatalogQuery::default())
        .await?
        .state;
    Ok(CatalogsContext {
        organization_id: s.organization.ok_or("company")?.id,
        context_version: s.context_version,
    })
}

async fn run(
    h: &Harness,
    p: &AccountFixture,
    command: CatalogCommand,
) -> TestResult<CatalogsResponse> {
    Ok(h.auth
        .catalogs_execute(
            &p.session,
            command,
            Some(uuid::Uuid::new_v4()),
            &CatalogQuery::default(),
        )
        .await?)
}

async fn edition(h: &Harness, p: &AccountFixture, id: &str) -> TestResult<EditionDetail> {
    let q = CatalogQuery {
        edition: Some(id.into()),
        ..CatalogQuery::default()
    };
    Ok(h.auth
        .catalogs_context(&p.session, &q)
        .await?
        .state
        .edition
        .ok_or("edition")?)
}

async fn new_edition(
    h: &Harness,
    p: &AccountFixture,
    catalog: &str,
    competence: &str,
) -> TestResult<String> {
    let r = run(
        h,
        p,
        CatalogCommand::CreateEdition {
            context: context(h, p).await?,
            edition: EditionInput {
                catalog_id: catalog.into(),
                competence: competence.into(),
                uf: "SC".into(),
                municipality_code: "4299001".into(),
                locality_label: String::new(),
                regime: Some(PayrollRegime::WithoutPayrollRelief),
                source_published_on: String::new(),
            },
        },
    )
    .await?;
    Ok(r.subject.ok_or("edition id")?)
}

async fn submit(
    h: &Harness,
    p: &AccountFixture,
    id: &str,
    csv: &str,
) -> TestResult<CatalogsResponse> {
    let e = edition(h, p, id).await?;
    run(
        h,
        p,
        CatalogCommand::SubmitImport {
            context: context(h, p).await?,
            edition_id: id.into(),
            edition_version: e.summary.version,
            file_name: "base-ficticia.csv".into(),
            numeric_convention: NumericConvention::PtBr,
            content_base64: base64::engine::general_purpose::STANDARD.encode(csv),
        },
    )
    .await
}

async fn publish(h: &Harness, p: &AccountFixture, id: &str) -> TestResult<CatalogsResponse> {
    let e = edition(h, p, id).await?;
    let i = e.import.ok_or("import")?;
    run(
        h,
        p,
        CatalogCommand::PublishEdition {
            context: context(h, p).await?,
            edition_id: id.into(),
            edition_version: e.summary.version,
            import_id: i.id,
            import_version: i.version,
            reviewed_content_hash: i.content_hash,
        },
    )
    .await
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-catalogs-ready]')?.dataset.catalogsReady==='true'&&document.querySelector('[data-catalogs-busy]')?.dataset.catalogsBusy==='false';",WAIT).await
}

async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('ct-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#ct-feedback").await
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

/// Escolhe o arquivo pelo campo do formulário, como a pessoa faria pelo seletor.
async fn choose_file(browser: &Browser, path: &Path) -> TestResult {
    let id = browser.element("#ct-imp-file").await?;
    browser
        .post(
            &format!("element/{id}/value"),
            json!({"text":path.to_string_lossy()}),
        )
        .await?;
    Ok(())
}

async fn open(h: &Harness, browser: &Browser, person: &AccountFixture, query: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser
        .navigate(&format!("{}/catalogos{query}", h.app_url))
        .await?;
    ready(browser).await
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#ct-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.catalogs-page input,.catalogs-page select,.catalogs-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i),cellsOut:[...document.querySelectorAll('#ct-diff td,#ct-preview td')].filter(e=>e.getClientRects().length&&e.getBoundingClientRect().right>innerWidth+1).map(e=>e.dataset.label||e.innerText.slice(0,20)),hashText:document.body.innerText.includes('Hash')};").await?;
    // Revisão 016, M7: a comparação cabe na largura (cartões no celular); M5: sem "Hash".
    assert_eq!(
        report["cellsOut"],
        json!([]),
        "Comparison cells cut at {width}: {report}"
    );
    assert_eq!(
        report["hashText"],
        json!(false),
        "Technical hash label shown: {report}"
    );
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Catalog page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled catalog field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("catalogs-{label}-{width}.png")))
        .await?;
    Ok(report)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn cost_catalogs_work_in_the_browser() -> TestResult {
    let h = Harness::start("catalogs-interface").await?;
    let a = account(&h, "admin", true).await?;
    let p = account(&h, "prep", true).await?;
    let r = account(&h, "rev", true).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Catálogos Navegador").await?;
    for x in [&p, &r] {
        join(&h, &a, x, &company_id).await?;
    }
    let people = h
        .auth
        .catalogs_context(&a.session, &CatalogQuery::default())
        .await?
        .state
        .people;
    for (who, capability) in [
        (&p, CatalogCapability::Manage),
        (&r, CatalogCapability::Review),
    ] {
        let user_id = people
            .iter()
            .find(|x| x.email == who.email)
            .ok_or("person")?
            .user_id
            .clone();
        run(
            &h,
            &a,
            CatalogCommand::SetCapability {
                context: context(&h, &a).await?,
                user_id,
                capability,
                granted: true,
                reason: "Equipe fictícia de orçamento".into(),
            },
        )
        .await?;
    }
    let created = run(
        &h,
        &p,
        CatalogCommand::CreateCatalog {
            context: context(&h, &p).await?,
            catalog: CatalogInput {
                name: "Base fictícia de insumos".into(),
                source_name: "Levantamento próprio fictício".into(),
                license_kind: Some(LicenseKind::Own),
                ..CatalogInput::default()
            },
        },
    )
    .await?;
    let catalog = created.subject.ok_or("catalog id")?;
    // Edição de 2021 já disponível: o preço continua de 2021, com aviso de desatualizada.
    let old = new_edition(&h, &p, &catalog, "2021-03").await?;
    submit(&h, &p, &old, &format!("{HEAD}CIM-001;Cimento fictício;material;kg;0,85\nPED-01;Pedreiro fictício;mao_de_obra;h;25,40\n")).await?;
    publish(&h, &r, &old).await?;
    let new = new_edition(&h, &p, &catalog, "2026-11").await?;

    let files = h.evidence.join("catalog-files");
    std::fs::create_dir_all(&files)?;
    let wrong = files.join("base-com-problemas.csv");
    std::fs::write(
        &wrong,
        format!(
            "{HEAD}CIM-001;Cimento fictício;material;kg;0\nPED-01;Pedreiro fictício;mao_de_obra;m2;27,10\nPED-01;Pedreiro fictício repetido;mao_de_obra;h;27,10\n"
        ),
    )?;
    let right = files.join("base-corrigida.csv");
    std::fs::write(
        &right,
        format!(
            "{HEAD}CIM-001;Cimento fictício;material;kg;0,95\nPED-01;Pedreiro fictício;mao_de_obra;h;27,10\nARE-01;Areia fictícia;material;m³;\n"
        ),
    )?;

    // A página pública não revela dados antes da sessão.
    let html = h
        .http
        .get(format!("{}/catalogos", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Catálogos") && !html.contains("Base fictícia de insumos"));

    let browser = Browser::start(&h).await?;
    // 1. Quem prepara envia arquivo com problemas: lista por linha, nada consultável.
    open(&h, &browser, &p, &format!("?edicao={new}")).await?;
    browser
        .wait("return !!document.getElementById('ct-imp-file');", WAIT)
        .await?;
    let origin_new = browser.text("#ct-origin").await?;
    assert!(
        origin_new.contains("11/2026") && origin_new.contains("SC"),
        "{origin_new}"
    );
    choose_file(&browser, &wrong).await?;
    press(&browser, "#ct-imp-submit").await?;
    let missing = feedback(&browser).await?;
    assert!(missing.contains("como os números"), "{missing}");
    pick(&browser, "#ct-imp-convention", "pt_br").await?;
    press(&browser, "#ct-imp-submit").await?;
    let problems_message = feedback(&browser).await?;
    browser
        .wait(
            "return document.getElementById('ct-import')?.dataset.status==='invalid';",
            WAIT,
        )
        .await?;
    let problems = browser.text("#ct-problems").await?;
    assert!(
        problems.contains("Linha 2") && problems.contains("zero"),
        "{problems}"
    );
    assert!(
        problems.contains("O código PED-01 aparece 2 vezes no arquivo (linhas 3 e 4)."),
        "{problems}"
    );
    assert!(browser.execute("return !document.getElementById('ct-publish')||!document.getElementById('ct-publish').getClientRects().length;").await? == true);
    let invalid = layout(&browser, &h, "import-problems", 360).await?;
    layout(&browser, &h, "import-problems", 1280).await?;

    // 2. Descarta com motivo e envia o arquivo corrigido: pronto para outra pessoa revisar.
    press(&browser, "#ct-discard").await?;
    browser
        .wait("return document.activeElement?.id==='ct-act-reason';", WAIT)
        .await?;
    browser
        .fill("#ct-act-reason", "Preço zero e unidade errada no arquivo")
        .await?;
    press(&browser, "#ct-act-submit").await?;
    let discarded = feedback(&browser).await?;
    browser
        .wait("return !!document.getElementById('ct-imp-file');", WAIT)
        .await?;
    choose_file(&browser, &right).await?;
    pick(&browser, "#ct-imp-convention", "pt_br").await?;
    press(&browser, "#ct-imp-submit").await?;
    let checked = feedback(&browser).await?;
    assert!(checked.contains("3 itens sem problema"), "{checked}");
    browser
        .wait(
            "return document.getElementById('ct-import')?.dataset.status==='ready';",
            WAIT,
        )
        .await?;
    let block = browser.text("#ct-publish-block").await.unwrap_or_default();

    // 3. Conflito: a importação muda enquanto a tela do revisor está aberta.
    open(&h, &browser, &r, &format!("?edicao={new}")).await?;
    browser
        .wait(
            "return document.getElementById('ct-import')?.dataset.status==='ready';",
            WAIT,
        )
        .await?;
    let preview = browser.text("#ct-import").await?;
    assert!(
        preview.contains("CIM-001") && preview.contains("0,85"),
        "{preview}"
    );
    let stale = edition(&h, &p, &new).await?.import.ok_or("import")?;
    run(
        &h,
        &p,
        CatalogCommand::DiscardImport {
            context: context(&h, &p).await?,
            import_id: stale.id,
            import_version: stale.version,
            reason: "Revisão do preço do cimento".into(),
        },
    )
    .await?;
    submit(&h, &p, &new, &format!("{HEAD}CIM-001;Cimento fictício;material;kg;0,97\nPED-01;Pedreiro fictício;mao_de_obra;h;27,10\nARE-01;Areia fictícia;material;m³;\n")).await?;
    browser.click("#ct-pub-reviewed").await?;
    press(&browser, "#ct-publish").await?;
    let conflict = feedback(&browser).await?;
    assert!(
        !conflict.contains("catalog_") && !conflict.contains("Error"),
        "{conflict}"
    );
    browser
        .wait(
            "return document.getElementById('ct-import')?.innerText.includes('0,97');",
            WAIT,
        )
        .await?;
    assert_eq!(
        browser.property("#ct-pub-reviewed", "checked").await?,
        false,
        "{conflict}"
    );
    let conflicted = layout(&browser, &h, "conflict", 360).await?;
    layout(&browser, &h, "conflict", 1280).await?;

    // 4. O revisor confere de novo e disponibiliza; os itens aparecem com a origem.
    browser.click("#ct-pub-reviewed").await?;
    press(&browser, "#ct-publish").await?;
    let published = feedback(&browser).await?;
    browser
        .wait(
            "return !!document.getElementById('ct-items')?.innerText.includes('CIM-001');",
            WAIT,
        )
        .await?;
    let items = browser.text("#ct-items").await?;
    assert!(
        items.contains("0,970000") || items.contains("0,97"),
        "{items}"
    );
    let freshness_new = browser.text("#ct-freshness").await?;
    let edition_view = layout(&browser, &h, "edition-published", 360).await?;
    layout(&browser, &h, "edition-published", 1280).await?;

    // 5. A edição de 2021 continua de 2021, avisada como desatualizada.
    open(&h, &browser, &r, &format!("?edicao={old}")).await?;
    browser
        .wait(
            "return !!document.getElementById('ct-items')?.innerText.includes('CIM-001');",
            WAIT,
        )
        .await?;
    let freshness_old = browser.text("#ct-freshness").await?;
    assert!(freshness_old.contains("03/2021"), "{freshness_old}");
    let items_old = browser.text("#ct-items").await?;
    assert!(items_old.contains("0,85"), "{items_old}");

    // 6. Comparação entre as duas edições escolhidas explicitamente.
    open(&h, &browser, &r, &format!("?catalogo={catalog}")).await?;
    pick(&browser, "#ct-cmp-from", &old).await?;
    pick(&browser, "#ct-cmp-to", &new).await?;
    press(&browser, "#ct-cmp-submit").await?;
    browser
        .wait(
            "return !!document.getElementById('ct-diff')?.innerText.includes('CIM-001');",
            WAIT,
        )
        .await?;
    let diff = browser.text("#ct-diff").await?;
    assert!(diff.contains("ARE-01") && diff.contains("PED-01"), "{diff}");
    let compared = layout(&browser, &h, "comparison", 360).await?;
    layout(&browser, &h, "comparison", 1280).await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("catalogs-interface.json"),
        &json!({"invalid":invalid,"conflicted":conflicted,"edition":edition_view,"compared":compared,
            "messages":{"missing":missing,"problems":problems_message,"discarded":discarded,"checked":checked,
                "block":block,"conflict":conflict,"published":published},
            "origin_new":origin_new,"problems":problems,"preview":preview,"items":items,"freshness_new":freshness_new,
            "freshness_old":freshness_old,"diff":diff,"logs":logs}),
    )?;
    Ok(())
}
