//! Cronograma contratual e versões de planejamento (issue 26; migração 0049; decisão 0024).
//! O banco grava datas, calendário, valor, períodos e grupos da versão na abertura; a
//! aplicação distribui percentuais e valores na versão em preparação, aprova e descarta.
//! O banco repete autoria, gestão, estado, faixa do valor, segregação e fechamento.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::catalogs::Saved;
use chrono::{DateTime, Utc};
use uuid::Uuid;

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() >= 1 => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(Saved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502" | "22P02" | "22007" | "22008") => {
                Ok(Saved::Refused)
            }
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSchedule {
    pub id: Uuid,
    pub number: i32,
    pub state: String,
    pub calendar_policy: String,
    pub start_date: String,
    pub end_date: String,
    pub effective_from: String,
    pub reason: Option<String>,
    pub memory: Option<String>,
    pub document_id: Option<Uuid>,
    pub contract_code: String,
    pub contract_version: i64,
    pub base_total: String,
    pub editors: Vec<Uuid>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub approved_by: Option<Uuid>,
    pub approved_at: Option<DateTime<Utc>>,
    pub discarded_by: Option<Uuid>,
    pub discarded_at: Option<DateTime<Utc>>,
    pub discard_reason: Option<String>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSchedulePeriod {
    pub id: Uuid,
    pub schedule_id: Uuid,
    pub position: i32,
    pub start_date: String,
    pub end_date: String,
    pub days: i32,
    pub residual: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredScheduleGroup {
    pub id: Uuid,
    pub schedule_id: Uuid,
    pub position: i32,
    pub group_code: String,
    pub title: String,
    pub base_amount: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredScheduleCell {
    pub group_id: Uuid,
    pub period_id: Uuid,
    pub percent: String,
    pub amount: String,
}

/// Dados da abertura. O banco grava calendário, início, valor e referência do contrato;
/// no cronograma zero, também término e vigência.
#[derive(Clone, Debug, Default)]
pub struct ScheduleOpening {
    pub end_date: String,
    pub effective_from: String,
    pub reason: Option<String>,
    pub memory: Option<String>,
    pub document: Option<(Uuid, Uuid, Vec<u8>)>,
}

/// Mudança da versão a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum ScheduleChange<'a> {
    /// Distribuição gravada: só avança a versão e registra quem editou.
    Touch,
    Approve {
        grant: Uuid,
        grant_version: i64,
    },
    Discard(&'a str),
}

impl AuthTransaction {
    pub async fn contract_schedules(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredSchedule>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, number, state, calendar_policy, start_date::text AS start_date, end_date::text AS end_date, effective_from::text AS effective_from, reason, memory, document_id, contract_code, contract_version, base_total::text AS base_total, editors, created_by, created_at, approved_by, approved_at, discarded_by, discarded_at, discard_reason, version FROM canteiro.contract_schedules WHERE tenant_id=$1 AND contract_id=$2 ORDER BY number, created_at")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Trava a versão (depois do contrato, já travado pela aplicação).
    pub async fn contract_schedule_lock(
        &mut self,
        tenant: Uuid,
        schedule: Uuid,
    ) -> Result<Option<i64>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT version FROM canteiro.contract_schedules WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(schedule)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn contract_schedule_periods(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredSchedulePeriod>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, schedule_id, position, start_date::text AS start_date, end_date::text AS end_date, days, residual FROM canteiro.contract_schedule_periods WHERE tenant_id=$1 AND contract_id=$2 ORDER BY schedule_id, position")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_schedule_groups(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredScheduleGroup>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, schedule_id, position, group_code, title, base_amount::text AS base_amount FROM canteiro.contract_schedule_groups WHERE tenant_id=$1 AND contract_id=$2 ORDER BY schedule_id, position")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_schedule_cells(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredScheduleCell>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT group_id, period_id, percent::text AS percent, amount::text AS amount FROM canteiro.contract_schedule_cells WHERE tenant_id=$1 AND contract_id=$2")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Fechamento conferido pelo banco (só a quem tem vínculo no contrato).
    pub async fn contract_schedule_checks(
        &mut self,
        tenant: Uuid,
        schedule: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_schedule_checks($1,$2)")
                .bind(tenant)
                .bind(schedule)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn contract_schedule_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        id: Uuid,
        o: &ScheduleOpening,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let (doc, doc_version, sha) = match &o.document {
            Some((d, v, s)) => (Some(*d), Some(*v), Some(s.clone())),
            None => (None, None, None),
        };
        // Número, calendário, início, valor e referência do contrato são gravados pelo
        // banco; os valores provisórios abaixo são substituídos na guarda.
        saved(sqlx::query("INSERT INTO canteiro.contract_schedules(tenant_id, id, contract_id, number, state, calendar_policy, start_date, end_date, effective_from, reason, memory, document_id, document_version_id, document_sha256, contract_code, contract_version, base_total, editors, created_by, updated_by) VALUES ($1,$2,$3,0,'draft','DIAS_FIXOS_SICOP',$4::date,$4::date,$5::date,$6,$7,$8,$9,$10,'-',1,0,ARRAY[$11::uuid],$11,$11)")
            .bind(tenant).bind(id).bind(contract).bind(&o.end_date).bind(&o.effective_from)
            .bind(&o.reason).bind(&o.memory).bind(doc).bind(doc_version).bind(sha).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_schedule_cell(
        &mut self,
        tenant: Uuid,
        group: Uuid,
        period: Uuid,
        percent: &str,
        amount: &str,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.contract_schedule_cells SET percent=$4::numeric, amount=$5::numeric WHERE tenant_id=$1 AND group_id=$2 AND period_id=$3")
            .bind(tenant).bind(group).bind(period).bind(percent).bind(amount)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_schedule_update(
        &mut self,
        tenant: Uuid,
        schedule: Uuid,
        version: i64,
        change: &ScheduleChange<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let q = match change {
            ScheduleChange::Touch => sqlx::query("UPDATE canteiro.contract_schedules SET version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
                .bind(tenant).bind(schedule).bind(version).bind(actor),
            ScheduleChange::Approve { grant, grant_version } => sqlx::query("UPDATE canteiro.contract_schedules SET state='approved', approved_by=$4, approval_grant_id=$5, approval_grant_version=$6, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
                .bind(tenant).bind(schedule).bind(version).bind(actor).bind(grant).bind(grant_version),
            ScheduleChange::Discard(reason) => sqlx::query("UPDATE canteiro.contract_schedules SET state='discarded', discarded_by=$4, discard_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
                .bind(tenant).bind(schedule).bind(version).bind(actor).bind(*reason),
        };
        saved(q.execute(&mut *self.tx).await)
    }
}
