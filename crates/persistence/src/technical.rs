//! ART, RRT, licenças e obrigações técnicas (issue 14). A aplicação autoriza, valida e
//! avalia; o banco acrescenta isolamento por empresa, autoria, dados do registro
//! imutáveis, documento vinculado uma vez, número único na empresa, arquivo que não
//! comprova dois números, ligações e consultas somente de inclusão, atuação que só recebe
//! o fim uma vez e exceção decidida por outra pessoa com o vínculo conferido. Datas
//! trafegam como texto AAAA-MM-DD; horários são formatados no fuso de Brasília.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::portfolio::Saved;
use uuid::Uuid;

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() == 1 => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23505") => {
            Ok(Saved::Duplicate)
        }
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredTechnicalRecord {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub kind: String,
    pub number: String,
    pub number_normalized: String,
    pub council: Option<String>,
    pub council_uf: Option<String>,
    pub professional_id: Option<Uuid>,
    pub professional_name: Option<String>,
    pub professional_council: Option<String>,
    pub professional_registration: Option<String>,
    pub professional_uf: Option<String>,
    pub professional_active: Option<bool>,
    pub issuer: Option<String>,
    pub description: Option<String>,
    pub activities: Vec<String>,
    pub amount: Option<String>,
    pub registered_on: Option<String>,
    pub valid_from: String,
    pub valid_until: Option<String>,
    pub document_version_id: Option<Uuid>,
    pub document_label: Option<String>,
    pub status: String,
    pub ended_on: Option<String>,
    pub end_reason: Option<String>,
    pub invalidated_reason: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub author_email: String,
    pub created_on: String,
}

