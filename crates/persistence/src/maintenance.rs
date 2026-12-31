//! Manutenção: gravações acrescentadas ao histórico e leituras já projetadas.
//! As leituras devolvem JSON montado no banco, com decimais como texto.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::Date;
use uuid::Uuid;

pub struct MaintenanceOperation<'a> {
    pub tenant: Uuid,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
}

pub struct LotWrite<'a> {
    pub contract: Uuid,
    pub lot: Uuid,
    pub version: i64,
    pub state: &'a str,
    pub name: &'a str,
    pub supplier: Uuid,
    pub regime: &'a str,
    pub limit: &'a str,
    pub bdi: &'a str,
    pub discount: &'a str,
    pub terms_version: i64,
}

pub struct LoadWrite<'a> {
    pub lot: Uuid,
    pub sequence: i64,
    pub lot_version: i64,
    pub terms_version: i64,
    pub catalog: &'a str,
    pub edition: i32,
    /// Vazio no regime por valor, que recebe a edição inteira.
    pub codes: &'a [String],
    pub quantities: &'a [String],
}

pub struct LinkWrite<'a> {
    pub id: Uuid,
    pub work: Uuid,
    pub user: Uuid,
    pub role: &'a str,
    pub starts_on: Date,
    pub ends_on: Option<Date>,
    pub approval_limit: Option<String>,
    /// Fornecedora que a executora representa.
    pub supplier: Option<Uuid>,
}

pub struct RequestWrite<'a> {
    pub work: Uuid,
    pub request: Uuid,
    pub version: i64,
    pub sequence: i64,
    pub state: &'a str,
    pub author: Uuid,
    pub kind: &'a str,
    pub priority: &'a str,
    pub observed_on: Date,
    pub description: &'a str,
    pub photos: &'a str,
}

pub struct OrderWrite<'a> {
    pub work: Uuid,
    pub request: Uuid,
    pub contract: Uuid,
    pub lot: Uuid,
    pub order: Uuid,
    pub version: i64,
    pub state: &'a str,
    pub content: i64,
    pub authorized: Option<i64>,
    pub total: &'a str,
    pub due_on: Date,
    pub author: Uuid,
}

pub struct ReportWrite<'a> {
    pub work: Uuid,
    pub contract: Uuid,
    pub order: Uuid,
    pub id: Uuid,
    pub content: i64,
    pub performed_on: Date,
    pub photos: &'a str,
}

pub struct MeasurementWrite<'a> {
    pub contract: Uuid,
    pub lot: Uuid,
    pub work: Uuid,
    pub measurement: Uuid,
    pub version: i64,
    pub sequence: i64,
    pub state: &'a str,
    pub amount: &'a str,
    pub billing: Option<Uuid>,
}

const ORDER_JSON: &str = "SELECT jsonb_build_object('id',o.order_id,'version',o.version,'state',o.state,'lot',o.lot_id,'supplier',l.supplier_id,
    'lot_name',l.name,'supplier_name',p.name,'total',o.total::TEXT,
    'reserved',canteiro.maintenance_order_reserved(o.tenant_id,o.order_id)::TEXT,
    'consumed',(SELECT COALESCE(SUM(x.amount),0)::TEXT FROM canteiro.maintenance_consumptions x
        WHERE (x.tenant_id,x.order_id)=(o.tenant_id,o.order_id)),
    'due_on',o.due_on,'author',o.author_id,
    'items',i.items,'authorized',i.authorized)::TEXT
  FROM canteiro.maintenance_orders o
  JOIN canteiro.maintenance_lots l ON (l.tenant_id,l.lot_id)=(o.tenant_id,o.lot_id)
  JOIN canteiro.parties p ON (p.tenant_id,p.id)=(l.tenant_id,l.supplier_id)
  CROSS JOIN LATERAL (SELECT
     COALESCE(jsonb_agg(s.item ORDER BY s.code) FILTER (WHERE s.content=o.content),'[]') AS items,
     COALESCE(jsonb_agg(s.item ORDER BY s.code) FILTER (WHERE s.content=o.authorized),'[]') AS authorized
     FROM (SELECT i.content,i.code,jsonb_build_object('code',i.code,'description',i.description,'unit',i.unit,
        'unit_price',i.unit_price::TEXT,'quantity',trim_scale(i.quantity)::TEXT,'amount',i.amount::TEXT,
        'executed',(SELECT trim_scale(COALESCE(SUM(x.quantity),0))::TEXT FROM canteiro.maintenance_consumptions x
            WHERE (x.tenant_id,x.order_id,x.code)=(i.tenant_id,i.order_id,i.code)),
        'informed',(SELECT trim_scale(COALESCE(SUM(x.quantity),0))::TEXT FROM canteiro.maintenance_report_items x
            JOIN canteiro.maintenance_reports r ON (r.tenant_id,r.id)=(x.tenant_id,x.report_id)
            WHERE (r.tenant_id,r.order_id,x.code)=(i.tenant_id,i.order_id,i.code)
              AND canteiro.maintenance_report_outcome(r.tenant_id,r.id)<>'refused')) AS item
        FROM canteiro.maintenance_order_items i WHERE (i.tenant_id,i.order_id)=(o.tenant_id,o.order_id)) s) i
  WHERE o.tenant_id=$1 AND ";

