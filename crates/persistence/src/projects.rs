//! Projetos, revisões de escopo, entregas e decisões (issue 13). A aplicação autoriza e
//! valida; o banco acrescenta isolamento por empresa, autoria, código único na empresa,
//! conteúdo de revisão imutável fora do rascunho, completude da aprovação, uma revisão
//! vigente e um rascunho por projeto, e decisões somente de inclusão. Datas trafegam
//! como texto AAAA-MM-DD; horários são formatados no fuso de Brasília.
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

/// Campos do cadastro do projeto já validados.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectFields {
    pub code: String,
    pub discipline: String,
    pub discipline_label: Option<String>,
    pub objective: String,
    pub work_id: Option<Uuid>,
    pub enterprise_id: Option<Uuid>,
    pub external_reference: Option<String>,
    pub responsible_member_id: Option<Uuid>,
    pub responsible_professional_id: Option<Uuid>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredProject {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    pub discipline: String,
    pub discipline_label: Option<String>,
    pub objective: String,
    pub work_id: Option<Uuid>,
    pub work_name: Option<String>,
    pub enterprise_id: Option<Uuid>,
    pub enterprise_title: Option<String>,
    pub external_reference: Option<String>,
    pub responsible_member_id: Option<Uuid>,
    pub responsible_professional_id: Option<Uuid>,
    pub status: String,
    pub closure_kind: Option<String>,
    pub closure_reason: Option<String>,
    pub closed_on: Option<String>,
    pub current_revision: Option<i32>,
    pub version: i64,
}

