//! Autoriza as duas âncoras da medição em todo pedido, consulta e download.
use super::{
    access::{Snapshot, zero},
    measurement_records::require_measurement_access,
    projects::{RecordAccess, operation_id, record_denied, repeated_conflict},
    *,
};
use crate::measurement_book::{BookImage, BookSource, RenderError, book_photos, render};
use canteiro_contracts::{
    measurement_book::*, measurement_finalization::FinalizationSnapshot,
    measurement_records::MeasurementScope,
};
use canteiro_domain::{
    EntityId, access::AccessAction, decimal::Money, measurement_records::MeasurementPurpose,
};
use canteiro_persistence::{
    Database,
    auth::{AuthStore, AuthStoreError},
    measurement_book::{BookJobWrite, BookKey, BookLease, StoredBookJob},
    measurement_finalization::{StoredMeasurementFinalRelease, StoredMeasurementFinalization},
};
use sha2::{Digest, Sha256};

fn book_key(tenant: Uuid, r: BookRevision) -> BookKey {
    BookKey {
        tenant,
        contract: r.target.contract.as_uuid(),
        work: r.target.work.as_uuid(),
        measurement: r.target.measurement.as_uuid(),
        version: r.version.get(),
    }
}

fn key_scope(r: BookRevision) -> MeasurementScope {
    MeasurementScope {
        work_id: r.target.work,
        contract_id: r.target.contract,
    }
}

fn same_snapshot(
    row: StoredMeasurementFinalization,
    k: BookKey,
) -> Result<FinalizationSnapshot, RenderError> {
    let snapshot: FinalizationSnapshot =
        serde_json::from_str(&row.payload).map_err(|_| RenderError::Snapshot)?;
    let rf = snapshot.position.reference;
    let amount = row
        .total_amount
        .parse::<Money>()
        .map_err(|_| RenderError::Snapshot)?;
    if (
        snapshot.id.as_uuid(),
        snapshot.target.measurement.as_uuid(),
        snapshot.definitive_version.get(),
        snapshot.source_version.get(),
        snapshot.review_version.get(),
        snapshot.commission_version.get(),
        snapshot.header.purpose.as_str(),
        snapshot.totals.period,
    ) != (
        row.id,
        k.measurement,
        k.version,
        row.source_version,
        row.review_version,
        row.commission_version,
        row.purpose.as_str(),
        amount,
    ) || (
        rf.tenant_id.as_uuid(),
        rf.contract_id.as_uuid(),
        rf.work_id.as_uuid(),
        snapshot.target.contract.as_uuid(),
        snapshot.target.work.as_uuid(),
    ) != (k.tenant, k.contract, k.work, k.contract, k.work)
    {
        return Err(RenderError::Snapshot);
    }
    Ok(snapshot)
}

fn payment(value: &str) -> Option<BookPayment> {
    match value {
        "released" => Some(BookPayment::Released),
        "pending" => Some(BookPayment::Pending),
        "awaiting_final_receipt" => Some(BookPayment::AwaitingFinalReceipt),
        _ => None,
    }
}

fn status(job: StoredBookJob) -> Result<BookStatus, AuthError> {
    let stage = match job.stage.as_deref() {
        None => BookStage::Queued,
        Some("processing" | "interrupted") => BookStage::Processing,
        Some("ready") => BookStage::Ready,
        Some("failed") => BookStage::Failed,
        _ => return Err(AuthError::unavailable()),
    };
    let reason=job.reason.as_deref().and_then(|reason| if stage != BookStage::Failed { None } else { Some(match reason {
        "snapshot"=>"A revisão definitiva não pôde ser reconciliada ou o acesso mudou. Confira a versão e a permissão antes de tentar de novo.",
        "photo"=>"Não foi possível conferir uma fotografia vinculada. Confira a evidência da revisão antes de tentar de novo.",
        "limit"=>"O conjunto ultrapassa o tamanho disponível para esta exportação. A revisão não foi alterada e nenhum arquivo parcial foi liberado.",
        "timeout"=>"A geração excedeu o tempo nas tentativas automáticas. Solicite uma nova geração para esta mesma revisão.",
        _=>"A exportação não terminou. Solicite uma nova geração para esta mesma revisão.",
    }.to_owned()) });
    Ok(BookStatus {
        id: EntityId::from_uuid(job.id).map_err(|_| AuthError::unavailable())?,
        requested_at: job.requested_at,
        attempt: job.attempt.unwrap_or(0),
        stage,
        reason,
        payment: payment(&job.release_state).ok_or_else(AuthError::unavailable)?,
    })
}

