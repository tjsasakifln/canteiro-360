//! Issue 10 pela fronteira HTTP: origem, CSRF, transferência com tamanho exato,
//! cabeçalhos que impedem execução no domínio, tipo definido pelo servidor e
//! arquivos recusados inalcançáveis por qualquer endereço.
use super::*;
use canteiro_contracts::{
    access::{AccessAction, AccessCommand, AccessRole, ScopeKind},
    documents::{DocumentsResponse, UploadReceipt},
    organizations::{OrganizationCommand, OrganizationScope},
};
use canteiro_domain::documents::samples;

struct Call<'a> {
    method: &'a str,
    uri: String,
    body: Vec<u8>,
    csrf: Option<&'a str>,
    origin: bool,
    length: Option<usize>,
}

async fn call(
    f: &Fixture,
    session: Option<&Reply>,
    call: Call<'_>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut request = Request::builder().method(call.method).uri(&call.uri);
    if let Some(session) = session {
        request = request.header(
            header::COOKIE,
            session.cookie.as_ref().unwrap().split(';').next().unwrap(),
        );
    }
    if call.origin {
        request = request.header(header::ORIGIN, ORIGIN);
    }
    if let Some(csrf) = call.csrf {
        request = request.header("x-csrf-token", csrf);
    }
    if let Some(length) = call.length {
        request = request.header(header::CONTENT_LENGTH, length);
    }
    if call.method == "POST" {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let response = f
        .app
        .clone()
        .oneshot(request.body(Body::from(call.body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 30 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (status, headers, bytes)
}

fn get(uri: String) -> Call<'static> {
    Call {
        method: "GET",
        uri,
        body: vec![],
        csrf: None,
        origin: false,
        length: None,
    }
}

async fn state(f: &Fixture, session: &Reply) -> DocumentsResponse {
    let (status, headers, body) =
        call(f, Some(session), get("/api/documentos/contexto".into())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_SECURITY_POLICY],
        "sandbox; default-src 'none'"
    );
    serde_json::from_slice(&body).unwrap()
}

fn dcontext(r: &DocumentsResponse) -> Value {
    json!({"organization_id":r.state.organization.as_ref().unwrap().id,"context_version":r.state.context_version})
}

async fn command(f: &Fixture, session: &Reply, body: Value) -> (StatusCode, Value) {
    let csrf = state(f, session).await.csrf;
    let (status, _, body) = call(
        f,
        Some(session),
        Call {
            method: "POST",
            uri: "/api/documentos/comando".into(),
            body: body.to_string().into_bytes(),
            csrf: Some(&csrf),
            origin: true,
            length: None,
        },
    )
    .await;
    (status, serde_json::from_slice(&body).unwrap())
}

async fn start(f: &Fixture, session: &Reply, scope: &str, name: &str, size: usize) -> String {
    let current = state(f, session).await;
    let (status, body) = command(
        f,
        session,
        json!({"command":"start_upload","context":dcontext(&current),"scope_id":scope,"title":"Projeto fictício","category":"projeto","description":"Arquivo fictício de teste","file_name":name,"size":size}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["upload"]["url"].as_str().unwrap().to_owned()
}

async fn put(
    f: &Fixture,
    session: &Reply,
    url: &str,
    bytes: Vec<u8>,
    csrf: bool,
    origin: bool,
) -> (StatusCode, Value) {
    let token = state(f, session).await.csrf;
    let length = bytes.len();
    let (status, _, body) = call(
        f,
        Some(session),
        Call {
            method: "PUT",
            uri: url.into(),
            body: bytes,
            csrf: csrf.then_some(token.as_str()),
            origin,
            length: Some(length),
        },
    )
    .await;
    (status, serde_json::from_slice(&body).unwrap())
}

async fn link(f: &Fixture, session: &Reply, version: &str, preview: bool) -> (StatusCode, Value) {
    let current = state(f, session).await;
    command(
        f,
        session,
        json!({"command":"issue_link","context":dcontext(&current),"version_id":version,"preview":preview}),
    )
    .await
}

async fn mfa_session(f: &Fixture) -> Reply {
    let (_, password, logged) = f.account().await;
    let setup = f.run(&logged, AuthCommand::StartMfa { password }).await;
    f.run(
        &setup,
        AuthCommand::ConfirmMfa {
            code: super::organizations::authenticator_code(&setup.success().mfa_setup.unwrap()),
        },
    )
    .await
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn document_http_serves_files_without_execution_and_never_exposes_rejected_ones() {
    let f = Fixture::new().await;
    let session = mfa_session(&f).await;
    let token = session.bearer();
    let created = f
        .service
        .organizations_execute(
            &token,
            OrganizationCommand::Create {
                name: "Empresa Fictícia Documentos".into(),
            },
        )
        .await
        .unwrap();
    let org = created.state.organizations[0].id.clone();
    let selected = f
        .service
        .organizations_execute(
            &token,
            OrganizationCommand::Select {
                organization_id: org.clone(),
                expected_context_version: created.state.context_version,
            },
        )
        .await
        .unwrap();
    let active = selected.state.active.unwrap();
    let scope_context = OrganizationScope {
        organization_id: org.clone(),
        context_version: selected.state.context_version,
        organization_version: active.organization.version,
    };
    let scope = f
        .service
        .access_execute(
            &token,
            AccessCommand::CreateScope {
                context: scope_context.clone(),
                kind: ScopeKind::Work,
                name: "Obra Fictícia Central".into(),
                parent_id: None,
            },
        )
        .await
        .unwrap()
        .state
        .scopes[0]
        .id
        .clone();
    let email = state(&f, &session).await.state.current_user_email;
    f.service
        .access_execute(
            &token,
            AccessCommand::Grant {
                context: {
                    let now = f.service.organizations_context(&token).await.unwrap();
                    OrganizationScope {
                        organization_id: org.clone(),
                        context_version: now.state.context_version,
                        organization_version: now.state.active.unwrap().organization.version,
                    }
                },
                scope_id: scope.clone(),
                user_email: email,
                role: AccessRole::Manager,
                actions: vec![AccessAction::View, AccessAction::AttachDocument],
                max_amount: "0".parse().unwrap(),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await
        .unwrap();

    // Sem CSRF, o envio nem abre.
    let current = state(&f, &session).await;
    let (status, _, _) = call(
        &f,
        Some(&session),
        Call {
            method: "POST",
            uri: "/api/documentos/comando".into(),
            body: json!({"command":"start_upload","context":dcontext(&current),"scope_id":scope,"title":"X","category":"projeto","description":"Sem proteção","file_name":"a.pdf","size":10}).to_string().into_bytes(),
            csrf: None,
            origin: true,
            length: None,
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let pdf = samples::pdf("Projeto ficticio");
    let url = start(&f, &session, &scope, "projeto.pdf", pdf.len()).await;
    // Transferência sem origem ou sem CSRF é recusada; tamanho diferente do declarado também.
    let (status, _) = put(&f, &session, &url, pdf.clone(), true, false).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = put(&f, &session, &url, pdf.clone(), false, true).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = put(&f, &session, &url, pdf[..10].to_vec(), true, true).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_input"))
    );
    let (status, body) = put(&f, &session, &url, pdf.clone(), true, true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let receipt: UploadReceipt = serde_json::from_value(body).unwrap();
    assert_eq!(receipt.upload.status, "accepted");
    assert!(
        receipt.message.contains("cópia segura"),
        "{}",
        receipt.message
    );
    // Repetir a mesma transferência devolve a situação, sem nova versão.
    let (status, body) = put(&f, &session, &url, pdf.clone(), true, true).await;
    assert_eq!(
        (status, body["upload"]["status"].as_str()),
        (StatusCode::OK, Some("accepted"))
    );
    let (status, body) = put(&f, &session, &url, samples::pdf("outro"), true, true).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("upload_not_waiting"))
    );
    // Revisão M2: repetição com corpo maior que o recebido é recusada sem consumir tudo.
    let mut larger = pdf.clone();
    larger.extend(std::iter::repeat_n(b'x', 2 * 1024 * 1024));
    let (status, body) = put(&f, &session, &url, larger, true, true).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("upload_not_waiting"))
    );

    let listed = state(&f, &session).await;
    assert_eq!(listed.state.documents.len(), 1);
    let version = listed.state.documents[0].current_version_id.clone();
    let (status, body) = link(&f, &session, &version, false).await;
    assert_eq!(status, StatusCode::OK);
    let address = body["link"]["url"].as_str().unwrap().to_owned();
    let (status, headers, bytes) = call(&f, Some(&session), get(address.clone())).await;
    assert_eq!(status, StatusCode::OK);
    // Decisão 0007: o arquivo entregue é a cópia segura, nunca o original.
    let copy =
        canteiro_application::pdf_copy::rewrite(&pdf, &std::sync::atomic::AtomicBool::new(false))
            .unwrap();
    assert_eq!(bytes, copy);
    assert_ne!(bytes, pdf);
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert_eq!(
        headers[header::CONTENT_SECURITY_POLICY],
        "sandbox; default-src 'none'"
    );
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
    assert!(
        headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    // PDF nunca tem prévia no navegador.
    let (status, _) = link(&f, &session, &version, true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Sem sessão, com outra sessão ou adulterado: nada é entregue.
    let (status, _, _) = call(&f, None, get(address.clone())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let other = mfa_session(&f).await;
    let (status, headers, body) = call(&f, Some(&other), get(address.clone())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        headers[header::CONTENT_SECURITY_POLICY],
        "sandbox; default-src 'none'"
    );
    assert!(!String::from_utf8_lossy(&body).contains("%PDF"));
    let tampered = address.replace(".d.", ".p.");
    let (status, _, _) = call(&f, Some(&session), get(tampered)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Imagem: prévia somente inline com tipo fixo do servidor.
    let png = samples::png(12, 8);
    let url = start(&f, &session, &scope, "fachada.PNG", png.len()).await;
    let (status, _) = put(&f, &session, &url, png.clone(), true, true).await;
    assert_eq!(status, StatusCode::OK);
    let listed = state(&f, &session).await;
    let image = listed
        .state
        .documents
        .iter()
        .find(|d| d.media_label.contains("PNG"))
        .unwrap()
        .current_version_id
        .clone();
    let (_, body) = link(&f, &session, &image, true).await;
    let (status, headers, bytes) = call(
        &f,
        Some(&session),
        get(body["link"]["url"].as_str().unwrap().into()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, png);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("inline;")
    );
    assert_eq!(
        headers[header::CONTENT_SECURITY_POLICY],
        "sandbox; default-src 'none'"
    );

    // Página disfarçada de PDF e PDF protegido por senha: recusados, sem endereço.
    for (name, bytes, code) in [
        ("disfarce.pdf", samples::html(), "forbidden_content"),
        ("senha.pdf", samples::pdf_encrypted(), "encrypted"),
    ] {
        let url = start(&f, &session, &scope, name, bytes.len()).await;
        let (status, body) = put(&f, &session, &url, bytes, true, true).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["upload"]["rejection"].as_str(), Some(code));
        let upload = body["upload"]["id"].as_str().unwrap().to_owned();
        let (status, body) = link(&f, &session, &upload, false).await;
        assert_eq!(
            (status, body["code"].as_str()),
            (StatusCode::NOT_FOUND, Some("document_unavailable"))
        );
        for forged in [
            format!("/api/documentos/arquivo/{upload}.d.{}.AAAA", i64::MAX),
            format!("/api/documentos/arquivo/{upload}"),
            format!("/api/documentos/arquivo/..%2F..%2Fquarantine%2F{org}%2F{upload}"),
        ] {
            let (status, _, body) = call(&f, Some(&session), get(forged)).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert!(!String::from_utf8_lossy(&body).contains("<!DOCTYPE"));
        }
    }
    let quarantine = f.object_root.join("quarantine");
    let leftover = std::fs::read_dir(&quarantine)
        .map(|d| {
            d.flatten()
                .map(|e| std::fs::read_dir(e.path()).map_or(0, |x| x.count()))
                .sum::<usize>()
        })
        .unwrap_or(0);
    assert_eq!(leftover, 0, "recusados não ficam guardados");
    assert_eq!(state(&f, &session).await.state.documents.len(), 2);

    // Revisão 010-fix3 (m4): PDF gravado antes da cópia segura (migração 0012). O estado
    // dessas linhas é reproduzido com o usuário de migração, numa única transação: a
    // versão perde a cópia e a restrição volta como `NOT VALID`, como a 0012 a deixa.
    let migrator = sqlx::PgPool::connect(
        &std::env::var("CANTEIRO_MIGRATION_DATABASE_URL").expect(
            "informe CANTEIRO_MIGRATION_DATABASE_URL (usuário de migração da base de desenvolvimento) para reproduzir versão anterior à cópia segura",
        ),
    )
    .await
    .unwrap();
    let mut tx = migrator.begin().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(LEGACY_PDF_SQL.replace(
        "{version}",
        &uuid::Uuid::parse_str(&version).unwrap().to_string(),
    )))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    migrator.close().await;
    // Endereço emitido antes: recusado, sem bytes.
    let (status, _, body) = call(&f, Some(&session), get(address.clone())).await;
    let text = String::from_utf8_lossy(&body);
    assert_eq!(status, StatusCode::CONFLICT, "{text}");
    assert!(text.contains("document_copy_missing") && !text.contains("%PDF"));
    // Endereço novo: recusado com orientação para enviar de novo.
    let (status, body) = link(&f, &session, &version, false).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("document_copy_missing"))
    );
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .contains("Envie o arquivo de novo")
    );
    // A tela não oferece download dessa versão.
    let listed = state(&f, &session).await;
    let pdf_document = listed
        .state
        .documents
        .iter()
        .find(|d| d.current_version_id == version)
        .unwrap()
        .id
        .clone();
    let (status, _, body) = call(
        &f,
        Some(&session),
        get(format!("/api/documentos/contexto?documento={pdf_document}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: DocumentsResponse = serde_json::from_slice(&body).unwrap();
    let detail = detail.state.detail.unwrap();
    assert!(!detail.versions[0].downloadable);
    assert_eq!(detail.versions[0].served_sha256, None);
}

/// Mesmo texto do teste de aplicação (`documents_tests.rs`): versão em PDF sem cópia.
const LEGACY_PDF_SQL: &str = "ALTER TABLE canteiro.document_versions NO FORCE ROW LEVEL SECURITY; \
    ALTER TABLE canteiro.document_versions DISABLE TRIGGER USER; \
    ALTER TABLE canteiro.document_versions DROP CONSTRAINT document_versions_pdf_copy_check; \
    UPDATE canteiro.document_versions SET served_sha256=NULL, served_size=NULL, served_storage_key=NULL WHERE id='{version}'; \
    ALTER TABLE canteiro.document_versions ADD CONSTRAINT document_versions_pdf_copy_check CHECK (media_type <> 'application/pdf' OR served_sha256 IS NOT NULL) NOT VALID; \
    ALTER TABLE canteiro.document_versions ENABLE TRIGGER USER; \
    ALTER TABLE canteiro.document_versions FORCE ROW LEVEL SECURITY";
