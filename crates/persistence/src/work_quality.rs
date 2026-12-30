//! Repositório de qualidade. A aplicação autoriza cada obra, contrato e destinatário.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub struct WorkQualityScope {
    pub tenant: Uuid,
    pub work: Uuid,
    pub contract: Uuid,
}

#[derive(Clone, Copy)]
pub struct WorkQualityKey {
    pub scope: WorkQualityScope,
    pub occurrence: Uuid,
}

#[derive(sqlx::FromRow)]
pub struct StoredQualityVersion {
    pub occurrence_id: Uuid,
    pub version: i64,
    pub actor_id: Uuid,
    pub reason: String,
    pub snapshot_hash: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

pub struct QualityVersionWrite<'a> {
    pub key: WorkQualityKey,
    pub version: i64,
    pub actor: Uuid,
    pub reason: &'a str,
    pub action: &'a str,
    pub snapshot_hash: &'a str,
    pub payload: &'a str,
}

#[derive(sqlx::FromRow)]
pub struct StoredQualityOperation {
    pub version: i64,
    pub fingerprint: Vec<u8>,
}

#[derive(sqlx::FromRow)]
pub struct StoredQualityDispatch {
    pub id: Uuid,
    pub work_id: Uuid,
    pub contract_id: Uuid,
    pub version: i64,
    pub sender_id: Uuid,
    pub recipient_id: Uuid,
    pub recipient_email: String,
    pub snapshot_hash: String,
    pub report_hash: String,
    pub queued_at: OffsetDateTime,
    pub answer: Option<String>,
}

pub struct QualityDispatchWrite<'a> {
    pub key: WorkQualityKey,
    pub id: Uuid,
    pub version: i64,
    pub sender: Uuid,
    pub recipient: Uuid,
    pub email: &'a str,
    pub snapshot_hash: &'a str,
    pub report_hash: &'a str,
    pub reason: &'a str,
}

