//! Revisões comerciais do servidor, com autoria e vínculo econômico imutáveis.
//! A autorização contextual e a projeção de dados privados são aplicadas pelo serviço.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommercialKind {
    Quote,
    Contract,
}

impl CommercialKind {
    fn key(self) -> &'static str {
        match self {
            Self::Quote => "quote",
            Self::Contract => "contract",
        }
    }
}

#[derive(sqlx::FromRow)]
pub struct StoredCommercialVersion {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub version: i64,
    pub actor_id: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: Vec<u8>,
    pub reason: String,
    pub action: String,
    pub payload: String,
    pub created_at: OffsetDateTime,
}

/// Listagens nunca devolvem propostas, documentos ou o conteúdo da revisão.
#[derive(sqlx::FromRow)]
pub struct StoredCommercialSummary {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub version: i64,
    pub action: String,
    pub contract_year: Option<i32>,
    pub contract_sequence: Option<i64>,
    pub created_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredCommercialDocument {
    pub scope_id: Uuid,
    pub sha256: String,
    pub created_by: Uuid,
}

pub struct CommercialWrite<'a> {
    pub tenant: Uuid,
    pub kind: CommercialKind,
    pub scope: Uuid,
    pub id: Uuid,
    pub expected: Option<i64>,
    /// (ano, número sequencial). Imutável e obrigatório para contratos.
    pub contract_number: Option<(u16, u32)>,
    pub actor: Uuid,
    pub operation_key: Uuid,
    pub fingerprint: &'a [u8],
    pub reason: &'a str,
    pub action: &'a str,
    pub payload: &'a str,
}

pub struct ContractBudgetBinding<'a> {
    pub tenant: Uuid,
    pub contract_scope: Uuid,
    pub contract_id: Uuid,
    pub contract_version: i64,
    pub work: Uuid,
    pub budget_scope: Uuid,
    pub budget_version: i64,
    pub variation: &'a str,
    pub approval_id: Uuid,
    pub approved_hash: &'a str,
}

