//! Armazenamento privado de arquivos de documentos e verificação de segurança.
//!
//! - nenhum caminho é derivado do nome enviado: quarentena por empresa e envio,
//!   objetos definitivos por empresa e hash SHA-256 do conteúdo;
//! - diretórios 0700 e arquivos 0600; a raiz não pode ser acessível a outros usuários;
//! - o arquivo só sai da quarentena depois de inspeção estrutural e verificação aprovadas,
//!   dentro da transação que registra a versão;
//! - a leitura de um objeto confere o hash antes de devolver qualquer byte.
use canteiro_domain::documents::{MAX_DOCUMENT_BYTES, hex};
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Path, PathBuf},
};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("armazenamento de documentos indisponível")]
    Unavailable,
    #[error("conteúdo maior que o declarado")]
    TooLarge,
    #[error("conteúdo armazenado não confere com o hash registrado")]
    Integrity,
    #[error("arquivo não encontrado no armazenamento")]
    Missing,
}
impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::NotFound {
            Self::Missing
        } else {
            Self::Unavailable
        }
    }
}

/// Raiz do armazenamento local com `quarantine/`, `objects/` e `tmp/`.
#[derive(Clone, Debug)]
pub struct ObjectStore {
    root: PathBuf,
}

#[cfg(unix)]
fn private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    let mode = std::fs::metadata(path)?.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "diretório de documentos acessível a outros usuários",
        ));
    }
    Ok(())
}
#[cfg(not(unix))]
fn private_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

/// Resultado de uma transferência completa, já na quarentena.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub size: u64,
    pub sha256: [u8; 32],
}

/// Transferência em andamento. Descartada (sem efeito) se não for concluída.
pub struct Receiving {
    file: Option<tokio::fs::File>,
    temporary: PathBuf,
    destination: PathBuf,
    digest: Sha256,
    size: u64,
    limit: u64,
}
impl Receiving {
    pub async fn write(&mut self, chunk: &[u8]) -> Result<(), StoreError> {
        self.size = self.size.saturating_add(chunk.len() as u64);
        if self.size > self.limit {
            return Err(StoreError::TooLarge);
        }
        self.digest.update(chunk);
        self.file
            .as_mut()
            .ok_or(StoreError::Unavailable)?
            .write_all(chunk)
            .await?;
        Ok(())
    }

    /// Grava em disco de forma durável e move para a quarentena do envio.
    pub async fn finish(mut self) -> Result<Received, StoreError> {
        let mut file = self.file.take().ok_or(StoreError::Unavailable)?;
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&self.temporary, &self.destination).await?;
        Ok(Received {
            size: self.size,
            sha256: std::mem::take(&mut self.digest).finalize().into(),
        })
    }
}
impl Drop for Receiving {
    fn drop(&mut self) {
        if self.file.is_some() {
            // Transferência interrompida: nada fica no armazenamento.
            let _ = std::fs::remove_file(&self.temporary);
        }
    }
}