/// Campos validados de um registro novo.
#[derive(Clone, Debug)]
pub struct TechnicalRecordFields {
    pub kind: String,
    pub number: String,
    pub number_normalized: String,
    pub council: Option<String>,
    pub council_uf: Option<String>,
    pub professional_id: Option<Uuid>,
    pub issuer: Option<String>,
    pub description: Option<String>,
    pub activities: Vec<String>,
    pub amount: Option<String>,
    pub registered_on: Option<String>,
    pub valid_from: String,
    pub valid_until: Option<String>,
    pub document_version_id: Option<Uuid>,
    pub ruleset_version: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredRecordCheck {
    pub record_id: Uuid,
    pub checked_on: String,
    pub source: String,
    pub note: Option<String>,
    pub evidence_label: String,
    pub author_email: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredRelation {
    pub from_record: Uuid,
    pub to_record: Uuid,
    pub relation: String,
    pub effective_on: String,
    pub reason: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDesignation {
    pub id: Uuid,
    pub professional_id: Uuid,
    pub professional_name: String,
    pub professional_council: Option<String>,
    pub professional_registration: Option<String>,
    pub professional_uf: Option<String>,
    pub professional_active: bool,
    pub activity: String,
    pub position: Option<String>,
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    pub starts_on: String,
    pub ends_on: Option<String>,
    pub end_reason: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub author_email: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredObligation {
    pub id: Uuid,
    pub version: i64,
    pub requirement: String,
    pub activity: String,
    pub gate: String,
    pub origin: String,
    pub source_code: Option<String>,
    pub source_location: String,
    pub note: Option<String>,
    pub active: bool,
    pub retire_reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ObligationFields {
    pub requirement: String,
    pub activity: String,
    pub gate: String,
    pub origin: String,
    pub source_code: Option<String>,
    pub source_location: String,
    pub note: Option<String>,
    pub ruleset_version: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredException {
    pub id: Uuid,
    pub version: i64,
    pub obligation_id: Uuid,
    pub obligation_version: i64,
    pub basis_kind: String,
    pub basis_source_code: Option<String>,
    pub basis_location: Option<String>,
    pub basis_document_label: Option<String>,
    pub justification: String,
    pub valid_until: Option<String>,
    pub status: String,
    pub created_by: Uuid,
    pub requester_email: String,
    pub decided_by: Option<Uuid>,
    pub decider_email: Option<String>,
    pub decided_on: Option<String>,
    pub decision_note: Option<String>,
    pub revoke_reason: Option<String>,
    /// Dias da decisão e da revogação no fuso de São Paulo, AAAA-MM-DD.
    pub decided_day: Option<String>,
    pub revoked_day: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ExceptionFields {
    pub obligation_id: Uuid,
    pub obligation_version: i64,
    pub basis_kind: String,
    pub basis_source_code: Option<String>,
    pub basis_location: Option<String>,
    pub basis_document_version_id: Option<Uuid>,
    pub justification: String,
    pub valid_until: Option<String>,
    pub ruleset_version: String,
}

/// Profissional para escolha: nome, conselho, registro, UF e situação.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct TechnicalProfessional {
    pub id: Uuid,
    pub name: String,
    pub council: Option<String>,
    pub registration: Option<String>,
    pub registration_uf: Option<String>,
    pub active: bool,
}

/// Versão aceita de documento ativo da referência.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct TechnicalDocument {
    pub version_id: Uuid,
    pub label: String,
}

const RECORDS: &str = "SELECT r.id,r.scope_id,r.kind,r.number,r.number_normalized,r.council,r.council_uf,r.professional_id,p.name AS professional_name,p.council AS professional_council,p.registration AS professional_registration,p.registration_uf AS professional_uf,(p.status='active') AS professional_active,r.issuer,r.description,r.activities,r.amount::text AS amount,to_char(r.registered_on,'YYYY-MM-DD') AS registered_on,to_char(r.valid_from,'YYYY-MM-DD') AS valid_from,to_char(r.valid_until,'YYYY-MM-DD') AS valid_until,r.document_version_id,CASE WHEN v.id IS NULL THEN NULL ELSE d.title||', versão '||v.number END AS document_label,r.status,to_char(r.ended_on,'YYYY-MM-DD') AS ended_on,r.end_reason,r.invalidated_reason,r.version,r.created_by,u.email AS author_email,to_char(r.created_at AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY') AS created_on FROM canteiro.technical_records r JOIN canteiro_auth.users u ON u.id=r.created_by LEFT JOIN canteiro.professionals p ON p.tenant_id=r.tenant_id AND p.id=r.professional_id LEFT JOIN canteiro.document_versions v ON v.tenant_id=r.tenant_id AND v.id=r.document_version_id LEFT JOIN canteiro.documents d ON d.tenant_id=v.tenant_id AND d.id=v.document_id WHERE r.tenant_id=$1";

const DESIGNATIONS: &str = "SELECT t.id,t.professional_id,p.name AS professional_name,p.council AS professional_council,p.registration AS professional_registration,p.registration_uf AS professional_uf,(p.status='active') AS professional_active,t.activity,t.position,t.party_id,y.name AS party_name,to_char(t.starts_on,'YYYY-MM-DD') AS starts_on,to_char(t.ends_on,'YYYY-MM-DD') AS ends_on,t.end_reason,t.version,t.created_by,u.email AS author_email FROM canteiro.technical_designations t JOIN canteiro.professionals p ON p.tenant_id=t.tenant_id AND p.id=t.professional_id JOIN canteiro_auth.users u ON u.id=t.created_by LEFT JOIN canteiro.parties y ON y.tenant_id=t.tenant_id AND y.id=t.party_id WHERE t.tenant_id=$1";

const OBLIGATIONS: &str = "SELECT id,version,requirement,activity,gate,origin,source_code,source_location,note,active,retire_reason FROM canteiro.technical_obligations WHERE tenant_id=$1";

const EXCEPTIONS: &str = "SELECT e.id,e.version,e.obligation_id,e.obligation_version,e.basis_kind,e.basis_source_code,e.basis_location,CASE WHEN v.id IS NULL THEN NULL ELSE d.title||', versão '||v.number END AS basis_document_label,e.justification,to_char(e.valid_until,'YYYY-MM-DD') AS valid_until,e.status,e.created_by,u.email AS requester_email,e.decided_by,a.email AS decider_email,to_char(e.decided_at AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY') AS decided_on,e.decision_note,e.revoke_reason,to_char(e.decided_at AT TIME ZONE 'America/Sao_Paulo','YYYY-MM-DD') AS decided_day,to_char(e.revoked_at AT TIME ZONE 'America/Sao_Paulo','YYYY-MM-DD') AS revoked_day FROM canteiro.technical_exceptions e JOIN canteiro_auth.users u ON u.id=e.created_by LEFT JOIN canteiro_auth.users a ON a.id=e.decided_by LEFT JOIN canteiro.document_versions v ON v.tenant_id=e.tenant_id AND v.id=e.basis_document_version_id LEFT JOIN canteiro.documents d ON d.tenant_id=v.tenant_id AND d.id=v.document_id WHERE e.tenant_id=$1";

impl AuthTransaction {
    pub async fn technical_today(&mut self) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT to_char((clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date,'YYYY-MM-DD')",
        )
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn technical_records(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredTechnicalRecord>, AuthStoreError> {
        let query = format!("{RECORDS} AND r.scope_id=$2 ORDER BY r.valid_from,r.created_at,r.id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(scope)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Trava o registro para o ato e devolve o que está gravado.
    pub async fn technical_record_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredTechnicalRecord>, AuthStoreError> {
        let locked: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM canteiro.technical_records WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?;
        if locked.is_none() {
            return Ok(None);
        }
        let query = format!("{RECORDS} AND r.id=$2");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Trava pelo resumo do arquivo, a mesma do gatilho do banco (revisão 014, M-1): duas
    /// transações com o mesmo arquivo conferem "um arquivo, um número" uma depois da outra.
    pub async fn technical_file_lock(
        &mut self,
        tenant: Uuid,
        version: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('technical_file:' || $1::text || ':' || encode(sha256, 'hex'), 0)) FROM canteiro.document_versions WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(version).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Há registro com o mesmo arquivo (mesmo resumo) e número diferente na empresa.
    pub async fn technical_file_reused(
        &mut self,
        tenant: Uuid,
        version: Uuid,
        normalized: &str,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM canteiro.technical_records r JOIN canteiro.document_versions o ON o.tenant_id=r.tenant_id AND o.id=r.document_version_id JOIN canteiro.document_versions v ON v.tenant_id=$1 AND v.id=$2 WHERE r.tenant_id=$1 AND o.sha256=v.sha256 AND r.number_normalized<>$3)")
            .bind(tenant).bind(version).bind(normalized).fetch_one(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn technical_record_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        scope: Uuid,
        f: &TechnicalRecordFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("INSERT INTO canteiro.technical_records(tenant_id,id,scope_id,kind,number,number_normalized,council,council_uf,professional_id,issuer,description,activities,amount,registered_on,valid_from,valid_until,document_version_id,ruleset_version,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13::numeric,$14::date,$15::date,$16::date,$17,$18,$19,$19)")
            .bind(tenant).bind(id).bind(scope).bind(&f.kind).bind(&f.number).bind(&f.number_normalized)
            .bind(&f.council).bind(&f.council_uf).bind(f.professional_id).bind(&f.issuer).bind(&f.description)
            .bind(&f.activities).bind(&f.amount).bind(&f.registered_on).bind(&f.valid_from).bind(&f.valid_until)
            .bind(f.document_version_id).bind(&f.ruleset_version).bind(actor)
            .execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_record_attach(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        version_id: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_records SET document_version_id=$4,version=version+1,updated_by=$5,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND document_version_id IS NULL AND status='active'")
            .bind(tenant).bind(id).bind(expected).bind(version_id).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_record_end(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        ended_on: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_records SET status='ended',ended_on=$4::date,end_reason=$5,version=version+1,updated_by=$6,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='active'")
            .bind(tenant).bind(id).bind(expected).bind(ended_on).bind(reason).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_record_invalidate(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_records SET status='invalidated',invalidated_reason=$4,version=version+1,updated_by=$5,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status IN ('active','ended')")
            .bind(tenant).bind(id).bind(expected).bind(reason).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_checks(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredRecordCheck>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT c.record_id,to_char(c.checked_on,'YYYY-MM-DD') AS checked_on,c.source,c.note,d.title||', versão '||v.number AS evidence_label,u.email AS author_email FROM canteiro.technical_record_checks c JOIN canteiro.technical_records r ON r.tenant_id=c.tenant_id AND r.id=c.record_id JOIN canteiro.document_versions v ON v.tenant_id=c.tenant_id AND v.id=c.evidence_version_id JOIN canteiro.documents d ON d.tenant_id=v.tenant_id AND d.id=v.document_id JOIN canteiro_auth.users u ON u.id=c.created_by WHERE c.tenant_id=$1 AND r.scope_id=$2 ORDER BY c.checked_on,c.created_at")
            .bind(tenant).bind(scope).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn technical_check_insert(
        &mut self,
        tenant: Uuid,
        record: Uuid,
        checked_on: &str,
        source: &str,
        evidence: Uuid,
        note: Option<&str>,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.technical_record_checks(tenant_id,id,record_id,checked_on,source,evidence_version_id,note,created_by) VALUES($1,$2,$3,$4::date,$5,$6,$7,$8)")
            .bind(tenant).bind(Uuid::new_v4()).bind(record).bind(checked_on).bind(source).bind(evidence).bind(note).bind(actor)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn technical_relations(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredRelation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT from_record,to_record,relation,to_char(effective_on,'YYYY-MM-DD') AS effective_on,reason FROM canteiro.technical_record_relations WHERE tenant_id=$1 AND scope_id=$2 ORDER BY effective_on,created_at")
            .bind(tenant).bind(scope).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn technical_relation_insert(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        from: Uuid,
        to: Uuid,
        relation: &str,
        effective_on: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("INSERT INTO canteiro.technical_record_relations(tenant_id,id,scope_id,from_record,to_record,relation,effective_on,reason,created_by) VALUES($1,$2,$3,$4,$5,$6,$7::date,$8,$9)")
            .bind(tenant).bind(Uuid::new_v4()).bind(scope).bind(from).bind(to).bind(relation).bind(effective_on).bind(reason).bind(actor)
            .execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_designations(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredDesignation>, AuthStoreError> {
        let query =
            format!("{DESIGNATIONS} AND t.scope_id=$2 ORDER BY t.activity,t.starts_on,t.id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(scope)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn technical_designation_insert(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        professional: Uuid,
        activity: &str,
        position: Option<&str>,
        party: Option<Uuid>,
        starts_on: &str,
        actor: Uuid,
    ) -> Result<(Saved, Uuid), AuthStoreError> {
        let id = Uuid::new_v4();
        let result = sqlx::query("INSERT INTO canteiro.technical_designations(tenant_id,id,scope_id,professional_id,activity,position,party_id,starts_on,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8::date,$9,$9)")
            .bind(tenant).bind(id).bind(scope).bind(professional).bind(activity).bind(position).bind(party).bind(starts_on).bind(actor)
            .execute(&mut *self.tx).await;
        Ok((saved(result)?, id))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn technical_designation_end(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        id: Uuid,
        expected: i64,
        ends_on: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_designations SET ends_on=$5::date,end_reason=$6,version=version+1,updated_by=$7,updated_at=clock_timestamp() WHERE tenant_id=$1 AND scope_id=$2 AND id=$3 AND version=$4 AND ends_on IS NULL")
            .bind(tenant).bind(scope).bind(id).bind(expected).bind(ends_on).bind(reason).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_obligations(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredObligation>, AuthStoreError> {
        let query = format!(
            "{OBLIGATIONS} AND scope_id=$2 ORDER BY active DESC,gate,activity,requirement,id"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(scope)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn technical_obligation_insert(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        f: &ObligationFields,
        actor: Uuid,
    ) -> Result<(Saved, Uuid), AuthStoreError> {
        let id = Uuid::new_v4();
        let result = sqlx::query("INSERT INTO canteiro.technical_obligations(tenant_id,id,scope_id,requirement,activity,gate,origin,source_code,source_location,note,ruleset_version,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$12)")
            .bind(tenant).bind(id).bind(scope).bind(&f.requirement).bind(&f.activity).bind(&f.gate).bind(&f.origin)
            .bind(&f.source_code).bind(&f.source_location).bind(&f.note).bind(&f.ruleset_version).bind(actor)
            .execute(&mut *self.tx).await;
        Ok((saved(result)?, id))
    }

    pub async fn technical_obligation_retire(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        id: Uuid,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_obligations SET active=false,retire_reason=$5,version=version+1,updated_by=$6,updated_at=clock_timestamp() WHERE tenant_id=$1 AND scope_id=$2 AND id=$3 AND version=$4 AND active")
            .bind(tenant).bind(scope).bind(id).bind(expected).bind(reason).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_exceptions(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<StoredException>, AuthStoreError> {
        let query = format!("{EXCEPTIONS} AND e.scope_id=$2 ORDER BY e.created_at,e.id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(scope)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn technical_exception_insert(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        f: &ExceptionFields,
        actor: Uuid,
    ) -> Result<(Saved, Uuid), AuthStoreError> {
        let id = Uuid::new_v4();
        let result = sqlx::query("INSERT INTO canteiro.technical_exceptions(tenant_id,id,scope_id,obligation_id,obligation_version,basis_kind,basis_source_code,basis_location,basis_document_version_id,justification,valid_until,ruleset_version,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::date,$12,$13,$13)")
            .bind(tenant).bind(id).bind(scope).bind(f.obligation_id).bind(f.obligation_version).bind(&f.basis_kind)
            .bind(&f.basis_source_code).bind(&f.basis_location).bind(f.basis_document_version_id).bind(&f.justification)
            .bind(&f.valid_until).bind(&f.ruleset_version).bind(actor)
            .execute(&mut *self.tx).await;
        Ok((saved(result)?, id))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn technical_exception_decide(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        id: Uuid,
        expected: i64,
        approve: bool,
        note: Option<&str>,
        grant: (Uuid, i64),
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_exceptions SET status=CASE WHEN $5 THEN 'approved' ELSE 'rejected' END,decided_by=$8,decided_at=clock_timestamp(),decision_grant_id=$6,decision_grant_version=$7,decision_note=$9,version=version+1,updated_by=$8,updated_at=clock_timestamp() WHERE tenant_id=$1 AND scope_id=$2 AND id=$3 AND version=$4 AND status='requested'")
            .bind(tenant).bind(scope).bind(id).bind(expected).bind(approve).bind(grant.0).bind(grant.1).bind(actor).bind(note)
            .execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn technical_exception_revoke(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        id: Uuid,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.technical_exceptions SET status='revoked',revoked_by=$6,revoked_at=clock_timestamp(),revoke_reason=$5,version=version+1,updated_by=$6,updated_at=clock_timestamp() WHERE tenant_id=$1 AND scope_id=$2 AND id=$3 AND version=$4 AND status='approved'")
            .bind(tenant).bind(scope).bind(id).bind(expected).bind(reason).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    /// Exceção travada para a decisão.
    pub async fn technical_exception_lock(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredException>, AuthStoreError> {
        let locked: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM canteiro.technical_exceptions WHERE tenant_id=$1 AND scope_id=$2 AND id=$3 FOR UPDATE",
        )
        .bind(tenant)
        .bind(scope)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?;
        if locked.is_none() {
            return Ok(None);
        }
        let query = format!("{EXCEPTIONS} AND e.id=$2");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn technical_professionals(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<TechnicalProfessional>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name,council,registration,registration_uf,(status='active') AS active FROM canteiro.professionals WHERE tenant_id=$1 ORDER BY lower(name),id")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Versões aceitas dos documentos ativos da referência, mais recentes primeiro.
    pub async fn technical_documents(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<TechnicalDocument>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT v.id AS version_id,d.title||', versão '||v.number AS label FROM canteiro.document_versions v JOIN canteiro.documents d ON d.tenant_id=v.tenant_id AND d.id=v.document_id WHERE v.tenant_id=$1 AND d.scope_id=$2 AND d.status='active' ORDER BY lower(d.title),v.number DESC")
            .bind(tenant).bind(scope).fetch_all(&mut *self.tx).await?)
    }
}
