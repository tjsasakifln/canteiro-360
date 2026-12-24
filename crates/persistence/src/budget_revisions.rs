//! Revisões, cópia, duplicação e atualização de preços do orçamento (issue 20; migração
//! 0035). A aplicação autoriza, calcula e mostra a prévia; o banco confere que a revisão
//! copiada é fiel à origem e que cada atualização de preço é a conta registrada. Decimais
//! trafegam como texto canônico; as cópias e atualizações vão em lote.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::catalogs::Saved;
use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

fn batch(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
    expected: usize,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() == expected as u64 => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(Saved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502") => Ok(Saved::Refused),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Origem da revisão: de onde veio, como, por quê, quem e quando.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredLineage {
    pub source_revision_id: Option<Uuid>,
    pub source_sequence: Option<i32>,
    pub creation_mode: Option<String>,
    pub price_edition_id: Option<Uuid>,
    pub creation_reason: Option<String>,
    pub created_by: Uuid,
    pub author_email: String,
    pub created_at: DateTime<Utc>,
}

/// Preço de um código numa edição disponibilizada: só quando há uma linha válida.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredEditionPrice {
    pub code: String,
    pub unit: Option<String>,
    pub unit_price: Option<String>,
    pub rows: i64,
}

/// Nível copiado para a nova revisão.
#[derive(Clone, Debug)]
pub struct NodeCopy {
    pub id: Uuid,
    pub kind: String,
    pub parent_id: Option<Uuid>,
    pub position: i32,
    pub service_group_id: Option<Uuid>,
    pub title: String,
    pub predecessor: Uuid,
}

/// Serviço copiado para a nova revisão.
#[derive(Clone, Debug)]
pub struct ItemCopy {
    pub id: Uuid,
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
    pub predecessor: Uuid,
}

/// Cabeçalho de uma atualização de preços.
#[derive(Clone, Debug)]
pub struct PriceUpdateRow<'a> {
    pub id: Uuid,
    pub revision_id: Uuid,
    pub operation_id: Uuid,
    pub policy: &'a str,
    pub basis: &'a str,
    pub factor: &'a str,
    pub index_name: Option<&'a str>,
    pub index_base: Option<&'a str>,
    pub index_current: Option<&'a str>,
    pub base_month: Option<NaiveDate>,
    pub reference_month: NaiveDate,
    pub reason: &'a str,
    pub scope: &'a str,
    pub line_count: i32,
    pub total_before: &'a str,
    pub total_after: &'a str,
    pub accumulated: bool,
}

/// Linha atualizada: serviço, quantidade, preço e total antes e depois.
#[derive(Clone, Debug)]
pub struct PriceLine {
    pub item_id: Uuid,
    pub quantity: String,
    pub price_before: String,
    pub price_after: String,
    pub total_before: String,
    pub total_after: String,
}

/// Atualização de preços registrada na revisão.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredPriceUpdate {
    pub id: Uuid,
    pub basis: String,
    pub factor: String,
    pub index_name: Option<String>,
    pub index_base: Option<String>,
    pub index_current: Option<String>,
    pub base_month: Option<NaiveDate>,
    pub reference_month: NaiveDate,
    pub reason: String,
    pub scope: String,
    pub line_count: i32,
    pub total_before: String,
    pub total_after: String,
    pub accumulated: bool,
    pub actor_id: Uuid,
    pub author_email: String,
    pub created_at: DateTime<Utc>,
    pub undone: bool,
}

