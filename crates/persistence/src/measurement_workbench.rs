use crate::auth::{AuthStoreError, AuthTransaction};
use uuid::Uuid;

pub struct TechnicalPositionWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub work: Uuid,
    pub id: Uuid,
    pub measurement_version: i64,
    pub review_version: i64,
    pub payload: &'a str,
}

impl AuthTransaction {
    pub async fn frozen_global_measurement_plan(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<i64>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.frozen_global_measurement_plan($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn measurement_stage_technical_position(
        &mut self,
        value: &TechnicalPositionWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.measurement_technical_positions
                (tenant_id,contract_id,work_id,measurement_id,measurement_version,review_version,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7::JSONB)"
        ).bind(value.tenant).bind(value.contract).bind(value.work).bind(value.id)
        .bind(value.measurement_version).bind(value.review_version).bind(value.payload)
        .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn measurement_technical_position(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT p.payload::TEXT FROM canteiro.measurement_technical_positions p
             JOIN canteiro.measurement_review_events e
               ON (e.tenant_id,e.contract_id,e.work_id,e.measurement_id,e.measurement_version,e.version)=
                  (p.tenant_id,p.contract_id,p.work_id,p.measurement_id,p.measurement_version,p.review_version)
             WHERE (p.tenant_id,p.contract_id,p.work_id,p.measurement_id,p.measurement_version)=($1,$2,$3,$4,$5)
               AND e.action='validate' AND e.state='validated'
             ORDER BY p.review_version DESC LIMIT 1",
        ).bind(tenant).bind(contract).bind(work).bind(id).bind(version)
        .fetch_optional(&mut *self.tx).await?)
    }
}
