//! Jornada autenticada das etapas #35–39 com a mesma obra real de teste.
//! Os bloqueios observados na interface também são exercitados pelo servidor.
use super::{
    A, AccessCommand, Browser, CALC, CONTRACT, ENTER, Graph, Harness, MeasurementQuery,
    MeasurementReceipt, R, RECORDS, SERVICE, TestResult, Uuid, Value, WAIT, WORK, active_receipt,
    authenticate, fixture_grant, geometry, graph, json, reliability, scope, scoped_url,
    scroll_for_full_capture, submit_creation, write_json,
};
use canteiro_contracts::{
    measurement_finalization::FinalizationPage, pre_amendments::AmendmentReceipt,
};

const REPORT: &str = "measurement-closing";
const ADJUSTMENT: &str = "/privado/reajustes-medicao";
const FINALIZATION: &str = "/privado/medicoes/definitiva";
const BOOK: &str = "/privado/caderno-medicao";
const AMENDMENT: &str = "/privado/pre-aditivos";

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn unreviewed_draft_and_pre_amendment_do_not_create_financial_effects() -> TestResult {
    let h = Harness::start(REPORT).await?;
    let result = exercise(&h).await;
    match result {
        Ok((layouts, browser, decisions)) => write_json(
            &h.evidence.join(format!("{REPORT}.json")),
            &json!({"status":"passed","environment":h.environment,"browser":browser,
                "scope":"rascunho medido, reajuste sem cláusula, bloqueio do definitivo e caderno, pré-aditivo e acesso externo",
                "layouts":layouts,"decisions":decisions}),
        )?,
        Err(error) => {
            write_json(
                &h.evidence.join(format!("{REPORT}.json")),
                &json!({"status":"failed"}),
            )?;
            return Err(error);
        }
    }
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult<(Vec<Value>, Value, Value)> {
    let g = graph(h).await?;
    let access = h.auth.access_context(&g.owner.session).await?.state;
    h.auth
        .access_execute(
            &g.owner.session,
            AccessCommand::SetPolicy {
                context: scope(&access),
                scope_id: g.work.clone(),
                action: A::ApproveMeasurement,
                threshold: "1000.00".parse()?,
                approvals_above_threshold: 1,
                segregate_proposer: true,
                expected_version: None,
            },
        )
        .await?;
    let browser = Browser::start(h).await?;
    authenticate(h, &browser, &g.owner).await?;
    browser.viewport(360, 900, true).await?;
    let draft = submit_creation(h, &browser, &g, "financial").await?;
    let saved = save_unit_draft(h, &browser, &g, &draft).await?;
    let mut layouts = Vec::new();
    for (path, heading, token, stem) in [
        (
            ADJUSTMENT,
            "Reajuste da medição",
            "Contrato sem reajuste",
            "reajuste",
        ),
        (
            FINALIZATION,
            "Cálculo definitivo",
            "antes de consolidar",
            "definitiva",
        ),
        (
            BOOK,
            "Caderno de medição",
            "ainda não tem cálculo definitivo",
            "caderno",
        ),
    ] {
        let route = scoped_url(h, path, &g, Some(saved.id.as_uuid()));
        let route = format!("{route}&versao={}", saved.version);
        outsider_get(h, &g, &route).await?;
        for width in [360, 1280] {
            browser.viewport(width, 900, width == 360).await?;
            browser
                .navigate(&scoped_url(h, RECORDS, &g, Some(saved.id.as_uuid())))
                .await?;
            link(&browser, "main", path).await?;
            assert_eq!(browser.text("main h1").await?, heading);
            let content = browser.text("main").await?;
            assert!(
                content.to_lowercase().contains(&token.to_lowercase()),
                "O bloqueio relevante não é apresentado para {path}"
            );
            if path == FINALIZATION || path == BOOK {
                assert_eq!(
                    browser
                        .execute("return !document.querySelector('main form[method=post]');")
                        .await?,
                    true,
                    "Versão sem validação financeira não oferece confirmação ou exportação em {path}"
                );
            }
            let layout = geometry(&browser, path, width).await?;
            scroll_for_full_capture(&browser).await?;
            browser
                .full_screenshot(&h.evidence.join(format!("fechamento-{stem}-{width}.png")))
                .await?;
            layouts.push(json!({"route":path,"width":width,"layout":layout}));
        }
    }
    let blocked = denied_preview(h, &g, &saved).await?;
    let page = h
        .auth
        .measurement_page(&g.owner.session, query(&saved))
        .await?;
    let persisted = page.detail.ok_or("Rascunho de ensaio ausente")?;
    assert_eq!(
        persisted.summary.receipt, saved,
        "O bloqueio não deve mudar a versão"
    );
    assert!(persisted.has_calculation);
    assert!(
        page.last_definitive.is_none(),
        "O rascunho não deve virar vínculo definitivo"
    );

    fixture_grant(
        h,
        &g.owner,
        &g.owner,
        &g.work,
        R::Inspector,
        vec![A::View, A::ProposeChange],
    )
    .await?;
    fixture_grant(
        h,
        &g.owner,
        &g.owner,
        &g.contract,
        R::Inspector,
        vec![A::View, A::ProposeChange],
    )
    .await?;
    let pre_amend = format!("{}{AMENDMENT}?contrato={}", h.app_url, g.contract);
    outsider_get(h, &g, &pre_amend).await?;
    let proposal = mixed_pre_amendment(h, &g).await?;
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser.navigate(&scoped_url(h, RECORDS, &g, None)).await?;
        link(&browser, "nav[aria-label='Áreas']", AMENDMENT).await?;
        assert_eq!(browser.text("main h1").await?, "Pré-aditivos");
        browser.navigate(&proposal).await?;
        assert_eq!(browser.text("main h1").await?, "Pré-aditivos");
        let content = browser.text("main").await?;
        assert!(
            content.contains("Mista com acréscimo") && content.contains("Em conferência"),
            "Saldo líquido zero não retira a rota de acréscimo nem libera a proposta"
        );
        let layout = geometry(&browser, AMENDMENT, width).await?;
        scroll_for_full_capture(&browser).await?;
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("fechamento-pre-aditivo-{width}.png")),
            )
            .await?;
        layouts.push(json!({"route":AMENDMENT,"width":width,"layout":layout}));
    }
    let versions = browser.versions.clone();
    browser.close().await?;
    Ok((
        layouts,
        versions,
        json!({"blockedPreviewHttp":blocked,"versionUnchanged":true,"releaseAbsent":true,
        "mixedIncrease":"100.00","mixedDecrease":"100.00","mixedContractUnchanged":true,
        "mixedSubmissionRequiresCommission":true,"outsideScopeNoFixtureData":true}),
    ))
}

