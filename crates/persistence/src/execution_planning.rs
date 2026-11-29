//! Histórico econômico e aprovação de planejamento em registros separados.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredGlobalPlan {
    pub version: i64,
    pub contract_version: i64,
    pub reason: String,
    pub payload: String,
    pub created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
pub struct StoredExecutionSchedule {
    pub version: i64,
    pub contract_version: i64,
    pub global_plan_version: Option<i64>,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub effective_on: NaiveDate,
    pub actor_id: Uuid,
    pub reason: String,
    pub payload: String,
    pub created_at: DateTime<Utc>,
    pub approved_at: Option<DateTime<Utc>>,
    pub approved_by: Option<Uuid>,
    pub approval_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
pub struct StoredScheduleSummary {
    pub version: i64,
    pub effective_on: NaiveDate,
    pub approved_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
pub struct StoredPlanningOperation {
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub version: i64,
}

#[derive(sqlx::FromRow)]
pub struct StoredExtensionDocument {
    pub document_id: Uuid,
    pub version: i64,
    pub label: String,
    pub sha256: String,
}

pub struct PlanningWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub actor: Uuid,
    pub reason: &'a str,
    pub version: i64,
    pub contract_version: i64,
    pub payload: &'a str,
}

pub struct ExecutionScheduleWrite<'a> {
    pub base: PlanningWrite<'a>,
    pub global_plan_version: Option<i64>,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub effective_on: NaiveDate,
    pub extension: Option<(Uuid, i64, &'a str)>,
}

impl AuthTransaction {
    pub async fn global_plan_current(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<StoredGlobalPlan>, AuthStoreError> {
        self.global_plan(tenant, contract, None).await
    }

    pub async fn global_plan(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        version: Option<i64>,
    ) -> Result<Option<StoredGlobalPlan>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,contract_version,reason,payload::TEXT AS payload,created_at
             FROM canteiro.contract_global_plans
             WHERE tenant_id=$1 AND contract_id=$2 AND ($3::BIGINT IS NULL OR version=$3)
             ORDER BY version DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(contract)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn global_plan_append(&mut self, p: PlanningWrite<'_>) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.contract_global_plans
             (tenant_id,contract_id,version,contract_version,actor_id,reason,payload)
             VALUES ($1,$2,$3,$4,$5,$6,CAST($7 AS JSONB))",
        )
        .bind(p.tenant)
        .bind(p.contract)
        .bind(p.version)
        .bind(p.contract_version)
        .bind(p.actor)
        .bind(p.reason)
        .bind(p.payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn execution_schedule(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        version: Option<i64>,
    ) -> Result<Option<StoredExecutionSchedule>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT s.version,s.contract_version,s.global_plan_version,s.starts_on,s.ends_on,
                    s.effective_on,s.actor_id,s.reason,s.payload::TEXT AS payload,s.created_at,
                    a.approved_at,a.actor_id AS approved_by,a.reason AS approval_reason
             FROM canteiro.contract_execution_schedules s
             LEFT JOIN canteiro.contract_execution_schedule_approvals a USING(tenant_id,contract_id,version)
             WHERE s.tenant_id=$1 AND s.contract_id=$2 AND ($3::BIGINT IS NULL OR s.version=$3)
             ORDER BY s.version DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(contract)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// The caller holds the contract lock for any transition that relies on
    /// this snapshot. Unapproved and future-effective schedules do not displace it.
    pub async fn execution_schedule_approved(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        on: NaiveDate,
    ) -> Result<Option<StoredExecutionSchedule>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT s.version,s.contract_version,s.global_plan_version,s.starts_on,s.ends_on,
                    s.effective_on,s.actor_id,s.reason,s.payload::TEXT AS payload,s.created_at,
                    a.approved_at,a.actor_id AS approved_by,a.reason AS approval_reason
             FROM canteiro.contract_execution_schedules s
             JOIN canteiro.contract_execution_schedule_approvals a USING(tenant_id,contract_id,version)
             WHERE s.tenant_id=$1 AND s.contract_id=$2 AND s.effective_on<=$3
             ORDER BY s.version DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(contract)
        .bind(on)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn execution_schedule_revisions(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredScheduleSummary>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT s.version,s.effective_on,a.approved_at
             FROM canteiro.contract_execution_schedules s
             LEFT JOIN canteiro.contract_execution_schedule_approvals a USING(tenant_id,contract_id,version)
             WHERE s.tenant_id=$1 AND s.contract_id=$2 ORDER BY s.version DESC LIMIT 100",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_schedule_append(
        &mut self,
        s: ExecutionScheduleWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        let (document, version, sha256) =
            s.extension.map_or((None, None, None), |(id, v, hash)| {
                (Some(id), Some(v), Some(hash))
            });
        sqlx::query(
            "INSERT INTO canteiro.contract_execution_schedules
             (tenant_id,contract_id,version,contract_version,actor_id,reason,payload,global_plan_version,
              starts_on,ends_on,effective_on,extension_document,extension_version,extension_sha256)
             VALUES ($1,$2,$3,$4,$5,$6,CAST($7 AS JSONB),$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(s.base.tenant)
        .bind(s.base.contract)
        .bind(s.base.version)
        .bind(s.base.contract_version)
        .bind(s.base.actor)
        .bind(s.base.reason)
        .bind(s.base.payload)
        .bind(s.global_plan_version)
        .bind(s.starts_on)
        .bind(s.ends_on)
        .bind(s.effective_on)
        .bind(document)
        .bind(version)
        .bind(sha256)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn execution_extension_documents(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        target: Option<(Uuid, i64)>,
    ) -> Result<Vec<StoredExtensionDocument>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.document_id,v.version,v.file_name AS label,v.sha256
             FROM canteiro.document_versions v JOIN canteiro.documents d
              ON (d.tenant_id,d.id)=(v.tenant_id,d.id)
             WHERE v.tenant_id=$1 AND d.scope_id=$2
               AND v.content_type='application/pdf' AND v.category IN ('contractual','evidence')
               AND ($3::UUID IS NULL OR (v.document_id,v.version)=($3,$4))
             ORDER BY v.created_at DESC,v.document_id,v.version DESC LIMIT 500",
        )
        .bind(tenant)
        .bind(contract)
        .bind(target.map(|(id, _)| id))
        .bind(target.map(|(_, v)| v))
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_schedule_approve(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        version: i64,
        actor: Uuid,
        reason: &str,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.contract_execution_schedule_approvals
             (tenant_id,contract_id,version,actor_id,reason) VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(tenant)
        .bind(contract)
        .bind(version)
        .bind(actor)
        .bind(reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn execution_planning_operation(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        key: Uuid,
    ) -> Result<Option<StoredPlanningOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,version FROM canteiro.contract_planning_operations
             WHERE tenant_id=$1 AND contract_id=$2 AND operation_key=$3",
        )
        .bind(tenant)
        .bind(contract)
        .bind(key)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn execution_planning_record(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        key: Uuid,
        actor: Uuid,
        fingerprint: &[u8],
        version: i64,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.contract_planning_operations
             (tenant_id,contract_id,operation_key,actor_id,fingerprint,version)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(tenant)
        .bind(contract)
        .bind(key)
        .bind(actor)
        .bind(fingerprint)
        .bind(version)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
