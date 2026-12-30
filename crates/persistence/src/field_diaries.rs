//! Diário de obra, fotos e registros de campo (issue 28; migração 0053; decisão 0026). A
//! aplicação autoriza, valida e grava; o banco repete autoria, obra, data, estados, a
//! segregação da confirmação, a imutabilidade do confirmado e a origem da coordenada.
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
            Some("23514" | "42501" | "23503" | "23502" | "22P02" | "22007" | "22008") => {
                Ok(Saved::Refused)
            }
            _ => Err(sqlx::Error::Database(db).into()),
        },
        Err(error) => Err(error.into()),
    }
}

/// Linha do documento de foto: referência, documento, título, situação, versão, número,
/// resumo, tipo, chave guardada, tamanho, autor e categoria.
type PhotoDocumentRow = (
    Uuid,
    Uuid,
    String,
    String,
    Uuid,
    i32,
    Vec<u8>,
    String,
    String,
    i64,
    Uuid,
    String,
);

/// Folha do diário com a situação da última revisão e o número da última confirmada.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredDiary {
    pub id: Uuid,
    pub work_id: Uuid,
    pub diary_date: String,
    pub last_number: i32,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub version: i64,
    pub last_state: String,
    pub confirmed_number: Option<i32>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredRevision {
    pub id: Uuid,
    pub number: i32,
    pub state: String,
    pub weather_morning: Option<String>,
    pub weather_afternoon: Option<String>,
    pub site_condition: Option<String>,
    pub notes: String,
    pub reason: Option<String>,
    pub return_reason: Option<String>,
    pub editors: Vec<Uuid>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub submitted_by: Option<Uuid>,
    pub submitted_at: Option<DateTime<Utc>>,
    pub confirmed_by: Option<Uuid>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub version: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredTeam {
    pub role: String,
    pub quantity: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct StoredDiaryService {
    pub service_id: Uuid,
    pub note: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct StoredPhoto {
    pub id: Uuid,
    pub position: i32,
    pub document_id: Uuid,
    pub document_version_id: Uuid,
    pub sha256: Vec<u8>,
    pub caption: String,
    pub place: String,
    pub taken_time: Option<String>,
    pub service_id: Option<Uuid>,
    pub latitude: Option<String>,
    pub longitude: Option<String>,
    pub coordinate_source: String,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

/// Conteúdo de uma revisão, na ordem gravada.
#[derive(Clone, Debug, Default)]
pub struct StoredContent {
    pub teams: Vec<StoredTeam>,
    pub services: Vec<StoredDiaryService>,
    pub impediments: Vec<String>,
    pub responsibles: Vec<Uuid>,
    pub photos: Vec<StoredPhoto>,
}

/// Item com preço de contrato da obra (função de leitura que confere o vínculo).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ServiceChoice {
    pub id: Uuid,
    pub contract_code: String,
    pub group_code: String,
    pub group_title: String,
    pub code: String,
    pub description: String,
    pub unit: Option<String>,
    pub available: bool,
}

/// Issue 30: serviço em frente paralisada no dia.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct PausedService {
    pub service_id: Uuid,
    pub contract_code: String,
    pub pause_number: i32,
    pub start_on: String,
}

/// Documento da categoria Fotografia da obra, com a versão vigente.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct PhotoDocument {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub version_id: Uuid,
    pub number: i32,
    pub sha256: Vec<u8>,
    pub media_type: String,
    pub storage_key: String,
    pub size_bytes: i64,
    pub created_by: Uuid,
}

/// Conteúdo novo da revisão em rascunho.
#[derive(Clone, Debug, Default)]
pub struct ContentRows<'a> {
    pub weather_morning: Option<&'a str>,
    pub weather_afternoon: Option<&'a str>,
    pub site_condition: Option<&'a str>,
    pub notes: &'a str,
    pub teams: Vec<(&'a str, i32)>,
    pub services: Vec<(Uuid, &'a str)>,
    pub impediments: Vec<&'a str>,
    pub responsibles: Vec<Uuid>,
}

/// Foto nova (coordenada lida do arquivo pela aplicação, ou ausente).
#[derive(Clone, Debug)]
pub struct NewPhoto<'a> {
    pub id: Uuid,
    pub document_id: Uuid,
    pub document_version_id: Uuid,
    pub sha256: &'a [u8],
    pub caption: &'a str,
    pub place: &'a str,
    pub taken_time: Option<&'a str>,
    pub service_id: Option<Uuid>,
    pub coordinate: Option<(String, String)>,
    /// Origem gravada: `file` (com coordenada), `absent` ou `unreadable` (revisão 028, M1).
    pub source: &'a str,
}

/// Mudança de situação da revisão a partir da versão esperada.
#[derive(Clone, Debug)]
pub enum RevisionStep<'a> {
    Submit,
    Return(&'a str),
    Confirm,
}

const DIARY_SELECT: &str = "SELECT d.id, d.work_id, d.diary_date::text AS diary_date, d.last_number, d.created_by, d.created_at, d.version, \
    (SELECT r.state FROM canteiro.field_diary_revisions r WHERE r.tenant_id = d.tenant_id AND r.diary_id = d.id AND r.number = d.last_number) AS last_state, \
    (SELECT max(r.number) FROM canteiro.field_diary_revisions r WHERE r.tenant_id = d.tenant_id AND r.diary_id = d.id AND r.state = 'confirmed') AS confirmed_number \
    FROM canteiro.field_diaries d";

impl AuthTransaction {
    pub async fn field_diaries(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<StoredDiary>, AuthStoreError> {
        let q = format!(
            "{DIARY_SELECT} WHERE d.tenant_id=$1 AND d.work_id=$2 ORDER BY d.diary_date DESC LIMIT 400"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(q))
            .bind(tenant)
            .bind(work)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    pub async fn field_diary(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<StoredDiary>, AuthStoreError> {
        let q = format!("{DIARY_SELECT} WHERE d.tenant_id=$1 AND d.id=$2");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(q))
            .bind(tenant)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await?)
    }

    /// Trava a folha e devolve a versão: toda mudança do diário passa por aqui primeiro.
    pub async fn field_diary_lock(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<i64>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT version FROM canteiro.field_diaries WHERE tenant_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn field_diary_revisions(
        &mut self,
        tenant: Uuid,
        diary: Uuid,
    ) -> Result<Vec<StoredRevision>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, number, state, weather_morning, weather_afternoon, site_condition, notes, reason, return_reason, editors, created_by, created_at, updated_at, submitted_by, submitted_at, confirmed_by, confirmed_at, version FROM canteiro.field_diary_revisions WHERE tenant_id=$1 AND diary_id=$2 ORDER BY number")
            .bind(tenant).bind(diary).fetch_all(&mut *self.tx).await?)
    }

    pub async fn field_diary_content(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<StoredContent, AuthStoreError> {
        let teams = sqlx::query_as("SELECT role, quantity FROM canteiro.field_diary_teams WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?;
        let services = sqlx::query_as("SELECT service_id, note FROM canteiro.field_diary_services WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?;
        let impediments = sqlx::query_scalar("SELECT description FROM canteiro.field_diary_impediments WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?;
        let responsibles = sqlx::query_scalar("SELECT user_id FROM canteiro.field_diary_responsibles WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?;
        let photos = sqlx::query_as("SELECT id, position, document_id, document_version_id, sha256, caption, place, to_char(taken_time, 'HH24:MI') AS taken_time, service_id, latitude::text AS latitude, longitude::text AS longitude, coordinate_source, created_by, created_at FROM canteiro.field_diary_photos WHERE tenant_id=$1 AND revision_id=$2 ORDER BY position")
            .bind(tenant).bind(revision).fetch_all(&mut *self.tx).await?;
        Ok(StoredContent {
            teams,
            services,
            impediments,
            responsibles,
            photos,
        })
    }

    /// Início autorizado mais antigo dos contratos Em andamento da obra (nulo sem vínculo).
    pub async fn field_diary_start(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(
            sqlx::query_scalar("SELECT canteiro.field_diary_start($1,$2)::text")
                .bind(tenant)
                .bind(work)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    pub async fn field_diary_service_choices(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<ServiceChoice>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT id, contract_code, group_code, group_title, code, description, unit, available FROM canteiro.field_diary_services($1,$2)")
            .bind(tenant).bind(work).fetch_all(&mut *self.tx).await?)
    }

    /// Issue 30: serviços da obra em frente paralisada no dia da folha, com o contrato, o
    /// número da paralisação e o início.
    pub async fn field_diary_paused(
        &mut self,
        tenant: Uuid,
        work: Uuid,
        diary: Uuid,
    ) -> Result<Vec<PausedService>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT p.service_id, p.contract_code, p.pause_number, p.start_on::text AS start_on FROM canteiro.field_diaries d CROSS JOIN LATERAL canteiro.field_diary_paused(d.tenant_id, $2, d.diary_date) p WHERE d.tenant_id=$1 AND d.id=$3")
            .bind(tenant).bind(work).bind(diary).fetch_all(&mut *self.tx).await?)
    }

    /// Fotos da obra (documentos da categoria Fotografia em imagem), com a versão vigente.
    pub async fn field_diary_photo_documents(
        &mut self,
        tenant: Uuid,
        work: Uuid,
    ) -> Result<Vec<PhotoDocument>, AuthStoreError> {
        Ok(sqlx::query_as("SELECT d.id, d.title, d.status, v.id AS version_id, v.number, v.sha256, v.media_type, v.storage_key, v.size_bytes, d.created_by FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id WHERE d.tenant_id=$1 AND d.scope_id=$2 AND d.category='fotografia' AND v.media_type IN ('image/png','image/jpeg') ORDER BY d.created_at DESC LIMIT 500")
            .bind(tenant).bind(work).fetch_all(&mut *self.tx).await?)
    }

    /// Documento criado por um envio aceito da própria pessoa nesta empresa.
    pub async fn field_diary_upload_document(
        &mut self,
        tenant: Uuid,
        upload: Uuid,
        actor: Uuid,
    ) -> Result<Option<Uuid>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT v.document_id FROM canteiro.document_uploads u JOIN canteiro.document_versions v ON v.tenant_id = u.tenant_id AND v.id = u.version_id WHERE u.tenant_id=$1 AND u.id=$2 AND u.created_by=$3 AND u.status='accepted'")
            .bind(tenant).bind(upload).bind(actor).fetch_optional(&mut *self.tx).await?)
    }

    /// Origem da coordenada já gravada para esta versão do arquivo, em qualquer folha
    /// (revisão 028-fix, m-C): a leitura de uma versão é uma só.
    pub async fn field_diary_photo_reading(
        &mut self,
        tenant: Uuid,
        version: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar("SELECT coordinate_source FROM canteiro.field_diary_photos WHERE tenant_id=$1 AND document_version_id=$2 ORDER BY created_at LIMIT 1")
            .bind(tenant).bind(version).fetch_optional(&mut *self.tx).await?)
    }

    /// Documento de foto por identificador, em qualquer referência da empresa: a aplicação
    /// confere a obra e responde igual para outra obra e para inexistente.
    pub async fn field_diary_photo_document(
        &mut self,
        tenant: Uuid,
        document: Uuid,
    ) -> Result<Option<(Uuid, PhotoDocument)>, AuthStoreError> {
        let row: Option<PhotoDocumentRow> = sqlx::query_as("SELECT d.scope_id, d.id, d.title, d.status, v.id, v.number, v.sha256, v.media_type, v.storage_key, v.size_bytes, d.created_by, d.category FROM canteiro.documents d JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id WHERE d.tenant_id=$1 AND d.id=$2")
            .bind(tenant).bind(document).fetch_optional(&mut *self.tx).await?;
        Ok(row.map(|r| {
            (
                r.0,
                PhotoDocument {
                    id: r.1,
                    title: r.2,
                    status: if r.11 == "fotografia" {
                        r.3
                    } else {
                        "other_category".into()
                    },
                    version_id: r.4,
                    number: r.5,
                    sha256: r.6,
                    media_type: r.7,
                    storage_key: r.8,
                    size_bytes: r.9,
                    created_by: r.10,
                },
            )
        }))
    }

    pub async fn field_diary_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        work: Uuid,
        date: &str,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.field_diaries(tenant_id, id, work_id, diary_date, created_by, updated_by) VALUES ($1,$2,$3,$4::date,$5,$5)")
            .bind(tenant).bind(id).bind(work).bind(date).bind(actor).execute(&mut *self.tx).await)
    }

    /// Avança a versão da folha (e o número da última revisão, quando abre nova).
    pub async fn field_diary_touch(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        version: i64,
        next_number: Option<i32>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.field_diaries SET version=version+1, updated_by=$4, last_number=coalesce($5, last_number) WHERE tenant_id=$1 AND id=$2 AND version=$3")
            .bind(tenant).bind(id).bind(version).bind(actor).bind(next_number).execute(&mut *self.tx).await)
    }

    pub async fn field_diary_revision_insert(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        diary: Uuid,
        number: i32,
        reason: Option<&str>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("INSERT INTO canteiro.field_diary_revisions(tenant_id, id, diary_id, number, state, reason, editors, created_by, updated_by) VALUES ($1,$2,$3,$4,'draft',$5,ARRAY[$6]::uuid[],$6,$6)")
            .bind(tenant).bind(id).bind(diary).bind(number).bind(reason).bind(actor).execute(&mut *self.tx).await)
    }

    /// Copia o conteúdo inteiro de uma revisão para a nova (que nasce em rascunho).
    pub async fn field_diary_copy(
        &mut self,
        tenant: Uuid,
        from: Uuid,
        to: Uuid,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let head = saved(sqlx::query("UPDATE canteiro.field_diary_revisions n SET weather_morning=o.weather_morning, weather_afternoon=o.weather_afternoon, site_condition=o.site_condition, notes=o.notes, version=n.version+1, updated_by=$4 FROM canteiro.field_diary_revisions o WHERE n.tenant_id=$1 AND n.id=$3 AND o.tenant_id=$1 AND o.id=$2")
            .bind(tenant).bind(from).bind(to).bind(actor).execute(&mut *self.tx).await)?;
        if head != Saved::Done {
            return Ok(head);
        }
        for sql in [
            "INSERT INTO canteiro.field_diary_teams(tenant_id, revision_id, position, role, quantity) SELECT tenant_id, $3, position, role, quantity FROM canteiro.field_diary_teams WHERE tenant_id=$1 AND revision_id=$2",
            "INSERT INTO canteiro.field_diary_services(tenant_id, revision_id, position, service_id, note) SELECT tenant_id, $3, position, service_id, note FROM canteiro.field_diary_services WHERE tenant_id=$1 AND revision_id=$2",
            "INSERT INTO canteiro.field_diary_impediments(tenant_id, revision_id, position, description) SELECT tenant_id, $3, position, description FROM canteiro.field_diary_impediments WHERE tenant_id=$1 AND revision_id=$2",
            "INSERT INTO canteiro.field_diary_responsibles(tenant_id, revision_id, position, user_id) SELECT tenant_id, $3, position, user_id FROM canteiro.field_diary_responsibles WHERE tenant_id=$1 AND revision_id=$2",
            "INSERT INTO canteiro.field_diary_photos(tenant_id, id, revision_id, position, document_id, document_version_id, sha256, caption, place, taken_time, service_id, latitude, longitude, coordinate_source, created_by) SELECT tenant_id, gen_random_uuid(), $3, position, document_id, document_version_id, sha256, caption, place, taken_time, service_id, latitude, longitude, coordinate_source, $4 FROM canteiro.field_diary_photos WHERE tenant_id=$1 AND revision_id=$2",
        ] {
            let done = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(tenant)
                .bind(from)
                .bind(to)
                .bind(actor)
                .execute(&mut *self.tx)
                .await;
            if let Err(e) = done {
                return saved(Err(e));
            }
        }
        Ok(Saved::Done)
    }

    /// Grava o conteúdo do rascunho: cabeçalho e linhas substituídas (as fotos ficam).
    pub async fn field_diary_save(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        version: i64,
        rows: &ContentRows<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let head = saved(sqlx::query("UPDATE canteiro.field_diary_revisions SET weather_morning=$4, weather_afternoon=$5, site_condition=$6, notes=$7, version=version+1, updated_by=$8 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
            .bind(tenant).bind(revision).bind(version).bind(rows.weather_morning).bind(rows.weather_afternoon)
            .bind(rows.site_condition).bind(rows.notes).bind(actor).execute(&mut *self.tx).await)?;
        if head != Saved::Done {
            return Ok(head);
        }
        for table in [
            "field_diary_teams",
            "field_diary_services",
            "field_diary_impediments",
            "field_diary_responsibles",
        ] {
            let q = format!("DELETE FROM canteiro.{table} WHERE tenant_id=$1 AND revision_id=$2");
            if let Err(e) = sqlx::query(sqlx::AssertSqlSafe(q))
                .bind(tenant)
                .bind(revision)
                .execute(&mut *self.tx)
                .await
            {
                return saved(Err(e));
            }
        }
        let positions = |n: usize| {
            (1..=n)
                .map(|p| i32::try_from(p).unwrap_or(i32::MAX))
                .collect::<Vec<i32>>()
        };
        let (roles, quantities): (Vec<&str>, Vec<i32>) = rows.teams.iter().copied().unzip();
        let (services, notes): (Vec<Uuid>, Vec<&str>) = rows.services.iter().copied().unzip();
        let steps = [
            sqlx::query("INSERT INTO canteiro.field_diary_teams(tenant_id, revision_id, position, role, quantity) SELECT $1, $2, p, r, q FROM unnest($3::int[], $4::text[], $5::int[]) AS u(p, r, q)")
                .bind(tenant).bind(revision).bind(positions(roles.len())).bind(roles).bind(quantities),
            sqlx::query("INSERT INTO canteiro.field_diary_services(tenant_id, revision_id, position, service_id, note) SELECT $1, $2, p, s, n FROM unnest($3::int[], $4::uuid[], $5::text[]) AS u(p, s, n)")
                .bind(tenant).bind(revision).bind(positions(services.len())).bind(services).bind(notes),
            sqlx::query("INSERT INTO canteiro.field_diary_impediments(tenant_id, revision_id, position, description) SELECT $1, $2, p, d FROM unnest($3::int[], $4::text[]) AS u(p, d)")
                .bind(tenant).bind(revision).bind(positions(rows.impediments.len())).bind(rows.impediments.clone()),
            sqlx::query("INSERT INTO canteiro.field_diary_responsibles(tenant_id, revision_id, position, user_id) SELECT $1, $2, p, u FROM unnest($3::int[], $4::uuid[]) AS x(p, u)")
                .bind(tenant).bind(revision).bind(positions(rows.responsibles.len())).bind(rows.responsibles.clone()),
        ];
        for step in steps {
            if let Err(e) = step.execute(&mut *self.tx).await {
                return saved(Err(e));
            }
        }
        Ok(Saved::Done)
    }

    /// Avança a versão do rascunho sem mudar o cabeçalho (antes de anexar ou retirar foto):
    /// registra a pessoa entre quem escreveu a revisão.
    pub async fn field_diary_revision_touch(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        version: i64,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(sqlx::query("UPDATE canteiro.field_diary_revisions SET version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
            .bind(tenant).bind(revision).bind(version).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn field_diary_step(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        version: i64,
        step: &RevisionStep<'_>,
        actor: Uuid,
    ) -> Result<(Saved, Option<String>), AuthStoreError> {
        let q = match step {
            RevisionStep::Submit => sqlx::query("UPDATE canteiro.field_diary_revisions SET state='in_review', submitted_by=$4, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='draft'")
                .bind(tenant).bind(revision).bind(version).bind(actor),
            RevisionStep::Return(reason) => sqlx::query("UPDATE canteiro.field_diary_revisions SET state='draft', submitted_by=NULL, return_reason=$5, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='in_review'")
                .bind(tenant).bind(revision).bind(version).bind(actor).bind(*reason),
            RevisionStep::Confirm => sqlx::query("UPDATE canteiro.field_diary_revisions SET state='confirmed', confirmed_by=$4, version=version+1, updated_by=$4 WHERE tenant_id=$1 AND id=$2 AND version=$3 AND state='in_review'")
                .bind(tenant).bind(revision).bind(version).bind(actor),
        };
        // Revisão 030, I2: a recusa própria do banco (frente paralisada autorizada ao mesmo
        // tempo) volta com o motivo, para a tela explicar o que fazer.
        match q.execute(&mut *self.tx).await {
            Err(sqlx::Error::Database(db))
                if crate::contract_pauses::refusal(db.as_ref()).is_some() =>
            {
                Ok((Saved::Refused, crate::contract_pauses::refusal(db.as_ref())))
            }
            other => saved(other).map(|s| (s, None)),
        }
    }

    pub async fn field_diary_photo_insert(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        photo: &NewPhoto<'_>,
        actor: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        let (lat, lon) = match &photo.coordinate {
            Some((a, b)) => (Some(a.as_str()), Some(b.as_str())),
            None => (None, None),
        };
        let source = photo.source;
        saved(sqlx::query("INSERT INTO canteiro.field_diary_photos(tenant_id, id, revision_id, position, document_id, document_version_id, sha256, caption, place, taken_time, service_id, latitude, longitude, coordinate_source, created_by) SELECT $1, $2, $3, (SELECT min(p) FROM generate_series(1, 30) AS p WHERE p NOT IN (SELECT position FROM canteiro.field_diary_photos WHERE tenant_id=$1 AND revision_id=$3)), $4, $5, $6, $7, $8, $9::time, $10, $11::numeric, $12::numeric, $13, $14")
            .bind(tenant).bind(photo.id).bind(revision).bind(photo.document_id).bind(photo.document_version_id)
            .bind(photo.sha256).bind(photo.caption).bind(photo.place).bind(photo.taken_time).bind(photo.service_id)
            .bind(lat).bind(lon).bind(source).bind(actor).execute(&mut *self.tx).await)
    }

    pub async fn field_diary_photo_delete(
        &mut self,
        tenant: Uuid,
        revision: Uuid,
        photo: Uuid,
    ) -> Result<Saved, AuthStoreError> {
        saved(
            sqlx::query(
                "DELETE FROM canteiro.field_diary_photos WHERE tenant_id=$1 AND revision_id=$2 AND id=$3",
            )
            .bind(tenant)
            .bind(revision)
            .bind(photo)
            .execute(&mut *self.tx)
            .await,
        )
    }
}
