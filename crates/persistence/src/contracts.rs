//! Contratos privados (issue 23; migração 0042; decisão 0021). A aplicação autoriza, calcula
//! e confere a prévia; o banco repete autoria, gestão, estado, bloqueio da capa, prontidão,
//! alçada e segregação da formalização, e só deixa ler quem tem Consultar no contrato.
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
pub struct StoredContract {
    pub id: Uuid,
    pub code: String,
    pub state: String,
    pub perspective: String,
    pub kind: String,
    pub regime: String,
    pub object: String,
    pub external_reference: Option<String>,
    pub counterparty_id: Option<Uuid>,
    pub proposal_date: Option<String>,
    pub signature_date: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub execution_start: Option<String>,
    pub term_quantity: Option<i32>,
    pub term_unit: Option<String>,
    pub execution_end: Option<String>,
    pub term_days: Option<i32>,
    pub declared_value: Option<String>,
    pub readjust_kind: Option<String>,
    pub readjust_index: Option<String>,
    pub readjust_base_date: Option<String>,
    pub readjust_months: Option<i32>,
    pub calendar_policy: Option<String>,
    pub retention_percent: Option<String>,
    pub retention_basis: Option<String>,
    pub maintenance_limit: Option<String>,
    pub deliverables: Option<String>,
    pub fee_percent: Option<String>,
    pub fee_base_contract_id: Option<Uuid>,
    pub document_id: Option<Uuid>,
    pub document_version_id: Option<Uuid>,
    pub execution_status: Option<String>,
    pub submitted_by: Option<Uuid>,
    pub return_reason: Option<String>,
    pub discard_reason: Option<String>,
    pub formalized_by: Option<Uuid>,
    pub formalized_at: Option<DateTime<Utc>>,
    pub version: i64,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

const COLUMNS: &str = "id,code,state,perspective,kind,regime,object,external_reference,counterparty_id,proposal_date::text AS proposal_date,signature_date::text AS signature_date,valid_from::text AS valid_from,valid_to::text AS valid_to,execution_start::text AS execution_start,term_quantity,term_unit,execution_end::text AS execution_end,term_days,declared_value::text AS declared_value,readjust_kind,readjust_index,readjust_base_date::text AS readjust_base_date,readjust_months,calendar_policy,retention_percent::text AS retention_percent,retention_basis,maintenance_limit::text AS maintenance_limit,deliverables,fee_percent::text AS fee_percent,fee_base_contract_id,document_id,document_version_id,execution_status,submitted_by,return_reason,discard_reason,formalized_by,formalized_at,version,created_by,created_at";

/// Campos da capa gravados no rascunho. Datas no formato AAAA-MM-DD e decimais em texto.
#[derive(Clone, Debug, Default)]
pub struct ContractCover {
    pub perspective: String,
    pub kind: String,
    pub regime: String,
    pub object: String,
    pub external_reference: Option<String>,
    pub counterparty_id: Option<Uuid>,
    pub proposal_date: Option<String>,
    pub signature_date: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub execution_start: Option<String>,
    pub term_quantity: Option<i32>,
    pub term_unit: Option<String>,
    pub execution_end: Option<String>,
    pub term_days: Option<i32>,
    pub declared_value: Option<String>,
    pub readjust_kind: Option<String>,
    pub readjust_index: Option<String>,
    pub readjust_base_date: Option<String>,
    pub readjust_months: Option<i32>,
    pub calendar_policy: Option<String>,
    pub retention_percent: Option<String>,
    pub retention_basis: Option<String>,
    pub maintenance_limit: Option<String>,
    pub deliverables: Option<String>,
    pub fee_percent: Option<String>,
    pub fee_base_contract_id: Option<Uuid>,
    pub document: Option<(Uuid, Uuid, Vec<u8>)>,
}

/// Mudança do contrato a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum ContractChange<'a> {
    Cover(&'a ContractCover),
    Submit,
    Return(&'a str),
    Discard(&'a str),
    Formalize {
        grant: Uuid,
        grant_version: i64,
    },
    Status(&'a str),
    /// Só avança a versão (obras do rascunho).
    Touch,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredContractManager {
    pub user_id: Uuid,
    pub email: String,
    pub added_at: DateTime<Utc>,
    pub inactivated_at: Option<DateTime<Utc>>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredContractWork {
    pub id: Uuid,
    pub work_id: Uuid,
    pub work_name: String,
    pub budget_id: Uuid,
    pub budget_name: String,
    pub base_kind: String,
    pub base_id: Uuid,
    pub base_amount: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredStatusEvent {
    pub id: Uuid,
    pub sequence: i32,
    pub kind: String,
    pub from_state: String,
    pub to_state: String,
    pub resume_to: Option<String>,
    pub effective_on: String,
    pub justification: String,
    pub corrects_id: Option<Uuid>,
    pub actor_id: Uuid,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Clone, Debug)]
pub struct NewStatusEvent<'a> {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub sequence: i32,
    pub kind: &'a str,
    pub from_state: &'a str,
    pub to_state: &'a str,
    pub resume_to: Option<&'a str>,
    pub effective_on: &'a str,
    pub justification: &'a str,
    pub corrects_id: Option<Uuid>,
    pub actor: Uuid,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredContractParty {
    pub id: Uuid,
    pub kind: String,
    pub tax_id: String,
    pub name: String,
    pub email: Option<String>,
    pub is_client: bool,
    pub is_supplier: bool,
    pub status: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredBaseOption {
    pub budget_id: Uuid,
    pub work_id: Uuid,
    pub base_kind: String,
    pub base_id: Uuid,
    pub amount: String,
    pub ordinal: i32,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredContractDocument {
    pub id: Uuid,
    pub title: String,
    pub version_id: Uuid,
    pub number: i32,
    pub sha256: Vec<u8>,
    pub signed: bool,
}

impl AuthTransaction {
    /// Contratos que a pessoa da transação lê (o banco filtra pela consulta no contrato).
    pub async fn contracts(&mut self, tenant: Uuid) -> Result<Vec<StoredContract>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COLUMNS} FROM canteiro.contracts WHERE tenant_id=$1 ORDER BY year DESC, sequence DESC LIMIT 500")))
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredContract>, AuthStoreError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM canteiro.contracts WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Rascunho novo; o banco atribui o código.
    pub async fn contract_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        cover: &ContractCover,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contracts(tenant_id,id,perspective,kind,regime,object,external_reference,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$8)")
            .bind(tenant).bind(id).bind(&cover.perspective).bind(&cover.kind).bind(&cover.regime)
            .bind(&cover.object).bind(&cover.external_reference).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        change: &ContractChange<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let head = "UPDATE canteiro.contracts SET version=version+1, updated_by=$4";
        let tail = "WHERE tenant_id=$1 AND id=$2 AND version=$3";
        let q = |extra: &str| format!("{head}, {extra} {tail}");
        let result = match change {
            ContractChange::Cover(c) => {
                let (doc, ver, sha) = match &c.document {
                    Some((d, v, s)) => (Some(*d), Some(*v), Some(s.clone())),
                    None => (None, None, None),
                };
                sqlx::query(sqlx::AssertSqlSafe(q("perspective=$5,kind=$6,regime=$7,object=$8,external_reference=$9,counterparty_id=$10,proposal_date=$11::date,signature_date=$12::date,valid_from=$13::date,valid_to=$14::date,execution_start=$15::date,term_quantity=$16,term_unit=$17,execution_end=$18::date,term_days=$19,declared_value=$20::numeric,readjust_kind=$21,readjust_index=$22,readjust_base_date=$23::date,readjust_months=$24,calendar_policy=$25,retention_percent=$26::numeric,retention_basis=$27,maintenance_limit=$28::numeric,deliverables=$29,fee_percent=$30::numeric,fee_base_contract_id=$31,document_id=$32,document_version_id=$33,document_sha256=$34")))
                    .bind(tenant).bind(id).bind(expected).bind(actor)
                    .bind(&c.perspective).bind(&c.kind).bind(&c.regime).bind(&c.object).bind(&c.external_reference)
                    .bind(c.counterparty_id).bind(&c.proposal_date).bind(&c.signature_date).bind(&c.valid_from)
                    .bind(&c.valid_to).bind(&c.execution_start).bind(c.term_quantity).bind(&c.term_unit)
                    .bind(&c.execution_end).bind(c.term_days).bind(&c.declared_value).bind(&c.readjust_kind)
                    .bind(&c.readjust_index).bind(&c.readjust_base_date).bind(c.readjust_months)
                    .bind(&c.calendar_policy).bind(&c.retention_percent).bind(&c.retention_basis)
                    .bind(&c.maintenance_limit).bind(&c.deliverables).bind(&c.fee_percent)
                    .bind(c.fee_base_contract_id).bind(doc).bind(ver).bind(sha)
                    .execute(&mut *self.tx).await
            }
            ContractChange::Submit => {
                sqlx::query(sqlx::AssertSqlSafe(q("state='submitted', submitted_by=$4")))
                    .bind(tenant).bind(id).bind(expected).bind(actor)
                    .execute(&mut *self.tx).await
            }
            ContractChange::Return(reason) => {
                sqlx::query(sqlx::AssertSqlSafe(q("state='draft', return_reason=$5")))
                    .bind(tenant).bind(id).bind(expected).bind(actor).bind(*reason)
                    .execute(&mut *self.tx).await
            }
            ContractChange::Discard(reason) => {
                sqlx::query(sqlx::AssertSqlSafe(q("state='discarded', discard_reason=$5")))
                    .bind(tenant).bind(id).bind(expected).bind(actor).bind(*reason)
                    .execute(&mut *self.tx).await
            }
            ContractChange::Formalize { grant, grant_version } => {
                sqlx::query(sqlx::AssertSqlSafe(q("state='formalized', execution_status='not_started', formalized_by=$4, formalization_grant_id=$5, formalization_grant_version=$6")))
                    .bind(tenant).bind(id).bind(expected).bind(actor).bind(*grant).bind(*grant_version)
                    .execute(&mut *self.tx).await
            }
            ContractChange::Touch => {
                sqlx::query(sqlx::AssertSqlSafe(format!("{head} {tail}")))
                    .bind(tenant).bind(id).bind(expected).bind(actor)
                    .execute(&mut *self.tx).await
            }
            ContractChange::Status(state) => {
                sqlx::query(sqlx::AssertSqlSafe(q("execution_status=$5")))
                    .bind(tenant).bind(id).bind(expected).bind(actor).bind(*state)
                    .execute(&mut *self.tx).await
            }
        };
        saved(result)
    }

    pub async fn contract_managers(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredContractManager>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT g.user_id, u.email, g.added_at, g.inactivated_at, g.reason FROM canteiro.contract_managers g JOIN canteiro_auth.users u ON u.id=g.user_id WHERE g.tenant_id=$1 AND g.contract_id=$2 ORDER BY g.added_at, g.user_id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_manager_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        user: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_managers(tenant_id,contract_id,user_id,added_by) VALUES($1,$2,$3,$4)")
            .bind(tenant).bind(contract).bind(user).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_manager_inactivate(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        user: Uuid,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.contract_managers SET inactivated_by=$4, inactivated_at=clock_timestamp(), reason=$5 WHERE tenant_id=$1 AND contract_id=$2 AND user_id=$3 AND inactivated_at IS NULL")
            .bind(tenant).bind(contract).bind(user).bind(actor).bind(reason)
            .execute(&mut *self.tx).await)
    }

    /// Pessoa ativa da empresa pelo e-mail.
    pub async fn contract_member(
        &mut self,
        tenant: Uuid,
        email: &str,
    ) -> Result<Option<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT m.user_id FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 AND u.email=lower($2) AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())")
            .bind(tenant).bind(email).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn contract_works(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredContractWork>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT w.id, w.work_id, ws.name AS work_name, w.budget_id, bs.name AS budget_name, w.base_kind, w.base_id, w.base_amount::text AS base_amount FROM canteiro.contract_works w JOIN canteiro.access_scopes ws ON ws.tenant_id=w.tenant_id AND ws.id=w.work_id JOIN canteiro.access_scopes bs ON bs.tenant_id=w.tenant_id AND bs.id=w.budget_id WHERE w.tenant_id=$1 AND w.contract_id=$2 ORDER BY w.created_at, w.id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_work_insert(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        work: Uuid,
        budget: Uuid,
        kind: &str,
        base: Uuid,
        amount: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_works(tenant_id,id,contract_id,work_id,budget_id,base_kind,base_id,base_amount,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8::numeric,$9)")
            .bind(tenant).bind(Uuid::new_v4()).bind(contract).bind(work).bind(budget).bind(kind)
            .bind(base).bind(amount).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_work_delete(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
        id: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(
            sqlx::query("DELETE FROM canteiro.contract_works WHERE tenant_id=$1 AND contract_id=$2 AND id=$3")
                .bind(tenant)
                .bind(contract)
                .bind(id)
                .execute(&mut *self.tx)
                .await,
        )
    }

    pub async fn contract_events(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredStatusEvent>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,sequence,kind,from_state,to_state,resume_to,effective_on::text AS effective_on,justification,corrects_id,actor_id,recorded_at FROM canteiro.contract_status_events WHERE tenant_id=$1 AND contract_id=$2 ORDER BY sequence")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_event_insert(
        &mut self,
        tenant: Uuid,
        e: &NewStatusEvent<'_>,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_status_events(tenant_id,id,contract_id,sequence,kind,from_state,to_state,resume_to,effective_on,justification,corrects_id,actor_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::date,$10,$11,$12)")
            .bind(tenant).bind(e.id).bind(e.contract_id).bind(e.sequence).bind(e.kind)
            .bind(e.from_state).bind(e.to_state).bind(e.resume_to).bind(e.effective_on)
            .bind(e.justification).bind(e.corrects_id).bind(e.actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_editors(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT user_id FROM canteiro.contract_editors WHERE tenant_id=$1 AND contract_id=$2 ORDER BY user_id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Quem propôs ou aprovou a escolha de fornecedor ligada ao contrato.
    pub async fn contract_choice_people(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_choice_people($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn contract_choice_party(
        &mut self,
        tenant: Uuid,
        decision: Uuid,
    ) -> Result<Option<Uuid>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_choice_party($1,$2)")
                .bind(tenant)
                .bind(decision)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn contract_base_options(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredBaseOption>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT budget_id, work_id, base_kind, base_id, amount::text AS amount, ordinal FROM canteiro.contract_base_options($1,$2)")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Prontidão, bases e operabilidade conforme o banco.
    pub async fn contract_checks(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<(bool, bool, bool), AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT ready, bases_current, operable FROM canteiro.contract_checks($1,$2)",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Quem registrou assinatura na versão escolhida do instrumento (só para quem gere ou
    /// formaliza o contrato; revisão 023, M2).
    pub async fn contract_signers(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_signers($1,$2)")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// A escolha tem preço da proposta em todos os itens cotados (revisão 024, I3); responde
    /// a quem conduz ou aprova a cotação.
    pub async fn contract_choice_complete(
        &mut self,
        tenant: Uuid,
        decision: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_choice_complete($1,$2)")
                .bind(tenant)
                .bind(decision)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// A base (revisão aprovada ou escolha aprovada) sustenta contrato formalizado
    /// (revisão 023, I3); responde a quem aprova o orçamento ou conduz a cotação.
    /// A revisão de origem da cotação não voltou para conferência nem foi desaprovada
    /// depois da cotação (revisão 024-fix e 025, I-1; 0048).
    pub async fn contract_choice_origin_intact(
        &mut self,
        tenant: Uuid,
        decision: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_choice_origin_intact($1,$2)")
                .bind(tenant)
                .bind(decision)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn contract_base_locked(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
        base: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_base_locked($1,$2,$3)")
                .bind(tenant)
                .bind(budget)
                .bind(base)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// A empresa chegou ao último código do ano (revisão 023, I7).
    pub async fn contract_sequence_full(&mut self, tenant: Uuid) -> Result<bool, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_sequence_full($1)")
                .bind(tenant)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Referências, entre as indicadas, que já têm contrato legível pela pessoa, sem o
    /// limite da lista (revisão 023, M9).
    pub async fn contract_ids_among(
        &mut self,
        tenant: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM canteiro.contracts WHERE tenant_id=$1 AND id = ANY($2)",
        )
        .bind(tenant)
        .bind(ids)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Nomes das outras partes, numa consulta (revisão 023, M8).
    pub async fn contract_party_names(
        &mut self,
        tenant: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id, name FROM canteiro.parties WHERE tenant_id=$1 AND id = ANY($2)",
        )
        .bind(tenant)
        .bind(ids)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn contract_today(&mut self) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT canteiro.contract_today()::text")
            .fetch_one(&mut *self.tx)
            .await?)
    }

    /// Partes ativas do cadastro (a aplicação filtra pela perspectiva).
    pub async fn contract_parties(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredContractParty>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,kind,tax_id,name,email,is_client,is_supplier,status FROM canteiro.parties WHERE tenant_id=$1 AND status='active' ORDER BY name, id LIMIT 500")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_party(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredContractParty>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,kind,tax_id,name,email,is_client,is_supplier,status FROM canteiro.parties WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    /// Obras do contrato: a obra mãe da referência e as vinculadas a ele.
    pub async fn contract_candidate_works(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT w.id, w.name FROM canteiro.access_scopes w WHERE w.tenant_id=$1 AND w.kind='work' AND (w.id=(SELECT parent_id FROM canteiro.access_scopes WHERE tenant_id=$1 AND id=$2) OR w.id IN (SELECT l.work_id FROM canteiro.work_links l WHERE l.tenant_id=$1 AND l.kind='contract' AND l.target_id=$2 AND l.ended_at IS NULL)) ORDER BY w.name, w.id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Orçamentos da referência do contrato.
    pub async fn contract_budgets(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, name FROM canteiro.access_scopes WHERE tenant_id=$1 AND kind='budget' AND parent_id=$2 ORDER BY name, id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Regras de aprovação configuradas na referência (alçadas).
    pub async fn contract_policies(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT action FROM canteiro.access_policies WHERE tenant_id=$1 AND scope_id=$2 ORDER BY action")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Documentos da categoria Contrato na referência, com a versão vigente e se há
    /// assinatura externa registrada nela.
    pub async fn contract_documents(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredContractDocument>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id, d.title, v.id AS version_id, v.number, v.sha256, canteiro.contract_document_signed(d.tenant_id, d.scope_id, d.id, v.id, v.sha256) AS signed FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id=d.tenant_id AND v.id=d.current_version_id WHERE d.tenant_id=$1 AND d.scope_id=$2 AND d.category='contrato' AND d.status='active' ORDER BY d.title, d.id LIMIT 50")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Contrato base da remuneração percentual de cada contrato da empresa, para conferir
    /// ciclo antes do banco.
    pub async fn contract_fee_bases(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, fee_base_contract_id FROM canteiro.contracts WHERE tenant_id=$1 AND fee_base_contract_id IS NOT NULL")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }
}