fn query(draft: &MeasurementReceipt) -> MeasurementQuery {
    MeasurementQuery {
        work_id: Some(draft.scope.work_id),
        contract_id: Some(draft.scope.contract_id),
        measurement_id: Some(draft.id),
        ..MeasurementQuery::default()
    }
}

async fn save_unit_draft(
    h: &Harness,
    browser: &Browser,
    graph: &Graph,
    draft: &MeasurementReceipt,
) -> TestResult<MeasurementReceipt> {
    browser
        .navigate(&scoped_url(h, RECORDS, graph, Some(draft.id.as_uuid())))
        .await?;
    link(browser, "main", CALC).await?;
    let form = "form[aria-label='Editar acumulados']";
    let quantity = format!("{form} [data-qty]");
    let reason = format!("{form} input[name='reason']");
    let preview = format!("{form} button[name='action'][value='preview']");
    let save = format!("{form} button[name='action'][value='save']");
    browser.tab_to(&quantity).await?;
    browser.fill(&quantity, "35").await?;
    browser.tab_to(&reason).await?;
    browser
        .fill(&reason, "Conferir o fechamento sintético da medição")
        .await?;
    browser.tab_to(&preview).await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return document.querySelector('#resultado')?.textContent.includes('350,00');",
            WAIT,
        )
        .await?;
    browser.tab_to(&save).await?;
    browser.key(ENTER).await?;
    browser.wait("return document.querySelector('#resultado h2')?.textContent.includes('Cálculo salvo');", WAIT).await?;
    let result = active_receipt(h, browser, graph).await?;
    assert_eq!(result.id, draft.id);
    assert_eq!(result.version, draft.version + 1);
    assert_eq!(result.state.as_str(), "draft");
    Ok(result)
}

