//! Issue 13 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações,
//! filtros validados e projeto de outra empresa ou inexistente com a mesma resposta.
use super::*;
use canteiro_contracts::organizations::OrganizationCommand;

struct Sent {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    text: String,
}
impl Sent {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
}

async fn send(
    f: &Fixture,
    session: Option<&Reply>,
    method: &str,
    uri: &str,
    body: Option<String>,
    csrf: Option<&str>,
    key: Option<&str>,
) -> Sent {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(session) = session {
        request = request.header(
            header::COOKIE,
            session.cookie.as_ref().unwrap().split(';').next().unwrap(),
        );
    }
    if body.is_some() {
        request = request
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(csrf) = csrf {
        request = request.header("x-csrf-token", csrf);
    }
    if let Some(key) = key {
        request = request.header("idempotency-key", key);
    }
    let response = f
        .app
        .clone()
        .oneshot(
            request
                .body(body.map_or_else(Body::empty, Body::from))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    Sent {
        status,
        headers,
        text: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

async fn company(f: &Fixture, name: &str) -> Reply {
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
        .organizations_execute(&token, OrganizationCommand::Create { name: name.into() })
        .await
        .unwrap();
    f.service
        .organizations_execute(
            &token,
            OrganizationCommand::Select {
                organization_id: created.state.organizations[0].id.clone(),
                expected_context_version: created.state.context_version,
            },
        )
        .await
        .unwrap();
    session
}

async fn state(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/projetos/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

fn context(state: &Value) -> Value {
    json!({"organization_id": state["state"]["organization"]["id"], "context_version": state["state"]["context_version"]})
}

fn create(current: &Value, code: &str) -> String {
    json!({"command":"create_project","context":context(current),"name":"Projeto Fictício HTTP",
        "project":{"code":code,"discipline":"architecture","objective":"Objetivo fictício"}})
    .to_string()
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn projects_http_requires_csrf_and_key_and_hides_other_companies() {
    let f = Fixture::new().await;
    let a = company(&f, "Projetista Fictícia HTTP Alfa").await;
    let b = company(&f, "Projetista Fictícia HTTP Beta").await;
    let anonymous = send(&f, None, "GET", "/api/projetos/contexto", None, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = state(&f, &a, "").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let current = current.json();
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    // Sem CSRF, sem chave de operação ou com campo desconhecido: nada gravado.
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        "/api/projetos/comando",
        Some(create(&current, "HTTP-1")),
        None,
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = send(
        &f,
        Some(&a),
        "POST",
        "/api/projetos/comando",
        Some(create(&current, "HTTP-1")),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&create(&current, "HTTP-1")).unwrap();
    extra["project"]["contract_id"] = json!(Uuid::new_v4().to_string());
    let unknown = send(
        &f,
        Some(&a),
        "POST",
        "/api/projetos/comando",
        Some(extra.to_string()),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    assert_eq!(state(&f, &a, "").await.json()["state"]["total"], 0);
    let key = Uuid::new_v4().to_string();
    let created = send(
        &f,
        Some(&a),
        "POST",
        "/api/projetos/comando",
        Some(create(&current, "HTTP-1")),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text);
    let project = created.json()["subject"].as_str().unwrap().to_owned();
    // Repetição da mesma chave: mesma resposta, um só projeto.
    let replay = send(
        &f,
        Some(&a),
        "POST",
        "/api/projetos/comando",
        Some(create(&current, "HTTP-1")),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(replay.status, StatusCode::OK, "{}", replay.text);
    assert_eq!(replay.json()["replayed"], true);
    assert_eq!(state(&f, &a, "").await.json()["state"]["total"], 1);
    // Filtros inválidos.
    assert_eq!(
        state(&f, &a, "?situacao=aberto").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        state(&f, &a, "?projeto=nao-e-id").await.status,
        StatusCode::BAD_REQUEST
    );
    // Outra empresa: leitura e escrita pelo identificador com a mesma resposta de inexistente.
    let hidden = state(&f, &b, &format!("?projeto={project}")).await;
    let missing = state(&f, &b, &format!("?projeto={}", Uuid::new_v4())).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text);
    assert_eq!(hidden.text, missing.text);
    assert!(!hidden.text.contains("Projeto Fictício HTTP"));
    let other = state(&f, &b, "").await.json();
    let csrf_b = other["csrf"].as_str().unwrap().to_owned();
    let write = send(&f, Some(&b), "POST", "/api/projetos/comando",
        Some(json!({"command":"start_execution","context":context(&other),"project_id":project,"expected_version":1}).to_string()),
        Some(&csrf_b), Some(&Uuid::new_v4().to_string())).await;
    assert_eq!(write.status, StatusCode::NOT_FOUND, "{}", write.text);
}
