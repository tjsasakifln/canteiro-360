//! Partes, contatos, contas bancárias, profissionais, designações e capacidades de
//! cadastro (issue 11). A aplicação autoriza; o banco acrescenta isolamento por empresa,
//! unicidade de documento dentro da empresa, revisões bancárias permanentes e leitura
//! bancária restrita a quem tem a capacidade vigente.
use crate::auth::{AuthStoreError, AuthTransaction};
use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

/// Resultado da alteração de profissional.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfessionalUpdate {
    Updated,
    Stale,
    Duplicate,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredParty {
    pub id: Uuid,
    pub kind: String,
    pub tax_id: String,
    pub name: String,
    pub trade_name: Option<String>,
    pub is_client: bool,
    pub is_supplier: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub street: Option<String>,
    pub number: Option<String>,
    pub complement: Option<String>,
    pub district: Option<String>,
    pub city: Option<String>,
    pub uf: Option<String>,
    pub cep: Option<String>,
    pub status: String,
    pub status_reason: Option<String>,
    pub version: i64,
    pub updated_at: DateTime<Utc>,
}

/// Campos editáveis de uma parte; documento e tipo são permanentes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyFields {
    pub name: String,
    pub trade_name: Option<String>,
    pub search_key: String,
    pub is_client: bool,
    pub is_supplier: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub street: Option<String>,
    pub number: Option<String>,
    pub complement: Option<String>,
    pub district: Option<String>,
    pub city: Option<String>,
    pub uf: Option<String>,
    pub cep: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredContact {
    pub id: Uuid,
    pub party_id: Uuid,
    pub name: String,
    pub role_title: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub active: bool,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredBankAccount {
    pub id: Uuid,
    pub party_id: Uuid,
    pub current_revision: i64,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredBankRevision {
    pub account_id: Uuid,
    pub revision: i64,
    pub bank_code: String,
    pub branch: String,
    pub account_type: String,
    pub account_sealed: Vec<u8>,
    pub account_mask: String,
    pub holder_name: String,
    pub holder_tax_id: String,
    pub reason: String,
    pub created_by: Uuid,
    pub author_email: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub struct NewBankRevision<'a> {
    pub tenant: Uuid,
    pub account_id: Uuid,
    pub revision: i64,
    pub bank_code: &'a str,
    pub branch: &'a str,
    pub account_type: &'a str,
    pub account_sealed: &'a [u8],
    pub account_mask: &'a str,
    pub holder_name: &'a str,
    pub holder_tax_id: &'a str,
    pub reason: &'a str,
    pub created_by: Uuid,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredProfessional {
    pub id: Uuid,
    pub name: String,
    pub cpf: Option<String>,
    pub council: Option<String>,
    pub registration: Option<String>,
    pub registration_uf: Option<String>,
    pub profession: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub status: String,
    pub status_reason: Option<String>,
    pub version: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfessionalFields {
    pub name: String,
    pub search_key: String,
    pub cpf: Option<String>,
    pub council: Option<String>,
    pub registration: Option<String>,
    pub registration_uf: Option<String>,
    pub profession: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDesignation {
    pub id: Uuid,
    pub scope_id: Uuid,
    pub scope_kind: String,
    pub scope_name: String,
    pub professional_id: Uuid,
    pub function: String,
    pub starts_on: NaiveDate,
    pub ends_on: Option<NaiveDate>,
    pub status: String,
    pub version: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredCapability {
    pub user_id: Uuid,
    pub email: String,
    pub capability: String,
    pub reason: String,
    pub granted_at: DateTime<Utc>,
    pub version: i64,
    /// Concessão vigente: não revogada e com vínculo efetivo.
    pub effective: bool,
    pub revoked: bool,
}

const PARTY_COLUMNS: &str = "id,kind,tax_id,name,trade_name,is_client,is_supplier,email,phone,street,number,complement,district,city,uf,cep,status,status_reason,version,updated_at";
const PROFESSIONAL_COLUMNS: &str = "id,name,cpf,council,registration,registration_uf,profession,email,phone,status,status_reason,version";

impl AuthTransaction {
    /// Capacidades vigentes da pessoa na empresa (concedidas, com vínculo efetivo).
    /// Trava as concessões lidas: uma revogação simultânea espera o ato terminar, e o
    /// ato que começar depois dela já não as encontra.
    pub async fn party_capabilities(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Vec<String>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT c.capability FROM canteiro.organization_capabilities c JOIN canteiro.organization_members m ON m.tenant_id=c.tenant_id AND m.user_id=c.user_id WHERE c.tenant_id=$1 AND c.user_id=$2 AND c.revoked_at IS NULL AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp()) ORDER BY c.capability FOR SHARE OF c")
            .bind(tenant).bind(user).fetch_all(&mut *self.tx).await?)
    }

    /// Concessões registradas na empresa, para administração.
    pub async fn party_capability_list(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredCapability>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT c.user_id,u.email,c.capability,c.reason,c.granted_at,c.version,(c.revoked_at IS NULL AND m.active AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())) AS effective,(c.revoked_at IS NOT NULL) AS revoked FROM canteiro.organization_capabilities c JOIN canteiro.organization_members m ON m.tenant_id=c.tenant_id AND m.user_id=c.user_id JOIN canteiro_auth.users u ON u.id=c.user_id WHERE c.tenant_id=$1 ORDER BY lower(u.email),c.capability")
            .bind(tenant).fetch_all(&mut *self.tx).await?)
    }

    /// Concede ou renova a capacidade. Devolve a versão gravada.
    pub async fn party_capability_grant(
        &mut self,
        tenant: Uuid,
        user: Uuid,
        capability: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<i64, AuthStoreError> {
        Ok(sqlx::query_scalar("INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES($1,$2,$3,$4,$5) ON CONFLICT(tenant_id,user_id,capability) DO UPDATE SET reason=EXCLUDED.reason,granted_by=EXCLUDED.granted_by,granted_at=clock_timestamp(),revoked_at=NULL,revoked_by=NULL,version=canteiro.organization_capabilities.version+1 RETURNING version")
            .bind(tenant).bind(user).bind(capability).bind(reason).bind(actor)
            .fetch_one(&mut *self.tx).await?)
    }

    /// Retira as permissões sensíveis ainda registradas para a pessoa (cadastrar e alterar,
    /// que confere CPF, CPF completo e contas bancárias). Usado quando um vínculo encerrado
    /// ou vencido é retomado: essas permissões exigem nova concessão. Devolve a permissão e
    /// a versão gravada.
    pub async fn party_capability_revoke_sensitive(
        &mut self,
        tenant: Uuid,
        user: Uuid,
        reason: &str,
        actor: Uuid,
    ) -> Result<Vec<(String, i64)>, AuthStoreError> {
        Ok(sqlx::query_as("UPDATE canteiro.organization_capabilities SET revoked_at=clock_timestamp(),revoked_by=$4,reason=$3,version=version+1 WHERE tenant_id=$1 AND user_id=$2 AND revoked_at IS NULL AND capability IN ('parties_manage','personal_data_view','bank_view','bank_manage','catalog_manage','catalog_review') RETURNING capability,version")
            .bind(tenant).bind(user).bind(reason).bind(actor)
            .fetch_all(&mut *self.tx).await?)
    }

    /// Trava a empresa em modo compartilhado. As alterações de vínculo travam a mesma
    /// linha para alteração: um ato de cadastro e a retirada de um vínculo se ordenam, e
    /// atos de cadastro diferentes não esperam uns pelos outros.
    pub async fn org_lock_shared(&mut self, tenant: Uuid) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query_scalar::<_, i32>(
            "SELECT 1 FROM canteiro.organizations WHERE tenant_id=$1 FOR SHARE",
        )
        .bind(tenant)
        .fetch_optional(&mut *self.tx)
        .await?
        .is_some())
    }

    /// Revoga a capacidade vigente. Falso se não havia concessão vigente.
    pub async fn party_capability_revoke(
        &mut self,
        tenant: Uuid,
        user: Uuid,
        capability: &str,
        reason: &str,
        actor: Uuid,
    ) -> Result<Option<i64>, AuthStoreError> {
        Ok(sqlx::query_scalar("UPDATE canteiro.organization_capabilities SET revoked_at=clock_timestamp(),revoked_by=$5,reason=$4,version=version+1 WHERE tenant_id=$1 AND user_id=$2 AND capability=$3 AND revoked_at IS NULL RETURNING version")
            .bind(tenant).bind(user).bind(capability).bind(reason).bind(actor)
            .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn party(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredParty>, AuthStoreError> {
        let query = format!(
            "SELECT {PARTY_COLUMNS} FROM canteiro.parties WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Consulta pelo documento, sempre dentro da empresa da transação.
    pub async fn party_by_tax_id(
        &mut self,
        tenant: Uuid,
        tax_id: &str,
    ) -> Result<Option<StoredParty>, AuthStoreError> {
        let query = format!(
            "SELECT {PARTY_COLUMNS} FROM canteiro.parties WHERE tenant_id=$1 AND tax_id=$2"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(tax_id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Busca por nome (sem acento) ou prefixo do documento, com filtros e total. Sem
    /// `people_by_document`, o documento só encontra empresas (CNPJ): o CPF não é
    /// pesquisável por quem não pode ver o CPF completo.
    #[allow(clippy::too_many_arguments)]
    pub async fn party_search(
        &mut self,
        tenant: Uuid,
        name_key: &str,
        document_prefix: Option<&str>,
        people_by_document: bool,
        role: Option<&str>,
        include_inactive: bool,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<StoredParty>, i64), AuthStoreError> {
        let filter = "tenant_id=$1 AND (($3::text IS NOT NULL AND tax_id LIKE $3 || '%' AND ($6 OR kind='company')) OR strpos(search_key,$2)>0) AND ($4::text IS NULL OR ($4='client' AND is_client) OR ($4='supplier' AND is_supplier)) AND ($5 OR status='active')";
        let rows = format!(
            "SELECT {PARTY_COLUMNS} FROM canteiro.parties WHERE {filter} ORDER BY status,search_key,id LIMIT $7 OFFSET $8"
        );
        let found = sqlx::query_as(sqlx::AssertSqlSafe(rows))
            .bind(tenant)
            .bind(name_key)
            .bind(document_prefix)
            .bind(role)
            .bind(include_inactive)
            .bind(people_by_document)
            .bind(limit.clamp(1, 1000))
            .bind(offset.max(0))
            .fetch_all(&mut *self.tx)
            .await?;
        let count = format!("SELECT count(*) FROM canteiro.parties WHERE {filter}");
        let total = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
            .bind(tenant)
            .bind(name_key)
            .bind(document_prefix)
            .bind(role)
            .bind(include_inactive)
            .bind(people_by_document)
            .fetch_one(&mut *self.tx)
            .await?;
        Ok((found, total))
    }

    /// Inclui a parte. Falso quando o documento já existe na empresa (inclusive em
    /// inclusão simultânea, que espera a outra transação terminar).
    #[allow(clippy::too_many_arguments)]
    pub async fn party_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        kind: &str,
        tax_id: &str,
        fields: &PartyFields,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,trade_name,search_key,is_client,is_supplier,email,phone,street,number,complement,district,city,uf,cep,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$19) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(id).bind(kind).bind(tax_id).bind(&fields.name).bind(&fields.trade_name)
            .bind(&fields.search_key).bind(fields.is_client).bind(fields.is_supplier).bind(&fields.email)
            .bind(&fields.phone).bind(&fields.street).bind(&fields.number).bind(&fields.complement)
            .bind(&fields.district).bind(&fields.city).bind(&fields.uf).bind(&fields.cep).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Atualiza os campos editáveis condicionado à versão consultada.
    pub async fn party_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        fields: &PartyFields,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.parties SET name=$4,trade_name=$5,search_key=$6,is_client=$7,is_supplier=$8,email=$9,phone=$10,street=$11,number=$12,complement=$13,district=$14,city=$15,uf=$16,cep=$17,updated_by=$18,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&fields.name).bind(&fields.trade_name)
            .bind(&fields.search_key).bind(fields.is_client).bind(fields.is_supplier).bind(&fields.email)
            .bind(&fields.phone).bind(&fields.street).bind(&fields.number).bind(&fields.complement)
            .bind(&fields.district).bind(&fields.city).bind(&fields.uf).bind(&fields.cep).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn party_set_status(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        reason: Option<&str>,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.parties SET status=CASE WHEN $4::text IS NULL THEN 'active' ELSE 'inactive' END,status_reason=$4,updated_by=$5,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(reason).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn party_contacts(
        &mut self,
        tenant: Uuid,
        party: Uuid,
    ) -> Result<Vec<StoredContact>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,party_id,name,role_title,email,phone,active,version FROM canteiro.party_contacts WHERE tenant_id=$1 AND party_id=$2 ORDER BY active DESC,lower(name),id")
            .bind(tenant).bind(party).fetch_all(&mut *self.tx).await?)
    }

    pub async fn party_contact(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredContact>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,party_id,name,role_title,email,phone,active,version FROM canteiro.party_contacts WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn party_contact_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        party: Uuid,
        name: &str,
        role_title: Option<&str>,
        email: Option<&str>,
        phone: Option<&str>,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.party_contacts(tenant_id,id,party_id,name,role_title,email,phone,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(tenant).bind(id).bind(party).bind(name).bind(role_title).bind(email).bind(phone).bind(actor)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn party_contact_set_active(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        active: bool,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.party_contacts SET active=$4,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(active)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Contas da parte visíveis à transação. Sem a capacidade bancária, a política do
    /// banco devolve lista vazia, mesmo que a aplicação errasse a autorização.
    pub async fn party_bank_accounts(
        &mut self,
        tenant: Uuid,
        party: Uuid,
    ) -> Result<Vec<StoredBankAccount>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,party_id,current_revision,version FROM canteiro.party_bank_accounts WHERE tenant_id=$1 AND party_id=$2 ORDER BY created_at,id")
            .bind(tenant).bind(party).fetch_all(&mut *self.tx).await?)
    }

    pub async fn party_bank_account(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredBankAccount>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id,party_id,current_revision,version FROM canteiro.party_bank_accounts WHERE tenant_id=$1 AND id=$2 FOR UPDATE")
            .bind(tenant).bind(id).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn party_bank_account_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        party: Uuid,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.party_bank_accounts(tenant_id,id,party_id,created_by) VALUES($1,$2,$3,$4)")
            .bind(tenant).bind(id).bind(party).bind(actor)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Aponta a próxima revisão como vigente, condicionado à revisão consultada.
    pub async fn party_bank_account_advance(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.party_bank_accounts SET current_revision=current_revision+1,version=version+1 WHERE tenant_id=$1 AND id=$2 AND current_revision=$3")
            .bind(tenant).bind(id).bind(expected)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn party_bank_revision_insert(
        &mut self,
        r: &NewBankRevision<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.party_bank_account_revisions(tenant_id,account_id,revision,bank_code,branch,account_type,account_sealed,account_mask,holder_name,holder_tax_id,reason,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
            .bind(r.tenant).bind(r.account_id).bind(r.revision).bind(r.bank_code).bind(r.branch)
            .bind(r.account_type).bind(r.account_sealed.to_vec()).bind(r.account_mask)
            .bind(r.holder_name).bind(r.holder_tax_id).bind(r.reason).bind(r.created_by)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn party_bank_revisions(
        &mut self,
        tenant: Uuid,
        account: Uuid,
    ) -> Result<Vec<StoredBankRevision>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT r.account_id,r.revision,r.bank_code,r.branch,r.account_type,r.account_sealed,r.account_mask,r.holder_name,r.holder_tax_id,r.reason,r.created_by,u.email AS author_email,r.created_at FROM canteiro.party_bank_account_revisions r LEFT JOIN canteiro_auth.users u ON u.id=r.created_by WHERE r.tenant_id=$1 AND r.account_id=$2 ORDER BY r.revision DESC")
            .bind(tenant).bind(account).fetch_all(&mut *self.tx).await?)
    }

    pub async fn professional(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        lock: bool,
    ) -> Result<Option<StoredProfessional>, AuthStoreError> {
        let query = format!(
            "SELECT {PROFESSIONAL_COLUMNS} FROM canteiro.professionals WHERE tenant_id=$1 AND id=$2{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Profissional com o mesmo CPF ou o mesmo registro no conselho, na empresa.
    pub async fn professional_by_identity(
        &mut self,
        tenant: Uuid,
        cpf: Option<&str>,
        registration: Option<(&str, &str, &str)>,
    ) -> Result<Option<StoredProfessional>, AuthStoreError> {
        let (council, uf, number) = registration.unzip3();
        let query = format!(
            "SELECT {PROFESSIONAL_COLUMNS} FROM canteiro.professionals WHERE tenant_id=$1 AND (($2::text IS NOT NULL AND cpf=$2) OR ($3::text IS NOT NULL AND council=$3 AND registration_uf=$4 AND registration=$5)) ORDER BY created_at LIMIT 1"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(cpf)
            .bind(council)
            .bind(uf)
            .bind(number)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// CPF ou registro já usado por outro profissional da empresa, sem contar `exclude`
    /// (o próprio alvo de uma alteração). Cada identidade é conferida à parte: um
    /// profissional com o registro e outro com o CPF não se escondem um atrás do outro.
    pub async fn professional_identity_taken(
        &mut self,
        tenant: Uuid,
        cpf: Option<&str>,
        registration: Option<(&str, &str, &str)>,
        exclude: Option<Uuid>,
    ) -> Result<bool, AuthStoreError> {
        let (council, uf, number) = registration.unzip3();
        Ok(sqlx::query_scalar(
            "SELECT ($2::text IS NOT NULL AND EXISTS(SELECT 1 FROM canteiro.professionals WHERE tenant_id=$1 AND cpf=$2 AND id IS DISTINCT FROM $6)) \
             OR ($3::text IS NOT NULL AND EXISTS(SELECT 1 FROM canteiro.professionals WHERE tenant_id=$1 AND council=$3 AND registration_uf=$4 AND registration=$5 AND id IS DISTINCT FROM $6))",
        )
        .bind(tenant)
        .bind(cpf)
        .bind(council)
        .bind(uf)
        .bind(number)
        .bind(exclude)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    pub async fn professional_search(
        &mut self,
        tenant: Uuid,
        name_key: &str,
        include_inactive: bool,
        limit: i64,
    ) -> Result<Vec<StoredProfessional>, AuthStoreError> {
        let query = format!(
            "SELECT {PROFESSIONAL_COLUMNS} FROM canteiro.professionals WHERE tenant_id=$1 AND (strpos(search_key,$2)>0 OR registration LIKE upper($2) || '%') AND ($3 OR status='active') ORDER BY status,search_key,id LIMIT $4"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(query))
            .bind(tenant)
            .bind(name_key)
            .bind(include_inactive)
            .bind(limit.clamp(1, 500))
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// Falso quando CPF ou registro já existe na empresa.
    pub async fn professional_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        fields: &ProfessionalFields,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("INSERT INTO canteiro.professionals(tenant_id,id,name,search_key,cpf,council,registration,registration_uf,profession,email,phone,created_by,updated_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$12) ON CONFLICT DO NOTHING")
            .bind(tenant).bind(id).bind(&fields.name).bind(&fields.search_key).bind(&fields.cpf)
            .bind(&fields.council).bind(&fields.registration).bind(&fields.registration_uf)
            .bind(&fields.profession).bind(&fields.email).bind(&fields.phone).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    /// Versão antiga ou identidade já usada por outro cadastro (violação de unicidade de
    /// CPF ou registro, inclusive por inclusão concorrente). Depois de `Duplicate`, a
    /// transação só pode continuar voltando a um ponto de salvamento.
    pub async fn professional_update(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        fields: &ProfessionalFields,
        actor: Uuid,
    ) -> Result<ProfessionalUpdate, AuthStoreError> {
        let result = sqlx::query("UPDATE canteiro.professionals SET name=$4,search_key=$5,cpf=$6,council=$7,registration=$8,registration_uf=$9,profession=$10,email=$11,phone=$12,updated_by=$13,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(&fields.name).bind(&fields.search_key)
            .bind(&fields.cpf).bind(&fields.council).bind(&fields.registration)
            .bind(&fields.registration_uf).bind(&fields.profession).bind(&fields.email)
            .bind(&fields.phone).bind(actor)
            .execute(&mut *self.tx).await;
        match result {
            Ok(done) if done.rows_affected() == 1 => Ok(ProfessionalUpdate::Updated),
            Ok(_) => Ok(ProfessionalUpdate::Stale),
            Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("23505") => {
                Ok(ProfessionalUpdate::Duplicate)
            }
            Err(error) => Err(error.into()),
        }
    }

    pub async fn professional_set_status(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        reason: Option<&str>,
        actor: Uuid,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.professionals SET status=CASE WHEN $4::text IS NULL THEN 'active' ELSE 'inactive' END,status_reason=$4,updated_by=$5,updated_at=clock_timestamp(),version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(expected).bind(reason).bind(actor)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn designations(
        &mut self,
        tenant: Uuid,
        professional: Option<Uuid>,
        id: Option<Uuid>,
    ) -> Result<Vec<StoredDesignation>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id,d.scope_id,s.kind AS scope_kind,s.name AS scope_name,d.professional_id,d.function,d.starts_on,d.ends_on,d.status,d.version FROM canteiro.professional_designations d JOIN canteiro.access_scopes s ON s.tenant_id=d.tenant_id AND s.id=d.scope_id WHERE d.tenant_id=$1 AND ($2::uuid IS NULL OR d.professional_id=$2) AND ($3::uuid IS NULL OR d.id=$3) ORDER BY d.status,d.starts_on DESC,d.id")
            .bind(tenant).bind(professional).bind(id).fetch_all(&mut *self.tx).await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn designation_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        scope: Uuid,
        professional: Uuid,
        function: &str,
        starts_on: NaiveDate,
        ends_on: Option<NaiveDate>,
        actor: Uuid,
    ) -> Result<(), AuthStoreError> {
        sqlx::query("INSERT INTO canteiro.professional_designations(tenant_id,id,scope_id,professional_id,function,starts_on,ends_on,created_by) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(tenant).bind(id).bind(scope).bind(professional).bind(function)
            .bind(starts_on).bind(ends_on).bind(actor)
            .execute(&mut *self.tx).await?;
        Ok(())
    }

    pub async fn designation_end(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        expected: i64,
        ends_on: NaiveDate,
    ) -> Result<bool, AuthStoreError> {
        Ok(sqlx::query("UPDATE canteiro.professional_designations SET status='ended',ends_on=$4,version=version+1 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND status='active' AND starts_on<=$4")
            .bind(tenant).bind(id).bind(expected).bind(ends_on)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }
}

trait Unzip3<A, B, C> {
    fn unzip3(self) -> (Option<A>, Option<B>, Option<C>);
}
impl<A, B, C> Unzip3<A, B, C> for Option<(A, B, C)> {
    fn unzip3(self) -> (Option<A>, Option<B>, Option<C>) {
        match self {
            Some((a, b, c)) => (Some(a), Some(b), Some(c)),
            None => (None, None, None),
        }
    }
}
