//! Navegação autenticada das áreas de execução. Não substitui os ensaios de
//! autorização, gravação e revisão das fichas completas.
#[allow(dead_code)]
mod support;

use serde_json::json;
use support::{
    Browser, ENTER, Harness, TestResult,
    access_fixture::{account, company},
    write_json,
};

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn execution_hubs_are_private_responsive_and_keyboard_reachable() -> TestResult {
    let h = Harness::start("execution-hubs").await?;
    let owner = account(&h, "exec-owner", true).await?;
    let name = "Obra de execução fictícia";
    company(&h, &owner, name).await?;
    let browser = Browser::start(&h).await?;
    browser.navigate(&h.app_url).await?;
    browser
        .post(
            "cookie",
            json!({"cookie":{"name":"__Host-canteiro-session","value":owner.session,
            "path":"/","secure":true,"httpOnly":true,"sameSite":"Strict"}}),
        )
        .await?;
    let paths = [
        ("/privado/planejamento", "Planejamento", "planejamento"),
        ("/privado/inicio", "Ordem de início", "inicio"),
        ("/privado/diario", "Diário", "diario"),
        ("/privado/qualidade", "Qualidade", "qualidade"),
    ];
    let mut layouts = Vec::new();
    for (path, heading, stem) in paths {
        let result = h.http.get(format!("{}{path}", h.app_url)).send().await?;
        assert!(
            !result.status().is_success(),
            "área privada sem autenticação: {path}"
        );
        for width in [360, 1280] {
            browser.viewport(width, 900, width == 360).await?;
            browser
                .navigate(&format!("{}/privado/inicio", h.app_url))
                .await?;
            let selector = format!(r#"nav[aria-label="Áreas"] a[href="{path}"]"#);
            browser.tab_to(&selector).await?;
            browser.key(ENTER).await?;
            assert!(browser.text("main h1").await?.contains(heading));
            let geometry = browser
                .execute("return {width: innerWidth, scroll: document.documentElement.scrollWidth, h1: document.querySelectorAll('h1').length};")
                .await?;
            assert_eq!(geometry["width"], width);
            assert!(
                geometry["scroll"]
                    .as_u64()
                    .is_some_and(|n| n <= width as u64),
                "{path} {geometry}"
            );
            assert_eq!(geometry["h1"], 1);
            browser
                .execute("document.activeElement?.blur(); window.scrollTo(0, 0); return true;")
                .await?;
            browser
                .full_screenshot(&h.evidence.join(format!("execucao-{stem}-{width}.png")))
                .await?;
            layouts.push(json!({"route":path, "width":width, "geometry":geometry}));
        }
    }
    write_json(
        &h.evidence.join("execution-hubs.json"),
        &json!({"status":"passed", "environment":h.environment, "layouts":layouts}),
    )?;
    Ok(())
}
