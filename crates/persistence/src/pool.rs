use crate::{
    DatabaseEnvironment, DatabaseSettings, MIGRATOR, PersistenceError, TransactionLimits,
    error::operation_id,
};
use sqlx::{PgConnection, PgPool, postgres::PgPoolOptions};

/// Compartilhável entre serviços, sem expor pool/executor ou credencial.
#[derive(Clone)]
pub struct Database {
    pub(crate) pool: PgPool,
    pub(crate) limits: TransactionLimits,
}

impl Database {
    pub async fn connect(
        settings: &DatabaseSettings,
        environment: DatabaseEnvironment,
        limits: TransactionLimits,
    ) -> Result<Self, PersistenceError> {
        let operation = operation_id();
        let pool = PgPoolOptions::new()
            .max_connections(limits.max_connections)
            .min_connections(0)
            .acquire_timeout(limits.acquire)
            .after_connect(move |connection, _| {
                Box::pin(async move {
                    clean_session(connection)
                        .await
                        .map_err(redacted_pool_error)?;
                    validate_runtime(connection, environment)
                        .await
                        .map_err(redacted_pool_error)
                })
            })
            // Limpa também antes de emprestar: SET LOCAL restaura um possível SET SESSION
            // anterior. RESET e valores vazios impedem reaparecimento de empresa/ator.
            .before_acquire(move |connection, _| {
                Box::pin(async move {
                    clean_session(connection)
                        .await
                        .map_err(redacted_pool_error)?;
                    validate_runtime(connection, environment)
                        .await
                        .map_err(redacted_pool_error)?;
                    Ok(true)
                })
            })
            .after_release(|connection, _| {
                Box::pin(async move {
                    clean_session(connection)
                        .await
                        .map_err(redacted_pool_error)?;
                    Ok(true)
                })
            })
            .connect_with(settings.options())
            .await
            .map_err(|e| PersistenceError::from_sql(&e, operation))?;
        Ok(Self { pool, limits })
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Database([configuração privada])")
    }
}

fn redacted_pool_error(_: sqlx::Error) -> sqlx::Error {
    // SQLx registra erros dos callbacks internamente. Nunca lhe devolver mensagem
    // do servidor: pode conter a entrada de uma consulta cancelada anteriormente.
    sqlx::Error::Protocol("Conexão de execução indisponível ou incompatível".into())
}

async fn clean_session(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::raw_sql("RESET ROLE; RESET ALL; SET search_path = pg_catalog; SET TIME ZONE 'UTC'; SET row_security = on; SET client_min_messages = 'ERROR'; \
        SET statement_timeout = '5s'; SET lock_timeout = '1s'; SET idle_in_transaction_session_timeout = '20s'; \
        SELECT set_config('canteiro.tenant_id', '', false), set_config('canteiro.actor_id', '', false), \
        set_config('canteiro.operation_id', '', false)").execute(connection).await?;
    Ok(())
}

