use crate::{
    DatabaseEnvironment, DatabaseSettings, PersistenceError, PersistenceErrorKind,
    error::operation_id,
};
use sqlx::{Connection, PgConnection, migrate::Migrator};
use std::time::Duration;

pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Conferência antes de migrar (revisão 028-fix, m-C): dados gravados sob a 0053 que a
/// 0054 não aceita. Devolve as mensagens de impedimento, com a saída; vazia quando a 0054
/// já foi aplicada ou não há impedimento. A leitura ignora o isolamento por empresa só
/// dentro de uma transação desfeita ao fim.
pub async fn migration_blockers(
    migrator: &DatabaseSettings,
) -> Result<Vec<String>, PersistenceError> {
    let operation = operation_id();
    let mut connection = tokio::time::timeout(
        Duration::from_secs(5),
        PgConnection::connect_with(&migrator.options()),
    )
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Timeout, operation))?
    .map_err(|e| PersistenceError::from_sql(&e, operation))?;
    let sql = |e: sqlx::Error| PersistenceError::from_sql(&e, operation);
    let pending: bool = sqlx::query_scalar(
        "SELECT to_regclass('public._sqlx_migrations') IS NOT NULL AND to_regclass('canteiro.field_diary_photos') IS NOT NULL",
    )
    .fetch_one(&mut connection)
    .await
    .map_err(sql)?;
    if !pending {
        return Ok(vec![]);
    }
    let applied: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM public._sqlx_migrations WHERE version = 54 AND success)",
    )
    .fetch_one(&mut connection)
    .await
    .map_err(sql)?;
    if applied {
        return Ok(vec![]);
    }
    let mut tx = connection.begin().await.map_err(sql)?;
    sqlx::raw_sql("SET LOCAL lock_timeout = '5s'; ALTER TABLE canteiro.field_diary_photos NO FORCE ROW LEVEL SECURITY; ALTER TABLE canteiro.field_diary_revisions NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .map_err(sql)?;
    // Revisões com a mesma imagem duas vezes, por situação: a saída depende dela.
    let (open, review, confirmed): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE r.state = 'draft'), count(*) FILTER (WHERE r.state = 'in_review'), count(*) FILTER (WHERE r.state = 'confirmed') FROM (SELECT tenant_id, revision_id FROM canteiro.field_diary_photos GROUP BY tenant_id, revision_id, sha256 HAVING count(*) > 1) x JOIN canteiro.field_diary_revisions r ON r.tenant_id = x.tenant_id AND r.id = x.revision_id",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(sql)?;
    tx.rollback().await.map_err(sql)?;
    let mut out = vec![];
    if open + review + confirmed > 0 {
        let mut text = format!(
            "A migração 0054 não pode ser aplicada: {} revisão(ões) do diário de obra têm a mesma imagem anexada mais de uma vez. Nada foi alterado.",
            open + review + confirmed
        );
        if open > 0 {
            text.push_str(&format!(
                " Em rascunho ({open}): retire a foto repetida pela tela do diário."
            ));
        }
        if review > 0 {
            text.push_str(&format!(" Em conferência ({review}): quem confere devolve a revisão ao rascunho, e quem registra retira a foto repetida."));
        }
        if confirmed > 0 {
            text.push_str(&format!(" Confirmadas ({confirmed}): a revisão confirmada é definitiva e o sistema não a altera; a correção desses dados depende de decisão registrada do responsável pelo produto."));
        }
        text.push_str(" Depois, rode a migração de novo.");
        out.push(text);
    }
    Ok(out)
}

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
        GRANT UPDATE (status, receive_lease, receive_until, receive_attempts, received_size, sha256, media_type, rejection, scanner, scan_attempts, scan_lease, scan_until, scan_available_at, version_id, finished_at, expected_document_version, content_lease, inspection_attempts, inspection_failures, inspection_held_at, inspection_hold_deadline) ON canteiro.document_uploads TO {role}; \
        GRANT UPDATE (current_version_id, current_number, status, withdrawn_reason, version, updated_at) ON canteiro.documents TO {role}; \
        REVOKE UPDATE (title, category) ON canteiro.documents FROM {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.document_scans_ready(integer), canteiro.document_uploads_expire(integer), canteiro.document_inspection_acquire(uuid, uuid), canteiro.document_inspection_renew(uuid), canteiro.document_inspection_release(uuid), canteiro.document_pdf_uploads_by_actor(integer) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.organization_capabilities, canteiro.parties, canteiro.party_contacts, canteiro.party_bank_accounts, canteiro.party_bank_account_revisions, canteiro.professionals, canteiro.professional_designations TO {role}; \
        GRANT UPDATE (reason, granted_by, granted_at, revoked_at, revoked_by, version) ON canteiro.organization_capabilities TO {role}; \
        GRANT UPDATE (name, trade_name, search_key, is_client, is_supplier, email, phone, street, number, complement, district, city, uf, cep, status, status_reason, version, updated_by, updated_at) ON canteiro.parties TO {role}; \
        GRANT UPDATE (active, version) ON canteiro.party_contacts TO {role}; \
        GRANT UPDATE (current_revision, version) ON canteiro.party_bank_accounts TO {role}; \
        GRANT UPDATE (name, search_key, cpf, council, registration, registration_uf, profession, email, phone, status, status_reason, version, updated_by, updated_at) ON canteiro.professionals TO {role}; \
        GRANT UPDATE (status, ends_on, version) ON canteiro.professional_designations TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.actor_has(text) TO {role}; \
        GRANT SELECT ON canteiro.organization_capability_history TO {role}; \
        GRANT USAGE ON SCHEMA canteiro_ref TO {role}; \
        GRANT SELECT ON canteiro_ref.municipalities TO {role}; \
        GRANT SELECT, INSERT ON canteiro.cost_centers, canteiro.enterprises, canteiro.assets, canteiro.works, canteiro.work_links, canteiro.work_external_ids, canteiro.work_segments, canteiro.work_allocations, canteiro.work_allocation_lines TO {role}; \
        GRANT UPDATE (title, code, client_party_id, cost_center_id, description, version, updated_by, updated_at) ON canteiro.enterprises TO {role}; \
        GRANT UPDATE (name, kind, tenure, holder_party_id, municipality_code, cep, street, number, district, latitude, longitude, coordinate_origin, version, updated_by, updated_at) ON canteiro.assets TO {role}; \
        GRANT UPDATE (nature, code, enterprise_id, cost_center_id, description, road, dimension, dimension_unit, municipality_code, cep, street, number, district, latitude, longitude, coordinate_origin, segments_revision, allocation_revision, version, updated_by, updated_at) ON canteiro.works TO {role}; \
        GRANT UPDATE (ended_at, ended_by, end_reason) ON canteiro.work_links, canteiro.work_external_ids TO {role}; \
        GRANT SELECT, INSERT ON canteiro.projects, canteiro.project_scope_revisions, canteiro.project_milestones, canteiro.project_revision_deliverables, canteiro.project_revision_criteria, canteiro.project_deliverables, canteiro.project_deliverable_decisions, canteiro.project_stakeholders, canteiro.project_decisions TO {role}; \
        GRANT DELETE ON canteiro.project_milestones, canteiro.project_revision_deliverables, canteiro.project_revision_criteria TO {role}; \
        GRANT UPDATE (discipline, discipline_label, objective, work_id, enterprise_id, external_reference, responsible_member_id, responsible_professional_id, status, closure_kind, closure_reason, closed_at, closed_by, current_revision, version, updated_by, updated_at) ON canteiro.projects TO {role}; \
        GRANT UPDATE (status, scope_text, exclusions, change_reason, editors, version, updated_by, updated_at, approved_by, approved_at, approval_grant_id, approval_grant_version, discarded_by, discarded_at, discard_reason) ON canteiro.project_scope_revisions TO {role}; \
        GRANT UPDATE (status, delivered_by, delivered_at, version, updated_by, updated_at) ON canteiro.project_deliverables TO {role}; \
        GRANT UPDATE (name, role, role_label, party_id, contact, active, version, updated_by, updated_at) ON canteiro.project_stakeholders TO {role}; \
        GRANT SELECT, INSERT ON canteiro.technical_records, canteiro.technical_record_checks, canteiro.technical_record_relations, canteiro.technical_designations, canteiro.technical_obligations, canteiro.technical_exceptions TO {role}; \
        GRANT UPDATE (document_version_id, status, ended_on, end_reason, invalidated_reason, version, updated_by, updated_at) ON canteiro.technical_records TO {role}; \
        GRANT UPDATE (ends_on, end_reason, version, updated_by, updated_at) ON canteiro.technical_designations TO {role}; \
        GRANT UPDATE (active, retire_reason, version, updated_by, updated_at) ON canteiro.technical_obligations TO {role}; \
        GRANT UPDATE (status, decided_by, decided_at, decision_grant_id, decision_grant_version, decision_note, revoked_by, revoked_at, revoke_reason, version, updated_by, updated_at) ON canteiro.technical_exceptions TO {role}; \
        GRANT SELECT, INSERT ON canteiro.inbox_items, canteiro.inbox_events, canteiro.notification_preferences TO {role}; \
        GRANT UPDATE (status, closed_reason, closed_at, forwarded_to, forwarded_by, forward_note, muted, occurrences, last_event_at, due_on, version) ON canteiro.inbox_items TO {role}; \
        GRANT UPDATE (quiet, version, updated_at) ON canteiro.notification_preferences TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.inbox_sweep_tenants(integer), canteiro.inbox_sweep_tenants_after(uuid, integer) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.cost_catalogs, canteiro.catalog_editions, canteiro.catalog_imports, canteiro.catalog_unit_conversions, canteiro.catalog_import_rows TO {role}; \
        GRANT UPDATE (name, source_name, license_kind, license_holder, license_reference, license_url, license_accessed_on, license_valid_until, staleness_months, version, updated_by) ON canteiro.cost_catalogs TO {role}; \
        REVOKE UPDATE (updated_at) ON canteiro.cost_catalogs FROM {role}; \
        GRANT SELECT, INSERT ON canteiro.cost_catalog_changes TO {role}; \
        GRANT UPDATE (status, published_at, published_by, published_import_id, item_count, content_hash, withdrawn_at, withdrawn_by, withdrawn_reason, version, updated_by, updated_at) ON canteiro.catalog_editions TO {role}; \
        GRANT UPDATE (status, row_count, error_count, content_hash, failure, discarded_at, discarded_by, discarded_reason, version) ON canteiro.catalog_imports TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.actor_is_admin(), canteiro.catalog_reader(), canteiro.catalog_unit_allowed(text, text), canteiro.catalog_today(), canteiro.catalog_problems_fit(text[]), canteiro.catalog_preparer() TO {role}; \
        GRANT SELECT, INSERT ON canteiro.pricing_parameter_sets, canteiro.pricing_parameter_revisions, canteiro.compositions, canteiro.composition_revisions, canteiro.composition_components, canteiro.composition_calculations TO {role}; \
        GRANT DELETE ON canteiro.composition_components TO {role}; \
        GRANT UPDATE (current_revision, version) ON canteiro.pricing_parameter_sets TO {role}; \
        GRANT UPDATE (status, base_month, reference_label, reference_salary, hours_per_month, charges_percent, charges_mode, bdi_percent, bdi_mode, discount_percent, equipment_interest_percent, editors, version, published_by, published_at, updated_at) ON canteiro.pricing_parameter_revisions TO {role}; \
        GRANT UPDATE (status, archived_reason, archived_by, archived_at, current_revision, version) ON canteiro.compositions TO {role}; \
        REVOKE UPDATE (description) ON canteiro.compositions FROM {role}; \
        GRANT UPDATE (status, edition_id, cost_mode, informed_cost, informed_basis, informed_origin, productivity, editors, version, published_by, published_at, updated_at) ON canteiro.composition_revisions TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.pricing_actor(), canteiro.composition_graph_guard(uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.budget_service_groups, canteiro.budgets, canteiro.budget_managers, canteiro.budget_variations, canteiro.budget_revisions, canteiro.budget_nodes, canteiro.budget_items, canteiro.budget_operations, canteiro.budget_schedules, canteiro.budget_schedule_periods, canteiro.budget_schedule_cells, canteiro.budget_selections TO {role}; \
        GRANT UPDATE (title, nature, technical_professional_id, version, updated_by, updated_at) ON canteiro.budgets TO {role}; \
        GRANT UPDATE (inactivated_by, inactivated_at, reason) ON canteiro.budget_managers TO {role}; \
        GRANT UPDATE (version, updated_by, updated_at) ON canteiro.budget_revisions TO {role}; \
        GRANT UPDATE (parent_id, position, title, removed_at, removed_by) ON canteiro.budget_nodes TO {role}; \
        GRANT UPDATE (node_id, position, description, quantity, unit_price, line_total, removed_at, removed_by) ON canteiro.budget_items TO {role}; \
        GRANT UPDATE (undone_by) ON canteiro.budget_operations TO {role}; \
        GRANT UPDATE (start_date, duration_days, calendar_policy, civil_reason, updated_by, updated_at) ON canteiro.budget_schedules TO {role}; \
        GRANT UPDATE (percent) ON canteiro.budget_schedule_cells TO {role}; \
        GRANT UPDATE (budget_id, revision_id, updated_at) ON canteiro.budget_selections TO {role}; \
        GRANT DELETE ON canteiro.budget_schedule_periods, canteiro.budget_schedule_cells TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.budget_actor(), canteiro.budget_grant(uuid, text), canteiro.budget_editor(uuid), canteiro.budget_sheet_writable(uuid), canteiro.budget_revision_visible(uuid, uuid), canteiro.budget_visible(uuid, uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.budget_sheet_imports, canteiro.budget_sheet_import_rows TO {role}; \
        GRANT UPDATE (status, content, sheet_name, header_line, titles, mapping, convention, row_count, failure_code, failure_message, lease, lease_until, attempts, processed_at, applied_operation_id, applied_version, applied_summary, decided_by, decided_at, sheet_notes) ON canteiro.budget_sheet_imports TO {role}; \
        GRANT UPDATE (excluded) ON canteiro.budget_sheet_import_rows TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.budget_sheet_imports_waiting(integer), canteiro.budget_sheet_imports_expire(integer), canteiro.budget_sheet_lease() TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.composition_cost(uuid, uuid, integer, numeric, integer), canteiro.pricing_round_ratio(numeric, numeric, integer) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.budget_price_updates, canteiro.budget_price_update_lines TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.budget_revision_creating(uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.budget_review_acts TO {role}; \
        GRANT SELECT ON canteiro.budget_revision_editors TO {role}; \
        GRANT UPDATE (state) ON canteiro.budget_revisions TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.budget_review_scope_lock(uuid, uuid), canteiro.budget_node_group(uuid, uuid), canteiro.budget_review_impeded(uuid, uuid, uuid, bigint), canteiro.budget_revision_complete(uuid, uuid, uuid) TO {role}; \
        GRANT SELECT ON canteiro.budget_scope_editors TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.budget_revision_authors(uuid, uuid, uuid), canteiro.budget_independent_count(uuid[], uuid[]) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.quotation_requests, canteiro.quotation_items, canteiro.quotation_item_prices, canteiro.quotation_invitations, canteiro.quotation_proposals, canteiro.quotation_proposal_lines, canteiro.quotation_proposal_documents, canteiro.quotation_equalizations, canteiro.quotation_decisions TO {role}; \
        GRANT UPDATE (title, criteria, requested_days, hide_internal_prices, state, deadline_at, opened_at, closed_at, comparison_hash, comparison_by, comparison_at, cancel_reason, version, updated_by, updated_at) ON canteiro.quotation_requests TO {role}; \
        GRANT UPDATE (state, state_reason, version, updated_by, updated_at) ON canteiro.quotation_invitations TO {role}; \
        GRANT UPDATE (state, state_by, state_at) ON canteiro.quotation_proposals TO {role}; \
        GRANT UPDATE (superseded_by, superseded_at) ON canteiro.quotation_equalizations TO {role}; \
        GRANT UPDATE (state, decided_by, decided_at, decision_reason, decision_grant_id, decision_grant_version, version) ON canteiro.quotation_decisions TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.quotation_reader(uuid), canteiro.quotation_today(), canteiro.quotation_scope_hash(uuid, uuid), canteiro.quotation_scope_signature(uuid, uuid, uuid), canteiro.quotation_actor(), canteiro.quotation_responder(uuid), canteiro.quotation_own_invitation(uuid), canteiro.quotation_manager(uuid, uuid), canteiro.quotation_stale(uuid, uuid), canteiro.quotation_authority(uuid, uuid, bigint, uuid, uuid, numeric), canteiro.quotation_refuse(text), canteiro.quotation_equalized_total(uuid, uuid), canteiro.quotation_responder_on(uuid, uuid, uuid) TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.quotation_unsealed(uuid, uuid), canteiro.quotation_supplier_ok(uuid), canteiro.quotation_receipts(uuid), canteiro.quotation_next_number(uuid, uuid), canteiro.quotation_supplier_current(uuid, uuid), canteiro.quotation_unanswered(uuid, uuid), canteiro.quotation_involved(uuid, uuid, uuid), canteiro.quotation_document_unsealed(uuid, uuid), canteiro.quotation_responder_live(uuid, uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.contracts, canteiro.contract_managers, canteiro.contract_works, canteiro.contract_status_events TO {role}; \
        REVOKE ALL ON canteiro.contract_sequences FROM {role}; \
        GRANT UPDATE (state, perspective, kind, regime, object, external_reference, counterparty_id, proposal_date, signature_date, valid_from, valid_to, execution_start, term_quantity, term_unit, execution_end, term_days, declared_value, readjust_kind, readjust_index, readjust_base_date, readjust_months, calendar_policy, retention_percent, retention_basis, maintenance_limit, deliverables, fee_percent, fee_base_contract_id, document_id, document_version_id, document_sha256, execution_status, submitted_by, return_reason, discard_reason, formalized_by, formalization_grant_id, formalization_grant_version, version, updated_by) ON canteiro.contracts TO {role}; \
        GRANT UPDATE (inactivated_by, inactivated_at, reason) ON canteiro.contract_managers TO {role}; \
        GRANT DELETE ON canteiro.contract_works TO {role}; \
        GRANT SELECT ON canteiro.contract_editors TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_today(), canteiro.contract_actor(), canteiro.contract_operable(uuid, uuid), canteiro.contract_choice_party(uuid, uuid), canteiro.contract_choice_people(uuid, uuid), canteiro.contract_document_signed(uuid, uuid, uuid, uuid, bytea), canteiro.contract_base_options(uuid, uuid), canteiro.contract_checks(uuid, uuid), canteiro.contract_signers(uuid, uuid), canteiro.contract_sequence_full(uuid), canteiro.contract_base_locked(uuid, uuid, uuid), canteiro.owner_reads_budget() TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.contract_refuse(text), canteiro.contract_manager(uuid), canteiro.contract_base_amount(uuid, text, uuid, uuid, uuid), canteiro.contract_document_fits(uuid, uuid, uuid, uuid, bytea), canteiro.contract_fee_cycle(uuid, uuid, uuid), canteiro.contract_party_fits(uuid, uuid, text), canteiro.contract_ready(uuid, uuid), canteiro.contract_bases_current(uuid, uuid), canteiro.contract_current_status(uuid, uuid), canteiro.contract_cover(canteiro.contracts), canteiro.contract_head(uuid, uuid), canteiro.contract_choices_fit(uuid, uuid, text, uuid) FROM {role}; \
        GRANT SELECT, INSERT ON canteiro.contract_services, canteiro.contract_incidence_bases, canteiro.contract_service_allocations, canteiro.contract_work_dimensions TO {role}; \
        GRANT UPDATE (group_code, group_title, code, description, unit, unit_price, line_total, rate, base_amount, list_version, origin_note, origin_noted_by, version, updated_by) ON canteiro.contract_services TO {role}; \
        GRANT UPDATE (quantity, created_by) ON canteiro.contract_work_dimensions TO {role}; \
        GRANT DELETE ON canteiro.contract_services, canteiro.contract_work_dimensions TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_service_checks(uuid, uuid) TO {role}; \
        GRANT SELECT ON canteiro.contract_stages, canteiro.contract_stage_items TO {role}; \
        GRANT UPDATE (criterion, criterion_by, version, updated_by) ON canteiro.contract_stages TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_stage_checks(uuid, uuid) TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_choice_complete(uuid, uuid), canteiro.quotation_responder_admin_block(uuid, uuid), canteiro.quotation_successors(uuid, uuid, uuid) TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_choice_origin_intact(uuid, uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.contract_schedules TO {role}; \
        GRANT UPDATE (state, end_date, effective_from, reason, memory, base_total, editors, version, updated_by, approved_by, approval_grant_id, approval_grant_version, discarded_by, discard_reason) ON canteiro.contract_schedules TO {role}; \
        GRANT SELECT ON canteiro.contract_schedule_periods, canteiro.contract_schedule_groups, canteiro.contract_schedule_cells TO {role}; \
        GRANT UPDATE (percent, amount) ON canteiro.contract_schedule_cells TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_schedule_checks(uuid, uuid) TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.contract_schedule_ready(uuid, uuid) FROM {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.quotation_request_origin_intact(uuid, uuid), canteiro.budget_revision_quoted(uuid, uuid, uuid) TO {role}; \
        GRANT SELECT, INSERT ON canteiro.contract_start_orders TO {role}; \
        GRANT UPDATE (state, version, updated_by, authorized_by, authorization_grant_id, authorization_grant_version, discarded_by, discard_reason) ON canteiro.contract_start_orders TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_start_checks(uuid, uuid), canteiro.contract_term_end(date, integer, text) TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.contract_start_scopes(uuid, uuid), canteiro.contract_start_technical_ok(uuid, uuid, date), canteiro.contract_start_now(uuid, uuid, date), canteiro.contract_document_used(uuid, uuid, uuid) FROM {role}; \
        GRANT SELECT, INSERT ON canteiro.field_diaries, canteiro.field_diary_revisions, canteiro.field_diary_teams, canteiro.field_diary_services, canteiro.field_diary_impediments, canteiro.field_diary_responsibles, canteiro.field_diary_photos TO {role}; \
        GRANT UPDATE (last_number, version, updated_by) ON canteiro.field_diaries TO {role}; \
        GRANT UPDATE (state, weather_morning, weather_afternoon, site_condition, notes, return_reason, version, updated_by, submitted_by, confirmed_by) ON canteiro.field_diary_revisions TO {role}; \
        GRANT DELETE ON canteiro.field_diary_teams, canteiro.field_diary_services, canteiro.field_diary_impediments, canteiro.field_diary_responsibles, canteiro.field_diary_photos TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.field_diary_start(uuid, uuid), canteiro.field_diary_services(uuid, uuid), canteiro.field_diary_can(uuid, uuid, text), canteiro.field_diary_reader(uuid, uuid) TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.field_diary_contracts(uuid, uuid), canteiro.field_diary_first_start(uuid, uuid), canteiro.field_diary_linked(uuid, uuid, uuid), canteiro.field_diary_revision_work(uuid, uuid), canteiro.field_diary_ready(uuid, uuid) FROM {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.contract_last_status_on(uuid, uuid) FROM {role}; \
        GRANT SELECT, INSERT ON canteiro.contract_pauses, canteiro.contract_resume_orders, canteiro.contract_term_adjustments TO {role}; \
        GRANT SELECT, INSERT ON canteiro.contract_pause_photos, canteiro.contract_pause_occurrences TO {role}; \
        GRANT UPDATE (state, version, updated_by, authorized_by, authorization_grant_id, authorization_grant_version, discarded_by, discard_reason) ON canteiro.contract_pauses, canteiro.contract_resume_orders TO {role}; \
        GRANT UPDATE (state, version, updated_by, approved_by, approval_grant_id, approval_grant_version, applied_by, discarded_by, discard_reason) ON canteiro.contract_term_adjustments TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.field_diary_paused(uuid, uuid, date) TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.contract_front_executions(uuid, uuid), canteiro.quality_warning_delivery_locked(uuid, uuid) TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.contract_front_reach(uuid, uuid, text, uuid, integer, boolean), canteiro.contract_pause_beyond_front(text, date, date), canteiro.guard_contract_pause_issue(), canteiro.guard_quality_warning_revision_summary() FROM {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.contract_formal_end(uuid, uuid, text), canteiro.contract_pending_days(uuid, uuid, text, uuid), canteiro.contract_document_taken(uuid, uuid, uuid), canteiro.contract_front_last_execution(uuid, uuid, text), canteiro.contract_service_paused(uuid, uuid, date), canteiro.contract_pause_now(uuid, uuid, date, boolean), canteiro.contract_pause_decider(uuid, uuid, uuid, bigint, text, uuid[], numeric), canteiro.contract_pause_beyond(date, date), canteiro.contract_active_manager(uuid, uuid, uuid) FROM {role}; \
        GRANT SELECT, INSERT ON canteiro.measurements, canteiro.measurement_evidence TO {role}; \
        GRANT UPDATE (contract_id, work_id, state, kind, stage, period_start, period_end, schedule_status, delay_reason, pace, physical_percent, justification, version, updated_by, consolidated_by, reopened_by, reopen_reason, discarded_by, discard_reason) ON canteiro.measurements TO {role}; \
        GRANT DELETE ON canteiro.measurement_evidence TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.measurement_evidence_options(uuid, uuid, uuid, date, date) TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.measurement_period_refusal(uuid, uuid, uuid, text, text, date, date), canteiro.measurement_last_live(uuid, uuid, uuid, integer), canteiro.guard_measurement(), canteiro.guard_measurement_evidence() FROM {role}; \
        GRANT SELECT, INSERT ON canteiro.quality_nonconformities, canteiro.quality_nc_evidence, canteiro.quality_warnings, canteiro.quality_warning_revisions, canteiro.quality_warning_attachments, canteiro.quality_warning_sends, canteiro.quality_warning_responses TO {role}; \
        GRANT SELECT ON canteiro.quality_nc_steps TO {role}; \
        REVOKE INSERT, UPDATE, DELETE ON canteiro.quality_nc_steps FROM {role}; \
        GRANT UPDATE (state, due_date, cycle, correction, corrected_by, return_reason, closing_note, closed_by, version, updated_by, responsible_id, reassign_reason) ON canteiro.quality_nonconformities TO {role}; \
        GRANT SELECT ON canteiro.quality_warning_send_events TO {role}; \
        REVOKE INSERT, UPDATE, DELETE ON canteiro.quality_warning_send_events FROM {role}; \
        GRANT UPDATE (last_number, version, updated_by) ON canteiro.quality_warnings TO {role}; \
        GRANT UPDATE (state, subject, facts, service_id, project_id, diary_id, nc_id, recipient_id, issued_by, version, updated_by) ON canteiro.quality_warning_revisions TO {role}; \
        GRANT DELETE ON canteiro.quality_warning_attachments TO {role}; \
        GRANT EXECUTE ON FUNCTION canteiro.quality_nc_reader(uuid, uuid), canteiro.quality_revision_reader(uuid, uuid), canteiro.quality_send_reader(uuid, uuid, uuid), canteiro.quality_warning_reader(uuid, uuid), canteiro.quality_recipients(uuid, uuid), canteiro.quality_contracts(uuid, uuid), canteiro.quality_recipient_self(uuid, uuid), canteiro.quality_warning_delivery(uuid, uuid), canteiro.quality_nc_open_to(uuid, uuid, uuid, uuid), canteiro.quality_send_event_reader(uuid, uuid) TO {role}; \
        REVOKE EXECUTE ON FUNCTION canteiro.quality_person_has(uuid, uuid, uuid, text, text), canteiro.quality_manager(uuid, uuid), canteiro.quality_recipient_ok(uuid, uuid, uuid), canteiro.quality_document_ok(uuid, uuid[], uuid, uuid, bytea), canteiro.quality_correction_authors(uuid, uuid, integer), canteiro.quality_nc_refs_ok(uuid, uuid, uuid, uuid, uuid, uuid), canteiro.quality_warning_contract(uuid, uuid), canteiro.quality_warning_digest(uuid, uuid), canteiro.quality_supplier_only(uuid, uuid), canteiro.quality_correction_count(uuid, uuid, integer), canteiro.quality_field(text), canteiro.record_quality_send_event(), canteiro.guard_quality_outbox() FROM {role}; \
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

/// Resultado da carga da tabela de municípios.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MunicipalityLoad {
    pub inserted: u64,
    pub updated: u64,
    pub unchanged: u64,
}

/// Linha `código;nome;UF` (ponto e vírgula ou vírgula). Cabeçalho é ignorado.
pub fn parse_municipalities(text: &str) -> Result<Vec<(String, String, String)>, String> {
    let mut rows = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        let separator = if line.contains(';') { ';' } else { ',' };
        let fields: Vec<&str> = line.split(separator).map(str::trim).collect();
        if index == 0
            && fields
                .first()
                .is_some_and(|f| !f.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let [code, name, uf] = fields.as_slice() else {
            return Err(format!("Linha {}: use código;nome;UF.", index + 1));
        };
        let code = canteiro_domain::portfolio::municipality_code(code)
            .map_err(|_| format!("Linha {}: código de município inválido.", index + 1))?;
        let uf = uf.to_uppercase();
        if canteiro_domain::portfolio::uf_of(&code) != Some(uf.as_str()) {
            return Err(format!(
                "Linha {}: a UF não corresponde ao código.",
                index + 1
            ));
        }
        let name = name.trim_matches('"').trim();
        if !(2..=120).contains(&name.chars().count()) || name.chars().any(char::is_control) {
            return Err(format!("Linha {}: nome do município inválido.", index + 1));
        }
        if !seen.insert(code.clone()) {
            return Err(format!("Linha {}: código repetido no arquivo.", index + 1));
        }
        rows.push((code, name.to_owned(), uf));
    }
    if rows.is_empty() || rows.len() > 10_000 {
        return Err("O arquivo deve ter de 1 a 10.000 municípios.".into());
    }
    Ok(rows)
}

/// Carga ou atualização da tabela de municípios pelo usuário de migração, numa única
/// transação. Nenhum município é excluído: obras gravadas continuam apontando para o código.
pub async fn load_municipalities(
    migrator: &DatabaseSettings,
    rows: &[(String, String, String)],
    source: &str,
) -> Result<MunicipalityLoad, PersistenceError> {
    let operation = operation_id();
    if !(3..=200).contains(&source.trim().chars().count()) {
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
    let sql = |e: sqlx::Error| PersistenceError::from_sql(&e, operation);
    let mut tx = connection.begin().await.map_err(sql)?;
    sqlx::raw_sql("SET LOCAL search_path = pg_catalog; SET LOCAL lock_timeout = '5s'; SET LOCAL statement_timeout = '120s'")
        .execute(&mut *tx)
        .await
        .map_err(sql)?;
    let mut load = MunicipalityLoad::default();
    for (code, name, uf) in rows {
        let outcome: Option<bool> = sqlx::query_scalar(
            "INSERT INTO canteiro_ref.municipalities(code,name,uf,source) VALUES($1,$2,$3,$4) \
             ON CONFLICT (code) DO UPDATE SET name=EXCLUDED.name, uf=EXCLUDED.uf, source=EXCLUDED.source \
             WHERE (municipalities.name, municipalities.uf) IS DISTINCT FROM (EXCLUDED.name, EXCLUDED.uf) \
             RETURNING (xmax = 0)",
        )
        .bind(code)
        .bind(name)
        .bind(uf)
        .bind(source.trim())
        .fetch_optional(&mut *tx)
        .await
        .map_err(sql)?;
        match outcome {
            Some(true) => load.inserted += 1,
            Some(false) => load.updated += 1,
            None => load.unchanged += 1,
        }
    }
    tx.commit().await.map_err(sql)?;
    Ok(load)
}
