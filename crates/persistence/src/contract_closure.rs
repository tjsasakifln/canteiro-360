//! Atos de encerramento e de restabelecimento do contrato.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(Clone, sqlx::FromRow)]
pub struct StoredClosure {
    pub version: i64,
    pub id: Uuid,
    pub kind: String,
    pub effective_on: Date,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

pub struct ClosureWrite<'a> {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub version: i64,
    pub id: Uuid,
    pub kind: &'a str,
    pub form: Option<&'a str>,
    pub effective_on: Date,
    pub document: Option<(Uuid, i64, &'a str)>,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub payload: &'a str,
}

impl AuthTransaction {
    /// Contratos da empresa entre os escopos já autorizados, inclusive rascunhos.
    pub async fn contract_choices(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.id,'CT-'||lpad(r.contract_sequence::TEXT,5,'0')||'/'||lpad(r.contract_year::TEXT,4,'0')
                    ||' · '||(v.payload#>>'{contract,draft,object}')
             FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
               ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=(r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
             WHERE r.tenant_id=$1 AND r.kind='contract' AND r.id=ANY($2)
             ORDER BY r.contract_year DESC,r.contract_sequence DESC",
        )
        .bind(tenant)
        .bind(scopes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn contract_closure_lock(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT canteiro.contract_closure_lock($1,$2,true)")
            .bind(tenant)
            .bind(contract)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn contract_closed_on(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_closed_on($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Fim da vigência, já com os aditivos.
    pub async fn contract_valid_until(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        version: i64,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_valid_until($1,$2,$3)")
                .bind(tenant)
                .bind(contract)
                .bind(version)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn contract_closures(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredClosure>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,id,kind,effective_on,actor_id,operation_key,fingerprint,reason,
                    payload::TEXT AS payload,recorded_at
             FROM canteiro.contract_closures WHERE (tenant_id,contract_id)=($1,$2) ORDER BY version",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Pedidos que perderam a base com o encerramento e precisam ser recusados.
    pub async fn contract_pending_commitments(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM canteiro.authorized_requests r WHERE (r.tenant_id,r.contract_id)=($1,$2)
               AND r.kind IN ('commitment','advance') AND canteiro.request_outcome(r.tenant_id,r.id)='pending'
               AND NOT EXISTS (SELECT 1 FROM canteiro.maintenance_measurements m WHERE (m.tenant_id,m.billing_id)=(r.tenant_id,r.id))",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Último dia de medição vigente, de diário ou de manutenção executada.
    pub async fn contract_last_activity(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<Date>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT GREATEST(
               (SELECT max(v.ends_on) FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
                  ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
                     (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
                WHERE (r.tenant_id,r.contract_id)=($1,$2) AND v.state<>'superseded'),
               (SELECT max(d.record_day) FROM canteiro.work_diaries d WHERE (d.tenant_id,d.contract_id)=($1,$2)),
               (SELECT max(m.performed_on) FROM canteiro.maintenance_reports m WHERE (m.tenant_id,m.contract_id)=($1,$2)
                  AND canteiro.maintenance_report_outcome(m.tenant_id,m.id)<>'refused'))",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn contract_closure_insert(
        &mut self,
        w: &ClosureWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.contract_closures
               (tenant_id,contract_id,version,id,kind,form,effective_on,document_id,document_version,document_sha256,
                actor_id,operation_key,fingerprint,reason,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15::JSONB)",
        )
        .bind(w.tenant)
        .bind(w.contract)
        .bind(w.version)
        .bind(w.id)
        .bind(w.kind)
        .bind(w.form)
        .bind(w.effective_on)
        .bind(w.document.map(|d| d.0))
        .bind(w.document.map(|d| d.1))
        .bind(w.document.map(|d| d.2))
        .bind(w.actor)
        .bind(w.operation)
        .bind(w.fingerprint)
        .bind(w.reason)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
