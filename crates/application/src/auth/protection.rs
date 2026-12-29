//! Proteção transversal dos comandos (issue 9): auditoria encadeada, chaves de operação
//! com hash canônico, comunicações pela saída transacional e alocação de edição.
//!
//! Uso esperado por um módulo consumidor, dentro da mesma transação do fato:
//! 1. autenticar a sessão, conferir empresa, vínculo, papel e escopo;
//! 2. `begin_operation` com a chave recebida; em `Replay` devolver o resultado guardado;
//! 3. conferir versão esperada (`stale`/`check_version`) e estado do objeto bloqueado;
//! 4. gravar o fato, `record` a auditoria e `notify` as comunicações;
//! 5. `finish_operation` com o resultado e confirmar a transação.
use super::{AuthError, AuthErrorKind};
use canteiro_domain::concurrency::{
    AllocationDecision, OPERATION_RESULT_DAYS, Repetition, allocation_decision, classify_repetition,
};
use canteiro_persistence::{
    auth::AuthTransaction,
    history::{AuditOrigin, AuditRecord, OperationReservation},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// JSON com chaves ordenadas e sem espaços, independente da ordem de serialização.
pub(crate) fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let body = keys
                .into_iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        Value::String(key.clone()),
                        canonical_json(&map[key])
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{body}}}")
        }
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(canonical_json)
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => other.to_string(),
    }
}

/// Hash da entrada vinculado ao ato, à empresa e ao autor. Outra pessoa com a mesma
/// chave e o mesmo conteúdo recebe conflito: a chave pertence à operação de quem a criou.
pub(crate) fn request_hash(
    act: &str,
    tenant: Uuid,
    actor: Uuid,
    input: &impl Serialize,
) -> Result<[u8; 32], AuthError> {
    let value = serde_json::to_value(input).map_err(|_| AuthError::unavailable())?;
    let mut digest = Sha256::new();
    digest.update(b"canteiro-operation-v1\n");
    digest.update(act.as_bytes());
    digest.update(b"\n");
    digest.update(tenant.as_bytes());
    digest.update(actor.as_bytes());
    digest.update(canonical_json(&value).as_bytes());
    Ok(digest.finalize().into())
}

pub(crate) fn key_reused() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "operation_key_reused",
        "Esta operação já foi registrada com outros dados. Nada foi gravado agora. Confira o formulário, que foi preservado, e envie novamente como uma nova operação.",
    )
}

pub(crate) fn stale() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "Este registro mudou desde sua consulta. Atualize os dados e confira a alteração antes de tentar novamente.",
    )
}

/// Resultado guardado para repetição. Nunca contém códigos secretos ou dados de outra empresa.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct OperationResult {
    pub message: String,
    #[serde(default)]
    pub subject: Option<String>,
    /// Texto exibido na repetição quando o resultado original tinha conteúdo de uso único.
    #[serde(default)]
    pub replay_message: Option<String>,
    /// Obra, contrato ou orçamento afetado, lido da chave guardada para revalidar o acesso.
    #[serde(skip)]
    pub scope_id: Option<Uuid>,
}
impl OperationResult {
    pub(crate) fn replay_text(&self) -> String {
        self.replay_message
            .clone()
            .unwrap_or_else(|| self.message.clone())
    }
}

pub(crate) enum Operation {
    /// Sem chave informada: comportamento anterior, sem proteção de repetição.
    Untracked,
    Fresh {
        act: &'static str,
        key: Uuid,
    },
    Replay(OperationResult),
}

pub(crate) async fn begin_operation(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    act: &'static str,
    key: Option<Uuid>,
    actor: Uuid,
    hash: &[u8; 32],
) -> Result<Operation, AuthError> {
    let Some(key) = key else {
        return Ok(Operation::Untracked);
    };
    if key.is_nil() || key == Uuid::max() {
        return Err(AuthError::new(
            AuthErrorKind::InvalidInput,
            "invalid_input",
            "Atualize a página para gerar uma nova identificação da operação.",
        ));
    }
    match tx
        .operation_reserve(tenant, act, key, actor, hash, OPERATION_RESULT_DAYS)
        .await?
    {
        OperationReservation::Reserved => Ok(Operation::Fresh { act, key }),
        OperationReservation::Existing(stored) => {
            if classify_repetition(&stored.request_hash, hash) == Repetition::DifferentInput
                || stored.actor_id != actor
                || stored.completed_at.is_none()
            {
                return Err(key_reused());
            }
            let mut result: OperationResult = match stored.result {
                Some(text) => serde_json::from_str(&text).map_err(|_| AuthError::unavailable())?,
                None => OperationResult {
                    message: String::new(),
                    subject: stored.entity_id.map(|id| id.to_string()),
                    replay_message: Some(format!(
                        "Esta operação já foi concluída em {}. O resumo da resposta não está mais disponível; confira o histórico da empresa. Nada foi repetido.",
                        stored
                            .completed_at
                            .map(|v| v.format("%d/%m/%Y").to_string())
                            .unwrap_or_default()
                    )),
                    scope_id: None,
                },
            };
            result.scope_id = stored.scope_id;
            Ok(Operation::Replay(result))
        }
    }
}

