//! Adaptadores HTTP das integrações (#61). Seguem o contrato JSON publicado em
//! `docs/integracoes.md`; nenhum provedor nomeado está embutido. O endereço do
//! provedor e a credencial do servidor vêm de variáveis de ambiente, nunca do
//! repositório. Cada chamada termina em até 20 segundos, abaixo do limite de
//! 30 segundos do processamento e da reserva de 2 minutos no banco.
use base64::{Engine, engine::general_purpose::STANDARD};
use canteiro_application::auth::organizations::integrations::{
    DeliveryReply, ExternalProvider, ProviderAccount, ProviderReply, ProviderStatus,
    SignatureSubmission, WebhookTransport, webhook_signature,
};
use canteiro_domain::integrations::{SignatureState, valid_sha256};
use reqwest::{Client, StatusCode, dns};
use std::{future::Future, net::IpAddr, net::SocketAddr, sync::Arc, time::Duration};
use uuid::Uuid;

/// Tempo máximo de cada chamada HTTP.
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REPLY_BYTES: usize = 16 * 1024;

/// Endereço que um aviso pode alcançar: só rede pública. Recusa rede local,
/// privada, de serviço da nuvem e endereços reservados (proteção contra SSRF).
pub fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
                || (o[0] == 198 && (o[1] & 0xFE) == 18)
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_address(IpAddr::V4(v4));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xFE00) == 0xFC00
                || (s[0] & 0xFFC0) == 0xFE80
                || s[0] == 0x2001 && s[1] == 0x0DB8)
        }
    }
}

/// Resolve o nome e descarta endereços que não são públicos. Se nada sobra, a
/// chamada não sai: vale também para nomes públicos que apontam para dentro.
struct PublicOnly;

impl dns::Resolve for PublicOnly {
    fn resolve(&self, name: dns::Name) -> dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| public_address(a.ip()))
                .collect();
            if found.is_empty() {
                return Err("destino sem endereço público".into());
            }
            let addrs: dns::Addrs = Box::new(found.into_iter());
            Ok(addrs)
        })
    }
}

fn client(public_only: bool, timeout: Duration) -> Result<Client, String> {
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(5));
    if public_only {
        // Proxy resolveria o nome por conta própria e contornaria a conferência
        // de endereço público: os avisos saem sempre em conexão direta.
        builder = builder.dns_resolver(Arc::new(PublicOnly)).no_proxy();
    }
    #[cfg(test)]
    {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|_| "Não foi possível preparar o cliente HTTP das integrações.".to_owned())
}

/// Lê a resposta até o limite. Resposta maior ou cortada não comprova nada.
async fn body(mut response: reqwest::Response) -> Option<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|n| n > MAX_REPLY_BYTES as u64)
    {
        return None;
    }
    let mut out = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if chunk.len() > MAX_REPLY_BYTES - out.len() {
                    return None;
                }
                out.extend_from_slice(&chunk);
            }
            Ok(None) => return Some(out),
            Err(_) => return None,
        }
    }
}

/// Erro de transporte: sem conexão, nada saiu; depois de enviado, a resposta
/// pode ter se perdido e o destino pode ter recebido.
fn transport_error(error: &reqwest::Error) -> ProviderReply {
    if error.is_connect() || error.is_builder() {
        ProviderReply::Unavailable
    } else {
        ProviderReply::Timeout
    }
}

