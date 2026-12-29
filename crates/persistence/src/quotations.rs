//! Cotações privadas e seleção de fornecedores (issue 22; migração 0040; decisão 0020).
//! A aplicação autoriza, calcula o quadro e confere a prévia; o banco repete autoria,
//! vínculo, situação, prazo, fotografia dos itens, cálculo das linhas, valores de
//! equalização, segregação e alçada. Quem responde por fornecedor só alcança, pelas
//! políticas do banco, o próprio convite e as próprias propostas.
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
            Some("23514" | "42501" | "23503" | "23502" | "22P02") => Ok(Saved::Refused),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredQuotation {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub variation_id: Uuid,
    pub revision_id: Uuid,
    pub revision_sequence: i32,
    pub scope_hash: String,
    pub round: i32,
    pub previous_id: Option<Uuid>,
    pub round_reason: Option<String>,
    pub title: String,
    pub criteria: String,
    pub requested_days: Option<i32>,
    pub hide_internal_prices: bool,
    pub state: String,
    pub deadline_at: Option<DateTime<Utc>>,
    pub opened_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub comparison_hash: Option<String>,
    pub comparison_by: Option<Uuid>,
    pub comparison_at: Option<DateTime<Utc>>,
    pub cancel_reason: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

const REQUEST_COLUMNS: &str = "id,budget_id,variation_id,revision_id,revision_sequence,scope_hash,round,previous_id,round_reason,title,criteria,requested_days,hide_internal_prices,state,deadline_at,opened_at,closed_at,comparison_hash,comparison_by,comparison_at,cancel_reason,version,created_by,created_at";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredQuotationItem {
    pub id: Uuid,
    pub item_key: Uuid,
    pub budget_item_id: Uuid,
    pub position: i32,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredInvitation {
    pub id: Uuid,
    pub request_id: Uuid,
    pub supplier_party_id: Uuid,
    pub supplier_name: String,
    pub responder_id: Uuid,
    pub responder_email: String,
    pub state: String,
    pub state_reason: Option<String>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredProposal {
    pub id: Uuid,
    pub invitation_id: Uuid,
    pub request_id: Uuid,
    pub number: i32,
    pub source: String,
    pub state: String,
    pub valid_until: String,
    pub execution_days: i32,
    pub payment_terms: String,
    pub exclusions: String,
    pub declared_total: Option<String>,
    pub computed_total: String,
    pub submitted_by: Uuid,
    pub submitted_at: DateTime<Utc>,
}

const PROPOSAL_COLUMNS: &str = "p.id,p.invitation_id,p.request_id,p.number,p.source,p.state,p.valid_until::text AS valid_until,p.execution_days,p.payment_terms,p.exclusions,p.declared_total::text AS declared_total,p.computed_total::text AS computed_total,p.submitted_by,p.submitted_at";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredLine {
    pub proposal_id: Uuid,
    pub item_id: Uuid,
    pub status: String,
    pub unit_price: Option<String>,
    pub line_total: Option<String>,
    pub note: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredProposalDocument {
    pub proposal_id: Uuid,
    pub document_id: Uuid,
    pub title: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredEqualization {
    pub id: Uuid,
    pub proposal_id: Uuid,
    pub item_id: Uuid,
    pub method: String,
    pub amount: String,
    pub reason: String,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDecision {
    pub id: Uuid,
    pub request_id: Uuid,
    pub proposal_id: Uuid,
    pub comparison_hash: String,
    pub amount: String,
    pub criteria: Vec<String>,
    pub reasons: String,
    pub not_lowest_reason: String,
    pub single_reason: String,
    pub state: String,
    pub proposed_by: Uuid,
    pub proposed_email: String,
    pub proposed_at: DateTime<Utc>,
    pub decided_by: Option<Uuid>,
    pub decided_email: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decision_reason: Option<String>,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSupplier {
    pub id: Uuid,
    pub name: String,
}

/// Solicitação nova, em preparação.
#[derive(Clone, Debug)]
pub struct NewQuotation<'a> {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub variation_id: Uuid,
    pub revision_id: Uuid,
    pub revision_sequence: i32,
    pub scope_hash: &'a str,
    pub round: i32,
    pub previous_id: Option<Uuid>,
    pub round_reason: Option<&'a str>,
    pub title: &'a str,
    pub criteria: &'a str,
    pub requested_days: Option<i32>,
    pub hide_internal_prices: bool,
    pub actor: Uuid,
}

/// Item da fotografia, com o preço interno guardado à parte.
#[derive(Clone, Debug)]
pub struct NewItem<'a> {
    pub id: Uuid,
    pub item_key: Uuid,
    pub budget_item_id: Uuid,
    pub position: i32,
    pub code: &'a str,
    pub description: &'a str,
    pub unit: &'a str,
    pub quantity: &'a str,
    pub internal_unit_price: &'a str,
}

/// Proposta enviada: cabeçalho, linhas e documentos entram juntos.
#[derive(Clone, Debug)]
pub struct NewProposal<'a> {
    pub id: Uuid,
    pub invitation_id: Uuid,
    pub request_id: Uuid,
    pub budget_id: Uuid,
    pub number: i32,
    pub source: &'a str,
    pub valid_until: &'a str,
    pub execution_days: i32,
    pub payment_terms: &'a str,
    pub exclusions: &'a str,
    pub declared_total: Option<&'a str>,
    pub computed_total: &'a str,
    pub actor: Uuid,
}

#[derive(Clone, Debug)]
pub struct NewLine<'a> {
    pub item_id: Uuid,
    pub status: &'a str,
    pub unit_price: Option<&'a str>,
    pub line_total: Option<&'a str>,
    pub note: &'a str,
}

/// Mudança da solicitação a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum RequestChange<'a> {
    Draft {
        title: &'a str,
        criteria: &'a str,
        requested_days: Option<i32>,
        hide_internal_prices: bool,
    },
    Open(DateTime<Utc>),
    Extend(DateTime<Utc>),
    Close,
    Confirm(&'a str),
    Supersede,
    Cancel(&'a str),
}

impl AuthTransaction {
    /// Fornecedores ativos da empresa, para o convite.
    pub async fn quotation_suppliers(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredSupplier>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name FROM canteiro.parties WHERE tenant_id=$1 AND is_supplier AND status='active' ORDER BY name, id LIMIT 500")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quotation_supplier(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredSupplier>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name FROM canteiro.parties WHERE tenant_id=$1 AND id=$2 AND is_supplier AND status='active'")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    /// Pessoa ativa da empresa pelo e-mail, com o papel na empresa.
    pub async fn quotation_member(
        &mut self,
        tenant: Uuid,
        email: &str,
    ) -> Result<Option<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT m.user_id,m.role FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 AND u.email=lower($2) AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())")
            .bind(tenant).bind(email).fetch_optional(&mut *self.tx).await?)
    }

    /// Vínculo não revogado da pessoa no orçamento (vigente ou futuro).
    pub async fn quotation_has_grant(
        &mut self,
        tenant: Uuid,
        user: Uuid,
        budget: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM canteiro.access_grants WHERE tenant_id=$1 AND user_id=$2 AND scope_id=$3 AND revoked_at IS NULL)")
            .bind(tenant).bind(user).bind(budget).fetch_one(&mut *self.tx).await?)
    }

    /// Gestor ativo do orçamento (o gestor também lê o orçamento).
    pub async fn quotation_budget_manager(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
        user: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM canteiro.budget_managers WHERE tenant_id=$1 AND budget_id=$2 AND user_id=$3 AND inactivated_at IS NULL)")
            .bind(tenant).bind(budget).bind(user).fetch_one(&mut *self.tx).await?)
    }

    pub async fn quotation_requests(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<Vec<StoredQuotation>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {REQUEST_COLUMNS} FROM canteiro.quotation_requests WHERE tenant_id=$1 AND budget_id=$2 ORDER BY created_at DESC, id LIMIT 200")))
            .bind(tenant).bind(budget).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quotation_request(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredQuotation>, AuthStoreError> {
        let sql = format!(
            "SELECT {REQUEST_COLUMNS} FROM canteiro.quotation_requests WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Resumo do escopo vigente da revisão (o mesmo do banco).
    /// Conteúdo do escopo da cotação sem os identificadores dos serviços: o retrato gravado
    /// (`revision` nulo) ou os serviços da revisão que sucedem os cotados (revisão 022-fix,
    /// I-4; 0046).
    pub async fn quotation_scope_signature(
        &mut self,
        tenant: Uuid,
        request: Uuid,
        revision: Option<Uuid>,
    ) -> Result<Option<String>, AuthStoreError> {
        // Nulo quando a revisão não tem serviço que suceda os cotados (0048).
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_scope_signature($1,$2,$3)")
                .bind(tenant)
                .bind(request)
                .bind(revision)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn quotation_scope_hash(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<String, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_scope_hash($1,$2)")
                .bind(tenant)
                .bind(revision)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// O escopo da cotação foi revisto desde a criação.
    pub async fn quotation_stale(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT canteiro.quotation_stale($1,$2)")
            .bind(tenant)
            .bind(request)
            .fetch_one(&mut *self.tx)
            .await?)
    }

    /// A revisão de origem da cotação não voltou para conferência nem foi desaprovada
    /// depois da criação da cotação (revisão 025-fix, I-1; 0050). Falso para quem não
    /// conduz nem aprova a cotação.
    pub async fn quotation_request_origin_intact(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_request_origin_intact($1,$2)")
                .bind(tenant)
                .bind(request)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// A revisão é origem de cotação em andamento ou de escolha pendente ou aprovada
    /// (revisão 025-fix, I-1; 0050). Falso para quem não confere nem aprova o orçamento.
    pub async fn budget_revision_quoted(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
        revision: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.budget_revision_quoted($1,$2,$3)")
                .bind(tenant)
                .bind(budget)
                .bind(revision)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Propostas lacradas (antes do encerramento): só quem enviou, a versão e quando, sem
    /// conteúdo (revisão 022, B1). O banco só devolve a quem conduz ou aprova.
    pub async fn quotation_receipts(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredProposal>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT r.id,r.invitation_id,$2::uuid AS request_id,r.number,r.source,r.state,''::text AS valid_until,0::integer AS execution_days,''::text AS payment_terms,''::text AS exclusions,NULL::text AS declared_total,'0'::text AS computed_total,r.submitted_by,r.submitted_at FROM canteiro.quotation_receipts($2) r WHERE $1::uuid IS NOT NULL")
            .bind(tenant)
            .bind(request)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Há convidado sem resposta, contando convite retirado depois da abertura (I1).
    pub async fn quotation_unanswered(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_unanswered($1,$2)")
                .bind(tenant)
                .bind(request)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Quem respondeu por fornecedor numa cotação que ainda vale não vira administrador
    /// (revisão 023-fix, I-B; migração 0046). Responde só ao administrador da sessão.
    pub async fn quotation_responder_admin_block(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_responder_admin_block($1,$2)")
                .bind(tenant)
                .bind(user)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Serviços da revisão que sucedem os cotados, com a chave do item na cotação
    /// (revisão 023-fix, m2; migração 0046).
    pub async fn quotation_successors(
        &mut self,
        tenant: Uuid,
        request: Uuid,
        revision: Uuid,
    ) -> Result<Vec<(Uuid, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT budget_item_id, item_key FROM canteiro.quotation_successors($1,$2,$3)",
        )
        .bind(tenant)
        .bind(request)
        .bind(revision)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Pessoa que responde por fornecedor em cotação viva (revisão 022, I4).
    pub async fn quotation_responder_live(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_responder_live($1,$2)")
                .bind(tenant)
                .bind(user)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Quem criou a cotação, equalizou, confirmou a comparação ou propôs a escolha (I3).
    pub async fn quotation_involved(
        &mut self,
        tenant: Uuid,
        request: Uuid,
        proposer: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT unnest(canteiro.quotation_involved($1,$2,$3))")
                .bind(tenant)
                .bind(request)
                .bind(proposer)
                .fetch_all(&mut *self.tx)
                .await?,
        )
    }

    /// Data de hoje no fuso de São Paulo, pelo relógio do banco.
    pub async fn quotation_today(&mut self) -> Result<String, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.quotation_today()::text")
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn quotation_insert(
        &mut self,
        tenant: Uuid,
        q: &NewQuotation<'_>,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quotation_requests(tenant_id,id,budget_id,variation_id,revision_id,revision_sequence,scope_hash,round,previous_id,round_reason,title,criteria,requested_days,hide_internal_prices,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$15)")
            .bind(tenant).bind(q.id).bind(q.budget_id).bind(q.variation_id).bind(q.revision_id)
            .bind(q.revision_sequence).bind(q.scope_hash).bind(q.round).bind(q.previous_id)
            .bind(q.round_reason).bind(q.title).bind(q.criteria).bind(q.requested_days)
            .bind(q.hide_internal_prices).bind(q.actor)
            .execute(&mut *self.tx).await)
    }

    /// Itens e preços internos, na mesma transação da solicitação em preparação.
    pub async fn quotation_items_insert(
        &mut self,
        tenant: Uuid,
        request: Uuid,
        budget: Uuid,
        items: &[NewItem<'_>],
    ) -> Result<Saved, AuthStoreError> {
        for i in items {
            let result = saved(sqlx::query("INSERT INTO canteiro.quotation_items(tenant_id,id,request_id,budget_id,item_key,budget_item_id,position,code,description,unit,quantity) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::numeric)")
                .bind(tenant).bind(i.id).bind(request).bind(budget).bind(i.item_key).bind(i.budget_item_id)
                .bind(i.position).bind(i.code).bind(i.description).bind(i.unit).bind(i.quantity)
                .execute(&mut *self.tx).await)?;
            if result != Saved::Done {
                return Ok(result);
            }
            let result = saved(sqlx::query("INSERT INTO canteiro.quotation_item_prices(tenant_id,item_id,request_id,budget_id,internal_unit_price) VALUES($1,$2,$3,$4,$5::numeric)")
                .bind(tenant).bind(i.id).bind(request).bind(budget).bind(i.internal_unit_price)
                .execute(&mut *self.tx).await)?;
            if result != Saved::Done {
                return Ok(result);
            }
        }
        Ok(Saved::Done)
    }

    pub async fn quotation_items(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredQuotationItem>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,item_key,budget_item_id,position,code,description,unit,quantity::text AS quantity FROM canteiro.quotation_items WHERE tenant_id=$1 AND request_id=$2 ORDER BY position")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    /// Preços internos que a pessoa alcança (o banco decide).
    pub async fn quotation_item_prices(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT item_id,internal_unit_price::text FROM canteiro.quotation_item_prices WHERE tenant_id=$1 AND request_id=$2")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quotation_change(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        change: &RequestChange<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        const BASE: &str = "UPDATE canteiro.quotation_requests SET version=version+1,updated_by=$4";
        const WHERE: &str = " WHERE tenant_id=$1 AND id=$2 AND version=$3";
        let q = match change {
            RequestChange::Draft {
                title,
                criteria,
                requested_days,
                hide_internal_prices,
            } => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},title=$5,criteria=$6,requested_days=$7,hide_internal_prices=$8{WHERE} AND state='draft'")))
                .bind(tenant).bind(id).bind(expected).bind(actor)
                .bind(*title).bind(*criteria).bind(*requested_days).bind(*hide_internal_prices),
            RequestChange::Open(deadline) => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},state='open',deadline_at=$5,opened_at=clock_timestamp(){WHERE} AND state='draft'")))
                .bind(tenant).bind(id).bind(expected).bind(actor).bind(*deadline),
            RequestChange::Extend(deadline) => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},deadline_at=$5{WHERE} AND state='open'")))
                .bind(tenant).bind(id).bind(expected).bind(actor).bind(*deadline),
            RequestChange::Close => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},state='closed',closed_at=clock_timestamp(){WHERE} AND state='open'")))
                .bind(tenant).bind(id).bind(expected).bind(actor),
            RequestChange::Confirm(hash) => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},comparison_hash=$5,comparison_by=$4,comparison_at=clock_timestamp(){WHERE} AND state='closed' AND comparison_hash IS NULL")))
                .bind(tenant).bind(id).bind(expected).bind(actor).bind(*hash),
            RequestChange::Supersede => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},state='superseded'{WHERE} AND state IN ('open','closed')")))
                .bind(tenant).bind(id).bind(expected).bind(actor),
            RequestChange::Cancel(reason) => sqlx::query(sqlx::AssertSqlSafe(format!("{BASE},state='cancelled',cancel_reason=$5{WHERE} AND state IN ('draft','open','closed')")))
                .bind(tenant).bind(id).bind(expected).bind(actor).bind(*reason),
        };
        saved(q.execute(&mut *self.tx).await)
    }

    pub async fn quotation_invitations(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredInvitation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT i.id,i.request_id,i.supplier_party_id,p.name AS supplier_name,i.responder_id,u.email AS responder_email,i.state,i.state_reason,i.version FROM canteiro.quotation_invitations i JOIN canteiro.parties p ON p.tenant_id=i.tenant_id AND p.id=i.supplier_party_id JOIN canteiro_auth.users u ON u.id=i.responder_id WHERE i.tenant_id=$1 AND i.request_id=$2 ORDER BY p.name, i.id")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    /// Convites da pessoa que responde por fornecedor, em todas as cotações que alcança.
    pub async fn quotation_own_invitations(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
    ) -> Result<Vec<StoredInvitation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT i.id,i.request_id,i.supplier_party_id,p.name AS supplier_name,i.responder_id,u.email AS responder_email,i.state,i.state_reason,i.version FROM canteiro.quotation_invitations i JOIN canteiro.quotation_requests q ON q.tenant_id=i.tenant_id AND q.id=i.request_id JOIN canteiro.parties p ON p.tenant_id=i.tenant_id AND p.id=i.supplier_party_id JOIN canteiro_auth.users u ON u.id=i.responder_id WHERE i.tenant_id=$1 AND i.responder_id=$2 AND i.state<>'withdrawn' AND q.state IN ('open','closed','superseded','cancelled') ORDER BY q.created_at DESC, i.id LIMIT 200")
            .bind(tenant).bind(actor).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quotation_invitation(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredInvitation>, AuthStoreError> {
        let sql = format!(
            "SELECT i.id,i.request_id,i.supplier_party_id,p.name AS supplier_name,i.responder_id,u.email AS responder_email,i.state,i.state_reason,i.version FROM canteiro.quotation_invitations i JOIN canteiro.parties p ON p.tenant_id=i.tenant_id AND p.id=i.supplier_party_id JOIN canteiro_auth.users u ON u.id=i.responder_id WHERE i.tenant_id=$1 AND i.id=$2{}",
            if lock { " FOR UPDATE OF i" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quotation_invitation_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        request: Uuid,
        budget: Uuid,
        supplier: Uuid,
        responder: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        // Ponto de salvamento: a nova rodada pula o convite recusado (por exemplo, de quem
        // virou administrador) sem abortar a transação inteira.
        sqlx::query("SAVEPOINT quotation_invitation")
            .execute(&mut *self.tx)
            .await?;
        let result = saved(sqlx::query("INSERT INTO canteiro.quotation_invitations(tenant_id,id,request_id,budget_id,supplier_party_id,responder_id,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$7)")
            .bind(tenant).bind(id).bind(request).bind(budget).bind(supplier).bind(responder).bind(actor)
            .execute(&mut *self.tx).await)?;
        let end = if result == Saved::Done {
            "RELEASE SAVEPOINT quotation_invitation"
        } else {
            "ROLLBACK TO SAVEPOINT quotation_invitation"
        };
        sqlx::query(end).execute(&mut *self.tx).await?;
        Ok(result)
    }

    pub async fn quotation_invitation_state(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        state: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quotation_invitations SET state=$4,state_reason=$5,version=version+1,updated_by=$6 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='invited'")
            .bind(tenant).bind(id).bind(expected).bind(state).bind(reason).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Propostas da solicitação que a pessoa alcança (todas, para quem conduz ou aprova;
    /// só as do próprio convite, para quem responde por fornecedor).
    pub async fn quotation_proposals(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredProposal>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PROPOSAL_COLUMNS} FROM canteiro.quotation_proposals p WHERE p.tenant_id=$1 AND p.request_id=$2 ORDER BY p.invitation_id, p.number"))).bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quotation_lines(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredLine>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT proposal_id,item_id,status,unit_price::text AS unit_price,line_total::text AS line_total,note FROM canteiro.quotation_proposal_lines WHERE tenant_id=$1 AND request_id=$2")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    pub async fn quotation_proposal_documents(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredProposalDocument>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT x.proposal_id,x.document_id,d.title FROM canteiro.quotation_proposal_documents x JOIN canteiro.quotation_proposals p ON p.tenant_id=x.tenant_id AND p.id=x.proposal_id JOIN canteiro.documents d ON d.tenant_id=x.tenant_id AND d.id=x.document_id WHERE x.tenant_id=$1 AND p.request_id=$2 ORDER BY d.title, d.id")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    /// Documento da categoria Proposta de fornecedor, ativo, no orçamento.
    pub async fn quotation_document(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
        document: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM canteiro.documents WHERE tenant_id=$1 AND id=$3 AND scope_id=$2 AND category='proposta' AND status='active')")
            .bind(tenant).bind(budget).bind(document).fetch_one(&mut *self.tx).await?)
    }

    /// Grava a proposta inteira. A versão anterior vigente do mesmo convite, se houver,
    /// passa a substituída antes, na mesma transação; a conferência de completude do
    /// banco roda antes de devolver.
    pub async fn quotation_proposal_insert(
        &mut self,
        tenant: Uuid,
        p: &NewProposal<'_>,
        previous: Option<Uuid>,
        lines: &[NewLine<'_>],
        documents: &[Uuid],
    ) -> Result<Saved, AuthStoreError> {
        if let Some(old) = previous {
            let r = saved(sqlx::query("UPDATE canteiro.quotation_proposals SET state='superseded',state_by=$3 WHERE tenant_id=$1 AND id=$2 AND state='submitted'")
                .bind(tenant).bind(old).bind(p.actor).execute(&mut *self.tx).await)?;
            if r != Saved::Done {
                return Ok(r);
            }
        }
        let r = saved(sqlx::query("INSERT INTO canteiro.quotation_proposals(tenant_id,id,invitation_id,request_id,budget_id,number,source,valid_until,execution_days,payment_terms,exclusions,declared_total,computed_total,submitted_by,submitted_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8::date,$9,$10,$11,$12::numeric,$13::numeric,$14,now())")
            .bind(tenant).bind(p.id).bind(p.invitation_id).bind(p.request_id).bind(p.budget_id)
            .bind(p.number).bind(p.source).bind(p.valid_until).bind(p.execution_days)
            .bind(p.payment_terms).bind(p.exclusions).bind(p.declared_total).bind(p.computed_total)
            .bind(p.actor).execute(&mut *self.tx).await)?;
        if r != Saved::Done {
            return Ok(r);
        }
        for l in lines {
            let r = saved(sqlx::query("INSERT INTO canteiro.quotation_proposal_lines(tenant_id,proposal_id,item_id,request_id,budget_id,status,unit_price,line_total,note) VALUES($1,$2,$3,$4,$5,$6,$7::numeric,$8::numeric,$9)")
                .bind(tenant).bind(p.id).bind(l.item_id).bind(p.request_id).bind(p.budget_id)
                .bind(l.status).bind(l.unit_price).bind(l.line_total).bind(l.note)
                .execute(&mut *self.tx).await)?;
            if r != Saved::Done {
                return Ok(r);
            }
        }
        for d in documents {
            let r = saved(sqlx::query("INSERT INTO canteiro.quotation_proposal_documents(tenant_id,proposal_id,document_id,budget_id) VALUES($1,$2,$3,$4)")
                .bind(tenant).bind(p.id).bind(*d).bind(p.budget_id).execute(&mut *self.tx).await)?;
            if r != Saved::Done {
                return Ok(r);
            }
        }
        saved(
            sqlx::query("SET CONSTRAINTS canteiro.check_quotation_proposal IMMEDIATE")
                .execute(&mut *self.tx)
                .await,
        )
        .map(|s| if s == Saved::Stale { Saved::Done } else { s })
    }

    /// Retira a proposta vigente (só quem responde pelo fornecedor, antes do prazo).
    pub async fn quotation_proposal_withdraw(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quotation_proposals SET state='withdrawn',state_by=$3 WHERE tenant_id=$1 AND id=$2 AND state='submitted'")
            .bind(tenant).bind(id).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn quotation_equalizations(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredEqualization>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,proposal_id,item_id,method,amount::text AS amount,reason,created_by,created_at FROM canteiro.quotation_equalizations WHERE tenant_id=$1 AND request_id=$2 AND superseded_at IS NULL")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    /// Substitui a equalização ativa do item (se houver) e grava a nova.
    #[allow(clippy::too_many_arguments)]
    pub async fn quotation_equalize(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        request: Uuid,
        budget: Uuid,
        proposal: Uuid,
        item: Uuid,
        method: &str,
        amount: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let r = saved(sqlx::query("UPDATE canteiro.quotation_equalizations SET superseded_by=$4 WHERE tenant_id=$1 AND proposal_id=$2 AND item_id=$3 AND superseded_at IS NULL")
            .bind(tenant).bind(proposal).bind(item).bind(actor)
            .execute(&mut *self.tx).await)?;
        if matches!(r, Saved::Refused | Saved::Duplicate) {
            return Ok(r);
        }
        saved(sqlx::query("INSERT INTO canteiro.quotation_equalizations(tenant_id,id,request_id,budget_id,proposal_id,item_id,method,amount,reason,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8::numeric,$9,$10)")
            .bind(tenant).bind(id).bind(request).bind(budget).bind(proposal).bind(item)
            .bind(method).bind(amount).bind(reason).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn quotation_decisions(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<StoredDecision>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id,d.request_id,d.proposal_id,d.comparison_hash,d.amount::text AS amount,d.criteria,d.reasons,d.not_lowest_reason,d.single_reason,d.state,d.proposed_by,p.email AS proposed_email,d.proposed_at,d.decided_by,x.email AS decided_email,d.decided_at,d.decision_reason,d.version FROM canteiro.quotation_decisions d JOIN canteiro_auth.users p ON p.id=d.proposed_by LEFT JOIN canteiro_auth.users x ON x.id=d.decided_by WHERE d.tenant_id=$1 AND d.request_id=$2 ORDER BY d.proposed_at, d.id")
            .bind(tenant).bind(request).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn quotation_decision_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        request: Uuid,
        budget: Uuid,
        proposal: Uuid,
        comparison_hash: &str,
        amount: &str,
        criteria: &[String],
        reasons: &str,
        not_lowest_reason: &str,
        single_reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.quotation_decisions(tenant_id,id,request_id,budget_id,proposal_id,comparison_hash,amount,criteria,reasons,not_lowest_reason,single_reason,proposed_by) VALUES($1,$2,$3,$4,$5,$6,$7::numeric,$8,$9,$10,$11,$12)")
            .bind(tenant).bind(id).bind(request).bind(budget).bind(proposal).bind(comparison_hash)
            .bind(amount).bind(criteria).bind(reasons).bind(not_lowest_reason).bind(single_reason).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Aprova, recusa ou anula a decisão a partir da versão esperada.
    #[allow(clippy::too_many_arguments)]
    pub async fn quotation_decision_set(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        state: &str,
        reason: Option<&str>,
        grant: Option<(Uuid, i64)>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.quotation_decisions SET state=$4,decision_reason=$5,decision_grant_id=$6,decision_grant_version=$7,decided_by=$8,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(state).bind(reason)
            .bind(grant.map(|g| g.0)).bind(grant.map(|g| g.1)).bind(actor)
            .execute(&mut *self.tx).await)
    }
}
