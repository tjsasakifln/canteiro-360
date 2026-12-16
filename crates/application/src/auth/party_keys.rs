//! Chaves de cifragem dos dados de cadastro (número completo das contas bancárias),
//! separadas da chave de autenticação. Cada texto cifrado leva o identificador da chave
//! que o produziu; a chave atual cifra, a atual e as anteriores informadas abrem.
//!
//! Envelope: `[2][identificador][nonce de 12 bytes][texto cifrado com etiqueta]`. O
//! identificador também entra no contexto autenticado, então não pode ser trocado.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

const ENVELOPE: u8 = 2;

/// Não implementa Debug: carrega material exclusivamente do servidor.
#[derive(Clone)]
pub struct PartyDataKeys {
    current: (u8, Zeroizing<[u8; 32]>),
    previous: Vec<(u8, Zeroizing<[u8; 32]>)>,
}

/// Falha ao abrir: chave ausente, envelope de outro formato ou conteúdo alterado.
#[derive(Debug, PartialEq, Eq)]
pub struct Unreadable;

fn parse_entry(value: &str) -> Result<(u8, [u8; 32]), String> {
    let (id, key) = value.trim().split_once(':').ok_or_else(|| {
        "Informe a chave dos dados de cadastro como identificador:chave (por exemplo 1:...)."
            .to_owned()
    })?;
    let id: u8 = id.parse().ok().filter(|id| *id > 0).ok_or_else(|| {
        "O identificador da chave de cadastro deve ser um número de 1 a 255.".to_owned()
    })?;
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(key.trim())
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| {
            "A chave dos dados de cadastro deve conter 32 bytes em base64url.".to_owned()
        })?;
    Ok((id, key))
}

impl PartyDataKeys {
    /// Chave atual com seu identificador (1 a 255).
    pub fn new(id: u8, key: [u8; 32]) -> Result<Self, String> {
        if id == 0 {
            return Err(
                "O identificador da chave de cadastro deve ser um número de 1 a 255.".into(),
            );
        }
        if key == [0; 32] {
            return Err("Use uma chave de cadastro aleatória gerada fora do repositório.".into());
        }
        Ok(Self {
            current: (id, Zeroizing::new(key)),
            previous: vec![],
        })
    }

    /// Chave anterior, só para abrir revisões já gravadas.
    pub fn with_previous(mut self, id: u8, key: [u8; 32]) -> Result<Self, String> {
        if id == 0 || key == [0; 32] {
            return Err("Chave anterior de cadastro inválida.".into());
        }
        if self.current.0 == id || self.previous.iter().any(|(p, _)| *p == id) {
            return Err("Cada chave de cadastro precisa de um identificador próprio.".into());
        }
        if *self.current.1 == key || self.previous.iter().any(|(_, k)| **k == key) {
            return Err("A mesma chave de cadastro foi informada mais de uma vez.".into());
        }
        self.previous.push((id, Zeroizing::new(key)));
        Ok(self)
    }

    /// Lê `identificador:chave` da chave atual e, opcionalmente, uma lista separada por
    /// vírgulas das chaves anteriores no mesmo formato.
    pub fn parse(current: &str, previous: Option<&str>) -> Result<Self, String> {
        let (id, key) = parse_entry(current)?;
        let mut keys = Self::new(id, key)?;
        for entry in previous
            .unwrap_or_default()
            .split(',')
            .filter(|e| !e.trim().is_empty())
        {
            let (id, key) = parse_entry(entry)?;
            keys = keys.with_previous(id, key)?;
        }
        Ok(keys)
    }

    /// Identificador da chave que cifra novas revisões.
    pub fn current_id(&self) -> u8 {
        self.current.0
    }

    /// Verdadeiro se alguma chave de cadastro coincide com a informada (por exemplo, a
    /// chave de autenticação, que não pode ser reaproveitada).
    pub fn uses(&self, key: &[u8; 32]) -> bool {
        *self.current.1 == *key || self.previous.iter().any(|(_, k)| **k == *key)
    }