pub(crate) async fn finish_operation(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    operation: &Operation,
    result: &OperationResult,
    scope_id: Option<Uuid>,
    entity_type: Option<&str>,
    entity_id: Option<Uuid>,
) -> Result<(), AuthError> {
    let Operation::Fresh { act, key } = operation else {
        return Ok(());
    };
    let text = serde_json::to_string(result).map_err(|_| AuthError::unavailable())?;
    if !tx
        .operation_complete(tenant, act, *key, &text, scope_id, entity_type, entity_id)
        .await?
    {
        return Err(AuthError::unavailable());
    }
    Ok(())
}

/// Evento de auditoria em construção. Chaves de `before`/`after` são técnicas e
/// traduzidas no relatório; nunca incluir segredos, códigos ou credenciais.
#[derive(Clone, Debug)]
pub(crate) struct AuditDraft {
    pub action: &'static str,
    pub entity_type: &'static str,
    pub entity_id: Option<Uuid>,
    pub entity_version: Option<i64>,
    pub previous_version: Option<i64>,
    pub scope_id: Option<Uuid>,
    pub reason: String,
    pub before: Option<Map<String, Value>>,
    pub after: Map<String, Value>,
}
impl AuditDraft {
    pub(crate) fn new(
        action: &'static str,
        entity_type: &'static str,
        entity_id: Option<Uuid>,
    ) -> Self {
        Self {
            action,
            entity_type,
            entity_id,
            entity_version: None,
            previous_version: None,
            scope_id: None,
            reason: String::new(),
            before: None,
            after: Map::new(),
        }
    }
    pub(crate) fn versions(mut self, previous: Option<i64>, current: i64) -> Self {
        self.previous_version = previous;
        self.entity_version = Some(current);
        self
    }
    pub(crate) fn scope(mut self, scope: Option<Uuid>) -> Self {
        self.scope_id = scope;
        self
    }
    pub(crate) fn reason(mut self, reason: &str) -> Self {
        self.reason = reason.chars().take(500).collect();
        self
    }
    pub(crate) fn before(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.before
            .get_or_insert_with(Map::new)
            .insert(key.into(), value.into());
        self
    }
    pub(crate) fn after(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.after.insert(key.into(), value.into());
        self
    }
    /// Campo gravado só quando a condição vale.
    pub(crate) fn after_if(self, condition: bool, key: &str, value: impl Into<Value>) -> Self {
        if condition {
            self.after(key, value)
        } else {
            self
        }
    }
    /// Converte o detalhe legado `chave:valor;chave:valor` em campos estruturados.
    pub(crate) fn detail(mut self, detail: &str) -> Self {
        for part in detail.split(';').filter(|p| !p.is_empty()) {
            match part.split_once(':') {
                Some((key, value)) if !key.is_empty() => {
                    self.after.insert(key.into(), Value::String(value.into()));
                }
                _ => {
                    self.after
                        .insert("detalhe".into(), Value::String(part.into()));
                }
            }
        }
        self
    }
}

/// Grava a auditoria na transação corrente. Devolve a sequência do encadeamento.
pub(crate) async fn record(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    draft: AuditDraft,
) -> Result<i64, AuthError> {
    append(tx, tenant, Some(actor), AuditOrigin::Web, draft).await
}

/// Auditoria de processo automático (sem pessoa autora), na transação corrente.
pub(crate) async fn record_job(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    draft: AuditDraft,
) -> Result<i64, AuthError> {
    append(tx, tenant, None, AuditOrigin::Job, draft).await
}

async fn append(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Option<Uuid>,
    origin: AuditOrigin,
    draft: AuditDraft,
) -> Result<i64, AuthError> {
    // Ação nova precisa de rótulo e de regra de autoria no histórico antes de ser gravada
    // (revisões 021-fix I-A e 022 I6): o erro aparece no primeiro teste que a grava.
    debug_assert!(
        super::organizations::history::classified(draft.action)
            || (cfg!(test) && draft.action == "x_y"),
        "ação auditada sem classificação no histórico: {}",
        draft.action
    );
    let before = draft
        .before
        .map(|v| serde_json::to_string(&Value::Object(v)))
        .transpose()
        .map_err(|_| AuthError::unavailable())?;
    let after = if draft.after.is_empty() {
        None
    } else {
        Some(
            serde_json::to_string(&Value::Object(draft.after))
                .map_err(|_| AuthError::unavailable())?,
        )
    };
    Ok(tx
        .audit_append(&AuditRecord {
            tenant,
            actor,
            origin,
            operation_id: None,
            occurred_at: None,
            scope_id: draft.scope_id,
            entity_type: draft.entity_type,
            entity_id: draft.entity_id,
            entity_version: draft.entity_version,
            previous_version: draft.previous_version,
            action: draft.action,
            reason: &draft.reason,
            before,
            after,
        })
        .await?)
}

