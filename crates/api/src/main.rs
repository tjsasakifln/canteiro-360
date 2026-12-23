use canteiro_api::{config::Config, render_shell, router};
use canteiro_persistence::{Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits};
use std::{error::Error, io::Write};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() && args != ["--render-shell"] {
        return Err("Use canteiro-api ou canteiro-api --render-shell".into());
    }
    let config = Config::from_env()?;
    if args == ["--render-shell"] {
        std::io::stdout().write_all(render_shell(&config).await?.as_bytes())?;
        return Ok(());
    }
    if !config.site_root.join("pkg/canteiro-web_bg.wasm").is_file() {
        return Err(
            "Artefatos da interface ausentes. Execute cargo xtask build antes de iniciar.".into(),
        );
    }
    // A biblioteca de leitura de PDF registra trechos do arquivo recebido em suas
    // mensagens; ela fica fora do registro mesmo com RUST_LOG (revisão 010-fix3, m1).
    // Desde a rodada 4 ela só roda no processo isolado, que não tem registro.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into())
                .add_directive("lopdf=off".parse().expect("diretiva fixa válida")),
        )
        .init();
    let environment = match config.environment {
        canteiro_api::config::Environment::Development => DatabaseEnvironment::Development,
        canteiro_api::config::Environment::Homologation => DatabaseEnvironment::Homologation,
    };
    let database_settings =
        DatabaseSettings::from_external_url(&std::env::var("CANTEIRO_DATABASE_URL").map_err(
            |_| "Injete a configuração externa do PostgreSQL antes de iniciar o servidor.",
        )?)?;
    let database = Database::connect(
        &database_settings,
        environment,
        TransactionLimits::default(),
    )
    .await?;
    let authentication = canteiro_api::auth::AuthHttp::from_env(database.clone(), &config).await?;
    let mail_worker = authentication.start_mail_worker(config.environment)?;
    let documents = canteiro_application::files::DocumentFiles::from_env()?;
    if documents.is_none() {
        tracing::warn!("CANTEIRO_OBJECT_ROOT ausente: documentos indisponíveis neste servidor");
    }
    let listener = TcpListener::bind(config.bind_addr).await?;
    tracing::info!(address = %listener.local_addr()?, environment = ?config.environment, "Canteiro 360 iniciado");
    let mut app = router(&config);
    if let Some(documents) = documents {
        app = app.layer(axum::Extension(documents));
    }
    axum::serve(
        listener,
        app.layer(axum::Extension(database.clone()))
            .layer(axum::Extension(authentication))
            .into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    if let Some(worker) = mail_worker {
        worker.abort();
    }
    database.close().await;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        if let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
