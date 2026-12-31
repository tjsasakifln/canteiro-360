//! Issue 23 pela fronteira HTTP: origem, CSRF e chave de operação nas mutações, corpo
//! validado e limitado, e contrato de outra empresa ou inexistente com a mesma resposta.
//! Desde a issue 24, também os atos de serviços contratados; desde a issue 25, o critério de
//! entrega da etapa do preço global; desde a issue 26, os atos e a exportação do cronograma;
//! desde a issue 27, os atos da ordem de início; desde a issue 30, os atos da paralisação;
//! desde a issue 31, a capa, o rascunho e as decisões da medição.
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
    // Issue 24: os atos de serviços contratados passam pela mesma fronteira.
    let share = json!([{"work_id": Uuid::new_v4(), "percent": "100"}]);
    for body in [
        json!({"command":"justify_origins","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"service_ids":[Uuid::new_v4()],"note":"Cotação avulsa fictícia"}),
        json!({"command":"save_incidence","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"incidence":{"title_code":"ADM","title_name":"Indiretas","code":"INC-1",
            "description":"Incidência fictícia","rate":"10","titles":["SRV"],"shares":share}}),
        json!({"command":"remove_incidence","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"incidence_id":Uuid::new_v4()}),
        json!({"command":"save_dimension","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"link_id":Uuid::new_v4(),"unit":"km","quantity":"2"}),
        // Issue 25: critério de entrega da etapa.
        json!({"command":"save_stage_criterion","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"stage_id":Uuid::new_v4(),"stage_version":1,
            "criterion":"Etapa concluída e vistoriada"}),
        // Issue 26: cronograma contratual.
        json!({"command":"open_schedule","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1}),
        json!({"command":"save_schedule_group","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"schedule_id":Uuid::new_v4(),"schedule_version":1,
            "group_id":Uuid::new_v4(),"percents":["100"]}),
        json!({"command":"approve_schedule","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"schedule_id":Uuid::new_v4(),"schedule_version":1}),
        json!({"command":"discard_schedule","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"schedule_id":Uuid::new_v4(),"schedule_version":1,
            "reason":"Proposta fictícia substituída"}),
        // Issue 27: ordem de início.
        json!({"command":"prepare_start_order","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"issued_on":"2026-03-01","start_date":"2026-03-01",
            "document_id":Uuid::new_v4()}),
        json!({"command":"authorize_start_order","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"order_id":Uuid::new_v4(),"order_version":1}),
        json!({"command":"discard_start_order","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"order_id":Uuid::new_v4(),"order_version":1,
            "reason":"Ordem fictícia com data errada"}),
        // Issue 30: paralisação, retomada, ajuste de prazo e ocorrência.
        json!({"command":"prepare_pause","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"pause":{"group_code":"","issued_on":"2026-03-10","start_on":"2026-03-10",
            "cause":"weather","justification":"Chuva fictícia contínua na fundação",
            "responsible_id":Uuid::new_v4(),"physical_percent":"42,50",
            "communication":"Ofício fictício nº 1","document_id":Uuid::new_v4(),
            "photos":[{"document_id":Uuid::new_v4(),"caption":"Frente fictícia","taken_on":"2026-03-10"}]}}),
        json!({"command":"decide_pause","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"act":"authorize_pause","target_id":Uuid::new_v4(),"target_version":1}),
        json!({"command":"prepare_resume","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"pause_id":Uuid::new_v4(),"pause_version":1,"resume":{"issued_on":"2026-03-13",
            "resume_on":"2026-03-13","justification":"Frente fictícia liberada para retomar",
            "document_id":Uuid::new_v4()}}),
        json!({"command":"prepare_adjustment","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"pause_id":Uuid::new_v4(),"pause_version":1,
            "justification":"Consolidação fictícia dos dias parados","document_id":Uuid::new_v4()}),
        json!({"command":"record_irregular","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"pause_id":Uuid::new_v4(),"pause_version":1,"occurred_on":"2026-03-11",
            "description":"Execução fictícia durante a paralisação"}),
        // Issue 31: capa, rascunho e decisões da medição.
        json!({"command":"prepare_measurement","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"measurement":{"target":format!("{}:{}", Uuid::new_v4(), Uuid::new_v4()),
            "kind":"no_progress","stage":"partial","period_start":"2026-03-01","period_end":"2026-03-31",
            "schedule_status":"on_time","pace":"normal","justification":"Chuva fictícia contínua no mês inteiro",
            "evidence":[]}}),
        json!({"command":"save_measurement","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"measurement_id":Uuid::new_v4(),"measurement_version":1,
            "measurement":{"target":format!("{}:{}", Uuid::new_v4(), Uuid::new_v4()),"kind":"financial",
            "stage":"partial","period_start":"2026-03-01","period_end":"2026-03-31","schedule_status":"on_time",
            "pace":"normal","physical_percent":"10,00"},"confirm_context_change":true}),
        json!({"command":"decide_measurement","context":context(&current),"contract_id":Uuid::new_v4(),
            "expected_version":1,"act":"reopen","target_id":Uuid::new_v4(),"target_version":1,
            "reason":"Correção fictícia do ritmo"}),
    ] {
        let no_csrf = post(body.to_string(), None, key()).await;
        assert_eq!(no_csrf.status, StatusCode::FORBIDDEN, "{}", no_csrf.text);
        let outside = post(body.to_string(), Some(csrf.clone()), key()).await;
        assert_eq!(outside.status, StatusCode::NOT_FOUND, "{}", outside.text);
        assert_eq!(outside.text, missing.text);
        let mut extra = body.clone();
        extra["line_total"] = json!("1.00");
        let unknown = post(extra.to_string(), Some(csrf.clone()), key()).await;
        assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.text);
        // Issue 31: campo desconhecido dentro da capa também é recusado (valor do período
        // não vem do navegador).
        if let Some(m) = body.get("measurement") {
            let mut inner = body.clone();
            let mut m = m.clone();
            m["period_amount"] = json!("100.00");
            inner["measurement"] = m;
            let r = post(inner.to_string(), Some(csrf.clone()), key()).await;
            assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.text);
        }
    }
    for bad in ["?contrato=nao-e-id", "?outro=1"] {
        let r = get(&f, &a, &format!("/api/contratos/contexto{bad}")).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {}", r.text);
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
    // Issue 26: exportação do cronograma, com a mesma resposta fora do acesso.
    let path = format!(
        "/api/contratos/cronograma/exportar?contrato={}&versao={}",
        Uuid::new_v4(),
        Uuid::new_v4()
    );
    let anonymous = send(&f, None, "GET", &path, None, None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let outside = get(&f, &a, &path).await;
    assert_eq!(outside.status, StatusCode::NOT_FOUND, "{}", outside.text);
    assert_eq!(outside.text, missing.text);
    for bad in [
        "?contrato=1",
        "?contrato=nao-e-id&versao=x",
        "?versao=1&outro=2",
    ] {
        let r = get(&f, &a, &format!("/api/contratos/cronograma/exportar{bad}")).await;
        assert!(
            [StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND].contains(&r.status),
            "{bad}: {} {}",
            r.status,
            r.text
        );
        assert!(!r.text.contains("canteiro."), "{}", r.text);
    }
}
