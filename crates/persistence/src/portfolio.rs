//! Carteira de empreendimentos, obras e ativos (issue 12). A aplicação autoriza e filtra
//! as obras visíveis; o banco acrescenta isolamento por empresa, autoria, códigos únicos
//! na empresa, coordenadas válidas, revisões permanentes de trechos e rateio e a soma
//! exata do rateio no fim da transação. Decimais trafegam como texto.
use crate::auth::{AuthStoreError, AuthTransaction};
use uuid::Uuid;

/// Resultado de inclusão ou alteração com código único ou versão esperada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Done,
    Stale,
    Duplicate,
}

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

/// Endereço e coordenadas já validados.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocationFields {
    pub municipality_code: Option<String>,
    pub cep: Option<String>,
    pub street: Option<String>,
    pub number: Option<String>,
    pub district: Option<String>,
    pub latitude: Option<String>,
    pub longitude: Option<String>,
    pub origin: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkFields {
    pub nature: String,
    pub code: Option<String>,
    pub enterprise_id: Option<Uuid>,
    pub cost_center_id: Option<Uuid>,
    pub description: Option<String>,
    pub road: Option<String>,
    pub dimension: Option<String>,
    pub dimension_unit: Option<String>,
    pub location: LocationFields,
}

/// Obra da empresa: a referência de obra e, se houver, o cadastro da carteira.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredWork {
    pub id: Uuid,
    pub name: String,
    pub nature: Option<String>,
    pub code: Option<String>,
    pub enterprise_id: Option<Uuid>,
    pub enterprise_title: Option<String>,
    pub cost_center_id: Option<Uuid>,
    pub description: Option<String>,
    pub road: Option<String>,
    pub dimension: Option<String>,
    pub dimension_unit: Option<String>,
    pub municipality_code: Option<String>,
    pub municipality_name: Option<String>,
    pub municipality_uf: Option<String>,
    pub cep: Option<String>,
    pub street: Option<String>,
    pub number: Option<String>,
    pub district: Option<String>,
    pub latitude: Option<String>,
    pub longitude: Option<String>,
    pub coordinate_origin: Option<String>,
    pub segments_revision: i64,
    pub allocation_revision: i64,
    pub version: i64,
    pub asset_ids: Vec<Uuid>,
    /// Contratos distintos da obra: vinculados e os que têm a obra como principal.
    pub contract_ids: Vec<Uuid>,
    pub external_ids: Vec<String>,
    pub allocation_dimension: Option<String>,
    pub allocation_unit: Option<String>,
}