impl AuthTransaction {
    pub async fn commercial_version(
        &mut self,
        tenant: Uuid,
        kind: CommercialKind,
        scope: Uuid,
        id: Uuid,
        version: i64,
    ) -> Result<Option<StoredCommercialVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,scope_id,version,actor_id,operation_key,fingerprint,reason,action,
                    payload::TEXT AS payload,created_at
             FROM canteiro.commercial_versions
             WHERE tenant_id=$1 AND kind=$2 AND scope_id=$3 AND id=$4 AND version=$5",
        )
        .bind(tenant)
        .bind(kind.key())
        .bind(scope)
        .bind(id)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn commercial_current(
        &mut self,
        tenant: Uuid,
        kind: CommercialKind,
        scope: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredCommercialVersion>, AuthStoreError> {
        let sql = if lock {
            "SELECT current_version FROM canteiro.commercial_records
             WHERE tenant_id=$1 AND kind=$2 AND scope_id=$3 AND id=$4 FOR UPDATE"
        } else {
            "SELECT current_version FROM canteiro.commercial_records
             WHERE tenant_id=$1 AND kind=$2 AND scope_id=$3 AND id=$4"
        };
        let version: Option<i64> = sqlx::query_scalar(sql)
            .bind(tenant)
            .bind(kind.key())
            .bind(scope)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?;
        // O primeiro SELECT pode aguardar uma transação concorrente. Ler o
        // histórico em um segundo comando observa a versão confirmada pelo lock.
        match version {
            Some(version) => {
                self.commercial_version(tenant, kind, scope, id, version)
                    .await
            }
            None => Ok(None),
        }
    }

    pub async fn commercial_operation(
        &mut self,
        tenant: Uuid,
        kind: CommercialKind,
        scope: Uuid,
        key: Uuid,
    ) -> Result<Option<StoredCommercialVersion>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT id,scope_id,version,actor_id,operation_key,fingerprint,reason,action,
                    payload::TEXT AS payload,created_at
             FROM canteiro.commercial_versions
             WHERE tenant_id=$1 AND kind=$2 AND scope_id=$3 AND operation_key=$4
               AND actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID",
        )
        .bind(tenant)
        .bind(kind.key())
        .bind(scope)
        .bind(key)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn commercial_list(
        &mut self,
        tenant: Uuid,
        kind: CommercialKind,
        scopes: &[Uuid],
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<StoredCommercialSummary>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.id,r.scope_id,v.version,v.action,r.contract_year,r.contract_sequence,v.created_at
             FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
               ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                  (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
             WHERE r.tenant_id=$1 AND r.kind=$2 AND r.scope_id=ANY($3)
               AND ($4::UUID IS NULL OR r.id>$4)
             ORDER BY r.id LIMIT $5",
        )
        .bind(tenant)
        .bind(kind.key())
        .bind(scopes)
        .bind(after)
        .bind(limit.clamp(1, 100))
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Encontra somente convites do ator autenticado, sem estado ou propostas.
    pub async fn commercial_invited_quotes(
        &mut self,
        tenant: Uuid,
        actor: Uuid,
        limit: i64,
    ) -> Result<Vec<(Uuid, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT r.scope_id,r.id
             FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
               ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                  (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
             WHERE r.tenant_id=$1 AND r.kind='quote'
               AND $2=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
               AND (v.payload#>'{request,invitations}')
                    @> jsonb_build_array(jsonb_build_object('actor_id',$2::UUID))
             ORDER BY r.id LIMIT $3",
        )
        .bind(tenant)
        .bind(actor)
        .bind(limit.clamp(1, 100))
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Chamador mantém o bloqueio da empresa para calcular e reservar o número.
    /// A restrição de unicidade ainda rejeita uma gravação concorrente indevida.
    pub async fn commercial_next_contract_sequence(
        &mut self,
        tenant: Uuid,
        year: u16,
    ) -> Result<u32, AuthStoreError> {
        let previous: i64 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(contract_sequence),0) FROM canteiro.commercial_records
             WHERE tenant_id=$1 AND contract_year=$2",
        )
        .bind(tenant)
        .bind(i32::from(year))
        .fetch_one(&mut *self.tx)
        .await?;
        previous
            .checked_add(1)
            .and_then(|next| u32::try_from(next).ok())
            .ok_or(AuthStoreError::default())
    }

    /// Após adquirir o bloqueio da empresa, protege ao menos um gestor
    /// permanente contra encerramento de vínculo e revogação da concessão.
    pub async fn commercial_require_contract_manager(
        &mut self,
        tenant: Uuid,
        scope: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "WITH available AS MATERIALIZED (
                 SELECT 1 FROM canteiro.access_grants g
                 JOIN canteiro.organization_members m USING(tenant_id,user_id)
                 JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(g.tenant_id,g.scope_id)
                 WHERE g.tenant_id=$1 AND g.scope_id=$2 AND s.kind='contract'
                   AND g.role='manager' AND g.actions @> ARRAY['view','edit_contract_record']::TEXT[]
                   AND g.source_grant_id IS NULL AND g.revoked_at IS NULL
                   AND g.valid_from<=clock_timestamp() AND g.valid_until IS NULL
                   AND m.active AND m.valid_until IS NULL
                 LIMIT 1
             ), registered AS (
                 INSERT INTO canteiro.access_requirements(tenant_id,scope_id,role,action,min_amount)
                 SELECT $1,$2,'manager','edit_contract_record',0 FROM available
                 ON CONFLICT (tenant_id,scope_id,role,action) DO NOTHING
                 RETURNING 1
             ) SELECT EXISTS(SELECT 1 FROM available)",
        )
        .bind(tenant)
        .bind(scope)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn commercial_document_reference(
        &mut self,
        tenant: Uuid,
        document: Uuid,
        version: i64,
    ) -> Result<Option<StoredCommercialDocument>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT d.scope_id,v.sha256,v.created_by
             FROM canteiro.document_versions v JOIN canteiro.documents d
               ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
             WHERE v.tenant_id=$1 AND v.document_id=$2 AND v.version=$3",
        )
        .bind(tenant)
        .bind(document)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn commercial_write(
        &mut self,
        w: &CommercialWrite<'_>,
    ) -> Result<Option<StoredCommercialVersion>, AuthStoreError> {
        let Some(next) = w.expected.unwrap_or(0).checked_add(1) else {
            return Ok(None);
        };
        if next < 1 || w.expected == Some(0) {
            return Ok(None);
        }
        let year = w.contract_number.map(|(year, _)| i32::from(year));
        let sequence = w.contract_number.map(|(_, sequence)| i64::from(sequence));
        let updated = if let Some(expected) = w.expected {
            sqlx::query(
                "UPDATE canteiro.commercial_records SET current_version=$6
                 WHERE tenant_id=$1 AND kind=$2 AND scope_id=$3 AND id=$4 AND current_version=$5
                   AND contract_year IS NOT DISTINCT FROM $7
                   AND contract_sequence IS NOT DISTINCT FROM $8",
            )
            .bind(w.tenant)
            .bind(w.kind.key())
            .bind(w.scope)
            .bind(w.id)
            .bind(expected)
            .bind(next)
            .bind(year)
            .bind(sequence)
            .execute(&mut *self.tx)
            .await?
            .rows_affected()
        } else {
            sqlx::query(
                "INSERT INTO canteiro.commercial_records
                  (tenant_id,kind,scope_id,id,current_version,contract_year,contract_sequence)
                 VALUES($1,$2,$3,$4,1,$5,$6) ON CONFLICT DO NOTHING",
            )
            .bind(w.tenant)
            .bind(w.kind.key())
            .bind(w.scope)
            .bind(w.id)
            .bind(year)
            .bind(sequence)
            .execute(&mut *self.tx)
            .await?
            .rows_affected()
        };
        if updated != 1 {
            return Ok(None);
        }
        sqlx::query(
            "INSERT INTO canteiro.commercial_versions
               (tenant_id,kind,scope_id,id,version,actor_id,operation_key,fingerprint,reason,action,payload)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11::JSONB)",
        )
        .bind(w.tenant)
        .bind(w.kind.key())
        .bind(w.scope)
        .bind(w.id)
        .bind(next)
        .bind(w.actor)
        .bind(w.operation_key)
        .bind(w.fingerprint)
        .bind(w.reason)
        .bind(w.action)
        .bind(w.payload)
        .execute(&mut *self.tx)
        .await?;
        self.commercial_version(w.tenant, w.kind, w.scope, w.id, next)
            .await
    }

    /// Bloqueie o orçamento antes de gravar a versão do contrato. A função
    /// revalida a fonte já protegida e exige ação de vínculo na mesma transação.
    pub async fn contract_budget_bind(
        &mut self,
        link: &ContractBudgetBinding<'_>,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT canteiro.add_contract_budget_binding($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(link.tenant)
        .bind(link.contract_scope)
        .bind(link.contract_id)
        .bind(link.contract_version)
        .bind(link.work)
        .bind(link.budget_scope)
        .bind(link.budget_version)
        .bind(link.variation)
        .bind(link.approval_id)
        .bind(link.approved_hash)
        .fetch_one(&mut *self.tx)
        .await?)
    }
}
