//! Encerramento técnico, termos de recebimento e eventos depois da entrega.
use crate::{
    auth::{AuthStoreError, AuthTransaction},
    measurement_review::ReviewScope,
};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(Clone, sqlx::FromRow)]
pub struct StoredTechnicalClosure {
    pub id: Uuid,
    pub completed_on: Date,
    pub scope_balance: String,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredReception {
    pub version: i64,
    pub id: Uuid,
    pub kind: String,
    pub received_on: Date,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredDeliveryEvent {
    pub id: Uuid,
    pub kind: String,
    pub subject_id: Uuid,
    pub happened_on: Date,
    pub due_on: Option<Date>,
    pub responsible: Option<String>,
    pub description: String,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
}

pub struct ReceptionOperation<'a> {
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
}

pub struct ClosureWrite<'a> {
    pub id: Uuid,
    pub completed_on: Date,
    pub measurement: (Uuid, i64),
    pub scope_balance: &'a str,
    pub commission: i64,
}

pub struct ReceptionWrite<'a> {
    pub version: i64,
    pub id: Uuid,
    pub kind: &'a str,
    pub on: Date,
    pub finalization: Option<Uuid>,
    pub closure: Option<Uuid>,
    pub commission: Option<i64>,
    pub document: Option<(Uuid, i64, &'a str)>,
    pub payload: &'a str,
}

pub struct DeliveryEventWrite<'a> {
    pub id: Uuid,
    pub kind: &'a str,
    pub subject: Uuid,
    pub on: Date,
    pub due_on: Option<Date>,
    pub responsible: Option<&'a str>,
}

impl AuthTransaction {
    pub async fn technical_closure(
        &mut self,
        s: ReviewScope,
    ) -> Result<Option<StoredTechnicalClosure>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,completed_on,scope_balance::TEXT AS scope_balance,actor_id,operation_key,fingerprint,reason,recorded_at
             FROM canteiro.work_technical_closures WHERE (tenant_id,contract_id,work_id)=($1,$2,$3)",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn technical_closure_insert(
        &mut self,
        s: ReviewScope,
        w: &ClosureWrite<'_>,
        o: &ReceptionOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.work_technical_closures
               (tenant_id,contract_id,work_id,id,completed_on,measurement_id,measurement_version,scope_balance,
                commission_version,actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8::NUMERIC,$9,$10,$11,$12,$13)",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .bind(w.id)
        .bind(w.completed_on)
        .bind(w.measurement.0)
        .bind(w.measurement.1)
        .bind(w.scope_balance)
        .bind(w.commission)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn work_receptions(
        &mut self,
        s: ReviewScope,
    ) -> Result<Vec<StoredReception>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,id,kind,received_on,actor_id,operation_key,fingerprint,reason,payload::TEXT AS payload,recorded_at
             FROM canteiro.work_receptions WHERE (tenant_id,contract_id,work_id)=($1,$2,$3) ORDER BY version",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_reception_insert(
        &mut self,
        s: ReviewScope,
        w: &ReceptionWrite<'_>,
        o: &ReceptionOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.work_receptions
               (tenant_id,contract_id,work_id,version,id,kind,received_on,finalization_id,closure_id,
                commission_version,document_id,document_version,document_sha256,actor_id,operation_key,fingerprint,
                reason,payload)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18::JSONB)",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .bind(w.version)
        .bind(w.id)
        .bind(w.kind)
        .bind(w.on)
        .bind(w.finalization)
        .bind(w.closure)
        .bind(w.commission)
        .bind(w.document.map(|d| d.0))
        .bind(w.document.map(|d| d.1))
        .bind(w.document.map(|d| d.2))
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn delivery_events(
        &mut self,
        s: ReviewScope,
    ) -> Result<Vec<StoredDeliveryEvent>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,kind,subject_id,happened_on,due_on,responsible,description,actor_id,operation_key,fingerprint
             FROM canteiro.work_delivery_events WHERE (tenant_id,contract_id,work_id)=($1,$2,$3)
             ORDER BY happened_on,recorded_at,id",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Falso quando o chamado ou a pendência já foi concluído.
    pub async fn delivery_event_insert(
        &mut self,
        s: ReviewScope,
        w: &DeliveryEventWrite<'_>,
        o: &ReceptionOperation<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.work_delivery_events
               (tenant_id,contract_id,work_id,id,kind,subject_id,happened_on,due_on,responsible,description,
                actor_id,operation_key,fingerprint)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) ON CONFLICT DO NOTHING",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .bind(w.id)
        .bind(w.kind)
        .bind(w.subject)
        .bind(w.on)
        .bind(w.due_on)
        .bind(w.responsible)
        .bind(o.reason)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    /// Libera a medição final aprovada. O banco confere o termo vigente.
    pub async fn final_release_after_reception(
        &mut self,
        s: ReviewScope,
        finalization: Uuid,
        id: Uuid,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.measurement_final_releases
               (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,decision_id,id,actor_id,amount)
             SELECT f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version,f.id,d.id,$5,$6,f.total_amount
             FROM canteiro.measurement_finalizations f JOIN canteiro.measurement_final_decisions d
               ON (d.tenant_id,d.finalization_id)=(f.tenant_id,f.id) AND d.outcome='approved'
             WHERE (f.tenant_id,f.contract_id,f.work_id,f.id)=($1,$2,$3,$4) AND f.purpose='final'
             ON CONFLICT DO NOTHING",
        )
        .bind(s.tenant)
        .bind(s.contract)
        .bind(s.work)
        .bind(finalization)
        .bind(id)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }
}
