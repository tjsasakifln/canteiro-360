//! #60. Lotes de implantação: arquivo, linhas, conferência, aprovações e eventos.
//! Tudo é acrescentado; a situação do lote é o último evento.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(Clone, sqlx::FromRow)]
pub struct StoredBatch {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub format: String,
    pub sha256: String,
    pub source_system: Option<String>,
    pub responsible: Option<String>,
    pub cutoff: Option<Date>,
    pub contract_version: i64,
    pub global_plan_version: Option<i64>,
    pub mapping: String,
    pub actor_id: Uuid,
    pub author: String,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub recorded_at: OffsetDateTime,
    pub state: String,
    pub version: i32,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredLine {
    pub line_no: i32,
    pub kind: Option<String>,
    pub reference: String,
    pub data: Option<String>,
    pub error_field: Option<String>,
    pub error: Option<String>,
    pub calculated: Option<String>,
    pub difference: Option<String>,
    pub result_field: Option<String>,
    pub result_error: Option<String>,
    pub note: Option<String>,
    pub approved_by: Option<String>,
    pub approval_reason: Option<String>,
    pub approved_at: Option<OffsetDateTime>,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredEvent {
    pub version: i32,
    pub state: String,
    pub action: String,
    pub actor_id: Uuid,
    pub author: String,
    pub reason: String,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredApprovalKey {
    pub batch_id: Uuid,
    pub line_no: i32,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredImplantationWork {
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub label: String,
    pub starts_on: Date,
}

pub struct BatchWrite<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub contract: Uuid,
    pub work: Uuid,
    pub format: &'a str,
    pub sha256: &'a str,
    pub origin: Option<(&'a str, &'a str, Date)>,
    pub contract_version: i64,
    pub global_plan_version: Option<i64>,
    pub mapping: &'a str,
    pub content: &'a str,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
}

pub struct LineWrite<'a> {
    pub line_no: i32,
    pub kind: Option<&'a str>,
    pub reference: &'a str,
    pub data: Option<String>,
    pub error: Option<(&'a str, &'a str)>,
}

pub struct ResultWrite<'a> {
    pub line_no: i32,
    pub calculated: Option<String>,
    pub difference: Option<String>,
    pub error: Option<(&'a str, &'a str)>,
    pub note: Option<&'a str>,
}

pub struct EventWrite<'a> {
    pub tenant: Uuid,
    pub batch: Uuid,
    pub version: i32,
    pub state: &'a str,
    pub action: &'a str,
    pub actor: Uuid,
    pub reason: &'a str,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub payload: &'a str,
}

const BATCH: &str = "SELECT b.id,b.contract_id,b.work_id,b.format,b.sha256,b.source_system,b.responsible,b.cutoff,
        b.contract_version,b.global_plan_version,b.mapping::TEXT AS mapping,b.actor_id,u.email AS author,
        b.operation_key,b.fingerprint,b.recorded_at,e.state,e.version
    FROM canteiro.implantation_batches b
    JOIN canteiro_auth.users u ON u.id=b.actor_id
    CROSS JOIN LATERAL (SELECT x.state,x.version FROM canteiro.implantation_events x
        WHERE (x.tenant_id,x.batch_id)=(b.tenant_id,b.id) ORDER BY x.version DESC LIMIT 1) e";

