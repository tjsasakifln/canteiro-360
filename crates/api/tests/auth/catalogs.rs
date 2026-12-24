//! Issue 16 pela fronteira HTTP: leituras exigem sessão e não gravam; edição de outra
//! empresa ou inexistente recebe a mesma resposta; o comando exige origem, CSRF e chave
//! de operação, recusa campo desconhecido e arquivo acima do limite, e repete a mesma
//! operação sem gravar de novo.
use super::*;

async fn catalogs(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/catalogos/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

async fn command(f: &Fixture, session: &Reply, csrf: &str, body: Value) -> Sent {
    send(
        f,
        Some(session),
        "POST",
        "/api/catalogos/comando",
        Some(body.to_string()),
        Some(csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn catalogs_http_reads_need_a_session_and_commands_need_origin_csrf_and_key() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Catálogos").await;
    let b = company(&f, "Construtora Fictícia HTTP Catálogos Outra").await;
    let anonymous = send(&f, None, "GET", "/api/catalogos/contexto", None, None, None).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
    let start = catalogs(&f, &a, "").await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.text);
    assert_eq!(start.headers[header::CACHE_CONTROL], "no-store");
    let s = start.json();
    let csrf = s["csrf"].as_str().unwrap().to_owned();
    let org = s["state"]["organization"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let me = s["state"]["people"][0]["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ctx = json!({"organization_id": org, "context_version": s["state"]["context_version"]});
    // O administrador com verificação em duas etapas concede a si a permissão de preparar.
    let grant = command(&f, &a, &csrf, json!({"type":"SetCapability","context":ctx,"user_id":me,"capability":"catalog_manage","granted":true,"reason":"Preparar a base fictícia"})).await;
    assert_eq!(grant.status, StatusCode::OK, "{}", grant.text);
    let created = command(&f, &a, &csrf, json!({"type":"CreateCatalog","context":ctx,"catalog":{"name":"Base fictícia HTTP","source_name":"Fonte fictícia","license_kind":"own","license_holder":"","license_reference":"","license_url":"","license_accessed_on":"","license_valid_until":"","staleness_months":""}})).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text);
    let catalog = created.json()["subject"].as_str().unwrap().to_owned();
    let edition = command(&f, &a, &csrf, json!({"type":"CreateEdition","context":ctx,"edition":{"catalog_id":catalog,"competence":"2021-03","uf":"SC","municipality_code":"","locality_label":"","regime":"not_applicable","source_published_on":""}})).await;
    assert_eq!(edition.status, StatusCode::OK, "{}", edition.text);
    let edition = edition.json()["subject"].as_str().unwrap().to_owned();
    // Leituras repetidas não mudam a versão.
    let path = format!("?edicao={edition}");
    let first = catalogs(&f, &a, &path).await.json();
    let second = catalogs(&f, &a, &path).await.json();
    assert_eq!(first["state"]["edition"], second["state"]["edition"]);
    assert_eq!(first["state"]["edition"]["summary"]["version"], 1);
    // Outra empresa e identificador inexistente: a mesma resposta; malformado é recusado.
    let foreign = catalogs(&f, &b, &path).await;
    let missing = catalogs(&f, &a, &format!("?edicao={}", Uuid::new_v4())).await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.text);
    assert_eq!(foreign.text, missing.text);
    assert!(!foreign.text.contains("Base fictícia HTTP"));
    assert_eq!(
        catalogs(&f, &a, "?edicao=nao-e-id").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        catalogs(&f, &a, "?outro=1").await.status,
        StatusCode::BAD_REQUEST
    );
    // Comando sem CSRF, sem chave, com campo desconhecido e com arquivo acima do limite.
    let file = base64::engine::general_purpose::STANDARD.encode("codigo;descricao;categoria;unidade;preco_unitario\nCIM-001;Cimento fictício;material;kg;0,85\n");
    let submit = json!({"type":"SubmitImport","context":ctx,"edition_id":edition,"edition_version":1,"file_name":"base.csv","numeric_convention":"pt_br","content_base64":file}).to_string();
    let uri = "/api/catalogos/comando";
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(submit.clone()),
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
        Some(submit.clone()),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&submit).unwrap();
    extra["publish"] = json!(true);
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
    let mut huge: Value = serde_json::from_str(&submit).unwrap();
    huge["content_base64"] = json!("A".repeat(7 * 1024 * 1024));
    let too_big = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(huge.to_string()),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(
        too_big.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        too_big.text
    );
    assert!(too_big.text.contains("4 MiB"));
    // Válido, repetido com a mesma chave e com versão antiga.
    let key = Uuid::new_v4().to_string();
    let done = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(submit.clone()),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    assert!(
        done.json()["message"]
            .as_str()
            .unwrap()
            .contains("1 item sem problema"),
        "{}",
        done.text
    );
    assert_eq!(
        catalogs(&f, &a, &path).await.json()["state"]["edition"]["import"]["status"],
        "ready"
    );
    let again = send(
        &f,
        Some(&a),
        "POST",
        uri,
        Some(submit.clone()),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(again.json()["replayed"], true, "{}", again.text);
    // A mesma pessoa que enviou não disponibiliza, mesmo pedindo pelo navegador.
    let view = catalogs(&f, &a, &path).await.json();
    let import = &view["state"]["edition"]["import"];
    let publish = command(&f, &a, &csrf, json!({"type":"PublishEdition","context":ctx,"edition_id":edition,"edition_version":1,"import_id":import["id"],"import_version":import["version"],"reviewed_content_hash":import["content_hash"]})).await;
    assert_eq!(publish.status, StatusCode::FORBIDDEN, "{}", publish.text);
    assert_eq!(publish.json()["code"], "catalog_review_denied");
    // Comando sobre a edição de A a partir de B: a mesma resposta de inexistente.
    let other = catalogs(&f, &b, "").await.json();
    let bctx = json!({"organization_id": other["state"]["organization"]["id"], "context_version": other["state"]["context_version"]});
    let bcsrf = other["csrf"].as_str().unwrap().to_owned();
    let bme = other["state"]["people"][0]["user_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let granted = command(&f, &b, &bcsrf, json!({"type":"SetCapability","context":bctx,"user_id":bme,"capability":"catalog_review","granted":true,"reason":"Revisar a base fictícia"})).await;
    assert_eq!(granted.status, StatusCode::OK, "{}", granted.text);
    let denied = command(&f, &b, &bcsrf, json!({"type":"WithdrawEdition","context":bctx,"edition_id":edition,"edition_version":1,"reason":"Tentativa de outra empresa"})).await;
    assert_eq!(denied.status, StatusCode::NOT_FOUND, "{}", denied.text);
    assert_eq!(denied.text, missing.text);
}

#[path = "compositions.rs"]
mod compositions;

#[path = "budgets.rs"]
mod budgets;
