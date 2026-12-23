//! Processo filho limitado para ler o PDF enviado (revisão 010-fix3, B1 e B2).
//!
//! O leitor completo ([`lopdf`]) não tem limite total de memória nem é interrompível. Por
//! isso a leitura do original, a cópia ([`crate::copy`]) e a verificação da cópia rodam
//! num processo separado (`canteiro-pdf-sandbox`), com:
//!
//! - limites do sistema aplicados pelo pai antes de o programa começar (`setrlimit` entre
//!   `fork` e `exec`): espaço de endereçamento ([`Limits::address_space`]), processador
//!   ([`Limits::cpu_seconds`]), arquivos gravados (zero bytes), descritores abertos,
//!   processos novos (nenhum) e arquivo de despejo de memória (nenhum);
//! - ambiente vazio (`env_clear`): nenhum endereço de banco, chave ou configuração do
//!   servidor chega ao filho; diretório de trabalho `/`; só entrada, saída e erro padrão
//!   abertos (os demais descritores são fechados antes de `exec`);
//! - morte do filho se o pai morrer (`PR_SET_PDEATHSIG`) e nenhum ganho de privilégio
//!   (`PR_SET_NO_NEW_PRIVS`);
//! - prazo de relógio: passado o prazo o pai mata o filho (`kill` e `wait`), e a resposta
//!   maior que o permitido também mata o filho.
//!
//! Protocolo (versão 1): o pai escreve os bytes do original na entrada padrão e fecha.
//! O filho responde na saída padrão com a linha [`HEADER`] seguida de
//! `copia <tamanho> <marcações> <assinaturas>` e os bytes da cópia, ou de
//! `recusa <motivo>`. Marcações e assinaturas são as do original que a cópia não tem. O filho que esgota a memória termina com o
//! código [`MEMORY_EXIT`] (ver o alocador do binário). Qualquer outra resposta é falha.
use crate::copy::{self, Removed};
use canteiro_domain::documents::{MAX_DOCUMENT_BYTES, MAX_SERVED_BYTES, Rejection, pdf};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Primeira linha da resposta do filho: nome e versão do protocolo.
pub const HEADER: &[u8] = b"canteiro-pdf-sandbox 1\n";
/// Código de saída do filho quando a memória permitida acaba.
pub const MEMORY_EXIT: i32 = 86;
/// Nome do executável do filho, ao lado do executável do servidor.
pub const PROGRAM: &str = "canteiro-pdf-sandbox";
/// Memória alocada viva no filho no máximo (conferida pelo alocador do binário).
pub const HEAP_BYTES: usize = 768 * 1024 * 1024;
/// Resposta do filho no máximo: cópia completa e linhas do protocolo.
const MAX_ANSWER: usize = MAX_SERVED_BYTES as usize + 256;

/// Limites de uma execução do filho.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Espaço de endereçamento (`RLIMIT_AS`). Precisa caber o executável, a pilha, o
    /// original, o documento lido, a cópia e a verificação.
    pub address_space: u64,
    /// Tempo de processador (`RLIMIT_CPU`), em segundos.
    pub cpu_seconds: u64,
    /// Prazo de relógio, contado do início do filho.
    pub wall: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            address_space: 1536 * 1024 * 1024,
            cpu_seconds: 20,
            wall: Duration::from_secs(25),
        }
    }
}

/// Por que o filho não deu resposta. Nenhum destes casos é defeito comprovado do arquivo:
/// o chamador põe o envio em quarentena e tenta de novo, com limite de tentativas.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    /// Prazo de relógio ou de processador vencido.
    Deadline,
    /// Pedido de cancelamento do chamador.
    Cancelled,
    /// O filho terminou de forma anormal (sinal ou código inesperado).
    Crashed,
    /// Resposta fora do protocolo, truncada ou grande demais.
    Protocol,
    /// O filho não pôde ser iniciado.
    Unavailable,
}

/// Resultado de uma execução do filho.
#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Cópia segura produzida e verificada pelo filho, e o que o original tinha e a cópia
    /// não tem.
    Copied(Vec<u8>, Removed),
    /// Arquivo recusado pela leitura, pela cópia ou pela verificação.
    Refused(Rejection),
    /// A memória permitida acabou: o arquivo exige mais do que qualquer PDF aceito.
    MemoryExceeded,
    Failed(Failure),
}

/// Executável do filho, conferido ao configurar o servidor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sandbox {
    program: PathBuf,
    limits: Limits,
}

