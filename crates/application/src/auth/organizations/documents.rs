//! Documentos, anexos e versões imutáveis (ORC10, BR10, BR20).
//!
//! - toda leitura e mutação revalida sessão, empresa ativa, vínculo e o direito exato
//!   na obra, contrato ou orçamento (consultar para ler, anexar documentos para enviar);
//! - o arquivo entra em quarentena; só vira versão depois da inspeção de estrutura,
//!   da verificação de segurança e da revalidação do direito do autor;
//! - envio recusado ou em quarentena nunca tem versão, logo nenhum endereço o entrega;
//! - download por endereço temporário assinado, preso à sessão, à empresa e à versão,
//!   com direito conferido de novo e hash do arquivo conferido antes de enviar bytes;
//! - PDF é entregue sempre como cópia segura regravada no servidor por lista de
//!   permissão ([`crate::pdf_copy`], decisão 0007); o original fica guardado, com hash
//!   registrado, sem nenhuma rota de entrega.
use super::*;
use crate::files::{DocumentFiles, Received, Receiving, ScanOutcome, StoreError};
use crate::jobs::backoff_seconds;
use canteiro_contracts::documents::*;
use canteiro_domain::{
    access::AccessAction,
    documents::{
        self as rules, DocumentCategory, DocumentName, MediaFormat, Rejection, SignatureKind,
        UploadStatus,
    },
};
use canteiro_pdf::copy::Removed;
use canteiro_pdf::sandbox::Failure;
use canteiro_persistence::documents::{
    DocumentJobs, InspectionSlots, NewDocument, NewSignature, NewUpload, NewVersion, PdfQuotas,
    PdfUsage, ReceivedContent, SlotGrant, StoredDocument, StoredSignature, StoredUpload,
    StoredVersion,
};
use chrono::Datelike;
use sha2::{Digest, Sha256};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration as StdDuration;

/// Prazo para transferir o arquivo de um envio aberto.
pub const UPLOAD_SECONDS: i32 = 30 * 60;
/// Reserva de uma transferência em andamento.
pub const RECEIVE_SECONDS: i32 = 10 * 60;
/// Validade de um endereço de download.
pub const LINK_SECONDS: i64 = 120;
/// Envios em andamento por pessoa e empresa.
pub const MAX_OPEN_UPLOADS: i64 = 20;
/// Tentativas de verificação antes de recusar por verificador indisponível.
pub const SCAN_ATTEMPTS: i32 = 20;
const DOCUMENT: &str = "document";
const UPLOAD: &str = "document_upload";
const SIGNATURE: &str = "document_signature";
const LINK_DOMAIN: &str = "document-link-v1";
/// Prazo de uma inspeção (cópia segura, conferência da cópia no servidor, verificação da
/// cópia e verificação de segurança). Passado o prazo, a inspeção é adiada (quarentena
/// com nova tentativa) e o leitor isolado de PDF é morto. Os dois filhos do leitor (cópia
/// e conferência) dividem um único prazo de 25 s (revisão 010-fix6, m8), e este prazo
/// externo é maior que ele somado à conferência da cópia no servidor e à verificação de
/// segurança: quando ele vence, o tempo foi do servidor, e o adiamento conta como falha
/// do servidor, não contra o arquivo (revisões 010-fix4, m5, e 010-fix5, m4).
pub const INSPECTION_SECONDS: u64 = 60;
/// Espera máxima por uma vaga de inspeção na conclusão do envio. Sem vaga, a inspeção é
/// adiada sem contar como tentativa.
pub const INSPECTION_QUEUE_SECONDS: u64 = 5;
/// Espera por vaga no serviço de tarefas, que inspeciona um envio de cada vez: vaga da
/// empresa ocupada adia este envio e passa ao próximo, de outra empresa.
pub const JOB_QUEUE_SECONDS: u64 = 1;
/// Renovação das vagas de inspeção da empresa e da pessoa enquanto a inspeção corre. O
/// prazo de cada vaga é fixo no banco (90 s): processo que cai no meio da inspeção não
/// prende a empresa nem a pessoa além disso (revisão 010-fix5, m4).
#[cfg(not(test))]
const SLOT_RENEW_SECONDS: u64 = 30;
/// Nos testes, renovação a cada segundo, para observar sem esperar.
#[cfg(test)]
const SLOT_RENEW_SECONDS: u64 = 1;
/// Primeira espera depois de falha do servidor ou do leitor isolado (sem contar tentativa
/// contra o arquivo); triplica a cada volta: 5, 15 e 45 minutos.
const SERVER_RETRY_SECONDS: i32 = 300;
/// Voltas por falha do servidor antes de suspender o envio (revisão 010-fix5, I1).
/// Suspenso, o envio continua em quarentena, sai da inspeção e conta nos envios em
/// andamento da pessoa; só volta por comando do operador (`canteiro-jobs
/// --retomar-suspensos`), pode ser descartado pela pessoa e é encerrado no fim de
/// [`HOLD_SECONDS`] (revisão 010-fix6, I1).
pub const SERVER_RETRIES: i32 = 3;
/// Prazo fixo da suspensão, contado da primeira suspensão: 7 dias. Valor do produto a
/// confirmar (docs/decisoes/0007-copia-segura-pdf.md).
pub const HOLD_SECONDS: i32 = 7 * 86_400;
/// Inspeções que não terminaram no prazo antes de recusar o envio como impossível de
/// verificar. Só prazo (e memória, que recusa na hora) contam contra o arquivo.
pub const INSPECTION_ATTEMPTS: i32 = 3;
/// Envios de PDF iniciados por pessoa na mesma empresa em uma hora (revisão 010-fix4,
/// I1). Valor do produto a confirmar (docs/decisoes/0007-copia-segura-pdf.md).
pub const PDF_UPLOADS_PER_PERSON_HOUR: i64 = 30;
/// Envios de PDF iniciados pela empresa em uma hora.
pub const PDF_UPLOADS_PER_COMPANY_HOUR: i64 = 120;
/// Envios de PDF iniciados pela pessoa em uma hora, somando todas as empresas (revisão
/// 010-fix5, I3). Valor do produto a confirmar.
pub const PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR: i64 = 60;

/// Espera antes da volta `failures` (a partir de 1) depois de falha do servidor.
/// Envio de documento de proposta de fornecedor: o histórico esconde título e arquivo em
/// todos os eventos do envio, não só no aceito (revisão 022-fix, m3).
async fn proposal_upload(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    upload: &StoredUpload,
) -> Result<bool, AuthError> {
    if upload.category.as_deref() == Some("proposta") {
        return Ok(true);
    }
    match upload.document_id {
        Some(d) => Ok(tx
            .document(tenant, d, false)
            .await?
            .is_some_and(|x| x.category == "proposta")),
        None => Ok(false),
    }
}

fn server_retry_seconds(failures: i32) -> i32 {
    let exponent = failures.saturating_sub(1).clamp(0, 4) as u32;
    SERVER_RETRY_SECONDS.saturating_mul(3_i32.pow(exponent))
}

fn storage_unavailable() -> AuthError {
    AuthError::new(
        AuthErrorKind::Unavailable,
        "document_storage_unavailable",
        "O armazenamento de arquivos não está disponível agora. Nada foi registrado; tente novamente mais tarde.",
    )
}
fn attach_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "document_attach_denied",
        "Seu acesso nesta obra, contrato ou orçamento não permite anexar documentos. Peça ao administrador da empresa o ato Anexar documentos.",
    )
}
/// Mesma resposta para inexistente, de outra empresa ou sem direito de consulta.
fn unavailable_document() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "document_unavailable",
        "Este documento ou arquivo não está disponível para seu acesso. Atualize a lista de documentos.",
    )
}
fn link_expired() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "document_link_expired",
        "O endereço de download venceu. Volte à lista de documentos e peça o download novamente.",
    )
}
fn not_waiting() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "upload_not_waiting",
        "Este envio não aguarda mais arquivo. Confira a situação na lista de envios e, se precisar, inicie um novo envio.",
    )
}
/// Descarte pedido para envio que deixou de estar suspenso (retomado pela operação,
/// descartado em outra aba ou encerrado no prazo) ou que nunca esteve.
fn not_held() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "upload_not_waiting",
        "Este envio não está com a inspeção suspensa, então não pode ser descartado por aqui. Ele pode ter sido retomado pela equipe de operação, descartado em outra aba ou encerrado. Confira a situação atual na lista de envios.",
    )
}
fn interrupted() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "document_interrupted",
        "A transferência foi interrompida antes do fim. Nada foi registrado; envie o arquivo novamente pelo mesmo envio.",
    )
}
fn withdrawn() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "document_withdrawn",
        "Este documento foi retirado. Ele continua disponível para consulta, mas não recebe novas versões nem assinaturas.",
    )
}
fn integrity_failed() -> AuthError {
    AuthError::new(
        AuthErrorKind::Unavailable,
        "document_integrity",
        "O arquivo armazenado não confere com o registro. O download foi bloqueado e o fato ficou no histórico; avise o administrador da empresa.",
    )
}
fn legacy_pdf() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "document_copy_missing",
        "Esta versão em PDF foi registrada antes da conversão para cópia segura e não pode ser baixada. Envie o arquivo de novo como nova versão; ele será convertido automaticamente.",
    )
}

fn rejection_error(rejection: Rejection) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "document_rejected",
        rejection.message(),
    )
}

fn text(value: &str, min: usize, max: usize, message: &'static str) -> Result<String, AuthError> {
    let value = value.trim();
    let count = value.chars().count();
    if !(min..=max).contains(&count) || value.chars().any(char::is_control) {
        return Err(invalid(message));
    }
    Ok(value.to_owned())
}

fn brasilia(value: DateTime<Utc>) -> String {
    value
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .format("%d/%m/%Y %H:%M")
        .to_string()
}

/// Momento "a partir de", arredondado para o minuto seguinte quando tem segundos: quem
/// tenta no minuto mostrado já é aceito (revisão 010-fix6, m3).
fn brasilia_from(value: DateTime<Utc>) -> String {
    use chrono::{DurationRound, TimeDelta};
    let minute = TimeDelta::minutes(1);
    let floor = value.duration_trunc(minute).unwrap_or(value);
    brasilia(if floor < value { floor + minute } else { floor })
}

fn media_label(mime: &str) -> &'static str {
    MediaFormat::from_mime(mime).map_or("Arquivo", MediaFormat::label)
}

fn category_label(value: &str) -> &'static str {
    DocumentCategory::parse(value).map_or("Outro", DocumentCategory::label)
}

fn size_label(bytes: i64) -> String {
    rules::format_size(u64::try_from(bytes).unwrap_or_default())
}

fn upload_url(id: Uuid) -> String {
    format!("/api/documentos/envios/{id}/conteudo")
}

/// Envio exibido à própria pessoa, com explicação do que fazer.
fn upload_view(upload: &StoredUpload) -> UploadView {
    let status = UploadStatus::parse(&upload.status).unwrap_or(UploadStatus::Expired);
    let rejection = upload.rejection.as_deref().and_then(Rejection::parse);
    let explanation = match status {
        UploadStatus::Open => "Aguardando o arquivo. Se a transferência foi interrompida, envie o arquivo novamente por este envio.".to_owned(),
        UploadStatus::Receiving => "Recebendo o arquivo.".to_owned(),
        // Revisão 010-fix6 (m4): o texto diz só o que o servidor garante.
        UploadStatus::Quarantined if upload.inspection_held => format!(
            "A inspeção deste arquivo está suspensa porque o leitor de PDF do servidor falhou repetidamente com ele. Ele continua em quarentena e não pode ser aberto nem baixado. A inspeção só recomeça se a equipe de operação a retomar; sem isso, o envio é encerrado sem registrar o arquivo a partir de {}, na próxima verificação automática depois dessa data. Este envio conta no seu limite de envios em andamento. Se precisar do documento, descarte este envio, gere o PDF de novo no programa de origem e envie em outro envio.",
            upload
                .inspection_hold_deadline
                .map_or_else(|| "7 dias da suspensão".to_owned(), brasilia_from)
        ),
        UploadStatus::Quarantined => "Arquivo em quarentena aguardando a verificação de segurança. Ele não pode ser aberto nem baixado até ser aprovado; uma nova verificação é feita automaticamente.".to_owned(),
        UploadStatus::Accepted => {
            let mut text = format!(
                "Arquivo aprovado e registrado como versão {}.",
                upload.version_number.unwrap_or(1)
            );
            if upload.media_type.as_deref() == Some(MediaFormat::Pdf.mime()) {
                text.push(' ');
                text.push_str(rules::PDF_COPY_NOTICE);
            }
            text
        }
        UploadStatus::Rejected => rejection
            .map_or("Arquivo não aceito.", Rejection::message)
            .to_owned(),
        UploadStatus::Conflict => "Outra versão foi registrada depois que você começou este envio. Compare com a versão atual e escolha registrar o seu arquivo como nova versão ou descartar o envio.".to_owned(),
        // Suspenso que chegou ao fim do prazo (revisão 010-fix6, I1): o arquivo foi recebido,
        // mas não pôde ser inspecionado. Não é recusa por defeito.
        UploadStatus::Expired if upload.sha256.is_some() => "Não foi possível inspecionar este arquivo: o leitor de PDF do servidor falhou repetidamente com ele e a inspeção ficou suspensa até o fim do prazo. O arquivo não foi considerado defeituoso, não foi registrado e foi apagado da quarentena. Envie o arquivo de novo; se a falha se repetir, gere o PDF outra vez no programa de origem.".to_owned(),
        UploadStatus::Expired => "O prazo para enviar o arquivo terminou sem transferência completa. Inicie um novo envio.".to_owned(),
        UploadStatus::Abandoned => "Envio descartado. Nada foi registrado.".to_owned(),
    };
    UploadView {
        id: upload.id.to_string(),
        title: upload
            .title
            .clone()
            .unwrap_or_else(|| "Nova versão de documento".into()),
        file_name: upload.original_name.clone(),
        size_label: size_label(upload.declared_size),
        status: status.as_str().into(),
        status_label: status.label().into(),
        explanation,
        rejection: rejection.map(|r| r.as_str().to_owned()),
        document_id: upload.document_id.map(|d| d.to_string()),
        version_number: upload.version_number,
        created_at: brasilia(upload.created_at),
        conflict: status == UploadStatus::Conflict,
        awaiting_file: status == UploadStatus::Open && !upload.past_deadline,
        discardable: status == UploadStatus::Quarantined && upload.inspection_held,
    }
}

fn document_summary(doc: &StoredDocument) -> DocumentSummary {
    let active = doc.status == "active";
    DocumentSummary {
        id: doc.id.to_string(),
        title: doc.title.clone(),
        category_label: category_label(&doc.category).into(),
        active,
        status_label: if active { "Vigente" } else { "Retirado" }.into(),
        current_number: doc.current_number,
        current_version_id: doc.current_version_id.to_string(),
        media_label: media_label(&doc.current_media_type).into(),
        size_label: size_label(doc.current_size),
        updated_at: brasilia(doc.updated_at),
        version: doc.version,
    }
}

fn version_view(version: &StoredVersion) -> VersionView {
    VersionView {
        id: version.id.to_string(),
        number: version.number,
        sha256: rules::hex(&version.sha256),
        served_sha256: version.served_sha256.as_deref().map(rules::hex),
        downloadable: deliverable(version).is_some(),
        size_label: size_label(version.served_size.unwrap_or(version.size_bytes)),
        media_label: media_label(&version.media_type).into(),
        original_name: version.original_name.clone(),
        description: version.description.clone(),
        author: version
            .author_email
            .clone()
            .unwrap_or_else(|| "Pessoa sem acesso atual".into()),
        received_at: brasilia(version.received_at),
        accepted_at: brasilia(version.accepted_at),
        active: version.id == version.current_version_id,
        previewable: MediaFormat::from_mime(&version.media_type)
            .is_some_and(MediaFormat::previewable),
    }
}

