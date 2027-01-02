//! Operações externas. A ação é reservada no banco antes da chamada; depois
//! de envio sem resposta, o pedido de assinatura é consultado antes de
//! qualquer reenvio. Provedor e transporte são traços: os testes usam um
//! provedor simulado e um receptor local, nunca um serviço real.
use super::*;
use crate::auth::MailDelivery;
use canteiro_persistence::integrations::IntegrationMailLease;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    collections::BTreeMap,
    future::Future,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Resposta do provedor de assinatura.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProviderReply {
    Accepted(String),
    Rejected,
    Timeout,
    Unavailable,
    Found(String),
    NotFound,
}

impl ProviderReply {
    fn outcome(&self) -> (AttemptOutcome, Option<&str>) {
        match self {
            Self::Accepted(r) => (AttemptOutcome::Accepted, Some(r)),
            Self::Rejected => (AttemptOutcome::Rejected, None),
            Self::Timeout => (AttemptOutcome::Timeout, None),
            Self::Unavailable => (AttemptOutcome::Unavailable, None),
            Self::Found(r) => (AttemptOutcome::Found, Some(r)),
            Self::NotFound => (AttemptOutcome::NotFound, None),
        }
    }
}

/// Situação de um pedido no provedor, para a reconciliação.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderStatus {
    pub sequence: i64,
    pub state: SignatureState,
    pub sha256: Option<String>,
}

/// Conta e segredo da conexão com o provedor, abertos só para a chamada.
/// Sem `Debug` nem `Clone`, para não ir a registro nem ser copiado.
pub struct ProviderAccount<'a> {
    pub account: &'a str,
    pub secret: &'a [u8],
}

/// Pedido de assinatura como sai para o provedor: o corpo registrado antes da
/// chamada e o próprio arquivo da revisão pedida.
pub struct SignatureSubmission<'a> {
    pub key: Uuid,
    pub request: &'a str,
    pub document: &'a [u8],
    pub content_type: &'a str,
}

/// Contrato do provedor de assinatura. Cada chamada precisa terminar em até
/// [`EXTERNAL_CALL_TIMEOUT_SECONDS`]; o processamento aplica esse limite de
/// qualquer forma e trata o excesso como resposta perdida.
pub trait ExternalProvider: Sync {
    /// Envia o pedido com a chave de idempotência da operação.
    fn submit(
        &self,
        account: &ProviderAccount<'_>,
        submission: &SignatureSubmission<'_>,
    ) -> impl Future<Output = ProviderReply> + Send;
    /// Consulta se o provedor recebeu o pedido com esta chave.
    fn lookup(
        &self,
        account: &ProviderAccount<'_>,
        key: Uuid,
    ) -> impl Future<Output = ProviderReply> + Send;
    /// Situação atual do pedido, quando o provedor a conhece.
    fn status(
        &self,
        account: &ProviderAccount<'_>,
        key: Uuid,
    ) -> impl Future<Output = Option<ProviderStatus>> + Send;
}

/// Resposta do destino de um aviso.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryReply {
    Accepted,
    Rejected,
    Timeout,
    Unavailable,
}

