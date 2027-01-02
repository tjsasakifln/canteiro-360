//! #61 contra PostgreSQL real: conexões, API isolada por empresa, avisos
//! assinados, operações externas com consulta antes de repetir e exportação.
//! Nenhum serviço real: provedor simulado e receptor HTTP local.
use super::{
    Fixture, Person,
    contract_start_tests::{accepted_pdf, scoped_grant},
    error,
};
use crate::auth::{
    AuthError, crypto,
    organizations::integrations::{
        ApiRequest, DeliveryReply, ProviderStatus, SimulatedMode, SimulatedProvider,
        WebhookHeaders, WebhookTransport, webhook_signature,
    },
};
use canteiro_contracts::{integrations::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId, EntityVersion, TenantId, integrations::*,
    measurement_review::EvidenceDocument,
};
use std::{
    future::Future,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

struct Side {
    admin: Person,
    tenant: Uuid,
    context: ReliabilityScope,
    work: EntityId,
    document: EntityId,
    sha: String,
}

async fn side(f: &Fixture, tag: &str) -> Side {
    let admin = f.person(tag, true).await;
    let (id, _) = f.create(&admin, &format!("Empresa {tag}")).await;
    let scope = f.select(&admin, &id).await;
    let tenant: Uuid = id.parse().unwrap();
    let work = EntityId::from_uuid(Uuid::new_v4()).unwrap();
    sqlx::query(
        "INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work',$3,$4)",
    )
    .bind(tenant)
    .bind(work.as_uuid())
    .bind(format!("Obra fictícia {tag}"))
    .bind(admin.id)
    .execute(&f.admin)
    .await
    .unwrap();
    let t = TenantId::from_uuid(tenant).unwrap();
    scoped_grant(
        f,
        t,
        &admin,
        &admin,
        work,
        ("manager", &["view", "manage_portfolio"][..], 0),
    )
    .await;
    let document = accepted_pdf(
        f,
        t,
        &admin,
        work,
        &format!("Projeto fictício {tag}"),
        "technical",
    )
    .await;
    let sha: String = sqlx::query_scalar(
        "SELECT sha256 FROM canteiro.document_versions WHERE tenant_id=$1 AND document_id=$2 AND version=1",
    )
    .bind(tenant)
    .bind(document.as_uuid())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    Side {
        admin,
        tenant,
        context: ReliabilityScope {
            organization_id: scope.organization_id,
            context_version: scope.context_version,
        },
        work,
        document,
        sha,
    }
}

async fn today(f: &Fixture) -> CivilDate {
    let day: time::Date =
        sqlx::query_scalar("SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    CivilDate::from_naive_date(day).unwrap()
}

fn plus(day: CivilDate, days: i64) -> CivilDate {
    CivilDate::from_naive_date(day.as_naive_date() + time::Duration::days(days)).unwrap()
}

fn command(s: &Side, change: IntegrationChange) -> IntegrationCommand {
    IntegrationCommand {
        context: s.context.clone(),
        operation_key: Uuid::new_v4().to_string(),
        reason: "Integração fictícia de teste".into(),
        change,
    }
}

async fn run(
    f: &Fixture,
    who: &Person,
    c: IntegrationCommand,
) -> Result<IntegrationReceipt, AuthError> {
    f.service.integration_execute(&who.token, c).await
}

async fn connection(
    f: &Fixture,
    s: &Side,
    kind: ConnectionKind,
    scope_ids: Vec<EntityId>,
) -> (EntityId, RevealedSecret) {
    let expires_on = plus(today(f).await, 30);
    let input = ConnectionInput {
        kind,
        label: format!("Conexão {}", kind.label()),
        account_ref: "conta-ficticia.01".into(),
        scopes: if kind == ConnectionKind::ApiClient {
            ApiScope::ALL.to_vec()
        } else {
            vec![]
        },
        scope_ids,
        destination_url: (kind == ConnectionKind::OutboundWebhook)
            .then(|| "https://destino.example.com/avisos".to_owned()),
        expires_on,
    };
    let r = run(f, &s.admin, command(s, IntegrationChange::Create { input }))
        .await
        .unwrap();
    (r.id, r.secret.unwrap())
}

async fn page(f: &Fixture, s: &Side, scope: Option<EntityId>) -> IntegrationsPage {
    f.service
        .integration_page(&s.admin.token, Some(&s.context), scope)
        .await
        .unwrap()
}

async fn version_of(f: &Fixture, s: &Side, id: EntityId) -> i64 {
    page(f, s, None)
        .await
        .connections
        .iter()
        .find(|c| c.id == id)
        .unwrap()
        .version
}

fn bearer(secret: &RevealedSecret) -> String {
    format!("Bearer {}", secret.value)
}

async fn count(f: &Fixture, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&f.admin)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn op22_connection_secret_once_repeat_version_concurrency_and_public_accounts() {
    let f = Fixture::new(6).await;
    let a = side(&f, "alfa").await;
    let day = today(&f).await;
    let input = |label: &str, account: &str| ConnectionInput {
        kind: ConnectionKind::ApiClient,
        label: label.into(),
        account_ref: account.into(),
        scopes: vec![ApiScope::Documents],
        scope_ids: vec![a.work],
        destination_url: None,
        expires_on: plus(day, 30),
    };
    // Contas de sistema público e destinos governamentais são recusados.
    for (label, account) in [("Integração SICOP", "conta"), ("ERP", "usuario.sgpe")] {
        let e = run(
            &f,
            &a.admin,
            command(
                &a,
                IntegrationChange::Create {
                    input: input(label, account),
                },
            ),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(e.code(), "invalid_input");
        assert!(e.message().contains("SICOP e SGPe"), "{}", e.message());
    }
    let mut gov = input("Aviso público", "conta");
    gov.kind = ConnectionKind::OutboundWebhook;
    gov.scopes.clear();
    gov.scope_ids.clear();
    gov.destination_url = Some("https://compras.exemplo.gov.br/aviso".into());
    error(
        run(
            &f,
            &a.admin,
            command(&a, IntegrationChange::Create { input: gov }),
        )
        .await,
        "invalid_input",
    );
    // Quem não administra ou não tem duas etapas não gere conexões.
    let member = f.person("membro", true).await;
    f.add(&a.admin, &member, super::OrganizationRole::Member)
        .await;
    let member_scope = f.select(&member, &a.tenant.to_string()).await;
    let member_ctx = ReliabilityScope {
        organization_id: member_scope.organization_id,
        context_version: member_scope.context_version,
    };
    let mut c = command(
        &a,
        IntegrationChange::Create {
            input: input("ERP", "erp.ficticio"),
        },
    );
    c.context = member_ctx.clone();
    error(run(&f, &member, c).await, "integration_manager");
    let page_member = f
        .service
        .integration_page(&member.token, Some(&member_ctx), None)
        .await
        .unwrap();
    assert!(!page_member.manager && page_member.connections.is_empty());

    // O segredo aparece uma vez; a repetição não o revela de novo.
    let create = command(
        &a,
        IntegrationChange::Create {
            input: input("ERP", "erp.ficticio"),
        },
    );
    let first = run(&f, &a.admin, create.clone()).await.unwrap();
    let secret = first.secret.unwrap();
    assert!(secret.value.starts_with("c360_") && !first.repeated);
    let again = run(&f, &a.admin, create.clone()).await.unwrap();
    assert!(again.repeated && again.secret.is_none() && again.id == first.id);
    let mut swapped = create.clone();
    swapped.reason = "Outro conteúdo com a mesma chave".into();
    error(run(&f, &a.admin, swapped).await, "idempotency_conflict");
    // O segredo não fica guardado em claro em lugar nenhum.
    let stored: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM canteiro.integration_secrets s WHERE row_to_json(s)::TEXT LIKE '%'||$1||'%')
              + (SELECT count(*) FROM canteiro.integration_connections s WHERE row_to_json(s)::TEXT LIKE '%'||$1||'%')
              + (SELECT count(*) FROM canteiro.organization_audit s WHERE row_to_json(s)::TEXT LIKE '%'||$1||'%')",
    )
    .bind(secret.value.rsplit('_').next().unwrap())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(stored, 0);
    let view = page(&f, &a, None).await;
    let shown = serde_json::to_string(&view).unwrap();
    assert!(!shown.contains(secret.value.rsplit('_').next().unwrap()));
    let c0 = view.connections.iter().find(|c| c.id == first.id).unwrap();
    assert_eq!(
        (c0.situation, c0.version, c0.prefix.as_str()),
        (Situation::Active, 0, secret.prefix.as_str())
    );
    assert!(
        f.service
            .api_v1(&bearer(&secret), ApiRequest::Documents(a.work))
            .await
            .is_ok()
    );

    // Trocar o segredo invalida o anterior na hora; versão antiga é recusada.
    let rotated = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Rotate {
                connection: first.id,
                expected_version: 0,
            },
        ),
    )
    .await
    .unwrap()
    .secret
    .unwrap();
    error(
        f.service
            .api_v1(&bearer(&secret), ApiRequest::Documents(a.work))
            .await,
        "api_unauthorized",
    );
    assert!(
        f.service
            .api_v1(&bearer(&rotated), ApiRequest::Documents(a.work))
            .await
            .is_ok()
    );
    error(
        run(
            &f,
            &a.admin,
            command(
                &a,
                IntegrationChange::Rotate {
                    connection: first.id,
                    expected_version: 0,
                },
            ),
        )
        .await,
        "version_conflict",
    );
    // Duas suspensões simultâneas da mesma versão: uma passa, a outra conflita.
    let (x, y) = tokio::join!(
        run(
            &f,
            &a.admin,
            command(
                &a,
                IntegrationChange::Suspend {
                    connection: first.id,
                    expected_version: 1
                }
            )
        ),
        run(
            &f,
            &a.admin,
            command(
                &a,
                IntegrationChange::Suspend {
                    connection: first.id,
                    expected_version: 1
                }
            )
        ),
    );
    assert_eq!([x.is_ok(), y.is_ok()].iter().filter(|v| **v).count(), 1);
    let failed = if x.is_err() { x } else { y };
    error(failed, "version_conflict");
    assert_eq!(version_of(&f, &a, first.id).await, 2);
    error(
        f.service
            .api_v1(&bearer(&rotated), ApiRequest::Documents(a.work))
            .await,
        "api_unauthorized",
    );
    run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Reactivate {
                connection: first.id,
                expected_version: 2,
            },
        ),
    )
    .await
    .unwrap();
    assert!(
        f.service
            .api_v1(&bearer(&rotated), ApiRequest::Documents(a.work))
            .await
            .is_ok()
    );
    run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Revoke {
                connection: first.id,
                expected_version: 3,
            },
        ),
    )
    .await
    .unwrap();
    error(
        f.service
            .api_v1(&bearer(&rotated), ApiRequest::Documents(a.work))
            .await,
        "api_unauthorized",
    );
    // Revogar é definitivo, pela regra do banco.
    let e = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Reactivate {
                connection: first.id,
                expected_version: 4,
            },
        ),
    )
    .await
    .err()
    .unwrap();
    assert_eq!(e.code(), "rule_refused");
    assert!(e.message().contains("revogada"));
    let labels: Vec<String> = page(&f, &a, None)
        .await
        .connections
        .iter()
        .find(|c| c.id == first.id)
        .unwrap()
        .events
        .iter()
        .map(|e| e.label.clone())
        .collect();
    assert_eq!(
        labels,
        [
            "Segredo trocado",
            "Conexão suspensa",
            "Conexão reativada",
            "Conexão revogada"
        ]
    );
    // O histórico não é reescrito nem pelo administrador do banco.
    assert!(
        sqlx::query("DELETE FROM canteiro.integration_events")
            .execute(&f.admin)
            .await
            .is_err()
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn op22_api_isolates_company_released_scope_id_swap_and_rate_limit() {
    let f = Fixture::new(6).await;
    let a = side(&f, "alfa").await;
    let b = side(&f, "beta").await;
    // Segunda obra de A, visível para o responsável mas não liberada.
    let other = EntityId::from_uuid(Uuid::new_v4()).unwrap();
    sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work','Obra não liberada',$3)")
        .bind(a.tenant).bind(other.as_uuid()).bind(a.admin.id).execute(&f.admin).await.unwrap();
    scoped_grant(
        &f,
        TenantId::from_uuid(a.tenant).unwrap(),
        &a.admin,
        &a.admin,
        other,
        ("manager", &["view"][..], 0),
    )
    .await;
    let (_, key) = connection(&f, &a, ConnectionKind::ApiClient, vec![a.work]).await;
    let auth = bearer(&key);
    let scopes = f.service.api_v1(&auth, ApiRequest::Scopes).await.unwrap();
    let ids: Vec<String> = scopes["itens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, [a.work.to_string()]);
    let docs = f
        .service
        .api_v1(&auth, ApiRequest::Documents(a.work))
        .await
        .unwrap();
    assert_eq!(docs["versoes"][0]["sha256"], a.sha.as_str());
    // Outra empresa, obra não liberada e identificador inexistente respondem igual.
    let mut messages = vec![];
    for target in [b.work, other, EntityId::from_uuid(Uuid::new_v4()).unwrap()] {
        let e = f
            .service
            .api_v1(&auth, ApiRequest::Documents(target))
            .await
            .err()
            .unwrap();
        assert_eq!(e.code(), "api_not_found");
        messages.push(e.message().to_owned());
    }
    messages.dedup();
    assert_eq!(messages.len(), 1);
    // Credencial malformada, de outra geração ou inventada: mesma resposta.
    let wrong = format!("{}x", &auth[..auth.len() - 1]);
    for header in [
        wrong.as_str(),
        "Bearer c360_aaaaaaaaaaaa_",
        "Basic dXNlcjpwYXNz",
        "",
    ] {
        error(
            f.service.api_v1(header, ApiRequest::Scopes).await,
            "api_unauthorized",
        );
    }
    // A chave de B não enxerga A.
    let (_, key_b) = connection(&f, &b, ConnectionKind::ApiClient, vec![b.work]).await;
    error(
        f.service
            .api_v1(&bearer(&key_b), ApiRequest::Documents(a.work))
            .await,
        "api_not_found",
    );
    // Escopo não concedido.
    let day = today(&f).await;
    let narrow = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Create {
                input: ConnectionInput {
                    kind: ConnectionKind::ApiClient,
                    label: "Só contexto".into(),
                    account_ref: "bi.ficticio".into(),
                    scopes: vec![ApiScope::Context],
                    scope_ids: vec![a.work],
                    destination_url: None,
                    expires_on: plus(day, 10),
                },
            },
        ),
    )
    .await
    .unwrap()
    .secret
    .unwrap();
    error(
        f.service
            .api_v1(&bearer(&narrow), ApiRequest::Documents(a.work))
            .await,
        "api_scope",
    );
    let ctx = f
        .service
        .api_v1(&bearer(&narrow), ApiRequest::Context)
        .await
        .unwrap();
    assert_eq!(ctx["organizacao"], "Empresa alfa");
    // Liberar obra de outra empresa é recusado.
    let cross = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Create {
                input: ConnectionInput {
                    kind: ConnectionKind::ApiClient,
                    label: "Troca de obra".into(),
                    account_ref: "bi.ficticio".into(),
                    scopes: vec![ApiScope::Documents],
                    scope_ids: vec![b.work],
                    destination_url: None,
                    expires_on: plus(day, 10),
                },
            },
        ),
    )
    .await;
    error(cross, "invalid_input");
    let calls = count(&f, "SELECT count(*) FILTER (WHERE outcome='not_found')*100+count(*) FILTER (WHERE outcome='denied') FROM canteiro.integration_calls").await;
    assert_eq!(calls, 4 * 100 + 1);

    // Exportação completa de A sem nada de B, com manifesto assinado.
    let receipt = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Export {
                purpose: "Cópia fictícia".into(),
                destination: None,
            },
        ),
    )
    .await
    .unwrap();
    let archive = f
        .service
        .integration_export_file(&a.admin.token, receipt.id)
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&archive.content);
    assert!(text.contains(&a.tenant.to_string()) && text.contains("Obra fictícia alfa"));
    assert!(!text.contains(&b.tenant.to_string()) && !text.contains("Obra fictícia beta"));
    assert!(text.contains("dados/documents.json") && text.contains("dicionario.json"));
    assert!(!text.contains("dados/integration_secrets.json"));
    let parts = zip_parts(&archive.content);
    let manifest = std::str::from_utf8(&parts["manifesto.json"]).unwrap();
    let signature = std::str::from_utf8(&parts["manifesto.assinatura"]).unwrap();
    assert_eq!(
        signature,
        crypto::mac(&[73; 32], "export-manifest-v1", manifest)
    );
    let listed: serde_json::Value = serde_json::from_str(manifest).unwrap();
    for part in listed["partes"].as_array().unwrap() {
        let name = part["parte"].as_str().unwrap();
        let digest = {
            use sha2::{Digest, Sha256};
            format!("{:x}", Sha256::digest(&parts[name]))
        };
        assert_eq!(part["sha256"], digest.as_str(), "{name}");
    }
    // Outra empresa e quem não administra não baixam.
    error(
        f.service
            .integration_export_file(&b.admin.token, receipt.id)
            .await,
        "record_unavailable",
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM canteiro.organization_export_downloads"
        )
        .await,
        1
    );

    // Limite por credencial: a 61ª chamada no minuto é recusada.
    let mut limited = None;
    for _ in 0..70 {
        if let Err(e) = f.service.api_v1(&auth, ApiRequest::Scopes).await {
            limited = Some(e);
            break;
        }
    }
    assert_eq!(limited.unwrap().code(), "rate_limited");
    f.close().await;
}

