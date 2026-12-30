//! Migração administrativa explícita. O servidor HTTP nunca recebe esta credencial.
use canteiro_persistence::{
    Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits, load_municipalities,
    migrate, migration_blockers, parse_municipalities, party_key_usage,
};

const USAGE: &str = "Use canteiro-db migrate, canteiro-db party-key-usage ou canteiro-db load-municipalities <arquivo> <fonte e versão>, com as configurações externas do ambiente.";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let command = match args.as_slice() {
        [command] if command == "migrate" || command == "party-key-usage" => command.as_str(),
        [command, _, _] if command == "load-municipalities" => command.as_str(),
        _ => return Err(USAGE.into()),
    };
    let migrator = DatabaseSettings::from_external_url(
        &std::env::var("CANTEIRO_MIGRATION_DATABASE_URL")
            .map_err(|_| "Injete a configuração externa do usuário de migração.")?,
    )?;
    if command == "load-municipalities" {
        // Tabela oficial de municípios fornecida pelo operador (arquivo `código;nome;UF`,
        // por exemplo exportado da DTB do IBGE). A fonte e a versão ficam em cada linha.
        let text = std::fs::read_to_string(&args[1])
            .map_err(|_| "Não foi possível ler o arquivo de municípios.")?;
        let rows = parse_municipalities(&text)?;
        let load = load_municipalities(&migrator, &rows, &args[2]).await?;
        println!(
            "Municípios: {} incluídos, {} atualizados, {} sem alteração.",
            load.inserted, load.updated, load.unchanged
        );
        return Ok(());
    }
    if command == "party-key-usage" {
        // Contagem para decidir quando uma chave anterior pode sair da configuração.
        // Nenhum número de conta é lido; nada é alterado no banco. A consulta trava as
        // tabelas de contas enquanto conta: rodar fora do horário de uso.
        let (usage, accounts) = party_key_usage(&migrator).await?;
        for item in &usage {
            let name = match item.key {
                Some(key) => format!("Chave {key}"),
                None => format!(
                    "Envelope {} sem identificador de chave (ilegível com as chaves atuais)",
                    item.envelope
                ),
            };
            println!(
                "{name}: {} revisões de conta, {} delas vigentes.",
                item.revisions, item.current
            );
        }
        if !accounts.is_empty() {
            println!(
                "Contas cuja revisão vigente depende de cada chave (registre de novo antes de retirar a chave):"
            );
        }
        for account in &accounts {
            let key = account.key.map_or_else(
                || format!("envelope {}", account.envelope),
                |k| format!("chave {k}"),
            );
            println!(
                "  {key}: empresa {}, cadastro {}, conta {}",
                account.tenant_id, account.party_id, account.account_id
            );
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
    let blockers = migration_blockers(&migrator).await?;
    if !blockers.is_empty() {
        return Err(blockers.join("\n").into());
    }
    migrate(&migrator, &runtime, environment).await?;
    let database = Database::connect(&runtime, environment, TransactionLimits::default()).await?;
    database.close().await;
    println!("Migrações verificadas e usuário de execução conferido.");
    Ok(())
}
