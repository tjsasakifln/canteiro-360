//! Issue 23 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, corpo
//! validado e limitado, e contrato de outra empresa ou inexistente com a mesma resposta.
use super::*;

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn contracts_http_requires_csrf_and_key_and_answers_the_same_outside_access() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Contrato").await;
    let anonymous = send(&f, None, "GET", "/api/contratos/contexto", None, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = get(&f, &a, "/api/contratos/contexto").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let current = current.json();
    assert_eq!(current["state"]["contracts"].as_array().unwrap().len(), 0);
    assert_eq!(current["state"]["creatable"].as_array().unwrap().len(), 0);
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let create = json!({"command":"create","context":context(&current),"contract_id":Uuid::new_v4(),
        "perspective":"revenue","kind":"construction","regime":"unit_price","object":"Obra fictícia"})
    .to_string();
    let url = "/api/contratos/comando";
    let key = || Some(Uuid::new_v4().to_string());
    let post = |body: String, csrf: Option<String>, key: Option<String>| {
        let f = &f;
        let a = &a;
        async move {
            send(
                f,
                Some(a),
                "POST",
                url,
                Some(body),
                csrf.as_deref(),
                key.as_deref(),
            )
            .await
        }
    };
    let no_csrf = post(create.clone(), None, key()).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = post(create.clone(), Some(csrf.clone()), None).await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&create).unwrap();
    extra["state"] = json!("formalized");
    let unknown = post(extra.to_string(), Some(csrf.clone()), key()).await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let mut big: Value = serde_json::from_str(&create).unwrap();
    big["object"] = json!("x".repeat(70_000));
    let large = post(big.to_string(), Some(csrf.clone()), key()).await;
    assert_eq!(
        large.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        large.text
    );
    // Referência inexistente no comando e na consulta: a mesma resposta, sem detalhes.
    let missing = post(create.clone(), Some(csrf.clone()), key()).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    let by_id = get(
        &f,
        &a,
        &format!("/api/contratos/contexto?contrato={}", Uuid::new_v4()),
    )
    .await;
    assert_eq!(by_id.status, StatusCode::NOT_FOUND);
    assert_eq!(by_id.text, missing.text);
    for bad in ["?contrato=nao-e-id", "?outro=1"] {
        let r = get(&f, &a, &format!("/api/contratos/contexto{bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.text);
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
}
