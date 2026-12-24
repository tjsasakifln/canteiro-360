//! Consumidor da saída transacional: entrega avisos no contexto da empresa de cada
//! mensagem, com reserva por prazo, tentativas limitadas e deduplicação no destino.
use canteiro_application::{
    auth::organizations::{BudgetSheetWorker, DocumentWorker},
    files::DocumentFiles,
    jobs::{Dispatcher, DispatcherConfig, InternalCourier},
};
use canteiro_persistence::{
    Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits,
    budget_sheets::BudgetSheetJobs,
    documents::{DocumentJobs, ResumeRequest, resume_held_inspections},
    history::OutboxWorker,
};
use std::{error::Error, process::ExitCode, time::Duration};

const USAGE: &str = "Use canteiro-jobs --check, canteiro-jobs --once, canteiro-jobs (execução contínua) ou canteiro-jobs --retomar-suspensos --operador \"<quem retoma>\" --motivo \"<motivo>\" [--empresa <identificador>] [--envio <identificador>] (operador, com a credencial de operação).";
/// Intervalo entre lotes quando a fila está vazia.
const IDLE: Duration = Duration::from_secs(5);
/// Arquivos em quarentena verificados por rodada.
const SCAN_BATCH: i32 = 20;
/// Planilhas orçamentárias lidas por rodada (issue 19).
const SHEET_BATCH: i32 = 5;
/// Limpeza de respostas guardadas vencidas, uma vez por hora.
const PURGE_EVERY: u32 = 720;
/// Varredura da caixa de pendências a cada 60 ciclos (cerca de 5 minutos).
const SWEEP_EVERY: u32 = 60;

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Check,
    Once,
    Loop,
    /// Comando do operador: devolve à fila os envios de PDF suspensos por falha do
    /// servidor, com o motivo informado (revisão 010-fix6, I1). Nunca roda sozinho, nem
    /// na inicialização nem em `--once`. Quem retoma é obrigatório e fica na auditoria;
    /// empresa e envio limitam o alcance (revisão 010-fix7, m3).
    Resume(Resume),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Resume {
    operator: String,
    reason: String,
    company: Option<uuid::Uuid>,
    upload: Option<uuid::Uuid>,
}

fn resume_options(args: &[String]) -> Option<Resume> {
    let mut found = Resume::default();
    let (mut operator, mut reason) = (None, None);
    for pair in args.chunks(2) {
        let [name, value] = pair else {
            return None;
        };
        let slot_taken = match name.as_str() {
            "--operador" => operator.replace(value.clone()).is_some(),
            "--motivo" => reason.replace(value.clone()).is_some(),
            "--empresa" => found
                .company
                .replace(uuid::Uuid::parse_str(value).ok()?)
                .is_some(),
            "--envio" => found
                .upload
                .replace(uuid::Uuid::parse_str(value).ok()?)
                .is_some(),
            _ => return None,
        };
        if slot_taken {
            return None;
        }
    }
    found.operator = operator?;
    found.reason = reason?;
    Some(found)
}

fn mode(args: &[String]) -> Option<Mode> {
    match args {
        [] => Some(Mode::Loop),
        [one] if one == "--check" => Some(Mode::Check),
        [one] if one == "--once" => Some(Mode::Once),
        [one, rest @ ..] if one == "--retomar-suspensos" => resume_options(rest).map(Mode::Resume),
        _ => None,
    }
}

