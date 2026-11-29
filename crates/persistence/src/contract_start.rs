//! Ordem de início imutável, separada das versões do instrumento comercial.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::NaiveDate;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredStartOrder {
    pub contract_id: Uuid,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub starts_on: NaiveDate,
    pub payload: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredStartDocument {
    pub id: Uuid,
    pub version: i64,
    pub label: String,
    pub sha256: String,
}

pub struct StartWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub actor: Uuid,
    pub key: Uuid,
    pub fingerprint: &'a [u8],
    pub number: &'a str,
    pub issued_on: NaiveDate,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub document: Uuid,
    pub document_version: i64,
    pub document_sha256: &'a str,
    pub payload: &'a str,
    pub works: &'a [Uuid],
}

impl AuthTransaction {
    pub async fn contract_start_order(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<StoredStartOrder>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT contract_id,actor_id,operation_key,fingerprint,starts_on,payload::TEXT AS payload
             FROM canteiro.contract_start_orders WHERE tenant_id=$1 AND contract_id=$2",
        ).bind(tenant).bind(contract).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn contract_start_documents(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        exact: Option<(Uuid, i64)>,
    ) -> Result<Vec<StoredStartDocument>, AuthStoreError> {
        let (id, version) = exact.map_or((None, None), |(id, version)| (Some(id), Some(version)));
        Ok(sqlx::query_as(
            "SELECT d.id,v.version,(v.description || ' · ' || v.file_name || ' · versão ' || v.version::TEXT) AS label,v.sha256
             FROM canteiro.documents d JOIN canteiro.document_versions v
               ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
             WHERE d.tenant_id=$1 AND d.scope_id=$2 AND v.category IN ('contractual','evidence')
               AND v.content_type='application/pdf'
               AND NOT EXISTS (
                   SELECT 1 FROM canteiro.commercial_records r
                   JOIN canteiro.commercial_versions cv
                      ON (cv.tenant_id,cv.kind,cv.scope_id,cv.id,cv.version)=
                         (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
                   CROSS JOIN LATERAL jsonb_array_elements(cv.payload#>'{contract,draft,documents}') AS links(j)
                   LEFT JOIN canteiro.document_versions original
                      ON (original.tenant_id,original.document_id,original.version)=
                         (r.tenant_id,(links.j#>>'{document,id}')::UUID,(links.j->>'version')::BIGINT)
                   WHERE (r.tenant_id,r.kind,r.id)=(d.tenant_id,'contract',d.scope_id)
                     AND links.j->>'kind'='instrument'
                     AND ((links.j#>>'{document,id}')::UUID=d.id OR original.sha256=v.sha256)
               )
               AND ($3::UUID IS NULL OR (d.id=$3 AND v.version=$4))
             ORDER BY v.created_at DESC,d.id,v.version DESC LIMIT 200",
        ).bind(tenant).bind(contract).bind(id).bind(version).fetch_all(&mut *self.tx).await?)
    }

    /// A ordem e esta comunicação são inseridas uma só vez na mesma transação.
    /// Não usar um upsert com colunas-alvo: ele exige leitura da caixa do destinatário.
    pub async fn contract_start_notify(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        recipient: Uuid,
        event: Uuid,
        starts_on: NaiveDate,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.user_notices
               (tenant_id,recipient_id,event_id,kind,scope_id,target_id,due_on,essential)
             VALUES ($1,$2,$3,'contract_start',$4,$4,$5,TRUE)",
        )
        .bind(tenant)
        .bind(recipient)
        .bind(event)
        .bind(contract)
        .bind(starts_on)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "INSERT INTO canteiro.user_notice_outbox
               (tenant_id,recipient_id,event_id,kind,channel)
             VALUES ($1,$2,$3,'contract_start','internal')",
        )
        .bind(tenant)
        .bind(recipient)
        .bind(event)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn contract_start_write(
        &mut self,
        w: &StartWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        if w.works.is_empty() {
            return Ok(false);
        }
        let inserted = sqlx::query(
            "INSERT INTO canteiro.contract_start_orders
               (tenant_id,contract_id,contract_version,schedule_version,actor_id,operation_key,fingerprint,
                order_number,issued_on,starts_on,ends_on,document_id,document_version,document_sha256,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15::JSONB)
             ON CONFLICT DO NOTHING",
        ).bind(w.tenant).bind(w.contract).bind(w.contract_version)
        .bind(w.schedule_version).bind(w.actor).bind(w.key).bind(w.fingerprint)
        .bind(w.number).bind(w.issued_on).bind(w.starts_on).bind(w.ends_on)
        .bind(w.document).bind(w.document_version).bind(w.document_sha256).bind(w.payload)
        .execute(&mut *self.tx).await?.rows_affected() == 1;
        if inserted {
            sqlx::query(
                "INSERT INTO canteiro.contract_start_order_works(tenant_id,contract_id,work_id)
                 SELECT $1,$2,work_id FROM unnest($3::UUID[]) AS src(work_id)",
            )
            .bind(w.tenant)
            .bind(w.contract)
            .bind(w.works)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(inserted)
    }
}
