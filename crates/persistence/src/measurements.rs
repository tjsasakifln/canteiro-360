//! Capa e cronologia das medições (issue 31; migração 0059; decisão 0029). O banco grava
//! número, competência, medição anterior, percentual do Sem avanço, autores e rótulos das
//! evidências; a aplicação prepara, grava o rascunho, consolida, reabre e descarta. O banco
//! repete permissão, contexto, cronologia, período, paralisação, percentual, segregação e a
//! trava da cadeia.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::contract_pauses::PauseSaved;
use chrono::{DateTime, Utc};
use uuid::Uuid;

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<PauseSaved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() >= 1 => Ok(PauseSaved::Done),
        Ok(_) => Ok(PauseSaved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(PauseSaved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502" | "22P02" | "22007" | "22008") => Ok(
                PauseSaved::Refused(crate::contract_pauses::refusal(db.as_ref())),
            ),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredMeasurement {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub number: i32,
    pub state: String,
    pub kind: String,
    pub stage: String,
    pub period_start: String,
    pub period_end: String,
    pub competence: String,
    pub schedule_status: String,
    pub delay_reason: Option<String>,
    pub pace: String,
    pub physical_percent: String,
    pub justification: Option<String>,
    pub period_amount: Option<String>,
    pub billing_released: bool,
    pub previous_id: Option<Uuid>,
    pub editors: Vec<Uuid>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub consolidated_by: Option<Uuid>,
    pub consolidated_at: Option<DateTime<Utc>>,
    pub first_consolidated_at: Option<DateTime<Utc>>,
    pub reopen_count: i32,
    pub reopened_by: Option<Uuid>,
    pub reopen_reason: Option<String>,
    pub discarded_by: Option<Uuid>,
    pub discard_reason: Option<String>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredEvidence {
    pub measurement_id: Uuid,
    pub position: i32,
    pub kind: String,
    pub ref_id: Uuid,
    pub label: String,
}

/// Evidência que a pessoa da transação pode escolher no contexto.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct EvidenceOption {
    pub kind: String,
    pub ref_id: Uuid,
    pub version_id: Option<Uuid>,
    pub label: String,
}

/// Obra de um contrato, para a escolha do contexto da capa.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ContractWorkChoice {
    pub contract_id: Uuid,
    pub code: String,
    pub work_id: Uuid,
    pub work_name: String,
}

/// Paralisação autorizada do contrato inteiro (PA-01).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct WholePauseRow {
    pub number: i32,
    pub start_on: String,
    pub resumed_on: Option<String>,
}

/// Conteúdo da capa como a aplicação conferiu; o banco confere de novo e grava o resto.
#[derive(Clone, Debug)]
pub struct MeasurementCover<'a> {
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub kind: &'a str,
    pub stage: &'a str,
    pub period_start: &'a str,
    pub period_end: &'a str,
    pub schedule_status: &'a str,
    pub delay_reason: Option<&'a str>,
    pub pace: &'a str,
    pub physical_percent: &'a str,
    pub justification: Option<&'a str>,
}