fn valid_reference(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

#[derive(serde::Deserialize)]
struct Receipt {
    referencia: String,
}

#[derive(serde::Deserialize)]
struct Situation {
    referencia: String,
    sequencia: Option<i64>,
    situacao: Option<SignatureState>,
    sha256: Option<String>,
}

/// Sem provedor configurado nenhum pedido de assinatura é reservado (a fila só
/// entrega avisos para sistema externo); este tipo só fecha a assinatura.
pub struct NoProvider;

impl ExternalProvider for NoProvider {
    fn submit(
        &self,
        _: &ProviderAccount<'_>,
        _: &SignatureSubmission<'_>,
    ) -> impl Future<Output = ProviderReply> + Send {
        std::future::ready(ProviderReply::Unavailable)
    }
    fn lookup(
        &self,
        _: &ProviderAccount<'_>,
        _: Uuid,
    ) -> impl Future<Output = ProviderReply> + Send {
        std::future::ready(ProviderReply::Unavailable)
    }
    fn status(
        &self,
        _: &ProviderAccount<'_>,
        _: Uuid,
    ) -> impl Future<Output = Option<ProviderStatus>> + Send {
        std::future::ready(None)
    }
}

/// Provedor de assinatura que segue o contrato HTTP genérico.
pub struct HttpSignatureProvider {
    client: Client,
    base: String,
    token: Option<String>,
}

impl HttpSignatureProvider {
    /// `base` já validado por `provider_base_url`. `token` é a credencial do
    /// servidor junto ao provedor, quando ele exigir.
    pub fn new(base: String, token: Option<String>) -> Result<Self, String> {
        if token
            .as_deref()
            .is_some_and(|t| t.is_empty() || t.len() > 512 || t.chars().any(char::is_control))
        {
            return Err("A credencial do provedor de assinatura é inválida.".into());
        }
        Ok(Self {
            client: client(false, HTTP_TIMEOUT)?,
            base,
            token,
        })
    }

    #[cfg(test)]
    fn with_timeout(base: String, token: Option<String>, timeout: Duration) -> Self {
        Self {
            client: client(false, timeout).expect("cliente de teste"),
            base,
            token,
        }
    }

    fn signed(
        &self,
        request: reqwest::RequestBuilder,
        account: &ProviderAccount<'_>,
        key: Uuid,
        body: &[u8],
    ) -> reqwest::RequestBuilder {
        let timestamp = time::OffsetDateTime::now_utc().unix_timestamp().to_string();
        let signature = webhook_signature(account.secret, &timestamp, body);
        let mut request = request
            .header("Idempotency-Key", key.to_string())
            .header("X-Canteiro-Conta", account.account)
            .header("X-Canteiro-Tempo", timestamp)
            .header("X-Canteiro-Assinatura", signature);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        request
    }

    async fn situation(
        &self,
        account: &ProviderAccount<'_>,
        key: Uuid,
    ) -> Result<Option<Situation>, ()> {
        let url = format!("{}/pedidos/{key}", self.base);
        let response = self
            .signed(self.client.get(url), account, key, b"")
            .send()
            .await
            .map_err(|_| ())?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(None),
            StatusCode::OK => {
                let raw = body(response).await.ok_or(())?;
                let found: Situation = serde_json::from_slice(&raw).map_err(|_| ())?;
                if valid_reference(&found.referencia) {
                    Ok(Some(found))
                } else {
                    Err(())
                }
            }
            _ => Err(()),
        }
    }
}

impl ExternalProvider for HttpSignatureProvider {
    fn submit(
        &self,
        account: &ProviderAccount<'_>,
        submission: &SignatureSubmission<'_>,
    ) -> impl Future<Output = ProviderReply> + Send {
        let request: serde_json::Value =
            serde_json::from_str(submission.request).unwrap_or(serde_json::Value::Null);
        let payload = serde_json::json!({
            "chave": submission.key,
            "conta": account.account,
            "pedido": request,
            "arquivo": {
                "tipo": submission.content_type,
                "base64": STANDARD.encode(submission.document),
            },
        })
        .to_string();
        let url = format!("{}/pedidos", self.base);
        let call = self
            .signed(
                self.client.post(url),
                account,
                submission.key,
                payload.as_bytes(),
            )
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(payload);
        async move {
            let response = match call.send().await {
                Ok(r) => r,
                Err(e) => return transport_error(&e),
            };
            let status = response.status();
            if status.is_success() || status == StatusCode::CONFLICT {
                // 409: o provedor já tinha o pedido com esta chave.
                return match body(response)
                    .await
                    .and_then(|raw| serde_json::from_slice::<Receipt>(&raw).ok())
                {
                    Some(r) if valid_reference(&r.referencia) => {
                        ProviderReply::Accepted(r.referencia)
                    }
                    // Aceite sem recibo legível: trata como resposta perdida,
                    // e a próxima ação consulta antes de qualquer reenvio.
                    _ => ProviderReply::Timeout,
                };
            }
            if status == StatusCode::REQUEST_TIMEOUT
                || status == StatusCode::TOO_MANY_REQUESTS
                || status.is_server_error()
            {
                ProviderReply::Unavailable
            } else {
                ProviderReply::Rejected
            }
        }
    }

