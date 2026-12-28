//! Issue 18 pela fronteira HTTP: leitura exige sessão e não grava; orçamento de outra
//! empresa, inexistente ou malformado recebe a mesma resposta; o comando exige CSRF e chave
//! de operação, recusa campo desconhecido sem gravar e repete a mesma operação sem gravar
//! de novo; a planilha só muda com a reserva de edição.
use super::*;

async fn budgets(f: &Fixture, session: &Reply, query: &str) -> Sent {
    send(
        f,
        Some(session),
        "GET",
        &format!("/api/orcamentos/contexto{query}"),
        None,
        None,
        None,
    )
    .await
}

async fn bsend(
    f: &Fixture,
    session: &Reply,
    csrf: Option<&str>,
    key: Option<&str>,
    body: &Value,
) -> Sent {
    send(
        f,
        Some(session),
        "POST",
        "/api/orcamentos/comando",
        Some(body.to_string()),
        csrf,
        key,
    )
    .await
}

/// Obra, contrato e referência de orçamento criados em Permissões pelo administrador.
async fn budget_scope(f: &Fixture, session: &Reply) -> (String, String) {
    let token = session.bearer();
    let now = || async {
        let c = f.service.organizations_context(&token).await.unwrap();
        OrganizationScope {
            organization_id: c.state.active.as_ref().unwrap().organization.id.clone(),
            context_version: c.state.context_version,
            organization_version: c.state.active.unwrap().organization.version,
        }
    };
    let mut parent = None;
    let mut ids = vec![];
    for (kind, name) in [
        (ScopeKind::Work, "Obra fictícia HTTP Orçamento"),
        (ScopeKind::Contract, "Contrato fictício HTTP Orçamento"),
        (ScopeKind::Budget, "Orçamento fictício HTTP"),
    ] {
        let state = f
            .service
            .access_execute(
                &token,
                AccessCommand::CreateScope {
                    context: now().await,
                    kind,
                    name: name.into(),
                    parent_id: parent.clone(),
                },
            )
            .await
            .unwrap()
            .state;
        let id = state
            .scopes
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
            .clone();
        parent = Some(id.clone());
        ids.push(id);
    }
    (ids[0].clone(), ids[2].clone())
}

