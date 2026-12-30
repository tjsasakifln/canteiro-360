//! Versões da previsão e linhas de base aprovadas.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::Date;
use uuid::Uuid;

pub struct PlanWrite<'a> {
    pub tenant: Uuid,
    pub project: Uuid,
    pub version: i64,
    pub ends_on: Date,
    pub payload: &'a str,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
}

impl AuthTransaction {
    pub async fn project_schedule(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Option<(i64, Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,actor_id,payload::TEXT FROM canteiro.project_schedule_versions
             WHERE (tenant_id,project_id)=($1,$2) ORDER BY version DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(project)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn project_schedule_history(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('version',v.version,'ends_on',v.ends_on,'author',u.email,'reason',v.reason,
                'recorded_at',to_char(v.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::TEXT
             FROM canteiro.project_schedule_versions v JOIN canteiro_auth.users u ON u.id=v.actor_id
             WHERE (v.tenant_id,v.project_id)=($1,$2) ORDER BY v.version DESC LIMIT 100",
        )
        .bind(tenant)
        .bind(project)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn project_baselines(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('sequence',b.sequence,'schedule_version',b.schedule_version,'approved_by',u.email,
                'reason',b.reason,'plan',b.payload,
                'recorded_at',to_char(b.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::TEXT
             FROM canteiro.project_schedule_baselines b JOIN canteiro_auth.users u ON u.id=b.actor_id
             WHERE (b.tenant_id,b.project_id)=($1,$2) ORDER BY b.sequence DESC",
        )
        .bind(tenant)
        .bind(project)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Autor, conteúdo e versão de uma tentativa já gravada.
    pub async fn project_schedule_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Vec<u8>, i64)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,version FROM canteiro.project_schedule_versions WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL
             SELECT actor_id,fingerprint,schedule_version FROM canteiro.project_schedule_baselines WHERE (tenant_id,operation_key)=($1,$2)
             LIMIT 1",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn project_schedule_insert(
        &mut self,
        w: &PlanWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.project_schedule_versions
               (tenant_id,project_id,version,ends_on,payload,actor_id,operation_key,fingerprint,reason)
             VALUES($1,$2,$3,$4,$5::JSONB,$6,$7,$8,$9)",
        )
        .bind(w.tenant)
        .bind(w.project)
        .bind(w.version)
        .bind(w.ends_on)
        .bind(w.payload)
        .bind(w.actor)
        .bind(w.operation)
        .bind(w.fingerprint)
        .bind(w.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn project_baseline_insert(
        &mut self,
        w: &PlanWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.project_schedule_baselines
               (tenant_id,project_id,sequence,schedule_version,ends_on,payload,actor_id,operation_key,fingerprint,reason)
             SELECT $1,$2,1+COALESCE(max(b.sequence),0),$3,$4,$5::JSONB,$6,$7,$8,$9
             FROM canteiro.project_schedule_baselines b WHERE (b.tenant_id,b.project_id)=($1,$2)",
        )
        .bind(w.tenant)
        .bind(w.project)
        .bind(w.version)
        .bind(w.ends_on)
        .bind(w.payload)
        .bind(w.actor)
        .bind(w.operation)
        .bind(w.fingerprint)
        .bind(w.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
