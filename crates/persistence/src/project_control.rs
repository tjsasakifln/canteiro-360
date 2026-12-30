//! Registros versionados do projeto. Leituras em JSON montado no banco.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::Date;
use uuid::Uuid;

pub struct ControlWrite<'a> {
    pub tenant: Uuid,
    pub project: Uuid,
    pub id: Uuid,
    pub version: i64,
    pub kind: &'a str,
    pub sequence: i64,
    pub state: &'a str,
    pub parent: Option<Uuid>,
    pub author: Uuid,
    pub holder: Option<Uuid>,
    pub due_on: Option<Date>,
    pub document: Option<(Uuid, i64, String)>,
    pub payload: &'a str,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
}

const RECORD: &str = "SELECT jsonb_build_object('id',r.id,'version',r.version,'kind',r.kind,'sequence',r.sequence,'state',r.state,
    'parent',r.parent_id,'author',r.author_id,'author_email',a.email,'holder',r.holder_id,'holder_email',h.email,
    'due_on',r.due_on,'reason',r.reason,'body',r.payload,
    'recorded_at',to_char(r.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
    'document',CASE WHEN r.document_id IS NOT NULL THEN jsonb_build_object(
        'reference',jsonb_build_object('id',r.document_id,'version',r.document_version::TEXT),'sha256',r.document_sha256,
        'name',(SELECT f.file_name FROM canteiro.document_versions f
            WHERE (f.tenant_id,f.document_id,f.version)=(r.tenant_id,r.document_id,r.document_version))) END)::TEXT
  FROM canteiro.project_items r JOIN canteiro_auth.users a ON a.id=r.author_id
  LEFT JOIN canteiro_auth.users h ON h.id=r.holder_id WHERE r.tenant_id=$1 AND ";