/// Retomada pelo operador: confere o leitor isolado de PDF como o serviço faria e só então
/// devolve à fila os envios suspensos, com a credencial de operação
/// (`CANTEIRO_MIGRATION_DATABASE_URL`). O papel de execução comum à API e ao serviço de
/// tarefas não lista nem retoma suspensos.
async fn resume(request: &Resume) -> Result<(), Box<dyn Error + Send + Sync>> {
    environment()?;
    if DocumentFiles::from_env()?.is_none() {
        return Err("Informe CANTEIRO_OBJECT_ROOT: a retomada exige o leitor isolado de PDF conferido como no serviço.".into());
    }
    let operator = DatabaseSettings::from_external_url(
        &std::env::var("CANTEIRO_MIGRATION_DATABASE_URL")
            .map_err(|_| "Injete a credencial de operação (CANTEIRO_MIGRATION_DATABASE_URL) para retomar envios suspensos.")?,
    )?;
    let resumed = resume_held_inspections(
        &operator,
        &ResumeRequest {
            operator: &request.operator,
            reason: &request.reason,
            company: request.company,
            upload: request.upload,
        },
    )
    .await
    .map_err(|_| {
        "A retomada não foi concluída. Informe quem retoma (3 a 120 caracteres) e um motivo de 3 a 200 caracteres e confira a credencial de operação; os envios já retomados ficam registrados na auditoria de cada empresa, e a pessoa autora de cada um recebe um aviso."
    })?;
    tracing::warn!(
        retomados = resumed,
        operador = request.operator.as_str(),
        motivo = request.reason.as_str(),
        empresa = ?request.company,
        envio = ?request.upload,
        "envios de PDF suspensos por falha do servidor devolvidos à fila por comando do operador"
    );
    println!("Envios de PDF suspensos devolvidos à fila de inspeção: {resumed}.");
    Ok(())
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
    let work = async {
        match &mode {
            Mode::Resume(request) => resume(request).await,
            _ => run(mode).await,
        }
    };
    match runtime.block_on(work) {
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
        // Envios suspensos por falha do servidor não voltam aqui: nem a inicialização nem
        // `--once` os retomam (revisão 010-fix6, I1); só `--retomar-suspensos`.
        Some(files) => Some(DocumentWorker::new(
            DocumentJobs::new(database.clone()),
            files,
        )),
        None => {
            tracing::warn!(
                "CANTEIRO_OBJECT_ROOT ausente: arquivos em quarentena não serão verificados"
            );
            None
        }
    };
    let sheets = BudgetSheetWorker::new(BudgetSheetJobs::new(database.clone()));
    if mode == Mode::Once {
        match sheets.run_once(SHEET_BATCH).await {
            Ok(s) => tracing::info!(
                ready = s.ready,
                failed = s.failed,
                skipped = s.skipped,
                expired = s.expired,
                "leitura de planilhas orçamentárias"
            ),
            Err(_) => tracing::warn!("leitura de planilhas adiada; a entrega segue"),
        }
        if let Some(documents) = &documents {
            let scanned = documents.run_once(SCAN_BATCH).await?;
            tracing::info!(
                accepted = scanned.accepted,
                rejected = scanned.rejected,
                quarantined = scanned.quarantined,
                conflicts = scanned.conflicts,
                failed = scanned.failed,
                expired = scanned.expired,
                held_expired = scanned.held_expired,
                "verificação de documentos"
            );
        }
        // Revisão 015, M-1: a falha da varredura não impede a entrega dos avisos.
        match dispatcher.sweep_inbox().await {
            Ok(swept) => tracing::info!(
                reminders = swept.reminders,
                withdrawn = swept.withdrawn,
                failed = swept.failed,
                "varredura de pendências"
            ),
            Err(_) => tracing::warn!("varredura de pendências adiada; a entrega segue"),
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
                Ok(s)
                    if s.accepted + s.rejected + s.conflicts + s.failed + s.held_expired > 0
                        || s.expired > 0 =>
                {
                    tracing::info!(
                        accepted = s.accepted,
                        rejected = s.rejected,
                        quarantined = s.quarantined,
                        conflicts = s.conflicts,
                        failed = s.failed,
                        expired = s.expired,
                        held_expired = s.held_expired,
                        "verificação de documentos"
                    );
                }
                Ok(_) => {}
                Err(_) => tracing::warn!("verificação de documentos adiada para o próximo ciclo"),
            }
        }
        match sheets.run_once(SHEET_BATCH).await {
            Ok(s) if s.ready + s.failed + s.expired > 0 => tracing::info!(
                ready = s.ready,
                failed = s.failed,
                skipped = s.skipped,
                expired = s.expired,
                "leitura de planilhas orçamentárias"
            ),
            Ok(_) => {}
            Err(_) => tracing::warn!("leitura de planilhas adiada para o próximo ciclo"),
        }
        if rounds.is_multiple_of(SWEEP_EVERY) {
            match dispatcher.sweep_inbox().await {
                Ok(s) if s.reminders + s.withdrawn + s.failed > 0 => tracing::info!(
                    reminders = s.reminders,
                    withdrawn = s.withdrawn,
                    failed = s.failed,
                    "varredura de pendências"
                ),
                Ok(_) => {}
                Err(_) => tracing::warn!("varredura de pendências adiada para o próximo ciclo"),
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
        // Revisão 010-fix6 (I1) e 010-fix7 (m3): a retomada exige o comando, quem retoma
        // e o motivo, nunca implícita; empresa e envio são opcionais.
        let args = |list: &[&str]| list.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        let company = "8f8f8f8f-1111-4222-8333-444444444444";
        assert_eq!(
            mode(&args(&[
                "--retomar-suspensos",
                "--operador",
                "Operação Fictícia",
                "--motivo",
                "leitor reinstalado",
                "--empresa",
                company
            ])),
            Some(Mode::Resume(Resume {
                operator: "Operação Fictícia".into(),
                reason: "leitor reinstalado".into(),
                company: Some(company.parse().unwrap()),
                upload: None,
            }))
        );
        for refused in [
            &["--retomar-suspensos"][..],
            &["--retomar-suspensos", "leitor reinstalado"],
            &["--retomar-suspensos", "--motivo", "leitor reinstalado"],
            &["--retomar-suspensos", "--operador", "Operação Fictícia"],
            &[
                "--retomar-suspensos",
                "--operador",
                "A",
                "--motivo",
                "m",
                "--empresa",
                "outra",
            ],
            &[
                "--retomar-suspensos",
                "--operador",
                "A",
                "--operador",
                "B",
                "--motivo",
                "m",
            ],
            &[
                "--retomar-suspensos",
                "--operador",
                "A",
                "--motivo",
                "m",
                "--envio",
            ],
        ] {
            assert_eq!(mode(&args(refused)), None, "{refused:?}");
        }
    }
}
