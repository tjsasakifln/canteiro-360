//! Documentos, envios, versões e assinaturas. A aplicação autoriza empresa, vínculo,
//! direito na referência, versão e situação; o banco acrescenta isolamento por empresa,
//! imutabilidade das versões e coerência entre versão e envio verificado.
use crate::{
    Database,
    auth::{AuthStoreError, AuthTransaction},
};
use chrono::{DateTime, Utc};
use uuid::Uuid;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredUpload {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub document_id: Option<Uuid>,
    pub expected_document_version: Option<i64>,
    pub title: Option<String>,
    pub category: Option<String>,
    pub description: String,
    pub original_name: String,
    pub declared_size: i64,
    pub status: String,
    pub receive_lease: Option<Uuid>,
    pub receive_attempts: i32,
    pub received_size: Option<i64>,
    pub sha256: Option<Vec<u8>>,
    pub media_type: Option<String>,
    pub rejection: Option<String>,
    pub scanner: Option<String>,
    pub scan_attempts: i32,
    /// Inspeções que não terminaram no prazo (contam contra o arquivo).
    pub inspection_attempts: i32,
    /// Inspeções seguidas com falha do servidor ou do leitor isolado de PDF (não contam
    /// contra o arquivo; têm limite próprio, revisão 010-fix5, I1).
    pub inspection_failures: i32,
    /// Envio suspenso para a operação depois do limite de falhas do servidor.
    pub inspection_held: bool,
    /// Fim do prazo da suspensão (7 dias da primeira suspensão), mantido quando o
    /// operador retoma o envio (revisão 010-fix6, I1).
    pub inspection_hold_deadline: Option<DateTime<Utc>>,
    pub scan_lease: Option<Uuid>,
    /// Transferência cujo arquivo ficou guardado; vazio em envios anteriores à migração 9.
    pub content_lease: Option<Uuid>,
    pub version_id: Option<Uuid>,
    pub version_number: Option<i32>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    /// Arrendamento de recebimento ainda vigente.
    pub receive_live: bool,
    /// Prazo para enviar o conteúdo já encerrado.
    pub past_deadline: bool,
}

pub struct NewUpload<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub scope_id: Uuid,
    pub document_id: Option<Uuid>,
    pub expected_document_version: Option<i64>,
    pub title: Option<&'a str>,
    pub category: Option<&'a str>,
    pub description: &'a str,
    pub original_name: &'a str,
    pub declared_size: i64,
    pub created_by: Uuid,
    pub valid_seconds: i32,
}

/// Conteúdo recebido e conferido antes da decisão sobre o envio.
#[derive(Clone, Copy, Debug)]
pub struct ReceivedContent<'a> {
    pub size: i64,
    pub sha256: &'a [u8],
    pub media_type: Option<&'a str>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDocument {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub title: String,
    pub category: String,
    pub current_version_id: Uuid,
    pub current_number: i32,
    pub status: String,
    pub withdrawn_reason: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub author_email: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub current_sha256: Vec<u8>,
    pub current_media_type: String,
    pub current_size: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredVersion {
    pub id: Uuid,
    pub document_id: Uuid,
    pub number: i32,
    pub sha256: Vec<u8>,
    pub size_bytes: i64,
    pub media_type: String,
    pub original_name: String,
    pub description: String,
    pub storage_key: String,
    /// Cópia segura entregue no lugar do original (PDF). Ausente em imagens e em PDF
    /// registrado antes da cópia segura, que não pode ser entregue.
    pub served_sha256: Option<Vec<u8>>,
    pub served_size: Option<i64>,
    pub served_storage_key: Option<String>,
    pub scanner: String,
    pub created_by: Uuid,
    pub author_email: Option<String>,
    pub received_at: DateTime<Utc>,
    pub accepted_at: DateTime<Utc>,
    /// Referência e situação do documento, para autorizar leitura e download.
    pub scope_id: Uuid,
    pub document_status: String,
    pub current_version_id: Uuid,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSignature {
    pub id: Uuid,
    pub document_id: Uuid,
    pub version_id: Uuid,
    pub version_number: i32,
    pub version_sha256: Vec<u8>,
    pub kind: String,
    pub signer_name: String,
    pub signer_role: String,
    pub signed_at: DateTime<Utc>,
    pub verification: String,
    pub recorded_by: Uuid,
    pub recorder_email: Option<String>,
    pub recorded_at: DateTime<Utc>,
}

pub struct NewDocument<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub scope_id: Uuid,
    pub title: &'a str,
    pub category: &'a str,
    pub version_id: Uuid,
    pub created_by: Uuid,
}

