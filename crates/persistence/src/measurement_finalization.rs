//! Referências imutáveis de conferência, decisão financeira e parcela.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub struct FinalizationKey {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub work: Uuid,
    pub measurement: Uuid,
    pub version: i64,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementFinalization {
    pub id: Uuid,
    pub actor_id: Uuid,
    pub source_version: i64,
    pub review_version: i64,
    pub commission_version: i64,
    pub purpose: String,
    pub total_amount: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementFinalDecision {
    pub actor_id: Uuid,
    pub grant_id: Uuid,
    pub grant_version: i64,
    pub approved: bool,
    pub outcome: String,
    pub valid_approvals: i16,
    pub reason: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementFinalRelease {
    pub id: Uuid,
    pub finalization_id: Uuid,
    pub actor_id: Uuid,
    pub amount: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredFinalOperation {
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub measurement_id: Uuid,
    pub definitive_version: i64,
    pub finalization_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub result: String,
}

pub struct FinalSnapshotWrite<'a> {
    pub key: FinalizationKey,
    pub id: Uuid,
    pub actor: Uuid,
    pub source_version: i64,
    pub review_version: i64,
    pub commission_version: i64,
    pub policy_version: i64,
    pub purpose: &'a str,
    pub base_amount: &'a str,
    pub total_amount: &'a str,
    pub payload: &'a str,
    pub recorded_at: OffsetDateTime,
}

pub struct FinalDecisionWrite<'a> {
    pub key: FinalizationKey,
    pub id: Uuid,
    pub finalization: Uuid,
    pub actor: Uuid,
    pub grant: Uuid,
    pub grant_version: i64,
    pub approved: bool,
    pub outcome: &'a str,
    pub valid_approvals: u8,
    pub reason: &'a str,
}

pub struct FinalOperationWrite<'a> {
    pub key: FinalizationKey,
    pub finalization: Uuid,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub result: &'a str,
}

macro_rules! bind_key {
    ($query:expr, $key:expr) => {
        $query
            .bind($key.tenant)
            .bind($key.contract)
            .bind($key.work)
            .bind($key.measurement)
            .bind($key.version)
    };
}

