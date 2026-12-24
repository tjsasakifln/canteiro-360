//! Catálogos de custos e preços de referência (issue 16). A aplicação autoriza, valida e
//! compara; o banco acrescenta isolamento por empresa, leitura só com permissão de
//! catálogo, autoria, importação em conferência que depois não muda, contagens e hash do
//! conteúdo recalculados, disponibilização de uma vez por outra pessoa com a permissão de
//! revisão e edição disponibilizada imutável (ver migração 0026). Competências trafegam
//! como texto `AAAA-MM-01`; preços como texto canônico com 6 casas.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// Resultado de uma gravação. `Refused` é recusa de uma regra do banco (restrição ou
/// gatilho); a transação fica inutilizável e deve ser desfeita.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Saved {
    Done,
    Stale,
    Duplicate,
    Refused,
}

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() == 1 => Ok(Saved::Done),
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
pub struct StoredCatalog {
    pub id: Uuid,
    pub name: String,
    pub source_name: String,
    pub license_kind: String,
    pub license_holder: Option<String>,
    pub license_reference: Option<String>,
    pub license_url: Option<String>,
    pub license_accessed_on: Option<String>,
    pub license_valid_until: Option<String>,
    pub staleness_months: i16,
    pub version: i64,
    pub created_by: Uuid,
    pub author_email: String,
    pub updated_by: Uuid,
    pub updated_at: DateTime<Utc>,
}