fn location_unclean() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "document_location_unclean",
        "Esta imagem não pôde ser preparada sem os dados de localização e não é entregue a quem só consulta. Peça a quem envia arquivos neste local que envie a imagem de novo, exportada em PNG ou JPEG comum, como novo documento.",
    )
}

/// Arquivo entregue de uma versão: a cópia segura do PDF ou a própria imagem. PDF
/// registrado antes da cópia segura não tem entrega.
fn deliverable(version: &StoredVersion) -> Option<(&str, &[u8])> {
    match (
        version.served_storage_key.as_deref(),
        version.served_sha256.as_deref(),
    ) {
        (Some(key), Some(sha)) => Some((key, sha)),
        _ if version.media_type == MediaFormat::Pdf.mime() => None,
        _ => Some((&version.storage_key, &version.sha256)),
    }
}

fn signature_view(signature: &StoredSignature, active: Uuid) -> SignatureView {
    SignatureView {
        id: signature.id.to_string(),
        version_number: signature.version_number,
        version_id: signature.version_id.to_string(),
        sha256: rules::hex(&signature.version_sha256),
        kind_label: SignatureKind::parse(&signature.kind)
            .map_or("Assinatura externa", SignatureKind::label)
            .into(),
        signer_name: signature.signer_name.clone(),
        signer_role: signature.signer_role.clone(),
        signed_at: signature
            .signed_at
            .with_timezone(&chrono_tz::America::Sao_Paulo)
            .format("%d/%m/%Y")
            .to_string(),
        recorded_by: signature
            .recorder_email
            .clone()
            .unwrap_or_else(|| "Pessoa sem acesso atual".into()),
        recorded_at: brasilia(signature.recorded_at),
        applies_to_active: rules::signature_applies(signature.version_id, active),
        verification_label: "Não verificada pelo sistema: registro informado por quem anexou."
            .into(),
    }
}

/// Confere a empresa ativa da sessão e o vínculo atual.
async fn checked_context(
    tx: &mut AuthTransaction,
    actor: &Actor,
    context: &DocumentsContext,
) -> Result<(StoredOrganization, StoredMember), AuthError> {
    let tenant = id(&context.organization_id)?;
    let selection = tx.org_selection(actor.session).await?;
    if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
        return Err(context_changed());
    }
    authorize(tx, actor, tenant).await
}

async fn require(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    action: AccessAction,
) -> Result<(), AuthError> {
    let now = tx.now().await?;
    if access::permitted(tx, tenant, actor, scope, action, now).await? {
        Ok(())
    } else if action == AccessAction::View {
        Err(unavailable_document())
    } else if access::permitted(tx, tenant, actor, scope, AccessAction::View, now).await? {
        Err(attach_denied())
    } else {
        Err(unavailable_document())
    }
}

/// Documento da empresa visível à pessoa (direito de consulta na referência).
async fn visible_document(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    document: Uuid,
    lock: bool,
) -> Result<StoredDocument, AuthError> {
    let doc = tx
        .document(tenant, document, lock)
        .await?
        .ok_or_else(unavailable_document)?;
    require(tx, tenant, actor, doc.scope_id, AccessAction::View).await?;
    Ok(doc)
}

async fn documents_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    scope: Option<Uuid>,
    document: Option<Uuid>,
    storage_ready: bool,
) -> Result<DocumentsState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = DocumentsState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        scopes: vec![],
        selected_scope: None,
        documents: vec![],
        detail: None,
        uploads: vec![],
        categories: DocumentCategory::ALL
            .iter()
            .map(|c| Choice {
                value: c.as_str().into(),
                label: c.label().into(),
            })
            .collect(),
        signature_kinds: SignatureKind::ALL
            .iter()
            .map(|k| Choice {
                value: k.as_str().into(),
                label: k.label().into(),
            })
            .collect(),
        max_bytes: rules::MAX_DOCUMENT_BYTES,
        limits_text: format!(
            "PDF, PNG ou JPEG com até {}. O tipo é conferido pelo conteúdo, não pelo nome. PDF é guardado como cópia segura, só com as páginas: scripts, anexos, formulários, ligações e comentários são retirados, e assinaturas digitais embutidas não valem na cópia.",
            rules::format_size(rules::MAX_DOCUMENT_BYTES)
        ),
        storage_ready,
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
    let now = tx.now().await?;
    let scopes = access::document_scopes(tx, tenant, actor.id, now).await?;
    let readable: Vec<Uuid> = scopes.iter().map(|s| s.0).collect();
    state.scopes = scopes
        .into_iter()
        .map(|(id, label, can_attach)| ScopeOption {
            id: id.to_string(),
            label,
            can_attach,
        })
        .collect();
    let detail = match document {
        Some(document) => match tx.document(tenant, document, false).await? {
            Some(doc) if readable.contains(&doc.scope_id) => Some(doc),
            _ => None,
        },
        None => None,
    };
    let selected = detail
        .as_ref()
        .map(|d| d.scope_id)
        .or(scope.filter(|s| readable.contains(s)))
        .or_else(|| readable.first().copied());
    if let Some(selected) = selected {
        state.selected_scope = Some(selected.to_string());
        state.documents = tx
            .documents_in_scope(tenant, selected, 200)
            .await?
            .iter()
            .map(document_summary)
            .collect();
    }
    if let Some(doc) = detail {
        let versions = tx.document_versions(tenant, doc.id).await?;
        let signatures = tx.document_signatures(tenant, doc.id).await?;
        state.detail = Some(DocumentDetail {
            summary: document_summary(&doc),
            withdrawn_reason: doc.withdrawn_reason.clone(),
            versions: versions.iter().map(version_view).collect(),
            signatures: signatures
                .iter()
                .map(|s| signature_view(s, doc.current_version_id))
                .collect(),
        });
    }
    // O envio suspenso da própria pessoa aparece mesmo sem acesso de consulta à
    // referência, para que ela possa descartá-lo (revisão 010-fix7, m5).
    state.uploads = tx
        .document_uploads_by(tenant, actor.id, None, 20)
        .await?
        .iter()
        .filter(|u| {
            readable.contains(&u.scope_id) || (u.status == "quarantined" && u.inspection_held)
        })
        .map(upload_view)
        .collect();
    Ok(state)
}

/// Quem decidiu: a própria pessoa (tela) ou o processo automático de verificação.
#[derive(Clone, Copy)]
enum Decider {
    Person(Uuid),
    Job,
}

/// Resultado da decisão sobre um arquivo recebido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    /// `copied`: PDF entregue como cópia segura.
    Accepted {
        number: i32,
        copied: bool,
    },
    Rejected(Rejection),
    Quarantined,
    Conflict,
    /// Envio suspenso encerrado no fim do prazo sem inspeção (revisão 010-fix6, I1).
    Expired,
}

async fn audit(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    decider: Decider,
    draft: AuditDraft,
) -> Result<i64, AuthError> {
    match decider {
        Decider::Person(actor) => protection::record(tx, tenant, actor, draft).await,
        Decider::Job => protection::record_job(tx, tenant, draft).await,
    }
}

/// Pontos de falha e pausa usados só pelos testes deste módulo, para provocar a falha
/// depois da promoção do arquivo e transferências sobrepostas de forma determinística.
#[cfg(test)]
pub(crate) mod faults {
    use std::{
        collections::{HashMap, HashSet},
        sync::{Arc, Mutex, OnceLock},
    };
    use tokio::sync::Notify;
    use uuid::Uuid;

    type Pause = (Arc<Notify>, Arc<Notify>);
    fn failures() -> &'static Mutex<HashSet<(Uuid, &'static str)>> {
        static F: OnceLock<Mutex<HashSet<(Uuid, &'static str)>>> = OnceLock::new();
        F.get_or_init(Default::default)
    }
    fn pauses() -> &'static Mutex<HashMap<Uuid, Pause>> {
        static P: OnceLock<Mutex<HashMap<Uuid, Pause>>> = OnceLock::new();
        P.get_or_init(Default::default)
    }
    /// Próxima passagem do envio pelo ponto informado falha uma vez.
    pub(crate) fn arm(upload: Uuid, point: &'static str) {
        failures().lock().unwrap().insert((upload, point));
    }
    pub(crate) fn fails(upload: Uuid, point: &'static str) -> bool {
        failures().lock().unwrap().remove(&(upload, point))
    }
    /// Próxima promoção do envio para antes de começar até `proceed`.
    pub(crate) fn pause(upload: Uuid) -> Pause {
        let pair = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        pauses().lock().unwrap().insert(upload, pair.clone());
        pair
    }
    pub(crate) async fn wait(upload: Uuid) {
        let pair = pauses().lock().unwrap().remove(&upload);
        if let Some((reached, proceed)) = pair {
            reached.notify_one();
            proceed.notified().await;
        }
    }
    fn inspection_hold() -> &'static Mutex<Option<Pause>> {
        static H: OnceLock<Mutex<Option<Pause>>> = OnceLock::new();
        H.get_or_init(Default::default)
    }
    /// Próxima inspeção, de qualquer envio, para no início até `proceed`.
    pub(crate) fn hold_inspection() -> Pause {
        let pair = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        *inspection_hold().lock().unwrap() = Some(pair.clone());
        pair
    }
    pub(crate) async fn inspection_wait() {
        let pair = inspection_hold().lock().unwrap().take();
        if let Some((reached, proceed)) = pair {
            reached.notify_one();
            proceed.notified().await;
        }
    }
    fn slot_hold() -> &'static Mutex<Option<Pause>> {
        static H: OnceLock<Mutex<Option<Pause>>> = OnceLock::new();
        H.get_or_init(Default::default)
    }
    /// Próximo pedido de vaga para logo depois de o banco conceder a vaga, ainda dentro
    /// do pedido (revisão 010-fix5, m4): simula o pedido HTTP abandonado nesse ponto.
    pub(crate) fn hold_slot() -> Pause {
        let pair = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        *slot_hold().lock().unwrap() = Some(pair.clone());
        pair
    }
    pub(crate) async fn slot_wait() {
        let pair = slot_hold().lock().unwrap().take();
        if let Some((reached, proceed)) = pair {
            reached.notify_one();
            proceed.notified().await;
        }
    }
}

