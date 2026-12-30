//! Issue 29 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, consulta e
//! arquivo validados, limite do comando, campo desconhecido recusado, versão antiga com a
//! resposta 409 que preserva o formulário e registro de outra empresa, inexistente ou com
//! identificadores trocados com a mesma resposta. O fluxo completo (evidência, aceite,
//! advertência, revisão e fila) é coberto pelos testes da aplicação e pelo navegador.
use super::*;

async fn quality(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/qualidade/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

async fn reviewed_work(f: &Fixture, session: &Reply, email: &str) -> String {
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
                name: "Obra Fictícia HTTP Qualidade".into(),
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
                actions: vec![
                    AccessAction::View,
                    AccessAction::RecordExecution,
                    AccessAction::ReviewMeasurement,
                ],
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

fn command(
    current: &Value,
    action: &str,
    work: &str,
    target: &str,
    version: i64,
    fields: Value,
) -> String {
    json!({"context":context(current),"action":action,"work_id":work,"target_id":target,"expected_version":version,"fields":fields}).to_string()
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn quality_http_requires_csrf_and_key_keeps_form_on_conflict_and_hides_other_companies() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Qualidade").await;
    let b = company(&f, "Construtora Fictícia HTTP Qualidade Outra").await;
    let anonymous = send(&f, None, "GET", "/api/qualidade/contexto", None, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = quality(&f, &a, "").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let email = current.json()["state"]["current_user_email"]
        .as_str()
        .unwrap()
        .to_owned();
    let work = reviewed_work(&f, &a, &email).await;
    let current = quality(&f, &a, &format!("?obra={work}")).await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    let current = current.json();
    let actions = current["state"]["work"]["actions"].as_array().unwrap();
    let open = actions
        .iter()
        .find(|a| a["action"] == "nc_open")
        .expect("abrir NC oferecido");
    let me = open["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "responsible")
        .unwrap()["options"][0]["value"]
        .as_str()
        .unwrap()
        .to_owned();
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let today = current["state"]["today"].as_str().unwrap().to_owned();
    let url = "/api/qualidade/comando";
    let fields = json!({
        "requirement": "Requisito fictício de limpeza do canteiro.",
        "finding": "Constatação fictícia de entulho acumulado na entrada.",
        "responsible": me,
        "due": today,
    });
    let body = command(&current, "nc_open", &work, "", 0, fields.clone());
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
    let mut extra: Value = serde_json::from_str(&body).unwrap();
    extra["multa"] = json!("100.00");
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
    let big = command(
        &current,
        "nc_open",
        &work,
        "",
        0,
        json!({"finding": "x".repeat(70_000)}),
    );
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
    let opened = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(body.clone()),
        Some(&csrf),
        key().as_deref(),
    )
    .await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.text);
    let opened = opened.json();
    let nc = opened["subject"].as_str().unwrap().to_owned();
    assert_eq!(opened["state"]["detail"]["id"], nc.as_str());
    let version = opened["state"]["detail"]["version"].as_i64().unwrap();
    // Versão antiga: 409 com a mensagem que preserva o formulário.
    let stale = command(
        &opened,
        "nc_return",
        &work,
        &nc,
        version + 7,
        json!({"reason":"Motivo fictício de devolução.","due":today}),
    );
    let stale = send(
        &f,
        Some(&a),
        "POST",
        url,
        Some(stale),
        Some(&csrf),
        key().as_deref(),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "{}", stale.text);
    let stale = stale.json();
    assert_eq!(stale["code"], "version_conflict");
    assert!(
        stale["message"]
            .as_str()
            .unwrap()
            .contains("continua no formulário"),
        "{stale}"
    );
    // Consultas e arquivos inválidos.
    for bad in [
        "?outro=1",
        "?obra=nao-e-id",
        &format!("?nc={nc}&advertencia={nc}"),
    ] {
        let r = quality(&f, &a, bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.text);
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
    for bad in [
        format!("?nc={nc}"),
        format!("?nc={nc}&anexo={nc}"),
        "?evidencia=x".into(),
    ] {
        let r = send(
            &f,
            Some(&a),
            "GET",
            &format!("/api/qualidade/arquivo{bad}"),
            None,
            None,
            None,
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.text);
    }
    // Evidência inexistente ou trocada: mesma resposta de fora do acesso.
    let swapped = send(
        &f,
        Some(&a),
        "GET",
        &format!(
            "/api/qualidade/arquivo?nc={nc}&evidencia={}",
            Uuid::new_v4()
        ),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(swapped.status, StatusCode::NOT_FOUND, "{}", swapped.text);
    // Outra empresa: mesma resposta de inexistente, sem nada do registro.
    let hidden = quality(&f, &b, &format!("?obra={work}&nc={nc}")).await;
    let missing = quality(
        &f,
        &b,
        &format!("?obra={}&nc={}", Uuid::new_v4(), Uuid::new_v4()),
    )
    .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text);
    assert_eq!(hidden.text, missing.text);
    assert!(!hidden.text.contains("Qualidade") && !hidden.text.contains("entulho"));
    let file_b = send(
        &f,
        Some(&b),
        "GET",
        &format!(
            "/api/qualidade/arquivo?nc={nc}&evidencia={}",
            Uuid::new_v4()
        ),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(file_b.status, StatusCode::NOT_FOUND, "{}", file_b.text);
    let other = quality(&f, &b, "").await.json();
    let csrf_b = other["csrf"].as_str().unwrap().to_owned();
    let write = send(
        &f,
        Some(&b),
        "POST",
        url,
        Some(command(&other, "nc_open", &work, "", 0, fields)),
        Some(&csrf_b),
        key().as_deref(),
    )
    .await;
    assert_eq!(write.status, StatusCode::NOT_FOUND, "{}", write.text);
    let write = send(
        &f,
        Some(&b),
        "POST",
        url,
        Some(command(&other, "nc_return", &work, &nc, version, json!({}))),
        Some(&csrf_b),
        key().as_deref(),
    )
    .await;
    assert_eq!(write.status, StatusCode::NOT_FOUND, "{}", write.text);
}