pub struct NewVersion<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub document_id: Uuid,
    pub number: i32,
    pub upload_id: Uuid,
    pub sha256: &'a [u8],
    pub size_bytes: i64,
    pub media_type: &'a str,
    pub original_name: &'a str,
    pub description: &'a str,
    pub storage_key: &'a str,
    /// Cópia segura do PDF: hash, tamanho e caminho.
    pub served: Option<(&'a [u8], i64, &'a str)>,
    pub scanner: &'a str,
    pub created_by: Uuid,
    pub received_at: DateTime<Utc>,
}

pub struct NewSignature<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub document_id: Uuid,
    pub version_id: Uuid,
    pub version_sha256: &'a [u8],
    pub kind: &'a str,
    pub signer_name: &'a str,
    pub signer_role: &'a str,
    pub signed_at: DateTime<Utc>,
    pub recorded_by: Uuid,
}

const UPLOAD_SELECT: &str = "SELECT u.id,u.scope_id,u.document_id,u.expected_document_version,u.title,u.category,u.description,u.original_name,u.declared_size,u.status,u.receive_lease,u.receive_attempts,u.received_size,u.sha256,u.media_type,u.rejection,u.scanner,u.scan_attempts,u.inspection_attempts,u.inspection_failures,(u.inspection_held_at IS NOT NULL) AS inspection_held,u.inspection_hold_deadline,u.scan_lease,u.content_lease,u.version_id,v.number AS version_number,u.created_by,u.created_at,u.expires_at,u.finished_at,(u.receive_until IS NOT NULL AND u.receive_until>clock_timestamp()) AS receive_live,(u.expires_at<=clock_timestamp()) AS past_deadline FROM canteiro.document_uploads u LEFT JOIN canteiro.document_versions v ON v.tenant_id=u.tenant_id AND v.id=u.version_id";
const DOCUMENT_SELECT: &str = "SELECT d.id,d.scope_id,d.title,d.category,d.current_version_id,d.current_number,d.status,d.withdrawn_reason,d.version,d.created_by,a.email AS author_email,d.created_at,d.updated_at,v.sha256 AS current_sha256,v.media_type AS current_media_type,v.size_bytes AS current_size FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id=d.tenant_id AND v.id=d.current_version_id LEFT JOIN canteiro_auth.users a ON a.id=d.created_by";
const VERSION_SELECT: &str = "SELECT v.id,v.document_id,v.number,v.sha256,v.size_bytes,v.media_type,v.original_name,v.description,v.storage_key,v.served_sha256,v.served_size,v.served_storage_key,v.scanner,v.created_by,a.email AS author_email,v.received_at,v.accepted_at,d.scope_id,d.status AS document_status,d.current_version_id FROM canteiro.document_versions v JOIN canteiro.documents d ON d.tenant_id=v.tenant_id AND d.id=v.document_id LEFT JOIN canteiro_auth.users a ON a.id=v.created_by";

