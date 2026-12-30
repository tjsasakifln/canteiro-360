//! Issue 14 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, consulta
//! validada e referência de outra empresa ou inexistente com a mesma resposta.
use super::*;
use canteiro_contracts::access::{AccessAction, AccessCommand, AccessRole, ScopeKind};
use canteiro_contracts::organizations::{OrganizationCommand, OrganizationScope};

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
        &format!("/api/obrigacoes-tecnicas/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

async fn scope_of(f: &Fixture, session: &Reply, email: &str) -> String {
    let token = session.bearer();
    let now = || async {
        let c = f.service.organizations_context(&token).await.unwrap();
        OrganizationScope {
            organization_id: c.state.active.as_ref().unwrap().organization.id.clone(),
            context_version: c.state.context_version,
            organization_version: c.state.active.unwrap().organization.version,
        }
    };
    let scope = f
        .service
        .access_execute(
            &token,
            AccessCommand::CreateScope {
                context: now().await,
                kind: ScopeKind::Work,
                name: "Obra Fictícia HTTP Técnica".into(),
                parent_id: None,
            },
        )
        .await
        .unwrap()
        .state
        .scopes[0]
        .id
        .clone();
    f.service
        .access_execute(
            &token,
            AccessCommand::Grant {
                context: now().await,
                scope_id: scope.clone(),
                user_email: email.into(),
                role: AccessRole::Manager,
                actions: vec![AccessAction::View, AccessAction::ManageTechnical],
                max_amount: "0".parse().unwrap(),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await
        .unwrap();
    scope
}

fn context(state: &Value) -> Value {
    json!({"organization_id": state["state"]["organization"]["id"], "context_version": state["state"]["context_version"]})
}

fn define(current: &Value, scope: &str) -> String {
    json!({"command":"define_obligation","context":context(current),"scope_id":scope,
        "obligation":{"requirement":"art_or_rrt","activity":"execution","gate":"execution_start",
            "origin":"internal_policy","source_location":"Política técnica fictícia, item 1"}})
    .to_string()
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn technical_http_requires_csrf_and_key_and_hides_other_companies() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Técnica").await;
    let b = company(&f, "Construtora Fictícia HTTP Outra").await;
    let anonymous = send(
        &f,
        None,
        "GET",
        "/api/obrigacoes-tecnicas/contexto",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = state(&f, &a, "").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let current = current.json();
    let email = current["state"]["current_user_email"]
        .as_str()
        .unwrap()
        .to_owned();
    let scope = scope_of(&f, &a, &email).await;
    let current = state(&f, &a, "").await.json();
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let url = "/api/obrigacoes-tecnicas/comando";
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(define(&current, &scope)),
        None,
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(define(&current, &scope)),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&define(&current, &scope)).unwrap();
    extra["obligation"]["exempt"] = json!(true);
    let unknown = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(extra.to_string()),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let big = json!({"command":"define_obligation","context":context(&current),"scope_id":scope,
        "obligation":{"requirement":"art","activity":"execution","gate":"execution_start","origin":"internal_policy",
            "source_location":"x".repeat(70_000)}}).to_string();
    let large = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(big),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(
        large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        large.text
    );
    let detail = state(&f, &a, &format!("?referencia={scope}")).await.json();
    assert_eq!(
        detail["state"]["detail"]["obligations"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let key = Uuid::new_v4().to_string();
    let created = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(define(&current, &scope)),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text);
    let replay = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(define(&current, &scope)),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(replay.status, StatusCode::OK, "{}", replay.text);
    assert_eq!(replay.json()["replayed"], true);
    let detail = state(
        &f,
        &a,
        &format!("?referencia={scope}&evento=execution_start"),
    )
    .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.text);
    let detail = detail.json();
    assert_eq!(
        detail["state"]["detail"]["obligations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(detail["state"]["detail"]["pending"][0]["state"], "pending");
    // Consulta inválida.
    for bad in [
        "?evento=pagamento",
        "?data=31/12/2030",
        "?outro=1",
        "?referencia=nao-e-id",
    ] {
        let r = state(&f, &a, bad).await;
        assert!(
            matches!(r.status, StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND),
            "{bad}: {}",
            r.text
        );
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
    // Outra empresa: mesma resposta de inexistente, sem nada da referência.
    let hidden = state(&f, &b, &format!("?referencia={scope}")).await;
    let missing = state(&f, &b, &format!("?referencia={}", Uuid::new_v4())).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text);
    assert_eq!(hidden.text, missing.text);
    assert!(!hidden.text.contains("HTTP Técnica"));
    let other = state(&f, &b, "").await.json();
    let csrf_b = other["csrf"].as_str().unwrap().to_owned();
    let write = send(
        &f,
        Some(&b),
        "POST",
        url,
        Some(define(&other, &scope)),
        Some(&csrf_b),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(write.status, StatusCode::NOT_FOUND, "{}", write.text);
}

#[path = "inbox.rs"]
mod inbox;

#[path = "catalogs.rs"]
mod catalogs;

#[path = "field_diary.rs"]
mod field_diary;

#[path = "quality.rs"]
mod quality;
