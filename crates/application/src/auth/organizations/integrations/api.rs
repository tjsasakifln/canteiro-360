//! API versionada, só de leitura, e recebimento de avisos do provedor de
//! assinatura. A credencial vale para a empresa que a criou e para as obras
//! liberadas que o responsável ainda pode ver; o resto responde como ausente.
use super::{super::access::Snapshot, super::access::zero, *};
use canteiro_contracts::integrations::v1;
use canteiro_persistence::integrations::StoredCredential;

/// Consulta pedida à API.
#[derive(Clone, Copy, Debug)]
pub enum ApiRequest {
    Context,
    Scopes,
    Documents(EntityId),
    Operation(EntityId),
}

impl ApiRequest {
    const fn scope(self) -> ApiScope {
        match self {
            Self::Context => ApiScope::Context,
            Self::Scopes => ApiScope::Scopes,
            Self::Documents(_) => ApiScope::Documents,
            Self::Operation(_) => ApiScope::Operations,
        }
    }
    const fn route(self) -> &'static str {
        match self {
            Self::Context => "/api/v1/contexto",
            Self::Scopes => "/api/v1/escopos",
            Self::Documents(_) => "/api/v1/escopos/{id}/documentos",
            Self::Operation(_) => "/api/v1/operacoes/{id}",
        }
    }
}

/// Cabeçalhos do aviso, como chegaram.
pub struct WebhookHeaders<'a> {
    pub event: &'a str,
    pub timestamp: &'a str,
    pub signature: &'a str,
}

fn api_unauthorized() -> AuthError {
    AuthError::new(
        AuthErrorKind::Unauthorized,
        "api_unauthorized",
        "Credencial ausente, inválida ou sem vigência. Confira o cabeçalho Authorization e a situação da conexão com quem administra a empresa.",
    )
}
fn api_not_found() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "api_not_found",
        "Registro não encontrado para esta credencial.",
    )
}
fn api_scope() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "api_scope",
        "Esta credencial não tem permissão para esta consulta. Peça a quem administra a empresa uma conexão com o escopo necessário.",
    )
}
fn webhook_unauthorized() -> AuthError {
    AuthError::new(
        AuthErrorKind::Unauthorized,
        "webhook_unauthorized",
        "Aviso não aceito. Confira o endereço, o segredo, o horário e a assinatura do envio.",
    )
}

fn wait_text(seconds: i32) -> String {
    match seconds {
        ..=59 => format!("{} segundos", seconds.max(1)),
        60..=119 => "1 minuto".into(),
        _ => format!("{} minutos", (seconds + 59) / 60),
    }
}
fn rate_limited(what: &str, seconds: i32) -> AuthError {
    let mut error = AuthError::new(
        AuthErrorKind::RateLimited,
        "rate_limited",
        format!(
            "Limite de {what} atingido. Aguarde {} antes de tentar de novo; o cabeçalho Retry-After informa a espera em segundos.",
            wait_text(seconds)
        ),
    );
    error.retry_after = u32::try_from(seconds.max(1)).ok();
    error
}

/// `Bearer c360_<prefixo>_<segredo>`, sem espaços extras.
fn parse_bearer(header: &str) -> Option<(&str, &str)> {
    let value = header.strip_prefix("Bearer ")?.strip_prefix("c360_")?;
    let (prefix, secret) = value.split_once('_').filter(|(p, _)| p.len() == 12)?;
    let prefix_ok = prefix
        .bytes()
        .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b));
    let secret_ok = secret.len() == 43
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (prefix_ok && secret_ok).then_some((prefix, secret))
}

impl AuthService {
    /// Limite com a espera certa: a janela que estourou diz quanto falta.
    async fn window_limit(
        &self,
        (scope, what): (&str, &str),
        value: &str,
        max: i32,
        seconds: i32,
    ) -> Result<(), AuthError> {
        let bucket = crypto::hash(
            "rate",
            &crypto::mac(self.key.as_ref().as_ref(), scope, value),
        );
        let (ok, left) = self.store.attempt_window(&bucket, max, seconds).await?;
        if ok {
            Ok(())
        } else {
            Err(rate_limited(what, left))
        }
    }