async fn validate_runtime(
    connection: &mut PgConnection,
    environment: DatabaseEnvironment,
) -> Result<(), sqlx::Error> {
    let safe: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM pg_roles r WHERE pg_has_role(current_user, r.oid, 'MEMBER') \
          AND (r.rolsuper OR r.rolbypassrls OR r.rolcreaterole OR r.rolcreatedb OR r.rolreplication \
            OR r.oid IN (SELECT relowner FROM pg_class WHERE relnamespace IN ('canteiro'::regnamespace, 'canteiro_auth'::regnamespace)) \
            OR r.oid IN (SELECT nspowner FROM pg_namespace WHERE nspname IN ('canteiro', 'canteiro_meta', 'canteiro_auth')) \
            OR r.oid = (SELECT datdba FROM pg_database WHERE datname = current_database()) \
            OR r.rolname IN ('pg_read_all_data', 'pg_write_all_data', 'pg_execute_server_program', 'pg_read_server_files', 'pg_write_server_files'))) \
         AND NOT has_schema_privilege(current_user, 'canteiro', 'CREATE') \
         AND NOT has_schema_privilege(current_user, 'canteiro_meta', 'CREATE') \
         AND NOT has_schema_privilege(current_user, 'public', 'CREATE') \
         AND NOT has_schema_privilege(current_user, 'canteiro_auth', 'CREATE') \
         AND NOT has_column_privilege(current_user, 'canteiro_auth.users', 'privileged', 'INSERT,UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro_auth.audit', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro_auth.audit', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.organization_audit', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.organization_audit', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.organization_audit', 'INSERT') \
         AND NOT has_table_privilege(current_user, 'canteiro.audit_events', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.audit_events', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.audit_heads', 'SELECT,INSERT,UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.audit_heads', 'SELECT,INSERT,UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.operation_keys', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.operation_keys', 'request_hash', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.operation_keys', 'key', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.operation_keys', 'actor_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.operation_keys', 'tenant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.operation_keys', 'act', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.outbox', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.outbox', 'payload', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.outbox', 'dedup_key', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.outbox', 'tenant_id', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.notices', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.notices', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.access_request_versions', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.access_request_versions', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.access_approvals', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.access_approvals', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.access_scopes', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'user_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'role', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'actions', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'max_amount', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'reason', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'source_grant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'valid_from', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'valid_until', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'substitution', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'tenant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.access_grants', 'created_at', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.document_versions', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.document_versions', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.document_signatures', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.document_signatures', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.documents', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.documents', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.documents', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.documents', 'tenant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.documents', 'title', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.documents', 'category', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.document_uploads', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.document_uploads', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.document_uploads', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.document_uploads', 'description', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.document_uploads', 'original_name', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.document_uploads', 'tenant_id', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.party_bank_account_revisions', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.party_bank_account_revisions', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.parties', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.parties', 'tax_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.parties', 'kind', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.parties', 'tenant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.parties', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.party_bank_accounts', 'party_id', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.party_bank_accounts', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.party_contacts', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.professionals', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.professional_designations', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.professional_designations', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.professional_designations', 'professional_id', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.organization_capabilities', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.organization_capability_history', 'INSERT,UPDATE,DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro_ref.municipalities', 'INSERT,UPDATE,DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.work_segments', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.work_segments', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.work_allocations', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.work_allocations', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.work_allocation_lines', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.work_allocation_lines', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.works', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.works', 'id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.works', 'tenant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.works', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.works', 'segments_xact', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.works', 'allocation_xact', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.project_deliverable_decisions', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.project_decisions', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.project_milestones', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.project_revision_deliverables', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.project_revision_criteria', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.project_deliverable_decisions', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.project_decisions', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.projects', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.project_scope_revisions', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.project_deliverables', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.project_stakeholders', 'DELETE,TRUNCATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.projects', 'id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.projects', 'tenant_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.projects', 'code', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.projects', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.projects', 'contract_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_scope_revisions', 'number', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_scope_revisions', 'based_on', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_scope_revisions', 'project_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_scope_revisions', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_deliverables', 'code', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_deliverables', 'project_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.project_stakeholders', 'project_id', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.technical_records', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.technical_record_checks', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.technical_record_relations', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.technical_designations', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.technical_obligations', 'DELETE,TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.technical_exceptions', 'DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.technical_record_checks', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.technical_record_relations', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'number', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'number_normalized', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'kind', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'professional_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'valid_from', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'valid_until', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'activities', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_records', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_designations', 'professional_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_designations', 'activity', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_designations', 'starts_on', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_designations', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_designations', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'requirement', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'activity', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'gate', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'origin', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'source_code', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_obligations', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'obligation_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'obligation_version', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'basis_kind', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'justification', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'valid_until', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'scope_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.technical_exceptions', 'created_by', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.work_links', 'target_id', 'UPDATE') \
         AND NOT has_column_privilege(current_user, 'canteiro.work_links', 'work_id', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.cost_centers', 'UPDATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.organization_capability_history', 'INSERT,UPDATE') \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE relnamespace = 'canteiro_auth'::regnamespace \
             AND relkind = 'r' AND has_table_privilege(current_user, oid, 'TRUNCATE')) \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE relnamespace = 'canteiro'::regnamespace \
             AND relkind = 'r' AND has_table_privilege(current_user, oid, 'TRUNCATE')) \
         AND NOT has_table_privilege(current_user, 'canteiro.organizations', 'TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.organization_units', 'TRUNCATE') \
         AND NOT has_table_privilege(current_user, 'canteiro_meta.environment', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro_meta.environment', 'INSERT,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro_meta.environment', 'INSERT,UPDATE') \
         AND NOT has_table_privilege(current_user, 'public._sqlx_migrations', 'INSERT,UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'public._sqlx_migrations', 'INSERT,UPDATE') \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE relnamespace = 'canteiro'::regnamespace \
             AND relkind = 'r' AND (NOT relrowsecurity OR NOT relforcerowsecurity)) \
         AND (SELECT relrowsecurity AND relforcerowsecurity FROM pg_class \
             WHERE oid='canteiro_auth.organization_selections'::regclass)")
        .fetch_one(&mut *connection).await?;
    let actual: String =
        sqlx::query_scalar("SELECT name FROM canteiro_meta.environment WHERE singleton")
            .fetch_one(&mut *connection)
            .await?;
    if !safe || actual != environment.as_str() {
        return Err(sqlx::Error::Protocol(
            "Configuração de execução incompatível".into(),
        ));
    }
    let applied: Vec<(i64, Vec<u8>, bool)> = sqlx::query_as(
        "SELECT version, checksum, success FROM public._sqlx_migrations ORDER BY version",
    )
    .fetch_all(&mut *connection)
    .await?;
    if applied.len() != MIGRATOR.iter().count()
        || applied.iter().zip(MIGRATOR.iter()).any(|(row, expected)| {
            row.0 != expected.version || row.1.as_slice() != expected.checksum.as_ref() || !row.2
        })
    {
        return Err(sqlx::Error::Protocol(
            "Versão de banco incompatível com esta aplicação".into(),
        ));
    }
    Ok(())
}
