//! Caixa de pendências (issue 15). A aplicação decide destinatários, elegibilidade e
//! textos; o banco garante um item aberto por pessoa e dever, evento do produtor gravado
//! uma vez, item fechado imutável e atos do destinatário só pela própria pessoa.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::{DateTime, Utc};
use uuid::Uuid;

macro_rules! item_columns {
    () => {
        "id,recipient_id,duty_key,category,impact,essential,source_type,source_id,scope_id,required_action,excluded_users,admin_only,to_char(due_on,'YYYY-MM-DD') AS due_on,status,closed_reason,closed_at,forwarded_by,forward_note,forwarded_to,muted,occurrences,last_event_at,version,created_at,to_char((created_at AT TIME ZONE 'America/Sao_Paulo')::date,'YYYY-MM-DD') AS created_day"
    };
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredInboxItem {
    pub id: Uuid,
    pub recipient_id: Uuid,
    pub duty_key: String,
    pub category: String,
    pub impact: String,
    pub essential: bool,
    pub source_type: String,
    pub source_id: Uuid,
    pub scope_id: Option<Uuid>,
    pub required_action: Option<String>,
    pub excluded_users: Vec<Uuid>,
    pub admin_only: bool,
    pub due_on: Option<String>,
    pub status: String,
    pub closed_reason: Option<String>,
    pub closed_at: Option<DateTime<Utc>>,
    pub forwarded_by: Option<Uuid>,
    pub forward_note: Option<String>,
    pub forwarded_to: Option<Uuid>,
    pub muted: bool,
    pub occurrences: i32,
    pub last_event_at: DateTime<Utc>,
    pub version: i64,
    pub created_at: DateTime<Utc>,
    pub created_day: String,
}

/// Item a criar para um destinatário.
#[derive(Clone, Debug)]
pub struct NewInboxItem<'a> {
    pub recipient: Uuid,
    pub duty_key: &'a str,
    pub category: &'a str,
    pub impact: &'a str,
    pub essential: bool,
    pub source_type: &'a str,
    pub source_id: Uuid,
    pub scope_id: Option<Uuid>,
    pub required_action: Option<&'a str>,
    pub excluded_users: &'a [Uuid],
    pub admin_only: bool,
    pub due_on: Option<&'a str>,
    pub forwarded_by: Option<Uuid>,
    pub forward_note: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raised {
    Created(Uuid),
    Repeated(Uuid),
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDelivery {
    pub item_id: String,
    pub stage: String,
    pub status: String,
    pub attempts: i32,
    pub last_error: Option<String>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub created_day: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredPreference {
    pub category: String,
    pub quiet: bool,
    pub version: i64,
}

impl AuthTransaction {
    /// Grava a ocorrência do produtor. Falso quando a mesma chave já foi gravada.
    pub async fn inbox_event(
        &mut self,
        tenant: Uuid,
        event_key: &str,
        duty_key: &str,
        kind: &str,
        recipients: i32,
        actor: Option<Uuid>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.inbox_events(tenant_id,event_key,duty_key,kind,recipients,actor_id) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(tenant_id,event_key) DO NOTHING")
            .bind(tenant).bind(event_key).bind(duty_key).bind(kind).bind(recipients).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Cria o item ou, se já há um aberto para a pessoa e o dever, conta a ocorrência.
    pub async fn inbox_raise(
        &mut self,
        tenant: Uuid,
        item: &NewInboxItem<'_>,
    ) -> Result<Raised, AuthStoreError> {
        let (id, inserted): (Uuid, bool) = sqlx::query_as("INSERT INTO canteiro.inbox_items(tenant_id,id,recipient_id,duty_key,category,impact,essential,source_type,source_id,scope_id,required_action,excluded_users,admin_only,due_on,forwarded_by,forward_note) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14::date,$15,$16) ON CONFLICT(tenant_id,recipient_id,duty_key) WHERE status='open' DO UPDATE SET occurrences=CASE WHEN EXCLUDED.forwarded_by IS NULL THEN LEAST(inbox_items.occurrences+1,1000000) ELSE inbox_items.occurrences END,forwarded_by=COALESCE(EXCLUDED.forwarded_by,inbox_items.forwarded_by),forward_note=CASE WHEN EXCLUDED.forwarded_by IS NULL THEN inbox_items.forward_note ELSE EXCLUDED.forward_note END,last_event_at=CASE WHEN EXCLUDED.forwarded_by IS NULL THEN clock_timestamp() ELSE inbox_items.last_event_at END,due_on=EXCLUDED.due_on,version=inbox_items.version+1 RETURNING id,(xmax=0) AS inserted")
            .bind(tenant).bind(Uuid::new_v4()).bind(item.recipient).bind(item.duty_key).bind(item.category)
            .bind(item.impact).bind(item.essential).bind(item.source_type).bind(item.source_id).bind(item.scope_id)
            .bind(item.required_action).bind(item.excluded_users).bind(item.admin_only).bind(item.due_on)
            .bind(item.forwarded_by).bind(item.forward_note)
            .fetch_one(&mut *self.tx).await?;
        Ok(if inserted {
            Raised::Created(id)
        } else {
            Raised::Repeated(id)
        })
    }

    /// Fecha todos os itens abertos de um dever. Devolve os itens fechados.
    pub async fn inbox_settle(
        &mut self,
        tenant: Uuid,
        duty_key: &str,
        reason: &str,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("UPDATE canteiro.inbox_items SET status=CASE WHEN $3='source_resolved' THEN 'resolved' ELSE 'withdrawn' END,closed_reason=$3,closed_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND duty_key=$2 AND status='open' RETURNING id")
            .bind(tenant).bind(duty_key).bind(reason).fetch_all(&mut *self.tx).await?)
    }

    /// Fecha os itens abertos de uma origem.
    pub async fn inbox_settle_source(
        &mut self,
        tenant: Uuid,
        source_type: &str,
        source_id: Uuid,
        reason: &str,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("UPDATE canteiro.inbox_items SET status=CASE WHEN $4='source_resolved' THEN 'resolved' ELSE 'withdrawn' END,closed_reason=$4,closed_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND source_type=$2 AND source_id=$3 AND status='open' RETURNING id")
            .bind(tenant).bind(source_type).bind(source_id).bind(reason).fetch_all(&mut *self.tx).await?)
    }

    /// Fecha um item aberto na versão esperada (retirada por acesso, marcar como lido ou
    /// encaminhar).
    pub async fn inbox_close(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        status: &str,
        reason: &str,
        forwarded_to: Option<Uuid>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.inbox_items SET status=$4,closed_reason=$5,closed_at=clock_timestamp(),forwarded_to=$6,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='open'")
            .bind(tenant).bind(id).bind(version).bind(status).bind(reason).bind(forwarded_to)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn inbox_set_muted(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        muted: bool,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.inbox_items SET muted=$4,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='open'")
            .bind(tenant).bind(id).bind(version).bind(muted)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Itens de uma pessoa, abertos primeiro; fechados mais recentes depois.
    pub async fn inbox_items_for(
        &mut self,
        tenant: Uuid,
        recipient: Uuid,
        closed_limit: i64,
    ) -> Result<Vec<StoredInboxItem>, AuthStoreError> {
        Ok(sqlx::query_as(concat!("(SELECT ", item_columns!(), " FROM canteiro.inbox_items WHERE tenant_id=$1 AND recipient_id=$2 AND status='open' ORDER BY created_at,id LIMIT 500) UNION ALL (SELECT ", item_columns!(), " FROM canteiro.inbox_items WHERE tenant_id=$1 AND recipient_id=$2 AND status<>'open' ORDER BY closed_at DESC,id LIMIT $3)"))
            .bind(tenant)
            .bind(recipient)
            .bind(closed_limit.clamp(0, 100))
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn inbox_item(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredInboxItem>, AuthStoreError> {
        let sql = if lock {
            concat!(
                "SELECT ",
                item_columns!(),
                " FROM canteiro.inbox_items WHERE tenant_id=$1 AND id=$2 FOR UPDATE"
            )
        } else {
            concat!(
                "SELECT ",
                item_columns!(),
                " FROM canteiro.inbox_items WHERE tenant_id=$1 AND id=$2"
            )
        };
        Ok(sqlx::query_as(sql)
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Itens abertos da empresa, para a varredura.
    /// Itens abertos em páginas pela ordem de criação, depois do item `after`.
    pub async fn inbox_open(
        &mut self,
        tenant: Uuid,
        after: Option<(DateTime<Utc>, Uuid)>,
        limit: i64,
    ) -> Result<Vec<StoredInboxItem>, AuthStoreError> {
        let (at, id) = after.unzip();
        Ok(sqlx::query_as(concat!("SELECT ", item_columns!(), " FROM canteiro.inbox_items WHERE tenant_id=$1 AND status='open' AND ($3::timestamptz IS NULL OR (created_at,id) > ($3,$4)) ORDER BY created_at,id LIMIT $2"))
            .bind(tenant)
            .bind(limit.clamp(1, 5_000))
            .bind(at)
            .bind(id)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Comunicações dos itens, mais recentes primeiro.
    pub async fn inbox_deliveries(
        &mut self,
        tenant: Uuid,
        items: &[Uuid],
    ) -> Result<Vec<StoredDelivery>, AuthStoreError> {
        let ids: Vec<String> = items.iter().map(Uuid::to_string).collect();
        Ok(sqlx::query_as("SELECT payload->>'item_id' AS item_id,payload->>'stage' AS stage,status,attempts,last_error,delivered_at,created_at,to_char((created_at AT TIME ZONE 'America/Sao_Paulo')::date,'YYYY-MM-DD') AS created_day FROM canteiro.outbox WHERE tenant_id=$1 AND kind='inbox_notice' AND payload->>'item_id' = ANY($2::text[]) ORDER BY created_at DESC,id")
            .bind(tenant).bind(&ids).fetch_all(&mut *self.tx).await?)
    }

    pub async fn inbox_preferences(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Vec<StoredPreference>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT category,quiet,version FROM canteiro.notification_preferences WHERE tenant_id=$1 AND user_id=$2 ORDER BY category")
            .bind(tenant).bind(user).fetch_all(&mut *self.tx).await?)
    }

    /// Grava a preferência da própria pessoa na versão esperada (zero: ainda não existe).
    pub async fn inbox_put_preference(
        &mut self,
        tenant: Uuid,
        user: Uuid,
        category: &str,
        quiet: bool,
        expected: i64,
    ) -> Result<bool, AuthStoreError> {
        let done = if expected == 0 {
            sqlx::query("INSERT INTO canteiro.notification_preferences(tenant_id,user_id,category,quiet) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(tenant).bind(user).bind(category).bind(quiet)
                .execute(&mut *self.tx).await?
        } else {
            sqlx::query("UPDATE canteiro.notification_preferences SET quiet=$4,version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND user_id=$2 AND category=$3 AND version=$5 AND version<9223372036854775807")
                .bind(tenant).bind(user).bind(category).bind(quiet).bind(expected)
                .execute(&mut *self.tx).await?
        };
        Ok(done.rows_affected() == 1)
    }

    /// Convites com item aberto que deixaram de estar pendentes (aceitos, revogados ou
    /// vencidos).
    pub async fn inbox_finished_invitations(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, bool)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT DISTINCT v.id,(v.accepted_at IS NOT NULL) AS accepted FROM canteiro.inbox_items i JOIN canteiro.organization_invites v ON v.tenant_id=i.tenant_id AND v.id=i.source_id WHERE i.tenant_id=$1 AND i.source_type='invitation' AND i.category<>'notice' AND i.status='open' AND (v.revoked_at IS NOT NULL OR v.accepted_at IS NOT NULL OR v.expires_at<=clock_timestamp())")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Pedidos de exceção técnica ainda decidíveis (pedido aberto, exigência ativa na
    /// mesma versão).
    pub async fn inbox_open_exception_requests(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT e.id FROM canteiro.technical_exceptions e JOIN canteiro.technical_obligations o ON o.tenant_id=e.tenant_id AND o.id=e.obligation_id WHERE e.tenant_id=$1 AND e.status='requested' AND o.active AND o.version=e.obligation_version")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Registros técnicos que ainda pedem renovação: ativos, com fim de vigência e sem
    /// substituto.
    pub async fn inbox_open_records(&mut self, tenant: Uuid) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT r.id FROM canteiro.technical_records r WHERE r.tenant_id=$1 AND r.status='active' AND r.valid_until IS NOT NULL AND NOT EXISTS(SELECT 1 FROM canteiro.technical_record_relations x WHERE x.tenant_id=r.tenant_id AND x.to_record=r.id AND x.relation='substitutes')")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Data de vencimento de um convite no fuso de Brasília.
    pub async fn inbox_invitation_due(
        &mut self,
        tenant: Uuid,
        invitation: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT to_char((expires_at AT TIME ZONE 'America/Sao_Paulo')::date,'YYYY-MM-DD') FROM canteiro.organization_invites WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(invitation).fetch_optional(&mut *self.tx).await?)
    }

    /// E-mail convidado e autor de um convite.
    pub async fn inbox_invitation(
        &mut self,
        tenant: Uuid,
        invitation: Uuid,
    ) -> Result<Option<(String, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT email,created_by FROM canteiro.organization_invites WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(invitation).fetch_optional(&mut *self.tx).await?)
    }

    /// Tipo e número de um registro técnico, para o título do item.
    pub async fn inbox_record_label(
        &mut self,
        tenant: Uuid,
        record: Uuid,
    ) -> Result<Option<(String, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT kind,number FROM canteiro.technical_records WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant)
        .bind(record)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Membros da empresa com situação efetiva e papel, sem limite de página.
    pub async fn inbox_members(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<crate::organizations::StoredMember>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT m.user_id,u.email,m.role,m.active,m.valid_until,m.version,(m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())) AS effective FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 ORDER BY lower(u.email),m.user_id LIMIT 20000")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }
}
