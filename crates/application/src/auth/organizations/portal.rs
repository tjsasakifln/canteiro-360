//! #58. Quem recebe um item vê só esse item. Aceitar não concede papel.
use super::{
    authorized_requests::entity,
    contract_start::today,
    documents::DocumentDownload,
    projects::{RecordAccess, operation_id, reason, record_denied, repeated_conflict},
    *,
};
use canteiro_contracts::{
    documents::{DocumentScope, UploadDocument},
    portal::*,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    EntityId, access::AccessAction, measurement_review::VerifiedDocument, portal::*,
};
use canteiro_persistence::portal::{PortalOperation, ShareWrite, StoredShare};
use serde::de::DeserializeOwned;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn read_all<T: DeserializeOwned>(rows: Vec<String>) -> Result<Vec<T>, AuthError> {
    rows.iter()
        .map(|r| serde_json::from_str(r).map_err(|_| AuthError::unavailable()))
        .collect()
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}

/// Compartilhar exige gerir o registro, em qualquer um dos três tipos.
fn may_share(a: &RecordAccess, scope: Uuid, now: OffsetDateTime) -> bool {
    a.permits(scope, AccessAction::View, now)
        && [
            AccessAction::EditProject,
            AccessAction::EditContractRecord,
            AccessAction::ManagePortfolio,
        ]
        .into_iter()
        .any(|action| a.permits(scope, action, now))
}

async fn received(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    share: EntityId,
) -> Result<StoredShare, AuthError> {
    // Um item alheio, vencido ou revogado responde igual a um inexistente.
    tx.portal_share(a.tenant, share.as_uuid())
        .await?
        .filter(|s| s.recipient_id == a.actor.id && s.active)
        .ok_or_else(|| {
            AuthError::new(
                AuthErrorKind::Forbidden,
                "share_unavailable",
                "Este item não está disponível. Ele pode ter vencido ou sido revogado. Fale com quem o enviou.",
            )
        })
}

async fn repeated(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    operation: Uuid,
    fingerprint: &[u8],
) -> Result<Option<PortalReceipt>, AuthError> {
    let Some((actor, print, id)) = tx.portal_operation(a.tenant, operation).await? else {
        return Ok(None);
    };
    if actor != a.actor.id || print != fingerprint {
        return Err(repeated_conflict());
    }
    Ok(Some(PortalReceipt {
        id: entity(id)?,
        repeated: true,
    }))
}

