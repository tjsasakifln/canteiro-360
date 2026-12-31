//! Histórico da empresa (REL02), edição protegida do cadastro e comunicações.
//! Toda leitura e mutação revalida sessão, empresa ativa, vínculo, papel e versão.
use super::*;
use crate::auth::protection::{edit_allocated, edit_lost};
use canteiro_contracts::history::*;
use canteiro_domain::access::AccessAction;
use canteiro_domain::concurrency::{EDIT_LEASE_SECONDS, FieldValue};
use canteiro_persistence::history::{AuditFilter, StoredAuditEvent, StoredOutbox};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Eventos por página do relatório.
pub const HISTORY_PAGE: i64 = 50;
/// Limite de linhas por arquivo exportado.
pub const HISTORY_EXPORT_LIMIT: i64 = 10_000;
const ORGANIZATION: &str = "organization";

/// Falha de comando com a versão atual quando a recusa decorre de versão antiga.
#[derive(Debug)]
pub struct HistoryError {
    pub error: AuthError,
    pub current: Option<Box<RecordSnapshot>>,
}
impl From<AuthError> for HistoryError {
    fn from(error: AuthError) -> Self {
        Self {
            error,
            current: None,
        }
    }
}
impl From<canteiro_persistence::auth::AuthStoreError> for HistoryError {
    fn from(error: canteiro_persistence::auth::AuthStoreError) -> Self {
        AuthError::from(error).into()
    }
}

fn reason(value: &str) -> Result<String, AuthError> {
    let text = value.trim();
    let count = text.chars().count();
    if !(3..=500).contains(&count) || text.chars().any(char::is_control) {
        return Err(invalid(
            "Informe o motivo da alteração, com 3 a 500 caracteres. Ele fica registrado no histórico.",
        ));
    }
    Ok(text.to_owned())
}

fn lease(value: &str) -> Result<Uuid, AuthError> {
    Uuid::parse_str(value).map_err(|_| edit_lost())
}

/// Confere a empresa ativa da sessão e trava o cadastro da empresa.
async fn locked_context(
    tx: &mut AuthTransaction,
    actor: &Actor,
    context: &HistoryContext,
) -> Result<(StoredOrganization, StoredMember), AuthError> {
    let tenant = id(&context.organization_id)?;
    let selection = tx.org_selection(actor.session).await?;
    if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
        return Err(context_changed());
    }
    authorize(tx, actor, tenant).await
}

fn require_admin(actor: &Actor, own: &StoredMember) -> Result<(), AuthError> {
    require_mfa(actor)?;
    if own.role != "administrator" {
        return Err(denied());
    }
    Ok(())
}

/// Versão salva do cadastro. Autor e horário só vão a quem vê o histórico completo:
/// para os demais membros, o e-mail de quem salvou é dado pessoal sem necessidade.
async fn snapshot(
    tx: &mut AuthTransaction,
    org: &StoredOrganization,
    full: bool,
) -> Result<RecordSnapshot, AuthError> {
    let saved = if full {
        tx.audit_last_profile_change(org.tenant_id).await?
    } else {
        None
    };
    Ok(RecordSnapshot {
        entity_type: ORGANIZATION.into(),
        entity_id: org.tenant_id.to_string(),
        version: org.profile_version,
        fields: vec![FieldValue {
            key: "name".into(),
            label: "Nome da empresa".into(),
            value: org.name.clone(),
        }],
        saved_by: saved.as_ref().map(author),
        saved_at: saved.map(|e| e.recorded_at.to_rfc3339()),
    })
}

fn author(event: &StoredAuditEvent) -> String {
    match (&event.actor_email, event.origin.as_str()) {
        (Some(email), _) => email.clone(),
        (None, "job") => "Processo automático".into(),
        (None, "migration") => "Registro anterior".into(),
        _ => "Pessoa sem acesso atual".into(),
    }
}