    async fn lookup(&self, account: &ProviderAccount<'_>, key: Uuid) -> ProviderReply {
        match self.situation(account, key).await {
            Ok(Some(found)) => ProviderReply::Found(found.referencia),
            Ok(None) => ProviderReply::NotFound,
            Err(()) => ProviderReply::Unavailable,
        }
    }

    async fn status(&self, account: &ProviderAccount<'_>, key: Uuid) -> Option<ProviderStatus> {
        let found = self.situation(account, key).await.ok()??;
        let sha256 = found.sha256.filter(|s| valid_sha256(s));
        Some(ProviderStatus {
            sequence: found.sequencia.filter(|s| *s > 0)?,
            state: found.situacao?,
            sha256,
        })
    }
}

/// Transporte dos avisos para sistema externo (documental ou financeiro): um
/// POST assinado para o endereço HTTPS cadastrado na conexão.
pub struct HttpWebhookTransport {
    client: Client,
    /// Só em testes: envia a 127.0.0.1 nesta porta, por HTTP, mantendo o
    /// caminho e os cabeçalhos. Em produção é sempre `None`.
    local_port: Option<u16>,
}

impl HttpWebhookTransport {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            client: client(true, HTTP_TIMEOUT)?,
            local_port: None,
        })
    }

    #[cfg(test)]
    fn local(port: u16) -> Self {
        Self {
            client: client(false, HTTP_TIMEOUT).expect("cliente de teste"),
            local_port: Some(port),
        }
    }
}

impl WebhookTransport for HttpWebhookTransport {
    fn deliver(
        &self,
        url: &str,
        headers: &[(&'static str, String)],
        body: &str,
    ) -> impl Future<Output = DeliveryReply> + Send {
        // Endereço IP escrito na própria URL não passa pelo resolvedor: é
        // conferido aqui, com a mesma regra.
        let literal_blocked = url.strip_prefix("https://").is_some_and(|rest| {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let host = authority
                .strip_prefix('[')
                .and_then(|h| h.split_once(']').map(|(h, _)| h))
                .unwrap_or_else(|| authority.rsplit_once(':').map_or(authority, |(h, _)| h));
            host.parse::<IpAddr>().is_ok_and(|ip| !public_address(ip))
        });
        let target = match (self.local_port, url.strip_prefix("https://")) {
            _ if literal_blocked => None,
            (None, Some(_)) => Some(url.to_owned()),
            (Some(port), Some(rest)) => Some(format!(
                "http://127.0.0.1:{port}/{}",
                rest.split_once('/').map_or("", |(_, path)| path)
            )),
            _ => None,
        };
        let mut request = target.map(|t| {
            self.client
                .post(t)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.to_owned())
        });
        for (name, value) in headers {
            request = request.map(|r| r.header(*name, value));
        }
        async move {
            let Some(request) = request else {
                return DeliveryReply::Rejected;
            };
            match request.send().await {
                Ok(r) if r.status().is_success() => DeliveryReply::Accepted,
                Ok(r)
                    if r.status() == StatusCode::REQUEST_TIMEOUT
                        || r.status() == StatusCode::TOO_MANY_REQUESTS
                        || r.status().is_server_error() =>
                {
                    DeliveryReply::Unavailable
                }
                Ok(_) => DeliveryReply::Rejected,
                Err(e) if e.is_connect() || e.is_builder() => DeliveryReply::Unavailable,
                Err(_) => DeliveryReply::Timeout,
            }
        }
    }
}

#[cfg(test)]
mod tests;