impl Sandbox {
    /// Executável informado. Precisa ser um arquivo existente.
    pub fn new(program: impl Into<PathBuf>) -> Result<Self, String> {
        let program = program.into();
        if !program.is_absolute() || !program.is_file() {
            return Err(format!(
                "O leitor isolado de PDF ({PROGRAM}) não foi encontrado no caminho absoluto informado."
            ));
        }
        Ok(Self {
            program,
            limits: Limits::default(),
        })
    }

    /// Executável `canteiro-pdf-sandbox` ao lado do executável atual (ou um nível acima,
    /// para executáveis de teste em `deps/`).
    pub fn beside_current_executable() -> Result<Self, String> {
        let current = std::env::current_exe().map_err(|_| missing())?;
        let candidates = current
            .parent()
            .into_iter()
            .chain(current.parent().and_then(Path::parent))
            .map(|dir| dir.join(PROGRAM));
        for candidate in candidates {
            if candidate.is_file() {
                return Self::new(candidate);
            }
        }
        Err(missing())
    }

    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Lê, copia e verifica o original no filho. Bloqueia até a resposta, o prazo ou o
    /// cancelamento; nunca deixa o filho vivo ao retornar.
    pub fn copy(&self, original: &[u8], cancel: &AtomicBool) -> Outcome {
        match self.exchange(original, cancel) {
            Err(failure) => Outcome::Failed(failure),
            Ok((status, answer)) => interpret(status, answer),
        }
    }

    /// Execução crua: entrada, situação de saída e resposta (ausente quando passou do
    /// tamanho máximo). Pública para os testes dos limites do processo.
    #[doc(hidden)]
    pub fn exchange(
        &self,
        original: &[u8],
        cancel: &AtomicBool,
    ) -> Result<(ExitStatus, Option<Vec<u8>>), Failure> {
        let mut child = self.spawn().map_err(|_| Failure::Unavailable)?;
        let started = Instant::now();
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            stop(&mut child);
            return Err(Failure::Unavailable);
        };
        // Escrita e leitura em linhas próprias: o filho pode parar de ler a qualquer
        // momento (recusa, morte), e o pai nunca fica preso num `write` ou `read`.
        let input = Arc::new(original.to_vec());
        let writer = {
            let input = input.clone();
            std::thread::spawn(move || {
                // Erro de escrita (filho já terminou) aparece como resposta ausente.
                let _ = stdin.write_all(&input);
            })
        };
        let overflow = Arc::new(AtomicBool::new(false));
        let reader = {
            let overflow = overflow.clone();
            std::thread::spawn(move || {
                let mut answer = Vec::new();
                let read = (&mut stdout)
                    .take(MAX_ANSWER as u64 + 1)
                    .read_to_end(&mut answer);
                if read.is_err() || answer.len() > MAX_ANSWER {
                    overflow.store(true, Ordering::Relaxed);
                    return None;
                }
                Some(answer)
            })
        };
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {}
                Err(_) => break Err(Failure::Crashed),
            }
            if overflow.load(Ordering::Relaxed) {
                break Err(Failure::Protocol);
            }
            if cancel.load(Ordering::Relaxed) {
                break Err(Failure::Cancelled);
            }
            if started.elapsed() >= self.limits.wall {
                break Err(Failure::Deadline);
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        if status.is_err() {
            stop(&mut child);
        }
        let _ = writer.join();
        let answer = reader.join().ok().flatten();
        // Saída acima do máximo é erro de formato mesmo quando o filho termina antes de o
        // laço ver o aviso (por exemplo, encerrado ao escrever num canal já fechado).
        if overflow.load(Ordering::Relaxed) && !matches!(status, Err(Failure::Cancelled)) {
            return Err(Failure::Protocol);
        }
        status.map(|status| (status, answer))
    }

    fn spawn(&self) -> std::io::Result<Child> {
        let mut command = Command::new(&self.program);
        command
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        limits::apply(&mut command, self.limits);
        command.spawn()
    }
}

/// Filho compilado na hora para testes de outros pacotes (o executável de um pacote só é
/// compilado junto dos testes do próprio pacote). Compila uma vez por processo de teste,
/// no mesmo diretório de destino, e devolve o filho ao lado dos executáveis de teste.
#[doc(hidden)]
pub fn built_for_tests() -> Sandbox {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let program = BUILT.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(cargo)
            .args([
                "build",
                "--locked",
                "--quiet",
                "-p",
                "canteiro-pdf",
                "--bin",
                PROGRAM,
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status()
            .expect("cargo disponível para compilar o leitor isolado de PDF");
        assert!(
            status.success(),
            "compilação do leitor isolado de PDF falhou"
        );
        Sandbox::beside_current_executable()
            .expect("leitor isolado de PDF ao lado dos executáveis de teste")
            .program
    });
    Sandbox::new(program.clone()).expect("leitor isolado de PDF compilado")
}