/// Rótulo de cada ação gravada na trilha. Ação nova sem entrada aqui faz falhar o teste
/// que percorre as ações do código e a conferência na gravação (revisões 021-fix I-A, 022 I6).
pub(crate) const ACTION_LABELS: &[(&str, &str)] = &[
    ("organization_created", "Empresa criada"),
    ("organization_renamed", "Nome da empresa alterado"),
    ("organization_selected", "Empresa selecionada"),
    (
        "organization_selection_cleared",
        "Seleção de empresa encerrada",
    ),
    ("invitation_created", "Convite criado"),
    ("invitation_revoked", "Convite revogado"),
    ("invitation_accepted", "Convite aceito"),
    ("access_code_rotated", "Código de acesso trocado"),
    ("access_requested", "Acesso solicitado"),
    ("access_decided", "Pedido de acesso decidido"),
    ("member_changed", "Vínculo alterado"),
    ("member_removed", "Vínculo encerrado"),
    ("members_exported", "Lista de membros exportada"),
    (
        "access_scope_created",
        "Obra, contrato ou orçamento cadastrado",
    ),
    ("access_grant_created", "Acesso concedido"),
    ("access_delegated", "Acesso delegado"),
    ("access_revoked", "Acesso revogado"),
    ("access_policy_changed", "Regra de alçada alterada"),
    ("authority_requested", "Pedido de alçada registrado"),
    ("authority_revised", "Pedido de alçada revisado"),
    ("authority_decided", "Decisão de alçada registrada"),
    ("communication_failed", "Comunicação não entregue"),
    (
        "communication_cancelled",
        "Aviso cancelado porque a pendência já não valia",
    ),
    ("communication_retried", "Comunicação reenviada"),
    ("history_exported", "Histórico exportado"),
    ("document_upload_started", "Envio de documento iniciado"),
    ("document_quarantined", "Arquivo mantido em quarentena"),
    (
        "document_inspection_held",
        "Inspeção de arquivo suspensa por falha do servidor",
    ),
    (
        "document_inspection_resumed",
        "Inspeção de arquivo retomada",
    ),
    (
        "document_inspection_expired",
        "Envio encerrado sem inspeção ao fim da suspensão",
    ),
    (
        "document_upload_conflict",
        "Envio em conflito com versão mais nova",
    ),
    (
        "document_upload_rejected",
        "Arquivo recusado na verificação",
    ),
    ("document_upload_abandoned", "Envio de documento descartado"),
    (
        "document_version_accepted",
        "Versão de documento registrada",
    ),
    (
        "document_signature_recorded",
        "Assinatura externa registrada",
    ),
    ("document_withdrawn", "Documento retirado"),
    ("document_downloaded", "Documento baixado"),
    ("document_previewed", "Prévia de imagem aberta"),
    (
        "document_integrity_failed",
        "Arquivo divergente do registro bloqueado",
    ),
    ("party_created", "Cliente ou fornecedor cadastrado"),
    (
        "party_updated",
        "Cadastro de cliente ou fornecedor alterado",
    ),
    ("party_inactivated", "Cadastro inativado"),
    ("party_reactivated", "Cadastro reativado"),
    ("party_contact_added", "Contato acrescentado"),
    ("party_contact_changed", "Situação de contato alterada"),
    ("bank_account_created", "Conta bancária registrada"),
    ("bank_account_revised", "Conta bancária alterada"),
    ("professional_created", "Profissional cadastrado"),
    ("professional_updated", "Profissional alterado"),
    (
        "professional_status_changed",
        "Situação de profissional alterada",
    ),
    ("professional_designated", "Profissional designado"),
    ("professional_designation_ended", "Designação encerrada"),
    (
        "party_capability_granted",
        "Permissão de cadastro concedida",
    ),
    ("party_capability_revoked", "Permissão de cadastro retirada"),
    ("parties_imported", "Cadastros importados"),
    ("parties_exported", "Cadastros exportados"),
    ("party_cpf_checked", "CPF conferido"),
    ("bank_accounts_viewed", "Números de conta consultados"),
    ("cost_center_created", "Centro de custo cadastrado"),
    ("enterprise_created", "Empreendimento cadastrado"),
    ("enterprise_updated", "Empreendimento alterado"),
    ("asset_created", "Ativo cadastrado"),
    ("asset_updated", "Ativo alterado"),
    ("work_created", "Obra cadastrada na carteira"),
    ("work_updated", "Cadastro da obra alterado"),
    ("work_segments_saved", "Trechos da obra gravados"),
    ("work_allocation_saved", "Rateio por município gravado"),
    ("work_linked", "Vínculo da obra gravado"),
    ("work_link_ended", "Vínculo da obra encerrado"),
    ("work_external_id_added", "Identificação externa gravada"),
    ("work_external_id_ended", "Identificação externa encerrada"),
    ("project_created", "Projeto cadastrado"),
    ("project_updated", "Cadastro do projeto alterado"),
    ("project_scope_draft_opened", "Rascunho de escopo aberto"),
    ("project_scope_draft_saved", "Rascunho de escopo gravado"),
    (
        "project_scope_draft_discarded",
        "Rascunho de escopo descartado",
    ),
    ("project_scope_approved", "Revisão de escopo aprovada"),
    ("project_execution_started", "Execução do projeto iniciada"),
    ("project_closed", "Projeto encerrado"),
    (
        "project_deliverable_progress",
        "Andamento de entrega registrado",
    ),
    ("project_deliverable_accepted", "Entrega aceita"),
    ("project_deliverable_returned", "Entrega devolvida"),
    ("project_stakeholder_added", "Parte interessada incluída"),
    ("project_stakeholder_updated", "Parte interessada alterada"),
    ("project_stakeholder_removed", "Parte interessada retirada"),
    ("project_decision_recorded", "Decisão do projeto registrada"),
    ("technical_record_created", "Documento técnico cadastrado"),
    (
        "technical_record_document",
        "Documento vinculado ao registro técnico",
    ),
    ("technical_record_ended", "Registro técnico encerrado"),
    (
        "technical_record_invalidated",
        "Registro técnico invalidado",
    ),
    (
        "technical_record_checked",
        "Consulta ao conselho registrada",
    ),
    ("technical_records_related", "Registros técnicos ligados"),
    ("technical_designation_created", "Atuação técnica designada"),
    ("technical_designation_ended", "Atuação técnica encerrada"),
    ("technical_obligation_defined", "Exigência técnica definida"),
    ("technical_obligation_retired", "Exigência técnica retirada"),
    ("technical_exception_requested", "Exceção técnica pedida"),
    ("technical_exception_approved", "Exceção técnica aprovada"),
    ("technical_exception_rejected", "Exceção técnica recusada"),
    ("technical_exception_revoked", "Exceção técnica revogada"),
    ("inbox_forwarded", "Pendência encaminhada"),
    ("inbox_muted", "Lembretes de pendência silenciados"),
    ("inbox_unmuted", "Lembretes de pendência retomados"),
    ("inbox_dismissed", "Aviso marcado como lido"),
    (
        "inbox_withdrawn",
        "Pendência retirada por mudança de acesso",
    ),
    ("inbox_preference_changed", "Preferência de avisos alterada"),
    (
        "catalog_capability_granted",
        "Permissão de catálogo concedida",
    ),
    (
        "catalog_capability_revoked",
        "Permissão de catálogo retirada",
    ),
    ("catalog_created", "Catálogo de custos cadastrado"),
    ("catalog_updated", "Catálogo de custos alterado"),
    ("catalog_edition_created", "Edição de catálogo criada"),
    ("catalog_import_checked", "Arquivo de catálogo conferido"),
    (
        "catalog_import_discarded",
        "Importação de catálogo descartada",
    ),
    (
        "catalog_conversion_registered",
        "Conversão de unidade registrada",
    ),
    (
        "catalog_edition_published",
        "Edição de catálogo disponibilizada",
    ),
    (
        "catalog_edition_withdrawn",
        "Edição de catálogo retirada de novas escolhas",
    ),
    ("composition_created", "Composição cadastrada"),
    ("composition_draft_saved", "Rascunho de composição salvo"),
    (
        "composition_revision_derived",
        "Nova revisão de composição em rascunho",
    ),
    ("composition_published", "Revisão de composição publicada"),
    ("composition_archived", "Composição arquivada"),
    (
        "pricing_set_created",
        "Conjunto de parâmetros de preço cadastrado",
    ),
    ("pricing_set_saved", "Rascunho de parâmetros de preço salvo"),
    (
        "pricing_set_derived",
        "Nova revisão de parâmetros de preço em rascunho",
    ),
    (
        "pricing_set_published",
        "Revisão de parâmetros de preço publicada",
    ),
    (
        "budget_service_group_created",
        "Grupo de serviço cadastrado",
    ),
    ("budget_created", "Orçamento criado"),
    ("budget_header_updated", "Cabeçalho do orçamento alterado"),
    ("budget_manager_added", "Gestor do orçamento incluído"),
    (
        "budget_manager_inactivated",
        "Gestor do orçamento inativado",
    ),
    ("budget_variation_created", "Variação do orçamento criada"),
    ("budget_edit_opened", "Edição da planilha reservada"),
    (
        "budget_edit_taken_over",
        "Edição da planilha retomada após reserva vencida",
    ),
    ("budget_edit_released", "Edição da planilha concluída"),
    ("budget_sheet_changed", "Planilha do orçamento alterada"),
    ("budget_items_deleted", "Serviços excluídos da planilha"),
    (
        "budget_revision_created",
        "Nova revisão do orçamento criada",
    ),
    (
        "budget_revision_finalized",
        "Conferência da revisão do orçamento finalizada",
    ),
    (
        "budget_revision_returned",
        "Revisão do orçamento devolvida para ajuste",
    ),
    (
        "budget_revision_approval_signed",
        "Aprovação da revisão do orçamento registrada",
    ),
    ("budget_revision_approved", "Revisão do orçamento aprovada"),
    (
        "budget_revision_unapproved",
        "Revisão do orçamento desaprovada",
    ),
    (
        "budget_sheet_prices_updated",
        "Preços da planilha atualizados por fator ou índice",
    ),
    ("budget_undone", "Alteração da planilha desfeita"),
    ("budget_schedule_set", "Cronograma orçamentário definido"),
    (
        "budget_schedule_percents",
        "Percentuais do cronograma alterados",
    ),
    ("budget_schedule_linearized", "Cronograma linearizado"),
    ("budget_schedule_zeroed", "Cronograma zerado"),
    (
        "budget_sheet_import_queued",
        "Planilha enviada para importação",
    ),
    (
        "budget_sheet_import_mapped",
        "Colunas da importação ajustadas",
    ),
    (
        "budget_sheet_import_rows_excluded",
        "Linhas excluídas da importação",
    ),
    (
        "budget_sheet_import_rows_restored",
        "Linhas devolvidas à importação",
    ),
    (
        "budget_sheet_import_discarded",
        "Lote de importação descartado",
    ),
    ("budget_sheet_imported", "Planilha importada"),
    ("budget_sheet_exported", "Planilha exportada"),
    (
        "budget_sheet_import_report_downloaded",
        "Relatório da prévia da importação baixado",
    ),
    (
        "budget_revision_unapproval_signed",
        "Desaprovação da revisão do orçamento pedida ou confirmada",
    ),
    ("quotation_created", "Cotação criada"),
    ("quotation_draft_changed", "Cotação em preparação alterada"),
    ("quotation_invited", "Fornecedor convidado para a cotação"),
    (
        "quotation_invitation_withdrawn",
        "Convite de cotação retirado",
    ),
    ("quotation_opened", "Cotação aberta para propostas"),
    ("quotation_extended", "Prazo da cotação prorrogado"),
    ("quotation_closed", "Recebimento de propostas encerrado"),
    (
        "quotation_proposal_recorded",
        "Proposta recebida registrada por quem conduz",
    ),
    (
        "quotation_proposal_submitted",
        "Proposta enviada pelo fornecedor",
    ),
    (
        "quotation_proposal_withdrawn",
        "Proposta retirada pelo fornecedor",
    ),
    ("quotation_declined", "Fornecedor declinou do convite"),
    ("quotation_equalized", "Item da proposta equalizado"),
    (
        "quotation_comparison_confirmed",
        "Comparação das propostas confirmada",
    ),
    (
        "quotation_selection_proposed",
        "Escolha de fornecedor proposta",
    ),
    (
        "quotation_selection_approved",
        "Escolha de fornecedor aprovada",
    ),
    (
        "quotation_selection_rejected",
        "Escolha de fornecedor recusada",
    ),
    ("quotation_round_opened", "Nova rodada de cotação criada"),
    ("quotation_cancelled", "Cotação cancelada"),
    ("quotation_sheet_issued", "Planilha para proposta baixada"),
    ("contract_created", "Contrato criado como rascunho"),
    ("contract_draft_changed", "Rascunho do contrato alterado"),
    ("contract_work_added", "Obra incluída no contrato"),
    ("contract_work_removed", "Obra retirada do contrato"),
    ("contract_manager_added", "Gestor do contrato indicado"),
    (
        "contract_manager_designated",
        "Gestor do contrato indicado pelo administrador",
    ),
    (
        "contract_manager_inactivated",
        "Gestor do contrato inativado",
    ),
    ("contract_submitted", "Contrato enviado para formalização"),
    ("contract_returned", "Contrato devolvido ao rascunho"),
    ("contract_discarded", "Rascunho do contrato descartado"),
    ("contract_formalized", "Contrato formalizado"),
    (
        "contract_status_recorded",
        "Situação do contrato registrada",
    ),
    (
        "contract_status_corrected",
        "Evento de situação do contrato corrigido",
    ),
    (
        "contract_origin_justified",
        "Origem de itens contratados justificada",
    ),
    ("contract_incidence_saved", "Incidência percentual gravada"),
    (
        "contract_incidence_removed",
        "Incidência percentual retirada",
    ),
    (
        "contract_dimension_saved",
        "Dimensão da obra do contrato gravada",
    ),
    (
        "contract_stage_criterion_saved",
        "Critério de entrega da etapa gravado",
    ),
    // Issue 26: cronograma contratual e versões de planejamento.
    ("contract_schedule_opened", "Versão do cronograma aberta"),
    (
        "contract_schedule_distributed",
        "Distribuição do cronograma gravada",
    ),
    (
        "contract_schedule_approved",
        "Versão do cronograma aprovada",
    ),
    (
        "contract_schedule_discarded",
        "Versão do cronograma descartada",
    ),
    (
        "contract_schedule_exported",
        "Cronograma do contrato exportado",
    ),
    // Issue 27: ordem de início e autorização da execução.
    ("contract_start_order_prepared", "Ordem de início preparada"),
    (
        "contract_start_order_authorized",
        "Início da execução autorizado",
    ),
    (
        "contract_start_order_discarded",
        "Ordem de início descartada",
    ),
    // Issue 30: paralisação, retomada e ajuste de prazo.
    ("contract_pause_prepared", "Ordem de paralisação preparada"),
    ("contract_pause_authorized", "Paralisação autorizada"),
    (
        "contract_pause_discarded",
        "Ordem de paralisação descartada",
    ),
    ("contract_resume_prepared", "Ordem de retomada preparada"),
    ("contract_resume_authorized", "Retomada autorizada"),
    ("contract_resume_discarded", "Ordem de retomada descartada"),
    (
        "contract_term_adjustment_prepared",
        "Registro de ajuste de prazo preparado",
    ),
    (
        "contract_term_adjustment_approved",
        "Registro de ajuste de prazo aprovado",
    ),
    (
        "contract_term_adjustment_applied",
        "Ajuste de prazo aplicado ao prazo formal",
    ),
    (
        "contract_term_adjustment_discarded",
        "Registro de ajuste de prazo descartado",
    ),
    (
        "contract_pause_irregular_recorded",
        "Execução irregular registrada durante a paralisação",
    ),
    // Issue 31: capa e cronologia das medições.
    ("contract_measurement_prepared", "Capa de medição preparada"),
    ("contract_measurement_saved", "Rascunho da medição gravado"),
    (
        "contract_measurement_context_changed",
        "Contrato ou obra do rascunho da medição alterado",
    ),
    (
        "contract_measurement_registered",
        "Competência sem avanço registrada",
    ),
    ("contract_measurement_reopened", "Medição reaberta"),
    (
        "contract_measurement_discarded",
        "Rascunho da medição descartado",
    ),
    // Issue 28: diário de obra, fotos e revisões.
    ("field_diary_created", "Folha do diário de obra aberta"),
    ("field_diary_saved", "Rascunho do diário de obra gravado"),
    (
        "field_diary_submitted",
        "Diário de obra enviado para conferência",
    ),
    (
        "field_diary_returned",
        "Diário de obra devolvido ao rascunho",
    ),
    (
        "field_diary_confirmed",
        "Revisão do diário de obra confirmada",
    ),
    (
        "field_diary_revision_opened",
        "Nova revisão do diário de obra aberta",
    ),
    (
        "field_diary_photo_attached",
        "Foto anexada ao diário de obra",
    ),
    (
        "field_diary_photo_removed",
        "Foto retirada do rascunho do diário",
    ),
    (
        "field_diary_report_exported",
        "Relatório do diário de obra emitido",
    ),
    // Issue 29: qualidade, advertências e ações corretivas.
    ("quality_nc_opened", "Não conformidade aberta"),
    (
        "quality_nc_evidence_added",
        "Evidência anexada à não conformidade",
    ),
    (
        "quality_nc_correction_informed",
        "Correção da não conformidade informada",
    ),
    (
        "quality_nc_returned",
        "Correção da não conformidade devolvida",
    ),
    ("quality_nc_closed", "Não conformidade encerrada com aceite"),
    (
        "quality_nc_reassigned",
        "Responsável pela correção trocado, com motivo",
    ),
    ("quality_warning_created", "Advertência preparada"),
    ("quality_warning_saved", "Rascunho da advertência gravado"),
    (
        "quality_warning_attachment_added",
        "Anexo incluído no rascunho da advertência",
    ),
    (
        "quality_warning_attachment_removed",
        "Anexo retirado do rascunho da advertência",
    ),
    ("quality_warning_issued", "Advertência emitida e enviada"),
    ("quality_warning_resent", "Advertência enviada de novo"),
    (
        "quality_warning_revised",
        "Nova revisão da advertência aberta",
    ),
    (
        "quality_warning_responded",
        "Resposta do fornecedor à advertência",
    ),
];

pub(crate) const FALLBACK_LABEL: &str = "Registro da empresa";

pub(crate) fn action_label(action: &str) -> &'static str {
    ACTION_LABELS
        .iter()
        .find(|(a, _)| *a == action)
        .map_or(FALLBACK_LABEL, |(_, l)| l)
}

fn entity_label(entity: &str) -> &'static str {
    match entity {
        "organization" => "Empresa",
        "organization_record" => "Registro anterior da empresa",
        "member" => "Vínculo",
        "invitation" => "Convite",
        "access_request" => "Pedido de acesso",
        "access_scope" => "Obra, contrato, orçamento ou projeto",
        "access_grant" => "Acesso",
        "access_policy" => "Regra de alçada",
        "authority_request" => "Pedido de alçada",
        "communication" => "Comunicação",
        "history" => "Histórico",
        "document" => "Documento",
        "document_upload" => "Envio de documento",
        "document_signature" => "Assinatura externa",
        "party" => "Cliente ou fornecedor",
        "party_contact" => "Contato",
        "party_bank_account" => "Conta bancária",
        "professional" => "Profissional",
        "professional_designation" => "Designação",
        "organization_capability" => "Permissão de cadastro",
        "cost_center" => "Centro de custo",
        "enterprise" => "Empreendimento",
        "asset" => "Ativo",
        "work" => "Obra",
        "project" => "Projeto",
        "project_scope_revision" => "Revisão de escopo",
        "project_deliverable" => "Entrega",
        "project_stakeholder" => "Parte interessada",
        "technical_record" => "Documento técnico",
        "technical_designation" => "Atuação técnica",
        "technical_obligation" => "Exigência técnica",
        "technical_exception" => "Exceção técnica",
        "inbox_item" => "Pendência",
        "notification_preference" => "Preferência de avisos",
        "catalog_capability" => "Permissão de catálogo",
        "cost_catalog" => "Catálogo de custos",
        "catalog_edition" => "Edição de catálogo",
        "catalog_import" => "Importação de catálogo",
        "catalog_unit_conversion" => "Conversão de unidade",
        "composition" => "Composição",
        "pricing_parameter_set" => "Conjunto de parâmetros de preço",
        "budget" => "Orçamento",
        "budget_revision" => "Revisão do orçamento",
        "budget_service_group" => "Grupo de serviço",
        "budget_sheet_import" => "Lote de importação da planilha",
        "quotation_request" => "Cotação",
        "quotation_invitation" => "Convite de cotação",
        "contract" => "Contrato",
        "field_diary" => "Diário de obra",
        "quality_nc" => "Não conformidade",
        "quality_warning" => "Advertência",
        _ => "Registro",
    }
}

