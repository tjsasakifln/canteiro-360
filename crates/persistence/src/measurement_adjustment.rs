use crate::{
    auth::{AuthStoreError, AuthTransaction},
    measurement_review::{ReviewKey, ReviewScope},
};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredAdjustmentEvent {
    pub revision: i64,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub contract_version: i64,
    pub measurement_id: Option<Uuid>,
    pub measurement_version: Option<i64>,
    pub review_version: Option<i64>,
    pub related_revision: Option<i64>,
    pub actor_id: Uuid,
    pub reason: String,
    pub fingerprint: Vec<u8>,
    pub document_id: Uuid,
    pub document_version: i64,
    pub document_sha256: String,
    pub payload: String,
    pub recorded_at: String,
}

pub struct AdjustmentWrite<'a> {
    pub scope: ReviewScope,
    pub revision: i64,
    pub contract_version: i64,
    pub measurement: Option<(Uuid, i64)>,
    pub review_version: Option<i64>,
    pub related_revision: Option<i64>,
    pub event: &'a str,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub document: (Uuid, i64, &'a str),
    pub payload: &'a str,
}

const EVENT: &str = "SELECT revision,contract_id,work_id,contract_version,measurement_id,measurement_version,review_version,
                       related_revision,actor_id,reason,fingerprint,document_id,document_version,document_sha256,
                       payload::TEXT AS payload,to_char(recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS recorded_at
                      FROM canteiro.measurement_adjustment_events WHERE tenant_id=$1";

impl AuthTransaction {
    pub async fn measurement_adjustment_events(
        &mut self,
        scope: ReviewScope,
        measurement: Option<Uuid>,
    ) -> Result<Vec<StoredAdjustmentEvent>, AuthStoreError> {
        let query = format!(
            "{EVENT} AND (contract_id,work_id)=($2,$3)
             AND (measurement_id IS NULL OR measurement_id=$4) ORDER BY revision LIMIT 10001"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(scope.tenant)
            .bind(scope.contract)
            .bind(scope.work)
            .bind(measurement)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn measurement_adjustment_revision(
        &mut self,
        scope: ReviewScope,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT coalesce(max(revision),0) FROM canteiro.measurement_adjustment_events
             WHERE (tenant_id,contract_id,work_id)=($1,$2,$3)",
        )
        .bind(scope.tenant)
        .bind(scope.contract)
        .bind(scope.work)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_adjustment_operation(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredAdjustmentEvent>, AuthStoreError> {
        let query = format!("{EVENT} AND actor_id=$2 AND operation_key=$3");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(actor)
            .bind(operation)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn measurement_adjustment_is_frozen(
        &mut self,
        scope: ReviewScope,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM canteiro.measurement_versions
             WHERE (tenant_id,contract_id,work_id)=($1,$2,$3) AND kind='financial')",
        )
        .bind(scope.tenant)
        .bind(scope.contract)
        .bind(scope.work)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_adjustment_technical_source(
        &mut self,
        key: ReviewKey,
    ) -> Result<Option<(i64, String)>, AuthStoreError> {
        let s = key.scope;
        Ok(sqlx::query_as(
            "SELECT p.review_version,p.payload::TEXT
             FROM canteiro.measurement_technical_positions p
             JOIN canteiro.measurement_review_events e ON
                (e.tenant_id,e.contract_id,e.work_id,e.measurement_id,e.measurement_version,e.version)=
                (p.tenant_id,p.contract_id,p.work_id,p.measurement_id,p.measurement_version,p.review_version)
             WHERE (p.tenant_id,p.contract_id,p.work_id,p.measurement_id,p.measurement_version)=($1,$2,$3,$4,$5)
               AND e.action='validate' AND e.state='validated'
             ORDER BY p.review_version DESC LIMIT 1",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .bind(key.measurement)
        .bind(key.measurement_version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn append_measurement_adjustment(
        &mut self,
        w: AdjustmentWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        let s = w.scope;
        let (measurement, version) = w
            .measurement
            .map_or((None, None), |(id, v)| (Some(id), Some(v)));
        Ok(sqlx::query(
            "INSERT INTO canteiro.measurement_adjustment_events
               (tenant_id,contract_id,work_id,revision,contract_version,measurement_id,measurement_version,review_version,
                related_revision,event,actor_id,operation_key,fingerprint,reason,document_id,document_version,document_sha256,payload)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18::JSONB)
             ON CONFLICT DO NOTHING",
        ).bind(s.tenant).bind(s.contract).bind(s.work).bind(w.revision).bind(w.contract_version)
            .bind(measurement).bind(version).bind(w.review_version).bind(w.related_revision)
            .bind(w.event).bind(w.actor).bind(w.operation).bind(w.fingerprint).bind(w.reason)
            .bind(w.document.0).bind(w.document.1).bind(w.document.2).bind(w.payload)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }
}
