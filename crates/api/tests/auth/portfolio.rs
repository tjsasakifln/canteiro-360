//! Issue 12 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações,
//! coordenadas e rateio revalidados no servidor, decimais como texto e obra de outra
//! empresa ou inexistente com a mesma resposta.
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

async fn state(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/carteira/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

fn context(state: &Value) -> Value {
    json!({"organization_id": state["state"]["organization"]["id"], "context_version": state["state"]["context_version"]})
}

fn work(lat: Value, lon: Value) -> Value {
    json!({"nature":"linear","code":"HTTP-1","road":"VIA-HTTP","dimension":"1.000,5".replace('.', ""),
        "dimension_unit":"m","location":{"municipality":"4299001","latitude":lat,"longitude":lon,"origin":"survey"}})
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn portfolio_http_revalidates_coordinates_and_allocation_and_hides_other_companies() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia Carteira Alfa").await;
    let b = company(&f, "Construtora Fictícia Carteira Beta").await;

    let anonymous = send(&f, None, "GET", "/api/carteira/contexto", None, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let current = state(&f, &a, "").await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.text);
    assert_eq!(current.headers[header::CACHE_CONTROL], "no-store");
    let current = current.json();
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let create = |w: Value| json!({"command":"create_work","context":context(&current),"name":"Obra Fictícia HTTP","work":w});
    let post = |body: Value, csrf: Option<String>, key: bool| {
        let key = key.then(|| Uuid::new_v4().to_string());
        let f = &f;
        let a = &a;
        async move {
            send(
                f,
                Some(a),
                "POST",
                "/api/carteira/comando",
                Some(body.to_string()),
                csrf.as_deref(),
                key.as_deref(),
            )
            .await
        }
    };
    let valid = create(work(json!("-27,5954"), json!("-48,548")));
    let no_csrf = post(valid.clone(), None, true).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);
    let no_key = post(valid.clone(), Some(csrf.clone()), false).await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST);
    // Coordenada como número, campo desconhecido e coordenada inválida: recusados.
    let numeric = post(
        create(work(json!(-27.5954), json!(-48.548))),
        Some(csrf.clone()),
        true,
    )
    .await;
    assert_eq!(numeric.status, StatusCode::BAD_REQUEST);
    assert_eq!(numeric.json()["code"], "invalid_input");
    let mut forged = valid.clone();
    forged["tenant_id"] = json!(Uuid::new_v4());
    assert_eq!(
        post(forged, Some(csrf.clone()), true).await.status,
        StatusCode::BAD_REQUEST
    );
    let swapped = post(
        create(work(json!("-148,5"), json!("-27,6"))),
        Some(csrf.clone()),
        true,
    )
    .await;
    assert_eq!(swapped.status, StatusCode::BAD_REQUEST);
    assert!(
        swapped.json()["message"]
            .as_str()
            .unwrap()
            .contains("invertidas"),
        "{}",
        swapped.text
    );
    let created = post(valid, Some(csrf.clone()), true).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text);
    let created = created.json();
    let work_id = created["subject"].as_str().unwrap().to_owned();
    let detail = &created["state"]["detail"];
    assert_eq!(detail["input"]["location"]["latitude"], "-27,5954");
    assert_eq!(detail["input"]["dimension"], "1000,5");
    assert_eq!(created["state"]["map"].as_array().unwrap().len(), 1);
    assert!(created["state"]["map"][0]["x"].is_i64());

    // Rateio aberto: recusado com a parcela faltante; fechado: gravado.
    let version = detail["version"].as_i64().unwrap();
    let allocation = |lines: Value| {
        json!({"command":"save_allocation","context":context(&current),"work_id":work_id,
            "expected_version":version,"lines":lines})
    };
    let open = post(
        allocation(
            json!([{"municipality":"4299001","percent":"60","dimension":"600"},
            {"municipality":"4299002","percent":"27,5","dimension":"275"}]),
        ),
        Some(csrf.clone()),
        true,
    )
    .await;
    assert_eq!(open.status, StatusCode::BAD_REQUEST);
    assert_eq!(open.json()["code"], "allocation_open");
    assert!(
        open.json()["message"]
            .as_str()
            .unwrap()
            .contains("faltam 12,5% e 125,5 m")
    );
    let closed = post(
        allocation(
            json!([{"municipality":"4299001","percent":"60","dimension":"600,3"},
            {"municipality":"4299002","percent":"40","dimension":"400,2"}]),
        ),
        Some(csrf.clone()),
        true,
    )
    .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.text);

    // Municípios: lista fictícia da UF, UF inválida recusada.
    let towns = send(
        &f,
        Some(&a),
        "GET",
        "/api/carteira/municipios?uf=SC",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(towns.status, StatusCode::OK);
    assert!(towns.json().as_array().unwrap().len() >= 3);
    let bad_uf = send(
        &f,
        Some(&a),
        "GET",
        "/api/carteira/municipios?uf=XX",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(bad_uf.status, StatusCode::BAD_REQUEST);

    // Outra empresa: a obra de A responde como inexistente, sem nome nem coordenada.
    let foreign = state(&f, &b, &format!("?obra={work_id}")).await;
    let missing = state(&f, &b, &format!("?obra={}", Uuid::new_v4())).await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND);
    assert_eq!(foreign.text, missing.text);
    assert!(!foreign.text.contains("Obra Fictícia HTTP"));
    let b_list = state(&f, &b, "").await.json();
    assert_eq!(b_list["state"]["total"], 0);
    // Filtros inválidos.
    assert_eq!(
        state(&f, &a, "?natureza=ponte").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        state(&f, &a, "?uf=ZZ").await.status,
        StatusCode::BAD_REQUEST
    );
    let filtered = state(&f, &a, "?natureza=linear&uf=SC&busca=http")
        .await
        .json();
    assert_eq!(filtered["state"]["total"], 1);
}