/// Mudança de situação a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum MeasurementChange<'a> {
    Consolidate,
    Reopen(&'a str),
    Discard(&'a str),
}

const COLUMNS: &str = "id, contract_id, work_id, number, state, kind, stage, period_start::text AS period_start, period_end::text AS period_end, competence::text AS competence, schedule_status, delay_reason, pace, physical_percent::text AS physical_percent, justification, period_amount::text AS period_amount, billing_released, previous_id, editors, created_by, created_at, consolidated_by, consolidated_at, first_consolidated_at, reopen_count, reopened_by, reopen_reason, discarded_by, discard_reason, version";

impl AuthTransaction {
    pub async fn measurements(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredMeasurement>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM canteiro.measurements WHERE tenant_id=$1 AND contract_id=$2 ORDER BY number"
        )))
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_evidence(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredEvidence>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT measurement_id, position, kind, coalesce(diary_id, document_id, nonconformity_id) AS ref_id, label FROM canteiro.measurement_evidence WHERE tenant_id=$1 AND contract_id=$2 ORDER BY measurement_id, position")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Evidências escolhíveis no contexto (vazio sem Registrar execução na obra).
    pub async fn measurement_evidence_options(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        period: (&str, &str),
    ) -> Result<Vec<EvidenceOption>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT kind, ref_id, version_id, label FROM canteiro.measurement_evidence_options($1,$2,$3,$4::date,$5::date)")
            .bind(tenant).bind(contract).bind(work).bind(period.0).bind(period.1)
            .fetch_all(&mut *self.tx).await?)
    }

    /// Obras dos contratos informados (formalizados), para o contexto da capa.
    pub async fn measurement_contexts(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<ContractWorkChoice>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT w.contract_id, c.code, w.work_id, s.name AS work_name FROM canteiro.contract_works w JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id JOIN canteiro.access_scopes s ON s.tenant_id = w.tenant_id AND s.id = w.work_id WHERE w.tenant_id=$1 AND w.contract_id = ANY($2) AND c.state = 'formalized' ORDER BY c.code, s.name, w.work_id")
            .bind(tenant).bind(contracts).fetch_all(&mut *self.tx).await?)
    }

    /// Paralisações autorizadas do contrato inteiro.
    pub async fn measurement_whole_pauses(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<WholePauseRow>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT number, start_on::text AS start_on, resumed_on::text AS resumed_on FROM canteiro.contract_pauses WHERE tenant_id=$1 AND contract_id=$2 AND state IN ('paused','resumed') AND group_code IS NULL ORDER BY number")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Trava os contratos informados, em ordem de identificador (troca de contrato).
    pub async fn measurement_lock_contracts(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT id FROM canteiro.contracts WHERE tenant_id=$1 AND id = ANY($2) ORDER BY id FOR UPDATE")
            .bind(tenant)
            .bind(contracts)
            .fetch_all(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Trava a medição (depois do contrato, já travado pela aplicação).
    pub async fn measurement_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredMeasurement>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM canteiro.measurements WHERE tenant_id=$1 AND id=$2 FOR UPDATE"
        )))
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn measurement_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        m: &MeasurementCover<'_>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.measurements(tenant_id, id, contract_id, work_id, number, state, kind, stage, period_start, period_end, competence, schedule_status, delay_reason, pace, physical_percent, justification, editors, created_by, updated_by) VALUES ($1,$2,$3,$4,0,'draft',$5,$6,$7::date,$8::date,date_trunc('month',$7::date)::date,$9,$10,$11,$12::numeric,$13,ARRAY[]::uuid[],$14,$14)")
            .bind(tenant).bind(id).bind(m.contract_id).bind(m.work_id).bind(m.kind).bind(m.stage)
            .bind(m.period_start).bind(m.period_end).bind(m.schedule_status).bind(m.delay_reason)
            .bind(m.pace).bind(m.physical_percent).bind(m.justification).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn measurement_save(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        m: &MeasurementCover<'_>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.measurements SET contract_id=$4, work_id=$5, kind=$6, stage=$7, period_start=$8::date, period_end=$9::date, schedule_status=$10, delay_reason=$11, pace=$12, physical_percent=$13::numeric, justification=$14, version=version+1, updated_by=$15 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
            .bind(tenant).bind(id).bind(version).bind(m.contract_id).bind(m.work_id).bind(m.kind)
            .bind(m.stage).bind(m.period_start).bind(m.period_end).bind(m.schedule_status)
            .bind(m.delay_reason).bind(m.pace).bind(m.physical_percent).bind(m.justification)
            .bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn measurement_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        change: &MeasurementChange<'_>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        let (sql, text) = match change {
            MeasurementChange::Consolidate => (
                "UPDATE canteiro.measurements SET state='consolidated', consolidated_by=$4, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft' AND $5::text IS NULL",
                None,
            ),
            MeasurementChange::Reopen(why) => (
                "UPDATE canteiro.measurements SET state='draft', reopened_by=$4, reopen_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='consolidated'",
                Some(*why),
            ),
            MeasurementChange::Discard(why) => (
                "UPDATE canteiro.measurements SET state='discarded', discarded_by=$4, discard_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'",
                Some(*why),
            ),
        };
        saved(
            sqlx::query(sql)
                .bind(tenant)
                .bind(id)
                .bind(version)
                .bind(actor)
                .bind(text)
                .execute(&mut *self.tx)
                .await,
        )
    }

    /// Retira todas as evidências do rascunho.
    pub async fn measurement_evidence_clear(
        &mut self,
        tenant: Uuid,
        measurement: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        match sqlx::query(
            "DELETE FROM canteiro.measurement_evidence WHERE tenant_id=$1 AND measurement_id=$2",
        )
        .bind(tenant)
        .bind(measurement)
        .execute(&mut *self.tx)
        .await
        {
            Ok(_) => Ok(PauseSaved::Done),
            other => saved(other),
        }
    }

    pub async fn measurement_evidence_insert(
        &mut self,
        tenant: Uuid,
        measurement: Uuid,
        option: &EvidenceOption,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        let (diary, document, nc) = match option.kind.as_str() {
            "diary" => (Some(option.ref_id), None, None),
            "document" => (None, Some(option.ref_id), None),
            _ => (None, None, Some(option.ref_id)),
        };
        saved(sqlx::query("INSERT INTO canteiro.measurement_evidence(tenant_id, id, measurement_id, contract_id, work_id, position, kind, diary_id, document_id, document_version_id, nonconformity_id, label, created_by) SELECT $1,$2,$3,m.contract_id,m.work_id,0,$4,$5,$6,$7,$8,'pendente',$9 FROM canteiro.measurements m WHERE m.tenant_id=$1 AND m.id=$3")
            .bind(tenant).bind(Uuid::new_v4()).bind(measurement).bind(&option.kind).bind(diary)
            .bind(document).bind(option.version_id).bind(nc).bind(actor)
            .execute(&mut *self.tx).await)
    }
}
