//! Ordem de início da execução (issue 27; migração 0051; decisão 0025). O banco grava
//! número, prazo, término, escopo, partes e valor na preparação; a aplicação prepara,
//! autoriza e descarta. O banco repete autoria, gestão, datas, documento, alçada,
//! segregação, exigências técnicas e a transição única para Em andamento.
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
pub struct StoredStartOrder {
    pub id: Uuid,
    pub number: i32,
    pub state: String,
    pub issued_on: String,
    pub start_date: String,
    pub term_quantity: i32,
    pub term_unit: String,
    pub end_date: String,
    pub term_days: i32,
    pub contract_code: String,
    pub contract_version: i64,
    pub perspective: String,
    pub counterparty_id: Uuid,
    pub declared_value: String,
    pub valid_from: String,
    pub valid_to: String,
    pub schedule_id: Uuid,
    pub schedule_number: i32,
    pub schedule_version: i64,
    pub document_id: Uuid,
    pub document_version_id: Uuid,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub authorized_by: Option<Uuid>,
    pub authorized_at: Option<DateTime<Utc>>,
    pub discarded_by: Option<Uuid>,
    pub discarded_at: Option<DateTime<Utc>>,
    pub discard_reason: Option<String>,
    pub version: i64,
}

/// Conferências do banco para a ficha: exigências técnicas no início e hoje e documento
/// ainda assinado. Vazio quando a pessoa não tem vínculo no contrato.
#[derive(Clone, Copy, Debug, Default, sqlx::FromRow)]
pub struct StartChecks {
    pub technical_start: Option<bool>,
    pub technical_today: Option<bool>,
    pub document_signed: Option<bool>,
}

/// Mudança da ordem a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum StartOrderChange<'a> {
    Authorize { grant: Uuid, grant_version: i64 },
    Discard(&'a str),
}

impl AuthTransaction {
    pub async fn contract_start_orders(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredStartOrder>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, number, state, issued_on::text AS issued_on, start_date::text AS start_date, term_quantity, term_unit, end_date::text AS end_date, term_days, contract_code, contract_version, perspective, counterparty_id, declared_value::text AS declared_value, valid_from::text AS valid_from, valid_to::text AS valid_to, schedule_id, schedule_number, schedule_version, document_id, document_version_id, created_by, created_at, authorized_by, authorized_at, discarded_by, discarded_at, discard_reason, version FROM canteiro.contract_start_orders WHERE tenant_id=$1 AND contract_id=$2 ORDER BY number")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Trava a ordem (depois do contrato, já travado pela aplicação).
    pub async fn contract_start_order_lock(
        &mut self,
        tenant: Uuid,
        order: Uuid,
    ) -> Result<Option<(i64, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version, state FROM canteiro.contract_start_orders WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(order)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn contract_start_checks(
        &mut self,
        tenant: Uuid,
        order: Uuid,
    ) -> Result<StartChecks, AuthStoreError> {
        Ok(sqlx::query_as("SELECT technical_start, technical_today, document_signed FROM canteiro.contract_start_checks($1,$2)")
            .bind(tenant)
            .bind(order)
            .fetch_optional(&mut *self.tx)
            .await?
            .unwrap_or_default())
    }

    /// Prepara a ordem. Número, prazo, término, escopo, partes e valor são gravados pelo
    /// banco; os valores provisórios abaixo são substituídos na guarda.
    #[allow(clippy::too_many_arguments)]
    pub async fn contract_start_order_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        id: Uuid,
        issued_on: &str,
        start_date: &str,
        document: (Uuid, Uuid, &[u8]),
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_start_orders(tenant_id, id, contract_id, number, state, issued_on, start_date, term_quantity, term_unit, end_date, term_days, contract_code, contract_version, perspective, counterparty_id, declared_value, valid_from, valid_to, schedule_id, schedule_number, schedule_version, document_id, document_version_id, document_sha256, created_by, updated_by) VALUES ($1,$2,$3,0,'draft',$4::date,$5::date,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,$6,$7,$8,$9,$9)")
            .bind(tenant).bind(id).bind(contract).bind(issued_on).bind(start_date)
            .bind(document.0).bind(document.1).bind(document.2).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_start_order_update(
        &mut self,
        tenant: Uuid,
        order: Uuid,
        version: i64,
        change: &StartOrderChange<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let q = match change {
            StartOrderChange::Authorize { grant, grant_version } => sqlx::query("UPDATE canteiro.contract_start_orders SET state='authorized', authorized_by=$4, authorization_grant_id=$5, authorization_grant_version=$6, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
                .bind(tenant).bind(order).bind(version).bind(actor).bind(grant).bind(grant_version),
            StartOrderChange::Discard(reason) => sqlx::query("UPDATE canteiro.contract_start_orders SET state='discarded', discarded_by=$4, discard_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
                .bind(tenant).bind(order).bind(version).bind(actor).bind(*reason),
        };
        saved(q.execute(&mut *self.tx).await)
    }
}
