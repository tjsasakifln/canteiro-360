//! A sequência é bloqueada antes de ler a última versão e antes de qualquer escrita.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementVersion {
    pub tenant_id: Uuid,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub id: Uuid,
    pub sequence: i64,
    pub version: i64,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub starts_on: Date,
    pub ends_on: Date,
    pub competence: Date,
    pub kind: String,
    pub purpose: String,
    pub state: String,
    pub actor_id: Uuid,
    pub reason: String,
    pub previous_id: Option<Uuid>,
    pub previous_version: Option<i64>,
    pub payload: String,
    pub calculation: Option<String>,
    pub recorded_at: OffsetDateTime,
    pub is_current: bool,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementSummary {
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub id: Uuid,
    pub sequence: i64,
    pub version: i64,
    pub starts_on: Date,
    pub ends_on: Date,
    pub competence: Date,
    pub kind: String,
    pub purpose: String,
    pub state: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementHistory {
    pub version: i64,
    pub state: String,
    pub reason: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementOperation {
    pub fingerprint: Vec<u8>,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub id: Uuid,
    pub version: i64,
}

pub struct MeasurementOperationWrite<'a> {
    pub tenant: Uuid,
    pub key: Uuid,
    pub actor: Uuid,
    pub fingerprint: &'a [u8],
    pub contract: Uuid,
    pub work: Uuid,
    pub id: Uuid,
    pub version: i64,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementWindow {
    pub contract_version: i64,
    pub valid_to: Date,
    pub starts_on: Date,
    pub ends_on: Date,
}

#[derive(sqlx::FromRow)]
pub struct StoredMeasurementEvidence {
    pub diary_id: Uuid,
    pub version: i64,
    pub record_day: Date,
}

pub struct MeasurementVersionWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub work: Uuid,
    pub id: Uuid,
    pub sequence: i64,
    pub expected_version: i64,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub starts_on: Date,
    pub ends_on: Date,
    pub competence: Date,
    pub kind: &'a str,
    pub purpose: &'a str,
    pub state: &'a str,
    pub action: &'a str,
    pub actor: Uuid,
    pub reason: &'a str,
    pub previous_id: Option<Uuid>,
    pub previous_version: Option<i64>,
    pub payload: &'a str,
    pub calculation: Option<&'a str>,
}

impl<'a> MeasurementVersionWrite<'a> {
    fn from_row(row: &'a StoredMeasurementVersion, actor: Uuid, why: &'a str) -> Self {
        Self {
            tenant: row.tenant_id,
            contract: row.contract_id,
            work: row.work_id,
            id: row.id,
            sequence: row.sequence,
            expected_version: row.version,
            contract_version: row.contract_version,
            schedule_version: row.schedule_version,
            starts_on: row.starts_on,
            ends_on: row.ends_on,
            competence: row.competence,
            kind: &row.kind,
            purpose: &row.purpose,
            state: &row.state,
            action: "calculate",
            actor,
            reason: why,
            previous_id: row.previous_id,
            previous_version: row.previous_version,
            payload: &row.payload,
            calculation: row.calculation.as_deref(),
        }
    }

    /// Reutiliza exatamente a versão da capa e acrescenta cálculo do servidor.
    pub fn calculation(
        row: &'a StoredMeasurementVersion,
        actor: Uuid,
        why: &'a str,
        calculation: &'a str,
    ) -> Self {
        Self {
            calculation: Some(calculation),
            ..Self::from_row(row, actor, why)
        }
    }

    pub fn definitive(row: &'a StoredMeasurementVersion, actor: Uuid, why: &'a str) -> Self {
        Self {
            action: "definitive",
            state: "definitive",
            ..Self::from_row(row, actor, why)
        }
    }

    pub fn reopen(row: &'a StoredMeasurementVersion, actor: Uuid, why: &'a str) -> Self {
        Self {
            action: "reopen",
            state: "draft",
            calculation: None,
            ..Self::from_row(row, actor, why)
        }
    }

    pub fn supersede(
        row: &'a StoredMeasurementVersion,
        actor: Uuid,
        why: &'a str,
        is_transfer: bool,
    ) -> Self {
        Self {
            state: "superseded",
            action: if is_transfer {
                "transfer_out"
            } else {
                "discard"
            },
            ..Self::from_row(row, actor, why)
        }
    }
}

macro_rules! measurement_row {
    ($tail:literal) => {
        concat!(
            "SELECT v.tenant_id,v.contract_id,v.work_id,v.id,r.sequence,v.version,
                    v.contract_version,v.schedule_version,v.starts_on,v.ends_on,v.competence,
                    v.kind,v.purpose,v.state,v.actor_id,v.reason,v.previous_id,v.previous_version,
                    v.payload::TEXT AS payload,v.calculation::TEXT AS calculation,v.recorded_at,
                    v.version=r.current_version AS is_current
             FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
                  USING (tenant_id,contract_id,work_id,id)
             WHERE (r.tenant_id,r.contract_id,r.work_id)=($1,$2,$3) ",
            $tail
        )
    };
}

macro_rules! measurement_summary {
    ($tail:literal) => {
        concat!(
            "SELECT r.contract_id,r.work_id,r.id,r.sequence,v.version,v.starts_on,v.ends_on,
                    v.competence,v.kind,v.purpose,v.state
             FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
               ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
                  (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
             WHERE (r.tenant_id,r.contract_id,r.work_id)=($1,$2,$3) ",
            $tail
        )
    };
}

impl AuthTransaction {
    pub async fn measurement_chain_lock(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT canteiro.measurement_chain_lock($1,$2,$3)")
            .bind(tenant)
            .bind(contract)
            .bind(work)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn measurement_scopes(
        &mut self,
        tenant: Uuid,
        works: &[Uuid],
        contracts: &[Uuid],
    ) -> Result<Vec<(Uuid, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT work_id,contract_id FROM canteiro.contract_start_order_works
             WHERE tenant_id=$1 AND work_id=ANY($2) AND contract_id=ANY($3)
             ORDER BY work_id,contract_id",
        )
        .bind(tenant)
        .bind(works)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_start_window(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Option<StoredMeasurementWindow>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT o.contract_version,o.starts_on,o.ends_on,
                    canteiro.contract_valid_until(o.tenant_id,o.contract_id,o.contract_version) AS valid_to
             FROM canteiro.contract_start_order_works w JOIN canteiro.contract_start_orders o
                USING (tenant_id,contract_id)
             JOIN canteiro.commercial_versions v
               ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                  (o.tenant_id,'contract',o.contract_id,o.contract_id,o.contract_version)
             WHERE (w.tenant_id,w.contract_id,w.work_id)=($1,$2,$3)",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_next_sequence(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(MAX(sequence),0)+1 FROM canteiro.measurement_records
             WHERE (tenant_id,contract_id,work_id)=($1,$2,$3)",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_current(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredMeasurementVersion>, AuthStoreError> {
        Ok(sqlx::query_as(measurement_row!(
            "AND r.id=$4 AND v.version=r.current_version"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_version(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Option<StoredMeasurementVersion>, AuthStoreError> {
        Ok(
            sqlx::query_as(measurement_row!("AND r.id=$4 AND v.version=$5"))
                .bind(tenant)
                .bind(contract)
                .bind(work)
                .bind(id)
                .bind(version)
                .fetch_optional(&mut *self.tx)
                .await?,
        )
    }

    pub async fn measurement_tail(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        before_sequence: i64,
    ) -> Result<Option<StoredMeasurementSummary>, AuthStoreError> {
        Ok(sqlx::query_as(measurement_summary!(
            "AND r.sequence<$4 AND v.state<>'superseded' ORDER BY r.sequence DESC LIMIT 1"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(before_sequence)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_previous_definitive(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        before_sequence: i64,
    ) -> Result<Option<StoredMeasurementVersion>, AuthStoreError> {
        Ok(sqlx::query_as(measurement_row!(
            "AND r.sequence<$4 AND v.version=r.current_version AND v.state='definitive'
             ORDER BY r.sequence DESC LIMIT 1"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(before_sequence)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_last_physical_observation(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        before_sequence: i64,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT v.payload->>'physical_percent'
             FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
               ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
                  (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
             WHERE (r.tenant_id,r.contract_id,r.work_id)=($1,$2,$3)
               AND r.sequence<$4 AND v.state='definitive'
               AND v.payload->>'physical_percent' IS NOT NULL
             ORDER BY r.sequence DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(before_sequence)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_competence_exists(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        competence: Date,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
                   ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
                      (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
                 WHERE (r.tenant_id,r.contract_id,r.work_id)=($1,$2,$3)
                   AND v.competence=$4 AND v.state='no_progress'
             )",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(competence)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_list(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        before: i64,
        limit: i64,
    ) -> Result<Vec<StoredMeasurementSummary>, AuthStoreError> {
        Ok(sqlx::query_as(measurement_summary!(
            "AND r.sequence<$4 ORDER BY r.sequence DESC LIMIT $5"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(before)
        .bind(limit.clamp(1, 101))
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_history(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        id: Uuid,
    ) -> Result<Vec<StoredMeasurementHistory>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,state,reason,recorded_at FROM canteiro.measurement_versions
             WHERE (tenant_id,contract_id,work_id,id)=($1,$2,$3,$4)
             ORDER BY version DESC LIMIT 100",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_evidence_choices(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        period: Option<(Date, Date)>,
    ) -> Result<Vec<StoredMeasurementEvidence>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT diary_id,version,record_day FROM (
                 SELECT DISTINCT ON (diary_id) diary_id,version,record_day
                 FROM canteiro.work_diary_versions
                 WHERE (tenant_id,contract_id,work_id)=($1,$2,$3) AND state='confirmed'
                   AND ($4::DATE IS NULL OR record_day>=$4)
                   AND ($5::DATE IS NULL OR record_day<=$5)
                 ORDER BY diary_id,version DESC
             ) AS choices ORDER BY record_day DESC,diary_id LIMIT 80",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(period.map(|p| p.0))
        .bind(period.map(|p| p.1))
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_evidence_day(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        diary: Uuid,
        version: i64,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT record_day FROM canteiro.work_diary_versions
             WHERE (tenant_id,contract_id,work_id,diary_id,version)=($1,$2,$3,$4,$5)
               AND state='confirmed'",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(diary)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_operation(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        key: Uuid,
    ) -> Result<Option<StoredMeasurementOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT fingerprint,contract_id,work_id,id,version FROM canteiro.measurement_operations
             WHERE (tenant_id,actor_id,operation_key)=($1,$2,$3)",
        )
        .bind(tenant)
        .bind(actor)
        .bind(key)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_record_operation(
        &mut self,
        w: &MeasurementOperationWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.measurement_operations
                (tenant_id,operation_key,actor_id,fingerprint,contract_id,work_id,id,version)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING",
        )
        .bind(w.tenant)
        .bind(w.key)
        .bind(w.actor)
        .bind(w.fingerprint)
        .bind(w.contract)
        .bind(w.work)
        .bind(w.id)
        .bind(w.version)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    /// Mantém a capa, a referência de evidência e a versão na mesma transação.
    /// Em caso de falha o chamador deve desfazer toda a operação.
    pub async fn measurement_append(
        &mut self,
        w: &MeasurementVersionWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        let version = w
            .expected_version
            .checked_add(1)
            .ok_or(AuthStoreError::default())?;
        let head_changed = if w.expected_version == 0 {
            sqlx::query(
                "INSERT INTO canteiro.measurement_records
                   (tenant_id,contract_id,work_id,id,sequence,current_version)
                 VALUES ($1,$2,$3,$4,$5,1) ON CONFLICT DO NOTHING",
            )
            .bind(w.tenant)
            .bind(w.contract)
            .bind(w.work)
            .bind(w.id)
            .bind(w.sequence)
            .execute(&mut *self.tx)
            .await?
        } else {
            sqlx::query(
                "UPDATE canteiro.measurement_records SET current_version=$6
                 WHERE (tenant_id,contract_id,work_id,id,current_version)=($1,$2,$3,$4,$5)",
            )
            .bind(w.tenant)
            .bind(w.contract)
            .bind(w.work)
            .bind(w.id)
            .bind(w.expected_version)
            .bind(version)
            .execute(&mut *self.tx)
            .await?
        };
        if head_changed.rows_affected() != 1 {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO canteiro.measurement_versions
               (tenant_id,contract_id,work_id,id,version,contract_version,schedule_version,
                starts_on,ends_on,competence,kind,purpose,state,action,actor_id,reason,
                previous_id,previous_version,payload,calculation)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,
                     CAST($19 AS JSONB),CAST($20 AS JSONB))",
        )
        .bind(w.tenant)
        .bind(w.contract)
        .bind(w.work)
        .bind(w.id)
        .bind(version)
        .bind(w.contract_version)
        .bind(w.schedule_version)
        .bind(w.starts_on)
        .bind(w.ends_on)
        .bind(w.competence)
        .bind(w.kind)
        .bind(w.purpose)
        .bind(w.state)
        .bind(w.action)
        .bind(w.actor)
        .bind(w.reason)
        .bind(w.previous_id)
        .bind(w.previous_version)
        .bind(w.payload)
        .bind(w.calculation)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "INSERT INTO canteiro.measurement_diary_refs
               (tenant_id,contract_id,work_id,id,version,diary_id,diary_version)
             SELECT $1,$2,$3,$4,$5,e.diary_id,e.version
             FROM jsonb_to_recordset(CAST($6 AS JSONB)->'evidence') AS e(diary_id UUID,version BIGINT)",
        )
        .bind(w.tenant)
        .bind(w.contract)
        .bind(w.work)
        .bind(w.id)
        .bind(version)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(true)
    }
}
