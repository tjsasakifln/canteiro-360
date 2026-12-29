//! Serviços contratados (issue 24; migração 0045; decisão 0022). O banco fotografa os itens
//! da base ao incluir a obra; a aplicação lê, justifica a origem, mantém incidências,
//! rateios e dimensões no rascunho. O banco repete autoria, estado, gestão, imutabilidade
//! da fotografia, lista versionada, ausência de ciclo e prontidão.
use crate::auth::{AuthStoreError, AuthTransaction};
use crate::catalogs::Saved;
use uuid::Uuid;

fn saved(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
) -> Result<Saved, AuthStoreError> {
    match result {
        Ok(done) if done.rows_affected() >= 1 => Ok(Saved::Done),
        Ok(_) => Ok(Saved::Stale),
        Err(sqlx::Error::Database(db)) => match db.code().as_deref() {
            Some("23505") => Ok(Saved::Duplicate),
            Some("23514" | "42501" | "23503" | "23502" | "22P02" | "22003") => Ok(Saved::Refused),
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredService {
    pub id: Uuid,
    pub contract_work_id: Option<Uuid>,
    pub work_id: Option<Uuid>,
    pub kind: String,
    pub position: i32,
    pub group_code: String,
    pub group_title: String,
    pub code: String,
    pub description: String,
    pub unit: Option<String>,
    pub quantity: String,
    pub unit_price: Option<String>,
    pub line_total: String,
    pub price_date: Option<String>,
    pub source_kind: String,
    pub source_number: Option<i32>,
    pub source_origin: Option<String>,
    pub origin_note: Option<String>,
    pub origin_noted_by: Option<Uuid>,
    pub rate: Option<String>,
    pub base_amount: Option<String>,
    pub list_version: Option<i32>,
    pub version: i64,
}

/// Entrada da versão vigente da lista de uma incidência.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredIncidenceEntry {
    pub incidence_id: Uuid,
    pub entry_kind: String,
    pub title_code: Option<String>,
    pub service_id: Option<Uuid>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredAllocation {
    pub service_id: Uuid,
    pub work_id: Uuid,
    pub percent: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDimension {
    pub contract_work_id: Uuid,
    pub unit: String,
    pub quantity: String,
}

/// Campos da incidência gravados pela aplicação (base e total já calculados).
#[derive(Clone, Debug, Default)]
pub struct IncidenceFields {
    pub group_code: String,
    pub group_title: String,
    pub code: String,
    pub description: String,
    pub unit: Option<String>,
    pub rate: String,
    pub base_amount: String,
    pub line_total: String,
}

const SERVICE_COLUMNS: &str = "id, contract_work_id, work_id, kind, position, group_code, group_title, code, description, unit, quantity::text AS quantity, unit_price::text AS unit_price, line_total::text AS line_total, price_date::text AS price_date, source_kind, source_number, source_origin, origin_note, origin_noted_by, rate::text AS rate, base_amount::text AS base_amount, list_version, version";

impl AuthTransaction {
    pub async fn contract_services(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredService>, AuthStoreError> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SERVICE_COLUMNS} FROM canteiro.contract_services WHERE tenant_id=$1 AND contract_id=$2 ORDER BY position"
        )))
        .bind(tenant)
        .bind(contract)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn contract_incidence_entries(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredIncidenceEntry>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT b.incidence_id, b.entry_kind, b.title_code, b.service_id FROM canteiro.contract_incidence_bases b JOIN canteiro.contract_services s ON s.tenant_id=b.tenant_id AND s.id=b.incidence_id AND s.list_version=b.list_version WHERE b.tenant_id=$1 AND s.contract_id=$2 ORDER BY b.entry_kind, b.title_code, b.service_id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_allocations(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredAllocation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT a.service_id, a.work_id, a.percent::text AS percent FROM canteiro.contract_service_allocations a JOIN canteiro.contract_services s ON s.tenant_id=a.tenant_id AND s.id=a.service_id AND s.list_version=a.list_version WHERE a.tenant_id=$1 AND s.contract_id=$2 ORDER BY a.service_id, a.work_id")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    pub async fn contract_dimensions(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<StoredDimension>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.contract_work_id, d.unit, d.quantity::text AS quantity FROM canteiro.contract_work_dimensions d JOIN canteiro.contract_works w ON w.tenant_id=d.tenant_id AND w.id=d.contract_work_id WHERE d.tenant_id=$1 AND w.contract_id=$2 ORDER BY d.contract_work_id, d.unit")
            .bind(tenant).bind(contract).fetch_all(&mut *self.tx).await?)
    }

    /// Prontidão e soma dos serviços conferidas pelo banco (só a quem tem vínculo).
    pub async fn contract_service_checks(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<(bool, Option<String>), AuthStoreError> {
        Ok(sqlx::query_as("SELECT services_ready, services_total::text FROM canteiro.contract_service_checks($1,$2)")
            .bind(tenant).bind(contract).fetch_one(&mut *self.tx).await?)
    }

    pub async fn contract_service_note(
        &mut self,
        tenant: Uuid,
        service: Uuid,
        version: i64,
        note: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.contract_services SET origin_note=$4, origin_noted_by=$5, version=version+1, updated_by=$5 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND kind='priced'")
            .bind(tenant).bind(service).bind(version).bind(note).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_incidence_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        contract: Uuid,
        f: &IncidenceFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_services(tenant_id,id,contract_id,kind,position,group_code,group_title,code,description,unit,quantity,unit_price,line_total,source_kind,rate,base_amount,list_version,list_changed_at,created_by,updated_by) SELECT $1,$2,$3,'incidence',coalesce(max(position),0)+1,$4,$5,$6,$7,$8,1,$9::numeric,$9::numeric,'incidence',$10::numeric,$11::numeric,1,now(),$12,$12 FROM canteiro.contract_services WHERE tenant_id=$1 AND contract_id=$3")
            .bind(tenant).bind(id).bind(contract).bind(&f.group_code).bind(&f.group_title)
            .bind(&f.code).bind(&f.description).bind(&f.unit).bind(&f.line_total).bind(&f.rate)
            .bind(&f.base_amount).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Nova versão da lista com os campos da incidência.
    pub async fn contract_incidence_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        f: &IncidenceFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.contract_services SET group_code=$4, group_title=$5, code=$6, description=$7, unit=$8, unit_price=$9::numeric, line_total=$9::numeric, rate=$10::numeric, base_amount=$11::numeric, list_version=list_version+1, version=version+1, updated_by=$12 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND kind='incidence'")
            .bind(tenant).bind(id).bind(version).bind(&f.group_code).bind(&f.group_title)
            .bind(&f.code).bind(&f.description).bind(&f.unit).bind(&f.line_total).bind(&f.rate)
            .bind(&f.base_amount).bind(actor)
            .execute(&mut *self.tx).await)
    }

    /// Base e total recalculados quando os itens do contrato mudam (a lista não muda).
    pub async fn contract_incidence_values(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        base: &str,
        total: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.contract_services SET base_amount=$3::numeric, unit_price=$4::numeric, line_total=$4::numeric, version=version+1, updated_by=$5 WHERE tenant_id=$1 AND id=$2 AND kind='incidence'")
            .bind(tenant).bind(id).bind(base).bind(total).bind(actor)
            .execute(&mut *self.tx).await)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn contract_incidence_entry(
        &mut self,
        tenant: Uuid,
        incidence: Uuid,
        kind: &str,
        title: Option<&str>,
        service: Option<Uuid>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_incidence_bases(tenant_id,id,incidence_id,list_version,entry_kind,title_code,service_id,created_by) SELECT $1,gen_random_uuid(),$2,s.list_version,$3,$4,$5,$6 FROM canteiro.contract_services s WHERE s.tenant_id=$1 AND s.id=$2")
            .bind(tenant).bind(incidence).bind(kind).bind(title).bind(service).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_allocation_insert(
        &mut self,
        tenant: Uuid,
        incidence: Uuid,
        work: Uuid,
        percent: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.contract_service_allocations(tenant_id,service_id,list_version,work_id,percent,created_by) SELECT $1,$2,s.list_version,$3,$4::numeric,$5 FROM canteiro.contract_services s WHERE s.tenant_id=$1 AND s.id=$2")
            .bind(tenant).bind(incidence).bind(work).bind(percent).bind(actor)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_incidence_delete(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("DELETE FROM canteiro.contract_services WHERE tenant_id=$1 AND id=$2 AND version=$3 AND kind='incidence'")
            .bind(tenant).bind(id).bind(version)
            .execute(&mut *self.tx).await)
    }

    pub async fn contract_dimension_save(
        &mut self,
        tenant: Uuid,
        link: Uuid,
        unit: &str,
        quantity: Option<&str>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = match quantity {
            Some(q) => sqlx::query("INSERT INTO canteiro.contract_work_dimensions(tenant_id,contract_work_id,unit,quantity,created_by) VALUES($1,$2,$3,$4::numeric,$5) ON CONFLICT (tenant_id,contract_work_id,unit) DO UPDATE SET quantity=EXCLUDED.quantity, created_by=EXCLUDED.created_by")
                .bind(tenant).bind(link).bind(unit).bind(q).bind(actor)
                .execute(&mut *self.tx).await,
            None => sqlx::query("DELETE FROM canteiro.contract_work_dimensions WHERE tenant_id=$1 AND contract_work_id=$2 AND unit=$3")
                .bind(tenant).bind(link).bind(unit)
                .execute(&mut *self.tx).await,
        };
        saved(result)
    }
}
