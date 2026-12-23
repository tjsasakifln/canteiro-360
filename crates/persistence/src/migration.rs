use crate::{
    DatabaseEnvironment, DatabaseSettings, PersistenceError, PersistenceErrorKind,
    error::operation_id,
};
use sqlx::{Connection, PgConnection, migrate::Migrator};
use std::time::Duration;

pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Executado somente pelo processo de migração, nunca pelo servidor HTTP.
/// As identidades são provisionadas externamente e devem apontar ao mesmo banco.
pub async fn migrate(
    migrator: &DatabaseSettings,
    runtime: &DatabaseSettings,
    environment: DatabaseEnvironment,
) -> Result<(), PersistenceError> {
    let operation = operation_id();
    if !migrator.same_database(runtime) || migrator.username() == runtime.username() {
        return Err(PersistenceError::new(
            PersistenceErrorKind::InvalidInput,
            operation,
        ));
    }
    let mut connection = tokio::time::timeout(
        Duration::from_secs(5),
        PgConnection::connect_with(&migrator.options()),
    )
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Timeout, operation))?
    .map_err(|e| PersistenceError::from_sql(&e, operation))?;
    // pg_catalog implícito é pesquisado antes de public, sem mudar o schema de criação.
    sqlx::raw_sql("SET search_path = public; SET lock_timeout = '5s'; SET statement_timeout = '60s'; SET idle_in_transaction_session_timeout = '20s'")
        .execute(&mut connection).await.map_err(|e| PersistenceError::from_sql(&e, operation))?;
    // Identificar primeiro o ambiente, em transação. Nunca relabelar um banco existente.
    initialize_environment(&mut connection, environment)
        .await
        .map_err(|e| PersistenceError::from_sql(&e, operation))?;
    MIGRATOR
        .run(&mut connection)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Internal, operation))?;
    let role = quoted_identifier(runtime.username());
    let database = quoted_identifier(
        runtime
            .options()
            .get_database()
            .expect("configuração validada"),
    );
    let grants = format!(
        "GRANT CONNECT ON DATABASE {database} TO {role}; \
        GRANT USAGE ON SCHEMA canteiro, canteiro_meta, canteiro_auth TO {role}; \
        GRANT SELECT ON canteiro_meta.environment TO {role}; \
        GRANT SELECT (version, checksum, success) ON public._sqlx_migrations TO {role}; \
        GRANT SELECT, INSERT, UPDATE, DELETE ON canteiro.organizations, canteiro.organization_units TO {role}; \
        GRANT SELECT, INSERT, UPDATE, DELETE ON canteiro.organization_members, canteiro.organization_invites, canteiro.organization_access_requests TO {role}; \
        GRANT SELECT ON canteiro.organization_audit TO {role}; \
        REVOKE INSERT ON canteiro.organization_audit FROM {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.owner_context(), canteiro.audit_verify(uuid), canteiro.outbox_ready(integer), canteiro.purge_operation_results() TO {role}; \
        GRANT SELECT, INSERT ON canteiro.audit_events, canteiro.operation_keys, canteiro.outbox, canteiro.notices TO {role}; \
        GRANT UPDATE (result, completed_at, scope_id, entity_type, entity_id) ON canteiro.operation_keys TO {role}; \
        GRANT UPDATE (status, attempts, available_at, lease_id, lease_until, last_error, version, delivered_at) ON canteiro.outbox TO {role}; \
        GRANT SELECT, INSERT, UPDATE, DELETE ON canteiro.edit_allocations TO {role}; \
        GRANT SELECT, INSERT ON canteiro.access_scopes, canteiro.access_grants, canteiro.access_requirements, canteiro.access_policies, canteiro.access_requests, canteiro.access_request_versions, canteiro.access_approvals TO {role}; \
        GRANT UPDATE (revoked_at, version) ON canteiro.access_grants TO {role}; \
        GRANT UPDATE (min_amount) ON canteiro.access_requirements TO {role}; \
        GRANT UPDATE (threshold, approvals_above_threshold, segregate_proposer, version) ON canteiro.access_policies TO {role}; \
        GRANT UPDATE (current_version, status, valid_approvals, updated_at) ON canteiro.access_requests TO {role}; \
        GRANT SELECT, INSERT ON canteiro.document_uploads, canteiro.documents, canteiro.document_versions, canteiro.document_signatures TO {role}; \
        GRANT UPDATE (status, receive_lease, receive_until, receive_attempts, received_size, sha256, media_type, rejection, scanner, scan_attempts, scan_lease, scan_until, scan_available_at, version_id, finished_at, expected_document_version, content_lease, inspection_attempts) ON canteiro.document_uploads TO {role}; \
        GRANT UPDATE (current_version_id, current_number, status, withdrawn_reason, version, updated_at) ON canteiro.documents TO {role}; \
        REVOKE UPDATE (title, category) ON canteiro.documents FROM {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.document_scans_ready(integer), canteiro.document_uploads_expire(integer), canteiro.document_inspection_acquire(uuid, uuid, integer), canteiro.document_inspection_release(uuid, uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.organization_capabilities, canteiro.parties, canteiro.party_contacts, canteiro.party_bank_accounts, canteiro.party_bank_account_revisions, canteiro.professionals, canteiro.professional_designations TO {role}; \
        GRANT UPDATE (reason, granted_by, granted_at, revoked_at, revoked_by, version) ON canteiro.organization_capabilities TO {role}; \
        GRANT UPDATE (name, trade_name, search_key, is_client, is_supplier, email, phone, street, number, complement, district, city, uf, cep, status, status_reason, version, updated_by, updated_at) ON canteiro.parties TO {role}; \
        GRANT UPDATE (active, version) ON canteiro.party_contacts TO {role}; \
        GRANT UPDATE (current_revision, version) ON canteiro.party_bank_accounts TO {role}; \
        GRANT UPDATE (name, search_key, cpf, council, registration, registration_uf, profession, email, phone, status, status_reason, version, updated_by, updated_at) ON canteiro.professionals TO {role}; \
        GRANT UPDATE (status, ends_on, version) ON canteiro.professional_designations TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.actor_has(text) TO {role}; \
        GRANT SELECT ON canteiro.organization_capability_history TO {role}; \
        REVOKE INSERT ON canteiro.organization_capability_history FROM {role}; \
        REVOKE UPDATE, DELETE, TRUNCATE ON canteiro.organization_audit FROM {role}; \
        GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA canteiro_auth TO {role}; \
        REVOKE UPDATE, DELETE ON canteiro_auth.audit FROM {role}; \
        REVOKE INSERT, UPDATE ON canteiro_auth.users FROM {role}; \
        GRANT INSERT (id, email, password_hash) ON canteiro_auth.users TO {role}; \
        GRANT UPDATE (password_hash, password_version, verified, mfa_secret, mfa_pending, mfa_pending_until, mfa_pending_session, mfa_last_step) ON canteiro_auth.users TO {role}"
    );
    // Identificadores vêm da configuração administrativa e são sempre citados.
    sqlx::raw_sql(sqlx::AssertSqlSafe(grants))
        .execute(&mut connection)
        .await
        .map_err(|e| PersistenceError::from_sql(&e, operation))?;
    Ok(())
}