const REPORT_JSON: &str = "SELECT jsonb_build_object('id',r.id,'performed_on',r.performed_on,'reason',r.reason,
    'outcome',canteiro.maintenance_report_outcome(r.tenant_id,r.id),'author',u.email,'evidence',r.photos,
    'version',(SELECT count(*) FROM canteiro.maintenance_report_decisions d WHERE (d.tenant_id,d.report_id)=(r.tenant_id,r.id)),
    'decision',(SELECT d.reason FROM canteiro.maintenance_report_decisions d
        WHERE (d.tenant_id,d.report_id)=(r.tenant_id,r.id) ORDER BY d.version DESC LIMIT 1),
    'items',(SELECT jsonb_agg(jsonb_build_object('code',i.code,'quantity',trim_scale(i.quantity)::TEXT) ORDER BY i.code)
        FROM canteiro.maintenance_report_items i WHERE (i.tenant_id,i.report_id)=(r.tenant_id,r.id)),
    'amount',(SELECT COALESCE(SUM(x.amount),0)::TEXT FROM canteiro.maintenance_consumptions x
        WHERE (x.tenant_id,x.report_id)=(r.tenant_id,r.id)),
    'measurement',(SELECT v.sequence FROM canteiro.maintenance_measurement_reports m
        JOIN canteiro.maintenance_measurements v ON (v.tenant_id,v.measurement_id)=(m.tenant_id,m.measurement_id)
        WHERE (m.tenant_id,m.report_id)=(r.tenant_id,r.id) AND v.state<>'cancelled'))::TEXT
  FROM canteiro.maintenance_reports r JOIN canteiro_auth.users u ON u.id=r.actor_id
  WHERE r.tenant_id=$1 AND ";

const REQUEST_JSON: &str = "SELECT jsonb_build_object('id',r.request_id,'version',r.version,'sequence',r.sequence,
    'state',r.state,'author',r.author_id,'kind',r.kind,'priority',r.priority,'observed_on',r.observed_on,
    'description',r.description,'photos',r.photos,
    'order_state',(SELECT o.state FROM canteiro.maintenance_orders o
        WHERE (o.tenant_id,o.request_id)=(r.tenant_id,r.request_id) ORDER BY (o.state='cancelled'),o.recorded_at DESC LIMIT 1))::TEXT
  FROM canteiro.maintenance_requests r WHERE r.tenant_id=$1 AND ";