/// Decide o envio dentro da transação: recusa, quarentena, conflito ou nova versão.
/// O conteúdo aprovado é gravado no armazenamento definitivo a partir dos bytes
/// inspecionados (`bytes`), com o hash conferido de novo. A quarentena só é limpa pelo
/// chamador depois do commit: se algo falhar antes, o arquivo continua disponível para
/// nova decisão e o objeto já gravado é reaproveitado.
#[allow(clippy::too_many_arguments)]
async fn settle(
    tx: &mut AuthTransaction,
    files: &DocumentFiles,
    upload: &StoredUpload,
    tenant: Uuid,
    received: &Received,
    bytes: Option<&[u8]>,
    served: Option<&[u8]>,
    mut inspected: Result<MediaFormat, Rejection>,
    scan: ScanOutcome,
    postponed: Option<Postponed>,
    removed: Removed,
    decider: Decider,
) -> Result<Settled, AuthError> {
    #[cfg(test)]
    if faults::fails(upload.id, "settle") {
        return Err(AuthError::unavailable());
    }
    // Inspeção que não terminou: nova tentativa, com limite (revisão 010-fix3, m6). Prazo
    // conta contra o arquivo; falha do servidor tem limite de voltas próprio e, passado o
    // limite, o envio fica suspenso para a operação (revisão 010-fix5, I1).
    if let Some(why) = postponed {
        let attempts = upload
            .inspection_attempts
            .saturating_add(i32::from(why == Postponed::Deadline));
        let failures = match why {
            Postponed::Server(_) => upload.inspection_failures.saturating_add(1),
            // O leitor rodou até o prazo: o servidor responde; as falhas não são seguidas.
            Postponed::Deadline => 0,
            Postponed::Busy | Postponed::Queued => upload.inspection_failures,
        };
        if attempts >= INSPECTION_ATTEMPTS {
            inspected = Err(Rejection::Uninspectable);
        } else {
            let content = ReceivedContent {
                size: i64::try_from(received.size).map_err(|_| AuthError::unavailable())?,
                sha256: &received.sha256,
                media_type: inspected.ok().map(MediaFormat::mime),
            };
            let hold = matches!(why, Postponed::Server(_)) && failures > SERVER_RETRIES;
            let retry = match why {
                Postponed::Server(_) => server_retry_seconds(failures),
                Postponed::Busy | Postponed::Deadline => backoff_seconds(attempts.max(1)),
                // Na fila da própria pessoa: volta logo, sem crescer a espera.
                Postponed::Queued => backoff_seconds(1),
            };
            if !tx
                .document_upload_postpone(
                    tenant,
                    upload.id,
                    content,
                    retry,
                    attempts,
                    failures,
                    hold.then_some(HOLD_SECONDS),
                )
                .await?
            {
                return Err(not_waiting());
            }
            // Falha do servidor grava auditoria só na primeira volta e na suspensão, não a
            // cada volta; o alerta operacional é agregado ([`alert`]). Espera por vaga, da
            // própria pessoa (revisão 010-fix6, m5) ou da empresa (revisão 010-fix7, m4),
            // só é registrada quando o arquivo chega: uma linha por espera, não uma a cada
            // adiamento de 30 s.
            let recorded = match why {
                Postponed::Server(_) => failures == 1 || hold,
                Postponed::Deadline => true,
                Postponed::Busy | Postponed::Queued => upload.status == "receiving",
            };
            if recorded {
                let action = if hold {
                    "document_inspection_held"
                } else {
                    "document_quarantined"
                };
                let proposal = proposal_upload(tx, tenant, upload).await?;
                audit(
                    tx,
                    tenant,
                    decider,
                    AuditDraft::new(action, UPLOAD, Some(upload.id))
                        .scope(Some(upload.scope_id))
                        .after_if(proposal, "documento_de_proposta", true)
                        .after("arquivo", upload.original_name.clone())
                        .after("hash", rules::hex(&received.sha256))
                        .after("motivo", why.reason())
                        .after("tentativas_inspecao", attempts)
                        .after("falhas_servidor", failures),
                )
                .await?;
            }
            if hold {
                alert::raise(
                    "envio suspenso",
                    "Alerta operacional: um envio de PDF foi suspenso depois de falhas seguidas do leitor isolado. Ele só volta para a fila com canteiro-jobs --retomar-suspensos; sem isso, é encerrado em 7 dias sem registrar o arquivo.",
                    why.reason(),
                );
            }
            return Ok(Settled::Quarantined);
        }
    }
    let media = inspected.ok().map(MediaFormat::mime);
    let content = ReceivedContent {
        size: i64::try_from(received.size).map_err(|_| AuthError::unavailable())?,
        sha256: &received.sha256,
        media_type: media,
    };
    let mut verdict = inspected.map(|_| ());
    let mut scanner = None;
    if verdict.is_ok() {
        match scan {
            ScanOutcome::Infected => verdict = Err(Rejection::Malware),
            ScanOutcome::Clean { scanner: name } => scanner = Some(name),
            ScanOutcome::Unavailable => {
                let attempts = upload.scan_attempts.saturating_add(1);
                if attempts >= SCAN_ATTEMPTS {
                    verdict = Err(Rejection::ScanUnavailable);
                } else {
                    if !tx
                        .document_upload_quarantine(
                            tenant,
                            upload.id,
                            content,
                            backoff_seconds(attempts),
                            attempts,
                        )
                        .await?
                    {
                        return Err(not_waiting());
                    }
                    let proposal = proposal_upload(tx, tenant, upload).await?;
                    audit(
                        tx,
                        tenant,
                        decider,
                        AuditDraft::new("document_quarantined", UPLOAD, Some(upload.id))
                            .scope(Some(upload.scope_id))
                            .after_if(proposal, "documento_de_proposta", true)
                            .after("arquivo", upload.original_name.clone())
                            .after("hash", rules::hex(&received.sha256))
                            .after("tentativas", attempts),
                    )
                    .await?;
                    return Ok(Settled::Quarantined);
                }
            }
        }
    }
    // Direito do autor conferido de novo no momento da decisão.
    if verdict.is_ok() {
        let now = tx.now().await?;
        if !access::permitted(
            tx,
            tenant,
            upload.created_by,
            upload.scope_id,
            AccessAction::AttachDocument,
            now,
        )
        .await?
        {
            verdict = Err(Rejection::AccessRevoked);
        }
    }
    let target = match upload.document_id {
        Some(document) if verdict.is_ok() => Some(
            tx.document(tenant, document, true)
                .await?
                .ok_or_else(AuthError::unavailable)?,
        ),
        _ => None,
    };
    if let (Ok(()), Some(doc)) = (verdict, target.as_ref()) {
        let expected = upload.expected_document_version.unwrap_or_default();
        match rules::ensure_replacement(
            expected,
            doc.version,
            &doc.current_sha256,
            &received.sha256,
        ) {
            Err(rules::ReplacementError::Identical) => verdict = Err(Rejection::Identical),
            Err(rules::ReplacementError::Stale) => {
                if !tx
                    .document_upload_conflict(
                        tenant,
                        upload.id,
                        content,
                        scanner.unwrap_or("structural-1"),
                    )
                    .await?
                {
                    return Err(not_waiting());
                }
                // Revisão 023-fix, m5: o título do documento de proposta também é marcado.
                let proposal =
                    doc.category == "proposta" || proposal_upload(tx, tenant, upload).await?;
                audit(
                    tx,
                    tenant,
                    decider,
                    AuditDraft::new("document_upload_conflict", UPLOAD, Some(upload.id))
                        .scope(Some(upload.scope_id))
                        .after_if(proposal, "documento_de_proposta", true)
                        .after("documento", doc.title.clone())
                        .after("versao_esperada", expected)
                        .after("versao_atual", doc.version),
                )
                .await?;
                return Ok(Settled::Conflict);
            }
            Ok(()) if doc.status != "active" => {
                // Retirado depois do início do envio: a pessoa só pode descartar.
                if !tx
                    .document_upload_conflict(
                        tenant,
                        upload.id,
                        content,
                        scanner.unwrap_or("structural-1"),
                    )
                    .await?
                {
                    return Err(not_waiting());
                }
                return Ok(Settled::Conflict);
            }
            Ok(()) => {}
        }
    }
    if let Err(rejection) = verdict {
        if !tx
            .document_upload_reject(
                tenant,
                upload.id,
                rejection.as_str(),
                Some(content),
                scanner,
            )
            .await?
        {
            return Err(not_waiting());
        }
        let proposal = proposal_upload(tx, tenant, upload).await?;
        let sequence = audit(
            tx,
            tenant,
            decider,
            AuditDraft::new("document_upload_rejected", UPLOAD, Some(upload.id))
                .scope(Some(upload.scope_id))
                .after_if(proposal, "documento_de_proposta", true)
                .after("arquivo", upload.original_name.clone())
                .after("hash", rules::hex(&received.sha256))
                .after("motivo", rejection.message()),
        )
        .await?;
        if matches!(decider, Decider::Job) {
            protection::notify(tx, tenant, upload.created_by, "document_rejected", sequence)
                .await?;
        }
        return Ok(Settled::Rejected(rejection));
    }
    let scanner = scanner.ok_or_else(AuthError::unavailable)?;
    let media = media.ok_or_else(AuthError::unavailable)?;
    if !tx
        .document_upload_content(tenant, upload.id, content, scanner)
        .await?
    {
        return Err(not_waiting());
    }
    #[cfg(test)]
    faults::wait(upload.id).await;
    let key = files
        .store
        .promote(
            tenant,
            &received.sha256,
            bytes.ok_or_else(AuthError::unavailable)?,
        )
        .await
        .map_err(|_| storage_unavailable())?;
    // Cópia segura do PDF: gravada ao lado do original, endereçada pelo próprio hash.
    // O original não tem rota de entrega; a cópia é o arquivo baixado.
    let served = match (media == MediaFormat::Pdf.mime(), served) {
        (true, Some(copy)) => {
            let sha: [u8; 32] = Sha256::digest(copy).into();
            let key = files
                .store
                .promote(tenant, &sha, copy)
                .await
                .map_err(|_| storage_unavailable())?;
            let size = i64::try_from(copy.len()).map_err(|_| AuthError::unavailable())?;
            Some((sha, size, key))
        }
        (false, None) => None,
        _ => return Err(AuthError::unavailable()),
    };
    #[cfg(test)]
    if faults::fails(upload.id, "after_promote") {
        return Err(AuthError::unavailable());
    }
    let version_id = Uuid::new_v4();
    // Documento de proposta de fornecedor: o histórico esconde título e arquivo de quem não
    // é administrador com segundo fator nem autor (revisão 022, M6).
    let proposal_doc = target
        .as_ref()
        .map(|d| d.category.as_str())
        .or(upload.category.as_deref())
        == Some("proposta");
    let (document_id, number, previous, title) = match target {
        Some(doc) => {
            let number = doc.current_number + 1;
            (doc.id, number, Some(doc.version), doc.title)
        }
        None => {
            let document_id = Uuid::new_v4();
            let title = upload.title.clone().ok_or_else(AuthError::unavailable)?;
            tx.document_insert(&NewDocument {
                tenant,
                id: document_id,
                scope_id: upload.scope_id,
                title: &title,
                category: upload.category.as_deref().unwrap_or("outro"),
                version_id,
                created_by: upload.created_by,
            })
            .await?;
            (document_id, 1, None, title)
        }
    };
    tx.document_version_insert(&NewVersion {
        tenant,
        id: version_id,
        document_id,
        number,
        upload_id: upload.id,
        sha256: &received.sha256,
        size_bytes: content.size,
        media_type: media,
        original_name: &upload.original_name,
        description: &upload.description,
        storage_key: &key,
        served: served
            .as_ref()
            .map(|(sha, size, key)| (sha.as_slice(), *size, key.as_str())),
        scanner,
        created_by: upload.created_by,
        received_at: upload.created_at,
    })
    .await?;
    if let Some(previous) = previous
        && !tx
            .document_advance(tenant, document_id, previous, version_id, number)
            .await?
    {
        return Err(stale());
    }
    if !tx
        .document_upload_accept(tenant, upload.id, version_id)
        .await?
    {
        return Err(not_waiting());
    }
    let sequence = audit(
        tx,
        tenant,
        decider,
        AuditDraft::new("document_version_accepted", DOCUMENT, Some(document_id))
            .versions(previous, previous.map_or(1, |v| v + 1))
            .scope(Some(upload.scope_id))
            .after("titulo", title)
            .after_if(proposal_doc, "documento_de_proposta", true)
            .after("numero_versao", number)
            .after("arquivo", upload.original_name.clone())
            .after("hash", rules::hex(&received.sha256))
            .after(
                "hash_copia_segura",
                served.as_ref().map(|(sha, _, _)| rules::hex(sha)),
            )
            .after("verificador", scanner)
            .after(
                "marcacoes_retiradas",
                served.is_some().then_some(removed.markups),
            )
            .after(
                "assinaturas_retiradas",
                served.is_some().then_some(removed.signatures),
            ),
    )
    .await?;
    if matches!(decider, Decider::Job) {
        // O aviso de cópia segura só vale para PDF (revisão 010-fix3, m5).
        let topic = if served.is_some() {
            "document_pdf_accepted"
        } else {
            "document_accepted"
        };
        protection::notify(tx, tenant, upload.created_by, topic, sequence).await?;
    }
    Ok(Settled::Accepted {
        number,
        copied: served.is_some(),
    })
}

/// Inspeção que não terminou: o envio volta para a quarentena e é inspecionado de novo
/// pelo serviço de tarefas (revisões 010-fix3, m6, e 010-fix4, I3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Postponed {
    /// Vaga da empresa ou do servidor ocupada durante a espera: não conta como tentativa.
    Busy,
    /// Outra inspeção da mesma pessoa, em qualquer empresa, está com a vaga: o envio entra
    /// na fila da pessoa, sem contar tentativa e sem registro a cada adiamento (revisão
    /// 010-fix6, m5).
    Queued,
    /// Prazo vencido: conta como tentativa contra o arquivo. Depois de
    /// [`INSPECTION_ATTEMPTS`] tentativas o envio é recusado.
    Deadline,
    /// Falha do servidor (leitor isolado ausente, de outra versão, que caiu ou respondeu
    /// fora do protocolo): não conta contra o arquivo e gera alerta operacional.
    Server(Failure),
}

impl Postponed {
    /// Motivo registrado na auditoria.
    fn reason(self) -> &'static str {
        match self {
            Self::Busy => "inspeção adiada: servidor ocupado",
            Self::Queued => "inspeção na fila: outro PDF da mesma pessoa está sendo inspecionado",
            Self::Deadline => Failure::Deadline.reason(),
            Self::Server(failure) => failure.reason(),
        }
    }
}

/// Inspeção, cópia segura e verificação de segurança fora do executor assíncrono.
/// Devolve os bytes recebidos (o original, gravado sem rota de entrega se aprovado), o
/// formato ou o motivo da recusa, a verificação de segurança, para PDF a cópia segura
/// que passa a ser o arquivo entregue e, se a inspeção não terminou, o motivo.
struct Inspection {
    bytes: Arc<Vec<u8>>,
    inspected: Result<MediaFormat, Rejection>,
    scan: ScanOutcome,
    served: Option<Vec<u8>>,
    postponed: Option<Postponed>,
    /// Marcações e assinaturas do PDF original que a cópia não tem.
    removed: Removed,
}

impl Inspection {
    /// Inspeção adiada de um arquivo de formato já identificado: `inspected` guarda o
    /// formato, gravado com a quarentena.
    fn postponed(bytes: Arc<Vec<u8>>, media: MediaFormat, why: Postponed) -> Self {
        Self {
            bytes,
            inspected: Ok(media),
            scan: ScanOutcome::Unavailable,
            served: None,
            postponed: Some(why),
            removed: Removed::default(),
        }
    }
}

type Inspected = (
    Result<MediaFormat, Rejection>,
    ScanOutcome,
    Option<Vec<u8>>,
    Option<Postponed>,
    Removed,
);

fn inspect_blocking(
    name: &str,
    bytes: &[u8],
    files: &DocumentFiles,
    cancel: &AtomicBool,
) -> Inspected {
    use crate::pdf_sandbox::Outcome;
    // O PDF enviado só é lido no processo filho limitado. A cópia que ele devolve não é
    // confiável: o leitor isolado confere de novo, no servidor, a lista de permissão e a
    // tipagem ([`canteiro_pdf::copy::conforms`]) e aqui a verificação estrutural roda
    // sobre ela.
    let mut failed = None;
    let mut removed = Removed::default();
    let prepared = DocumentName::parse(name)
        .map_err(|_| Rejection::UnsupportedFormat)
        .and_then(|n| {
            rules::prepare(
                &n,
                bytes,
                |original| match files.pdf.copy(original, cancel) {
                    Outcome::Copied(copy, found) => {
                        removed = found;
                        Ok(copy)
                    }
                    Outcome::Refused(rejection) => Err(rejection),
                    // Memória acima do limite: nenhum PDF aceito precisa disso.
                    Outcome::MemoryExceeded => Err(Rejection::Uninspectable),
                    Outcome::Failed(failure) => {
                        failed = Some(failure);
                        Err(Rejection::Uninspectable)
                    }
                },
                cancel,
            )
        });
    if let Some(failure) = failed {
        let why = if failure.counts_against_file() {
            Postponed::Deadline
        } else {
            alert::raise(
                failure.reason(),
                "Alerta operacional: o leitor isolado de PDF falhou por causa do servidor. O envio fica em quarentena sem contar tentativa contra o arquivo, com limite de voltas; confira a instalação do leitor e a memória da máquina.",
                failure.reason(),
            );
            Postponed::Server(failure)
        };
        // O leitor isolado só é chamado para PDF de formato conferido.
        return (
            Ok(MediaFormat::Pdf),
            ScanOutcome::Unavailable,
            None,
            Some(why),
            Removed::default(),
        );
    }
    let (inspected, served) = match prepared {
        Ok(prepared) => (Ok(prepared.format), prepared.served),
        Err(rejection) => (Err(rejection), None),
    };
    // Arquivo estruturalmente recusado não precisa ser verificado. O original e a cópia
    // passam pelo verificador: conteúdo malicioso descartado na cópia ainda recusa o envio.
    let scan = if inspected.is_ok() {
        match files.scanner.scan(bytes) {
            ScanOutcome::Clean { .. } if served.is_some() => {
                files.scanner.scan(served.as_deref().unwrap_or_default())
            }
            outcome => outcome,
        }
    } else {
        ScanOutcome::Unavailable
    };
    (inspected, scan, served, None, removed)
}

/// Inspeções que correm ao mesmo tempo no processo. A permissão só é devolvida quando o
/// trabalho termina de fato; o leitor isolado de PDF é morto no prazo, então a permissão
/// volta no prazo.
/// Inspeções simultâneas no processo: de 1 a 4, conforme os processadores.
/// Vagas de inspeção do processo: no máximo uma por processador e uma por 2 GiB de
/// memória da máquina (cada leitor isolado pode chegar a 1,5 GiB de espaço de
/// endereçamento), entre 1 e 4 (revisão 010-fix4, m3).
fn inspection_capacity() -> usize {
    let processors = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let memory = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|info| memory_slots(&info))
        .unwrap_or(processors);
    processors.min(memory).clamp(1, 4)
}

/// Vagas pela memória total relatada em `/proc/meminfo` (`MemTotal`, em KiB).
fn memory_slots(info: &str) -> Option<usize> {
    let kib: u64 = info
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .trim()
        .strip_suffix("kB")?
        .trim()
        .parse()
        .ok()?;
    usize::try_from(kib / (2 * 1024 * 1024)).ok()
}

fn inspection_permits() -> Arc<tokio::sync::Semaphore> {
    static PERMITS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    PERMITS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(inspection_capacity())))
        .clone()
}

/// Vagas de inspeção de PDF da empresa e da autora do envio (revisões 010-fix4, I1, e
/// 010-fix5, I3): no máximo uma inspeção de PDF por empresa e uma por pessoa, somando
/// todas as empresas, de cada vez, em todos os processos. Sem banco (testes sem base), só
/// as vagas do processo valem.
pub(crate) struct Gate<'a> {
    slots: Option<&'a InspectionSlots>,
    tenant: Uuid,
    upload: Uuid,
    queue: StdDuration,
}

impl<'a> Gate<'a> {
    fn company(slots: &'a InspectionSlots, tenant: Uuid, upload: Uuid, queue_seconds: u64) -> Self {
        Self {
            slots: Some(slots),
            tenant,
            upload,
            queue: StdDuration::from_secs(queue_seconds),
        }
    }

    #[cfg(test)]
    fn process_only(queue: StdDuration) -> Self {
        Self {
            slots: None,
            tenant: Uuid::nil(),
            upload: Uuid::nil(),
            queue,
        }
    }
}

/// Vagas da empresa e da pessoa, pedidas ou em uso. Enquanto o pedido está em curso, a
/// guarda fica armada: se o chamador desistir no meio (pedido HTTP abandonado), a vaga que
/// o banco possa ter gravado é devolvida (revisão 010-fix5, m4). Em uso, a vaga é renovada
/// a cada [`SLOT_RENEW_SECONDS`] e devolvida quando a inspeção termina de fato. Se a
/// devolução falhar, o prazo fixo da vaga (90 s) a libera.
struct HeldSlot {
    slots: InspectionSlots,
    tenant: Uuid,
    holder: Uuid,
    runtime: tokio::runtime::Handle,
    armed: bool,
    renewal: Option<tokio::task::JoinHandle<()>>,
}