/// Campos validados do catálogo.
#[derive(Clone, Debug)]
pub struct CatalogFields {
    pub name: String,
    pub source_name: String,
    pub license_kind: String,
    pub license_holder: Option<String>,
    pub license_reference: Option<String>,
    pub license_url: Option<String>,
    pub license_accessed_on: Option<String>,
    pub license_valid_until: Option<String>,
    pub staleness_months: i16,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredEdition {
    pub id: Uuid,
    pub catalog_id: Uuid,
    pub competence: String,
    pub uf: String,
    pub municipality_code: Option<String>,
    pub municipality_name: Option<String>,
    pub locality_label: String,
    pub regime: String,
    pub revision: i16,
    pub source_published_on: Option<String>,
    pub status: String,
    pub published_at: Option<DateTime<Utc>>,
    pub published_import_id: Option<Uuid>,
    pub item_count: Option<i32>,
    pub content_hash: Option<Vec<u8>>,
    pub withdrawn_at: Option<DateTime<Utc>>,
    pub withdrawn_reason: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub author_email: String,
    pub publisher_email: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Origem e licença vigentes ao disponibilizar (migração 0029); vazias em preparação.
    pub published_source_name: Option<String>,
    pub published_license_kind: Option<String>,
    pub published_license_holder: Option<String>,
    pub published_license_reference: Option<String>,
    pub published_license_url: Option<String>,
    pub published_license_accessed_on: Option<String>,
    pub published_license_valid_until: Option<String>,
}

const EDITION_SELECT: &str = "SELECT e.id,e.catalog_id,e.competence::text AS competence,e.uf,e.municipality_code,mu.name AS municipality_name,e.locality_label,e.regime,e.revision,e.source_published_on::text AS source_published_on,e.status,e.published_at,e.published_import_id,e.item_count,e.content_hash,e.withdrawn_at,e.withdrawn_reason,e.version,e.created_by,u.email AS author_email,pu.email AS publisher_email,e.created_at,e.published_source_name,e.published_license_kind,e.published_license_holder,e.published_license_reference,e.published_license_url,e.published_license_accessed_on::text AS published_license_accessed_on,e.published_license_valid_until::text AS published_license_valid_until FROM canteiro.catalog_editions e JOIN canteiro_auth.users u ON u.id=e.created_by LEFT JOIN canteiro_auth.users pu ON pu.id=e.published_by LEFT JOIN canteiro_ref.municipalities mu ON mu.code=e.municipality_code";

#[derive(Clone, Debug)]
pub struct EditionFields {
    pub catalog_id: Uuid,
    pub competence: String,
    pub uf: String,
    pub municipality_code: Option<String>,
    pub locality_label: String,
    pub regime: String,
    pub source_published_on: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredImport {
    pub id: Uuid,
    pub edition_id: Uuid,
    pub catalog_id: Uuid,
    pub status: String,
    pub numeric_convention: String,
    pub file_name: String,
    pub file_size: i32,
    pub file_sha256: Vec<u8>,
    pub row_count: Option<i32>,
    pub error_count: Option<i32>,
    pub content_hash: Option<Vec<u8>>,
    pub failure: Option<String>,
    pub discarded_reason: Option<String>,
    pub version: i64,
    pub created_by: Uuid,
    pub author_email: String,
    pub created_at: DateTime<Utc>,
    /// Quem enviou o arquivo: herdado da importação de origem ao conferir de novo.
    pub file_uploaded_by: Uuid,
    pub source_import_id: Option<Uuid>,
}

const IMPORT_SELECT: &str = "SELECT i.id,i.edition_id,i.catalog_id,i.status,i.numeric_convention,i.file_name,i.file_size,i.file_sha256,i.row_count,i.error_count,i.content_hash,i.failure,i.discarded_reason,i.version,i.created_by,u.email AS author_email,i.created_at,i.file_uploaded_by,i.source_import_id FROM canteiro.catalog_imports i JOIN canteiro_auth.users u ON u.id=i.created_by";

/// Linha conferida, pronta para gravar.
#[derive(Clone, Debug, Default)]
pub struct RowFields {
    pub line_number: i32,
    pub code: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub unit: Option<String>,
    pub unit_price: Option<String>,
    pub raw: String,
    pub problems: Vec<String>,
    pub previous_unit: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredRow {
    pub line_number: i32,
    pub code: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub unit: Option<String>,
    pub unit_price: Option<String>,
    pub raw: String,
    pub problems: Vec<String>,
    pub previous_unit: Option<String>,
}

/// Item de uma edição disponibilizada: sempre lido pela edição.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredItem {
    pub code: String,
    pub description: String,
    pub category: String,
    pub unit: String,
    pub unit_price: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredConversion {
    pub id: Uuid,
    pub code: String,
    pub from_unit: String,
    pub to_unit: String,
    pub factor: String,
    pub justification: String,
    pub created_by: Uuid,
    pub author_email: String,
    pub created_at: DateTime<Utc>,
}

/// Valor de um código numa edição disponibilizada, para o histórico do código.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredHistoryPoint {
    pub edition_id: Uuid,
    pub competence: String,
    pub uf: String,
    pub locality_label: String,
    pub regime: String,
    pub revision: i16,
    pub withdrawn: bool,
    pub description: String,
    pub category: String,
    pub unit: String,
    pub unit_price: Option<String>,
}

impl AuthTransaction {
    /// Município da tabela de referência, com a UF.
    pub async fn catalog_municipality(
        &mut self,
        code: &str,
    ) -> Result<Option<(String, String)>, AuthStoreError> {
        Ok(
            sqlx::query_as("SELECT name,uf FROM canteiro_ref.municipalities WHERE code=$1")
                .bind(code)
                .fetch_optional(&mut *self.tx)
                .await?,
        )
    }

    pub async fn catalog_today(&mut self) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT canteiro.catalog_today()::text")
            .fetch_one(&mut *self.tx)
            .await?)
    }

