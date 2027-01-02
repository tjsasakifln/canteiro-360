//! Adaptadores contra um servidor falso em 127.0.0.1. Nenhum serviço real é
//! chamado e nenhum segredo real é usado.
use super::*;
use axum::{
    Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode as Code},
    routing::{get, post},
};
use std::sync::Mutex;

const SECRET: &[u8] = b"segredo-ficticio-de-teste-com-32-bytes!!";

#[derive(Default)]
struct Seen {
    requests: Mutex<Vec<(String, HeaderMap, Vec<u8>)>>,
}

async fn serve(router: Router) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("porta local");
    let port = listener.local_addr().expect("endereço local").port();
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("servidor falso");
    });
    port
}

fn account() -> ProviderAccount<'static> {
    ProviderAccount {
        account: "conta-ficticia-01",
        secret: SECRET,
    }
}

/// Provedor falso que segue o contrato: responde conforme o código pedido no
/// próprio pedido e guarda o que recebeu.
async fn fake_provider(reply: Code, referencia: &'static str) -> (u16, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let router = Router::new()
        .route(
            "/v1/pedidos",
            post(
                move |State(seen): State<Arc<Seen>>, headers: HeaderMap, body: Bytes| async move {
                    seen.requests.lock().expect("trava").push((
                        "POST /v1/pedidos".into(),
                        headers,
                        body.to_vec(),
                    ));
                    (
                        reply,
                        serde_json::json!({ "referencia": referencia }).to_string(),
                    )
                },
            ),
        )
        .route(
            "/v1/pedidos/{chave}",
            get(
                |State(seen): State<Arc<Seen>>, Path(chave): Path<String>, headers: HeaderMap| async move {
                    seen.requests.lock().expect("trava").push((
                        format!("GET {chave}"),
                        headers,
                        vec![],
                    ));
                    if chave.starts_with("00000000") {
                        return (Code::NOT_FOUND, String::new());
                    }
                    (
                        Code::OK,
                        serde_json::json!({
                            "referencia": "ref-ficticia-7",
                            "sequencia": 4,
                            "situacao": "signed",
                            "sha256": "a".repeat(64),
                        })
                        .to_string(),
                    )
                },
            ),
        )
        .with_state(seen.clone());
    (serve(router).await, seen)
}

fn submission(key: Uuid) -> SignatureSubmission<'static> {
    SignatureSubmission {
        key,
        request: r#"{"pedido":"ficticio","revisao":2}"#,
        document: b"%PDF-1.4 documento ficticio",
        content_type: "application/pdf",
    }
}

#[tokio::test]
async fn submit_follows_the_contract_and_signs_with_the_connection_secret() {
    let (port, seen) = fake_provider(Code::CREATED, "ref-ficticia-1").await;
    let provider = HttpSignatureProvider::new(
        format!("http://127.0.0.1:{port}/v1"),
        Some("credencial-ficticia-do-servidor".into()),
    )
    .expect("provedor");
    let key = Uuid::new_v4();
    let reply = provider.submit(&account(), &submission(key)).await;
    assert_eq!(reply, ProviderReply::Accepted("ref-ficticia-1".into()));
    let requests = seen.requests.lock().expect("trava");
    let (_, headers, body) = &requests[0];
    let header = |name: &str| headers[name].to_str().expect("cabeçalho").to_owned();
    assert_eq!(header("idempotency-key"), key.to_string());
    assert_eq!(header("x-canteiro-conta"), "conta-ficticia-01");
    assert_eq!(
        header("authorization"),
        "Bearer credencial-ficticia-do-servidor"
    );
    let expected = webhook_signature(SECRET, &header("x-canteiro-tempo"), body);
    assert_eq!(header("x-canteiro-assinatura"), expected);
    let sent: serde_json::Value = serde_json::from_slice(body).expect("JSON");
    assert_eq!(sent["chave"], key.to_string());
    assert_eq!(sent["pedido"]["revisao"], 2);
    assert_eq!(sent["arquivo"]["tipo"], "application/pdf");
    assert_eq!(
        STANDARD
            .decode(sent["arquivo"]["base64"].as_str().expect("arquivo"))
            .expect("base64"),
        b"%PDF-1.4 documento ficticio"
    );
}

#[tokio::test]
async fn submit_maps_each_answer_without_guessing_delivery() {
    for (code, expected) in [
        (
            Code::CONFLICT,
            ProviderReply::Accepted("ref-ficticia-2".into()),
        ),
        (Code::UNPROCESSABLE_ENTITY, ProviderReply::Rejected),
        (Code::UNAUTHORIZED, ProviderReply::Rejected),
        (Code::TOO_MANY_REQUESTS, ProviderReply::Unavailable),
        (Code::SERVICE_UNAVAILABLE, ProviderReply::Unavailable),
    ] {
        let (port, _) = fake_provider(code, "ref-ficticia-2").await;
        let provider = HttpSignatureProvider::new(format!("http://127.0.0.1:{port}/v1"), None)
            .expect("provedor");
        assert_eq!(
            provider
                .submit(&account(), &submission(Uuid::new_v4()))
                .await,
            expected,
            "resposta {code}"
        );
    }
    // Aceite com recibo ilegível não prova nada: a próxima ação é consultar.
    let (port, _) = fake_provider(Code::OK, "referência com espaço").await;
    let provider =
        HttpSignatureProvider::new(format!("http://127.0.0.1:{port}/v1"), None).expect("provedor");
    assert_eq!(
        provider
            .submit(&account(), &submission(Uuid::new_v4()))
            .await,
        ProviderReply::Timeout
    );
}

