//! Regras puras de concorrência compartilhadas pelo servidor e pelo navegador.
//! A decisão final é sempre do servidor; estas funções explicam e comparam versões.
use serde::{Deserialize, Serialize};

/// Prazo da alocação de edição e intervalo de renovação automática.
pub const EDIT_LEASE_SECONDS: i32 = 300;
pub const EDIT_RENEW_SECONDS: i32 = 120;
/// Tempo em que a resposta de uma operação fica disponível para repetição.
/// A chave e o hash continuam guardados depois disso, impedindo novo efeito.
pub const OPERATION_RESULT_DAYS: i32 = 30;

/// Campo comparável de um registro, já formatado para leitura.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldValue {
    pub key: String,
    pub label: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparisonState {
    /// Ninguém alterou.
    Unchanged,
    /// Outra pessoa alterou e o rascunho manteve o valor que você abriu.
    SavedOnly,
    /// Somente o rascunho alterou.
    DraftOnly,
    /// As duas versões chegaram ao mesmo valor.
    Converged,
    /// Valores diferentes nas duas versões: exige decisão explícita.
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldComparison {
    pub key: String,
    pub label: String,
    pub base: String,
    pub saved: String,
    pub draft: String,
    pub state: ComparisonState,
}

fn value<'a>(fields: &'a [FieldValue], key: &str) -> Option<&'a FieldValue> {
    fields.iter().find(|field| field.key == key)
}

/// Compara a versão aberta, a versão salva agora e o rascunho, campo a campo.
/// A ordem segue a versão salva; campos novos do rascunho aparecem ao final.
pub fn compare(
    base: &[FieldValue],
    saved: &[FieldValue],
    draft: &[FieldValue],
) -> Vec<FieldComparison> {
    let mut keys: Vec<&FieldValue> = saved.iter().collect();
    for field in draft.iter().chain(base) {
        if !keys.iter().any(|known| known.key == field.key) {
            keys.push(field);
        }
    }
    keys.into_iter()
        .map(|field| {
            let base = value(base, &field.key)
                .map(|v| v.value.clone())
                .unwrap_or_default();
            let saved = value(saved, &field.key)
                .map(|v| v.value.clone())
                .unwrap_or_default();
            let draft = value(draft, &field.key)
                .map(|v| v.value.clone())
                .unwrap_or_default();
            let state = match (saved != base, draft != base) {
                (false, false) => ComparisonState::Unchanged,
                (true, false) => ComparisonState::SavedOnly,
                (false, true) => ComparisonState::DraftOnly,
                (true, true) if saved == draft => ComparisonState::Converged,
                (true, true) => ComparisonState::Conflict,
            };
            FieldComparison {
                key: field.key.clone(),
                label: field.label.clone(),
                base,
                saved,
                draft,
                state,
            }
        })
        .collect()
}

/// Proposta para reaplicar o rascunho sobre a versão salva: mantém as alterações
/// alheias que você não tocou. Conflitos ficam com o rascunho e exigem confirmação.
pub fn rebase(comparison: &[FieldComparison]) -> Vec<FieldValue> {
    comparison
        .iter()
        .map(|field| FieldValue {
            key: field.key.clone(),
            label: field.label.clone(),
            value: match field.state {
                ComparisonState::SavedOnly | ComparisonState::Unchanged => field.saved.clone(),
                _ => field.draft.clone(),
            },
        })
        .collect()
}

pub fn has_conflict(comparison: &[FieldComparison]) -> bool {
    comparison
        .iter()
        .any(|field| field.state == ComparisonState::Conflict)
}

/// Resultado de uma versão esperada. Versão antiga nunca sobrescreve silenciosamente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionCheck {
    Current,
    Stale { expected: i64, actual: i64 },
}

pub fn check_version(expected: i64, actual: i64) -> VersionCheck {
    if expected == actual {
        VersionCheck::Current
    } else {
        VersionCheck::Stale { expected, actual }
    }
}

/// Repetição de uma chave de operação já confirmada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repetition {
    /// Mesma entrada canônica: devolver o resultado anterior após revalidar o acesso.
    Replay,
    /// Entrada diferente: conflito, sem efeito e sem revelar o resultado anterior.
    DifferentInput,
}

pub fn classify_repetition(stored_hash: &[u8], incoming_hash: &[u8]) -> Repetition {
    // Comparação de tamanho fixo; não há segredo no hash, mas evita atalhos por prefixo.
    if stored_hash.len() == incoming_hash.len()
        && stored_hash
            .iter()
            .zip(incoming_hash)
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
    {
        Repetition::Replay
    } else {
        Repetition::DifferentInput
    }
}

/// Situação de uma alocação de edição vista por quem pede para editar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocationDecision {
    /// Ninguém edita: criar.
    Create,
    /// A própria pessoa já detém (inclusive após queda da sessão anterior): retomar.
    Resume,
    /// Prazo vencido ou sessão encerrada de outra pessoa: assumir.
    TakeOver,
    /// Outra pessoa edita com prazo vigente: aguardar.
    Busy,
}

pub fn allocation_decision(
    existing_holder: Option<uuid::Uuid>,
    existing_live: bool,
    requester: uuid::Uuid,
) -> AllocationDecision {
    match existing_holder {
        None => AllocationDecision::Create,
        Some(holder) if holder == requester => AllocationDecision::Resume,
        Some(_) if !existing_live => AllocationDecision::TakeOver,
        Some(_) => AllocationDecision::Busy,
    }
}