impl HeldSlot {
    fn pending(slots: &InspectionSlots, tenant: Uuid) -> Self {
        Self {
            slots: slots.clone(),
            tenant,
            holder: Uuid::new_v4(),
            runtime: tokio::runtime::Handle::current(),
            armed: false,
            renewal: None,
        }
    }

    /// Vaga obtida: começa a renovação.
    fn held(mut self) -> Self {
        let (slots, tenant, holder) = (self.slots.clone(), self.tenant, self.holder);
        self.renewal = Some(self.runtime.spawn(async move {
            loop {
                tokio::time::sleep(StdDuration::from_secs(SLOT_RENEW_SECONDS)).await;
                match slots.renew(tenant, holder).await {
                    Ok(true) => {}
                    // Revisão 010-fix6 (m2): a vaga da empresa ou a da pessoa venceu e
                    // pode ter sido tomada; a inspeção em curso termina no próprio prazo.
                    Ok(false) => tracing::warn!(
                        "vaga de inspeção de PDF perdida antes do fim da inspeção (renovação atrasada além do prazo); outra inspeção da empresa ou da pessoa pode correr ao mesmo tempo até esta terminar"
                    ),
                    Err(_) => tracing::warn!(
                        "vaga de inspeção de PDF não pôde ser renovada; ela vence no prazo fixo"
                    ),
                }
            }
        }));
        self
    }
}

impl Drop for HeldSlot {
    fn drop(&mut self) {
        if let Some(renewal) = self.renewal.take() {
            renewal.abort();
        }
        if !self.armed {
            return;
        }
        let (slots, tenant, holder) = (self.slots.clone(), self.tenant, self.holder);
        self.runtime.spawn(async move {
            let _ = slots.release(tenant, holder).await;
        });
    }
}

/// Alerta operacional agregado (revisão 010-fix5, I1): a primeira ocorrência de cada
/// motivo é registrada na hora; as seguintes, dentro de [`alert::WINDOW`], só são
/// contadas e saem num único registro, com a contagem, na primeira ocorrência depois do
/// intervalo. Uma falha do servidor que afeta muitos envios não gera um alerta por envio.
pub(crate) mod alert {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    pub(crate) const WINDOW: Duration = Duration::from_secs(600);

    #[derive(Default)]
    pub(crate) struct Aggregator {
        seen: HashMap<&'static str, (Instant, u64)>,
    }

    impl Aggregator {
        /// Quantas ocorrências o registro desta vez resume, ou vazio para só contar.
        pub(crate) fn note(&mut self, key: &'static str, now: Instant) -> Option<u64> {
            match self.seen.get_mut(key) {
                Some((since, suppressed)) if now.duration_since(*since) < WINDOW => {
                    *suppressed += 1;
                    None
                }
                Some(entry) => {
                    let total = entry.1 + 1;
                    *entry = (now, 0);
                    Some(total)
                }
                None => {
                    self.seen.insert(key, (now, 0));
                    Some(1)
                }
            }
        }
    }

    pub(crate) fn raise(key: &'static str, message: &'static str, reason: &'static str) {
        static STATE: Mutex<Option<Aggregator>> = Mutex::new(None);
        let count = {
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            state
                .get_or_insert_with(Aggregator::default)
                .note(key, Instant::now())
        };
        if let Some(count) = count {
            tracing::error!(
                target: "canteiro::alerta",
                motivo = reason,
                ocorrencias = count,
                "{message}"
            );
        }
    }

    #[test]
    fn repeated_alerts_are_aggregated_per_reason() {
        let mut alerts = Aggregator::default();
        let start = Instant::now();
        assert_eq!(alerts.note("a", start), Some(1));
        for n in 1..=287 {
            assert_eq!(alerts.note("a", start + Duration::from_secs(n)), None);
        }
        assert_eq!(alerts.note("b", start), Some(1), "outro motivo sai na hora");
        assert_eq!(alerts.note("a", start + WINDOW), Some(288));
        assert_eq!(
            alerts.note("a", start + WINDOW + Duration::from_secs(1)),
            None
        );
    }
}

/// Inspeção sem conexão com o banco: o chamador lê e confere o envio numa transação
/// curta, libera a conexão, inspeciona e só então abre a transação da decisão
/// (revisão 010-fix3, I1).
async fn inspect_async(
    name: String,
    bytes: Vec<u8>,
    files: &DocumentFiles,
    gate: Gate<'_>,
) -> Result<Inspection, AuthError> {
    inspect_within(
        name,
        bytes,
        files,
        StdDuration::from_secs(INSPECTION_SECONDS),
        gate,
    )
    .await
}

/// Inspeção com prazo de espera por vaga e prazo de execução. Sem vaga da empresa ou do
/// processo no prazo de espera, ou passado o prazo de execução, a inspeção é adiada
/// ([`Postponed`]); o leitor isolado de PDF recebe pedido de cancelamento e é morto.
async fn inspect_within(
    name: String,
    bytes: Vec<u8>,
    files: &DocumentFiles,
    deadline: StdDuration,
    gate: Gate<'_>,
) -> Result<Inspection, AuthError> {
    let bytes = Arc::new(bytes);
    let started = tokio::time::Instant::now();
    let sniffed = rules::sniff(&bytes);
    // Vagas da empresa e da pessoa, só para PDF (imagens não passam pelo leitor isolado).
    let mut slot = None;
    if let (Some(slots), Some(MediaFormat::Pdf)) = (gate.slots, sniffed) {
        let mut pending = HeldSlot::pending(slots, gate.tenant);
        loop {
            // Armada durante o pedido: desistência no meio devolve a vaga.
            pending.armed = true;
            let grant = slots
                .acquire(gate.tenant, gate.upload, pending.holder)
                .await
                .map_err(|_| AuthError::unavailable())?;
            if grant == SlotGrant::Granted {
                #[cfg(test)]
                faults::slot_wait().await;
                slot = Some(pending.held());
                break;
            }
            pending.armed = false;
            if started.elapsed() >= gate.queue {
                let why = if grant == SlotGrant::PersonBusy {
                    Postponed::Queued
                } else {
                    Postponed::Busy
                };
                return Ok(Inspection::postponed(bytes, MediaFormat::Pdf, why));
            }
            tokio::time::sleep(StdDuration::from_millis(200)).await;
        }
    }
    let remaining = gate.queue.saturating_sub(started.elapsed());
    let permit = match tokio::time::timeout(remaining, inspection_permits().acquire_owned()).await {
        Ok(Ok(permit)) => Some(permit),
        Ok(Err(_)) => return Err(AuthError::unavailable()),
        Err(_) => match sniffed {
            Some(media) => return Ok(Inspection::postponed(bytes, media, Postponed::Busy)),
            // Formato não aceito: a recusa vem da conferência dos primeiros bytes, sem
            // leitura do conteúdo, e não precisa de vaga.
            None => None,
        },
    };
    // Pausa de teste com as vagas já ocupadas por esta inspeção.
    #[cfg(test)]
    faults::inspection_wait().await;
    let cancel = Arc::new(AtomicBool::new(false));
    let task = {
        let (bytes, cancel, files) = (bytes.clone(), cancel.clone(), files.clone());
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let _slot = slot;
            inspect_blocking(&name, &bytes, &files, &cancel)
        })
    };
    match tokio::time::timeout(deadline, task).await {
        Ok(Ok((inspected, scan, served, postponed, removed))) => Ok(Inspection {
            bytes,
            inspected,
            scan,
            served,
            postponed,
            removed,
        }),
        Ok(Err(_)) => Err(AuthError::unavailable()),
        // Prazo externo: os filhos terminam no próprio prazo, bem antes deste, então o tempo
        // foi gasto pelo servidor. Falha do servidor, sem tentativa contra o arquivo, com o
        // limite de voltas (revisão 010-fix6, m8, e 010-fix5, m4).
        Err(_) => {
            cancel.store(true, Ordering::Relaxed);
            let media = sniffed.ok_or_else(AuthError::unavailable)?;
            Ok(Inspection::postponed(
                bytes,
                media,
                Postponed::Server(Failure::Cancelled),
            ))
        }
    }
}

/// Aviso específico deste arquivo: marcações e assinaturas do original que a cópia não
/// tem (revisão 010-fix3, I4).
fn removed_notice(removed: Removed) -> Option<String> {
    let markups = match removed.markups {
        0 => None,
        1 => Some("1 marcação de revisão (comentário, nuvem, carimbo ou destaque), que não aparece na cópia baixada".to_owned()),
        n => Some(format!("{n} marcações de revisão (comentários, nuvens, carimbos ou destaques), que não aparecem na cópia baixada")),
    };
    let signatures = match removed.signatures {
        0 => None,
        1 => Some("1 assinatura digital embutida, que não vale na cópia baixada".to_owned()),
        n => Some(format!(
            "{n} assinaturas digitais embutidas, que não valem na cópia baixada"
        )),
    };
    let found = match (markups, signatures) {
        (None, None) => return None,
        (Some(one), None) | (None, Some(one)) => one,
        (Some(m), Some(s)) => format!("{m}, e {s}"),
    };
    Some(format!(
        "Este PDF tinha {found}. Guarde o original com você se precisar delas; para que as marcações façam parte do documento, envie o arquivo com elas impressas no desenho."
    ))
}

#[cfg(test)]
#[test]
fn removed_notice_names_what_this_file_lost() {
    assert_eq!(removed_notice(Removed::default()), None);
    let one = removed_notice(Removed {
        markups: 1,
        signatures: 0,
    })
    .unwrap();
    assert!(one.contains("1 marcação de revisão") && one.contains("não aparece na cópia"));
    let both = removed_notice(Removed {
        markups: 3,
        signatures: 2,
    })
    .unwrap();
    assert!(both.contains("3 marcações") && both.contains("2 assinaturas digitais embutidas"));
    assert!(!both.contains('\u{2014}') && !both.contains('\u{2013}'));
}

fn inspection_pending(why: Postponed) -> AuthError {
    AuthError::new(
        AuthErrorKind::Unavailable,
        "document_inspection_pending",
        match why {
            Postponed::Busy => {
                "A inspeção do arquivo não começou agora porque o servidor está ocupado. Nenhuma versão foi criada e o envio continua aguardando sua decisão; tente registrar novamente em instantes."
            }
            Postponed::Queued => {
                "Outro PDF seu está sendo inspecionado agora, e cada pessoa tem um PDF inspecionado por vez. Nenhuma versão foi criada e o envio continua aguardando sua decisão; tente registrar novamente quando a inspeção anterior terminar."
            }
            Postponed::Deadline => {
                "A inspeção do arquivo não terminou no prazo. Nenhuma versão foi criada e o envio continua aguardando sua decisão; tente registrar novamente. Depois de 3 tentativas sem terminar, descarte o envio e gere o PDF de novo no programa de origem."
            }
            Postponed::Server(_) => {
                "A inspeção de PDF está indisponível no servidor agora. Nenhuma versão foi criada e o envio continua aguardando sua decisão; tente registrar novamente mais tarde."
            }
        },
    )
}

/// Envio em conflito cujo arquivo não terminou de ser inspecionado no prazo em todas as
/// tentativas (revisão 010-fix4, m7).
fn inspection_exhausted() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "document_inspection_exhausted",
        "A inspeção deste arquivo não terminou no prazo em 3 tentativas, e ele não pode ser registrado. Descarte este envio e envie o arquivo de novo, gerado outra vez no programa de origem; a versão atual do documento continua valendo.",
    )
}

fn pdf_quota(message: String) -> AuthError {
    AuthError::new(AuthErrorKind::RateLimited, "document_pdf_quota", message)
}

/// Recusa pela cota de PDF, com o momento real em que a próxima abertura será aceita
/// (revisão 010-fix5, m6), ou nada quando cabe. Com mais de uma cota cheia, vale a que
/// libera por último: é nesse momento que o envio passa a caber em todas. O minuto é
/// arredondado para cima (revisão 010-fix6, m3).
fn pdf_quota_refusal(usage: &PdfUsage) -> Option<AuthError> {
    let full = [
        (
            usage.person.0 >= PDF_UPLOADS_PER_PERSON_HOUR,
            usage.person.1,
            format!(
                "Você iniciou {PDF_UPLOADS_PER_PERSON_HOUR} envios de PDF na última hora nesta empresa, o limite por pessoa."
            ),
        ),
        (
            usage.everywhere.0 >= PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR,
            usage.everywhere.1,
            format!(
                "Você iniciou {PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR} envios de PDF na última hora, somando todas as empresas em que trabalha, o limite por pessoa."
            ),
        ),
        (
            usage.company.0 >= PDF_UPLOADS_PER_COMPANY_HOUR,
            usage.company.1,
            format!(
                "A empresa iniciou {PDF_UPLOADS_PER_COMPANY_HOUR} envios de PDF na última hora, o limite da empresa."
            ),
        ),
    ];
    // Sem momento conhecido conta como o mais tardio (até uma hora).
    let (_, reopens, reason) = full
        .into_iter()
        .filter(|(reached, _, _)| *reached)
        .max_by_key(|(_, reopens, _)| reopens.unwrap_or(DateTime::<Utc>::MAX_UTC))?;
    let when = reopens.map_or_else(
        || "em até uma hora".to_owned(),
        |at| format!("a partir de {} (horário de Brasília)", brasilia_from(at)),
    );
    Some(pdf_quota(format!(
        "{reason} Um novo envio de PDF será aceito {when}. Nada foi registrado agora. Os envios já feitos continuam sendo analisados."
    )))
}

fn scan_pending() -> AuthError {
    AuthError::new(
        AuthErrorKind::Unavailable,
        "document_scan_unavailable",
        "A verificação de segurança está indisponível agora. Nenhuma versão foi criada e o envio continua aguardando sua decisão; tente registrar novamente mais tarde.",
    )
}

/// Transferência em andamento de um envio reservado para a própria pessoa.
pub struct ReceiveTicket {
    tenant: Uuid,
    actor: Uuid,
    upload: Uuid,
    lease: Uuid,
    declared: u64,
    receiving: Receiving,
}
impl ReceiveTicket {
    pub async fn write(&mut self, chunk: &[u8]) -> Result<(), StoreError> {
        self.receiving.write(chunk).await
    }
}

/// Envio que já não aguarda arquivo: uma repetição com o mesmo conteúdo recebe a
/// situação atual; conteúdo diferente é recusado. A repetição precisa declarar o mesmo
/// tamanho já recebido e a leitura para assim que passar dele.
pub struct SettledUpload {
    pub sha256: Option<[u8; 32]>,
    pub receipt: UploadReceipt,
    expected: Option<u64>,
    digest: Sha256,
    size: u64,
}
impl SettledUpload {
    /// Tamanho informado pela repetição igual ao conteúdo já recebido. Sem conteúdo
    /// registrado nenhuma repetição confere, e o corpo nem precisa ser lido.
    pub fn accepts_length(&self, length: Option<u64>) -> bool {
        self.expected.is_some() && length == self.expected
    }
    /// Acrescenta um trecho; devolve falso quando passou do tamanho registrado.
    pub fn write(&mut self, chunk: &[u8]) -> bool {
        self.size = self.size.saturating_add(chunk.len() as u64);
        if self.expected.is_none_or(|expected| self.size > expected) {
            return false;
        }
        self.digest.update(chunk);
        true
    }
    /// Mesmo conteúdo já recebido por este envio.
    pub fn same_content(self) -> Result<UploadReceipt, AuthError> {
        let digest: [u8; 32] = self.digest.finalize().into();
        match (self.sha256, self.expected) {
            (Some(stored), Some(expected)) if stored == digest && self.size == expected => {
                Ok(self.receipt)
            }
            _ => Err(not_waiting()),
        }
    }
}

pub enum ReceiveStart {
    Fresh(Box<ReceiveTicket>),
    Settled(Box<SettledUpload>),
}

/// HTTP da transferência: resultado e situação do envio.
pub struct ReceiveOutcome {
    pub settled: Settled,
    pub receipt: UploadReceipt,
}