#[derive(sqlx::FromRow)]
pub struct StoredQualityDelivery {
    pub attempt: i16,
    pub event: String,
    pub provider_receipt: Option<String>,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct ScopedQualityDocument {
    pub sha256: String,
    pub content_type: String,
}

#[derive(Clone, Copy, sqlx::FromRow)]
pub struct QualityMailLease {
    pub job_tenant: Uuid,
    pub job_dispatch: Uuid,
    pub job_lease: Uuid,
}

impl AuthTransaction {
    pub async fn quality_work_contracts(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        recipient: Option<Uuid>,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT w.contract_id FROM canteiro.contract_start_order_works w
             WHERE w.tenant_id=$1 AND w.work_id=$2 AND ($3::UUID IS NULL OR EXISTS (
                SELECT 1 FROM canteiro.work_quality_dispatches d
                WHERE (d.tenant_id,d.work_id,d.contract_id,d.recipient_id)=($1,$2,w.contract_id,$3)))
             ORDER BY w.contract_id",
        ).bind(tenant).bind(work).bind(recipient).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quality_has_started_work(
        &mut self,
        s: WorkQualityScope,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM canteiro.contract_start_order_works w
             WHERE (w.tenant_id,w.work_id,w.contract_id)=($1,$2,$3))",
        )
        .bind(s.tenant)
        .bind(s.work)
        .bind(s.contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn quality_contract_version(
        &mut self,
        s: WorkQualityScope,
    ) -> Result<Option<i64>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT o.contract_version FROM canteiro.contract_start_orders o
             JOIN canteiro.contract_start_order_works w USING (tenant_id,contract_id)
             WHERE (o.tenant_id,w.work_id,o.contract_id)=($1,$2,$3)",
        )
        .bind(s.tenant)
        .bind(s.work)
        .bind(s.contract)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn quality_versions(
        &mut self,
        s: WorkQualityScope,
        recipient: Option<Uuid>,
        occurrence: Option<Uuid>,
        exact_version: Option<i64>,
    ) -> Result<Vec<StoredQualityVersion>, AuthStoreError> {
        let sql = if occurrence.is_some() {
            "SELECT v.occurrence_id,v.version,v.actor_id,v.reason,v.snapshot_hash,v.payload,v.recorded_at
             FROM canteiro.work_quality_versions v WHERE (tenant_id,work_id,contract_id)=($1,$2,$3)
               AND v.occurrence_id=$5 AND ($6::BIGINT IS NULL OR v.version=$6)
               AND ($4::UUID IS NULL OR EXISTS (SELECT 1 FROM canteiro.work_quality_dispatches d
                 WHERE (d.tenant_id,d.work_id,d.contract_id,d.occurrence_id,d.version,d.recipient_id)
                   =(v.tenant_id,v.work_id,v.contract_id,v.occurrence_id,v.version,$4)))
             ORDER BY version DESC LIMIT 150"
        } else {
            "SELECT occurrence_id,version,actor_id,reason,snapshot_hash,payload,recorded_at FROM (
                SELECT DISTINCT ON(v.occurrence_id) v.occurrence_id,v.version,v.actor_id,v.reason,
                       v.snapshot_hash,v.payload,v.recorded_at
                FROM canteiro.work_quality_versions v WHERE (tenant_id,work_id,contract_id)=($1,$2,$3)
                AND $5::UUID IS NULL AND $6::BIGINT IS NULL
                AND ($4::UUID IS NULL OR EXISTS (SELECT 1 FROM canteiro.work_quality_dispatches d
                  WHERE (d.tenant_id,d.work_id,d.contract_id,d.occurrence_id,d.version,d.recipient_id)
                    =(v.tenant_id,v.work_id,v.contract_id,v.occurrence_id,v.version,$4)))
                ORDER BY v.occurrence_id,v.version DESC
             ) latest ORDER BY ((latest.payload::jsonb#>>'{acceptance,actor}') IS NOT NULL),
                 (latest.payload::jsonb#>>'{draft,due_on}'),latest.recorded_at DESC LIMIT 150"
        };
        Ok(sqlx::query_as(sql)
            .bind(s.tenant)
            .bind(s.work)
            .bind(s.contract)
            .bind(recipient)
            .bind(occurrence)
            .bind(exact_version)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn quality_current(
        &mut self,
        k: WorkQualityKey,
    ) -> Result<Option<StoredQualityVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT occurrence_id,version,actor_id,reason,snapshot_hash,payload,recorded_at
             FROM canteiro.work_quality_versions WHERE (tenant_id,work_id,contract_id,occurrence_id)=($1,$2,$3,$4)
             ORDER BY version DESC LIMIT 1",
        ).bind(k.scope.tenant).bind(k.scope.work).bind(k.scope.contract).bind(k.occurrence)
            .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn quality_operation(
        &mut self,
        k: WorkQualityKey,
        actor: Uuid,
        op: Uuid,
    ) -> Result<Option<StoredQualityOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,fingerprint FROM canteiro.work_quality_operations
             WHERE (tenant_id,work_id,contract_id,occurrence_id,actor_id,operation_key)=($1,$2,$3,$4,$5,$6)",
        ).bind(k.scope.tenant).bind(k.scope.work).bind(k.scope.contract).bind(k.occurrence)
            .bind(actor).bind(op).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn quality_version_write(
        &mut self,
        w: QualityVersionWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.work_quality_versions
                (tenant_id,work_id,contract_id,occurrence_id,version,actor_id,reason,action,snapshot_hash,payload)
             SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10 WHERE $5=1+COALESCE((
                SELECT MAX(version) FROM canteiro.work_quality_versions
                WHERE (tenant_id,work_id,contract_id,occurrence_id)=($1,$2,$3,$4)),0)
             ON CONFLICT DO NOTHING",
        ).bind(w.key.scope.tenant).bind(w.key.scope.work).bind(w.key.scope.contract)
            .bind(w.key.occurrence).bind(w.version).bind(w.actor).bind(w.reason)
            .bind(w.action).bind(w.snapshot_hash).bind(w.payload)
            .execute(&mut *self.tx).await?.rows_affected()==1)
    }

