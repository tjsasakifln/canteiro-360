//! Issue 10 no navegador: envio com progresso, recusa que mantém os campos,
//! nova versão preservando a anterior, prévia somente de imagem e arquivos
//! servidos sem execução no domínio da aplicação.
#[allow(dead_code)]
mod support;

use base64::Engine;
use canteiro_contracts::access::{AccessAction, AccessCommand, AccessRole, ScopeKind};
use canteiro_contracts::auth::AuthCommand;
use canteiro_contracts::documents::DocumentsResponse;
use canteiro_contracts::organizations::*;
use canteiro_domain::documents::samples;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::{Browser, ENTER, HOME, Harness, TestResult, write_json};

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

/// Conta fictícia com verificação em duas etapas; devolve a sessão.
async fn account(h: &Harness, label: &str) -> TestResult<(String, String)> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| "Unable to generate fixture credentials")?;
    let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random);
    let email = format!("documents-{label}-{}@example.invalid", nonce.to_lowercase());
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

async fn organization_scope(h: &Harness, session: &str) -> TestResult<OrganizationScope> {
    let state = h.auth.organizations_context(session).await?.state;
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

/// Empresa, obra e acesso de gestor com o ato de anexar documentos.
async fn workplace(h: &Harness, session: &str, email: &str) -> TestResult<String> {
    let name = "Construtora Fictícia Documentos";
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
    h.auth
        .organizations_execute(
            session,
            OrganizationCommand::Select {
                organization_id: id,
                expected_context_version: created.state.context_version,
            },
        )
        .await?;
    let scope = h
        .auth
        .access_execute(
            session,
            AccessCommand::CreateScope {
                context: organization_scope(h, session).await?,
                kind: ScopeKind::Work,
                name: "Obra Fictícia Aurora".into(),
                parent_id: None,
            },
        )
        .await?
        .state
        .scopes
        .first()
        .ok_or("fixture scope missing")?
        .id
        .clone();
    h.auth
        .access_execute(
            session,
            AccessCommand::Grant {
                context: organization_scope(h, session).await?,
                scope_id: scope.clone(),
                user_email: email.into(),
                role: AccessRole::Manager,
                actions: vec![AccessAction::View, AccessAction::AttachDocument],
                max_amount: "0".parse()?,
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await?;
    Ok(scope)
}

async fn ready(browser: &Browser) -> TestResult {
    browser.wait("return document.querySelector('[data-documents-ready]')?.dataset.documentsReady==='true'&&document.querySelector('[data-documents-busy]')?.dataset.documentsBusy==='false';",WAIT).await
}

async fn press(browser: &Browser, selector: &str) -> TestResult {
    browser.tab_to(selector).await?;
    browser.key(ENTER).await?;
    ready(browser).await
}

/// Escolhe o arquivo pelo campo do formulário, como a pessoa faria pelo seletor.
async fn choose_file(browser: &Browser, path: &Path) -> TestResult {
    let id = browser.element("#documents-file").await?;
    browser
        .post(
            &format!("element/{id}/value"),
            json!({"text":path.to_string_lossy()}),
        )
        .await?;
    Ok(())
}

/// Registra os valores da barra de progresso enquanto a transferência acontece.
async fn watch_progress(browser: &Browser) -> TestResult {
    browser.execute("window.__progress=[];const p=document.getElementById('documents-progress');new MutationObserver(()=>window.__progress.push(Number(p.getAttribute('value'))||Number(p.value))).observe(p,{attributes:true});return true;").await?;
    Ok(())
}

async fn send(browser: &Browser) -> TestResult<Value> {
    watch_progress(browser).await?;
    browser.tab_to("#documents-send").await?;
    browser.key(ENTER).await?;
    // O envio tem duas etapas (abrir e transferir); espera a segunda terminar.
    browser
        .wait(
            "return document.getElementById('documents-feedback').innerText.trim().length>0&&document.querySelector('[data-documents-busy]').dataset.documentsBusy==='false'&&!document.querySelector('.documents-progress:not([hidden])');",
            WAIT,
        )
        .await?;
    ready(browser).await?;
    browser.execute("return window.__progress;").await
}

async fn feedback(browser: &Browser) -> TestResult<String> {
    browser.text("#documents-feedback").await
}

async fn layout(browser: &Browser, h: &Harness, label: &str, width: u32) -> TestResult<Value> {
    browser.viewport(width, 1000, width == 360).await?;
    ready(browser).await?;
    browser.click("#documents-heading").await?;
    browser.chord(&["\u{e009}"], HOME).await?;
    browser.wait("return scrollY===0;", WAIT).await?;
    let report = browser.execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth,fields:[...document.querySelectorAll('.documents-page input,.documents-page textarea,.documents-page select')].filter(e=>e.getClientRects().length).map(e=>({id:e.id,label:!!document.querySelector('label[for=\"'+e.id+'\"]')})),ids:[...document.querySelectorAll('[id]')].map(e=>e.id).filter((v,i,a)=>a.indexOf(v)!==i)};").await?;
    assert!(
        report["scroll"].as_u64().ok_or("scroll")? <= report["width"].as_u64().ok_or("width")?,
        "Documents overflow at {width}: {report}"
    );
    assert!(
        report["fields"]
            .as_array()
            .ok_or("fields")?
            .iter()
            .all(|f| f["label"] == true),
        "Unlabelled documents field: {report}"
    );
    assert_eq!(report["ids"], json!([]), "Duplicated ids: {report}");
    browser
        .full_screenshot(&h.evidence.join(format!("documents-{label}-{width}.png")))
        .await?;
    Ok(report)
}

fn sample(dir: &Path, name: &str, bytes: &[u8]) -> TestResult<PathBuf> {
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Chamadas diretas ao servidor com a mesma sessão, para conferir cabeçalhos.
async fn api_state(
    h: &Harness,
    session: &str,
    scope: &str,
    document: &str,
) -> TestResult<DocumentsResponse> {
    let response = h
        .http
        .get(format!(
            "{}/api/documentos/contexto?referencia={scope}&documento={document}",
            h.app_url
        ))
        .header("cookie", format!("{SESSION_COOKIE}={session}"))
        .send()
        .await?;
    assert_eq!(response.status(), 200);
    Ok(response.json().await?)
}

async fn api_link(
    h: &Harness,
    session: &str,
    state: &DocumentsResponse,
    version: &str,
    preview: bool,
) -> TestResult<(u16, Value)> {
    let org = state.state.organization.as_ref().ok_or("organization")?;
    let response = h
        .http
        .post(format!("{}/api/documentos/comando", h.app_url))
        .header("cookie", format!("{SESSION_COOKIE}={session}"))
        .header("origin", &h.app_url)
        .header("x-csrf-token", &state.csrf)
        .json(&json!({"command":"issue_link","context":{"organization_id":org.id,"context_version":state.state.context_version},"version_id":version,"preview":preview}))
        .send()
        .await?;
    Ok((response.status().as_u16(), response.json().await?))
}

fn count_files(path: &Path) -> usize {
    std::fs::read_dir(path)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| {
                    if e.path().is_dir() {
                        count_files(&e.path())
                    } else {
                        1
                    }
                })
                .sum()
        })
        .unwrap_or(0)
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn documents_upload_versions_preview_and_safe_delivery_work_in_the_browser() -> TestResult {
    let h = Harness::start("documents-interface").await?;
    let (email, session) = account(&h, "manager").await?;
    let scope = workplace(&h, &session, &email).await?;
    let files = h
        .object_root
        .parent()
        .ok_or("temporary root")?
        .join("samples");
    std::fs::create_dir(&files)?;
    let project_v1 = sample(
        &files,
        "projeto-executivo.pdf",
        &samples::pdf("Projeto executivo ficticio, revisao 1"),
    )?;
    let project_v2 = sample(
        &files,
        "projeto-executivo-r2.pdf",
        &samples::pdf("Projeto executivo ficticio, revisao 2"),
    )?;
    let protected_pdf = sample(&files, "medicao-protegida.pdf", &samples::pdf_encrypted())?;
    let photo = sample(&files, "fundacao.png", &samples::png(320, 200))?;

    // A página pública não revela dados antes da sessão.
    let html = h
        .http
        .get(format!("{}/documentos", h.app_url))
        .send()
        .await?
        .text()
        .await?;
    assert!(html.contains("Documentos") && !html.contains(&email));

    let browser = Browser::start(&h).await?;
    browser.navigate(&h.app_url).await?;
    browser.post("cookie",json!({"cookie":{"name":SESSION_COOKIE,"value":session,"path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}})).await?;
    browser
        .navigate(&format!("{}/documentos", h.app_url))
        .await?;
    ready(&browser).await?;
    browser
        .wait("return !!document.querySelector('#documents-file');", WAIT)
        .await?;
    assert_eq!(
        browser.property("#documents-scope", "value").await?,
        scope.as_str()
    );

    // 1. Primeiro documento: PDF aceito, com progresso visível até 100%.
    browser
        .fill("#documents-title", "Projeto executivo da Obra Aurora")
        .await?;
    browser
        .fill(
            "#documents-description",
            "Revisão inicial do projeto fictício",
        )
        .await?;
    browser.choose("#documents-category", 1, "projeto").await?;
    choose_file(&browser, &project_v1).await?;
    let progress = send(&browser).await?;
    let accepted = feedback(&browser).await?;
    assert!(
        accepted.contains("cópia segura") && accepted.contains("Assinaturas digitais"),
        "PDF acceptance must explain the safe copy: {accepted}"
    );
    browser
        .wait(
            "return document.querySelectorAll('#documents-list > li').length===1;",
            WAIT,
        )
        .await?;
    assert_eq!(browser.property("#documents-title", "value").await?, "");
    let observed: Vec<u64> = progress
        .as_array()
        .ok_or("progress")?
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    assert!(
        observed.contains(&100),
        "progress never reached 100: {observed:?}"
    );

    // 2. PDF protegido por senha: recusado, campos preservados, nada liberado. (PDF com
    // conteúdo ativo agora é aceito como cópia segura sem esse conteúdo; decisão 0007.)
    browser
        .fill("#documents-title", "Medição fictícia de março")
        .await?;
    browser
        .fill(
            "#documents-description",
            "Planilha de medição convertida em PDF",
        )
        .await?;
    choose_file(&browser, &protected_pdf).await?;
    send(&browser).await?;
    let refused = feedback(&browser).await?;
    assert!(
        refused.contains("Os campos foram mantidos"),
        "unexpected refusal text: {refused}"
    );
    assert!(!refused.contains("Error") && !refused.contains("documents_"));
    assert_eq!(
        browser.property("#documents-title", "value").await?,
        "Medição fictícia de março"
    );
    assert_eq!(
        browser.property("#documents-description", "value").await?,
        "Planilha de medição convertida em PDF"
    );
    browser
        .wait(
            "return !!document.querySelector('#documents-uploads li[data-status=\"rejected\"]');",
            WAIT,
        )
        .await?;
    let rejected_explanation = browser
        .text("#documents-uploads li[data-status=\"rejected\"] .documents-explanation")
        .await?;
    assert_eq!(
        browser
            .execute("return document.querySelectorAll('#documents-list > li').length;")
            .await?,
        1
    );
    // Somente o PDF aceito existe como objeto (original guardado e cópia segura); nada
    // da recusa ficou guardado.
    assert_eq!(count_files(&h.object_root.join("objects")), 2);
    assert_eq!(count_files(&h.object_root.join("quarantine")), 0);
    assert_eq!(count_files(&h.object_root.join("tmp")), 0);
    layout(&browser, &h, "refused", 360).await?;

    // 3. Segundo documento: imagem, que pode ter prévia.
    browser.fill("#documents-title", "Foto da fundação").await?;
    browser
        .fill(
            "#documents-description",
            "Registro fotográfico fictício da sapata",
        )
        .await?;
    browser
        .choose("#documents-category", 4, "fotografia")
        .await?;
    choose_file(&browser, &photo).await?;
    send(&browser).await?;
    browser
        .wait(
            "return document.querySelectorAll('#documents-list > li').length===2;",
            WAIT,
        )
        .await?;

    // 4. Nova versão do projeto: a anterior continua listada e com o mesmo hash.
    browser
        .execute("[...document.querySelectorAll('#documents-list > li')].find(li=>li.innerText.includes('Projeto executivo')).querySelector('.documents-open').focus();return true;")
        .await?;
    browser.key(ENTER).await?;
    ready(&browser).await?;
    browser
        .wait(
            "return document.querySelectorAll('#documents-versions > li').length===1;",
            WAIT,
        )
        .await?;
    let first_hash = browser.text("#documents-versions .documents-hash").await?;
    press(&browser, "#documents-new-version").await?;
    browser
        .fill(
            "#documents-description",
            "Revisão 2 com ajuste fictício de cotas",
        )
        .await?;
    choose_file(&browser, &project_v2).await?;
    send(&browser).await?;
    browser
        .wait("return [...document.querySelectorAll('#documents-list > li')].some(li=>li.innerText.includes('Projeto executivo')&&li.innerText.includes('Versão 2'));", WAIT)
        .await?;
    let reopen = "[...document.querySelectorAll('#documents-list > li')].find(li=>li.innerText.includes('Projeto executivo')).querySelector('.documents-open').focus();return true;";
    browser.execute(reopen).await?;
    browser.key(ENTER).await?;
    ready(&browser).await?;
    browser
        .wait(
            "return document.querySelectorAll('#documents-versions > li').length===2;",
            WAIT,
        )
        .await?;
    let versions = browser.execute("return [...document.querySelectorAll('#documents-versions > li')].map(li=>({active:li.dataset.active,hash:li.querySelector('.documents-hash').innerText,preview:!!li.querySelector('.documents-preview')}));").await?;
    let list = versions.as_array().ok_or("versions")?;
    assert!(
        list.iter()
            .any(|v| v["hash"] == first_hash.as_str() && v["active"] == "false"),
        "{first_hash} {versions}"
    );
    assert_eq!(list.iter().filter(|v| v["active"] == "true").count(), 1);
    // Cada versão em PDF mostra o hash do original, o da cópia segura e o aviso.
    assert_eq!(
        browser
            .execute("return document.querySelectorAll('#documents-versions .documents-copy-note').length;")
            .await?,
        2
    );
    assert_eq!(
        browser
            .execute("return document.querySelectorAll('#documents-versions .documents-served-hash').length;")
            .await?,
        2
    );
    assert!(
        list.iter().all(|v| v["preview"] == false),
        "PDF must not offer preview"
    );
    layout(&browser, &h, "versions", 1280).await?;

    // Download pelo servidor real: anexo, tipo decidido pelo servidor, sem execução.
    let summary_state = api_state(&h, &session, &scope, "").await?;
    let project = summary_state
        .state
        .documents
        .iter()
        .find(|d| d.title.starts_with("Projeto"))
        .ok_or("project document missing")?
        .clone();
    let detail = api_state(&h, &session, &scope, &project.id).await?;
    let (status, link) =
        api_link(&h, &session, &detail, &project.current_version_id, false).await?;
    assert_eq!(status, 200, "{link}");
    let url = link["link"]["url"].as_str().ok_or("link url")?;
    assert!(!url.contains(&session) && !url.contains(&scope));
    let download = h
        .http
        .get(format!("{}{url}", h.app_url))
        .header("cookie", format!("{SESSION_COOKIE}={session}"))
        .send()
        .await?;
    assert_eq!(download.status(), 200);
    let headers = download.headers().clone();
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(header("content-type"), "application/pdf");
    assert!(header("content-disposition").starts_with("attachment"));
    assert_eq!(header("x-content-type-options"), "nosniff");
    assert_eq!(
        header("content-security-policy"),
        "sandbox; default-src 'none'"
    );
    // O arquivo baixado é a cópia segura do PDF enviado, nunca o original.
    let copy = canteiro_application::pdf_copy::rewrite(
        &samples::pdf("Projeto executivo ficticio, revisao 2"),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .map_err(|e| format!("{e:?}"))?;
    assert_eq!(download.bytes().await?.as_ref(), copy.as_slice());
    // Sem a sessão que pediu o endereço, ele não serve para nada.
    let anonymous = h.http.get(format!("{}{url}", h.app_url)).send().await?;
    assert!(anonymous.status().is_client_error());
    // PDF nunca ganha prévia, nem pedindo direto.
    let (status, _) = api_link(&h, &session, &detail, &project.current_version_id, true).await?;
    assert!(
        status >= 400,
        "PDF preview link must be refused, got {status}"
    );

    // 5. Prévia da imagem: exibida a partir de um endereço de uso único e curto.
    browser
        .execute("[...document.querySelectorAll('#documents-list > li')].find(li=>li.innerText.includes('Foto da fundação')).querySelector('.documents-open').focus();return true;")
        .await?;
    browser.key(ENTER).await?;
    ready(&browser).await?;
    browser
        .wait(
            "return !!document.querySelector('#documents-versions .documents-preview');",
            WAIT,
        )
        .await?;
    press(&browser, "#documents-versions .documents-preview").await?;
    browser
        .wait("const i=document.getElementById('documents-preview-image');return !!i&&i.complete&&i.naturalWidth===320;", WAIT)
        .await?;
    let preview_src: String = browser
        .execute("return document.getElementById('documents-preview-image').getAttribute('src');")
        .await?
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(preview_src.starts_with("/api/documentos/arquivo/"));
    let preview = h
        .http
        .get(format!("{}{preview_src}", h.app_url))
        .header("cookie", format!("{SESSION_COOKIE}={session}"))
        .send()
        .await?;
    let preview_headers = preview.headers().clone();
    assert_eq!(preview_headers["content-type"], "image/png");
    assert!(
        preview_headers["content-disposition"]
            .to_str()?
            .starts_with("inline")
    );
    assert_eq!(
        preview_headers["content-security-policy"],
        "sandbox; default-src 'none'"
    );
    let mobile = layout(&browser, &h, "preview", 360).await?;
    let desktop = layout(&browser, &h, "preview", 1280).await?;

    // 6. Envio de PDF com a inspeção suspensa por falha do servidor (revisão 010-fix6,
    // I1 e m4). A interface não produz a suspensão sozinha: o envio é aberto pela API e
    // levado à suspensão pelo papel do serviço de tarefas, como o leitor quebrado faria.
    let held_state = api_state(&h, &session, &scope, "").await?;
    let org = held_state
        .state
        .organization
        .as_ref()
        .ok_or("organization")?;
    let held_bytes = samples::pdf("Memorial ficticio com inspecao suspensa");
    let opened = h
        .http
        .post(format!("{}/api/documentos/comando", h.app_url))
        .header("cookie", format!("{SESSION_COOKIE}={session}"))
        .header("origin", &h.app_url)
        .header("x-csrf-token", &held_state.csrf)
        .json(&json!({"command":"start_upload","context":{"organization_id":org.id,"context_version":held_state.state.context_version},"scope_id":scope,"document_id":null,"expected_version":null,"title":"Memorial com inspeção suspensa","category":"memorial","description":"Arquivo fictício cuja inspeção foi suspensa","file_name":"memorial-suspenso.pdf","size":held_bytes.len()}))
        .send()
        .await?;
    assert_eq!(opened.status(), 200);
    let opened: DocumentsResponse = opened.json().await?;
    let held_id = opened.upload.ok_or("upload")?.upload_id;
    let tenant: uuid::Uuid = org.id.parse()?;
    let upload: uuid::Uuid = held_id.parse()?;
    let jobs = canteiro_persistence::documents::DocumentJobs::new(h.database.clone());
    let mut tx = jobs.begin(tenant).await.map_err(|e| format!("{e:?}"))?;
    let digest = <sha2::Sha256 as sha2::Digest>::digest(&held_bytes);
    assert!(
        tx.document_upload_begin_receive(tenant, upload, uuid::Uuid::new_v4(), 60)
            .await
            .map_err(|e| format!("{e:?}"))?
    );
    assert!(
        tx.document_upload_postpone(
            tenant,
            upload,
            canteiro_persistence::documents::ReceivedContent {
                size: i64::try_from(held_bytes.len())?,
                sha256: &digest,
                media_type: Some("application/pdf"),
            },
            0,
            0,
            4,
            Some(7 * 86_400),
        )
        .await
        .map_err(|e| format!("{e:?}"))?
    );
    tx.commit().await.map_err(|e| format!("{e:?}"))?;
    browser
        .navigate(&format!("{}/documentos", h.app_url))
        .await?;
    ready(&browser).await?;
    browser
        .wait(
            "return !!document.querySelector('#documents-uploads .documents-discard');",
            WAIT,
        )
        .await?;
    let held_explanation = browser
        .execute("return [...document.querySelectorAll('#documents-uploads > li')].find(li=>li.querySelector('.documents-discard')).querySelector('.documents-explanation').innerText;")
        .await?
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        held_explanation.contains("só recomeça se a equipe de operação")
            && held_explanation.contains("conta no seu limite"),
        "held explanation: {held_explanation}"
    );
    assert!(!held_explanation.contains('\u{2014}') && !held_explanation.contains('\u{2013}'));
    let discard_label = browser
        .attribute("#documents-uploads .documents-discard", "aria-label")
        .await?;
    assert_eq!(
        discard_label,
        json!("Descartar o envio de memorial-suspenso.pdf")
    );
    let held_mobile = layout(&browser, &h, "held", 360).await?;
    let held_desktop = layout(&browser, &h, "held", 1280).await?;
    // Revisão 010-fix7 (m5): o descarte pede confirmação antes de enviar qualquer
    // comando; "Manter o envio" desiste sem mudar nada.
    press(&browser, "#documents-uploads .documents-discard").await?;
    browser
        .wait(
            "return !!document.querySelector('#documents-discard-confirm') && document.activeElement.id==='documents-discard-confirm';",
            WAIT,
        )
        .await?;
    let question = browser
        .execute("return document.querySelector('.documents-confirm').innerText;")
        .await?;
    let question = question.as_str().unwrap_or_default().to_owned();
    assert!(
        question.contains("O descarte é definitivo") && question.contains("retomar a inspeção"),
        "{question}"
    );
    assert!(!question.contains('\u{2014}') && !question.contains('\u{2013}'));
    let confirm_mobile = layout(&browser, &h, "held-confirm", 360).await?;
    let confirm_desktop = layout(&browser, &h, "held-confirm", 1280).await?;
    press(&browser, "#documents-discard-keep").await?;
    browser
        .wait(
            "return !document.querySelector('#documents-discard-confirm') && !!document.querySelector('#documents-uploads .documents-discard:not([hidden])');",
            WAIT,
        )
        .await?;
    press(&browser, "#documents-uploads .documents-discard").await?;
    browser
        .wait(
            "return !!document.querySelector('#documents-discard-confirm');",
            WAIT,
        )
        .await?;
    press(&browser, "#documents-discard-confirm").await?;
    let discarded = feedback(&browser).await?;
    assert!(discarded.contains("Envio descartado"), "{discarded}");
    browser
        .wait(
            "return !document.querySelector('#documents-uploads .documents-discard');",
            WAIT,
        )
        .await?;

    let logs = browser.logs().await?;
    let severe: Vec<&Value> = logs
        .as_array()
        .map(|l| l.iter().filter(|e| e["level"] == "SEVERE").collect())
        .unwrap_or_default();
    // A única falha de rede esperada é a resposta 422 da transferência recusada.
    let (expected, unexpected): (Vec<&Value>, Vec<&Value>) = severe.into_iter().partition(|e| {
        let message = e["message"].as_str().unwrap_or_default();
        e["source"] == "network" && message.contains("/conteudo") && message.contains(" 422 ")
    });
    assert!(unexpected.is_empty(), "Browser errors: {unexpected:?}");
    assert_eq!(
        expected.len(),
        1,
        "expected one refused transfer: {expected:?}"
    );
    write_json(
        &h.evidence.join("documents-interface.json"),
        &json!({
            "status":"passed",
            "environment":h.environment,
            "browser":browser.versions,
            "acceptedMessage":accepted,
            "browserNetworkRefusals":expected.len(),
            "progressObserved":observed,
            "refusalMessage":refused,
            "rejectedExplanation":rejected_explanation,
            "objectsStored":count_files(&h.object_root.join("objects")),
            "quarantineFiles":count_files(&h.object_root.join("quarantine")),
            "versions":versions,
            "downloadHeaders":{
                "contentType":header("content-type"),
                "contentDisposition":header("content-disposition"),
                "nosniff":header("x-content-type-options"),
                "csp":header("content-security-policy"),
                "cacheControl":header("cache-control")
            },
            "previewHeaders":{
                "contentType":preview_headers["content-type"].to_str()?,
                "contentDisposition":preview_headers["content-disposition"].to_str()?,
            },
            "layout":{"360":mobile,"1280":desktop},
            "heldUpload":{
                "explanation":held_explanation,
                "discardLabel":discard_label,
                "discardMessage":discarded,
                "discardQuestion":question,
                "layout":{"360":held_mobile,"1280":held_desktop},
                "confirmLayout":{"360":confirm_mobile,"1280":confirm_desktop}
            },
            "screenshots":["documents-refused-360.png","documents-versions-1280.png","documents-preview-360.png","documents-preview-1280.png","documents-held-360.png","documents-held-1280.png","documents-held-confirm-360.png","documents-held-confirm-1280.png"]
        }),
    )?;
    browser.close().await?;
    Ok(())
}