/// Arquivo pronto para entrega, com tipo definido pelo servidor.
pub struct DownloadFile {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
    pub file_name: String,
    pub inline: bool,
}

fn link_token(
    key: &[u8],
    version: Uuid,
    tenant: Uuid,
    session: Uuid,
    preview: bool,
    expires: i64,
) -> String {
    let mode = if preview { "p" } else { "d" };
    let mac = crypto::mac(
        key,
        LINK_DOMAIN,
        &format!("{version}|{tenant}|{session}|{mode}|{expires}"),
    );
    format!("{version}.{mode}.{expires}.{mac}")
}

impl AuthService {
    pub async fn documents_context(
        &self,
        token: &str,
        scope: Option<&str>,
        document: Option<&str>,
        files: Option<&DocumentFiles>,
    ) -> Result<DocumentsResponse, AuthError> {
        self.limit("documents-context", token, 120, 60).await?;
        let scope = scope.map(id).transpose()?;
        let document = document.map(id).transpose()?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = documents_state(&mut tx, &actor, scope, document, files.is_some()).await?;
        tx.commit().await?;
        Ok(DocumentsResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            upload: None,
            link: None,
        })
    }

    pub async fn documents_execute(
        &self,
        token: &str,
        command: DocumentCommand,
        operation_key: Option<Uuid>,
        files: Option<&DocumentFiles>,
    ) -> Result<DocumentsResponse, AuthError> {
        self.limit("documents-command", token, 120, 60).await?;
        let mut preinspected = match (&command, files) {
            (
                DocumentCommand::ResolveConflict {
                    upload_id,
                    decision: ConflictDecision::Register,
                    ..
                },
                Some(files),
            ) => {
                self.conflict_preinspection(token, &command, upload_id, files)
                    .await?
            }
            _ => None,
        };
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let (org, _) = checked_context(&mut tx, &actor, command.context()).await?;
        let tenant = org.tenant_id;
        let mut replayed = false;
        let mut ticket = None;
        let mut link = None;
        let mut discard = None;
        let view_scope: Option<Uuid>;
        let mut view_document = None;
        let message: String = match &command {
            DocumentCommand::StartUpload {
                scope_id,
                document_id,
                expected_version,
                title,
                category,
                description,
                file_name,
                size,
                ..
            } => {
                files.ok_or_else(storage_unavailable)?;
                let scope = id(scope_id)?;
                require(
                    &mut tx,
                    tenant,
                    actor.id,
                    scope,
                    AccessAction::AttachDocument,
                )
                .await?;
                view_scope = Some(scope);
                let name = DocumentName::parse(file_name).map_err(|_| {
                    invalid("Informe o nome do arquivo com até 180 caracteres, sem caracteres de controle.")
                })?;
                if !name
                    .extension()
                    .is_some_and(|e| MediaFormat::ALL.iter().any(|f| f.extensions().contains(&e)))
                {
                    return Err(rejection_error(Rejection::UnsupportedFormat));
                }
                rules::ensure_declared_size(*size).map_err(rejection_error)?;
                let description = text(
                    description,
                    2,
                    500,
                    "Descreva o arquivo com 2 a 500 caracteres, sem quebras de linha. A descrição fica registrada na versão.",
                )?;
                let target = match document_id {
                    Some(document) => {
                        let doc = visible_document(&mut tx, tenant, actor.id, id(document)?, false)
                            .await?;
                        if doc.scope_id != scope {
                            return Err(unavailable_document());
                        }
                        view_document = Some(doc.id);
                        Some(doc)
                    }
                    None => None,
                };
                let (title, category) = match &target {
                    Some(_) => (None, None),
                    None => (
                        Some(text(
                            title.as_deref().unwrap_or_default(),
                            2,
                            160,
                            "Informe o título do documento com 2 a 160 caracteres, sem quebras de linha.",
                        )?),
                        Some(
                            category
                                .as_deref()
                                .and_then(DocumentCategory::parse)
                                .ok_or_else(|| invalid("Selecione a categoria do documento."))?,
                        ),
                    ),
                };
                // Proposta de fornecedor (issue 22, decisão 0020, C16): enviar documento novo
                // ou nova versão exige Conduzir cotação na referência do orçamento.
                let proposal = category == Some(DocumentCategory::Proposta)
                    || target.as_ref().is_some_and(|d| d.category == "proposta");
                if proposal {
                    require(
                        &mut tx,
                        tenant,
                        actor.id,
                        scope,
                        AccessAction::ManageQuotation,
                    )
                    .await?;
                }
                let hash =
                    protection::request_hash("documents.start_upload", tenant, actor.id, &command)?;
                let operation = protection::begin_operation(
                    &mut tx,
                    tenant,
                    "documents.start_upload",
                    operation_key,
                    actor.id,
                    &hash,
                )
                .await?;
                if let protection::Operation::Replay(result) = &operation {
                    replayed = true;
                    if let Some(upload) = result.subject.as_deref().map(id).transpose()?
                        && let Some(stored) = tx.document_upload(tenant, upload, false).await?
                        && stored.status == "open"
                        && !stored.past_deadline
                    {
                        ticket = Some(UploadTicket {
                            upload_id: upload.to_string(),
                            url: upload_url(upload),
                            size: *size,
                        });
                    }
                    result.replay_text()
                } else {
                    if let Some(doc) = &target {
                        if doc.status != "active" {
                            return Err(withdrawn());
                        }
                        if Some(doc.version) != *expected_version {
                            return Err(stale());
                        }
                    }
                    if name.extension() == Some("pdf") {
                        let usage = tx
                            .document_pdf_uploads_last_hour(
                                tenant,
                                actor.id,
                                PdfQuotas {
                                    person: PDF_UPLOADS_PER_PERSON_HOUR,
                                    company: PDF_UPLOADS_PER_COMPANY_HOUR,
                                    everywhere: PDF_UPLOADS_PER_PERSON_EVERYWHERE_HOUR,
                                },
                            )
                            .await?;
                        if let Some(refusal) = pdf_quota_refusal(&usage) {
                            return Err(refusal);
                        }
                    }
                    if tx.document_uploads_pending(tenant, actor.id).await? >= MAX_OPEN_UPLOADS {
                        return Err(AuthError::new(
                            AuthErrorKind::Conflict,
                            "too_many_uploads",
                            "Você tem 20 envios em andamento nesta empresa. Conclua, descarte ou aguarde a verificação dos atuais antes de iniciar outro.",
                        ));
                    }
                    let upload = Uuid::new_v4();
                    tx.document_upload_insert(&NewUpload {
                        tenant,
                        id: upload,
                        scope_id: scope,
                        document_id: target.as_ref().map(|d| d.id),
                        expected_document_version: target.as_ref().map(|d| d.version),
                        title: title.as_deref(),
                        category: category.map(DocumentCategory::as_str),
                        description: &description,
                        original_name: name.as_str(),
                        declared_size: i64::try_from(*size)
                            .map_err(|_| AuthError::unavailable())?,
                        created_by: actor.id,
                        valid_seconds: UPLOAD_SECONDS,
                    })
                    .await?;
                    protection::record(
                        &mut tx,
                        tenant,
                        actor.id,
                        AuditDraft::new("document_upload_started", UPLOAD, Some(upload))
                            .scope(Some(scope))
                            .after_if(
                                category == Some(DocumentCategory::Proposta)
                                    || target.as_ref().is_some_and(|d| d.category == "proposta"),
                                "documento_de_proposta",
                                true,
                            )
                            .after("arquivo", name.as_str())
                            .after(
                                "tamanho",
                                size_label(i64::try_from(*size).unwrap_or_default()),
                            )
                            .after(
                                "titulo",
                                title
                                    .clone()
                                    .or_else(|| target.as_ref().map(|d| d.title.clone()))
                                    .unwrap_or_default(),
                            ),
                    )
                    .await?;
                    let message = "Envio aberto. O arquivo fica em quarentena até a inspeção e a verificação de segurança; só depois pode ser aberto.".to_owned();
                    protection::finish_operation(
                        &mut tx,
                        tenant,
                        &operation,
                        &protection::OperationResult {
                            message: message.clone(),
                            subject: Some(upload.to_string()),
                            replay_message: None,
                            scope_id: Some(scope),
                        },
                        Some(scope),
                        Some(UPLOAD),
                        Some(upload),
                    )
                    .await?;
                    ticket = Some(UploadTicket {
                        upload_id: upload.to_string(),
                        url: upload_url(upload),
                        size: *size,
                    });
                    message
                }
            }
            DocumentCommand::ResolveConflict {
                upload_id,
                decision,
                expected_version,
                ..
            } => {
                let upload_id = id(upload_id)?;
                let upload = tx
                    .document_upload(tenant, upload_id, true)
                    .await?
                    .filter(|u| u.created_by == actor.id)
                    .ok_or_else(unavailable_document)?;
                require(
                    &mut tx,
                    tenant,
                    actor.id,
                    upload.scope_id,
                    AccessAction::AttachDocument,
                )
                .await?;
                view_scope = Some(upload.scope_id);
                view_document = upload.document_id;
                let hash = protection::request_hash(
                    "documents.resolve_conflict",
                    tenant,
                    actor.id,
                    &command,
                )?;
                let operation = protection::begin_operation(
                    &mut tx,
                    tenant,
                    "documents.resolve_conflict",
                    operation_key,
                    actor.id,
                    &hash,
                )
                .await?;
                if let protection::Operation::Replay(result) = &operation {
                    replayed = true;
                    result.replay_text()
                } else {
                    if upload.status != "conflict" {
                        return Err(not_waiting());
                    }
                    let message = match decision {
                        ConflictDecision::Abandon => {
                            tx.document_upload_abandon(tenant, upload.id).await?;
                            let proposal = proposal_upload(&mut tx, tenant, &upload).await?;
                            protection::record(
                                &mut tx,
                                tenant,
                                actor.id,
                                AuditDraft::new(
                                    "document_upload_abandoned",
                                    UPLOAD,
                                    Some(upload.id),
                                )
                                .scope(Some(upload.scope_id))
                                .after_if(proposal, "documento_de_proposta", true)
                                .after("arquivo", upload.original_name.clone()),
                            )
                            .await?;
                            discard = Some((upload.id, upload.content_lease));
                            "Envio descartado. A versão atual do documento foi mantida.".to_owned()
                        }
                        ConflictDecision::Register => {
                            let files = files.ok_or_else(storage_unavailable)?;
                            let document = upload.document_id.ok_or_else(not_waiting)?;
                            let doc = tx
                                .document(tenant, document, true)
                                .await?
                                .ok_or_else(unavailable_document)?;
                            if doc.status != "active" {
                                return Err(withdrawn());
                            }
                            if doc.version != *expected_version {
                                return Err(stale());
                            }
                            let sha: [u8; 32] = upload
                                .sha256
                                .clone()
                                .and_then(|s| s.try_into().ok())
                                .ok_or_else(AuthError::unavailable)?;
                            // Nova inspeção e nova verificação com o verificador configurado
                            // agora, feitas antes desta transação e sem conexão emprestada
                            // (revisão 010-fix3, I1); a decisão anterior não é reaproveitada.
                            // O conteúdo de um envio não muda depois de registrado: a
                            // inspeção vale se o hash for o mesmo.
                            if upload.inspection_attempts >= INSPECTION_ATTEMPTS {
                                return Err(inspection_exhausted());
                            }
                            let Some((inspected_sha, inspection)) = preinspected.take() else {
                                return Err(inspection_pending(Postponed::Busy));
                            };
                            if inspected_sha != sha {
                                return Err(not_waiting());
                            }
                            let Inspection {
                                bytes,
                                inspected,
                                scan,
                                served,
                                postponed,
                                removed,
                            } = inspection;
                            if let Some(why) = postponed {
                                return Err(inspection_pending(why));
                            }
                            if inspected.is_ok() && scan == ScanOutcome::Unavailable {
                                return Err(scan_pending());
                            }
                            if !tx
                                .document_upload_rebase(tenant, upload.id, doc.version)
                                .await?
                            {
                                return Err(not_waiting());
                            }
                            let rebased = tx
                                .document_upload(tenant, upload.id, true)
                                .await?
                                .ok_or_else(AuthError::unavailable)?;
                            let received = Received {
                                size: u64::try_from(rebased.received_size.unwrap_or_default())
                                    .unwrap_or_default(),
                                sha256: sha,
                            };
                            match settle(
                                &mut tx,
                                files,
                                &rebased,
                                tenant,
                                &received,
                                Some(&bytes),
                                served.as_deref(),
                                inspected,
                                scan,
                                None,
                                removed,
                                Decider::Person(actor.id),
                            )
                            .await?
                            {
                                Settled::Accepted { number, copied } => {
                                    discard = Some((upload.id, upload.content_lease));
                                    let mut text = format!(
                                        "Arquivo registrado como versão {number}. As versões anteriores continuam vinculadas ao documento."
                                    );
                                    if copied {
                                        text.push(' ');
                                        text.push_str(rules::PDF_COPY_NOTICE);
                                        if let Some(notice) = removed_notice(removed) {
                                            text.push(' ');
                                            text.push_str(&notice);
                                        }
                                    }
                                    text
                                }
                                Settled::Rejected(rejection) => {
                                    discard = Some((upload.id, upload.content_lease));
                                    rejection.message().to_owned()
                                }
                                Settled::Conflict | Settled::Quarantined | Settled::Expired => {
                                    return Err(stale());
                                }
                            }
                        }
                    };
                    protection::finish_operation(
                        &mut tx,
                        tenant,
                        &operation,
                        &protection::OperationResult {
                            message: message.clone(),
                            subject: Some(upload.id.to_string()),
                            replay_message: None,
                            scope_id: Some(upload.scope_id),
                        },
                        Some(upload.scope_id),
                        Some(UPLOAD),
                        Some(upload.id),
                    )
                    .await?;
                    message
                }
            }
            DocumentCommand::DiscardUpload { upload_id, .. } => {
                // Revisão 010-fix6 (I1): a pessoa descarta o próprio envio suspenso. Mesma
                // resposta para envio inexistente, de outra empresa ou de outra pessoa.
                // Revisão 010-fix7 (m5): o descarte do próprio envio não exige o ato
                // Anexar documentos; quem o perdeu não fica com o suspenso preso no limite.
                // A empresa da sessão e o vínculo vigente já foram conferidos acima
                // (`checked_context`), e o banco só aceita o descarte da pessoa autora.
                let upload_id = id(upload_id)?;
                let upload = tx
                    .document_upload(tenant, upload_id, true)
                    .await?
                    .filter(|u| u.created_by == actor.id)
                    .ok_or_else(unavailable_document)?;
                view_scope = Some(upload.scope_id);
                view_document = upload.document_id;
                let hash = protection::request_hash(
                    "documents.discard_upload",
                    tenant,
                    actor.id,
                    &command,
                )?;
                let operation = protection::begin_operation(
                    &mut tx,
                    tenant,
                    "documents.discard_upload",
                    operation_key,
                    actor.id,
                    &hash,
                )
                .await?;
                if let protection::Operation::Replay(result) = &operation {
                    replayed = true;
                    result.replay_text()
                } else {
                    if !(upload.status == "quarantined" && upload.inspection_held)
                        || !tx.document_upload_abandon(tenant, upload.id).await?
                    {
                        return Err(not_held());
                    }
                    let proposal = proposal_upload(&mut tx, tenant, &upload).await?;
                    protection::record(
                        &mut tx,
                        tenant,
                        actor.id,
                        AuditDraft::new("document_upload_abandoned", UPLOAD, Some(upload.id))
                            .scope(Some(upload.scope_id))
                            .after_if(proposal, "documento_de_proposta", true)
                            .after("arquivo", upload.original_name.clone())
                            .after("motivo", "descartado pela pessoa com a inspeção suspensa"),
                    )
                    .await?;
                    discard = Some((upload.id, upload.content_lease));
                    let message = "Envio descartado. O arquivo saiu da quarentena e nada foi registrado; ele deixou de contar nos seus envios em andamento.".to_owned();
                    protection::finish_operation(
                        &mut tx,
                        tenant,
                        &operation,
                        &protection::OperationResult {
                            message: message.clone(),
                            subject: Some(upload.id.to_string()),
                            replay_message: None,
                            scope_id: Some(upload.scope_id),
                        },
                        Some(upload.scope_id),
                        Some(UPLOAD),
                        Some(upload.id),
                    )
                    .await?;
                    message
                }
            }
            DocumentCommand::RegisterSignature {
                document_id,
                version_id,
                sha256,
                kind,
                signer_name,
                signer_role,
                signed_on,
                ..
            } => {
                let doc =
                    visible_document(&mut tx, tenant, actor.id, id(document_id)?, true).await?;
                require(
                    &mut tx,
                    tenant,
                    actor.id,
                    doc.scope_id,
                    AccessAction::AttachDocument,
                )
                .await?;
                view_scope = Some(doc.scope_id);
                view_document = Some(doc.id);
                let version = tx
                    .document_version(tenant, id(version_id)?)
                    .await?
                    .filter(|v| v.document_id == doc.id)
                    .ok_or_else(unavailable_document)?;
                let informed = rules::parse_sha256(sha256).ok_or_else(|| {
                    invalid("Informe o hash SHA-256 da versão assinada, com 64 caracteres hexadecimais.")
                })?;
                if informed.as_slice() != version.sha256.as_slice() {
                    return Err(invalid(
                        "O hash informado não corresponde a esta versão. Confira se a assinatura se refere exatamente a este arquivo.",
                    ));
                }
                let kind = SignatureKind::parse(kind)
                    .ok_or_else(|| invalid("Selecione o tipo de assinatura."))?;
                let signer_name = text(
                    signer_name,
                    2,
                    160,
                    "Informe o nome de quem assinou, com 2 a 160 caracteres.",
                )?;
                let signer_role = text(
                    signer_role,
                    2,
                    120,
                    "Informe a função de quem assinou, com 2 a 120 caracteres.",
                )?;
                let date = chrono::NaiveDate::parse_from_str(signed_on.trim(), "%Y-%m-%d")
                    .map_err(|_| invalid("Informe a data da assinatura."))?;
                let signed_at = date
                    .and_hms_opt(12, 0, 0)
                    .and_then(|d| d.and_local_timezone(chrono_tz::America::Sao_Paulo).single())
                    .map(|d| d.with_timezone(&Utc))
                    .ok_or_else(|| invalid("Informe a data da assinatura."))?;
                let now = tx.now().await?;
                let today = now
                    .with_timezone(&chrono_tz::America::Sao_Paulo)
                    .date_naive();
                if date > today || date.year() < 1990 {
                    return Err(invalid(
                        "A data da assinatura não pode ser futura. Confira a data no documento assinado.",
                    ));
                }
                let signed_at = signed_at.min(now);
                let hash = protection::request_hash(
                    "documents.register_signature",
                    tenant,
                    actor.id,
                    &command,
                )?;
                let operation = protection::begin_operation(
                    &mut tx,
                    tenant,
                    "documents.register_signature",
                    operation_key,
                    actor.id,
                    &hash,
                )
                .await?;
                if let protection::Operation::Replay(result) = &operation {
                    replayed = true;
                    result.replay_text()
                } else {
                    if doc.status != "active" {
                        return Err(withdrawn());
                    }
                    let signature = Uuid::new_v4();
                    tx.document_signature_insert(&NewSignature {
                        tenant,
                        id: signature,
                        document_id: doc.id,
                        version_id: version.id,
                        version_sha256: &version.sha256,
                        kind: kind.as_str(),
                        signer_name: &signer_name,
                        signer_role: &signer_role,
                        signed_at,
                        recorded_by: actor.id,
                    })
                    .await?;
                    protection::record(
                        &mut tx,
                        tenant,
                        actor.id,
                        AuditDraft::new("document_signature_recorded", SIGNATURE, Some(signature))
                            .scope(Some(doc.scope_id))
                            .after_if(doc.category == "proposta", "documento_de_proposta", true)
                            .after("documento", doc.title.clone())
                            .after("numero_versao", version.number)
                            .after("hash", rules::hex(&version.sha256))
                            .after("assinante", signer_name.clone())
                            .after("tipo_assinatura", kind.label()),
                    )
                    .await?;
                    let message = format!(
                        "Assinatura registrada para a versão {}. Ela vale somente para esse arquivo e não é aprovação interna.",
                        version.number
                    );
                    protection::finish_operation(
                        &mut tx,
                        tenant,
                        &operation,
                        &protection::OperationResult {
                            message: message.clone(),
                            subject: Some(signature.to_string()),
                            replay_message: None,
                            scope_id: Some(doc.scope_id),
                        },
                        Some(doc.scope_id),
                        Some(SIGNATURE),
                        Some(signature),
                    )
                    .await?;
                    message
                }
            }
            DocumentCommand::Withdraw {
                document_id,
                expected_version,
                reason,
                ..
            } => {
                let doc =
                    visible_document(&mut tx, tenant, actor.id, id(document_id)?, true).await?;
                require(
                    &mut tx,
                    tenant,
                    actor.id,
                    doc.scope_id,
                    AccessAction::AttachDocument,
                )
                .await?;
                view_scope = Some(doc.scope_id);
                view_document = Some(doc.id);
                let reason = text(
                    reason,
                    3,
                    500,
                    "Informe o motivo da retirada, com 3 a 500 caracteres. Ele fica registrado no histórico.",
                )?;
                let hash =
                    protection::request_hash("documents.withdraw", tenant, actor.id, &command)?;
                let operation = protection::begin_operation(
                    &mut tx,
                    tenant,
                    "documents.withdraw",
                    operation_key,
                    actor.id,
                    &hash,
                )
                .await?;
                if let protection::Operation::Replay(result) = &operation {
                    replayed = true;
                    result.replay_text()
                } else {
                    if doc.status != "active" {
                        return Err(withdrawn());
                    }
                    if doc.version != *expected_version
                        || !tx
                            .document_withdraw(tenant, doc.id, doc.version, &reason)
                            .await?
                    {
                        return Err(stale());
                    }
                    protection::record(
                        &mut tx,
                        tenant,
                        actor.id,
                        AuditDraft::new("document_withdrawn", DOCUMENT, Some(doc.id))
                            .versions(Some(doc.version), doc.version + 1)
                            .scope(Some(doc.scope_id))
                            .reason(&reason)
                            .before("situacao", "Vigente")
                            .after("situacao", "Retirado"),
                    )
                    .await?;
                    let message = "Documento retirado. As versões e assinaturas continuam guardadas e disponíveis para consulta; ele não recebe novas versões.".to_owned();
                    protection::finish_operation(
                        &mut tx,
                        tenant,
                        &operation,
                        &protection::OperationResult {
                            message: message.clone(),
                            subject: Some(doc.id.to_string()),
                            replay_message: None,
                            scope_id: Some(doc.scope_id),
                        },
                        Some(doc.scope_id),
                        Some(DOCUMENT),
                        Some(doc.id),
                    )
                    .await?;
                    message
                }
            }
            DocumentCommand::IssueLink {
                version_id,
                preview,
                ..
            } => {
                files.ok_or_else(storage_unavailable)?;
                let version = tx
                    .document_version(tenant, id(version_id)?)
                    .await?
                    .ok_or_else(unavailable_document)?;
                require(
                    &mut tx,
                    tenant,
                    actor.id,
                    version.scope_id,
                    AccessAction::View,
                )
                .await?;
                view_scope = Some(version.scope_id);
                view_document = Some(version.document_id);
                if *preview
                    && !MediaFormat::from_mime(&version.media_type)
                        .is_some_and(MediaFormat::previewable)
                {
                    return Err(invalid(
                        "Somente imagens têm prévia. Baixe o arquivo para abrir em um programa próprio.",
                    ));
                }
                if deliverable(&version).is_none() {
                    return Err(legacy_pdf());
                }
                let now = tx.now().await?;
                let expires = now.timestamp() + LINK_SECONDS;
                let token = link_token(
                    self.key.as_ref().as_ref(),
                    version.id,
                    tenant,
                    actor.session,
                    *preview,
                    expires,
                );
                link = Some(DownloadLink {
                    url: format!("/api/documentos/arquivo/{token}"),
                    expires_at: brasilia(now + Duration::seconds(LINK_SECONDS)),
                    preview: *preview,
                });
                String::new()
            }
        };
        let state =
            documents_state(&mut tx, &actor, view_scope, view_document, files.is_some()).await?;
        tx.commit().await?;
        if let (Some((upload, lease)), Some(files)) = (discard, files) {
            files.store.discard(tenant, upload, lease).await;
        }
        Ok(DocumentsResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed,
            upload: ticket,
            link,
        })
    }

    /// Reserva o envio para receber o arquivo. Só o autor, com o direito atual de
    /// anexar na referência, na empresa ativa da sessão.
    pub async fn document_receive_begin(
        &self,
        token: &str,
        upload: &str,
        length: Option<u64>,
        files: Option<&DocumentFiles>,
    ) -> Result<ReceiveStart, AuthError> {
        self.limit("documents-upload", token, 60, 60).await?;
        let files = files.ok_or_else(storage_unavailable)?;
        let upload_id = id(upload)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_document)?;
        authorize(&mut tx, &actor, tenant).await?;
        let upload = tx
            .document_upload(tenant, upload_id, true)
            .await?
            .filter(|u| u.created_by == actor.id)
            .ok_or_else(unavailable_document)?;
        require(
            &mut tx,
            tenant,
            actor.id,
            upload.scope_id,
            AccessAction::AttachDocument,
        )
        .await?;
        let declared = u64::try_from(upload.declared_size).map_err(|_| AuthError::unavailable())?;
        let waiting =
            upload.status == "open" || (upload.status == "receiving" && !upload.receive_live);
        if !waiting || upload.past_deadline {
            tx.commit().await?;
            return Ok(ReceiveStart::Settled(Box::new(SettledUpload {
                sha256: upload.sha256.clone().and_then(|s| s.try_into().ok()),
                receipt: UploadReceipt {
                    message: upload_view(&upload).explanation,
                    upload: upload_view(&upload),
                },
                expected: upload.received_size.and_then(|s| u64::try_from(s).ok()),
                digest: Sha256::new(),
                size: 0,
            })));
        }
        if length != Some(declared) {
            return Err(invalid(
                "O tamanho do arquivo enviado é diferente do informado ao abrir o envio. Selecione o arquivo de novo e inicie outro envio.",
            ));
        }
        let lease = Uuid::new_v4();
        if !tx
            .document_upload_begin_receive(tenant, upload.id, lease, RECEIVE_SECONDS)
            .await?
        {
            return Err(not_waiting());
        }
        tx.commit().await?;
        let receiving = match files
            .store
            .receive(tenant, upload.id, lease, declared)
            .await
        {
            Ok(r) => r,
            Err(_) => {
                self.release_receive(tenant, actor.id, upload.id, lease)
                    .await;
                return Err(storage_unavailable());
            }
        };
        Ok(ReceiveStart::Fresh(Box::new(ReceiveTicket {
            tenant,
            actor: actor.id,
            upload: upload.id,
            lease,
            declared,
            receiving,
        })))
    }

    async fn release_receive(&self, tenant: Uuid, actor: Uuid, upload: Uuid, lease: Uuid) {
        let release = async {
            let mut tx = self.store.begin().await?;
            tx.org_set_actor(actor).await?;
            tx.org_set_tenant(tenant).await?;
            tx.document_upload_reopen(tenant, upload, lease).await?;
            tx.commit().await
        };
        let _ = release.await;
    }

    /// Transferência interrompida: nada fica guardado e o envio volta a aguardar.
    pub async fn document_receive_abort(&self, ticket: ReceiveTicket) -> AuthError {
        let ReceiveTicket {
            tenant,
            actor,
            upload,
            lease,
            receiving,
            ..
        } = ticket;
        drop(receiving);
        self.release_receive(tenant, actor, upload, lease).await;
        interrupted()
    }

    /// Arquivo completo: conferência da reserva, inspeção sem conexão com o banco e
    /// decisão numa transação nova (revisão 010-fix3, I1).
    ///
    /// A reserva é conferida antes de o arquivo entrar na quarentena desta transferência
    /// (o lugar do arquivo é próprio da reserva; uma transferência vencida nunca toca o
    /// arquivo de outra). A transação da conferência termina antes da inspeção; a da
    /// decisão trava o envio e confere de novo situação e reserva antes de gravar. Em
    /// qualquer falha a tentativa é desfeita: a reserva é liberada para nova transferência
    /// e o arquivo, se não ficou registrado, é apagado.
    pub async fn document_receive_finish(
        &self,
        ticket: ReceiveTicket,
        files: &DocumentFiles,
    ) -> Result<ReceiveOutcome, AuthError> {
        let ReceiveTicket {
            tenant,
            actor,
            upload: upload_id,
            lease,
            declared,
            receiving,
        } = ticket;
        let finished = match receiving.finish().await {
            Ok(f) => f,
            Err(_) => {
                self.release_receive(tenant, actor, upload_id, lease).await;
                return Err(storage_unavailable());
            }
        };
        let reserved = async {
            let mut tx = self.store.begin().await?;
            tx.org_set_actor(actor).await?;
            tx.org_set_tenant(tenant).await?;
            let upload = tx.document_upload(tenant, upload_id, false).await?;
            tx.commit().await?;
            Ok::<_, AuthError>(upload)
        }
        .await;
        let upload = match reserved {
            Ok(Some(upload)) => upload,
            Ok(None) => return Err(AuthError::unavailable()),
            Err(error) => {
                drop(finished);
                self.release_receive(tenant, actor, upload_id, lease).await;
                return Err(error);
            }
        };
        if upload.status != "receiving" || upload.receive_lease != Some(lease) {
            // Reserva perdida: o arquivo desta transferência é apagado sem tocar outro.
            drop(finished);
            return Err(not_waiting());
        }
        let received = match finished.place().await {
            Ok(r) => r,
            Err(_) => {
                self.release_receive(tenant, actor, upload_id, lease).await;
                return Err(storage_unavailable());
            }
        };
        let decided = async {
            // Inspeção sem transação aberta nem conexão emprestada.
            let found = match rules::ensure_size(declared, received.size) {
                Err(rejection) => Err(rejection),
                Ok(()) => {
                    let bytes = files
                        .store
                        .quarantined(tenant, upload_id, Some(lease), &received.sha256)
                        .await
                        .map_err(|_| storage_unavailable())?;
                    let slots = self.store.inspection_slots();
                    let gate = Gate::company(&slots, tenant, upload_id, INSPECTION_QUEUE_SECONDS);
                    Ok(inspect_async(upload.original_name.clone(), bytes, files, gate).await?)
                }
            };
            let mut tx = self.store.begin().await?;
            tx.org_set_actor(actor).await?;
            tx.org_set_tenant(tenant).await?;
            let upload = tx
                .document_upload(tenant, upload_id, true)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            if upload.status != "receiving" || upload.receive_lease != Some(lease) {
                return Err(not_waiting());
            }
            let settled = match &found {
                Err(rejection) => {
                    settle(
                        &mut tx,
                        files,
                        &upload,
                        tenant,
                        &received,
                        None,
                        None,
                        Err(*rejection),
                        ScanOutcome::Unavailable,
                        None,
                        Removed::default(),
                        Decider::Person(actor),
                    )
                    .await?
                }
                Ok(found) => {
                    settle(
                        &mut tx,
                        files,
                        &upload,
                        tenant,
                        &received,
                        Some(found.bytes.as_slice()),
                        found.served.as_deref(),
                        found.inspected,
                        found.scan,
                        found.postponed,
                        found.removed,
                        Decider::Person(actor),
                    )
                    .await?
                }
            };
            let current = tx
                .document_upload(tenant, upload_id, false)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            let removed = found.as_ref().map_or(Removed::default(), |f| f.removed);
            let queued = found
                .as_ref()
                .is_ok_and(|f| f.postponed == Some(Postponed::Queued));
            Ok::<_, AuthError>((tx, settled, current, (removed, queued)))
        }
        .await;
        let (tx, settled, current, (removed, queued)) = match decided {
            Ok(v) => v,
            Err(error) => {
                self.abandon_attempt(files, tenant, actor, upload_id, lease)
                    .await;
                return Err(error);
            }
        };
        if let Err(error) = tx.commit().await {
            self.abandon_attempt(files, tenant, actor, upload_id, lease)
                .await;
            return Err(error.into());
        }
        if matches!(settled, Settled::Rejected(_) | Settled::Accepted { .. }) {
            files.store.discard(tenant, upload_id, Some(lease)).await;
        }
        let view = upload_view(&current);
        let mut message = view.explanation.clone();
        // Revisão 010-fix6 (m5): a espera é pelo envio anterior da própria pessoa, não por
        // servidor ocupado.
        if queued && matches!(settled, Settled::Quarantined) {
            message = "Outro PDF seu está sendo inspecionado agora; cada pessoa tem um PDF inspecionado por vez. Este arquivo entrou na fila, em quarentena, e será inspecionado em seguida, sem nada para você fazer. Acompanhe a situação nesta lista.".to_owned();
        }
        if let (Settled::Accepted { copied: true, .. }, Some(notice)) =
            (settled, removed_notice(removed))
        {
            message.push(' ');
            message.push_str(&notice);
        }
        Ok(ReceiveOutcome {
            settled,
            receipt: UploadReceipt {
                message,
                upload: view,
            },
        })
    }

    /// Inspeção do arquivo de um envio em conflito antes da transação da decisão: leitura
    /// e conferência numa transação curta (dono, situação, direito de anexar), conexão
    /// devolvida, inspeção. `None` quando a conferência falha: a transação da decisão
    /// devolve o erro correspondente.
    async fn conflict_preinspection(
        &self,
        token: &str,
        command: &DocumentCommand,
        upload_id: &str,
        files: &DocumentFiles,
    ) -> Result<Option<([u8; 32], Inspection)>, AuthError> {
        let Ok(upload_id) = id(upload_id) else {
            return Ok(None);
        };
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let (org, _) = checked_context(&mut tx, &actor, command.context()).await?;
        let tenant = org.tenant_id;
        let Some(upload) = tx
            .document_upload(tenant, upload_id, false)
            .await?
            .filter(|u| {
                u.created_by == actor.id
                    && u.status == "conflict"
                    && u.inspection_attempts < INSPECTION_ATTEMPTS
            })
        else {
            return Ok(None);
        };
        // Versão do documento conferida antes de gastar uma inspeção (revisão 010-fix4,
        // m7): comando com versão antiga falha na transação da decisão de qualquer forma.
        let expected = match command {
            DocumentCommand::ResolveConflict {
                expected_version, ..
            } => *expected_version,
            _ => return Ok(None),
        };
        let current = match upload.document_id {
            Some(document) => tx.document(tenant, document, false).await?,
            None => None,
        };
        if !current.is_some_and(|d| d.status == "active" && d.version == expected) {
            return Ok(None);
        }
        let now = tx.now().await?;
        let allowed = access::permitted(
            &mut tx,
            tenant,
            actor.id,
            upload.scope_id,
            AccessAction::AttachDocument,
            now,
        )
        .await?;
        tx.commit().await?;
        let Some(sha) = upload
            .sha256
            .clone()
            .and_then(|s| <[u8; 32]>::try_from(s).ok())
        else {
            return Ok(None);
        };
        if !allowed {
            return Ok(None);
        }
        let bytes = files
            .store
            .quarantined(tenant, upload.id, upload.content_lease, &sha)
            .await
            .map_err(|_| storage_unavailable())?;
        let slots = self.store.inspection_slots();
        let gate = Gate::company(&slots, tenant, upload.id, INSPECTION_QUEUE_SECONDS);
        let inspection = inspect_async(upload.original_name.clone(), bytes, files, gate).await?;
        // Prazo vencido conta contra o arquivo também aqui (revisão 010-fix4, m7), em
        // transação própria: o comando falha, mas a tentativa fica registrada.
        if inspection.postponed == Some(Postponed::Deadline) {
            let mut tx = self.store.begin().await?;
            tx.org_set_actor(actor.id).await?;
            tx.org_set_tenant(tenant).await?;
            let attempts = upload.inspection_attempts.saturating_add(1);
            tx.document_upload_conflict_attempt(tenant, upload.id, &sha, attempts)
                .await?;
            tx.commit().await?;
        }
        Ok(Some((sha, inspection)))
    }

    /// Desfaz uma tentativa que falhou depois de colocar o arquivo na quarentena: libera
    /// a reserva e apaga o arquivo se ele não ficou registrado no envio. Se o resultado
    /// da transação for incerto e o arquivo tiver sido registrado, ele é mantido.
    async fn abandon_attempt(
        &self,
        files: &DocumentFiles,
        tenant: Uuid,
        actor: Uuid,
        upload: Uuid,
        lease: Uuid,
    ) {
        let release = async {
            let mut tx = self.store.begin().await?;
            tx.org_set_actor(actor).await?;
            tx.org_set_tenant(tenant).await?;
            tx.document_upload_reopen(tenant, upload, lease).await?;
            let current = tx.document_upload(tenant, upload, false).await?;
            tx.commit().await?;
            Ok::<_, canteiro_persistence::auth::AuthStoreError>(current.map(|u| u.content_lease))
        };
        if let Ok(Some(owner)) = release.await
            && owner != Some(lease)
        {
            files.store.discard(tenant, upload, Some(lease)).await;
        }
    }

    /// Entrega uma versão pelo endereço temporário. Qualquer falha de vínculo, empresa,
    /// sessão, direito ou identificador tem a mesma resposta.
    pub async fn document_download(
        &self,
        token: &str,
        link: &str,
        files: Option<&DocumentFiles>,
    ) -> Result<DownloadFile, AuthError> {
        self.limit("documents-download", token, 120, 60).await?;
        let files = files.ok_or_else(unavailable_document)?;
        let mut parts = link.split('.');
        let (Some(version), Some(mode), Some(expires), Some(mac), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(unavailable_document());
        };
        let version = Uuid::parse_str(version).map_err(|_| unavailable_document())?;
        let preview = match mode {
            "p" => true,
            "d" => false,
            _ => return Err(unavailable_document()),
        };
        let expires: i64 = expires.parse().map_err(|_| unavailable_document())?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_document)?;
        let expected = link_token(
            self.key.as_ref().as_ref(),
            version,
            tenant,
            actor.session,
            preview,
            expires,
        );
        if !crypto::equal(&expected, link) || !link.ends_with(mac) {
            return Err(unavailable_document());
        }
        let now = tx.now().await?;
        if now.timestamp() > expires {
            return Err(link_expired());
        }
        authorize(&mut tx, &actor, tenant)
            .await
            .map_err(|_| unavailable_document())?;
        let stored = tx
            .document_version(tenant, version)
            .await?
            .ok_or_else(unavailable_document)?;
        require(
            &mut tx,
            tenant,
            actor.id,
            stored.scope_id,
            AccessAction::View,
        )
        .await?;
        let format = MediaFormat::from_mime(&stored.media_type).ok_or_else(unavailable_document)?;
        if preview && !format.previewable() {
            return Err(unavailable_document());
        }
        // Só a cópia segura (PDF) ou a própria imagem é entregue; o original de um PDF
        // nunca sai do armazenamento.
        let Some((key, sha)) = deliverable(&stored).map(|(k, s)| (k.to_owned(), s.to_vec())) else {
            return Err(legacy_pdf());
        };
        let bytes = match files.store.read(&key, &sha).await {
            Ok(bytes) => bytes,
            Err(StoreError::Integrity | StoreError::Missing) => {
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        "document_integrity_failed",
                        DOCUMENT,
                        Some(stored.document_id),
                    )
                    .scope(Some(stored.scope_id))
                    .after("numero_versao", stored.number)
                    .after("hash", rules::hex(&sha)),
                )
                .await?;
                tx.commit().await?;
                return Err(integrity_failed());
            }
            Err(_) => return Err(storage_unavailable()),
        };
        // Imagem para quem só consulta sai sem metadados de localização (revisão 028-fix,
        // I-A; decisão 0026, D15): a coordenada fica com quem registra ou confere.
        let mut cleaned = false;
        let bytes = if format.mime().starts_with("image/")
            && !access::permitted(
                &mut tx,
                tenant,
                actor.id,
                stored.scope_id,
                AccessAction::RecordExecution,
                now,
            )
            .await?
            && !access::permitted(
                &mut tx,
                tenant,
                actor.id,
                stored.scope_id,
                AccessAction::ReviewMeasurement,
                now,
            )
            .await?
        {
            cleaned = true;
            canteiro_domain::quality::without_location(&bytes).ok_or_else(location_unclean)?
        } else {
            bytes
        };
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new(
                if preview {
                    "document_previewed"
                } else {
                    "document_downloaded"
                },
                DOCUMENT,
                Some(stored.document_id),
            )
            .scope(Some(stored.scope_id))
            .after("numero_versao", stored.number)
            .after("hash", rules::hex(&sha))
            .after("hash_original", rules::hex(&stored.sha256))
            .after("sem_localizacao", cleaned),
        )
        .await?;
        tx.commit().await?;
        Ok(DownloadFile {
            bytes,
            media_type: format.mime(),
            file_name: stored.original_name,
            inline: preview,
        })
    }
}

