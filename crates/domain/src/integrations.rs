//! OP22. Integrações privadas: credencial por escopo, avisos assinados com
//! ordem e repetição controladas, operações externas que consultam antes de
//! repetir e assinatura presa à revisão. Nenhuma conta de sistema público.
use crate::{CivilDate, maintenance::keyed, measurement_review::valid_text};
use serde::{Deserialize, Serialize};

keyed!(ConnectionKind {
    ApiClient => "api_client", "Acesso de sistema à API";
    SignatureProvider => "signature_provider", "Provedor de assinatura";
    OutboundWebhook => "outbound_webhook", "Aviso para sistema externo";
});
keyed!(ApiScope {
    Context => "contexto:ler", "Consultar a empresa e a própria conexão";
    Scopes => "escopos:ler", "Consultar as obras e contratos liberados";
    Documents => "documentos:ler", "Consultar revisões, resumos e assinaturas de documentos";
    Operations => "operacoes:ler", "Consultar o resultado de operações externas";
});
keyed!(Situation {
    Active => "active", "Ativa";
    Suspended => "suspended", "Suspensa";
    Revoked => "revoked", "Revogada";
    Expired => "expired", "Vencida";
});
keyed!(ConnectionEventKind {
    SecretRotated => "secret_rotated", "Segredo trocado";
    Suspended => "suspended", "Conexão suspensa";
    Reactivated => "reactivated", "Conexão reativada";
    Revoked => "revoked", "Conexão revogada";
});
keyed!(SignatureState {
    Sent => "sent", "Enviado para assinatura";
    Signed => "signed", "Assinado";
    Declined => "declined", "Recusado por quem assina";
    Expired => "expired", "Prazo de assinatura vencido";
});
keyed!(OperationKind {
    SignatureRequest => "signature_request", "Pedido de assinatura";
    WebhookDelivery => "webhook_delivery", "Aviso para sistema externo";
});
keyed!(AttemptAction {
    Submit => "submit", "Envio";
    Lookup => "lookup", "Consulta do resultado";
});
keyed!(AttemptOutcome {
    Accepted => "accepted", "Recebido pelo destino";
    Rejected => "rejected", "Recusado pelo destino";
    Timeout => "timeout", "Sem resposta no prazo";
    Unavailable => "unavailable", "Destino indisponível";
    Found => "found", "Resultado encontrado na consulta";
    NotFound => "not_found", "Consulta sem registro do envio";
    Blocked => "blocked", "Destino sem autorização no momento do envio";
});

impl SignatureState {
    pub const fn terminal(self) -> bool {
        !matches!(self, Self::Sent)
    }
}

impl AttemptOutcome {
    /// Desfecho que encerra a operação: nada mais é enviado.
    pub const fn terminal(self) -> bool {
        matches!(
            self,
            Self::Accepted | Self::Found | Self::Rejected | Self::Blocked
        )
    }
}

/// Limite de tentativas por operação, igual ao do banco.
pub const MAX_ATTEMPTS: usize = 6;
/// Janela aceita entre o horário do aviso e o do servidor, em segundos.
pub const WEBHOOK_WINDOW_SECONDS: i64 = 300;
/// Corpo máximo de um aviso recebido.
pub const WEBHOOK_MAX_BYTES: usize = 65_536;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Submit,
    Lookup,
    Done,
}