impl AuthTransaction {
    async fn rows(
        &mut self,
        sql: String,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(tenant)
            .bind(id)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn maintenance_lock(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT canteiro.maintenance_lock($1,$2)")
            .bind(tenant)
            .bind(contract)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn contract_current_value(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.contract_current_value($1,$2)::TEXT")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Autor, conteúdo e resultado de uma tentativa anterior com a mesma chave.
    pub async fn maintenance_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Vec<u8>, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,lot_id FROM canteiro.maintenance_lot_versions WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,lot_id FROM canteiro.maintenance_catalog_loads WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,id FROM canteiro.maintenance_links WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,link_id FROM canteiro.maintenance_link_ends WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,request_id FROM canteiro.maintenance_request_versions WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,order_id FROM canteiro.maintenance_order_versions WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,id FROM canteiro.maintenance_reports WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,report_id FROM canteiro.maintenance_report_decisions WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT actor_id,fingerprint,measurement_id FROM canteiro.maintenance_measurement_versions WHERE (tenant_id,operation_key)=($1,$2)
             LIMIT 1",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_lots(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            "SELECT jsonb_build_object('id',l.lot_id,'version',l.version,'terms_version',l.terms_version,'state',l.state,
                'terms',jsonb_build_object('name',l.name,'supplier',l.supplier_id,'regime',l.regime,
                    'limit',l.credit_limit::TEXT,'bdi',trim_scale(l.bdi)::TEXT,'discount',trim_scale(l.discount)::TEXT),
                'supplier_name',p.name,
                'balance',jsonb_build_object('limit',b.credit_limit::TEXT,'consumed',b.consumed::TEXT,'reserved',b.reserved::TEXT),
                'available',b.available::TEXT,
                'measured',(SELECT COALESCE(SUM(m.amount),0)::TEXT FROM canteiro.maintenance_measurements m
                    WHERE (m.tenant_id,m.lot_id)=(l.tenant_id,l.lot_id) AND m.state<>'cancelled'),
                'loads',(SELECT COALESCE(jsonb_agg(jsonb_build_object('sequence',c.sequence,'catalog',c.catalog_id,'edition',c.edition,
                    'competence',c.competence,'items',c.items,'reason',c.reason,
                    'recorded_on',(c.recorded_at AT TIME ZONE 'America/Sao_Paulo')::DATE,
                    'current',c.terms_version=l.terms_version) ORDER BY c.sequence DESC),'[]')
                    FROM canteiro.maintenance_catalog_loads c WHERE (c.tenant_id,c.lot_id)=(l.tenant_id,l.lot_id)),
                'price_count',(SELECT count(*) FROM canteiro.maintenance_prices i WHERE (i.tenant_id,i.lot_id)=(l.tenant_id,l.lot_id)),
                'prices','[]'::JSONB)::TEXT
             FROM canteiro.maintenance_lots l JOIN canteiro.parties p ON (p.tenant_id,p.id)=(l.tenant_id,l.supplier_id)
             CROSS JOIN LATERAL canteiro.maintenance_lot_balance(l.tenant_id,l.lot_id) b
             WHERE l.tenant_id=$1 AND l.contract_id=$2 ORDER BY lower(l.name),l.lot_id".into(),
            tenant,
            contract,
        )
        .await
    }

    /// Preços vigentes do lote. Sem códigos, devolve os primeiros 200.
    pub async fn maintenance_prices(
        &mut self,
        tenant: Uuid,
        lot: Uuid,
        codes: Option<&[String]>,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object('code',i.code,'description',i.description,'unit',i.unit,'sequence',i.sequence,
                'reference_price',i.reference_price::TEXT,'unit_price',i.unit_price::TEXT,'competence',i.competence,
                'available',trim_scale(canteiro.maintenance_quantity_available(i.tenant_id,i.lot_id,i.code))::TEXT)::TEXT
             FROM canteiro.maintenance_prices i WHERE (i.tenant_id,i.lot_id)=($1,$2) AND ($3::TEXT[] IS NULL OR i.code=ANY($3))
             ORDER BY i.code LIMIT CASE WHEN $3::TEXT[] IS NULL THEN 200 ELSE 500 END",
        )
        .bind(tenant)
        .bind(lot)
        .bind(codes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_lot_insert(
        &mut self,
        w: &LotWrite<'_>,
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.maintenance_lot_versions
               (tenant_id,contract_id,lot_id,version,state,name,supplier_id,regime,credit_limit,bdi,discount,terms_version,
                actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::NUMERIC,$10::NUMERIC,$11::NUMERIC,$12,$13,$14,$15,$16)",
        )
        .bind(o.tenant)
        .bind(w.contract)
        .bind(w.lot)
        .bind(w.version)
        .bind(w.state)
        .bind(w.name)
        .bind(w.supplier)
        .bind(w.regime)
        .bind(w.limit)
        .bind(w.bdi)
        .bind(w.discount)
        .bind(w.terms_version)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Copia a edição com o preço do lote. Devolve quantos itens entraram.
    pub async fn maintenance_load_insert(
        &mut self,
        w: &LoadWrite<'_>,
        o: &MaintenanceOperation<'_>,
    ) -> Result<u64, AuthStoreError> {
        let items = sqlx::query(
            "INSERT INTO canteiro.maintenance_catalog_items
               (tenant_id,lot_id,sequence,code,description,unit,reference_price,unit_price,quantity,actor_id)
             SELECT i.tenant_id,l.lot_id,$3,i.code,i.description,i.unit,i.price,
                round(i.price*(1+l.bdi/100)*(1-l.discount/100),6),q.quantity::NUMERIC,$8
             FROM canteiro.cost_catalog_items i
             JOIN canteiro.maintenance_lots l ON (l.tenant_id,l.lot_id)=($1,$2)
             LEFT JOIN unnest($6::TEXT[],$7::TEXT[]) AS q(code,quantity) ON q.code=i.code
             WHERE (i.tenant_id,i.catalog_id,i.edition)=($1,$4,$5) AND (cardinality($6::TEXT[])=0 OR q.code IS NOT NULL)",
        )
        .bind(o.tenant)
        .bind(w.lot)
        .bind(w.sequence)
        .bind(w.catalog)
        .bind(w.edition)
        .bind(w.codes)
        .bind(w.quantities)
        .bind(o.actor)
        .execute(&mut *self.tx)
        .await?
        .rows_affected();
        if items == 0 {
            return Ok(0);
        }
        sqlx::query(
            "INSERT INTO canteiro.maintenance_catalog_loads
               (tenant_id,lot_id,sequence,lot_version,terms_version,catalog_id,edition,competence,items,
                actor_id,operation_key,fingerprint,reason)
             SELECT $1,$2,$3,$4,$5,e.catalog_id,e.edition,e.competence,$8,$9,$10,$11,$12
             FROM canteiro.cost_catalog_editions e WHERE (e.tenant_id,e.catalog_id,e.edition)=($1,$6,$7)",
        )
        .bind(o.tenant)
        .bind(w.lot)
        .bind(w.sequence)
        .bind(w.lot_version)
        .bind(w.terms_version)
        .bind(w.catalog)
        .bind(w.edition)
        .bind(i64::try_from(items).unwrap_or(i64::MAX))
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(items)
    }

    pub async fn maintenance_roles(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        user: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT r FROM unnest(ARRAY['requester','coordinator','inspector','executor']) r
             WHERE canteiro.maintenance_role($1,$2,$3,r)",
        )
        .bind(tenant)
        .bind(work)
        .bind(user)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Ativos em que a pessoa tem algum papel vigente.
    pub async fn maintenance_linked_works(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT l.work_id FROM canteiro.maintenance_links l
             WHERE (l.tenant_id,l.user_id)=($1,$2) AND canteiro.maintenance_role($1,l.work_id,$2,l.role)",
        )
        .bind(tenant)
        .bind(user)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_links(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            "SELECT jsonb_build_object('id',l.id,'user',l.user_id,'email',u.email,'role',l.role,'starts_on',l.starts_on,
                'ends_on',LEAST(l.ends_on,e.ended_on),'approval_limit',l.approval_limit::TEXT,
                'supplier_name',(SELECT p.name FROM canteiro.parties p WHERE (p.tenant_id,p.id)=(l.tenant_id,l.supplier_id)),
                'active',e.link_id IS NULL AND (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
                    BETWEEN l.starts_on AND COALESCE(l.ends_on,'infinity'))::TEXT
             FROM canteiro.maintenance_links l JOIN canteiro_auth.users u ON u.id=l.user_id
             LEFT JOIN canteiro.maintenance_link_ends e ON (e.tenant_id,e.link_id)=(l.tenant_id,l.id)
             WHERE l.tenant_id=$1 AND l.work_id=$2 ORDER BY (e.link_id IS NOT NULL),l.role,lower(u.email),l.starts_on".into(),
            tenant,
            work,
        )
        .await
    }

    pub async fn maintenance_link_insert(
        &mut self,
        w: &LinkWrite<'_>,
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.maintenance_links
               (tenant_id,id,work_id,user_id,role,starts_on,ends_on,approval_limit,actor_id,operation_key,fingerprint,reason,supplier_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8::NUMERIC,$9,$10,$11,$12,$13)",
        )
        .bind(o.tenant)
        .bind(w.id)
        .bind(w.work)
        .bind(w.user)
        .bind(w.role)
        .bind(w.starts_on)
        .bind(w.ends_on)
        .bind(&w.approval_limit)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .bind(w.supplier)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Falso quando o vínculo não é deste ativo ou já terminou.
    pub async fn maintenance_link_end(
        &mut self,
        work: Uuid,
        link: Uuid,
        on: Date,
        o: &MaintenanceOperation<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.maintenance_link_ends(tenant_id,link_id,ended_on,actor_id,operation_key,fingerprint,reason)
             SELECT l.tenant_id,l.id,$4,$5,$6,$7,$8 FROM canteiro.maintenance_links l
             WHERE (l.tenant_id,l.work_id,l.id)=($1,$2,$3) AND $4>=l.starts_on
             ON CONFLICT DO NOTHING",
        )
        .bind(o.tenant)
        .bind(work)
        .bind(link)
        .bind(on)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    pub async fn maintenance_requests(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            format!("{REQUEST_JSON} r.work_id=$2 AND r.state<>'discarded' ORDER BY r.sequence DESC LIMIT 200"),
            tenant,
            work,
        )
        .await
    }

