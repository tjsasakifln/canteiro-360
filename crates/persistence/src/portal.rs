//! Compartilhamentos por item e trilha de quem abriu, respondeu ou revogou.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::Date;
use uuid::Uuid;

pub struct PortalOperation<'a> {
    pub tenant: Uuid,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
}
pub struct ShareWrite<'a> {
    pub id: Uuid,
    pub scope: Uuid,
    pub recipient: Uuid,
    pub purpose: &'a str,
    pub title: &'a str,
    pub message: &'a str,
    pub expires_on: Date,
    pub document: Option<(Uuid, i64, &'a str)>,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredShare {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub recipient_id: Uuid,
    pub actor_id: Uuid,
    pub purpose: String,
    pub active: bool,
    pub document_id: Option<Uuid>,
    pub document_version: Option<i64>,
    pub document_sha256: Option<String>,
}

const SHARE: &str = "SELECT jsonb_build_object('id',s.id,'purpose',s.purpose,'title',s.title,'message',s.message,
    'expires_on',s.expires_on,'active',canteiro.portal_active(s.tenant_id,s.id),'sender',a.email,'recipient',r.email,
    'document',CASE WHEN s.document_id IS NOT NULL THEN jsonb_build_object('sha256',s.document_sha256,
        'reference',jsonb_build_object('id',s.document_id,'version',s.document_version::TEXT),
        'name',(SELECT f.file_name FROM canteiro.document_versions f
            WHERE (f.tenant_id,f.document_id,f.version)=(s.tenant_id,s.document_id,s.document_version))) END,
    'events',(SELECT COALESCE(jsonb_agg(jsonb_build_object('kind',e.kind,'author',u.email,'reason',e.reason,
        -- A situação do envio é a de agora, não a do momento em que chegou.
        'body',e.payload||CASE WHEN e.kind='uploaded' THEN jsonb_build_object('status',COALESCE((SELECT CASE d.status
            WHEN 'accepted' THEN 'Arquivo verificado e guardado.' WHEN 'rejected' THEN 'Arquivo recusado pela verificação.'
            ELSE 'Aguardando verificação de segurança.' END FROM canteiro.document_uploads d
            WHERE (d.tenant_id,d.id)=(e.tenant_id,(e.payload->>'upload')::UUID)),'')) ELSE '{}'::JSONB END,
        'recorded_at',to_char(e.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')) ORDER BY e.version),'[]')
        FROM canteiro.portal_events e JOIN canteiro_auth.users u ON u.id=e.actor_id
        WHERE (e.tenant_id,e.share_id)=(s.tenant_id,s.id)))::TEXT
  FROM canteiro.portal_shares s JOIN canteiro_auth.users a ON a.id=s.actor_id
  JOIN canteiro_auth.users r ON r.id=s.recipient_id WHERE s.tenant_id=$1 AND ";

impl AuthTransaction {
    pub async fn portal_for_recipient(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "{SHARE} s.recipient_id=$2 AND canteiro.portal_active(s.tenant_id,s.id) ORDER BY s.expires_on,s.recorded_at LIMIT 200"
        )))
        .bind(tenant)
        .bind(user)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn portal_for_scope(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "{SHARE} s.scope_id=$2 ORDER BY s.recorded_at DESC LIMIT 300"
        )))
        .bind(tenant)
        .bind(scope)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn portal_share(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredShare>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,scope_id,recipient_id,actor_id,purpose,canteiro.portal_active(tenant_id,id) AS active,
                document_id,document_version,document_sha256
             FROM canteiro.portal_shares WHERE (tenant_id,id)=($1,$2)",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Se a pessoa pode enviar arquivo novo a este registro por um item ativo.
    pub async fn portal_may_upload(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        user: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM canteiro.portal_shares s
             WHERE (s.tenant_id,s.scope_id,s.recipient_id,s.purpose)=($1,$2,$3,'upload') AND canteiro.portal_active(s.tenant_id,s.id))",
        )
        .bind(tenant)
        .bind(scope)
        .bind(user)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn portal_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Vec<u8>, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,id FROM canteiro.portal_shares WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL
             SELECT actor_id,fingerprint,share_id FROM canteiro.portal_events WHERE (tenant_id,operation_key)=($1,$2) LIMIT 1",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn portal_share_insert(
        &mut self,
        w: &ShareWrite<'_>,
        o: &PortalOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.portal_shares
               (tenant_id,id,scope_id,recipient_id,purpose,title,message,expires_on,document_id,document_version,document_sha256,
                actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(o.tenant)
        .bind(w.id)
        .bind(w.scope)
        .bind(w.recipient)
        .bind(w.purpose)
        .bind(w.title)
        .bind(w.message)
        .bind(w.expires_on)
        .bind(w.document.map(|d| d.0))
        .bind(w.document.map(|d| d.1))
        .bind(w.document.map(|d| d.2))
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn portal_event_insert(
        &mut self,
        share: Uuid,
        kind: &str,
        payload: &str,
        reason: &str,
        o: &PortalOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        // A numeração só é lida depois do bloqueio do item.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT||$2::TEXT,61))")
            .bind(o.tenant)
            .bind(share)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query(
            "INSERT INTO canteiro.portal_events(tenant_id,share_id,version,kind,payload,actor_id,operation_key,fingerprint,reason)
             SELECT $1,$2,1+COALESCE(max(e.version),0),$3,$4::JSONB,$5,$6,$7,$8
             FROM canteiro.portal_events e WHERE (e.tenant_id,e.share_id)=($1,$2)",
        )
        .bind(o.tenant)
        .bind(share)
        .bind(kind)
        .bind(payload)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
