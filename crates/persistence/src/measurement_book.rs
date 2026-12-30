//! Artefatos do caderno e reserva de trabalho persistida, sem executor exposto.
use crate::{
    Database,
    auth::{AuthStoreError, AuthTransaction},
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookKey {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub work: Uuid,
    pub measurement: Uuid,
    pub version: i64,
}

pub struct BookJobWrite<'a> {
    pub key: BookKey,
    pub id: Uuid,
    pub actor: Uuid,
    pub organization_name: &'a str,
    pub release: Option<Uuid>,
    pub release_state: &'a str,
    pub retry_of: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
pub struct StoredBookJob {
    pub tenant_id: Uuid,
    pub id: Uuid,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub measurement_id: Uuid,
    pub definitive_version: i64,
    pub requested_by: Uuid,
    pub organization_name: String,
    pub release_id: Option<Uuid>,
    pub release_state: String,
    pub requested_at: String,
    pub stage: Option<String>,
    pub reason: Option<String>,
    pub attempt: Option<i16>,
}

impl StoredBookJob {
    pub fn key(&self) -> BookKey {
        BookKey {
            tenant: self.tenant_id,
            contract: self.contract_id,
            work: self.work_id,
            measurement: self.measurement_id,
            version: self.definitive_version,
        }
    }
}

#[derive(sqlx::FromRow)]
pub struct BookLease {
    pub task_tenant: Uuid,
    pub task_id: Uuid,
    pub task_lease: Uuid,
}

// The versions bind all three visible objects. Tenant identifiers supplied by
// the actor are compared again by the policies, including during artifact reads.
const PROJECTION: &str = "SELECT j.tenant_id,j.id,j.contract_id,j.work_id,j.measurement_id,j.definitive_version,j.requested_by,
    j.organization_name,j.release_id,j.release_state,to_char(j.requested_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS requested_at,
    e.stage,e.reason,e.attempt FROM canteiro.measurement_book_jobs j
    LEFT JOIN LATERAL(SELECT attempt,stage,reason FROM canteiro.measurement_book_events x
        WHERE (x.tenant_id,x.job_id)=(j.tenant_id,j.id)
        ORDER BY x.attempt DESC, CASE x.stage WHEN 'ready' THEN 3 WHEN 'failed' THEN 3 WHEN 'interrupted' THEN 2 ELSE 1 END DESC
        LIMIT 1) e ON true ";

impl AuthTransaction {
    pub async fn measurement_book_jobs(
        &mut self,
        key: BookKey,
    ) -> Result<Vec<StoredBookJob>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{PROJECTION} WHERE
            (j.tenant_id,j.contract_id,j.work_id,j.measurement_id,j.definitive_version)=($1,$2,$3,$4,$5)
            ORDER BY j.requested_at DESC,j.id DESC LIMIT 25")))
            .bind(key.tenant).bind(key.contract).bind(key.work).bind(key.measurement).bind(key.version)
            .fetch_all(&mut *self.tx).await?)
    }

    pub async fn measurement_book_latest(
        &mut self,
        key: BookKey,
        release: Option<Uuid>,
    ) -> Result<Option<StoredBookJob>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{PROJECTION} WHERE
            (j.tenant_id,j.contract_id,j.work_id,j.measurement_id,j.definitive_version)=($1,$2,$3,$4,$5)
            AND j.release_id IS NOT DISTINCT FROM $6 ORDER BY j.requested_at DESC,j.id DESC LIMIT 1")))
            .bind(key.tenant).bind(key.contract).bind(key.work).bind(key.measurement).bind(key.version)
            .bind(release).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_book_job(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredBookJob>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{PROJECTION} WHERE (j.tenant_id,j.id)=($1,$2)"
        )))
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_book_insert(
        &mut self,
        job: BookJobWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.measurement_book_jobs
            (tenant_id,id,contract_id,work_id,measurement_id,definitive_version,requested_by,organization_name,release_id,release_state,retry_of)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
            .bind(job.key.tenant).bind(job.id).bind(job.key.contract).bind(job.key.work)
            .bind(job.key.measurement).bind(job.key.version).bind(job.actor).bind(job.organization_name)
            .bind(job.release).bind(job.release_state).bind(job.retry_of)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn measurement_book_operation(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Option<Uuid>)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT job_id,retry_of FROM canteiro.measurement_book_operations
            WHERE (tenant_id,actor_id,operation_key)=($1,$2,$3)",
        )
        .bind(tenant)
        .bind(actor)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_book_remember(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        operation: Uuid,
        job: Uuid,
        retry: Option<Uuid>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.measurement_book_operations(tenant_id,actor_id,operation_key,job_id,retry_of)
            VALUES ($1,$2,$3,$4,$5)")
            .bind(tenant).bind(actor).bind(operation).bind(job).bind(retry).execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn measurement_book_file(
        &mut self,
        key: BookKey,
        job: Uuid,
        pdf: bool,
    ) -> Result<Option<Vec<u8>>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT CASE WHEN $7 THEN a.pdf ELSE a.xlsx END FROM canteiro.measurement_book_jobs j
            JOIN canteiro.measurement_book_artifacts a ON (a.tenant_id,a.job_id)=(j.tenant_id,j.id)
            WHERE (j.tenant_id,j.contract_id,j.work_id,j.measurement_id,j.definitive_version,j.id)=($1,$2,$3,$4,$5,$6)")
            .bind(key.tenant).bind(key.contract).bind(key.work).bind(key.measurement).bind(key.version).bind(job).bind(pdf)
            .fetch_optional(&mut *self.tx).await?)
    }
}

impl Database {
    pub async fn measurement_book_claim(&self) -> Result<Option<BookLease>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT task_tenant,task_id,task_lease FROM canteiro_meta.claim_measurement_book()",
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn measurement_book_finish(
        &self,
        lease: &BookLease,
        pdf: Option<Vec<u8>>,
        xlsx: Option<Vec<u8>>,
        reason: Option<&str>,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.finish_measurement_book($1,$2,$3,$4,$5,$6)")
                .bind(lease.task_tenant)
                .bind(lease.task_id)
                .bind(lease.task_lease)
                .bind(pdf)
                .bind(xlsx)
                .bind(reason)
                .fetch_one(&self.pool)
                .await?,
        )
    }
}