    /// Falhas de autenticação contam em balde próprio, depois da conferência:
    /// quem não tem o segredo não esgota o limite de quem tem. O segredo tem
    /// 256 bits; o limite de falhas por identificação só reduz o ruído.
    async fn api_failure_limit(&self, prefix: &str) -> AuthError {
        let what = ("api-v1-fail-minute", "tentativas com credencial inválida");
        if let Err(e) = self.window_limit(what, prefix, 60, 60).await {
            return e;
        }
        let what = ("api-v1-fail-hour", "tentativas com credencial inválida");
        if let Err(e) = self.window_limit(what, prefix, 1000, 3600).await {
            return e;
        }
        api_unauthorized()
    }

    pub async fn api_v1(
        &self,
        authorization: &str,
        request: ApiRequest,
    ) -> Result<serde_json::Value, AuthError> {
        let (prefix, secret) = parse_bearer(authorization).ok_or_else(api_unauthorized)?;
        let hash = self.credential_hash(prefix, secret);
        let mut tx = self.store.begin().await?;
        let Some(credential) = tx.integration_credential(prefix, &hash).await? else {
            drop(tx);
            return Err(self.api_failure_limit(prefix).await);
        };
        let tenant = credential.tenant;
        tx.org_set_actor(credential.responsible).await?;
        tx.org_set_tenant(tenant).await?;
        // Quem responde pela conexão (quem trocou o segredo por último) precisa
        // seguir administrando a empresa. O banco confere o mesmo (0068).
        let responsible_ok = tx
            .org_member(tenant, credential.responsible)
            .await?
            .is_some_and(|m| m.effective && m.role == "administrator");
        if !responsible_ok {
            drop(tx);
            return Err(self.api_failure_limit(prefix).await);
        }
        // Sucessos contam por conexão e por empresa, depois da conferência.
        let connection = credential.connection.to_string();
        let what = "consultas desta credencial";
        self.window_limit(("api-v1-minute", what), &connection, 60, 60)
            .await?;
        self.window_limit(("api-v1-hour", what), &connection, 1000, 3600)
            .await?;
        self.window_limit(
            ("api-v1-tenant", "consultas da empresa pela API"),
            &tenant.to_string(),
            3000,
            3600,
        )
        .await?;
        if !credential.scopes.iter().any(|s| s == request.scope().key()) {
            tx.integration_call_insert(tenant, &credential, request.route(), "denied")
                .await?;
            tx.commit().await?;
            return Err(api_scope());
        }
        let snapshot = Snapshot::load_permissions(&mut tx, tenant).await?;
        let now = tx.now().await?;
        let visible: Vec<(Uuid, String, String)> = snapshot
            .scopes
            .iter()
            .filter(|s| {
                s.kind != "budget"
                    && credential.scope_ids.contains(&s.id)
                    && snapshot.permits(
                        credential.responsible,
                        s.id,
                        AccessAction::View,
                        zero(),
                        now,
                    )
            })
            .map(|s| (s.id, s.kind.clone(), s.name.clone()))
            .collect();
        let result = self
            .api_answer(&mut tx, &credential, request, &visible)
            .await;
        let outcome = match &result {
            Ok(_) => "ok",
            Err(e) if e.code() == "api_not_found" => "not_found",
            Err(_) => return result,
        };
        tx.integration_call_insert(tenant, &credential, request.route(), outcome)
            .await?;
        tx.commit().await?;
        result
    }

