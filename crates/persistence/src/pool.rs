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
         AND NOT has_table_privilege(current_user, 'canteiro.access_request_versions', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.access_request_versions', 'UPDATE') \
         AND NOT has_table_privilege(current_user, 'canteiro.access_approvals', 'UPDATE,DELETE,TRUNCATE') \
         AND NOT has_any_column_privilege(current_user, 'canteiro.access_approvals', 'UPDATE') \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE oid IN ('canteiro.contract_history'::regclass, \
                       'canteiro.operation_receipts'::regclass, 'canteiro.authority_history'::regclass, 'canteiro.contract_notifications'::regclass) \
                       AND (has_table_privilege(current_user,oid,'UPDATE,DELETE,TRUNCATE') \
                            OR has_any_column_privilege(current_user,oid,'UPDATE'))) \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE oid IN ('canteiro.contract_history'::regclass, \
                       'canteiro.contract_notifications'::regclass, 'canteiro.contract_budget_bindings'::regclass, \
                       'canteiro.quote_attachment_privacy'::regclass) \
                       AND has_any_column_privilege(current_user,oid,'INSERT')) \
         AND NOT has_table_privilege(current_user,'canteiro_meta.contract_notification_outbox','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.contract_notification_outbox','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.enqueue_contract_notification(uuid,uuid)','EXECUTE') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.user_notice_queue','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.user_notice_queue','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.enqueue_user_notice()','EXECUTE') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.invitation_mail_history','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.invitation_mail_history','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.record_invitation_mail_history()','EXECUTE') \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE oid IN ('canteiro.document_versions'::regclass, 'canteiro.document_signatures'::regclass, 'canteiro.document_history'::regclass, \
                       'canteiro.party_history'::regclass, 'canteiro.party_bank_versions'::regclass, 'canteiro.registry_operations'::regclass, 'canteiro.portfolio_history'::regclass, \
                       'canteiro.project_versions'::regclass, 'canteiro.project_party_links'::regclass, 'canteiro.project_work_links'::regclass, 'canteiro.obligation_versions'::regclass, 'canteiro.obligation_replacements'::regclass, 'canteiro.user_notice_delivery_history'::regclass, \
                       'canteiro.commercial_versions'::regclass, 'canteiro.contract_budget_bindings'::regclass, 'canteiro.budget_versions'::regclass, 'canteiro.quote_attachment_privacy'::regclass) \
                       AND (has_table_privilege(current_user,oid,'UPDATE,DELETE,TRUNCATE') OR has_any_column_privilege(current_user,oid,'UPDATE'))) \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE oid IN ('canteiro.contract_global_plans'::regclass, 'canteiro.contract_execution_schedules'::regclass, \
                       'canteiro.contract_execution_schedule_approvals'::regclass, 'canteiro.contract_planning_operations'::regclass, \
                       'canteiro.contract_start_orders'::regclass, 'canteiro.contract_start_order_works'::regclass, \
                       'canteiro.work_diary_versions'::regclass, 'canteiro.work_diary_photo_links'::regclass, \
                       'canteiro.work_quality_versions'::regclass, 'canteiro.work_quality_operations'::regclass, \
                       'canteiro.work_quality_dispatches'::regclass, 'canteiro.work_quality_answers'::regclass, \
                       'canteiro.work_quality_delivery_attempts'::regclass) \
                       AND (has_table_privilege(current_user,oid,'UPDATE,DELETE,TRUNCATE') OR has_any_column_privilege(current_user,oid,'UPDATE'))) \
         AND NOT has_table_privilege(current_user,'canteiro_meta.work_quality_mail_queue','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.work_quality_mail_queue','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.enqueue_work_quality_mail()','EXECUTE') \
         AND NOT EXISTS (SELECT 1 FROM pg_class WHERE oid IN ('canteiro.execution_pause_events'::regclass,'canteiro.execution_pause_facts'::regclass, \
                       'canteiro.measurement_versions'::regclass,'canteiro.measurement_diary_refs'::regclass, \
                       'canteiro.measurement_operations'::regclass,'canteiro.measurement_dependents'::regclass, \
                       'canteiro.measurement_commission_versions'::regclass,'canteiro.measurement_review_events'::regclass, \
                       'canteiro.measurement_technical_positions'::regclass, \
                       'canteiro.measurement_adjustment_events'::regclass,'canteiro.measurement_finalizations'::regclass, \
                       'canteiro.measurement_final_decisions'::regclass,'canteiro.measurement_final_releases'::regclass, \
                       'canteiro.measurement_final_operations'::regclass,'canteiro.pre_amendment_versions'::regclass, \
                       'canteiro.pre_amendment_policies'::regclass,'canteiro.measurement_book_jobs'::regclass, \
                       'canteiro.measurement_book_operations'::regclass,'canteiro.measurement_book_events'::regclass, \
                       'canteiro.measurement_book_artifacts'::regclass, \
                       'canteiro.contract_amendments'::regclass,'canteiro.contract_amendment_deadlines'::regclass, \
                       'canteiro.authorized_requests'::regclass,'canteiro.authorized_decisions'::regclass, \
                       'canteiro.financial_origins'::regclass,'canteiro.financial_credits'::regclass, \
                       'canteiro.financial_titles'::regclass,'canteiro.financial_title_events'::regclass, \
                       'canteiro.financial_title_allocations'::regclass,'canteiro.financial_title_deductions'::regclass, \
                       'canteiro.financial_documents'::regclass,'canteiro.financial_document_titles'::regclass, \
                       'canteiro.financial_document_annulments'::regclass,'canteiro.financial_accounts'::regclass, \
                       'canteiro.financial_statement_entries'::regclass,'canteiro.financial_settlements'::regclass, \
                       'canteiro.financial_reconciliations'::regclass,'canteiro.work_cost_estimates'::regclass, \
                       'canteiro.financial_operations'::regclass,'canteiro.work_technical_closures'::regclass, \
                       'canteiro.work_receptions'::regclass,'canteiro.work_delivery_events'::regclass, \
                       'canteiro.contract_closures'::regclass, \
                       'canteiro.maintenance_lot_versions'::regclass, \
                       'canteiro.maintenance_catalog_loads'::regclass, \
                       'canteiro.maintenance_catalog_items'::regclass, \
                       'canteiro.maintenance_links'::regclass, \
                       'canteiro.maintenance_link_ends'::regclass, \
                       'canteiro.maintenance_request_versions'::regclass, \
                       'canteiro.maintenance_order_versions'::regclass, \
                       'canteiro.maintenance_order_items'::regclass, \
                       'canteiro.maintenance_consumptions'::regclass, \
                       'canteiro.maintenance_reports'::regclass, \
                       'canteiro.maintenance_report_items'::regclass, \
                       'canteiro.maintenance_report_decisions'::regclass, \
                       'canteiro.maintenance_measurement_versions'::regclass, \
                       'canteiro.maintenance_measurement_reports'::regclass, \
                       'canteiro.project_records'::regclass,'canteiro.project_revision_links'::regclass, \
                       'canteiro.project_schedule_versions'::regclass,'canteiro.project_schedule_baselines'::regclass, \
                       'canteiro.portal_shares'::regclass,'canteiro.portal_events'::regclass, \
                       'canteiro.saved_items'::regclass,'canteiro.saved_item_removals'::regclass, \
                       'canteiro.report_requests'::regclass,'canteiro.report_results'::regclass, \
                       'canteiro.implantation_batches'::regclass,'canteiro.implantation_lines'::regclass, \
                       'canteiro.implantation_results'::regclass,'canteiro.implantation_approvals'::regclass, \
                       'canteiro.implantation_events'::regclass, \
                       'canteiro.integration_connections'::regclass,'canteiro.integration_events'::regclass, \
                       'canteiro.integration_secrets'::regclass,'canteiro.integration_calls'::regclass, \
                       'canteiro.external_operations'::regclass,'canteiro.external_attempts'::regclass, \
                       'canteiro.signature_requests'::regclass,'canteiro.webhook_receipts'::regclass, \
                       'canteiro.signature_events'::regclass,'canteiro.organization_exports'::regclass, \
                       'canteiro.organization_export_downloads'::regclass) \
                       AND (has_table_privilege(current_user,oid,'UPDATE,DELETE,TRUNCATE') OR has_any_column_privilege(current_user,oid,'UPDATE'))) \
         AND has_function_privilege(current_user,'canteiro.implantation_plan_versions(uuid,uuid)','EXECUTE') \
         AND has_function_privilege(current_user,'canteiro.implantation_revertible(uuid,uuid)','EXECUTE') \
         AND NOT has_any_column_privilege(current_user,'canteiro.external_attempts','INSERT') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.external_queue','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.external_queue','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.integration_keys','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.record_external_attempt(canteiro_meta.external_queue,text,text,text)','EXECUTE') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.register_integration_key()','EXECUTE') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.signature_watch','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro.measurement_book_events','INSERT') \
         AND NOT has_any_column_privilege(current_user,'canteiro.measurement_book_artifacts','INSERT') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.measurement_book_queue','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.measurement_book_queue','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_function_privilege(current_user,'canteiro_meta.enqueue_measurement_book()','EXECUTE') \
         AND NOT has_any_column_privilege(current_user,'canteiro.report_results','INSERT') \
         AND NOT has_table_privilege(current_user,'canteiro_meta.report_queue','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') \
         AND NOT has_any_column_privilege(current_user,'canteiro_meta.report_queue','SELECT,INSERT,UPDATE,REFERENCES') \
         AND NOT has_any_column_privilege(current_user,'canteiro.measurement_dependents','INSERT') \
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