/// Próximo passo de uma operação externa a partir das tentativas anteriores.
/// Depois de envio sem resposta, o pedido de assinatura só volta a ser
/// enviado se a consulta ao provedor disser que ele não recebeu o primeiro.
/// O aviso para sistema externo leva a mesma chave em todo reenvio, e o
/// destino descarta a repetição.
pub fn next_step(kind: OperationKind, history: &[(AttemptAction, AttemptOutcome)]) -> Step {
    let Some(&(action, outcome)) = history.last() else {
        return Step::Submit;
    };
    if outcome.terminal() || history.len() >= MAX_ATTEMPTS {
        return Step::Done;
    }
    match (kind, action, outcome) {
        (OperationKind::WebhookDelivery, _, _) => Step::Submit,
        (_, AttemptAction::Lookup, AttemptOutcome::NotFound) => Step::Submit,
        _ => Step::Lookup,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sequence {
    Apply,
    Stale,
}

/// Aviso com sequência igual ou anterior à última registrada não muda nada.
pub fn apply_sequence(last: Option<i64>, incoming: i64) -> Sequence {
    match last {
        Some(last) if incoming <= last => Sequence::Stale,
        _ => Sequence::Apply,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "situacao")]
pub enum Validity {
    Current,
    Superseded { signed: i64, current: i64 },
}

/// A assinatura vale para a revisão e o resumo que foram assinados. Nova
/// revisão não herda assinatura.
pub fn signature_validity(signed_version: i64, active_version: i64) -> Validity {
    if signed_version == active_version {
        Validity::Current
    } else {
        Validity::Superseded {
            signed: signed_version,
            current: active_version,
        }
    }
}

impl Validity {
    pub fn text(self) -> String {
        match self {
            Self::Current => "Vigente na revisão atual.".into(),
            Self::Superseded { signed, current } => format!(
                "Assinada na revisão {signed}. A revisão atual é a {current} e não tem esta assinatura."
            ),
        }
    }
    pub const fn current(self) -> bool {
        matches!(self, Self::Current)
    }
}

/// Situação da conexão a partir do último evento de suspensão, reativação ou
/// revogação e da validade.
pub fn situation(
    revoked: bool,
    suspended: bool,
    expires_on: CivilDate,
    today: CivilDate,
) -> Situation {
    if revoked {
        Situation::Revoked
    } else if expires_on < today {
        Situation::Expired
    } else if suspended {
        Situation::Suspended
    } else {
        Situation::Active
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ConnectionError {
    #[error("Informe um nome entre 2 e 80 caracteres.")]
    Label,
    #[error(
        "Informe o identificador da conta no serviço com letras, números, ponto, hífen ou sublinhado, até 120 caracteres. Não informe usuário e senha."
    )]
    Account,
    #[error(
        "Contas de sistemas públicos de contratação, como SICOP e SGPe, não são conectadas aqui. Registre apenas a referência do processo no contrato."
    )]
    PublicSystem,
    #[error("Escolha ao menos uma permissão de consulta para o acesso de sistema.")]
    Scopes,
    #[error("Escolha de 1 a 50 obras ou contratos que o acesso de sistema pode consultar.")]
    ScopeIds,
    #[error("Só o acesso de sistema à API recebe permissões e obras.")]
    ScopesNotAllowed,
    #[error(
        "Informe o endereço do destino com https, nome de domínio público, sem usuário, senha, parâmetros ou fragmento."
    )]
    Destination,
    #[error("Só o aviso para sistema externo tem endereço de destino.")]
    DestinationNotAllowed,
    #[error("Escolha uma validade entre amanhã e um ano.")]
    Expiry,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionInput {
    pub kind: ConnectionKind,
    pub label: String,
    pub account_ref: String,
    pub scopes: Vec<ApiScope>,
    pub scope_ids: Vec<crate::EntityId>,
    pub destination_url: Option<String>,
    pub expires_on: CivilDate,
}

/// Recusa referências a sistemas públicos em qualquer texto de conexão.
pub fn mentions_public_system(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ["sicop", "sgpe"].iter().any(|name| lower.contains(name))
}

fn valid_account(value: &str) -> bool {
    (1..=120).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
}