/// Resumo de uma rodada do verificador, sem conteúdo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanSummary {
    pub accepted: u32,
    pub rejected: u32,
    pub quarantined: u32,
    pub conflicts: u32,
    pub skipped: u32,
    /// Envios cuja decisão falhou nesta rodada; continuam em quarentena e voltam à fila
    /// quando a reserva do verificador vence.
    pub failed: u32,
    pub expired: i64,
    /// Envios suspensos encerrados no fim do prazo, sem inspeção (revisão 010-fix6, I1).
    pub held_expired: u32,
}

/// Processo automático: nova verificação dos arquivos em quarentena e encerramento
/// dos envios sem arquivo após o prazo.
#[derive(Clone)]
pub struct DocumentWorker {
    jobs: DocumentJobs,
    files: DocumentFiles,
}

impl DocumentWorker {
    pub fn new(jobs: DocumentJobs, files: DocumentFiles) -> Self {
        Self { jobs, files }
    }

    pub async fn run_once(&self, batch: i32) -> Result<ScanSummary, AuthError> {
        let mut summary = ScanSummary {
            expired: self.jobs.expire(1000).await?,
            ..ScanSummary::default()
        };
        for (tenant, upload) in self.jobs.ready(batch).await? {
            let lease = Uuid::new_v4();
            if !self.jobs.claim(tenant, upload, lease, 120).await? {
                summary.skipped += 1;
                continue;
            }
            // A falha de um envio não interrompe os demais da rodada.
            match self.process(tenant, upload, lease).await {
                Ok(Some(Settled::Accepted { .. })) => summary.accepted += 1,
                Ok(Some(Settled::Rejected(_))) => summary.rejected += 1,
                Ok(Some(Settled::Quarantined)) => summary.quarantined += 1,
                Ok(Some(Settled::Conflict)) => summary.conflicts += 1,
                Ok(Some(Settled::Expired)) => summary.held_expired += 1,
                Ok(None) => summary.skipped += 1,
                Err(_) => summary.failed += 1,
            }
        }
        Ok(summary)
    }