/// Uso de cada chave dos dados de cadastro: `(envelope, chave)` com o total de revisões
/// e quantas delas são a revisão vigente da conta.
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct PartyKeyUsage {
    pub envelope: i32,
    pub key: Option<i32>,
    pub revisions: i64,
    pub current: i64,
}

/// Conta cuja revisão vigente depende de uma chave: empresa, cadastro e conta, sem número.
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct PartyKeyAccount {
    pub envelope: i32,
    pub key: Option<i32>,
    pub tenant_id: uuid::Uuid,
    pub party_id: uuid::Uuid,
    pub account_id: uuid::Uuid,
}

/// Revisões de conta bancária por formato do envelope e identificador da chave, e as
/// contas cuja revisão vigente depende de cada chave (as que precisam ser registradas de
/// novo antes de retirar a chave). Consulta administrativa com o usuário de migração: a
/// segurança por linha é desligada só dentro de uma transação que é sempre desfeita, então
/// nada muda no banco. Enquanto conta, a transação trava as duas tabelas de contas
/// (leitura e gravação de contas de todas as empresas esperam, no máximo 60 s): rodar
/// fora do horário de uso. Não lê nem devolve números de conta; o envelope 1 não guarda
/// identificador.
pub async fn party_key_usage(
    migrator: &DatabaseSettings,
) -> Result<(Vec<PartyKeyUsage>, Vec<PartyKeyAccount>), PersistenceError> {
    let operation = operation_id();
    let mut connection = tokio::time::timeout(
        Duration::from_secs(5),
        PgConnection::connect_with(&migrator.options()),
    )
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Timeout, operation))?
    .map_err(|e| PersistenceError::from_sql(&e, operation))?;
    let sql = |e: sqlx::Error| PersistenceError::from_sql(&e, operation);
    let mut tx = connection.begin().await.map_err(sql)?;
    sqlx::raw_sql("SET LOCAL search_path = pg_catalog; SET LOCAL lock_timeout = '5s'; SET LOCAL statement_timeout = '60s'; \
        ALTER TABLE canteiro.party_bank_account_revisions NO FORCE ROW LEVEL SECURITY; \
        ALTER TABLE canteiro.party_bank_accounts NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .map_err(sql)?;
    let keyed = "SELECT r.tenant_id, r.account_id, a.party_id, (a.current_revision = r.revision) AS current, \
         get_byte(r.account_sealed, 0) AS envelope, \
         CASE WHEN get_byte(r.account_sealed, 0) = 2 THEN get_byte(r.account_sealed, 1) END AS key \
         FROM canteiro.party_bank_account_revisions r \
         JOIN canteiro.party_bank_accounts a ON a.tenant_id = r.tenant_id AND a.id = r.account_id";
    let usage = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT envelope, key, count(*) AS revisions, count(*) FILTER (WHERE current) AS current \
         FROM ({keyed}) k GROUP BY 1, 2 ORDER BY 1, 2"
    )))
    .fetch_all(&mut *tx)
    .await
    .map_err(sql)?;
    let accounts = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT envelope, key, tenant_id, party_id, account_id FROM ({keyed}) k WHERE current \
         ORDER BY envelope, key, tenant_id, party_id, account_id"
    )))
    .fetch_all(&mut *tx)
    .await
    .map_err(sql)?;
    tx.rollback().await.map_err(sql)?;
    Ok((usage, accounts))
}

