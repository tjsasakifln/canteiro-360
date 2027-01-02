//! Consumidores independentes de notificações, cadernos de medição,
//! relatórios e operações externas das integrações.
mod providers;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use canteiro_application::auth::AuthService;
use canteiro_application::auth::organizations::integrations::{
    SIGNATURE_PROVIDER_TOKEN_ENV, SIGNATURE_PROVIDER_URL_ENV, provider_base_url,
};
use canteiro_application::{measurement_book, report_queue};
use canteiro_persistence::{
    Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits,
    reliability_outbox::NotificationStep,
};
use std::{
    error::Error,
    time::{Duration, Instant},
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--check"] {
        println!("Canteiro 360: executável de processamento disponível.");
        return Ok(());
    }
    if !args.is_empty() {
        return Err("Use canteiro-jobs ou canteiro-jobs --check".into());
    }
    let environment: DatabaseEnvironment = std::env::var("CANTEIRO_ENV")
        .map_err(|_| "Identifique o ambiente de processamento em CANTEIRO_ENV.")?
        .parse()?;
    let settings = DatabaseSettings::from_external_url(
        &std::env::var("CANTEIRO_DATABASE_URL")
            .map_err(|_| "Injete a configuração externa do PostgreSQL para o processamento.")?,
    )?;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let database = Database::connect(&settings, environment, TransactionLimits::default()).await?;
    let integrations = integrations(&database, environment).await?;
    tokio::select! {
        _ = run(&database) => {},
        _ = run_measurement_books(&database) => {},
        _ = run_reports(&database) => {},
        _ = run_integrations(integrations.as_ref()) => {},
        _ = shutdown() => {},
    }
    database.close().await;
    Ok(())
}

async fn run(database: &Database) {
    let mut last_connection_warning = None;
    loop {
        // Fila de contratos e caixa de entrada avançam de forma independente.
        // A fila de e-mails permanece fora deste processador: sem provedor,
        // nenhuma mensagem externa pode ser dada como entregue.
        let contract = database.consume_contract_notification().await;
        let notice = database.consume_user_notice_delivery().await;
        let failed = contract.is_err() || notice.is_err();
        let delivered = matches!(contract, Ok(NotificationStep::Delivered))
            || matches!(notice, Ok(NotificationStep::Delivered));
        let deferred = matches!(contract, Ok(NotificationStep::Deferred))
            || matches!(notice, Ok(NotificationStep::Deferred));

        if failed {
            let now = Instant::now();
            if last_connection_warning
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(60))
            {
                tracing::warn!("Não foi possível consultar uma das filas de comunicação.");
                last_connection_warning = Some(now);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        } else {
            last_connection_warning = None;
            if deferred {
                tracing::warn!("Uma comunicação foi adiada para nova tentativa.");
            }
            if delivered || deferred {
                tokio::task::yield_now().await;
            } else {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn run_measurement_books(database: &Database) {
    let mut last_warning = None;
    loop {
        match measurement_book::run_next(database).await {
            Ok(true) => {
                last_warning = None;
                tokio::task::yield_now().await;
            }
            Ok(false) => {
                last_warning = None;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(_) => {
                let now = Instant::now();
                if last_warning
                    .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(60))
                {
                    tracing::warn!("Não foi possível avançar a fila de cadernos de medição.");
                    last_warning = Some(now);
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn run_reports(database: &Database) {
    let mut last_warning: Option<Instant> = None;
    loop {
        match report_queue::run_next(database).await {
            Ok(true) => {
                last_warning = None;
                tokio::task::yield_now().await;
            }
            Ok(false) => tokio::time::sleep(Duration::from_secs(1)).await,
            Err(_) => {
                if last_warning.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                    tracing::warn!("Não foi possível avançar a fila de relatórios.");
                    last_warning = Some(Instant::now());
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// Serviço e adaptadores das integrações. Sem a chave externa não há como
/// abrir os segredos das conexões: nada é enviado e o motivo vai ao registro.
struct Integrations {
    service: AuthService,
    provider: Option<providers::HttpSignatureProvider>,
    transport: providers::HttpWebhookTransport,
}

async fn integrations(
    database: &Database,
    environment: DatabaseEnvironment,
) -> Result<Option<Integrations>, Box<dyn Error + Send + Sync>> {
    let Ok(encoded) = std::env::var("CANTEIRO_AUTH_KEY") else {
        tracing::warn!(
            "Operações externas das integrações desligadas: injete CANTEIRO_AUTH_KEY, a mesma chave do servidor web."
        );
        return Ok(None);
    };
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(encoded.trim())
        .ok()
        .and_then(|k| k.try_into().ok())
        .filter(|k| k != &[0; 32])
        .ok_or("A chave externa de autenticação deve conter 32 bytes aleatórios em base64url.")?;
    let provider = match std::env::var(SIGNATURE_PROVIDER_URL_ENV) {
        Ok(url) => {
            let base = provider_base_url(&url, environment == DatabaseEnvironment::Development)?;
            let token = std::env::var(SIGNATURE_PROVIDER_TOKEN_ENV).ok();
            Some(providers::HttpSignatureProvider::new(base, token)?)
        }
        Err(_) => {
            tracing::info!(
                "Provedor de assinatura não configurado: pedidos de assinatura ficam registrados e não são enviados."
            );
            None
        }
    };
    let service = AuthService::new(database.clone(), key)
        .await
        .map_err(|_| "Não foi possível preparar o serviço das integrações.")?
        .with_signature_delivery(provider.is_some());
    Ok(Some(Integrations {
        service,
        provider,
        transport: providers::HttpWebhookTransport::new()?,
    }))
}

/// Envia as operações externas prontas (a espera entre tentativas fica no
/// banco) e, com provedor configurado, reconcilia pedidos de assinatura.
async fn run_integrations(integrations: Option<&Integrations>) {
    let Some(i) = integrations else {
        return std::future::pending().await;
    };
    let kinds = AuthService::external_kinds(i.provider.is_some());
    let mut last_warning: Option<Instant> = None;
    let mut last_reconcile: Option<Instant> = None;
    loop {
        let step = match &i.provider {
            Some(p) => i.service.external_run_kinds(p, &i.transport, &kinds).await,
            None => {
                i.service
                    .external_run_kinds(&providers::NoProvider, &i.transport, &kinds)
                    .await
            }
        };
        let reconcile_due = last_reconcile.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        let reconciled = match (&i.provider, reconcile_due) {
            (Some(p), true) => {
                let r = i.service.signature_reconcile_next(p, 10).await;
                if !matches!(r, Ok(true)) {
                    last_reconcile = Some(Instant::now());
                }
                r
            }
            _ => Ok(false),
        };
        match (step, reconciled) {
            (Ok(a), Ok(b)) => {
                last_warning = None;
                if a || b {
                    tokio::task::yield_now().await;
                } else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            _ => {
                if last_warning.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                    tracing::warn!("Não foi possível avançar a fila de operações externas.");
                    last_warning = Some(Instant::now());
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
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
