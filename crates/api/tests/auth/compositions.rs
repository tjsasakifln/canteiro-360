//! Issue 17 pela fronteira HTTP: leituras exigem sessão e não gravam; composição de outra
//! empresa ou inexistente recebe a mesma resposta; o comando exige origem, CSRF e chave
//! de operação, recusa campo desconhecido e faixa inválida sem gravar, e repete a mesma
//! operação sem gravar de novo.
use super::*;

async fn compositions(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/composicoes/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

async fn ccommand(f: &Fixture, session: &Reply, csrf: &str, body: Value) -> Sent {
    send(
        f,
        Some(session),
        "POST",
        "/api/composicoes/comando",
        Some(body.to_string()),
        Some(csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn compositions_http_reads_need_a_session_and_commands_need_origin_csrf_and_key() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Composições").await;
    let b = company(&f, "Construtora Fictícia HTTP Composições Outra").await;
    let anonymous = send(
        &f,
        None,
        "GET",
        "/api/composicoes/contexto",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
    let start = catalogs(&f, &a, "").await.json();
    let csrf = start["csrf"].as_str().unwrap().to_owned();
    let org = start["state"]["organization"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let me = start["state"]["people"][0]["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ctx = json!({"organization_id": org, "context_version": start["state"]["context_version"]});
    let grant = command(&f, &a, &csrf, json!({"type":"SetCapability","context":ctx,"user_id":me,"capability":"catalog_manage","granted":true,"reason":"Preparar composições fictícias"})).await;
    assert_eq!(grant.status, StatusCode::OK, "{}", grant.text);
    let read = compositions(&f, &a, "").await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text);
    assert_eq!(read.headers[header::CACHE_CONTROL], "no-store");
    let state = read.json();
    assert_eq!(state["state"]["policy"], "C360-PRECO-1");
    assert_eq!(state["state"]["permissions"]["manage"], true);
    // Inexistente, de outra empresa e malformado: a mesma resposta, sem conteúdo.
    let missing = compositions(&f, &a, &format!("?composicao={}", Uuid::new_v4())).await;
    let malformed = compositions(&f, &a, "?composicao=nao-e-id").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.text);
    assert_eq!(malformed.text, missing.text);
    assert_eq!(
        compositions(&f, &a, "?outro=1").await.status,
        StatusCode::BAD_REQUEST
    );
    // Comando sem CSRF, sem chave, com campo desconhecido e com desconto acima de 100%.
    let uri = "/api/composicoes/comando";
    let parameters = |discount: &str| json!({"base_month":"2026-03","reference_label":"Tabela fictícia","reference_salary":"","hours_per_month":"","charges_percent":"","charges_mode":"incorporated","bdi_percent":"20","bdi_mode":"apply","discount_percent":discount,"equipment_interest_percent":""});
    let create = json!({"type":"CreateParameterSet","context":ctx,"name":"Conjunto fictício HTTP","parameters":parameters("10")}).to_string();
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(create.clone()),
        None,
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(create.clone()),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&create).unwrap();
    extra["published"] = json!(true);
    let unknown = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(extra.to_string()),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let over = json!({"type":"CreateParameterSet","context":ctx,"name":"Desconto inválido","parameters":parameters("150")}).to_string();
    let over = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(over),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(over.status, StatusCode::BAD_REQUEST, "{}", over.text);
    assert!(over.text.contains("entre 0% e 100%"), "{}", over.text);
    assert_eq!(
        compositions(&f, &a, "").await.json()["state"]["parameter_sets"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    // Válido e repetido com a mesma chave: um só conjunto.
    let key = Uuid::new_v4().to_string();
    let done = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(create.clone()),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    let again = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(create.clone()),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(again.json()["replayed"], true, "{}", again.text);
    let sets = compositions(&f, &a, "").await.json();
    let sets = sets["state"]["parameter_sets"].as_array().unwrap().clone();
    assert_eq!(sets.len(), 1);
    // Quem preparou não publica, mesmo pedindo pelo navegador.
    let set = sets[0]["id"].as_str().unwrap().to_owned();
    let publish = json!({"type":"PublishParameterRevision","context":ctx,"set_id":set,"revision":1,"expected_version":1});
    let denied = ccommand(&f, &a, &csrf, publish).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text);
    assert_eq!(denied.json()["code"], "composition_review_denied");
    // Comando sobre o conjunto de A a partir de B: a mesma resposta de inexistente.
    let other = catalogs(&f, &b, "").await.json();
    let bctx = json!({"organization_id": other["state"]["organization"]["id"], "context_version": other["state"]["context_version"]});
    let bcsrf = other["csrf"].as_str().unwrap().to_owned();
    let bme = other["state"]["people"][0]["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let granted = command(&f, &b, &bcsrf, json!({"type":"SetCapability","context":bctx,"user_id":bme,"capability":"catalog_review","granted":true,"reason":"Revisar composições fictícias"})).await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.text);
    let foreign = ccommand(&f, &b, &bcsrf, json!({"type":"PublishParameterRevision","context":bctx,"set_id":set,"revision":1,"expected_version":1})).await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.text);
    assert_eq!(foreign.json()["code"], "composition_unavailable");
    let foreign_read = compositions(&f, &b, "").await.json();
    assert_eq!(
        foreign_read["state"]["parameter_sets"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}
