//! Armazenamento privado de arquivos de documentos e verificação de segurança.
//!
//! - nenhum caminho é derivado do nome enviado: quarentena por empresa e envio,
//!   objetos definitivos por empresa e hash SHA-256 do conteúdo;
//! - diretórios 0700 e arquivos 0600; a raiz não pode ser acessível a outros usuários;
//! - cada transferência tem arquivo próprio na quarentena, colocado só depois de
//!   conferida a reserva; o objeto definitivo é gravado a partir dos bytes inspecionados,
//!   com o hash conferido, e a quarentena só é limpa depois da transação confirmada;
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

/// Resultado de uma transferência completa.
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

    /// Grava em disco de forma durável. O arquivo continua fora da quarentena até que
    /// a reserva da transferência seja conferida e `Finished::place` seja chamado.
    pub async fn finish(mut self) -> Result<Finished, StoreError> {
        let mut file = self.file.take().ok_or(StoreError::Unavailable)?;
        let temporary = std::mem::take(&mut self.temporary);
        let synced = async {
            file.flush().await?;
            file.sync_all().await
        }
        .await;
        drop(file);
        let finished = Finished {
            received: Received {
                size: self.size,
                sha256: std::mem::take(&mut self.digest).finalize().into(),
            },
            temporary,
            destination: std::mem::take(&mut self.destination),
            placed: false,
        };
        synced?;
        Ok(finished)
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

/// Transferência completa, ainda no diretório temporário. Removida se não for colocada.
pub struct Finished {
    received: Received,
    temporary: PathBuf,
    destination: PathBuf,
    placed: bool,
}
impl Finished {
    pub fn received(&self) -> &Received {
        &self.received
    }

    /// Coloca o arquivo na quarentena desta transferência. Só deve ser chamado depois
    /// de conferir, com o envio travado, que a reserva ainda é desta transferência.
    pub async fn place(mut self) -> Result<Received, StoreError> {
        tokio::fs::rename(&self.temporary, &self.destination).await?;
        self.placed = true;
        if let Some(parent) = self.destination.parent()
            && let Ok(dir) = tokio::fs::File::open(parent).await
        {
            let _ = dir.sync_all().await;
        }
        Ok(self.received.clone())
    }
}
impl Drop for Finished {
    fn drop(&mut self) {
        if !self.placed {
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

    /// Quarentena de uma transferência. Cada tentativa tem o próprio arquivo, de modo
    /// que transferências sobrepostas do mesmo envio nunca trocam bytes entre si. Envios
    /// anteriores à identificação da transferência usam o caminho do envio.
    fn quarantine_path(&self, tenant: Uuid, upload: Uuid, lease: Option<Uuid>) -> PathBuf {
        let name = match lease {
            Some(lease) => format!("{upload}.{lease}"),
            None => upload.to_string(),
        };
        self.root
            .join("quarantine")
            .join(tenant.to_string())
            .join(name)
    }

    fn object_path(&self, key: &str) -> Result<PathBuf, StoreError> {
        let (tenant, digest) = valid_key(key).ok_or(StoreError::Missing)?;
        Ok(self
            .root
            .join("objects")
            .join(tenant.to_string())
            .join(digest))
    }

    /// Inicia a transferência de um envio, identificada pela reserva, com limite exato.
    pub async fn receive(
        &self,
        tenant: Uuid,
        upload: Uuid,
        lease: Uuid,
        limit: u64,
    ) -> Result<Receiving, StoreError> {
        let destination = self.quarantine_path(tenant, upload, Some(lease));
        let parent = destination.parent().ok_or(StoreError::Unavailable)?;
        private_dir(parent).map_err(|_| StoreError::Unavailable)?;
        let temporary = self.root.join("tmp").join(format!("{upload}.{lease}"));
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
        lease: Option<Uuid>,
        expected: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        let bytes = tokio::fs::read(self.quarantine_path(tenant, upload, lease)).await?;
        if sha256(&bytes) != expected {
            return Err(StoreError::Integrity);
        }
        Ok(bytes)
    }

    /// Grava o conteúdo aprovado no objeto definitivo (endereçado pelo hash) a partir
    /// dos próprios bytes inspecionados, conferidos de novo com o hash. A quarentena
    /// não é tocada: o chamador a remove depois de confirmar a transação, e uma falha
    /// antes disso deixa o arquivo disponível para nova decisão. Conteúdo idêntico já
    /// guardado na mesma empresa é reaproveitado depois de conferido.
    pub async fn promote(
        &self,
        tenant: Uuid,
        expected: &[u8],
        bytes: &[u8],
    ) -> Result<String, StoreError> {
        if sha256(bytes) != expected {
            return Err(StoreError::Integrity);
        }
        let key = Self::storage_key(tenant, expected);
        let target = self.object_path(&key)?;
        let parent = target.parent().ok_or(StoreError::Unavailable)?;
        private_dir(parent).map_err(|_| StoreError::Unavailable)?;
        if tokio::fs::try_exists(&target).await? {
            let existing = tokio::fs::read(&target).await?;
            if sha256(&existing) != expected {
                return Err(StoreError::Integrity);
            }
            return Ok(key);
        }
        let temporary = self
            .root
            .join("tmp")
            .join(format!("objeto.{}", Uuid::new_v4()));
        let written = async {
            let mut options = tokio::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.open(&temporary).await?;
            file.write_all(bytes).await?;
            file.flush().await?;
            file.sync_all().await?;
            drop(file);
            tokio::fs::rename(&temporary, &target).await
        }
        .await;
        if let Err(error) = written {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(error.into());
        }
        if let Ok(dir) = tokio::fs::File::open(parent).await {
            let _ = dir.sync_all().await;
        }
        Ok(key)
    }

    /// Remove da quarentena o arquivo de uma transferência. Ausência não é erro.
    pub async fn discard(&self, tenant: Uuid, upload: Uuid, lease: Option<Uuid>) {
        let _ = tokio::fs::remove_file(self.quarantine_path(tenant, upload, lease)).await;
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

/// Armazenamento, verificador e leitor isolado de PDF usados pelos casos de uso de
/// documentos.
#[derive(Clone, Debug)]
pub struct DocumentFiles {
    pub store: ObjectStore,
    pub scanner: Scanner,
    /// Processo filho limitado que lê o PDF enviado e produz a cópia segura.
    pub pdf: canteiro_pdf::sandbox::Sandbox,
}

impl DocumentFiles {
    /// Configuração externa: `CANTEIRO_OBJECT_ROOT` (caminho absoluto), opcionalmente
    /// `CANTEIRO_DOCUMENT_SCAN` (`structural`, padrão, ou `unavailable`) e
    /// `CANTEIRO_PDF_SANDBOX` (caminho absoluto do leitor isolado de PDF; sem ela, o
    /// executável `canteiro-pdf-sandbox` no diretório do servidor) e
    /// `CANTEIRO_PDF_SANDBOX_USER` (`uid:gid` do leitor quando o servidor roda como root;
    /// padrão 65534:65534). Sem raiz, os documentos ficam indisponíveis e nenhum arquivo é
    /// aceito. Sem leitor isolado, ou fora do desenvolvimento sem isolamento efetivo
    /// (filtro de chamadas de sistema e, como root, usuário de serviço), o processo não
    /// inicia: nenhum PDF é lido no próprio processo.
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
        let pdf = match std::env::var_os("CANTEIRO_PDF_SANDBOX") {
            Some(path) => canteiro_pdf::sandbox::Sandbox::new(PathBuf::from(path))?,
            None => canteiro_pdf::sandbox::Sandbox::beside_current_executable()?,
        };
        let pdf = match std::env::var("CANTEIRO_PDF_SANDBOX_USER") {
            Err(_) => pdf,
            Ok(value) => pdf.with_identity(
                canteiro_pdf::sandbox::Identity::parse(&value).ok_or(
                    "CANTEIRO_PDF_SANDBOX_USER aceita somente uid:gid numéricos, diferentes de zero (por exemplo 65534:65534).".to_owned(),
                )?,
            ),
        };
        // Fora do desenvolvimento (homologação e produção) o servidor não inicia sem o
        // isolamento efetivo do leitor de PDF (revisão 010-fix4, I2). Sem `CANTEIRO_ENV`
        // a API assume desenvolvimento, e aqui vale o mesmo.
        let environment = std::env::var("CANTEIRO_ENV").ok();
        let strict = environment
            .as_deref()
            .is_some_and(|env| env != "development");
        // Revisão 010-fix6 (m6): no modo estrito a rede própria do filho é conferida em
        // cada execução, não só aqui.
        let pdf = pdf.strict(strict);
        let isolation = pdf.check(strict)?;
        // O modo da conferência vai para o registro (revisão 010-fix5, m3): uma
        // homologação que esqueça CANTEIRO_ENV aparece como desenvolvimento.
        let mode = match environment.as_deref() {
            None => "desenvolvimento (CANTEIRO_ENV ausente)",
            Some("development") => "desenvolvimento",
            Some(_) => "estrita",
        };
        if environment.is_none() {
            tracing::warn!(
                "CANTEIRO_ENV ausente: a conferência do leitor isolado de PDF foi a de desenvolvimento, sem conferir permissões do programa nem a rede própria"
            );
        }
        if isolation.other_user && isolation.own_network {
            tracing::info!(conferencia = mode, isolamento = %isolation.describe(), "leitor isolado de PDF conferido");
        } else {
            tracing::warn!(
                conferencia = mode,
                isolamento = %isolation.describe(),
                "leitor isolado de PDF com isolamento parcial: aceito só em desenvolvimento ou sem root; veja docs/documentos.md"
            );
        }
        Ok(Some(Self {
            store,
            scanner,
            pdf,
        }))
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
        let mut receiving = store
            .receive(tenant, upload, Uuid::new_v4(), 4)
            .await
            .unwrap();
        receiving.write(b"abc").await.unwrap();
        drop(receiving);
        assert_eq!(std::fs::read_dir(path.join("tmp")).unwrap().count(), 0);
        let mut receiving = store
            .receive(tenant, upload, Uuid::new_v4(), 4)
            .await
            .unwrap();
        receiving.write(b"abcd").await.unwrap();
        assert!(matches!(
            receiving.write(b"e").await,
            Err(StoreError::TooLarge)
        ));
        drop(receiving);
        // Transferência concluída mas não colocada (reserva perdida): nada fica.
        let mut receiving = store
            .receive(tenant, upload, Uuid::new_v4(), 4)
            .await
            .unwrap();
        receiving.write(b"zzzz").await.unwrap();
        drop(receiving.finish().await.unwrap());
        assert_eq!(std::fs::read_dir(path.join("tmp")).unwrap().count(), 0);
        let lease = Uuid::new_v4();
        let mut receiving = store.receive(tenant, upload, lease, 4).await.unwrap();
        receiving.write(b"abcd").await.unwrap();
        let received = receiving.finish().await.unwrap().place().await.unwrap();
        assert_eq!(received.size, 4);
        let bytes = store
            .quarantined(tenant, upload, Some(lease), &received.sha256)
            .await
            .unwrap();
        assert_eq!(bytes, b"abcd");
        assert!(matches!(
            store
                .quarantined(tenant, upload, Some(lease), &[0; 32])
                .await,
            Err(StoreError::Integrity)
        ));
        // Outra transferência do mesmo envio usa outro arquivo.
        assert!(matches!(
            store
                .quarantined(tenant, upload, Some(Uuid::new_v4()), &received.sha256)
                .await,
            Err(StoreError::Missing)
        ));
        // A promoção confere o hash dos bytes e não toca a quarentena.
        assert!(matches!(
            store.promote(tenant, &received.sha256, b"abce").await,
            Err(StoreError::Integrity)
        ));
        let key = store
            .promote(tenant, &received.sha256, &bytes)
            .await
            .unwrap();
        assert_eq!(
            store
                .quarantined(tenant, upload, Some(lease), &received.sha256)
                .await
                .unwrap(),
            b"abcd"
        );
        // Promover de novo (nova tentativa depois de falha) reaproveita o objeto.
        assert_eq!(
            store
                .promote(tenant, &received.sha256, &bytes)
                .await
                .unwrap(),
            key
        );
        store.discard(tenant, upload, Some(lease)).await;
        assert!(matches!(
            store
                .quarantined(tenant, upload, Some(lease), &received.sha256)
                .await,
            Err(StoreError::Missing)
        ));
        assert_eq!(store.read(&key, &received.sha256).await.unwrap(), b"abcd");
        // Alteração de bytes no armazenamento é detectada na leitura e na promoção.
        std::fs::write(store.object_file(&key).unwrap(), b"abce").unwrap();
        assert!(matches!(
            store.read(&key, &received.sha256).await,
            Err(StoreError::Integrity)
        ));
        assert!(matches!(
            store.promote(tenant, &received.sha256, &bytes).await,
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
