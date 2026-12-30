//! Lei de acesso da conferência é aplicada na transação da aplicação.
use crate::auth::{AuthStoreError, AuthTransaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReviewScope {
    pub tenant: Uuid,
    pub contract: Uuid,
    pub work: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReviewKey {
    pub scope: ReviewScope,
    pub measurement: Uuid,
    pub measurement_version: i64,
}

#[derive(sqlx::FromRow)]
pub struct StoredCommission {
    pub version: i64,
    pub reason: String,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredReviewEvent {
    pub version: i64,
    pub actor_id: Uuid,
    pub commission_version: i64,
    pub payload: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub struct StoredReviewPhoto {
    pub diary_id: Uuid,
    pub diary_version: i64,
    pub diary_day: Date,
    pub document_id: Uuid,
    pub document_version: i64,
    pub sha256: String,
    pub payload: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredReviewDocument {
    pub id: Uuid,
    pub version: i64,
    pub sha256: String,
    pub name: String,
}

#[derive(sqlx::FromRow)]
pub struct StoredReviewOperation {
    pub contract_id: Uuid,
    pub work_id: Uuid,
    pub measurement: Option<Uuid>,
    pub measurement_version: Option<i64>,
    pub version: i64,
    pub actor_id: Uuid,
    pub fingerprint: Vec<u8>,
}

pub struct ReviewOperation<'a> {
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
}

pub struct CommissionWrite<'a> {
    pub scope: ReviewScope,
    pub version: i64,
    pub operation: ReviewOperation<'a>,
    pub reason: &'a str,
    pub payload: &'a str,
}

pub struct ReviewDocumentProof<'a> {
    pub document: Uuid,
    pub version: i64,
    pub sha256: &'a str,
}

pub struct ReviewEventWrite<'a> {
    pub key: ReviewKey,
    pub version: i64,
    pub commission_version: i64,
    pub operation: ReviewOperation<'a>,
    pub action: &'a str,
    pub state: &'a str,
    pub diary: Option<(Uuid, i64)>,
    pub document: Option<ReviewDocumentProof<'a>>,
    pub payload: &'a str,
}

const PHOTO_SELECT: &str = "SELECT d.diary_id,d.version AS diary_version,d.record_day AS diary_day,
           p.document_id,p.document_version,p.original_sha256 AS sha256, photo.value::TEXT AS payload
    FROM canteiro.work_diary_photo_links p
    JOIN canteiro.work_diary_versions d USING(tenant_id,work_id,contract_id,diary_id,version)
    CROSS JOIN LATERAL jsonb_array_elements(d.payload->'photos') photo(value)
    WHERE (d.tenant_id,d.contract_id,d.work_id)=($1,$2,$3)
      AND d.state='confirmed' AND photo.value->>'document_id'=p.document_id::TEXT";
const DOCUMENT_SELECT: &str = "SELECT v.document_id AS id,v.version,v.sha256,v.file_name AS name
    FROM canteiro.documents d JOIN canteiro.document_versions v ON (v.tenant_id,v.document_id)=(d.tenant_id,d.id)
    WHERE d.tenant_id=$1 AND d.scope_id IN ($2,$3)
      AND v.content_type='application/pdf' AND v.category IN ('technical','contractual','evidence')
      AND canteiro.quote_attachment_visible(d.tenant_id,d.id)";

impl AuthTransaction {
    pub async fn measurement_commission(
        &mut self,
        scope: ReviewScope,
        version: Option<i64>,
    ) -> Result<Option<StoredCommission>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT version,reason,payload::TEXT AS payload,recorded_at FROM canteiro.measurement_commission_versions
             WHERE (tenant_id,contract_id,work_id)=($1,$2,$3) AND ($4::BIGINT IS NULL OR version=$4)
             ORDER BY version DESC LIMIT 1",
        ).bind(scope.tenant).bind(scope.contract).bind(scope.work).bind(version)
            .fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_review_history(
        &mut self,
        key: ReviewKey,
    ) -> Result<Vec<StoredReviewEvent>, AuthStoreError> {
        let s = key.scope;
        Ok(sqlx::query_as(
            "SELECT version,actor_id,commission_version,payload::TEXT AS payload,recorded_at
             FROM canteiro.measurement_review_events
             WHERE (tenant_id,contract_id,work_id,measurement_id,measurement_version)=($1,$2,$3,$4,$5)
             ORDER BY version",
        ).bind(s.tenant).bind(s.contract).bind(s.work).bind(key.measurement).bind(key.measurement_version)
            .fetch_all(&mut *self.tx).await?)
    }

    pub async fn measurement_review_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<StoredReviewOperation>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT contract_id,work_id,NULL::UUID AS measurement,NULL::BIGINT AS measurement_version,
                    version,actor_id,fingerprint FROM canteiro.measurement_commission_versions
             WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL
             SELECT contract_id,work_id,measurement_id AS measurement,measurement_version,
                    version,actor_id,fingerprint FROM canteiro.measurement_review_events
             WHERE (tenant_id,operation_key)=($1,$2)",
        ).bind(tenant).bind(operation).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_review_photo(
        &mut self,
        scope: ReviewScope,
        diary: Uuid,
        diary_version: i64,
        document: Uuid,
        document_version: i64,
    ) -> Result<Option<StoredReviewPhoto>, AuthStoreError> {
        let q = format!(
            "{PHOTO_SELECT}
            AND (d.diary_id,d.version,p.document_id,p.document_version)=($4,$5,$6,$7)"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(q))
            .bind(scope.tenant)
            .bind(scope.contract)
            .bind(scope.work)
            .bind(diary)
            .bind(diary_version)
            .bind(document)
            .bind(document_version)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn measurement_review_photos(
        &mut self,
        scope: ReviewScope,
        start: Date,
        end: Date,
    ) -> Result<Vec<StoredReviewPhoto>, AuthStoreError> {
        let q = format!(
            "{PHOTO_SELECT}
            AND NOT EXISTS (SELECT 1 FROM canteiro.work_diary_versions later
                WHERE (later.tenant_id,later.diary_id)=(d.tenant_id,d.diary_id)
                  AND later.state='confirmed' AND later.version>d.version)
            ORDER BY ((photo.value#>>'{{details,captured_on}}')::DATE BETWEEN $4 AND $5) DESC,
                d.record_day DESC,d.diary_id,p.document_id LIMIT 240"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(q))
            .bind(scope.tenant)
            .bind(scope.contract)
            .bind(scope.work)
            .bind(start)
            .bind(end)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn measurement_review_verified_email(
        &mut self,
        tenant: Uuid,
        user: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT u.email FROM canteiro.organization_members m JOIN canteiro_auth.users u ON u.id=m.user_id
             WHERE (m.tenant_id,m.user_id)=($1,$2) AND u.verified AND m.active
               AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp())",
        ).bind(tenant).bind(user).fetch_optional(&mut *self.tx).await?)
    }

    pub async fn measurement_review_document(
        &mut self,
        scope: ReviewScope,
        id: Uuid,
        version: i64,
    ) -> Result<Option<StoredReviewDocument>, AuthStoreError> {
        let q = format!("{DOCUMENT_SELECT} AND (v.document_id,v.version)=($4,$5)");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(q))
            .bind(scope.tenant)
            .bind(scope.contract)
            .bind(scope.work)
            .bind(id)
            .bind(version)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    pub async fn measurement_review_documents(
        &mut self,
        scope: ReviewScope,
    ) -> Result<Vec<StoredReviewDocument>, AuthStoreError> {
        let q = format!("{DOCUMENT_SELECT} ORDER BY v.document_id,v.version DESC LIMIT 240");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(q))
            .bind(scope.tenant)
            .bind(scope.contract)
            .bind(scope.work)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn append_measurement_commission(
        &mut self,
        write: CommissionWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        let s = write.scope;
        Ok(sqlx::query(
            "INSERT INTO canteiro.measurement_commission_versions
             (tenant_id,contract_id,work_id,version,actor_id,operation_key,fingerprint,reason,payload)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::JSONB) ON CONFLICT DO NOTHING",
        ).bind(s.tenant).bind(s.contract).bind(s.work).bind(write.version).bind(write.operation.actor)
            .bind(write.operation.operation).bind(write.operation.fingerprint).bind(write.reason).bind(write.payload)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }

    pub async fn append_measurement_review(
        &mut self,
        write: ReviewEventWrite<'_>,
    ) -> Result<bool, AuthStoreError> {
        let s = write.key.scope;
        let (diary, diary_version) = write
            .diary
            .map_or((None, None), |(id, v)| (Some(id), Some(v)));
        let (document, document_version, hash) = write.document.map_or((None, None, None), |f| {
            (Some(f.document), Some(f.version), Some(f.sha256))
        });
        Ok(sqlx::query(
            "INSERT INTO canteiro.measurement_review_events
             (tenant_id,contract_id,work_id,measurement_id,measurement_version,version,commission_version,
              actor_id,operation_key,fingerprint,action,state,diary_id,diary_version,
              document_id,document_version,document_sha256,payload)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18::JSONB)
             ON CONFLICT DO NOTHING",
        ).bind(s.tenant).bind(s.contract).bind(s.work).bind(write.key.measurement).bind(write.key.measurement_version)
            .bind(write.version).bind(write.commission_version).bind(write.operation.actor)
            .bind(write.operation.operation).bind(write.operation.fingerprint).bind(write.action).bind(write.state)
            .bind(diary).bind(diary_version).bind(document).bind(document_version).bind(hash).bind(write.payload)
            .execute(&mut *self.tx).await?.rows_affected() == 1)
    }
}
