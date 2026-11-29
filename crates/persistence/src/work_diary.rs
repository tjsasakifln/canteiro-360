//! Diário e fotos originais. Consultas trazem apenas a obra e revisão pedidas.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

const PAGE_SIZE: i64 = 51;

#[derive(sqlx::FromRow)]
pub struct StoredDiaryVersion {
    pub diary_id: Uuid,
    pub work_id: Uuid,
    pub contract_id: Uuid,
    pub record_day: NaiveDate,
    pub version: i64,
    pub state: String,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub payload: String,
    pub is_current: bool,
}

#[derive(sqlx::FromRow)]
pub struct StoredDiarySummary {
    pub diary_id: Uuid,
    pub work_id: Uuid,
    pub contract_id: Uuid,
    pub record_day: NaiveDate,
    pub version: i64,
    pub state: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredDiaryHistory {
    pub version: i64,
    pub state: String,
    pub action: String,
    pub reason: String,
    pub actor_id: Uuid,
    pub recorded_at: DateTime<Utc>,
}

pub struct DiaryWrite<'a> {
    pub tenant: Uuid,
    pub work: Uuid,
    pub contract: Uuid,
    pub diary: Uuid,
    pub day: NaiveDate,
    pub expected: i64,
    pub actor: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub action: &'a str,
    pub state: &'a str,
    pub payload: &'a str,
}

pub struct DiaryFilter<'a> {
    pub tenant: Uuid,
    pub work: Uuid,
    pub contracts: &'a [Uuid],
    pub include_drafts: bool,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub before: Option<NaiveDate>,
}

pub struct DiaryLookup<'a> {
    pub tenant: Uuid,
    pub work: Uuid,
    pub day: NaiveDate,
    pub contracts: &'a [Uuid],
    pub include_drafts: bool,
    pub version: Option<i64>,
}