    /// Encerra o envio suspenso cujo prazo terminou: "não foi possível inspecionar", sem
    /// recusa do arquivo por defeito, com registro na auditoria, aviso à pessoa e o arquivo
    /// apagado da quarentena depois do commit (revisão 010-fix6, I1).
    async fn expire_held(
        &self,
        tenant: Uuid,
        upload_id: Uuid,
        lease: Uuid,
    ) -> Result<Option<Settled>, AuthError> {
        let mut tx = self.jobs.begin(tenant).await?;
        let Some(upload) = tx.document_upload(tenant, upload_id, true).await? else {
            return Ok(None);
        };
        if upload.status != "quarantined"
            || upload.scan_lease != Some(lease)
            || !upload.inspection_held
            || !tx.document_upload_expire_held(tenant, upload_id).await?
        {
            return Ok(None);
        }
        let proposal = proposal_upload(&mut tx, tenant, &upload).await?;
        let sequence = audit(
            &mut tx,
            tenant,
            Decider::Job,
            AuditDraft::new("document_inspection_expired", UPLOAD, Some(upload_id))
                .scope(Some(upload.scope_id))
                .after_if(proposal, "documento_de_proposta", true)
                .after("arquivo", upload.original_name.clone())
                .after(
                    "hash",
                    upload.sha256.as_deref().map(rules::hex).unwrap_or_default(),
                )
                .after(
                    "motivo",
                    "inspeção suspensa por falha do servidor até o fim do prazo; arquivo não inspecionado, não registrado e apagado da quarentena",
                ),
        )
        .await?;
        protection::notify(
            &mut tx,
            tenant,
            upload.created_by,
            "document_inspection_expired",
            sequence,
        )
        .await?;
        tx.commit().await?;
        self.files
            .store
            .discard(tenant, upload_id, upload.content_lease)
            .await;
        Ok(Some(Settled::Expired))
    }