fn missing() -> String {
    format!(
        "O leitor isolado de PDF ({PROGRAM}) não foi encontrado ao lado do servidor. Compile o pacote canteiro-pdf junto com o servidor ou informe o caminho absoluto em CANTEIRO_PDF_SANDBOX."
    )
}

/// Mata e recolhe o filho. `kill` em processo já encerrado não tem efeito.
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn interpret(status: ExitStatus, answer: Option<Vec<u8>>) -> Outcome {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(0), _) => answer.map_or(Outcome::Failed(Failure::Protocol), |a| parse(&a)),
        (Some(MEMORY_EXIT), _) => Outcome::MemoryExceeded,
        // Limite de processador: SIGXCPU no limite brando, SIGKILL no rígido.
        (None, Some(libc::SIGXCPU | libc::SIGKILL)) => Outcome::Failed(Failure::Deadline),
        _ => Outcome::Failed(Failure::Crashed),
    }
}

/// Interpreta a resposta completa do filho.
pub fn parse(answer: &[u8]) -> Outcome {
    let Some(rest) = answer.strip_prefix(HEADER) else {
        return Outcome::Failed(Failure::Protocol);
    };
    let Some(end) = rest.iter().position(|&b| b == b'\n') else {
        return Outcome::Failed(Failure::Protocol);
    };
    let (line, body) = (&rest[..end], &rest[end + 1..]);
    let Ok(line) = std::str::from_utf8(line) else {
        return Outcome::Failed(Failure::Protocol);
    };
    let words: Vec<&str> = line.split(' ').collect();
    match words.as_slice() {
        ["copia", size, markups, signatures] => {
            match (
                size.parse::<usize>(),
                markups.parse::<u32>(),
                signatures.parse::<u32>(),
            ) {
                (Ok(size), Ok(markups), Ok(signatures))
                    if size == body.len() && size as u64 <= MAX_SERVED_BYTES && size > 0 =>
                {
                    Outcome::Copied(
                        body.to_vec(),
                        Removed {
                            markups,
                            signatures,
                        },
                    )
                }
                _ => Outcome::Failed(Failure::Protocol),
            }
        }
        ["recusa", reason] if body.is_empty() => match Rejection::parse(reason) {
            Some(rejection @ (Rejection::Encrypted | Rejection::Uninspectable)) => {
                Outcome::Refused(rejection)
            }
            _ => Outcome::Failed(Failure::Protocol),
        },
        _ => Outcome::Failed(Failure::Protocol),
    }
}

/// Trabalho do filho: lê, copia e verifica. Pura, para testes sem processo.
pub fn answer(original: &[u8]) -> Vec<u8> {
    let cancel = AtomicBool::new(false);
    let result = copy::rewrite_counting(original, &cancel).and_then(|(served, removed)| {
        if served.len() as u64 > MAX_SERVED_BYTES {
            return Err(Rejection::Uninspectable);
        }
        pdf::verify(&served, &cancel)?;
        Ok((served, removed))
    });
    let mut out = HEADER.to_vec();
    match result {
        Ok((served, removed)) => {
            out.extend_from_slice(
                format!(
                    "copia {} {} {}\n",
                    served.len(),
                    removed.markups,
                    removed.signatures
                )
                .as_bytes(),
            );
            out.extend_from_slice(&served);
        }
        Err(rejection) => {
            let reason = match rejection {
                Rejection::Encrypted => Rejection::Encrypted,
                _ => Rejection::Uninspectable,
            };
            out.extend_from_slice(format!("recusa {}\n", reason.as_str()).as_bytes());
        }
    }
    out
}

/// Ponto de entrada do binário filho. Lê a entrada padrão até o fim (no máximo o tamanho
/// de um envio), responde e devolve o código de saída.
pub fn child_main() -> i32 {
    let mut original = Vec::new();
    if std::io::stdin()
        .lock()
        .take(MAX_DOCUMENT_BYTES + 1)
        .read_to_end(&mut original)
        .is_err()
        || original.len() as u64 > MAX_DOCUMENT_BYTES
    {
        return 2;
    }
    let out = answer(&original);
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(&out)
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return 3;
    }
    0
}

