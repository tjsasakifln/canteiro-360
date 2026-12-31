//! Propostas, políticas e atos de pré-aditivo. Esta camada não escreve no contrato.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredAmendmentPolicy {
    pub contract_id: Uuid,
    pub version: i64,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub policy: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredPreAmendment {
    pub contract_id: Uuid,
    pub contract_version: i64,
    pub id: Uuid,
    pub root_id: Uuid,
    pub prior_id: Option<Uuid>,
    pub variation: i64,
    pub version: i64,
    pub subject_version: i64,
    pub author_id: Uuid,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub state: String,
    pub action: String,
    pub reason: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredAmendmentSummary {
    pub id: Uuid,
    pub root_id: Uuid,
    pub variation: i64,
    pub version: i64,
    pub state: String,
    pub title: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredAmendmentAct {
    pub version: i64,
    pub actor_id: Uuid,
    pub state: String,
    pub action: String,
    pub reason: String,
    pub recorded_at: OffsetDateTime,
}

pub struct PolicyWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub version: i64,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub policy: &'a str,
}

pub struct AmendmentWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub contract_version: i64,
    pub id: Uuid,
    pub root: Uuid,
    pub prior: Option<Uuid>,
    pub variation: i64,
    pub version: i64,
    pub subject: i64,
    pub author: Uuid,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub policy: Option<i64>,
    pub state: &'a str,
    pub action: &'a str,
    pub reason: &'a str,
    pub payload: &'a str,
}

macro_rules! amendment {
    ($suffix:literal) => { concat!(
        "SELECT contract_id,contract_version,id,root_id,prior_id,variation,version,subject_version,
                author_id,actor_id,fingerprint,state,action,reason,payload::TEXT AS payload,recorded_at
         FROM canteiro.pre_amendment_versions WHERE tenant_id=$1 ",$suffix
    ) };
}

impl AuthTransaction {
    pub async fn pre_amendment_contract_choices(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT c.id, v.payload#>>'{contract,draft,object}'
           FROM canteiro.commercial_records c JOIN canteiro.commercial_versions v
             ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                (c.tenant_id,c.kind,c.scope_id,c.id,c.current_version)
           WHERE c.tenant_id=$1 AND c.kind='contract' AND c.scope_id=ANY($2)
             AND jsonb_typeof(v.payload#>'{contract,formalization}')='object'
           ORDER BY c.contract_year DESC,c.contract_sequence DESC LIMIT 5000",
        )
        .bind(tenant)
        .bind(scopes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_policy(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<StoredAmendmentPolicy>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT contract_id,version,actor_id,fingerprint,policy::TEXT AS policy
           FROM canteiro.pre_amendment_policies WHERE (tenant_id,contract_id)=($1,$2)
           ORDER BY version DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_policy_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredAmendmentPolicy>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT contract_id,version,actor_id,fingerprint,policy::TEXT AS policy
           FROM canteiro.pre_amendment_policies WHERE (tenant_id,operation_key)=($1,$2)",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_put_policy(
        &mut self,
        write: PolicyWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.pre_amendment_policies
           (tenant_id,contract_id,version,actor_id,operation_key,fingerprint,reason,policy)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8::JSONB)",
        )
        .bind(write.tenant)
        .bind(write.contract)
        .bind(write.version)
        .bind(write.actor)
        .bind(write.operation)
        .bind(write.fingerprint)
        .bind(write.reason)
        .bind(write.policy)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn pre_amendment_current(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredPreAmendment>, AuthStoreError> {
        Ok(sqlx::query_as(amendment!(
            "AND contract_id=$2 AND id=$3 ORDER BY version DESC LIMIT 1"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredPreAmendment>, AuthStoreError> {
        Ok(sqlx::query_as(amendment!("AND operation_key=$2"))
            .bind(tenant)
            .bind(operation)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn pre_amendment_is_latest_variation(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        root: Uuid,
        variation: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM canteiro.pre_amendment_versions
            WHERE (tenant_id,contract_id,root_id)=($1,$2,$3) AND variation>$4 AND version=1)",
        )
        .bind(tenant)
        .bind(contract)
        .bind(root)
        .bind(variation)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_list(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        works: &[Uuid],
    ) -> Result<Vec<StoredAmendmentSummary>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,root_id,variation,version,state,title FROM (
                SELECT DISTINCT ON (id) id,root_id,variation,version,state,recorded_at,
                       payload#>>'{input,title}' AS title,payload#>'{calculation,works}' AS works
                FROM canteiro.pre_amendment_versions
                WHERE (tenant_id,contract_id)=($1,$2) ORDER BY id,version DESC
             ) current WHERE works <@ to_jsonb($3::UUID[])
             ORDER BY recorded_at DESC,id LIMIT 100",
        )
        .bind(tenant)
        .bind(contract)
        .bind(works)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_history(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        id: Uuid,
    ) -> Result<Vec<StoredAmendmentAct>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,actor_id,state,action,reason,recorded_at
          FROM canteiro.pre_amendment_versions WHERE (tenant_id,contract_id,id)=($1,$2,$3)
          ORDER BY version DESC LIMIT 100",
        )
        .bind(tenant)
        .bind(contract)
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn pre_amendment_append(
        &mut self,
        w: AmendmentWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.pre_amendment_versions
               (tenant_id,contract_id,contract_version,id,root_id,prior_id,variation,version,
                subject_version,author_id,actor_id,operation_key,fingerprint,policy_version,state,action,reason,payload)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18::JSONB)")
            .bind(w.tenant).bind(w.contract).bind(w.contract_version).bind(w.id)
            .bind(w.root).bind(w.prior).bind(w.variation).bind(w.version).bind(w.subject)
            .bind(w.author).bind(w.actor).bind(w.operation).bind(w.fingerprint).bind(w.policy)
            .bind(w.state).bind(w.action).bind(w.reason).bind(w.payload)
            .execute(&mut *self.tx).await?;
        Ok(())
    }
}
