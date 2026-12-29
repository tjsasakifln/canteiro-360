//! Conferência, finalização e aprovação de revisão de orçamento (issue 21; migrações 0038 e 0039).
//! A aplicação confere, calcula, autoriza e compara a prévia; o banco repete autoria,
//! vínculo vigente, alçada, impedimentos, quantidade de aprovações e a transição da
//! revisão junto do ato. Os atos são definitivos.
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
            Some("23514" | "42501" | "23503" | "23502") => Ok(Saved::Refused),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Responsável técnico do orçamento como consta no cadastro.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredResponsible {
    pub id: Uuid,
    pub name: String,
    pub council: Option<String>,
    pub registration: Option<String>,
    pub registration_uf: Option<String>,
    pub profession: Option<String>,
    pub active: bool,
}

/// Regra de aprovação de orçamento definida na referência do orçamento.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredApprovalRule {
    pub threshold: String,
    pub approvals_above_threshold: i16,
    pub segregate_proposer: bool,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredReviewAct {
    pub id: Uuid,
    pub action: String,
    pub revision_version: i64,
    pub review_hash: Option<String>,
    pub sections: Option<String>,
    pub reason: Option<String>,
    pub total: Option<String>,
    pub required_approvals: Option<i16>,
    pub grant_id: Option<Uuid>,
    pub grant_version: Option<i64>,
    pub authority_holder: Option<Uuid>,
    pub snapshot_sha256: Option<String>,
    pub approval_id: Option<Uuid>,
    pub actor_id: Uuid,
    pub actor_email: String,
    pub created_at: DateTime<Utc>,
}

/// Ato a registrar. O banco preenche o titular da alçada e confere o restante.
#[derive(Clone, Debug)]
pub struct ReviewAct<'a> {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub revision_id: Uuid,
    pub action: &'a str,
    pub revision_version: i64,
    pub review_hash: Option<&'a str>,
    pub sections: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub grant: Option<(Uuid, i64)>,
    pub total: Option<&'a str>,
    pub required_approvals: Option<i16>,
    pub policy_version: Option<i64>,
    pub snapshot: Option<(&'a str, &'a str)>,
    pub approval_id: Option<Uuid>,
    pub actor: Uuid,
}

const ACT_COLUMNS: &str = "a.id,a.action,a.revision_version,a.review_hash,a.sections,a.reason,a.total::text AS total,a.required_approvals,a.grant_id,a.grant_version,a.authority_holder,a.snapshot_sha256,a.approval_id,a.actor_id,u.email AS actor_email,a.created_at";

impl AuthTransaction {
    /// Trava o que a conferência confere, nesta ordem, antes de carregá-la: o cabeçalho
    /// (como na criação de variação), a referência do orçamento (gestores, vínculos, regra
    /// e obrigações técnicas tomam a mesma trava ao mudar) e o profissional responsável.
    pub async fn budget_review_lock(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT 1 FROM canteiro.budgets WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(tenant)
            .bind(budget)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query("SELECT canteiro.budget_review_scope_lock($1,$2)")
            .bind(tenant)
            .bind(budget)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query("SELECT 1 FROM canteiro.professionals p JOIN canteiro.budgets b ON b.tenant_id=p.tenant_id AND b.technical_professional_id=p.id WHERE b.tenant_id=$1 AND b.id=$2 FOR SHARE OF p")
            .bind(tenant)
            .bind(budget)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn budget_responsible(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<Option<StoredResponsible>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT p.id,p.name,p.council,p.registration,p.registration_uf,p.profession,p.status='active' AS active FROM canteiro.budgets b JOIN canteiro.professionals p ON p.tenant_id=b.tenant_id AND p.id=b.technical_professional_id WHERE b.tenant_id=$1 AND b.id=$2")
            .bind(tenant).bind(budget).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn budget_approval_rule(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<Option<StoredApprovalRule>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT threshold::text AS threshold,approvals_above_threshold,segregate_proposer,version FROM canteiro.access_policies WHERE tenant_id=$1 AND scope_id=$2 AND action='approve_budget'")
            .bind(tenant).bind(budget).fetch_optional(&mut *self.tx).await?)
    }

    /// Quem alterou a revisão, registrado pelo banco: planilha, cronograma e autoria da
    /// revisão, e cabeçalho e responsabilidade técnica do orçamento desde a última
    /// aprovação anterior da variação (migração 0041; mesma função que o banco usa no
    /// impedimento).
    pub async fn budget_revision_editors(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT u FROM canteiro.budget_revisions r, unnest(canteiro.budget_revision_authors(r.tenant_id, r.budget_id, r.id)) u WHERE r.tenant_id=$1 AND r.id=$2 ORDER BY u")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }

    /// Revisões da variação: identificador, número, situação e vínculo com contrato.
    pub async fn budget_variation_revisions(
        &mut self,
        tenant: Uuid,
        variation: Uuid,
    ) -> Result<Vec<(Uuid, i32, String, bool)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,sequence,state,contract_linked FROM canteiro.budget_revisions WHERE tenant_id=$1 AND variation_id=$2 ORDER BY sequence")
            .bind(tenant).bind(variation).fetch_all(&mut *self.tx).await?)
    }