/// Lê as partes de um ZIP sem compressão pelos cabeçalhos locais.
fn zip_parts(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut at = 0;
    let u16_at = |i: usize| usize::from(u16::from_le_bytes([bytes[i], bytes[i + 1]]));
    let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    while bytes.len() >= at + 30 && bytes[at..at + 4] == [0x50, 0x4b, 0x03, 0x04] {
        let size = u32_at(at + 18);
        let (name_len, extra) = (u16_at(at + 26), u16_at(at + 28));
        let name = String::from_utf8(bytes[at + 30..at + 30 + name_len].to_vec()).unwrap();
        let data = at + 30 + name_len + extra;
        out.insert(name, bytes[data..data + size].to_vec());
        at = data + size;
    }
    out
}

struct Webhook<'a> {
    f: &'a Fixture,
    public_id: String,
    secret: Vec<u8>,
}

impl Webhook<'_> {
    async fn send(&self, event: &str, body: &str, skew: i64) -> Result<String, AuthError> {
        let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM clock_timestamp())::BIGINT")
            .fetch_one(&self.f.admin)
            .await
            .unwrap();
        let ts = (now + skew).to_string();
        let signature = webhook_signature(&self.secret, &ts, body.as_bytes());
        self.f
            .service
            .webhook_receive(
                &self.public_id,
                WebhookHeaders {
                    event,
                    timestamp: &ts,
                    signature: &signature,
                },
                body.as_bytes(),
            )
            .await
            .map(|r| r.resultado)
    }
}