impl AuthTransaction {
    pub async fn project_record_lock(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT canteiro.project_record_lock($1,$2)")
            .bind(tenant)
            .bind(project)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn project_records(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "{RECORD} r.project_id=$2 ORDER BY r.kind,r.sequence DESC LIMIT 2000"
        )))
        .bind(tenant)
        .bind(project)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn project_record(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<(Uuid, String)>, AuthStoreError> {
        let Some(project) = sqlx::query_scalar(
            "SELECT project_id FROM canteiro.project_items WHERE (tenant_id,id)=($1,$2)",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?
        else {
            return Ok(None);
        };
        Ok(
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("{RECORD} r.id=$2")))
                .bind(tenant)
                .bind(id)
                .fetch_optional(&mut *self.tx)
                .await?
                .map(|row| (project, row)),
        )
    }

    pub async fn project_record_steps(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('version',r.version,'state',r.state,'author',u.email,'reason',r.reason,
                'recorded_at',to_char(r.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::TEXT
             FROM canteiro.project_records r JOIN canteiro_auth.users u ON u.id=r.actor_id
             WHERE (r.tenant_id,r.id)=($1,$2) ORDER BY r.version",
        )
        .bind(tenant)
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn project_next_sequence(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        kind: &str,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT 1+COALESCE(max(sequence),0) FROM canteiro.project_records WHERE (tenant_id,project_id,kind)=($1,$2,$3)",
        )
        .bind(tenant)
        .bind(project)
        .bind(kind)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Primeiro registro gravado pela tentativa, com autor e conteúdo.
    pub async fn project_record_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Vec<u8>, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,id FROM canteiro.project_records WHERE (tenant_id,operation_key)=($1,$2)
             ORDER BY recorded_at DESC,version DESC LIMIT 1",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn project_record_insert(
        &mut self,
        w: &ControlWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.project_records
               (tenant_id,project_id,id,version,kind,sequence,state,parent_id,author_id,holder_id,due_on,
                document_id,document_version,document_sha256,payload,actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15::JSONB,$16,$17,$18,$19)",
        )
        .bind(w.tenant)
        .bind(w.project)
        .bind(w.id)
        .bind(w.version)
        .bind(w.kind)
        .bind(w.sequence)
        .bind(w.state)
        .bind(w.parent)
        .bind(w.author)
        .bind(w.holder)
        .bind(w.due_on)
        .bind(w.document.as_ref().map(|d| d.0))
        .bind(w.document.as_ref().map(|d| d.1))
        .bind(w.document.as_ref().map(|d| d.2.as_str()))
        .bind(w.payload)
        .bind(w.actor)
        .bind(w.operation)
        .bind(w.fingerprint)
        .bind(w.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Projetos em que a pessoa recebeu concessão, distribuição ou pergunta.
    pub async fn project_shared_with(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT DISTINCT s.id,s.name FROM canteiro.project_items r
             JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(r.tenant_id,r.project_id)
             WHERE (r.tenant_id,r.holder_id,r.kind,r.state)=($1,$2,'grant','active')
               AND r.due_on>=(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE ORDER BY 2",
        )
        .bind(tenant)
        .bind(user)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Falso quando o vínculo já existe.
    pub async fn project_link_insert(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        kind: &str,
        target: Uuid,
        actor: Uuid,
        operation: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.project_revision_links(tenant_id,revision_id,kind,target_id,actor_id,operation_key)
             VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING",
        )
        .bind(tenant)
        .bind(revision)
        .bind(kind)
        .bind(target)
        .bind(actor)
        .bind(operation)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    /// Registros das obras do projeto que podem citar uma revisão. Com revisão,
    /// devolve só os já vinculados.
    pub async fn project_usable(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        works: &[Uuid],
        revision: Option<Uuid>,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('kind',x.kind,'target',x.id,'label',x.label)::TEXT FROM (
               SELECT 'diary' AS kind,d.id,s.name||' · diário de '||to_char(d.record_day,'DD/MM/YYYY') AS label,d.record_day::TEXT AS at
                 FROM canteiro.work_diaries d JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(d.tenant_id,d.work_id)
                 JOIN canteiro.project_work_links w ON (w.tenant_id,w.project_id,w.work_id)=(d.tenant_id,$2,d.work_id)
                 WHERE d.tenant_id=$1 AND d.work_id=ANY($3)
               UNION
               SELECT 'quality',q.occurrence_id,s.name||' · ocorrência de '||to_char(min(q.recorded_at) AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY'),min(q.recorded_at)::TEXT
                 FROM canteiro.work_quality_versions q JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(q.tenant_id,q.work_id)
                 JOIN canteiro.project_work_links w ON (w.tenant_id,w.project_id,w.work_id)=(q.tenant_id,$2,q.work_id)
                 WHERE q.tenant_id=$1 AND q.work_id=ANY($3) GROUP BY q.occurrence_id,s.name
               UNION
               SELECT 'amendment',p.id,'Proposta: '||COALESCE(p.payload#>>'{input,title}',p.reason),p.recorded_at::TEXT
                 FROM canteiro.pre_amendment_versions p
                 JOIN canteiro.portfolio_contract_links c ON (c.tenant_id,c.contract_id)=(p.tenant_id,p.contract_id)
                 JOIN canteiro.project_work_links w ON (w.tenant_id,w.project_id,w.work_id)=(p.tenant_id,$2,c.work_id)
                 WHERE p.tenant_id=$1 AND p.version=1 AND c.work_id=ANY($3)) x
             WHERE $4::UUID IS NULL OR EXISTS (SELECT 1 FROM canteiro.project_revision_links l
                WHERE (l.tenant_id,l.revision_id,l.kind,l.target_id)=($1,$4,x.kind,x.id))
             ORDER BY x.at DESC LIMIT 300",
        )
        .bind(tenant)
        .bind(project)
        .bind(works)
        .bind(revision)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Se a proposta é de contrato das obras do projeto e se já virou aditivo.
    pub async fn project_proposal_formalized(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        proposal: Uuid,
    ) -> Result<Option<bool>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM canteiro.contract_amendments a
                WHERE (a.tenant_id,a.contract_id,a.proposal_id)=(p.tenant_id,p.contract_id,p.id))
             FROM canteiro.pre_amendment_versions p
             JOIN canteiro.portfolio_contract_links c ON (c.tenant_id,c.contract_id)=(p.tenant_id,p.contract_id)
             JOIN canteiro.project_work_links w ON (w.tenant_id,w.project_id,w.work_id)=(p.tenant_id,$2,c.work_id)
             WHERE (p.tenant_id,p.id)=($1,$3) LIMIT 1",
        )
        .bind(tenant)
        .bind(project)
        .bind(proposal)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn scope_files(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('reference',jsonb_build_object('id',f.document_id,'version',f.version::TEXT),
                'name',f.file_name||' · '||f.description,'sha256',f.sha256)::TEXT
             FROM canteiro.documents d JOIN canteiro.document_versions f ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
             WHERE d.tenant_id=$1 AND d.scope_id=$2 AND f.category<>'field_photo'
             ORDER BY f.created_at DESC,f.document_id LIMIT 300",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_all(&mut *self.tx)
        .await?)
    }
}
