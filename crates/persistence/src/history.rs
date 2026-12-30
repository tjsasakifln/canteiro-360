//! Auditoria encadeada, chaves de operação, saída transacional e alocação de edição.
//! Os métodos executam na transação do comando. A autorização é sempre da aplicação;
//! o banco acrescenta isolamento por empresa, autoria da sessão e imutabilidade.
use crate::{
    Database,
    auth::{AuthStoreError, AuthTransaction},
};
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// Origem técnica do registro. Migração é reservada ao proprietário do esquema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditOrigin {
    Web,
    Job,
}
impl AuditOrigin {
    fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Job => "job",
        }
    }
}

/// Entrada de auditoria. `before` e `after` são JSON já serializado e sem segredos.
#[derive(Clone, Debug)]
pub struct AuditRecord<'a> {
    pub tenant: Uuid,
    pub actor: Option<Uuid>,
    pub origin: AuditOrigin,
    pub operation_id: Option<Uuid>,
    pub occurred_at: Option<DateTime<Utc>>,
    pub scope_id: Option<Uuid>,
    pub entity_type: &'a str,
    pub entity_id: Option<Uuid>,
    pub entity_version: Option<i64>,
    pub previous_version: Option<i64>,
    pub action: &'a str,
    pub reason: &'a str,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredAuditEvent {
    pub sequence: i64,
    pub id: Uuid,
    pub recorded_at: DateTime<Utc>,
    pub occurred_at: DateTime<Utc>,
    pub actor_id: Option<Uuid>,
    pub actor_email: Option<String>,
    pub origin: String,
    pub scope_id: Option<Uuid>,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub entity_version: Option<i64>,
    pub previous_version: Option<i64>,
    pub action: String,
    pub reason: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub hash: Vec<u8>,
}