impl AuthTransaction {
    pub async fn document_upload_insert(
        &mut self,
        upload: &NewUpload<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.document_uploads(tenant_id,id,scope_id,document_id,expected_document_version,title,category,description,original_name,declared_size,created_by,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,clock_timestamp()+($12::integer * interval '1 second'))")
            .bind(upload.tenant).bind(upload.id).bind(upload.scope_id).bind(upload.document_id)
            .bind(upload.expected_document_version).bind(upload.title).bind(upload.category)
            .bind(upload.description).bind(upload.original_name).bind(upload.declared_size)
            .bind(upload.created_by).bind(upload.valid_seconds.clamp(60, 86_400))
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn document_upload(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredUpload>, AuthStoreError> {
        if lock {
            // Mesmo cuidado de `document`: trava sem junção e lê em seguida.
            let found: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM canteiro.document_uploads WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
            )
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?;
            if found.is_none() {
                return Ok(None);
            }
        }
        let query = format!("{UPLOAD_SELECT} WHERE u.tenant_id=$1 AND u.id=$2");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Envios recentes da própria pessoa, para acompanhar a situação.
    pub async fn document_uploads_by(
        &mut self,
        tenant: Uuid,
        author: Uuid,
        scope: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<StoredUpload>, AuthStoreError> {
        let query = format!(
            "{UPLOAD_SELECT} WHERE u.tenant_id=$1 AND u.created_by=$2 AND ($3::uuid IS NULL OR u.scope_id=$3) ORDER BY u.created_at DESC,u.id LIMIT $4"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(author)
            .bind(scope)
            .bind(limit.clamp(1, 50))
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Envios em andamento da pessoa, para o limite por pessoa e empresa. Envio suspenso
    /// por falha do servidor também conta (revisão 010-fix6, I1): ele ocupa a quarentena
    /// até ser descartado pela pessoa, retomado pelo operador ou encerrado no prazo.
    pub async fn document_uploads_pending(
        &mut self,
        tenant: Uuid,
        author: Uuid,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT count(*) FROM canteiro.document_uploads WHERE tenant_id=$1 AND created_by=$2 AND status IN ('open','receiving','quarantined','conflict') AND (status<>'open' OR expires_at>clock_timestamp())")
            .bind(tenant).bind(author).fetch_one(&mut *self.tx).await?)
    }

    /// Reserva o recebimento do conteúdo. Só um recebimento vigente por envio.
    pub async fn document_upload_begin_receive(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lease: Uuid,
        seconds: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='receiving',receive_lease=$3,receive_until=clock_timestamp()+($4::integer * interval '1 second') WHERE tenant_id=$1 AND id=$2 AND expires_at>clock_timestamp() AND (status='open' OR (status='receiving' AND receive_until<=clock_timestamp()))")
            .bind(tenant).bind(id).bind(lease).bind(seconds.clamp(30, 3600))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Interrupção: volta a aguardar o arquivo, sem conteúdo registrado.
    pub async fn document_upload_reopen(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lease: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='open',receive_lease=NULL,receive_until=NULL,receive_attempts=LEAST(receive_attempts+1,20) WHERE tenant_id=$1 AND id=$2 AND status='receiving' AND receive_lease=$3")
            .bind(tenant).bind(id).bind(lease).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Recusa definitiva com motivo. O conteúdo recebido fica descrito, nunca disponível.
    pub async fn document_upload_reject(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        rejection: &str,
        content: Option<ReceivedContent<'_>>,
        scanner: Option<&str>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='rejected',rejection=$3,content_lease=COALESCE(content_lease,CASE WHEN $5::bytea IS NULL THEN NULL ELSE receive_lease END),received_size=COALESCE(received_size,$4),sha256=COALESCE(sha256,$5),media_type=COALESCE(media_type,$6),scanner=COALESCE($7,scanner),receive_lease=NULL,receive_until=NULL,scan_lease=NULL,scan_until=NULL,scan_available_at=NULL,finished_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND status IN ('receiving','quarantined','conflict')")
            .bind(tenant).bind(id).bind(rejection)
            .bind(content.map(|c| c.size)).bind(content.map(|c| c.sha256.to_vec()))
            .bind(content.and_then(|c| c.media_type)).bind(scanner)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Conteúdo íntegro aguardando verificação de segurança; nova tentativa após o prazo.
    pub async fn document_upload_quarantine(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        content: ReceivedContent<'_>,
        retry_seconds: i32,
        attempts: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='quarantined',content_lease=COALESCE(content_lease,receive_lease),received_size=$3,sha256=$4,media_type=$5,scan_available_at=clock_timestamp()+($6::integer * interval '1 second'),scan_attempts=$7,scan_lease=NULL,scan_until=NULL,receive_lease=NULL,receive_until=NULL WHERE tenant_id=$1 AND id=$2 AND status IN ('receiving','quarantined')")
            .bind(tenant).bind(id).bind(content.size).bind(content.sha256.to_vec())
            .bind(content.media_type).bind(retry_seconds.clamp(0, 86_400)).bind(attempts.clamp(0, 20))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Inspeção que não terminou (prazo, falha do leitor isolado ou todas as vagas de
    /// inspeção ocupadas): o envio fica em quarentena para nova inspeção. O formato só é
    /// gravado quando já conhecido; o contador de verificação não muda. Com `hold`, o
    /// envio fica suspenso (revisões 010-fix5, I1, e 010-fix6, I1): sai da inspeção até o
    /// fim do prazo da suspensão, `hold_seconds` depois da primeira suspensão (o prazo não
    /// recomeça quando o operador retoma e o envio é suspenso de novo). No fim do prazo o
    /// serviço de tarefas o pega só para encerrá-lo.
    #[allow(clippy::too_many_arguments)]
    pub async fn document_upload_postpone(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        content: ReceivedContent<'_>,
        retry_seconds: i32,
        inspection_attempts: i32,
        inspection_failures: i32,
        hold: Option<i32>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='quarantined',content_lease=COALESCE(content_lease,receive_lease),received_size=$3,sha256=$4,media_type=COALESCE(media_type,$5),inspection_hold_deadline=CASE WHEN $9::integer IS NULL THEN inspection_hold_deadline ELSE COALESCE(inspection_hold_deadline,clock_timestamp()+($9::integer * interval '1 second')) END,scan_available_at=CASE WHEN $9::integer IS NULL THEN clock_timestamp()+($6::integer * interval '1 second') ELSE COALESCE(inspection_hold_deadline,clock_timestamp()+($9::integer * interval '1 second')) END,inspection_attempts=$7,inspection_failures=$8,inspection_held_at=CASE WHEN $9::integer IS NOT NULL THEN clock_timestamp() END,scan_lease=NULL,scan_until=NULL,receive_lease=NULL,receive_until=NULL WHERE tenant_id=$1 AND id=$2 AND status IN ('receiving','quarantined')")
            .bind(tenant).bind(id).bind(content.size).bind(content.sha256.to_vec())
            .bind(content.media_type).bind(retry_seconds.clamp(0, 86_400)).bind(inspection_attempts.clamp(0, 10))
            .bind(inspection_failures.clamp(0, 10)).bind(hold.map(|s| s.clamp(60, 30 * 86_400)))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Envio suspenso cujo prazo terminou (revisão 010-fix6, I1): encerrado como
    /// "não foi possível inspecionar" (situação `expired`, com o conteúdo descrito), sem
    /// recusa do arquivo. Só com o prazo vencido e o envio ainda suspenso.
    pub async fn document_upload_expire_held(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='expired',inspection_held_at=NULL,scan_available_at=NULL,scan_lease=NULL,scan_until=NULL,receive_lease=NULL,receive_until=NULL,finished_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND status='quarantined' AND inspection_held_at IS NOT NULL AND inspection_hold_deadline<=clock_timestamp()")
            .bind(tenant).bind(id).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Verificado, mas outra versão foi registrada antes: aguarda decisão da pessoa.
    pub async fn document_upload_conflict(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        content: ReceivedContent<'_>,
        scanner: &str,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='conflict',content_lease=COALESCE(content_lease,receive_lease),received_size=$3,sha256=$4,media_type=$5,scanner=$6,receive_lease=NULL,receive_until=NULL,scan_lease=NULL,scan_until=NULL,scan_available_at=NULL WHERE tenant_id=$1 AND id=$2 AND status IN ('receiving','quarantined')")
            .bind(tenant).bind(id).bind(content.size).bind(content.sha256.to_vec())
            .bind(content.media_type).bind(scanner)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Registra o conteúdo verificado antes de criar a versão (a versão confere com ele).
    pub async fn document_upload_content(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        content: ReceivedContent<'_>,
        scanner: &str,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET received_size=$3,sha256=$4,media_type=$5,scanner=$6,content_lease=COALESCE(content_lease,receive_lease) WHERE tenant_id=$1 AND id=$2 AND status IN ('receiving','quarantined','conflict')")
            .bind(tenant).bind(id).bind(content.size).bind(content.sha256.to_vec())
            .bind(content.media_type).bind(scanner)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn document_upload_accept(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='accepted',version_id=$3,receive_lease=NULL,receive_until=NULL,scan_lease=NULL,scan_until=NULL,scan_available_at=NULL,finished_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND status IN ('receiving','quarantined','conflict')")
            .bind(tenant).bind(id).bind(version).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Nova versão esperada informada pela pessoa ao resolver o conflito.
    pub async fn document_upload_rebase(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET expected_document_version=$3 WHERE tenant_id=$1 AND id=$2 AND status='conflict' AND document_id IS NOT NULL")
            .bind(tenant).bind(id).bind(expected).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Descarte pela pessoa: envio aguardando arquivo, em conflito ou suspenso por falha
    /// do servidor (revisão 010-fix6, I1). O suspenso sai da quarentena sem ser
    /// inspecionado.
    pub async fn document_upload_abandon(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET status='abandoned',receive_lease=NULL,receive_until=NULL,inspection_held_at=NULL,scan_available_at=NULL,scan_lease=NULL,scan_until=NULL,finished_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND (status IN ('open','conflict') OR (status='quarantined' AND inspection_held_at IS NOT NULL))")
            .bind(tenant).bind(id).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn document(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredDocument>, AuthStoreError> {
        if lock {
            // Trava primeiro só a linha do documento. Com junção, o PostgreSQL reavalia
            // a linha travada contra a versão antiga da junção depois da espera e pode
            // não devolver nada quando outra transação acabou de trocar a versão ativa.
            // A leitura seguinte, em nova instrução, já vê o que foi confirmado.
            let found: Option<i32> = sqlx::query_scalar(
                "SELECT 1 FROM canteiro.documents WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
            )
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?;
            if found.is_none() {
                return Ok(None);
            }
        }
        let query = format!("{DOCUMENT_SELECT} WHERE d.tenant_id=$1 AND d.id=$2");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn documents_in_scope(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
        limit: i64,
    ) -> Result<Vec<StoredDocument>, AuthStoreError> {
        let query = format!(
            "{DOCUMENT_SELECT} WHERE d.tenant_id=$1 AND d.scope_id=$2 ORDER BY d.updated_at DESC,d.id LIMIT $3"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(scope)
            .bind(limit.clamp(1, 500))
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn document_insert(&mut self, doc: &NewDocument<'_>) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES($1,$2,$3,$4,$5,$6,1,$7)")
            .bind(doc.tenant).bind(doc.id).bind(doc.scope_id).bind(doc.title).bind(doc.category)
            .bind(doc.version_id).bind(doc.created_by)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn document_version_insert(
        &mut self,
        version: &NewVersion<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at,served_sha256,served_size,served_storage_key) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)")
            .bind(version.tenant).bind(version.id).bind(version.document_id).bind(version.number)
            .bind(version.upload_id).bind(version.sha256.to_vec()).bind(version.size_bytes)
            .bind(version.media_type).bind(version.original_name).bind(version.description)
            .bind(version.storage_key).bind(version.scanner).bind(version.created_by)
            .bind(version.received_at)
            .bind(version.served.map(|(sha, _, _)| sha.to_vec()))
            .bind(version.served.map(|(_, size, _)| size))
            .bind(version.served.map(|(_, _, key)| key))
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Torna ativa a versão seguinte. A anterior permanece íntegra e consultável.
    pub async fn document_advance(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected_version: i64,
        version_id: Uuid,
        number: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.documents SET current_version_id=$4,current_number=$5,version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='active' AND version<9223372036854775807")
            .bind(tenant).bind(id).bind(expected_version).bind(version_id).bind(number)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn document_withdraw(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected_version: i64,
        reason: &str,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.documents SET status='withdrawn',withdrawn_reason=$4,version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='active' AND version<9223372036854775807")
            .bind(tenant).bind(id).bind(expected_version).bind(reason)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn document_versions(
        &mut self,
        tenant: Uuid,
        document: Uuid,
    ) -> Result<Vec<StoredVersion>, AuthStoreError> {
        let query = format!(
            "{VERSION_SELECT} WHERE v.tenant_id=$1 AND v.document_id=$2 ORDER BY v.number DESC"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(document)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn document_version(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredVersion>, AuthStoreError> {
        let query = format!("{VERSION_SELECT} WHERE v.tenant_id=$1 AND v.id=$2");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn document_signatures(
        &mut self,
        tenant: Uuid,
        document: Uuid,
    ) -> Result<Vec<StoredSignature>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT s.id,s.document_id,s.version_id,v.number AS version_number,s.version_sha256,s.kind,s.signer_name,s.signer_role,s.signed_at,s.verification,s.recorded_by,a.email AS recorder_email,s.recorded_at FROM canteiro.document_signatures s JOIN canteiro.document_versions v ON v.tenant_id=s.tenant_id AND v.id=s.version_id LEFT JOIN canteiro_auth.users a ON a.id=s.recorded_by WHERE s.tenant_id=$1 AND s.document_id=$2 ORDER BY v.number DESC,s.recorded_at,s.id")
            .bind(tenant).bind(document).fetch_all(&mut *self.tx).await?)
    }

    pub async fn document_signature_insert(
        &mut self,
        signature: &NewSignature<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.document_signatures(tenant_id,id,document_id,version_id,version_sha256,kind,signer_name,signer_role,signed_at,recorded_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
            .bind(signature.tenant).bind(signature.id).bind(signature.document_id)
            .bind(signature.version_id).bind(signature.version_sha256.to_vec()).bind(signature.kind)
            .bind(signature.signer_name).bind(signature.signer_role).bind(signature.signed_at)
            .bind(signature.recorded_by)
            .execute(&mut *self.tx).await?;
        Ok(())
    }
}

/// Cotas de envio de PDF por hora: pessoa na empresa, empresa e pessoa em todas as
/// empresas.
#[derive(Clone, Copy, Debug)]
pub struct PdfQuotas {
    pub person: i64,
    pub company: i64,
    pub everywhere: i64,
}

/// Envios de PDF na última hora e, para cada cota, quando a próxima abertura volta a
/// caber nela (só tem sentido com a cota cheia; vazio sem nenhum envio na janela).
#[derive(Clone, Copy, Debug)]
pub struct PdfUsage {
    pub person: (i64, Option<DateTime<Utc>>),
    pub company: (i64, Option<DateTime<Utc>>),
    pub everywhere: (i64, Option<DateTime<Utc>>),
}

/// Acesso do processo de trabalhos à fila de verificação. Cada envio é tratado no
/// contexto da sua empresa, sem autor pessoal.
#[derive(Clone)]
pub struct DocumentJobs {
    database: Database,
}

impl DocumentJobs {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Transação no contexto da empresa, sem ator pessoal (origem automática).
    pub async fn begin(&self, tenant: Uuid) -> Result<AuthTransaction, AuthStoreError> {
        let mut tx = self.database.pool.begin().await?;
        sqlx::query("SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id','',true), set_config('canteiro.operation_id',$2,true)")
            .bind(tenant.to_string()).bind(Uuid::new_v4().to_string())
            .execute(&mut *tx).await?;
        Ok(AuthTransaction { tx })
    }

    /// Identificadores de envios em quarentena prontos para verificação, sem conteúdo.
    pub async fn ready(&self, limit: i32) -> Result<Vec<(Uuid, Uuid)>, AuthStoreError> {
        Ok(
            sqlx::query_as("SELECT tenant_id,id FROM canteiro.document_scans_ready($1)")
                .bind(limit)
                .fetch_all(&self.database.pool)
                .await?,
        )
    }

    /// Reserva o envio para um verificador, com prazo. Outro verificador não o pega.
    pub async fn claim(
        &self,
        tenant: Uuid,
        id: Uuid,
        lease: Uuid,
        seconds: i32,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.begin(tenant).await?;
        let claimed = sqlx::query("WITH selected AS (SELECT tenant_id,id FROM canteiro.document_uploads WHERE tenant_id=$1 AND id=$2 AND status='quarantined' AND scan_available_at<=clock_timestamp() AND (scan_until IS NULL OR scan_until<=clock_timestamp()) FOR UPDATE SKIP LOCKED) UPDATE canteiro.document_uploads u SET scan_lease=$3,scan_until=clock_timestamp()+($4::integer * interval '1 second') FROM selected WHERE u.tenant_id=selected.tenant_id AND u.id=selected.id")
            .bind(tenant).bind(id).bind(lease).bind(seconds.clamp(10, 3600))
            .execute(&mut *tx.tx).await?.rows_affected() == 1;
        tx.commit().await?;
        Ok(claimed)
    }

    /// Encerra envios sem conteúdo após o prazo. Devolve quantos foram encerrados.
    pub async fn expire(&self, limit: i32) -> Result<i64, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.document_uploads_expire($1)")
                .bind(limit)
                .fetch_one(&self.database.pool)
                .await?,
        )
    }
}

/// Resultado do pedido de vaga de inspeção de PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotGrant {
    Granted,
    /// Outra inspeção da empresa está com a vaga (ou a sessão não alcança o envio).
    CompanyBusy,
    /// Outra inspeção da mesma pessoa, em qualquer empresa, está com a vaga.
    PersonBusy,
}

/// Vagas de inspeção de PDF da empresa e da autora do envio, comuns a todos os
/// processos (revisões 010-fix4, I1, e 010-fix5, I3 e m5). Pegar, renovar e devolver
/// são transações curtas na empresa do envio: nenhuma conexão fica emprestada durante a
/// inspeção, e as funções do banco só alcançam a empresa da transação, com prazo fixo.
#[derive(Clone)]
pub struct InspectionSlots {
    database: Database,
}

impl InspectionSlots {
    async fn call(
        &self,
        tenant: Uuid,
        sql: &'static str,
        args: (Uuid, Option<Uuid>),
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self.database.pool.begin().await?;
        sqlx::query("SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id','',true)")
            .bind(tenant.to_string())
            .execute(&mut *tx)
            .await?;
        let query = sqlx::query_scalar(sql).bind(args.0);
        let query = match args.1 {
            Some(second) => query.bind(second),
            None => query,
        };
        let done: bool = query.fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(done)
    }

    /// Pega as vagas da empresa e da autora do envio `upload`, por 90 s, as duas ou
    /// nenhuma. Sem vaga, diz se a espera é pela própria pessoa (outra inspeção dela, em
    /// qualquer empresa) ou pela empresa (revisão 010-fix6, m5).
    pub async fn acquire(
        &self,
        tenant: Uuid,
        upload: Uuid,
        holder: Uuid,
    ) -> Result<SlotGrant, AuthStoreError> {
        let mut tx = self.database.pool.begin().await?;
        sqlx::query("SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id','',true)")
            .bind(tenant.to_string())
            .execute(&mut *tx)
            .await?;
        let grant: String =
            sqlx::query_scalar("SELECT canteiro.document_inspection_acquire($1,$2)")
                .bind(upload)
                .bind(holder)
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(match grant.as_str() {
            "ok" => SlotGrant::Granted,
            "person" => SlotGrant::PersonBusy,
            _ => SlotGrant::CompanyBusy,
        })
    }

    /// Estende as vagas por mais 90 s, se ainda forem deste identificador. Verdadeiro só
    /// quando as duas (empresa e pessoa) continuam dele (revisão 010-fix6, m2).
    pub async fn renew(&self, tenant: Uuid, holder: Uuid) -> Result<bool, AuthStoreError> {
        self.call(
            tenant,
            "SELECT canteiro.document_inspection_renew($1)",
            (holder, None),
        )
        .await
    }

    /// Devolve as vagas, se ainda forem deste identificador.
    pub async fn release(&self, tenant: Uuid, holder: Uuid) -> Result<bool, AuthStoreError> {
        self.call(
            tenant,
            "SELECT canteiro.document_inspection_release($1)",
            (holder, None),
        )
        .await
    }
}

impl DocumentJobs {
    pub fn inspection_slots(&self) -> InspectionSlots {
        InspectionSlots {
            database: self.database.clone(),
        }
    }
}

impl crate::auth::AuthStore {
    pub fn inspection_slots(&self) -> InspectionSlots {
        InspectionSlots {
            database: self.database.clone(),
        }
    }
}

impl AuthTransaction {
    /// PDFs que a pessoa e a empresa começaram a enviar na última hora, e a pessoa em
    /// todas as empresas (revisões 010-fix4, I1, e 010-fix5, I3), cada um com o momento
    /// em que a próxima abertura volta a caber na cota informada. Travas curtas na
    /// transação, sempre na mesma ordem (pessoa, depois empresa): dois envios simultâneos
    /// não passam juntos do limite.
    pub async fn document_pdf_uploads_last_hour(
        &mut self,
        tenant: Uuid,
        author: Uuid,
        quotas: PdfQuotas,
    ) -> Result<PdfUsage, AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('canteiro.document_pdf_quota_person:' || $1::text, 0))")
            .bind(author)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('canteiro.document_pdf_quota:' || $1::text, 0))")
            .bind(tenant)
            .execute(&mut *self.tx)
            .await?;
        // Momento em que a contagem fica abaixo da cota: o registro de posição
        // (contagem - cota) na ordem de chegada sai da janela de uma hora.
        let (person, person_reopens, company, company_reopens): (i64, Option<DateTime<Utc>>, i64, Option<DateTime<Utc>>) = sqlx::query_as(
            "WITH recent AS (SELECT created_by, created_at FROM canteiro.document_uploads WHERE tenant_id=$1 AND created_at>clock_timestamp()-interval '1 hour' AND lower(original_name) LIKE '%.pdf'), \
             mine AS (SELECT created_at FROM recent WHERE created_by=$2) \
             SELECT (SELECT count(*) FROM mine), \
                    (SELECT created_at + interval '1 hour' FROM mine ORDER BY created_at OFFSET greatest((SELECT count(*) FROM mine) - greatest($3::bigint, 1), 0) LIMIT 1), \
                    (SELECT count(*) FROM recent), \
                    (SELECT created_at + interval '1 hour' FROM recent ORDER BY created_at OFFSET greatest((SELECT count(*) FROM recent) - greatest($4::bigint, 1), 0) LIMIT 1)",
        )
        .bind(tenant).bind(author).bind(quotas.person).bind(quotas.company)
        .fetch_one(&mut *self.tx).await?;
        let (everywhere, everywhere_reopens): (i64, Option<DateTime<Utc>>) = sqlx::query_as(
            "SELECT used, reopens_at FROM canteiro.document_pdf_uploads_by_actor($1)",
        )
        .bind(i32::try_from(quotas.everywhere).unwrap_or(i32::MAX))
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(PdfUsage {
            person: (person, person_reopens),
            company: (company, company_reopens),
            everywhere: (everywhere, everywhere_reopens),
        })
    }

    /// Tentativa de inspeção que não terminou no prazo num envio em conflito (revisão
    /// 010-fix4, m7). Só conta enquanto o envio aguarda decisão com o mesmo conteúdo.
    pub async fn document_upload_conflict_attempt(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        sha256: &[u8; 32],
        attempts: i32,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.document_uploads SET inspection_attempts=$4 WHERE tenant_id=$1 AND id=$2 AND status='conflict' AND sha256=$3")
            .bind(tenant).bind(id).bind(sha256.to_vec()).bind(attempts.clamp(0, 10))
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }
}

/// Pedido de retomada do operador (revisão 010-fix7, m3): quem retoma (nome ou
/// identificador da pessoa de operação, gravado na auditoria), o motivo e, opcionalmente,
/// a empresa ou o envio a retomar. Sem empresa nem envio, retoma todos os suspensos.
#[derive(Clone, Copy, Debug)]
pub struct ResumeRequest<'a> {
    pub operator: &'a str,
    pub reason: &'a str,
    pub company: Option<Uuid>,
    pub upload: Option<Uuid>,
}

fn plain(text: &str, range: std::ops::RangeInclusive<usize>) -> bool {
    range.contains(&text.chars().count()) && !text.chars().any(char::is_control)
}

/// Retomada de envios suspensos por comando do operador (revisões 010-fix6, I1, e
/// 010-fix7, m3), com a credencial de operação (a mesma das migrações), que o servidor
/// HTTP e o laço do `canteiro-jobs` não recebem. Cada envio suspenso, com o prazo da
/// suspensão ainda aberto (da empresa ou do envio pedidos, ou de todas as empresas),
/// volta à fila sem falhas acumuladas, numa transação própria com o registro
/// `document_inspection_resumed` na auditoria da empresa (origem `migration`, com o
/// operador e o motivo) e o aviso à pessoa autora. O prazo da suspensão não recomeça.
/// Devolve quantos voltaram.
pub async fn resume_held_inspections(
    migrator: &crate::DatabaseSettings,
    request: &ResumeRequest<'_>,
) -> Result<u64, crate::PersistenceError> {
    use sqlx::Connection;
    let operation = crate::error::operation_id();
    let reason = request.reason.trim();
    let operator = request.operator.trim();
    if !plain(reason, 3..=200) || !plain(operator, 3..=120) {
        return Err(crate::PersistenceError::new(
            crate::PersistenceErrorKind::InvalidInput,
            operation,
        ));
    }
    let sql = |e: sqlx::Error| crate::PersistenceError::from_sql(&e, operation);
    let mut connection = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        sqlx::PgConnection::connect_with(&migrator.options()),
    )
    .await
    .map_err(|_| crate::PersistenceError::new(crate::PersistenceErrorKind::Timeout, operation))?
    .map_err(sql)?;
    let command = Uuid::new_v4();
    let mut resumed = 0;
    loop {
        let mut tx = connection.begin().await.map_err(sql)?;
        sqlx::raw_sql("SET LOCAL search_path = pg_catalog; SET LOCAL lock_timeout = '5s'; SET LOCAL statement_timeout = '30s'")
            .execute(&mut *tx)
            .await
            .map_err(sql)?;
        // Envio travado por um descarte ou encerramento em curso fica para a próxima
        // execução; os dois conferem a situação de novo com a linha travada.
        let due: Option<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT tenant_id, id FROM canteiro.document_uploads \
             WHERE status='quarantined' AND inspection_held_at IS NOT NULL AND inspection_hold_deadline>clock_timestamp() \
               AND ($1::uuid IS NULL OR tenant_id=$1) AND ($2::uuid IS NULL OR id=$2) \
             ORDER BY inspection_held_at, id LIMIT 1 FOR UPDATE SKIP LOCKED",
        )
        .bind(request.company)
        .bind(request.upload)
        .fetch_optional(&mut *tx)
        .await
        .map_err(sql)?;
        let Some((tenant, id)) = due else {
            tx.commit().await.map_err(sql)?;
            break;
        };
        // Empresa do envio na transação: o aviso entra na saída transacional dela.
        sqlx::query("SELECT set_config('canteiro.tenant_id', $1::text, true)")
            .bind(tenant)
            .execute(&mut *tx)
            .await
            .map_err(sql)?;
        let done: i64 = sqlx::query_scalar(
            "WITH resumed AS (UPDATE canteiro.document_uploads u SET inspection_held_at=NULL, inspection_failures=0, scan_available_at=clock_timestamp() \
               WHERE u.tenant_id=$1 AND u.id=$2 AND u.status='quarantined' AND u.inspection_held_at IS NOT NULL AND u.inspection_hold_deadline>clock_timestamp() \
               RETURNING u.tenant_id, u.id, u.scope_id, u.original_name, u.created_by), \
             recorded AS (INSERT INTO canteiro.audit_events(tenant_id, id, origin, operation_id, scope_id, entity_type, entity_id, action, reason, after) \
               SELECT r.tenant_id, gen_random_uuid(), 'migration', $3, r.scope_id, 'document_upload', r.id, 'document_inspection_resumed', $4, \
                 jsonb_build_object('arquivo', r.original_name, 'motivo', 'inspeção retomada por comando do operador', 'operador', $5::text, 'origem', 'canteiro-jobs --retomar-suspensos') \
               FROM resumed r RETURNING tenant_id, sequence), \
             noticed AS (INSERT INTO canteiro.outbox(tenant_id, id, kind, dedup_key, payload) \
               SELECT a.tenant_id, gen_random_uuid(), 'member_notice', 'audit:' || a.sequence || ':' || r.created_by, \
                 jsonb_build_object('recipient_id', r.created_by, 'topic', 'document_inspection_resumed') \
               FROM recorded a CROSS JOIN resumed r ON CONFLICT (tenant_id, dedup_key) DO NOTHING RETURNING 1) \
             SELECT count(*) FROM resumed",
        )
        .bind(tenant)
        .bind(id)
        .bind(command)
        .bind(reason)
        .bind(operator)
        .fetch_one(&mut *tx)
        .await
        .map_err(sql)?;
        tx.commit().await.map_err(sql)?;
        resumed += u64::try_from(done).unwrap_or_default();
    }
    connection.close().await.map_err(sql)?;
    Ok(resumed)
}