/// Limites do sistema aplicados ao filho entre `fork` e `exec`.
mod limits {
    use super::Limits;
    use std::process::Command;

    fn set(resource: libc::__rlimit_resource_t, soft: u64, hard: u64) -> std::io::Result<()> {
        let limit = libc::rlimit {
            rlim_cur: soft,
            rlim_max: hard,
        };
        // SAFETY: `setrlimit` só lê a estrutura passada por referência válida durante a
        // chamada; é seguro para sinais assíncronos (POSIX), logo pode rodar entre `fork`
        // e `exec`. Nenhuma memória é alocada aqui.
        #[allow(unsafe_code)]
        let result = unsafe { libc::setrlimit(resource, &limit) };
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// Ajustes do processo filho. Roda depois de `fork`, antes de `exec`: só chamadas de
    /// sistema, sem alocação nem travas. Falha em qualquer limite impede o `exec`, e o pai
    /// recebe erro ao iniciar o filho.
    fn prepare(limits: Limits) -> std::io::Result<()> {
        set(libc::RLIMIT_AS, limits.address_space, limits.address_space)?;
        set(
            libc::RLIMIT_CPU,
            limits.cpu_seconds,
            limits.cpu_seconds.saturating_add(1),
        )?;
        // Nenhum arquivo gravado, nenhum despejo de memória, nenhum processo novo e só os
        // descritores necessários ao carregador e às três saídas padrão.
        set(libc::RLIMIT_FSIZE, 0, 0)?;
        set(libc::RLIMIT_CORE, 0, 0)?;
        set(libc::RLIMIT_NPROC, 0, 0)?;
        set(libc::RLIMIT_NOFILE, 16, 16)?;
        // SAFETY: chamadas de sistema sem ponteiros (argumentos inteiros), seguras para
        // sinais assíncronos. `close_range` fecha descritores herdados por engano (a
        // biblioteca padrão já abre tudo com `O_CLOEXEC`); em núcleos sem a chamada o erro
        // é ignorado. `prctl` mata o filho se o pai morrer e impede ganho de privilégio
        // por `exec` de programa com `setuid`.
        #[allow(unsafe_code)]
        unsafe {
            libc::syscall(libc::SYS_close_range, 3_u32, u32::MAX, 0_u32);
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
                || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub(super) fn apply(command: &mut Command, limits: Limits) {
        use std::os::unix::process::CommandExt;
        // SAFETY: o fechamento roda no processo filho entre `fork` e `exec`. Ele só usa
        // `prepare`, que faz chamadas de sistema seguras para sinais assíncronos sobre
        // valores copiados (`Limits` é `Copy`), sem alocar, sem travas e sem tocar estado
        // compartilhado com outras linhas do pai.
        #[allow(unsafe_code)]
        unsafe {
            command.pre_exec(move || prepare(limits));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canteiro_domain::documents::samples;

    #[test]
    fn answer_and_parse_agree() {
        let pdf = samples::pdf("protocolo");
        match parse(&answer(&pdf)) {
            Outcome::Copied(copy, removed) => {
                assert!(copy.starts_with(b"%PDF-1.7\n"));
                assert_eq!(removed, Removed::default());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse(&answer(&samples::pdf_encrypted())),
            Outcome::Refused(Rejection::Encrypted)
        );
        assert_eq!(
            parse(&answer(b"%PDF-1.7\nlixo\n%%EOF\n")),
            Outcome::Refused(Rejection::Uninspectable)
        );
    }

    #[test]
    fn truncated_or_foreign_answers_are_failures() {
        let full = answer(&samples::pdf("protocolo"));
        for broken in [
            &full[..full.len() - 1],
            &full[..HEADER.len()],
            b"canteiro-pdf-sandbox 2\ncopia 1 0 0\nx".as_slice(),
            b"canteiro-pdf-sandbox 1\ncopia 1\nx".as_slice(),
            b"canteiro-pdf-sandbox 1\ncopia 1 -1 0\nx".as_slice(),
            b"canteiro-pdf-sandbox 1\ncopia 0 0 0\n".as_slice(),
            b"canteiro-pdf-sandbox 1\nrecusa malware\n".as_slice(),
            b"canteiro-pdf-sandbox 1\nrecusa uninspectable\nresto".as_slice(),
            b"".as_slice(),
        ] {
            assert_eq!(parse(broken), Outcome::Failed(Failure::Protocol));
        }
    }
}