fn field_label(key: &str) -> String {
    match key {
        "name" => "Nome".into(),
        "role" => "Papel".into(),
        "valid_until" => "Validade do vínculo".into(),
        "active" => "Vínculo ativo".into(),
        "status" => "Situação".into(),
        "versao_empresa" => "Versão da empresa".into(),
        "versao_cadastro" => "Versão do cadastro".into(),
        "detalhe" => "Detalhe".into(),
        "origem" => "Origem".into(),
        "kind" => "Tipo".into(),
        "parent" => "Vinculado a".into(),
        "scope" => "Referência".into(),
        "user" => "Pessoa".into(),
        "actions" => "Atos permitidos".into(),
        "max_amount" => "Limite de valor".into(),
        "version" => "Versão".into(),
        "approve" => "Aprovação".into(),
        "rows" => "Linhas".into(),
        "attempts" => "Tentativas".into(),
        "erro" => "Motivo da falha".into(),
        "linhas" => "Linhas".into(),
        "arquivo" => "Identificação do arquivo".into(),
        "completo" => "Relatório completo".into(),
        "titulo" => "Título".into(),
        "tamanho" => "Tamanho".into(),
        "hash" => "Hash SHA-256".into(),
        "numero_versao" => "Número da versão".into(),
        "verificador" => "Verificação de segurança".into(),
        "motivo" => "Motivo".into(),
        "tentativas" => "Tentativas de verificação".into(),
        "tentativas_inspecao" => "Inspeções sem conclusão".into(),
        "hash_copia_segura" => "Hash SHA-256 da cópia segura".into(),
        "marcacoes_retiradas" => "Marcações do PDF fora da cópia".into(),
        "assinaturas_retiradas" => "Assinaturas embutidas fora da cópia".into(),
        "documento" => "Documento".into(),
        "versao_esperada" => "Versão esperada".into(),
        "versao_atual" => "Versão atual".into(),
        "assinante" => "Assinante".into(),
        "tipo_assinatura" => "Tipo de assinatura".into(),
        "situacao" => "Situação".into(),
        "nome" => "Nome".into(),
        "municipio" => "Município".into(),
        "uf" => "UF".into(),
        "agencia" => "Agência".into(),
        "revisao" => "Revisão".into(),
        "funcao" => "Função".into(),
        "referencia" => "Obra ou contrato".into(),
        "inicio" => "Início".into(),
        "permissao" => "Permissão".into(),
        "contato_ou_endereco" => "Contato ou endereço".into(),
        "cpf" => "CPF".into(),
        "cpf_completo" => "CPF completo".into(),
        "cpf_alterado" => "CPF alterado".into(),
        "cpf_conferidos" => "CPFs conferidos".into(),
        "recusadas_cpf" => "Linhas recusadas por CPF já cadastrado".into(),
        "resultado" => "Resultado".into(),
        "cadastro" => "Cadastro".into(),
        "quantidade" => "Quantidade de CPFs".into(),
        "linhas_ja_cadastradas" => "Linhas com CPF já cadastrado".into(),
        "revisoes_abertas" => "Revisões de conta consultadas".into(),
        "criados" => "Cadastros criados".into(),
        "ja_existentes" => "Já cadastrados".into(),
        "banco" => "Banco".into(),
        "conta" => "Conta".into(),
        "registro" => "Registro no conselho".into(),
        "papel" => "Papel".into(),
        "codigo" => "Código".into(),
        "natureza" => "Natureza".into(),
        "empreendimento" => "Empreendimento".into(),
        "centro_de_custo" => "Centro de custo".into(),
        "via" => "Via ou rodovia".into(),
        "dimensao" => "Dimensão".into(),
        "cep" => "CEP".into(),
        "endereco" => "Endereço".into(),
        "latitude" => "Latitude".into(),
        "longitude" => "Longitude".into(),
        "origem_coordenada" => "Origem da coordenada".into(),
        "tipo" => "Tipo".into(),
        "posse" => "Situação do ativo".into(),
        "titular" => "Titular".into(),
        "cliente" => "Cliente".into(),
        "trechos" => "Trechos".into(),
        "subtrechos" => "Subtrechos".into(),
        "municipios" => "Municípios".into(),
        "rateio" => "Rateio".into(),
        "tipo_vinculo" => "Tipo de vínculo".into(),
        "vinculo" => "Vínculo".into(),
        "identificacao_externa" => "Identificação externa".into(),
        "contrato" => "Contrato".into(),
        "resumo_da_previa" => "Resumo da prévia".into(),
        "conferencia_linhas" => "Conferência das linhas".into(),
        "disciplina" => "Disciplina".into(),
        "obra_vinculada" => "Obra vinculada".into(),
        "objetivo" => "Objetivo".into(),
        "referencia_externa" => "Referência externa".into(),
        "responsavel" => "Responsável".into(),
        "entregas" => "Entregas".into(),
        "prontas" => "Entregas prontas para aprovação".into(),
        "marcos" => "Marcos".into(),
        "substitui" => "Substitui a revisão".into(),
        "entregas_novas" => "Entregas novas".into(),
        "entregas_alteradas" => "Entregas alteradas".into(),
        "entregas_retiradas" => "Entregas retiradas".into(),
        "encerramento" => "Encerramento".into(),
        "pendentes" => "Entregas pendentes".into(),
        "entrega" => "Entrega".into(),
        "criterios" => "Critérios conferidos".into(),
        "data" => "Data".into(),
        "regras" => "Versão das regras".into(),
        "numero" => "Número".into(),
        "atividades" => "Atividades".into(),
        "atividade" => "Atividade".into(),
        "formato" => "Formato da planilha".into(),
        "sha256" => "Resumo SHA-256 do arquivo".into(),
        "sha256_relatorio" => "Resumo SHA-256 do relatório".into(),
        "mapeamento" => "Colunas usadas".into(),
        "servicos_incluidos" => "Serviços incluídos".into(),
        "servicos_alterados" => "Serviços alterados".into(),
        "niveis" => "Níveis incluídos ou renomeados".into(),
        "servicos" => "Serviços".into(),
        "tipo_arquivo" => "Tipo de arquivo".into(),
        "documento_anexado" => "Documento anexado".into(),
        "encerrado_em" => "Encerrado em".into(),
        "registro_ligado" => "Registro ligado".into(),
        "a_partir_de" => "A partir de".into(),
        "ligacao" => "Ligação".into(),
        "consultado_em" => "Consultado em".into(),
        "fonte" => "Fonte da consulta".into(),
        "fim" => "Fim".into(),
        "exigencia" => "Exigência".into(),
        "evento" => "Evento".into(),
        "fundamento" => "Fundamento".into(),
        "catalogo" => "Catálogo".into(),
        "competencia" => "Competência".into(),
        "local" => "Local".into(),
        "regime" => "Regime".into(),
        "licenca" => "Licença de uso".into(),
        "validade" => "Licença válida até".into(),
        "edicao" => "Edição".into(),
        "politica" => "Política de preço".into(),
        "calculos" => "Cálculos registrados".into(),
        "sem_calculo" => "Composições sem cálculo".into(),
        "filhas_atualizadas" => "Composições filhas atualizadas".into(),
        "componentes" => "Componentes".into(),
        "modo" => "Forma de custo".into(),
        "bdi" => "BDI (%)".into(),
        "desconto" => "Desconto (%)".into(),
        "unidade" => "Unidade".into(),
        "revisao_origem" => "Revisão de origem".into(),
        "importacao" => "Importação".into(),
        "itens" => "Itens".into(),
        "hash_conteudo" => "Identificação do conteúdo revisado (SHA-256)".into(),
        "hash_arquivo" => "Identificação do arquivo recebido (SHA-256)".into(),
        "convencao" => "Convenção numérica".into(),
        "linhas_com_problema" => "Linhas com problema".into(),
        "conversao" => "Conversão".into(),
        "pessoa" => "Pessoa".into(),
        "para" => "Encaminhado para".into(),
        "observacao" => "Recado do encaminhamento".into(),
        "categoria" => "Categoria".into(),
        "silenciada" => "Silenciada".into(),
        "natureza_orcamento" => "Natureza do orçamento".into(),
        "politica_orcamento" => "Política de orçamento".into(),
        "referencia_orcamento" => "Referência do orçamento".into(),
        "variacao" => "Variação".into(),
        "gestor" => "Gestor".into(),
        "reservas_encerradas" => "Reservas de edição encerradas".into(),
        "versao" => "Versão da revisão".into(),
        "liberada" => "Reserva encerrada agora".into(),
        "operacao" => "Operação".into(),
        "total" => "Total da revisão".into(),
        "nivel" => "Nível".into(),
        "total_linha" => "Total da linha".into(),
        "antes" => "Antes".into(),
        "depois" => "Depois".into(),
        "acrescimo" => "Acréscimo no total".into(),
        "reducao" => "Redução no total".into(),
        "copias_mantidas" => "Cópias mantidas em outros orçamentos".into(),
        "modo_colagem" => "Forma de colagem".into(),
        "prazo_dias" => "Prazo (dias)".into(),
        "calendario" => "Calendário".into(),
        "justificativa" => "Justificativa".into(),
        "justificativa_origem" => "Justificativa da origem".into(),
        "etapa" => "Etapa".into(),
        "criterio_entrega" => "Critério de entrega".into(),
        "taxa" => "Taxa".into(),
        "titulos_elegiveis" => "Títulos elegíveis".into(),
        "versao_lista" => "Versão da lista".into(),
        "valor_incidencia" => "Valor da incidência".into(),
        "grupos_zerados" => "Grupos com percentuais zerados".into(),
        "celulas" => "Percentuais alterados".into(),
        "grupos" => "Grupos".into(),
        "responsavel_tecnico" => "Responsável técnico".into(),
        "versao_origem" => "Versão da revisão de origem".into(),
        "modo_revisao" => "Como a revisão foi criada".into(),
        "motivo_revisao" => "Motivo da nova revisão".into(),
        "motivo_devolucao" => "Motivo da devolução".into(),
        "motivo_desaprovacao" => "Motivo da desaprovação".into(),
        "justificativa_situacao" => "Justificativa do evento".into(),
        "resumo_conferencia" => "Resumo SHA-256 da conferência".into(),
        "resumo_aprovado" => "SHA-256 do resumo aprovado".into(),
        "aprovacoes_exigidas" => "Aprovações exigidas".into(),
        "versao_regra" => "Versão da regra de aprovação".into(),
        "avisos" => "Avisos da conferência".into(),
        "niveis_copiados" => "Níveis copiados".into(),
        "servicos_copiados" => "Serviços copiados".into(),
        "percentuais_cronograma" => "Percentuais do cronograma copiados".into(),
        "precos_alterados" => "Preços alterados pela edição".into(),
        "edicao_referencia" => "Edição de referência".into(),
        "politica_atualizacao" => "Política de atualização de preços".into(),
        "base_atualizacao" => "Base da atualização".into(),
        "fator" => "Fator".into(),
        "indice" => "Índice".into(),
        "competencia_precos" => "Competência dos preços novos".into(),
        "motivo_atualizacao" => "Motivo da atualização".into(),
        "alcance" => "Alcance".into(),
        "linhas_atingidas" => "Linhas atingidas".into(),
        "total_linhas_antes" => "Total das linhas antes".into(),
        "total_linhas_depois" => "Total das linhas depois".into(),
        "acumulado" => "Sobre preço já atualizado nesta revisão".into(),
        "confirmacoes_exigidas" => "Confirmações exigidas".into(),
        "precos_internos_ocultos" => "Preço de referência oculto aos fornecedores".into(),
        "precos_de_referencia" => "Preço de referência na planilha".into(),
        "prazo" => "Prazo de envio".into(),
        "propostas" => "Propostas vigentes".into(),
        "documentos" => "Documentos anexados".into(),
        "metodo" => "Método de equalização".into(),
        "resumo_quadro" => "Resumo SHA-256 do quadro confirmado".into(),
        "comparaveis" => "Propostas comparáveis".into(),
        "criterios_escolha" => "Critérios da escolha".into(),
        "total_escolhido" => "Total equalizado escolhido".into(),
        "rodada_anterior" => "Rodada anterior".into(),
        "convites" => "Convites copiados".into(),
        "convites_nao_copiados" => "Convites não copiados".into(),
        "fornecedor" => "Fornecedor".into(),
        "documento_de_proposta" => "Documento de proposta de fornecedor".into(),
        "perspectiva" => "Perspectiva".into(),
        "tipo_contrato" => "Tipo de contrato".into(),
        "objeto" => "Objeto".into(),
        "outra_parte" => "Outra parte".into(),
        "vigencia" => "Vigência".into(),
        "execucao" => "Execução prevista".into(),
        "valor_informado" => "Valor informado".into(),
        "valor_calculado" => "Valor calculado".into(),
        "diferenca" => "Diferença".into(),
        "reajuste" => "Reajuste".into(),
        "politica_calendario" => "Política de calendário".into(),
        "retencao" => "Retenção contratual".into(),
        "instrumento" => "Instrumento assinado".into(),
        "resumo_instrumento" => "SHA-256 do instrumento".into(),
        "obra" => "Obra".into(),
        "base" => "Base do valor".into(),
        "valor_base" => "Valor da base".into(),
        "data_eficaz" => "Data eficaz".into(),
        "estado_instrumento" => "Estado do instrumento".into(),
        "alcada" => "Alçada usada".into(),
        "campos_alterados" => "Campos alterados".into(),
        "pessoas_que_podem_formalizar" => "Pessoas que podem formalizar".into(),
        // Issue 26: cronograma contratual.
        "numero_cronograma" => "Versão do cronograma".into(),
        "papel_cronograma" => "Papel da versão".into(),
        "termino" => "Término".into(),
        "periodos" => "Períodos".into(),
        "valor_cronograma" => "Valor distribuído".into(),
        "vigencia_reprogramacao" => "Vigência da reprogramação".into(),
        "motivo_reprogramacao" => "Motivo da reprogramação".into(),
        "memoria_prazo" => "Memória do novo prazo".into(),
        "grupo" => "Grupo".into(),
        "percentuais" => "Percentuais por período".into(),
        "fechamento" => "Fechamento do grupo".into(),
        "forma_distribuicao" => "Forma de distribuição".into(),
        "versao_substituida" => "Versão substituída".into(),
        "motivo_descarte_cronograma" => "Motivo do descarte".into(),
        // Issue 27: ordem de início.
        "numero_ordem_inicio" => "Ordem de início".into(),
        // Issue 30: paralisação, retomada e ajuste de prazo.
        "numero_paralisacao" => "Paralisação".into(),
        "frente" => "Frente".into(),
        "inicio_paralisacao" => "Início da paralisação".into(),
        "retomada_estimada" => "Retomada estimada".into(),
        "causa" => "Causa".into(),
        "justificativa_paralisacao" => "Justificativa".into(),
        "responsavel_paralisacao" => "Responsável".into(),
        "percentual_fisico" => "Percentual físico executado".into(),
        "comunicacao" => "Evidência de comunicação".into(),
        "documento_paralisacao" => "Termo".into(),
        "fotos" => "Fotos".into(),
        "numero_retomada" => "Ordem de retomada".into(),
        "data_retomada" => "Retomada".into(),
        "dias_paralisados" => "Dias de paralisação".into(),
        "projecao_termino" => "Projeção do término".into(),
        "numero_ajuste" => "Registro de ajuste".into(),
        "prazo_original" => "Prazo original da ordem de início".into(),
        "dias_consolidados" => "Dias já consolidados".into(),
        "termino_anterior" => "Término anterior".into(),
        "novo_termino" => "Novo término".into(),
        "memoria_ajuste" => "Memória do ajuste".into(),
        "cronograma_compativel" => "Cronograma compatível".into(),
        "motivo_descarte_paralisacao" => "Motivo do descarte".into(),
        "data_ocorrencia" => "Dia da ocorrência".into(),
        "descricao_ocorrencia" => "Descrição da ocorrência".into(),
        "cobranca_liberada" => "Cobrança liberada".into(),
        "vigencia_inalterada" => "Vigência do contrato".into(),
        // Issue 28: diário de obra.
        "data_diario" => "Dia do diário".into(),
        "numero_revisao" => "Revisão do diário".into(),
        "revisao_anterior" => "Revisão anterior preservada".into(),
        "equipes" => "Linhas de equipe".into(),
        "impedimentos" => "Impedimentos".into(),
        "responsaveis" => "Responsáveis".into(),
        "motivo_diario" => "Motivo".into(),
        // Issue 29: qualidade, advertências e ações corretivas.
        "numero_nc" => "Não conformidade".into(),
        "prazo_correcao" => "Prazo da correção".into(),
        "tipo_evidencia" => "Tipo de evidência".into(),
        "ciclo" => "Ciclo da correção".into(),
        "evidencias_correcao" => "Evidências da correção".into(),
        "numero_advertencia" => "Advertência".into(),
        "revisao_advertencia" => "Revisão da advertência".into(),
        "motivo_qualidade" => "Motivo".into(),
        "origem_coordenada_foto" => "Origem da coordenada da foto".into(),
        "sem_localizacao" => "Imagem entregue sem dados de localização".into(),
        "emissao" => "Emissão".into(),
        "inicio_execucao" => "Início da execução".into(),
        "termino_execucao" => "Término da execução".into(),
        "prazo_execucao" => "Prazo pactuado".into(),
        "cronograma" => "Cronograma".into(),
        "documento_ordem" => "Documento da ordem".into(),
        "situacao_execucao" => "Situação de execução".into(),
        "motivo_descarte_ordem_inicio" => "Motivo do descarte".into(),
        other => other.replace('_', " "),
    }
}