fn notice(event: &str, request: EntityId, sequence: i64, state: &str, sha: Option<&str>) -> String {
    serde_json::json!({"evento": event, "pedido": request, "sequencia": sequence, "situacao": state, "sha256": sha})
        .to_string()
}

async fn signature_request(
    f: &Fixture,
    s: &Side,
    provider: EntityId,
    version: i64,
    sha: &str,
) -> Result<IntegrationReceipt, AuthError> {
    run(
        f,
        &s.admin,
        command(
            s,
            IntegrationChange::RequestSignature {
                connection: provider,
                scope: s.work,
                document: EvidenceDocument {
                    id: s.document,
                    version: EntityVersion::new(version).unwrap(),
                },
                sha256: sha.into(),
                signer_name: "Pessoa Fictícia".into(),
                signer_email: "assina@example.test".into(),
            },
        ),
    )
    .await
}

async fn new_revision(f: &Fixture, s: &Side) -> String {
    let content = format!("%PDF-1.7 revisão fictícia {}", Uuid::new_v4()).into_bytes();
    let sha = {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(&content))
    };
    sqlx::query("INSERT INTO canteiro.document_versions(tenant_id,document_id,version,sha256,content,content_type,file_name,description,category,created_by,scanner) VALUES($1,$2,2,$3,$4,'application/pdf','origem.pdf','Revisão 2 fictícia','technical',$5,'clamav-instream')")
        .bind(s.tenant).bind(s.document.as_uuid()).bind(&sha).bind(content).bind(s.admin.id).execute(&f.admin).await.unwrap();
    sqlx::query("UPDATE canteiro.documents SET active_version=2 WHERE tenant_id=$1 AND id=$2")
        .bind(s.tenant)
        .bind(s.document.as_uuid())
        .execute(&f.admin)
        .await
        .unwrap();
    sha
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn op22_webhook_forged_expired_repeated_out_of_order_and_superseded_revision() {
    let f = Fixture::new(6).await;
    let a = side(&f, "alfa").await;
    let b = side(&f, "beta").await;
    let (provider, secret) = connection(&f, &a, ConnectionKind::SignatureProvider, vec![]).await;
    let public_id = page(&f, &a, None).await.connections[0].public_id.clone();
    let hook = Webhook {
        f: &f,
        public_id: public_id.clone(),
        secret: secret.value.as_bytes().to_vec(),
    };
    let request = signature_request(&f, &a, provider, 1, &a.sha)
        .await
        .unwrap()
        .id;
    // Resumo diferente do mostrado na tela é recusado.
    error(
        signature_request(&f, &a, provider, 1, &"0".repeat(64)).await,
        "invalid_input",
    );

    let receipts = "SELECT count(*) FROM canteiro.webhook_receipts";
    // Assinatura errada, horário vencido e endereço inexistente: 401 igual, nada gravado.
    let body = notice("ev-1", request, 1, "sent", None);
    let forged = Webhook {
        f: &f,
        public_id: public_id.clone(),
        secret: b"segredo-errado".to_vec(),
    };
    error(forged.send("ev-1", &body, 0).await, "webhook_unauthorized");
    error(
        hook.send("ev-1", &body, -(WEBHOOK_WINDOW_SECONDS + 5))
            .await,
        "webhook_unauthorized",
    );
    let unknown = Webhook {
        f: &f,
        public_id: "cx_aaaaaaaaaaaaaaaa".into(),
        secret: hook.secret.clone(),
    };
    error(unknown.send("ev-1", &body, 0).await, "webhook_unauthorized");
    assert_eq!(count(&f, receipts).await, 0);

    assert_eq!(hook.send("ev-1", &body, 0).await.unwrap(), "aplicado");
    assert_eq!(hook.send("ev-1", &body, 0).await.unwrap(), "repetido");
    error(
        hook.send("ev-1", &notice("ev-1", request, 9, "declined", None), 0)
            .await,
        "webhook_conflict",
    );
    // Assinado com resumo de outro arquivo: recusado e sem assinatura.
    let signatures = "SELECT count(*) FROM canteiro.document_signatures";
    assert_eq!(
        hook.send(
            "ev-2",
            &notice("ev-2", request, 3, "signed", Some(&"a".repeat(64))),
            0
        )
        .await
        .unwrap(),
        "recusado"
    );
    assert_eq!(count(&f, signatures).await, 0);
    assert_eq!(
        hook.send(
            "ev-3",
            &notice("ev-3", request, 3, "signed", Some(&a.sha)),
            0
        )
        .await
        .unwrap(),
        "aplicado"
    );
    assert_eq!(count(&f, signatures).await, 1);
    // Aviso anterior que chega depois não muda a situação.
    assert_eq!(
        hook.send("ev-4", &notice("ev-4", request, 2, "declined", None), 0)
            .await
            .unwrap(),
        "anterior"
    );
    let view = page(&f, &a, Some(a.work)).await.signature.unwrap();
    let r = view.requests.iter().find(|r| r.id == request).unwrap();
    assert_eq!(r.state, Some(SignatureState::Signed));
    assert!(r.validity.current());
    // Pedido de outra empresa ou de outra conexão: não encontrado.
    let (provider_b, _) = connection(&f, &b, ConnectionKind::SignatureProvider, vec![]).await;
    let request_b = signature_request(&f, &b, provider_b, 1, &b.sha)
        .await
        .unwrap()
        .id;
    error(
        hook.send(
            "ev-5",
            &notice("ev-5", request_b, 1, "signed", Some(&b.sha)),
            0,
        )
        .await,
        "api_not_found",
    );

    // Dois avisos iguais ao mesmo tempo: um aplica, o outro é repetição.
    let second = {
        let c = run(
            &f,
            &a.admin,
            command(
                &a,
                IntegrationChange::RequestSignature {
                    connection: provider,
                    scope: a.work,
                    document: EvidenceDocument {
                        id: a.document,
                        version: EntityVersion::INITIAL,
                    },
                    sha256: a.sha.clone(),
                    signer_name: "Outra Pessoa".into(),
                    signer_email: "outra@example.test".into(),
                },
            ),
        )
        .await
        .unwrap();
        c.id
    };
    let twin = notice("ev-6", second, 1, "sent", None);
    let (x, y) = tokio::join!(hook.send("ev-6", &twin, 0), hook.send("ev-6", &twin, 0));
    let mut results = [x.unwrap(), y.unwrap()];
    results.sort();
    assert_eq!(results, ["aplicado".to_owned(), "repetido".to_owned()]);

    // Nova revisão: a assinatura fica na revisão assinada e não vale para a nova.
    let sha2 = new_revision(&f, &a).await;
    let view = page(&f, &a, Some(a.work)).await.signature.unwrap();
    let r = view.requests.iter().find(|r| r.id == request).unwrap();
    assert_eq!(
        r.validity,
        Validity::Superseded {
            signed: 1,
            current: 2
        }
    );
    assert!(r.validity.text().contains("revisão atual é a 2"));
    let e = signature_request(&f, &a, provider, 1, &a.sha)
        .await
        .err()
        .unwrap();
    assert!(e.message().contains("substituída"), "{}", e.message());
    let (_, key) = connection(&f, &a, ConnectionKind::ApiClient, vec![a.work]).await;
    let docs = f
        .service
        .api_v1(&bearer(&key), ApiRequest::Documents(a.work))
        .await
        .unwrap();
    let versions = docs["versoes"].as_array().unwrap();
    let v1 = versions.iter().find(|v| v["revisao"] == 1).unwrap();
    let v2 = versions.iter().find(|v| v["revisao"] == 2).unwrap();
    assert_eq!(v1["assinaturas"][0]["vigente"], false);
    assert_eq!(v2["sha256"], sha2.as_str());
    assert!(v2["assinaturas"].as_array().unwrap().is_empty());
    // Assinatura tardia da revisão 1 não é transferida para a 2.
    let late = signature_request(&f, &a, provider, 2, &sha2)
        .await
        .unwrap()
        .id;
    assert_eq!(
        hook.send("ev-7", &notice("ev-7", late, 1, "signed", Some(&a.sha)), 0)
            .await
            .unwrap(),
        "recusado"
    );
    f.close().await;
}

