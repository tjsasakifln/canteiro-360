//! Migração administrativa explícita. O servidor HTTP nunca recebe esta credencial.
use canteiro_persistence::{
    Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits, migrate, party_key_usage,
};

const USAGE: &str = "Use canteiro-db migrate ou canteiro-db party-key-usage, com as configurações externas do ambiente.";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let command = match args.as_slice() {
        [command] if command == "migrate" || command == "party-key-usage" => command.as_str(),
        _ => return Err(USAGE.into()),
    };
    let migrator = DatabaseSettings::from_external_url(
        &std::env::var("CANTEIRO_MIGRATION_DATABASE_URL")
            .map_err(|_| "Injete a configuração externa do usuário de migração.")?,
    )?;
    if command == "party-key-usage" {
        // Contagem para decidir quando uma chave anterior pode sair da configuração.
        // Nenhum número de conta é lido; nada é alterado no banco.
        for (envelope, key, count) in party_key_usage(&migrator).await? {
            match key {
                Some(key) => println!("Chave {key}: {count} revisões de conta."),
                None => println!(
                    "Envelope {envelope} sem identificador de chave: {count} revisões de conta (ilegíveis com as chaves atuais)."
                ),
            }
        }
        return Ok(());
    }
    let environment: DatabaseEnvironment = std::env::var("CANTEIRO_ENV")
        .map_err(|_| "CANTEIRO_ENV precisa identificar explicitamente o ambiente de migração.")?
        .parse()?;
    let runtime = DatabaseSettings::from_external_url(
        &std::env::var("CANTEIRO_DATABASE_URL")
            .map_err(|_| "Injete a configuração externa do usuário de execução.")?,
    )?;
    migrate(&migrator, &runtime, environment).await?;
    let database = Database::connect(&runtime, environment, TransactionLimits::default()).await?;
    database.close().await;
    println!("Migrações verificadas e usuário de execução conferido.");
    Ok(())
}