fn cut_payment(
    snapshot: &FinalizationSnapshot,
    release: Option<&StoredMeasurementFinalRelease>,
) -> Result<BookPayment, RenderError> {
    match (snapshot.header.purpose, release) {
        (MeasurementPurpose::Final, None) => Ok(BookPayment::AwaitingFinalReceipt),
        (MeasurementPurpose::Partial, None) => Ok(BookPayment::Pending),
        (MeasurementPurpose::Partial, Some(r))
            if r.finalization_id == snapshot.id.as_uuid()
                && r.amount.parse::<Money>().ok() == Some(snapshot.totals.period) =>
        {
            Ok(BookPayment::Released)
        }
        _ => Err(RenderError::Snapshot),
    }
}

async fn reaffirm(
    service: &AuthService,
    tx: &mut AuthTransaction,
    token: &str,
    a: &RecordAccess,
    revision: BookRevision,
) -> Result<(), AuthError> {
    service.locked(tx, token).await?;
    require_measurement_access(a, key_scope(revision), false, tx.now().await?)
}

fn awaiting_review() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "measurement_not_definitive",
        "Esta revisão ainda não tem cálculo definitivo. Abra uma versão definitiva para gerar o caderno.",
    )
}

impl AuthService {
    pub async fn measurement_book_context(
        &self,
        token: &str,
        revision: Option<BookRevision>,
    ) -> Result<BookPage, AuthError> {
        self.limit("measurement-book-view", token, 120, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let mut page = BookPage {
            csrf: self.csrf(token),
            revision,
            ..BookPage::default()
        };
        if let Some(a) = a {
            page.organization = a.organization_name.clone();
            page.context = Some(a.context.clone());
            if let Some(r) = revision {
                require_measurement_access(&a, key_scope(r), false, tx.now().await?)?;
                let k = book_key(a.tenant, r);
                if let Some(p) = tx
                    .measurement_finalization(
                        k.tenant,
                        k.contract,
                        k.work,
                        k.measurement,
                        k.version,
                    )
                    .await?
                {
                    let snapshot = same_snapshot(p, k).map_err(|_| AuthError::unavailable())?;
                    let release = tx
                        .measurement_final_release(
                            k.tenant,
                            k.contract,
                            k.work,
                            k.measurement,
                            k.version,
                        )
                        .await?;
                    let payment = cut_payment(&snapshot, release.as_ref())
                        .map_err(|_| AuthError::unavailable())?;
                    page.preview = Some(BookPreview {
                        photo_count: book_photos(&snapshot).len(),
                        work_label: snapshot.work_label,
                        contract_label: snapshot.contract_label,
                        sequence: snapshot.sequence,
                        starts_on: snapshot.header.starts_on,
                        ends_on: snapshot.header.ends_on,
                        purpose: snapshot.header.purpose.label().to_owned(),
                        base: snapshot.totals.base,
                        adjustment: snapshot.totals.adjustment,
                        period: snapshot.totals.period,
                        accumulated: snapshot.totals.accumulated,
                        remaining: snapshot.totals.remaining,
                        payment,
                        group_count: snapshot.position.groups.len(),
                        line_count: snapshot.position.lines.len(),
                    });
                    page.jobs = tx
                        .measurement_book_jobs(k)
                        .await?
                        .into_iter()
                        .map(status)
                        .collect::<Result<_, _>>()?;
                }
                reaffirm(self, &mut tx, token, &a, r).await?;
            }
        } else if revision.is_some() {
            return Err(record_denied());
        }
        tx.commit().await?;
        Ok(page)
    }

    pub async fn measurement_book_request(
        &self,
        token: &str,
        command: BookRequest,
    ) -> Result<BookStatus, AuthError> {
        self.limit("measurement-book-write", token, 20, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let revision = command.revision;
        let retry = command.retry_of.map(EntityId::as_uuid);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        require_measurement_access(&a, key_scope(revision), false, tx.now().await?)?;
        let k = book_key(a.tenant, revision);
        if let Some((id, was_retry)) = tx
            .measurement_book_operation(a.tenant, a.actor.id, operation)
            .await?
        {
            let job = tx
                .measurement_book_job(a.tenant, id)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            if job.key() != k || retry != was_retry {
                return Err(repeated_conflict());
            }
            reaffirm(self, &mut tx, token, &a, revision).await?;
            tx.commit().await?;
            return status(job);
        }
        let snapshot = same_snapshot(
            tx.measurement_finalization(k.tenant, k.contract, k.work, k.measurement, k.version)
                .await?
                .ok_or_else(awaiting_review)?,
            k,
        )
        .map_err(|_| AuthError::unavailable())?;
        let release = tx
            .measurement_final_release(k.tenant, k.contract, k.work, k.measurement, k.version)
            .await?;
        let payment =
            cut_payment(&snapshot, release.as_ref()).map_err(|_| AuthError::unavailable())?;
        let release = release.map(|r| r.id);
        if let Some(prior) = retry {
            let failed = tx
                .measurement_book_job(a.tenant, prior)
                .await?
                .filter(|j| j.key() == k && j.stage.as_deref() == Some("failed"))
                .ok_or_else(record_denied)?;
            if failed.release_id != release {
                return Err(invalid(
                    "A parcela mudou desde a tentativa anterior. Use Solicitar PDF e planilha para gerar um novo caderno com o estado atual.",
                ));
            }
        }
        // O bloqueio da organização no acesso é compartilhado com as decisões
        // financeiras e com todos os pedidos. Duas chaves não geram duas filas.
        let latest = tx.measurement_book_latest(k, release).await?;
        let existing = latest
            .as_ref()
            .filter(|j| j.stage.as_deref() != Some("failed"));
        let id = if let Some(j) = existing {
            j.id
        } else {
            if let Some(j) = &latest
                && retry != Some(j.id)
            {
                return Err(invalid(
                    "A última tentativa desta versão falhou. Use Tentar novamente junto à tentativa para manter o histórico.",
                ));
            }
            let id = Uuid::new_v4();
            tx.measurement_book_insert(BookJobWrite {
                key: k,
                id,
                actor: a.actor.id,
                organization_name: &a.organization_name,
                release,
                release_state: payment.key(),
                retry_of: retry,
            })
            .await?;
            tx.org_audit(
                a.tenant,
                a.actor.id,
                "measurement_book_requested",
                Some(id),
                "Caderno da revisão definitiva colocado na fila.",
            )
            .await?;
            id
        };
        tx.measurement_book_remember(a.tenant, a.actor.id, operation, id, retry)
            .await?;
        let result = tx
            .measurement_book_job(a.tenant, id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        reaffirm(self, &mut tx, token, &a, revision).await?;
        tx.commit().await?;
        status(result)
    }

    pub async fn measurement_book_download(
        &self,
        token: &str,
        revision: BookRevision,
        job: EntityId,
        format: BookFormat,
    ) -> Result<Vec<u8>, AuthError> {
        self.limit("measurement-book-download", token, 35, 60)
            .await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let a = a.ok_or_else(record_denied)?;
        require_measurement_access(&a, key_scope(revision), false, tx.now().await?)?;
        let k = book_key(a.tenant, revision);
        let data = tx
            .measurement_book_file(k, job.as_uuid(), format == BookFormat::Pdf)
            .await?
            .ok_or_else(record_denied)?;
        reaffirm(self, &mut tx, token, &a, revision).await?;
        tx.commit().await?;
        Ok(data)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Não foi possível consultar a fila de cadernos de medição.")]
pub struct BookWorkerError(#[from] AuthStoreError);

enum SourceError {
    Store(AuthStoreError),
    Render(RenderError),
}
impl From<AuthStoreError> for SourceError {
    fn from(e: AuthStoreError) -> Self {
        Self::Store(e)
    }
}
impl From<RenderError> for SourceError {
    fn from(e: RenderError) -> Self {
        Self::Render(e)
    }
}

async fn source(database: &Database, lease: &BookLease) -> Result<BookSource, SourceError> {
    let mut tx = AuthStore::new(database.clone()).begin().await?;
    tx.org_set_tenant(lease.task_tenant).await?;
    let job = tx
        .measurement_book_job(lease.task_tenant, lease.task_id)
        .await?
        .ok_or(RenderError::Snapshot)?;
    let k = job.key();
    tx.org_set_actor(job.requested_by).await?;
    tx.org_set_tenant(k.tenant).await?;
    let member = tx.org_member(k.tenant, job.requested_by).await?;
    let permissions = Snapshot::load_permissions(&mut tx, k.tenant)
        .await
        .map_err(|_| AuthStoreError)?;
    let now = tx.now().await?;
    if member.is_none_or(|m| !m.effective)
        || ![k.work, k.contract].into_iter().all(|scope| {
            permissions.permits(job.requested_by, scope, AccessAction::View, zero(), now)
        })
    {
        return Err(RenderError::Snapshot.into());
    }
    let snapshot = same_snapshot(
        tx.measurement_finalization(k.tenant, k.contract, k.work, k.measurement, k.version)
            .await?
            .ok_or(RenderError::Snapshot)?,
        k,
    )?;
    let release = if let Some(id) = job.release_id {
        Some(
            tx.measurement_final_release(k.tenant, k.contract, k.work, k.measurement, k.version)
                .await?
                .filter(|row| row.id == id)
                .ok_or(RenderError::Snapshot)?,
        )
    } else {
        None
    };
    let payment = cut_payment(&snapshot, release.as_ref())?;
    if payment.key() != job.release_state {
        return Err(RenderError::Snapshot.into());
    }
    let release = release.map(|row| (row.id.to_string(), snapshot.totals.period));
    let mut images = Vec::new();
    let mut original_bytes = 0usize;
    for photo in book_photos(&snapshot) {
        let doc = tx
            .document_version(
                k.tenant,
                photo.reference.document.id.as_uuid(),
                photo.reference.document.version.get(),
            )
            .await?
            .filter(|d| {
                d.scope_id == k.work && d.sha256 == photo.sha256 && d.category == "field_photo"
            })
            .ok_or(RenderError::Photo)?;
        if format!("{:x}", Sha256::digest(&doc.content)) != photo.sha256 {
            return Err(RenderError::Photo.into());
        }
        original_bytes = original_bytes.saturating_add(doc.content.len());
        if original_bytes > 128 * 1024 * 1024 {
            return Err(RenderError::Limit.into());
        }
        images.push(BookImage {
            photo,
            kind: doc.content_type,
            bytes: doc.content,
        });
    }
    tx.commit().await?;
    Ok(BookSource {
        snapshot,
        organization: job.organization_name,
        requested_at: job.requested_at,
        payment,
        release,
        images,
    })
}

/// Worker global só escolhe um lease. O acesso à obra original do solicitante
/// é revalidado tanto ao preparar a cópia quanto em cada leitura dos bytes.
pub async fn run_next(database: &Database) -> Result<bool, BookWorkerError> {
    let Some(lease) = database.measurement_book_claim().await? else {
        return Ok(false);
    };
    let outcome = match source(database, &lease).await {
        Ok(bundle) => tokio::task::spawn_blocking(move || render(bundle))
            .await
            .unwrap_or(Err(RenderError::Render)),
        Err(SourceError::Render(e)) => Err(e),
        Err(SourceError::Store(e)) => return Err(e.into()),
    };
    match outcome {
        Ok((pdf, xlsx)) => {
            database
                .measurement_book_finish(&lease, Some(pdf), Some(xlsx), None)
                .await?
        }
        Err(error) => {
            database
                .measurement_book_finish(&lease, None, None, Some(error.key()))
                .await?
        }
    };
    Ok(true)
}