/// Receptor HTTP local. Confere a assinatura de cada aviso com o segredo
/// revelado e responde 204. O transporte ignora o nome do destino e fala
/// só com 127.0.0.1: nenhum serviço real é chamado.
struct LocalTransport {
    port: u16,
    delivered: Arc<Mutex<Vec<(String, String)>>>,
}

async fn local_receiver(secret: Vec<u8>) -> LocalTransport {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let delivered = Arc::new(Mutex::new(vec![]));
    let log = delivered.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut raw = vec![0u8; 16 * 1024];
            let n = socket.read(&mut raw).await.unwrap_or(0);
            let text = String::from_utf8_lossy(&raw[..n]).to_string();
            let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
            let header = |name: &str| {
                head.lines()
                    .find_map(|l| l.strip_prefix(&format!("{name}: ")).map(str::to_owned))
                    .unwrap_or_default()
            };
            let ok = header("X-Canteiro-Assinatura")
                == webhook_signature(&secret, &header("X-Canteiro-Tempo"), body.as_bytes());
            if ok {
                log.lock()
                    .unwrap()
                    .push((header("X-Canteiro-Evento"), body.to_owned()));
            }
            let status = if ok {
                "204 No Content"
            } else {
                "401 Unauthorized"
            };
            let _ = socket
                .write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .await;
        }
    });
    LocalTransport { port, delivered }
}

