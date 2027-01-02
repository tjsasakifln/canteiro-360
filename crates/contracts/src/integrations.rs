//! Conexões externas, pedidos de assinatura por provedor, operações externas e
//! exportação completa. Nenhum tipo carrega senha; o segredo só aparece uma
//! vez, na resposta de quem criou ou trocou a credencial.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{
    CivilDate, EntityId,
    integrations::*,
    measurement_review::{EvidenceDocument, VerifiedDocument},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum IntegrationChange {
    Create {
        input: ConnectionInput,
    },
    Rotate {
        connection: EntityId,
        expected_version: i64,
    },
    Suspend {
        connection: EntityId,
        expected_version: i64,
    },
    Reactivate {
        connection: EntityId,
        expected_version: i64,
    },
    Revoke {
        connection: EntityId,
        expected_version: i64,
    },
    RequestSignature {
        connection: EntityId,
        scope: EntityId,
        document: EvidenceDocument,
        sha256: String,
        signer_name: String,
        signer_email: String,
    },
    Export {
        purpose: String,
        destination: Option<EntityId>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationCommand {
    pub context: ReliabilityScope,
    pub operation_key: String,
    pub reason: String,
    pub change: IntegrationChange,
}

/// Segredo entregue uma única vez. Sem `Debug` nem `Clone`, para não ir a
/// registro de erro nem ser copiado por engano.
#[derive(Serialize, Deserialize)]
pub struct RevealedSecret {
    /// Texto completo a entregar ao sistema externo.
    pub value: String,
    /// Parte visível depois, para identificar a credencial.
    pub prefix: String,
    /// Como o sistema externo usa o segredo.
    pub usage: String,
}

#[derive(Serialize, Deserialize)]
pub struct IntegrationReceipt {
    pub id: EntityId,
    pub repeated: bool,
    pub secret: Option<RevealedSecret>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionEventView {
    pub label: String,
    pub author: String,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionView {
    pub id: EntityId,
    pub version: i64,
    pub kind: ConnectionKind,
    pub label: String,
    pub account_ref: String,
    pub scopes: Vec<ApiScope>,
    /// Obras e contratos liberados, pelo nome.
    pub scope_names: Vec<String>,
    pub situation: Situation,
    pub prefix: String,
    pub public_id: String,
    pub destination_host: Option<String>,
    pub expires_on: CivilDate,
    pub responsible: String,
    pub last_use: Option<String>,
    pub calls_today: i64,
    pub events: Vec<ConnectionEventView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AttemptView {
    pub attempt: i32,
    pub action: AttemptAction,
    pub outcome: AttemptOutcome,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OperationView {
    pub id: EntityId,
    pub kind: OperationKind,
    pub connection: String,
    pub idempotency_key: String,
    pub recorded_at: String,
    pub finished: bool,
    pub attempts: Vec<AttemptView>,
    /// O servidor tem envio automático para este tipo de operação. O pedido
    /// de assinatura depende do provedor configurado no servidor; o aviso
    /// para sistema externo usa o endereço da própria conexão.
    pub automatic: bool,
    /// Próxima tentativa planejada pelo banco, em RFC 3339 (UTC).
    pub next_attempt_at: Option<String>,
    /// Situação do aviso por e-mail ao responsável, quando houve.
    pub mail: Option<String>,
}

const NOT_CONFIGURED: &str = "Envio automático não configurado neste servidor. O pedido está registrado e não sai do sistema até que a administração do servidor configure o provedor de assinatura.";

impl OperationView {
    /// Situação em texto para quem consulta. `when` formata o horário da
    /// próxima tentativa para quem lê.
    pub fn status(&self, when: &dyn Fn(&str) -> String) -> String {
        let next = || {
            self.next_attempt_at
                .as_deref()
                .map_or_else(String::new, |at| format!(" a partir de {}", when(at)))
        };
        match self.attempts.last() {
            None if self.automatic => {
                "Na fila do processamento em segundo plano. Ainda não houve tentativa de envio."
                    .into()
            }
            None => NOT_CONFIGURED.into(),
            Some(a) if a.outcome.terminal() => a.outcome.label().to_owned(),
            Some(a) if self.finished => format!(
                "{}. Limite de tentativas atingido; nada mais será enviado. Confira com o destino antes de pedir de novo.",
                a.outcome.label()
            ),
            Some(a) => match next_step(
                self.kind,
                &self
                    .attempts
                    .iter()
                    .map(|a| (a.action, a.outcome))
                    .collect::<Vec<_>>(),
            ) {
                _ if !self.automatic => format!("{}. {NOT_CONFIGURED}", a.outcome.label()),
                Step::Lookup => format!(
                    "{}. O próximo passo é consultar o resultado no destino{}, antes de qualquer reenvio.",
                    a.outcome.label(),
                    next()
                ),
                _ => format!("{}. Nova tentativa{}.", a.outcome.label(), next()),
            },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignatureEventView {
    pub sequence: i64,
    pub state: SignatureState,
    pub origin: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignatureRequestView {
    pub id: EntityId,
    pub document_name: String,
    pub document_version: i64,
    pub document_sha256: String,
    pub active_version: i64,
    pub signer_name: String,
    pub state: Option<SignatureState>,
    pub validity: Validity,
    pub operation: EntityId,
    pub events: Vec<SignatureEventView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignatureScope {
    pub scope: EntityId,
    pub label: String,
    pub files: Vec<VerifiedDocument>,
    pub requests: Vec<SignatureRequestView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportDownloadView {
    pub author: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportView {
    pub id: EntityId,
    pub purpose: String,
    pub author: String,
    pub recorded_at: String,
    pub archive_sha256: String,
    pub size: i64,
    pub table_count: i32,
    pub row_count: i64,
    pub destination: Option<String>,
    pub downloads: Vec<ExportDownloadView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntegrationsPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    /// Só quem administra a empresa, com verificação em duas etapas, gere
    /// conexões e pede exportação.
    pub manager: bool,
    pub connections: Vec<ConnectionView>,
    /// Obras e contratos que quem administra pode liberar.
    pub scopes: Vec<(EntityId, String)>,
    pub operations: Vec<OperationView>,
    pub exports: Vec<ExportView>,
    pub signature: Option<SignatureScope>,
    /// O servidor tem provedor de assinatura configurado para envio automático.
    pub signature_delivery: bool,
}

/// Arquivo de exportação entregue a quem pode baixar.
pub struct ExportArchive {
    pub id: EntityId,
    pub content: Vec<u8>,
    pub sha256: String,
}

/// Respostas da API versionada `/api/v1`. Os nomes dos campos são públicos e
/// documentados em `docs/integracoes.md`; mudar um nome exige nova versão.
pub mod v1 {
    use canteiro_domain::{CivilDate, EntityId};
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct Context {
        pub organizacao: String,
        pub conexao: String,
        pub permissoes: Vec<String>,
        pub validade: CivilDate,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct ScopeItem {
        pub id: EntityId,
        pub tipo: String,
        pub nome: String,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct Scopes {
        pub itens: Vec<ScopeItem>,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct Signature {
        pub quem_assinou: String,
        pub assinada_em: String,
        pub revisao: i64,
        pub vigente: bool,
        pub situacao: String,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct DocumentVersion {
        pub documento: EntityId,
        pub revisao: i64,
        pub atual: bool,
        pub arquivo: String,
        pub sha256: String,
        pub assinaturas: Vec<Signature>,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct Documents {
        pub escopo: EntityId,
        pub versoes: Vec<DocumentVersion>,
        pub truncado: bool,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct Attempt {
        pub numero: i32,
        pub acao: String,
        pub desfecho: String,
        pub registrada_em: String,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct Operation {
        pub id: EntityId,
        pub tipo: String,
        pub chave_idempotencia: String,
        pub concluida: bool,
        pub situacao: String,
        pub tentativas: Vec<Attempt>,
    }

    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct WebhookResult {
        /// `aplicado`, `repetido` ou `anterior`.
        pub resultado: String,
    }
}