impl AuthTransaction {
    pub async fn measurement_finalization(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Option<StoredMeasurementFinalization>, AuthStoreError> {
        Ok(bind_key!(
            sqlx::query_as(
                "SELECT id,actor_id,source_version,review_version,commission_version,purpose,
                        total_amount::TEXT AS total_amount,payload::TEXT AS payload,recorded_at
                 FROM canteiro.measurement_finalizations
                 WHERE (tenant_id,contract_id,work_id,measurement_id,definitive_version)=($1,$2,$3,$4,$5)"
            ),
            FinalizationKey { tenant, contract, work, measurement: id, version }
        )
        .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_final_release(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Option<StoredMeasurementFinalRelease>, AuthStoreError> {
        Ok(bind_key!(
            sqlx::query_as(
                "SELECT id,finalization_id,actor_id,amount::TEXT AS amount,recorded_at
                 FROM canteiro.measurement_final_releases
                 WHERE (tenant_id,contract_id,work_id,measurement_id,definitive_version)=($1,$2,$3,$4,$5)"
            ),
            FinalizationKey { tenant, contract, work, measurement: id, version }
        )
        .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_final_decisions(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Vec<StoredMeasurementFinalDecision>, AuthStoreError> {
        Ok(bind_key!(
            sqlx::query_as(
                "SELECT actor_id,grant_id,grant_version,approved,outcome,valid_approvals,reason,recorded_at
                 FROM canteiro.measurement_final_decisions
                 WHERE (tenant_id,contract_id,work_id,measurement_id,definitive_version)=($1,$2,$3,$4,$5)
                 ORDER BY recorded_at,actor_id"
            ),
            FinalizationKey { tenant, contract, work, measurement: id, version }
        ).fetch_all(&mut *self.tx).await?)
    }

    pub async fn measurement_final_preparers(
        &mut self,
        key: FinalizationKey,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(bind_key!(sqlx::query_scalar(
            "SELECT DISTINCT actor_id FROM canteiro.measurement_versions
             WHERE (tenant_id,contract_id,work_id,id)=($1,$2,$3,$4)
             AND version<=$5 AND action IN ('create','edit','transfer_in','calculate') ORDER BY actor_id"
        ),key).fetch_all(&mut *self.tx).await?)
    }

    pub async fn measurement_final_can_reopen(
        &mut self,
        key: FinalizationKey,
    ) -> Result<bool, AuthStoreError> {
        Ok(bind_key!(sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM canteiro.measurement_records h
                JOIN canteiro.measurement_versions v
                  ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
                     (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)
                WHERE (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)=($1,$2,$3,$4,$5)
                AND v.state='definitive'
                AND NOT EXISTS (
                    SELECT 1 FROM canteiro.measurement_records later
                    JOIN canteiro.measurement_versions next
                      ON (next.tenant_id,next.contract_id,next.work_id,next.id,next.version)=
                         (later.tenant_id,later.contract_id,later.work_id,later.id,later.current_version)
                    WHERE (later.tenant_id,later.contract_id,later.work_id)=($1,$2,$3)
                    AND later.sequence>h.sequence AND next.state<>'superseded'
                )
                AND NOT EXISTS (SELECT 1 FROM canteiro.measurement_dependents d
                    WHERE (d.tenant_id,d.contract_id,d.work_id,d.id)=($1,$2,$3,$4))
                AND NOT EXISTS (SELECT 1 FROM canteiro.measurement_final_releases r
                    WHERE (r.tenant_id,r.contract_id,r.work_id,r.measurement_id)=($1,$2,$3,$4))
            )"
        ),key).fetch_one(&mut *self.tx).await?)
    }

    pub async fn measurement_final_contract_complete(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM canteiro.contract_start_order_works w WHERE (w.tenant_id,w.contract_id)=($1,$2)
             ) AND NOT EXISTS (
                SELECT 1 FROM canteiro.contract_start_order_works w
                WHERE (w.tenant_id,w.contract_id)=($1,$2)
                AND NOT EXISTS (
                    SELECT 1 FROM canteiro.measurement_finalizations f
                    JOIN canteiro.measurement_records h
                      ON (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)=
                         (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)
                    WHERE (f.tenant_id,f.contract_id,f.work_id)=(w.tenant_id,w.contract_id,w.work_id)
                      AND f.purpose='final'
                )
                AND NOT EXISTS (SELECT 1 FROM canteiro.work_technical_closures c
                    WHERE (c.tenant_id,c.contract_id,c.work_id)=(w.tenant_id,w.contract_id,w.work_id))
             )"
        ).bind(tenant).bind(contract).fetch_one(&mut *self.tx).await?)
    }

    pub async fn measurement_final_save(
        &mut self,
        w: FinalSnapshotWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        bind_key!(sqlx::query(
            "INSERT INTO canteiro.measurement_finalizations
                (tenant_id,contract_id,work_id,measurement_id,definitive_version,id,actor_id,source_version,
                 review_version,commission_version,policy_version,purpose,base_amount,total_amount,payload,recorded_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13::TEXT::NUMERIC,$14::TEXT::NUMERIC,$15::JSONB,$16)"
        ),w.key).bind(w.id).bind(w.actor).bind(w.source_version).bind(w.review_version)
        .bind(w.commission_version).bind(w.policy_version).bind(w.purpose)
        .bind(w.base_amount).bind(w.total_amount).bind(w.payload).bind(w.recorded_at)
        .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn measurement_final_save_decision(
        &mut self,
        w: &FinalDecisionWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(bind_key!(sqlx::query(
            "INSERT INTO canteiro.measurement_final_decisions
                (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,id,actor_id,
                 grant_id,grant_version,approved,outcome,valid_approvals,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
             ON CONFLICT DO NOTHING"
        ),w.key).bind(w.finalization).bind(w.id).bind(w.actor).bind(w.grant).bind(w.grant_version)
        .bind(w.approved).bind(w.outcome).bind(i16::from(w.valid_approvals)).bind(w.reason)
        .execute(&mut *self.tx).await?.rows_affected()==1)
    }

    pub async fn measurement_final_insert_release(
        &mut self,
        w: &FinalDecisionWrite<'_>,
        id: Uuid,
        amount: &str,
    ) -> Result<(), AuthStoreError> {
        bind_key!(sqlx::query(
            "INSERT INTO canteiro.measurement_final_releases
                (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,decision_id,id,actor_id,amount)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10::TEXT::NUMERIC)"
        ),w.key).bind(w.finalization).bind(w.id).bind(id).bind(w.actor).bind(amount)
        .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn measurement_final_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredFinalOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT contract_id,work_id,measurement_id,definitive_version,finalization_id,fingerprint,result::TEXT AS result
             FROM canteiro.measurement_final_operations WHERE (tenant_id,operation_key)=($1,$2)"
        ).bind(tenant).bind(operation).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_final_save_operation(
        &mut self,
        w: FinalOperationWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(bind_key!(
            sqlx::query(
                "INSERT INTO canteiro.measurement_final_operations
                (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,
                 operation_key,actor_id,fingerprint,result)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10::JSONB) ON CONFLICT DO NOTHING"
            ),
            w.key
        )
        .bind(w.finalization)
        .bind(w.operation)
        .bind(w.actor)
        .bind(w.fingerprint)
        .bind(w.result)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }
}