pub trait WebhookTransport: Sync {
    /// Entrega o corpo ao destino com os cabeçalhos já assinados.
    fn deliver(
        &self,
        url: &str,
        headers: &[(&'static str, String)],
        body: &str,
    ) -> impl Future<Output = DeliveryReply> + Send;
}

/// Assinatura `v1=<hex>` de HMAC-SHA256 sobre `v1.<tempo>.<corpo>`.
pub fn webhook_signature(secret: &[u8], timestamp: &str, body: &[u8]) -> String {
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("HMAC aceita qualquer chave");
    mac.update(b"v1.");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    let digest = mac.finalize().into_bytes();
    let mut out = String::with_capacity(67);
    out.push_str("v1=");
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Conferência em tempo constante da assinatura recebida.
pub(super) fn verify_webhook(secret: &[u8], timestamp: &str, body: &[u8], header: &str) -> bool {
    let Some(hex) = header.strip_prefix("v1=").filter(|h| h.len() == 64) else {
        return false;
    };
    let mut expected = [0u8; 32];
    for (i, slot) in expected.iter_mut().enumerate() {
        match u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16) {
            Ok(v) => *slot = v,
            Err(_) => return false,
        }
    }
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("HMAC aceita qualquer chave");
    mac.update(b"v1.");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    mac.verify_slice(&expected).is_ok()
}

/// Comportamento do provedor simulado na próxima chamada de envio.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SimulatedMode {
    Accept,
    Reject,
    /// Recebe o pedido mas a resposta se perde no caminho.
    AcceptAndLoseReply,
    Unavailable,
}

/// Provedor em memória para testes e demonstração. Nunca sai do processo.
pub struct SimulatedProvider {
    mode: Mutex<SimulatedMode>,
    received: Mutex<BTreeMap<Uuid, String>>,
    statuses: Mutex<BTreeMap<Uuid, ProviderStatus>>,
    delay: Mutex<Option<std::time::Duration>>,
    submits: AtomicUsize,
    lookups: AtomicUsize,
    status_calls: AtomicUsize,
}

impl Default for SimulatedProvider {
    fn default() -> Self {
        Self::new(SimulatedMode::Accept)
    }
}

impl SimulatedProvider {
    pub fn new(mode: SimulatedMode) -> Self {
        Self {
            mode: Mutex::new(mode),
            received: Mutex::new(BTreeMap::new()),
            statuses: Mutex::new(BTreeMap::new()),
            delay: Mutex::new(None),
            submits: AtomicUsize::new(0),
            lookups: AtomicUsize::new(0),
            status_calls: AtomicUsize::new(0),
        }
    }
    /// Atraso da resposta de envio, para simular chamada lenta.
    pub fn set_delay(&self, delay: Option<std::time::Duration>) {
        *self.delay.lock().expect("trava do simulado") = delay;
    }
    /// Consultas de situação feitas pela reconciliação.
    pub fn status_calls(&self) -> usize {
        self.status_calls.load(Ordering::SeqCst)
    }
    pub fn set_mode(&self, mode: SimulatedMode) {
        *self.mode.lock().expect("trava do simulado") = mode;
    }
    pub fn submits(&self) -> usize {
        self.submits.load(Ordering::SeqCst)
    }
    pub fn lookups(&self) -> usize {
        self.lookups.load(Ordering::SeqCst)
    }
    /// Pedidos recebidos, com a chave de idempotência e o corpo.
    pub fn received(&self) -> Vec<(Uuid, String)> {
        self.received
            .lock()
            .expect("trava do simulado")
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect()
    }
    pub fn set_status(&self, key: Uuid, status: ProviderStatus) {
        self.statuses
            .lock()
            .expect("trava do simulado")
            .insert(key, status);
    }
}

impl ExternalProvider for SimulatedProvider {
    fn submit(
        &self,
        _account: &ProviderAccount<'_>,
        submission: &SignatureSubmission<'_>,
    ) -> impl Future<Output = ProviderReply> + Send {
        self.submits.fetch_add(1, Ordering::SeqCst);
        let mode = *self.mode.lock().expect("trava do simulado");
        let key = submission.key;
        let reply = match mode {
            SimulatedMode::Accept | SimulatedMode::AcceptAndLoseReply => {
                self.received
                    .lock()
                    .expect("trava do simulado")
                    .entry(key)
                    .or_insert_with(|| submission.request.to_owned());
                if mode == SimulatedMode::Accept {
                    ProviderReply::Accepted(format!("sim-{key}"))
                } else {
                    ProviderReply::Timeout
                }
            }
            SimulatedMode::Reject => ProviderReply::Rejected,
            SimulatedMode::Unavailable => ProviderReply::Unavailable,
        };
        let delay = *self.delay.lock().expect("trava do simulado");
        async move {
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            reply
        }
    }
    fn lookup(
        &self,
        _account: &ProviderAccount<'_>,
        key: Uuid,
    ) -> impl Future<Output = ProviderReply> + Send {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        let found = self
            .received
            .lock()
            .expect("trava do simulado")
            .contains_key(&key);
        std::future::ready(if found {
            ProviderReply::Found(format!("sim-{key}"))
        } else {
            ProviderReply::NotFound
        })
    }
    fn status(
        &self,
        _account: &ProviderAccount<'_>,
        key: Uuid,
    ) -> impl Future<Output = Option<ProviderStatus>> + Send {
        self.status_calls.fetch_add(1, Ordering::SeqCst);
        std::future::ready(
            self.statuses
                .lock()
                .expect("trava do simulado")
                .get(&key)
                .cloned(),
        )
    }
}

/// Limita a chamada externa ao tempo máximo do contrato.
async fn bounded<T>(call: impl Future<Output = T>, late: T) -> T {
    tokio::time::timeout(
        std::time::Duration::from_secs(EXTERNAL_CALL_TIMEOUT_SECONDS),
        call,
    )
    .await
    .unwrap_or(late)
}

/// Próxima ação de uma operação, já reservada e preparada fora da transação.
enum Prepared {
    Signature {
        account: String,
        secret: zeroize::Zeroizing<Vec<u8>>,
        document: Vec<u8>,
        content_type: String,
        superseded: bool,
    },
    Webhook {
        url: String,
        secret: zeroize::Zeroizing<Vec<u8>>,
    },
}

impl AuthService {
    /// Tipos de operação que este processo envia: o aviso para sistema
    /// externo sempre; o pedido de assinatura só com provedor configurado.
    pub fn external_kinds(signature: bool) -> Vec<&'static str> {
        let mut kinds = vec![OperationKind::WebhookDelivery.key()];
        if signature {
            kinds.push(OperationKind::SignatureRequest.key());
        }
        kinds
    }