    pub async fn maintenance_request(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Option<(Uuid, String)>, AuthStoreError> {
        let Some(work) = sqlx::query_scalar(
            "SELECT work_id FROM canteiro.maintenance_requests WHERE (tenant_id,request_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(request)
        .fetch_optional(&mut *self.tx)
        .await?
        else {
            return Ok(None);
        };
        Ok(self
            .rows(format!("{REQUEST_JSON} r.request_id=$2"), tenant, request)
            .await?
            .pop()
            .map(|row| (work, row)))
    }

    pub async fn maintenance_next_request(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<i64, AuthStoreError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::TEXT||$2::TEXT,56))")
            .bind(tenant)
            .bind(work)
            .execute(&mut *self.tx)
            .await?;
        Ok(sqlx::query_scalar(
            "SELECT 1+COALESCE(max(sequence),0) FROM canteiro.maintenance_request_versions WHERE (tenant_id,work_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(work)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_request_insert(
        &mut self,
        w: &RequestWrite<'_>,
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.maintenance_request_versions
               (tenant_id,work_id,request_id,version,sequence,state,author_id,kind,priority,observed_on,description,photos,
                actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::JSONB,$13,$14,$15,$16)",
        )
        .bind(o.tenant)
        .bind(w.work)
        .bind(w.request)
        .bind(w.version)
        .bind(w.sequence)
        .bind(w.state)
        .bind(w.author)
        .bind(w.kind)
        .bind(w.priority)
        .bind(w.observed_on)
        .bind(w.description)
        .bind(w.photos)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Histórico de um pedido ou de uma ordem, conforme a tabela.
    pub async fn maintenance_steps(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        orders: bool,
    ) -> Result<Vec<String>, AuthStoreError> {
        let source = if orders {
            "canteiro.maintenance_order_versions v JOIN canteiro_auth.users u ON u.id=v.actor_id
             WHERE v.tenant_id=$1 AND v.order_id=$2"
        } else {
            "canteiro.maintenance_request_versions v JOIN canteiro_auth.users u ON u.id=v.actor_id
             WHERE v.tenant_id=$1 AND v.request_id=$2"
        };
        self.rows(
            format!("SELECT jsonb_build_object('version',v.version,'state',v.state,'author',u.email,'reason',v.reason,
                'recorded_at',to_char(v.recorded_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))::TEXT FROM {source} ORDER BY v.version"),
            tenant,
            id,
        )
        .await
    }

    /// Imagens do ativo que podem ilustrar o pedido ou a execução.
    pub async fn maintenance_evidence(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            "SELECT jsonb_build_object('reference',jsonb_build_object('id',f.document_id,'version',f.version::TEXT),
                'name',f.file_name,'sha256',f.sha256)::TEXT
             FROM canteiro.documents d JOIN canteiro.document_versions f ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
             WHERE d.tenant_id=$1 AND d.scope_id=$2 AND f.content_type IN ('image/jpeg','image/png')
             ORDER BY f.created_at DESC,f.document_id LIMIT 200".into(),
            tenant,
            work,
        )
        .await
    }