impl AuthService {
    pub async fn share_execute(
        &self,
        token: &str,
        command: ShareCommand,
    ) -> Result<PortalReceipt, AuthError> {
        self.limit("portal-share", token, 30, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("portal-share-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        require_mfa(&a.actor)?;
        let scope = match &command.change {
            ShareChange::Share { scope, .. } => scope.as_uuid(),
            ShareChange::Revoke { share } => {
                tx.portal_share(a.tenant, share.as_uuid())
                    .await?
                    .ok_or_else(record_denied)?
                    .scope_id
            }
        };
        if !may_share(&a, scope, tx.now().await?) {
            return Err(record_denied());
        }
        if let Some(receipt) = repeated(&mut tx, &a, operation, &fingerprint).await? {
            tx.commit().await?;
            return Ok(receipt);
        }
        let op = PortalOperation {
            tenant: a.tenant,
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
        };
        let (id, note) = match &command.change {
            ShareChange::Share {
                recipient,
                input,
                document,
                ..
            } => {
                let day = today(tx.now().await?)?;
                input.validate(day, document.is_some()).map_err(failure)?;
                if recipient.as_uuid() == a.actor.id {
                    return Err(invalid("Escolha outra pessoa para receber o item."));
                }
                let document = match document {
                    Some(reference) => Some(
                        read_all::<VerifiedDocument>(tx.scope_files(a.tenant, scope).await?)?
                            .into_iter()
                            .find(|d| d.reference == *reference)
                            .ok_or_else(|| {
                                invalid("Selecione um arquivo guardado neste registro.")
                            })?,
                    ),
                    None => None,
                };
                if !tx
                    .member_choices(a.tenant)
                    .await?
                    .iter()
                    .any(|m| m.0 == recipient.as_uuid())
                {
                    return Err(invalid(
                        "Convide a pessoa para a empresa antes de compartilhar.",
                    ));
                }
                let id = Uuid::new_v4();
                tx.portal_share_insert(
                    &ShareWrite {
                        id,
                        scope,
                        recipient: recipient.as_uuid(),
                        purpose: input.purpose.key(),
                        title: input.title.trim(),
                        message: input.message.trim(),
                        expires_on: input.expires_on.as_naive_date(),
                        document: document.as_ref().map(|d| {
                            (
                                d.reference.id.as_uuid(),
                                d.reference.version.get(),
                                d.sha256.as_str(),
                            )
                        }),
                    },
                    &op,
                )
                .await?;
                (
                    id,
                    format!("{} até {}. {why}", input.purpose.label(), input.expires_on),
                )
            }
            ShareChange::Revoke { share } => {
                tx.portal_event_insert(
                    share.as_uuid(),
                    PortalEventKind::Revoked.key(),
                    "{}",
                    why,
                    &op,
                )
                .await?;
                (share.as_uuid(), format!("Compartilhamento revogado. {why}"))
            }
        };
        self.locked(&mut tx, token).await?;
        if !may_share(&a, scope, tx.now().await?) {
            return Err(record_denied());
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "portal_compartilhamento",
            Some(id),
            &note.chars().take(500).collect::<String>(),
        )
        .await?;
        tx.commit().await?;
        Ok(PortalReceipt {
            id: entity(id)?,
            repeated: false,
        })
    }

    pub async fn share_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<SharePage, AuthError> {
        self.limit("portal-share-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = SharePage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            scopes: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let now = tx.now().await?;
        page.scopes = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind != "budget" && may_share(&a, s.id, now))
            .map(|s| {
                let kind = match s.kind.as_str() {
                    "project" => "Projeto",
                    "contract" => "Contrato",
                    _ => "Obra",
                };
                Ok((entity(s.id)?, format!("{kind} · {}", s.name)))
            })
            .collect::<Result<_, AuthError>>()?;
        if let Some(scope) = selected {
            let label = page
                .scopes
                .iter()
                .find(|s| s.0 == scope)
                .map(|s| s.1.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(ShareDetail {
                scope,
                label,
                shares: read_all(tx.portal_for_scope(a.tenant, scope.as_uuid()).await?)?,
                people: tx
                    .member_choices(a.tenant)
                    .await?
                    .into_iter()
                    .filter(|m| m.0 != a.actor.id)
                    .map(|(id, email)| Ok((entity(id)?, email)))
                    .collect::<Result<_, AuthError>>()?,
                files: read_all(tx.scope_files(a.tenant, scope.as_uuid()).await?)?,
            });
        }
        tx.commit().await?;
        Ok(page)
    }

    pub async fn portal_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<PortalPage, AuthError> {
        self.limit("portal-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = PortalPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            items: vec![],
            selected: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        if let Some(share) = selected {
            received(&mut tx, &a, share).await?;
            page.selected = selected;
        }
        page.items = read_all(tx.portal_for_recipient(a.tenant, a.actor.id).await?)?;
        for item in &mut page.items {
            // A lista de destinatários é de quem compartilha.
            item.recipient = None;
            item.events.retain(|e| e.kind != PortalEventKind::Opened);
        }
        tx.commit().await?;
        Ok(page)
    }

    pub async fn portal_execute(
        &self,
        token: &str,
        command: PortalCommand,
    ) -> Result<PortalReceipt, AuthError> {
        self.limit("portal-answer", token, 30, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("portal-answer-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let share = received(&mut tx, &a, command.share).await?;
        if let Some(receipt) = repeated(&mut tx, &a, operation, &fingerprint).await? {
            tx.commit().await?;
            return Ok(receipt);
        }
        // A resposta guarda o resumo do arquivo exato que foi oferecido.
        let seal = serde_json::json!({ "sha256": share.document_sha256 }).to_string();
        let (kind, payload) = match &command.answer {
            PortalAnswer::Accept => (PortalEventKind::Accepted, seal),
            PortalAnswer::Decline => (PortalEventKind::Declined, seal),
            PortalAnswer::Propose { input } => {
                input.validate().map_err(failure)?;
                (PortalEventKind::Proposed, json(input)?)
            }
        };
        self.portal_record(
            token,
            tx,
            &a,
            &share,
            kind,
            &payload,
            why,
            (operation, &fingerprint),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn portal_record(
        &self,
        token: &str,
        mut tx: AuthTransaction,
        a: &RecordAccess,
        share: &StoredShare,
        kind: PortalEventKind,
        payload: &str,
        why: &str,
        (operation, fingerprint): (Uuid, &[u8]),
    ) -> Result<PortalReceipt, AuthError> {
        tx.portal_event_insert(
            share.id,
            kind.key(),
            payload,
            why,
            &PortalOperation {
                tenant: a.tenant,
                actor: a.actor.id,
                operation,
                fingerprint,
            },
        )
        .await?;
        self.locked(&mut tx, token).await?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "portal_resposta",
            Some(share.id),
            kind.label(),
        )
        .await?;
        tx.commit().await?;
        Ok(PortalReceipt {
            id: entity(share.id)?,
            repeated: false,
        })
    }

    /// Arquivo do item. Cada abertura confere sessão, prazo e revogação.
    pub async fn portal_file(
        &self,
        token: &str,
        share: EntityId,
    ) -> Result<DocumentDownload, AuthError> {
        self.limit("portal-file", token, 60, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = received(&mut tx, &a, share).await?;
        let (Some(id), Some(version), Some(sha)) =
            (s.document_id, s.document_version, &s.document_sha256)
        else {
            return Err(record_denied());
        };
        let row = tx
            .document_version(a.tenant, id, version)
            .await?
            .filter(|d| d.sha256 == *sha)
            .ok_or_else(record_denied)?;
        let operation = Uuid::new_v4();
        let print = crypto::hash("portal-open-v1", &operation.to_string());
        self.portal_record(
            token,
            tx,
            &a,
            &s,
            PortalEventKind::Opened,
            "{}",
            "Arquivo aberto pela pessoa convidada",
            (operation, &print),
        )
        .await?;
        Ok(DocumentDownload {
            content: row.content,
            sha256: row.sha256,
            content_type: row.content_type,
            file_name: row.file_name,
            preview: false,
        })
    }

    /// Envia um arquivo novo ao registro, com a mesma inspeção dos demais.
    pub async fn portal_upload(
        &self,
        token: &str,
        context: &ReliabilityScope,
        share: EntityId,
        operation_key: &str,
        why: &str,
        (file_name, content): (String, Vec<u8>),
    ) -> Result<PortalReceipt, AuthError> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let operation = operation_id(operation_key)?;
        let why = reason(why)?.to_owned();
        let (mut tx, a) = self.record_access(token, Some(context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = received(&mut tx, &a, share).await?;
        if s.purpose != SharePurpose::Upload.key() {
            return Err(record_denied());
        }
        tx.commit().await?;
        let sent = self
            .document_upload_new(
                token,
                UploadDocument {
                    scope: DocumentScope {
                        organization_id: context.organization_id.clone(),
                        context_version: context.context_version,
                        scope_id: s.scope_id.to_string(),
                    },
                    operation_key: operation_key.to_owned(),
                    document_id: None,
                    expected_version: 0,
                    file_name: file_name.clone(),
                    description: why.clone(),
                    category: "evidence".into(),
                    content_base64: STANDARD.encode(content),
                },
            )
            .await?;
        let payload = serde_json::json!({
            "upload": sent.upload_id, "file_name": file_name, "status": sent.message,
        })
        .to_string();
        let print = crypto::hash("portal-upload-v1", &format!("{}:{why}", sent.upload_id));
        let (mut tx, a) = self.record_access(token, Some(context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = received(&mut tx, &a, share).await?;
        if let Some(receipt) = repeated(&mut tx, &a, operation, &print).await? {
            tx.commit().await?;
            return Ok(receipt);
        }
        self.portal_record(
            token,
            tx,
            &a,
            &s,
            PortalEventKind::Uploaded,
            &payload,
            &why,
            (operation, &print),
        )
        .await
    }
}
