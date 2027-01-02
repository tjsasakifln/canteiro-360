//! #61, OP22. Conexões externas geridas por quem administra a empresa, com
//! verificação em duas etapas. Nenhuma conta de sistema público é aceita; o
//! segredo aparece uma única vez e fica guardado só como resumo ou cifrado.
use super::{
    authorized_requests::entity,
    contract_start::today,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{integrations::*, reliability::ReliabilityScope};
use canteiro_domain::{
    EntityId, access::AccessAction, integrations::*, measurement_review::VerifiedDocument,
};
use canteiro_persistence::integrations::{
    ConnectionWrite, ExportWrite, IntegrationOperation, SecretWrite, StoredConnection,
};
use serde::de::DeserializeOwned;

mod api;
mod worker;
pub use api::{ApiRequest, WebhookHeaders};
pub use worker::{
    DeliveryReply, ExternalProvider, ProviderReply, ProviderStatus, SimulatedMode,
    SimulatedProvider, WebhookTransport, webhook_signature,
};

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn read_all<T: DeserializeOwned>(rows: Vec<String>) -> Result<Vec<T>, AuthError> {
    rows.iter()
        .map(|r| serde_json::from_str(r).map_err(|_| AuthError::unavailable()))
        .collect()
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn sha256_hex(content: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(content))
}
/// Texto aleatório em base32 minúsculo; 256 é múltiplo de 32, sem viés.
fn base32(len: usize) -> String {
    let mut out = String::with_capacity(len);
    while out.len() < len {
        for b in crypto::hash("integration-id", &crypto::random_token()) {
            if out.len() < len {
                out.push(char::from(ALPHABET[usize::from(b) % 32]));
            }
        }
    }
    out
}
fn instant(value: OffsetDateTime) -> String {
    value
        .to_offset(time::UtcOffset::UTC)
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn manager_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "integration_manager",
        "Só quem administra a empresa, com verificação em duas etapas, gere conexões externas e exportações.",
    )
}

impl AuthService {
    /// Resumo da credencial de API com a chave do servidor. O segredo em si
    /// nunca é guardado.
    fn credential_hash(&self, prefix: &str, secret: &str) -> Vec<u8> {
        crypto::hash(
            "integration-credential",
            &crypto::mac(
                self.key.as_ref().as_ref(),
                "integration-key",
                &format!("{prefix}.{secret}"),
            ),
        )
    }
    fn secret_aad(tenant: Uuid, connection: Uuid, generation: i64) -> String {
        format!("integration-secret:{tenant}:{connection}:{generation}")
    }
    fn open_secret(
        &self,
        tenant: Uuid,
        connection: Uuid,
        generation: i64,
        sealed: &[u8],
    ) -> Result<zeroize::Zeroizing<Vec<u8>>, AuthError> {
        crypto::open(
            self.key.as_ref(),
            &Self::secret_aad(tenant, connection, generation),
            sealed,
        )
    }

    /// Gera e grava o segredo da geração indicada. Devolve o texto a mostrar.
    async fn issue_secret(
        &self,
        tx: &mut AuthTransaction,
        a: &RecordAccess,
        connection: &StoredConnection,
        generation: i64,
    ) -> Result<RevealedSecret, AuthError> {
        let prefix = base32(12);
        let secret = crypto::random_token();
        let kind = ConnectionKind::parse(&connection.kind).ok_or_else(AuthError::unavailable)?;
        let (hash, sealed, value, usage) = match kind {
            ConnectionKind::ApiClient => (
                Some(self.credential_hash(&prefix, &secret)),
                None,
                format!("c360_{prefix}_{secret}"),
                "Envie no cabeçalho Authorization, no formato Bearer seguido do valor. Nunca coloque o valor no endereço da chamada, em registros de erro ou em planilhas.".to_owned(),
            ),
            ConnectionKind::SignatureProvider => (
                None,
                Some(crypto::seal(
                    self.key.as_ref(),
                    &Self::secret_aad(a.tenant, connection.id, generation),
                    secret.as_bytes(),
                )?),
                secret.clone(),
                format!(
                    "Cadastre no provedor como segredo dos avisos enviados para /api/v1/webhooks/{}. Cada aviso leva o horário e a assinatura nos cabeçalhos X-Canteiro-Tempo e X-Canteiro-Assinatura.",
                    connection.public_id
                ),
            ),
            ConnectionKind::OutboundWebhook => (
                None,
                Some(crypto::seal(
                    self.key.as_ref(),
                    &Self::secret_aad(a.tenant, connection.id, generation),
                    secret.as_bytes(),
                )?),
                secret.clone(),
                "Use no sistema de destino para conferir a assinatura do cabeçalho X-Canteiro-Assinatura de cada aviso recebido.".to_owned(),
            ),
        };
        tx.integration_secret_insert(
            a.tenant,
            a.actor.id,
            &SecretWrite {
                connection: connection.id,
                generation,
                prefix: &prefix,
                secret_hash: hash.as_deref(),
                sealed_secret: sealed.as_deref(),
            },
        )
        .await?;
        Ok(RevealedSecret {
            value,
            prefix,
            usage,
        })
    }

