//! Pedidos imutáveis e decisões por alçada, com o mesmo histórico para
//! correções de medição e autorizações financeiras.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, sqlx::FromRow)]
pub struct StoredAuthorizedRequest {
    pub id: Uuid,
    pub kind: String,
    pub action: String,
    pub scope_id: Uuid,
    pub contract_id: Option<Uuid>,
    pub work_id: Option<Uuid>,
    pub measurement_id: Option<Uuid>,
    pub measurement_version: Option<i64>,
    pub related_id: Option<Uuid>,
    pub amount: String,
    pub policy_version: i64,
    pub threshold: String,
    pub approvals_required: i16,
    pub conflicted: Vec<Uuid>,
    pub document_id: Option<Uuid>,
    pub document_version: Option<i64>,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
    pub outcome: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredAuthorizedDecision {
    pub request_id: Uuid,
    pub actor_id: Uuid,
    pub grant_id: Option<Uuid>,
    pub grant_version: Option<i64>,
    pub approved: bool,
    pub outcome: String,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub recorded_at: OffsetDateTime,
}

pub struct AuthorizedRequestWrite<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub kind: &'a str,
    pub action: &'a str,
    pub scope: Uuid,
    pub contract: Option<Uuid>,
    pub work: Option<Uuid>,
    pub measurement: Option<(Uuid, i64)>,
    pub related: Option<Uuid>,
    pub amount: &'a str,
    pub policy_version: i64,
    pub threshold: &'a str,
    pub approvals_required: i16,
    pub conflicted: &'a [Uuid],
    pub document: Option<(Uuid, i64, &'a str)>,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub payload: &'a str,
}

pub struct AuthorizedDecisionWrite<'a> {
    pub tenant: Uuid,
    pub request: Uuid,
    pub actor: Uuid,
    pub grant: Option<(Uuid, i64)>,
    pub approved: bool,
    pub outcome: &'a str,
    pub valid_approvals: i16,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
}

macro_rules! select {
    ($suffix:literal) => {
        concat!(
            "SELECT r.id,r.kind,r.action,r.scope_id,r.contract_id,r.work_id,r.measurement_id,r.measurement_version,
                    r.related_id,r.amount::TEXT AS amount,r.policy_version,r.threshold::TEXT AS threshold,
                    r.approvals_required,r.conflicted,r.document_id,r.document_version,r.actor_id,r.fingerprint,
                    r.reason,r.payload::TEXT AS payload,r.recorded_at,
                    canteiro.request_outcome(r.tenant_id,r.id) AS outcome
             FROM canteiro.authorized_requests r WHERE r.tenant_id=$1 ",
            $suffix
        )
    };
}

impl AuthTransaction {
    pub async fn authorized_request(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredAuthorizedRequest>, AuthStoreError> {
        Ok(sqlx::query_as(select!("AND r.id=$2"))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn authorized_request_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredAuthorizedRequest>, AuthStoreError> {
        Ok(sqlx::query_as(select!("AND r.operation_key=$2"))
            .bind(tenant)
            .bind(operation)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Pendentes primeiro, depois os mais recentes dos escopos autorizados.
    pub async fn authorized_requests(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
        limit: i64,
    ) -> Result<Vec<StoredAuthorizedRequest>, AuthStoreError> {
        Ok(sqlx::query_as(select!(
            "AND r.scope_id=ANY($2)
             ORDER BY canteiro.request_outcome(r.tenant_id,r.id)<>'pending',r.recorded_at DESC,r.id LIMIT $3"
        ))
        .bind(tenant)
        .bind(scopes)
        .bind(limit)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Todos os pedidos de uma cadeia de medição, na ordem de registro.
    pub async fn authorized_measurement_requests(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Vec<StoredAuthorizedRequest>, AuthStoreError> {
        Ok(sqlx::query_as(select!(
            "AND r.contract_id=$2 AND r.work_id=$3 AND r.action='approve_measurement' ORDER BY r.recorded_at,r.id"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Lote aprovado e vigente desta medição.
    pub async fn active_suppression(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        measurement: Uuid,
    ) -> Result<Option<StoredAuthorizedRequest>, AuthStoreError> {
        Ok(sqlx::query_as(select!(
            "AND r.contract_id=$2 AND r.work_id=$3 AND r.measurement_id=$4
             AND canteiro.suppression_active(r.tenant_id,r.id)"
        ))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(measurement)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn suppression_is_active(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.suppression_active($1,$2)")
                .bind(tenant)
                .bind(request)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn authorized_decisions(
        &mut self,
        tenant: Uuid,
        requests: &[Uuid],
    ) -> Result<Vec<StoredAuthorizedDecision>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT request_id,actor_id,grant_id,grant_version,approved,outcome,fingerprint,reason,recorded_at
             FROM canteiro.authorized_decisions WHERE tenant_id=$1 AND request_id=ANY($2)
             ORDER BY recorded_at,actor_id",
        )
        .bind(tenant)
        .bind(requests)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn authorized_decision_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredAuthorizedDecision>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT request_id,actor_id,grant_id,grant_version,approved,outcome,fingerprint,reason,recorded_at
             FROM canteiro.authorized_decisions WHERE tenant_id=$1 AND operation_key=$2",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn authorized_request_insert(
        &mut self,
        w: AuthorizedRequestWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.authorized_requests
               (tenant_id,id,kind,action,scope_id,contract_id,work_id,measurement_id,measurement_version,related_id,
                amount,policy_version,threshold,approvals_required,conflicted,document_id,document_version,
                document_sha256,actor_id,operation_key,fingerprint,reason,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::NUMERIC,$12,$13::NUMERIC,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23::JSONB)",
        )
        .bind(w.tenant).bind(w.id).bind(w.kind).bind(w.action).bind(w.scope).bind(w.contract).bind(w.work)
        .bind(w.measurement.map(|m| m.0)).bind(w.measurement.map(|m| m.1)).bind(w.related)
        .bind(w.amount).bind(w.policy_version).bind(w.threshold).bind(w.approvals_required).bind(w.conflicted)
        .bind(w.document.map(|d| d.0)).bind(w.document.map(|d| d.1)).bind(w.document.map(|d| d.2))
        .bind(w.actor).bind(w.operation).bind(w.fingerprint).bind(w.reason).bind(w.payload)
        .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn authorized_decision_insert(
        &mut self,
        w: AuthorizedDecisionWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.authorized_decisions
               (tenant_id,request_id,actor_id,grant_id,grant_version,approved,outcome,valid_approvals,
                operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(w.tenant)
        .bind(w.request)
        .bind(w.actor)
        .bind(w.grant.map(|g| g.0))
        .bind(w.grant.map(|g| g.1))
        .bind(w.approved)
        .bind(w.outcome)
        .bind(w.valid_approvals)
        .bind(w.operation)
        .bind(w.fingerprint)
        .bind(w.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
