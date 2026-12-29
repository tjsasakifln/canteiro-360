//! Issue 22 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, corpo
//! validado, e cotação ou convite de outra empresa, de outra pessoa ou inexistente com a
//! mesma resposta.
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

async fn get(f: &Fixture, s: &Reply, uri: &str) -> Sent {
    send(f, Some(s), "GET", uri, None, None, None).await
}

fn context(state: &Value) -> Value {
    json!({"organization_id": state["state"]["organization"]["id"], "context_version": state["state"]["context_version"]})
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn quotations_http_requires_csrf_and_key_and_answers_the_same_outside_access() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Cotação").await;
    let b = company(&f, "Construtora Fictícia HTTP Cotação Outra").await;
    for uri in [
        "/api/cotacoes/contexto",
        "/api/fornecedor/cotacoes/contexto",
    ] {
        let anonymous = send(&f, None, "GET", uri, None, None, None).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    let current = get(&f, &a, "/api/cotacoes/contexto").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let current = current.json();
    assert_eq!(current["state"]["budgets"].as_array().unwrap().len(), 0);
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let create = json!({"command":"create","context":context(&current),"budget_id":Uuid::new_v4(),
        "revision_id":Uuid::new_v4(),"title":"Cotação fictícia","hide_internal_prices":true})
    .to_string();
    let url = "/api/cotacoes/comando";
    let key = || Some(Uuid::new_v4().to_string());
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(create.clone()),
        None,
        key().as_deref(),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(create.clone()),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&create).unwrap();
    extra["approved"] = json!(true);
    let unknown = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(extra.to_string()),
        Some(&csrf),
        key().as_deref(),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let mut big: Value = serde_json::from_str(&create).unwrap();
    big["criteria"] = json!("x".repeat(1_100_000));
    let large = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(big.to_string()),
        Some(&csrf),
        key().as_deref(),
    )
    .await;
    assert_eq!(
        large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        large.text
    );
    // Orçamento inexistente, cotação inexistente e consulta inválida não dizem nada a mais.
    let missing = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(create.clone()),
        Some(&csrf),
        key().as_deref(),
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    let by_request = get(
        &f,
        &a,
        &format!("/api/cotacoes/contexto?cotacao={}", Uuid::new_v4()),
    )
    .await;
    let by_budget = get(
        &f,
        &a,
        &format!("/api/cotacoes/contexto?orcamento={}", Uuid::new_v4()),
    )
    .await;
    assert_eq!(by_request.status, StatusCode::NOT_FOUND);
    assert_eq!(by_request.text, by_budget.text);
    assert_eq!(by_request.text, missing.text);
    for bad in ["?cotacao=nao-e-id", "?outro=1"] {
        let r = get(&f, &a, &format!("/api/cotacoes/contexto{bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.text);
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
    // Fornecedor: convite de ninguém, identificador inválido e planilha alheia, mesma resposta.
    let supplier = get(&f, &b, "/api/fornecedor/cotacoes/contexto").await;
    assert_eq!(supplier.status, StatusCode::OK, "{}", supplier.text);
    let supplier = supplier.json();
    assert_eq!(
        supplier["state"]["invitations"].as_array().unwrap().len(),
        0
    );
    let csrf_b = supplier["csrf"].as_str().unwrap().to_owned();
    let mut answers = vec![];
    for invitation in [Uuid::new_v4().to_string(), "x".into()] {
        let body = json!({"command":"withdraw","context":context(&supplier),"invitation_id":invitation,"expected_number":1}).to_string();
        let r = send(
            &f,
            Some(&b),
            "POST",
            "/api/fornecedor/cotacoes/comando",
            Some(body),
            Some(&csrf_b),
            key().as_deref(),
        )
        .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.text);
        answers.push(r.text);
    }
    let sheet = get(
        &f,
        &b,
        &format!(
            "/api/fornecedor/cotacoes/planilha?cotacao={}",
            Uuid::new_v4()
        ),
    )
    .await;
    assert_eq!(sheet.status, StatusCode::NOT_FOUND, "{}", sheet.text);
    answers.push(sheet.text);
    assert!(answers.windows(2).all(|w| w[0] == w[1]), "{answers:?}");
    let buyer_sheet = get(
        &f,
        &a,
        &format!("/api/cotacoes/planilha?cotacao={}", Uuid::new_v4()),
    )
    .await;
    assert_eq!(
        buyer_sheet.status,
        StatusCode::NOT_FOUND,
        "{}",
        buyer_sheet.text
    );
}

#[path = "contracts.rs"]
mod contracts;
