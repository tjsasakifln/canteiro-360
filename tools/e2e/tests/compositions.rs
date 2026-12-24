//! Issue 17 no navegador: composição montada pela tela com insumo e incidência, prévia
//! calculada pelo servidor, publicação por outra pessoa com cálculo registrado por conjunto,
//! memória por categoria, comparação entre conjuntos, ciclo recusado com o caminho sem
//! perder o que foi digitado e faixa de custo informado sem autores para quem só consulta.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_application::auth::organizations::{CatalogQuery, CompositionQuery};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::catalogs::*;
use canteiro_contracts::compositions::*;
use canteiro_contracts::organizations::*;
use canteiro_domain::catalog::{CatalogCapability, LicenseKind, PayrollRegime};
use canteiro_domain::composition::{ApplyMode, CompositionKind, PriceBasis};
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
    let email = format!(
        "compositions-{label}-{}@example.invalid",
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

const CSV: &str = "codigo;descricao;categoria;unidade;preco_unitario\nSRV-01;Serviço fictício base;servico;m²;100,00\nMAT-01;Cimento fictício;material;kg;0,50\nPED-01;Pedreiro fictício;mao_de_obra;h;20,00\n";

async fn kcontext(h: &Harness, p: &AccountFixture) -> TestResult<CatalogsContext> {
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
async fn krun(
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
async fn ccontext(h: &Harness, p: &AccountFixture) -> TestResult<CompositionsContext> {
    let s = h
        .auth
        .compositions_context(&p.session, &CompositionQuery::default())
        .await?
        .state;
    Ok(CompositionsContext {
        organization_id: s.organization.ok_or("company")?.id,
        context_version: s.context_version,
    })
}
async fn crun(
    h: &Harness,
    p: &AccountFixture,
    command: CompositionCommand,
) -> TestResult<CompositionsResponse> {
    Ok(h.auth
        .compositions_execute(
            &p.session,
            command,
            Some(uuid::Uuid::new_v4()),
            &CompositionQuery::default(),
        )
        .await?)
}
async fn detail(h: &Harness, p: &AccountFixture, id: &str) -> TestResult<CompositionDetail> {
    let q = CompositionQuery {
        composition: Some(id.into()),
        ..CompositionQuery::default()
    };
    Ok(h.auth
        .compositions_context(&p.session, &q)
        .await?
        .state
        .composition
        .ok_or("composition")?)
}
async fn publish(h: &Harness, p: &AccountFixture, id: &str) -> TestResult<CompositionsResponse> {
    let d = detail(h, p, id).await?;
    let r = d
        .revisions
        .iter()
        .find(|r| r.status == "draft")
        .ok_or("draft")?;
    crun(
        h,
        p,
        CompositionCommand::PublishRevision {
            context: ccontext(h, p).await?,
            composition_id: id.into(),
            revision: r.revision,
            expected_version: r.version,
        },
    )
    .await
}
async fn create(
    h: &Harness,
    p: &AccountFixture,
    code: &str,
    edition: &str,
    draft: DraftInput,
) -> TestResult<String> {
    let id = crun(
        h,
        p,
        CompositionCommand::CreateComposition {
            context: ccontext(h, p).await?,
            code: code.into(),
            description: format!("Serviço fictício {code}"),
            unit: "m²".into(),
            kind: Some(CompositionKind::Service),
            edition_id: edition.into(),
        },
    )
    .await?
    .subject
    .ok_or("id")?;
    let d = detail(h, p, &id).await?;
    let r = &d.revisions[0];
    crun(
        h,
        p,
        CompositionCommand::SaveDraft {
            context: ccontext(h, p).await?,
            composition_id: id.clone(),
            revision: r.revision,
            expected_version: r.version,
            draft,
        },
    )
    .await?;
    Ok(id)
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-compositions-ready]')?.dataset.compositionsReady==='true'&&document.querySelector('[data-compositions-busy]')?.dataset.compositionsBusy==='false';",WAIT).await
}
async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}
async fn feedback(browser: &Browser) -> TestResult<String> {
    browser
        .wait(
            "return !document.getElementById('cp-feedback').hidden;",
            WAIT,
        )
        .await?;
    browser.text("#cp-feedback").await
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
async fn open(h: &Harness, browser: &Browser, person: &AccountFixture, query: &str) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":"__Host-canteiro-session","value":person.session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser
        .navigate(&format!("{}/composicoes{query}", h.app_url))
        .await?;
    ready(browser).await
}
async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#cp-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.compositions-page input,.compositions-page select,.compositions-page textarea')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!(e.id&&document.querySelector('label[for=\"'+e.id+'\"]'))||!!e.closest('label')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Composition page overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled composition field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("compositions-{label}-{width}.png")))
        .await?;
    Ok(report)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn compositions_work_in_the_browser() -> TestResult {
    let h = Harness::start("compositions-interface").await?;
    let a = account(&h, "admin", true).await?;
    let p = account(&h, "prep", true).await?;
    let r = account(&h, "rev", true).await?;
    let v = account(&h, "view", false).await?;
    let company_id = company(&h, &a, "Construtora Fictícia Composições Navegador").await?;
    for x in [&p, &r, &v] {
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
        (&v, CatalogCapability::View),
    ] {
        let user_id = people
            .iter()
            .find(|x| x.email == who.email)
            .ok_or("person")?
            .user_id
            .clone();
        krun(
            &h,
            &a,
            CatalogCommand::SetCapability {
                context: kcontext(&h, &a).await?,
                user_id,
                capability,
                granted: true,
                reason: "Equipe fictícia de orçamento".into(),
            },
        )
        .await?;
    }
    let catalog = krun(
        &h,
        &p,
        CatalogCommand::CreateCatalog {
            context: kcontext(&h, &p).await?,
            catalog: CatalogInput {
                name: "Base fictícia de composições".into(),
                source_name: "Levantamento próprio fictício".into(),
                license_kind: Some(LicenseKind::Own),
                ..CatalogInput::default()
            },
        },
    )
    .await?
    .subject
    .ok_or("catalog")?;
    let edition = krun(
        &h,
        &p,
        CatalogCommand::CreateEdition {
            context: kcontext(&h, &p).await?,
            edition: EditionInput {
                catalog_id: catalog.clone(),
                competence: "2026-03".into(),
                uf: "SC".into(),
                municipality_code: String::new(),
                locality_label: String::new(),
                regime: Some(PayrollRegime::NotApplicable),
                source_published_on: String::new(),
            },
        },
    )
    .await?
    .subject
    .ok_or("edition")?;
    let q = CatalogQuery {
        edition: Some(edition.clone()),
        ..CatalogQuery::default()
    };
    let e = h
        .auth
        .catalogs_context(&p.session, &q)
        .await?
        .state
        .edition
        .ok_or("edition")?;
    krun(
        &h,
        &p,
        CatalogCommand::SubmitImport {
            context: kcontext(&h, &p).await?,
            edition_id: edition.clone(),
            edition_version: e.summary.version,
            file_name: "base-ficticia.csv".into(),
            numeric_convention: NumericConvention::PtBr,
            content_base64: base64::engine::general_purpose::STANDARD.encode(CSV),
        },
    )
    .await?;
    let e = h
        .auth
        .catalogs_context(&r.session, &q)
        .await?
        .state
        .edition
        .ok_or("edition")?;
    let i = e.import.ok_or("import")?;
    krun(
        &h,
        &r,
        CatalogCommand::PublishEdition {
            context: kcontext(&h, &r).await?,
            edition_id: edition.clone(),
            edition_version: e.summary.version,
            import_id: i.id,
            import_version: i.version,
            reviewed_content_hash: i.content_hash,
        },
    )
    .await?;
    // Dois conjuntos publicados por outra pessoa: BDI 20% e desconto 10%; BDI 25% sem desconto.
    for (name, bdi, discount) in [
        ("Obra privada fictícia", "20", "10"),
        ("Obra privada fictícia sem desconto", "25", "0"),
    ] {
        let set = crun(
            &h,
            &p,
            CompositionCommand::CreateParameterSet {
                context: ccontext(&h, &p).await?,
                name: name.into(),
                parameters: ParameterInput {
                    base_month: "2026-03".into(),
                    reference_label: "Tabela fictícia própria".into(),
                    reference_salary: "2.200,00".into(),
                    hours_per_month: "220".into(),
                    charges_percent: String::new(),
                    charges_mode: Some(ApplyMode::Incorporated),
                    bdi_percent: bdi.into(),
                    bdi_mode: Some(ApplyMode::Apply),
                    discount_percent: discount.into(),
                    equipment_interest_percent: String::new(),
                },
            },
        )
        .await?
        .subject
        .ok_or("set")?;
        let state = h
            .auth
            .compositions_context(&r.session, &CompositionQuery::default())
            .await?
            .state;
        let rev = state
            .parameter_sets
            .iter()
            .find(|s| s.id == set)
            .ok_or("set")?
            .revisions[0]
            .clone();
        crun(
            &h,
            &r,
            CompositionCommand::PublishParameterRevision {
                context: ccontext(&h, &r).await?,
                set_id: set,
                revision: rev.revision,
                expected_version: rev.version,
            },
        )
        .await?;
    }
    let item = |code: &str, coefficient: &str| ComponentInput {
        kind: Some(ComponentKind::Item),
        item_code: code.into(),
        coefficient: coefficient.into(),
        ..ComponentInput::default()
    };
    let b = create(
        &h,
        &p,
        "B",
        &edition,
        DraftInput {
            edition_id: edition.clone(),
            components: vec![item("SRV-01", "1")],
            ..DraftInput::default()
        },
    )
    .await?;
    publish(&h, &r, &b).await?;
    let n = create(
        &h,
        &p,
        "N",
        &edition,
        DraftInput {
            edition_id: edition.clone(),
            informed: true,
            informed_cost: "50".into(),
            informed_basis: Some(PriceBasis::DirectCost),
            informed_origin: "Cotação fictícia 12 de fornecedor local".into(),
            components: vec![item("SRV-01", "3")],
            ..DraftInput::default()
        },
    )
    .await?;
    publish(&h, &r, &n).await?;

    let html = h
        .http
        .get(format!("{}/composicoes", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Composições") && !html.contains("Serviço fictício B"));

    let browser = Browser::start(&h).await?;
    eprintln!("composições: passo 1");
    // 1. Quem prepara cadastra A pela tela, inclui insumo e incidência de 10% sobre ele.
    open(&h, &browser, &p, "").await?;
    let list = browser.text("#cp-list").await?;
    assert!(
        list.contains("B Serviço fictício B") && list.contains("Custo informado"),
        "{list}"
    );
    browser.click("#cp-list-title ~ details summary").await?;
    browser.fill("#cp-cc-code", "A").await?;
    browser
        .fill("#cp-cc-description", "Serviço fictício A pela tela")
        .await?;
    pick(&browser, "#cp-cc-unit", "m²").await?;
    pick(&browser, "#cp-cc-kind", "service").await?;
    pick(&browser, "#cp-cc-edition", &edition).await?;
    press(&browser, "#cp-cc-submit").await?;
    let created = feedback(&browser).await?;
    browser
        .wait(
            "return !!document.getElementById('cp-editor-title')?.getClientRects().length;",
            WAIT,
        )
        .await?;
    press(&browser, "button[data-add=\"item\"]").await?;
    browser.fill("#cp-row-1-first", "SRV-01").await?;
    browser.fill("#cp-row-1-coef", "1").await?;
    press(&browser, "button[data-add=\"incidence\"]").await?;
    browser.fill("#cp-row-2-first", "10").await?;
    browser.click("#cp-row-2-base-1").await?;
    press(&browser, "#cp-dr-submit").await?;
    let saved = feedback(&browser).await?;
    assert!(saved.contains("2 componentes"), "{saved}");
    browser.wait("return [...document.querySelectorAll('.cp-pu')].some(e=>e.innerText.includes('118,8'));", WAIT).await?;
    let preview = browser.text(".cp-rev").await?;
    assert!(
        preview.contains("Incidência")
            && preview.contains("10,000000")
            && preview.contains("Prévia"),
        "{preview}"
    );
    let draft = layout(&browser, &h, "draft-preview", 360).await?;
    layout(&browser, &h, "draft-preview", 1280).await?;

    eprintln!("composições: passo 2");
    // 2. Quem preparou não vê o botão de publicar; a revisora publica e o cálculo fica registrado.
    let a_id = h
        .auth
        .compositions_context(&p.session, &CompositionQuery::default())
        .await?
        .state
        .compositions
        .into_iter()
        .find(|c| c.code == "A")
        .ok_or("A")?
        .id;
    open(&h, &browser, &r, &format!("?composicao={a_id}")).await?;
    press(&browser, "#cp-publish-1").await?;
    let published = feedback(&browser).await?;
    assert!(
        published.contains("PU R$ 118,800000") && published.contains("PU R$ 137,500000"),
        "{published}"
    );
    browser
        .wait(
            "return document.querySelector('.cp-price')?.dataset.recorded==='true';",
            WAIT,
        )
        .await?;
    let recorded = browser.text(".cp-rev").await?;
    assert!(
        recorded.contains("Cálculo registrado") && recorded.contains("Serviço: subtotal"),
        "{recorded}"
    );
    let comparison = browser.text("#cp-comparison").await?;
    let memory = layout(&browser, &h, "published", 360).await?;
    layout(&browser, &h, "published", 1280).await?;

    eprintln!("composições: passo 3");
    // 3. B passa a usar A, que já usa B? Não: A usa nada de B; quem prepara cria nova revisão
    //    de B com A e depois tenta pôr B dentro de A. O ciclo é recusado com o caminho.
    open(&h, &browser, &p, &format!("?composicao={b}")).await?;
    press(&browser, "#cp-derive").await?;
    feedback(&browser).await?;
    press(&browser, "button[data-add=\"child\"]").await?;
    browser.fill("#cp-row-2-first", "A").await?;
    browser.fill("#cp-row-2-coef", "1").await?;
    press(&browser, "#cp-dr-submit").await?;
    feedback(&browser).await?;
    open(&h, &browser, &p, &format!("?composicao={a_id}")).await?;
    press(&browser, "#cp-derive").await?;
    feedback(&browser).await?;
    press(&browser, "button[data-add=\"child\"]").await?;
    browser.fill("#cp-row-3-first", "B").await?;
    browser.fill("#cp-row-3-coef", "1").await?;
    press(&browser, "#cp-dr-submit").await?;
    let cycle = feedback(&browser).await?;
    assert!(
        cycle.contains("A → B → A") && !cycle.contains("composition_"),
        "{cycle}"
    );
    assert_eq!(
        browser.property("#cp-row-3-first", "value").await?,
        "B",
        "{cycle}"
    );
    let refused = layout(&browser, &h, "cycle", 360).await?;
    layout(&browser, &h, "cycle", 1280).await?;

    eprintln!("composições: passo 4");
    // 4. Custo informado: a faixa mostra valor, base e origem; quem só consulta não vê autores.
    open(&h, &browser, &v, &format!("?composicao={n}")).await?;
    let band = browser.text(".cp-rev .cp-informed").await?;
    assert!(
        band.contains("Cotação fictícia 12") && band.contains("custo direto"),
        "{band}"
    );
    let rev_text = browser.text(".cp-rev").await?;
    assert!(
        !rev_text.contains("@example.invalid") && rev_text.contains("não somado"),
        "{rev_text}"
    );
    let informed = layout(&browser, &h, "informed", 360).await?;
    layout(&browser, &h, "informed", 1280).await?;

    eprintln!("composições: passo 5");
    // 5. Revisão 017, I-4 (ORC18): quem prepara cria pela tela a revisão 2 do conjunto com
    //    BDI 30%; antes de publicar, o efeito aparece no conjunto e na composição.
    let set_id = h
        .auth
        .compositions_context(&p.session, &CompositionQuery::default())
        .await?
        .state
        .parameter_sets
        .into_iter()
        .find(|s| s.name == "Obra privada fictícia")
        .ok_or("set")?
        .id;
    open(&h, &browser, &p, "").await?;
    press(
        &browser,
        "button[aria-label=\"Nova revisão de Obra privada fictícia\"]",
    )
    .await?;
    feedback(&browser).await?;
    browser
        .wait("return !!document.querySelector('li[data-set=\"Obra privada fictícia\"] .cp-revision[data-status=\"draft\"]');", WAIT)
        .await?;
    press(
        &browser,
        "li[data-set=\"Obra privada fictícia\"] .cp-revision[data-status=\"draft\"] .form-actions .secondary-button",
    )
    .await?;
    browser.fill("#cp-ed-bdi", "30").await?;
    press(&browser, "#cp-ed-submit").await?;
    let draft_saved = feedback(&browser).await?;
    let effects_selector = format!("#cp-effects-{set_id}");
    browser
        .wait(
            &format!(
                "return (document.querySelector({})?.innerText||'').includes('128,7');",
                serde_json::to_string(&effects_selector)?
            ),
            WAIT,
        )
        .await?;
    let effects = browser.text(&effects_selector).await?;
    assert!(
        effects.contains("118,800000")
            && effects.contains("128,700000")
            && effects.contains("9,900000"),
        "{effects}"
    );
    let set_draft = layout(&browser, &h, "set-draft-effects", 360).await?;
    layout(&browser, &h, "set-draft-effects", 1280).await?;
    open(&h, &browser, &v, &format!("?composicao={a_id}")).await?;
    let draft_comparison = browser.text("#cp-draft-comparison-1").await?;
    assert!(
        draft_comparison.contains("118,800000") && draft_comparison.contains("128,700000"),
        "{draft_comparison}"
    );
    let detail_text = browser
        .text("#cp-detail-title ~ p.history-meta")
        .await
        .unwrap_or_default();
    let draft_view = layout(&browser, &h, "draft-comparison", 360).await?;
    layout(&browser, &h, "draft-comparison", 1280).await?;
    let logs = browser.logs().await?;
    browser.close().await?;
    write_json(
        &h.evidence.join("compositions-interface.json"),
        &json!({"draft":draft,"memory":memory,"refused":refused,"informed":informed,
        "messages":{"created":created,"saved":saved,"published":published,"cycle":cycle},
        "list":list,"preview":preview,"recorded":recorded,"comparison":comparison,"band":band,
        "draft_saved":draft_saved,"effects":effects,"set_draft":set_draft,
        "draft_comparison":draft_comparison,"draft_view":draft_view,"detail":detail_text,"logs":logs}),
    )?;
    Ok(())
}
