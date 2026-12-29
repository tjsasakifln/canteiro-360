//! Empreitada global por etapas (issue 25; migração 0047; decisão 0023). O banco fotografa
//! grupos e etapas da base ao incluir a obra e liga cada item à sua etapa; a aplicação lê
//! e grava o critério de entrega no rascunho. O banco repete autoria, estado, gestão,
//! imutabilidade da estrutura e prontidão do contrato global.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::catalogs::Saved;
use uuid::Uuid;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredStage {
    pub id: Uuid,
    pub contract_work_id: Uuid,
    pub work_id: Uuid,
    pub kind: String,
    pub parent_id: Option<Uuid>,
    pub position: i32,
    pub group_code: String,
    pub title: String,
    pub base_amount: String,
    pub criterion: Option<String>,
    pub criterion_by: Option<Uuid>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredStageItem {
    pub service_id: Uuid,
    pub stage_id: Uuid,
}

impl AuthTransaction {
    pub async fn contract_stages(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredStage>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, contract_work_id, work_id, kind, parent_id, position, group_code, title, base_amount::text AS base_amount, criterion, criterion_by, version FROM canteiro.contract_stages WHERE tenant_id=$1 AND contract_id=$2 ORDER BY contract_work_id, position")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_stage_items(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredStageItem>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT service_id, stage_id FROM canteiro.contract_stage_items WHERE tenant_id=$1 AND contract_id=$2 ORDER BY stage_id, service_id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Prontidão da estrutura do preço global conferida pelo banco (só a quem tem vínculo).
    pub async fn contract_stage_checks(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_stage_checks($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn contract_stage_criterion(
        &mut self,
        tenant: Uuid,
        stage: Uuid,
        version: i64,
        criterion: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let done = sqlx::query("UPDATE canteiro.contract_stages SET criterion=$4, criterion_by=$5, version=version+1, updated_by=$5 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND kind='stage'")
            .bind(tenant).bind(stage).bind(version).bind(criterion).bind(actor)
            .execute(&mut *self.tx).await;
        match done {
            Ok(d) if d.rows_affected() >= 1 => Ok(Saved::Done),
            Ok(_) => Ok(Saved::Stale),
            Err(sqlx::Error::Database(db))
                if matches!(db.code().as_deref(), Some("23514" | "42501")) =>
            {
                Ok(Saved::Refused)
            }
            Err(e) => Err(e.into()),
        }
    }
}
