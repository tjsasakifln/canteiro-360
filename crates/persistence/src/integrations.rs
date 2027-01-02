//! #61. Conexões externas, credenciais, avisos recebidos, operações externas,
//! assinaturas por provedor e exportação completa. O chamador já autorizou.
use crate::auth::{AuthStore, AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

pub struct IntegrationOperation<'a> {
    pub tenant: Uuid,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
}
pub struct ConnectionWrite<'a> {
    pub id: Uuid,
    pub kind: &'a str,
    pub label: &'a str,
    pub account_ref: &'a str,
    pub scopes: Vec<String>,
    pub scope_ids: Vec<Uuid>,
    pub public_id: &'a str,
    pub destination_url: Option<&'a str>,
    pub expires_on: Date,
    pub reason: &'a str,
}
pub struct SecretWrite<'a> {
    pub connection: Uuid,
    pub generation: i64,
    pub prefix: &'a str,
    pub secret_hash: Option<&'a [u8]>,
    pub sealed_secret: Option<&'a [u8]>,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredConnection {
    pub id: Uuid,
    pub kind: String,
    pub label: String,
    pub account_ref: String,
    pub scopes: Vec<String>,
    pub scope_ids: Vec<Uuid>,
    pub public_id: String,
    pub destination_url: Option<String>,
    pub expires_on: Date,
    pub actor_id: Uuid,
    pub situation: String,
    pub version: i64,
    pub generation: i64,
    /// Quem trocou o segredo por último (ou criou a conexão) responde por ela.
    pub responsible: Uuid,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredCredential {
    pub tenant: Uuid,
    pub connection: Uuid,
    pub generation: i64,
    pub scopes: Vec<String>,
    pub scope_ids: Vec<Uuid>,
    pub responsible: Uuid,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredWebhookConnection {
    pub tenant: Uuid,
    pub connection: Uuid,
    pub generation: i64,
    pub sealed_secret: Vec<u8>,
    pub responsible: Uuid,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredOperation {
    pub id: Uuid,
    pub connection_id: Uuid,
    pub kind: String,
    pub idempotency_key: Uuid,
    pub request: String,
    pub actor_id: Uuid,
    pub recorded_at: OffsetDateTime,
    pub finished: bool,
    /// Próxima tentativa planejada pelo banco, quando a operação continua.
    pub next_attempt_at: Option<OffsetDateTime>,
    /// Último registro do aviso por e-mail ao responsável, se houver.
    pub mail_event: Option<String>,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredAttempt {
    pub attempt: i16,
    pub action: String,
    pub outcome: String,
    pub recorded_at: OffsetDateTime,
}
#[derive(Clone, Copy, sqlx::FromRow)]
pub struct IntegrationMailLease {
    pub job_tenant: Uuid,
    pub job_operation: Uuid,
    pub job_lease: Uuid,
    pub job_recipient: Uuid,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredSignatureRequest {
    pub id: Uuid,
    pub connection_id: Uuid,
    pub operation_id: Uuid,
    pub scope_id: Uuid,
    pub document_id: Uuid,
    pub document_version: i64,
    pub document_sha256: String,
    pub signer_name: String,
    pub actor_id: Uuid,
    pub idempotency_key: Uuid,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredApiVersion {
    pub document_id: Uuid,
    pub version: i64,
    pub active_version: i64,
    pub file_name: String,
    pub sha256: String,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredApiSignature {
    pub document_id: Uuid,
    pub version: i64,
    pub signer: String,
    pub signed_at: OffsetDateTime,
}
#[derive(Clone, sqlx::FromRow)]
pub struct ExternalLease {
    pub task_tenant: Uuid,
    pub task_id: Uuid,
    pub task_actor: Uuid,
    pub task_lease: Uuid,
}
#[derive(Clone, sqlx::FromRow)]
pub struct SignatureCheck {
    pub task_tenant: Uuid,
    pub task_id: Uuid,
    pub task_actor: Uuid,
}
pub struct ExportWrite<'a> {
    pub id: Uuid,
    pub purpose: &'a str,
    pub destination: Option<Uuid>,
    pub archive: &'a [u8],
    pub archive_sha256: &'a str,
    pub manifest_signature: &'a str,
    pub table_count: i32,
    pub row_count: i64,
}

const CONNECTION: &str = "SELECT c.id,c.kind,c.label,c.account_ref,c.scopes,c.scope_ids,c.public_id,c.destination_url,
    c.expires_on,c.actor_id,canteiro.integration_situation(c.tenant_id,c.id) AS situation,
    COALESCE((SELECT max(e.version) FROM canteiro.integration_events e WHERE (e.tenant_id,e.connection_id)=(c.tenant_id,c.id)),0) AS version,
    COALESCE((SELECT max(s.generation) FROM canteiro.integration_secrets s WHERE (s.tenant_id,s.connection_id)=(c.tenant_id,c.id)),0) AS generation,
    COALESCE(canteiro.integration_responsible(c.tenant_id,c.id),c.actor_id) AS responsible
  FROM canteiro.integration_connections c WHERE c.tenant_id=$1";

/// Identificador de tabela lido do catálogo: só minúsculas, dígitos e sublinhado.
fn table_name(value: &str) -> Option<&str> {
    (!value.is_empty()
        && value.len() <= 63
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
    .then_some(value)
}

impl AuthTransaction {
    pub async fn integration_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Vec<u8>, Uuid)>, AuthStoreError> {
        // Dois envios simultâneos com a mesma chave ficam em série: o segundo
        // encontra o primeiro e responde como repetição, sem violar a chave.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT||$2::TEXT,6105))")
            .bind(tenant)
            .bind(operation)
            .execute(&mut *self.tx)
            .await?;
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,id FROM canteiro.integration_connections WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,connection_id FROM canteiro.integration_events WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,id FROM canteiro.signature_requests WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,id FROM canteiro.organization_exports WHERE (tenant_id,operation_key)=($1,$2) LIMIT 1",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Serializa as alterações de uma conexão, como o gatilho do banco.
    pub async fn integration_lock(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT||$2::TEXT,6101))")
            .bind(tenant)
            .bind(connection)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn integration_connection(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredConnection>, AuthStoreError> {
        Ok(
            sqlx::query_as(sqlx::AssertSqlSafe(format!("{CONNECTION} AND c.id=$2")))
                .bind(tenant)
                .bind(id)
                .fetch_optional(&mut *self.tx)
                .await?,
        )
    }

    pub async fn integration_connections(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredConnection>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{CONNECTION} ORDER BY c.recorded_at DESC LIMIT 200"
        )))
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Último uso, chamadas de hoje e trilha de eventos da conexão, em JSON.
    pub async fn integration_usage(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
    ) -> Result<(Option<OffsetDateTime>, i64, String, Option<String>), AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT (SELECT max(k.recorded_at) FROM canteiro.integration_calls k WHERE (k.tenant_id,k.connection_id)=($1,$2)),
                (SELECT count(*) FROM canteiro.integration_calls k WHERE (k.tenant_id,k.connection_id)=($1,$2)
                    AND k.recorded_at>=(date_trunc('day',clock_timestamp() AT TIME ZONE 'America/Sao_Paulo') AT TIME ZONE 'America/Sao_Paulo')),
                (SELECT COALESCE(jsonb_agg(jsonb_build_object('kind',e.kind,'author',u.email,'reason',e.reason,
                    'recorded_at',to_char(e.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')) ORDER BY e.version),'[]')::TEXT
                    FROM canteiro.integration_events e JOIN canteiro_auth.users u ON u.id=e.actor_id
                    WHERE (e.tenant_id,e.connection_id)=($1,$2)),
                (SELECT u.email FROM canteiro_auth.users u WHERE u.id=canteiro.integration_responsible($1,$2))",
        )
        .bind(tenant)
        .bind(connection)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn integration_prefix(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT prefix FROM canteiro.integration_secrets WHERE (tenant_id,connection_id)=($1,$2)
             ORDER BY generation DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(connection)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn integration_connection_insert(
        &mut self,
        w: &ConnectionWrite<'_>,
        o: &IntegrationOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.integration_connections(tenant_id,id,kind,label,account_ref,scopes,scope_ids,public_id,
                destination_url,expires_on,actor_id,operation_key,fingerprint,reason)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(o.tenant)
        .bind(w.id)
        .bind(w.kind)
        .bind(w.label)
        .bind(w.account_ref)
        .bind(&w.scopes)
        .bind(&w.scope_ids)
        .bind(w.public_id)
        .bind(w.destination_url)
        .bind(w.expires_on)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(w.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn integration_secret_insert(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        w: &SecretWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.integration_secrets(tenant_id,connection_id,generation,prefix,secret_hash,sealed_secret,actor_id)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(tenant)
        .bind(w.connection)
        .bind(w.generation)
        .bind(w.prefix)
        .bind(w.secret_hash)
        .bind(w.sealed_secret)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn integration_event_insert(
        &mut self,
        connection: Uuid,
        version: i64,
        kind: &str,
        reason: &str,
        o: &IntegrationOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.integration_events(tenant_id,connection_id,version,kind,reason,actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(o.tenant)
        .bind(connection)
        .bind(version)
        .bind(kind)
        .bind(reason)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Credencial de API pela função protegida. Sem linha quando o prefixo não
    /// existe, o resumo não confere ou a conexão não está ativa.
    pub async fn integration_credential(
        &mut self,
        prefix: &str,
        hash: &[u8],
    ) -> Result<Option<StoredCredential>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT tenant,connection,generation,scopes,scope_ids,responsible FROM canteiro_meta.integration_credential($1,$2)",
        )
        .bind(prefix)
        .bind(hash)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn webhook_connection(
        &mut self,
        public_id: &str,
    ) -> Result<Option<StoredWebhookConnection>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT tenant,connection,generation,sealed_secret,responsible FROM canteiro_meta.webhook_connection($1)",
        )
        .bind(public_id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Segredo cifrado da geração atual de uma conexão de aviso.
    pub async fn integration_sealed_secret(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
    ) -> Result<Option<(i64, Vec<u8>)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT generation,sealed_secret FROM canteiro.integration_secrets
             WHERE (tenant_id,connection_id)=($1,$2) AND sealed_secret IS NOT NULL ORDER BY generation DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(connection)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn integration_call_insert(
        &mut self,
        tenant: Uuid,
        credential: &StoredCredential,
        route: &str,
        outcome: &str,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.integration_calls(tenant_id,id,connection_id,generation,route,outcome,actor_id)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(tenant)
        .bind(Uuid::new_v4())
        .bind(credential.connection)
        .bind(credential.generation)
        .bind(route)
        .bind(outcome)
        .bind(credential.responsible)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Versões de documentos de um escopo, para a API. Sempre da empresa da
    /// credencial e do escopo já autorizado.
    pub async fn api_document_versions(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredApiVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT v.document_id,v.version,d.active_version,v.file_name,v.sha256
             FROM canteiro.document_versions v JOIN canteiro.documents d ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
             WHERE v.tenant_id=$1 AND d.tenant_id=$1 AND d.scope_id=$2 AND v.category<>'field_photo'
             ORDER BY v.created_at DESC,v.document_id,v.version DESC LIMIT 101",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn api_document_signatures(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredApiSignature>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT s.document_id,s.version,s.signer,s.signed_at FROM canteiro.document_signatures s
             JOIN canteiro.documents d ON (d.tenant_id,d.id)=(s.tenant_id,s.document_id)
             WHERE s.tenant_id=$1 AND d.scope_id=$2 ORDER BY s.recorded_at LIMIT 1000",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn external_operation_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        connection: Uuid,
        kind: &str,
        request: &str,
        actor: Uuid,
    ) -> Result<Uuid, AuthStoreError> {
        let key = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO canteiro.external_operations(tenant_id,id,connection_id,kind,idempotency_key,request,actor_id)
             VALUES($1,$2,$3,$4,$5,$6::JSONB,$7)",
        )
        .bind(tenant)
        .bind(id)
        .bind(connection)
        .bind(kind)
        .bind(key)
        .bind(request)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(key)
    }

    pub async fn external_operation(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT o.id,o.connection_id,o.kind,o.idempotency_key,o.request::TEXT AS request,o.actor_id,o.recorded_at,
                EXISTS (SELECT 1 FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(o.tenant_id,o.id)
                    AND (a.outcome IN ('accepted','found','rejected','blocked','superseded') OR a.attempt>=6)) AS finished,
                (SELECT a.retry_after FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(o.tenant_id,o.id)
                    ORDER BY a.attempt DESC LIMIT 1) AS next_attempt_at,
                (SELECT m.event FROM canteiro.integration_mail_attempts m WHERE (m.tenant_id,m.operation_id)=(o.tenant_id,o.id)
                    ORDER BY m.recorded_at DESC, m.attempt DESC LIMIT 1) AS mail_event
             FROM canteiro.external_operations o WHERE (o.tenant_id,o.id)=($1,$2)",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn external_operations(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT o.id,o.connection_id,o.kind,o.idempotency_key,o.request::TEXT AS request,o.actor_id,o.recorded_at,
                EXISTS (SELECT 1 FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(o.tenant_id,o.id)
                    AND (a.outcome IN ('accepted','found','rejected','blocked','superseded') OR a.attempt>=6)) AS finished,
                (SELECT a.retry_after FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(o.tenant_id,o.id)
                    ORDER BY a.attempt DESC LIMIT 1) AS next_attempt_at,
                (SELECT m.event FROM canteiro.integration_mail_attempts m WHERE (m.tenant_id,m.operation_id)=(o.tenant_id,o.id)
                    ORDER BY m.recorded_at DESC, m.attempt DESC LIMIT 1) AS mail_event
             FROM canteiro.external_operations o WHERE o.tenant_id=$1 ORDER BY o.recorded_at DESC LIMIT 50",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn external_attempts(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Vec<StoredAttempt>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT attempt,action,outcome,recorded_at FROM canteiro.external_attempts
             WHERE (tenant_id,operation_id)=($1,$2) ORDER BY attempt",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn signature_request_insert(
        &mut self,
        id: Uuid,
        connection: Uuid,
        operation_id: Uuid,
        scope: Uuid,
        document: (Uuid, i64, &str),
        signer: (&str, &str),
        o: &IntegrationOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.signature_requests(tenant_id,id,connection_id,operation_id,scope_id,document_id,
                document_version,document_sha256,signer_name,signer_email,actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
        )
        .bind(o.tenant)
        .bind(id)
        .bind(connection)
        .bind(operation_id)
        .bind(scope)
        .bind(document.0)
        .bind(document.1)
        .bind(document.2)
        .bind(signer.0)
        .bind(signer.1)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn signature_request(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredSignatureRequest>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.id,r.connection_id,r.operation_id,r.scope_id,r.document_id,r.document_version,r.document_sha256,
                r.signer_name,r.actor_id,o.idempotency_key
             FROM canteiro.signature_requests r JOIN canteiro.external_operations o ON (o.tenant_id,o.id)=(r.tenant_id,r.operation_id)
             WHERE (r.tenant_id,r.id)=($1,$2)",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn signature_request_by_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredSignatureRequest>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.id,r.connection_id,r.operation_id,r.scope_id,r.document_id,r.document_version,r.document_sha256,
                r.signer_name,r.actor_id,o.idempotency_key
             FROM canteiro.signature_requests r JOIN canteiro.external_operations o ON (o.tenant_id,o.id)=(r.tenant_id,r.operation_id)
             WHERE (r.tenant_id,r.operation_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Serializa avisos com o mesmo identificador, antes de ler o recibo.
    pub async fn webhook_lock(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
        event: &str,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT||$2::TEXT||$3,6104))")
            .bind(tenant)
            .bind(connection)
            .bind(event)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Bloqueia o pedido (mesma chave do gatilho) e devolve a última sequência
    /// e se já há desfecho.
    pub async fn signature_progress(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<(Option<i64>, bool), AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT||$2::TEXT,6102))")
            .bind(tenant)
            .bind(request)
            .execute(&mut *self.tx)
            .await?;
        Ok(sqlx::query_as(
            "SELECT max(sequence),COALESCE(bool_or(state<>'sent'),false) FROM canteiro.signature_events
             WHERE (tenant_id,request_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(request)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn signature_event_insert(
        &mut self,
        tenant: Uuid,
        request: Uuid,
        sequence: i64,
        state: &str,
        reported_sha256: Option<&str>,
        origin: &str,
        event_id: Option<&str>,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.signature_events(tenant_id,request_id,sequence,state,reported_sha256,origin,event_id,actor_id)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(tenant)
        .bind(request)
        .bind(sequence)
        .bind(state)
        .bind(reported_sha256)
        .bind(origin)
        .bind(event_id)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn webhook_receipt(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
        event: &str,
    ) -> Result<Option<(Vec<u8>, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT payload_sha256,outcome FROM canteiro.webhook_receipts WHERE (tenant_id,connection_id,event_id)=($1,$2,$3)",
        )
        .bind(tenant)
        .bind(connection)
        .bind(event)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn webhook_receipt_insert(
        &mut self,
        tenant: Uuid,
        connection: Uuid,
        event: &str,
        request: Uuid,
        sequence: i64,
        payload_sha256: &[u8],
        outcome: &str,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.webhook_receipts(tenant_id,connection_id,event_id,request_id,sequence,payload_sha256,outcome,actor_id)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(tenant)
        .bind(connection)
        .bind(event)
        .bind(request)
        .bind(sequence)
        .bind(payload_sha256)
        .bind(outcome)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Pedidos de assinatura de um escopo, com eventos e revisão atual, em JSON.
    pub async fn signature_requests_for_scope(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('id',r.id,'document_name',v.file_name,'document_version',r.document_version,
                'document_sha256',r.document_sha256,'active_version',d.active_version,'signer_name',r.signer_name,
                'operation',r.operation_id,
                'events',(SELECT COALESCE(jsonb_agg(jsonb_build_object('sequence',e.sequence,'state',e.state,'origin',e.origin,
                    'recorded_at',to_char(e.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')) ORDER BY e.sequence),'[]')
                    FROM canteiro.signature_events e WHERE (e.tenant_id,e.request_id)=(r.tenant_id,r.id)))::TEXT
             FROM canteiro.signature_requests r
             JOIN canteiro.documents d ON (d.tenant_id,d.id)=(r.tenant_id,r.document_id)
             JOIN canteiro.document_versions v ON (v.tenant_id,v.document_id,v.version)=(r.tenant_id,r.document_id,r.document_version)
             WHERE r.tenant_id=$1 AND r.scope_id=$2 ORDER BY r.recorded_at DESC LIMIT 100",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Tabelas da empresa no esquema de negócio, lidas do catálogo.
    pub async fn export_tables(&mut self) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT c.relname::TEXT FROM pg_class c JOIN pg_attribute a ON a.attrelid=c.oid
             WHERE c.relnamespace='canteiro'::regnamespace AND c.relkind='r' AND a.attname='tenant_id' AND NOT a.attisdropped
             ORDER BY 1",
        )
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Colunas de uma tabela, com o tipo, lidas do catálogo.
    pub async fn export_columns(
        &mut self,
        table: &str,
    ) -> Result<Vec<(String, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT a.attname::TEXT,format_type(a.atttypid,a.atttypmod) FROM pg_attribute a
             WHERE a.attrelid=('canteiro.'||quote_ident($1))::regclass AND a.attnum>0 AND NOT a.attisdropped
             ORDER BY a.attnum",
        )
        .bind(table)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Estimativa do tamanho dos dados da empresa, em bytes, antes de montar
    /// o arquivo. Binários contam pelo tamanho em base64.
    pub async fn export_estimate(
        &mut self,
        table: &str,
        tenant: Uuid,
    ) -> Result<i64, AuthStoreError> {
        let Some(table) = table_name(table) else {
            return Err(AuthStoreError::default());
        };
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COALESCE(sum(pg_column_size(t.*)),0)::BIGINT*4/3 FROM canteiro.\"{table}\" t WHERE t.tenant_id=$1"
        )))
        .bind(tenant)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Linhas de uma tabela da empresa em JSON, uma por linha, sob RLS, só
    /// com as colunas indicadas. Binários saem em base64.
    pub async fn export_rows(
        &mut self,
        table: &str,
        tenant: Uuid,
        columns: &[(String, String)],
    ) -> Result<Vec<String>, AuthStoreError> {
        let Some(table) = table_name(table) else {
            return Err(AuthStoreError::default());
        };
        let mut fields = Vec::with_capacity(columns.len());
        for (name, kind) in columns {
            let Some(name) = table_name(name) else {
                return Err(AuthStoreError::default());
            };
            fields.push(if kind == "bytea" {
                format!("'{name}',encode(t.\"{name}\",'base64')")
            } else {
                format!("'{name}',t.\"{name}\"")
            });
        }
        if fields.is_empty() {
            return Ok(vec![]);
        }
        // jsonb_build_object aceita até 100 argumentos; junta em blocos.
        let object = fields
            .chunks(50)
            .map(|c| format!("jsonb_build_object({})", c.join(",")))
            .collect::<Vec<_>>()
            .join("||");
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT ({object})::TEXT FROM canteiro.\"{table}\" t WHERE t.tenant_id=$1 ORDER BY 1"
        )))
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Dicionário: colunas, tipos, obrigatoriedade, chaves e relações.
    pub async fn export_dictionary(&mut self, tables: &[String]) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(jsonb_build_object('tabela',c.relname,
                'descricao',COALESCE(obj_description(c.oid,'pg_class'),''),
                'colunas',(SELECT jsonb_agg(jsonb_build_object('nome',a.attname,'tipo',format_type(a.atttypid,a.atttypmod),
                    'obrigatoria',a.attnotnull) ORDER BY a.attnum) FROM pg_attribute a
                    WHERE a.attrelid=c.oid AND a.attnum>0 AND NOT a.attisdropped),
                'chave_primaria',(SELECT jsonb_agg(a.attname ORDER BY a.attnum) FROM pg_constraint k
                    JOIN pg_attribute a ON a.attrelid=k.conrelid AND a.attnum=ANY(k.conkey)
                    WHERE k.conrelid=c.oid AND k.contype='p'),
                'relacoes',(SELECT COALESCE(jsonb_agg(jsonb_build_object('colunas',(SELECT jsonb_agg(a.attname ORDER BY a.attnum)
                    FROM pg_attribute a WHERE a.attrelid=k.conrelid AND a.attnum=ANY(k.conkey)),
                    'referencia',k.confrelid::regclass::TEXT)),'[]') FROM pg_constraint k
                    WHERE k.conrelid=c.oid AND k.contype='f')) ORDER BY c.relname),'[]')::TEXT
             FROM pg_class c WHERE c.relnamespace='canteiro'::regnamespace AND c.relname=ANY($1)",
        )
        .bind(tables)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn export_insert(
        &mut self,
        w: &ExportWrite<'_>,
        o: &IntegrationOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.organization_exports(tenant_id,id,purpose,destination_id,archive,archive_sha256,
                manifest_signature,table_count,row_count,actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
        )
        .bind(o.tenant)
        .bind(w.id)
        .bind(w.purpose)
        .bind(w.destination)
        .bind(w.archive)
        .bind(w.archive_sha256)
        .bind(w.manifest_signature)
        .bind(w.table_count)
        .bind(w.row_count)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn exports(&mut self, tenant: Uuid) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('id',x.id,'purpose',x.purpose,'author',u.email,
                'recorded_at',to_char(x.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                'archive_sha256',x.archive_sha256,'size',octet_length(x.archive),'table_count',x.table_count,'row_count',x.row_count,
                'destination',(SELECT c.label FROM canteiro.integration_connections c WHERE (c.tenant_id,c.id)=(x.tenant_id,x.destination_id)),
                'downloads',(SELECT COALESCE(jsonb_agg(jsonb_build_object('author',w.email,
                    'recorded_at',to_char(d.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')) ORDER BY d.recorded_at),'[]')
                    FROM canteiro.organization_export_downloads d JOIN canteiro_auth.users w ON w.id=d.actor_id
                    WHERE (d.tenant_id,d.export_id)=(x.tenant_id,x.id)))::TEXT
             FROM canteiro.organization_exports x JOIN canteiro_auth.users u ON u.id=x.actor_id
             WHERE x.tenant_id=$1 ORDER BY x.recorded_at DESC LIMIT 20",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn export_archive(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<(Vec<u8>, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT archive,archive_sha256 FROM canteiro.organization_exports WHERE (tenant_id,id)=($1,$2)",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn export_download_insert(
        &mut self,
        tenant: Uuid,
        export: Uuid,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.organization_export_downloads(tenant_id,id,export_id,actor_id) VALUES($1,$2,$3,$4)",
        )
        .bind(tenant)
        .bind(Uuid::new_v4())
        .bind(export)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}

impl AuthTransaction {
    pub async fn integration_mail_claim(
        &mut self,
    ) -> Result<Option<IntegrationMailLease>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT job_tenant,job_operation,job_lease,job_recipient FROM canteiro_meta.claim_integration_mail()",
        )
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn integration_mail_ready(
        &mut self,
        l: IntegrationMailLease,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.integration_mail_ready($1,$2,$3)")
                .bind(l.job_tenant)
                .bind(l.job_operation)
                .bind(l.job_lease)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn integration_mail_finish(
        &mut self,
        l: IntegrationMailLease,
        event: &str,
        receipt: Option<&str>,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.finish_integration_mail($1,$2,$3,$4,$5)")
                .bind(l.job_tenant)
                .bind(l.job_operation)
                .bind(l.job_lease)
                .bind(event)
                .bind(receipt)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// E-mail de uma pessoa, para o aviso ao responsável.
    pub async fn user_email(&mut self, user: Uuid) -> Result<Option<String>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT email FROM canteiro_auth.users WHERE id=$1")
                .bind(user)
                .fetch_optional(&mut *self.tx)
                .await?,
        )
    }
}

impl AuthStore {
    /// Transação de leitura num único retrato, para a exportação completa.
    pub async fn begin_snapshot(&self) -> Result<AuthTransaction, AuthStoreError> {
        let mut tx = self.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx.tx)
            .await?;
        Ok(tx)
    }

    pub async fn external_claim(
        &self,
        kinds: &[&str],
    ) -> Result<Option<ExternalLease>, AuthStoreError> {
        let kinds: Vec<String> = kinds.iter().map(|k| (*k).to_owned()).collect();
        Ok(sqlx::query_as(
            "SELECT task_tenant,task_id,task_actor,task_lease FROM canteiro_meta.claim_external_operation($1)",
        )
        .bind(kinds)
        .fetch_optional(&self.database.pool)
        .await?)
    }

    pub async fn external_start(
        &self,
        lease: &ExternalLease,
        action: &str,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.start_external_attempt($1,$2,$3,$4)")
                .bind(lease.task_tenant)
                .bind(lease.task_id)
                .bind(lease.task_lease)
                .bind(action)
                .fetch_one(&self.database.pool)
                .await?,
        )
    }

    pub async fn external_finish(
        &self,
        lease: &ExternalLease,
        outcome: &str,
        provider_ref: Option<&str>,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.finish_external_attempt($1,$2,$3,$4,$5)")
                .bind(lease.task_tenant)
                .bind(lease.task_id)
                .bind(lease.task_lease)
                .bind(outcome)
                .bind(provider_ref)
                .fetch_one(&self.database.pool)
                .await?,
        )
    }

    pub async fn signature_check_claim(
        &self,
        minutes: i32,
    ) -> Result<Option<SignatureCheck>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT task_tenant,task_id,task_actor FROM canteiro_meta.claim_signature_check($1)",
        )
        .bind(minutes)
        .fetch_optional(&self.database.pool)
        .await?)
    }
}
