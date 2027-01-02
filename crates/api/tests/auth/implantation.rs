//! #60. A implantação atravessa origem, sessão, CSRF e autorização no servidor.
use super::{
    native_forms::{exchange, native_private_headers},
    *,
};
use canteiro_contracts::organizations::OrganizationCommand;
use std::collections::BTreeMap;

async fn multipart(
    f: &Fixture,
    session: &Reply,
    parts: &[(&str, &str)],
    file: &str,
) -> (StatusCode, String) {
    let boundary = "canteiro-implantacao-limite";
    let mut body = String::new();
    for (name, value) in parts {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    body.push_str(&format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"arquivo\"; filename=\"implantacao.csv\"\r\nContent-Type: text/csv\r\n\r\n{file}\r\n--{boundary}--\r\n"
    ));
    let request = Request::builder()
        .method("POST")
        .uri("/privado/implantacao/arquivo")
        .header(
            header::COOKIE,
            session.cookie.as_ref().unwrap().split(';').next().unwrap(),
        )
        .header("sec-fetch-site", "same-origin")
        .header("sec-fetch-mode", "navigate")
        .header("sec-fetch-dest", "document")
        .header(header::ORIGIN, ORIGIN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let reply = f.app.clone().oneshot(request).await.unwrap();
    let status = reply.status();
    let bytes = to_bytes(reply.into_body(), 524_288).await.unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn implantation_routes_enforce_origin_csrf_and_server_authorization() {
    let f = Fixture::new().await;
    let (_, password, logged) = f.account().await;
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
        .organizations_execute(
            &token,
            OrganizationCommand::Create {
                name: "Empresa de implantação fictícia".into(),
            },
        )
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

    let (status, headers, html) = exchange(&f, &owner, "/privado/implantacao", None, None).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    native_private_headers(&headers);
    assert!(html.contains("Implantação de obra existente"));
    assert!(html.contains("Nenhuma obra com ordem de início"));
    let (status, _, _) = exchange(
        &f,
        &owner,
        "/privado/implantacao?obra_contrato=sem-separador",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Obra e contrato inventados: o servidor recusa sem revelar existência.
    let (contract, work) = (Uuid::new_v4(), Uuid::new_v4());
    let (status, _, body) = exchange(
        &f,
        &owner,
        &format!("/privado/implantacao?contrato={contract}&obra={work}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _, body) = exchange(
        &f,
        &owner,
        &format!(
            "/privado/implantacao/controle.csv?contrato={contract}&obra={work}&lote={}",
            Uuid::new_v4()
        ),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let csrf = owner.success().csrf;
    let organization = created.state.organizations[0].id.clone();
    let context_version = selected.state.context_version.to_string();
    assert!(!html.contains("name=\"content\""));
    let content = "formato;canteiro-implantacao/1\ntipo;referencia;inicio;fim;quantidade;percentual;valor;reajuste;situacao;descricao;sha256\n";
    let form: BTreeMap<String, String> = [
        ("organization_id", organization.as_str()),
        ("context_version", context_version.as_str()),
        ("csrf", csrf.as_str()),
        ("operation_key", &Uuid::new_v4().to_string()),
        ("action", "load"),
        ("contract", &contract.to_string()),
        ("work", &work.to_string()),
        ("expected_version", "0"),
        ("reason", "Implantação de ensaio"),
        ("content", content),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    for origin in [None, Some("https://other.example.test")] {
        let (status, _, body) =
            exchange(&f, &owner, "/privado/implantacao/acao", Some(&form), origin).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["code"],
            "origin_invalid"
        );
    }
    let mut wrong = form.clone();
    wrong.insert("csrf".into(), "invalid".into());
    let (status, _, body) = exchange(
        &f,
        &owner,
        "/privado/implantacao/acao",
        Some(&wrong),
        Some(ORIGIN),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["code"],
        "csrf_invalid"
    );
    let (status, _, body) = exchange(
        &f,
        &owner,
        "/privado/implantacao/acao",
        Some(&form),
        Some(ORIGIN),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["code"],
        "record_unavailable"
    );

    let key = Uuid::new_v4().to_string();
    let (contract, work) = (contract.to_string(), work.to_string());
    let mut parts = vec![
        ("organization_id", organization.as_str()),
        ("context_version", context_version.as_str()),
        ("csrf", "invalid"),
        ("operation_key", key.as_str()),
        ("contract", contract.as_str()),
        ("work", work.as_str()),
        ("reason", "Implantação de ensaio"),
    ];
    let (status, body) = multipart(&f, &owner, &parts, content).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    parts[2].1 = csrf.as_str();
    let (status, body) = multipart(&f, &owner, &parts, content).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains("record_unavailable"), "{body}");
    // Campo desconhecido antes do arquivo é recusado sem chegar ao serviço.
    let mut extra = parts.clone();
    extra.push(("tenant_id", "outra"));
    let (status, _) = multipart(&f, &owner, &extra, content).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, headers, body) = exchange(&f, &owner, "/api/implantations", None, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    let json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["works"], json!([]));
    f.database.close().await;
}