#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn budgets_http_reads_need_a_session_and_commands_need_csrf_key_and_lease() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Orçamentos").await;
    let b = company(&f, "Construtora Fictícia HTTP Orçamentos Outra").await;
    let anonymous = send(
        &f,
        None,
        "GET",
        "/api/orcamentos/contexto",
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
    let (work, scope) = budget_scope(&f, &a).await;
    let start = budgets(&f, &a, "").await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.text);
    assert_eq!(start.headers[header::CACHE_CONTROL], "no-store");
    let s = start.json();
    assert_eq!(s["state"]["policy"], "C360-ORCAMENTO-1");
    assert_eq!(s["state"]["administer"], true);
    let csrf = s["csrf"].as_str().unwrap().to_owned();
    let ctx = json!({"organization_id": s["state"]["organization"]["id"], "context_version": s["state"]["context_version"]});
    let create = json!({"command":"create_budget","context":ctx,"scope_id":scope,"nature":"work","title":"Reforma fictícia HTTP","work_id":work,"variation_name":"Bloco A"});
    // Sem CSRF, sem chave e com campo desconhecido: recusado sem gravar.
    let key = Uuid::new_v4().to_string();
    let no_csrf = bsend(&f, &a, None, Some(&key), &create).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = bsend(&f, &a, Some(&csrf), None, &create).await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra = create.clone();
    extra["approved"] = json!(true);
    let unknown = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &extra,
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    assert!(
        budgets(&f, &a, "").await.json()["state"]["budgets"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Válido e repetido com a mesma chave: um só orçamento.
    let done = bsend(&f, &a, Some(&csrf), Some(&key), &create).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    let again = bsend(&f, &a, Some(&csrf), Some(&key), &create).await;
    assert_eq!(again.json()["replayed"], true, "{}", again.text);
    let list = budgets(&f, &a, "").await.json();
    assert_eq!(list["state"]["budgets"].as_array().unwrap().len(), 1);
    // Leitura repetida do orçamento não muda a versão nem abre edição.
    let path = format!("?orcamento={scope}");
    let first = budgets(&f, &a, &path).await.json();
    let second = budgets(&f, &a, &path).await.json();
    assert_eq!(first["state"]["budget"]["revision"]["version"], 1);
    assert_eq!(first["state"]["budget"], second["state"]["budget"]);
    assert!(first["state"]["budget"]["revision"]["allocation"].is_null());
    let revision = first["state"]["budget"]["revision"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Administrador sem ser gestor não altera a planilha pelo navegador.
    let open = json!({"command":"open_edit","context":ctx,"revision_id":revision});
    let denied = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &open,
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text);
    assert_eq!(denied.json()["code"], "budget_forbidden");
    let sheet = json!({"command":"sheet","context":ctx,"revision_id":revision,"lease_id":Uuid::new_v4(),"expected_version":1,
        "change":{"change":"add_node","kind":"group","parent_id":null,"title":"Grupo forjado","service_group_id":null}});
    let forged = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &sheet,
    )
    .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN, "{}", forged.text);
    // Revisão 018, M2: gestor com vínculo de edição, mas sem reserva, também é recusado,
    // e a resposta explica que é preciso reservar a edição.
    let token = a.bearer();
    let org = f.service.organizations_context(&token).await.unwrap();
    let scope_ctx = OrganizationScope {
        organization_id: org.state.active.as_ref().unwrap().organization.id.clone(),
        context_version: org.state.context_version,
        organization_version: org.state.active.unwrap().organization.version,
    };
    let email = budgets(&f, &a, "").await.json()["state"]["current_user_email"]
        .as_str()
        .unwrap()
        .to_owned();
    f.service
        .access_execute(
            &token,
            AccessCommand::Grant {
                context: scope_ctx,
                scope_id: scope.clone(),
                user_email: email.clone(),
                role: AccessRole::Budgeter,
                actions: vec![AccessAction::View, AccessAction::EditBudget],
                max_amount: "0".parse().unwrap(),
                valid_from: "2020-01-01T00:00:00Z".into(),
                valid_until: None,
                required: false,
            },
        )
        .await
        .unwrap();
    let now = budgets(&f, &a, "").await.json();
    let ctx = json!({"organization_id": now["state"]["organization"]["id"], "context_version": now["state"]["context_version"]});
    let manager = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &json!({"command":"add_manager","context":ctx,"budget_id":scope,"user_email":email}),
    )
    .await;
    assert_eq!(manager.status, StatusCode::OK, "{}", manager.text);
    let now = budgets(&f, &a, &path).await.json();
    assert_eq!(now["state"]["budget"]["can"]["edit"], true, "{now}");
    let ctx = json!({"organization_id": now["state"]["organization"]["id"], "context_version": now["state"]["context_version"]});
    let mut no_lease = sheet.clone();
    no_lease["context"] = ctx;
    let lost = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &no_lease,
    )
    .await;
    assert_eq!(lost.json()["code"], "edit_lost", "{}", lost.text);
    assert!(lost.status.is_client_error(), "{}", lost.text);
    let message = lost.json()["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(message.contains("Reabra a edição"), "{message}");
    assert_eq!(
        budgets(&f, &a, &path).await.json()["state"]["budget"]["revision"]["version"],
        1
    );
    // Issue 20: nova revisão e atualização de preços pelo mesmo comando. Sem CSRF: recusado
    // antes de tudo, inclusive a prévia; prévia sem chave chega às regras (revisão 1 em
    // conferência); campo desconhecido e outra empresa: recusados sem gravar.
    let now = budgets(&f, &a, &path).await.json();
    let ctx = json!({"organization_id": now["state"]["organization"]["id"], "context_version": now["state"]["context_version"]});
    let new_revision = json!({"command":"create_revision","context":ctx,"source_revision_id":revision,"expected_version":1,
        "mode":"duplicate","edition_id":"","reason":"Revisão fictícia pela internet","preview_hash":""});
    let no_csrf = bsend(&f, &a, None, None, &new_revision).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let preview = bsend(&f, &a, Some(&csrf), None, &new_revision).await;
    assert_eq!(preview.status, StatusCode::CONFLICT, "{}", preview.text);
    assert_eq!(preview.json()["code"], "revision_in_preparation");
    let mut extra = new_revision.clone();
    extra["state"] = json!("approved");
    let unknown = bsend(&f, &a, Some(&csrf), None, &extra).await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let prices = json!({"command":"sheet","context":ctx,"revision_id":revision,"lease_id":Uuid::new_v4(),"expected_version":1,
        "change":{"change":"update_prices","basis":"factor","factor":"1,10","index_name":"","index_base":"","index_current":"",
            "base_month":"","reference_month":"03/2026","reason":"Reajuste fictício pela internet","scope":"all","item_ids":[],
            "confirm_all":true,"confirm_accumulate":true,"preview_hash":""}});
    let no_csrf = bsend(&f, &a, None, None, &prices).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_lease = bsend(&f, &a, Some(&csrf), None, &prices).await;
    assert_eq!(no_lease.json()["code"], "edit_lost", "{}", no_lease.text);
    let other = budgets(&f, &b, "").await.json();
    let bctx = json!({"organization_id": other["state"]["organization"]["id"], "context_version": other["state"]["context_version"]});
    let mut cross = new_revision.clone();
    cross["context"] = bctx;
    let cross = bsend(&f, &b, Some(other["csrf"].as_str().unwrap()), None, &cross).await;
    assert_eq!(cross.status, StatusCode::NOT_FOUND, "{}", cross.text);
    assert_eq!(cross.json()["code"], "budget_unavailable");
    assert_eq!(
        budgets(&f, &a, &path).await.json()["state"]["budget"]["variations"][0]["revisions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Outra empresa, inexistente e malformado: a mesma resposta, sem conteúdo.
    let foreign = budgets(&f, &b, &path).await;
    let missing = budgets(&f, &a, &format!("?orcamento={}", Uuid::new_v4())).await;
    let malformed = budgets(&f, &a, "?orcamento=nao-e-id").await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.text);
    assert_eq!(foreign.text, missing.text);
    assert_eq!(malformed.text, missing.text);
    assert!(!foreign.text.contains("Reforma fictícia HTTP"));
    assert_eq!(
        budgets(&f, &a, "?outro=1").await.status,
        StatusCode::BAD_REQUEST
    );
    let other = budgets(&f, &b, "").await.json();
    let bctx = json!({"organization_id": other["state"]["organization"]["id"], "context_version": other["state"]["context_version"]});
    let bcsrf = other["csrf"].as_str().unwrap().to_owned();
    let cross = bsend(
        &f,
        &b,
        Some(&bcsrf),
        Some(&Uuid::new_v4().to_string()),
        &json!({"command":"open_edit","context":bctx,"revision_id":revision}),
    )
    .await;
    assert_eq!(cross.status, StatusCode::NOT_FOUND, "{}", cross.text);
    assert_eq!(cross.json()["code"], "budget_unavailable");
    // Issue 21: conferência e aprovação pelo mesmo comando. Sem CSRF ou sem chave: recusado
    // antes de tudo; campo desconhecido no passo: recusado; sem Conferir orçamento: proibido;
    // outra empresa: a mesma resposta de inexistente. Nada muda na revisão.
    let now = budgets(&f, &a, &path).await.json();
    let ctx = json!({"organization_id": now["state"]["organization"]["id"], "context_version": now["state"]["context_version"]});
    let review = &now["state"]["budget"]["revision"]["review"];
    let sections: Vec<Value> = review["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["hash"].clone())
        .collect();
    let finalize = json!({"command":"review","context":ctx,"revision_id":revision,"expected_version":1,
        "step":{"step":"finalize","review_hash":review["hash"],"sections":sections}});
    let no_csrf = bsend(&f, &a, None, Some(&Uuid::new_v4().to_string()), &finalize).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    let no_key = bsend(&f, &a, Some(&csrf), None, &finalize).await;
    assert_eq!(no_key.status, StatusCode::BAD_REQUEST, "{}", no_key.text);
    let mut extra = finalize.clone();
    extra["step"]["approved_by"] = json!("forjado");
    let unknown = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &extra,
    )
    .await;
    assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
    let denied = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &finalize,
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text);
    assert_eq!(denied.json()["code"], "review_denied");
    let mut cross = finalize.clone();
    cross["context"] = bctx.clone();
    let cross = bsend(
        &f,
        &b,
        Some(&bcsrf),
        Some(&Uuid::new_v4().to_string()),
        &cross,
    )
    .await;
    assert_eq!(cross.status, StatusCode::NOT_FOUND, "{}", cross.text);
    assert_eq!(
        budgets(&f, &a, &path).await.json()["state"]["budget"]["revision"]["version"],
        1
    );
    // Resumo aprovado: sem sessão, não aprovada e outra empresa.
    let approved = format!("/api/orcamentos/aprovacao?orcamento={scope}&revisao={revision}");
    let anonymous = send(&f, None, "GET", &approved, None, None, None).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.text
    );
    let none_yet = budgets_get(&f, &a, &approved).await;
    assert_eq!(none_yet.status, StatusCode::CONFLICT, "{}", none_yet.text);
    assert_eq!(none_yet.json()["code"], "not_approved");
    let foreign = budgets_get(&f, &b, &approved).await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.text);
    let malformed = budgets_get(&f, &a, "/api/orcamentos/aprovacao?orcamento=x&revisao=y").await;
    assert!(malformed.status.is_client_error(), "{}", malformed.text);
}