    async fn api_answer(
        &self,
        tx: &mut AuthTransaction,
        credential: &StoredCredential,
        request: ApiRequest,
        visible: &[(Uuid, String, String)],
    ) -> Result<serde_json::Value, AuthError> {
        let tenant = credential.tenant;
        let value = match request {
            ApiRequest::Context => {
                let org = tx
                    .org_get(tenant, false)
                    .await?
                    .ok_or_else(api_unauthorized)?;
                let connection = tx
                    .integration_connection(tenant, credential.connection)
                    .await?
                    .ok_or_else(api_unauthorized)?;
                serde_json::to_value(v1::Context {
                    organizacao: org.name,
                    conexao: connection.label,
                    permissoes: credential.scopes.clone(),
                    validade: canteiro_domain::CivilDate::from_naive_date(connection.expires_on)
                        .map_err(|_| AuthError::unavailable())?,
                })
            }
            ApiRequest::Scopes => serde_json::to_value(v1::Scopes {
                itens: visible
                    .iter()
                    .map(|(id, kind, name)| {
                        Ok(v1::ScopeItem {
                            id: entity(*id)?,
                            tipo: match kind.as_str() {
                                "contract" => "contrato",
                                "project" => "projeto",
                                _ => "obra",
                            }
                            .into(),
                            nome: name.clone(),
                        })
                    })
                    .collect::<Result<_, AuthError>>()?,
            }),
            ApiRequest::Documents(scope) => {
                if !visible.iter().any(|v| v.0 == scope.as_uuid()) {
                    return Err(api_not_found());
                }
                let mut versions = tx.api_document_versions(tenant, scope.as_uuid()).await?;
                let truncated = versions.len() > 100;
                versions.truncate(100);
                let signatures = tx.api_document_signatures(tenant, scope.as_uuid()).await?;
                serde_json::to_value(v1::Documents {
                    escopo: scope,
                    truncado: truncated,
                    versoes: versions
                        .into_iter()
                        .map(|v| {
                            Ok(v1::DocumentVersion {
                                documento: entity(v.document_id)?,
                                revisao: v.version,
                                atual: v.version == v.active_version,
                                arquivo: v.file_name,
                                sha256: v.sha256,
                                assinaturas: signatures
                                    .iter()
                                    .filter(|s| {
                                        s.document_id == v.document_id && s.version == v.version
                                    })
                                    .map(|s| {
                                        let validity =
                                            signature_validity(s.version, v.active_version);
                                        v1::Signature {
                                            quem_assinou: s.signer.clone(),
                                            assinada_em: instant(s.signed_at),
                                            revisao: s.version,
                                            vigente: validity.current(),
                                            situacao: validity.text(),
                                        }
                                    })
                                    .collect(),
                            })
                        })
                        .collect::<Result<_, AuthError>>()?,
                })
            }
            ApiRequest::Operation(id) => {
                // Só pedidos de assinatura de obras liberadas são consultáveis.
                let request = tx
                    .signature_request_by_operation(tenant, id.as_uuid())
                    .await?
                    .filter(|r| visible.iter().any(|v| v.0 == r.scope_id))
                    .ok_or_else(api_not_found)?;
                let operation = tx
                    .external_operation(tenant, request.operation_id)
                    .await?
                    .ok_or_else(api_not_found)?;
                let attempts = tx.external_attempts(tenant, operation.id).await?;
                let view = self.operation_view(tx, tenant, &operation, &[]).await?;
                serde_json::to_value(v1::Operation {
                    id,
                    tipo: operation.kind.clone(),
                    chave_idempotencia: operation.idempotency_key.to_string(),
                    concluida: operation.finished,
                    situacao: view.status(&|at| at.to_owned()),
                    tentativas: attempts
                        .into_iter()
                        .map(|a| v1::Attempt {
                            numero: i32::from(a.attempt),
                            acao: a.action,
                            desfecho: a.outcome,
                            registrada_em: instant(a.recorded_at),
                        })
                        .collect(),
                })
            }
        };
        value.map_err(|_| AuthError::unavailable())
    }