    pub async fn integration_execute(
        &self,
        token: &str,
        command: IntegrationCommand,
    ) -> Result<IntegrationReceipt, AuthError> {
        self.limit("integration-manage", token, 20, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?.to_owned();
        let fingerprint = crypto::hash("integration-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        if !a.administrator || !a.actor.mfa {
            return Err(manager_required());
        }
        if let Some((actor, print, id)) = tx.integration_operation(a.tenant, operation).await? {
            if actor != a.actor.id || print != fingerprint {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            // A repetição confirma o registro, mas não revela o segredo de novo.
            return Ok(IntegrationReceipt {
                id: entity(id)?,
                repeated: true,
                secret: None,
            });
        }
        let op = IntegrationOperation {
            tenant: a.tenant,
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
        };
        let now = tx.now().await?;
        let (id, secret, event, note) = match &command.change {
            IntegrationChange::Create { input } => {
                input.validate(today(now)?).map_err(failure)?;
                for scope in &input.scope_ids {
                    if !a.permits(scope.as_uuid(), AccessAction::View, now) {
                        return Err(invalid(
                            "Libere apenas obras e contratos que você mesmo pode consultar.",
                        ));
                    }
                }
                let id = Uuid::new_v4();
                let public_id = format!("cx_{}", base32(16));
                let scopes: Vec<String> = input.scopes.iter().map(|s| s.key().to_owned()).collect();
                let write = ConnectionWrite {
                    id,
                    kind: input.kind.key(),
                    label: input.label.trim(),
                    account_ref: input.account_ref.trim(),
                    scopes: scopes.clone(),
                    scope_ids: input.scope_ids.iter().map(|s| s.as_uuid()).collect(),
                    public_id: &public_id,
                    destination_url: input.destination_url.as_deref(),
                    expires_on: input.expires_on.as_naive_date(),
                    reason: &why,
                };
                tx.integration_connection_insert(&write, &op).await?;
                let stored = tx
                    .integration_connection(a.tenant, id)
                    .await?
                    .ok_or_else(AuthError::unavailable)?;
                let secret = self.issue_secret(&mut tx, &a, &stored, 1).await?;
                (
                    id,
                    Some(secret),
                    "integracao_conexao_criada",
                    format!(
                        "{} {} para a conta {}, válida até {}. {why}",
                        input.kind.label(),
                        input.label.trim(),
                        input.account_ref.trim(),
                        input.expires_on
                    ),
                )
            }
            IntegrationChange::Rotate {
                connection,
                expected_version,
            }
            | IntegrationChange::Suspend {
                connection,
                expected_version,
            }
            | IntegrationChange::Reactivate {
                connection,
                expected_version,
            }
            | IntegrationChange::Revoke {
                connection,
                expected_version,
            } => {
                let kind = match &command.change {
                    IntegrationChange::Rotate { .. } => ConnectionEventKind::SecretRotated,
                    IntegrationChange::Suspend { .. } => ConnectionEventKind::Suspended,
                    IntegrationChange::Reactivate { .. } => ConnectionEventKind::Reactivated,
                    _ => ConnectionEventKind::Revoked,
                };
                tx.integration_lock(a.tenant, connection.as_uuid()).await?;
                let stored = tx
                    .integration_connection(a.tenant, connection.as_uuid())
                    .await?
                    .ok_or_else(record_denied)?;
                if stored.version != *expected_version {
                    return Err(record_conflict());
                }
                tx.integration_event_insert(stored.id, stored.version + 1, kind.key(), &why, &op)
                    .await?;
                let secret = if kind == ConnectionEventKind::SecretRotated {
                    Some(
                        self.issue_secret(&mut tx, &a, &stored, stored.generation + 1)
                            .await?,
                    )
                } else {
                    None
                };
                (
                    stored.id,
                    secret,
                    "integracao_conexao_alterada",
                    format!("{}: {}. {why}", kind.label(), stored.label),
                )
            }
            IntegrationChange::RequestSignature {
                connection,
                scope,
                document,
                sha256,
                signer_name,
                signer_email,
            } => {
                let scope = scope.as_uuid();
                if !may_request_signature(&a, scope, now) {
                    return Err(record_denied());
                }
                let provider = tx
                    .integration_connection(a.tenant, connection.as_uuid())
                    .await?
                    .filter(|c| {
                        c.kind == ConnectionKind::SignatureProvider.key() && c.situation == "active"
                    })
                    .ok_or_else(|| invalid("Escolha um provedor de assinatura ativo."))?;
                let version = tx
                    .document_version(a.tenant, document.id.as_uuid(), document.version.get())
                    .await?
                    .filter(|d| d.scope_id == scope && d.category != "field_photo")
                    .ok_or_else(|| {
                        invalid("Selecione um arquivo guardado nesta obra ou contrato.")
                    })?;
                if version.active_version != version.version {
                    return Err(invalid(
                        "Esta revisão foi substituída. Peça a assinatura da revisão atual.",
                    ));
                }
                if version.sha256 != *sha256 {
                    return Err(invalid(
                        "O arquivo mostrado na tela não confere com o guardado. Atualize a página e confira a revisão.",
                    ));
                }
                let name = signer_name.trim();
                if !(2..=160).contains(&name.chars().count()) || name.chars().any(char::is_control)
                {
                    return Err(invalid(
                        "Informe o nome de quem assina, entre 2 e 160 caracteres.",
                    ));
                }
                let email = crypto::email(signer_email)?;
                let id = Uuid::new_v4();
                let operation_row = Uuid::new_v4();
                let request = serde_json::json!({
                    "pedido": id,
                    "documento": version.document_id,
                    "revisao": version.version,
                    "arquivo": version.file_name,
                    "sha256": version.sha256,
                    "quem_assina": name,
                    "email": email,
                })
                .to_string();
                tx.external_operation_insert(
                    a.tenant,
                    operation_row,
                    provider.id,
                    OperationKind::SignatureRequest.key(),
                    &request,
                    a.actor.id,
                )
                .await?;
                tx.signature_request_insert(
                    id,
                    provider.id,
                    operation_row,
                    scope,
                    (version.document_id, version.version, &version.sha256),
                    (name, &email),
                    &op,
                )
                .await?;
                (
                    id,
                    None,
                    "integracao_assinatura_pedida",
                    format!(
                        "Assinatura de {} pedida a {name} pela conexão {}, revisão {}. {why}",
                        version.file_name, provider.label, version.version
                    ),
                )
            }
            IntegrationChange::Export {
                purpose,
                destination,
            } => {
                let purpose = reason(purpose)?;
                let id = Uuid::new_v4();
                let built = self.build_export(&mut tx, &a, id, purpose).await?;
                let destination = match destination {
                    Some(d) => Some(
                        tx.integration_connection(a.tenant, d.as_uuid())
                            .await?
                            .filter(|c| {
                                c.kind == ConnectionKind::OutboundWebhook.key()
                                    && c.situation == "active"
                            })
                            .ok_or_else(|| {
                                invalid("Escolha um aviso para sistema externo ativo.")
                            })?,
                    ),
                    None => None,
                };
                tx.export_insert(
                    &ExportWrite {
                        id,
                        purpose,
                        destination: destination.as_ref().map(|d| d.id),
                        archive: &built.archive,
                        archive_sha256: &built.sha256,
                        manifest_signature: &built.signature,
                        table_count: built.tables,
                        row_count: built.rows,
                    },
                    &op,
                )
                .await?;
                if let Some(d) = &destination {
                    // O aviso leva só o identificador e o resumo, nunca os dados.
                    let body = serde_json::json!({
                        "evento": "exportacao_concluida",
                        "exportacao": id,
                        "sha256": built.sha256,
                    })
                    .to_string();
                    tx.external_operation_insert(
                        a.tenant,
                        Uuid::new_v4(),
                        d.id,
                        OperationKind::WebhookDelivery.key(),
                        &body,
                        a.actor.id,
                    )
                    .await?;
                }
                (
                    id,
                    None,
                    "integracao_exportacao",
                    format!(
                        "Exportação completa com {} tabelas e {} linhas, resumo {}. {why}",
                        built.tables, built.rows, built.sha256
                    ),
                )
            }
        };
        self.locked(&mut tx, token).await?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            event,
            Some(id),
            &note.chars().take(500).collect::<String>(),
        )
        .await?;
        tx.commit().await?;
        Ok(IntegrationReceipt {
            id: entity(id)?,
            repeated: false,
            secret,
        })
    }

    async fn build_export(
        &self,
        tx: &mut AuthTransaction,
        a: &RecordAccess,
        id: Uuid,
        purpose: &str,
    ) -> Result<BuiltExport, AuthError> {
        let tables: Vec<String> = tx
            .export_tables()
            .await?
            .into_iter()
            .filter(|t| export_excluded(t).is_none())
            .collect();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::with_capacity(tables.len() + 3);
        let mut listed = Vec::with_capacity(tables.len());
        let mut rows_total = 0_i64;
        let mut size = 0_usize;
        for table in &tables {
            let rows = tx.export_rows(table, a.tenant).await?;
            let count = i64::try_from(rows.len()).map_err(|_| AuthError::unavailable())?;
            let mut content =
                Vec::with_capacity(rows.iter().map(|r| r.len() + 1).sum::<usize>() + 2);
            content.push(b'[');
            for (i, row) in rows.iter().enumerate() {
                if i > 0 {
                    content.push(b',');
                }
                content.extend_from_slice(row.as_bytes());
            }
            content.push(b']');
            size += content.len();
            if size > canteiro_domain::budget_xlsx::MAX_ARCHIVE {
                return Err(too_large());
            }
            rows_total += count;
            let name = format!("dados/{table}.json");
            listed.push(serde_json::json!({
                "parte": name, "tabela": table, "linhas": count, "sha256": sha256_hex(&content),
            }));
            parts.push((name, content));
        }
        let dictionary = serde_json::json!({
            "tabelas": serde_json::from_str::<serde_json::Value>(&tx.export_dictionary(&tables).await?)
                .map_err(|_| AuthError::unavailable())?,
            "fora_da_exportacao": EXPORT_EXCLUDED.iter()
                .map(|(t, why)| serde_json::json!({"tabela": t, "motivo": why}))
                .collect::<Vec<_>>(),
        })
        .to_string()
        .into_bytes();
        listed.push(serde_json::json!({
            "parte": "dicionario.json", "sha256": sha256_hex(&dictionary),
        }));
        parts.push(("dicionario.json".into(), dictionary));
        let manifest = serde_json::json!({
            "formato": "canteiro-360-exportacao-v1",
            "exportacao": id,
            "organizacao": a.organization_name,
            "finalidade": purpose,
            "gerada_em": instant(tx.now().await?),
            "partes": listed,
        })
        .to_string();
        let signature = crypto::mac(self.key.as_ref().as_ref(), "export-manifest-v1", &manifest);
        parts.push(("manifesto.json".into(), manifest.into_bytes()));
        parts.push((
            "manifesto.assinatura".into(),
            signature.clone().into_bytes(),
        ));
        let view: Vec<(&str, &[u8])> = parts
            .iter()
            .map(|(n, c)| (n.as_str(), c.as_slice()))
            .collect();
        let archive = canteiro_domain::budget_xlsx::store_archive(&view).ok_or_else(too_large)?;
        Ok(BuiltExport {
            sha256: sha256_hex(&archive),
            archive,
            signature,
            tables: i32::try_from(tables.len()).map_err(|_| AuthError::unavailable())?,
            rows: rows_total,
        })
    }

    pub async fn integration_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<IntegrationsPage, AuthError> {
        self.limit("integration-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = IntegrationsPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            manager: false,
            connections: vec![],
            scopes: vec![],
            operations: vec![],
            exports: vec![],
            signature: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        page.manager = a.administrator && a.actor.mfa;
        if !page.manager {
            if selected.is_some() {
                return Err(manager_required());
            }
            tx.commit().await?;
            return Ok(page);
        }
        let now = tx.now().await?;
        let names = |id: &Uuid| {
            a.snapshot
                .scopes
                .iter()
                .find(|s| s.id == *id)
                .map(|s| s.name.clone())
        };
        page.scopes = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind != "budget" && a.permits(s.id, AccessAction::View, now))
            .map(|s| {
                let kind = match s.kind.as_str() {
                    "project" => "Projeto",
                    "contract" => "Contrato",
                    _ => "Obra",
                };
                Ok((entity(s.id)?, format!("{kind} · {}", s.name)))
            })
            .collect::<Result<_, AuthError>>()?;
        let stored = tx.integration_connections(a.tenant).await?;
        for c in &stored {
            let (last_use, calls_today, events, responsible) =
                tx.integration_usage(a.tenant, c.id).await?;
            let events: Vec<serde_json::Value> =
                serde_json::from_str(&events).map_err(|_| AuthError::unavailable())?;
            page.connections.push(ConnectionView {
                id: entity(c.id)?,
                version: c.version,
                kind: ConnectionKind::parse(&c.kind).ok_or_else(AuthError::unavailable)?,
                label: c.label.clone(),
                account_ref: c.account_ref.clone(),
                scopes: c.scopes.iter().filter_map(|s| ApiScope::parse(s)).collect(),
                scope_names: c
                    .scope_ids
                    .iter()
                    .map(|id| names(id).unwrap_or_else(|| "Registro sem acesso".into()))
                    .collect(),
                situation: Situation::parse(&c.situation).ok_or_else(AuthError::unavailable)?,
                prefix: tx
                    .integration_prefix(a.tenant, c.id)
                    .await?
                    .unwrap_or_default(),
                public_id: c.public_id.clone(),
                destination_host: c.destination_url.as_deref().and_then(destination_host),
                expires_on: canteiro_domain::CivilDate::from_naive_date(c.expires_on)
                    .map_err(|_| AuthError::unavailable())?,
                responsible: responsible.unwrap_or_default(),
                last_use: last_use.map(instant),
                calls_today,
                events: events
                    .into_iter()
                    .map(|e| ConnectionEventView {
                        label: e["kind"]
                            .as_str()
                            .and_then(ConnectionEventKind::parse)
                            .map_or("Alteração", |k| k.label())
                            .to_owned(),
                        author: e["author"].as_str().unwrap_or_default().to_owned(),
                        reason: e["reason"].as_str().unwrap_or_default().to_owned(),
                        recorded_at: e["recorded_at"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect(),
            });
        }
        for o in tx.external_operations(a.tenant).await? {
            page.operations
                .push(self.operation_view(&mut tx, a.tenant, &o, &stored).await?);
        }
        page.exports = read_all(tx.exports(a.tenant).await?)?;
        if let Some(scope) = selected {
            let label = page
                .scopes
                .iter()
                .find(|s| s.0 == scope)
                .map(|s| s.1.clone())
                .ok_or_else(record_denied)?;
            page.signature = Some(SignatureScope {
                scope,
                label,
                files: read_all::<VerifiedDocument>(
                    tx.scope_files(a.tenant, scope.as_uuid()).await?,
                )?,
                requests: signature_views(
                    tx.signature_requests_for_scope(a.tenant, scope.as_uuid())
                        .await?,
                )?,
            });
        }
        tx.commit().await?;
        Ok(page)
    }

    async fn operation_view(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        o: &canteiro_persistence::integrations::StoredOperation,
        connections: &[StoredConnection],
    ) -> Result<OperationView, AuthError> {
        let attempts = tx.external_attempts(tenant, o.id).await?;
        Ok(OperationView {
            id: entity(o.id)?,
            kind: OperationKind::parse(&o.kind).ok_or_else(AuthError::unavailable)?,
            connection: connections
                .iter()
                .find(|c| c.id == o.connection_id)
                .map(|c| c.label.clone())
                .unwrap_or_default(),
            idempotency_key: o.idempotency_key.to_string(),
            recorded_at: instant(o.recorded_at),
            finished: o.finished,
            attempts: attempts
                .into_iter()
                .map(|t| {
                    Ok(AttemptView {
                        attempt: i32::from(t.attempt),
                        action: AttemptAction::parse(&t.action)
                            .ok_or_else(AuthError::unavailable)?,
                        outcome: AttemptOutcome::parse(&t.outcome)
                            .ok_or_else(AuthError::unavailable)?,
                        recorded_at: instant(t.recorded_at),
                    })
                })
                .collect::<Result<_, AuthError>>()?,
        })
    }

    /// Arquivo da exportação. Só quem administra a empresa baixa; cada
    /// download fica registrado.
    pub async fn integration_export_file(
        &self,
        token: &str,
        export: EntityId,
    ) -> Result<ExportArchive, AuthError> {
        self.limit("integration-export-file", token, 10, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let a = a.ok_or_else(record_denied)?;
        if !a.administrator || !a.actor.mfa {
            return Err(manager_required());
        }
        let (content, sha256) = tx
            .export_archive(a.tenant, export.as_uuid())
            .await?
            .filter(|(content, sha)| sha256_hex(content) == *sha)
            .ok_or_else(record_denied)?;
        tx.export_download_insert(a.tenant, export.as_uuid(), a.actor.id)
            .await?;
        self.locked(&mut tx, token).await?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "integracao_exportacao_baixada",
            Some(export.as_uuid()),
            &format!("Exportação baixada, resumo {sha256}."),
        )
        .await?;
        tx.commit().await?;
        Ok(ExportArchive {
            id: export,
            content,
            sha256,
        })
    }
}

struct BuiltExport {
    archive: Vec<u8>,
    sha256: String,
    signature: String,
    tables: i32,
    rows: i64,
}

fn too_large() -> AuthError {
    invalid(
        "A exportação passou do limite de 64 MiB. Fale com o suporte para uma exportação assistida.",
    )
}

/// Pedir assinatura exige gerir o registro, como no compartilhamento.
fn may_request_signature(a: &RecordAccess, scope: Uuid, now: OffsetDateTime) -> bool {
    a.permits(scope, AccessAction::View, now)
        && [
            AccessAction::EditProject,
            AccessAction::EditContractRecord,
            AccessAction::ManagePortfolio,
        ]
        .into_iter()
        .any(|action| a.permits(scope, action, now))
}

fn destination_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    Some(rest.split(['/', ':']).next()?.to_owned())
}

fn signature_views(rows: Vec<String>) -> Result<Vec<SignatureRequestView>, AuthError> {
    rows.iter()
        .map(|row| {
            let v: serde_json::Value =
                serde_json::from_str(row).map_err(|_| AuthError::unavailable())?;
            let events: Vec<SignatureEventView> = serde_json::from_value(v["events"].clone())
                .map_err(|_| AuthError::unavailable())?;
            let version = v["document_version"]
                .as_i64()
                .ok_or_else(AuthError::unavailable)?;
            let active = v["active_version"]
                .as_i64()
                .ok_or_else(AuthError::unavailable)?;
            Ok(SignatureRequestView {
                id: serde_json::from_value(v["id"].clone())
                    .map_err(|_| AuthError::unavailable())?,
                document_name: v["document_name"].as_str().unwrap_or_default().to_owned(),
                document_version: version,
                document_sha256: v["document_sha256"].as_str().unwrap_or_default().to_owned(),
                active_version: active,
                signer_name: v["signer_name"].as_str().unwrap_or_default().to_owned(),
                state: events.last().map(|e| e.state),
                validity: signature_validity(version, active),
                operation: serde_json::from_value(v["operation"].clone())
                    .map_err(|_| AuthError::unavailable())?,
                events,
            })
        })
        .collect()
}
