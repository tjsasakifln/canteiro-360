//! Operações externas. A ação é reservada no banco antes da chamada; depois
//! de envio sem resposta, o pedido de assinatura é consultado antes de
//! qualquer reenvio. Provedor e transporte são traços: os testes usam um
//! provedor simulado e um receptor local, nunca um serviço real.
use super::*;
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

pub trait ExternalProvider: Sync {
    /// Envia o pedido com a chave de idempotência da operação.
    fn submit(&self, key: Uuid, body: &str) -> impl Future<Output = ProviderReply> + Send;
    /// Consulta se o provedor recebeu o pedido com esta chave.
    fn lookup(&self, key: Uuid) -> impl Future<Output = ProviderReply> + Send;
    /// Situação atual do pedido, quando o provedor a conhece.
    fn status(&self, key: Uuid) -> impl Future<Output = Option<ProviderStatus>> + Send;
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
    submits: AtomicUsize,
    lookups: AtomicUsize,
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
            submits: AtomicUsize::new(0),
            lookups: AtomicUsize::new(0),
        }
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
    fn submit(&self, key: Uuid, body: &str) -> impl Future<Output = ProviderReply> + Send {
        self.submits.fetch_add(1, Ordering::SeqCst);
        let mode = *self.mode.lock().expect("trava do simulado");
        let reply = match mode {
            SimulatedMode::Accept | SimulatedMode::AcceptAndLoseReply => {
                self.received
                    .lock()
                    .expect("trava do simulado")
                    .entry(key)
                    .or_insert_with(|| body.to_owned());
                if mode == SimulatedMode::Accept {
                    ProviderReply::Accepted(format!("sim-{key}"))
                } else {
                    ProviderReply::Timeout
                }
            }
            SimulatedMode::Reject => ProviderReply::Rejected,
            SimulatedMode::Unavailable => ProviderReply::Unavailable,
        };
        std::future::ready(reply)
    }
    fn lookup(&self, key: Uuid) -> impl Future<Output = ProviderReply> + Send {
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
    fn status(&self, key: Uuid) -> impl Future<Output = Option<ProviderStatus>> + Send {
        std::future::ready(
            self.statuses
                .lock()
                .expect("trava do simulado")
                .get(&key)
                .cloned(),
        )
    }
}

impl AuthService {
    /// Processa a próxima operação externa da fila. Devolve `false` quando
    /// não há nada a fazer.
    pub async fn external_run_next<P: ExternalProvider, T: WebhookTransport>(
        &self,
        provider: &P,
        transport: &T,
    ) -> Result<bool, AuthError> {
        let Some(lease) = self
            .store
            .external_claim(&[
                OperationKind::SignatureRequest.key(),
                OperationKind::WebhookDelivery.key(),
            ])
            .await?
        else {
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
        let destination = if kind == OperationKind::WebhookDelivery {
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
            Some((connection.destination_url.unwrap_or_default(), secret))
        } else {
            None
        };
        tx.commit().await?;
        let action = match next_step(kind, &history) {
            Step::Submit => AttemptAction::Submit,
            Step::Lookup => AttemptAction::Lookup,
            Step::Done => return Ok(true),
        };
        // Reserva no banco antes da chamada: se o processo cair aqui, a
        // próxima reserva registra tentativa sem resposta.
        if !self.store.external_start(&lease, action.key()).await? {
            return Ok(true);
        }
        let reply = match (kind, action, destination) {
            (OperationKind::SignatureRequest, AttemptAction::Submit, _) => {
                provider
                    .submit(operation.idempotency_key, &operation.request)
                    .await
            }
            (OperationKind::SignatureRequest, AttemptAction::Lookup, _) => {
                provider.lookup(operation.idempotency_key).await
            }
            (OperationKind::WebhookDelivery, _, Some((url, secret))) => {
                let timestamp = time::OffsetDateTime::now_utc().unix_timestamp().to_string();
                let signature =
                    webhook_signature(&secret, &timestamp, operation.request.as_bytes());
                let headers = [
                    ("X-Canteiro-Evento", operation.idempotency_key.to_string()),
                    ("X-Canteiro-Tempo", timestamp),
                    ("X-Canteiro-Assinatura", signature),
                ];
                match transport.deliver(&url, &headers, &operation.request).await {
                    DeliveryReply::Accepted => ProviderReply::Accepted("entregue".into()),
                    DeliveryReply::Rejected => ProviderReply::Rejected,
                    DeliveryReply::Timeout => ProviderReply::Timeout,
                    DeliveryReply::Unavailable => ProviderReply::Unavailable,
                }
            }
            _ => ProviderReply::Unavailable,
        };
        let (outcome, reference) = reply.outcome();
        self.store
            .external_finish(&lease, outcome.key(), reference)
            .await?;
        Ok(true)
    }

    /// Confere com o provedor um pedido de assinatura sem desfecho. Só
    /// aplica estado mais novo que o último registrado.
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
        tx.commit().await?;
        let Some(status) = provider.status(request.idempotency_key).await else {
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
}