async fn link(browser: &Browser, scope: &str, route: &str) -> TestResult {
    let selectors = format!("{scope} a[href='{route}'], {scope} a[href^='{route}?']");
    browser.tab_to(&selectors).await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            &format!(
                "return location.pathname === {};",
                serde_json::to_string(route)?
            ),
            WAIT,
        )
        .await
}

async fn outsider_get(h: &Harness, g: &Graph, url: &str) -> TestResult {
    let response = h
        .http
        .get(url)
        .header(
            "Cookie",
            format!("__Host-canteiro-session={}", g.stranger.session),
        )
        .send()
        .await?;
    let content = response.text().await?;
    assert!(
        ![WORK, CONTRACT, SERVICE]
            .iter()
            .any(|text| content.contains(text)),
        "A consulta de uma pessoa sem vínculo revelou dados de outro escopo"
    );
    Ok(())
}

async fn denied_preview(h: &Harness, g: &Graph, saved: &MeasurementReceipt) -> TestResult<u16> {
    let page = h
        .auth
        .measurement_page(&g.owner.session, query(saved))
        .await?;
    let context = page.context.ok_or("Empresa de ensaio ausente")?;
    let response = h.http.post(format!("{}/api/privado/medicoes/definitiva/previa", h.app_url))
        .header("Origin", &h.app_url)
        .header("Cookie", format!("__Host-canteiro-session={}", g.owner.session))
        .header("X-CSRF-Token", page.csrf)
        .json(&json!({"context":context,"target":{"work":g.work,"contract":g.contract,"measurement":saved.id},
            "expected_version":saved.version.to_string(),"reason":"Confirmar que não existe posição técnica válida"}))
        .send().await?;
    let status = response.status().as_u16();
    let body: Value = response.json().await?;
    assert!(
        status == 422,
        "O servidor deve recusar o ato bem formado sem conferência: {status} {body}"
    );
    assert!(body.get("confirmation").is_none());
    assert!(
        body.to_string().to_lowercase().contains("técnic"),
        "Motivo não identifica o requisito técnico: {body}"
    );
    let route = scoped_url(
        h,
        "/api/privado/medicoes/definitiva",
        g,
        Some(saved.id.as_uuid()),
    );
    let status_page: FinalizationPage = h
        .http
        .get(route)
        .header(
            "Cookie",
            format!("__Host-canteiro-session={}", g.owner.session),
        )
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let detail = status_page
        .detail
        .ok_or("Rascunho sem projeção para consulta")?;
    assert!(!detail.may_preview);
    assert!(detail.consolidated.is_none());
    assert!(detail.release_id.is_none() && detail.approval_options.is_empty());
    Ok(status)
}

