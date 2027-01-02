//! #61. API versionada, avisos e tela de integrações pela fronteira HTTP:
//! credencial só no cabeçalho, 401 igual para qualquer falha, 404 igual para
//! registro alheio, espera de um minuto no limite e segredo mostrado uma vez.
use super::{
    native_forms::{exchange, native_private_headers},
    *,
};
use canteiro_contracts::{
    access::{AccessAction, AccessCommand, AccessRole, ScopeKind},
    organizations::{OrganizationCommand, OrganizationScope},
};
use std::collections::BTreeMap;

async fn owner(f: &Fixture, name: &str) -> (Reply, OrganizationScope, String) {
    let (email, password, logged) = f.account().await;
    let setup = f.run(&logged, AuthCommand::StartMfa { password }).await;
    let owner = f
        .run(
            &setup,
            AuthCommand::ConfirmMfa {
                code: super::organizations::authenticator_code(&setup.success().mfa_setup.unwrap()),
            },
        )
        .await;
    let token = owner.bearer();
    let created = f
        .service
        .organizations_execute(&token, OrganizationCommand::Create { name: name.into() })
        .await
        .unwrap();
    let selected = f
        .service
        .organizations_execute(
            &token,
            OrganizationCommand::Select {
                organization_id: created.state.organizations[0].id.clone(),
                expected_context_version: created.state.context_version,
            },
        )
        .await
        .unwrap();
    let active = selected.state.active.as_ref().unwrap();
    let scope = OrganizationScope {
        organization_id: active.organization.id.clone(),
        context_version: selected.state.context_version,
        organization_version: active.organization.version,
    };
    (owner, scope, email)
}

/// Obra fictícia com consulta concedida a quem administra.
async fn work(f: &Fixture, session: &Reply, scope: &OrganizationScope, email: &str) -> String {
    let token = session.bearer();
    let created = f
        .service
        .access_execute(
            &token,
            AccessCommand::CreateScope {
                context: scope.clone(),
                kind: ScopeKind::Work,
                name: "Obra fictícia integrada".into(),
                parent_id: None,
            },
        )
        .await
        .unwrap();
    let id = created.state.scopes[0].id.clone();
    let organization = created.state.organization.as_ref().unwrap();
    let current = OrganizationScope {
        organization_id: organization.id.clone(),
        context_version: created.state.context_version,
        organization_version: organization.version,
    };
    f.service
        .access_execute(
            &token,
            AccessCommand::Grant {
                context: current,
                scope_id: id.clone(),
                user_email: email.into(),
                role: AccessRole::Manager,
                actions: vec![AccessAction::View],
                max_amount: "0".parse().unwrap(),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: None,
                required: false,
            },
        )
        .await
        .unwrap();
    id
}

