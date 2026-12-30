use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredExecutionPause {
    pub pause_id: Uuid,
    pub work_id: Option<Uuid>,
    pub version: i64,
    pub action: String,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredPauseFact {
    pub pause_id: Uuid,
    pub work_id: Uuid,
    pub pause_version: i64,
    pub happened_on: Date,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
    pub description: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredPauseWindow {
    pub starts_on: Date,
    pub ends_on: Date,
    pub contract_version: i64,
    pub schedule_version: i64,
    pub instrument: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredPauseDoc {
    pub id: Uuid,
    pub version: i64,
    pub scope: Uuid,
    pub label: String,
    pub sha256: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredPausePhoto {
    pub id: Uuid,
    pub version: i64,
    pub scope: Uuid,
    pub label: String,
    pub sha256: String,
    pub captured_on: Date,
    pub diary: Uuid,
    pub diary_version: i64,
}

pub struct PauseEventWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub pause: Uuid,
    pub work: Option<Uuid>,
    pub version: i64,
    pub action: &'a str,
    pub starts_on: Date,
    pub restarts_on: Option<Date>,
    pub actor: Uuid,
    pub key: Uuid,
    pub fingerprint: &'a [u8],
    pub payload: &'a str,
}

pub struct PauseFactWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub pause: Uuid,
    pub work: Uuid,
    pub pause_version: i64,
    pub happened_on: Date,
    pub actor: Uuid,
    pub key: Uuid,
    pub fingerprint: &'a [u8],
    pub description: &'a str,
}

impl AuthTransaction {
    /// A janela de consulta é inclusiva. O dia de reinício não pertence à pausa.
    pub async fn execution_period_blocked(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        starts: Date,
        ends: Date,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.execution_period_blocked($1,$2,$3,$4,$5)")
                .bind(tenant)
                .bind(contract)
                .bind(work)
                .bind(starts)
                .bind(ends)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Somente a ordem de alcance integral altera a situação do contrato inteiro.
    pub async fn execution_contract_paused_on(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        on: Date,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.execution_period_blocked($1,$2,NULL::UUID,$3,$3)")
                .bind(tenant)
                .bind(contract)
                .bind(on)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Retorna apenas o prazo formal da frente. Uma projeção não autoriza executar ou medir.
    pub async fn execution_window_end(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.execution_window_end($1,$2,$3)")
                .bind(tenant)
                .bind(contract)
                .bind(work)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn execution_pause_window(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<StoredPauseWindow>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT o.starts_on,o.ends_on,o.contract_version,o.schedule_version,v.payload::TEXT AS instrument
             FROM canteiro.contract_start_orders o
             JOIN canteiro.commercial_versions v ON
                (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                (o.tenant_id,'contract',o.contract_id,o.contract_id,o.contract_version)
             WHERE o.tenant_id=$1 AND o.contract_id=$2"
        ).bind(tenant).bind(contract).fetch_optional(&mut *self.tx).await?)
    }

    /// Ajustes de prazo aplicados, com a frente ou `Contrato inteiro`.
    pub async fn execution_pauses_applied(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Uuid, String, i64)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT p.pause_id,'Paralisação de '||to_char(p.starts_on,'DD/MM/YYYY')||' a '
                    ||to_char(p.restarts_on,'DD/MM/YYYY')||' · '||COALESCE(s.name,'contrato inteiro'),
                    (p.restarts_on-p.starts_on)::BIGINT
             FROM canteiro.execution_pause_events p
             LEFT JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(p.tenant_id,p.work_id)
             WHERE p.tenant_id=$1 AND p.contract_id=$2 AND p.action='apply' ORDER BY p.starts_on,p.pause_id",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_pause_works(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT work_id FROM canteiro.contract_start_order_works
             WHERE tenant_id=$1 AND contract_id=$2 ORDER BY work_id",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_pause_latest(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredExecutionPause>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT DISTINCT ON (pause_id) pause_id,work_id,version,action,actor_id,fingerprint,
                payload::TEXT,recorded_at FROM canteiro.execution_pause_events
             WHERE tenant_id=$1 AND contract_id=$2 ORDER BY pause_id,version DESC",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_pause_history(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        pause: Uuid,
    ) -> Result<Vec<StoredExecutionPause>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT pause_id,work_id,version,action,actor_id,fingerprint,payload::TEXT,recorded_at
             FROM canteiro.execution_pause_events WHERE tenant_id=$1 AND contract_id=$2 AND pause_id=$3
             ORDER BY version DESC LIMIT 200"
        ).bind(tenant).bind(contract).bind(pause).fetch_all(&mut *self.tx).await?)
    }

    pub async fn execution_pause_replay(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        key: Uuid,
    ) -> Result<Option<StoredExecutionPause>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT pause_id,work_id,version,action,actor_id,fingerprint,payload::TEXT,recorded_at
             FROM canteiro.execution_pause_events WHERE tenant_id=$1 AND contract_id=$2 AND operation_key=$3"
        ).bind(tenant).bind(contract).bind(key).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn execution_pause_fact_replay(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        key: Uuid,
    ) -> Result<Option<StoredPauseFact>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT pause_id,work_id,pause_version,happened_on,actor_id,fingerprint,description
             FROM canteiro.execution_pause_facts WHERE tenant_id=$1 AND contract_id=$2 AND operation_key=$3"
        ).bind(tenant).bind(contract).bind(key).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn execution_pause_facts(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        works: &[Uuid],
    ) -> Result<Vec<StoredPauseFact>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT pause_id,work_id,pause_version,happened_on,actor_id,fingerprint,description
             FROM canteiro.execution_pause_facts
             WHERE tenant_id=$1 AND contract_id=$2 AND work_id=ANY($3)
             ORDER BY happened_on DESC,recorded_at DESC LIMIT 300",
        )
        .bind(tenant)
        .bind(contract)
        .bind(works)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_pause_docs(
        &mut self,
        tenant: Uuid,
        permitted_scopes: &[Uuid],
        exact: Option<(Uuid, i64)>,
    ) -> Result<Vec<StoredPauseDoc>, AuthStoreError> {
        let (id, version) = match exact {
            Some((id, v)) => (Some(id), Some(v)),
            None => (None, None),
        };
        Ok(sqlx::query_as(
            "SELECT d.id,v.version,d.scope_id AS scope,(v.description || ' · ' || v.file_name) AS label,v.sha256
             FROM canteiro.documents d JOIN canteiro.document_versions v ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
             WHERE d.tenant_id=$1 AND d.scope_id=ANY($2) AND v.category IN ('contractual','evidence','technical')
               AND v.content_type='application/pdf' AND v.scanner='clamav-instream'
               AND ($3::UUID IS NULL OR (d.id=$3 AND v.version=$4))
             ORDER BY v.created_at DESC,d.id,v.version DESC LIMIT 240"
        ).bind(tenant).bind(permitted_scopes).bind(id).bind(version).fetch_all(&mut *self.tx).await?)
    }

    pub async fn execution_pause_photos(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        works: &[Uuid],
        exact: Option<(Uuid, i64)>,
    ) -> Result<Vec<StoredPausePhoto>, AuthStoreError> {
        let (id, version) = match exact {
            Some((id, v)) => (Some(id), Some(v)),
            None => (None, None),
        };
        Ok(sqlx::query_as(
            "SELECT q.* FROM (
                SELECT DISTINCT ON (p.document_id,p.document_version)
                    p.document_id AS id,p.document_version AS version,p.work_id AS scope,
                    j.value#>>'{details,caption}' AS label,p.original_sha256 AS sha256,
                    (j.value#>>'{details,captured_on}')::DATE AS captured_on,
                    p.diary_id AS diary,p.version AS diary_version
                FROM canteiro.work_diary_photo_links p
                JOIN canteiro.work_diary_versions v ON (p.tenant_id,p.diary_id,p.version)=(v.tenant_id,v.diary_id,v.version)
                CROSS JOIN LATERAL jsonb_array_elements(v.payload->'photos') j(value)
                WHERE p.tenant_id=$1 AND p.contract_id=$2 AND p.work_id=ANY($3) AND v.state='confirmed'
                  AND j.value->>'document_id'=p.document_id::TEXT
                  AND ($4::UUID IS NULL OR (p.document_id=$4 AND p.document_version=$5))
                ORDER BY p.document_id,p.document_version,p.version DESC
             ) q ORDER BY q.captured_on DESC,q.id,q.version LIMIT 240"
        ).bind(tenant).bind(contract).bind(works).bind(id).bind(version).fetch_all(&mut *self.tx).await?)
    }

    pub async fn execution_pause_started_contracts(
        &mut self,
        tenant: Uuid,
        allowed: &[Uuid],
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT contract_id FROM canteiro.contract_start_orders
             WHERE tenant_id=$1 AND contract_id=ANY($2) ORDER BY contract_id LIMIT 200",
        )
        .bind(tenant)
        .bind(allowed)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn execution_pause_write(
        &mut self,
        w: PauseEventWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.execution_pause_events(tenant_id,contract_id,pause_id,work_id,version,
                action,starts_on,restarts_on,actor_id,operation_key,fingerprint,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::JSONB)"
        ).bind(w.tenant).bind(w.contract).bind(w.pause).bind(w.work).bind(w.version)
        .bind(w.action).bind(w.starts_on).bind(w.restarts_on).bind(w.actor).bind(w.key)
        .bind(w.fingerprint).bind(w.payload).execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn execution_pause_write_fact(
        &mut self,
        w: PauseFactWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.execution_pause_facts(tenant_id,contract_id,pause_id,work_id,pause_version,
                happened_on,actor_id,operation_key,fingerprint,description)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"
        ).bind(w.tenant).bind(w.contract).bind(w.pause).bind(w.work).bind(w.pause_version)
        .bind(w.happened_on).bind(w.actor).bind(w.key).bind(w.fingerprint).bind(w.description)
        .execute(&mut *self.tx).await?;
        Ok(())
    }
}