    /// Atos da revisão, do mais antigo ao mais novo (no máximo 200).
    pub async fn budget_review_acts(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<StoredReviewAct>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {ACT_COLUMNS} FROM (SELECT * FROM canteiro.budget_review_acts WHERE tenant_id=$1 AND revision_id=$2 ORDER BY created_at DESC, id DESC LIMIT 200) a JOIN canteiro_auth.users u ON u.id=a.actor_id ORDER BY a.created_at, a.id")))
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }

    /// Revisões aprovadas da variação, para aviso e comparação.
    pub async fn budget_variation_approved(
        &mut self,
        tenant: Uuid,
        variation: Uuid,
    ) -> Result<Vec<(Uuid, i32)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,sequence FROM canteiro.budget_revisions WHERE tenant_id=$1 AND variation_id=$2 AND state='approved' ORDER BY sequence")
            .bind(tenant).bind(variation).fetch_all(&mut *self.tx).await?)
    }

    /// Aprovação vigente (a última não desfeita): ato e SHA-256 da fotografia.
    pub async fn budget_approval_current(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Option<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT a.id,a.snapshot_sha256 FROM canteiro.budget_review_acts a WHERE a.tenant_id=$1 AND a.revision_id=$2 AND a.action='approve' AND NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts u WHERE u.tenant_id=a.tenant_id AND u.approval_id=a.id AND u.action='unapprove') ORDER BY a.created_at DESC LIMIT 1")
            .bind(tenant).bind(revision).fetch_optional(&mut *self.tx).await?)
    }

    /// Fotografia gravada de uma aprovação, exatamente como foi resumida.
    pub async fn budget_approval_snapshot(
        &mut self,
        tenant: Uuid,
        act: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT snapshot FROM canteiro.budget_review_acts WHERE tenant_id=$1 AND id=$2 AND action='approve'")
            .bind(tenant).bind(act).fetch_optional(&mut *self.tx).await?.flatten())
    }

    pub async fn budget_review_act_insert(
        &mut self,
        tenant: Uuid,
        act: &ReviewAct<'_>,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_review_acts(tenant_id,id,budget_id,revision_id,action,revision_version,review_hash,sections,reason,grant_id,grant_version,total,required_approvals,policy_version,snapshot,snapshot_sha256,approval_id,actor_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::text::numeric,$13,$14,$15,$16,$17,$18)")
            .bind(tenant)
            .bind(act.id)
            .bind(act.budget_id)
            .bind(act.revision_id)
            .bind(act.action)
            .bind(act.revision_version)
            .bind(act.review_hash)
            .bind(act.sections)
            .bind(act.reason)
            .bind(act.grant.map(|g| g.0))
            .bind(act.grant.map(|g| g.1))
            .bind(act.total)
            .bind(act.required_approvals)
            .bind(act.policy_version)
            .bind(act.snapshot.map(|s| s.0))
            .bind(act.snapshot.map(|s| s.1))
            .bind(act.approval_id)
            .bind(act.actor)
            .execute(&mut *self.tx)
            .await)
    }

    /// Muda a situação da revisão na versão vista; só a situação, a versão e o autor.
    pub async fn budget_revision_transition(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        expected: i64,
        state: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_revisions SET state=$4,version=version+1,updated_by=$5 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(revision).bind(expected).bind(state).bind(actor).execute(&mut *self.tx).await)
    }
}
