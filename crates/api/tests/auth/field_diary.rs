//! Issue 28 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, consulta
//! validada, limite do envio, obra de outra empresa ou inexistente com a mesma resposta e
//! recusa com a saída real em obra sem contrato Em andamento. O fluxo completo (contrato
//! Em andamento, fotos, confirmação e revisões) é coberto pelos testes da aplicação e pelo
//! teste de navegador.
use super::*;

async fn diary(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/diario-obra/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

async fn work_of(f: &Fixture, session: &Reply, email: &str) -> String {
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
                name: "Obra Fictícia HTTP Diário".into(),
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
                role: AccessRole::Inspector,
                actions: vec![AccessAction::View, AccessAction::RecordExecution],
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

fn create(current: &Value, work: &str, date: &str) -> String {
    json!({"command":"create","context":context(current),"work_id":work,"date":date}).to_string()
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn field_diary_http_requires_csrf_and_key_and_hides_other_companies() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Diário").await;
    let b = company(&f, "Construtora Fictícia HTTP Diário Outra").await;
    let anonymous = send(
        &f,
        None,
        "GET",
        "/api/diario-obra/contexto",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = diary(&f, &a, "").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let email = current.json()["state"]["current_user_email"]
        .as_str()
        .unwrap()
        .to_owned();
    let work = work_of(&f, &a, &email).await;
    let current = diary(&f, &a, &format!("?obra={work}")).await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    let current = current.json();
    assert_eq!(current["state"]["work"]["can_record"], true);
    assert!(
        current["state"]["work"]["notice"]
            .as_str()
            .unwrap()
            .contains("ordem de início"),
        "{}",
        current["state"]["work"]["notice"]
    );
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let url = "/api/diario-obra/comando";
    let today = current["state"]["today"].as_str().unwrap().to_owned();
    let body = create(&current, &work, &today);
    let key = || Some(Uuid::new_v4().to_string());
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(body.clone()),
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
        Some(body.clone()),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    // A coordenada nunca vem do cliente: campo desconhecido é recusado.
    let mut extra: Value = serde_json::from_str(&body).unwrap();
    extra["latitude"] = json!("-30.1");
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
    let big = json!({"command":"create","context":context(&current),"work_id":work,"date":"x".repeat(70_000)}).to_string();
    let large = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(big),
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
    // Sem contrato Em andamento: recusa com a saída real, nada gravado.
    let refused = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(body.clone()),
        Some(&csrf),
        key().as_deref(),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.text);
    let refused = refused.json();
    assert_eq!(refused["code"], "invalid_input", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("contrato Em andamento"),
        "{refused}"
    );
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("Nada foi gravado"),
        "{refused}"
    );
    // Consultas inválidas.
    for bad in [
        "?revisao=abc",
        "?em=31/12/2030",
        "?outro=1",
        "?obra=nao-e-id",
        "?revisao=100",
    ] {
        let r = diary(&f, &a, bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.text);
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
    let report = send(
        &f,
        Some(&a),
        "GET",
        &format!("/api/diario-obra/relatorio?obra={work}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(report.status, StatusCode::BAD_REQUEST, "{}", report.text);
    assert!(
        report.text.contains("revisão confirmada"),
        "{}",
        report.text
    );
    // Outra empresa: mesma resposta de inexistente, sem nada da obra.
    let hidden = diary(&f, &b, &format!("?obra={work}")).await;
    let missing = diary(&f, &b, &format!("?obra={}", Uuid::new_v4())).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text);
    assert_eq!(hidden.text, missing.text);
    assert!(!hidden.text.contains("HTTP Diário"));
    let other = diary(&f, &b, "").await.json();
    let csrf_b = other["csrf"].as_str().unwrap().to_owned();
    let write = send(
        &f,
        Some(&b),
        "POST",
        url,
        Some(create(&other, &work, &today)),
        Some(&csrf_b),
        key().as_deref(),
    )
    .await;
    assert_eq!(write.status, StatusCode::NOT_FOUND, "{}", write.text);
    let report = send(
        &f,
        Some(&b),
        "GET",
        &format!(
            "/api/diario-obra/relatorio?obra={work}&diario={}&revisao=1",
            Uuid::new_v4()
        ),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(report.status, StatusCode::NOT_FOUND, "{}", report.text);
}
