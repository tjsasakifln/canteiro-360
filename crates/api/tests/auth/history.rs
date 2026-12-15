//! Issue 09 pela fronteira HTTP: chave de operação, conflito com versão atual,
//! relatório autorizado e exportação, com as mesmas proteções de origem e CSRF.
use super::*;
use canteiro_contracts::{
    history::{HistoryFailure, HistoryResponse},
    organizations::OrganizationCommand,
};

async fn history_request(
    f: &Fixture,
    session: &Reply,
    uri: &str,
    body: Option<Value>,
    csrf: Option<&str>,
    key: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut request = Request::builder()
        .method(if body.is_some() { "POST" } else { "GET" })
        .uri(uri)
        .header(
            header::COOKIE,
            session.cookie.as_ref().unwrap().split(';').next().unwrap(),
        );
    if body.is_some() {
        request = request.header(header::ORIGIN, ORIGIN);
    }
    if let Some(c) = csrf {
        request = request.header("x-csrf-token", c);
    }
    if let Some(k) = key {
        request = request.header("idempotency-key", k);
    }
    let payload = if let Some(body) = body {
        request = request.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    let response = f
        .app
        .clone()
        .oneshot(request.body(payload).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), 1_048_576)
        .await
        .unwrap()
        .to_vec();
    (status, headers, body)
}