    pub async fn quality_operation_write(
        &mut self,
        k: WorkQualityKey,
        actor: Uuid,
        op: Uuid,
        version: i64,
        fingerprint: &[u8],
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.work_quality_operations
              (tenant_id,work_id,contract_id,occurrence_id,actor_id,operation_key,version,fingerprint)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING",
        ).bind(k.scope.tenant).bind(k.scope.work).bind(k.scope.contract).bind(k.occurrence)
            .bind(actor).bind(op).bind(version).bind(fingerprint)
            .execute(&mut *self.tx).await?.rows_affected()==1)
    }

    pub async fn quality_dispatch_write(
        &mut self,
        w: QualityDispatchWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.work_quality_dispatches
             (tenant_id,work_id,contract_id,occurrence_id,version,id,sender_id,recipient_id,recipient_email,snapshot_hash,report_hash,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) ON CONFLICT DO NOTHING",
        ).bind(w.key.scope.tenant).bind(w.key.scope.work).bind(w.key.scope.contract)
            .bind(w.key.occurrence).bind(w.version).bind(w.id).bind(w.sender)
            .bind(w.recipient).bind(w.email).bind(w.snapshot_hash).bind(w.report_hash).bind(w.reason)
            .execute(&mut *self.tx).await?.rows_affected()==1)
    }

    pub async fn quality_dispatch(
        &mut self,
        k: WorkQualityKey,
        version: i64,
        recipient: Option<Uuid>,
    ) -> Result<Option<StoredQualityDispatch>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT d.id,d.work_id,d.contract_id,d.version,d.sender_id,d.recipient_id,d.recipient_email,
                    d.snapshot_hash,d.report_hash,d.queued_at,a.answer
             FROM canteiro.work_quality_dispatches d LEFT JOIN canteiro.work_quality_answers a
                ON (d.tenant_id,d.id)=(a.tenant_id,a.dispatch_id)
             WHERE (d.tenant_id,d.work_id,d.contract_id,d.occurrence_id,d.version)=($1,$2,$3,$4,$5)
                AND ($6::UUID IS NULL OR d.recipient_id=$6)",
        ).bind(k.scope.tenant).bind(k.scope.work).bind(k.scope.contract).bind(k.occurrence)
            .bind(version).bind(recipient).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn quality_dispatch_by_id(
        &mut self,
        tenant: Uuid,
        dispatch: Uuid,
    ) -> Result<Option<StoredQualityDispatch>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,work_id,contract_id,version,sender_id,recipient_id,recipient_email,
                    snapshot_hash,report_hash,queued_at,NULL::TEXT AS answer
             FROM canteiro.work_quality_dispatches WHERE (tenant_id,id)=($1,$2)",
        )
        .bind(tenant)
        .bind(dispatch)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn quality_answer_write(
        &mut self,
        tenant: Uuid,
        dispatch: Uuid,
        actor: Uuid,
        answer: &str,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.work_quality_answers (tenant_id,dispatch_id,actor_id,answer)
             VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
        )
        .bind(tenant)
        .bind(dispatch)
        .bind(actor)
        .bind(answer)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    pub async fn quality_delivery_history(
        &mut self,
        tenant: Uuid,
        dispatch: Uuid,
    ) -> Result<Vec<StoredQualityDelivery>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT attempt,event,provider_receipt,recorded_at
             FROM canteiro.work_quality_delivery_attempts WHERE (tenant_id,dispatch_id)=($1,$2)
             ORDER BY recorded_at,attempt,event",
        )
        .bind(tenant)
        .bind(dispatch)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn quality_document_reference(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        document: Uuid,
        version: i64,
    ) -> Result<Option<ScopedQualityDocument>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.sha256,v.content_type FROM canteiro.document_versions v
             JOIN canteiro.documents d ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
             WHERE (v.tenant_id,d.scope_id,v.document_id,v.version)=($1,$2,$3,$4)
               AND v.category<>'field_photo' AND v.scanner='clamav-instream'
               AND NOT EXISTS(SELECT 1 FROM canteiro.quote_attachment_privacy p
                 WHERE (p.tenant_id,p.document_id)=(v.tenant_id,v.document_id))",
        )
        .bind(tenant)
        .bind(work)
        .bind(document)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn quality_linked_project(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        project: Uuid,
        version: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM canteiro.project_work_links WHERE (tenant_id,work_id,project_id,version)=($1,$2,$3,$4))",
        ).bind(tenant).bind(work).bind(project).bind(version).fetch_one(&mut *self.tx).await?)
    }

    pub async fn quality_verified_address(
        &mut self,
        actor: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT email FROM canteiro_auth.users WHERE id=$1 AND verified")
                .bind(actor)
                .fetch_optional(&mut *self.tx)
                .await?,
        )
    }

    pub async fn quality_claim_mail(&mut self) -> Result<Option<QualityMailLease>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT job_tenant,job_dispatch,job_lease FROM canteiro_meta.claim_work_quality_mail()",
        )
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn quality_mail_ready(
        &mut self,
        l: QualityMailLease,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.work_quality_mail_ready($1,$2,$3)")
                .bind(l.job_tenant)
                .bind(l.job_dispatch)
                .bind(l.job_lease)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn quality_finish_mail(
        &mut self,
        l: QualityMailLease,
        event: &str,
        receipt: Option<&str>,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.finish_work_quality_mail($1,$2,$3,$4,$5)")
                .bind(l.job_tenant)
                .bind(l.job_dispatch)
                .bind(l.job_lease)
                .bind(event)
                .bind(receipt)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }
}