    /// Processa a próxima operação externa da fila entre os tipos indicados.
    /// Devolve `false` quando não há nada pronto: a próxima tentativa de cada
    /// operação só fica pronta depois da espera gravada no banco.
    pub async fn external_run_next<P: ExternalProvider, T: WebhookTransport>(
        &self,
        provider: &P,
        transport: &T,
    ) -> Result<bool, AuthError> {
        self.external_run_kinds(provider, transport, &Self::external_kinds(true))
            .await
    }

    pub async fn external_run_kinds<P: ExternalProvider, T: WebhookTransport>(
        &self,
        provider: &P,
        transport: &T,
        kinds: &[&str],
    ) -> Result<bool, AuthError> {
        let Some(lease) = self.store.external_claim(kinds).await? else {
            return Ok(false);
        };
        let mut tx = self.store.begin().await?;
        tx.org_set_actor(lease.task_actor).await?;
        tx.org_set_tenant(lease.task_tenant).await?;
        let operation = tx
            .external_operation(lease.task_tenant, lease.task_id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let kind = OperationKind::parse(&operation.kind).ok_or_else(AuthError::unavailable)?;
        let history: Vec<(AttemptAction, AttemptOutcome)> = tx
            .external_attempts(lease.task_tenant, lease.task_id)
            .await?
            .iter()
            .filter_map(|a| {
                Some((
                    AttemptAction::parse(&a.action)?,
                    AttemptOutcome::parse(&a.outcome)?,
                ))
            })
            .collect();
        let connection = tx
            .integration_connection(lease.task_tenant, operation.connection_id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let (generation, sealed) = tx
            .integration_sealed_secret(lease.task_tenant, operation.connection_id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let secret = self.open_secret(
            lease.task_tenant,
            operation.connection_id,
            generation,
            &sealed,
        )?;
        let prepared = if kind == OperationKind::SignatureRequest {
            let request = tx
                .signature_request_by_operation(lease.task_tenant, operation.id)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            let version = tx
                .document_version(
                    lease.task_tenant,
                    request.document_id,
                    request.document_version,
                )
                .await?
                .filter(|v| v.sha256 == request.document_sha256)
                .ok_or_else(AuthError::unavailable)?;
            Prepared::Signature {
                account: connection.account_ref.clone(),
                secret,
                superseded: version.active_version != version.version,
                document: version.content,
                content_type: version.content_type,
            }
        } else {
            Prepared::Webhook {
                url: connection.destination_url.clone().unwrap_or_default(),
                secret,
            }
        };
        tx.commit().await?;
        let action = match next_step(kind, &history) {
            Step::Submit => AttemptAction::Submit,
            Step::Lookup => AttemptAction::Lookup,
            Step::Done => return Ok(true),
        };
        // Reserva no banco antes da chamada: se o processo cair aqui, a
        // próxima reserva registra tentativa sem resposta. O banco também
        // bloqueia conexão sem uso permitido e revisão substituída.
        if !self.store.external_start(&lease, action.key()).await? {
            return Ok(true);
        }
        let reply = match (&prepared, action) {
            (
                Prepared::Signature {
                    superseded: true, ..
                },
                AttemptAction::Submit,
            ) => {
                // Mesma regra do banco, conferida de novo antes de sair.
                self.store
                    .external_finish(&lease, AttemptOutcome::Superseded.key(), None)
                    .await?;
                return Ok(true);
            }
            (
                Prepared::Signature {
                    account,
                    secret,
                    document,
                    content_type,
                    ..
                },
                AttemptAction::Submit,
            ) => {
                let account = ProviderAccount { account, secret };
                let submission = SignatureSubmission {
                    key: operation.idempotency_key,
                    request: &operation.request,
                    document,
                    content_type,
                };
                bounded(
                    provider.submit(&account, &submission),
                    ProviderReply::Timeout,
                )
                .await
            }
            (
                Prepared::Signature {
                    account, secret, ..
                },
                AttemptAction::Lookup,
            ) => {
                let account = ProviderAccount { account, secret };
                bounded(
                    provider.lookup(&account, operation.idempotency_key),
                    ProviderReply::Timeout,
                )
                .await
            }
            (Prepared::Webhook { url, secret }, _) => {
                let timestamp = time::OffsetDateTime::now_utc().unix_timestamp().to_string();
                let signature = webhook_signature(secret, &timestamp, operation.request.as_bytes());
                // O identificador do aviso é a chave de idempotência da
                // operação, a mesma em todas as tentativas.
                let headers = [
                    ("X-Canteiro-Evento", operation.idempotency_key.to_string()),
                    ("X-Canteiro-Tempo", timestamp),
                    ("X-Canteiro-Assinatura", signature),
                ];
                match bounded(
                    transport.deliver(url, &headers, &operation.request),
                    DeliveryReply::Timeout,
                )
                .await
                {
                    DeliveryReply::Accepted => ProviderReply::Accepted("entregue".into()),
                    DeliveryReply::Rejected => ProviderReply::Rejected,
                    DeliveryReply::Timeout => ProviderReply::Timeout,
                    DeliveryReply::Unavailable => ProviderReply::Unavailable,
                }
            }
        };
        let (outcome, reference) = reply.outcome();
        if !self
            .store
            .external_finish(&lease, outcome.key(), reference)
            .await?
        {
            // A reserva venceu durante a chamada: outra reserva já registrou a
            // tentativa como sem resposta e segue pela consulta.
            tracing::warn!(
                "Resultado tardio de operação externa descartado; a fila seguirá pela consulta."
            );
        }
        Ok(true)
    }

    /// Confere com o provedor um pedido de assinatura já recebido por ele e
    /// ainda sem desfecho. Só consulta conexão ativa com responsável que
    /// administra a empresa, e só aplica estado mais novo que o registrado.
    pub async fn signature_reconcile_next<P: ExternalProvider>(
        &self,
        provider: &P,
        minutes: i32,
    ) -> Result<bool, AuthError> {
        let Some(check) = self.store.signature_check_claim(minutes).await? else {
            return Ok(false);
        };
        let mut tx = self.store.begin().await?;
        tx.org_set_actor(check.task_actor).await?;
        tx.org_set_tenant(check.task_tenant).await?;
        let request = tx
            .signature_request(check.task_tenant, check.task_id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let connection = tx
            .integration_connection(check.task_tenant, request.connection_id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let administrator = tx
            .org_member(check.task_tenant, connection.responsible)
            .await?
            .is_some_and(|m| m.effective && m.role == "administrator");
        // Mesma regra do banco: nada é consultado por conexão que não pode agir.
        if connection.situation != Situation::Active.key()
            || connection.responsible != check.task_actor
            || !administrator
        {
            tx.commit().await?;
            return Ok(true);
        }
        let (generation, sealed) = tx
            .integration_sealed_secret(check.task_tenant, request.connection_id)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let secret = self.open_secret(
            check.task_tenant,
            request.connection_id,
            generation,
            &sealed,
        )?;
        tx.commit().await?;
        let account = ProviderAccount {
            account: &connection.account_ref,
            secret: &secret,
        };
        let Some(status) = bounded(provider.status(&account, request.idempotency_key), None).await
        else {
            return Ok(true);
        };
        let mut tx = self.store.begin().await?;
        tx.org_set_actor(check.task_actor).await?;
        tx.org_set_tenant(check.task_tenant).await?;
        self.apply_signature_state(
            &mut tx,
            check.task_tenant,
            check.task_actor,
            &request,
            (status.sequence, status.state, status.sha256.as_deref()),
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Próximo aviso por e-mail ao responsável de uma operação que terminou
    /// sem sucesso. Só vai o tipo da operação e o caminho para a tela; nenhum
    /// dado do pedido sai por e-mail.
    pub async fn integration_pending_mail(
        &self,
    ) -> Result<Option<(IntegrationMailLease, MailDelivery)>, AuthError> {
        let mut tx = self.store.begin().await?;
        let next = tx.integration_mail_claim().await?;
        tx.commit().await?;
        let Some(lease) = next else {
            return Ok(None);
        };
        let mut tx = self.store.begin().await?;
        tx.org_set_tenant(lease.job_tenant).await?;
        let operation = tx
            .external_operation(lease.job_tenant, lease.job_operation)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let email = tx
            .user_email(lease.job_recipient)
            .await?
            .ok_or_else(AuthError::unavailable)?;
        let ready = tx.integration_mail_ready(lease).await?;
        tx.commit().await?;
        if !ready {
            return Ok(None);
        }
        let kind = OperationKind::parse(&operation.kind).ok_or_else(AuthError::unavailable)?;
        Ok(Some((
            lease,
            MailDelivery {
                id: format!("{}:{}", lease.job_operation, lease.job_lease),
                email,
                kind: "integration_attention".into(),
                token: kind.label().to_owned(),
                expires_at: String::new(),
            },
        )))
    }

    pub async fn integration_mail_result(
        &self,
        lease: IntegrationMailLease,
        receipt: Option<&str>,
    ) -> Result<bool, AuthError> {
        let receipt = receipt
            .filter(|v| !v.is_empty() && v.len() <= 256 && v.bytes().all(|b| b.is_ascii_graphic()));
        let event = if receipt.is_some() {
            "provider_accepted"
        } else {
            "unconfirmed"
        };
        let mut tx = self.store.begin().await?;
        let stored = tx.integration_mail_finish(lease, event, receipt).await?;
        tx.commit().await?;
        Ok(stored)
    }
}