async fn mixed_pre_amendment(h: &Harness, g: &Graph) -> TestResult<String> {
    let context = reliability(h, &g.owner).await?;
    let before = h
        .auth
        .commercial_contract(&g.owner.session, &context, g.contract.parse()?)
        .await?;
    let page = h.auth.commercial_context(&g.owner.session).await?;
    let url = format!("{}/api/pre-amendments", h.app_url);
    let cookie = format!("__Host-canteiro-session={}", g.owner.session);
    let menu: Value = h
        .http
        .get(format!("{url}?contrato={}", g.contract))
        .header("Cookie", &cookie)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let contract = &menu["detail"];
    let works = contract["works"]
        .as_array()
        .ok_or("Não há obra do contrato para propor")?;
    let work = works
        .iter()
        .find(|work| work["id"] == g.work)
        .ok_or("Obra sintética ausente")?;
    assert_eq!(work["may_propose"], true);
    let existing = work["services"]
        .as_array()
        .and_then(|services| services.iter().find(|service| service["code"] == "SV-001"))
        .ok_or("Serviço de base da proposta não disponível")?;
    let action = json!({
        "context":context,"contract":g.contract,"contract_version":before.version.to_string(),
        "operation_key":Uuid::new_v4(),"change":{"action":"open","proposal":{
            "on":g.measurement_end,"title":"Proposta sintética mista",
            "reason":"Comparar acréscimo e supressão no mesmo grupo sem alterar o contrato",
            "declared_delta":"0.00","time":null,"documents":[],"groups":[{
                "work":g.work,"group":existing["group"],
                "location":"Primeira frente de pavimentação",
                "reason":"Ajustar o traçado da intervenção sintética",
                "solution":"Suprimir dez unidades do item existente e incluir a extensão de outro serviço",
                "consequences":"Saldo líquido zero, com acréscimo e redução registrados separadamente",
                "lines":[
                    {"kind":"quantity","service":existing["id"],"entry":{"kind":"delta","value":"-10"}},
                    {"kind":"new_service","code":"SV-002","description":"Regularização adicional sintética",
                        "unit":existing["unit"],"quantity":"10","unit_price":"10","priced_on":g.measurement_end,
                        "index_source":null,"components":[{"label":"Composição sintética de origem","unit_amount":"10"}]}
                ]
            }]
        }}
    });
    let send = |body: &Value| {
        h.http
            .post(format!("{url}/command"))
            .header("Cookie", &cookie)
            .header("Origin", &h.app_url)
            .header("X-CSRF-Token", &page.csrf)
            .json(body)
            .send()
    };
    let opened = send(&action).await?;
    let status = opened.status();
    let body = opened.text().await?;
    assert!(
        status.is_success(),
        "A abertura do pré-aditivo foi recusada: {status} {body}"
    );
    let opened: AmendmentReceipt = serde_json::from_str(&body)?;
    let id = opened
        .id
        .ok_or("Proposta sintética não gravada")?
        .to_string();
    let replay: AmendmentReceipt = send(&action).await?.error_for_status()?.json().await?;
    assert_eq!(replay.id, opened.id);
    assert_eq!(replay.version, opened.version);
    let rules: Vec<_> = ["deadline", "reduction", "increase", "mixed"]
        .into_iter()
        .map(|route| {
            json!({"route":route,"second_from_amount":null,"second_from_percent":null,
            "second_from_days":null,"always_two":route=="mixed"})
        })
        .collect();
    let policy = json!({"context":context,"contract":g.contract,"contract_version":before.version.to_string(),
        "operation_key":Uuid::new_v4(),"change":{"action":"configure","expected":null,
        "reason":"Política de rotas independente para o ensaio sintético","policy":{"regime":"unit_price","rules":rules}}});
    let configured = send(&policy).await?;
    let policy_status = configured.status();
    assert!(
        policy_status.is_success(),
        "A política privada não foi gravada: {policy_status} {}",
        configured.text().await?
    );
    let submit = json!({"context":context,"contract":g.contract,"contract_version":before.version.to_string(),
        "operation_key":Uuid::new_v4(),"change":{"action":"submit","id":id,"expected":opened.version}});
    let refused = send(&submit).await?;
    let refused_status = refused.status().as_u16();
    let response: Value = refused.json().await?;
    assert!(
        refused_status == 422 && response.to_string().to_lowercase().contains("comissão"),
        "A apresentação sem comissão exata deve ser recusada: {refused_status} {response}"
    );
    let selected: Value = h
        .http
        .get(format!("{url}?contrato={}&proposta={id}", g.contract))
        .header("Cookie", &cookie)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let detail = &selected["detail"]["selected"];
    let position = &detail["snapshot"]["calculation"];
    assert_eq!(detail["summary"]["state"], "review");
    assert_eq!(detail["summary"]["version"], opened.version.to_string());
    assert_eq!(position["route"], "mixed");
    assert_eq!(position["impact"]["increase"], "100.00");
    assert_eq!(position["impact"]["decrease"], "100.00");
    assert_eq!(position["current_total"], position["proposed_total"]);
    let after = h
        .auth
        .commercial_contract(&g.owner.session, &context, g.contract.parse()?)
        .await?;
    assert_eq!(before.version, after.version);
    assert_eq!(
        serde_json::to_value(before.contract)?,
        serde_json::to_value(after.contract)?
    );
    let route = format!(
        "{}{AMENDMENT}?contrato={}&proposta={id}",
        h.app_url, g.contract
    );
    outsider_get(h, g, &route).await?;
    Ok(route)
}
