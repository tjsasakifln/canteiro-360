//! Consumidor da saída transacional: entrega avisos no contexto da empresa de cada
//! mensagem, com reserva por prazo, tentativas limitadas e deduplicação no destino.
use canteiro_application::{
    auth::organizations::DocumentWorker,
    files::DocumentFiles,
    jobs::{Dispatcher, DispatcherConfig, InternalCourier},
};
use canteiro_persistence::{
    Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits, documents::DocumentJobs,
    history::OutboxWorker,
};
use std::{error::Error, process::ExitCode, time::Duration};

const USAGE: &str =
    "Use canteiro-jobs --check, canteiro-jobs --once ou canteiro-jobs (execução contínua).";
/// Intervalo entre lotes quando a fila está vazia.
const IDLE: Duration = Duration::from_secs(5);
/// Arquivos em quarentena verificados por rodada.
const SCAN_BATCH: i32 = 20;
/// Limpeza de respostas guardadas vencidas, uma vez por hora.
const PURGE_EVERY: u32 = 720;

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Check,
    Once,
    Loop,
}

fn mode(args: &[String]) -> Option<Mode> {
    match args {
        [] => Some(Mode::Loop),
        [one] if one == "--check" => Some(Mode::Check),
        [one] if one == "--once" => Some(Mode::Once),
        _ => None,
    }
}

fn environment() -> Result<DatabaseEnvironment, Box<dyn Error + Send + Sync>> {
    match std::env::var("CANTEIRO_ENV").as_deref() {
        Ok("development") => Ok(DatabaseEnvironment::Development),
        Ok("homologation") => Ok(DatabaseEnvironment::Homologation),
        _ => Err("Informe CANTEIRO_ENV como development ou homologation.".into()),
    }
}

async fn connect() -> Result<Database, Box<dyn Error + Send + Sync>> {
    let environment = environment()?;
    let settings = DatabaseSettings::from_external_url(
        &std::env::var("CANTEIRO_DATABASE_URL")
            .map_err(|_| "Injete a configuração externa do PostgreSQL antes de iniciar.")?,
    )?;
    Ok(Database::connect(&settings, environment, TransactionLimits::default()).await?)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(mode) = mode(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    if mode == Mode::Check {
        println!(
            "Canteiro 360: consumidor de avisos e verificador de documentos disponível. Use --once para processar um lote."
        );
        return ExitCode::SUCCESS;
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
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => return ExitCode::FAILURE,
    };
    match runtime.block_on(run(mode)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(mode: Mode) -> Result<(), Box<dyn Error + Send + Sync>> {
    let database = connect().await?;
    let worker = OutboxWorker::new(database.clone());
    let dispatcher = Dispatcher::new(
        worker.clone(),
        InternalCourier::new(worker),
        DispatcherConfig::default(),
    );
    let documents = match DocumentFiles::from_env()? {
        Some(files) => {
            let worker = DocumentWorker::new(DocumentJobs::new(database.clone()), files);
            // O leitor isolado acabou de passar pela conferência: envios suspensos por
            // falha do servidor voltam para a fila (revisão 010-fix5, I1).
            let resumed = worker.resume_held().await?;
            if resumed > 0 {
                tracing::warn!(
                    retomados = resumed,
                    "envios de PDF suspensos por falha do servidor voltaram para a fila de inspeção"
                );
            }
            Some(worker)
        }
        None => {
            tracing::warn!(
                "CANTEIRO_OBJECT_ROOT ausente: arquivos em quarentena não serão verificados"
            );
            None
        }
    };
    if mode == Mode::Once {
        if let Some(documents) = &documents {
            let scanned = documents.run_once(SCAN_BATCH).await?;
            tracing::info!(
                accepted = scanned.accepted,
                rejected = scanned.rejected,
                quarantined = scanned.quarantined,
                conflicts = scanned.conflicts,
                failed = scanned.failed,
                expired = scanned.expired,
                "verificação de documentos"
            );
        }
        let summary = dispatcher.run_once().await?;
        let purged = dispatcher.purge_results().await?;
        tracing::info!(
            delivered = summary.delivered,
            retrying = summary.retrying,
            failed = summary.failed,
            skipped = summary.skipped,
            purged,
            "lote processado"
        );
        database.close().await;
        return Ok(());
    }
    let mut rounds = 0_u32;
    let stop = shutdown();
    tokio::pin!(stop);
    loop {
        // Um lote em andamento termina antes do encerramento; a reserva protege o restante.
        if let Some(documents) = &documents {
            match documents.run_once(SCAN_BATCH).await {
                Ok(s) if s.accepted + s.rejected + s.conflicts + s.failed > 0 || s.expired > 0 => {
                    tracing::info!(
                        accepted = s.accepted,
                        rejected = s.rejected,
                        quarantined = s.quarantined,
                        conflicts = s.conflicts,
                        failed = s.failed,
                        expired = s.expired,
                        "verificação de documentos"
                    );
                }
                Ok(_) => {}
                Err(_) => tracing::warn!("verificação de documentos adiada para o próximo ciclo"),
            }
        }
        match dispatcher.run_once().await {
            Ok(summary) if summary.delivered + summary.retrying + summary.failed > 0 => {
                tracing::info!(
                    delivered = summary.delivered,
                    retrying = summary.retrying,
                    failed = summary.failed,
                    skipped = summary.skipped,
                    "lote processado"
                );
            }
            Ok(_) => {}
            Err(_) => tracing::warn!("banco indisponível; nova tentativa no próximo ciclo"),
        }
        rounds = rounds.wrapping_add(1);
        if rounds.is_multiple_of(PURGE_EVERY) && dispatcher.purge_results().await.is_err() {
            tracing::warn!("limpeza de respostas vencidas adiada");
        }
        tokio::select! {
            _ = &mut stop => break,
            _ = tokio::time::sleep(IDLE) => {}
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_modes_are_accepted() {
        assert_eq!(mode(&[]), Some(Mode::Loop));
        assert_eq!(mode(&["--check".into()]), Some(Mode::Check));
        assert_eq!(mode(&["--once".into()]), Some(Mode::Once));
        assert_eq!(mode(&["--other".into()]), None);
        assert_eq!(mode(&["--once".into(), "--check".into()]), None);
    }
}