/// Filtro do relatório. `scopes = None` significa todos os eventos da empresa;
/// `Some(lista)` restringe aos escopos autorizados, sem eventos sem escopo.
#[derive(Clone, Debug, Default)]
pub struct AuditFilter {
    pub entity_type: Option<String>,
    pub entity_id: Option<Uuid>,
    pub scopes: Option<Vec<Uuid>>,
    pub recorded_from: Option<DateTime<Utc>>,
    pub recorded_until: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainStatus {
    pub checked: i64,
    pub head: i64,
    pub first_break: Option<i64>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredOperation {
    pub actor_id: Uuid,
    pub request_hash: Vec<u8>,
    pub scope_id: Option<Uuid>,
    pub entity_type: Option<String>,
    pub entity_id: Option<Uuid>,
    pub result: Option<String>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

pub enum OperationReservation {
    /// A chave ficou reservada nesta transação. Concluir antes do commit.
    Reserved,
    /// A chave já existia e foi confirmada por outra transação.
    Existing(StoredOperation),
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredOutbox {
    pub id: Uuid,
    pub kind: String,
    pub payload: String,
    pub status: String,
    pub attempts: i32,
    pub available_at: DateTime<Utc>,
    pub last_error: Option<String>,
    pub version: i64,
    pub created_at: DateTime<Utc>,
    pub delivered_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredNotice {
    pub id: Uuid,
    pub source_id: Uuid,
    pub title: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredAllocation {
    pub holder_id: Uuid,
    pub holder_email: String,
    pub session_id: Uuid,
    pub lease_id: Uuid,
    pub base_version: i64,
    pub acquired_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// Prazo vigente e sessão do titular ainda válida.
    pub live: bool,
}

const AUDIT_COLUMNS: &str = "e.sequence,e.id,e.recorded_at,e.occurred_at,e.actor_id,u.email AS actor_email,e.origin,e.scope_id,e.entity_type,e.entity_id,e.entity_version,e.previous_version,e.action,e.reason,e.before::text AS before,e.after::text AS after,e.hash";
const AUDIT_FILTER: &str = "e.tenant_id=$1 AND ($2::text IS NULL OR e.entity_type=$2) AND ($3::uuid IS NULL OR e.entity_id=$3) AND ($4::uuid[] IS NULL OR e.scope_id=ANY($4)) AND ($5::timestamptz IS NULL OR e.recorded_at>=$5) AND ($6::timestamptz IS NULL OR e.recorded_at<$6)";

const ALLOCATION_SELECT: &str = "SELECT a.holder_id,u.email AS holder_email,a.session_id,a.lease_id,a.base_version,a.acquired_at,a.expires_at,(a.expires_at>clock_timestamp() AND s.revoked_at IS NULL AND s.expires_at>clock_timestamp() AND s.last_seen_at>clock_timestamp()-interval '30 minutes') AS live FROM canteiro.edit_allocations a JOIN canteiro_auth.users u ON u.id=a.holder_id JOIN canteiro_auth.sessions s ON s.id=a.session_id";
impl AuthTransaction {
    /// Grava um evento no fim do encadeamento da empresa e devolve sua sequência.
    pub async fn audit_append(&mut self, record: &AuditRecord<'_>) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar("INSERT INTO canteiro.audit_events(tenant_id,sequence,id,occurred_at,actor_id,origin,operation_id,scope_id,entity_type,entity_id,entity_version,previous_version,action,reason,before,after,previous_hash,hash) VALUES($1,1,$2,COALESCE($3,clock_timestamp()),$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14::jsonb,$15::jsonb,decode(repeat('00',32),'hex'),decode(repeat('00',32),'hex')) RETURNING sequence")
            .bind(record.tenant).bind(Uuid::new_v4()).bind(record.occurred_at).bind(record.actor)
            .bind(record.origin.as_str()).bind(record.operation_id).bind(record.scope_id)
            .bind(record.entity_type).bind(record.entity_id).bind(record.entity_version)
            .bind(record.previous_version).bind(record.action).bind(record.reason)
            .bind(record.before.as_deref()).bind(record.after.as_deref())
            .fetch_one(&mut *self.tx).await?)
    }

    pub async fn audit_page(
        &mut self,
        tenant: Uuid,
        filter: &AuditFilter,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StoredAuditEvent>, AuthStoreError> {
        let query = format!(
            "SELECT {AUDIT_COLUMNS} FROM canteiro.audit_events e LEFT JOIN canteiro_auth.users u ON u.id=e.actor_id WHERE {AUDIT_FILTER} ORDER BY e.sequence LIMIT $7 OFFSET $8"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(filter.entity_type.as_deref())
            .bind(filter.entity_id)
            .bind(filter.scopes.as_deref())
            .bind(filter.recorded_from)
            .bind(filter.recorded_until)
            .bind(limit.clamp(1, 500))
            .bind(offset.max(0))
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn audit_total(
        &mut self,
        tenant: Uuid,
        filter: &AuditFilter,
    ) -> Result<i64, AuthStoreError> {
        let query = format!("SELECT count(*) FROM canteiro.audit_events e WHERE {AUDIT_FILTER}");
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(filter.entity_type.as_deref())
            .bind(filter.entity_id)
            .bind(filter.scopes.as_deref())
            .bind(filter.recorded_from)
            .bind(filter.recorded_until)
            .fetch_one(&mut *self.tx)
            .await?)
    }

    /// Último evento de um objeto, usado para informar quem salvou a versão atual.
    pub async fn audit_latest(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
    ) -> Result<Option<StoredAuditEvent>, AuthStoreError> {
        let query = format!(
            "SELECT {AUDIT_COLUMNS} FROM canteiro.audit_events e LEFT JOIN canteiro_auth.users u ON u.id=e.actor_id WHERE e.tenant_id=$1 AND e.entity_type=$2 AND e.entity_id=$3 ORDER BY e.sequence DESC LIMIT 1"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(entity_type)
            .bind(entity_id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Registro de um ato sobre um objeto numa versão (por exemplo, a importação que
    /// produziu a versão da revisão).
    pub async fn audit_at_version(
        &mut self,
        tenant: Uuid,
        action: &str,
        entity_id: Uuid,
        version: i64,
    ) -> Result<Option<StoredAuditEvent>, AuthStoreError> {
        let query = format!(
            "SELECT {AUDIT_COLUMNS} FROM canteiro.audit_events e LEFT JOIN canteiro_auth.users u ON u.id=e.actor_id WHERE e.tenant_id=$1 AND e.action=$2 AND e.entity_id=$3 AND e.entity_version=$4 ORDER BY e.sequence LIMIT 1"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(action)
            .bind(entity_id)
            .bind(version)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Último ato que produziu a versão vigente do cadastro (criação ou alteração do nome).
    pub async fn audit_last_profile_change(
        &mut self,
        tenant: Uuid,
    ) -> Result<Option<StoredAuditEvent>, AuthStoreError> {
        let query = format!(
            "SELECT {AUDIT_COLUMNS} FROM canteiro.audit_events e LEFT JOIN canteiro_auth.users u ON u.id=e.actor_id WHERE e.tenant_id=$1 AND e.entity_type='organization' AND e.entity_id=$1 AND e.action IN ('organization_created','organization_renamed') ORDER BY e.sequence DESC LIMIT 1"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .fetch_optional(&mut *self.tx)
            .await?)
    }
    pub async fn audit_verify(&mut self, tenant: Uuid) -> Result<ChainStatus, AuthStoreError> {
        let (checked, head, first_break): (i64, i64, Option<i64>) =
            sqlx::query_as("SELECT checked,head,first_break FROM canteiro.audit_verify($1)")
                .bind(tenant)
                .fetch_one(&mut *self.tx)
                .await?;
        Ok(ChainStatus {
            checked,
            head,
            first_break,
        })
    }

    /// Reserva a chave na transação. Uma repetição concorrente espera o commit da
    /// primeira e recebe o registro confirmado; se a primeira desfizer, esta assume.
    pub async fn operation_reserve(
        &mut self,
        tenant: Uuid,
        act: &str,
        key: Uuid,
        actor: Uuid,
        request_hash: &[u8],
        retain_days: i32,
    ) -> Result<OperationReservation, AuthStoreError> {
        let inserted = sqlx::query("INSERT INTO canteiro.operation_keys(tenant_id,act,key,actor_id,request_hash,result_expires_at) VALUES($1,$2,$3,$4,$5,clock_timestamp()+($6::integer * interval '1 day')) ON CONFLICT(tenant_id,act,key) DO NOTHING")
            .bind(tenant).bind(act).bind(key).bind(actor).bind(request_hash).bind(retain_days.clamp(1, 3650))
            .execute(&mut *self.tx).await?.rows_affected();
        if inserted == 1 {
            return Ok(OperationReservation::Reserved);
        }
        let existing: StoredOperation = sqlx::query_as("SELECT actor_id,request_hash,scope_id,entity_type,entity_id,result::text AS result,created_at,completed_at FROM canteiro.operation_keys WHERE tenant_id=$1 AND act=$2 AND key=$3")
            .bind(tenant).bind(act).bind(key).fetch_one(&mut *self.tx).await?;
        Ok(OperationReservation::Existing(existing))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn operation_complete(
        &mut self,
        tenant: Uuid,
        act: &str,
        key: Uuid,
        result: &str,
        scope_id: Option<Uuid>,
        entity_type: Option<&str>,
        entity_id: Option<Uuid>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.operation_keys SET result=$4::jsonb,completed_at=clock_timestamp(),scope_id=$5,entity_type=$6,entity_id=$7 WHERE tenant_id=$1 AND act=$2 AND key=$3 AND completed_at IS NULL")
            .bind(tenant).bind(act).bind(key).bind(result).bind(scope_id).bind(entity_type).bind(entity_id)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Registra a mensagem na transação do fato. A chave de deduplicação impede repetir o envio.
    pub async fn outbox_enqueue(
        &mut self,
        tenant: Uuid,
        kind: &str,
        dedup_key: &str,
        payload: &str,
        operation_id: Option<Uuid>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.outbox(tenant_id,id,kind,dedup_key,payload,operation_id) VALUES($1,$2,$3,$4,$5::jsonb,$6) ON CONFLICT(tenant_id,dedup_key) DO NOTHING")
            .bind(tenant).bind(Uuid::new_v4()).bind(kind).bind(dedup_key).bind(payload).bind(operation_id)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn outbox_list(
        &mut self,
        tenant: Uuid,
        limit: i64,
    ) -> Result<Vec<StoredOutbox>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,kind,payload::text AS payload,status,attempts,available_at,last_error,version,created_at,delivered_at FROM canteiro.outbox WHERE tenant_id=$1 ORDER BY created_at DESC,id LIMIT $2")
            .bind(tenant).bind(limit.clamp(1, 200)).fetch_all(&mut *self.tx).await?)
    }

    pub async fn outbox_get(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredOutbox>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,kind,payload::text AS payload,status,attempts,available_at,last_error,version,created_at,delivered_at FROM canteiro.outbox WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    /// Recoloca uma falha definitiva na fila. A deduplicação do destino continua valendo.
    pub async fn outbox_retry(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.outbox SET status='pending',attempts=0,available_at=clock_timestamp(),last_error=NULL,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='failed' AND version<9223372036854775807")
            .bind(tenant).bind(id).bind(version).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn notices_for(
        &mut self,
        tenant: Uuid,
        recipient: Uuid,
        limit: i64,
    ) -> Result<Vec<StoredNotice>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,source_id,title,body,created_at FROM canteiro.notices WHERE tenant_id=$1 AND recipient_id=$2 ORDER BY created_at DESC,id LIMIT $3")
            .bind(tenant).bind(recipient).bind(limit.clamp(1, 100)).fetch_all(&mut *self.tx).await?)
    }

    /// Consulta a alocação sem bloquear, para exibição.
    pub async fn allocation_peek(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
    ) -> Result<Option<StoredAllocation>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{ALLOCATION_SELECT} WHERE a.tenant_id=$1 AND a.entity_type=$2 AND a.entity_id=$3"
        )))
        .bind(tenant)
        .bind(entity_type)
        .bind(entity_id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }
    /// Bloqueia a alocação existente. `live` considera prazo e sessão do titular.
    pub async fn allocation_lock(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
    ) -> Result<Option<StoredAllocation>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{ALLOCATION_SELECT} WHERE a.tenant_id=$1 AND a.entity_type=$2 AND a.entity_id=$3 FOR UPDATE OF a")))
            .bind(tenant).bind(entity_type).bind(entity_id).fetch_optional(&mut *self.tx).await?)
    }

    /// Cria a alocação somente se não houver outra; a decisão sobre a existente é da aplicação.
    #[allow(clippy::too_many_arguments)]
    pub async fn allocation_insert(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
        holder: Uuid,
        session: Uuid,
        lease: Uuid,
        base_version: i64,
        seconds: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.edit_allocations(tenant_id,entity_type,entity_id,holder_id,session_id,lease_id,base_version,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7,clock_timestamp()+($8::integer * interval '1 second')) ON CONFLICT(tenant_id,entity_type,entity_id) DO NOTHING")
            .bind(tenant).bind(entity_type).bind(entity_id).bind(holder).bind(session).bind(lease).bind(base_version).bind(seconds.clamp(30, 1800))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn allocation_replace(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
        holder: Uuid,
        session: Uuid,
        lease: Uuid,
        base_version: i64,
        seconds: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.edit_allocations SET holder_id=$4,session_id=$5,lease_id=$6,base_version=$7,acquired_at=clock_timestamp(),renewed_at=clock_timestamp(),expires_at=clock_timestamp()+($8::integer * interval '1 second') WHERE tenant_id=$1 AND entity_type=$2 AND entity_id=$3")
            .bind(tenant).bind(entity_type).bind(entity_id).bind(holder).bind(session).bind(lease).bind(base_version).bind(seconds.clamp(30, 1800))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn allocation_renew(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
        lease: Uuid,
        seconds: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.edit_allocations SET renewed_at=clock_timestamp(),expires_at=clock_timestamp()+($5::integer * interval '1 second') WHERE tenant_id=$1 AND entity_type=$2 AND entity_id=$3 AND lease_id=$4 AND expires_at>clock_timestamp()")
            .bind(tenant).bind(entity_type).bind(entity_id).bind(lease).bind(seconds.clamp(30, 1800))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn allocation_release(
        &mut self,
        tenant: Uuid,
        entity_type: &str,
        entity_id: Uuid,
        lease: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("DELETE FROM canteiro.edit_allocations WHERE tenant_id=$1 AND entity_type=$2 AND entity_id=$3 AND lease_id=$4")
            .bind(tenant).bind(entity_type).bind(entity_id).bind(lease)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }
}

/// Mensagem reservada por um consumidor. O prazo de reserva protege contra dois envios
/// simultâneos; a deduplicação do destino protege contra repetição após queda.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ClaimedMessage {
    pub tenant_id: Uuid,
    pub id: Uuid,
    pub kind: String,
    pub payload: String,
    pub attempts: i32,
    pub lease_id: Uuid,
}

/// Acesso do processo de trabalhos. Cada operação abre transação com a empresa da mensagem.
#[derive(Clone)]
pub struct OutboxWorker {
    database: Database,
}

impl OutboxWorker {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    async fn begin(&self, tenant: Uuid) -> Result<AuthTransaction, AuthStoreError> {
        let mut tx = self.database.pool.begin().await?;
        sqlx::query("SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id','',true), set_config('canteiro.operation_id',$2,true)")
            .bind(tenant.to_string()).bind(Uuid::new_v4().to_string())
            .execute(&mut *tx).await?;
        Ok(AuthTransaction { tx })
    }

    /// Transação no contexto da empresa, sem autor, para trabalhos que precisam ler e
    /// gravar várias tabelas juntos (varredura da caixa de pendências).
    pub async fn transaction(&self, tenant: Uuid) -> Result<AuthTransaction, AuthStoreError> {
        self.begin(tenant).await
    }

    /// Empresas com itens abertos na caixa de pendências, sem conteúdo, em páginas pela
    /// ordem do identificador, depois de `after` (revisão 015, M-1).
    pub async fn inbox_tenants(
        &self,
        after: Option<Uuid>,
        limit: i32,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT tenant_id FROM canteiro.inbox_sweep_tenants_after($1, $2)")
                .bind(after)
                .bind(limit)
                .fetch_all(&self.database.pool)
                .await?,
        )
    }

    /// Identificadores prontos de todas as empresas, sem conteúdo.
    pub async fn ready(&self, limit: i32) -> Result<Vec<(Uuid, Uuid)>, AuthStoreError> {
        Ok(
            sqlx::query_as("SELECT tenant_id,id FROM canteiro.outbox_ready($1)")
                .bind(limit)
                .fetch_all(&self.database.pool)
                .await?,
        )
    }

    pub async fn claim(
        &self,
        tenant: Uuid,
        id: Uuid,
        lease_seconds: i32,
    ) -> Result<Option<ClaimedMessage>, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let claimed = sqlx::query_as("WITH selected AS (SELECT tenant_id,id FROM canteiro.outbox WHERE tenant_id=$1 AND id=$2 AND status='pending' AND available_at<=clock_timestamp() AND (lease_until IS NULL OR lease_until<=clock_timestamp()) FOR UPDATE SKIP LOCKED) UPDATE canteiro.outbox o SET lease_id=$3,lease_until=clock_timestamp()+($4::integer * interval '1 second'),attempts=LEAST(o.attempts+1,1000) FROM selected WHERE o.tenant_id=selected.tenant_id AND o.id=selected.id RETURNING o.tenant_id,o.id,o.kind,o.payload::text AS payload,o.attempts,o.lease_id AS lease_id")
            .bind(tenant).bind(id).bind(Uuid::new_v4()).bind(lease_seconds.clamp(1, 600))
            .fetch_optional(&mut *tx.tx).await?;
        tx.commit().await?;
        Ok(claimed)
    }

    /// Entrega idempotente no destino interno. Devolve falso quando já havia sido entregue.
    pub async fn deliver_notice(
        &self,
        tenant: Uuid,
        source_id: Uuid,
        recipient: Uuid,
        title: &str,
        body: &str,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let inserted = sqlx::query("INSERT INTO canteiro.notices(tenant_id,id,source_id,recipient_id,title,body) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(tenant_id,source_id) DO NOTHING")
            .bind(tenant).bind(Uuid::new_v4()).bind(source_id).bind(recipient).bind(title).bind(body)
            .execute(&mut *tx.tx).await?.rows_affected() == 1;
        tx.commit().await?;
        Ok(inserted)
    }

    /// Aviso já entregue com esta origem (revisão 029, M2).
    pub async fn notice_exists(
        &self,
        tenant: Uuid,
        source_id: Uuid,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let found = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM canteiro.notices WHERE tenant_id=$1 AND source_id=$2)",
        )
        .bind(tenant)
        .bind(source_id)
        .fetch_one(&mut *tx.tx)
        .await?;
        tx.commit().await?;
        Ok(found)
    }

    /// Libera a cópia por e-mail retida desta origem, depois da entrega do aviso
    /// (revisão 029, I1). Repetir não muda nada.
    pub async fn release_mail(
        &self,
        tenant: Uuid,
        source_id: Uuid,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let changed = sqlx::query("UPDATE canteiro_auth.mail_outbox SET released_at=clock_timestamp() WHERE source_tenant=$1 AND source_id=$2 AND released_at IS NULL AND discarded_at IS NULL")
            .bind(tenant)
            .bind(source_id)
            .execute(&mut *tx.tx)
            .await?
            .rows_affected()
            == 1;
        tx.commit().await?;
        Ok(changed)
    }

    /// Descarta a cópia por e-mail de um aviso que não foi entregue. Cópia já liberada (o
    /// aviso foi entregue por outra execução) não é descartada (revisão 029-fix, m-2).
    pub async fn discard_mail(&self, tenant: Uuid, source_id: Uuid) -> Result<(), AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        sqlx::query("UPDATE canteiro_auth.mail_outbox SET payload='\\x'::bytea,discarded_at=clock_timestamp() WHERE source_tenant=$1 AND source_id=$2 AND delivered_at IS NULL AND discarded_at IS NULL AND released_at IS NULL")
            .bind(tenant)
            .bind(source_id)
            .execute(&mut *tx.tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Destinatário ainda com vínculo efetivo na empresa da mensagem.
    pub async fn recipient_active(
        &self,
        tenant: Uuid,
        recipient: Uuid,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let active = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM canteiro.organization_members WHERE tenant_id=$1 AND user_id=$2 AND active AND (valid_until IS NULL OR valid_until>clock_timestamp()))")
            .bind(tenant)
            .bind(recipient)
            .fetch_one(&mut *tx.tx)
            .await?;
        tx.commit().await?;
        Ok(active)
    }

    pub async fn organization_name(&self, tenant: Uuid) -> Result<Option<String>, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let name = sqlx::query_scalar("SELECT name FROM canteiro.organizations WHERE tenant_id=$1")
            .bind(tenant)
            .fetch_optional(&mut *tx.tx)
            .await?;
        tx.commit().await?;
        Ok(name)
    }

    /// Confirma a entrega somente com a reserva vigente.
    pub async fn complete(
        &self,
        tenant: Uuid,
        id: Uuid,
        lease: Uuid,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let done = sqlx::query("UPDATE canteiro.outbox SET status='delivered',delivered_at=clock_timestamp(),lease_id=NULL,lease_until=NULL,last_error=NULL WHERE tenant_id=$1 AND id=$2 AND lease_id=$3 AND status='pending'")
            .bind(tenant).bind(id).bind(lease).execute(&mut *tx.tx).await?.rows_affected() == 1;
        tx.commit().await?;
        Ok(done)
    }

    /// Falha recuperável: nova tentativa após o intervalo. Sem intervalo, falha definitiva,
    /// registrada na auditoria da empresa como falha de comunicação separada do fato.
    pub async fn fail(
        &self,
        tenant: Uuid,
        id: Uuid,
        lease: Uuid,
        code: &str,
        retry_after_seconds: Option<i32>,
    ) -> Result<bool, AuthStoreError> {
        if !matches!(
            code,
            "unavailable" | "rejected" | "recipient_missing" | "not_pending" | "superseded"
        ) {
            return Err(AuthStoreError);
        }
        let mut tx = self.begin(tenant).await?;
        let changed = sqlx::query("UPDATE canteiro.outbox SET status=CASE WHEN $5::integer IS NULL THEN 'failed' ELSE 'pending' END,available_at=clock_timestamp()+(COALESCE($5::integer,0) * interval '1 second'),last_error=$4,lease_id=NULL,lease_until=NULL,version=version+1 WHERE tenant_id=$1 AND id=$2 AND lease_id=$3 AND status='pending' AND version<9223372036854775807")
            .bind(tenant).bind(id).bind(lease).bind(code).bind(retry_after_seconds.map(|v| v.clamp(1, 86_400)))
            .execute(&mut *tx.tx).await?.rows_affected() == 1;
        if changed && retry_after_seconds.is_none() {
            tx.audit_append(&AuditRecord {
                tenant,
                actor: None,
                origin: AuditOrigin::Job,
                operation_id: None,
                occurred_at: None,
                scope_id: None,
                entity_type: "communication",
                entity_id: Some(id),
                entity_version: None,
                previous_version: None,
                // Aviso da caixa cuja pendência deixou de valer é cancelado, não falha
                // de comunicação (issue 15).
                action: if code == "not_pending" {
                    "communication_cancelled"
                } else {
                    "communication_failed"
                },
                reason: "",
                before: None,
                after: Some(format!("{{\"erro\":\"{code}\"}}")),
            })
            .await?;
        }
        tx.commit().await?;
        Ok(changed)
    }

    /// Descarta respostas guardadas vencidas; a chave e o hash permanecem.
    pub async fn purge_results(&self) -> Result<i64, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.purge_operation_results()")
                .fetch_one(&self.database.pool)
                .await?,
        )
    }
}
