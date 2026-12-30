//! Qualidade, advertências e ações corretivas (issue 29; migração 0055; decisão 0027). A
//! aplicação autoriza, valida e grava; o banco repete autoria, obra, contrato, estados, a
//! segregação do aceite e da emissão, a imutabilidade do emitido e do encerrado e o vínculo
//! do envio com a fila de comunicações.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::catalogs::Saved;
use chrono::{DateTime, Utc};
use uuid::Uuid;

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() >= 1 => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(Saved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502" | "22P02" | "22007" | "22008") => {
                Ok(Saved::Refused)
            }
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredNc {
    pub id: Uuid,
    pub work_id: Uuid,
    pub number: i32,
    pub requirement: String,
    pub finding: String,
    pub contract_id: Option<Uuid>,
    pub service_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub diary_id: Option<Uuid>,
    pub responsible_id: Uuid,
    pub due_date: String,
    pub state: String,
    pub cycle: i32,
    pub correction: Option<String>,
    pub corrected_by: Option<Uuid>,
    pub return_reason: Option<String>,
    pub closing_note: Option<String>,
    pub closed_by: Option<Uuid>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredEvidence {
    pub id: Uuid,
    pub cycle: i32,
    pub kind: String,
    pub document_id: Uuid,
    pub document_version_id: Uuid,
    pub sha256: Vec<u8>,
    pub caption: String,
    pub media_type: String,
    pub created_by: Uuid,
    /// Quem enviou o arquivo em Documentos (revisão 029, I5).
    pub uploaded_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredStep {
    pub sequence: i32,
    pub cycle: i32,
    pub kind: String,
    pub text: String,
    pub due_date: Option<String>,
    pub actor_id: Uuid,
    pub occurred_at: DateTime<Utc>,
    /// Responsável antes e depois da troca; na abertura, só o primeiro (revisão 029-fix,
    /// I-2). Vazios nos passos gravados antes da migração 0058.
    pub previous_responsible: Option<Uuid>,
    pub responsible: Option<Uuid>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredWarning {
    pub id: Uuid,
    pub work_id: Uuid,
    pub contract_id: Uuid,
    pub contract_code: String,
    pub number: i32,
    pub last_number: i32,
    pub created_at: DateTime<Utc>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredWarningRevision {
    pub id: Uuid,
    pub warning_id: Uuid,
    pub number: i32,
    pub state: String,
    pub subject: String,
    pub facts: String,
    pub reason: Option<String>,
    pub service_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub diary_id: Option<Uuid>,
    pub nc_id: Option<Uuid>,
    pub recipient_id: Option<Uuid>,
    pub recipient_email: Option<String>,
    pub content_sha256: Option<Vec<u8>>,
    pub editors: Vec<Uuid>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub issued_by: Option<Uuid>,
    pub issued_at: Option<DateTime<Utc>>,
    pub version: i64,
    /// Codificação do resumo gravada na emissão (revisão 029-fix, m-7).
    pub summary_ruleset: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredAttachment {
    pub id: Uuid,
    pub position: i32,
    pub document_id: Uuid,
    pub document_version_id: Uuid,
    pub sha256: Vec<u8>,
    pub caption: String,
    pub media_type: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSend {
    pub id: Uuid,
    pub revision_id: Uuid,
    pub revision_number: i32,
    pub attempt: i32,
    pub recipient_id: Uuid,
    pub recipient_email: String,
    pub content_sha256: Vec<u8>,
    pub requested_by: Uuid,
    pub requested_at: DateTime<Utc>,
    pub outbox_id: Uuid,
    /// Resultado gravado pelo banco e só de inclusão (revisão 029, B1): `pending` enquanto
    /// não há resultado final, `delivered` ou `failed`.
    pub status: String,
    pub last_error: Option<String>,
    /// Quando o resultado final foi gravado.
    pub result_at: Option<DateTime<Utc>>,
    /// Falhas temporárias já registradas (revisão 029, M6).
    pub retries: i64,
    /// Cópia por e-mail: `none`, `held` (aguarda a entrega do aviso), `queued`, `sent`,
    /// `discarded` (aviso não entregue; revisão 029, I1) ou `unsent` (liberada, mas o e-mail
    /// não saiu no prazo ou nas tentativas; revisão 029-fix, I-1 e m-2).
    pub mail_state: String,
    pub mail_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredResponse {
    pub id: Uuid,
    pub revision_id: Uuid,
    pub revision_number: i32,
    pub number: i32,
    pub body: String,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

/// Documento que pode ser evidência ou anexo: versão vigente em PNG, JPEG ou PDF.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct QualityDocument {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub title: String,
    pub version_id: Uuid,
    pub sha256: Vec<u8>,
    pub media_type: String,
}

/// Arquivo guardado de evidência ou anexo visível. Para PDF, a cópia segura entregue
/// (decisão 0007); sem cópia, nada é entregue.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct QualityFile {
    pub storage_key: Option<String>,
    pub sha256: Option<Vec<u8>>,
    pub media_type: String,
    pub title: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct QualityContract {
    pub id: Uuid,
    pub code: String,
    pub warnable: bool,
}

/// Entrega de um envio, lida pelo processo de trabalhos.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct QualityDelivery {
    pub recipient_id: Uuid,
    pub contract_code: String,
    pub warning_number: i32,
    pub revision_number: i32,
    pub deliverable: bool,
    /// Já há revisão emitida mais nova: esta não é entregue (revisão 029, B1).
    pub superseded: bool,
}

/// Conteúdo editável de uma revisão da advertência.
#[derive(Clone, Debug, Default)]
pub struct WarningContent<'a> {
    pub subject: &'a str,
    pub facts: &'a str,
    pub service_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub diary_id: Option<Uuid>,
    pub nc_id: Option<Uuid>,
    pub recipient_id: Option<Uuid>,
}

/// Passo da NC gravado na própria linha (o banco registra o histórico).
pub enum NcStep<'a> {
    /// Só avança a versão, antes de anexar evidência.
    Touch,
    Correct(&'a str),
    Return {
        reason: &'a str,
        due: &'a str,
    },
    Close(&'a str),
    /// Troca do responsável, com motivo, na NC aberta (revisão 029, I4).
    Reassign {
        to: Uuid,
        reason: &'a str,
    },
}

const NC_COLUMNS: &str = "id, work_id, number, requirement, finding, contract_id, service_id, project_id, diary_id, responsible_id, to_char(due_date,'YYYY-MM-DD') AS due_date, state, cycle, correction, corrected_by, return_reason, closing_note, closed_by, closed_at, created_by, created_at, version";
const WARNING_COLUMNS: &str =
    "id, work_id, contract_id, contract_code, number, last_number, created_at, version";
const REVISION_COLUMNS: &str = "id, warning_id, number, state, subject, facts, reason, service_id, project_id, diary_id, nc_id, recipient_id, recipient_email, content_sha256, editors, created_by, created_at, issued_by, issued_at, version, summary_ruleset";

impl AuthTransaction {
    pub async fn quality_ncs(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<StoredNc>, AuthStoreError> {
        let sql = format!(
            "SELECT {NC_COLUMNS} FROM canteiro.quality_nonconformities WHERE tenant_id=$1 AND work_id=$2 ORDER BY number"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(work)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn quality_nc(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredNc>, AuthStoreError> {
        let sql = format!(
            "SELECT {NC_COLUMNS} FROM canteiro.quality_nonconformities WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quality_nc_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        work: Uuid,
        requirement: &str,
        finding: &str,
        refs: [Option<Uuid>; 4],
        responsible: Uuid,
        due: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_nonconformities(tenant_id, id, work_id, number, requirement, finding, contract_id, service_id, project_id, diary_id, responsible_id, due_date, state, created_by, updated_by) VALUES ($1,$2,$3,1,$4,$5,$6,$7,$8,$9,$10,$11::date,'open',$12,$12)")
            .bind(tenant).bind(id).bind(work).bind(requirement).bind(finding)
            .bind(refs[0]).bind(refs[1]).bind(refs[2]).bind(refs[3])
            .bind(responsible).bind(due).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_nc_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        step: NcStep<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        const TOUCH: &str = "UPDATE canteiro.quality_nonconformities SET version=version+1, updated_by=$3 WHERE tenant_id=$1 AND id=$2 AND version=$4";
        const CORRECT: &str = "UPDATE canteiro.quality_nonconformities SET version=version+1, updated_by=$3, state='correction_informed', correction=$5, corrected_by=$3 WHERE tenant_id=$1 AND id=$2 AND version=$4";
        const RETURN: &str = "UPDATE canteiro.quality_nonconformities SET version=version+1, updated_by=$3, state='open', cycle=cycle+1, correction=NULL, corrected_by=NULL, return_reason=$5, due_date=$6::date WHERE tenant_id=$1 AND id=$2 AND version=$4";
        const CLOSE: &str = "UPDATE canteiro.quality_nonconformities SET version=version+1, updated_by=$3, state='closed', closing_note=$5, closed_by=$3 WHERE tenant_id=$1 AND id=$2 AND version=$4";
        const REASSIGN: &str = "UPDATE canteiro.quality_nonconformities SET version=version+1, updated_by=$3, responsible_id=$5, reassign_reason=$6 WHERE tenant_id=$1 AND id=$2 AND version=$4";
        let sql = match step {
            NcStep::Touch => TOUCH,
            NcStep::Correct(_) => CORRECT,
            NcStep::Return { .. } => RETURN,
            NcStep::Close(_) => CLOSE,
            NcStep::Reassign { .. } => REASSIGN,
        };
        let q = sqlx::query(sql)
            .bind(tenant)
            .bind(id)
            .bind(actor)
            .bind(version);
        let q = match step {
            NcStep::Touch => q,
            NcStep::Correct(text) => q.bind(text.to_owned()),
            NcStep::Return { reason, due } => q.bind(reason.to_owned()).bind(due.to_owned()),
            NcStep::Close(note) => q.bind(note.to_owned()),
            NcStep::Reassign { to, reason } => q.bind(to).bind(reason.to_owned()),
        };
        saved(q.execute(&mut *self.tx).await)
    }

    pub async fn quality_nc_evidence(
        &mut self,
        tenant: Uuid,
        nc: Uuid,
    ) -> Result<Vec<StoredEvidence>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT e.id, e.cycle, e.kind, e.document_id, e.document_version_id, e.sha256, e.caption, v.media_type, e.created_by, v.created_by AS uploaded_by, e.created_at FROM canteiro.quality_nc_evidence e JOIN canteiro.document_versions v ON v.tenant_id=e.tenant_id AND v.id=e.document_version_id WHERE e.tenant_id=$1 AND e.nc_id=$2 ORDER BY e.created_at, e.id")
            .bind(tenant).bind(nc).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quality_nc_evidence_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        nc: Uuid,
        kind: &str,
        document: &QualityDocument,
        caption: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_nc_evidence(tenant_id, id, nc_id, cycle, kind, document_id, document_version_id, sha256, caption, created_by) VALUES ($1,$2,$3,1,$4,$5,$6,$7,$8,$9)")
            .bind(tenant).bind(id).bind(nc).bind(kind).bind(document.id).bind(document.version_id)
            .bind(&document.sha256).bind(caption).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_nc_steps(
        &mut self,
        tenant: Uuid,
        nc: Uuid,
    ) -> Result<Vec<StoredStep>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT sequence, cycle, kind, text, to_char(due_date,'YYYY-MM-DD') AS due_date, actor_id, occurred_at, previous_responsible, responsible FROM canteiro.quality_nc_steps WHERE tenant_id=$1 AND nc_id=$2 ORDER BY sequence")
            .bind(tenant).bind(nc).fetch_all(&mut *self.tx).await?)
    }

    /// Advertências visíveis à pessoa da transação (o banco filtra pelo contrato).
    pub async fn quality_warnings(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredWarning>, AuthStoreError> {
        let sql = format!(
            "SELECT {WARNING_COLUMNS} FROM canteiro.quality_warnings WHERE tenant_id=$1 ORDER BY contract_code, number"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn quality_warning(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredWarning>, AuthStoreError> {
        let sql = format!(
            "SELECT {WARNING_COLUMNS} FROM canteiro.quality_warnings WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn quality_warning_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        work: Uuid,
        contract: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_warnings(tenant_id, id, work_id, contract_id, contract_code, number, created_by, updated_by) VALUES ($1,$2,$3,$4,'-',1,$5,$5)")
            .bind(tenant).bind(id).bind(work).bind(contract).bind(actor).execute(&mut *self.tx).await)
    }

    /// Avança a versão da advertência (e o último número, quando abre nova revisão).
    pub async fn quality_warning_touch(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        next: Option<i32>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quality_warnings SET version=version+1, updated_by=$4, last_number=coalesce($5,last_number) WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(version).bind(actor).bind(next).execute(&mut *self.tx).await)
    }

    /// Revisões visíveis (o rascunho só para gestor do contrato).
    pub async fn quality_revisions(
        &mut self,
        tenant: Uuid,
        warning: Uuid,
    ) -> Result<Vec<StoredWarningRevision>, AuthStoreError> {
        let sql = format!(
            "SELECT {REVISION_COLUMNS} FROM canteiro.quality_warning_revisions WHERE tenant_id=$1 AND warning_id=$2 ORDER BY number"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(warning)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Revisões visíveis de todas as advertências visíveis, numa consulta (revisão 029, M5).
    pub async fn quality_revisions_all(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredWarningRevision>, AuthStoreError> {
        let sql = format!(
            "SELECT {REVISION_COLUMNS} FROM canteiro.quality_warning_revisions WHERE tenant_id=$1 ORDER BY warning_id, number"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quality_revision_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        warning: Uuid,
        number: i32,
        reason: Option<&str>,
        c: &WarningContent<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_warning_revisions(tenant_id, id, warning_id, number, state, subject, facts, reason, service_id, project_id, diary_id, nc_id, recipient_id, editors, created_by, updated_by) VALUES ($1,$2,$3,$4,'draft',$5,$6,$7,$8,$9,$10,$11,$12,ARRAY[$13]::uuid[],$13,$13)")
            .bind(tenant).bind(id).bind(warning).bind(number).bind(c.subject).bind(c.facts).bind(reason)
            .bind(c.service_id).bind(c.project_id).bind(c.diary_id).bind(c.nc_id).bind(c.recipient_id)
            .bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_revision_save(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        c: &WarningContent<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quality_warning_revisions SET subject=$4, facts=$5, service_id=$6, project_id=$7, diary_id=$8, nc_id=$9, recipient_id=$10, updated_by=$11, version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(version).bind(c.subject).bind(c.facts).bind(c.service_id)
            .bind(c.project_id).bind(c.diary_id).bind(c.nc_id).bind(c.recipient_id).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Avança a versão do rascunho (antes de anexar ou retirar).
    pub async fn quality_revision_touch(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quality_warning_revisions SET updated_by=$4, version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(version).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_revision_issue(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quality_warning_revisions SET state='issued', issued_by=$4, updated_by=$4, version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(version).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_attachments(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<StoredAttachment>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT a.id, a.position, a.document_id, a.document_version_id, a.sha256, a.caption, v.media_type FROM canteiro.quality_warning_attachments a JOIN canteiro.document_versions v ON v.tenant_id=a.tenant_id AND v.id=a.document_version_id WHERE a.tenant_id=$1 AND a.revision_id=$2 ORDER BY a.position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quality_attachment_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        revision: Uuid,
        position: i32,
        document: &QualityDocument,
        caption: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_warning_attachments(tenant_id, id, revision_id, position, document_id, document_version_id, sha256, caption, created_by) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(tenant).bind(id).bind(revision).bind(position).bind(document.id).bind(document.version_id)
            .bind(&document.sha256).bind(caption).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_attachment_delete(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        id: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(
            sqlx::query("DELETE FROM canteiro.quality_warning_attachments WHERE tenant_id=$1 AND revision_id=$2 AND id=$3")
                .bind(tenant)
                .bind(revision)
                .bind(id)
                .execute(&mut *self.tx)
                .await,
        )
    }

    /// Copia os anexos da revisão anterior para a nova, na mesma ordem.
    pub async fn quality_attachments_copy(
        &mut self,
        tenant: Uuid,
        from: Uuid,
        to: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("INSERT INTO canteiro.quality_warning_attachments(tenant_id, id, revision_id, position, document_id, document_version_id, sha256, caption, created_by) SELECT tenant_id, gen_random_uuid(), $3, position, document_id, document_version_id, sha256, caption, $4 FROM canteiro.quality_warning_attachments WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(from).bind(to).bind(actor).execute(&mut *self.tx).await;
        match result {
            Ok(_) => Ok(Saved::Done),
            Err(e) => saved(Err(e)),
        }
    }

    /// Envios visíveis (gestor do contrato ou o próprio destinatário), com a situação da
    /// mensagem na fila.
    pub async fn quality_sends(
        &mut self,
        tenant: Uuid,
        warning: Uuid,
    ) -> Result<Vec<StoredSend>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT s.id, s.revision_id, r.number AS revision_number, s.attempt, s.recipient_id, s.recipient_email, s.content_sha256, s.requested_by, s.requested_at, s.outbox_id, coalesce(f.outcome, 'pending') AS status, f.code AS last_error, f.occurred_at AS result_at, (SELECT count(*) FROM canteiro.quality_warning_send_events e WHERE e.tenant_id=s.tenant_id AND e.send_id=s.id AND e.outcome='retrying') AS retries, CASE WHEN m.id IS NULL THEN 'none' WHEN m.delivered_at IS NOT NULL THEN 'sent' WHEN m.discarded_at IS NOT NULL AND m.released_at IS NOT NULL THEN 'unsent' WHEN m.discarded_at IS NOT NULL THEN 'discarded' WHEN m.released_at IS NOT NULL THEN 'queued' ELSE 'held' END AS mail_state, m.delivered_at AS mail_at FROM canteiro.quality_warning_sends s JOIN canteiro.quality_warning_revisions r ON r.tenant_id=s.tenant_id AND r.id=s.revision_id LEFT JOIN canteiro.quality_warning_send_events f ON f.tenant_id=s.tenant_id AND f.send_id=s.id AND f.outcome IN ('delivered','failed') LEFT JOIN canteiro_auth.mail_outbox m ON m.source_tenant=s.tenant_id AND m.source_id=s.outbox_id WHERE s.tenant_id=$1 AND s.warning_id=$2 ORDER BY r.number, s.attempt")
            .bind(tenant).bind(warning).fetch_all(&mut *self.tx).await?)
    }

    /// Mensagem da fila para o envio; a chave de deduplicação é a da tentativa.
    pub async fn quality_outbox_insert(
        &mut self,
        tenant: Uuid,
        outbox: Uuid,
        send: Uuid,
        operation: Option<Uuid>,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.outbox(tenant_id, id, kind, dedup_key, payload, operation_id) VALUES ($1,$2,'quality_warning','quality_warning:' || $3::text, jsonb_build_object('send_id', $3::text), $4)")
            .bind(tenant).bind(outbox).bind(send).bind(operation).execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quality_send_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        warning: Uuid,
        revision: &StoredWarningRevision,
        outbox: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_warning_sends(tenant_id, id, warning_id, revision_id, attempt, recipient_id, recipient_email, content_sha256, outbox_id, requested_by) VALUES ($1,$2,$3,$4,1,$5,$6,$7,$8,$9)")
            .bind(tenant).bind(id).bind(warning).bind(revision.id).bind(revision.recipient_id)
            .bind(revision.recipient_email.as_deref()).bind(revision.content_sha256.as_deref())
            .bind(outbox).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quality_responses(
        &mut self,
        tenant: Uuid,
        warning: Uuid,
    ) -> Result<Vec<StoredResponse>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT x.id, x.revision_id, r.number AS revision_number, x.number, x.body, x.created_by, x.created_at FROM canteiro.quality_warning_responses x JOIN canteiro.quality_warning_revisions r ON r.tenant_id=x.tenant_id AND r.id=x.revision_id WHERE x.tenant_id=$1 AND x.warning_id=$2 ORDER BY x.number")
            .bind(tenant).bind(warning).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quality_response_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        warning: Uuid,
        revision: Uuid,
        body: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quality_warning_responses(tenant_id, id, warning_id, revision_id, number, body, created_by) VALUES ($1,$2,$3,$4,1,$5,$6)")
            .bind(tenant).bind(id).bind(warning).bind(revision).bind(body).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Pessoas que podem receber a advertência (vazio para quem não é gestor do contrato).
    pub async fn quality_recipients(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(
            sqlx::query_as("SELECT user_id, email FROM canteiro.quality_recipients($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_all(&mut *self.tx)
                .await?,
        )
    }

    /// A pessoa da transação é destinatária autorizada no contrato agora.
    pub async fn quality_recipient_self(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quality_recipient_self($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn quality_contracts(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<QualityContract>, AuthStoreError> {
        Ok(
            sqlx::query_as("SELECT id, code, warnable FROM canteiro.quality_contracts($1,$2)")
                .bind(tenant)
                .bind(work)
                .fetch_all(&mut *self.tx)
                .await?,
        )
    }

    /// Documentos ativos das referências, na versão vigente em PNG, JPEG ou PDF.
    pub async fn quality_documents(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<QualityDocument>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id, d.scope_id, d.title, v.id AS version_id, v.sha256, v.media_type FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id=d.tenant_id AND v.id=d.current_version_id WHERE d.tenant_id=$1 AND d.scope_id = ANY($2) AND d.status='active' AND d.category <> 'proposta' AND v.media_type IN ('image/png','image/jpeg','application/pdf') ORDER BY d.title, d.id")
            .bind(tenant).bind(scopes).fetch_all(&mut *self.tx).await?)
    }

    /// Arquivo de evidência visível (o banco esconde a evidência de NC fora do acesso).
    pub async fn quality_evidence_file(
        &mut self,
        tenant: Uuid,
        nc: Uuid,
        evidence: Uuid,
    ) -> Result<Option<QualityFile>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT CASE WHEN v.media_type='application/pdf' THEN v.served_storage_key ELSE v.storage_key END AS storage_key, CASE WHEN v.media_type='application/pdf' THEN v.served_sha256 ELSE v.sha256 END AS sha256, v.media_type, e.caption AS title FROM canteiro.quality_nc_evidence e JOIN canteiro.document_versions v ON v.tenant_id=e.tenant_id AND v.id=e.document_version_id WHERE e.tenant_id=$1 AND e.nc_id=$2 AND e.id=$3 AND v.sha256=e.sha256")
            .bind(tenant).bind(nc).bind(evidence).fetch_optional(&mut *self.tx).await?)
    }

    /// Arquivo de anexo de revisão visível (o banco esconde anexos de revisão fora do
    /// acesso, inclusive do rascunho para quem não é gestor).
    pub async fn quality_attachment_file(
        &mut self,
        tenant: Uuid,
        warning: Uuid,
        attachment: Uuid,
    ) -> Result<Option<QualityFile>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT CASE WHEN v.media_type='application/pdf' THEN v.served_storage_key ELSE v.storage_key END AS storage_key, CASE WHEN v.media_type='application/pdf' THEN v.served_sha256 ELSE v.sha256 END AS sha256, v.media_type, a.caption AS title FROM canteiro.quality_warning_attachments a JOIN canteiro.quality_warning_revisions r ON r.tenant_id=a.tenant_id AND r.id=a.revision_id JOIN canteiro.document_versions v ON v.tenant_id=a.tenant_id AND v.id=a.document_version_id WHERE a.tenant_id=$1 AND r.warning_id=$2 AND a.id=$3 AND v.sha256=a.sha256")
            .bind(tenant).bind(warning).bind(attachment).fetch_optional(&mut *self.tx).await?)
    }

    /// Entrega do envio, só no processo de trabalhos (sem pessoa na transação).
    pub async fn quality_delivery(
        &mut self,
        tenant: Uuid,
        send: Uuid,
    ) -> Result<Option<QualityDelivery>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT recipient_id, contract_code, warning_number, revision_number, deliverable, superseded FROM canteiro.quality_warning_delivery($1,$2)")
            .bind(tenant).bind(send).fetch_optional(&mut *self.tx).await?)
    }

    /// Como [`Self::quality_delivery`], com a advertência travada para compartilhamento até o
    /// fim da transação: a emissão de nova revisão espera (revisão 029-fix, m-1).
    pub async fn quality_delivery_locked(
        &mut self,
        tenant: Uuid,
        send: Uuid,
    ) -> Result<Option<QualityDelivery>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT recipient_id, contract_code, warning_number, revision_number, deliverable, superseded FROM canteiro.quality_warning_delivery_locked($1,$2)")
            .bind(tenant).bind(send).fetch_optional(&mut *self.tx).await?)
    }
}