    /// Lotes liberados dos contratos vinculados ao ativo.
    pub async fn maintenance_work_lots(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<(Uuid, Uuid, String, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT l.lot_id,l.contract_id,l.name||' · '||p.name,b.available::TEXT
             FROM canteiro.maintenance_lots l JOIN canteiro.parties p ON (p.tenant_id,p.id)=(l.tenant_id,l.supplier_id)
             JOIN canteiro.portfolio_contract_links c ON (c.tenant_id,c.contract_id)=(l.tenant_id,l.contract_id)
             CROSS JOIN LATERAL canteiro.maintenance_lot_balance(l.tenant_id,l.lot_id) b
             WHERE l.tenant_id=$1 AND c.work_id=$2 AND l.state='active'
               AND canteiro.contract_closed_on(l.tenant_id,l.contract_id) IS NULL
             ORDER BY lower(l.name),l.lot_id",
        )
        .bind(tenant)
        .bind(work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_orders(
        &mut self,
        tenant: Uuid,
        request: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            format!(
                "{ORDER_JSON} o.request_id=$2 ORDER BY (o.state='cancelled'),o.recorded_at DESC"
            ),
            tenant,
            request,
        )
        .await
    }

    /// Obra, pedido, contrato, conteúdo e autorização, junto do retrato da ordem.
    pub async fn maintenance_order(
        &mut self,
        tenant: Uuid,
        order: Uuid,
    ) -> Result<Option<(StoredOrder, String)>, AuthStoreError> {
        let Some(row) = sqlx::query_as::<_, StoredOrder>(
            "SELECT work_id,request_id,contract_id,lot_id,version,state,content,authorized,total::TEXT AS total,due_on,author_id
             FROM canteiro.maintenance_orders WHERE (tenant_id,order_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(order)
        .fetch_optional(&mut *self.tx)
        .await?
        else {
            return Ok(None);
        };
        Ok(self
            .rows(format!("{ORDER_JSON} o.order_id=$2"), tenant, order)
            .await?
            .pop()
            .map(|json| (row, json)))
    }

    pub async fn maintenance_order_items_insert(
        &mut self,
        order: Uuid,
        content: i64,
        lot: Uuid,
        items: &[(String, i64, String)],
        o: &MaintenanceOperation<'_>,
    ) -> Result<u64, AuthStoreError> {
        let (mut codes, mut loads, mut quantities) = (vec![], vec![], vec![]);
        for (code, load, quantity) in items {
            codes.push(code.as_str());
            loads.push(*load);
            quantities.push(quantity.as_str());
        }
        Ok(sqlx::query(
            "INSERT INTO canteiro.maintenance_order_items
               (tenant_id,order_id,content,code,lot_id,sequence,description,unit,unit_price,quantity,amount,actor_id)
             SELECT i.tenant_id,$2,$3,i.code,i.lot_id,i.sequence,i.description,i.unit,i.unit_price,q.quantity::NUMERIC,
                trunc(q.quantity::NUMERIC*i.unit_price,2),$8
             FROM unnest($5::TEXT[],$6::BIGINT[],$7::TEXT[]) AS q(code,sequence,quantity)
             JOIN canteiro.maintenance_catalog_items i ON (i.tenant_id,i.lot_id,i.sequence,i.code)=($1,$4,q.sequence,q.code)",
        )
        .bind(o.tenant)
        .bind(order)
        .bind(content)
        .bind(lot)
        .bind(codes)
        .bind(loads)
        .bind(quantities)
        .bind(o.actor)
        .execute(&mut *self.tx)
        .await?
        .rows_affected())
    }

    /// Carga e quantidade de cada serviço em uma versão da ordem.
    pub async fn maintenance_order_content(
        &mut self,
        tenant: Uuid,
        order: Uuid,
        content: i64,
    ) -> Result<Vec<(String, i64, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT code,sequence,quantity::TEXT FROM canteiro.maintenance_order_items
             WHERE (tenant_id,order_id,content)=($1,$2,$3) ORDER BY code",
        )
        .bind(tenant)
        .bind(order)
        .bind(content)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_order_insert(
        &mut self,
        w: &OrderWrite<'_>,
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.maintenance_order_versions
               (tenant_id,work_id,request_id,contract_id,lot_id,order_id,version,state,content,authorized,total,due_on,author_id,
                actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::NUMERIC,$12,$13,$14,$15,$16,$17)",
        )
        .bind(o.tenant)
        .bind(w.work)
        .bind(w.request)
        .bind(w.contract)
        .bind(w.lot)
        .bind(w.order)
        .bind(w.version)
        .bind(w.state)
        .bind(w.content)
        .bind(w.authorized)
        .bind(w.total)
        .bind(w.due_on)
        .bind(w.author)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn maintenance_reports(
        &mut self,
        tenant: Uuid,
        order: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            format!("{REPORT_JSON} r.order_id=$2 ORDER BY r.performed_on DESC,r.recorded_at DESC"),
            tenant,
            order,
        )
        .await
    }

    /// Execuções confirmadas do ativo que ainda não estão em medição.
    pub async fn maintenance_measurable(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            format!("{REPORT_JSON} r.work_id=$2 AND canteiro.maintenance_report_outcome(r.tenant_id,r.id)='confirmed'
              AND NOT EXISTS (SELECT 1 FROM canteiro.maintenance_measurement_reports m
                JOIN canteiro.maintenance_measurements v ON (v.tenant_id,v.measurement_id)=(m.tenant_id,m.measurement_id)
                WHERE (m.tenant_id,m.report_id)=(r.tenant_id,r.id) AND v.state<>'cancelled')
              ORDER BY r.performed_on,r.recorded_at LIMIT 200"),
            tenant,
            work,
        )
        .await
    }

    /// Obra, contrato, lote, número de decisões e valor confirmado da execução.
    pub async fn maintenance_report(
        &mut self,
        tenant: Uuid,
        report: Uuid,
    ) -> Result<Option<(Uuid, Uuid, Uuid, i64, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.work_id,r.contract_id,o.lot_id,
                (SELECT count(*) FROM canteiro.maintenance_report_decisions d WHERE (d.tenant_id,d.report_id)=(r.tenant_id,r.id)),
                (SELECT COALESCE(SUM(x.amount),0)::TEXT FROM canteiro.maintenance_consumptions x
                    WHERE (x.tenant_id,x.report_id)=(r.tenant_id,r.id))
             FROM canteiro.maintenance_reports r JOIN canteiro.maintenance_orders o ON (o.tenant_id,o.order_id)=(r.tenant_id,r.order_id)
             WHERE (r.tenant_id,r.id)=($1,$2)",
        )
        .bind(tenant)
        .bind(report)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_report_insert(
        &mut self,
        w: &ReportWrite<'_>,
        items: &[(String, String)],
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        let (codes, quantities): (Vec<&str>, Vec<&str>) =
            items.iter().map(|(c, q)| (c.as_str(), q.as_str())).unzip();
        sqlx::query(
            "INSERT INTO canteiro.maintenance_report_items(tenant_id,report_id,code,quantity,actor_id)
             SELECT $1,$2,q.code,q.quantity::NUMERIC,$5 FROM unnest($3::TEXT[],$4::TEXT[]) AS q(code,quantity)",
        )
        .bind(o.tenant)
        .bind(w.id)
        .bind(codes)
        .bind(quantities)
        .bind(o.actor)
        .execute(&mut *self.tx)
        .await?;
        sqlx::query(
            "INSERT INTO canteiro.maintenance_reports
               (tenant_id,work_id,contract_id,order_id,id,content,performed_on,photos,actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8::JSONB,$9,$10,$11,$12)",
        )
        .bind(o.tenant)
        .bind(w.work)
        .bind(w.contract)
        .bind(w.order)
        .bind(w.id)
        .bind(w.content)
        .bind(w.performed_on)
        .bind(w.photos)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn maintenance_decision_insert(
        &mut self,
        report: Uuid,
        version: i64,
        outcome: &str,
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.maintenance_report_decisions
               (tenant_id,report_id,version,outcome,actor_id,operation_key,fingerprint,reason) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
        )
        .bind(o.tenant)
        .bind(report)
        .bind(version)
        .bind(outcome)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn maintenance_measurements(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        self.rows(
            "SELECT jsonb_build_object('id',m.measurement_id,'version',m.version,'sequence',m.sequence,'state',m.state,
                'lot_name',l.name,'amount',m.amount::TEXT,'reason',m.reason,'supplier',l.supplier_id,'contract',m.contract_id,
                'returnable',m.state='billed' AND canteiro.request_outcome(m.tenant_id,m.billing_id) IN ('rejected','withdrawn'),
                'reports',(SELECT count(*) FROM canteiro.maintenance_measurement_reports r
                    WHERE (r.tenant_id,r.measurement_id)=(m.tenant_id,m.measurement_id)))::TEXT
             FROM canteiro.maintenance_measurements m
             JOIN canteiro.maintenance_lots l ON (l.tenant_id,l.lot_id)=(m.tenant_id,m.lot_id)
             WHERE m.tenant_id=$1 AND m.work_id=$2 ORDER BY m.sequence DESC LIMIT 200".into(),
            tenant,
            work,
        )
        .await
    }

    pub async fn maintenance_measurement(
        &mut self,
        tenant: Uuid,
        measurement: Uuid,
    ) -> Result<Option<StoredMaintenanceMeasurement>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT m.contract_id,m.lot_id,m.work_id,m.version,m.sequence,m.state,m.amount::TEXT AS amount,l.supplier_id,
                m.state='billed' AND canteiro.request_outcome(m.tenant_id,m.billing_id) IN ('rejected','withdrawn') AS returnable,
                (SELECT max(r.performed_on) FROM canteiro.maintenance_measurement_reports x
                    JOIN canteiro.maintenance_reports r ON (r.tenant_id,r.id)=(x.tenant_id,x.report_id)
                    WHERE (x.tenant_id,x.measurement_id)=(m.tenant_id,m.measurement_id)) AS performed_on
             FROM canteiro.maintenance_measurements m
             JOIN canteiro.maintenance_lots l ON (l.tenant_id,l.lot_id)=(m.tenant_id,m.lot_id)
             WHERE (m.tenant_id,m.measurement_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(measurement)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_next_measurement(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT 1+COALESCE(max(sequence),0) FROM canteiro.maintenance_measurement_versions WHERE (tenant_id,contract_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_measurement_insert(
        &mut self,
        w: &MeasurementWrite<'_>,
        reports: &[Uuid],
        o: &MaintenanceOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        if !reports.is_empty() {
            sqlx::query(
                "INSERT INTO canteiro.maintenance_measurement_reports(tenant_id,measurement_id,report_id,actor_id)
                 SELECT $1,$2,r,$4 FROM unnest($3::UUID[]) r",
            )
            .bind(o.tenant)
            .bind(w.measurement)
            .bind(reports)
            .bind(o.actor)
            .execute(&mut *self.tx)
            .await?;
        }
        sqlx::query(
            "INSERT INTO canteiro.maintenance_measurement_versions
               (tenant_id,contract_id,lot_id,work_id,measurement_id,version,sequence,state,amount,billing_id,
                actor_id,operation_key,fingerprint,reason)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::NUMERIC,$10,$11,$12,$13,$14)",
        )
        .bind(o.tenant)
        .bind(w.contract)
        .bind(w.lot)
        .bind(w.work)
        .bind(w.measurement)
        .bind(w.version)
        .bind(w.sequence)
        .bind(w.state)
        .bind(w.amount)
        .bind(w.billing)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .bind(o.reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Autorizado, executado, medido e enviado ao financeiro neste ativo.
    pub async fn maintenance_totals(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
               'authorized',COALESCE((SELECT SUM(i.amount) FROM canteiro.maintenance_orders o JOIN canteiro.maintenance_order_items i
                  ON (i.tenant_id,i.order_id,i.content)=(o.tenant_id,o.order_id,o.authorized)
                  WHERE (o.tenant_id,o.work_id)=($1,$2)),0)::TEXT,
               'executed',COALESCE((SELECT SUM(x.amount) FROM canteiro.maintenance_consumptions x
                  JOIN canteiro.maintenance_reports r ON (r.tenant_id,r.id)=(x.tenant_id,x.report_id)
                  WHERE (r.tenant_id,r.work_id)=($1,$2)),0)::TEXT,
               'measured',COALESCE((SELECT SUM(m.amount) FROM canteiro.maintenance_measurements m
                  WHERE (m.tenant_id,m.work_id)=($1,$2) AND m.state<>'cancelled'),0)::TEXT,
               'billed',COALESCE((SELECT SUM(m.amount) FROM canteiro.maintenance_measurements m
                  WHERE (m.tenant_id,m.work_id,m.state)=($1,$2,'billed')),0)::TEXT)::TEXT",
        )
        .bind(tenant)
        .bind(work)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Fornecedoras que a pessoa representa neste ativo, com vínculo vigente.
    pub async fn maintenance_represents(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        user: Uuid,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT l.supplier_id FROM canteiro.maintenance_links l
             WHERE (l.tenant_id,l.work_id,l.user_id)=($1,$2,$3) AND l.supplier_id IS NOT NULL
               AND canteiro.maintenance_executes($1,$2,$3,l.supplier_id)",
        )
        .bind(tenant)
        .bind(work)
        .bind(user)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn maintenance_lot_supplier(
        &mut self,
        tenant: Uuid,
        lot: Uuid,
    ) -> Result<Uuid, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT supplier_id FROM canteiro.maintenance_lots WHERE (tenant_id,lot_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(lot)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Medido e executado pela manutenção em cada contrato e obra.
    pub async fn maintenance_measured(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<(Uuid, Uuid, i64, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT contract_id,work_id,sequence,amount::TEXT FROM canteiro.maintenance_measurements
             WHERE tenant_id=$1 AND contract_id=ANY($2) AND state<>'cancelled' ORDER BY contract_id,sequence",
        )
        .bind(tenant)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }
    pub async fn maintenance_consumed(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(SUM(amount),0)::NUMERIC(38,2)::TEXT FROM canteiro.maintenance_consumptions WHERE (tenant_id,contract_id)=($1,$2)",
        )
        .bind(tenant)
        .bind(contract)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Pessoas com um papel vigente neste ativo.
    pub async fn maintenance_people(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        role: &str,
    ) -> Result<Vec<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT l.user_id FROM canteiro.maintenance_links l
             WHERE (l.tenant_id,l.work_id,l.role)=($1,$2,$3) AND canteiro.maintenance_role($1,$2,l.user_id,$3)",
        )
        .bind(tenant)
        .bind(work)
        .bind(role)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn member_choices(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT m.user_id,u.email FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id
             WHERE m.tenant_id=$1 AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())
             ORDER BY lower(u.email) LIMIT 500",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredOrder {
    pub work_id: Uuid,
    pub request_id: Uuid,
    pub contract_id: Uuid,
    pub lot_id: Uuid,
    pub version: i64,
    pub state: String,
    pub content: i64,
    pub authorized: Option<i64>,
    pub total: String,
    pub due_on: Date,
    pub author_id: Uuid,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredMaintenanceMeasurement {
    pub contract_id: Uuid,
    pub lot_id: Uuid,
    pub work_id: Uuid,
    pub version: i64,
    pub sequence: i64,
    pub state: String,
    pub amount: String,
    pub supplier_id: Uuid,
    pub returnable: bool,
    pub performed_on: Option<Date>,
}
