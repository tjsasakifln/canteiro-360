//! Lotes de importação da planilha orçamentária (issue 19; migrações 0033 e 0034). A
//! leitura do arquivo roda na fila, no contexto da empresa, em nome de quem enviou e com
//! a reserva da leitura informada na transação; a prévia, os ajustes e a aplicação rodam
//! como a pessoa que enviou. A gravação em massa de níveis e serviços usa
//! uma instrução por bloco e passa pelos mesmos gatilhos da gravação linha a linha.
use crate::Database;
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::budgets::ItemRow;
use crate::catalogs::Saved;
use chrono::{DateTime, Utc};
use uuid::Uuid;

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
    expected: u64,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() == expected => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(Saved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502") => Ok(Saved::Refused),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Resultado de uma gravação da leitura: valor que o banco recusa por restrição de dado
/// é defeito do arquivo (`Refused`); reserva perdida no meio é `Stale`.
fn read_saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
    expected: u64,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() == expected => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some(c) if c.starts_with("23") || c.starts_with("22") => Ok(Saved::Refused),
            Some("42501") => Ok(Saved::Stale),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Blocos da gravação em massa.
const CHUNK: usize = 1000;

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSheetImport {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub revision_id: Uuid,
    pub file_name: String,
    pub file_kind: String,
    pub file_size: i32,
    pub file_sha256: String,
    pub convention: String,
    pub status: String,
    pub sheet_name: Option<String>,
    pub header_line: Option<i32>,
    /// Texto JSON.
    pub titles: Option<String>,
    /// Texto JSON.
    pub mapping: Option<String>,
    pub row_count: Option<i32>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub applied_version: Option<i64>,
    /// Texto JSON.
    pub applied_summary: Option<String>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub processed_at: Option<DateTime<Utc>>,
    pub decided_at: Option<DateTime<Utc>>,
    /// Texto JSON das notas da leitura.
    pub sheet_notes: Option<String>,
    /// O nome do arquivo foi apagado pelo prazo de guarda.
    pub name_purged: bool,
}

const IMPORT_COLUMNS: &str = "id,budget_id,revision_id,file_name,file_kind,file_size,file_sha256,convention,status,sheet_name,header_line,titles::text AS titles,mapping::text AS mapping,row_count,failure_code,failure_message,applied_version,applied_summary::text AS applied_summary,created_by,created_at,processed_at,decided_at,sheet_notes::text AS sheet_notes,name_purged";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredSheetRow {
    pub line: i32,
    /// Texto JSON das células.
    pub cells: String,
    pub excluded: bool,
}

/// Lote novo, na fila.
pub struct NewSheetImport<'a> {
    pub id: Uuid,
    pub budget_id: Uuid,
    pub revision_id: Uuid,
    pub file_name: &'a str,
    pub file_kind: &'a str,
    pub file_sha256: &'a str,
    pub content: &'a [u8],
    pub convention: &'a str,
}

/// Nível a incluir em massa.
pub struct NodeRow<'a> {
    pub id: Uuid,
    pub kind: &'a str,
    pub parent: Option<Uuid>,
    pub position: i32,
    pub service_group: Option<Uuid>,
    pub title: &'a str,
}

/// Serviço existente com novos valores.
pub struct ItemValues<'a> {
    pub id: Uuid,
    pub description: &'a str,
    pub quantity: &'a str,
    pub unit_price: &'a str,
    pub line_total: &'a str,
}

impl AuthTransaction {
    pub async fn sheet_import_insert(
        &mut self,
        tenant: Uuid,
        new: &NewSheetImport<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.budget_sheet_imports(tenant_id,id,budget_id,revision_id,file_name,file_kind,file_size,file_sha256,content,convention,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
            .bind(tenant).bind(new.id).bind(new.budget_id).bind(new.revision_id).bind(new.file_name).bind(new.file_kind)
            .bind(new.content.len() as i32).bind(new.file_sha256).bind(new.content).bind(new.convention).bind(actor)
            .execute(&mut *self.tx).await, 1)
    }

