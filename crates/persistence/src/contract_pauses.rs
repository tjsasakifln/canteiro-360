//! Paralisação, retomada e ajuste de prazo (issue 30; migração 0057; decisão 0028). O banco
//! grava número, prazo formal, vigência, dias, projeção, memória e as transições de situação;
//! a aplicação prepara, autoriza, decide e descarta. O banco repete autoria, gestão, frente,
//! sobreposição, datas, documento, fotos, alçada, segregação e vigência.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// Resultado de uma gravação da paralisação. A recusa traz o motivo quando o banco recusou
/// com mensagem própria (revisão 030, I6); recusas de privilégio, segurança por linha ou
/// formato não trazem texto, porque podem citar estruturas internas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PauseSaved {
    Done,
    Stale,
    Duplicate,
    Refused(Option<String>),
}

/// Marca das recusas com mensagem própria (`canteiro.contract_refuse`, migração 0058).
pub const REFUSAL_HINT: &str = "canteiro:recusa";

/// Motivo próprio de uma recusa do banco (`canteiro.contract_refuse`, com a dica fixa).
pub fn refusal(db: &dyn sqlx::error::DatabaseError) -> Option<String> {
    let pg = db.try_downcast_ref::<sqlx::postgres::PgDatabaseError>()?;
    (pg.code() == "42501" && pg.hint() == Some(REFUSAL_HINT)).then(|| pg.message().to_owned())
}

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<PauseSaved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() >= 1 => Ok(PauseSaved::Done),
        Ok(_) => Ok(PauseSaved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(PauseSaved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502" | "22P02" | "22007" | "22008") => {
                Ok(PauseSaved::Refused(refusal(db.as_ref())))
            }
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Último dia com serviço executado em diário confirmado, por grupo (revisão 030, I6).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct FrontExecution {
    pub group_code: String,
    pub last_on: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredPause {
    pub id: Uuid,
    pub number: i32,
    pub state: String,
    pub group_code: Option<String>,
    pub group_title: Option<String>,
    pub issued_on: String,
    pub start_on: String,
    pub estimated_resume_on: Option<String>,
    pub cause: String,
    pub justification: String,
    pub responsible_id: Uuid,
    pub physical_percent: String,
    pub communication: String,
    pub document_id: Uuid,
    pub contract_version: i64,
    pub formal_end_on: String,
    pub valid_to: String,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub authorized_by: Option<Uuid>,
    pub authorized_at: Option<DateTime<Utc>>,
    pub resumed_on: Option<String>,
    pub discarded_by: Option<Uuid>,
    pub discarded_at: Option<DateTime<Utc>>,
    pub discard_reason: Option<String>,
    pub version: i64,
    /// Termo ainda assinado na versão vigente (conferência do banco).
    pub document_signed: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredResume {
    pub id: Uuid,
    pub pause_id: Uuid,
    pub number: i32,
    pub state: String,
    pub issued_on: String,
    pub resume_on: String,
    pub justification: String,
    pub document_id: Uuid,
    pub contract_version: i64,
    pub days: i32,
    pub projected_end: String,
    pub valid_to: String,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub authorized_by: Option<Uuid>,
    pub authorized_at: Option<DateTime<Utc>>,
    pub discarded_by: Option<Uuid>,
    pub discarded_at: Option<DateTime<Utc>>,
    pub discard_reason: Option<String>,
    pub version: i64,
    pub document_signed: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredAdjustment {
    pub id: Uuid,
    pub pause_id: Uuid,
    pub number: i32,
    pub state: String,
    pub group_code: Option<String>,
    pub days: i32,
    pub original_days: i32,
    pub accumulated_before: i32,
    pub previous_end: String,
    pub new_end: String,
    pub valid_to: String,
    pub justification: String,
    pub memory: String,
    pub document_id: Uuid,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub approved_by: Option<Uuid>,
    pub approved_at: Option<DateTime<Utc>>,
    pub applied_by: Option<Uuid>,
    pub applied_at: Option<DateTime<Utc>>,
    pub schedule_number: Option<i32>,
    pub discarded_by: Option<Uuid>,
    pub discarded_at: Option<DateTime<Utc>>,
    pub discard_reason: Option<String>,
    pub version: i64,
    pub document_signed: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredPausePhoto {
    pub pause_id: Uuid,
    pub resume_id: Option<Uuid>,
    pub position: i32,
    pub document_id: Uuid,
    pub caption: String,
    pub taken_on: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredOccurrence {
    pub pause_id: Uuid,
    pub number: i32,
    pub occurred_on: String,
    pub description: String,
    pub document_id: Option<Uuid>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

/// Foto de documento da categoria Fotografia, na versão vigente.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ContractPhoto {
    pub id: Uuid,
    pub title: String,
    pub version_id: Uuid,
    pub number: i32,
    pub sha256: Vec<u8>,
    pub media_type: String,
}

/// Documento ativo do contrato, na versão vigente, para evidência.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ContractEvidence {
    pub id: Uuid,
    pub title: String,
    pub version_id: Uuid,
    pub number: i32,
}

/// Nova paralisação: a aplicação já conferiu; o banco confere de novo e grava o resto.
#[derive(Clone, Debug)]
pub struct NewPause<'a> {
    pub id: Uuid,
    pub group_code: Option<&'a str>,
    pub issued_on: &'a str,
    pub start_on: &'a str,
    pub estimated_resume_on: Option<&'a str>,
    pub cause: &'a str,
    pub justification: &'a str,
    pub responsible_id: Uuid,
    pub physical_percent: &'a str,
    pub communication: &'a str,
    pub document: (Uuid, Uuid, &'a [u8]),
}

#[derive(Clone, Debug)]
pub struct NewPhoto<'a> {
    pub position: i32,
    pub document: (Uuid, Uuid, &'a [u8]),
    pub caption: &'a str,
    pub taken_on: &'a str,
}

/// Mudança de registro a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum PauseChange<'a> {
    Authorize { grant: Uuid, grant_version: i64 },
    Discard(&'a str),
    Approve { grant: Uuid, grant_version: i64 },
    Apply,
}

impl AuthTransaction {
    /// Último serviço executado por grupo (vazio sem acesso de consulta ao contrato).
    pub async fn contract_front_executions(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<FrontExecution>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT group_code, to_char(last_on,'YYYY-MM-DD') AS last_on FROM canteiro.contract_front_executions($1,$2) ORDER BY group_code")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_pauses(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredPause>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, number, state, group_code, group_title, issued_on::text AS issued_on, start_on::text AS start_on, estimated_resume_on::text AS estimated_resume_on, cause, justification, responsible_id, physical_percent::text AS physical_percent, communication, document_id, contract_version, formal_end_on::text AS formal_end_on, valid_to::text AS valid_to, created_by, created_at, authorized_by, authorized_at, resumed_on::text AS resumed_on, discarded_by, discarded_at, discard_reason, version, canteiro.contract_document_signed(x.tenant_id, x.contract_id, x.document_id, x.document_version_id, x.document_sha256) AS document_signed FROM canteiro.contract_pauses x WHERE tenant_id=$1 AND contract_id=$2 ORDER BY number")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_resumes(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredResume>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, pause_id, number, state, issued_on::text AS issued_on, resume_on::text AS resume_on, justification, document_id, contract_version, days, projected_end::text AS projected_end, valid_to::text AS valid_to, created_by, created_at, authorized_by, authorized_at, discarded_by, discarded_at, discard_reason, version, canteiro.contract_document_signed(x.tenant_id, x.contract_id, x.document_id, x.document_version_id, x.document_sha256) AS document_signed FROM canteiro.contract_resume_orders x WHERE tenant_id=$1 AND contract_id=$2 ORDER BY pause_id, number")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_adjustments(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredAdjustment>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, pause_id, number, state, group_code, days, original_days, accumulated_before, previous_end::text AS previous_end, new_end::text AS new_end, valid_to::text AS valid_to, justification, memory, document_id, created_by, created_at, approved_by, approved_at, applied_by, applied_at, schedule_number, discarded_by, discarded_at, discard_reason, version, canteiro.contract_document_signed(x.tenant_id, x.contract_id, x.document_id, x.document_version_id, x.document_sha256) AS document_signed FROM canteiro.contract_term_adjustments x WHERE tenant_id=$1 AND contract_id=$2 ORDER BY number")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_pause_photos(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredPausePhoto>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT pause_id, resume_id, position, document_id, caption, taken_on::text AS taken_on FROM canteiro.contract_pause_photos WHERE tenant_id=$1 AND contract_id=$2 ORDER BY pause_id, resume_id NULLS FIRST, position")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_pause_occurrences(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredOccurrence>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT pause_id, number, occurred_on::text AS occurred_on, description, document_id, created_by, created_at FROM canteiro.contract_pause_occurrences WHERE tenant_id=$1 AND contract_id=$2 ORDER BY pause_id, number")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Fotos da categoria Fotografia do contrato, ativas, na versão vigente.
    pub async fn contract_photo_documents(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<ContractPhoto>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id, d.title, v.id AS version_id, v.number, v.sha256, v.media_type FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id WHERE d.tenant_id=$1 AND d.scope_id=$2 AND d.category='fotografia' AND d.status='active' AND v.media_type IN ('image/png','image/jpeg') ORDER BY d.title, d.id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Documentos ativos do contrato, na versão vigente.
    pub async fn contract_evidence_documents(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<ContractEvidence>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id, d.title, v.id AS version_id, v.number FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id WHERE d.tenant_id=$1 AND d.scope_id=$2 AND d.status='active' ORDER BY d.title, d.id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Trava o registro (depois do contrato, já travado pela aplicação). `table` é uma das
    /// três tabelas de atos.
    pub async fn contract_pause_lock(
        &mut self,
        tenant: Uuid,
        table: PauseTable,
        id: Uuid,
    ) -> Result<Option<(i64, String)>, AuthStoreError> {
        let sql = match table {
            PauseTable::Pause => {
                "SELECT version, state FROM canteiro.contract_pauses WHERE tenant_id=$1 AND id=$2 FOR UPDATE"
            }
            PauseTable::Resume => {
                "SELECT version, state FROM canteiro.contract_resume_orders WHERE tenant_id=$1 AND id=$2 FOR UPDATE"
            }
            PauseTable::Adjustment => {
                "SELECT version, state FROM canteiro.contract_term_adjustments WHERE tenant_id=$1 AND id=$2 FOR UPDATE"
            }
        };
        Ok(sqlx::query_as(sql)
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn contract_pause_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        p: &NewPause<'_>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_pauses(tenant_id, id, contract_id, number, state, group_code, group_title, issued_on, start_on, estimated_resume_on, cause, justification, responsible_id, physical_percent, communication, document_id, document_version_id, document_sha256, contract_version, formal_end_on, valid_to, created_by, updated_by) VALUES ($1,$2,$3,0,'draft',$4,$4,$5::date,$6::date,$7::date,$8,$9,$10,$11::numeric,$12,$13,$14,$15,0,NULL,NULL,$16,$16)")
            .bind(tenant).bind(p.id).bind(contract).bind(p.group_code).bind(p.issued_on).bind(p.start_on)
            .bind(p.estimated_resume_on).bind(p.cause).bind(p.justification).bind(p.responsible_id)
            .bind(p.physical_percent).bind(p.communication).bind(p.document.0).bind(p.document.1)
            .bind(p.document.2).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_pause_photo_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        pause: Uuid,
        resume: Option<Uuid>,
        photo: &NewPhoto<'_>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_pause_photos(tenant_id, id, contract_id, pause_id, resume_id, position, purpose, document_id, document_version_id, sha256, caption, taken_on, created_by) VALUES ($1,$2,$3,$4,$5,$6,CASE WHEN $5::uuid IS NULL THEN 'historical' ELSE 'inspection' END,$7,$8,$9,$10,$11::date,$12)")
            .bind(tenant).bind(Uuid::new_v4()).bind(contract).bind(pause).bind(resume).bind(photo.position)
            .bind(photo.document.0).bind(photo.document.1).bind(photo.document.2).bind(photo.caption)
            .bind(photo.taken_on).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_resume_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        pause: Uuid,
        id: Uuid,
        issued_on: &str,
        resume_on: &str,
        justification: &str,
        document: (Uuid, Uuid, &[u8]),
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_resume_orders(tenant_id, id, contract_id, pause_id, number, state, issued_on, resume_on, justification, document_id, document_version_id, document_sha256, contract_version, days, projected_end, valid_to, created_by, updated_by) VALUES ($1,$2,$3,$4,0,'draft',$5::date,$6::date,$7,$8,$9,$10,0,NULL,NULL,NULL,$11,$11)")
            .bind(tenant).bind(id).bind(contract).bind(pause).bind(issued_on).bind(resume_on)
            .bind(justification).bind(document.0).bind(document.1).bind(document.2).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_adjustment_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        pause: Uuid,
        id: Uuid,
        justification: &str,
        memory: &str,
        document: (Uuid, Uuid, &[u8]),
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_term_adjustments(tenant_id, id, contract_id, pause_id, number, state, group_code, days, original_days, accumulated_before, previous_end, new_end, valid_to, justification, memory, document_id, document_version_id, document_sha256, created_by, updated_by) VALUES ($1,$2,$3,$4,0,'draft',NULL,NULL,NULL,NULL,NULL,NULL,NULL,$5,$6,$7,$8,$9,$10,$10)")
            .bind(tenant).bind(id).bind(contract).bind(pause).bind(justification).bind(memory)
            .bind(document.0).bind(document.1).bind(document.2).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_occurrence_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        pause: Uuid,
        occurred_on: &str,
        description: &str,
        document: Option<(Uuid, Uuid)>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_pause_occurrences(tenant_id, id, contract_id, pause_id, number, occurred_on, description, document_id, document_version_id, created_by) VALUES ($1,$2,$3,$4,0,$5::date,$6,$7,$8,$9)")
            .bind(tenant).bind(Uuid::new_v4()).bind(contract).bind(pause).bind(occurred_on)
            .bind(description).bind(document.map(|d| d.0)).bind(document.map(|d| d.1)).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_pause_update(
        &mut self,
        tenant: Uuid,
        table: PauseTable,
        id: Uuid,
        version: i64,
        change: &PauseChange<'_>,
        actor: Uuid,
    ) -> Result<PauseSaved, AuthStoreError> {
        let sql = match (table, change) {
            (PauseTable::Pause, PauseChange::Authorize { .. }) => {
                "UPDATE canteiro.contract_pauses SET state='paused', authorized_by=$4, authorization_grant_id=$5, authorization_grant_version=$6, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'"
            }
            (PauseTable::Resume, PauseChange::Authorize { .. }) => {
                "UPDATE canteiro.contract_resume_orders SET state='authorized', authorized_by=$4, authorization_grant_id=$5, authorization_grant_version=$6, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'"
            }
            (PauseTable::Adjustment, PauseChange::Approve { .. }) => {
                "UPDATE canteiro.contract_term_adjustments SET state='approved', approved_by=$4, approval_grant_id=$5, approval_grant_version=$6, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'"
            }
            (PauseTable::Adjustment, PauseChange::Apply) => {
                "UPDATE canteiro.contract_term_adjustments SET state='applied', applied_by=$4, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='approved'"
            }
            (PauseTable::Pause, PauseChange::Discard(_)) => {
                "UPDATE canteiro.contract_pauses SET state='discarded', discarded_by=$4, discard_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'"
            }
            (PauseTable::Resume, PauseChange::Discard(_)) => {
                "UPDATE canteiro.contract_resume_orders SET state='discarded', discarded_by=$4, discard_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'"
            }
            (PauseTable::Adjustment, PauseChange::Discard(_)) => {
                "UPDATE canteiro.contract_term_adjustments SET state='discarded', discarded_by=$4, discard_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state IN ('draft','approved')"
            }
            _ => return Ok(PauseSaved::Refused(None)),
        };
        let q = sqlx::query(sql)
            .bind(tenant)
            .bind(id)
            .bind(version)
            .bind(actor);
        let q = match change {
            PauseChange::Authorize {
                grant,
                grant_version,
            }
            | PauseChange::Approve {
                grant,
                grant_version,
            } => q.bind(*grant).bind(*grant_version),
            PauseChange::Discard(reason) => q.bind(*reason),
            PauseChange::Apply => q,
        };
        saved(q.execute(&mut *self.tx).await)
    }
}

/// Tabelas dos atos que mudam de situação.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PauseTable {
    Pause,
    Resume,
    Adjustment,
}