fn display(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "Não informado".into(),
        Some(Value::Bool(true)) => "Sim".into(),
        Some(Value::Bool(false)) => "Não".into(),
        Some(Value::String(text)) => match text.as_str() {
            "administrator" => "Administrador".into(),
            "member" => "Membro".into(),
            "first_administrator" => "Primeiro administrador".into(),
            "explicit_selection" => "Escolha feita pela pessoa".into(),
            "explicit_clear" => "Encerramento feito pela pessoa".into(),
            other if DateTime::parse_from_rfc3339(other).is_ok() => brasilia(other),
            "unavailable" => "Serviço de avisos indisponível".into(),
            "recipient_missing" => "Pessoa sem vínculo".into(),
            "rejected" => "Aviso recusado".into(),
            "not_pending" => "Pendência já encerrada".into(),
            "superseded" => "Revisão substituída por outra emitida".into(),
            "failed" => "Não entregue".into(),
            "pending" => "Aguardando envio".into(),
            "" => "Não informado".into(),
            other => other.into(),
        },
        Some(other) => other.to_string(),
    }
}

/// Datas guardadas em UTC aparecem no horário de Brasília.
fn brasilia(value: &str) -> String {
    DateTime::parse_from_rfc3339(value)
        .map(|d| {
            d.with_timezone(&chrono_tz::America::Sao_Paulo)
                .format("%d/%m/%Y %H:%M (horário de Brasília)")
                .to_string()
        })
        .unwrap_or_else(|_| value.to_owned())
}