async fn context(f: &Fixture, session: &Reply) -> HistoryResponse {
    let (status, headers, body) =
        history_request(f, session, "/api/history/context", None, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    serde_json::from_slice(&body).unwrap()
}

async fn command(
    f: &Fixture,
    session: &Reply,
    body: Value,
    key: Option<&str>,
) -> (StatusCode, Value) {
    let csrf = context(f, session).await.csrf;
    let (status, _, body) = history_request(
        f,
        session,
        "/api/history/command",
        Some(body),
        Some(&csrf),
        key,
    )
    .await;
    (status, serde_json::from_slice(&body).unwrap())
}

fn hcontext(r: &HistoryResponse) -> Value {
    json!({"organization_id":r.state.organization.as_ref().unwrap().id,"context_version":r.state.context_version})
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn history_http_replays_by_key_returns_conflict_comparison_and_exports_authorized_report() {
    let f = Fixture::new().await;
    let (_, password, logged) = f.account().await;
    let setup = f.run(&logged, AuthCommand::StartMfa { password }).await;
    let session = f
        .run(
            &setup,
            AuthCommand::ConfirmMfa {
                code: super::organizations::authenticator_code(&setup.success().mfa_setup.unwrap()),
            },
        )
        .await;
    let token = session.bearer();
    let created = f
        .service
        .organizations_execute(
            &token,
            OrganizationCommand::Create {
                name: "Empresa Fictícia Histórico".into(),
            },
        )
        .await
        .unwrap();
    let org = created.state.organizations[0].id.clone();
    f.service
        .organizations_execute(
            &token,
            OrganizationCommand::Select {
                organization_id: org.clone(),
                expected_context_version: created.state.context_version,
            },
        )
        .await
        .unwrap();
    let current = context(&f, &session).await;
    assert!(current.state.full_history && current.state.can_edit);
    let base = current.state.record.as_ref().unwrap().version;

    // Sem CSRF ou com chave inválida, nada é reservado.
    let start = json!({"command":"start_edit","context":hcontext(&current)});
    let (status, _, _) = history_request(
        &f,
        &session,
        "/api/history/command",
        Some(start.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = command(&f, &session, start.clone(), Some("não-é-uuid")).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_input"))
    );
    let (status, body) = command(&f, &session, start, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let started: HistoryResponse = serde_json::from_value(body).unwrap();
    let lease = started.state.allocation.clone().unwrap().lease_id.unwrap();

    let key = Uuid::new_v4().to_string();
    let save = json!({"command":"save_organization","context":hcontext(&started),"lease_id":lease,"expected_version":base,"name":"Empresa Fictícia Histórico Sul","reason":"Correção de cadastro fictícia"});
    let (status, first) = command(&f, &session, save.clone(), Some(&key)).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, again) = command(&f, &session, save.clone(), Some(&key)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["replayed"], true);
    assert_eq!(again["message"], first["message"]);
    let mut different = save.clone();
    different["name"] = json!("Outro nome");
    let (status, body) = command(&f, &session, different, Some(&key)).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("operation_key_reused"))
    );

    // Rascunho na versão antiga: 409 com a versão salva para comparação.
    let reopened = command(
        &f,
        &session,
        json!({"command":"start_edit","context":hcontext(&context(&f, &session).await)}),
        None,
    )
    .await
    .1;
    let reopened: HistoryResponse = serde_json::from_value(reopened).unwrap();
    let lease = reopened.state.allocation.clone().unwrap().lease_id.unwrap();
    let mut stale = save.clone();
    stale["lease_id"] = json!(lease);
    stale["context"] = hcontext(&reopened);
    stale["name"] = json!("Empresa Fictícia Norte");
    let (status, body) = command(&f, &session, stale, Some(&Uuid::new_v4().to_string())).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let failure: HistoryFailure = serde_json::from_value(body.clone()).unwrap();
    assert_eq!(failure.code, "version_conflict");
    let saved = failure.current.unwrap();
    assert_eq!(saved.version, base + 1);
    assert_eq!(saved.fields[0].value, "Empresa Fictícia Histórico Sul");
    for secret in ["canteiro.", "SELECT ", "tenant_id"] {
        assert!(!body.to_string().contains(secret));
    }

    // Organizações também aceitam a chave de operação.
    let scope = f.service.organizations_context(&token).await.unwrap();
    let active = scope.state.active.unwrap().organization;
    let csrf = context(&f, &session).await.csrf;
    let rotate = json!({"action":"rotate_access_code","scope":{"organization_id":active.id,"context_version":scope.state.context_version,"organization_version":active.version}});
    let key = Uuid::new_v4().to_string();
    let mut replies = vec![];
    for _ in 0..2 {
        let request = Request::builder()
            .method("POST")
            .uri("/api/organizations/command")
            .header(
                header::COOKIE,
                session.cookie.as_ref().unwrap().split(';').next().unwrap(),
            )
            .header(header::ORIGIN, ORIGIN)
            .header("x-csrf-token", &csrf)
            .header("idempotency-key", &key)
            .header(header::CONTENT_TYPE, "application/json");
        let response = f
            .app
            .clone()
            .oneshot(request.body(Body::from(rotate.to_string())).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 524_288).await.unwrap())
                .unwrap();
        replies.push(body);
    }
    assert!(replies[0]["access_code"].is_string());
    assert!(replies[1]["access_code"].is_null() && replies[1]["replayed"] == true);

    // A conferência completa da cadeia só ocorre quando pedida.
    let report = context(&f, &session).await.state;
    assert!(report.chain.is_none());
    let (status, _, body) = history_request(
        &f,
        &session,
        "/api/history/context?verify=true",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let verified: HistoryResponse = serde_json::from_slice(&body).unwrap();
    assert!(verified.state.chain.unwrap().intact);
    let (status, _, _) = history_request(
        &f,
        &session,
        "/api/history/context?verify=sim",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Criação com chave: a repetição devolve a empresa já criada, sem outra empresa.
    // Comandos sem repetição protegida recusam a chave; renomear fora da edição não existe.
    let organization_post = |body: Value, key: Option<String>| {
        let csrf = csrf.clone();
        let cookie = session
            .cookie
            .as_ref()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let app = f.app.clone();
        async move {
            let mut request = Request::builder()
                .method("POST")
                .uri("/api/organizations/command")
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, ORIGIN)
                .header("x-csrf-token", &csrf)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(key) = key {
                request = request.header("idempotency-key", key);
            }
            let response = app
                .oneshot(request.body(Body::from(body.to_string())).unwrap())
                .await
                .unwrap();
            let status = response.status();
            let body: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 524_288).await.unwrap())
                    .unwrap();
            (status, body)
        }
    };
    let create = json!({"action":"create","name":"Empresa Fictícia Chave Única"});
    let key = Uuid::new_v4().to_string();
    let (status, first) = organization_post(create.clone(), Some(key.clone())).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(first["access_code"].is_string() && first["replayed"] == false);
    let (status, again) = organization_post(create, Some(key.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert!(again["access_code"].is_null() && again["replayed"] == true);
    let named = |body: &Value| {
        body["state"]["organizations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["name"] == "Empresa Fictícia Chave Única")
            .count()
    };
    assert_eq!(named(&again), 1);
    let (status, body) = organization_post(
        json!({"action":"create","name":"Empresa Fictícia Outro Nome"}),
        Some(key),
    )
    .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("operation_key_reused"))
    );
    let (status, body) = organization_post(
        json!({"action":"clear_selection","expected_context_version":report.context_version}),
        Some(Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_input"))
    );
    let (status, _) = organization_post(
        json!({"action":"rename","name":"Atalho","scope":{"organization_id":org,"context_version":report.context_version,"organization_version":1}}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        context(&f, &session).await.state.record.unwrap().fields[0].value,
        "Empresa Fictícia Histórico Sul"
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.action == "organization_renamed")
            .count(),
        1
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.action == "access_code_rotated")
            .count(),
        1
    );
    let (status, headers, body) = history_request(
        &f,
        &session,
        &format!(
            "/api/history/report.tsv?organization_id={org}&context_version={}",
            report.context_version
        ),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/tab-separated-values")
    );
    let text = String::from_utf8(body).unwrap();
    assert!(text.starts_with("sequencia\t") && text.contains("Correção de cadastro fictícia"));
    let (status, _, _) = history_request(
        &f,
        &session,
        &format!(
            "/api/history/report.tsv?organization_id={}&context_version={}",
            Uuid::new_v4(),
            report.context_version
        ),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    f.database.close().await;
}