/// Endereço https com nome de domínio público. Recusa endereço numérico,
/// nome local, credencial embutida, parâmetros e domínios de governo.
pub fn valid_destination(url: &str) -> Result<(), ConnectionError> {
    let rest = url
        .strip_prefix("https://")
        .ok_or(ConnectionError::Destination)?;
    if url.len() > 300 || mentions_public_system(url) {
        return Err(if mentions_public_system(url) {
            ConnectionError::PublicSystem
        } else {
            ConnectionError::Destination
        });
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let host_ok = host.contains('.')
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        // Endereço numérico e nomes reservados não são destino de aviso.
        && !host.split('.').all(|label| label.bytes().all(|b| b.is_ascii_digit()))
        && !host.ends_with(".local")
        && !host.ends_with(".internal")
        && !host.ends_with(".localhost");
    let port_ok =
        port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
    let path_ok = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._~/-".contains(&b));
    if host.ends_with(".gov.br") || host == "gov.br" {
        return Err(ConnectionError::PublicSystem);
    }
    if host_ok && port_ok && path_ok {
        Ok(())
    } else {
        Err(ConnectionError::Destination)
    }
}

impl ConnectionInput {
    pub fn validate(&self, today: CivilDate) -> Result<(), ConnectionError> {
        if !valid_text(&self.label, 2, 80) || self.label.contains('\n') {
            return Err(ConnectionError::Label);
        }
        if mentions_public_system(&self.label) || mentions_public_system(&self.account_ref) {
            return Err(ConnectionError::PublicSystem);
        }
        if !valid_account(&self.account_ref) {
            return Err(ConnectionError::Account);
        }
        let api = self.kind == ConnectionKind::ApiClient;
        if api {
            let mut scopes = self.scopes.clone();
            scopes.sort();
            scopes.dedup();
            if scopes.is_empty() || scopes.len() != self.scopes.len() {
                return Err(ConnectionError::Scopes);
            }
            let mut ids = self.scope_ids.clone();
            ids.sort();
            ids.dedup();
            if ids.is_empty() || ids.len() > 50 || ids.len() != self.scope_ids.len() {
                return Err(ConnectionError::ScopeIds);
            }
        } else if !self.scopes.is_empty() || !self.scope_ids.is_empty() {
            return Err(ConnectionError::ScopesNotAllowed);
        }
        match (&self.destination_url, self.kind) {
            (Some(url), ConnectionKind::OutboundWebhook) => valid_destination(url)?,
            (None, ConnectionKind::OutboundWebhook) => return Err(ConnectionError::Destination),
            (Some(_), _) => return Err(ConnectionError::DestinationNotAllowed),
            (None, _) => {}
        }
        let left = (self.expires_on.as_naive_date() - today.as_naive_date()).whole_days();
        if !(1..=366).contains(&left) {
            return Err(ConnectionError::Expiry);
        }
        Ok(())
    }
}

/// Aviso do provedor de assinatura. O identificador do aviso é a chave de
/// repetição; a sequência ordena os avisos de um mesmo pedido.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureNotice {
    pub evento: String,
    pub pedido: crate::EntityId,
    pub sequencia: i64,
    pub situacao: SignatureState,
    pub sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum NoticeError {
    #[error("Aviso sem identificador válido, sequência positiva ou resumo do arquivo.")]
    Format,
}

pub fn valid_event_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

pub fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl SignatureNotice {
    pub fn validate(&self) -> Result<(), NoticeError> {
        let sha_ok = match (self.situacao, &self.sha256) {
            (SignatureState::Signed, Some(sha)) => valid_sha256(sha),
            (SignatureState::Signed, None) => false,
            (_, sha) => sha.as_deref().is_none_or(valid_sha256),
        };
        if valid_event_id(&self.evento)
            && (1..=9_007_199_254_740_991).contains(&self.sequencia)
            && sha_ok
        {
            Ok(())
        } else {
            Err(NoticeError::Format)
        }
    }
}

/// Tabelas da empresa que ficam fora da exportação, com o motivo publicado no
/// manifesto. Todas as outras tabelas com empresa entram.
pub const EXPORT_EXCLUDED: &[(&str, &str)] = &[
    (
        "integration_secrets",
        "Segredos de integração, guardados só como resumo ou cifrados.",
    ),
    (
        "document_download_tickets",
        "Autorizações temporárias de download, sem valor depois de usadas.",
    ),
    (
        "contract_edit_leases",
        "Reservas temporárias de edição, sem valor histórico.",
    ),
    (
        "saved_items",
        "Favoritos pessoais de cada pessoa, visíveis só a quem os criou.",
    ),
    (
        "saved_item_removals",
        "Remoções de favoritos pessoais, visíveis só a quem os criou.",
    ),
    (
        "report_requests",
        "Pedidos de relatório pessoais, visíveis só a quem os pediu.",
    ),
    (
        "report_results",
        "Relatórios prontos pessoais, visíveis só a quem os pediu.",
    ),
    (
        "organization_exports",
        "Exportações anteriores; o arquivo não contém a si mesmo nem cópias antigas.",
    ),
];

pub fn export_excluded(table: &str) -> Option<&'static str> {
    EXPORT_EXCLUDED
        .iter()
        .find(|(name, _)| *name == table)
        .map(|(_, why)| *why)
}

#[cfg(test)]
mod tests;