    /// Inspeção de um envio em quarentena. A leitura e a conferência do envio usam uma
    /// transação curta; a inspeção roda sem conexão; a decisão trava o envio e confere
    /// de novo situação, reserva do trabalho e hash antes de gravar (revisão 010-fix3, I1).
    async fn process(
        &self,
        tenant: Uuid,
        upload_id: Uuid,
        lease: Uuid,
    ) -> Result<Option<Settled>, AuthError> {
        let claimed = |upload: &StoredUpload| {
            upload.status == "quarantined" && upload.scan_lease == Some(lease)
        };
        let upload = {
            let mut tx = self.jobs.begin(tenant).await?;
            let upload = tx.document_upload(tenant, upload_id, false).await?;
            tx.commit().await?;
            match upload {
                Some(upload) if claimed(&upload) => upload,
                _ => return Ok(None),
            }
        };
        // Suspenso no fim do prazo (o único caso em que entra na fila): encerrado sem
        // inspeção. A retomada é só por comando do operador (revisão 010-fix6, I1).
        if upload.inspection_held {
            return self.expire_held(tenant, upload_id, lease).await;
        }
        let (Some(sha), Some(size)) = (upload.sha256.clone(), upload.received_size) else {
            return Ok(None);
        };
        let sha: [u8; 32] = sha.try_into().map_err(|_| AuthError::unavailable())?;
        let received = Received {
            size: u64::try_from(size).unwrap_or_default(),
            sha256: sha,
        };
        let content_lease = upload.content_lease;
        let found = match self
            .files
            .store
            .quarantined(tenant, upload_id, content_lease, &sha)
            .await
        {
            Ok(bytes) => {
                let slots = self.jobs.inspection_slots();
                let gate = Gate::company(&slots, tenant, upload_id, JOB_QUEUE_SECONDS);
                Some(inspect_async(upload.original_name.clone(), bytes, &self.files, gate).await?)
            }
            Err(_) => None,
        };
        let mut tx = self.jobs.begin(tenant).await?;
        let Some(upload) = tx.document_upload(tenant, upload_id, true).await? else {
            return Ok(None);
        };
        if !claimed(&upload)
            || upload.sha256.as_deref() != Some(sha.as_slice())
            || upload.content_lease != content_lease
        {
            return Ok(None);
        }
        let settled = match &found {
            Some(found) => {
                settle(
                    &mut tx,
                    &self.files,
                    &upload,
                    tenant,
                    &received,
                    Some(found.bytes.as_slice()),
                    found.served.as_deref(),
                    found.inspected,
                    found.scan,
                    found.postponed,
                    found.removed,
                    Decider::Job,
                )
                .await?
            }
            // Arquivo ilegível agora (ausente, alterado ou armazenamento fora do ar): nunca
            // é liberado e conta como verificação não concluída. Depois do limite de
            // tentativas o envio é recusado pedindo novo envio, sem atribuir ao arquivo
            // um defeito que ele não tem.
            None => {
                settle(
                    &mut tx,
                    &self.files,
                    &upload,
                    tenant,
                    &received,
                    None,
                    None,
                    Ok(
                        MediaFormat::from_mime(upload.media_type.as_deref().unwrap_or_default())
                            .unwrap_or(MediaFormat::Pdf),
                    ),
                    ScanOutcome::Unavailable,
                    None,
                    Removed::default(),
                    Decider::Job,
                )
                .await?
            }
        };
        tx.commit().await?;
        if matches!(settled, Settled::Rejected(_) | Settled::Accepted { .. }) {
            self.files
                .store
                .discard(tenant, upload_id, content_lease)
                .await;
        }
        Ok(Some(settled))
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    /// Revisão 029-fix, m-5: a recusa da imagem que não pode ser limpa dá saída a quem
    /// consulta, sem supor que o documento é da obra.
    #[test]
    fn unclean_image_refusal_names_a_real_exit() {
        let e = location_unclean();
        assert_eq!(e.code(), "document_location_unclean");
        assert!(
            e.message()
                .contains("Peça a quem envia arquivos neste local que envie a imagem de novo"),
            "{}",
            e.message()
        );
        assert!(e.message().contains("PNG ou JPEG comum"), "{}", e.message());
        assert!(!e.message().contains("abra o arquivo"), "{}", e.message());
        assert!(!e.message().contains("nesta obra"), "{}", e.message());
    }

    #[test]
    fn link_is_bound_to_version_company_session_mode_and_deadline() {
        let key = [7_u8; 32];
        let (v, t, s) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let base = link_token(&key, v, t, s, false, 100);
        assert!(base.starts_with(&format!("{v}.d.100.")));
        for other in [
            link_token(&key, Uuid::from_u128(9), t, s, false, 100),
            link_token(&key, v, Uuid::from_u128(9), s, false, 100),
            link_token(&key, v, t, Uuid::from_u128(9), false, 100),
            link_token(&key, v, t, s, true, 100),
            link_token(&key, v, t, s, false, 101),
            link_token(&[8; 32], v, t, s, false, 100),
        ] {
            assert_ne!(
                other.rsplit('.').next(),
                base.rsplit('.').next(),
                "cada elemento muda a assinatura"
            );
        }
        // A sessão e a empresa não aparecem no endereço.
        assert!(!base.contains(&t.to_string()) && !base.contains(&s.to_string()));
    }

    #[test]
    fn every_upload_status_explains_what_to_do() {
        let held = [(UploadStatus::Quarantined, true, false)];
        // Suspenso encerrado no fim do prazo: tem o conteúdo descrito.
        let lapsed = [(UploadStatus::Expired, false, true)];
        for (status, held, received) in UploadStatus::ALL
            .iter()
            .map(|s| (*s, false, false))
            .chain(held)
            .chain(lapsed)
        {
            let upload = StoredUpload {
                id: Uuid::nil(),
                scope_id: Uuid::nil(),
                document_id: None,
                expected_document_version: None,
                title: Some("Memorial".into()),
                category: Some("memorial".into()),
                description: "Descrição".into(),
                original_name: "a.pdf".into(),
                declared_size: 10,
                status: status.as_str().into(),
                receive_lease: None,
                receive_attempts: 0,
                received_size: None,
                sha256: received.then(|| vec![1; 32]),
                media_type: None,
                rejection: (status == UploadStatus::Rejected).then(|| "malware".into()),
                scanner: None,
                scan_attempts: 0,
                inspection_attempts: 0,
                inspection_failures: 0,
                inspection_held: held,
                inspection_hold_deadline: held.then(Utc::now),
                scan_lease: None,
                content_lease: None,
                version_id: None,
                version_number: Some(2),
                created_by: Uuid::nil(),
                created_at: Utc::now(),
                expires_at: Utc::now(),
                finished_at: None,
                receive_live: false,
                past_deadline: false,
            };
            let view = upload_view(&upload);
            assert!(view.explanation.ends_with('.'), "{status:?}");
            assert!(!view.explanation.contains('\u{2014}'));
            assert!(!view.explanation.contains('\u{2013}'));
            // Revisão 010-fix6 (I1 e m4): o texto diz só o que o servidor garante.
            assert_eq!(view.discardable, held, "{status:?}");
            if held {
                assert!(
                    view.explanation
                        .contains("leitor de PDF do servidor falhou")
                );
                assert!(view.explanation.contains("conta no seu limite"));
                assert!(view.explanation.contains("descarte este envio"));
                assert!(
                    view.explanation
                        .contains("só recomeça se a equipe de operação")
                );
                assert!(!view.explanation.contains("sozinha"));
                // Revisão 010-fix7 (m6): a data é a partir de quando, não a do encerramento.
                assert!(view.explanation.contains("a partir de"));
                assert!(!view.explanation.contains("não conta"));
            }
            if received {
                assert!(view.explanation.contains("Não foi possível inspecionar"));
                assert!(view.explanation.contains("não foi considerado defeituoso"));
                assert!(view.explanation.contains("Envie o arquivo de novo"));
            }
        }
    }

    /// Revisão 010-fix6 (m3): o momento mostrado é o da cota que libera por último, com o
    /// minuto arredondado para cima.
    #[test]
    fn pdf_quota_shows_the_latest_reopening_rounded_up() {
        use chrono::TimeZone;
        let at = |h, m, s| Utc.with_ymd_and_hms(2026, 3, 10, h, m, s).unwrap();
        // 15:20:10 UTC = 12:20:10 em Brasília: mostra 12:21.
        assert_eq!(brasilia_from(at(15, 20, 10)), "10/03/2026 12:21");
        assert_eq!(brasilia_from(at(15, 20, 0)), "10/03/2026 12:20");
        let usage = PdfUsage {
            person: (PDF_UPLOADS_PER_PERSON_HOUR, Some(at(15, 5, 30))),
            company: (PDF_UPLOADS_PER_COMPANY_HOUR, Some(at(15, 40, 1))),
            everywhere: (1, Some(at(15, 1, 0))),
        };
        let refusal = pdf_quota_refusal(&usage).unwrap();
        println!("{}", refusal.message());
        assert!(refusal.message().contains("A empresa iniciou"));
        assert!(refusal.message().contains("a partir de 10/03/2026 12:41"));
        let only_person = PdfUsage {
            company: (0, None),
            ..usage
        };
        let refusal = pdf_quota_refusal(&only_person).unwrap();
        assert!(refusal.message().contains("a partir de 10/03/2026 12:06"));
        assert!(
            pdf_quota_refusal(&PdfUsage {
                person: (0, None),
                company: (0, None),
                everywhere: (0, None),
            })
            .is_none()
        );
    }

    fn stored_version(media: &str, served: bool) -> StoredVersion {
        StoredVersion {
            id: Uuid::nil(),
            document_id: Uuid::nil(),
            number: 1,
            sha256: vec![1; 32],
            size_bytes: 10,
            media_type: media.into(),
            original_name: "a.pdf".into(),
            description: "Descrição".into(),
            storage_key: "objects/original".into(),
            served_sha256: served.then(|| vec![2; 32]),
            served_size: served.then_some(12),
            served_storage_key: served.then(|| "objects/copia".into()),
            scanner: "structural-1".into(),
            created_by: Uuid::nil(),
            author_email: None,
            received_at: Utc::now(),
            accepted_at: Utc::now(),
            scope_id: Uuid::nil(),
            document_status: "active".into(),
            current_version_id: Uuid::nil(),
        }
    }

    /// Decisão 0007: de um PDF só a cópia segura é entregue; PDF registrado antes da
    /// cópia não tem entrega; imagem é entregue como enviada.
    #[test]
    fn only_the_safe_copy_of_a_pdf_is_ever_delivered() {
        let pdf = stored_version("application/pdf", true);
        assert_eq!(
            deliverable(&pdf),
            Some(("objects/copia", [2_u8; 32].as_slice()))
        );
        let view = version_view(&pdf);
        assert!(view.downloadable);
        assert_eq!(view.served_sha256, Some(rules::hex(&[2; 32])));
        let legacy = stored_version("application/pdf", false);
        assert_eq!(deliverable(&legacy), None);
        assert!(!version_view(&legacy).downloadable);
        assert!(legacy_pdf().message.contains("Envie o arquivo de novo"));
        let image = stored_version("image/png", false);
        assert_eq!(
            deliverable(&image),
            Some(("objects/original", [1_u8; 32].as_slice()))
        );
    }

    #[test]
    fn inspection_slots_follow_memory() {
        assert_eq!(memory_slots("MemTotal:        3900000 kB\n"), Some(1));
        assert_eq!(
            memory_slots("MemFree: 1 kB\nMemTotal: 16000000 kB\n"),
            Some(7)
        );
        assert_eq!(memory_slots("MemTotal: muito\n"), None);
        assert!((1..=4).contains(&inspection_capacity()));
    }

    /// Sem vaga de empresa (sem banco), espera padrão.
    fn any() -> Gate<'static> {
        Gate::process_only(StdDuration::from_secs(INSPECTION_QUEUE_SECONDS))
    }

    fn files_for_tests() -> DocumentFiles {
        let root = std::env::temp_dir().join(format!("canteiro-inspect-{}", Uuid::new_v4()));
        DocumentFiles {
            store: crate::files::ObjectStore::open(&root).unwrap(),
            scanner: crate::files::Scanner::Structural,
            pdf: crate::pdf_sandbox::built_for_tests(),
        }
    }

    /// Prazo da inspeção e vagas ocupadas adiam a inspeção (revisão 010-fix3, m6 e I1):
    /// o leitor isolado é morto e nada é recusado de vez. Dentro do prazo, o PDF sai com
    /// a cópia segura.
    #[tokio::test]
    async fn inspection_deadline_and_busy_queue_postpone_and_copy_is_produced_in_time() {
        use canteiro_domain::documents::samples;
        let files = files_for_tests();
        // Arquivo que leva segundos para ser lido (trailer com 300 mil chaves).
        let started = std::time::Instant::now();
        let late = inspect_within(
            "a.pdf".into(),
            samples::pdf_huge_trailer(300_000),
            &files,
            StdDuration::from_millis(1),
            Gate::process_only(StdDuration::from_secs(5)),
        )
        .await
        .unwrap();
        // Prazo externo vencido: tempo do servidor, não do arquivo (revisão 010-fix6, m8).
        assert_eq!(late.postponed, Some(Postponed::Server(Failure::Cancelled)));
        assert!(!Failure::Cancelled.counts_against_file());
        assert_eq!(late.served, None);
        assert!(started.elapsed() < StdDuration::from_secs(5));
        // Leitor isolado quebrado: adiado como falha do servidor, sem contar contra o
        // arquivo (revisão 010-fix4, I3).
        let broken = DocumentFiles {
            pdf: crate::pdf_sandbox::Sandbox::new("/bin/false").unwrap(),
            ..files.clone()
        };
        let failed = inspect_async("a.pdf".into(), samples::pdf("x"), &broken, any())
            .await
            .unwrap();
        assert_eq!(failed.postponed, Some(Postponed::Server(Failure::Crashed)));
        // Todas as vagas ocupadas: espera limitada e adiamento sem contar tentativa. Todas
        // as vagas, e não só as livres agora: outros testes do processo podem estar com
        // alguma e devolvê-la durante a espera.
        let held = inspection_permits()
            .acquire_many_owned(u32::try_from(inspection_capacity()).unwrap())
            .await
            .unwrap();
        let busy = inspect_within(
            "a.pdf".into(),
            samples::pdf("x"),
            &files,
            StdDuration::from_secs(30),
            Gate::process_only(StdDuration::from_millis(50)),
        )
        .await
        .unwrap();
        assert_eq!(busy.postponed, Some(Postponed::Busy));
        drop(held);
        let found = inspect_async(
            "a.pdf".into(),
            samples::pdf_generator_style(samples::Generator::Quartz, "x"),
            &files,
            any(),
        )
        .await
        .unwrap();
        assert_eq!(found.postponed, None);
        assert_eq!(found.inspected, Ok(MediaFormat::Pdf));
        assert!(matches!(found.scan, ScanOutcome::Clean { .. }));
        assert!(
            found
                .served
                .is_some_and(|copy| copy.starts_with(b"%PDF-1.7\n1 0 obj"))
        );
        // Conteúdo malicioso no original recusa o envio mesmo que a cópia o descarte.
        let infected = inspect_async("a.pdf".into(), samples::pdf_with_eicar(), &files, any())
            .await
            .unwrap();
        assert_eq!(infected.scan, ScanOutcome::Infected);
        // PNG e JPEG não passam pelo leitor isolado.
        let png = inspect_async("a.png".into(), samples::png(4, 4), &broken, any())
            .await
            .unwrap();
        assert_eq!((png.inspected, png.postponed), (Ok(MediaFormat::Png), None));
    }

    /// Leitor isolado de teste que responde `answer` como o primeiro filho verdadeiro,
    /// executável pelo usuário de serviço do filho. Simula o primeiro filho comprometido
    /// pelo arquivo: o segundo filho, que confere a cópia, é o programa verdadeiro (um
    /// processo novo, que o primeiro não alcança).
    fn forged_reader(answer: &[u8]) -> (std::path::PathBuf, DocumentFiles) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("canteiro-forjado-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let real = crate::pdf_sandbox::built_for_tests();
        let mut script = format!(
            "#!/bin/bash\nif [ \"$1\" = {} ]; then exec {} \"$@\"; fi\nprintf '",
            crate::pdf_sandbox::CONFORM_ARG,
            real.program().display()
        )
        .into_bytes();
        for b in answer {
            script.extend_from_slice(format!("\\x{b:02x}").as_bytes());
        }
        script.extend_from_slice(b"'\n");
        let path = dir.join("forjado");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let files = DocumentFiles {
            pdf: crate::pdf_sandbox::Sandbox::new(&path).unwrap(),
            ..files_for_tests()
        };
        (dir, files)
    }

    /// Revisão 010-fix4 (I4): leitor isolado que devolve cópia com cadeia em
    /// `/FontMatrix` de fonte Type 1 (carga do CVE-2024-4367). O servidor confere de novo a
    /// lista de permissão e a tipagem e recusa; a mesma cópia com cabeçalho de outra versão
    /// do leitor é falha do servidor, sem contar contra o arquivo.
    #[tokio::test]
    async fn r5_parent_rechecks_copy_typing() {
        use canteiro_domain::documents::samples;
        let mut objects = samples::page_objects_for_tests();
        objects[4] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontMatrix [1 2 3 4 5 (0\\); alert\\('canteiro'\\))] >>".to_vec();
        let forged = samples::pdf_from(&objects, "");
        let body = |head: Vec<u8>| {
            let mut answer = head;
            answer.extend_from_slice(b"isolamento 65534 1 0 1000\n");
            answer.extend_from_slice(format!("copia {} 0 0\n", forged.len()).as_bytes());
            answer.extend_from_slice(&forged);
            answer
        };
        let (dir, files) = forged_reader(&body(crate::pdf_sandbox::header()));
        let found = inspect_async("a.pdf".into(), samples::pdf("x"), &files, any())
            .await
            .unwrap();
        println!(
            "cópia forjada pelo filho: formato {:?}, entregue {}",
            found.inspected,
            found.served.is_some()
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.inspected, Err(Rejection::Uninspectable));
        assert_eq!(found.served, None);
        let (dir, files) = forged_reader(&body(b"canteiro-pdf-sandbox 1\n".to_vec()));
        let older = inspect_async("a.pdf".into(), samples::pdf("x"), &files, any())
            .await
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(older.postponed, Some(Postponed::Server(Failure::Version)));
    }
}