#[tokio::test]
async fn no_server_means_nothing_left_and_slow_server_means_unknown_delivery() {
    // Porta fechada: a conexão não abriu, nada saiu.
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("porta");
    let port = closed.local_addr().expect("endereço").port();
    drop(closed);
    let provider =
        HttpSignatureProvider::new(format!("http://127.0.0.1:{port}/v1"), None).expect("provedor");
    assert_eq!(
        provider
            .submit(&account(), &submission(Uuid::new_v4()))
            .await,
        ProviderReply::Unavailable
    );
    // Servidor que recebe e não responde no prazo: o destino pode ter recebido.
    let router = Router::new().route(
        "/v1/pedidos",
        post(|| async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Code::CREATED
        }),
    );
    let port = serve(router).await;
    let provider = HttpSignatureProvider::with_timeout(
        format!("http://127.0.0.1:{port}/v1"),
        None,
        Duration::from_millis(300),
    );
    assert_eq!(
        provider
            .submit(&account(), &submission(Uuid::new_v4()))
            .await,
        ProviderReply::Timeout
    );
}

#[tokio::test]
async fn lookup_and_status_read_the_same_contract() {
    let (port, seen) = fake_provider(Code::CREATED, "ref").await;
    let provider =
        HttpSignatureProvider::new(format!("http://127.0.0.1:{port}/v1"), None).expect("provedor");
    let key = Uuid::new_v4();
    assert_eq!(
        provider.lookup(&account(), key).await,
        ProviderReply::Found("ref-ficticia-7".into())
    );
    assert_eq!(
        provider.lookup(&account(), Uuid::nil()).await,
        ProviderReply::NotFound
    );
    let status = provider.status(&account(), key).await.expect("situação");
    assert_eq!(status.sequence, 4);
    assert_eq!(status.state, SignatureState::Signed);
    assert_eq!(status.sha256.as_deref(), Some("a".repeat(64).as_str()));
    assert!(provider.status(&account(), Uuid::nil()).await.is_none());
    let requests = seen.requests.lock().expect("trava");
    assert!(
        requests
            .iter()
            .all(|(_, h, _)| h["idempotency-key"].to_str().is_ok())
    );
}

#[tokio::test]
async fn outbound_notice_is_posted_with_headers_and_mapped() {
    let seen = Arc::new(Seen::default());
    let router = Router::new()
        .route(
            "/avisos/{codigo}",
            post(
                |State(seen): State<Arc<Seen>>,
                 Path(codigo): Path<u16>,
                 headers: HeaderMap,
                 body: Bytes| async move {
                    seen.requests.lock().expect("trava").push((
                        codigo.to_string(),
                        headers,
                        body.to_vec(),
                    ));
                    Code::from_u16(codigo).expect("código")
                },
            ),
        )
        .with_state(seen.clone());
    let port = serve(router).await;
    let transport = HttpWebhookTransport::local(port);
    let headers = [
        ("X-Canteiro-Evento", "evento-ficticio".to_owned()),
        ("X-Canteiro-Assinatura", "v1=abc".to_owned()),
    ];
    for (code, expected) in [
        (204, DeliveryReply::Accepted),
        (410, DeliveryReply::Rejected),
        (408, DeliveryReply::Unavailable),
        (502, DeliveryReply::Unavailable),
    ] {
        let url = format!("https://erp.exemplo.test/avisos/{code}");
        assert_eq!(
            transport
                .deliver(&url, &headers, r#"{"evento":"ficticio"}"#)
                .await,
            expected
        );
    }
    {
        let requests = seen.requests.lock().expect("trava");
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].1["x-canteiro-evento"], "evento-ficticio");
        assert_eq!(requests[0].2, br#"{"evento":"ficticio"}"#);
    }
    // Endereço sem https não recebe nada.
    assert_eq!(
        transport
            .deliver("http://erp.exemplo.test/avisos/204", &headers, "{}")
            .await,
        DeliveryReply::Rejected
    );
    assert_eq!(seen.requests.lock().expect("trava").len(), 4);
}

#[tokio::test]
async fn outbound_notice_never_reaches_internal_addresses() {
    let transport = HttpWebhookTransport::new().expect("transporte");
    // Nome que resolve para dentro: o resolvedor descarta e nada sai.
    assert_eq!(
        transport
            .deliver("https://localhost/aviso", &[], "{}")
            .await,
        DeliveryReply::Unavailable
    );
    // Endereço interno escrito na URL: recusado antes de qualquer conexão,
    // mesmo no transporte de teste que enviaria a 127.0.0.1.
    let local = HttpWebhookTransport::local(9);
    for url in [
        "https://127.0.0.1/aviso",
        "https://10.0.0.8:8443/aviso",
        "https://169.254.169.254/latest",
        "https://[::1]/aviso",
    ] {
        assert_eq!(
            transport.deliver(url, &[], "{}").await,
            DeliveryReply::Rejected,
            "{url}"
        );
        assert_eq!(
            local.deliver(url, &[], "{}").await,
            DeliveryReply::Rejected,
            "{url}"
        );
    }
}

#[test]
fn only_public_addresses_are_reachable() {
    for ip in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.0.10",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "fd00::1",
        "fe80::1",
        "::ffff:10.0.0.1",
    ] {
        assert!(!public_address(ip.parse().expect("ip")), "{ip}");
    }
    for ip in ["8.8.8.8", "1.1.1.1", "2606:4700:4700::1111"] {
        assert!(public_address(ip.parse().expect("ip")), "{ip}");
    }
}