/// Revisão 012, M-8: obra da mesma empresa sem Consultar responde como inexistente pelo
/// endereço direto, igual a uma obra de outra empresa.
#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn portfolio_http_same_company_work_without_access_is_not_found() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia Carteira Gama").await;
    let current = state(&f, &a, "").await.json();
    let csrf = current["csrf"].as_str().unwrap().to_owned();
    let mut w = work(json!(""), json!(""));
    w["code"] = json!("HTTP-SEM-ACESSO");
    let created = send(
        &f,
        Some(&a),
        "POST",
        "/api/carteira/comando",
        Some(json!({"command":"create_work","context":context(&current),"name":"Obra Fictícia Reservada","work":w}).to_string()),
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text);
    let work_id = created.json()["subject"].as_str().unwrap().to_owned();

    // Pessoa convidada para a mesma empresa, sem nenhum acesso por obra.
    let (email, _, member) = f.account().await;
    let owner = a.bearer();
    let org = f.service.organizations_context(&owner).await.unwrap();
    let active = org.state.active.as_ref().unwrap().organization.clone();
    let invited = f
        .service
        .organizations_execute(
            &owner,
            OrganizationCommand::Invite {
                scope: canteiro_contracts::organizations::OrganizationScope {
                    organization_id: active.id.clone(),
                    context_version: org.state.context_version,
                    organization_version: active.version,
                },
                email,
                role: canteiro_contracts::organizations::OrganizationRole::Member,
                valid_for_hours: 24,
                membership_valid_until: None,
            },
        )
        .await
        .unwrap();
    let token = member.bearer();
    f.service
        .organizations_execute(
            &token,
            OrganizationCommand::AcceptInvitation {
                token: invited.invitation_code.unwrap(),
            },
        )
        .await
        .unwrap();
    let context = f.service.organizations_context(&token).await.unwrap();
    f.service
        .organizations_execute(
            &token,
            OrganizationCommand::Select {
                organization_id: active.id.clone(),
                expected_context_version: context.state.context_version,
            },
        )
        .await
        .unwrap();
    let hidden = state(&f, &member, &format!("?obra={work_id}")).await;
    let missing = state(&f, &member, &format!("?obra={}", Uuid::new_v4())).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{}", hidden.text);
    assert_eq!(hidden.text, missing.text);
    assert!(!hidden.text.contains("Obra Fictícia Reservada"));
    assert_eq!(state(&f, &member, "").await.json()["state"]["total"], 0);
}
