//! #61. Integrações no navegador, por teclado, em 360 e 1280 px. O segredo
//! aparece uma vez e não vai para o endereço; conta de sistema público é
//! recusada com o preenchimento mantido; a credencial criada consulta só a
//! obra liberada; assinatura é pedida pela revisão e exportação é registrada.
use super::{
    A, AuthStore, Browser, Harness, R, ScopeKind, TestResult, Value, WAIT, accepted_pdf, account,
    authenticate, company, database,
    finance_journey::{expect, submit},
    fixture_grant, geometry, json, new_scope, scroll_for_full_capture, write_json,
};
use uuid::Uuid;

const REPORT: &str = "integrations-journey";
const PAGE: &str = "/privado/integracoes";
/// Texto claramente falso mostrado no lugar do segredo antes da captura.
const MASKED: &str = "c360_exemplo_ficticio_mascarado";

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn integrations_show_secret_once_refuse_public_accounts_and_isolate_by_keyboard() -> TestResult
{
    let h = Harness::start(REPORT).await?;
    match exercise(&h).await {
        Ok((layouts, browser)) => write_json(
            &h.evidence.join(format!("{REPORT}.json")),
            &json!({"status":"passed","environment":h.environment,"browser":browser,
                "scope":"criação por teclado com segredo mostrado uma vez e fora do endereço, recusa de conta de sistema público com preenchimento mantido, credencial consultando só a obra liberada, pedido de assinatura por revisão, suspensão com histórico e exportação registrada",
                "layouts":layouts}),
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

async fn capture(
    h: &Harness,
    browser: &Browser,
    stem: &str,
    layouts: &mut Vec<Value>,
) -> TestResult {
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        let _ = browser
            .wait(
                &format!("return innerWidth==={width};"),
                std::time::Duration::from_secs(5),
            )
            .await;
        let layout = geometry(browser, PAGE, width).await?;
        scroll_for_full_capture(browser).await?;
        browser
            .full_screenshot(&h.evidence.join(format!("integracoes-{stem}-{width}.png")))
            .await?;
        layouts.push(json!({"route":PAGE,"state":stem,"width":width,"layout":layout}));
    }
    browser.viewport(1280, 900, false).await?;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult<(Vec<Value>, Value)> {
    let owner = account(h, "int-own", true).await?;
    let company_id = company(h, &owner, "Empresa sintética Integrações").await?;
    let work = new_scope(h, &owner, ScopeKind::Work, "Obra sintética integrada", None).await?;
    let hidden = new_scope(
        h,
        &owner,
        ScopeKind::Work,
        "Obra sintética não liberada",
        None,
    )
    .await?;
    for scope in [&work, &hidden] {
        fixture_grant(
            h,
            &owner,
            &owner,
            scope,
            R::Manager,
            vec![A::View, A::ManagePortfolio],
        )
        .await?;
    }
    let owner_id = h
        .auth
        .access_context(&owner.session)
        .await?
        .state
        .current_user_id
        .parse::<Uuid>()?;
    let store = AuthStore::new(database().await?);
    accepted_pdf(
        &store,
        company_id.parse()?,
        owner_id,
        &work,
        (17, "projeto-sintetico.pdf", "technical"),
    )
    .await?;
    let mut tx = store.begin().await?;
    let expires = (0..30)
        .try_fold(tx.now().await?.date(), |day, _| day.next_day())
        .ok_or("data")?
        .to_string();
    tx.commit().await?;

    let mut layouts = Vec::new();
    let browser = Browser::start(h).await?;
    authenticate(h, &browser, &owner).await?;
    browser.viewport(1280, 900, false).await?;
    browser.navigate(&format!("{}{PAGE}", h.app_url)).await?;
    assert_eq!(browser.text("main h1").await?, "Integrações");
    expect(&browser, &["SICOP e SGPe", "Nenhuma conexão criada."]).await?;
    capture(h, &browser, "inicio", &mut layouts).await?;

    // Conta de sistema público: recusa com motivo e preenchimento mantido.
    submit(
        &browser,
        "Criar conexão",
        &[
            ("kind", "api_client"),
            ("label", "Integração SICOP"),
            ("account_ref", "conta.sintetica"),
            ("permissao_documentos_ler", "yes"),
            (&format!("obra_{work}"), "yes"),
            ("expires_on", &expires),
            ("reason", "Ensaio de integração"),
        ],
    )
    .await?;
    expect(&browser, &["não são conectadas aqui"]).await?;
    assert_eq!(
        browser
            .property(
                "form[aria-label='Criar conexão'] input[name='label']",
                "value"
            )
            .await?,
        "Integração SICOP"
    );
    capture(h, &browser, "recusa-sistema-publico", &mut layouts).await?;

    // Criação: segredo mostrado uma única vez, fora do endereço.
    browser.navigate(&format!("{}{PAGE}", h.app_url)).await?;
    submit(
        &browser,
        "Criar conexão",
        &[
            ("kind", "api_client"),
            ("label", "ERP sintético"),
            ("account_ref", "erp.sintetico"),
            ("permissao_escopos_ler", "yes"),
            ("permissao_documentos_ler", "yes"),
            (&format!("obra_{work}"), "yes"),
            ("expires_on", &expires),
            ("reason", "Ensaio de integração"),
        ],
    )
    .await?;
    expect(
        &browser,
        &["Segredo da conexão", "não será mostrado de novo"],
    )
    .await?;
    let secret = browser
        .property(".integration-secret input[readonly]", "value")
        .await?
        .as_str()
        .ok_or("segredo ausente")?
        .to_owned();
    assert!(secret.starts_with("c360_"));
    let location = browser.execute("return location.href;").await?;
    assert!(!location.as_str().unwrap_or_default().contains("c360_"));
    // O valor real já foi lido e conferido acima. Nenhum segredo entra no
    // repositório, nem em imagem: antes da captura o campo passa a mostrar
    // um texto fictício, e a captura é conferida sem o valor real.
    browser
        .execute(&format!(
            "const i=document.querySelector('.integration-secret input[readonly]');\
             i.value='{MASKED}';i.setAttribute('value','{MASKED}');return i.value;"
        ))
        .await?;
    assert_eq!(
        browser
            .property(".integration-secret input[readonly]", "value")
            .await?,
        MASKED
    );
    assert!(!browser.text("main").await?.contains(&secret));
    capture(h, &browser, "segredo-unico", &mut layouts).await?;
    // A credencial consulta só a obra liberada e nunca pelo endereço.
    let listed: Value = h
        .http
        .get(format!("{}/api/v1/escopos", h.app_url))
        .header("Authorization", format!("Bearer {secret}"))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(listed["itens"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["itens"][0]["id"], work.as_str());
    let hidden_reply = h
        .http
        .get(format!("{}/api/v1/escopos/{hidden}/documentos", h.app_url))
        .header("Authorization", format!("Bearer {secret}"))
        .send()
        .await?;
    assert_eq!(hidden_reply.status().as_u16(), 404);
    let in_query = h
        .http
        .get(format!("{}/api/v1/escopos?chave={secret}", h.app_url))
        .send()
        .await?;
    assert_eq!(in_query.status().as_u16(), 400);
    // Voltar à página não mostra o segredo de novo.
    browser.navigate(&format!("{}{PAGE}", h.app_url)).await?;
    let text = browser.text("main").await?;
    assert!(!text.contains(&secret) && text.contains("ERP sintético"));

    // Provedor de assinatura e pedido pela revisão atual.
    submit(
        &browser,
        "Criar conexão",
        &[
            ("kind", "signature_provider"),
            ("label", "Assinatura sintética"),
            ("account_ref", "assinatura.sintetica"),
            ("expires_on", &expires),
            ("reason", "Ensaio de assinatura"),
        ],
    )
    .await?;
    expect(&browser, &["Segredo da conexão", "/api/v1/webhooks/cx_"]).await?;
    browser
        .navigate(&format!("{}{PAGE}?registro={work}", h.app_url))
        .await?;
    // Sem provedor configurado neste servidor, o formulário se chama
    // "Registrar pedido de assinatura" e a situação diz que nada sai do
    // sistema, em vez de prometer envio.
    submit(
        &browser,
        "Registrar pedido de assinatura",
        &[
            ("connection", "Assinatura sintética"),
            ("document", "projeto-sintetico.pdf"),
            ("signer_name", "Pessoa Sintética"),
            ("signer_email", "assina@example.test"),
            ("reason", "Aprovação do projeto sintético"),
        ],
    )
    .await?;
    browser
        .wait(
            "return new URLSearchParams(location.search).has('registro');",
            WAIT,
        )
        .await?;
    expect(
        &browser,
        &[
            "Pessoa Sintética",
            "não sai do sistema até que a administração do servidor configure o provedor",
            "Pedido de assinatura",
        ],
    )
    .await?;
    let main = browser.text("main").await?;
    assert!(!main.contains("Aguardando envio") && !main.contains("Novo envio programado"));
    capture(h, &browser, "assinatura-pedida", &mut layouts).await?;

    // Suspensão com histórico em português e exportação registrada.
    submit(
        &browser,
        "Suspender: ERP sintético",
        &[("reason", "Revisão de acesso sintética")],
    )
    .await?;
    expect(&browser, &["Suspensa", "Conexão suspensa"]).await?;
    let suspended = h
        .http
        .get(format!("{}/api/v1/escopos", h.app_url))
        .header("Authorization", format!("Bearer {secret}"))
        .send()
        .await?;
    assert_eq!(suspended.status().as_u16(), 401);
    submit(
        &browser,
        "Gerar exportação",
        &[
            ("purpose", "Cópia sintética"),
            ("reason", "Ensaio de exportação"),
        ],
    )
    .await?;
    expect(
        &browser,
        &["Baixar arquivo ZIP", "Resumo SHA-256", "Cópia sintética"],
    )
    .await?;
    capture(h, &browser, "exportacao", &mut layouts).await?;

    // Ao fim, as duas conexões criadas são revogadas: nenhum segredo gerado
    // pela jornada continua válido na base usada.
    for label in ["ERP sintético", "Assinatura sintética"] {
        submit(
            &browser,
            &format!("Revogar: {label}"),
            &[("reason", "Fim da jornada sintética")],
        )
        .await?;
        expect(&browser, &["Conexão revogada"]).await?;
    }
    let revoked = h
        .http
        .get(format!("{}/api/v1/escopos", h.app_url))
        .header("Authorization", format!("Bearer {secret}"))
        .send()
        .await?;
    assert_eq!(revoked.status().as_u16(), 401);
    let open = browser
        .execute("return document.querySelectorAll(\"form[aria-label^='Revogar:']\").length;")
        .await?;
    assert_eq!(
        open, 0,
        "nenhuma conexão da jornada pode ficar sem revogação"
    );
    Ok((layouts, json!({"name":"chrome","keyboard":true})))
}
