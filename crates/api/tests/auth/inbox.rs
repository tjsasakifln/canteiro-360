//! Issue 15 pela fronteira HTTP: rotas GET só leem, o link do item revalida a sessão e
//! responde igual para item inexistente, malformado ou de outra empresa, e o comando da
//! caixa exige origem, CSRF e chave de operação.
use super::*;

async fn inbox(f: &Fixture, session: &Reply) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        "/api/pendencias/contexto",
        None,
        None,
        None,
    )
    .await
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn inbox_http_reads_without_effect_and_commands_need_csrf_and_key() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Pendências").await;
    let b = company(&f, "Construtora Fictícia HTTP Pendências Outra").await;
    for uri in [
        "/api/pendencias/contexto",
        "/api/pendencias/resumo",
        "/api/pendencias/item?empresa=00000000-0000-4000-8000-000000000001&item=00000000-0000-4000-8000-000000000002",
    ] {
        let r = send(&f, None, "GET", uri, None, None, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{uri}: {}", r.text);
        assert!(!r.text.contains("Pendências Outra"));
    }
    let empty = inbox(&f, &a).await;
    assert_eq!(empty.status, StatusCode::OK, "{}", empty.text);
    assert_eq!(empty.headers[header::CACHE_CONTROL], "no-store");
    // Um convite gera o acompanhamento para quem convidou.
    let token = a.bearer();
    let c = f.service.organizations_context(&token).await.unwrap();
    let org = c.state.active.as_ref().unwrap().organization.id.clone();
    f.service
        .organizations_execute(
            &token,
            OrganizationCommand::Invite {
                scope: OrganizationScope {
                    organization_id: org.clone(),
                    context_version: c.state.context_version,
                    organization_version: c.state.active.unwrap().organization.version,
                },
                email: format!("convite-{}@example.invalid", Uuid::new_v4()),
                role: canteiro_contracts::organizations::OrganizationRole::Member,
                valid_for_hours: 24,
                membership_valid_until: None,
            },
        )
        .await
        .unwrap();
    let before = inbox(&f, &a).await.json();
    let item = before["state"]["groups"][0]["items"][0].clone();
    let id = item["id"].as_str().unwrap().to_owned();
    assert_eq!(item["link"], format!("/pendencias/{org}/{id}"));
    // O link só lê: duas leituras não mudam versão nem comunicação.
    let url = format!("/api/pendencias/item?empresa={org}&item={id}");
    for _ in 0..2 {
        let r = send(&f, Some(&a), "GET", &url, None, None, None).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text);
        assert_eq!(r.headers[header::CACHE_CONTROL], "no-store");
    }
    let after = inbox(&f, &a).await.json();
    assert_eq!(before["state"]["groups"], after["state"]["groups"]);
    // Inexistente, malformado e de outra empresa: a mesma resposta.
    let missing = send(
        &f,
        Some(&a),
        "GET",
        &format!("/api/pendencias/item?empresa={org}&item={}", Uuid::new_v4()),
        None,
        None,
        None,
    )
    .await;
    let malformed = send(
        &f,
        Some(&a),
        "GET",
        &format!("/api/pendencias/item?empresa={org}&item=nao-e-id"),
        None,
        None,
        None,
    )
    .await;
    let foreign = send(&f, Some(&b), "GET", &url, None, None, None).await;
    for r in [&missing, &malformed, &foreign] {
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.text);
        assert_eq!(r.text, missing.text);
        assert!(!r.text.contains("convite-"));
    }
    // Comando: sem CSRF, sem chave, com campo desconhecido e válido com repetição.
    let csrf = after["csrf"].as_str().unwrap().to_owned();
    let mute = json!({"type":"mute","context":{"organization_id":org,"context_version":after["state"]["context_version"]},
        "item_id":id,"item_version":item["version"]})
    .to_string();
    let command = "/api/pendencias/comando";
    let no_csrf = send(
        &f,
        Some(&a),
        "POST",
        command,
        Some(mute.clone()),
        None,
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = send(
        &f,
        Some(&a),
        "POST",
        command,
        Some(mute.clone()),
        Some(&csrf),
        None,
    )
    .await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra: Value = serde_json::from_str(&mute).unwrap();
    extra["approve"] = json!(true);
    let unknown = send(
        &f,
        Some(&a),
        "POST",
        command,
        Some(extra.to_string()),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let key = Uuid::new_v4().to_string();
    let done = send(
        &f,
        Some(&a),
        "POST",
        command,
        Some(mute.clone()),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    let again = send(
        &f,
        Some(&a),
        "POST",
        command,
        Some(mute.clone()),
        Some(&csrf),
        Some(&key),
    )
    .await;
    assert_eq!(again.json()["replayed"], true);
    let stale = send(
        &f,
        Some(&a),
        "POST",
        command,
        Some(mute),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT, "{}", stale.text);
    // Outra empresa não altera o item pelo identificador.
    let other = inbox(&f, &b).await.json();
    let foreign_mute = json!({"type":"unmute","context":{"organization_id":other["state"]["organization"]["id"],"context_version":other["state"]["context_version"]},
        "item_id":id,"item_version":item["version"].as_i64().unwrap() + 1})
    .to_string();
    let denied = send(
        &f,
        Some(&b),
        "POST",
        command,
        Some(foreign_mute),
        Some(other["csrf"].as_str().unwrap()),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(denied.status, StatusCode::NOT_FOUND, "{}", denied.text);
    let summary = send(
        &f,
        Some(&a),
        "GET",
        "/api/pendencias/resumo",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(summary.status, StatusCode::OK);
    assert_eq!(summary.json()["open"], 1);
}
