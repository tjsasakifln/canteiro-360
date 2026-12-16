//! Issue 11 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, CNPJ
//! revalidado no servidor, documento sempre como texto (inclusive na exportação),
//! empresa errada igual a inexistente e limite do texto de importação.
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

async fn state(f: &Fixture, session: &Reply) -> Value {
    let reply = send(
        f,
        Some(session),
        "GET",
        "/api/cadastros/contexto",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    reply.json()
}

fn context(state: &Value) -> Value {
    json!({"organization_id": state["state"]["organization"]["id"], "context_version": state["state"]["context_version"]})
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn parties_http_validates_documents_hides_other_companies_and_exports_text() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Alfa").await;
    let b = company(&f, "Construtora Fictícia HTTP Beta").await;

    // Sem sessão, sem CSRF ou sem origem: nada é consultado nem gravado.
    let anonymous = send(&f, None, "GET", "/api/cadastros/contexto", None, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = state(&f, &a).await;
    let create = |tax_id: Value| {
        json!({"command":"create_party","context":context(&current),"kind":"company","tax_id":tax_id,
            "party":{"name":"Fornecedora HTTP","client":false,"supplier":true}})
    };
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        "/api/cadastros/comando",
        Some(create(json!("12ABC34501DE35")).to_string()),
        None,
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);
    let csrf = current["csrf"].as_str().unwrap();
    let post = |body: Value, key: bool| {
        let key = key.then(|| Uuid::new_v4().to_string());
        let f = &f;
        let a = &a;
        async move {
            send(
                f,
                Some(a),
                "POST",
                "/api/cadastros/comando",
                Some(body.to_string()),
                Some(csrf),
                key.as_deref(),
            )
            .await
        }
    };
    // Documento inválido, número no lugar de texto e falta da chave de operação.
    let invalid = post(create(json!("12ABC34501DE36")), true).await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.json()["code"], "cnpj_invalid");
    assert!(!invalid.text.contains("12ABC34501DE36"));
    let numeric = post(create(json!(11222333000181_u64)), true).await;
    assert_eq!(numeric.status, StatusCode::BAD_REQUEST);
    assert_eq!(numeric.json()["code"], "invalid_input");
    let without_key = post(create(json!("12ABC34501DE35")), false).await;
    assert_eq!(without_key.status, StatusCode::BAD_REQUEST);
    assert_eq!(without_key.json()["code"], "operation_key_required");
    let forged = post(
        json!({"command":"create_party","context":context(&current),"kind":"company","tax_id":"12ABC34501DE35",
            "party":{"name":"Forjada","client":true,"supplier":false},"tenant_id":Uuid::new_v4()}),
        true,
    )
    .await;
    assert_eq!(forged.status, StatusCode::BAD_REQUEST);
    // Válido: minúsculas e pontuação viram o documento normalizado, com letras.
    let created = post(create(json!("12.abc.345/01de-35")), true).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text);
    let created = created.json();
    assert_eq!(
        created["state"]["detail"]["summary"]["document"],
        "12.ABC.345/01DE-35"
    );
    assert!(created["state"]["detail"]["bank_accounts"].is_null());
    let zero = post(create(json!("01234567000195")), true).await;
    assert_eq!(zero.status, StatusCode::OK);

    // Exportação: documento como texto, letras e zeros preservados.
    let org = current["state"]["organization"]["id"].as_str().unwrap();
    let version = current["state"]["context_version"].as_i64().unwrap();
    let export = send(
        &f,
        Some(&a),
        "GET",
        &format!("/api/cadastros/exportar.tsv?organization_id={org}&context_version={version}"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(export.status, StatusCode::OK);
    assert!(
        export.headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/tab-separated-values")
    );
    assert!(export.text.contains("\t12ABC34501DE35\t"));
    assert!(export.text.contains("\t01234567000195\t"));

    // Outra empresa: consulta igual à de um documento livre; acesso direto igual a inexistente.
    let b_state = state(&f, &b).await;
    let b_created = send(
        &f,
        Some(&b),
        "POST",
        "/api/cadastros/comando",
        Some(
            json!({"command":"create_party","context":context(&b_state),"kind":"company","tax_id":"A1B2C3D4000193",
                "party":{"name":"Só de Beta","client":true,"supplier":false}})
            .to_string(),
        ),
        b_state["csrf"].as_str(),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(b_created.status, StatusCode::OK);
    let b_id = b_created.json()["subject"].as_str().unwrap().to_owned();
    let lookup = |doc: &str| json!({"command":"lookup","context":context(&current),"kind":"company","tax_id":doc});
    let foreign = post(lookup("A1B2C3D4000193"), false).await;
    let free = post(lookup("ZZZZZZZZ000191"), false).await;
    assert_eq!(foreign.status, free.status);
    assert_eq!(foreign.json()["message"], free.json()["message"]);
    assert!(foreign.json()["lookup"]["existing"].is_null());
    let mut answers = vec![];
    for id in [b_id, Uuid::new_v4().to_string()] {
        let reply = post(
            json!({"command":"update_party","context":context(&current),"party_id":id,"expected_version":1,
                "party":{"name":"Tomada","client":true,"supplier":false}}),
            true,
        )
        .await;
        answers.push((
            reply.status,
            reply.json()["code"].clone(),
            reply.json()["message"].clone(),
        ));
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0].0, StatusCode::NOT_FOUND);
    let detail = send(
        &f,
        Some(&a),
        "GET",
        &format!("/api/cadastros/contexto?cadastro={}", Uuid::new_v4()),
        None,
        None,
        None,
    )
    .await;
    assert!(detail.json()["state"]["detail"].is_null());

    // Texto de importação acima do limite: recusa clara antes de qualquer leitura.
    let large = post(
        json!({"command":"import_preview","context":context(&current),"text":"PJ;".repeat(110_000)}),
        false,
    )
    .await;
    assert_eq!(large.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(large.json()["code"], "payload_too_large");
}

/// Revisão da issue 11 (M6 e B1): o termo de busca não vai no endereço; vai em cabeçalho
/// próprio, e o início de um CPF não encontra pessoa física sem Ver CPF completo.
#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn parties_http_search_stays_out_of_the_address_and_never_matches_cpf() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Busca").await;
    let current = state(&f, &a).await;
    let csrf = current["csrf"].as_str().unwrap();
    for (kind, tax_id, name) in [
        ("person", "012.345.678-90", "Pessoa Fictícia Busca"),
        ("company", "01234567000195", "Empresa Fictícia Busca"),
    ] {
        let body = json!({"command":"create_party","context":context(&current),"kind":kind,"tax_id":tax_id,
            "party":{"name":name,"client":false,"supplier":true}});
        let reply = send(
            &f,
            Some(&a),
            "POST",
            "/api/cadastros/comando",
            Some(body.to_string()),
            Some(csrf),
            Some(&Uuid::new_v4().to_string()),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    }
    // Endereço com o termo: recusado, nada é consultado.
    let in_address = send(
        &f,
        Some(&a),
        "GET",
        "/api/cadastros/contexto?busca=01234567890",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(in_address.status, StatusCode::BAD_REQUEST);
    assert!(!in_address.text.contains("01234567890"));
    let search = |term: &'static str| {
        let cookie = a
            .cookie
            .as_ref()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let app = f.app.clone();
        async move {
            let response = app
                .oneshot(
                    Request::builder()
                        .method("GET")
                        .uri("/api/cadastros/contexto")
                        .header(header::COOKIE, cookie)
                        .header("x-canteiro-busca", term)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
                .await
                .unwrap();
            (
                status,
                serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null),
            )
        }
    };
    let (status, found) = search("012").await;
    assert_eq!(status, StatusCode::OK);
    let kinds: Vec<&str> = found["state"]["parties"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        vec!["company"],
        "o administrador sem Ver CPF completo não busca CPF"
    );
    let (status, found) = search("Pessoa%20Fict%C3%ADcia").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(found["state"]["query"], "Pessoa Fictícia");
    assert_eq!(found["state"]["parties"][0]["document"], "***.345.678-**");
    let (status, _) = search("%C3").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