const WORKS: &str = "SELECT s.id,s.name,w.nature,w.code,w.enterprise_id,e.title AS enterprise_title,w.cost_center_id,w.description,w.road,\
 w.dimension::text AS dimension,w.dimension_unit,w.municipality_code,m.name AS municipality_name,m.uf AS municipality_uf,\
 w.cep,w.street,w.number,w.district,w.latitude::text AS latitude,w.longitude::text AS longitude,w.coordinate_origin,\
 coalesce(w.segments_revision,0) AS segments_revision,coalesce(w.allocation_revision,0) AS allocation_revision,coalesce(w.version,0) AS version,\
 ARRAY(SELECT l.target_id FROM canteiro.work_links l WHERE l.tenant_id=s.tenant_id AND l.work_id=s.id AND l.kind='asset' AND l.ended_at IS NULL ORDER BY l.created_at,l.id) AS asset_ids,\
 ARRAY(SELECT l.target_id FROM canteiro.work_links l WHERE l.tenant_id=s.tenant_id AND l.work_id=s.id AND l.kind='contract' AND l.ended_at IS NULL \
 UNION SELECT c.id FROM canteiro.access_scopes c WHERE c.tenant_id=s.tenant_id AND c.parent_id=s.id AND c.kind='contract' ORDER BY 1) AS contract_ids,\
 ARRAY(SELECT x.system || ': ' || x.value FROM canteiro.work_external_ids x WHERE x.tenant_id=s.tenant_id AND x.work_id=s.id AND x.ended_at IS NULL ORDER BY x.created_at,x.id) AS external_ids,\
 a.dimension::text AS allocation_dimension,a.dimension_unit AS allocation_unit \
 FROM canteiro.access_scopes s LEFT JOIN canteiro.works w ON w.tenant_id=s.tenant_id AND w.id=s.id \
 LEFT JOIN canteiro.enterprises e ON e.tenant_id=w.tenant_id AND e.id=w.enterprise_id \
 LEFT JOIN canteiro_ref.municipalities m ON m.code=w.municipality_code \
 LEFT JOIN canteiro.work_allocations a ON a.tenant_id=w.tenant_id AND a.work_id=w.id AND a.revision=w.allocation_revision \
 WHERE s.tenant_id=$1 AND s.kind='work' AND ($2::uuid IS NULL OR s.id=$2)";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredLink {
    pub id: Uuid,
    pub kind: String,
    pub target_id: Uuid,
    pub label: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredExternalId {
    pub id: Uuid,
    pub system: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredSegment {
    pub position: i32,
    pub code: String,
    pub parent_code: Option<String>,
    pub description: Option<String>,
    pub municipality_code: Option<String>,
    pub start_chainage: Option<String>,
    pub end_chainage: Option<String>,
    pub extension: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredAllocationLine {
    pub position: i32,
    pub municipality_code: String,
    pub name: String,
    pub uf: String,
    pub percent: String,
    pub dimension: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredCostCenter {
    pub id: Uuid,
    pub code: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnterpriseFields {
    pub title: String,
    pub code: Option<String>,
    pub client_party_id: Option<Uuid>,
    pub cost_center_id: Option<Uuid>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredEnterprise {
    pub id: Uuid,
    pub title: String,
    pub code: Option<String>,
    pub client_party_id: Option<Uuid>,
    pub client: Option<String>,
    pub cost_center_id: Option<Uuid>,
    pub cost_center: Option<String>,
    pub description: Option<String>,
    pub version: i64,
    pub works: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetFields {
    pub name: String,
    pub kind: String,
    pub tenure: String,
    pub holder_party_id: Option<Uuid>,
    pub location: LocationFields,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredAsset {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub tenure: String,
    pub holder_party_id: Option<Uuid>,
    pub holder: Option<String>,
    pub municipality_code: Option<String>,
    pub municipality: Option<String>,
    pub cep: Option<String>,
    pub street: Option<String>,
    pub number: Option<String>,
    pub district: Option<String>,
    pub latitude: Option<String>,
    pub longitude: Option<String>,
    pub coordinate_origin: Option<String>,
    pub version: i64,
    pub works: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredMunicipality {
    pub code: String,
    pub name: String,
    pub uf: String,
}

impl AuthTransaction {
    /// Todas as obras da empresa (no máximo 500 referências), com o cadastro da carteira
    /// quando existe. A aplicação filtra as visíveis antes de qualquer uso.
    pub async fn portfolio_works(
        &mut self,
        tenant: Uuid,
        only: Option<Uuid>,
    ) -> Result<Vec<StoredWork>, AuthStoreError> {
        let query = format!("{WORKS} ORDER BY lower(s.name),s.id");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(only)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Confere a referência e trava o cadastro da obra para o ato; devolve a versão (0 sem
    /// cadastro). Referências não são apagadas; a inclusão concorrente do cadastro é
    /// resolvida pela chave primária.
    pub async fn portfolio_lock_work(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<i64>, AuthStoreError> {
        let scope: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM canteiro.access_scopes WHERE tenant_id=$1 AND id=$2 AND kind='work'",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?;
        if scope.is_none() {
            return Ok(None);
        }
        let version: Option<i64> = sqlx::query_scalar(
            "SELECT version FROM canteiro.works WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(Some(version.unwrap_or(0)))
    }

    /// Inclui o cadastro da obra. `Stale` quando outro ato incluiu antes.
    pub async fn portfolio_insert_work(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        fields: &WorkFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let l = &fields.location;
        let result = sqlx::query("INSERT INTO canteiro.works(tenant_id,id,nature,code,enterprise_id,cost_center_id,description,road,dimension,dimension_unit,municipality_code,cep,street,number,district,latitude,longitude,coordinate_origin,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::numeric,$10,$11,$12,$13,$14,$15,$16::numeric,$17::numeric,$18,$19,$19) ON CONFLICT (tenant_id,id) DO NOTHING")
            .bind(tenant).bind(id).bind(&fields.nature).bind(&fields.code).bind(fields.enterprise_id)
            .bind(fields.cost_center_id).bind(&fields.description).bind(&fields.road).bind(&fields.dimension)
            .bind(&fields.dimension_unit).bind(&l.municipality_code).bind(&l.cep).bind(&l.street).bind(&l.number)
            .bind(&l.district).bind(&l.latitude).bind(&l.longitude).bind(&l.origin).bind(actor)
            .execute(&mut *self.tx).await;
        // Cadastro incluído por outro ato: versão antiga. Código repetido: duplicidade.
        saved(result)
    }

    pub async fn portfolio_update_work(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        fields: &WorkFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let l = &fields.location;
        let result = sqlx::query("UPDATE canteiro.works SET nature=$4,code=$5,enterprise_id=$6,cost_center_id=$7,description=$8,road=$9,dimension=$10::numeric,dimension_unit=$11,municipality_code=$12,cep=$13,street=$14,number=$15,district=$16,latitude=$17::numeric,longitude=$18::numeric,coordinate_origin=$19,updated_by=$20,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&fields.nature).bind(&fields.code).bind(fields.enterprise_id)
            .bind(fields.cost_center_id).bind(&fields.description).bind(&fields.road).bind(&fields.dimension)
            .bind(&fields.dimension_unit).bind(&l.municipality_code).bind(&l.cep).bind(&l.street).bind(&l.number)
            .bind(&l.district).bind(&l.latitude).bind(&l.longitude).bind(&l.origin).bind(actor)
            .execute(&mut *self.tx).await;
        saved(result)
    }

    /// Avança a versão da obra ao gravar trechos, rateio ou vínculos.
    pub async fn portfolio_bump_work(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        segments_revision: Option<i64>,
        allocation_revision: Option<i64>,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.works SET segments_revision=coalesce($4,segments_revision),allocation_revision=coalesce($5,allocation_revision),updated_by=$6,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(segments_revision).bind(allocation_revision).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn portfolio_insert_segments(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        revision: i64,
        segments: &[StoredSegment],
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        for s in segments {
            sqlx::query("INSERT INTO canteiro.work_segments(tenant_id,work_id,revision,position,code,parent_code,description,municipality_code,start_chainage,end_chainage,extension,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::numeric,$10::numeric,$11::numeric,$12)")
                .bind(tenant).bind(work).bind(revision).bind(s.position).bind(&s.code).bind(&s.parent_code)
                .bind(&s.description).bind(&s.municipality_code).bind(&s.start_chainage).bind(&s.end_chainage)
                .bind(&s.extension).bind(actor).execute(&mut *self.tx).await?;
        }
        Ok(())
    }

    pub async fn portfolio_segments(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        revision: i64,
    ) -> Result<Vec<StoredSegment>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT position,code,parent_code,description,municipality_code,start_chainage::text AS start_chainage,end_chainage::text AS end_chainage,extension::text AS extension FROM canteiro.work_segments WHERE tenant_id=$1 AND work_id=$2 AND revision=$3 ORDER BY position")
            .bind(tenant).bind(work).bind(revision).fetch_all(&mut *self.tx).await?)
    }

    /// Nova revisão do rateio: cabeçalho e linhas. A soma é conferida no fim da transação.
    pub async fn portfolio_insert_allocation(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        revision: i64,
        total: Option<(&str, &str)>,
        lines: &[(String, String, Option<String>)],
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.work_allocations(tenant_id,work_id,revision,dimension,dimension_unit,created_by) VALUES($1,$2,$3,$4::numeric,$5,$6)")
            .bind(tenant).bind(work).bind(revision).bind(total.map(|t| t.0)).bind(total.map(|t| t.1)).bind(actor)
            .execute(&mut *self.tx).await?;
        for (position, (municipality, percent, dimension)) in lines.iter().enumerate() {
            sqlx::query("INSERT INTO canteiro.work_allocation_lines(tenant_id,work_id,revision,position,municipality_code,percent,dimension,created_by) VALUES($1,$2,$3,$4,$5,$6::numeric,$7::numeric,$8)")
                .bind(tenant).bind(work).bind(revision).bind(position as i32 + 1).bind(municipality)
                .bind(percent).bind(dimension).bind(actor).execute(&mut *self.tx).await?;
        }
        Ok(())
    }

    pub async fn portfolio_allocation_lines(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        revision: i64,
    ) -> Result<Vec<StoredAllocationLine>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT l.position,l.municipality_code,m.name,m.uf,l.percent::text AS percent,l.dimension::text AS dimension FROM canteiro.work_allocation_lines l JOIN canteiro_ref.municipalities m ON m.code=l.municipality_code WHERE l.tenant_id=$1 AND l.work_id=$2 AND l.revision=$3 ORDER BY l.position")
            .bind(tenant).bind(work).bind(revision).fetch_all(&mut *self.tx).await?)
    }

    /// Vínculos vigentes (ativos e contratos) e contratos cuja obra principal é esta.
    pub async fn portfolio_links(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<StoredLink>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT l.id,l.kind,l.target_id,coalesce(a.name,c.name) AS label FROM canteiro.work_links l LEFT JOIN canteiro.assets a ON a.tenant_id=l.tenant_id AND a.id=l.asset_id LEFT JOIN canteiro.access_scopes c ON c.tenant_id=l.tenant_id AND c.id=l.contract_id WHERE l.tenant_id=$1 AND l.work_id=$2 AND l.ended_at IS NULL \
            UNION ALL SELECT c.id,'principal',c.id,c.name FROM canteiro.access_scopes c WHERE c.tenant_id=$1 AND c.parent_id=$2 AND c.kind='contract' ORDER BY 2,4,1")
            .bind(tenant).bind(work).fetch_all(&mut *self.tx).await?)
    }

    /// Inclui o vínculo; falso quando já há vínculo vigente igual.
    pub async fn portfolio_insert_link(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        work: Uuid,
        kind: &str,
        target: Uuid,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.work_links(tenant_id,id,work_id,kind,target_id,created_by) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(id).bind(work).bind(kind).bind(target).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Encerra o vínculo vigente da obra; devolve o que foi encerrado.
    pub async fn portfolio_end_link(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        id: Uuid,
        reason: &str,
        actor: Uuid,
    ) -> Result<Option<StoredLink>, AuthStoreError> {
        Ok(sqlx::query_as("WITH ended AS (UPDATE canteiro.work_links SET ended_at=clock_timestamp(),ended_by=$5,end_reason=$4 WHERE tenant_id=$1 AND work_id=$2 AND id=$3 AND ended_at IS NULL RETURNING id,kind,target_id,asset_id,contract_id,tenant_id) \
            SELECT e.id,e.kind,e.target_id,coalesce(a.name,c.name) AS label FROM ended e LEFT JOIN canteiro.assets a ON a.tenant_id=e.tenant_id AND a.id=e.asset_id LEFT JOIN canteiro.access_scopes c ON c.tenant_id=e.tenant_id AND c.id=e.contract_id")
            .bind(tenant).bind(work).bind(id).bind(reason).bind(actor)
            .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn portfolio_external_ids(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<StoredExternalId>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,system,value FROM canteiro.work_external_ids WHERE tenant_id=$1 AND work_id=$2 AND ended_at IS NULL ORDER BY created_at,id")
            .bind(tenant).bind(work).fetch_all(&mut *self.tx).await?)
    }

    /// Falso quando a mesma identificação externa já está em uso nesta empresa.
    pub async fn portfolio_insert_external_id(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        work: Uuid,
        system: &str,
        value: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.work_external_ids(tenant_id,id,work_id,system,value,created_by) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(id).bind(work).bind(system).bind(value).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn portfolio_end_external_id(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        id: Uuid,
        reason: &str,
        actor: Uuid,
    ) -> Result<Option<StoredExternalId>, AuthStoreError> {
        Ok(sqlx::query_as("UPDATE canteiro.work_external_ids SET ended_at=clock_timestamp(),ended_by=$5,end_reason=$4 WHERE tenant_id=$1 AND work_id=$2 AND id=$3 AND ended_at IS NULL RETURNING id,system,value")
            .bind(tenant).bind(work).bind(id).bind(reason).bind(actor)
            .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn portfolio_cost_centers(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredCostCenter>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,code,name FROM canteiro.cost_centers WHERE tenant_id=$1 ORDER BY code",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn portfolio_insert_cost_center(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        code: &str,
        name: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.cost_centers(tenant_id,id,code,name,created_by) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(id).bind(code).bind(name).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn portfolio_enterprises(
        &mut self,
        tenant: Uuid,
        lock: Option<Uuid>,
    ) -> Result<Vec<StoredEnterprise>, AuthStoreError> {
        let query = format!(
            "SELECT e.id,e.title,e.code,e.client_party_id,p.name AS client,e.cost_center_id,cc.code || ' ' || cc.name AS cost_center,e.description,e.version,\
            (SELECT count(*) FROM canteiro.works w WHERE w.tenant_id=e.tenant_id AND w.enterprise_id=e.id) AS works \
            FROM canteiro.enterprises e LEFT JOIN canteiro.parties p ON p.tenant_id=e.tenant_id AND p.id=e.client_party_id \
            LEFT JOIN canteiro.cost_centers cc ON cc.tenant_id=e.tenant_id AND cc.id=e.cost_center_id \
            WHERE e.tenant_id=$1 AND ($2::uuid IS NULL OR e.id=$2) ORDER BY lower(e.title),e.id{}",
            if lock.is_some() {
                " FOR UPDATE OF e"
            } else {
                ""
            }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(lock)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn portfolio_insert_enterprise(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        f: &EnterpriseFields,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.enterprises(tenant_id,id,title,code,client_party_id,cost_center_id,description,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$8) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(id).bind(&f.title).bind(&f.code).bind(f.client_party_id).bind(f.cost_center_id)
            .bind(&f.description).bind(actor).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn portfolio_update_enterprise(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        f: &EnterpriseFields,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.enterprises SET title=$4,code=$5,client_party_id=$6,cost_center_id=$7,description=$8,updated_by=$9,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&f.title).bind(&f.code).bind(f.client_party_id)
            .bind(f.cost_center_id).bind(&f.description).bind(actor).execute(&mut *self.tx).await;
        saved(result)
    }

    pub async fn portfolio_assets(
        &mut self,
        tenant: Uuid,
        lock: Option<Uuid>,
    ) -> Result<Vec<StoredAsset>, AuthStoreError> {
        let query = format!(
            "SELECT a.id,a.name,a.kind,a.tenure,a.holder_party_id,p.name AS holder,a.municipality_code,m.name || '/' || m.uf AS municipality,a.cep,a.street,a.number,a.district,\
            a.latitude::text AS latitude,a.longitude::text AS longitude,a.coordinate_origin,a.version,\
            (SELECT count(*) FROM canteiro.work_links l WHERE l.tenant_id=a.tenant_id AND l.asset_id=a.id AND l.ended_at IS NULL) AS works \
            FROM canteiro.assets a LEFT JOIN canteiro.parties p ON p.tenant_id=a.tenant_id AND p.id=a.holder_party_id \
            LEFT JOIN canteiro_ref.municipalities m ON m.code=a.municipality_code \
            WHERE a.tenant_id=$1 AND ($2::uuid IS NULL OR a.id=$2) ORDER BY lower(a.name),a.id{}",
            if lock.is_some() {
                " FOR UPDATE OF a"
            } else {
                ""
            }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(lock)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn portfolio_insert_asset(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        f: &AssetFields,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        let l = &f.location;
        sqlx::query("INSERT INTO canteiro.assets(tenant_id,id,name,kind,tenure,holder_party_id,municipality_code,cep,street,number,district,latitude,longitude,coordinate_origin,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::numeric,$13::numeric,$14,$15,$15)")
            .bind(tenant).bind(id).bind(&f.name).bind(&f.kind).bind(&f.tenure).bind(f.holder_party_id)
            .bind(&l.municipality_code).bind(&l.cep).bind(&l.street).bind(&l.number).bind(&l.district)
            .bind(&l.latitude).bind(&l.longitude).bind(&l.origin).bind(actor).execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn portfolio_update_asset(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        f: &AssetFields,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        let l = &f.location;
        Ok(sqlx::query("UPDATE canteiro.assets SET name=$4,kind=$5,tenure=$6,holder_party_id=$7,municipality_code=$8,cep=$9,street=$10,number=$11,district=$12,latitude=$13::numeric,longitude=$14::numeric,coordinate_origin=$15,updated_by=$16,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&f.name).bind(&f.kind).bind(&f.tenure).bind(f.holder_party_id)
            .bind(&l.municipality_code).bind(&l.cep).bind(&l.street).bind(&l.number).bind(&l.district)
            .bind(&l.latitude).bind(&l.longitude).bind(&l.origin).bind(actor).execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Municípios de uma UF (lista para escolha) ou pelos códigos informados.
    pub async fn municipalities(
        &mut self,
        uf: Option<&str>,
        codes: &[String],
    ) -> Result<Vec<StoredMunicipality>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT code,name,uf FROM canteiro_ref.municipalities WHERE ($1::text IS NOT NULL AND uf=$1) OR code=ANY($2) ORDER BY uf,lower(name),code LIMIT 1000")
            .bind(uf).bind(codes).fetch_all(&mut *self.tx).await?)
    }

    /// Partes ativas da empresa, para cliente do empreendimento e titular do ativo.
    pub async fn portfolio_parties(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,name FROM canteiro.parties WHERE tenant_id=$1 AND status='active' ORDER BY search_key,id LIMIT 500")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// A parte existe nesta empresa e está ativa.
    pub async fn portfolio_party_active(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM canteiro.parties WHERE tenant_id=$1 AND id=$2 AND status='active')")
            .bind(tenant).bind(id).fetch_one(&mut *self.tx).await?)
    }
}
