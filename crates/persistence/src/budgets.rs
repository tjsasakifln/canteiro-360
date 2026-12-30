//! Orçamentos são snapshots com CAS, reserva ligada à sessão e histórico imutável.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, sqlx::FromRow)]
pub struct StoredBudgetVersion {
    pub scope_id: Uuid,
    pub version: i64,
    pub payload: String,
    pub state: String,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub action: String,
    pub evidence: String,
    pub created_at: OffsetDateTime,
}
pub struct BudgetWrite<'a> {
    pub tenant: Uuid,
    pub scope: Uuid,
    pub expected: Option<i64>,
    pub actor: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub payload: &'a str,
    pub state: &'a str,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BudgetTransition {
    Duplicate,
    Refresh,
    Index,
    CreateVariation,
    StartReview,
    ReturnToReview,
    Finalize,
    Approve,
    Deapprove,
}

impl BudgetTransition {
    fn key(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate",
            Self::Refresh => "refresh",
            Self::Index => "index",
            Self::CreateVariation => "create_variation",
            Self::StartReview => "start_review",
            Self::ReturnToReview => "return_to_review",
            Self::Finalize => "finalize",
            Self::Approve => "approve",
            Self::Deapprove => "deapprove",
        }
    }
}

impl AuthTransaction {
    pub async fn budget_current(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        let version: Option<i64> = sqlx::query_scalar(
            "SELECT current_version FROM canteiro.budget_records
             WHERE tenant_id=$1 AND scope_id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_optional(&mut *self.tx)
        .await?;
        match version {
            Some(version) => self.budget_version(tenant, scope, version).await,
            None => Ok(None),
        }
    }
    pub async fn budget_version(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        version: i64,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT scope_id,version,payload::TEXT AS payload,state,actor_id,
                    operation_key,fingerprint,reason,lifecycle_action AS action,
                    lifecycle_evidence::TEXT AS evidence,created_at
             FROM canteiro.budget_versions WHERE tenant_id=$1 AND scope_id=$2 AND version=$3",
        )
        .bind(tenant)
        .bind(scope)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }
    pub async fn budget_has_contract_binding(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        version: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM canteiro.contract_budget_bindings
              WHERE tenant_id=$1 AND budget_scope_id=$2 AND budget_version=$3)",
        )
        .bind(tenant)
        .bind(scope)
        .bind(version)
        .fetch_one(&mut *self.tx)
        .await?)
    }
    pub async fn budget_list(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<StoredBudgetVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.scope_id,v.version,v.payload::TEXT AS payload,v.state,
             v.actor_id,v.operation_key,v.fingerprint,v.reason,v.lifecycle_action AS action,
             v.lifecycle_evidence::TEXT AS evidence,v.created_at
             FROM canteiro.budget_records b JOIN canteiro.budget_versions v
             ON v.tenant_id=b.tenant_id AND v.scope_id=b.scope_id
             AND v.version=b.current_version
             WHERE b.tenant_id=$1 AND b.scope_id=ANY($2)
             ORDER BY b.scope_id LIMIT 100",
        )
        .bind(tenant)
        .bind(scopes)
        .fetch_all(&mut *self.tx)
        .await?)
    }
    pub async fn budget_history(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredBudgetVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT scope_id,version,payload::TEXT AS payload,state,actor_id,
             operation_key,fingerprint,reason,lifecycle_action AS action,
             lifecycle_evidence::TEXT AS evidence,created_at
             FROM canteiro.budget_versions WHERE tenant_id=$1 AND scope_id=$2
             ORDER BY version DESC LIMIT 200",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_all(&mut *self.tx)
        .await?)
    }
    pub async fn budget_operation(
        &mut self,
        tenant: Uuid,
        key: Uuid,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT scope_id,version,payload::TEXT AS payload,state,actor_id,
             operation_key,fingerprint,reason,lifecycle_action AS action,
             lifecycle_evidence::TEXT AS evidence,created_at
             FROM canteiro.budget_versions
             WHERE tenant_id=$1 AND operation_key=$2",
        )
        .bind(tenant)
        .bind(key)
        .fetch_optional(&mut *self.tx)
        .await?)
    }
    pub async fn budget_acquire_lease(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        actor: Uuid,
        session: Uuid,
        key: Uuid,
        next_version: i64,
    ) -> Result<Option<OffsetDateTime>, AuthStoreError> {
        if !(1..=i64::from(u32::MAX)).contains(&next_version) {
            return Ok(None);
        }
        // A revisão da reserva só pode avançar, inclusive após aguardar um
        // conflito concorrente. A mesma chave em nova revisão recebe novo prazo.
        Ok(sqlx::query_scalar(
            "INSERT INTO canteiro.budget_edit_leases AS e
             (tenant_id,scope_id,actor_id,session_id,lease_id,version,expires_at)
             SELECT $1,$2,$3,$4,$5,$6,clock_timestamp()+interval '2 minutes'
             WHERE EXISTS (
                SELECT 1 FROM canteiro_auth.sessions s
                JOIN canteiro_auth.users u ON u.id=s.user_id
                WHERE s.id=$4 AND s.user_id=$3 AND s.stage='authenticated'
                  AND s.revoked_at IS NULL AND s.expires_at>clock_timestamp()
                  AND s.last_seen_at>clock_timestamp()-interval '30 minutes'
                  AND u.verified AND s.password_version=u.password_version
                  AND (NOT (u.privileged OR u.mfa_secret IS NOT NULL) OR s.mfa_verified)
             )
             AND COALESCE((
                SELECT b.current_version FROM canteiro.budget_records b
                WHERE b.tenant_id=$1 AND b.scope_id=$2
             ),0)=$6-1
             ON CONFLICT (tenant_id,scope_id) DO UPDATE
             SET actor_id=$3,session_id=$4,lease_id=$5,version=$6,
                 expires_at=CASE
                  WHEN e.actor_id=$3 AND e.session_id=$4 AND e.lease_id=$5
                     AND e.version=$6 AND e.expires_at>clock_timestamp() THEN e.expires_at
                  ELSE EXCLUDED.expires_at END
             WHERE e.version<=$6 AND (
                (e.actor_id=$3 AND e.session_id=$4 AND e.lease_id=$5 AND e.version=$6)
                OR e.expires_at<=clock_timestamp()
                OR e.version<$6
                OR NOT EXISTS (
                  SELECT 1 FROM canteiro_auth.sessions s
                  JOIN canteiro_auth.users u ON u.id=s.user_id
                  WHERE s.id=e.session_id AND s.user_id=e.actor_id
                  AND s.stage='authenticated'
                  AND s.revoked_at IS NULL AND s.expires_at>clock_timestamp()
                  AND s.last_seen_at>clock_timestamp()-interval '30 minutes'
                  AND u.verified AND s.password_version=u.password_version
                  AND (NOT (u.privileged OR u.mfa_secret IS NOT NULL) OR s.mfa_verified)))
             RETURNING expires_at",
        )
        .bind(tenant)
        .bind(scope)
        .bind(actor)
        .bind(session)
        .bind(key)
        .bind(next_version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }
    pub async fn budget_lease_usable(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        actor: Uuid,
        session: Uuid,
        key: Uuid,
        next_version: i64,
    ) -> Result<bool, AuthStoreError> {
        if !(1..=i64::from(u32::MAX)).contains(&next_version) {
            return Ok(false);
        }
        // Serialize confirmation with a competing lease acquisition, including
        // the first revision where no budget_records row exists to lock.
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT true FROM canteiro.budget_edit_leases e
             JOIN canteiro_auth.sessions s ON s.id=e.session_id AND s.user_id=e.actor_id
             JOIN canteiro_auth.users u ON u.id=s.user_id
             WHERE e.tenant_id=$1 AND e.scope_id=$2 AND e.actor_id=$3
             AND e.session_id=$4 AND e.lease_id=$5 AND e.version=$6
             AND e.expires_at>clock_timestamp()
             AND COALESCE((
                SELECT b.current_version FROM canteiro.budget_records b
                WHERE b.tenant_id=$1 AND b.scope_id=$2
             ),0)=$6-1
             AND s.stage='authenticated'
             AND s.revoked_at IS NULL AND s.expires_at>clock_timestamp()
             AND s.last_seen_at>clock_timestamp()-interval '30 minutes'
             AND u.verified AND s.password_version=u.password_version
             AND (NOT (u.privileged OR u.mfa_secret IS NOT NULL) OR s.mfa_verified)
             FOR UPDATE OF e",
        )
        .bind(tenant)
        .bind(scope)
        .bind(actor)
        .bind(session)
        .bind(key)
        .bind(next_version)
        .fetch_optional(&mut *self.tx)
        .await?
        .unwrap_or(false))
    }
    pub async fn budget_release_lease(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        actor: Uuid,
        session: Uuid,
        key: Uuid,
        version: i64,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "DELETE FROM canteiro.budget_edit_leases
             WHERE tenant_id=$1 AND scope_id=$2 AND actor_id=$3 AND session_id=$4
             AND lease_id=$5 AND version=$6",
        )
        .bind(tenant)
        .bind(scope)
        .bind(actor)
        .bind(session)
        .bind(key)
        .bind(version)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
    pub async fn budget_write(
        &mut self,
        w: &BudgetWrite<'_>,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        self.budget_write_inner(w, "legacy", "{}").await
    }
    pub async fn budget_write_transition(
        &mut self,
        w: &BudgetWrite<'_>,
        action: BudgetTransition,
        evidence: &str,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        self.budget_write_inner(w, action.key(), evidence).await
    }
    async fn budget_write_inner(
        &mut self,
        w: &BudgetWrite<'_>,
        action: &str,
        evidence: &str,
    ) -> Result<Option<StoredBudgetVersion>, AuthStoreError> {
        let next = if let Some(expected) = w.expected {
            match expected.checked_add(1) {
                Some(n) => n,
                None => return Ok(None),
            }
        } else {
            1
        };
        let count = if let Some(previous) = w.expected {
            sqlx::query(
                "UPDATE canteiro.budget_records SET current_version=$4
                 WHERE tenant_id=$1 AND scope_id=$2 AND current_version=$3",
            )
            .bind(w.tenant)
            .bind(w.scope)
            .bind(previous)
            .bind(next)
            .execute(&mut *self.tx)
            .await?
            .rows_affected()
        } else {
            sqlx::query(
                "INSERT INTO canteiro.budget_records(tenant_id,scope_id,current_version)
                 VALUES($1,$2,1) ON CONFLICT DO NOTHING",
            )
            .bind(w.tenant)
            .bind(w.scope)
            .execute(&mut *self.tx)
            .await?
            .rows_affected()
        };
        if count != 1 {
            return Ok(None);
        }
        sqlx::query(
            "INSERT INTO canteiro.budget_versions(
             tenant_id,scope_id,version,payload,state,policy,actor_id,
             operation_key,fingerprint,reason,lifecycle_action,lifecycle_evidence)
             VALUES($1,$2,$3,$4::JSONB,$5,'C360-DECIMAL-1',$6,$7,$8,$9,$10,$11::JSONB)",
        )
        .bind(w.tenant)
        .bind(w.scope)
        .bind(next)
        .bind(w.payload)
        .bind(w.state)
        .bind(w.actor)
        .bind(w.operation_key)
        .bind(w.fingerprint)
        .bind(w.reason)
        .bind(action)
        .bind(evidence)
        .execute(&mut *self.tx)
        .await?;
        self.budget_current(w.tenant, w.scope).await
    }
}