    /// Aviso do provedor de assinatura. Endereço, segredo, horário ou
    /// assinatura errados respondem igual e não gravam nada.
    pub async fn webhook_receive(
        &self,
        public_id: &str,
        headers: WebhookHeaders<'_>,
        body: &[u8],
    ) -> Result<v1::WebhookResult, AuthError> {
        if public_id.len() != 19 || body.len() > WEBHOOK_MAX_BYTES {
            return Err(webhook_unauthorized());
        }
        let mut tx = self.store.begin().await?;
        let now = tx.now().await?.unix_timestamp();
        let verified = match tx.webhook_connection(public_id).await? {
            Some(connection) => {
                let fresh = headers
                    .timestamp
                    .parse::<i64>()
                    .is_ok_and(|sent| (now - sent).abs() <= WEBHOOK_WINDOW_SECONDS);
                let signed = self
                    .open_secret(
                        connection.tenant,
                        connection.connection,
                        connection.generation,
                        &connection.sealed_secret,
                    )
                    .is_ok_and(|secret| {
                        worker::verify_webhook(&secret, headers.timestamp, body, headers.signature)
                    });
                (fresh && signed).then_some(connection)
            }
            None => None,
        };
        // Falhas contam por endereço depois da conferência; avisos válidos
        // contam por conexão. Quem só conhece o endereço não bloqueia o
        // provedor que tem o segredo.
        let Some(connection) = verified else {
            drop(tx);
            self.window_limit(
                ("webhook-in-fail", "avisos recusados neste endereço"),
                public_id,
                120,
                60,
            )
            .await?;
            return Err(webhook_unauthorized());
        };
        self.window_limit(
            ("webhook-in", "avisos desta conexão"),
            &connection.connection.to_string(),
            600,
            60,
        )
        .await?;
        let notice: SignatureNotice = serde_json::from_slice(body)
            .map_err(|_| invalid("Aviso com formato inválido. Nada foi alterado."))?;
        notice.validate().map_err(failure)?;
        if notice.evento != headers.event {
            return Err(invalid(
                "O identificador do aviso no cabeçalho difere do corpo. Nada foi alterado.",
            ));
        }
        let tenant = connection.tenant;
        let actor = connection.responsible;
        tx.org_set_actor(actor).await?;
        tx.org_set_tenant(tenant).await?;
        // O aviso é registrado em nome do responsável atual, que precisa
        // seguir administrando a empresa (o banco confere o mesmo).
        if !tx
            .org_member(tenant, actor)
            .await?
            .is_some_and(|m| m.effective && m.role == "administrator")
        {
            return Err(webhook_unauthorized());
        }
        let digest = crypto_sha256(body);
        tx.webhook_lock(tenant, connection.connection, &notice.evento)
            .await?;
        if let Some((seen, outcome)) = tx
            .webhook_receipt(tenant, connection.connection, &notice.evento)
            .await?
        {
            tx.commit().await?;
            if seen == digest {
                // Um aviso recusado continua recusado quando repetido.
                return Ok(v1::WebhookResult {
                    resultado: if outcome == "rejected" {
                        "recusado"
                    } else {
                        "repetido"
                    }
                    .into(),
                });
            }
            return Err(AuthError::new(
                AuthErrorKind::Conflict,
                "webhook_conflict",
                "Este identificador de aviso já foi usado com outro conteúdo. Nada foi alterado.",
            ));
        }
        let request = tx
            .signature_request(tenant, notice.pedido.as_uuid())
            .await?
            .filter(|r| r.connection_id == connection.connection)
            .ok_or_else(api_not_found)?;
        let outcome = self
            .apply_signature_state(
                &mut tx,
                tenant,
                actor,
                &request,
                (notice.sequencia, notice.situacao, notice.sha256.as_deref()),
                Some(&notice.evento),
            )
            .await?;
        tx.webhook_receipt_insert(
            tenant,
            connection.connection,
            &notice.evento,
            request.id,
            notice.sequencia,
            &digest,
            outcome,
            actor,
        )
        .await?;
        tx.commit().await?;
        Ok(v1::WebhookResult {
            resultado: match outcome {
                "applied" => "aplicado",
                "stale" => "anterior",
                _ => "recusado",
            }
            .into(),
        })
    }

    /// Aplica um estado informado pelo provedor, por aviso ou reconciliação.
    /// Devolve `applied`, `stale` ou `rejected`; só `applied` muda algo.
    pub(super) async fn apply_signature_state(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        actor: Uuid,
        request: &canteiro_persistence::integrations::StoredSignatureRequest,
        (sequence, state, sha256): (i64, SignatureState, Option<&str>),
        event: Option<&str>,
    ) -> Result<&'static str, AuthError> {
        let (last, done) = tx.signature_progress(tenant, request.id).await?;
        if done || apply_sequence(last, sequence) == Sequence::Stale {
            return Ok("stale");
        }
        if state == SignatureState::Signed && sha256 != Some(request.document_sha256.as_str()) {
            return Ok("rejected");
        }
        tx.signature_event_insert(
            tenant,
            request.id,
            sequence,
            state.key(),
            sha256,
            if event.is_some() {
                "webhook"
            } else {
                "reconciliation"
            },
            event,
            actor,
        )
        .await?;
        if state == SignatureState::Signed {
            let signed_at = tx.now().await?;
            tx.insert_document_signature(
                tenant,
                request.document_id,
                request.document_version,
                &request.document_sha256,
                &crypto::hash("integration-signature", &request.id.to_string()),
                &request.signer_name,
                signed_at,
                &format!(
                    "Assinatura eletrônica informada pelo provedor para o pedido {}, revisão {}, resumo {}.",
                    request.id, request.document_version, request.document_sha256
                ),
                actor,
            )
            .await?;
            tx.document_history(
                tenant,
                request.document_id,
                request.document_version,
                None,
                &request.document_sha256,
                actor,
                "signature_recorded",
            )
            .await?;
        }
        tx.org_audit(
            tenant,
            actor,
            "integracao_assinatura_atualizada",
            Some(request.id),
            &format!("{} (sequência {sequence}).", state.label()),
        )
        .await?;
        Ok("applied")
    }
}

fn crypto_sha256(content: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(content).to_vec()
}