fn parse(text: Option<&str>) -> Map<String, Value> {
    text.and_then(|t| serde_json::from_str::<Value>(t).ok())
        .and_then(|v| match v {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

/// Quem lê o histórico: o administrador com segundo fator vê o nome de qualquer contrato;
/// as demais pessoas, só o dos contratos que consultam agora (revisão 012, I-2).
#[derive(Clone, Debug, Default)]
pub(crate) struct Reader {
    full: bool,
    contracts: BTreeMap<Uuid, String>,
    /// Referências em que a pessoa gere obrigações técnicas ou aprova exceção técnica:
    /// só nelas o autor dos atos técnicos aparece com e-mail (revisão 014, M-4; T9).
    technical: BTreeSet<Uuid>,
    /// Quem lê, para saber se é parte de um item da caixa de pendências (revisão 015, I-2).
    actor: Uuid,
    /// E-mails dos membros, para mostrar a quem foi encaminhado sem o identificador interno.
    emails: BTreeMap<Uuid, String>,
    /// Contratos em que a pessoa gere ou formaliza: nelas lê justificativas e motivos do
    /// contrato, como na ficha (revisão 023, M1).
    contract_roles: BTreeSet<Uuid>,
    /// Issue 26: contratos em que a pessoa aprova alterações (lê o cronograma decidido).
    schedule_roles: BTreeSet<Uuid>,
}

impl Reader {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        actor: Uuid,
        full: bool,
        filter: &AuditFilter,
    ) -> Result<Self, AuthError> {
        let technical = if full {
            BTreeSet::new()
        } else {
            let now = tx.now().await?;
            access::scopes_with_any(
                tx,
                tenant,
                actor,
                &[
                    AccessAction::ManageTechnical,
                    AccessAction::ApproveTechnicalException,
                ],
                now,
            )
            .await?
        };
        let readable: Option<BTreeSet<Uuid>> =
            filter.scopes.as_ref().map(|s| s.iter().copied().collect());
        let contracts = tx
            .access_scopes(tenant)
            .await?
            .into_iter()
            .filter(|s| s.kind == "contract")
            .filter(|s| readable.as_ref().is_none_or(|r| r.contains(&s.id)))
            .map(|s| (s.id, s.name))
            .collect();
        let emails = tx
            .inbox_members(tenant)
            .await?
            .into_iter()
            .map(|m| (m.user_id, m.email))
            .collect();
        let contract_roles = if full {
            BTreeSet::new()
        } else {
            let now = tx.now().await?;
            access::scopes_with_any(
                tx,
                tenant,
                actor,
                &[
                    AccessAction::ManageContract,
                    AccessAction::FormalizeContract,
                ],
                now,
            )
            .await?
        };
        // Issue 26: quem aprova alterações do contrato lê o motivo das versões do
        // cronograma que decide, e só delas.
        let schedule_roles = if full {
            BTreeSet::new()
        } else {
            let now = tx.now().await?;
            access::scopes_with_any(tx, tenant, actor, &[AccessAction::ApproveChange], now).await?
        };
        Ok(Self {
            full,
            contracts,
            technical,
            actor,
            emails,
            contract_roles,
            schedule_roles,
        })
    }

    /// Quem gere ou formaliza o contrato do evento lê as justificativas dele.
    fn contract_party(&self, event: &StoredAuditEvent) -> bool {
        event.action.starts_with("contract_")
            && event.scope_id.is_some_and(|s| {
                self.contract_roles.contains(&s)
                    || (event.action.starts_with("contract_schedule_")
                        && self.schedule_roles.contains(&s))
            })
    }

    /// Quem encaminhou ou recebeu um item da caixa de pendências.
    fn inbox_party(&self, event: &StoredAuditEvent) -> bool {
        event.actor_id == Some(self.actor)
            || parse(event.after.as_deref())
                .get("para")
                .and_then(Value::as_str)
                .and_then(|v| Uuid::parse_str(v).ok())
                == Some(self.actor)
    }

    /// Autor do evento conforme o acesso de quem lê.
    fn author(&self, event: &StoredAuditEvent) -> String {
        let technical = event.action.starts_with("technical_");
        if technical
            && !self.full
            && event.scope_id.is_none_or(|s| !self.technical.contains(&s))
            && event.actor_email.is_some()
        {
            return "Equipe técnica da referência".into();
        }
        // Atos da caixa de pendências são pessoais: quem não é parte não vê o e-mail.
        if event.action.starts_with("inbox_")
            && !self.full
            && event.actor_email.is_some()
            && !self.inbox_party(event)
        {
            return "Pessoa com a pendência".into();
        }
        // Revisão 019 da correção 018, M1: quem não é administrador com segundo fator não
        // vê o e-mail de quem edita a planilha, o cronograma ou os lotes de importação do
        // orçamento, nem de quem a exporta, salvo os próprios atos; vê a função.
        if manager_act(&event.action)
            && !self.full
            && event.actor_email.is_some()
            && event.actor_id != Some(self.actor)
        {
            return if event.action == "budget_sheet_exported" {
                "Pessoa com acesso ao orçamento".into()
            } else {
                MANAGER_MASK.into()
            };
        }
        // Issue 21 (decisão 0019): a mesma regra para quem confere, devolve, aprova ou
        // desaprova a revisão; vê a função.
        if let Some(role) = review_role(&event.action)
            && !self.full
            && event.actor_email.is_some()
            && event.actor_id != Some(self.actor)
        {
            return role.into();
        }
        author(event)
    }

    fn contract(&self, value: Option<&Value>) -> String {
        match value
            .and_then(Value::as_str)
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            None => "Não informado".into(),
            Some(id) => self
                .contracts
                .get(&id)
                .cloned()
                .unwrap_or_else(|| "Contrato fora do seu acesso".into()),
        }
    }
}

/// Valor de um campo, com os códigos internos da carteira traduzidos (também em registros
/// gravados antes da revisão 012) e contratos conforme o acesso de quem lê.
fn field_value(key: &str, value: Option<&Value>, contract_link: bool, reader: &Reader) -> String {
    use canteiro_domain::portfolio::{AssetKind, CoordinateOrigin, Tenure, WorkNature};
    let text = value.and_then(Value::as_str);
    match key {
        "contrato" => return reader.contract(value),
        // Registros antigos gravavam o nome do contrato no vínculo.
        "vinculo" if contract_link && !reader.full => return "Contrato fora do seu acesso".into(),
        _ => {}
    }
    let translated =
        text.and_then(|t| match key {
            "natureza" => WorkNature::parse(t).map(|v| v.label().to_owned()),
            "tipo" => AssetKind::parse(t).map(|v| v.label().to_owned()),
            "posse" => Tenure::parse(t).map(|v| v.label().to_owned()),
            "origem_coordenada" => CoordinateOrigin::parse(t).map(|v| v.label().to_owned()),
            "origem_coordenada_foto" => canteiro_domain::field_diary::CoordinateSource::parse(t)
                .map(|v| v.label().to_owned()),
            "tipo_evidencia" => {
                canteiro_domain::quality::EvidenceKind::parse(t).map(|v| v.label().to_owned())
            }
            "categoria" => {
                canteiro_domain::notifications::Category::parse(t).map(|v| v.label().to_owned())
            }
            "motivo" => match t {
                "access_revoked" => Some("O acesso da pessoa mudou".to_owned()),
                "source_cancelled" => Some("A origem foi cancelada ou mudou".to_owned()),
                _ => None,
            },
            "modo" => match t {
                "formula" => Some("Calculada pelos componentes".to_owned()),
                "informed" => Some("Custo informado".to_owned()),
                _ => None,
            },
            "politica_orcamento" if t == "C360-ORCAMENTO-1" => {
                Some("Política de orçamento do Canteiro 360, versão 1".to_owned())
            }
            "politica_atualizacao" if t == "C360-ATUALIZACAO-1" => {
                Some("Política de atualização de preços do Canteiro 360, versão 1".to_owned())
            }
            "fator" => t
                .parse::<canteiro_domain::decimal::ExactDecimal>()
                .ok()
                .map(|v| canteiro_contracts::forms::format_decimal_pt_br(&v.to_string())),
            "nivel" => canteiro_domain::budget::NodeKind::parse(t).map(|v| v.label().to_owned()),
            "modo_colagem" => match t {
                "move" => Some("Recortar e colar na mesma revisão".to_owned()),
                "copy" => Some("Copiar com procedência".to_owned()),
                _ => None,
            },
            "convencao" if t == "pt_br" => Some("Brasileira (1.234,56)".to_owned()),
            "convencao" if t == "canonical" => Some("Ponto decimal (1234.56)".to_owned()),
            "calendario" => {
                canteiro_domain::budget::SchedulePolicy::parse(t).map(|v| v.label().to_owned())
            }
            "metodo" => canteiro_domain::quotation::EqualizationMethod::parse(t)
                .map(|v| v.label().to_owned()),
            "criterios_escolha" => Some(
                t.split(',')
                    .filter_map(canteiro_domain::quotation::Criterion::parse)
                    .map(|c| c.label())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            "total"
            | "total_escolhido"
            | "total_linha"
            | "acrescimo"
            | "reducao"
            | "total_linhas_antes"
            | "total_linhas_depois" => t
                .parse::<canteiro_domain::decimal::ExactDecimal>()
                .ok()
                .and_then(|v| v.fixed_text(2).ok())
                .map(|v| format!("R$ {}", canteiro_contracts::forms::format_decimal_pt_br(&v))),
            "politica" if t == "C360-PRECO-1" => {
                Some("Política de preço do Canteiro 360, versão 1".to_owned())
            }
            // Registros de composição gravados antes da revisão 017 guardavam o identificador.
            "edicao" if Uuid::parse_str(t).is_ok() => {
                Some("Edição de catálogo (identificação em registro anterior)".to_owned())
            }
            "latitude" | "longitude" => t
                .parse::<canteiro_domain::decimal::ExactDecimal>()
                .ok()
                .map(canteiro_domain::portfolio::display),
            _ => None,
        });
    translated.unwrap_or_else(|| display(value))
}

const MANAGER_MASK: &str = "Gestor do orçamento";

/// Atos sobre a planilha do orçamento: edição, cronograma e importação, só do gestor, e
/// exportação, de quem lê o orçamento.
fn manager_act(action: &str) -> bool {
    ["budget_edit_", "budget_sheet", "budget_schedule_"]
        .iter()
        .any(|p| action.starts_with(p))
        || matches!(
            action,
            "budget_items_deleted"
                | "budget_undone"
                | "budget_revision_created"
                // Revisão 021-fix, I-B: o cabeçalho entra na aprovação; quem o altera
                // aparece pela função, como na planilha.
                | "budget_header_updated"
        )
}
/// Função de quem age na conferência e na aprovação da revisão (issue 21).
fn review_role(action: &str) -> Option<&'static str> {
    match action {
        "budget_revision_finalized" => Some("Conferente do orçamento"),
        "budget_revision_returned" => Some("Conferente ou aprovador do orçamento"),
        "budget_revision_approval_signed"
        | "budget_revision_approved"
        | "budget_revision_unapproval_signed"
        | "budget_revision_unapproved" => Some("Aprovador do orçamento"),
        // Revisão 022, I6: na cotação, a função no lugar do e-mail.
        "quotation_proposal_submitted" | "quotation_proposal_withdrawn" | "quotation_declined" => {
            Some("Quem responde pelo fornecedor")
        }
        "quotation_selection_approved" | "quotation_selection_rejected" => {
            Some("Aprovador da escolha de fornecedor")
        }
        "quotation_sheet_issued" => Some("Quem conduz a cotação ou responde pelo fornecedor"),
        a if a.starts_with("quotation_") => Some("Quem conduz a cotação"),
        // Issue 23 (decisão 0021): no contrato, a função no lugar do e-mail.
        "contract_formalized" => Some("Quem formaliza o contrato"),
        "contract_returned" => Some("Gestor do contrato ou quem formaliza"),
        // Revisão 023, I4: sem gestor efetivo, o administrador indica o sucessor.
        "contract_manager_designated" => Some("Administrador da empresa"),
        // Issue 26 (decisão 0024): aprovar o cronograma é de quem aprova alterações; a
        // exportação, de quem consulta o contrato.
        "contract_schedule_approved" => Some("Quem aprova alterações do contrato"),
        "contract_schedule_exported" => Some("Quem consulta o contrato"),
        // Issue 27 (decisão 0025): autorizar o início é de quem formaliza o contrato.
        "contract_start_order_authorized" => Some("Quem formaliza o contrato"),
        // Issue 30 (decisão 0028): paralisação e retomada são autorizadas por quem formaliza;
        // o registro de ajuste é aprovado por quem aprova alterações.
        "contract_pause_authorized" | "contract_resume_authorized" => {
            Some("Quem formaliza o contrato")
        }
        "contract_term_adjustment_approved" => Some("Quem aprova alterações do contrato"),
        // Issue 31 (decisão 0029): a medição é preparada por quem registra a execução da
        // obra e consolidada ou reaberta por quem confere a medição.
        "contract_measurement_registered" | "contract_measurement_reopened" => {
            Some("Quem confere a medição")
        }
        a if a.starts_with("contract_measurement_") => Some("Quem prepara a medição"),
        a if a.starts_with("contract_") => Some("Gestor do contrato"),
        // Issue 28 (decisão 0026): no diário, a função no lugar do e-mail.
        "field_diary_confirmed" => Some("Quem confere o diário da obra"),
        "field_diary_returned" => Some("Quem registra ou confere o diário da obra"),
        "field_diary_report_exported" => Some("Quem consulta a obra"),
        a if a.starts_with("field_diary_") => Some("Quem registra o diário da obra"),
        // Issue 29 (decisão 0027): na qualidade, a função no lugar do e-mail.
        "quality_nc_opened" | "quality_nc_returned" | "quality_nc_closed" => {
            Some("Quem confere a qualidade da obra")
        }
        "quality_nc_evidence_added" => Some("Equipe da obra"),
        "quality_nc_reassigned" => Some("Quem confere a qualidade da obra"),
        "quality_nc_correction_informed" => Some("Responsável pela correção"),
        "quality_warning_responded" => Some("Fornecedor do contrato"),
        a if a.starts_with("quality_warning_") => Some("Gestor do contrato"),
        _ => None,
    }
}

/// Ações de orçamento em que o e-mail do autor continua visível a quem lê o orçamento,
/// como antes (cadastro do orçamento, grupos, gestores e variações; decisão 0016).
const EMAIL_AUTHOR: &[&str] = &[
    "budget_created",
    "budget_service_group_created",
    "budget_manager_added",
    "budget_manager_inactivated",
    "budget_variation_created",
];

/// A ação tem rótulo e, nas famílias de orçamento e cotação, regra de autoria decidida.
/// Conferida na gravação de toda auditoria e por teste que percorre o código.
pub(crate) fn classified(action: &str) -> bool {
    action_label(action) != FALLBACK_LABEL
        && (!(action.starts_with("budget_")
            || action.starts_with("quotation_")
            || action.starts_with("contract_")
            || action.starts_with("field_diary_")
            || action.starts_with("quality_"))
            || manager_act(action)
            || review_role(action).is_some()
            || EMAIL_AUTHOR.contains(&action))
}

/// Campos de texto livre: só o administrador com segundo fator e quem registrou leem
/// (decisão 0018, R13; revisões 020 M2, 021-fix I-A). Vale para qualquer ação que os grave.
const FREE_TEXT_KEYS: &[&str] = &[
    "motivo_revisao",
    "motivo_atualizacao",
    "indice",
    "motivo_devolucao",
    "motivo_desaprovacao",
    "justificativa_situacao",
    // Issue 24: justificativa da origem digitada dos itens contratados.
    "justificativa_origem",
    // Issue 25: critério de entrega da etapa do preço global.
    "criterio_entrega",
    // Issue 26: motivo e memória da reprogramação e motivo do descarte do cronograma.
    "motivo_reprogramacao",
    "memoria_prazo",
    "motivo_descarte_cronograma",
    // Issue 27: motivo do descarte da ordem de início.
    "motivo_descarte_ordem_inicio",
    // Issue 30: justificativas, comunicação, motivo do descarte e descrição da ocorrência.
    "justificativa_paralisacao",
    "comunicacao",
    "memoria_ajuste",
    "motivo_descarte_paralisacao",
    "descricao_ocorrencia",
    // Issue 31: justificativa do Sem avanço, motivo do atraso, da reabertura e do descarte.
    "justificativa_medicao",
    "motivo_atraso",
    "motivo_reabertura",
    "motivo_descarte_medicao",
    // Issue 28: motivo da revisão e da devolução do diário de obra.
    "motivo_diario",
    // Issue 29: motivo da devolução da correção e da nova revisão da advertência.
    "motivo_qualidade",
];
const REASON_MASK: &str = "Registrado; visível ao administrador";
const FREE_TEXT_MASK: &str = "Registrado; visível ao administrador e a quem registrou";

fn changes(event: &StoredAuditEvent, reader: &Reader) -> Vec<ChangeView> {
    let mut before = parse(event.before.as_deref());
    let mut after = parse(event.after.as_deref());
    // Revisão 015, I-2: o recado só aparece a quem encaminhou ou recebeu; a pessoa que
    // recebeu aparece pelo e-mail, só para as partes e o administrador com segundo fator.
    if event.action == "inbox_forwarded" {
        let party = reader.inbox_party(event);
        if !party {
            after.remove("observacao");
        }
        match after.remove("para") {
            Some(Value::String(to)) if party || reader.full => {
                let shown = Uuid::parse_str(&to)
                    .ok()
                    .and_then(|u| reader.emails.get(&u).cloned())
                    .unwrap_or_else(|| "Pessoa sem vínculo com a empresa".into());
                after.insert("para".into(), Value::String(shown));
            }
            _ => {}
        }
    }
    // Revisão 018, I1 (decisão 0016, O16): quem não é administrador com segundo fator não
    // vê, no histórico do orçamento, o e-mail de quem foi indicado ou inativado como gestor.
    if (event.action.starts_with("budget_manager_")
        || event.action.starts_with("contract_manager_"))
        && !reader.full
    {
        for side in [&mut before, &mut after] {
            if side.contains_key("gestor") {
                let mask = if event.action.starts_with("contract_") {
                    "Gestor do contrato"
                } else {
                    MANAGER_MASK
                };
                side.insert("gestor".into(), Value::String(mask.into()));
            }
        }
    }
    // Revisão 020, M2 (decisão 0018, R13): motivo e nome do índice, textos livres das
    // revisões e das atualizações de preço, só para o administrador com segundo fator e
    // para quem registrou.
    let outsider = !reader.full && event.actor_id != Some(reader.actor);
    if outsider && !reader.contract_party(event) {
        for side in [&mut before, &mut after] {
            for key in FREE_TEXT_KEYS {
                if side.contains_key(*key) {
                    side.insert((*key).into(), Value::String(FREE_TEXT_MASK.into()));
                }
            }
        }
    }
    // Revisão 022, M6: título e arquivo de documento de proposta de fornecedor.
    if outsider && after.get("documento_de_proposta") == Some(&Value::Bool(true)) {
        for key in ["titulo", "arquivo", "documento"] {
            if after.contains_key(key) {
                after.insert(key.into(), Value::String(FREE_TEXT_MASK.into()));
            }
        }
    }
    // Revisão 030, M2: o responsável indicado na paralisação, como o gestor do contrato.
    if event.action == "contract_pause_prepared" && !reader.full && !reader.contract_party(event) {
        for side in [&mut before, &mut after] {
            if side.contains_key("responsavel_paralisacao") {
                side.insert(
                    "responsavel_paralisacao".into(),
                    Value::String("Gestor do contrato".into()),
                );
            }
        }
    }
    // Revisão 029-fix, I-2: responsável anterior e novo da NC; o e-mail só para o
    // administrador com segundo fator e para a própria pessoa (D22), os demais leem a função.
    if event.action == "quality_nc_reassigned" {
        for side in [&mut before, &mut after] {
            if let Some(Value::String(raw)) = side.remove("responsavel") {
                let id = Uuid::parse_str(&raw).ok();
                let shown = match id {
                    Some(u) if reader.full || u == reader.actor => reader
                        .emails
                        .get(&u)
                        .cloned()
                        .unwrap_or_else(|| "Pessoa sem vínculo com a empresa".into()),
                    _ => "Responsável pela correção".into(),
                };
                side.insert("responsavel".into(), Value::String(shown));
            }
        }
    }
    // Revisão 022, I6: nenhum identificador interno nos eventos de cotação.
    if event.action.starts_with("quotation_")
        || event.action.starts_with("contract_")
        || event.action.starts_with("field_diary_")
        || event.action.starts_with("quality_")
    {
        for side in [&mut before, &mut after] {
            side.retain(|_, v| v.as_str().is_none_or(|t| Uuid::parse_str(t).is_err()));
        }
    }
    let contract_link = [&before, &after]
        .iter()
        .any(|m| m.get("tipo_vinculo").and_then(Value::as_str) == Some("Contrato"));
    let mut keys: Vec<&String> = before.keys().chain(after.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .map(|key| ChangeView {
            label: field_label(key),
            before: if before.contains_key(key) {
                field_value(key, before.get(key), contract_link, reader)
            } else {
                String::new()
            },
            after: field_value(key, after.get(key), contract_link, reader),
        })
        .collect()
}

fn event_view(event: &StoredAuditEvent, reader: &Reader) -> AuditEventView {
    AuditEventView {
        sequence: event.sequence,
        recorded_at: event.recorded_at.to_rfc3339(),
        occurred_at: event.occurred_at.to_rfc3339(),
        late: event.recorded_at - event.occurred_at > Duration::minutes(1),
        author: reader.author(event),
        origin: match event.origin.as_str() {
            "job" => "Processo automático",
            "migration" => "Registro anterior",
            _ => "Aplicação",
        }
        .into(),
        action: event.action.clone(),
        action_label: action_label(&event.action).into(),
        entity_label: entity_label(&event.entity_type).into(),
        entity_id: event.entity_id.map(|v| v.to_string()),
        version: event.entity_version,
        previous_version: event.previous_version,
        // Motivo da inativação de gestor só para o administrador com segundo fator
        // (revisão 018, I1).
        reason: if event.action == "budget_manager_inactivated"
            && !reader.full
            && !event.reason.is_empty()
        {
            REASON_MASK.into()
        } else if (event.action.starts_with("quotation_")
            || event.action.starts_with("contract_")
            || event.action.starts_with("field_diary_")
            || event.action.starts_with("quality_"))
            && !reader.full
            && event.actor_id != Some(reader.actor)
            && !reader.contract_party(event)
            && !event.reason.is_empty()
        {
            // Motivos de cotação (declínio, retirada, rodada, recusa, cancelamento) são texto
            // livre (revisão 022, I6).
            FREE_TEXT_MASK.into()
        } else {
            event.reason.clone()
        },
        changes: changes(event, reader),
        hash_prefix: event
            .hash
            .iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect(),
    }
}

fn communication_view(message: StoredOutbox) -> CommunicationView {
    let topic = parse(Some(&message.payload))
        .get("topic")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    CommunicationView {
        id: message.id.to_string(),
        topic: if message.kind == "inbox_notice" {
            "Aviso da caixa de pendências".into()
        } else if message.kind == "quality_warning" {
            "Advertência de qualidade".into()
        } else {
            crate::jobs::topic_title(&topic).into()
        },
        status_label: match message.status.as_str() {
            "delivered" => "Entregue",
            "failed" => "Não entregue",
            _ if message.attempts > 0 => "Nova tentativa agendada",
            _ => "Aguardando envio",
        }
        .into(),
        status: message.status.clone(),
        attempts: message.attempts,
        error_label: message.last_error.as_deref().map(|code| {
            match code {
                "recipient_missing" if message.kind == "quality_warning" => {
                    "O destinatário perdeu o vínculo com o contrato ou com a empresa antes da entrega."
                }
                "recipient_missing" => "A pessoa não tem mais vínculo com a empresa.",
                "rejected" => "O aviso foi recusado pelo destino.",
                "not_pending" => {
                    "A pendência já não valia quando o aviso ia sair. Nada foi enviado."
                }
                "superseded" => {
                    "Outra revisão da advertência foi emitida antes da entrega; esta não foi entregue para não chegar depois da mais nova."
                }
                _ => "O serviço de avisos estava indisponível.",
            }
            .into()
        }),
        created_at: message.created_at.to_rfc3339(),
        delivered_at: message.delivered_at.map(|v| v.to_rfc3339()),
        next_attempt_at: (message.status == "pending").then(|| message.available_at.to_rfc3339()),
        version: message.version,
        retry: message.status == "failed"
            && message.kind != "quality_warning"
            && message.last_error.as_deref() != Some("not_pending"),
        retry_hint: (message.status == "failed" && message.kind == "quality_warning")
            .then(|| QUALITY_RETRY.to_owned()),
    }
}

/// Reenvio de advertência (revisão 029, B1): cada tentativa tem comprovante próprio.
const QUALITY_RETRY: &str = "Reenvie pela ficha da advertência, em Qualidade, com Enviar de novo: cada tentativa fica registrada com o próprio resultado.";

/// Filtro autorizado: administrador com segundo fator vê tudo; os demais, somente as
/// obras, contratos e orçamentos que podem consultar agora.
async fn authorized_filter(
    tx: &mut AuthTransaction,
    actor: &Actor,
    own: &StoredMember,
    tenant: Uuid,
) -> Result<(bool, AuditFilter), AuthError> {
    let full = own.role == "administrator" && actor.mfa;
    let scopes = if full {
        None
    } else {
        let now = tx.now().await?;
        Some(access::readable_scopes(tx, tenant, actor.id, now).await?)
    };
    Ok((
        full,
        AuditFilter {
            scopes,
            ..AuditFilter::default()
        },
    ))
}

/// `verify` confere o encadeamento completo. É pedido explicitamente pela pessoa e nunca
/// roda dentro de um comando, que mantém bloqueados a empresa e a cabeça da auditoria.
async fn history_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    offset: Option<i64>,
    verify: bool,
) -> Result<HistoryState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = HistoryState {
        current_user_id: actor.id.to_string(),
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        mfa_verified: actor.mfa,
        full_history: false,
        can_edit: false,
        record: None,
        allocation: None,
        events: vec![],
        total_events: 0,
        offset: 0,
        chain: None,
        communications: vec![],
        notices: vec![],
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(state);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(summary(&org, &own)?);
    let (full, filter) = authorized_filter(tx, actor, &own, tenant).await?;
    let reader = Reader::load(tx, tenant, actor.id, full, &filter).await?;
    state.full_history = full;
    state.can_edit = full;
    state.record = Some(snapshot(tx, &org, full).await?);
    // Quem detém a edição só é mostrado a quem pode editar; os demais apenas consultam.
    if full
        && let Some(current) = tx.allocation_peek(tenant, ORGANIZATION, tenant).await?
        && current.live
    {
        let mine = current.holder_id == actor.id && current.session_id == actor.session;
        state.allocation = Some(EditAllocationView {
            holder_email: if current.holder_id == actor.id {
                actor.email.clone()
            } else {
                current.holder_email
            },
            mine,
            lease_id: mine.then(|| current.lease_id.to_string()),
            base_version: current.base_version,
            acquired_at: current.acquired_at.to_rfc3339(),
            expires_at: current.expires_at.to_rfc3339(),
        });
    }
    let total = tx.audit_total(tenant, &filter).await?;
    // Sem página indicada, abre nos eventos mais recentes, ainda em ordem cronológica.
    let start = offset
        .unwrap_or_else(|| (total - HISTORY_PAGE).max(0))
        .clamp(0, total.max(0));
    state.total_events = total;
    state.offset = start;
    state.events = tx
        .audit_page(tenant, &filter, HISTORY_PAGE, start)
        .await?
        .iter()
        .map(|e| event_view(e, &reader))
        .collect();
    if full {
        if verify {
            let chain = tx.audit_verify(tenant).await?;
            state.chain = Some(ChainView {
                checked: chain.checked,
                head: chain.head,
                intact: chain.first_break.is_none() && chain.checked == chain.head,
                first_break: chain.first_break,
            });
        }
        state.communications = tx
            .outbox_list(tenant, 50)
            .await?
            .into_iter()
            .map(communication_view)
            .collect();
    }
    state.notices = tx
        .notices_for(tenant, actor.id, 20)
        .await?
        .into_iter()
        .map(|n| NoticeView {
            title: n.title,
            body: n.body,
            created_at: n.created_at.to_rfc3339(),
        })
        .collect();
    Ok(state)
}

fn tsv(value: &str) -> String {
    let clean: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    // Evita que planilhas interpretem o texto como fórmula.
    if clean.starts_with(['=', '+', '-', '@']) {
        format!("'{clean}")
    } else {
        clean
    }
}

impl AuthService {
    /// Relatório cronológico autorizado. `offset = None` abre a última página.
    /// `verify` confere o encadeamento completo, com cota própria por ser custoso.
    pub async fn history_context(
        &self,
        token: &str,
        offset: Option<i64>,
        verify: bool,
    ) -> Result<HistoryResponse, AuthError> {
        self.limit("history-context", token, 120, 60).await?;
        if verify {
            self.limit("history-verify", token, 6, 60).await?;
        }
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = history_state(&mut tx, &actor, offset, verify).await?;
        tx.commit().await?;
        Ok(HistoryResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
        })
    }

    /// Exportação do relatório na mesma autorização da tela; o próprio ato é auditado.
    pub async fn history_export(
        &self,
        token: &str,
        organization_id: &str,
        context_version: i64,
    ) -> Result<String, AuthError> {
        self.limit("history-export", token, 12, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = HistoryContext {
            organization_id: organization_id.into(),
            context_version,
        };
        let (org, own) = locked_context(&mut tx, &actor, &context).await?;
        let tenant = org.tenant_id;
        let (full, filter) = authorized_filter(&mut tx, &actor, &own, tenant).await?;
        let reader = Reader::load(&mut tx, tenant, actor.id, full, &filter).await?;
        let total = tx.audit_total(tenant, &filter).await?;
        if total > HISTORY_EXPORT_LIMIT {
            return Err(invalid(
                "O histórico tem mais de 10 mil registros. Consulte pela tela; a exportação por período será liberada junto com os relatórios gerenciais.",
            ));
        }
        let mut out = String::from(
            "sequencia\tregistrado_em\tocorrido_em\tautor\torigem\tato\tobjeto\tidentificador\tversao_anterior\tversao\tmotivo\talteracoes\tresumo_encadeamento\n",
        );
        let mut offset = 0;
        while offset < total {
            let page = tx.audit_page(tenant, &filter, 500, offset).await?;
            if page.is_empty() {
                break;
            }
            offset += page.len() as i64;
            for event in &page {
                let view = event_view(event, &reader);
                let changes = view
                    .changes
                    .iter()
                    .map(|c| format!("{}: {} > {}", c.label, c.before, c.after))
                    .collect::<Vec<_>>()
                    .join("; ");
                let row = [
                    view.sequence.to_string(),
                    view.recorded_at,
                    view.occurred_at,
                    view.author,
                    view.origin,
                    view.action_label,
                    view.entity_label,
                    view.entity_id.unwrap_or_default(),
                    view.previous_version
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                    view.version.map(|v| v.to_string()).unwrap_or_default(),
                    view.reason,
                    changes,
                    view.hash_prefix,
                ];
                out.push_str(&row.iter().map(|v| tsv(v)).collect::<Vec<_>>().join("\t"));
                out.push('\n');
            }
        }
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new("history_exported", "history", None)
                .after("linhas", total)
                .after("completo", full),
        )
        .await?;
        tx.commit().await?;
        Ok(out)
    }

    pub async fn history_execute(
        &self,
        token: &str,
        command: HistoryCommand,
        operation_key: Option<Uuid>,
    ) -> Result<HistoryResponse, HistoryError> {
        self.limit("history-command", token, 120, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let (org, own) = locked_context(&mut tx, &actor, command.context()).await?;
        require_admin(&actor, &own)?;
        let tenant = org.tenant_id;
        let mut replayed = false;
        let message: String = match command {
            HistoryCommand::StartEdit { .. } => {
                protection::allocate(
                    &mut tx,
                    tenant,
                    ORGANIZATION,
                    tenant,
                    actor.id,
                    actor.session,
                    org.profile_version,
                    EDIT_LEASE_SECONDS,
                )
                .await
                .map_err(|error| HistoryError {
                    error,
                    current: None,
                })?;
                "Edição reservada para você. A reserva é renovada enquanto esta página estiver aberta; outras pessoas podem consultar, mas não salvar.".into()
            }
            HistoryCommand::RenewEdit { lease_id, .. } => {
                if !tx
                    .allocation_renew(
                        tenant,
                        ORGANIZATION,
                        tenant,
                        lease(&lease_id)?,
                        EDIT_LEASE_SECONDS,
                    )
                    .await?
                {
                    return Err(edit_lost().into());
                }
                String::new()
            }
            HistoryCommand::CancelEdit { lease_id, .. } => {
                if tx
                    .allocation_release(tenant, ORGANIZATION, tenant, lease(&lease_id)?)
                    .await?
                {
                    "Edição encerrada sem gravar. O cadastro continua na versão salva.".into()
                } else {
                    // A reserva já tinha vencido ou sido retomada: nada foi liberado agora.
                    "Sua reserva de edição já tinha terminado, por prazo ou porque a edição foi retomada. Nada foi gravado e a reserva atual, se houver, foi mantida.".into()
                }
            }
            HistoryCommand::RetryDelivery {
                ref message_id,
                message_version,
                ..
            } => {
                let target = id(message_id)?;
                let Some(message) = tx.outbox_get(tenant, target).await? else {
                    return Err(denied().into());
                };
                // A advertência de qualidade não volta à fila por aqui: o comprovante de
                // cada tentativa é definitivo e o reenvio é nova tentativa (revisão 029, B1).
                if message.kind == "quality_warning" {
                    return Err(AuthError::new(
                        AuthErrorKind::Conflict,
                        "quality_retry_elsewhere",
                        format!("{QUALITY_RETRY} Nada foi alterado."),
                    )
                    .into());
                }
                // Aviso cancelado porque a pendência deixou de valer não é reenviado.
                if message.status != "failed"
                    || message.last_error.as_deref() == Some("not_pending")
                    || !tx.outbox_retry(tenant, target, message_version).await?
                {
                    return Err(stale().into());
                }
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("communication_retried", "communication", Some(target))
                        .versions(Some(message.version), message.version + 1)
                        .before("status", "failed")
                        .after("status", "pending"),
                )
                .await?;
                "Comunicação recolocada na fila. Se já tiver sido entregue antes, a pessoa não receberá o aviso em duplicidade.".into()
            }
            HistoryCommand::SaveOrganization {
                ref lease_id,
                expected_version,
                ref name,
                ref reason,
                ..
            } => {
                let hash = protection::request_hash(
                    "history.save_organization",
                    tenant,
                    actor.id,
                    &command,
                )?;
                let operation = protection::begin_operation(
                    &mut tx,
                    tenant,
                    "history.save_organization",
                    operation_key,
                    actor.id,
                    &hash,
                )
                .await?;
                if let protection::Operation::Replay(result) = &operation {
                    replayed = true;
                    result.replay_text()
                } else {
                    let lease = lease(lease_id)?;
                    // A versão é conferida primeiro: com o cadastro bloqueado, quem chega depois
                    // de outra gravação, inclusive da mesma pessoa em outra aba, recebe a versão
                    // atual para comparar, mesmo que a reserva já tenha sido encerrada por ela.
                    if org.profile_version != expected_version {
                        let current = snapshot(&mut tx, &org, true).await?;
                        return Err(HistoryError {
                            error: stale(),
                            current: Some(Box::new(current)),
                        });
                    }
                    match tx.allocation_lock(tenant, ORGANIZATION, tenant).await? {
                        Some(current)
                            if current.lease_id == lease && current.holder_id == actor.id => {}
                        Some(current) if current.live && current.holder_id != actor.id => {
                            return Err(HistoryError {
                                error: edit_allocated(),
                                current: Some(Box::new(snapshot(&mut tx, &org, true).await?)),
                            });
                        }
                        _ => return Err(edit_lost().into()),
                    }
                    let title = super::name(name)?;
                    let reason = self::reason(reason)?;
                    if title == org.name {
                        return Err(invalid(
                            "O nome informado é igual ao salvo. Altere o nome ou encerre a edição.",
                        )
                        .into());
                    }
                    let next = org.profile_version.saturating_add(1);
                    let renamed = tx.org_rename(tenant, &title, expected_version).await?;
                    let recorded = if renamed {
                        finish(
                            &mut tx,
                            &actor,
                            &org,
                            AuditDraft::new("organization_renamed", ORGANIZATION, Some(tenant))
                                .versions(Some(org.profile_version), next)
                                .reason(&reason)
                                .before("name", org.name.clone())
                                .after("name", title.clone())
                                .after("versao_cadastro", next),
                        )
                        .await
                        .map(|_| ())
                    } else {
                        Err(stale())
                    };
                    if let Err(error) = recorded {
                        // Defesa adicional: toda recusa de versão volta com a comparação. A
                        // recusa por versão não é erro do banco, então a leitura segue válida.
                        if error.code() == "version_conflict"
                            && let Some(now) = tx.org_get(tenant, false).await?
                        {
                            return Err(HistoryError {
                                error,
                                current: Some(Box::new(snapshot(&mut tx, &now, true).await?)),
                            });
                        }
                        return Err(error.into());
                    }
                    tx.allocation_release(tenant, ORGANIZATION, tenant, lease)
                        .await?;
                    let message = format!(
                        "Alteração salva como versão {next} do cadastro. A edição foi encerrada."
                    );
                    protection::finish_operation(
                        &mut tx,
                        tenant,
                        &operation,
                        &protection::OperationResult {
                            message: message.clone(),
                            subject: Some(tenant.to_string()),
                            replay_message: None,
                            scope_id: None,
                        },
                        None,
                        Some(ORGANIZATION),
                        Some(tenant),
                    )
                    .await?;
                    message
                }
            }
        };
        let state = history_state(&mut tx, &actor, None, false).await?;
        tx.commit().await?;
        Ok(HistoryResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed,
        })
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn spreadsheet_formulas_are_neutralized_and_lines_kept_whole() {
        assert_eq!(tsv("=SOMA(A1)"), "'=SOMA(A1)");
        assert_eq!(tsv("linha\tnova\nfim"), "linha nova fim");
        assert_eq!(tsv("Aurora"), "Aurora");
    }

    #[test]
    fn every_known_action_has_a_portuguese_label() {
        for action in [
            "organization_renamed",
            "member_changed",
            "access_delegated",
            "authority_decided",
            "communication_failed",
            "communication_cancelled",
            "history_exported",
        ] {
            assert_ne!(action_label(action), "Registro da empresa");
        }
    }

    #[test]
    fn changes_join_before_and_after_with_readable_values() {
        let event = StoredAuditEvent {
            sequence: 3,
            id: Uuid::nil(),
            recorded_at: Utc::now(),
            occurred_at: Utc::now(),
            actor_id: None,
            actor_email: None,
            origin: "web".into(),
            scope_id: None,
            entity_type: "member".into(),
            entity_id: None,
            entity_version: Some(2),
            previous_version: Some(1),
            action: "member_changed".into(),
            reason: String::new(),
            before: Some(r#"{"role":"member","active":true}"#.into()),
            after: Some(r#"{"role":"administrator","versao_empresa":4}"#.into()),
            hash: vec![0xab; 32],
        };
        let view = event_view(&event, &Reader::default());
        assert_eq!(view.author, "Pessoa sem acesso atual");
        assert_eq!(view.hash_prefix, "abababababab");
        let role = view.changes.iter().find(|c| c.label == "Papel").unwrap();
        assert_eq!(
            (role.before.as_str(), role.after.as_str()),
            ("Membro", "Administrador")
        );
        let active = view
            .changes
            .iter()
            .find(|c| c.label == "Vínculo ativo")
            .unwrap();
        assert_eq!(
            (active.before.as_str(), active.after.as_str()),
            ("Sim", "Não informado")
        );
        let version = view
            .changes
            .iter()
            .find(|c| c.label == "Versão da empresa")
            .unwrap();
        assert_eq!(version.before, "");
    }

    /// Revisão 017, M-4: atos de composições e conjuntos com rótulos e valores legíveis,
    /// sem identificador interno da edição.
    #[test]
    fn composition_events_have_readable_labels_and_values() {
        for action in [
            "composition_created",
            "composition_draft_saved",
            "composition_revision_derived",
            "composition_published",
            "composition_archived",
            "pricing_set_created",
            "pricing_set_saved",
            "pricing_set_derived",
            "pricing_set_published",
        ] {
            assert_ne!(action_label(action), "Registro da empresa", "{action}");
        }
        assert_eq!(entity_label("composition"), "Composição");
        assert_eq!(
            entity_label("pricing_parameter_set"),
            "Conjunto de parâmetros de preço"
        );
        let event = StoredAuditEvent {
            sequence: 4,
            id: Uuid::nil(),
            recorded_at: Utc::now(),
            occurred_at: Utc::now(),
            actor_id: None,
            actor_email: None,
            origin: "web".into(),
            scope_id: None,
            entity_type: "composition".into(),
            entity_id: None,
            entity_version: Some(2),
            previous_version: Some(1),
            action: "composition_draft_saved".into(),
            reason: String::new(),
            before: None,
            after: Some(format!(
                r#"{{"politica":"C360-PRECO-1","modo":"formula","sem_calculo":0,"filhas_atualizadas":1,"edicao":"{}"}}"#,
                Uuid::new_v4()
            )),
            hash: vec![0xcd; 32],
        };
        let view = event_view(&event, &Reader::default());
        let text: Vec<String> = view
            .changes
            .iter()
            .map(|c| format!("{}: {}", c.label, c.after))
            .collect();
        let all = text.join("\n");
        assert!(
            all.contains("Forma de custo: Calculada pelos componentes"),
            "{all}"
        );
        assert!(
            all.contains("Política de preço: Política de preço do Canteiro 360, versão 1"),
            "{all}"
        );
        assert!(all.contains("Composições sem cálculo: 0"), "{all}");
        assert!(all.contains("Composições filhas atualizadas: 1"), "{all}");
        assert!(
            all.contains("Edição: Edição de catálogo (identificação em registro anterior)"),
            "{all}"
        );
        assert!(!all.contains("formula") && !all.contains("C360"), "{all}");
    }

    /// Issue 18: atos de orçamento com rótulos e valores legíveis, sem identificador interno.
    #[test]
    fn budget_events_have_readable_labels_and_values() {
        for action in [
            "budget_service_group_created",
            "budget_created",
            "budget_header_updated",
            "budget_manager_added",
            "budget_manager_inactivated",
            "budget_variation_created",
            "budget_edit_opened",
            "budget_edit_taken_over",
            "budget_edit_released",
            "budget_sheet_changed",
            "budget_items_deleted",
            "budget_revision_created",
            "budget_sheet_prices_updated",
            "budget_undone",
            "budget_schedule_set",
            "budget_schedule_percents",
            "budget_schedule_linearized",
            "budget_schedule_zeroed",
            "budget_sheet_import_report_downloaded",
        ] {
            assert_ne!(action_label(action), "Registro da empresa", "{action}");
        }
        assert_eq!(entity_label("budget_revision"), "Revisão do orçamento");
        let event = StoredAuditEvent {
            sequence: 5,
            id: Uuid::nil(),
            recorded_at: Utc::now(),
            occurred_at: Utc::now(),
            actor_id: None,
            actor_email: None,
            origin: "web".into(),
            scope_id: None,
            entity_type: "budget_revision".into(),
            entity_id: None,
            entity_version: Some(3),
            previous_version: Some(2),
            action: "budget_sheet_changed".into(),
            reason: String::new(),
            before: Some(r#"{"total":"100.00"}"#.into()),
            after: Some(r#"{"politica_orcamento":"C360-ORCAMENTO-1","total":"1234.56","nivel":"stage","modo_colagem":"move","calendario":"DIAS_FIXOS_SICOP"}"#.into()),
            hash: vec![0xcd; 32],
        };
        let view = event_view(&event, &Reader::default());
        let all: Vec<String> = view
            .changes
            .iter()
            .map(|c| format!("{}: {} -> {}", c.label, c.before, c.after))
            .collect();
        let all = all.join("\n");
        assert!(
            all.contains("Total da revisão: R$ 100,00 -> R$ 1.234,56"),
            "{all}"
        );
        assert!(
            all.contains(
                "Política de orçamento:  -> Política de orçamento do Canteiro 360, versão 1"
            ),
            "{all}"
        );
        assert!(all.contains("Nível:  -> Etapa"), "{all}");
        assert!(all.contains("Recortar e colar na mesma revisão"), "{all}");
        assert!(all.contains("Períodos de 30 dias"), "{all}");
    }

    /// Revisão 020, M2: motivo e nome do índice das revisões e das atualizações de preço
    /// ficam ocultos no histórico para quem não registrou e não é administrador com
    /// segundo fator.
    #[test]
    fn free_text_of_revisions_and_price_updates_is_masked() {
        let author = Uuid::from_u128(7);
        let event = |action: &str| {
            StoredAuditEvent {
            sequence: 6,
            id: Uuid::nil(),
            recorded_at: Utc::now(),
            occurred_at: Utc::now(),
            actor_id: Some(author),
            actor_email: None,
            origin: "web".into(),
            scope_id: None,
            entity_type: "budget_revision".into(),
            entity_id: None,
            entity_version: Some(3),
            previous_version: Some(2),
            action: action.into(),
            reason: String::new(),
            before: None,
            after: Some(r#"{"motivo_revisao":"Pedido de Fulano","motivo_atualizacao":"Reajuste pedido por Fulano","indice":"Índice de Fulano: 100 em 01/2026 e 105 em 02/2026"}"#.into()),
            hash: vec![0xcd; 32],
        }
        };
        for action in ["budget_revision_created", "budget_sheet_prices_updated"] {
            let other = event_view(&event(action), &Reader::default());
            let text = serde_json::to_string(&other.changes).unwrap();
            assert!(!text.contains("Fulano"), "{action}: {text}");
            assert!(text.contains(FREE_TEXT_MASK), "{action}: {text}");
            let own = event_view(
                &event(action),
                &Reader {
                    actor: author,
                    ..Reader::default()
                },
            );
            let text = serde_json::to_string(&own.changes).unwrap();
            assert!(
                text.contains("Reajuste pedido por Fulano"),
                "{action}: {text}"
            );
            let admin = event_view(
                &event(action),
                &Reader {
                    full: true,
                    ..Reader::default()
                },
            );
            let text = serde_json::to_string(&admin.changes).unwrap();
            assert!(text.contains("Pedido de Fulano"), "{action}: {text}");
        }
    }

    /// Issue 21 (decisão 0019): motivo de devolução e de desaprovação e o e-mail de quem
    /// confere, devolve, aprova ou desaprova seguem as regras R12 e R13 da decisão 0018.
    #[test]
    fn review_reasons_and_authors_are_masked() {
        let author = Uuid::from_u128(9);
        let event = |action: &str| {
            StoredAuditEvent {
            sequence: 7,
            id: Uuid::nil(),
            recorded_at: Utc::now(),
            occurred_at: Utc::now(),
            actor_id: Some(author),
            actor_email: Some("aprovador@example.test".into()),
            origin: "web".into(),
            scope_id: None,
            entity_type: "budget_revision".into(),
            entity_id: None,
            entity_version: Some(4),
            previous_version: Some(3),
            action: action.into(),
            reason: String::new(),
            before: None,
            after: Some(r#"{"motivo_devolucao":"Pedido de Fulano para rever","motivo_desaprovacao":"Erro apontado por Fulano"}"#.into()),
            hash: vec![0xcd; 32],
        }
        };
        for (action, role) in [
            ("budget_revision_finalized", "Conferente do orçamento"),
            (
                "budget_revision_returned",
                "Conferente ou aprovador do orçamento",
            ),
            ("budget_revision_approval_signed", "Aprovador do orçamento"),
            ("budget_revision_approved", "Aprovador do orçamento"),
            ("budget_revision_unapproved", "Aprovador do orçamento"),
        ] {
            let other = event_view(&event(action), &Reader::default());
            let text = serde_json::to_string(&other).unwrap();
            assert!(!text.contains("aprovador@example.test"), "{action}: {text}");
            assert!(text.contains(role), "{action}: {text}");
            let own = event_view(
                &event(action),
                &Reader {
                    actor: author,
                    ..Reader::default()
                },
            );
            assert!(
                serde_json::to_string(&own)
                    .unwrap()
                    .contains("aprovador@example.test"),
                "{action}"
            );
        }
        for action in ["budget_revision_returned", "budget_revision_unapproved"] {
            let other = event_view(&event(action), &Reader::default());
            let text = serde_json::to_string(&other.changes).unwrap();
            assert!(!text.contains("Fulano"), "{action}: {text}");
            assert!(text.contains(FREE_TEXT_MASK), "{action}: {text}");
            let admin = event_view(
                &event(action),
                &Reader {
                    full: true,
                    ..Reader::default()
                },
            );
            let text = serde_json::to_string(&admin.changes).unwrap();
            assert!(text.contains("Pedido de Fulano"), "{action}: {text}");
        }
    }

    /// Ações gravadas pelo código: as que aparecem como literal logo depois de
    /// `AuditDraft::new(`, `audit(` ou `.action = ` nos arquivos que não são de teste, e os
    /// literais de `audit(if ...)` e `audit(match ...)` no primeiro argumento. Ação montada
    /// de outra forma (variável, função) não é levantada aqui e fica coberta só pela
    /// conferência na gravação.
    fn audited_in_code() -> BTreeSet<String> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.to_string_lossy().contains("test")
                {
                    out.push(path);
                }
            }
        }
        let mut files = vec![];
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut found = BTreeSet::new();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for marker in ["AuditDraft::new(", "audit(", ".action = "] {
                for (at, _) in text.match_indices(marker) {
                    let rest = text[at + marker.len()..].trim_start();
                    let literal = |action: &str| {
                        action.contains('_')
                            && action.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                    };
                    if let Some(body) = rest.strip_prefix('"')
                        && let Some(end) = body.find('"')
                    {
                        let action = &body[..end];
                        if literal(action) {
                            found.insert(action.to_owned());
                        }
                    } else if marker == "audit("
                        && (rest.starts_with("if ") || rest.starts_with("match "))
                    {
                        // Ação escolhida por `if` ou `match` dentro da chamada: todos os
                        // literais do primeiro argumento (revisão 023, m).
                        // Só o primeiro argumento: os seguintes são entidade e chaves.
                        let (mut depth, mut braces) = (1usize, 0usize);
                        let mut end = rest.len();
                        for (i, c) in rest.char_indices() {
                            match c {
                                '(' => depth += 1,
                                '{' => braces += 1,
                                '}' => braces = braces.saturating_sub(1),
                                ',' if depth == 1 && braces == 0 => {
                                    end = i;
                                    break;
                                }
                                ')' => {
                                    depth -= 1;
                                    if depth == 0 {
                                        end = i;
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                        for (n, part) in rest[..end].split('"').enumerate() {
                            if n % 2 == 1 && literal(part) {
                                found.insert(part.to_owned());
                            }
                        }
                    }
                }
            }
        }
        found
    }

    /// Revisões 021-fix I-A e 022 I6: toda ação auditada do código tem rótulo e, nas
    /// famílias de orçamento e cotação, regra de autoria; falha quando surge ação nova sem
    /// classificação.
    #[test]
    fn every_audited_action_in_the_code_is_classified() {
        let found = audited_in_code();
        assert!(found.len() > 100, "{}", found.len());
        for action in [
            "quotation_declined",
            "quotation_selection_approved",
            "budget_revision_finalized",
            "contract_manager_designated",
        ] {
            assert!(found.contains(action), "levantamento não achou {action}");
        }
        let missing: Vec<&String> = found
            .iter()
            .filter(|a| a.as_str() != "x_y" && !classified(a))
            .collect();
        assert!(missing.is_empty(), "ações sem classificação: {missing:?}");
        for (action, label) in ACTION_LABELS {
            assert!(classified(action), "{action}");
            assert!(!label.is_empty() && !label.contains('_'), "{action}");
        }
        assert!(!classified("quotation_nova_acao"));
        assert!(!classified("budget_nova_acao"));
    }

    fn quotation_event(action: &str, author: Uuid, reason: &str, after: &str) -> StoredAuditEvent {
        StoredAuditEvent {
            sequence: 9,
            id: Uuid::nil(),
            recorded_at: Utc::now(),
            occurred_at: Utc::now(),
            actor_id: Some(author),
            actor_email: Some("fornecedor@exemplo.test".into()),
            origin: "web".into(),
            scope_id: None,
            entity_type: "quotation_request".into(),
            entity_id: None,
            entity_version: Some(2),
            previous_version: Some(1),
            action: action.into(),
            reason: reason.into(),
            before: None,
            after: Some(after.into()),
            hash: vec![0xcd; 32],
        }
    }

    /// Revisão 022, I6: eventos de cotação com rótulo, função no lugar do e-mail, motivo
    /// oculto a quem não registrou e nenhum identificador interno ou código.
    #[test]
    fn quotation_events_are_labeled_and_masked() {
        let author = Uuid::from_u128(11);
        let after = r#"{"convite":"3f2a0e8e-6c1b-4f0e-9d3a-2b1c0d9e8f7a","fornecedor":"Fornecedor Fictício B","metodo":"highest_quoted","criterios_escolha":"price,deadline","total_escolhido":"1234.5","precos_internos_ocultos":true,"resumo_quadro":"ab"}"#;
        for (action, role) in [
            ("quotation_declined", "Quem responde pelo fornecedor"),
            (
                "quotation_proposal_submitted",
                "Quem responde pelo fornecedor",
            ),
            (
                "quotation_selection_approved",
                "Aprovador da escolha de fornecedor",
            ),
            (
                "quotation_selection_rejected",
                "Aprovador da escolha de fornecedor",
            ),
            ("quotation_cancelled", "Quem conduz a cotação"),
            ("quotation_equalized", "Quem conduz a cotação"),
        ] {
            let event = quotation_event(action, author, "Sem equipe por causa de Fulano", after);
            let view = event_view(&event, &Reader::default());
            assert_ne!(view.action_label, FALLBACK_LABEL, "{action}");
            assert_eq!(view.entity_label, "Cotação", "{action}");
            assert_eq!(view.author, role, "{action}");
            assert_eq!(view.reason, FREE_TEXT_MASK, "{action}");
            let text = serde_json::to_string(&view.changes).unwrap();
            for hidden in [
                "fornecedor@",
                "3f2a0e8e",
                "highest_quoted",
                "price,deadline",
                "_",
            ] {
                let labels: String = view.changes.iter().map(|c| c.label.clone()).collect();
                assert!(
                    !labels.contains(hidden) || hidden != "_",
                    "{action}: {labels}"
                );
                if hidden != "_" {
                    assert!(!text.contains(hidden), "{action}: {hidden} em {text}");
                }
            }
            assert!(
                text.contains("Maior preço cotado") || text.contains("Maior"),
                "{text}"
            );
            assert!(text.contains("Preço"), "{text}");
            assert!(text.contains("R$ 1.234,50"), "{text}");
            assert!(text.contains("Fornecedor Fictício B"), "{text}");
            let own = event_view(
                &event,
                &Reader {
                    actor: author,
                    ..Reader::default()
                },
            );
            assert_eq!(own.reason, "Sem equipe por causa de Fulano");
            assert_eq!(own.author, "fornecedor@exemplo.test");
            let admin = event_view(
                &event,
                &Reader {
                    full: true,
                    ..Reader::default()
                },
            );
            assert_eq!(admin.reason, "Sem equipe por causa de Fulano");
        }
    }

    /// Revisão 021-fix, I-A: a confirmação de desaprovação segue a regra das demais.
    #[test]
    fn unapproval_signature_hides_email_and_reason() {
        let author = Uuid::from_u128(12);
        let mut event = quotation_event(
            "budget_revision_unapproval_signed",
            author,
            "",
            r#"{"motivo_desaprovacao":"Erro apontado por Fulano","confirmacoes_exigidas":2}"#,
        );
        event.entity_type = "budget_revision".into();
        let view = event_view(&event, &Reader::default());
        assert_eq!(
            view.action_label,
            "Desaprovação da revisão do orçamento pedida ou confirmada"
        );
        assert_eq!(view.author, "Aprovador do orçamento");
        let text = serde_json::to_string(&view.changes).unwrap();
        assert!(!text.contains("Fulano"), "{text}");
        assert!(text.contains("Confirmações exigidas"), "{text}");
    }

    /// Revisão 022, M6: título e arquivo de documento de proposta ficam ocultos.
    #[test]
    fn proposal_document_titles_are_masked() {
        let author = Uuid::from_u128(13);
        let mut event = quotation_event(
            "document_upload_started",
            author,
            "",
            r#"{"titulo":"Proposta Fornecedor B R$ 1,2 mi","arquivo":"b.pdf","documento_de_proposta":true}"#,
        );
        event.entity_type = "document_upload".into();
        let text = serde_json::to_string(&event_view(&event, &Reader::default()).changes).unwrap();
        assert!(
            !text.contains("1,2 mi") && !text.contains("b.pdf"),
            "{text}"
        );
        let own = event_view(
            &event,
            &Reader {
                actor: author,
                ..Reader::default()
            },
        );
        assert!(
            serde_json::to_string(&own.changes)
                .unwrap()
                .contains("1,2 mi")
        );
    }

    /// Revisão 023-fix, m5: conflito de envio e registro de assinatura levam o título na
    /// chave "documento"; marcado como proposta, ele também é escondido.
    #[test]
    fn proposal_document_title_is_masked_in_conflict_and_signature() {
        let author = Uuid::from_u128(14);
        for (action, entity) in [
            ("document_upload_conflict", "document_upload"),
            ("document_signature_recorded", "document_signature"),
        ] {
            let mut event = quotation_event(
                action,
                author,
                "",
                r#"{"documento":"Proposta Fornecedor B R$ 1,2 mi","documento_de_proposta":true}"#,
            );
            event.entity_type = entity.into();
            let text =
                serde_json::to_string(&event_view(&event, &Reader::default()).changes).unwrap();
            assert!(!text.contains("1,2 mi"), "{action}: {text}");
            let mut plain = quotation_event(
                action,
                author,
                "",
                r#"{"documento":"Contrato fictício assinado"}"#,
            );
            plain.entity_type = entity.into();
            let text =
                serde_json::to_string(&event_view(&plain, &Reader::default()).changes).unwrap();
            assert!(
                text.contains("Contrato fictício assinado"),
                "{action}: {text}"
            );
        }
    }
}