    pub async fn catalogs(&mut self, tenant: Uuid) -> Result<Vec<StoredCatalog>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT c.id,c.name,c.source_name,c.license_kind,c.license_holder,c.license_reference,c.license_url,c.license_accessed_on::text AS license_accessed_on,c.license_valid_until::text AS license_valid_until,c.staleness_months,c.version,c.created_by,u.email AS author_email,c.updated_by,c.updated_at FROM canteiro.cost_catalogs c JOIN canteiro_auth.users u ON u.id=c.created_by WHERE c.tenant_id=$1 ORDER BY lower(c.name)")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Trava o catálogo para alteração (serializa revisões e disponibilizações).
    pub async fn catalog_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<i64>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT version FROM canteiro.cost_catalogs WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn catalog_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        f: &CatalogFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.cost_catalogs(tenant_id,id,name,source_name,license_kind,license_holder,license_reference,license_url,license_accessed_on,license_valid_until,staleness_months,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::date,$10::date,$11,$12,$12)")
            .bind(tenant).bind(id).bind(&f.name).bind(&f.source_name).bind(&f.license_kind)
            .bind(&f.license_holder).bind(&f.license_reference).bind(&f.license_url)
            .bind(&f.license_accessed_on).bind(&f.license_valid_until).bind(f.staleness_months).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn catalog_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        f: &CatalogFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.cost_catalogs SET name=$4,source_name=$5,license_kind=$6,license_holder=$7,license_reference=$8,license_url=$9,license_accessed_on=$10::date,license_valid_until=$11::date,staleness_months=$12,version=version+1,updated_by=$13 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&f.name).bind(&f.source_name).bind(&f.license_kind)
            .bind(&f.license_holder).bind(&f.license_reference).bind(&f.license_url)
            .bind(&f.license_accessed_on).bind(&f.license_valid_until).bind(f.staleness_months).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn catalog_editions(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredEdition>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("{EDITION_SELECT} WHERE e.tenant_id=$1 ORDER BY e.catalog_id,e.uf,e.municipality_code NULLS FIRST,e.regime,e.competence DESC,e.revision DESC")))
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Edição pelo identificador; `lock` trava a linha para alteração.
    pub async fn catalog_edition(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredEdition>, AuthStoreError> {
        let sql = format!(
            "{EDITION_SELECT} WHERE e.tenant_id=$1 AND e.id=$2{}",
            if lock { " FOR UPDATE OF e" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Próxima revisão da mesma competência, localidade e regime. Chamar com o catálogo
    /// travado; o índice único recusa a corrida que escapar.
    pub async fn catalog_next_revision(
        &mut self,
        tenant: Uuid,
        f: &EditionFields,
    ) -> Result<i16, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT (coalesce(max(revision),0)+1)::smallint FROM canteiro.catalog_editions WHERE tenant_id=$1 AND catalog_id=$2 AND competence=$3::date AND uf=$4 AND municipality_code IS NOT DISTINCT FROM $5 AND regime=$6")
            .bind(tenant).bind(f.catalog_id).bind(&f.competence).bind(&f.uf).bind(&f.municipality_code).bind(&f.regime)
            .fetch_one(&mut *self.tx).await?)
    }

    pub async fn catalog_edition_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        f: &EditionFields,
        revision: i16,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.catalog_editions(tenant_id,id,catalog_id,competence,uf,municipality_code,locality_label,regime,revision,source_published_on,created_by,updated_by) VALUES($1,$2,$3,$4::date,$5,$6,$7,$8,$9,$10::date,$11,$11)")
            .bind(tenant).bind(id).bind(f.catalog_id).bind(&f.competence).bind(&f.uf).bind(&f.municipality_code)
            .bind(&f.locality_label).bind(&f.regime).bind(revision).bind(&f.source_published_on).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn catalog_edition_publish(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        import: Uuid,
        item_count: i32,
        hash: &[u8],
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.catalog_editions SET status='published',published_at=clock_timestamp(),published_by=$6,published_import_id=$4,item_count=$5,content_hash=$7,version=version+1,updated_by=$6,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='draft'")
            .bind(tenant).bind(id).bind(expected).bind(import).bind(item_count).bind(actor).bind(hash)
            .execute(&mut *self.tx).await)
    }

    pub async fn catalog_edition_withdraw(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.catalog_editions SET withdrawn_at=clock_timestamp(),withdrawn_by=$5,withdrawn_reason=$4,version=version+1,updated_by=$5,updated_at=clock_timestamp() WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='published' AND withdrawn_at IS NULL")
            .bind(tenant).bind(id).bind(expected).bind(reason).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn catalog_imports_of(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
    ) -> Result<Vec<StoredImport>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{IMPORT_SELECT} WHERE i.tenant_id=$1 AND i.edition_id=$2 ORDER BY i.created_at DESC"
        )))
        .bind(tenant)
        .bind(edition)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn catalog_import(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredImport>, AuthStoreError> {
        let sql = format!(
            "{IMPORT_SELECT} WHERE i.tenant_id=$1 AND i.id=$2{}",
            if lock { " FOR UPDATE OF i" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn catalog_import_file(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<Vec<u8>>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT file_content FROM canteiro.catalog_imports WHERE tenant_id=$1 AND id=$2",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn catalog_import_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        edition: Uuid,
        catalog: Uuid,
        convention: &str,
        file_name: &str,
        content: &[u8],
        sha: &[u8],
        actor: Uuid,
        source: Option<Uuid>,
    ) -> Result<Saved, AuthStoreError> {
        // Sem origem, quem envia é o autor do arquivo; com origem, o banco herda o autor.
        saved(sqlx::query("INSERT INTO canteiro.catalog_imports(tenant_id,id,edition_id,catalog_id,file_format,numeric_convention,file_name,file_size,file_sha256,file_content,created_by,source_import_id) VALUES($1,$2,$3,$4,'C360-CATALOGO-1',$5,$6,$7,$8,$9,$10,$11)")
            .bind(tenant).bind(id).bind(edition).bind(catalog).bind(convention).bind(file_name)
            .bind(i32::try_from(content.len()).unwrap_or(i32::MAX)).bind(sha).bind(content).bind(actor).bind(source)
            .execute(&mut *self.tx).await)
    }

    /// Grava as linhas em lotes, numa só transação com a importação.
    pub async fn catalog_import_rows_insert(
        &mut self,
        tenant: Uuid,
        import: Uuid,
        catalog: Uuid,
        rows: &[RowFields],
    ) -> Result<(), AuthStoreError> {
        for chunk in rows.chunks(1000) {
            let lines: Vec<i32> = chunk.iter().map(|r| r.line_number).collect();
            let codes: Vec<Option<String>> = chunk.iter().map(|r| r.code.clone()).collect();
            let descriptions: Vec<Option<String>> =
                chunk.iter().map(|r| r.description.clone()).collect();
            let categories: Vec<Option<String>> =
                chunk.iter().map(|r| r.category.clone()).collect();
            let units: Vec<Option<String>> = chunk.iter().map(|r| r.unit.clone()).collect();
            let prices: Vec<Option<String>> = chunk.iter().map(|r| r.unit_price.clone()).collect();
            let raws: Vec<String> = chunk.iter().map(|r| r.raw.clone()).collect();
            // Problemas viajam unidos pelo separador de unidade (caractere 31), que não
            // aparece nas mensagens geradas pelo servidor.
            let problems: Vec<String> = chunk.iter().map(|r| r.problems.join("\u{1f}")).collect();
            let previous: Vec<Option<String>> =
                chunk.iter().map(|r| r.previous_unit.clone()).collect();
            sqlx::query("INSERT INTO canteiro.catalog_import_rows(tenant_id,import_id,catalog_id,line_number,code,description,category,unit,unit_price,raw,problems,previous_unit) SELECT $1,$2,$3,l,c,d,k,u,p::numeric(20,6),r,string_to_array(pr,chr(31)),pv FROM UNNEST($4::int[],$5::text[],$6::text[],$7::text[],$8::text[],$9::text[],$10::text[],$11::text[],$12::text[]) AS t(l,c,d,k,u,p,r,pr,pv)")
                .bind(tenant).bind(import).bind(catalog).bind(&lines).bind(&codes).bind(&descriptions)
                .bind(&categories).bind(&units).bind(&prices).bind(&raws).bind(&problems).bind(&previous)
                .execute(&mut *self.tx).await?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn catalog_import_finish(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        status: &str,
        row_count: i32,
        error_count: i32,
        hash: Option<&[u8]>,
        failure: Option<&str>,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.catalog_imports SET status=$3,row_count=$4,error_count=$5,content_hash=$6,failure=$7,version=version+1 WHERE tenant_id=$1 AND id=$2 AND status='validating'")
            .bind(tenant).bind(id).bind(status).bind(row_count).bind(error_count).bind(hash).bind(failure)
            .execute(&mut *self.tx).await)
    }

    pub async fn catalog_import_published(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.catalog_imports SET status='published',version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='ready'")
            .bind(tenant).bind(id).bind(expected)
            .execute(&mut *self.tx).await)
    }

    pub async fn catalog_import_discard(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.catalog_imports SET status='discarded',discarded_at=clock_timestamp(),discarded_by=$5,discarded_reason=$4,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status IN ('ready','invalid','failed')")
            .bind(tenant).bind(id).bind(expected).bind(reason).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Linhas com problema, em ordem de linha.
    pub async fn catalog_import_problems(
        &mut self,
        tenant: Uuid,
        import: Uuid,
        limit: i64,
    ) -> Result<Vec<StoredRow>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT line_number,code,description,category,unit,unit_price::text AS unit_price,raw,problems,previous_unit FROM canteiro.catalog_import_rows WHERE tenant_id=$1 AND import_id=$2 AND cardinality(problems)>0 ORDER BY line_number LIMIT $3")
            .bind(tenant).bind(import).bind(limit).fetch_all(&mut *self.tx).await?)
    }

    /// Linhas válidas por categoria.
    pub async fn catalog_import_counts(
        &mut self,
        tenant: Uuid,
        import: Uuid,
    ) -> Result<Vec<(String, i64)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT category,count(*) FROM canteiro.catalog_import_rows WHERE tenant_id=$1 AND import_id=$2 AND cardinality(problems)=0 GROUP BY category ORDER BY category")
            .bind(tenant).bind(import).fetch_all(&mut *self.tx).await?)
    }

    /// Itens válidos de uma importação (para a prévia da revisão e a comparação).
    pub async fn catalog_import_items(
        &mut self,
        tenant: Uuid,
        import: Uuid,
    ) -> Result<Vec<StoredItem>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT code,description,category,unit,unit_price::text AS unit_price FROM canteiro.catalog_import_rows WHERE tenant_id=$1 AND import_id=$2 AND cardinality(problems)=0 ORDER BY code COLLATE \"C\"")
            .bind(tenant).bind(import).fetch_all(&mut *self.tx).await?)
    }

    /// Itens de uma edição disponibilizada, filtrados e paginados. Sem edição não há item.
    #[allow(clippy::too_many_arguments)]
    pub async fn catalog_items(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
        text: &str,
        category: Option<&str>,
        offset: i64,
        limit: i64,
    ) -> Result<(Vec<StoredItem>, i64), AuthStoreError> {
        let pattern = format!(
            "%{}%",
            text.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let filter = "FROM canteiro.catalog_import_rows r JOIN canteiro.catalog_editions e ON e.tenant_id=r.tenant_id AND e.published_import_id=r.import_id AND e.status='published' WHERE r.tenant_id=$1 AND e.id=$2 AND cardinality(r.problems)=0 AND ($3='%%' OR r.code ILIKE $3 OR r.description ILIKE $3) AND ($4::text IS NULL OR r.category=$4)";
        let total: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {filter}")))
                .bind(tenant)
                .bind(edition)
                .bind(&pattern)
                .bind(category)
                .fetch_one(&mut *self.tx)
                .await?;
        let items = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT r.code,r.description,r.category,r.unit,r.unit_price::text AS unit_price {filter} ORDER BY r.code COLLATE \"C\" OFFSET $5 LIMIT $6")))
            .bind(tenant).bind(edition).bind(&pattern).bind(category).bind(offset).bind(limit)
            .fetch_all(&mut *self.tx).await?;
        Ok((items, total))
    }

    /// Todos os itens de uma edição disponibilizada, para a comparação.
    pub async fn catalog_edition_items(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
    ) -> Result<Vec<StoredItem>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT r.code,r.description,r.category,r.unit,r.unit_price::text AS unit_price FROM canteiro.catalog_import_rows r JOIN canteiro.catalog_editions e ON e.tenant_id=r.tenant_id AND e.published_import_id=r.import_id AND e.status='published' WHERE r.tenant_id=$1 AND e.id=$2 AND cardinality(r.problems)=0 ORDER BY r.code COLLATE \"C\"")
            .bind(tenant).bind(edition).fetch_all(&mut *self.tx).await?)
    }

    /// Categoria e unidade de cada código nas edições já disponibilizadas do catálogo,
    /// lidas pelas edições (como o gatilho da 0029), nunca pela situação da importação.
    pub async fn catalog_published_units(
        &mut self,
        tenant: Uuid,
        catalog: Uuid,
    ) -> Result<Vec<(String, String, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT q.code,q.category,q.unit FROM canteiro.catalog_import_rows q JOIN canteiro.catalog_editions pe ON pe.tenant_id=q.tenant_id AND pe.published_import_id=q.import_id AND pe.status='published' WHERE q.tenant_id=$1 AND pe.catalog_id=$2 AND cardinality(q.problems)=0 GROUP BY q.code,q.category,q.unit")
            .bind(tenant).bind(catalog).fetch_all(&mut *self.tx).await?)
    }

    /// Quem alterou o catálogo depois do instante dado (migração 0032; revisão 018 da
    /// correção 016, M3). A lista vem do registro de alterações, não do último autor.
    pub async fn catalog_changers_since(
        &mut self,
        tenant: Uuid,
        catalog: Uuid,
        since: DateTime<Utc>,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT DISTINCT changed_by FROM canteiro.cost_catalog_changes WHERE tenant_id=$1 AND catalog_id=$2 AND changed_at>$3")
            .bind(tenant).bind(catalog).bind(since).fetch_all(&mut *self.tx).await?)
    }

    /// Quem enviou o mesmo arquivo (mesmo SHA-256) em qualquer importação da edição.
    pub async fn catalog_file_uploaders(
        &mut self,
        tenant: Uuid,
        edition: Uuid,
        sha: &[u8],
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT DISTINCT v.u FROM canteiro.catalog_imports i CROSS JOIN LATERAL (VALUES (i.created_by),(i.file_uploaded_by)) AS v(u) WHERE i.tenant_id=$1 AND i.edition_id=$2 AND i.file_sha256=$3")
            .bind(tenant).bind(edition).bind(sha).fetch_all(&mut *self.tx).await?)
    }

    pub async fn catalog_conversions(
        &mut self,
        tenant: Uuid,
        catalog: Uuid,
    ) -> Result<Vec<StoredConversion>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT c.id,c.code,c.from_unit,c.to_unit,c.factor::text AS factor,c.justification,c.created_by,u.email AS author_email,c.created_at FROM canteiro.catalog_unit_conversions c JOIN canteiro_auth.users u ON u.id=c.created_by WHERE c.tenant_id=$1 AND c.catalog_id=$2 ORDER BY c.code,c.created_at")
            .bind(tenant).bind(catalog).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn catalog_conversion_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        catalog: Uuid,
        code: &str,
        from: &str,
        to: &str,
        factor: &str,
        justification: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.catalog_unit_conversions(tenant_id,id,catalog_id,code,from_unit,to_unit,factor,justification,created_by) VALUES($1,$2,$3,$4,$5,$6,$7::numeric(20,10),$8,$9)")
            .bind(tenant).bind(id).bind(catalog).bind(code).bind(from).bind(to).bind(factor).bind(justification).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Valores de um código em cada edição disponibilizada do catálogo.
    pub async fn catalog_code_history(
        &mut self,
        tenant: Uuid,
        catalog: Uuid,
        code: &str,
    ) -> Result<Vec<StoredHistoryPoint>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT e.id AS edition_id,e.competence::text AS competence,e.uf,e.locality_label,e.regime,e.revision,(e.withdrawn_at IS NOT NULL) AS withdrawn,r.description,r.category,r.unit,r.unit_price::text AS unit_price FROM canteiro.catalog_import_rows r JOIN canteiro.catalog_editions e ON e.tenant_id=r.tenant_id AND e.published_import_id=r.import_id AND e.status='published' WHERE r.tenant_id=$1 AND e.catalog_id=$2 AND r.code=$3 AND cardinality(r.problems)=0 ORDER BY e.competence,e.uf,e.regime,e.revision")
            .bind(tenant).bind(catalog).bind(code).fetch_all(&mut *self.tx).await?)
    }
}
