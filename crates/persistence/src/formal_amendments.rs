//! Instrumentos formais de alteração, em histórico próprio do contrato.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredFormalAmendment {
    pub id: Uuid,
    pub sequence: i64,
    pub proposal_id: Uuid,
    pub effective_on: Date,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

pub struct FormalAmendmentWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub contract_version: i64,
    pub sequence: i64,
    pub id: Uuid,
    pub proposal: Uuid,
    pub proposal_version: i64,
    pub effective_on: Date,
    pub valid_until: Date,
    pub document: (Uuid, i64, &'a str),
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub payload: &'a str,
    /// Obra, término anterior e novo término.
    pub deadlines: Vec<(Uuid, Date, Date)>,
}

macro_rules! select {
    ($suffix:literal) => {
        concat!(
            "SELECT id,sequence,proposal_id,effective_on,actor_id,fingerprint,reason,
                    payload::TEXT AS payload,recorded_at
             FROM canteiro.contract_amendments WHERE tenant_id=$1 ",
            $suffix
        )
    };
}

impl AuthTransaction {
    pub async fn formal_amendments(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredFormalAmendment>, AuthStoreError> {
        Ok(
            sqlx::query_as(select!("AND contract_id=$2 ORDER BY sequence"))
                .bind(tenant)
                .bind(contract)
                .fetch_all(&mut *self.tx)
                .await?,
        )
    }

    pub async fn formal_amendment_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredFormalAmendment>, AuthStoreError> {
        Ok(sqlx::query_as(select!("AND operation_key=$2"))
            .bind(tenant)
            .bind(operation)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Fim da última medição definitiva de qualquer obra do contrato.
    pub async fn contract_last_definitive_end(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT max(v.ends_on) FROM canteiro.measurement_records r
             JOIN canteiro.measurement_versions v ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
                (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
             WHERE (r.tenant_id,r.contract_id)=($1,$2) AND v.state='definitive'",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Dias de execução acrescidos por aditivo, em cada obra.
    pub async fn amendment_days(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Uuid, i64)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT work_id,SUM(new_end-previous_end)::BIGINT FROM canteiro.contract_amendment_deadlines
             WHERE (tenant_id,contract_id)=($1,$2) GROUP BY work_id",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn formal_amendment_insert(
        &mut self,
        w: FormalAmendmentWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.contract_amendments
               (tenant_id,contract_id,contract_version,sequence,id,proposal_id,proposal_version,effective_on,
                valid_until,document_id,document_version,document_sha256,actor_id,operation_key,fingerprint,reason,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17::JSONB)",
        )
        .bind(w.tenant).bind(w.contract).bind(w.contract_version).bind(w.sequence).bind(w.id)
        .bind(w.proposal).bind(w.proposal_version).bind(w.effective_on).bind(w.valid_until)
        .bind(w.document.0).bind(w.document.1).bind(w.document.2)
        .bind(w.actor).bind(w.operation).bind(w.fingerprint).bind(w.reason).bind(w.payload)
        .execute(&mut *self.tx).await?;
        for (work, previous, next) in w.deadlines {
            sqlx::query(
                "INSERT INTO canteiro.contract_amendment_deadlines
                   (tenant_id,contract_id,amendment_id,work_id,previous_end,new_end,actor_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(w.tenant)
            .bind(w.contract)
            .bind(w.id)
            .bind(work)
            .bind(previous)
            .bind(next)
            .bind(w.actor)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }
}