    /// Lote em aberto da mesma pessoa, revisão e arquivo.
    pub async fn sheet_import_open(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        actor: Uuid,
        sha256: &str,
    ) -> Result<Option<StoredSheetImport>, AuthStoreError> {
        let sql = format!(
            "SELECT {IMPORT_COLUMNS} FROM canteiro.budget_sheet_imports WHERE tenant_id=$1 AND revision_id=$2 AND created_by=$3 AND file_sha256=$4 AND status IN ('queued','ready')"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(revision)
            .bind(actor)
            .bind(sha256)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn sheet_import(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredSheetImport>, AuthStoreError> {
        let sql = format!(
            "SELECT {IMPORT_COLUMNS} FROM canteiro.budget_sheet_imports WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Lotes recentes da pessoa na revisão.
    pub async fn sheet_imports_of(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        actor: Uuid,
        limit: i64,
    ) -> Result<Vec<StoredSheetImport>, AuthStoreError> {
        let sql = format!(
            "SELECT {IMPORT_COLUMNS} FROM canteiro.budget_sheet_imports WHERE tenant_id=$1 AND revision_id=$2 AND created_by=$3 ORDER BY created_at DESC, id LIMIT $4"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(revision)
            .bind(actor)
            .bind(limit)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn sheet_import_rows(
        &mut self,
        tenant: Uuid,
        import: Uuid,
    ) -> Result<Vec<StoredSheetRow>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT line,cells::text AS cells,excluded FROM canteiro.budget_sheet_import_rows WHERE tenant_id=$1 AND import_id=$2 ORDER BY line")
            .bind(tenant).bind(import).fetch_all(&mut *self.tx).await?)
    }

    pub async fn sheet_import_set_mapping(
        &mut self,
        tenant: Uuid,
        import: Uuid,
        mapping: &str,
        convention: &str,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_sheet_imports SET mapping=$3::jsonb,convention=$4 WHERE tenant_id=$1 AND id=$2 AND status='ready'")
            .bind(tenant).bind(import).bind(mapping).bind(convention).execute(&mut *self.tx).await, 1)
    }

    /// Marca ou desmarca linhas como excluídas do lote. Devolve quantas mudaram.
    pub async fn sheet_import_exclude(
        &mut self,
        tenant: Uuid,
        import: Uuid,
        lines: &[i32],
        excluded: bool,
    ) -> Result<Result<u64, Saved>, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.budget_sheet_import_rows SET excluded=$4 WHERE tenant_id=$1 AND import_id=$2 AND line=ANY($3) AND excluded<>$4")
            .bind(tenant).bind(import).bind(lines).bind(excluded).execute(&mut *self.tx).await;
        match result {
            Ok(done) => Ok(Ok(done.rows_affected())),
            Err(e) => saved(Err(e), 0).map(Err),
        }
    }

    pub async fn sheet_import_apply(
        &mut self,
        tenant: Uuid,
        import: Uuid,
        operation: Uuid,
        version: i64,
        summary: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_sheet_imports SET status='applied',applied_operation_id=$3,applied_version=$4,applied_summary=$5::jsonb,decided_by=$6,decided_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND status='ready'")
            .bind(tenant).bind(import).bind(operation).bind(version).bind(summary).bind(actor).execute(&mut *self.tx).await, 1)
    }

    pub async fn sheet_import_discard(
        &mut self,
        tenant: Uuid,
        import: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.budget_sheet_imports SET status='discarded',content=NULL,decided_by=$3,decided_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND status IN ('queued','ready','failed')")
            .bind(tenant).bind(import).bind(actor).execute(&mut *self.tx).await, 1)
    }

    /// Níveis novos, todos do mesmo tipo (pais antes dos filhos).
    pub async fn budget_nodes_insert_many(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        rows: &[NodeRow<'_>],
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        for chunk in rows.chunks(CHUNK) {
            let ids: Vec<Uuid> = chunk.iter().map(|r| r.id).collect();
            let kinds: Vec<&str> = chunk.iter().map(|r| r.kind).collect();
            let parents: Vec<Option<Uuid>> = chunk.iter().map(|r| r.parent).collect();
            let positions: Vec<i32> = chunk.iter().map(|r| r.position).collect();
            let groups: Vec<Option<Uuid>> = chunk.iter().map(|r| r.service_group).collect();
            let titles: Vec<&str> = chunk.iter().map(|r| r.title).collect();
            let done = saved(sqlx::query("INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,service_group_id,title,created_by) SELECT $1,u.id,$2,u.kind,u.parent,u.position,u.grp,u.title,$9 FROM unnest($3::uuid[],$4::text[],$5::uuid[],$6::integer[],$7::uuid[],$8::text[]) AS u(id,kind,parent,position,grp,title)")
                .bind(tenant).bind(revision).bind(&ids).bind(&kinds).bind(&parents).bind(&positions).bind(&groups).bind(&titles).bind(actor)
                .execute(&mut *self.tx).await, chunk.len() as u64)?;
            if done != Saved::Done {
                return Ok(done);
            }
        }
        Ok(Saved::Done)
    }

    pub async fn budget_nodes_rename_many(
        &mut self,
        tenant: Uuid,
        rows: &[(Uuid, &str)],
    ) -> Result<Saved, AuthStoreError> {
        for chunk in rows.chunks(CHUNK) {
            let ids: Vec<Uuid> = chunk.iter().map(|r| r.0).collect();
            let titles: Vec<&str> = chunk.iter().map(|r| r.1).collect();
            let done = saved(sqlx::query("UPDATE canteiro.budget_nodes n SET title=u.title FROM unnest($2::uuid[],$3::text[]) AS u(id,title) WHERE n.tenant_id=$1 AND n.id=u.id AND n.removed_at IS NULL")
                .bind(tenant).bind(&ids).bind(&titles).execute(&mut *self.tx).await, chunk.len() as u64)?;
            if done != Saved::Done {
                return Ok(done);
            }
        }
        Ok(Saved::Done)
    }

    pub async fn budget_items_insert_many(
        &mut self,
        tenant: Uuid,
        rows: &[ItemRow<'_>],
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        for chunk in rows.chunks(CHUNK) {
            let col = |f: fn(&ItemRow<'_>) -> String| chunk.iter().map(f).collect::<Vec<String>>();
            let ids: Vec<Uuid> = chunk.iter().map(|r| r.id).collect();
            let nodes: Vec<Uuid> = chunk.iter().map(|r| r.node_id).collect();
            let positions: Vec<i32> = chunk.iter().map(|r| r.position).collect();
            let revision = chunk.first().map(|r| r.revision_id).unwrap_or_default();
            let done = saved(sqlx::query("INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,created_by) SELECT $1,u.id,$2,u.node,u.position,u.code,u.description,u.unit,u.quantity::numeric,u.unit_price::numeric,u.line_total::numeric,'manual',$11 FROM unnest($3::uuid[],$4::uuid[],$5::integer[],$6::text[],$7::text[],$8::text[],$9::text[],$10::text[],$12::text[]) AS u(id,node,position,code,description,unit,quantity,unit_price,line_total)")
                .bind(tenant).bind(revision).bind(&ids).bind(&nodes).bind(&positions)
                .bind(col(|r| r.code.to_owned())).bind(col(|r| r.description.to_owned())).bind(col(|r| r.unit.to_owned()))
                .bind(col(|r| r.quantity.to_owned())).bind(col(|r| r.unit_price.to_owned())).bind(actor).bind(col(|r| r.line_total.to_owned()))
                .execute(&mut *self.tx).await, chunk.len() as u64)?;
            if done != Saved::Done {
                return Ok(done);
            }
        }
        Ok(Saved::Done)
    }

    pub async fn budget_items_update_many(
        &mut self,
        tenant: Uuid,
        rows: &[ItemValues<'_>],
    ) -> Result<Saved, AuthStoreError> {
        for chunk in rows.chunks(CHUNK) {
            let ids: Vec<Uuid> = chunk.iter().map(|r| r.id).collect();
            let description: Vec<&str> = chunk.iter().map(|r| r.description).collect();
            let quantity: Vec<&str> = chunk.iter().map(|r| r.quantity).collect();
            let unit_price: Vec<&str> = chunk.iter().map(|r| r.unit_price).collect();
            let line_total: Vec<&str> = chunk.iter().map(|r| r.line_total).collect();
            let done = saved(sqlx::query("UPDATE canteiro.budget_items i SET description=u.description,quantity=u.quantity::numeric,unit_price=u.unit_price::numeric,line_total=u.line_total::numeric FROM unnest($2::uuid[],$3::text[],$4::text[],$5::text[],$6::text[]) AS u(id,description,quantity,unit_price,line_total) WHERE i.tenant_id=$1 AND i.id=u.id AND i.removed_at IS NULL")
                .bind(tenant).bind(&ids).bind(&description).bind(&quantity).bind(&unit_price).bind(&line_total)
                .execute(&mut *self.tx).await, chunk.len() as u64)?;
            if done != Saved::Done {
                return Ok(done);
            }
        }
        Ok(Saved::Done)
    }
}

/// Lote reservado pela leitura.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ClaimedSheetImport {
    pub attempts: i32,
    pub file_kind: String,
    pub file_name: String,
    pub content: Vec<u8>,
}

/// Lote na fila: empresa, lote e quem enviou.
#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct QueuedSheetImport {
    pub tenant_id: Uuid,
    pub id: Uuid,
    pub created_by: Uuid,
}

/// O que a leitura grava no lote.
pub struct ReadSheet<'a> {
    pub sheet: &'a str,
    pub header_line: i32,
    pub titles: &'a str,
    pub mapping: &'a str,
    pub notes: &'a str,
    pub rows: &'a [(i32, String)],
}

/// Leitura dos lotes na fila, no contexto da empresa de cada lote e em nome de quem o
/// enviou. Sem autor, o banco não mostra nem muda lote nenhum; com o autor, só a reserva
/// da leitura vigente (`canteiro.sheet_lease`) grava linhas e tira o lote da fila.
#[derive(Clone)]
pub struct BudgetSheetJobs {
    database: Database,
}

impl BudgetSheetJobs {
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Transação da leitura: empresa, autor do lote e, depois de reservado, a reserva.
    pub async fn begin(
        &self,
        tenant: Uuid,
        author: Uuid,
        lease: Option<Uuid>,
    ) -> Result<AuthTransaction, AuthStoreError> {
        let mut tx = self.database.pool.begin().await?;
        sqlx::query("SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id',$2,true), set_config('canteiro.operation_id',$3,true), set_config('canteiro.sheet_lease',$4,true)")
            .bind(tenant.to_string()).bind(author.to_string()).bind(Uuid::new_v4().to_string())
            .bind(lease.map(|l| l.to_string()).unwrap_or_default())
            .execute(&mut *tx).await?;
        Ok(AuthTransaction { tx })
    }

    pub async fn ready(&self, limit: i32) -> Result<Vec<QueuedSheetImport>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT tenant_id,id,created_by FROM canteiro.budget_sheet_imports_waiting($1)",
        )
        .bind(limit)
        .fetch_all(&self.database.pool)
        .await?)
    }

    /// Prazos de guarda: encerra lotes abertos vencidos e apaga nomes de arquivo antigos.
    pub async fn expire(&self, limit: i32) -> Result<i32, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.budget_sheet_imports_expire($1)")
                .bind(limit)
                .fetch_one(&self.database.pool)
                .await?,
        )
    }

    /// Reserva o lote por prazo e conta a tentativa. Outro leitor não o pega.
    pub async fn claim(
        &self,
        queued: QueuedSheetImport,
        lease: Uuid,
        seconds: i32,
    ) -> Result<Option<ClaimedSheetImport>, AuthStoreError> {
        let mut tx = self
            .begin(queued.tenant_id, queued.created_by, None)
            .await?;
        let claimed = sqlx::query_as("WITH selected AS (SELECT tenant_id,id FROM canteiro.budget_sheet_imports WHERE tenant_id=$1 AND id=$2 AND status='queued' AND (lease_until IS NULL OR lease_until<=clock_timestamp()) FOR UPDATE SKIP LOCKED) UPDATE canteiro.budget_sheet_imports i SET lease=$3,lease_until=clock_timestamp()+($4::integer * interval '1 second'),attempts=least(attempts+1,10) FROM selected WHERE i.tenant_id=selected.tenant_id AND i.id=selected.id RETURNING i.attempts,i.file_kind,i.file_name,i.content")
            .bind(queued.tenant_id).bind(queued.id).bind(lease).bind(seconds.clamp(10, 3600))
            .fetch_optional(&mut *tx.tx).await?;
        tx.commit().await?;
        Ok(claimed)
    }

    /// Grava as linhas lidas e deixa o lote pronto, se a reserva ainda vale. Valor que o
    /// banco recusa (linha repetida, fora das restrições) devolve `Refused`: o defeito é
    /// do arquivo, e nada fica gravado.
    pub async fn finish_ready(
        &self,
        queued: QueuedSheetImport,
        lease: Uuid,
        read: &ReadSheet<'_>,
    ) -> Result<Saved, AuthStoreError> {
        let (tenant, id) = (queued.tenant_id, queued.id);
        let mut tx = self.begin(tenant, queued.created_by, Some(lease)).await?;
        let live: Option<Uuid> = sqlx::query_scalar("SELECT id FROM canteiro.budget_sheet_imports WHERE tenant_id=$1 AND id=$2 AND status='queued' AND lease=$3 AND lease_until>clock_timestamp() FOR UPDATE")
            .bind(tenant).bind(id).bind(lease).fetch_optional(&mut *tx.tx).await?;
        if live.is_none() {
            return Ok(Saved::Stale);
        }
        for chunk in read.rows.chunks(CHUNK) {
            let lines: Vec<i32> = chunk.iter().map(|r| r.0).collect();
            let cells: Vec<&str> = chunk.iter().map(|r| r.1.as_str()).collect();
            let done = read_saved(sqlx::query("INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) SELECT $1,$2,u.line,u.cells::jsonb FROM unnest($3::integer[],$4::text[]) AS u(line,cells)")
                .bind(tenant).bind(id).bind(&lines).bind(&cells).execute(&mut *tx.tx).await, chunk.len() as u64)?;
            if done != Saved::Done {
                return Ok(done);
            }
        }
        let done = read_saved(sqlx::query("UPDATE canteiro.budget_sheet_imports SET status='ready',content=NULL,sheet_name=$4,header_line=$5,titles=$6::jsonb,mapping=$7::jsonb,sheet_notes=$8::jsonb,row_count=$9,lease=NULL,lease_until=NULL,processed_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND lease=$3")
            .bind(tenant).bind(id).bind(lease).bind(read.sheet).bind(read.header_line).bind(read.titles).bind(read.mapping).bind(read.notes).bind(read.rows.len() as i32)
            .execute(&mut *tx.tx).await, 1)?;
        if done == Saved::Done {
            tx.commit().await?;
        }
        Ok(done)
    }

    /// Encerra o lote como recusado, com o motivo, se a reserva ainda vale.
    pub async fn finish_failed(
        &self,
        queued: QueuedSheetImport,
        lease: Uuid,
        code: &str,
        message: &str,
    ) -> Result<bool, AuthStoreError> {
        let mut tx = self
            .begin(queued.tenant_id, queued.created_by, Some(lease))
            .await?;
        let done = read_saved(sqlx::query("UPDATE canteiro.budget_sheet_imports SET status='failed',content=NULL,failure_code=$4,failure_message=$5,lease=NULL,lease_until=NULL,processed_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND status='queued' AND lease=$3")
            .bind(queued.tenant_id).bind(queued.id).bind(lease).bind(code).bind(message)
            .execute(&mut *tx.tx).await, 1)?;
        if done == Saved::Done {
            tx.commit().await?;
        }
        Ok(done == Saved::Done)
    }
}