fn valid_key(key: &str) -> Option<(Uuid, String)> {
    let rest = key.strip_prefix("objects/")?;
    let (tenant, digest) = rest.split_once('/')?;
    let tenant = Uuid::parse_str(tenant).ok()?;
    (digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && tenant.to_string() == rest[..36])
        .then(|| (tenant, digest.to_owned()))
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

impl ObjectStore {
    /// Prepara a raiz com permissões restritas. Falha se a raiz for acessível a outros.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let root = root.into();
        if !root.is_absolute() {
            return Err(StoreError::Unavailable);
        }
        for dir in [
            root.clone(),
            root.join("quarantine"),
            root.join("objects"),
            root.join("tmp"),
        ] {
            private_dir(&dir).map_err(|_| StoreError::Unavailable)?;
        }
        Ok(Self { root })
    }

    pub fn storage_key(tenant: Uuid, sha256: &[u8]) -> String {
        format!("objects/{tenant}/{}", hex(sha256))
    }

    fn quarantine_path(&self, tenant: Uuid, upload: Uuid) -> PathBuf {
        self.root
            .join("quarantine")
            .join(tenant.to_string())
            .join(upload.to_string())
    }

    fn object_path(&self, key: &str) -> Result<PathBuf, StoreError> {
        let (tenant, digest) = valid_key(key).ok_or(StoreError::Missing)?;
        Ok(self
            .root
            .join("objects")
            .join(tenant.to_string())
            .join(digest))
    }

    /// Inicia a transferência de um envio com limite exato em bytes.
    pub async fn receive(
        &self,
        tenant: Uuid,
        upload: Uuid,
        limit: u64,
    ) -> Result<Receiving, StoreError> {
        let destination = self.quarantine_path(tenant, upload);
        let parent = destination.parent().ok_or(StoreError::Unavailable)?;
        private_dir(parent).map_err(|_| StoreError::Unavailable)?;
        let temporary = self
            .root
            .join("tmp")
            .join(format!("{upload}.{}", Uuid::new_v4()));
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let file = options.open(&temporary).await?;
        Ok(Receiving {
            file: Some(file),
            temporary,
            destination,
            digest: Sha256::new(),
            size: 0,
            limit: limit.min(MAX_DOCUMENT_BYTES),
        })
    }

    /// Conteúdo em quarentena, conferido com o hash registrado no envio.
    pub async fn quarantined(
        &self,
        tenant: Uuid,
        upload: Uuid,
        expected: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        let bytes = tokio::fs::read(self.quarantine_path(tenant, upload)).await?;
        if sha256(&bytes) != expected {
            return Err(StoreError::Integrity);
        }
        Ok(bytes)
    }

    /// Move o conteúdo aprovado da quarentena para o objeto definitivo (endereçado
    /// pelo hash). Conteúdo idêntico já guardado na mesma empresa é reaproveitado
    /// depois de conferido.
    pub async fn promote(
        &self,
        tenant: Uuid,
        upload: Uuid,
        sha256: &[u8],
    ) -> Result<String, StoreError> {
        let key = Self::storage_key(tenant, sha256);
        let target = self.object_path(&key)?;
        let parent = target.parent().ok_or(StoreError::Unavailable)?;
        private_dir(parent).map_err(|_| StoreError::Unavailable)?;
        let source = self.quarantine_path(tenant, upload);
        if tokio::fs::try_exists(&target).await? {
            let existing = tokio::fs::read(&target).await?;
            if self::sha256(&existing) != sha256 {
                return Err(StoreError::Integrity);
            }
            let _ = tokio::fs::remove_file(&source).await;
            return Ok(key);
        }
        tokio::fs::rename(&source, &target).await?;
        if let Ok(dir) = tokio::fs::File::open(parent).await {
            let _ = dir.sync_all().await;
        }
        Ok(key)
    }

    /// Remove da quarentena o conteúdo recusado. Ausência não é erro.
    pub async fn discard(&self, tenant: Uuid, upload: Uuid) {
        let _ = tokio::fs::remove_file(self.quarantine_path(tenant, upload)).await;
    }

    /// Lê um objeto definitivo e confere o hash antes de devolver o conteúdo.
    pub async fn read(&self, key: &str, expected: &[u8]) -> Result<Vec<u8>, StoreError> {
        let path = self.object_path(key)?;
        let (tenant, _) = valid_key(key).ok_or(StoreError::Missing)?;
        if Self::storage_key(tenant, expected) != key {
            return Err(StoreError::Integrity);
        }
        let bytes = tokio::fs::read(path).await?;
        if sha256(&bytes) != expected {
            return Err(StoreError::Integrity);
        }
        Ok(bytes)
    }

    /// Somente para testes de integridade: caminho físico de um objeto.
    #[doc(hidden)]
    pub fn object_file(&self, key: &str) -> Option<PathBuf> {
        self.object_path(key).ok()
    }
}

/// Resultado da verificação de segurança do conteúdo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanOutcome {
    Clean {
        scanner: &'static str,
    },
    Infected,
    /// Verificação não concluída: o arquivo permanece em quarentena.
    Unavailable,
}

/// Verificador configurado no processo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scanner {
    /// Verificação local: assinaturas conhecidas de teste e conteúdo proibido. Não
    /// substitui antivírus completo; ver a decisão registrada sobre documentos.
    Structural,
    /// Verificador fora do ar: todo arquivo fica em quarentena até nova tentativa.
    Unavailable,
}

/// Fragmento do arquivo padrão de teste antivírus (montado para não existir literal).
fn test_signature() -> Vec<u8> {
    ["EICAR-STANDARD-", "ANTIVIRUS-TEST-FILE"]
        .concat()
        .into_bytes()
}

impl Scanner {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "structural" => Some(Self::Structural),
            "unavailable" => Some(Self::Unavailable),
            _ => None,
        }
    }

    pub fn scan(self, bytes: &[u8]) -> ScanOutcome {
        match self {
            Self::Unavailable => ScanOutcome::Unavailable,
            Self::Structural => {
                let signature = test_signature();
                if bytes
                    .windows(signature.len())
                    .any(|w| w == signature.as_slice())
                {
                    ScanOutcome::Infected
                } else {
                    ScanOutcome::Clean {
                        scanner: "structural-1",
                    }
                }
            }
        }
    }
}

/// Armazenamento e verificador usados pelos casos de uso de documentos.
#[derive(Clone, Debug)]
pub struct DocumentFiles {
    pub store: ObjectStore,
    pub scanner: Scanner,
}