impl AuthTransaction {
    /// Obras com ordem de início nos contratos autorizados, com a data de início.
    pub async fn implantation_works(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<StoredImplantationWork>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT w.contract_id,w.work_id,
                    'CT-'||lpad(r.contract_sequence::TEXT,5,'0')||'/'||lpad(r.contract_year::TEXT,4,'0')||' · '||COALESCE(p.title,'Obra') AS label,
                    o.starts_on
             FROM canteiro.contract_start_order_works w
             JOIN canteiro.contract_start_orders o ON (o.tenant_id,o.contract_id)=(w.tenant_id,w.contract_id)
             JOIN canteiro.commercial_records r ON (r.tenant_id,r.kind,r.id)=(w.tenant_id,'contract',w.contract_id)
             LEFT JOIN canteiro.portfolio_works p ON (p.tenant_id,p.id)=(w.tenant_id,w.work_id)
             WHERE w.tenant_id=$1 AND w.contract_id=ANY($2)
             ORDER BY r.contract_year DESC,r.contract_sequence DESC,p.title",
        )
        .bind(tenant)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Lotes mais recentes da obra. Traz um além do limite da tela (50) para
    /// avisar que há lotes mais antigos.
    pub async fn implantation_batches(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Vec<StoredBatch>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{BATCH} WHERE (b.tenant_id,b.contract_id,b.work_id)=($1,$2,$3) ORDER BY b.recorded_at DESC LIMIT 51"
        )))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn implantation_batch(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
    ) -> Result<Option<StoredBatch>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{BATCH} WHERE (b.tenant_id,b.id)=($1,$2)"
        )))
        .bind(tenant)
        .bind(batch)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Lote vivo (em conferência ou aceito) com o mesmo conteúdo. Lote
    /// descartado ou revertido não impede carregar o mesmo arquivo de novo.
    pub async fn implantation_batch_by_hash(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        sha256: &str,
    ) -> Result<Option<StoredBatch>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{BATCH} WHERE (b.tenant_id,b.contract_id,b.work_id,b.sha256)=($1,$2,$3,$4)
               AND e.state IN ('loaded','simulated','accepted') ORDER BY b.recorded_at DESC LIMIT 1"
        )))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .bind(sha256)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn implantation_batch_by_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredBatch>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{BATCH} WHERE (b.tenant_id,b.operation_key)=($1,$2)"
        )))
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// Lote aceito e não revertido, que fornece os saldos de abertura.
    pub async fn implantation_accepted(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Option<StoredBatch>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{BATCH} WHERE (b.tenant_id,b.contract_id,b.work_id)=($1,$2,$3) AND e.state='accepted'
             ORDER BY b.recorded_at DESC LIMIT 1"
        )))
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn implantation_content(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT content FROM canteiro.implantation_batches WHERE (tenant_id,id)=($1,$2)",
        )
        .bind(tenant)
        .bind(batch)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn implantation_lines(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
    ) -> Result<Vec<StoredLine>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT l.line_no,l.kind,l.reference,l.data::TEXT AS data,l.error_field,l.error,
                    r.calculated::TEXT AS calculated,r.difference::TEXT AS difference,
                    r.error_field AS result_field,r.error AS result_error,r.note,
                    u.email AS approved_by,a.reason AS approval_reason,a.recorded_at AS approved_at
             FROM canteiro.implantation_lines l
             LEFT JOIN canteiro.implantation_results r ON (r.tenant_id,r.batch_id,r.line_no)=(l.tenant_id,l.batch_id,l.line_no)
             LEFT JOIN canteiro.implantation_approvals a ON (a.tenant_id,a.batch_id,a.line_no)=(l.tenant_id,l.batch_id,l.line_no)
             LEFT JOIN canteiro_auth.users u ON u.id=a.actor_id
             WHERE (l.tenant_id,l.batch_id)=($1,$2) ORDER BY l.line_no",
        )
        .bind(tenant)
        .bind(batch)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn implantation_events(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
    ) -> Result<Vec<StoredEvent>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT e.version,e.state,e.action,e.actor_id,u.email AS author,e.reason,e.operation_key,
                    e.fingerprint,e.payload::TEXT AS payload,e.recorded_at
             FROM canteiro.implantation_events e JOIN canteiro_auth.users u ON u.id=e.actor_id
             WHERE (e.tenant_id,e.batch_id)=($1,$2) ORDER BY e.version",
        )
        .bind(tenant)
        .bind(batch)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Ato já registrado com esta chave, em qualquer lote da empresa.
    pub async fn implantation_event_by_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, StoredEvent)>, AuthStoreError> {
        let row: Option<(Uuid, i32)> = sqlx::query_as(
            "SELECT batch_id,version FROM canteiro.implantation_events WHERE (tenant_id,operation_key)=($1,$2)",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some((batch, version)) = row else {
            return Ok(None);
        };
        Ok(self
            .implantation_events(tenant, batch)
            .await?
            .into_iter()
            .find(|e| e.version == version)
            .map(|e| (batch, e)))
    }

    pub async fn implantation_approval_by_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredApprovalKey>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT batch_id,line_no,actor_id,fingerprint FROM canteiro.implantation_approvals
             WHERE (tenant_id,operation_key)=($1,$2)",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// SHA-256 dos arquivos guardados nos documentos da obra e do contrato.
    pub async fn implantation_stored_documents(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT v.sha256 FROM canteiro.document_versions v
             JOIN canteiro.documents d ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
             WHERE d.tenant_id=$1 AND d.scope_id IN ($2,$3)",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Obra (ou qualquer obra do contrato, sem obra) com lote em conferência.
    pub async fn implantation_open(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Option<Uuid>,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.implantation_open($1,$2,$3)")
                .bind(tenant)
                .bind(contract)
                .bind(work)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn implantation_cutoff(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.implantation_cutoff($1,$2,$3)")
                .bind(tenant)
                .bind(contract)
                .bind(work)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn implantation_has_measurements(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM canteiro.measurement_records
             WHERE (tenant_id,contract_id,work_id)=($1,$2,$3))",
        )
        .bind(tenant)
        .bind(contract)
        .bind(work)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Decomposição presa por lote em conferência ou aceito no contrato.
    pub async fn implantation_plan_versions(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<Option<i64>>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT plan FROM canteiro.implantation_plan_versions($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_all(&mut *self.tx)
                .await?,
        )
    }

    /// Lotes vivos do contrato que prendem a decomposição: versão da
    /// decomposição usada na carga, situação e se o lote aceito ainda pode ser
    /// revertido.
    pub async fn implantation_plan_bindings(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Option<i64>, String, bool)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT x.global_plan_version,x.state,
                    x.state='accepted' AND canteiro.implantation_revertible(x.tenant_id,x.id)
               FROM (SELECT b.tenant_id,b.id,b.global_plan_version,canteiro.implantation_state(b.tenant_id,b.id) AS state
                       FROM canteiro.implantation_batches b WHERE (b.tenant_id,b.contract_id)=($1,$2)) x
              WHERE x.state IN ('loaded','simulated','accepted')",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Primeira vigência futura de cronograma aprovado com outra decomposição.
    pub async fn implantation_upcoming_plan_change(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        plan: Option<i64>,
        today: time::Date,
    ) -> Result<Option<time::Date>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT min(s.effective_on) FROM canteiro.contract_execution_schedules s
               JOIN canteiro.contract_execution_schedule_approvals ap
                 ON (ap.tenant_id,ap.contract_id,ap.version)=(s.tenant_id,s.contract_id,s.version)
              WHERE (s.tenant_id,s.contract_id)=($1,$2) AND s.effective_on>$4
                AND s.global_plan_version IS DISTINCT FROM $3",
        )
        .bind(tenant)
        .bind(contract)
        .bind(plan)
        .bind(today)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Atos do contrato depois do aceite do lote: títulos, pedidos e aditivos.
    pub async fn implantation_posterior_acts(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
    ) -> Result<(bool, bool, bool), AuthStoreError> {
        Ok(sqlx::query_as(
            "WITH a AS (SELECT b.contract_id,e.recorded_at FROM canteiro.implantation_batches b
                 JOIN canteiro.implantation_events e ON (e.tenant_id,e.batch_id,e.state)=(b.tenant_id,b.id,'accepted')
                 WHERE (b.tenant_id,b.id)=($1,$2))
             SELECT EXISTS (SELECT 1 FROM canteiro.financial_titles t, a WHERE (t.tenant_id,t.contract_id)=($1,a.contract_id) AND t.recorded_at>a.recorded_at),
                    EXISTS (SELECT 1 FROM canteiro.authorized_requests q, a WHERE (q.tenant_id,q.contract_id)=($1,a.contract_id) AND q.recorded_at>a.recorded_at),
                    EXISTS (SELECT 1 FROM canteiro.contract_amendments m, a WHERE (m.tenant_id,m.contract_id)=($1,a.contract_id) AND m.recorded_at>a.recorded_at)",
        )
        .bind(tenant)
        .bind(batch)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn implantation_insert(
        &mut self,
        w: &BatchWrite<'_>,
        lines: &[LineWrite<'_>],
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.implantation_batches(tenant_id,id,contract_id,work_id,format,sha256,
                source_system,responsible,cutoff,contract_version,global_plan_version,mapping,content,
                actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::JSONB,$13,$14,$15,$16)",
        )
        .bind(w.tenant)
        .bind(w.id)
        .bind(w.contract)
        .bind(w.work)
        .bind(w.format)
        .bind(w.sha256)
        .bind(w.origin.map(|o| o.0))
        .bind(w.origin.map(|o| o.1))
        .bind(w.origin.map(|o| o.2))
        .bind(w.contract_version)
        .bind(w.global_plan_version)
        .bind(w.mapping)
        .bind(w.content)
        .bind(w.actor)
        .bind(w.operation)
        .bind(w.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        for chunk in lines.chunks(500) {
            let mut query = sqlx::QueryBuilder::new(
                "INSERT INTO canteiro.implantation_lines(tenant_id,batch_id,line_no,kind,reference,data,error_field,error,actor_id) ",
            );
            query.push_values(chunk, |mut row, line| {
                row.push_bind(w.tenant)
                    .push_bind(w.id)
                    .push_bind(line.line_no)
                    .push_bind(line.kind)
                    .push_bind(line.reference)
                    .push_bind(line.data.as_deref())
                    .push_unseparated("::JSONB")
                    .push_bind(line.error.map(|e| e.0))
                    .push_bind(line.error.map(|e| e.1))
                    .push_bind(w.actor);
            });
            query.build().execute(&mut *self.tx).await?;
        }
        Ok(())
    }

    pub async fn implantation_results_insert(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
        actor: Uuid,
        results: &[ResultWrite<'_>],
    ) -> Result<(), AuthStoreError> {
        for chunk in results.chunks(500) {
            let mut query = sqlx::QueryBuilder::new(
                "INSERT INTO canteiro.implantation_results(tenant_id,batch_id,line_no,calculated,difference,error_field,error,note,actor_id) ",
            );
            query.push_values(chunk, |mut row, r| {
                row.push_bind(tenant)
                    .push_bind(batch)
                    .push_bind(r.line_no)
                    .push_bind(r.calculated.as_deref())
                    .push_unseparated("::NUMERIC")
                    .push_bind(r.difference.as_deref())
                    .push_unseparated("::NUMERIC")
                    .push_bind(r.error.map(|e| e.0))
                    .push_bind(r.error.map(|e| e.1))
                    .push_bind(r.note)
                    .push_bind(actor);
            });
            query.build().execute(&mut *self.tx).await?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn implantation_approval_insert(
        &mut self,
        tenant: Uuid,
        batch: Uuid,
        line_no: i32,
        difference: &str,
        actor: Uuid,
        reason: &str,
        operation: Uuid,
        fingerprint: &[u8],
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.implantation_approvals(tenant_id,batch_id,line_no,difference,actor_id,reason,operation_key,fingerprint)
             VALUES($1,$2,$3,$4::NUMERIC,$5,$6,$7,$8)",
        )
        .bind(tenant)
        .bind(batch)
        .bind(line_no)
        .bind(difference)
        .bind(actor)
        .bind(reason)
        .bind(operation)
        .bind(fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn implantation_event_insert(
        &mut self,
        w: &EventWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.implantation_events(tenant_id,batch_id,version,state,action,actor_id,reason,operation_key,fingerprint,payload)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10::JSONB)",
        )
        .bind(w.tenant)
        .bind(w.batch)
        .bind(w.version)
        .bind(w.state)
        .bind(w.action)
        .bind(w.actor)
        .bind(w.reason)
        .bind(w.operation)
        .bind(w.fingerprint)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