/// Resumo por projeto para a lista: entregas vigentes, pendentes e a próxima com prazo.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredProjectSummary {
    pub project_id: Uuid,
    pub deliverables: i64,
    pub pending: i64,
    pub next_due: Option<String>,
    pub next_code: Option<String>,
    pub next_title: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredRevision {
    pub id: Uuid,
    pub number: i32,
    pub status: String,
    pub based_on: Option<i32>,
    pub scope_text: String,
    pub exclusions: String,
    pub change_reason: String,
    pub editors: Vec<Uuid>,
    pub editor_emails: Vec<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub updated_on: String,
    pub approved_by: Option<Uuid>,
    pub approver_email: Option<String>,
    pub approved_on: Option<String>,
    pub discard_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredMilestone {
    pub code: String,
    pub name: String,
    pub target_date: String,
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredRevisionDeliverable {
    pub code: String,
    pub title: String,
    pub description: String,
    pub discipline: Option<String>,
    pub responsible_member_id: Option<Uuid>,
    pub responsible_professional_id: Option<Uuid>,
    pub due_date: Option<String>,
    pub milestone_code: Option<String>,
    pub criteria: Vec<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDeliverable {
    pub id: Uuid,
    pub code: String,
    pub status: String,
    pub delivered_by: Option<Uuid>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDeliverableDecision {
    pub deliverable_id: Uuid,
    pub revision: i32,
    pub decision: String,
    pub responsible_member_id: Option<Uuid>,
    pub responsible_professional_id: Option<Uuid>,
    pub note: String,
    pub author_email: String,
    pub decided_on: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredStakeholder {
    pub id: Uuid,
    pub name: String,
    pub role: String,
    pub role_label: Option<String>,
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    pub contact: Option<String>,
    pub active: bool,
    pub version: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StakeholderFields {
    pub name: String,
    pub role: String,
    pub role_label: Option<String>,
    pub party_id: Option<Uuid>,
    pub contact: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredProjectDecision {
    pub sequence: i32,
    pub kind: String,
    pub summary: String,
    pub decided_on: String,
    pub author_email: String,
}

/// Decisão de aceite ou devolução a gravar.
#[derive(Clone, Debug)]
pub struct DeliverableDecision<'a> {
    pub id: Uuid,
    pub project_id: Uuid,
    pub deliverable_id: Uuid,
    pub revision: i32,
    pub accepted: bool,
    pub responsible_member_id: Option<Uuid>,
    pub responsible_professional_id: Option<Uuid>,
    /// Lista JSON dos critérios conferidos, já serializada.
    pub criteria: String,
    pub note: &'a str,
    pub grant_id: Uuid,
    pub grant_version: i64,
    pub deliverable_version: i64,
}

const PROJECTS: &str = "SELECT p.id,s.name,p.code,p.discipline,p.discipline_label,p.objective,p.work_id,w.name AS work_name,p.enterprise_id,e.title AS enterprise_title,p.external_reference,p.responsible_member_id,p.responsible_professional_id,p.status,p.closure_kind,p.closure_reason,to_char(p.closed_at AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY') AS closed_on,p.current_revision,p.version FROM canteiro.projects p JOIN canteiro.access_scopes s ON s.tenant_id=p.tenant_id AND s.id=p.id LEFT JOIN canteiro.access_scopes w ON w.tenant_id=p.tenant_id AND w.id=p.work_id LEFT JOIN canteiro.enterprises e ON e.tenant_id=p.tenant_id AND e.id=p.enterprise_id WHERE p.tenant_id=$1 AND ($2::uuid IS NULL OR p.id=$2)";

const REVISIONS: &str = "SELECT r.id,r.number,r.status,r.based_on,r.scope_text,r.exclusions,r.change_reason,r.editors,ARRAY(SELECT u.email FROM unnest(r.editors) WITH ORDINALITY e(id,n) JOIN canteiro_auth.users u ON u.id=e.id ORDER BY e.n) AS editor_emails,r.version,r.created_by,to_char(r.updated_at AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY HH24:MI') AS updated_on,r.approved_by,a.email AS approver_email,to_char(r.approved_at AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY') AS approved_on,r.discard_reason FROM canteiro.project_scope_revisions r LEFT JOIN canteiro_auth.users a ON a.id=r.approved_by WHERE r.tenant_id=$1 AND r.project_id=$2";

impl AuthTransaction {
    /// Data de hoje no fuso de Brasília, para prazos.
    pub async fn projects_today(&mut self) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT to_char((clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date,'YYYY-MM-DD')",
        )
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Todos os projetos da empresa (limitados pelas 500 referências); a aplicação filtra
    /// os visíveis antes de qualquer uso.
    pub async fn projects(
        &mut self,
        tenant: Uuid,
        only: Option<Uuid>,
    ) -> Result<Vec<StoredProject>, AuthStoreError> {
        let query = format!("{PROJECTS} ORDER BY lower(s.name),p.id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(only)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn project_summaries(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredProjectSummary>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT p.id AS project_id,(SELECT count(*) FROM canteiro.project_deliverables d WHERE d.tenant_id=p.tenant_id AND d.project_id=p.id AND d.status<>'cancelled') AS deliverables,(SELECT count(*) FROM canteiro.project_deliverables d WHERE d.tenant_id=p.tenant_id AND d.project_id=p.id AND d.status NOT IN ('cancelled','accepted')) AS pending,n.next_due,n.next_code,n.next_title FROM canteiro.projects p LEFT JOIN LATERAL (SELECT to_char(x.due_date,'YYYY-MM-DD') AS next_due,x.code AS next_code,x.title AS next_title FROM canteiro.project_revision_deliverables x JOIN canteiro.project_deliverables d ON d.tenant_id=x.tenant_id AND d.project_id=x.project_id AND d.code=x.code WHERE x.tenant_id=p.tenant_id AND x.project_id=p.id AND x.revision=p.current_revision AND x.due_date IS NOT NULL AND d.status NOT IN ('accepted','cancelled') ORDER BY x.due_date,x.code LIMIT 1) n ON true WHERE p.tenant_id=$1")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Trava o projeto para o ato e devolve o cadastro atual.
    pub async fn project_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredProject>, AuthStoreError> {
        let locked: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM canteiro.projects WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?;
        if locked.is_none() {
            return Ok(None);
        }
        Ok(self.projects(tenant, Some(id)).await?.into_iter().next())
    }

    pub async fn project_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        f: &ProjectFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("INSERT INTO canteiro.projects(tenant_id,id,code,discipline,discipline_label,objective,work_id,enterprise_id,external_reference,responsible_member_id,responsible_professional_id,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$12)")
            .bind(tenant).bind(id).bind(&f.code).bind(&f.discipline).bind(&f.discipline_label).bind(&f.objective)
            .bind(f.work_id).bind(f.enterprise_id).bind(&f.external_reference).bind(f.responsible_member_id)
            .bind(f.responsible_professional_id).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    /// O código não muda depois da criação.
    pub async fn project_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        f: &ProjectFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.projects SET discipline=$4,discipline_label=$5,objective=$6,work_id=$7,enterprise_id=$8,external_reference=$9,responsible_member_id=$10,responsible_professional_id=$11,updated_by=$12,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&f.discipline).bind(&f.discipline_label).bind(&f.objective)
            .bind(f.work_id).bind(f.enterprise_id).bind(&f.external_reference).bind(f.responsible_member_id)
            .bind(f.responsible_professional_id).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    /// Avança a versão do projeto, com situação, revisão vigente ou encerramento.
    #[allow(clippy::too_many_arguments)]
    pub async fn project_advance(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        status: Option<&str>,
        current_revision: Option<i32>,
        closure: Option<(&str, &str)>,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.projects SET status=coalesce($4,status),current_revision=coalesce($5,current_revision),closure_kind=coalesce($6,closure_kind),closure_reason=coalesce($7,closure_reason),closed_at=CASE WHEN $6::text IS NULL THEN closed_at ELSE clock_timestamp() END,closed_by=CASE WHEN $6::text IS NULL THEN closed_by ELSE $8 END,updated_by=$8,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(status).bind(current_revision)
            .bind(closure.map(|c| c.0)).bind(closure.map(|c| c.1)).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn project_revisions(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<StoredRevision>, AuthStoreError> {
        let query = format!("{REVISIONS} ORDER BY r.number DESC");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(project)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Marcos e entregas (com critérios em ordem) de uma revisão.
    pub async fn project_revision_content(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        revision: i32,
    ) -> Result<(Vec<StoredMilestone>, Vec<StoredRevisionDeliverable>), AuthStoreError> {
        let milestones = sqlx::query_as("SELECT code,name,to_char(target_date,'YYYY-MM-DD') AS target_date FROM canteiro.project_milestones WHERE tenant_id=$1 AND project_id=$2 AND revision=$3 ORDER BY position")
            .bind(tenant).bind(project).bind(revision).fetch_all(&mut *self.tx).await?;
        let deliverables = sqlx::query_as("SELECT d.code,d.title,d.description,d.discipline,d.responsible_member_id,d.responsible_professional_id,to_char(d.due_date,'YYYY-MM-DD') AS due_date,d.milestone_code,ARRAY(SELECT c.text FROM canteiro.project_revision_criteria c WHERE c.tenant_id=d.tenant_id AND c.project_id=d.project_id AND c.revision=d.revision AND c.code=d.code ORDER BY c.position) AS criteria FROM canteiro.project_revision_deliverables d WHERE d.tenant_id=$1 AND d.project_id=$2 AND d.revision=$3 ORDER BY d.position")
            .bind(tenant).bind(project).bind(revision).fetch_all(&mut *self.tx).await?;
        Ok((milestones, deliverables))
    }

    /// Abre um rascunho. `Duplicate` quando já há rascunho aberto (índice parcial).
    pub async fn project_revision_open(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        number: i32,
        based_on: Option<i32>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("INSERT INTO canteiro.project_scope_revisions(tenant_id,project_id,number,id,based_on,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$6)")
            .bind(tenant).bind(project).bind(number).bind(Uuid::new_v4()).bind(based_on).bind(actor)
            .execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn project_next_revision(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<i32, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT coalesce(max(number),0)+1 FROM canteiro.project_scope_revisions WHERE tenant_id=$1 AND project_id=$2")
            .bind(tenant).bind(project).fetch_one(&mut *self.tx).await?)
    }

    /// Grava textos do rascunho e acrescenta o autor aos editores, na versão esperada.
    #[allow(clippy::too_many_arguments)]
    pub async fn project_revision_save(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        number: i32,
        expected: i64,
        texts: (&str, &str, &str),
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.project_scope_revisions SET scope_text=$5,exclusions=$6,change_reason=$7,editors=CASE WHEN $8=ANY(editors) THEN editors ELSE editors||$8 END,updated_by=$8,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND project_id=$2 AND number=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(project).bind(number).bind(expected).bind(texts.0).bind(texts.1).bind(texts.2).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Substitui marcos, entregas e critérios do rascunho (o banco recusa fora do rascunho).
    pub async fn project_revision_replace(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        number: i32,
        milestones: &[StoredMilestone],
        deliverables: &[StoredRevisionDeliverable],
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("DELETE FROM canteiro.project_revision_deliverables WHERE tenant_id=$1 AND project_id=$2 AND revision=$3")
            .bind(tenant).bind(project).bind(number).execute(&mut *self.tx).await?;
        sqlx::query("DELETE FROM canteiro.project_milestones WHERE tenant_id=$1 AND project_id=$2 AND revision=$3")
            .bind(tenant).bind(project).bind(number).execute(&mut *self.tx).await?;
        for (i, m) in milestones.iter().enumerate() {
            sqlx::query("INSERT INTO canteiro.project_milestones(tenant_id,project_id,revision,code,position,name,target_date,created_by) VALUES($1,$2,$3,$4,$5,$6,$7::date,$8)")
                .bind(tenant).bind(project).bind(number).bind(&m.code).bind(i as i16 + 1).bind(&m.name)
                .bind(&m.target_date).bind(actor).execute(&mut *self.tx).await?;
        }
        for (i, d) in deliverables.iter().enumerate() {
            sqlx::query("INSERT INTO canteiro.project_revision_deliverables(tenant_id,project_id,revision,code,position,title,description,discipline,responsible_member_id,responsible_professional_id,due_date,milestone_code,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::date,$12,$13)")
                .bind(tenant).bind(project).bind(number).bind(&d.code).bind(i as i16 + 1).bind(&d.title)
                .bind(&d.description).bind(&d.discipline).bind(d.responsible_member_id).bind(d.responsible_professional_id)
                .bind(&d.due_date).bind(&d.milestone_code).bind(actor).execute(&mut *self.tx).await?;
            for (j, c) in d.criteria.iter().enumerate() {
                sqlx::query("INSERT INTO canteiro.project_revision_criteria(tenant_id,project_id,revision,code,position,text,created_by) VALUES($1,$2,$3,$4,$5,$6,$7)")
                    .bind(tenant).bind(project).bind(number).bind(&d.code).bind(j as i16 + 1).bind(c).bind(actor)
                    .execute(&mut *self.tx).await?;
            }
        }
        Ok(())
    }

    /// Aprova o rascunho na versão esperada, com o vínculo que autorizou.
    #[allow(clippy::too_many_arguments)]
    pub async fn project_revision_approve(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        number: i32,
        expected: i64,
        grant: (Uuid, i64),
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.project_scope_revisions SET status='approved',approved_by=$7,approved_at=clock_timestamp(),approval_grant_id=$5,approval_grant_version=$6,updated_by=$7,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND project_id=$2 AND number=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(project).bind(number).bind(expected).bind(grant.0).bind(grant.1).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn project_revision_supersede(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        number: i32,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.project_scope_revisions SET status='superseded',updated_by=$4,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND project_id=$2 AND number=$3 AND status='approved'")
            .bind(tenant).bind(project).bind(number).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn project_revision_discard(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        number: i32,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.project_scope_revisions SET status='discarded',discarded_by=$6,discarded_at=clock_timestamp(),discard_reason=$5,updated_by=$6,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND project_id=$2 AND number=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(project).bind(number).bind(expected).bind(reason).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn project_deliverables(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<StoredDeliverable>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,code,status,delivered_by,version FROM canteiro.project_deliverables WHERE tenant_id=$1 AND project_id=$2 ORDER BY code")
            .bind(tenant).bind(project).fetch_all(&mut *self.tx).await?)
    }

    pub async fn project_deliverable_insert(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        code: &str,
        introduced_in: i32,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.project_deliverables(tenant_id,id,project_id,code,introduced_in,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$6)")
            .bind(tenant).bind(Uuid::new_v4()).bind(project).bind(code).bind(introduced_in).bind(actor)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Muda a situação da entrega na versão esperada. `delivered` grava quem entregou;
    /// a devolução limpa o registro de entrega.
    pub async fn project_deliverable_set(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        status: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.project_deliverables SET status=$4,delivered_by=CASE $4 WHEN 'delivered' THEN $5 WHEN 'accepted' THEN delivered_by ELSE NULL END,delivered_at=CASE $4 WHEN 'delivered' THEN clock_timestamp() WHEN 'accepted' THEN delivered_at ELSE NULL END,updated_by=$5,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(status).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn project_decide_deliverable(
        &mut self,
        tenant: Uuid,
        d: &DeliverableDecision<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("INSERT INTO canteiro.project_deliverable_decisions(tenant_id,id,project_id,deliverable_id,revision,decision,responsible_member_id,responsible_professional_id,criteria,note,grant_id,grant_version,deliverable_version,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::jsonb,$10,$11,$12,$13,$14)")
            .bind(tenant).bind(d.id).bind(d.project_id).bind(d.deliverable_id).bind(d.revision)
            .bind(if d.accepted { "accepted" } else { "returned" }).bind(d.responsible_member_id)
            .bind(d.responsible_professional_id).bind(&d.criteria).bind(d.note).bind(d.grant_id)
            .bind(d.grant_version).bind(d.deliverable_version).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn project_deliverable_decisions(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<StoredDeliverableDecision>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.deliverable_id,d.revision,d.decision,d.responsible_member_id,d.responsible_professional_id,d.note,u.email AS author_email,to_char(d.created_at AT TIME ZONE 'America/Sao_Paulo','DD/MM/YYYY') AS decided_on FROM canteiro.project_deliverable_decisions d JOIN canteiro_auth.users u ON u.id=d.created_by WHERE d.tenant_id=$1 AND d.project_id=$2 ORDER BY d.created_at,d.id")
            .bind(tenant).bind(project).fetch_all(&mut *self.tx).await?)
    }

    pub async fn project_stakeholders(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<StoredStakeholder>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT s.id,s.name,s.role,s.role_label,s.party_id,p.name AS party_name,s.contact,s.active,s.version FROM canteiro.project_stakeholders s LEFT JOIN canteiro.parties p ON p.tenant_id=s.tenant_id AND p.id=s.party_id WHERE s.tenant_id=$1 AND s.project_id=$2 ORDER BY s.active DESC,lower(s.name),s.id")
            .bind(tenant).bind(project).fetch_all(&mut *self.tx).await?)
    }

    pub async fn project_stakeholder_insert(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        id: Uuid,
        f: &StakeholderFields,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.project_stakeholders(tenant_id,id,project_id,name,role,role_label,party_id,contact,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$9)")
            .bind(tenant).bind(id).bind(project).bind(&f.name).bind(&f.role).bind(&f.role_label)
            .bind(f.party_id).bind(&f.contact).bind(actor).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Altera ou inativa (`fields` ausente) a parte interessada na versão esperada.
    pub async fn project_stakeholder_update(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        id: Uuid,
        expected: i64,
        fields: Option<&StakeholderFields>,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        let done = match fields {
            Some(f) => sqlx::query("UPDATE canteiro.project_stakeholders SET name=$5,role=$6,role_label=$7,party_id=$8,contact=$9,updated_by=$10,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND project_id=$2 AND id=$3 AND version=$4 AND active")
                .bind(tenant).bind(project).bind(id).bind(expected).bind(&f.name).bind(&f.role).bind(&f.role_label)
                .bind(f.party_id).bind(&f.contact).bind(actor).execute(&mut *self.tx).await?,
            None => sqlx::query("UPDATE canteiro.project_stakeholders SET active=false,updated_by=$5,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND project_id=$2 AND id=$3 AND version=$4 AND active")
                .bind(tenant).bind(project).bind(id).bind(expected).bind(actor).execute(&mut *self.tx).await?,
        };
        Ok(done.rows_affected() == 1)
    }

    pub async fn project_decisions(
        &mut self,
        tenant: Uuid,
        project: Uuid,
    ) -> Result<Vec<StoredProjectDecision>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.sequence,d.kind,d.summary,to_char(d.decided_on,'DD/MM/YYYY') AS decided_on,u.email AS author_email FROM canteiro.project_decisions d JOIN canteiro_auth.users u ON u.id=d.created_by WHERE d.tenant_id=$1 AND d.project_id=$2 ORDER BY d.sequence DESC LIMIT 200")
            .bind(tenant).bind(project).fetch_all(&mut *self.tx).await?)
    }

    /// Acrescenta ao histórico de decisões; o projeto já está travado pelo ato.
    #[allow(clippy::too_many_arguments)]
    pub async fn project_decision_insert(
        &mut self,
        tenant: Uuid,
        project: Uuid,
        kind: &str,
        summary: &str,
        revision: Option<i32>,
        deliverable: Option<Uuid>,
        decided_on: Option<&str>,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.project_decisions(tenant_id,id,project_id,sequence,kind,summary,revision,deliverable_id,decided_on,created_by) VALUES($1,$2,$3,(SELECT coalesce(max(sequence),0)+1 FROM canteiro.project_decisions WHERE tenant_id=$1 AND project_id=$3),$4,$5,$6,$7,coalesce($8::date,(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date),$9)")
            .bind(tenant).bind(Uuid::new_v4()).bind(project).bind(kind).bind(summary).bind(revision)
            .bind(deliverable).bind(decided_on).bind(actor).execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Membros com vínculo vigente, para responsável.
    pub async fn project_members(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT m.user_id,u.email FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp()) ORDER BY lower(u.email),m.user_id LIMIT 500")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Profissionais ativos, para responsável (sem conta: não ganham acesso).
    pub async fn project_professionals(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String, Option<String>)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name,profession FROM canteiro.professionals WHERE tenant_id=$1 AND status='active' ORDER BY search_key,id LIMIT 500")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Nome de quem é responsável (membro: e-mail; profissional: nome), ativo ou não.
    pub async fn project_responsible_names(
        &mut self,
        tenant: Uuid,
        members: &[Uuid],
        professionals: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT m.user_id,u.email FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 AND m.user_id=ANY($2) UNION ALL SELECT id,name FROM canteiro.professionals WHERE tenant_id=$1 AND id=ANY($3)")
            .bind(tenant).bind(members).bind(professionals).fetch_all(&mut *self.tx).await?)
    }
}