async fn api(
    f: &Fixture,
    path: &str,
    authorization: Option<&str>,
    cookie: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut request = Request::builder().method("GET").uri(path);
    if let Some(value) = authorization {
        request = request.header(header::AUTHORIZATION, value);
    }
    if let Some(value) = cookie {
        request = request.header(header::COOKIE, value.split(';').next().unwrap());
    }
    let reply = f
        .app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = reply.into_parts();
    let bytes = to_bytes(body, 524_288).await.unwrap();
    (
        parts.status,
        parts.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn form(scope: &OrganizationScope, csrf: &str, pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = [
        ("organization_id", scope.organization_id.as_str()),
        ("context_version", &scope.context_version.to_string()),
        ("csrf", csrf),
        ("operation_key", &Uuid::new_v4().to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    out.extend(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    out
}

/// Data civil daqui a alguns dias, sem depender de biblioteca de datas.
fn date_in(days: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let z = i64::try_from(now / 86_400).unwrap() + days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn secret_in(html: &str) -> String {
    html.split("readonly")
        .nth(1)
        .and_then(|rest| rest.split("value=\"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .expect("segredo na resposta")
        .to_owned()
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn integration_api_header_only_same_401_404_rate_limit_and_secret_once() {
    let f = Fixture::new().await;
    let (a, scope_a, email_a) = owner(&f, "Empresa integração A").await;
    let work_a = work(&f, &a, &scope_a, &email_a).await;
    let (b, scope_b, email_b) = owner(&f, "Empresa integração B").await;
    let work_b = work(&f, &b, &scope_b, &email_b).await;

    // Tela: só SSR, cabeçalhos privados, aviso sobre sistemas públicos.
    let (status, headers, html) = exchange(&f, &a, "/privado/integracoes", None, None).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    native_private_headers(&headers);
    assert!(html.contains("SICOP e SGPe") && html.contains("Criar conexão"));

    // Criar pela tela responde 200 com o segredo, sem redirecionar.
    let csrf = a.success().csrf;
    let expires = date_in(30);
    let create = form(
        &scope_a,
        &csrf,
        &[
            ("action", "create"),
            ("kind", "api_client"),
            ("label", "ERP fictício"),
            ("account_ref", "erp.ficticio"),
            ("permissao_contexto_ler", "yes"),
            ("permissao_escopos_ler", "yes"),
            ("permissao_documentos_ler", "yes"),
            (&format!("obra_{work_a}"), "yes"),
            ("destination_url", ""),
            ("expires_on", &expires),
            ("reason", "Integração de ensaio"),
        ],
    );
    // Origem ausente ou de outro site e CSRF errado: nada é criado.
    for origin in [None, Some("https://other.example.test")] {
        let (status, _, body) =
            exchange(&f, &a, "/privado/integracoes/acao", Some(&create), origin).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["code"],
            "origin_invalid"
        );
    }
    let mut forged = create.clone();
    forged.insert("csrf".into(), "invalid".into());
    let (status, _, body) = exchange(
        &f,
        &a,
        "/privado/integracoes/acao",
        Some(&forged),
        Some(ORIGIN),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["code"],
        "csrf_invalid"
    );
    let (_, _, empty) = exchange(&f, &a, "/privado/integracoes", None, None).await;
    assert!(!empty.contains("ERP fictício"));
    let (status, headers, html) = exchange(
        &f,
        &a,
        "/privado/integracoes/acao",
        Some(&create),
        Some(ORIGIN),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(headers.get(header::LOCATION).is_none());
    native_private_headers(&headers);
    let key = secret_in(&html);
    assert!(key.starts_with("c360_"));
    // Repetir o mesmo envio não mostra o segredo de novo.
    let (status, headers, _) = exchange(
        &f,
        &a,
        "/privado/integracoes/acao",
        Some(&create),
        Some(ORIGIN),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(
        !headers[header::LOCATION]
            .to_str()
            .unwrap()
            .contains("c360_")
    );
    let (_, _, later) = exchange(&f, &a, "/privado/integracoes", None, None).await;
    assert!(!later.contains(&key) && later.contains("ERP fictício"));
    let (_, _, listed) = exchange(&f, &a, "/api/integracoes", None, None).await;
    assert!(!listed.contains(&key[18..]));

    // Sem credencial, com cookie de sessão, com credencial errada: 401 igual.
    let bearer = format!("Bearer {key}");
    let session_cookie = a.cookie.clone().unwrap();
    let wrong = format!("Bearer {}x", &key[..key.len() - 1]);
    let mut refused = vec![];
    for (auth, cookie) in [
        (None, None),
        (None, Some(session_cookie.as_str())),
        (Some(wrong.as_str()), None),
    ] {
        let (status, _, body) = api(&f, "/api/v1/escopos", auth, cookie).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        refused.push(body);
    }
    refused.dedup();
    assert_eq!(refused.len(), 1);
    // Credencial no endereço é recusada antes de qualquer consulta.
    let (status, _, body) = api(
        &f,
        &format!("/api/v1/escopos?token={key}"),
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "api_query_refused");

    let (status, headers, body) = api(&f, "/api/v1/escopos", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(body["itens"][0]["id"], work_a.as_str());
    let (status, _, body) = api(
        &f,
        &format!("/api/v1/escopos/{work_a}/documentos"),
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Obra de outra empresa e identificador inventado: 404 idêntico.
    let (s1, _, other) = api(
        &f,
        &format!("/api/v1/escopos/{work_b}/documentos"),
        Some(&bearer),
        None,
    )
    .await;
    let (s2, _, missing) = api(
        &f,
        &format!("/api/v1/escopos/{}/documentos", Uuid::new_v4()),
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!((s1, s2), (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND));
    assert_eq!(other, missing);
    // Permissão não concedida.
    let (status, _, body) = api(
        &f,
        &format!("/api/v1/operacoes/{}", Uuid::new_v4()),
        Some(&bearer),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "api_scope");

    // Aviso com endereço inexistente ou sem assinatura: 401 igual.
    for path in [
        "/api/v1/webhooks/cx_aaaaaaaaaaaaaaaa",
        "/api/v1/webhooks/qualquer",
    ] {
        let request = Request::builder()
            .method("POST")
            .uri(path)
            .header("x-canteiro-evento", "ev-1")
            .header("x-canteiro-tempo", "1")
            .header("x-canteiro-assinatura", "v1=00")
            .body(Body::from("{}"))
            .unwrap();
        let reply = f.app.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    }

    // Falhas com o mesmo prefixo: limite próprio, com a espera que falta na
    // janela que estourou.
    let prefix = key.split('_').nth(1).unwrap();
    let probe = format!("Bearer c360_{prefix}_{}", "A".repeat(43));
    let mut limited = None;
    for _ in 0..70 {
        let (status, headers, _) = api(&f, "/api/v1/escopos", Some(&probe), None).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = Some(headers);
            break;
        }
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let wait: u32 = limited.expect("limite aplicado")[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    // A credencial verdadeira não é bloqueada por quem só conhece o prefixo.
    let (status, _, _) = api(&f, "/api/v1/escopos", Some(&bearer), None).await;
    assert_eq!(status, StatusCode::OK);
    // Aviso acima de 64 KiB é recusado antes de qualquer leitura: 413.
    let request = Request::builder()
        .method("POST")
        .uri("/api/v1/webhooks/cx_aaaaaaaaaaaaaaaa")
        .header("x-canteiro-evento", "ev-1")
        .header("x-canteiro-tempo", "1")
        .header("x-canteiro-assinatura", "v1=00")
        .body(Body::from(vec![b' '; 70 * 1024]))
        .unwrap();
    let reply = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(reply.status(), StatusCode::PAYLOAD_TOO_LARGE);
    f.database.close().await;
}
