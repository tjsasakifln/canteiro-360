//! #60. Implantação assistida no navegador, por teclado, em 360 e 1280 px.
//! Lote parcial inválido não libera a obra; a diferença de truncagem é
//! aprovada por outra pessoa e o valor informado permanece.
use super::{
    A, Browser, ENTER, Graph, Harness, R, TestResult, Value, WAIT, authenticate,
    finance_journey::{expect, isolated, submit},
    fixture_grant, geometry, graph, json, scroll_for_full_capture, write_json,
};
use canteiro_contracts::implantation::{ImplantationPage, ImplantationScope};

const REPORT: &str = "implantation-journey";
const PAGE: &str = "/privado/implantacao";
// Formato versionado publicado na própria tela; o domínio é a fonte.
const FORMAT: &str = "canteiro-implantacao/1";
const COLUMNS: &str =
    "tipo;referencia;inicio;fim;quantidade;percentual;valor;reajuste;situacao;descricao;sha256";

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn implantation_blocks_partial_batch_and_keeps_truncated_history_by_keyboard() -> TestResult {
    let h = Harness::start(REPORT).await?;
    match exercise(&h).await {
        Ok((layouts, browser)) => write_json(
            &h.evidence.join(format!("{REPORT}.json")),
            &json!({"status":"passed","environment":h.environment,"browser":browser,
                "scope":"carga colada, recusa de formato com preenchimento mantido, lote parcial inválido bloqueado e descartado, diferença de truncagem aprovada por outra pessoa, aceite e exportação de controle",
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

fn file(cutoff: &str, rows: &[String]) -> String {
    let mut out = format!(
        "formato;{FORMAT}\n{}\norigem;Sistema anterior fictício;;{cutoff};;;;;;Responsável fictícia;",
        COLUMNS
    );
    for row in rows {
        out.push('\n');
        out.push_str(row);
    }
    out
}

async fn capture(
    h: &Harness,
    browser: &Browser,
    stem: &str,
    layouts: &mut Vec<Value>,
) -> TestResult {
    capture_at(h, browser, PAGE, stem, layouts).await
}

async fn capture_at(
    h: &Harness,
    browser: &Browser,
    route: &str,
    stem: &str,
    layouts: &mut Vec<Value>,
) -> TestResult {
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        // A emulação móvel recalcula a escala depois do primeiro quadro.
        let settled = browser
            .wait(
                &format!("return innerWidth==={width};"),
                std::time::Duration::from_secs(5),
            )
            .await;
        if settled.is_err() {
            let wide = browser.execute("return {iw:innerWidth,sw:document.documentElement.scrollWidth,items:[...document.querySelectorAll('body *')].filter(e=>!e.closest('.commercial-scroll')&&(e.offsetWidth>360||e.scrollWidth>e.clientWidth+1)).slice(0,12).map(e=>e.tagName+'.'+e.className+':'+e.offsetWidth+'/'+e.scrollWidth+'/'+e.clientWidth+':'+getComputedStyle(e).display)};").await?;
            eprintln!("Largura instável em {stem} {width}: {wide}");
        }
        let layout = geometry(browser, route, width).await?;
        scroll_for_full_capture(browser).await?;
        browser
            .full_screenshot(&h.evidence.join(format!("implantacao-{stem}-{width}.png")))
            .await?;
        layouts.push(json!({"route":route,"state":stem,"width":width,"layout":layout}));
    }
    Ok(())
}

async fn page(h: &Harness, g: &Graph, scope: ImplantationScope) -> TestResult<ImplantationPage> {
    Ok(h.auth
        .implantation_page(&g.owner.session, None, Some(scope), None)
        .await?)
}

async fn exercise(h: &Harness) -> TestResult<(Vec<Value>, Value)> {
    let g = graph(h).await?;
    fixture_grant(
        h,
        &g.owner,
        &g.approver,
        &g.work,
        R::Approver,
        vec![A::View, A::ApproveMeasurement],
    )
    .await?;
    let scope = ImplantationScope {
        contract: g.contract.parse()?,
        work: g.work.parse()?,
    };
    let service = page(h, &g, scope)
        .await?
        .detail
        .ok_or("Obra de ensaio sem implantação disponível")?
        .services[0]
        .id
        .clone();
    let mut layouts = Vec::new();
    let browser = Browser::start(h).await?;
    authenticate(h, &browser, &g.owner).await?;
    browser.viewport(1280, 900, false).await?;

    // Seleção da obra por teclado, a partir da página sem escolha.
    browser.navigate(&format!("{}{PAGE}", h.app_url)).await?;
    assert_eq!(
        browser.text("main h1").await?,
        "Implantação de obra existente"
    );
    let pair = format!("{}:{}", g.contract, g.work);
    browser
        .choose("select[name='obra_contrato']", 1, &pair)
        .await?;
    browser
        .tab_to("form[aria-label='Obra'] button[type='submit']")
        .await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return new URLSearchParams(location.search).has('obra_contrato');",
            WAIT,
        )
        .await?;
    expect(&browser, &["Carregar o arquivo (atual)", &service]).await?;
    capture(h, &browser, "carga", &mut layouts).await?;

    // Arquivo sem o cabeçalho do formato: recusa e preenchimento mantido.
    let wrong = "tipo;referencia\nsaldo;x";
    submit(
        &browser,
        "Colar conteúdo de implantação",
        &[
            ("reason", "Implantação do histórico fictício"),
            ("content", wrong),
        ],
    )
    .await?;
    expect(
        &browser,
        &["A primeira linha deve ser formato;canteiro-implantacao/1"],
    )
    .await?;
    assert_eq!(
        browser
            .property(
                "form[aria-label='Colar conteúdo de implantação'] textarea[name='content']",
                "value"
            )
            .await?,
        wrong
    );
    assert_eq!(
        browser
            .property(
                "form[aria-label='Colar conteúdo de implantação'] input[name='reason']",
                "value"
            )
            .await?,
        "Implantação do histórico fictício"
    );
    capture(h, &browser, "recusa-formato", &mut layouts).await?;

    // Lote com uma linha inválida: carregado, mas o aceite do lote inteiro fica bloqueado.
    let partial = file(
        &g.start,
        &[
            format!("saldo;{service};;;1;;10,00;;;;"),
            format!("titulo;NF-1;;{};;;100.00;;liquidado;;", g.start),
        ],
    );
    submit(
        &browser,
        "Colar conteúdo de implantação",
        &[
            ("reason", "Implantação do histórico fictício"),
            ("content", &partial),
        ],
    )
    .await?;
    expect(
        &browser,
        &["Obra em implantação", "Carregado, aguardando conferência"],
    )
    .await?;
    submit(
        &browser,
        "2. Conferir com o contrato",
        &[("reason", "Conferência do lote fictício")],
    )
    .await?;
    expect(
        &browser,
        &[
            "Recusada na coluna valor",
            "1 linha(s) recusada(s)",
            "Obra em implantação",
        ],
    )
    .await?;
    assert_eq!(
        browser
            .execute(
                "return !document.querySelector(\"form[aria-label='4. Aceitar a implantação']\");"
            )
            .await?,
        true,
        "Lote com recusa não pode oferecer aceite"
    );
    capture(h, &browser, "lote-parcial-bloqueado", &mut layouts).await?;
    submit(
        &browser,
        "Descartar o lote",
        &[("reason", "Arquivo será corrigido na origem")],
    )
    .await?;
    expect(&browser, &["Descartado"]).await?;
    // O mesmo arquivo, byte a byte, volta como lote novo depois do descarte.
    submit(
        &browser,
        "Colar conteúdo de implantação",
        &[
            ("reason", "Mesmo arquivo carregado de novo"),
            ("content", &partial),
        ],
    )
    .await?;
    expect(
        &browser,
        &["Obra em implantação", "Carregado, aguardando conferência"],
    )
    .await?;
    submit(
        &browser,
        "Descartar o lote",
        &[("reason", "Arquivo será corrigido na origem")],
    )
    .await?;
    expect(&browser, &["Descartado"]).await?;

    // Lote correto com diferença de truncagem de um centavo.
    let good = file(
        &g.start,
        &[format!(
            "saldo;{service};;;1;;10,01;;;Truncagem do sistema anterior;"
        )],
    );
    submit(
        &browser,
        "Colar conteúdo de implantação",
        &[
            ("reason", "Implantação do histórico fictício"),
            ("content", &good),
        ],
    )
    .await?;
    submit(
        &browser,
        "2. Conferir com o contrato",
        &[("reason", "Conferência do lote fictício")],
    )
    .await?;
    expect(
        &browser,
        &[
            "Diferença aguardando aprovação",
            "10,01 informado no sistema anterior",
            "Aprovar diferenças (atual)",
        ],
    )
    .await?;
    capture(h, &browser, "diferenca-pendente", &mut layouts).await?;
    let batch = page(h, &g, scope)
        .await?
        .detail
        .and_then(|d| d.batch)
        .ok_or("Lote ausente")?;

    // Outra pessoa, com alçada de aprovação de medição, aprova a diferença.
    let other = Browser::start(h).await?;
    authenticate(h, &other, &g.approver).await?;
    other.viewport(360, 900, true).await?;
    other
        .navigate(&format!(
            "{}{PAGE}?contrato={}&obra={}&lote={}",
            h.app_url, g.contract, g.work, batch.id
        ))
        .await?;
    let line = batch
        .lines
        .iter()
        .find(|l| l.reference == service)
        .ok_or("Linha do serviço ausente")?
        .line
        .to_string();
    submit(
        &other,
        "3. Aprovar diferença",
        &[
            ("line", &line),
            (
                "reason",
                "Diferença de truncagem conferida na planilha do sistema anterior.",
            ),
        ],
    )
    .await?;
    expect(&other, &["Diferença aprovada por"]).await?;
    other.close().await?;

    browser
        .navigate(&format!(
            "{}{PAGE}?contrato={}&obra={}&lote={}",
            h.app_url, g.contract, g.work, batch.id
        ))
        .await?;
    submit(
        &browser,
        "4. Aceitar a implantação",
        &[("reason", "Saldos conferidos e aprovados")],
    )
    .await?;
    expect(
        &browser,
        &[
            "Aceito, saldos em uso",
            "Implantação aceita",
            "10,01 informado no sistema anterior",
        ],
    )
    .await?;
    assert_eq!(
        browser
            .execute("return !document.body.textContent.includes('Obra em implantação');")
            .await?,
        true
    );
    capture(h, &browser, "aceita", &mut layouts).await?;

    // A página de medições mostra o acumulado vindo do sistema anterior.
    let measurements = "/privado/medicoes";
    browser
        .navigate(&format!(
            "{}{measurements}?obra={}&contrato={}",
            h.app_url, g.work, g.contract
        ))
        .await?;
    expect(
        &browser,
        &[
            "O acumulado anterior vem da implantação aceita",
            "10,01 informados no sistema anterior",
        ],
    )
    .await?;
    capture_at(h, &browser, measurements, "medicoes-saldo", &mut layouts).await?;

    // Exportação de controle com identificadores, e isolamento de quem não tem acesso.
    let export = format!(
        "{}{PAGE}/controle.csv?contrato={}&obra={}&lote={}",
        h.app_url, g.contract, g.work, batch.id
    );
    let csv = h
        .http
        .get(&export)
        .header(
            "Cookie",
            format!("__Host-canteiro-session={}", g.owner.session),
        )
        .send()
        .await?
        .text()
        .await?;
    assert!(
        csv.contains(&batch.id.to_string())
            && csv.contains(&g.contract)
            && csv.contains("\"10.01\"")
    );
    isolated(h, &g, &export).await?;
    isolated(
        h,
        &g,
        &format!(
            "{}{PAGE}?contrato={}&obra={}",
            h.app_url, g.contract, g.work
        ),
    )
    .await?;
    let versions = browser.versions.clone();
    browser.close().await?;
    Ok((layouts, versions))
}