    fn key(&self, id: u8) -> Option<&[u8; 32]> {
        if self.current.0 == id {
            return Some(&self.current.1);
        }
        self.previous
            .iter()
            .find(|(p, _)| *p == id)
            .map(|(_, k)| &**k)
    }

    fn context(aad: &str, id: u8) -> String {
        format!("{aad}:k{id}")
    }

    pub(crate) fn seal(&self, aad: &str, plaintext: &[u8]) -> Result<Vec<u8>, Unreadable> {
        let (id, key) = (self.current.0, &self.current.1);
        let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| Unreadable)?;
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let context = Self::context(aad, id);
        let encrypted = cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| Unreadable)?;
        let mut result = Vec::with_capacity(14 + encrypted.len());
        result.push(ENVELOPE);
        result.push(id);
        result.extend_from_slice(&nonce);
        result.extend_from_slice(&encrypted);
        Ok(result)
    }

    pub(crate) fn open(&self, aad: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, Unreadable> {
        if sealed.len() < 30 || sealed[0] != ENVELOPE {
            return Err(Unreadable);
        }
        let id = sealed[1];
        let key = self.key(id).ok_or(Unreadable)?;
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| Unreadable)?;
        let nonce: [u8; 12] = sealed[2..14].try_into().map_err(|_| Unreadable)?;
        let context = Self::context(aad, id);
        cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &sealed[14..],
                    aad: context.as_bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_key_seals_and_previous_keys_still_open() {
        let old = PartyDataKeys::new(1, [11; 32]).unwrap();
        let sealed = old.seal("bank:a", b"12345-6").unwrap();
        assert_eq!((sealed[0], sealed[1]), (2, 1));
        // Troca: nova chave 2 atual, chave 1 anterior.
        let rotated = PartyDataKeys::new(2, [22; 32])
            .unwrap()
            .with_previous(1, [11; 32])
            .unwrap();
        assert_eq!(
            rotated.open("bank:a", &sealed).unwrap().as_slice(),
            b"12345-6"
        );
        let fresh = rotated.seal("bank:a", b"9").unwrap();
        assert_eq!(fresh[1], 2);
        // Sem a chave anterior, a revisão antiga não abre; o contexto também é conferido.
        let only_new = PartyDataKeys::new(2, [22; 32]).unwrap();
        assert_eq!(only_new.open("bank:a", &sealed), Err(Unreadable));
        assert_eq!(rotated.open("bank:b", &sealed), Err(Unreadable));
        // Trocar o identificador gravado não abre com outra chave.
        let mut swapped = fresh.clone();
        swapped[1] = 1;
        assert_eq!(rotated.open("bank:a", &swapped), Err(Unreadable));
    }

    #[test]
    fn configuration_refuses_weak_or_ambiguous_keys() {
        let key = URL_SAFE_NO_PAD.encode([7u8; 32]);
        let other = URL_SAFE_NO_PAD.encode([8u8; 32]);
        let keys =
            PartyDataKeys::parse(&format!("3:{key}"), Some(&format!(" 2:{other} ,"))).unwrap();
        assert_eq!(keys.current_id(), 3);
        assert!(keys.uses(&[8; 32]) && !keys.uses(&[9; 32]));
        for (current, previous) in [
            (key.clone(), None),
            (format!("0:{key}"), None),
            (format!("256:{key}"), None),
            (format!("1:{}", URL_SAFE_NO_PAD.encode([0u8; 32])), None),
            (format!("1:{}", URL_SAFE_NO_PAD.encode([1u8; 16])), None),
            (format!("1:{key}"), Some(format!("1:{other}"))),
            (format!("1:{key}"), Some(format!("2:{key}"))),
        ] {
            assert!(PartyDataKeys::parse(&current, previous.as_deref()).is_err());
        }
    }
}