async fn budgets_get(f: &Fixture, session: &Reply, path: &str) -> Sent {
    send(f, Some(session), "GET", path, None, None, None).await
}

/// Pedido sem conversão de texto, para a exportação em XLSX.
async fn raw(
    f: &Fixture,
    session: &Reply,
    uri: &str,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header(
                    header::COOKIE,
                    session.cookie.as_ref().unwrap().split(';').next().unwrap(),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 16 * 1024 * 1024)
        .await
        .unwrap();
    (status, headers, bytes.to_vec())
}

async fn file_send(f: &Fixture, session: &Reply, csrf: Option<&str>, body: String) -> Sent {
    send(
        f,
        Some(session),
        "POST",
        "/api/orcamentos/planilha/comando",
        Some(body),
        csrf,
        Some(&Uuid::new_v4().to_string()),
    )
    .await
}

/// Issue 19 pela fronteira HTTP: o envio de planilha exige sessão, CSRF e chave; arquivo
/// acima de 10 MiB recebe 413 com a explicação; o endereço de arquivo só aceita comandos
/// de importação; a exportação sai como anexo, sem cache, com cabeçalhos de isolamento, e
/// outra empresa recebe a mesma resposta de inexistente.
#[tokio::test]
#[ignore = "requer PostgreSQL de desenvolvimento provisionado"]
async fn budget_sheet_files_over_http_need_csrf_limits_and_isolation() {
    let f = Fixture::new().await;
    let a = company(&f, "Construtora Fictícia HTTP Planilha").await;
    let b = company(&f, "Construtora Fictícia HTTP Planilha Outra").await;
    let (work, scope) = budget_scope(&f, &a).await;
    let s = budgets(&f, &a, "").await.json();
    let csrf = s["csrf"].as_str().unwrap().to_owned();
    let ctx = || async {
        let s = budgets(&f, &a, "").await.json();
        json!({"organization_id": s["state"]["organization"]["id"], "context_version": s["state"]["context_version"]})
    };
    let create = json!({"command":"create_budget","context":ctx().await,"scope_id":scope,"nature":"work","title":"Reforma fictícia HTTP planilha","work_id":work,"variation_name":"Bloco A"});
    let done = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &create,
    )
    .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    let token = a.bearer();
    let org = f.service.organizations_context(&token).await.unwrap();
    let email = s["state"]["current_user_email"]
        .as_str()
        .unwrap()
        .to_owned();
    f.service
        .access_execute(
            &token,
            AccessCommand::Grant {
                context: OrganizationScope {
                    organization_id: org.state.active.as_ref().unwrap().organization.id.clone(),
                    context_version: org.state.context_version,
                    organization_version: org.state.active.unwrap().organization.version,
                },
                scope_id: scope.clone(),
                user_email: email.clone(),
                role: AccessRole::Budgeter,
                actions: vec![AccessAction::View, AccessAction::EditBudget],
                max_amount: "0".parse().unwrap(),
                valid_from: "2020-01-01T00:00:00Z".into(),
                valid_until: None,
                required: false,
            },
        )
        .await
        .unwrap();
    let manager = bsend(&f, &a, Some(&csrf), Some(&Uuid::new_v4().to_string()), &json!({"command":"add_manager","context":ctx().await,"budget_id":scope,"user_email":email})).await;
    assert_eq!(manager.status, StatusCode::OK, "{}", manager.text);
    let path = format!("?orcamento={scope}");
    let revision = budgets(&f, &a, &path).await.json()["state"]["budget"]["revision"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let opened = bsend(
        &f,
        &a,
        Some(&csrf),
        Some(&Uuid::new_v4().to_string()),
        &json!({"command":"open_edit","context":ctx().await,"revision_id":revision}),
    )
    .await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.text);
    let lease = budgets(&f, &a, &path).await.json()["state"]["budget"]["revision"]["allocation"]["lease_id"].as_str().unwrap().to_owned();
    let csv = "Item;Nível;Código;Descrição;Unidade;Quantidade;Preço unitário\n1;Grupo;;Grupo fictício;;;\n";
    let (rv, ls) = (&revision, &lease);
    let upload = |content: String| async move {
        json!({"command":"import","context":ctx().await,"revision_id":rv,"lease_id":ls,"expected_version":1,
            "step":{"step":"upload","file_name":"planilha-ficticia.csv","numeric_convention":"pt_br","content_base64":content}})
        .to_string()
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(csv);
    // Sem CSRF: recusado sem gravar.
    let no_csrf = file_send(&f, &a, None, upload(encoded.clone()).await).await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
    assert!(
        budgets(&f, &a, &path).await.json()["state"]["budget"]["revision"]["imports"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Acima do limite: 413 com a explicação.
    let big = upload("A".repeat(15 * 1024 * 1024)).await;
    let too_big = file_send(&f, &a, Some(&csrf), big).await;
    assert_eq!(
        too_big.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        too_big.text
    );
    assert!(
        too_big.json()["message"]
            .as_str()
            .unwrap()
            .contains("10 MiB"),
        "{}",
        too_big.text
    );
    // O endereço de arquivo não aceita outro comando.
    let other = file_send(
        &f,
        &a,
        Some(&csrf),
        json!({"command":"open_edit","context":ctx().await,"revision_id":revision}).to_string(),
    )
    .await;
    assert_eq!(other.status, StatusCode::BAD_REQUEST, "{}", other.text);
    // Envio válido vai para a fila e a leitura da revisão mostra o lote.
    let sent = file_send(&f, &a, Some(&csrf), upload(encoded).await).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.text);
    let import = sent.json()["subject"].as_str().unwrap().to_owned();
    let seen = budgets(&f, &a, &format!("{path}&importacao={import}"))
        .await
        .json();
    assert_eq!(
        seen["state"]["budget"]["revision"]["import"]["status"], "queued",
        "{seen}"
    );
    // Exportação: anexo sem cache e com isolamento; CSV e XLSX.
    let export = format!(
        "/api/orcamentos/planilha/exportar?orcamento={scope}&revisao={revision}&formato=csv&convencao=pt_br"
    );
    let (status, headers, body) = raw(&f, &a, &export).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    let text = String::from_utf8(body).unwrap();
    assert!(text.contains("#Formato;C360-ORCAMENTO-1"), "{text}");
    let (status, headers, body) = raw(&f, &a, &export.replace("formato=csv", "formato=xlsx")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    );
    assert!(body.starts_with(b"PK"));
    // Outra empresa, revisão inexistente e formato desconhecido.
    let (foreign, _, foreign_body) = raw(&f, &b, &export).await;
    let (missing, _, missing_body) = raw(
        &f,
        &a,
        &export.replace(&revision, &Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(foreign, StatusCode::NOT_FOUND);
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(foreign_body, missing_body);
    let (bad, _, _) = raw(&f, &a, &export.replace("formato=csv", "formato=xls")).await;
    assert_eq!(bad, StatusCode::BAD_REQUEST);
    let (anon, _, _) = {
        let response = f
            .app
            .clone()
            .oneshot(Request::builder().uri(&export).body(Body::empty()).unwrap())
            .await
            .unwrap();
        (response.status(), (), ())
    };
    assert_eq!(anon, StatusCode::UNAUTHORIZED);
    // Revisão 020, N5: relatório completo da prévia pela fronteira HTTP. O lote é lido
    // pela fila; só quem enviou baixa; outra empresa recebe a mesma resposta de lote
    // inexistente; parâmetro desconhecido é recusado; sem sessão, 401; anexo isolado.
    let read = canteiro_application::auth::organizations::BudgetSheetWorker::new(
        canteiro_persistence::budget_sheets::BudgetSheetJobs::new(f.database.clone()),
    )
    .run_once(10)
    .await
    .unwrap();
    assert!(read.ready >= 1, "{read:?}");
    let report = format!("/api/orcamentos/planilha/previa?lote={import}");
    let (status, headers, body) = raw(&f, &a, &report).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    let text = String::from_utf8(body).unwrap();
    assert!(
        text.contains("Nada foi importado por este relatório"),
        "{text}"
    );
    let (foreign, _, foreign_body) = raw(&f, &b, &report).await;
    let (missing, _, missing_body) = raw(
        &f,
        &a,
        &report.replace(&import, &Uuid::new_v4().to_string()),
    )
    .await;
    assert_eq!(foreign, StatusCode::NOT_FOUND);
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(foreign_body, missing_body);
    let (unknown, _, _) = raw(&f, &a, &format!("{report}&formato=xlsx")).await;
    assert_eq!(unknown, StatusCode::BAD_REQUEST);
    let anon = f
        .app
        .clone()
        .oneshot(Request::builder().uri(&report).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status();
    assert_eq!(anon, StatusCode::UNAUTHORIZED);
}