/// Assuntos de aviso aceitos pelo consumidor. O texto é composto na entrega.
pub(crate) const NOTICE_TOPICS: [&str; 13] = [
    "member_changed",
    "access_approved",
    "access_granted",
    "access_delegated",
    "access_revoked",
    "document_accepted",
    "document_pdf_accepted",
    "document_rejected",
    "document_inspection_expired",
    "document_inspection_resumed",
    "bank_account_changed",
    "technical_exception_decided",
    "budget_review_decided",
];

/// Registra um aviso na saída transacional, deduplicado pelo evento de auditoria.
pub(crate) async fn notify(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    recipient: Uuid,
    topic: &'static str,
    audit_sequence: i64,
) -> Result<(), AuthError> {
    debug_assert!(NOTICE_TOPICS.contains(&topic));
    let payload = serde_json::json!({"recipient_id": recipient, "topic": topic}).to_string();
    tx.outbox_enqueue(
        tenant,
        "member_notice",
        &format!("audit:{audit_sequence}:{recipient}"),
        &payload,
        None,
    )
    .await?;
    Ok(())
}

pub(crate) fn edit_allocated() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "edit_allocated",
        "Outra pessoa está editando este cadastro. Confira abaixo quem detém a edição e até quando; você pode consultar os dados e tentar depois.",
    )
}

pub(crate) fn edit_lost() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "edit_lost",
        "Sua reserva de edição venceu ou foi retomada em outra sessão. Seu rascunho continua nesta aba. Reabra a edição para conferir a versão atual antes de salvar.",
    )
}

/// Decide e grava a alocação de edição. Devolve a alocação vigente de quem pediu.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn allocate(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    entity_type: &'static str,
    entity_id: Uuid,
    actor: Uuid,
    session: Uuid,
    base_version: i64,
    seconds: i32,
) -> Result<Uuid, AuthError> {
    let lease = Uuid::new_v4();
    if tx
        .allocation_insert(
            tenant,
            entity_type,
            entity_id,
            actor,
            session,
            lease,
            base_version,
            seconds,
        )
        .await?
    {
        return Ok(lease);
    }
    let current = tx
        .allocation_lock(tenant, entity_type, entity_id)
        .await?
        .ok_or_else(AuthError::unavailable)?;
    match allocation_decision(Some(current.holder_id), current.live, actor) {
        AllocationDecision::Busy => Err(edit_allocated()),
        AllocationDecision::Resume | AllocationDecision::TakeOver | AllocationDecision::Create => {
            // Retomar após queda preserva a versão-base que o rascunho conhece.
            let base = if current.holder_id == actor {
                current.base_version
            } else {
                base_version
            };
            if !tx
                .allocation_replace(
                    tenant,
                    entity_type,
                    entity_id,
                    actor,
                    session,
                    lease,
                    base,
                    seconds,
                )
                .await?
            {
                return Err(AuthError::unavailable());
            }
            Ok(lease)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_ignores_key_order_and_whitespace() {
        let a: Value =
            serde_json::from_str(r#"{"b":1,"a":{"y":[1,{"d":2,"c":3}],"x":"t"}}"#).unwrap();
        let b: Value =
            serde_json::from_str(r#"{ "a": { "x": "t", "y": [1, {"c": 3, "d": 2}] }, "b": 1 }"#)
                .unwrap();
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(
            canonical_json(&a),
            r#"{"a":{"x":"t","y":[1,{"c":3,"d":2}]},"b":1}"#
        );
    }

    #[test]
    fn hash_binds_act_company_author_and_every_value() {
        let tenant = Uuid::new_v4();
        let actor = Uuid::new_v4();
        let input = serde_json::json!({"name":"Aurora","version":1});
        let base = request_hash("organization.rename", tenant, actor, &input).unwrap();
        assert_eq!(
            base,
            request_hash("organization.rename", tenant, actor, &input).unwrap()
        );
        for (act, company, person, value) in [
            ("organization.other", tenant, actor, input.clone()),
            ("organization.rename", Uuid::new_v4(), actor, input.clone()),
            ("organization.rename", tenant, Uuid::new_v4(), input.clone()),
            (
                "organization.rename",
                tenant,
                actor,
                serde_json::json!({"name":"Aurora","version":2}),
            ),
            (
                "organization.rename",
                tenant,
                actor,
                serde_json::json!({"name":"Aurora ","version":1}),
            ),
        ] {
            assert_ne!(base, request_hash(act, company, person, &value).unwrap());
        }
    }

    #[test]
    fn legacy_detail_becomes_structured_fields() {
        let draft = AuditDraft::new("x_y", "organization", None)
            .detail("role:member>administrator;valid_until:>2026-01-01T00:00:00+00:00;loose");
        assert_eq!(draft.after["role"], "member>administrator");
        assert_eq!(draft.after["valid_until"], ">2026-01-01T00:00:00+00:00");
        assert_eq!(draft.after["detalhe"], "loose");
    }
}