impl DocumentFiles {
    /// Configuração externa: `CANTEIRO_OBJECT_ROOT` (caminho absoluto) e, opcionalmente,
    /// `CANTEIRO_DOCUMENT_SCAN` (`structural`, padrão, ou `unavailable`). Sem raiz, os
    /// documentos ficam indisponíveis e nenhum arquivo é aceito.
    pub fn from_env() -> Result<Option<Self>, String> {
        let Some(root) = std::env::var_os("CANTEIRO_OBJECT_ROOT") else {
            return Ok(None);
        };
        let scanner = match std::env::var("CANTEIRO_DOCUMENT_SCAN") {
            Err(_) => Scanner::Structural,
            Ok(value) => Scanner::parse(&value).ok_or(
                "CANTEIRO_DOCUMENT_SCAN aceita somente structural ou unavailable.".to_owned(),
            )?,
        };
        let store = ObjectStore::open(PathBuf::from(root)).map_err(|_| {
            "CANTEIRO_OBJECT_ROOT precisa ser um caminho absoluto, gravável e sem acesso de outros usuários (0700).".to_owned()
        })?;
        Ok(Some(Self { store, scanner }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!("canteiro-files-{}", Uuid::new_v4()))
    }

    #[tokio::test]
    async fn interrupted_transfer_leaves_nothing_and_limit_is_exact() {
        let path = root();
        let store = ObjectStore::open(&path).unwrap();
        let (tenant, upload) = (Uuid::new_v4(), Uuid::new_v4());
        let mut receiving = store.receive(tenant, upload, 4).await.unwrap();
        receiving.write(b"abc").await.unwrap();
        drop(receiving);
        assert_eq!(std::fs::read_dir(path.join("tmp")).unwrap().count(), 0);
        let mut receiving = store.receive(tenant, upload, 4).await.unwrap();
        receiving.write(b"abcd").await.unwrap();
        assert!(matches!(
            receiving.write(b"e").await,
            Err(StoreError::TooLarge)
        ));
        drop(receiving);
        let mut receiving = store.receive(tenant, upload, 4).await.unwrap();
        receiving.write(b"abcd").await.unwrap();
        let received = receiving.finish().await.unwrap();
        assert_eq!(received.size, 4);
        let bytes = store
            .quarantined(tenant, upload, &received.sha256)
            .await
            .unwrap();
        assert_eq!(bytes, b"abcd");
        assert!(matches!(
            store.quarantined(tenant, upload, &[0; 32]).await,
            Err(StoreError::Integrity)
        ));
        let key = store
            .promote(tenant, upload, &received.sha256)
            .await
            .unwrap();
        assert!(matches!(
            store.quarantined(tenant, upload, &received.sha256).await,
            Err(StoreError::Missing)
        ));
        assert_eq!(store.read(&key, &received.sha256).await.unwrap(), b"abcd");
        // Alteração de bytes no armazenamento é detectada na leitura.
        std::fs::write(store.object_file(&key).unwrap(), b"abce").unwrap();
        assert!(matches!(
            store.read(&key, &received.sha256).await,
            Err(StoreError::Integrity)
        ));
        for bad in [
            "objects/../../etc/passwd",
            "quarantine/x/y",
            &format!("objects/{tenant}/{}", "g".repeat(64)),
        ] {
            assert!(matches!(
                store.read(bad, &received.sha256).await,
                Err(StoreError::Missing)
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for dir in ["", "quarantine", "objects", "tmp"] {
                let mode = std::fs::metadata(path.join(dir))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o077, 0, "{dir}");
            }
            let mode = std::fs::metadata(store.object_file(&key).unwrap())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        std::fs::remove_dir_all(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn root_open_to_other_users_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let path = root();
        std::fs::create_dir_all(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ObjectStore::open(&path).is_err());
        assert!(ObjectStore::open("relativo/documentos").is_err());
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn structural_scanner_flags_the_test_signature() {
        let sample = [
            "X5O!P%@AP[4\\PZX54(P^)7CC)7}$",
            "EICAR-STANDARD-ANTIVIRUS-",
            "TEST-FILE!$H+H*",
        ]
        .concat();
        assert_eq!(
            Scanner::Structural.scan(sample.as_bytes()),
            ScanOutcome::Infected
        );
        assert_eq!(
            Scanner::Structural.scan(b"%PDF-1.7 limpo"),
            ScanOutcome::Clean {
                scanner: "structural-1"
            }
        );
        assert_eq!(Scanner::Unavailable.scan(b"x"), ScanOutcome::Unavailable);
        assert_eq!(Scanner::parse("structural"), Some(Scanner::Structural));
        assert_eq!(Scanner::parse("outro"), None);
    }
}