impl WebhookTransport for LocalTransport {
    fn deliver(
        &self,
        url: &str,
        headers: &[(&'static str, String)],
        body: &str,
    ) -> impl Future<Output = DeliveryReply> + Send {
        assert!(url.starts_with("https://destino.example.com/"));
        let request = format!(
            "POST /avisos HTTP/1.1\r\nHost: destino.example.com\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\n\r\n{body}",
            headers
                .iter()
                .map(|(k, v)| format!("{k}: {v}\r\n"))
                .collect::<String>(),
            body.len()
        );
        let port = self.port;
        async move {
            let Ok(mut socket) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else {
                return DeliveryReply::Unavailable;
            };
            if socket.write_all(request.as_bytes()).await.is_err() {
                return DeliveryReply::Unavailable;
            }
            let mut reply = vec![0u8; 256];
            let n = socket.read(&mut reply).await.unwrap_or(0);
            let status = String::from_utf8_lossy(&reply[..n]);
            if status.starts_with("HTTP/1.1 2") {
                DeliveryReply::Accepted
            } else {
                DeliveryReply::Rejected
            }
        }
    }
}

async fn attempts(f: &Fixture, operation: Uuid) -> Vec<(String, String)> {
    sqlx::query_as("SELECT action,outcome FROM canteiro.external_attempts WHERE operation_id=$1 ORDER BY attempt")
        .bind(operation)
        .fetch_all(&f.admin)
        .await
        .unwrap()
}

async fn operation_of(f: &Fixture, request: EntityId) -> Uuid {
    sqlx::query_scalar("SELECT operation_id FROM canteiro.signature_requests WHERE id=$1")
        .bind(request.as_uuid())
        .fetch_one(&f.admin)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn op22_timeout_looks_up_before_repeat_reconciles_and_blocks_revoked_destination() {
    let f = Fixture::new(6).await;
    let a = side(&f, "alfa").await;
    let (provider, secret) = connection(&f, &a, ConnectionKind::SignatureProvider, vec![]).await;
    let (destination, hook_secret) =
        connection(&f, &a, ConnectionKind::OutboundWebhook, vec![]).await;
    let transport = local_receiver(hook_secret.value.as_bytes().to_vec()).await;
    let sim = SimulatedProvider::new(SimulatedMode::AcceptAndLoseReply);

    // Sem resposta: a próxima ação é consultar, e o efeito não se repete.
    let first = signature_request(&f, &a, provider, 1, &a.sha)
        .await
        .unwrap()
        .id;
    let op1 = operation_of(&f, first).await;
    assert!(f.service.external_run_next(&sim, &transport).await.unwrap());
    assert_eq!(
        attempts(&f, op1).await,
        [("submit".to_owned(), "timeout".to_owned())]
    );
    let (_, key) = connection(&f, &a, ConnectionKind::ApiClient, vec![a.work]).await;
    let status = f
        .service
        .api_v1(
            &bearer(&key),
            ApiRequest::Operation(EntityId::from_uuid(op1).unwrap()),
        )
        .await
        .unwrap();
    assert!(
        status["situacao"]
            .as_str()
            .unwrap()
            .contains("consultar o resultado"),
        "{status}"
    );
    // O banco recusa reenviar sem consultar, mesmo chamado diretamente.
    let lease: (Uuid, Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT * FROM canteiro_meta.claim_external_operation(ARRAY['signature_request'])",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let e = sqlx::query("SELECT canteiro_meta.start_external_attempt($1,$2,$3,'submit')")
        .bind(lease.0)
        .bind(lease.1)
        .bind(lease.3)
        .execute(&f.admin)
        .await
        .unwrap_err();
    assert!(
        e.to_string().contains("Consulte o resultado no provedor"),
        "{e}"
    );
    sqlx::query("UPDATE canteiro_meta.external_queue SET lease=NULL,leased_until=NULL WHERE operation_id=$1")
        .bind(op1).execute(&f.admin).await.unwrap();
    assert!(f.service.external_run_next(&sim, &transport).await.unwrap());
    assert_eq!(
        attempts(&f, op1).await[1],
        ("lookup".to_owned(), "found".to_owned())
    );
    assert_eq!(
        (sim.submits(), sim.lookups(), sim.received().len()),
        (1, 1, 1)
    );
    assert!(!f.service.external_run_next(&sim, &transport).await.unwrap());

    // Indisponível e não recebido: consulta, não encontra, aí reenvia.
    sim.set_mode(SimulatedMode::Unavailable);
    let second = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::RequestSignature {
                connection: provider,
                scope: a.work,
                document: EvidenceDocument {
                    id: a.document,
                    version: EntityVersion::INITIAL,
                },
                sha256: a.sha.clone(),
                signer_name: "Outra Pessoa".into(),
                signer_email: "outra@example.test".into(),
            },
        ),
    )
    .await
    .unwrap()
    .id;
    let op2 = operation_of(&f, second).await;
    f.service.external_run_next(&sim, &transport).await.unwrap();
    sim.set_mode(SimulatedMode::Accept);
    f.service.external_run_next(&sim, &transport).await.unwrap();
    f.service.external_run_next(&sim, &transport).await.unwrap();
    let steps: Vec<String> = attempts(&f, op2)
        .await
        .into_iter()
        .map(|(a, o)| format!("{a}:{o}"))
        .collect();
    assert_eq!(
        steps,
        ["submit:unavailable", "lookup:not_found", "submit:accepted"]
    );
    assert_eq!(sim.received().len(), 2);

    // Processo caído com a chamada em curso vira tentativa sem resposta.
    sim.set_mode(SimulatedMode::AcceptAndLoseReply);
    let third = signature_request(&f, &a, provider, 1, &a.sha)
        .await
        .unwrap()
        .id;
    let op3 = operation_of(&f, third).await;
    let lease: (Uuid, Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT * FROM canteiro_meta.claim_external_operation(ARRAY['signature_request'])",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(lease.1, op3);
    sqlx::query("SELECT canteiro_meta.start_external_attempt($1,$2,$3,'submit')")
        .bind(lease.0)
        .bind(lease.1)
        .bind(lease.3)
        .execute(&f.admin)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro_meta.external_queue SET leased_until=clock_timestamp()-interval '1 second' WHERE operation_id=$1")
        .bind(op3).execute(&f.admin).await.unwrap();
    f.service.external_run_next(&sim, &transport).await.unwrap();
    let steps: Vec<String> = attempts(&f, op3)
        .await
        .into_iter()
        .map(|(a, o)| format!("{a}:{o}"))
        .collect();
    assert_eq!(steps, ["submit:timeout", "lookup:not_found"]);

    // Reconciliação aplica o estado do provedor; aviso mais antigo não volta atrás.
    let key1: Uuid =
        sqlx::query_scalar("SELECT idempotency_key FROM canteiro.external_operations WHERE id=$1")
            .bind(op1)
            .fetch_one(&f.admin)
            .await
            .unwrap();
    sim.set_status(
        key1,
        ProviderStatus {
            sequence: 5,
            state: SignatureState::Signed,
            sha256: Some(a.sha.clone()),
        },
    );
    while f.service.signature_reconcile_next(&sim, 0).await.unwrap() {
        if count(
            &f,
            "SELECT count(*) FROM canteiro.signature_events WHERE origin='reconciliation'",
        )
        .await
            > 0
        {
            break;
        }
    }
    assert_eq!(
        count(&f, "SELECT count(*) FROM canteiro.document_signatures").await,
        1
    );
    let public_id = page(&f, &a, None)
        .await
        .connections
        .iter()
        .find(|c| c.id == provider)
        .unwrap()
        .public_id
        .clone();
    let hook = Webhook {
        f: &f,
        public_id,
        secret: secret.value.as_bytes().to_vec(),
    };
    assert_eq!(
        hook.send("ev-r", &notice("ev-r", first, 4, "declined", None), 0)
            .await
            .unwrap(),
        "anterior"
    );

    // Aviso de exportação ao destino autorizado, com assinatura conferida.
    let export = run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Export {
                purpose: "Cópia fictícia".into(),
                destination: Some(destination),
            },
        ),
    )
    .await
    .unwrap()
    .id;
    while f.service.external_run_next(&sim, &transport).await.unwrap() {}
    let delivered = transport.delivered.lock().unwrap().clone();
    assert_eq!(delivered.len(), 1);
    assert!(
        delivered[0].1.contains(&export.to_string()) && !delivered[0].1.contains("Obra fictícia")
    );
    // Destino revogado antes do envio não recebe nada.
    run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Export {
                purpose: "Cópia fictícia".into(),
                destination: Some(destination),
            },
        ),
    )
    .await
    .unwrap();
    let v = version_of(&f, &a, destination).await;
    run(
        &f,
        &a.admin,
        command(
            &a,
            IntegrationChange::Revoke {
                connection: destination,
                expected_version: v,
            },
        ),
    )
    .await
    .unwrap();
    while f.service.external_run_next(&sim, &transport).await.unwrap() {}
    assert_eq!(transport.delivered.lock().unwrap().len(), 1);
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM canteiro.external_attempts WHERE outcome='blocked'"
        )
        .await,
        1
    );
    // Revogado, o destino também não é aceito em exportação nova.
    error(
        run(
            &f,
            &a.admin,
            command(
                &a,
                IntegrationChange::Export {
                    purpose: "Cópia fictícia".into(),
                    destination: Some(destination),
                },
            ),
        )
        .await,
        "invalid_input",
    );
    let ops = page(&f, &a, None).await.operations;
    assert!(
        ops.iter()
            .any(|o| o.status().contains("Destino sem autorização"))
    );
    f.close().await;
}
