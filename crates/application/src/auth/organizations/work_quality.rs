//! Separação entre apontamento, correção, aceite e comunicação contratual.
use super::{
    access::{Snapshot, zero},
    documents::DocumentDownload,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{reliability::ReliabilityScope, work_quality::*};
use canteiro_domain::{
    ActorId, EntityId, EntityVersion,
    access::{AccessAction, AccessRole, PermissionRequest, authorize as permit_grant},
    contracts::{Contract, InstrumentState},
    parties::{PartyInput, PartyRole},
    work_quality::{
        QualityAttachment, QualityAttachmentKind, QualityKind, QualityRevision, quality_answer,
    },
};
use canteiro_persistence::{
    commercial::CommercialKind,
    work_quality::{QualityDispatchWrite, QualityVersionWrite, WorkQualityKey, WorkQualityScope},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

mod mail;
mod views;

const STAFF: &[AccessRole] = &[
    AccessRole::Manager,
    AccessRole::Inspector,
    AccessRole::TechnicalResponsible,
];
const RECORDERS: &[AccessRole] = &[AccessRole::Inspector, AccessRole::TechnicalResponsible];
const SUPPLIER: &[AccessRole] = &[AccessRole::Supplier];

fn matches_role(
    snapshot: &Snapshot,
    actor: Uuid,
    scope: Uuid,
    roles: &[AccessRole],
    action: AccessAction,
    now: OffsetDateTime,
) -> bool {
    let rights = snapshot.commercial_rights();
    rights.iter().any(|g| {
        g.scope.id == scope
            && g.user_id == actor
            && roles.contains(&g.role)
            && permit_grant(
                g,
                g.source_grant_id
                    .and_then(|id| rights.iter().find(|p| p.id == id)),
                &PermissionRequest {
                    actor_id: actor,
                    scope: g.scope,
                    action,
                    amount: zero(),
                    at: now,
                },
            )
            .is_ok()
    })
}

fn can_staff(a: &RecordAccess, s: WorkQualityScope, now: OffsetDateTime) -> bool {
    a.permits(s.work, AccessAction::View, now)
        && a.permits(s.contract, AccessAction::View, now)
        && (matches_role(
            &a.snapshot,
            a.actor.id,
            s.work,
            STAFF,
            AccessAction::View,
            now,
        ) || matches_role(
            &a.snapshot,
            a.actor.id,
            s.contract,
            &[AccessRole::Manager],
            AccessAction::EditContractRecord,
            now,
        ))
}

/// Relatórios usam a mesma regra da página de qualidade.
pub(super) fn reads_quality(
    a: &RecordAccess,
    work: Uuid,
    contract: Uuid,
    now: OffsetDateTime,
) -> bool {
    can_staff(
        a,
        WorkQualityScope {
            work,
            contract,
            tenant: a.tenant,
        },
        now,
    )
}

fn can_record(snapshot: &Snapshot, actor: Uuid, s: WorkQualityScope, now: OffsetDateTime) -> bool {
    matches_role(
        snapshot,
        actor,
        s.work,
        RECORDERS,
        AccessAction::RecordExecution,
        now,
    ) && snapshot.permits(actor, s.work, AccessAction::View, zero(), now)
        && snapshot.permits(actor, s.contract, AccessAction::View, zero(), now)
}

fn can_send(snapshot: &Snapshot, actor: Uuid, s: WorkQualityScope, now: OffsetDateTime) -> bool {
    matches_role(
        snapshot,
        actor,
        s.contract,
        &[AccessRole::Manager],
        AccessAction::EditContractRecord,
        now,
    ) && snapshot.permits(actor, s.work, AccessAction::View, zero(), now)
        && snapshot.permits(actor, s.contract, AccessAction::View, zero(), now)
}

fn can_accept(a: &RecordAccess, s: WorkQualityScope, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.permits(s.work, AccessAction::TechnicalAccept, now)
        && matches_role(
            &a.snapshot,
            a.actor.id,
            s.work,
            &[AccessRole::TechnicalResponsible],
            AccessAction::TechnicalAccept,
            now,
        )
}

fn supplier_permitted(
    a: &RecordAccess,
    s: WorkQualityScope,
    action: AccessAction,
    now: OffsetDateTime,
) -> bool {
    a.permits(s.work, AccessAction::View, now)
        && matches_role(&a.snapshot, a.actor.id, s.work, SUPPLIER, action, now)
}

#[derive(Deserialize)]
struct ContractSnapshot {
    contract: Contract,
}

async fn started_contract(
    tx: &mut AuthTransaction,
    s: WorkQualityScope,
) -> Result<Contract, AuthError> {
    let v = tx
        .quality_contract_version(s)
        .await?
        .ok_or_else(record_denied)?;
    let row = tx
        .commercial_version(
            s.tenant,
            CommercialKind::Contract,
            s.contract,
            s.contract,
            v,
        )
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let value: ContractSnapshot =
        serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?;
    if value.contract.id().as_uuid() != s.contract
        || value.contract.tenant().as_uuid() != s.tenant
        || value.contract.instrument_state() != InstrumentState::Formalized
    {
        return Err(AuthError::unavailable());
    }
    Ok(value.contract)
}

async fn contractor_contacts(
    tx: &mut AuthTransaction,
    s: WorkQualityScope,
    contract: &Contract,
) -> Result<BTreeSet<String>, AuthError> {
    let Some(contractor) = contract.draft().parties.contractor else {
        return Ok(BTreeSet::new());
    };
    if contractor.tenant.as_uuid() != s.tenant {
        return Err(AuthError::unavailable());
    }
    let Some(row) = tx.party_get(s.tenant, contractor.id.as_uuid()).await? else {
        return Ok(BTreeSet::new());
    };
    let party: PartyInput =
        serde_json::from_str(&row.data).map_err(|_| AuthError::unavailable())?;
    if !party.active || !party.roles.contains(&PartyRole::Supplier) {
        return Ok(BTreeSet::new());
    }
    Ok(party
        .contacts
        .into_iter()
        .filter(|c| !c.email.trim().is_empty())
        .map(|c| c.email.trim().to_ascii_lowercase())
        .collect())
}

async fn valid_recipient(
    tx: &mut AuthTransaction,
    snapshot: &Snapshot,
    s: WorkQualityScope,
    contract: &Contract,
    actor: Uuid,
    email: &str,
) -> Result<bool, AuthError> {
    if email.trim().len() > 254
        || !contractor_contacts(tx, s, contract)
            .await?
            .contains(&email.trim().to_ascii_lowercase())
    {
        return Ok(false);
    }
    let now = tx.now().await?;
    if !matches_role(snapshot, actor, s.work, SUPPLIER, AccessAction::View, now)
        || tx
            .org_member(s.tenant, actor)
            .await?
            .is_none_or(|m| !m.effective)
    {
        return Ok(false);
    }
    Ok(tx
        .quality_verified_address(actor)
        .await?
        .is_some_and(|actual| actual.eq_ignore_ascii_case(email.trim())))
}

async fn checked_attachment(
    tx: &mut AuthTransaction,
    s: WorkQualityScope,
    a: &QualityAttachment,
) -> Result<String, AuthError> {
    let doc = tx
        .quality_document_reference(s.tenant, s.work, a.document_id.as_uuid(), a.version.get())
        .await?
        .ok_or_else(record_denied)?;
    match a.kind {
        QualityAttachmentKind::FormalReport if doc.content_type != "application/pdf" => Err(
            invalid("Associe a versão verificada do relatório em PDF da própria obra."),
        ),
        QualityAttachmentKind::Photo
            if !matches!(doc.content_type.as_str(), "image/png" | "image/jpeg") =>
        {
            Err(invalid(
                "Associe a versão verificada de uma fotografia da própria obra.",
            ))
        }
        _ => Ok(doc.sha256),
    }
}

fn decoded(payload: &str) -> Result<QualityRevision, AuthError> {
    serde_json::from_str(payload).map_err(|_| AuthError::unavailable())
}
fn stored_version(version: i64) -> Result<EntityVersion, AuthError> {
    EntityVersion::new(version).map_err(|_| AuthError::unavailable())
}
fn quality_error(error: canteiro_domain::work_quality::QualityError) -> AuthError {
    invalid(error.to_string())
}

fn require_command(
    a: &RecordAccess,
    s: WorkQualityScope,
    change: &QualityChange,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    let allowed = if matches!(change, QualityChange::Reply { .. }) {
        supplier_permitted(a, s, AccessAction::RecordExecution, now)
    } else if !can_staff(a, s, now) {
        false
    } else {
        match change {
            QualityChange::Save { .. } => {
                can_record(&a.snapshot, a.actor.id, s, now)
                    || can_send(&a.snapshot, a.actor.id, s, now)
            }
            QualityChange::Correct { .. } => can_record(&a.snapshot, a.actor.id, s, now),
            QualityChange::Accept { .. } => can_accept(a, s, now),
            QualityChange::Dispatch { .. } => can_send(&a.snapshot, a.actor.id, s, now),
            QualityChange::Reply { .. } => unreachable!(),
        }
    };
    if allowed {
        Ok(())
    } else {
        Err(record_denied())
    }
}

async fn validate_saved_draft(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    s: WorkQualityScope,
    contract: &Contract,
    record: &QualityRevision,
) -> Result<(), AuthError> {
    let draft = &record.draft;
    if draft.occurred_on.as_naive_date()
        > super::contract_start::today(tx.now().await?)?.as_naive_date()
    {
        return Err(invalid(
            "A data do fato não pode estar no futuro. Corrija a data e mantenha as demais informações.",
        ));
    }
    let responsible = draft.responsible.as_uuid();
    if !can_record(&a.snapshot, responsible, s, tx.now().await?)
        || tx
            .org_member(s.tenant, responsible)
            .await?
            .is_none_or(|m| !m.effective)
    {
        return Err(invalid(
            "Indique um responsável ativo com permissão de registrar nesta obra e consultar o contrato.",
        ));
    }
    if let Some(service) = &draft.service_id
        && !contract.works().iter().any(|(w, c)| {
            w.as_uuid() == s.work && c.services().iter().any(|v| &v.budget_line_id == service)
        })
    {
        return Err(invalid(
            "Selecione um serviço da base contratada desta obra.",
        ));
    }
    if let Some(project) = draft.project {
        a.require(project.id.as_uuid(), AccessAction::View, tx.now().await?)?;
        if !tx
            .quality_linked_project(
                s.tenant,
                s.work,
                project.id.as_uuid(),
                project.version.get(),
            )
            .await?
        {
            return Err(record_denied());
        }
    }
    if let Some(diary) = draft.diary
        && !tx
            .work_diary_confirmed(
                s.tenant,
                s.work,
                s.contract,
                diary.id.as_uuid(),
                diary.version.get(),
            )
            .await?
    {
        return Err(record_denied());
    }
    for attach in &draft.attachments {
        checked_attachment(tx, s, attach).await?;
    }
    Ok(())
}

async fn write_quality_revision(
    tx: &mut AuthTransaction,
    key: WorkQualityKey,
    version: EntityVersion,
    actor: Uuid,
    reason: &str,
    action: &str,
    record: &QualityRevision,
) -> Result<(), AuthError> {
    let payload = serde_json::to_string(record).map_err(|_| AuthError::unavailable())?;
    let hash = format!("{:x}", Sha256::digest(payload.as_bytes()));
    if !tx
        .quality_version_write(QualityVersionWrite {
            key,
            version: version.get(),
            actor,
            reason,
            action,
            snapshot_hash: &hash,
            payload: &payload,
        })
        .await?
    {
        return Err(record_conflict());
    }
    Ok(())
}

impl AuthService {
    pub async fn work_quality_execute(
        &self,
        token: &str,
        input: QualityCommand,
    ) -> Result<QualityReply, AuthError> {
        self.limit("work-quality-command", token, 60, 60).await?;
        let op = operation_id(&input.operation_key)?;
        let reason = reason(&input.reason)?;
        let fingerprint = crypto::hash(
            "work-quality",
            &serde_json::to_string(&input).map_err(|_| AuthError::unavailable())?,
        );
        let (mut tx, a) = self.record_access(token, Some(&input.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = WorkQualityScope {
            tenant: a.tenant,
            work: input.work_id.as_uuid(),
            contract: input.contract_id.as_uuid(),
        };
        require_command(&a, s, &input.change, tx.now().await?)?;
        let contract = started_contract(&mut tx, s).await?;
        let key = WorkQualityKey {
            scope: s,
            occurrence: input.occurrence_id.as_uuid(),
        };
        let actor = ActorId::try_from(a.actor.id).map_err(|_| AuthError::unavailable())?;
        // Responder a e-mail revalida a identidade também se a primeira resposta foi perdida.
        let reply_delivery = if matches!(input.change, QualityChange::Reply { .. }) {
            let version = input.expected_version.ok_or_else(record_denied)?;
            let d = tx
                .quality_dispatch(key, version.get(), Some(a.actor.id))
                .await?
                .ok_or_else(record_denied)?;
            if !valid_recipient(
                &mut tx,
                &a.snapshot,
                s,
                &contract,
                a.actor.id,
                &d.recipient_email,
            )
            .await?
            {
                return Err(record_denied());
            }
            Some(d)
        } else {
            None
        };
        if let Some(saved) = tx.quality_operation(key, a.actor.id, op).await? {
            if saved.fingerprint.as_slice() != fingerprint.as_slice() {
                return Err(repeated_conflict());
            }
            self.locked(&mut tx, token).await?;
            require_command(&a, s, &input.change, tx.now().await?)?;
            tx.commit().await?;
            return Ok(QualityReply {
                occurrence_id: input.occurrence_id,
                version: stored_version(saved.version)?,
                repeated: true,
            });
        }
        let version = if let Some(d) = reply_delivery {
            let QualityChange::Reply { answer } = &input.change else {
                return Err(AuthError::unavailable());
            };
            if !tx
                .quality_answer_write(
                    a.tenant,
                    d.id,
                    a.actor.id,
                    quality_answer(answer).map_err(quality_error)?,
                )
                .await?
            {
                return Err(record_conflict());
            }
            stored_version(d.version)?
        } else {
            let current = tx.quality_current(key).await?;
            let current_v = current
                .as_ref()
                .map(|r| stored_version(r.version))
                .transpose()?;
            if current_v != input.expected_version {
                return Err(record_conflict());
            }
            let state = current.as_ref().map(|r| decoded(&r.payload)).transpose()?;
            match &input.change {
                QualityChange::Dispatch {
                    recipient,
                    confirmed_email,
                } => {
                    let row = current.as_ref().ok_or_else(record_denied)?;
                    let state = state.as_ref().ok_or_else(record_denied)?;
                    state.can_dispatch().map_err(quality_error)?;
                    let email = tx
                        .quality_verified_address(recipient.as_uuid())
                        .await?
                        .ok_or_else(record_denied)?;
                    if *recipient == actor
                        || !email.eq_ignore_ascii_case(confirmed_email.trim())
                        || !valid_recipient(
                            &mut tx,
                            &a.snapshot,
                            s,
                            &contract,
                            recipient.as_uuid(),
                            &email,
                        )
                        .await?
                    {
                        return Err(invalid(
                            "Confirme o endereço da conta autorizada e vinculada ao contato da contratada nesta obra.",
                        ));
                    }
                    let report = state
                        .draft
                        .attachments
                        .iter()
                        .find(|a| a.kind == QualityAttachmentKind::FormalReport)
                        .ok_or_else(AuthError::unavailable)?;
                    let report_hash = checked_attachment(&mut tx, s, report).await?;
                    for attach in &state.draft.attachments {
                        checked_attachment(&mut tx, s, attach).await?;
                    }
                    if !tx
                        .quality_dispatch_write(QualityDispatchWrite {
                            key,
                            id: Uuid::new_v4(),
                            version: row.version,
                            sender: a.actor.id,
                            recipient: recipient.as_uuid(),
                            email: &email,
                            snapshot_hash: &row.snapshot_hash,
                            report_hash: &report_hash,
                            reason,
                        })
                        .await?
                    {
                        return Err(record_conflict());
                    }
                    stored_version(row.version)?
                }
                change => {
                    let next = current_v
                        .map_or(Ok(EntityVersion::INITIAL), EntityVersion::next)
                        .map_err(|_| record_conflict())?;
                    let (action, revision) = match change {
                        QualityChange::Save { draft } => {
                            if let Some(prior) = state.as_ref().and_then(|r| r.draft.project) {
                                a.require(prior.id.as_uuid(), AccessAction::View, tx.now().await?)?;
                            }
                            let record =
                                QualityRevision::save(state.as_ref(), actor, draft.clone())
                                    .map_err(quality_error)?;
                            validate_saved_draft(&mut tx, &a, s, &contract, &record).await?;
                            ("save", record)
                        }
                        QualityChange::Correct { correction } => {
                            let record = state
                                .as_ref()
                                .ok_or_else(record_denied)?
                                .correct(actor, correction.clone())
                                .map_err(quality_error)?;
                            for attach in &correction.evidence {
                                checked_attachment(&mut tx, s, attach).await?;
                            }
                            ("correct", record)
                        }
                        QualityChange::Accept { note } => {
                            let record = state
                                .as_ref()
                                .ok_or_else(record_denied)?
                                .accept(actor, note.clone())
                                .map_err(quality_error)?;
                            for attach in &record
                                .correction
                                .as_ref()
                                .ok_or_else(AuthError::unavailable)?
                                .evidence
                            {
                                checked_attachment(&mut tx, s, attach).await?;
                            }
                            ("accept", record)
                        }
                        QualityChange::Dispatch { .. } | QualityChange::Reply { .. } => {
                            return Err(record_denied());
                        }
                    };
                    write_quality_revision(
                        &mut tx, key, next, a.actor.id, reason, action, &revision,
                    )
                    .await?;
                    next
                }
            }
        };
        if !tx
            .quality_operation_write(key, a.actor.id, op, version.get(), &fingerprint)
            .await?
        {
            return Err(repeated_conflict());
        }
        self.locked(&mut tx, token).await?;
        require_command(&a, s, &input.change, tx.now().await?)?;
        tx.commit().await?;
        Ok(QualityReply {
            occurrence_id: input.occurrence_id,
            version,
            repeated: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn work_quality_attachment(
        &self,
        token: &str,
        context: &ReliabilityScope,
        work: EntityId,
        contract: EntityId,
        occurrence: EntityId,
        version: EntityVersion,
        document: EntityId,
        document_version: EntityVersion,
    ) -> Result<DocumentDownload, AuthError> {
        self.limit("work-quality-file", token, 60, 60).await?;
        let (mut tx, a) = self.record_access(token, Some(context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let s = WorkQualityScope {
            tenant: a.tenant,
            work: work.as_uuid(),
            contract: contract.as_uuid(),
        };
        let key = WorkQualityKey {
            scope: s,
            occurrence: occurrence.as_uuid(),
        };
        let now = tx.now().await?;
        let staff = can_staff(&a, s, now);
        if !staff && !supplier_permitted(&a, s, AccessAction::View, now) {
            return Err(record_denied());
        }
        if !staff {
            let dispatch = tx
                .quality_dispatch(key, version.get(), Some(a.actor.id))
                .await?
                .ok_or_else(record_denied)?;
            let source = started_contract(&mut tx, s).await?;
            if !valid_recipient(
                &mut tx,
                &a.snapshot,
                s,
                &source,
                a.actor.id,
                &dispatch.recipient_email,
            )
            .await?
            {
                return Err(record_denied());
            }
        }
        let row = tx
            .quality_versions(
                s,
                (!staff).then_some(a.actor.id),
                Some(key.occurrence),
                Some(version.get()),
            )
            .await?
            .pop()
            .ok_or_else(record_denied)?;
        let state = decoded(&row.payload)?;
        let is_match =
            |a: &QualityAttachment| a.document_id == document && a.version == document_version;
        let authorized = state
            .draft
            .attachments
            .iter()
            .find(|a| is_match(a))
            .or_else(|| {
                staff
                    .then_some(state.correction.as_ref())
                    .flatten()
                    .and_then(|c| c.evidence.iter().find(|a| is_match(a)))
            })
            .ok_or_else(record_denied)?;
        checked_attachment(&mut tx, s, authorized).await?;
        let value = tx
            .document_version(s.tenant, document.as_uuid(), document_version.get())
            .await?
            .ok_or_else(record_denied)?;
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        if (staff && !can_staff(&a, s, now))
            || (!staff && !supplier_permitted(&a, s, AccessAction::View, now))
        {
            return Err(record_denied());
        }
        let (content, sha256) =
            attachment_copy(value.content, value.sha256, &value.content_type, staff)?;
        tx.commit().await?;
        Ok(DocumentDownload {
            content,
            content_type: value.content_type,
            file_name: value.file_name,
            sha256,
            preview: false,
        })
    }
}

fn attachment_copy(
    content: Vec<u8>,
    sha256: String,
    content_type: &str,
    staff: bool,
) -> Result<(Vec<u8>, String), AuthError> {
    if !staff && content_type == "image/jpeg" {
        let clean =
            canteiro_domain::work_diary::jpeg::without_metadata(&content).map_err(|_| {
                invalid(
                    "Não foi possível preparar uma cópia segura da fotografia para a contratada.",
                )
            })?;
        let hash = format!("{:x}", Sha256::digest(&clean));
        return Ok((clean, hash));
    }
    Ok((content, sha256))
}

#[cfg(test)]
mod tests;
