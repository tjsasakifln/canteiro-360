//! Orçamentos, variações, planilha e cronograma (issue 18). A aplicação autoriza, valida
//! e calcula; o banco repete autoria, gestor com vínculo de edição, reserva de edição da
//! revisão, estrutura, total da linha e exclusão lógica (migração 0031). Decimais
//! trafegam como texto canônico.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::catalogs::Saved;
use chrono::{DateTime, NaiveDate, Utc};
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

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredServiceGroup {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredFreeScope {
    pub id: Uuid,
    pub name: String,
    pub contract_id: Uuid,
    pub contract_name: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredBudget {
    pub id: Uuid,
    pub contract_scope_id: Uuid,
    pub contract_name: String,
    pub nature: String,
    pub title: String,
    pub technical_professional_id: Option<Uuid>,
    pub technical_professional: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredManager {
    pub user_id: Uuid,
    pub email: String,
    pub added_at: DateTime<Utc>,
    pub inactivated_at: Option<DateTime<Utc>>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredVariation {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub work_id: Uuid,
    pub work_name: String,
    pub name: String,
    pub position: i32,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredBudgetRevision {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub variation_id: Uuid,
    pub sequence: i32,
    pub state: String,
    pub contract_linked: bool,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredNode {
    pub id: Uuid,
    pub revision_id: Uuid,
    pub kind: String,
    pub parent_id: Option<Uuid>,
    pub position: i32,
    pub service_group_id: Option<Uuid>,
    pub title: String,
    pub removed: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredBudgetItem {
    pub id: Uuid,
    pub revision_id: Uuid,
    pub node_id: Uuid,
    pub position: i32,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub unit_price: String,
    pub line_total: String,
    pub origin_kind: String,
    pub origin_edition_id: Option<Uuid>,
    pub origin_item_id: Option<Uuid>,
    pub origin_revision_id: Option<Uuid>,
    /// Preço da origem (edição do catálogo ou linha copiada) na inclusão; migração 0032.
    pub origin_unit_price: Option<String>,
    pub removed: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredOperation {
    pub id: Uuid,
    pub kind: String,
    pub summary: String,
    pub actor_id: Uuid,
    pub from_version: i64,
    pub to_version: i64,
    pub inverse: String,
    pub undone: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSchedule {
    pub start_date: NaiveDate,
    pub duration_days: i32,
    pub calendar_policy: String,
    pub civil_reason: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredPeriod {
    pub id: Uuid,
    pub position: i32,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub days: i32,
    pub residual: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredCell {
    pub group_id: Uuid,
    pub period_id: Uuid,
    pub percent: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredCopy {
    pub origin_item_id: Uuid,
    pub id: Uuid,
    pub revision_id: Uuid,
}

/// Linha nova ou alterada da planilha.
#[derive(Clone, Debug)]
pub struct ItemRow<'a> {
    pub id: Uuid,
    pub revision_id: Uuid,
    pub node_id: Uuid,
    pub position: i32,
    pub code: &'a str,
    pub description: &'a str,
    pub unit: &'a str,
    pub quantity: &'a str,
    pub unit_price: &'a str,
    pub line_total: &'a str,
    pub origin_kind: &'a str,
    pub origin_edition_id: Option<Uuid>,
    pub origin_item_id: Option<Uuid>,
    pub origin_revision_id: Option<Uuid>,
}

const BUDGET_SELECT: &str = "SELECT b.id,b.contract_scope_id,c.name AS contract_name,b.nature,b.title,b.technical_professional_id,p.name AS technical_professional,b.version,b.created_by,b.created_at FROM canteiro.budgets b JOIN canteiro.access_scopes c ON c.tenant_id=b.tenant_id AND c.id=b.contract_scope_id LEFT JOIN canteiro.professionals p ON p.tenant_id=b.tenant_id AND p.id=b.technical_professional_id";
const NODE_COLUMNS: &str = "id,revision_id,kind,parent_id,position,service_group_id,title,removed_at IS NOT NULL AS removed";
const ITEM_COLUMNS: &str = "id,revision_id,node_id,position,code,description,unit,quantity::text AS quantity,unit_price::text AS unit_price,line_total::text AS line_total,origin_kind,origin_edition_id,origin_item_id,origin_revision_id,origin_unit_price::text AS origin_unit_price,removed_at IS NOT NULL AS removed";
const REVISION_COLUMNS: &str = "id,budget_id,variation_id,sequence,state,contract_linked,version";

impl AuthTransaction {
    pub async fn budget_service_groups(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredServiceGroup>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,code,name,active FROM canteiro.budget_service_groups WHERE tenant_id=$1 ORDER BY code COLLATE \"C\"")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }
    pub async fn budget_service_group_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        code: &str,
        name: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_service_groups(tenant_id,id,code,name,created_by) VALUES($1,$2,$3,$4,$5)")
            .bind(tenant).bind(id).bind(code).bind(name).bind(actor).execute(&mut *self.tx).await)
    }

    /// Referências de orçamento ainda sem orçamento, com o contrato-pai.
    pub async fn budget_free_scopes(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredFreeScope>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT s.id,s.name,c.id AS contract_id,c.name AS contract_name FROM canteiro.access_scopes s JOIN canteiro.access_scopes c ON c.tenant_id=s.tenant_id AND c.id=s.parent_id WHERE s.tenant_id=$1 AND s.kind='budget' AND NOT EXISTS (SELECT 1 FROM canteiro.budgets b WHERE b.tenant_id=s.tenant_id AND b.id=s.id) ORDER BY s.name, s.id")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }
    /// Obras do contrato: a obra-mãe da referência de contrato e obras com vínculo vigente.
    pub async fn budget_contract_works(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT w.id,w.name FROM canteiro.access_scopes w WHERE w.tenant_id=$1 AND w.kind='work' AND (w.id=(SELECT c.parent_id FROM canteiro.access_scopes c WHERE c.tenant_id=$1 AND c.id=$2) OR EXISTS (SELECT 1 FROM canteiro.work_links l WHERE l.tenant_id=$1 AND l.work_id=w.id AND l.kind='contract' AND l.target_id=$2 AND l.ended_at IS NULL)) ORDER BY w.name, w.id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }
    /// Referência de orçamento pelo identificador: nome e contrato-pai.
    pub async fn budget_scope(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredFreeScope>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT s.id,s.name,c.id AS contract_id,c.name AS contract_name FROM canteiro.access_scopes s JOIN canteiro.access_scopes c ON c.tenant_id=s.tenant_id AND c.id=s.parent_id WHERE s.tenant_id=$1 AND s.id=$2 AND s.kind='budget'")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn budgets(&mut self, tenant: Uuid) -> Result<Vec<StoredBudget>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{BUDGET_SELECT} WHERE b.tenant_id=$1 ORDER BY b.title, b.id"
        )))
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }
    pub async fn budget(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredBudget>, AuthStoreError> {
        let sql = format!(
            "{BUDGET_SELECT} WHERE b.tenant_id=$1 AND b.id=$2{}",
            if lock { " FOR UPDATE OF b" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        contract: Uuid,
        nature: &str,
        title: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budgets(tenant_id,id,contract_scope_id,nature,title,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$6)")
            .bind(tenant).bind(id).bind(contract).bind(nature).bind(title).bind(actor).execute(&mut *self.tx).await)
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_update_header(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        title: &str,
        nature: &str,
        professional: Option<Uuid>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budgets SET title=$4,nature=$5,technical_professional_id=$6,version=version+1,updated_by=$7,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(title).bind(nature).bind(professional).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn budget_professionals(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name FROM canteiro.professionals WHERE tenant_id=$1 AND status='active' ORDER BY name, id LIMIT 500")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }
    /// Membro vigente da empresa pelo e-mail de acesso.
    pub async fn budget_member_by_email(
        &mut self,
        tenant: Uuid,
        email: &str,
    ) -> Result<Option<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT m.user_id FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 AND u.email=lower($2) AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())")
            .bind(tenant).bind(email).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn budget_managers(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<Vec<StoredManager>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT g.user_id,u.email,g.added_at,g.inactivated_at,g.reason FROM canteiro.budget_managers g JOIN canteiro_auth.users u ON u.id=g.user_id WHERE g.tenant_id=$1 AND g.budget_id=$2 ORDER BY g.inactivated_at IS NOT NULL, g.added_at, g.user_id")
            .bind(tenant).bind(budget).fetch_all(&mut *self.tx).await?)
    }
    pub async fn budget_manager_insert(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
        user: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_managers(tenant_id,budget_id,user_id,added_by) VALUES($1,$2,$3,$4)")
            .bind(tenant).bind(budget).bind(user).bind(actor).execute(&mut *self.tx).await)
    }
    pub async fn budget_manager_inactivate(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
        user: Uuid,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_managers SET inactivated_by=$5,inactivated_at=clock_timestamp(),reason=$4 WHERE tenant_id=$1 AND budget_id=$2 AND user_id=$3 AND inactivated_at IS NULL")
            .bind(tenant).bind(budget).bind(user).bind(reason).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn budget_variations(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<Vec<StoredVariation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT v.id,v.budget_id,v.work_id,w.name AS work_name,v.name,v.position FROM canteiro.budget_variations v JOIN canteiro.access_scopes w ON w.tenant_id=v.tenant_id AND w.id=v.work_id WHERE v.tenant_id=$1 AND v.budget_id=$2 ORDER BY v.position")
            .bind(tenant).bind(budget).fetch_all(&mut *self.tx).await?)
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_variation_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        budget: Uuid,
        work: Uuid,
        name: &str,
        position: i32,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_variations(tenant_id,id,budget_id,work_id,name,position,created_by) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(tenant).bind(id).bind(budget).bind(work).bind(name).bind(position).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn budget_revisions(
        &mut self,
        tenant: Uuid,
        budget: Uuid,
    ) -> Result<Vec<StoredBudgetRevision>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {REVISION_COLUMNS} FROM canteiro.budget_revisions WHERE tenant_id=$1 AND budget_id=$2 ORDER BY variation_id, sequence")))
            .bind(tenant).bind(budget).fetch_all(&mut *self.tx).await?)
    }
    pub async fn budget_revision(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredBudgetRevision>, AuthStoreError> {
        let sql = format!(
            "SELECT {REVISION_COLUMNS} FROM canteiro.budget_revisions WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }
    pub async fn budget_revision_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        budget: Uuid,
        variation: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_revisions(tenant_id,id,budget_id,variation_id,sequence,created_by,updated_by) VALUES($1,$2,$3,$4,1,$5,$5)")
            .bind(tenant).bind(id).bind(budget).bind(variation).bind(actor).execute(&mut *self.tx).await)
    }
    /// Avança a versão da revisão somente a partir da versão esperada.
    pub async fn budget_revision_advance(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_revisions SET version=version+1,updated_by=$4,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(actor).execute(&mut *self.tx).await)
    }

    /// Níveis da revisão; `all` inclui os excluídos (para desfazer).
    pub async fn budget_nodes(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        all: bool,
    ) -> Result<Vec<StoredNode>, AuthStoreError> {
        let sql = format!(
            "SELECT {NODE_COLUMNS} FROM canteiro.budget_nodes WHERE tenant_id=$1 AND revision_id=$2{} ORDER BY position, id",
            if all { "" } else { " AND removed_at IS NULL" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(revision)
            .fetch_all(&mut *self.tx)
            .await?)
    }
    pub async fn budget_items(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<StoredBudgetItem>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {ITEM_COLUMNS} FROM canteiro.budget_items WHERE tenant_id=$1 AND revision_id=$2 AND removed_at IS NULL ORDER BY position, id")))
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }
    /// Linhas pelos identificadores, inclusive excluídas, da revisão informada.
    pub async fn budget_items_in(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<StoredBudgetItem>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {ITEM_COLUMNS} FROM canteiro.budget_items WHERE tenant_id=$1 AND revision_id=$2 AND id=ANY($3) ORDER BY position, id")))
            .bind(tenant).bind(revision).bind(ids).fetch_all(&mut *self.tx).await?)
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_node_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        revision: Uuid,
        kind: &str,
        parent: Option<Uuid>,
        position: i32,
        service_group: Option<Uuid>,
        title: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,service_group_id,title,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(tenant).bind(id).bind(revision).bind(kind).bind(parent).bind(position).bind(service_group).bind(title).bind(actor)
            .execute(&mut *self.tx).await)
    }
    /// Grava pai, posição, título e exclusão do nível.
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_node_set(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        parent: Option<Uuid>,
        position: i32,
        title: &str,
        removed: bool,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_nodes SET parent_id=$3,position=$4,title=$5,removed_at=CASE WHEN $6 THEN coalesce(removed_at,clock_timestamp()) END,removed_by=CASE WHEN $6 THEN coalesce(removed_by,$7) END WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(id).bind(parent).bind(position).bind(title).bind(removed).bind(actor)
            .execute(&mut *self.tx).await)
    }
    pub async fn budget_item_insert(
        &mut self,
        tenant: Uuid,
        row: &ItemRow<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,origin_edition_id,origin_item_id,origin_revision_id,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::numeric,$10::numeric,$11::numeric,$12,$13,$14,$15,$16)")
            .bind(tenant).bind(row.id).bind(row.revision_id).bind(row.node_id).bind(row.position).bind(row.code).bind(row.description).bind(row.unit)
            .bind(row.quantity).bind(row.unit_price).bind(row.line_total).bind(row.origin_kind).bind(row.origin_edition_id).bind(row.origin_item_id).bind(row.origin_revision_id).bind(actor)
            .execute(&mut *self.tx).await)
    }
    /// Grava nível, posição, descrição, valores e exclusão da linha.
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_item_set(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        node: Uuid,
        position: i32,
        description: &str,
        quantity: &str,
        unit_price: &str,
        line_total: &str,
        removed: bool,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_items SET node_id=$3,position=$4,description=$5,quantity=$6::numeric,unit_price=$7::numeric,line_total=$8::numeric,removed_at=CASE WHEN $9 THEN coalesce(removed_at,clock_timestamp()) END,removed_by=CASE WHEN $9 THEN coalesce(removed_by,$10) END WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(id).bind(node).bind(position).bind(description).bind(quantity).bind(unit_price).bind(line_total).bind(removed).bind(actor)
            .execute(&mut *self.tx).await)
    }
    /// Cópias ativas, em outras revisões, das linhas informadas.
    pub async fn budget_item_copies(
        &mut self,
        tenant: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<StoredCopy>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT origin_item_id,id,revision_id FROM canteiro.budget_items WHERE tenant_id=$1 AND origin_item_id=ANY($2) AND removed_at IS NULL ORDER BY origin_item_id,id")
            .bind(tenant).bind(ids).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn budget_operation_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        revision: Uuid,
        kind: &str,
        summary: &str,
        from_version: i64,
        inverse: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES($1,$2,$3,$4,$5,$6,$7,$7+1,$8::jsonb)")
            .bind(tenant).bind(id).bind(revision).bind(kind).bind(summary).bind(actor).bind(from_version).bind(inverse)
            .execute(&mut *self.tx).await)
    }
    /// Operação que resultou na versão informada da revisão.
    pub async fn budget_operation_at(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        to_version: i64,
    ) -> Result<Option<StoredOperation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,kind,summary,actor_id,from_version,to_version,inverse::text AS inverse,undone_by IS NOT NULL AS undone FROM canteiro.budget_operations WHERE tenant_id=$1 AND revision_id=$2 AND to_version=$3")
            .bind(tenant).bind(revision).bind(to_version).fetch_optional(&mut *self.tx).await?)
    }
    pub async fn budget_operation(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredOperation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,kind,summary,actor_id,from_version,to_version,inverse::text AS inverse,undone_by IS NOT NULL AS undone FROM canteiro.budget_operations WHERE tenant_id=$1 AND revision_id=$2 AND id=$3")
            .bind(tenant).bind(revision).bind(id).fetch_optional(&mut *self.tx).await?)
    }
    pub async fn budget_operation_undone(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        by: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_operations SET undone_by=$3 WHERE tenant_id=$1 AND id=$2 AND undone_by IS NULL")
            .bind(tenant).bind(id).bind(by).execute(&mut *self.tx).await)
    }

    pub async fn budget_schedule(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Option<StoredSchedule>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT start_date,duration_days,calendar_policy,civil_reason FROM canteiro.budget_schedules WHERE tenant_id=$1 AND revision_id=$2")
            .bind(tenant).bind(revision).fetch_optional(&mut *self.tx).await?)
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_schedule_save(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        start: NaiveDate,
        days: i32,
        policy: &str,
        reason: Option<&str>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,calendar_policy,civil_reason,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (tenant_id,revision_id) DO UPDATE SET start_date=EXCLUDED.start_date,duration_days=EXCLUDED.duration_days,calendar_policy=EXCLUDED.calendar_policy,civil_reason=EXCLUDED.civil_reason,updated_by=EXCLUDED.updated_by,updated_at=clock_timestamp()")
            .bind(tenant).bind(revision).bind(start).bind(days).bind(policy).bind(reason).bind(actor)
            .execute(&mut *self.tx).await)
    }
    /// Períodos em ordem de posição (a ordem do banco não decide o desempate).
    pub async fn budget_periods(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<StoredPeriod>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,position,start_date,end_date,days,residual FROM canteiro.budget_schedule_periods WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }
    /// Apaga células e períodos da revisão (o cronograma vai ser refeito).
    pub async fn budget_periods_clear(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "DELETE FROM canteiro.budget_schedule_cells WHERE tenant_id=$1 AND revision_id=$2",
        )
        .bind(tenant)
        .bind(revision)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "DELETE FROM canteiro.budget_schedule_periods WHERE tenant_id=$1 AND revision_id=$2",
        )
        .bind(tenant)
        .bind(revision)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn budget_period_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        revision: Uuid,
        position: i32,
        start: NaiveDate,
        end: NaiveDate,
        days: i32,
        residual: bool,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_schedule_periods(tenant_id,id,revision_id,position,start_date,end_date,days,residual) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(tenant).bind(id).bind(revision).bind(position).bind(start).bind(end).bind(days).bind(residual)
            .execute(&mut *self.tx).await)
    }
    pub async fn budget_cells(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<StoredCell>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT group_id,period_id,percent::text AS percent FROM canteiro.budget_schedule_cells WHERE tenant_id=$1 AND revision_id=$2")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }
    pub async fn budget_cell_save(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        group: Uuid,
        period: Uuid,
        percent: &str,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_schedule_cells(tenant_id,revision_id,group_id,period_id,percent) VALUES($1,$2,$3,$4,$5::numeric) ON CONFLICT (tenant_id,group_id,period_id) DO UPDATE SET percent=EXCLUDED.percent")
            .bind(tenant).bind(revision).bind(group).bind(period).bind(percent)
            .execute(&mut *self.tx).await)
    }

    /// Edições disponibilizadas e não retiradas, com rótulo legível.
    pub async fn budget_catalog_editions(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT e.id, c.name || ', ' || to_char(e.competence,'MM/YYYY') || ', ' || e.uf || ', revisão ' || e.revision AS label FROM canteiro.catalog_editions e JOIN canteiro.cost_catalogs c ON c.tenant_id=e.tenant_id AND c.id=e.catalog_id WHERE e.tenant_id=$1 AND e.status='published' AND e.withdrawn_at IS NULL ORDER BY c.name, e.competence DESC, e.uf, e.revision DESC LIMIT 200")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }
    /// Item de uma edição disponibilizada e não retirada, pelo código exato.
    pub async fn budget_catalog_item(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
        code: &str,
    ) -> Result<Option<crate::catalogs::StoredItem>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT r.code,r.description,r.category,r.unit,r.unit_price::text AS unit_price FROM canteiro.catalog_import_rows r JOIN canteiro.catalog_editions e ON e.tenant_id=r.tenant_id AND e.published_import_id=r.import_id WHERE r.tenant_id=$1 AND e.id=$2 AND e.status='published' AND e.withdrawn_at IS NULL AND r.code=$3 AND cardinality(r.problems)=0")
            .bind(tenant).bind(edition).bind(code).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn budget_selection(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Option<(Uuid, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT budget_id,revision_id FROM canteiro.budget_selections WHERE tenant_id=$1 AND user_id=$2")
            .bind(tenant).bind(user).fetch_optional(&mut *self.tx).await?)
    }
    pub async fn budget_select(
        &mut self,
        tenant: Uuid,
        user: Uuid,
        budget: Uuid,
        revision: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_selections(tenant_id,user_id,budget_id,revision_id) VALUES($1,$2,$3,$4) ON CONFLICT (tenant_id,user_id) DO UPDATE SET budget_id=EXCLUDED.budget_id,revision_id=EXCLUDED.revision_id,updated_at=clock_timestamp()")
            .bind(tenant).bind(user).bind(budget).bind(revision).execute(&mut *self.tx).await)
    }
}
