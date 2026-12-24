//! Composições, componentes, parâmetros de preço e cálculos registrados (issue 17). A
//! aplicação autoriza, valida e calcula; o banco repete isolamento por empresa, leitura
//! com permissão de catálogo, autoria, publicação por outra pessoa que revisa, revisão
//! publicada e cálculo imutáveis, faixas, base de incidência, unidade com conversão,
//! ciclo e arquivamento com uso (migração 0028). Decimais trafegam como texto canônico.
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

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredParameterSet {
    pub id: Uuid,
    pub name: String,
    pub current_revision: Option<i32>,
    pub version: i64,
}

/// Valores de uma revisão de parâmetros.
#[derive(Clone, Debug, Default, sqlx::FromRow)]
pub struct ParameterFields {
    pub base_month: String,
    pub reference_label: String,
    pub reference_salary: Option<String>,
    pub hours_per_month: Option<String>,
    pub charges_percent: Option<String>,
    pub charges_mode: String,
    pub bdi_percent: String,
    pub bdi_mode: String,
    pub discount_percent: String,
    pub equipment_interest_percent: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredParameterRevision {
    pub set_id: Uuid,
    pub revision: i32,
    pub status: String,
    #[sqlx(flatten)]
    pub fields: ParameterFields,
    pub editors: Vec<Uuid>,
    pub version: i64,
    pub published_by: Option<Uuid>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_by: Uuid,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredComposition {
    pub id: Uuid,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub kind: String,
    pub status: String,
    pub archived_reason: Option<String>,
    pub current_revision: Option<i32>,
    pub version: i64,
}

/// Cabeçalho de uma revisão de composição.
#[derive(Clone, Debug, Default, sqlx::FromRow)]
pub struct RevisionFields {
    pub edition_id: Uuid,
    pub cost_mode: String,
    pub informed_cost: Option<String>,
    pub informed_basis: Option<String>,
    pub informed_origin: Option<String>,
    pub productivity: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredRevision {
    pub composition_id: Uuid,
    pub revision: i32,
    pub status: String,
    #[sqlx(flatten)]
    pub fields: RevisionFields,
    pub editors: Vec<Uuid>,
    pub version: i64,
    pub published_by: Option<Uuid>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_by: Uuid,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredComponent {
    pub position: i32,
    pub kind: String,
    pub category: String,
    pub item_code: Option<String>,
    pub line_unit: Option<String>,
    pub coefficient: Option<String>,
    pub equipment_use: Option<String>,
    pub child_id: Option<Uuid>,
    pub child_revision: Option<i32>,
    pub mass: Option<String>,
    pub distance: Option<String>,
    pub distance_unit: Option<String>,
    pub distance_confirmed: bool,
    pub incidence_rate: Option<String>,
    pub base_positions: Vec<i32>,
    pub base_categories: Vec<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredCalculation {
    pub composition_id: Uuid,
    pub revision: i32,
    pub set_id: Uuid,
    pub set_revision: i32,
    pub basis: String,
    pub direct_cost: String,
    pub unit_price: String,
    pub free: bool,
    pub memory: String,
    pub created_at: DateTime<Utc>,
}

/// Uso de uma composição ou de um item por revisões de outras composições.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredUse {
    pub composition_id: Uuid,
    pub code: String,
    pub revision: i32,
    pub status: String,
}

const PARAM_COLUMNS: &str = "r.set_id,r.revision,r.status,r.base_month::text AS base_month,r.reference_label,r.reference_salary::text AS reference_salary,r.hours_per_month::text AS hours_per_month,r.charges_percent::text AS charges_percent,r.charges_mode,r.bdi_percent::text AS bdi_percent,r.bdi_mode,r.discount_percent::text AS discount_percent,r.equipment_interest_percent::text AS equipment_interest_percent,r.editors,r.version,r.published_by,r.published_at,r.created_by";
const REVISION_COLUMNS: &str = "r.composition_id,r.revision,r.status,r.edition_id,r.cost_mode,r.informed_cost::text AS informed_cost,r.informed_basis,r.informed_origin,r.productivity::text AS productivity,r.editors,r.version,r.published_by,r.published_at,r.created_by";
const COMPONENT_COLUMNS: &str = "position,kind,category,item_code,line_unit,coefficient::text AS coefficient,equipment_use,child_id,child_revision,mass::text AS mass,distance::text AS distance,distance_unit,distance_confirmed,incidence_rate::text AS incidence_rate,base_positions,base_categories";
const COMPOSITION_COLUMNS: &str =
    "id,code,description,unit,kind,status,archived_reason,current_revision,version";

impl AuthTransaction {
    // Conjuntos de parâmetros.

    pub async fn pricing_sets(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredParameterSet>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name,current_revision,version FROM canteiro.pricing_parameter_sets WHERE tenant_id=$1 ORDER BY lower(name)")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Trava o conjunto e devolve a versão.
    pub async fn pricing_set_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredParameterSet>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name,current_revision,version FROM canteiro.pricing_parameter_sets WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn pricing_revisions(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredParameterRevision>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {PARAM_COLUMNS} FROM canteiro.pricing_parameter_revisions r WHERE r.tenant_id=$1 ORDER BY r.set_id,r.revision DESC")))
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    pub async fn pricing_set_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        name: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.pricing_parameter_sets(tenant_id,id,name,created_by) VALUES($1,$2,$3,$4)")
            .bind(tenant).bind(id).bind(name).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn pricing_revision_insert(
        &mut self,
        tenant: Uuid,
        set: Uuid,
        revision: i32,
        f: &ParameterFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.pricing_parameter_revisions(tenant_id,set_id,revision,policy,base_month,reference_label,reference_salary,hours_per_month,charges_percent,charges_mode,bdi_percent,bdi_mode,discount_percent,equipment_interest_percent,editors,created_by) VALUES($1,$2,$3,'C360-PRECO-1',$4::date,$5,$6::numeric,$7::numeric,$8::numeric,$9,$10::numeric,$11,$12::numeric,$13::numeric,ARRAY[$14::uuid],$14)")
            .bind(tenant).bind(set).bind(revision).bind(&f.base_month).bind(&f.reference_label)
            .bind(&f.reference_salary).bind(&f.hours_per_month).bind(&f.charges_percent).bind(&f.charges_mode)
            .bind(&f.bdi_percent).bind(&f.bdi_mode).bind(&f.discount_percent).bind(&f.equipment_interest_percent).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn pricing_revision_update(
        &mut self,
        tenant: Uuid,
        set: Uuid,
        revision: i32,
        expected: i64,
        f: &ParameterFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.pricing_parameter_revisions SET base_month=$5::date,reference_label=$6,reference_salary=$7::numeric,hours_per_month=$8::numeric,charges_percent=$9::numeric,charges_mode=$10,bdi_percent=$11::numeric,bdi_mode=$12,discount_percent=$13::numeric,equipment_interest_percent=$14::numeric,editors=CASE WHEN $15::uuid = ANY(editors) THEN editors ELSE editors||$15::uuid END,version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND set_id=$2 AND revision=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(set).bind(revision).bind(expected).bind(&f.base_month).bind(&f.reference_label)
            .bind(&f.reference_salary).bind(&f.hours_per_month).bind(&f.charges_percent).bind(&f.charges_mode)
            .bind(&f.bdi_percent).bind(&f.bdi_mode).bind(&f.discount_percent).bind(&f.equipment_interest_percent).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Publica a revisão em rascunho, substitui a anterior e aponta o conjunto para ela.
    pub async fn pricing_revision_publish(
        &mut self,
        tenant: Uuid,
        set: Uuid,
        revision: i32,
        expected: i64,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let superseded = saved(sqlx::query("UPDATE canteiro.pricing_parameter_revisions SET status='superseded',version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND set_id=$2 AND status='published'")
            .bind(tenant).bind(set).execute(&mut *self.tx).await)?;
        if superseded == Saved::Refused {
            return Ok(Saved::Refused);
        }
        let done = saved(sqlx::query("UPDATE canteiro.pricing_parameter_revisions SET status='published',published_by=$5,published_at=clock_timestamp(),version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND set_id=$2 AND revision=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(set).bind(revision).bind(expected).bind(actor).execute(&mut *self.tx).await)?;
        if done != Saved::Done {
            return Ok(done);
        }
        saved(sqlx::query("UPDATE canteiro.pricing_parameter_sets SET current_revision=$3,version=version+1 WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(set).bind(revision).execute(&mut *self.tx).await)
    }

    // Composições.

    pub async fn compositions(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredComposition>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COMPOSITION_COLUMNS} FROM canteiro.compositions WHERE tenant_id=$1 ORDER BY upper(code) COLLATE \"C\"")))
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    pub async fn composition_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredComposition>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {COMPOSITION_COLUMNS} FROM canteiro.compositions WHERE tenant_id=$1 AND id=$2 FOR UPDATE")))
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn composition_revisions(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredRevision>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {REVISION_COLUMNS} FROM canteiro.composition_revisions r WHERE r.tenant_id=$1 ORDER BY r.composition_id,r.revision DESC")))
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Componentes de todas as revisões da empresa, para o grafo e os cálculos.
    pub async fn composition_components(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, i32, StoredComponent)>, AuthStoreError> {
        #[derive(sqlx::FromRow)]
        struct Row {
            composition_id: Uuid,
            revision: i32,
            #[sqlx(flatten)]
            component: StoredComponent,
        }
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT composition_id,revision,{COMPONENT_COLUMNS} FROM canteiro.composition_components WHERE tenant_id=$1 ORDER BY composition_id,revision,position")))
            .bind(tenant).fetch_all(&mut *self.tx).await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.composition_id, r.revision, r.component))
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn composition_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        code: &str,
        description: &str,
        unit: &str,
        kind: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.compositions(tenant_id,id,code,description,unit,kind,created_by) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(tenant).bind(id).bind(code).bind(description).bind(unit).bind(kind).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn composition_revision_insert(
        &mut self,
        tenant: Uuid,
        composition: Uuid,
        revision: i32,
        f: &RevisionFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.composition_revisions(tenant_id,composition_id,revision,policy,edition_id,cost_mode,informed_cost,informed_basis,informed_origin,productivity,editors,created_by) VALUES($1,$2,$3,'C360-PRECO-1',$4,$5,$6::numeric,$7,$8,$9::numeric,ARRAY[$10::uuid],$10)")
            .bind(tenant).bind(composition).bind(revision).bind(f.edition_id).bind(&f.cost_mode)
            .bind(&f.informed_cost).bind(&f.informed_basis).bind(&f.informed_origin).bind(&f.productivity).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Atualiza o cabeçalho do rascunho e acumula a autoria.
    #[allow(clippy::too_many_arguments)]
    pub async fn composition_revision_update(
        &mut self,
        tenant: Uuid,
        composition: Uuid,
        revision: i32,
        expected: i64,
        f: &RevisionFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.composition_revisions SET edition_id=$5,cost_mode=$6,informed_cost=$7::numeric,informed_basis=$8,informed_origin=$9,productivity=$10::numeric,editors=CASE WHEN $11::uuid = ANY(editors) THEN editors ELSE editors||$11::uuid END,version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND composition_id=$2 AND revision=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(composition).bind(revision).bind(expected).bind(f.edition_id).bind(&f.cost_mode)
            .bind(&f.informed_cost).bind(&f.informed_basis).bind(&f.informed_origin).bind(&f.productivity).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Troca os componentes do rascunho pelos informados. Chamar depois de atualizar o
    /// cabeçalho (a autoria já inclui quem grava).
    pub async fn composition_components_replace(
        &mut self,
        tenant: Uuid,
        composition: Uuid,
        revision: i32,
        components: &[StoredComponent],
    ) -> Result<Saved, AuthStoreError> {
        let removed = sqlx::query("DELETE FROM canteiro.composition_components WHERE tenant_id=$1 AND composition_id=$2 AND revision=$3")
            .bind(tenant).bind(composition).bind(revision).execute(&mut *self.tx).await;
        if let Err(e) = removed {
            return saved(Err(e));
        }
        for c in components {
            let done = saved(sqlx::query("INSERT INTO canteiro.composition_components(tenant_id,composition_id,revision,position,kind,category,item_code,line_unit,coefficient,equipment_use,child_id,child_revision,mass,distance,distance_unit,distance_confirmed,incidence_rate,base_positions,base_categories) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::numeric,$10,$11,$12,$13::numeric,$14::numeric,$15,$16,$17::numeric,$18,$19)")
                .bind(tenant).bind(composition).bind(revision).bind(c.position).bind(&c.kind).bind(&c.category)
                .bind(&c.item_code).bind(&c.line_unit).bind(&c.coefficient).bind(&c.equipment_use)
                .bind(c.child_id).bind(c.child_revision).bind(&c.mass).bind(&c.distance).bind(&c.distance_unit)
                .bind(c.distance_confirmed).bind(&c.incidence_rate).bind(&c.base_positions).bind(&c.base_categories)
                .execute(&mut *self.tx).await)?;
            if done != Saved::Done {
                return Ok(done);
            }
        }
        Ok(Saved::Done)
    }

    /// Publica o rascunho, substitui a revisão publicada anterior e atualiza a vigente.
    pub async fn composition_revision_publish(
        &mut self,
        tenant: Uuid,
        composition: Uuid,
        revision: i32,
        expected: i64,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let superseded = saved(sqlx::query("UPDATE canteiro.composition_revisions SET status='superseded',version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND composition_id=$2 AND status='published'")
            .bind(tenant).bind(composition).execute(&mut *self.tx).await)?;
        if superseded == Saved::Refused {
            return Ok(Saved::Refused);
        }
        let done = saved(sqlx::query("UPDATE canteiro.composition_revisions SET status='published',published_by=$5,published_at=clock_timestamp(),version=version+1,updated_at=clock_timestamp() WHERE tenant_id=$1 AND composition_id=$2 AND revision=$3 AND version=$4 AND status='draft'")
            .bind(tenant).bind(composition).bind(revision).bind(expected).bind(actor).execute(&mut *self.tx).await)?;
        if done != Saved::Done {
            return Ok(done);
        }
        saved(sqlx::query("UPDATE canteiro.compositions SET current_revision=$3,version=version+1 WHERE tenant_id=$1 AND id=$2")
            .bind(tenant).bind(composition).bind(revision).execute(&mut *self.tx).await)
    }

    pub async fn composition_archive(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        reason: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.compositions SET status='archived',archived_reason=$4,archived_by=$5,archived_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='active'")
            .bind(tenant).bind(id).bind(expected).bind(reason).bind(actor).execute(&mut *self.tx).await)
    }

    /// Serializa as escritas no grafo de composições da empresa (mesma trava da 0028).
    pub async fn composition_graph_lock(&mut self, tenant: Uuid) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext('canteiro.composition_graph'), hashtext($1::text))")
            .bind(tenant).execute(&mut *self.tx).await?;
        Ok(())
    }

    // Cálculos registrados.

    pub async fn composition_calculations(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredCalculation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT composition_id,revision,set_id,set_revision,basis,direct_cost::text AS direct_cost,unit_price::text AS unit_price,free,memory::text AS memory,created_at FROM canteiro.composition_calculations WHERE tenant_id=$1 ORDER BY created_at")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn composition_calculation_insert(
        &mut self,
        tenant: Uuid,
        c: &StoredCalculation,
        hash: &[u8],
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.composition_calculations(tenant_id,id,composition_id,revision,set_id,set_revision,policy,basis,direct_cost,unit_price,free,memory,input_hash,created_by) VALUES($1,$2,$3,$4,$5,$6,'C360-PRECO-1',$7,$8::numeric,$9::numeric,$10,$11::jsonb,$12,$13) ON CONFLICT (tenant_id,composition_id,revision,set_id,set_revision) DO NOTHING")
            .bind(tenant).bind(Uuid::new_v4()).bind(c.composition_id).bind(c.revision).bind(c.set_id).bind(c.set_revision)
            .bind(&c.basis).bind(&c.direct_cost).bind(&c.unit_price).bind(c.free).bind(&c.memory).bind(hash).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// E-mails de quem preparou ou publicou, pelos identificadores, inclusive de quem
    /// teve o vínculo encerrado (revisão 017, M-3).
    pub async fn pricing_people(
        &mut self,
        tenant: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT m.user_id,u.email FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id WHERE m.tenant_id=$1 AND m.user_id=ANY($2)")
            .bind(tenant).bind(ids).fetch_all(&mut *self.tx).await?)
    }

    /// Revisões de composições que usam um código de item, para a consulta de uso.
    pub async fn composition_item_uses(
        &mut self,
        tenant: Uuid,
        code: &str,
    ) -> Result<Vec<StoredUse>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT DISTINCT c.id AS composition_id,c.code,r.revision,r.status FROM canteiro.composition_components k JOIN canteiro.composition_revisions r ON r.tenant_id=k.tenant_id AND r.composition_id=k.composition_id AND r.revision=k.revision JOIN canteiro.compositions c ON c.tenant_id=r.tenant_id AND c.id=r.composition_id WHERE k.tenant_id=$1 AND k.item_code=$2 ORDER BY c.code,r.revision")
            .bind(tenant).bind(code).fetch_all(&mut *self.tx).await?)
    }
}