impl AuthTransaction {
    pub async fn budget_revision_lineage(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Option<StoredLineage>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT r.source_revision_id, s.sequence AS source_sequence, r.creation_mode, r.price_edition_id, r.creation_reason, r.created_by, u.email AS author_email, r.created_at FROM canteiro.budget_revisions r JOIN canteiro_auth.users u ON u.id=r.created_by LEFT JOIN canteiro.budget_revisions s ON s.tenant_id=r.tenant_id AND s.id=r.source_revision_id WHERE r.tenant_id=$1 AND r.id=$2")
            .bind(tenant).bind(revision).fetch_optional(&mut *self.tx).await?)
    }

    /// Rótulo de uma edição, disponibilizada ou não, se a pessoa lê o catálogo.
    pub async fn budget_edition_label(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT c.name || ', ' || to_char(e.competence,'MM/YYYY') || ', ' || e.uf || ', revisão ' || e.revision FROM canteiro.catalog_editions e JOIN canteiro.cost_catalogs c ON c.tenant_id=e.tenant_id AND c.id=e.catalog_id WHERE e.tenant_id=$1 AND e.id=$2")
            .bind(tenant).bind(edition).fetch_optional(&mut *self.tx).await?)
    }

    /// A edição está disponibilizada e não retirada.
    pub async fn budget_edition_live(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM canteiro.catalog_editions e WHERE e.tenant_id=$1 AND e.id=$2 AND e.status='published' AND e.withdrawn_at IS NULL)")
            .bind(tenant).bind(edition).fetch_one(&mut *self.tx).await?)
    }

    /// Preços válidos da edição para os códigos informados, como o banco os confere.
    pub async fn budget_edition_prices(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
        codes: &[String],
    ) -> Result<Vec<StoredEditionPrice>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT r.code, max(r.unit) AS unit, max(r.unit_price)::text AS unit_price, count(*) AS rows FROM canteiro.catalog_import_rows r JOIN canteiro.catalog_editions e ON e.tenant_id=r.tenant_id AND e.published_import_id=r.import_id WHERE r.tenant_id=$1 AND e.id=$2 AND e.status='published' AND e.withdrawn_at IS NULL AND cardinality(r.problems)=0 AND r.code=ANY($3) GROUP BY r.code")
            .bind(tenant).bind(edition).bind(codes).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn budget_revision_create(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        budget: Uuid,
        variation: Uuid,
        sequence: i32,
        source: Uuid,
        mode: &str,
        edition: Option<Uuid>,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        batch(sqlx::query("INSERT INTO canteiro.budget_revisions(tenant_id,id,budget_id,variation_id,sequence,source_revision_id,creation_mode,price_edition_id,creation_reason,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$10)")
            .bind(tenant).bind(id).bind(budget).bind(variation).bind(sequence).bind(source).bind(mode).bind(edition).bind(reason).bind(actor)
            .execute(&mut *self.tx).await, 1)
    }

    /// Um nível da hierarquia por vez (grupos, depois etapas, depois subetapas).
    pub async fn budget_nodes_copy(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        rows: &[NodeCopy],
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        if rows.is_empty() {
            return Ok(Saved::Done);
        }
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let kinds: Vec<String> = rows.iter().map(|r| r.kind.clone()).collect();
        let parents: Vec<Option<Uuid>> = rows.iter().map(|r| r.parent_id).collect();
        let positions: Vec<i32> = rows.iter().map(|r| r.position).collect();
        let groups: Vec<Option<Uuid>> = rows.iter().map(|r| r.service_group_id).collect();
        let titles: Vec<String> = rows.iter().map(|r| r.title.clone()).collect();
        let predecessors: Vec<Uuid> = rows.iter().map(|r| r.predecessor).collect();
        batch(sqlx::query("INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,service_group_id,title,created_by,predecessor_node_id) SELECT $1,v.id,$2,v.kind,v.parent,v.position,v.grp,v.title,$3,v.pred FROM UNNEST($4::uuid[],$5::text[],$6::uuid[],$7::int4[],$8::uuid[],$9::text[],$10::uuid[]) AS v(id,kind,parent,position,grp,title,pred)")
            .bind(tenant).bind(revision).bind(actor).bind(ids).bind(kinds).bind(parents).bind(positions).bind(groups).bind(titles).bind(predecessors)
            .execute(&mut *self.tx).await, rows.len())
    }

    pub async fn budget_items_copy(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        rows: &[ItemCopy],
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        if rows.is_empty() {
            return Ok(Saved::Done);
        }
        let col = |f: fn(&ItemCopy) -> String| -> Vec<String> { rows.iter().map(f).collect() };
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let nodes: Vec<Uuid> = rows.iter().map(|r| r.node_id).collect();
        let positions: Vec<i32> = rows.iter().map(|r| r.position).collect();
        let editions: Vec<Option<Uuid>> = rows.iter().map(|r| r.origin_edition_id).collect();
        let origin_items: Vec<Option<Uuid>> = rows.iter().map(|r| r.origin_item_id).collect();
        let origin_revisions: Vec<Option<Uuid>> =
            rows.iter().map(|r| r.origin_revision_id).collect();
        let predecessors: Vec<Uuid> = rows.iter().map(|r| r.predecessor).collect();
        batch(sqlx::query("INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,origin_edition_id,origin_item_id,origin_revision_id,created_by,predecessor_item_id) SELECT $1,v.id,$2,v.node,v.position,v.code,v.description,v.unit,v.quantity::numeric,v.price::numeric,v.total::numeric,v.origin,v.edition,v.oitem,v.orev,$3,v.pred FROM UNNEST($4::uuid[],$5::uuid[],$6::int4[],$7::text[],$8::text[],$9::text[],$10::text[],$11::text[],$12::text[],$13::text[],$14::uuid[],$15::uuid[],$16::uuid[],$17::uuid[]) AS v(id,node,position,code,description,unit,quantity,price,total,origin,edition,oitem,orev,pred)")
            .bind(tenant).bind(revision).bind(actor).bind(ids).bind(nodes).bind(positions)
            .bind(col(|r| r.code.clone())).bind(col(|r| r.description.clone())).bind(col(|r| r.unit.clone()))
            .bind(col(|r| r.quantity.clone())).bind(col(|r| r.unit_price.clone())).bind(col(|r| r.line_total.clone()))
            .bind(col(|r| r.origin_kind.clone())).bind(editions).bind(origin_items).bind(origin_revisions).bind(predecessors)
            .execute(&mut *self.tx).await, rows.len())
    }

    /// Copia o cronograma da origem (início, prazo, calendário, períodos e percentuais dos
    /// grupos copiados). Devolve quantos percentuais foram copiados.
    pub async fn budget_schedule_copy(
        &mut self,
        tenant: Uuid,
        source: Uuid,
        target: Uuid,
        actor: Uuid,
    ) -> Result<Result<u64, Saved>, AuthStoreError> {
        let steps = [
            "INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,calendar_policy,civil_reason,updated_by) SELECT tenant_id,$3,start_date,duration_days,calendar_policy,civil_reason,$4 FROM canteiro.budget_schedules WHERE tenant_id=$1 AND revision_id=$2",
            "INSERT INTO canteiro.budget_schedule_periods(tenant_id,id,revision_id,position,start_date,end_date,days,residual) SELECT tenant_id,gen_random_uuid(),$3,position,start_date,end_date,days,residual FROM canteiro.budget_schedule_periods WHERE tenant_id=$1 AND revision_id=$2 AND $4::uuid IS NOT NULL",
            "INSERT INTO canteiro.budget_schedule_cells(tenant_id,revision_id,group_id,period_id,percent) SELECT c.tenant_id,$3,g.id,tp.id,c.percent FROM canteiro.budget_schedule_cells c JOIN canteiro.budget_schedule_periods sp ON sp.tenant_id=c.tenant_id AND sp.id=c.period_id JOIN canteiro.budget_schedule_periods tp ON tp.tenant_id=c.tenant_id AND tp.revision_id=$3 AND tp.position=sp.position JOIN canteiro.budget_nodes g ON g.tenant_id=c.tenant_id AND g.revision_id=$3 AND g.predecessor_node_id=c.group_id WHERE c.tenant_id=$1 AND c.revision_id=$2 AND $4::uuid IS NOT NULL",
        ];
        let mut cells = 0;
        for sql in steps {
            match sqlx::query(sql)
                .bind(tenant)
                .bind(source)
                .bind(target)
                .bind(actor)
                .execute(&mut *self.tx)
                .await
            {
                Ok(done) => cells = done.rows_affected(),
                Err(sqlx::Error::Database(db))
                    if matches!(db.code().as_deref(), Some("23514" | "42501" | "23503")) =>
                {
                    return Ok(Err(Saved::Refused));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Ok(cells))
    }

    pub async fn budget_price_update_insert(
        &mut self,
        tenant: Uuid,
        row: &PriceUpdateRow<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        batch(sqlx::query("INSERT INTO canteiro.budget_price_updates(tenant_id,id,revision_id,operation_id,policy,basis,factor,index_name,index_base,index_current,base_month,reference_month,reason,scope,line_count,total_before,total_after,accumulated,actor_id) VALUES($1,$2,$3,$4,$5,$6,$7::numeric,$8,$9::numeric,$10::numeric,$11,$12,$13,$14,$15,$16::numeric,$17::numeric,$18,$19)")
            .bind(tenant).bind(row.id).bind(row.revision_id).bind(row.operation_id).bind(row.policy).bind(row.basis).bind(row.factor)
            .bind(row.index_name).bind(row.index_base).bind(row.index_current).bind(row.base_month).bind(row.reference_month)
            .bind(row.reason).bind(row.scope).bind(row.line_count).bind(row.total_before).bind(row.total_after).bind(row.accumulated).bind(actor)
            .execute(&mut *self.tx).await, 1)
    }

    pub async fn budget_price_update_lines_insert(
        &mut self,
        tenant: Uuid,
        update: Uuid,
        revision: Uuid,
        lines: &[PriceLine],
    ) -> Result<Saved, AuthStoreError> {
        let col = |f: fn(&PriceLine) -> String| -> Vec<String> { lines.iter().map(f).collect() };
        let ids: Vec<Uuid> = lines.iter().map(|l| l.item_id).collect();
        batch(sqlx::query("INSERT INTO canteiro.budget_price_update_lines(tenant_id,update_id,item_id,revision_id,quantity,price_before,price_after,total_before,total_after) SELECT $1,$2,v.id,$3,v.q::numeric,v.pb::numeric,v.pa::numeric,v.tb::numeric,v.ta::numeric FROM UNNEST($4::uuid[],$5::text[],$6::text[],$7::text[],$8::text[],$9::text[]) AS v(id,q,pb,pa,tb,ta)")
            .bind(tenant).bind(update).bind(revision).bind(ids)
            .bind(col(|l| l.quantity.clone())).bind(col(|l| l.price_before.clone())).bind(col(|l| l.price_after.clone()))
            .bind(col(|l| l.total_before.clone())).bind(col(|l| l.total_after.clone()))
            .execute(&mut *self.tx).await, lines.len())
    }

    /// Grava o preço novo e o total de cada linha atualizada.
    pub async fn budget_items_reprice(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        lines: &[PriceLine],
    ) -> Result<Saved, AuthStoreError> {
        let ids: Vec<Uuid> = lines.iter().map(|l| l.item_id).collect();
        let prices: Vec<String> = lines.iter().map(|l| l.price_after.clone()).collect();
        let totals: Vec<String> = lines.iter().map(|l| l.total_after.clone()).collect();
        batch(sqlx::query("UPDATE canteiro.budget_items s SET unit_price=v.p::numeric, line_total=v.t::numeric FROM UNNEST($3::uuid[],$4::text[],$5::text[]) AS v(id,p,t) WHERE s.tenant_id=$1 AND s.revision_id=$2 AND s.id=v.id AND s.removed_at IS NULL")
            .bind(tenant).bind(revision).bind(ids).bind(prices).bind(totals)
            .execute(&mut *self.tx).await, lines.len())
    }

    pub async fn budget_price_updates(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Vec<StoredPriceUpdate>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT p.id,p.basis,p.factor::text AS factor,p.index_name,p.index_base::text AS index_base,p.index_current::text AS index_current,p.base_month,p.reference_month,p.reason,p.scope,p.line_count,p.total_before::text AS total_before,p.total_after::text AS total_after,p.accumulated,p.actor_id,u.email AS author_email,p.created_at,o.undone_by IS NOT NULL AS undone FROM canteiro.budget_price_updates p JOIN canteiro_auth.users u ON u.id=p.actor_id JOIN canteiro.budget_operations o ON o.tenant_id=p.tenant_id AND o.id=p.operation_id WHERE p.tenant_id=$1 AND p.revision_id=$2 ORDER BY p.created_at DESC, p.id LIMIT 50")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?)
    }

    /// Serviços já atualizados por fator nesta revisão, em atualização não desfeita.
    pub async fn budget_items_already_updated(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT DISTINCT l.item_id FROM canteiro.budget_price_update_lines l JOIN canteiro.budget_price_updates p ON p.tenant_id=l.tenant_id AND p.id=l.update_id JOIN canteiro.budget_operations o ON o.tenant_id=p.tenant_id AND o.id=p.operation_id WHERE l.tenant_id=$1 AND l.revision_id=$2 AND l.item_id=ANY($3) AND o.undone_by IS NULL")
            .bind(tenant).bind(revision).bind(ids).fetch_all(&mut *self.tx).await?)
    }
}