pub(crate) fn quoted_identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub(crate) async fn initialize_environment(
    connection: &mut PgConnection,
    environment: DatabaseEnvironment,
) -> Result<(), sqlx::Error> {
    let mut tx = connection.begin().await?;
    // Serializa a criação do marcador, inclusive duas chamadas concorrentes com ambientes diferentes.
    sqlx::query("SELECT pg_advisory_xact_lock(360, 2)")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql("CREATE SCHEMA IF NOT EXISTS canteiro_meta; REVOKE ALL ON SCHEMA canteiro_meta FROM PUBLIC; \
        CREATE TABLE IF NOT EXISTS canteiro_meta.environment (singleton BOOLEAN PRIMARY KEY CHECK(singleton), \
        name TEXT NOT NULL CHECK(name IN ('development', 'homologation', 'test'))); \
        REVOKE CREATE ON SCHEMA public FROM PUBLIC").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO canteiro_meta.environment(singleton, name) VALUES(true, $1) ON CONFLICT(singleton) DO NOTHING")
        .bind(environment.as_str()).execute(&mut *tx).await?;
    let actual: String =
        sqlx::query_scalar("SELECT name FROM canteiro_meta.environment WHERE singleton")
            .fetch_one(&mut *tx)
            .await?;
    if actual != environment.as_str() {
        tx.rollback().await?;
        return Err(sqlx::Error::Protocol("Ambiente incompatível".into()));
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn administrative_identifiers_are_quoted() {
        assert_eq!(quoted_identifier("a\"b"), "\"a\"\"b\"");
    }
}
