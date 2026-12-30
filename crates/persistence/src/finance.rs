//! Origens, títulos, documentos, baixas e custo, sem sobrescrever fatos.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

type DocumentRef<'a> = Option<(Uuid, i64, &'a str)>;

#[derive(sqlx::FromRow)]
pub struct StoredReleaseWithoutOrigin {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub amount: String,
    pub sequence: i64,
    pub released_on: Date,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredOrigin {
    pub id: Uuid,
    pub kind: String,
    pub scope_id: Uuid,
    pub contract_id: Option<Uuid>,
    pub direction: String,
    pub party_id: Option<Uuid>,
    pub amount: String,
    pub open: String,
    pub occurred_on: Date,
    pub label: String,
    pub cost_centre: Option<String>,
    pub covered_by_contract: bool,
    pub shares: String,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredCredit {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub direction: String,
    pub kind: String,
    pub label: String,
    pub amount: String,
    pub open: String,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredTitle {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub contract_id: Option<Uuid>,
    pub direction: String,
    pub party_id: Option<Uuid>,
    pub description: String,
    pub gross: String,
    pub net: String,
    pub settled: String,
    pub active: bool,
    pub version: i64,
    pub due_on: Date,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredAllocation {
    pub title_id: Uuid,
    pub origin_id: Uuid,
    pub amount: String,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredDeduction {
    pub title_id: Uuid,
    pub kind: String,
    pub nature: String,
    pub base: Option<String>,
    pub rate: Option<String>,
    pub source_id: Option<Uuid>,
    pub amount: String,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredFiscalDocument {
    pub id: Uuid,
    pub issuer_id: Uuid,
    pub nature: String,
    pub series: String,
    pub number: String,
    pub revision: i32,
    pub issued_on: Date,
    pub amount: String,
    pub external_reference: Option<String>,
    pub titles: Vec<Uuid>,
    pub annulled: bool,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredSettlement {
    pub id: Uuid,
    pub title_id: Uuid,
    pub account_id: Uuid,
    pub reverses_id: Option<Uuid>,
    pub settled_on: Date,
    pub amount: String,
    pub reason: String,
    pub reversed: bool,
    pub reconciled: bool,
    pub recorded_at: OffsetDateTime,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredStatementEntry {
    pub id: Uuid,
    pub account_id: Uuid,
    pub external_id: String,
    pub happened_on: Date,
    pub description: String,
    pub amount: String,
}

#[derive(Clone, sqlx::FromRow)]
pub struct StoredMeasuredTotal {
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub sequence: i64,
    pub base_amount: String,
    pub total_amount: String,
}

pub struct OriginWrite<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub kind: &'a str,
    pub source: Uuid,
    pub scope: Uuid,
    pub contract: Option<Uuid>,
    pub direction: &'a str,
    pub party: Option<Uuid>,
    pub amount: &'a str,
    pub occurred_on: Date,
    pub label: &'a str,
    pub cost_centre: Option<&'a str>,
    pub covered: bool,
    pub shares: &'a str,
    pub actor: Uuid,
}

pub struct TitleWrite<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub scope: Uuid,
    pub contract: Option<Uuid>,
    pub direction: &'a str,
    pub party: Option<Uuid>,
    pub description: &'a str,
    pub gross: String,
    pub net: String,
    pub due_on: Date,
    pub reason: &'a str,
    pub allocations: Vec<(Uuid, String)>,
    pub deductions: Vec<DeductionWrite>,
    pub actor: Uuid,
}

pub struct DeductionWrite {
    pub kind: &'static str,
    pub nature: String,
    pub base: Option<String>,
    pub rate: Option<String>,
    pub source: Option<Uuid>,
    pub amount: String,
}

pub struct FiscalDocumentWrite<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub scope: Uuid,
    pub issuer: Uuid,
    pub nature: &'a str,
    pub series: &'a str,
    pub number: &'a str,
    pub issued_on: Date,
    pub amount: String,
    pub external_reference: Option<&'a str>,
    pub document: DocumentRef<'a>,
    pub titles: Vec<(Uuid, String)>,
    pub actor: Uuid,
}

pub struct SettlementWrite<'a> {
    pub tenant: Uuid,
    pub id: Uuid,
    pub title: Uuid,
    pub account: Uuid,
    pub reverses: Option<Uuid>,
    pub on: Date,
    pub amount: &'a str,
    pub reason: &'a str,
    pub document: DocumentRef<'a>,
    pub actor: Uuid,
}

macro_rules! titles {
    ($suffix:literal) => {
        concat!(
            "SELECT t.id,t.scope_id,t.contract_id,t.direction,t.party_id,t.description,t.gross::TEXT AS gross,
                    t.net::TEXT AS net,canteiro.title_settled(t.tenant_id,t.id)::TEXT AS settled,
                    canteiro.title_active(t.tenant_id,t.id) AS active,
                    (SELECT max(e.version) FROM canteiro.financial_title_events e
                      WHERE (e.tenant_id,e.title_id)=(t.tenant_id,t.id)) AS version,
                    (SELECT e.due_on FROM canteiro.financial_title_events e
                      WHERE (e.tenant_id,e.title_id)=(t.tenant_id,t.id) AND e.kind='due'
                      ORDER BY e.version DESC LIMIT 1) AS due_on
             FROM canteiro.financial_titles t WHERE t.tenant_id=$1 ",
            $suffix
        )
    };
}
macro_rules! settlements {
    ($suffix:literal) => {
        concat!(
            "SELECT s.id,s.title_id,s.account_id,s.reverses_id,s.settled_on,s.amount::TEXT AS amount,s.reason,
                    EXISTS (SELECT 1 FROM canteiro.financial_settlements r
                      WHERE (r.tenant_id,r.reverses_id)=(s.tenant_id,s.id)) AS reversed,
                    EXISTS (SELECT 1 FROM canteiro.financial_reconciliations c
                      WHERE (c.tenant_id,c.settlement_id)=(s.tenant_id,s.id)) AS reconciled,s.recorded_at
             FROM canteiro.financial_settlements s WHERE s.tenant_id=$1 ",
            $suffix
        )
    };
}

impl AuthTransaction {
    /// Serializa saldo de origem, crédito, retenção e baixa na empresa.
    pub async fn financial_lock(&mut self, tenant: Uuid) -> Result<(), AuthStoreError> {
        sqlx::query("SELECT canteiro.financial_lock($1)")
            .bind(tenant)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn releases_without_origin(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<StoredReleaseWithoutOrigin>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.id,r.contract_id,r.work_id,r.amount::TEXT AS amount,h.sequence,
                    (r.recorded_at AT TIME ZONE 'America/Sao_Paulo')::DATE AS released_on
             FROM canteiro.measurement_final_releases r
             JOIN canteiro.measurement_records h ON (h.tenant_id,h.contract_id,h.work_id,h.id)=
                  (r.tenant_id,r.contract_id,r.work_id,r.measurement_id)
             WHERE r.tenant_id=$1 AND r.contract_id=ANY($2)
               AND NOT EXISTS (SELECT 1 FROM canteiro.financial_origins o
                 WHERE (o.tenant_id,o.kind,o.source_id)=(r.tenant_id,'measurement',r.id))
             ORDER BY r.recorded_at,r.id",
        )
        .bind(tenant)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn origin_insert(&mut self, w: &OriginWrite<'_>) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_origins
               (tenant_id,id,kind,source_id,scope_id,contract_id,direction,party_id,amount,occurred_on,label,
                cost_centre,covered_by_contract,shares,actor_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::NUMERIC,$10,$11,$12,$13,$14::JSONB,$15)
             ON CONFLICT (tenant_id,kind,source_id) DO NOTHING",
        )
        .bind(w.tenant)
        .bind(w.id)
        .bind(w.kind)
        .bind(w.source)
        .bind(w.scope)
        .bind(w.contract)
        .bind(w.direction)
        .bind(w.party)
        .bind(w.amount)
        .bind(w.occurred_on)
        .bind(w.label)
        .bind(w.cost_centre)
        .bind(w.covered)
        .bind(w.shares)
        .bind(w.actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn credit_insert(
        &mut self,
        tenant: Uuid,
        request: Uuid,
        contract: Uuid,
        direction: &str,
        amount: &str,
        label: &str,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_credits
               (tenant_id,id,request_id,contract_id,direction,amount,label,actor_id)
             VALUES ($1,$2,$3,$4,$5,$6::NUMERIC,$7,$8)",
        )
        .bind(tenant)
        .bind(Uuid::new_v4())
        .bind(request)
        .bind(contract)
        .bind(direction)
        .bind(amount)
        .bind(label)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn financial_origins(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<StoredOrigin>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT o.id,o.kind,o.scope_id,o.contract_id,o.direction,o.party_id,o.amount::TEXT AS amount,
                    canteiro.origin_open(o.tenant_id,o.id)::TEXT AS open,o.occurred_on,o.label,o.cost_centre,
                    o.covered_by_contract,o.shares::TEXT AS shares
             FROM canteiro.financial_origins o WHERE o.tenant_id=$1 AND o.scope_id=ANY($2)
             ORDER BY o.occurred_on DESC,o.recorded_at DESC,o.id",
        )
        .bind(tenant)
        .bind(scopes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Créditos aprovados e adiantamentos com o valor que já circulou.
    pub async fn financial_credits(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<StoredCredit>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT c.id,c.contract_id,c.direction,'credit' AS kind,c.label,c.amount::TEXT AS amount,
                    canteiro.credit_open(c.tenant_id,c.id)::TEXT AS open
             FROM canteiro.financial_credits c WHERE c.tenant_id=$1 AND c.contract_id=ANY($2)
             UNION ALL
             SELECT o.id,o.contract_id,o.direction,'advance',o.label,o.amount::TEXT,
                    canteiro.credit_open(o.tenant_id,o.id)::TEXT
             FROM canteiro.financial_origins o
             WHERE o.tenant_id=$1 AND o.contract_id=ANY($2) AND o.kind='advance'
             ORDER BY 5,1",
        )
        .bind(tenant)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn retention_open(
        &mut self,
        tenant: Uuid,
        contract: Uuid,
    ) -> Result<String, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.retention_open($1,$2)::TEXT")
                .bind(tenant)
                .bind(contract)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn financial_titles(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<StoredTitle>, AuthStoreError> {
        Ok(sqlx::query_as(titles!(
            "AND t.scope_id=ANY($2) ORDER BY 12,t.recorded_at,t.id"
        ))
        .bind(tenant)
        .bind(scopes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn financial_title(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredTitle>, AuthStoreError> {
        Ok(sqlx::query_as(titles!("AND t.id=$2"))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn title_allocations(
        &mut self,
        tenant: Uuid,
        titles: &[Uuid],
    ) -> Result<Vec<StoredAllocation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT title_id,origin_id,amount::TEXT AS amount FROM canteiro.financial_title_allocations
             WHERE tenant_id=$1 AND title_id=ANY($2) ORDER BY title_id,origin_id",
        )
        .bind(tenant)
        .bind(titles)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn title_deductions(
        &mut self,
        tenant: Uuid,
        titles: &[Uuid],
    ) -> Result<Vec<StoredDeduction>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT title_id,kind,nature,base::TEXT AS base,rate::TEXT AS rate,source_id,amount::TEXT AS amount
             FROM canteiro.financial_title_deductions WHERE tenant_id=$1 AND title_id=ANY($2)
             ORDER BY title_id,position",
        )
        .bind(tenant)
        .bind(titles)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn title_insert(&mut self, w: &TitleWrite<'_>) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_titles
               (tenant_id,id,scope_id,contract_id,direction,party_id,description,gross,net,actor_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8::NUMERIC,$9::NUMERIC,$10)",
        )
        .bind(w.tenant)
        .bind(w.id)
        .bind(w.scope)
        .bind(w.contract)
        .bind(w.direction)
        .bind(w.party)
        .bind(w.description)
        .bind(&w.gross)
        .bind(&w.net)
        .bind(w.actor)
        .execute(&mut *self.tx)
        .await?;
        for (origin, amount) in &w.allocations {
            sqlx::query(
                "INSERT INTO canteiro.financial_title_allocations(tenant_id,title_id,origin_id,amount,actor_id)
                 VALUES ($1,$2,$3,$4::NUMERIC,$5)",
            )
            .bind(w.tenant)
            .bind(w.id)
            .bind(origin)
            .bind(amount)
            .bind(w.actor)
            .execute(&mut *self.tx)
            .await?;
        }
        for (position, d) in (1_i16..).zip(&w.deductions) {
            sqlx::query(
                "INSERT INTO canteiro.financial_title_deductions
                   (tenant_id,title_id,position,kind,nature,base,rate,source_id,amount,actor_id)
                 VALUES ($1,$2,$3,$4,$5,$6::NUMERIC,$7::NUMERIC,$8,$9::NUMERIC,$10)",
            )
            .bind(w.tenant)
            .bind(w.id)
            .bind(position)
            .bind(d.kind)
            .bind(&d.nature)
            .bind(&d.base)
            .bind(&d.rate)
            .bind(d.source)
            .bind(&d.amount)
            .bind(w.actor)
            .execute(&mut *self.tx)
            .await?;
        }
        self.title_event(w.tenant, w.id, 1, Some(w.due_on), w.reason, w.actor)
            .await
    }

    /// Vencimento novo, ou cancelamento quando não há data.
    pub async fn title_event(
        &mut self,
        tenant: Uuid,
        title: Uuid,
        version: i64,
        due_on: Option<Date>,
        reason: &str,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_title_events(tenant_id,title_id,version,kind,due_on,reason,actor_id)
             VALUES ($1,$2,$3,CASE WHEN $4::DATE IS NULL THEN 'cancel' ELSE 'due' END,$4,$5,$6)",
        )
        .bind(tenant)
        .bind(title)
        .bind(version)
        .bind(due_on)
        .bind(reason)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn fiscal_documents(
        &mut self,
        tenant: Uuid,
        scopes: &[Uuid],
    ) -> Result<Vec<StoredFiscalDocument>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT d.id,d.issuer_id,d.nature,d.series,d.number,d.revision,d.issued_on,d.amount::TEXT AS amount,
                    d.external_reference,
                    ARRAY(SELECT l.title_id FROM canteiro.financial_document_titles l
                      WHERE (l.tenant_id,l.document_id)=(d.tenant_id,d.id) ORDER BY l.title_id) AS titles,
                    EXISTS (SELECT 1 FROM canteiro.financial_document_annulments a
                      WHERE (a.tenant_id,a.document_id)=(d.tenant_id,d.id)) AS annulled
             FROM canteiro.financial_documents d WHERE d.tenant_id=$1 AND d.scope_id=ANY($2)
             ORDER BY d.issued_on DESC,d.recorded_at DESC,d.id",
        )
        .bind(tenant)
        .bind(scopes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Registro vigente da mesma identidade fiscal e sua última revisão.
    pub async fn fiscal_document_identity(
        &mut self,
        tenant: Uuid,
        issuer: Uuid,
        nature: &str,
        series: &str,
        number: &str,
    ) -> Result<(bool, i32), AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT COALESCE(bool_or(NOT EXISTS (SELECT 1 FROM canteiro.financial_document_annulments a
                      WHERE (a.tenant_id,a.document_id)=(d.tenant_id,d.id))),false),COALESCE(max(d.revision),0)
             FROM canteiro.financial_documents d
             WHERE (d.tenant_id,d.issuer_id,d.nature,d.series,d.number)=($1,$2,$3,$4,$5)",
        )
        .bind(tenant)
        .bind(issuer)
        .bind(nature)
        .bind(series)
        .bind(number)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn fiscal_document_insert(
        &mut self,
        w: &FiscalDocumentWrite<'_>,
        revision: i32,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_documents
               (tenant_id,id,scope_id,issuer_id,nature,series,number,revision,issued_on,amount,external_reference,
                document_id,document_version,document_sha256,actor_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10::NUMERIC,$11,$12,$13,$14,$15)",
        )
        .bind(w.tenant)
        .bind(w.id)
        .bind(w.scope)
        .bind(w.issuer)
        .bind(w.nature)
        .bind(w.series)
        .bind(w.number)
        .bind(revision)
        .bind(w.issued_on)
        .bind(&w.amount)
        .bind(w.external_reference)
        .bind(w.document.map(|d| d.0))
        .bind(w.document.map(|d| d.1))
        .bind(w.document.map(|d| d.2))
        .bind(w.actor)
        .execute(&mut *self.tx)
        .await?;
        for (title, amount) in &w.titles {
            sqlx::query(
                "INSERT INTO canteiro.financial_document_titles(tenant_id,document_id,title_id,amount,actor_id)
                 VALUES ($1,$2,$3,$4::NUMERIC,$5)",
            )
            .bind(w.tenant)
            .bind(w.id)
            .bind(title)
            .bind(amount)
            .bind(w.actor)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Valor de documentos vigentes já vinculado a um título.
    pub async fn title_documented(
        &mut self,
        tenant: Uuid,
        title: Uuid,
    ) -> Result<String, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(SUM(l.amount),0)::NUMERIC(26,2)::TEXT FROM canteiro.financial_document_titles l
             WHERE l.tenant_id=$1 AND l.title_id=$2 AND NOT EXISTS (
               SELECT 1 FROM canteiro.financial_document_annulments a
               WHERE (a.tenant_id,a.document_id)=(l.tenant_id,l.document_id))",
        )
        .bind(tenant)
        .bind(title)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn fiscal_document_annul(
        &mut self,
        tenant: Uuid,
        document: Uuid,
        reason: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.financial_document_annulments(tenant_id,document_id,reason,actor_id)
             VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
        )
        .bind(tenant)
        .bind(document)
        .bind(reason)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    pub async fn financial_accounts(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,name FROM canteiro.financial_accounts WHERE tenant_id=$1 ORDER BY lower(name),id",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn financial_account_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        name: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.financial_accounts(tenant_id,id,name,actor_id)
             VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
        )
        .bind(tenant)
        .bind(id)
        .bind(name)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    /// Linhas do extrato ainda sem conciliação.
    pub async fn statement_entries_open(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredStatementEntry>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT e.id,e.account_id,e.external_id,e.happened_on,e.description,e.amount::TEXT AS amount
             FROM canteiro.financial_statement_entries e WHERE e.tenant_id=$1
               AND NOT EXISTS (SELECT 1 FROM canteiro.financial_reconciliations r
                 WHERE (r.tenant_id,r.entry_id)=(e.tenant_id,e.id))
             ORDER BY e.happened_on DESC,e.id LIMIT 200",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn statement_entry_by_identity(
        &mut self,
        tenant: Uuid,
        account: Uuid,
        external: &str,
    ) -> Result<Option<StoredStatementEntry>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,account_id,external_id,happened_on,description,amount::TEXT AS amount
             FROM canteiro.financial_statement_entries WHERE tenant_id=$1 AND account_id=$2 AND external_id=$3",
        )
        .bind(tenant)
        .bind(account)
        .bind(external)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn statement_entry_insert(
        &mut self,
        tenant: Uuid,
        e: &StoredStatementEntry,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_statement_entries
               (tenant_id,id,account_id,external_id,happened_on,description,amount,actor_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7::NUMERIC,$8)",
        )
        .bind(tenant)
        .bind(e.id)
        .bind(e.account_id)
        .bind(&e.external_id)
        .bind(e.happened_on)
        .bind(&e.description)
        .bind(&e.amount)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn settlements(
        &mut self,
        tenant: Uuid,
        titles: &[Uuid],
    ) -> Result<Vec<StoredSettlement>, AuthStoreError> {
        Ok(sqlx::query_as(settlements!(
            "AND s.title_id=ANY($2) ORDER BY s.settled_on DESC,s.recorded_at DESC,s.id"
        ))
        .bind(tenant)
        .bind(titles)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn settlement(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredSettlement>, AuthStoreError> {
        Ok(sqlx::query_as(settlements!("AND s.id=$2"))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn settlement_insert(
        &mut self,
        w: &SettlementWrite<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_settlements
               (tenant_id,id,title_id,account_id,reverses_id,settled_on,amount,reason,document_id,document_version,
                document_sha256,actor_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7::NUMERIC,$8,$9,$10,$11,$12)",
        )
        .bind(w.tenant)
        .bind(w.id)
        .bind(w.title)
        .bind(w.account)
        .bind(w.reverses)
        .bind(w.on)
        .bind(w.amount)
        .bind(w.reason)
        .bind(w.document.map(|d| d.0))
        .bind(w.document.map(|d| d.1))
        .bind(w.document.map(|d| d.2))
        .bind(w.actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Falso quando a baixa ou a linha do extrato já foi conciliada.
    pub async fn reconciliation_insert(
        &mut self,
        tenant: Uuid,
        settlement: Uuid,
        entry: Option<Uuid>,
        reason: &str,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query(
            "INSERT INTO canteiro.financial_reconciliations(tenant_id,settlement_id,entry_id,reason,actor_id)
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING",
        )
        .bind(tenant)
        .bind(settlement)
        .bind(entry)
        .bind(reason)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?
        .rows_affected()
            == 1)
    }

    /// Medições definitivas vigentes, já líquidas de supressões aprovadas.
    pub async fn measured_totals(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<StoredMeasuredTotal>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT f.contract_id,f.work_id,h.sequence,f.base_amount::TEXT AS base_amount,
                    f.total_amount::TEXT AS total_amount
             FROM canteiro.measurement_finalizations f JOIN canteiro.measurement_records h
               ON (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)=
                  (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)
             WHERE f.tenant_id=$1 AND f.contract_id=ANY($2) ORDER BY f.contract_id,f.work_id,h.sequence",
        )
        .bind(tenant)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Diferenças negativas de reajuste reduzem o compromisso reconhecido.
    pub async fn adjustment_credits(
        &mut self,
        tenant: Uuid,
        contracts: &[Uuid],
    ) -> Result<Vec<(Uuid, Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT c.contract_id,r.work_id,c.amount::TEXT FROM canteiro.financial_credits c
             JOIN canteiro.authorized_requests r ON (r.tenant_id,r.id)=(c.tenant_id,c.request_id)
             WHERE c.tenant_id=$1 AND c.contract_id=ANY($2) AND r.kind='adjustment_correction'
             ORDER BY c.recorded_at,c.id",
        )
        .bind(tenant)
        .bind(contracts)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_estimates(
        &mut self,
        tenant: Uuid,
        works: &[Uuid],
    ) -> Result<Vec<(Uuid, i64, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT DISTINCT ON (work_id) work_id,version,amount::TEXT FROM canteiro.work_cost_estimates
             WHERE tenant_id=$1 AND work_id=ANY($2) ORDER BY work_id,version DESC",
        )
        .bind(tenant)
        .bind(works)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn work_estimate_insert(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        version: i64,
        amount: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.work_cost_estimates(tenant_id,work_id,version,amount,reason,actor_id)
             VALUES ($1,$2,$3,$4::NUMERIC,$5,$6)",
        )
        .bind(tenant)
        .bind(work)
        .bind(version)
        .bind(amount)
        .bind(reason)
        .bind(actor)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn financial_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Uuid, Vec<u8>, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT actor_id,fingerprint,result_id FROM canteiro.financial_operations
             WHERE tenant_id=$1 AND operation_key=$2",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn financial_operation_insert(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
        actor: Uuid,
        fingerprint: &[u8],
        result: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.financial_operations(tenant_id,operation_key,actor_id,fingerprint,result_id)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(tenant)
        .bind(operation)
        .bind(actor)
        .bind(fingerprint)
        .bind(result)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn party_names(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<(Uuid, String)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,name FROM canteiro.parties WHERE tenant_id=$1 ORDER BY lower(name),id LIMIT 500",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }
}