impl AuthTransaction {
    pub async fn work_diary_confirmed(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        contract: Uuid,
        diary: Uuid,
        version: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM canteiro.work_diary_versions
             WHERE (tenant_id,work_id,contract_id,diary_id,version)=($1,$2,$3,$4,$5)
               AND state='confirmed')",
        )
        .bind(tenant)
        .bind(work)
        .bind(contract)
        .bind(diary)
        .bind(version)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_works(
        &mut self,
        tenant: Uuid,
        allowed: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,title FROM canteiro.portfolio_works
             WHERE tenant_id=$1 AND id=ANY($2) ORDER BY lower(title),id",
        )
        .bind(tenant)
        .bind(allowed)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_contracts_started(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<(Uuid, NaiveDate)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT o.contract_id,o.starts_on
             FROM canteiro.contract_start_order_works s
             JOIN canteiro.contract_start_orders o USING(tenant_id,contract_id)
             JOIN canteiro.portfolio_contract_links l USING(tenant_id,work_id,contract_id)
             WHERE (s.tenant_id,s.work_id)=($1,$2) ORDER BY o.contract_id",
        )
        .bind(tenant)
        .bind(work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_operation(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredDiaryVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.diary_id,v.work_id,v.contract_id,v.record_day,v.version,v.state,
                    v.actor_id,v.fingerprint,v.payload::TEXT AS payload,(v.version=d.current_version) AS is_current
             FROM canteiro.work_diary_versions v
             JOIN canteiro.work_diaries d ON (d.tenant_id,d.id)=(v.tenant_id,v.diary_id)
             WHERE (v.tenant_id,v.operation_key,v.actor_id)=($1,$3,$2)",
        )
        .bind(tenant)
        .bind(actor)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_get(
        &mut self,
        filter: &DiaryLookup<'_>,
    ) -> Result<Option<StoredDiaryVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.diary_id,v.work_id,v.contract_id,v.record_day,v.version,v.state,
                    v.actor_id,v.fingerprint,v.payload::TEXT AS payload,(v.version=d.current_version) AS is_current
             FROM canteiro.work_diaries d JOIN canteiro.work_diary_versions v
               ON (v.tenant_id,v.diary_id)=(d.tenant_id,d.id)
             WHERE (d.tenant_id,d.work_id,d.record_day)=($1,$2,$3) AND d.contract_id=ANY($4)
               AND ($5 OR v.state='confirmed') AND ($6::BIGINT IS NULL OR v.version=$6)
             ORDER BY v.version DESC LIMIT 1",
        )
        .bind(filter.tenant)
        .bind(filter.work)
        .bind(filter.day)
        .bind(filter.contracts)
        .bind(filter.include_drafts)
        .bind(filter.version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_list(
        &mut self,
        filter: &DiaryFilter<'_>,
    ) -> Result<Vec<StoredDiarySummary>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.diary_id,d.work_id,d.contract_id,d.record_day,v.version,v.state
             FROM canteiro.work_diaries d
             CROSS JOIN LATERAL (
               SELECT v.diary_id,v.version,v.state FROM canteiro.work_diary_versions v
               WHERE (v.tenant_id,v.diary_id)=(d.tenant_id,d.id) AND ($4 OR v.state='confirmed')
               ORDER BY v.version DESC LIMIT 1
             ) v
             WHERE (d.tenant_id,d.work_id)=($1,$2) AND d.contract_id=ANY($3)
               AND ($5::DATE IS NULL OR d.record_day>=$5)
               AND ($6::DATE IS NULL OR d.record_day<=$6)
               AND ($7::DATE IS NULL OR d.record_day<$7)
             ORDER BY d.record_day DESC LIMIT $8",
        )
        .bind(filter.tenant)
        .bind(filter.work)
        .bind(filter.contracts)
        .bind(filter.include_drafts)
        .bind(filter.from)
        .bind(filter.to)
        .bind(filter.before)
        .bind(PAGE_SIZE)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_history(
        &mut self,
        tenant: Uuid,
        diary: Uuid,
        include_drafts: bool,
        before: Option<i64>,
    ) -> Result<Vec<StoredDiaryHistory>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,state,action,reason,actor_id,recorded_at
             FROM canteiro.work_diary_versions
             WHERE (tenant_id,diary_id)=($1,$2)
               AND ($3 OR state='confirmed') AND ($4::BIGINT IS NULL OR version<$4)
             ORDER BY version DESC LIMIT $5",
        )
        .bind(tenant)
        .bind(diary)
        .bind(include_drafts)
        .bind(before)
        .bind(PAGE_SIZE)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_diary_write(&mut self, w: &DiaryWrite<'_>) -> Result<bool, AuthStoreError> {
        let Some(version) = w.expected.checked_add(1) else {
            return Ok(false);
        };
        let found = if w.expected == 0 {
            sqlx::query(
                "INSERT INTO canteiro.work_diaries (tenant_id,work_id,contract_id,id,record_day,current_version)
                 VALUES($1,$2,$3,$4,$5,1) ON CONFLICT DO NOTHING",
            )
            .bind(w.tenant)
            .bind(w.work)
            .bind(w.contract)
            .bind(w.diary)
            .bind(w.day)
            .execute(&mut *self.tx)
            .await?
        } else {
            sqlx::query(
                "UPDATE canteiro.work_diaries SET current_version=$7
                 WHERE (tenant_id,work_id,contract_id,id,record_day,current_version)=($1,$2,$3,$4,$5,$6)",
            )
            .bind(w.tenant)
            .bind(w.work)
            .bind(w.contract)
            .bind(w.diary)
            .bind(w.day)
            .bind(w.expected)
            .bind(version)
            .execute(&mut *self.tx)
            .await?
        };
        if found.rows_affected() != 1 {
            return Ok(false);
        }
        let revision = sqlx::query(
            "INSERT INTO canteiro.work_diary_versions
              (tenant_id,work_id,contract_id,diary_id,record_day,version,state,action,reason,actor_id,operation_key,fingerprint,payload)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13::JSONB)
             ON CONFLICT (tenant_id,operation_key) DO NOTHING",
        )
        .bind(w.tenant)
        .bind(w.work)
        .bind(w.contract)
        .bind(w.diary)
        .bind(w.day)
        .bind(version)
        .bind(w.state)
        .bind(w.action)
        .bind(w.reason)
        .bind(w.actor)
        .bind(w.operation_key)
        .bind(w.fingerprint)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        if revision.rows_affected() != 1 {
            // O chamador deve reverter o avanço do cabeçalho nesta mesma transação.
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO canteiro.work_diary_photo_links
                (tenant_id,work_id,contract_id,diary_id,version,document_id,document_version,original_sha256)
             SELECT $1,$2,$3,$4,$5,(p->>'document_id')::UUID,(p->>'document_version')::BIGINT,p->>'sha256'
             FROM jsonb_array_elements($6::JSONB->'photos') p",
        )
        .bind(w.tenant)
        .bind(w.work)
        .bind(w.contract)
        .bind(w.diary)
        .bind(version)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(true)
    }

    pub async fn work_diary_photo_linked(
        &mut self,
        tenant: Uuid,
        diary: Uuid,
        version: i64,
        document: Uuid,
    ) -> Result<Option<(i64, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT document_version,original_sha256 FROM canteiro.work_diary_photo_links
             WHERE (tenant_id,diary_id,version,document_id)=($1,$2,$3,$4)",
        )
        .bind(tenant)
        .bind(diary)
        .bind(version)
        .bind(document)
        .fetch_optional(&mut *self.tx)
        .await?)
    }
}
