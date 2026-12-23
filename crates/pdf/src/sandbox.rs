//! Processo filho limitado para ler o PDF enviado (revisões 010-fix3, B1 e B2,
//! 010-fix4, I2 a I4, e 010-fix5, I1, I2, I4 e m1 a m3).
//!
//! O leitor completo ([`lopdf`]) não tem limite total de memória nem é interrompível. Por
//! isso a leitura do original, a cópia ([`crate::copy`]) e a verificação da cópia rodam
//! num processo separado (`canteiro-pdf-sandbox`). A conferência da cópia
//! ([`crate::copy::conforms`]) roda num segundo processo, novo, com os mesmos limites: o
//! servidor não monta o documento da cópia na própria memória (revisão 010-fix5, I4). O
//! que vale para cada filho:
//!
//! - limites do sistema aplicados pelo pai antes de o programa começar (`setrlimit` entre
//!   `fork` e `exec`): espaço de endereçamento ([`Limits::address_space`]), processador
//!   ([`Limits::cpu_seconds`]), arquivos gravados (zero bytes), descritores abertos,
//!   processos novos (nenhum) e arquivo de despejo de memória (nenhum);
//! - servidor rodando como `root`: o filho troca para o usuário de serviço configurado
//!   ([`Identity`], padrão `nobody`, 65534) sem grupos adicionais e, quando o núcleo
//!   permite, ganha uma rede própria vazia (`unshare(CLONE_NEWNET)`; na conferência
//!   estrita, sem rede própria o servidor não inicia). Servidor com outro usuário: o
//!   filho fica com o mesmo usuário, e a barreira é o filtro abaixo;
//! - filtro de chamadas de sistema por lista de permissão (`seccomp`), instalado pelo
//!   próprio filho antes de ler a entrada ([`confine`]): só ler a entrada padrão, escrever
//!   nas saídas padrão, administrar a própria memória e terminar. Abrir arquivo (inclusive
//!   `/proc/<pai>/environ`), criar conexão, criar processo ou mudar permissões termina o
//!   filho na hora. Sem o filtro o filho não lê nada e termina com [`CONFINEMENT_EXIT`];
//! - ambiente vazio (`env_clear`), diretório de trabalho `/`, só entrada, saída e erro
//!   padrão abertos: o filho fecha todos os outros descritores herdados, de qualquer
//!   número, e confere a lista em `/proc/self/fd` antes do filtro;
//! - morte do filho se o pai morrer (`PR_SET_PDEATHSIG`, conferido contra a corrida com
//!   o `fork`), nenhum ganho de privilégio (`PR_SET_NO_NEW_PRIVS`), processo não
//!   inspecionável por outros processos do mesmo usuário (`PR_SET_DUMPABLE` 0) e
//!   preferência do limitador de memória do núcleo pelo filho (`oom_score_adj` 1000,
//!   gravado antes do `exec` e da troca de usuário, herdado pelo programa, informado pelo
//!   filho e exigido no modo estrito; o encerramento pelo sistema não conta contra o
//!   arquivo, ver [`Failure::Killed`]);
//! - prazo de relógio: passado o prazo o pai mata o filho (`kill` e `wait`), e a resposta
//!   maior que o permitido também mata o filho. A leitura da resposta tem prazo próprio:
//!   um processo que segure a saída aberta não prende o pai.
//!
//! Protocolo (versão [`PROTOCOL`]): o pai escreve os bytes do original na entrada padrão
//! e fecha. O filho responde com o cabeçalho ([`header`]: protocolo, versão do pacote e
//! identificador da compilação; resposta de outra compilação é recusada como
//! [`Failure::Version`]), a linha
//! `isolamento <usuário> <rede> <inspecionável> <oom_score_adj>` e então
//! `copia <tamanho> <marcações> <assinaturas>` seguida dos bytes da cópia, ou
//! `recusa <motivo>`. Marcações e assinaturas são as do original que a cópia não tem. O
//! filho que passa do próprio teto de memória termina com o código [`MEMORY_EXIT`]; o
//! que recebe recusa de memória do sistema abaixo do teto termina com
//! [`SYSTEM_MEMORY_EXIT`]. Qualquer outra resposta é falha. A cópia recebida é conferida
//! por um segundo filho, iniciado com o argumento `conferir`, que lê a cópia na entrada
//! e responde `conforme <tamanho>` ou `recusa uninspectable` com a mesma lista de
//! permissão e tipagem ([`crate::copy::conforms`]).
use crate::copy::{self, Removed};
use canteiro_domain::documents::{MAX_DOCUMENT_BYTES, MAX_SERVED_BYTES, Rejection, pdf};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Versão do protocolo entre pai e filho.
pub const PROTOCOL: u32 = 4;
/// Identificador da compilação (ver `build.rs`): igual no servidor e no filho
/// compilados das mesmas fontes.
pub const BUILD: &str = env!("CANTEIRO_PDF_BUILD");
/// Código de saída do filho quando a memória viva passaria do teto próprio
/// ([`HEAP_BYTES`]) ou quando o espaço de endereçamento que o pai impôs
/// ([`Limits::address_space`]) se esgotou: o arquivo exige mais do que qualquer PDF
/// aceito (revisão 010-fix6, I2).
pub const MEMORY_EXIT: i32 = 86;
/// Código de saída do filho que não conseguiu instalar o próprio isolamento.
pub const CONFINEMENT_EXIT: i32 = 87;
/// Código de saída do filho quando o sistema nega memória e o alocador prova que o
/// mapeado está bem abaixo do espaço de endereçamento imposto pelo pai (máquina sem
/// memória, contabilidade estrita): falha do servidor, não do arquivo (revisões 010-fix5,
/// I2, e 010-fix6, I2). Ver [`memory_exit_code`].
pub const SYSTEM_MEMORY_EXIT: i32 = 88;
/// Argumento do segundo filho, que só confere a cópia.
pub const CONFORM_ARG: &str = "conferir";
/// Nome do executável do filho, ao lado do executável do servidor.
pub const PROGRAM: &str = "canteiro-pdf-sandbox";
/// Memória alocada viva no filho no máximo (conferida pelo alocador do binário).
pub const HEAP_BYTES: usize = 768 * 1024 * 1024;
/// Espaço de endereçamento imposto ao filho (`RLIMIT_AS`), lido pelo próprio filho antes
/// do filtro; 0 quando ilimitado ou desconhecido.
static ADDRESS_LIMIT: AtomicU64 = AtomicU64::new(0);
/// Espaço de endereçamento do filho fora do alocador (programa, bibliotecas, pilha),
/// medido pelo próprio filho antes do filtro.
static OUTSIDE_ALLOCATOR: AtomicU64 = AtomicU64::new(0);

/// Código de saída quando o sistema devolve memória nula ao alocador do filho (revisão
/// 010-fix6, I2). `mapped` é o que o alocador tem mapeado (`mallinfo2`: área do heap
/// mais blocos mapeados à parte), `requested` o pedido negado, `outside` o espaço do
/// filho fora do alocador e `limit` o espaço de endereçamento imposto pelo pai. Só é
/// falha do servidor ([`SYSTEM_MEMORY_EXIT`]) quando o pedido cabia com pelo menos um
/// quarto do limite livre: nesse caso foi o sistema que negou. Perto do limite (inclusive
/// por fragmentação do heap causada pelo padrão de alocação do arquivo) é o limite
/// imposto pelo pai que se esgotou, e o arquivo é recusado ([`MEMORY_EXIT`]). Sem limite
/// conhecido, toda recusa é do sistema.
pub fn memory_exit_code(mapped: u64, requested: u64, outside: u64, limit: u64) -> i32 {
    if limit == 0 {
        return SYSTEM_MEMORY_EXIT;
    }
    let used = outside.saturating_add(mapped).saturating_add(requested);
    if used.saturating_add(limit / 4) <= limit {
        SYSTEM_MEMORY_EXIT
    } else {
        MEMORY_EXIT
    }
}

/// Chamado pelo alocador do filho quando o sistema devolve nulo: decide entre limite do
/// arquivo e falha do servidor ([`memory_exit_code`]) sem chamada de sistema nem alocação.
pub fn memory_denied(requested: usize) -> i32 {
    memory_exit_code(
        limits::allocator_mapped(),
        requested as u64,
        OUTSIDE_ALLOCATOR.load(Ordering::Relaxed),
        ADDRESS_LIMIT.load(Ordering::Relaxed),
    )
}

/// Resposta do filho no máximo: cópia completa e linhas do protocolo.
const MAX_ANSWER: usize = MAX_SERVED_BYTES as usize + 512;
/// Espera pelo fim da saída depois que o filho terminou.
const DRAIN: Duration = Duration::from_secs(2);

/// Primeira linha da resposta do filho: protocolo, versão do pacote e compilação.
pub fn header() -> Vec<u8> {
    format!(
        "canteiro-pdf-sandbox {PROTOCOL} {} {BUILD}\n",
        env!("CARGO_PKG_VERSION")
    )
    .into_bytes()
}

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

impl Limits {
    /// O que sobra para o segundo filho depois de `spent` de relógio no primeiro (revisão
    /// 010-fix6, m8): o processador de um filho de uma linha não passa do relógio, então o
    /// processador restante é pelo menos o limite menos o relógio gasto. Vazio quando não
    /// sobra ao menos 1 s de processador e de relógio: a inspeção venceu o prazo.
    pub fn remaining(self, spent: Duration) -> Option<Self> {
        let used = spent
            .as_secs()
            .saturating_add(u64::from(spent.subsec_nanos() > 0));
        let cpu_seconds = self.cpu_seconds.checked_sub(used).filter(|&c| c > 0)?;
        let wall = self
            .wall
            .checked_sub(spent)
            .filter(|w| *w >= Duration::from_secs(1))?;
        Some(Self {
            address_space: self.address_space,
            cpu_seconds,
            wall,
        })
    }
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

/// Usuário e grupo do filho quando o servidor roda como `root`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub uid: u32,
    pub gid: u32,
}

impl Default for Identity {
    /// `nobody`/`nogroup` das distribuições Linux comuns.
    fn default() -> Self {
        Self {
            uid: 65534,
            gid: 65534,
        }
    }
}

impl Identity {
    /// `uid:gid` numéricos, diferentes de zero.
    pub fn parse(text: &str) -> Option<Self> {
        let (uid, gid) = text.split_once(':')?;
        let (uid, gid) = (uid.parse::<u32>().ok()?, gid.parse::<u32>().ok()?);
        (uid != 0 && gid != 0).then_some(Self { uid, gid })
    }
}

/// Isolamento efetivo de uma execução, informado pelo filho e conferido pelo pai.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Isolation {
    /// Usuário com que o filho rodou.
    pub user: u32,
    /// O usuário do filho é diferente do usuário do servidor.
    pub other_user: bool,
    /// O filho teve rede própria, sem acesso à rede do servidor.
    pub own_network: bool,
    /// O filho podia ser inspecionado por outros processos do mesmo usuário
    /// (`PR_GET_DUMPABLE` diferente de 0). O leitor verdadeiro informa sempre falso.
    pub dumpable: bool,
    /// O filho é o primeiro alvo do limitador de memória do núcleo (`oom_score_adj` 1000
    /// lido pelo próprio filho; revisão 010-fix7, m1).
    pub memory_preferred: bool,
    /// Filtro de chamadas de sistema instalado (sem ele o filho não responde).
    pub filter: bool,
}

impl Isolation {
    /// Descrição para o registro de operação.
    pub fn describe(&self) -> String {
        format!(
            "usuário {}{}, {}, {}, {}, filtro de chamadas de sistema {}",
            self.user,
            if self.other_user {
                " (diferente do servidor)"
            } else {
                " (o mesmo do servidor)"
            },
            if self.own_network {
                "rede própria vazia"
            } else {
                "rede do servidor (bloqueada só pelo filtro)"
            },
            if self.dumpable {
                "inspecionável por outros processos do mesmo usuário"
            } else {
                "não inspecionável por outros processos"
            },
            if self.memory_preferred {
                "primeiro alvo do limitador de memória do núcleo"
            } else {
                "sem preferência no limitador de memória do núcleo"
            },
            if self.filter { "ativo" } else { "ausente" },
        )
    }
}

/// Por que o filho não deu resposta.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    /// Prazo de relógio ou de processador vencido: atribuído ao arquivo.
    Deadline,
    /// Pedido de cancelamento do chamador: o prazo externo da inspeção venceu. Os dois
    /// filhos juntos terminam dentro do próprio prazo ([`Limits::remaining`]), bem antes do
    /// prazo externo; se ele venceu, o tempo foi gasto pelo servidor (espera por linha,
    /// verificação estrutural, verificador de segurança, máquina carregada). Falha do
    /// servidor, com limite de voltas (revisão 010-fix6, m8, e 010-fix5, m4).
    Cancelled,
    /// O filho foi encerrado pelo filtro de chamadas de sistema (`SIGSYS`): o leitor
    /// tentou uma chamada fora da lista. Falha do leitor, com limite de voltas no
    /// servidor (revisão 010-fix5, I1).
    Filtered,
    /// O filho abortou (`SIGABRT`), por exemplo com a pilha esgotada. Falha do leitor,
    /// com limite de voltas.
    Aborted,
    /// O filho terminou com outro sinal ou código inesperado. Falha do servidor.
    Crashed,
    /// O filho recebeu `SIGKILL` sem pedido do pai: o limitador de memória do núcleo ou
    /// um operador. O prazo de processador termina o filho com `SIGXCPU`, e o prazo de
    /// relógio do pai não passa por aqui. Falha do servidor (revisão 010-fix5, I2).
    Killed,
    /// O sistema negou memória ao filho abaixo do teto próprio ([`SYSTEM_MEMORY_EXIT`]).
    /// Falha do servidor.
    SystemMemory,
    /// Resposta fora do protocolo, truncada ou grande demais. Falha do servidor.
    Protocol,
    /// O filho não pôde ser iniciado ou não instalou o isolamento. Falha do servidor.
    Unavailable,
    /// O filho é de outra compilação. Falha da instalação.
    Version,
}

impl Failure {
    /// Só o prazo dos próprios filhos é atribuído ao arquivo e conta tentativa (a memória
    /// acima do teto próprio é recusa imediata, [`Outcome::MemoryExceeded`]); o resto,
    /// inclusive o prazo externo ([`Failure::Cancelled`]), é falha do servidor ou do
    /// leitor, que não conta contra o arquivo e tem limite de voltas próprio no servidor
    /// (revisões 010-fix4, I3, 010-fix5, I1, I2 e m4, e 010-fix6, m8).
    pub fn counts_against_file(self) -> bool {
        matches!(self, Self::Deadline)
    }

    /// Motivo para a auditoria e o registro de operação.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Deadline => "inspeção não terminou no prazo",
            Self::Cancelled => {
                "inspeção interrompida: o servidor não concluiu o trabalho dele no prazo"
            }
            Self::Filtered => "leitor isolado de PDF encerrado pelo filtro de chamadas de sistema",
            Self::Aborted => "leitor isolado de PDF abortou (por exemplo, pilha esgotada)",
            Self::Crashed => "leitor isolado de PDF terminou de forma anormal",
            Self::Killed => {
                "leitor isolado de PDF encerrado pelo sistema (falta de memória na máquina ou operador)"
            }
            Self::SystemMemory => {
                "o sistema negou memória ao leitor isolado de PDF abaixo do limite próprio"
            }
            Self::Protocol => "leitor isolado de PDF respondeu fora do protocolo",
            Self::Unavailable => "leitor isolado de PDF indisponível no servidor",
            Self::Version => "leitor isolado de PDF de outra versão do servidor",
        }
    }
}

/// Resultado de uma execução do filho.
#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Cópia segura produzida e verificada pelo filho e conferida de novo pelo pai, e o
    /// que o original tinha e a cópia não tem.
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
    identity: Identity,
    /// Homologação e produção: com o servidor como root, cada resposta precisa vir de um
    /// filho com rede própria (revisão 010-fix6, m6).
    strict: bool,
    /// Limite de dados (`RLIMIT_DATA`) só para o ensaio de memória negada pelo sistema
    /// abaixo do espaço de endereçamento; vazio em uso normal.
    data: Option<u64>,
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
            identity: Identity::default(),
            strict: false,
            data: None,
        })
    }

    /// Executável `canteiro-pdf-sandbox` no mesmo diretório do executável atual.
    pub fn beside_current_executable() -> Result<Self, String> {
        let current = std::env::current_exe().map_err(|_| missing())?;
        let candidate = current.parent().ok_or_else(missing)?.join(PROGRAM);
        if candidate.is_file() {
            Self::new(candidate)
        } else {
            Err(missing())
        }
    }

    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    pub fn with_identity(mut self, identity: Identity) -> Self {
        self.identity = identity;
        self
    }

    /// Conferência estrita a cada execução (homologação e produção): com o servidor como
    /// root, resposta de filho sem rede própria é falha do servidor
    /// ([`Failure::Unavailable`]), não só na inicialização (revisão 010-fix6, m6).
    pub fn strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// Limite de dados do filho, só para testes: simula o sistema negando memória bem
    /// abaixo do espaço de endereçamento imposto.
    #[doc(hidden)]
    pub fn with_data_limit_for_tests(mut self, bytes: u64) -> Self {
        self.data = Some(bytes);
        self
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Confere a instalação e o isolamento efetivo com entradas fictícias conhecidas, nos
    /// dois modos do filho (cópia e conferência). `strict` (homologação e produção): o
    /// programa não pode ser gravável por grupo, por outros usuários nem pelo usuário do
    /// servidor, e o servidor como `root` precisa trocar o usuário do filho e dar a ele
    /// rede própria (revisão 010-fix5, m3). Em qualquer modo, o filho precisa ter ficado
    /// não inspecionável. Fora disso a falha de isolamento é devolvida como erro e o
    /// servidor não inicia; o isolamento obtido é devolvido para o registro.
    pub fn check(&self, strict: bool) -> Result<Isolation, String> {
        if strict {
            installation(&self.program)?;
            // Revisão 010-fix6 (m1): o `nobody` é compartilhado com outros serviços da
            // máquina; no modo estrito o leitor precisa de um usuário só dele.
            if limits::effective_root() && self.identity.uid == Identity::default().uid {
                return Err("O leitor isolado de PDF usaria o usuário nobody (65534), compartilhado com outros serviços. Em homologação e produção configure CANTEIRO_PDF_SANDBOX_USER com um usuário de serviço dedicado ao leitor, sem acesso ao armazenamento.".to_owned());
            }
        }
        let cancel = AtomicBool::new(false);
        let (outcome, isolation) = self.call(
            Mode::Copy,
            b"%PDF-1.7\nsonda do servidor\n%%EOF\n",
            &cancel,
            self.limits,
        );
        let (conformed, _) = self.call(Mode::Conform, b"%PDF-1.7\nsonda\n", &cancel, self.limits);
        let refused = matches!(outcome, Outcome::Refused(Rejection::Uninspectable))
            && matches!(conformed, Outcome::Refused(Rejection::Uninspectable));
        match isolation {
            Some(isolation) if refused => {
                let root = limits::effective_root();
                if strict && root && !isolation.other_user {
                    return Err("O leitor isolado de PDF rodou como root. Configure CANTEIRO_PDF_SANDBOX_USER com um usuário de serviço sem acesso ao armazenamento.".to_owned());
                }
                if strict && !isolation.memory_preferred {
                    return Err("O leitor isolado de PDF não ficou como primeiro alvo do limitador de memória do núcleo (oom_score_adj 1000). Confira se o programa é da mesma versão do servidor e se o contêiner permite gravar /proc/self/oom_score_adj.".to_owned());
                }
                if strict && root && !isolation.own_network {
                    return Err("O leitor isolado de PDF rodou na rede do servidor. Em homologação e produção o servidor como root precisa poder criar uma rede própria para o leitor (unshare com CLONE_NEWNET); confira as permissões do contêiner.".to_owned());
                }
                if isolation.dumpable {
                    return Err("O leitor isolado de PDF ficou inspecionável por outros processos do mesmo usuário. Confira se o programa é da mesma versão do servidor.".to_owned());
                }
                Ok(isolation)
            }
            _ => Err(format!(
                "O leitor isolado de PDF não respondeu como esperado ({}). Confira se {} é da mesma versão do servidor, se o usuário de serviço pode executá-lo e se o núcleo permite o filtro de chamadas de sistema.",
                match (outcome, conformed) {
                    (Outcome::Failed(failure), _) | (_, Outcome::Failed(failure)) => {
                        failure.reason()
                    }
                    _ => "resposta diferente da esperada",
                },
                self.program.display()
            )),
        }
    }

    /// Lê, copia e verifica o original no filho, e confere a cópia num segundo filho.
    /// Bloqueia até a resposta, o prazo ou o cancelamento; nunca deixa um filho vivo ao
    /// retornar.
    ///
    /// Os dois filhos dividem um único orçamento de processador e de relógio
    /// ([`Limits`]): o segundo recebe o que sobrou do primeiro (revisão 010-fix6, m8). A
    /// inspeção inteira custa no máximo o processador e o relógio de um filho.
    pub fn copy(&self, original: &[u8], cancel: &AtomicBool) -> Outcome {
        let started = Instant::now();
        let (outcome, isolation) = self.call(Mode::Copy, original, cancel, self.limits);
        let Outcome::Copied(copy, removed) = outcome else {
            return outcome;
        };
        if isolation.is_none() {
            return Outcome::Failed(Failure::Protocol);
        }
        let Some(remaining) = self.limits.remaining(started.elapsed()) else {
            return Outcome::Failed(Failure::Deadline);
        };
        self.conform_within(copy, removed, cancel, remaining)
    }

    /// Confere a cópia devolvida pelo primeiro filho num processo novo, com os mesmos
    /// limites (revisão 010-fix5, I4). A cópia não é confiável: um primeiro filho
    /// comprometido não alcança o segundo, que só recebe a cópia. O servidor guarda só os
    /// bytes da cópia e a resposta curta.
    pub fn conform(&self, copy: Vec<u8>, removed: Removed, cancel: &AtomicBool) -> Outcome {
        self.conform_within(copy, removed, cancel, self.limits)
    }

    fn conform_within(
        &self,
        copy: Vec<u8>,
        removed: Removed,
        cancel: &AtomicBool,
        limits: Limits,
    ) -> Outcome {
        match self.call(Mode::Conform, &copy, cancel, limits) {
            (Outcome::Copied(..), Some(_)) => Outcome::Copied(copy, removed),
            (Outcome::Copied(..), None) => Outcome::Failed(Failure::Protocol),
            (Outcome::Refused(_), _) => Outcome::Refused(Rejection::Uninspectable),
            (other, _) => other,
        }
    }

    /// Uma execução do filho no modo pedido. No modo de conferência, `Copied` sem bytes
    /// significa cópia conforme.
    fn call(
        &self,
        mode: Mode,
        input: &[u8],
        cancel: &AtomicBool,
        limits: Limits,
    ) -> (Outcome, Option<Isolation>) {
        let (status, answer) = match self.exchange_in(mode, input, cancel, limits) {
            Err(failure) => return (Outcome::Failed(failure), None),
            Ok(found) => found,
        };
        let (outcome, isolation) = interpret(status, answer, mode, input.len());
        let Some(isolation) = isolation else {
            return (outcome, None);
        };
        // Servidor como root: o filho precisa ter rodado com o usuário de serviço.
        if limits::effective_root() && isolation.user != self.identity.uid {
            return (Outcome::Failed(Failure::Unavailable), Some(isolation));
        }
        // Modo estrito como root: a rede própria é conferida em cada execução, não só na
        // inicialização (revisão 010-fix6, m6). Se o núcleo deixar de criar a rede (limite
        // de redes, contêiner reconfigurado), o filho não roda na rede do servidor.
        if self.strict && limits::effective_root() && !isolation.own_network {
            return (Outcome::Failed(Failure::Unavailable), Some(isolation));
        }
        // Revisão 010-fix7 (m1): no modo estrito a preferência do limitador de memória
        // também é conferida em cada execução.
        if self.strict && !isolation.memory_preferred {
            return (Outcome::Failed(Failure::Unavailable), Some(isolation));
        }
        (outcome, Some(isolation))
    }

    /// Execução crua: entrada, situação de saída e resposta (ausente quando passou do
    /// tamanho máximo ou não terminou depois do fim do filho). Pública para os testes dos
    /// limites do processo.
    #[doc(hidden)]
    pub fn exchange(
        &self,
        original: &[u8],
        cancel: &AtomicBool,
    ) -> Result<(ExitStatus, Option<Vec<u8>>), Failure> {
        self.exchange_in(Mode::Copy, original, cancel, self.limits)
    }

    fn exchange_in(
        &self,
        mode: Mode,
        original: &[u8],
        cancel: &AtomicBool,
        limits: Limits,
    ) -> Result<(ExitStatus, Option<Vec<u8>>), Failure> {
        let mut child = self.spawn(mode, limits).map_err(|_| Failure::Unavailable)?;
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
        let (sender, received) = std::sync::mpsc::channel();
        {
            let overflow = overflow.clone();
            std::thread::spawn(move || {
                let mut answer = Vec::new();
                let read = (&mut stdout)
                    .take(MAX_ANSWER as u64 + 1)
                    .read_to_end(&mut answer);
                let answer = if read.is_err() || answer.len() > MAX_ANSWER {
                    overflow.store(true, Ordering::Relaxed);
                    None
                } else {
                    Some(answer)
                };
                let _ = sender.send(answer);
            });
        }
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
            if started.elapsed() >= limits.wall {
                break Err(Failure::Deadline);
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        if status.is_err() {
            stop(&mut child);
        }
        let _ = writer.join();
        // A leitura termina com o fim da saída. Se outro processo herdou a saída e a
        // mantém aberta (revisão 010-fix4, m2), o pai não espera além do prazo: a linha
        // de leitura termina sozinha quando a saída fechar.
        let answer = match received.recv_timeout(DRAIN) {
            Ok(answer) => answer,
            Err(_) if status.is_ok() => return Err(Failure::Protocol),
            Err(_) => None,
        };
        // Saída acima do máximo é erro de formato mesmo quando o filho termina antes de o
        // laço ver o aviso (por exemplo, encerrado ao escrever num canal já fechado).
        if overflow.load(Ordering::Relaxed) && !matches!(status, Err(Failure::Cancelled)) {
            return Err(Failure::Protocol);
        }
        status.map(|status| (status, answer))
    }

    fn spawn(&self, mode: Mode, limits: Limits) -> std::io::Result<Child> {
        let mut command = Command::new(&self.program);
        if mode == Mode::Conform {
            command.arg(CONFORM_ARG);
        }
        command
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        limits::apply(&mut command, limits, self.identity, self.data);
        command.spawn()
    }
}

/// O que o filho faz: copiar o original ou conferir uma cópia.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Copy,
    Conform,
}

/// Programa não gravável por grupo, por outros usuários nem, fora de `root`, pelo usuário
/// do servidor (revisão 010-fix4, I4), e não legível por grupo nem por outros usuários
/// (permissão 0711, revisão 010-fix6, m1). Com o programa ilegível para o usuário do
/// filho, o núcleo já marca o processo como não inspecionável no `exec`
/// (`would_dump`): fecha a janela entre o `exec` e o `PR_SET_DUMPABLE` 0 do próprio
/// filho, em que outro processo do mesmo usuário poderia rastreá-lo.
fn installation(program: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(program).map_err(|_| missing())?;
    let writable_by_others = metadata.mode() & 0o022 != 0;
    let readable_by_others = metadata.mode() & 0o044 != 0;
    let owned_by_server = !limits::effective_root() && metadata.uid() == limits::effective_uid();
    if writable_by_others || readable_by_others || owned_by_server {
        return Err(format!(
            "O leitor isolado de PDF em {} pode ser lido ou alterado pelo usuário do servidor ou por outros usuários. Instale-o com dono root e permissão 0711.",
            program.display()
        ));
    }
    Ok(())
}

/// Filho compilado na hora para testes de outros pacotes (o executável de um pacote só é
/// compilado junto dos testes do próprio pacote). Compila uma vez por processo de teste,
/// no mesmo diretório de destino, e devolve o filho do diretório dos executáveis, um
/// nível acima de `deps/`.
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
        let current = std::env::current_exe().expect("executável de teste");
        let dir = current.parent().expect("diretório do executável de teste");
        let dir = if dir.ends_with("deps") {
            dir.parent().expect("diretório acima de deps")
        } else {
            dir
        };
        dir.join(PROGRAM)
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

fn interpret(
    status: ExitStatus,
    answer: Option<Vec<u8>>,
    mode: Mode,
    input: usize,
) -> (Outcome, Option<Isolation>) {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(0), _) => match answer {
            Some(answer) => match mode {
                Mode::Copy => parse_with_isolation(&answer),
                Mode::Conform => parse_conformance(&answer, input),
            },
            None => (Outcome::Failed(Failure::Protocol), None),
        },
        (Some(MEMORY_EXIT), _) => (Outcome::MemoryExceeded, None),
        (Some(SYSTEM_MEMORY_EXIT), _) => (Outcome::Failed(Failure::SystemMemory), None),
        (Some(CONFINEMENT_EXIT), _) => (Outcome::Failed(Failure::Unavailable), None),
        // Limite de processador: o limite brando manda SIGXCPU, cuja ação padrão termina
        // o filho (o filho não o trata).
        (None, Some(libc::SIGXCPU)) => (Outcome::Failed(Failure::Deadline), None),
        // SIGKILL sem pedido do pai (o prazo do pai não passa por aqui): limitador de
        // memória do núcleo ou operador (revisão 010-fix5, I2).
        (None, Some(libc::SIGKILL)) => (Outcome::Failed(Failure::Killed), None),
        (None, Some(libc::SIGSYS)) => (Outcome::Failed(Failure::Filtered), None),
        (None, Some(libc::SIGABRT)) => (Outcome::Failed(Failure::Aborted), None),
        _ => (Outcome::Failed(Failure::Crashed), None),
    }
}

/// Interpreta a resposta completa do filho.
pub fn parse(answer: &[u8]) -> Outcome {
    parse_with_isolation(answer).0
}

/// Cabeçalho e linha de isolamento; o resto é a linha do resultado e o corpo.
fn parse_head(answer: &[u8]) -> Result<(Isolation, &str, &[u8]), Outcome> {
    let protocol = || Outcome::Failed(Failure::Protocol);
    let Some(rest) = answer.strip_prefix(header().as_slice()) else {
        let version = answer.starts_with(b"canteiro-pdf-sandbox ");
        return Err(Outcome::Failed(if version {
            Failure::Version
        } else {
            Failure::Protocol
        }));
    };
    let mut lines = rest.splitn(3, |&b| b == b'\n');
    let (Some(first), Some(second), Some(body)) = (lines.next(), lines.next(), lines.next()) else {
        return Err(protocol());
    };
    let (Ok(first), Ok(second)) = (std::str::from_utf8(first), std::str::from_utf8(second)) else {
        return Err(protocol());
    };
    let isolation = match first.split(' ').collect::<Vec<_>>().as_slice() {
        ["isolamento", user, network, dumpable, oom] => match (
            user.parse::<u32>(),
            network.parse::<u64>(),
            dumpable.parse::<u8>(),
            oom.parse::<i16>(),
        ) {
            (Ok(user), Ok(network), Ok(dumpable @ (0 | 1)), Ok(oom @ -1000..=1000)) => Isolation {
                user,
                other_user: user != limits::effective_uid(),
                own_network: network != 0 && Some(network) != current_network(),
                dumpable: dumpable == 1,
                memory_preferred: oom == 1000,
                filter: true,
            },
            _ => return Err(protocol()),
        },
        _ => return Err(protocol()),
    };
    Ok((isolation, second, body))
}

fn parse_with_isolation(answer: &[u8]) -> (Outcome, Option<Isolation>) {
    let protocol = Outcome::Failed(Failure::Protocol);
    let (isolation, second, body) = match parse_head(answer) {
        Ok(found) => found,
        Err(outcome) => return (outcome, None),
    };
    let words: Vec<&str> = second.split(' ').collect();
    let outcome = match words.as_slice() {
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
                _ => protocol,
            }
        }
        ["recusa", reason] if body.is_empty() => match Rejection::parse(reason) {
            Some(rejection @ (Rejection::Encrypted | Rejection::Uninspectable)) => {
                Outcome::Refused(rejection)
            }
            _ => protocol,
        },
        _ => protocol,
    };
    (outcome, Some(isolation))
}

/// Resposta do segundo filho: `conforme <tamanho da cópia recebida>` ou recusa.
fn parse_conformance(answer: &[u8], input: usize) -> (Outcome, Option<Isolation>) {
    let (isolation, second, body) = match parse_head(answer) {
        Ok(found) => found,
        Err(outcome) => return (outcome, None),
    };
    let outcome = match second.split(' ').collect::<Vec<_>>().as_slice() {
        ["conforme", size] if body.is_empty() && size.parse::<usize>() == Ok(input) => {
            Outcome::Copied(Vec::new(), Removed::default())
        }
        ["recusa", "uninspectable"] if body.is_empty() => {
            Outcome::Refused(Rejection::Uninspectable)
        }
        _ => Outcome::Failed(Failure::Protocol),
    };
    (outcome, Some(isolation))
}

/// Inode da rede do processo atual (`/proc/self/ns/net`), quando legível.
fn current_network() -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self/ns/net").ok().map(|m| m.ino())
}

/// O que o filho informa sobre o próprio isolamento.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Report {
    pub user: u32,
    /// Inode da rede do filho; 0 quando desconhecido.
    pub network: u64,
    /// `PR_GET_DUMPABLE` depois do isolamento (o leitor verdadeiro informa 0).
    pub dumpable: bool,
    /// `oom_score_adj` lido pelo filho (o leitor verdadeiro informa 1000).
    pub oom: i16,
}

impl Report {
    fn line(&self) -> String {
        format!(
            "isolamento {} {} {} {}\n",
            self.user,
            self.network,
            u8::from(self.dumpable),
            self.oom
        )
    }
}

/// Trabalho do primeiro filho: lê, copia e verifica. Pura, para testes sem processo.
/// Uma falha inesperada da leitura (pânico) é recusa do arquivo, com a mesma mensagem
/// de arquivo fora do padrão. A conferência da cópia fica para o segundo filho
/// ([`answer_conformance`]), que não confia neste.
pub fn answer(original: &[u8], report: Report) -> Vec<u8> {
    let cancel = AtomicBool::new(false);
    let result = std::panic::catch_unwind(|| {
        copy::rewrite_counting(original, &cancel).and_then(|(served, removed)| {
            if served.len() as u64 > MAX_SERVED_BYTES {
                return Err(Rejection::Uninspectable);
            }
            pdf::verify(&served, &cancel)?;
            Ok((served, removed))
        })
    })
    .unwrap_or(Err(Rejection::Uninspectable));
    let mut out = header();
    out.extend_from_slice(report.line().as_bytes());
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

/// Trabalho do segundo filho: confere a cópia pela leitura estrita e pela mesma lista de
/// permissão e tipagem ([`copy::conforms`]). Pura, para testes sem processo.
pub fn answer_conformance(copy: &[u8], report: Report) -> Vec<u8> {
    let cancel = AtomicBool::new(false);
    let result = std::panic::catch_unwind(|| copy::conforms(copy, &cancel))
        .unwrap_or(Err(Rejection::Uninspectable));
    let mut out = header();
    out.extend_from_slice(report.line().as_bytes());
    match result {
        Ok(()) => out.extend_from_slice(format!("conforme {}\n", copy.len()).as_bytes()),
        Err(_) => out.extend_from_slice(b"recusa uninspectable\n"),
    }
    out
}

/// Isolamento instalado pelo próprio filho antes de ler a entrada: fecha todos os
/// descritores herdados e confere que só sobraram as três saídas padrão, lê a
/// preferência do limitador de memória do núcleo (gravada pelo pai antes do `exec`), deixa
/// de ser inspecionável por outros processos e instala o filtro de chamadas de sistema. Pública para o programa de teste
/// que confere o filtro.
pub fn confine() -> Result<Report, String> {
    use std::os::unix::fs::MetadataExt;
    limits::close_inherited()?;
    // Revisão 010-fix7 (m1): o valor é gravado pelo pai no `pre_exec`, antes da troca de
    // usuário. Com o programa 0711, o filho já nasce não inspecionável e os arquivos de
    // `/proc/self` passam ao root: o filho não consegue mais gravá-lo, só ler.
    let oom = std::fs::read_to_string("/proc/self/oom_score_adj")
        .ok()
        .and_then(|v| v.trim().parse::<i16>().ok())
        .unwrap_or(0);
    let dumpable = limits::not_dumpable()?;
    let report = Report {
        user: limits::effective_uid(),
        network: std::fs::metadata("/proc/self/ns/net").map_or(0, |m| m.ino()),
        dumpable,
        oom,
    };
    filter::install()?;
    Ok(report)
}

/// Ponto de entrada do binário filho. Lê o modo no argumento (antes do isolamento),
/// instala o isolamento, lê a entrada padrão até o fim (no máximo o tamanho de um envio,
/// ou de uma cópia no modo de conferência), responde e devolve o código de saída.
pub fn child_main() -> i32 {
    // Pânico não escreve nada: o erro padrão é descartado e a resposta é recusa.
    std::panic::set_hook(Box::new(|_| {}));
    let conform = std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(CONFORM_ARG));
    // Antes do filtro, que impede `getrlimit` e a leitura de `/proc`: o limite imposto
    // pelo pai e o espaço fora do alocador, para a decisão de [`memory_denied`].
    let (limit, outside) = limits::address_space();
    ADDRESS_LIMIT.store(limit, Ordering::Relaxed);
    OUTSIDE_ALLOCATOR.store(outside, Ordering::Relaxed);
    let Ok(report) = confine() else {
        return CONFINEMENT_EXIT;
    };
    let maximum = if conform {
        MAX_SERVED_BYTES
    } else {
        MAX_DOCUMENT_BYTES
    };
    let mut input = Vec::new();
    if std::io::stdin()
        .lock()
        .take(maximum + 1)
        .read_to_end(&mut input)
        .is_err()
        || input.len() as u64 > maximum
    {
        return 2;
    }
    let out = if conform {
        answer_conformance(&input, report)
    } else {
        answer(&input, report)
    };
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

/// Filtro de chamadas de sistema por lista de permissão (revisão 010-fix4, I2). Chamada
/// fora da lista termina o processo (`SIGSYS`).
mod filter {
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
        SeccompRule, TargetArch,
    };
    use std::collections::BTreeMap;

    #[cfg(target_arch = "x86_64")]
    const ARCH: Option<TargetArch> = Some(TargetArch::x86_64);
    #[cfg(target_arch = "aarch64")]
    const ARCH: Option<TargetArch> = Some(TargetArch::aarch64);
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const ARCH: Option<TargetArch> = None;

    fn on_descriptors(fds: &[u64]) -> Result<Vec<SeccompRule>, seccompiler::BackendError> {
        fds.iter()
            .map(|&fd| {
                SeccompRule::new(vec![SeccompCondition::new(
                    0,
                    SeccompCmpArgLen::Dword,
                    SeccompCmpOp::Eq,
                    fd,
                )?])
            })
            .collect()
    }

    /// Chamadas permitidas depois do filtro: ler a entrada padrão, escrever nas saídas
    /// padrão, memória (`mmap`, `munmap`, `mremap`, `brk`, `madvise`), espera de travas
    /// internas (`futex`), sinais do próprio processo, relógio, números aleatórios das
    /// tabelas internas e término. `tgkill` só com `SIGABRT` para o próprio processo
    /// (com `getpid` e `gettid`, que o `abort` da biblioteca C usa): pilha esgotada e
    /// `abort` aparecem como `SIGABRT`, distintos do filtro (revisão 010-fix5, I1). Nada
    /// que abra arquivo, crie conexão ou processo.
    fn program() -> Result<BpfProgram, String> {
        let arch = ARCH.ok_or("arquitetura sem filtro de chamadas de sistema")?;
        let error = |e: seccompiler::BackendError| e.to_string();
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
        rules.insert(libc::SYS_read, on_descriptors(&[0]).map_err(error)?);
        rules.insert(libc::SYS_write, on_descriptors(&[1, 2]).map_err(error)?);
        let pid = u64::from(std::process::id());
        rules.insert(
            libc::SYS_tgkill,
            vec![
                SeccompRule::new(vec![
                    SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, pid)
                        .map_err(error)?,
                    SeccompCondition::new(
                        2,
                        SeccompCmpArgLen::Dword,
                        SeccompCmpOp::Eq,
                        libc::SIGABRT as u64,
                    )
                    .map_err(error)?,
                ])
                .map_err(error)?,
            ],
        );
        rules.insert(libc::SYS_getpid, Vec::new());
        rules.insert(libc::SYS_gettid, Vec::new());
        for call in [
            libc::SYS_mmap,
            libc::SYS_munmap,
            libc::SYS_mremap,
            libc::SYS_brk,
            libc::SYS_madvise,
            libc::SYS_futex,
            libc::SYS_sigaltstack,
            libc::SYS_rt_sigreturn,
            libc::SYS_rt_sigprocmask,
            libc::SYS_clock_gettime,
            libc::SYS_getrandom,
            libc::SYS_sched_yield,
            libc::SYS_exit,
            libc::SYS_exit_group,
        ] {
            rules.insert(call, Vec::new());
        }
        let filter = SeccompFilter::new(
            rules,
            SeccompAction::KillProcess,
            SeccompAction::Allow,
            arch,
        )
        .map_err(error)?;
        filter.try_into().map_err(error)
    }

    /// Instala o filtro na linha atual (o filho tem uma só). `seccompiler` liga
    /// `PR_SET_NO_NEW_PRIVS` antes, como o núcleo exige.
    pub(super) fn install() -> Result<(), String> {
        let program = program()?;
        seccompiler::apply_filter(&program).map_err(|e| e.to_string())
    }
}

/// Limites do sistema aplicados ao filho entre `fork` e `exec`, e chamadas de sistema
/// sem equivalente na biblioteca padrão.
mod limits {
    use super::{Identity, Limits};
    use std::process::Command;

    /// O servidor roda como `root`.
    pub(super) fn effective_root() -> bool {
        effective_uid() == 0
    }

    pub(super) fn effective_uid() -> u32 {
        // SAFETY: `geteuid` não recebe argumentos, não falha e não toca memória.
        #[allow(unsafe_code)]
        unsafe {
            libc::geteuid()
        }
    }

    /// Fecha todos os descritores herdados acima das três saídas padrão, de qualquer
    /// número, no próprio filho depois do `exec` (o canal de erro do `exec` da biblioteca
    /// padrão já foi fechado pelo `O_CLOEXEC`), e confere em `/proc/self/fd` que só
    /// sobraram as saídas padrão (revisão 010-fix5, m2). `RLIMIT_NOFILE` limita só novas
    /// aberturas, não descritores já herdados com número alto.
    pub(super) fn close_inherited() -> Result<(), String> {
        // SAFETY: `close_range` só recebe inteiros; fecha descritores do próprio processo,
        // que ainda não abriu nenhum arquivo. Núcleo anterior ao 5.9 devolve erro.
        #[allow(unsafe_code)]
        let ranged = unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) } == 0;
        let open = |listing: std::fs::ReadDir| -> Vec<i32> {
            listing
                .flatten()
                .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
                .filter(|&fd| fd > 2)
                .collect()
        };
        if !ranged {
            let listed = std::fs::read_dir("/proc/self/fd")
                .map(open)
                .map_err(|_| "descritores herdados não puderam ser fechados".to_owned())?;
            for fd in listed {
                // SAFETY: `close` de um inteiro; o descritor da própria listagem já foi
                // fechado e devolve `EBADF`.
                #[allow(unsafe_code)]
                unsafe {
                    libc::close(fd);
                }
            }
        }
        // A listagem abre um descritor próprio, que aparece nela.
        match std::fs::read_dir("/proc/self/fd").map(open) {
            Ok(left) if left.len() <= 1 => Ok(()),
            Ok(_) => Err("descritor herdado continua aberto".to_owned()),
            Err(_) if ranged => Ok(()),
            Err(_) => Err("descritores herdados não puderam ser conferidos".to_owned()),
        }
    }

    /// Memória mapeada pelo alocador da biblioteca C (`mallinfo2`: área do heap, inclusive
    /// buracos e blocos livres, mais blocos mapeados à parte). Sem chamada de sistema nem
    /// alocação: pode rodar dentro do alocador, depois do filtro.
    pub(super) fn allocator_mapped() -> u64 {
        // SAFETY: `mallinfo2` só lê as estatísticas das áreas do alocador, sob a trava
        // de cada área (nenhuma está presa quando o pedido de memória já voltou nulo), e
        // devolve uma estrutura por valor.
        #[allow(unsafe_code)]
        let info = unsafe { libc::mallinfo2() };
        (info.arena as u64).saturating_add(info.hblkhd as u64)
    }

    /// Espaço de endereçamento imposto pelo pai (`RLIMIT_AS`, 0 se ilimitado) e o espaço
    /// do processo fora do alocador (`VmSize` menos o mapeado pelo alocador). Lido pelo
    /// filho antes do filtro.
    pub(super) fn address_space() -> (u64, u64) {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `getrlimit` só escreve na estrutura passada por referência válida.
        #[allow(unsafe_code)]
        let read = unsafe { libc::getrlimit(libc::RLIMIT_AS, &mut limit) } == 0;
        let limit = if read && limit.rlim_cur != libc::RLIM_INFINITY {
            limit.rlim_cur
        } else {
            0
        };
        let size = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find_map(|line| line.strip_prefix("VmSize:"))
                    .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            })
            .map_or(0, |kib| kib.saturating_mul(1024));
        (limit, size.saturating_sub(allocator_mapped()))
    }

    /// Deixa o processo não inspecionável (`PR_SET_DUMPABLE` 0): outro processo do mesmo
    /// usuário de serviço não lê nem altera a memória do filho por `/proc/<pid>/mem` ou
    /// `ptrace` (revisão 010-fix5, m1). Devolve o estado lido depois.
    pub(super) fn not_dumpable() -> Result<bool, String> {
        // SAFETY: `prctl` com argumentos inteiros, sem ponteiros.
        #[allow(unsafe_code)]
        let (set, now) = unsafe {
            (
                libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0),
                libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0),
            )
        };
        if set != 0 || now < 0 {
            return Err("o processo não pôde deixar de ser inspecionável".to_owned());
        }
        Ok(now != 0)
    }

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

    fn check(result: libc::c_long) -> std::io::Result<()> {
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// Ajustes do processo filho. Roda depois de `fork`, antes de `exec`: só chamadas de
    /// sistema, sem alocação nem travas. Falha em qualquer passo impede o `exec`, e o pai
    /// recebe erro ao iniciar o filho (nenhum descritor é fechado aqui: o canal de erro do
    /// `exec` continua aberto até o `exec`).
    fn prepare(
        limits: Limits,
        identity: Identity,
        data: Option<u64>,
        parent: u32,
        root: bool,
    ) -> std::io::Result<()> {
        // Revisão 010-fix7 (m1): preferência do limitador de memória do núcleo pelo filho,
        // gravada antes da troca de usuário e do `exec` (o valor é herdado pelo programa).
        // Aumentar o próprio valor não exige privilégio. Falha aqui não impede o `exec`: o
        // filho informa o valor lido e o modo estrito recusa sem 1000.
        // SAFETY: `open`, `write` e `close` com caminho e dados estáticos terminados em
        // nulo, seguros para sinais assíncronos, sem alocação.
        #[allow(unsafe_code)]
        unsafe {
            let fd = libc::open(
                c"/proc/self/oom_score_adj".as_ptr(),
                libc::O_WRONLY | libc::O_CLOEXEC,
            );
            if fd >= 0 {
                let _ = libc::write(fd, b"1000".as_ptr().cast(), 4);
                libc::close(fd);
            }
        }
        set(libc::RLIMIT_AS, limits.address_space, limits.address_space)?;
        if let Some(data) = data {
            set(libc::RLIMIT_DATA, data, data)?;
        }
        set(
            libc::RLIMIT_CPU,
            limits.cpu_seconds,
            limits.cpu_seconds.saturating_add(1),
        )?;
        // Nenhum arquivo gravado, nenhum despejo de memória e só os descritores
        // necessários ao carregador e às três saídas padrão.
        set(libc::RLIMIT_FSIZE, 0, 0)?;
        set(libc::RLIMIT_CORE, 0, 0)?;
        set(libc::RLIMIT_NOFILE, 16, 16)?;
        if root {
            // SAFETY: chamadas de sistema diretas, só com inteiros e ponteiro nulo, seguras
            // para sinais assíncronos. Chamadas diretas (e não as funções da biblioteca C,
            // que sincronizam todas as linhas do processo) valem só para esta linha, a
            // única do filho. Rede própria quando o núcleo permite; grupos adicionais
            // removidos; grupo e usuário trocados de vez (real, efetivo e salvo).
            #[allow(unsafe_code)]
            unsafe {
                let _ = libc::syscall(libc::SYS_unshare, libc::CLONE_NEWNET);
                check(libc::syscall(
                    libc::SYS_setgroups,
                    0,
                    std::ptr::null::<libc::gid_t>(),
                ))?;
                check(libc::syscall(
                    libc::SYS_setresgid,
                    identity.gid,
                    identity.gid,
                    identity.gid,
                ))?;
                check(libc::syscall(
                    libc::SYS_setresuid,
                    identity.uid,
                    identity.uid,
                    identity.uid,
                ))?;
            }
        }
        // Depois da troca de usuário: com o limite já zerado na troca, o `exec` falharia
        // (o núcleo marca o processo acima do limite de processos do novo usuário).
        set(libc::RLIMIT_NPROC, 0, 0)?;
        // SAFETY: chamadas de sistema sem ponteiros (argumentos inteiros), seguras para
        // sinais assíncronos. A morte junto com o pai é pedida depois da troca de usuário
        // (a troca apaga o pedido) e conferida contra a corrida: se o pai já morreu entre o
        // `fork` e aqui, o filho não segue. `PR_SET_NO_NEW_PRIVS` impede ganho de
        // privilégio por `exec` de programa com `setuid`.
        #[allow(unsafe_code)]
        unsafe {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if u32::try_from(libc::getppid()).ok() != Some(parent) {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub(super) fn apply(
        command: &mut Command,
        limits: Limits,
        identity: Identity,
        data: Option<u64>,
    ) {
        use std::os::unix::process::CommandExt;
        let parent = std::process::id();
        let root = effective_root();
        // SAFETY: o fechamento roda no processo filho entre `fork` e `exec`. Ele só usa
        // `prepare`, que faz chamadas de sistema seguras para sinais assíncronos sobre
        // valores copiados (`Limits`, `Identity`, `u32` e `bool` são `Copy`), sem alocar,
        // sem travas e sem tocar estado compartilhado com outras linhas do pai.
        #[allow(unsafe_code)]
        unsafe {
            command.pre_exec(move || prepare(limits, identity, data, parent, root));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canteiro_domain::documents::samples;

    fn line(extra: &str) -> Vec<u8> {
        let mut out = header();
        out.extend_from_slice(b"isolamento 65534 1 0 1000\n");
        out.extend_from_slice(extra.as_bytes());
        out
    }

    #[test]
    fn answer_and_parse_agree() {
        let pdf = samples::pdf("protocolo");
        match parse(&answer(&pdf, Report::default())) {
            Outcome::Copied(copy, removed) => {
                assert!(copy.starts_with(b"%PDF-1.7\n"));
                assert_eq!(removed, Removed::default());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse(&answer(&samples::pdf_encrypted(), Report::default())),
            Outcome::Refused(Rejection::Encrypted)
        );
        assert_eq!(
            parse(&answer(b"%PDF-1.7\nlixo\n%%EOF\n", Report::default())),
            Outcome::Refused(Rejection::Uninspectable)
        );
        let (_, isolation) = parse_with_isolation(&answer(
            b"x",
            Report {
                user: 65534,
                network: 7,
                dumpable: false,
                oom: 1000,
            },
        ));
        assert_eq!(
            isolation.map(|i| (i.user, i.filter, i.dumpable, i.memory_preferred)),
            Some((65534, true, false, true))
        );
    }

    /// Revisão 010-fix5 (I4): a conferência roda no segundo filho; a resposta precisa
    /// citar o tamanho da cópia recebida.
    #[test]
    fn conformance_answer_and_parse_agree() {
        let copy = copy::rewrite(&samples::pdf("conferida"), &AtomicBool::new(false)).unwrap();
        let ok = answer_conformance(&copy, Report::default());
        assert!(matches!(
            parse_conformance(&ok, copy.len()),
            (Outcome::Copied(ref bytes, _), Some(_)) if bytes.is_empty()
        ));
        assert_eq!(
            parse_conformance(&ok, copy.len() + 1).0,
            Outcome::Failed(Failure::Protocol)
        );
        let mut forged = copy.clone();
        forged.extend_from_slice(b"% sobra\n");
        assert_eq!(
            parse_conformance(
                &answer_conformance(&forged, Report::default()),
                forged.len()
            )
            .0,
            Outcome::Refused(Rejection::Uninspectable)
        );
        // Resposta de cópia no lugar de conferência é erro de protocolo.
        assert_eq!(
            parse_conformance(&answer(&samples::pdf("x"), Report::default()), copy.len()).0,
            Outcome::Failed(Failure::Protocol)
        );
    }

    /// Revisão 010-fix5 (I1 e I2): sinais e códigos de saída do filho. Só o prazo e o
    /// teto próprio de memória são atribuídos ao arquivo; `SIGKILL` sem pedido do pai e
    /// recusa de memória do sistema são falha do servidor; filtro e `abort` são
    /// distinguidos.
    #[test]
    fn exit_statuses_are_attributed_to_the_right_cause() {
        use std::os::unix::process::ExitStatusExt;
        let signal = |n: i32| ExitStatus::from_raw(n);
        let code = |n: i32| ExitStatus::from_raw(n << 8);
        let cases = [
            (code(MEMORY_EXIT), Outcome::MemoryExceeded),
            (
                code(SYSTEM_MEMORY_EXIT),
                Outcome::Failed(Failure::SystemMemory),
            ),
            (
                code(CONFINEMENT_EXIT),
                Outcome::Failed(Failure::Unavailable),
            ),
            (code(1), Outcome::Failed(Failure::Crashed)),
            (signal(libc::SIGXCPU), Outcome::Failed(Failure::Deadline)),
            (signal(libc::SIGKILL), Outcome::Failed(Failure::Killed)),
            (signal(libc::SIGSYS), Outcome::Failed(Failure::Filtered)),
            (signal(libc::SIGABRT), Outcome::Failed(Failure::Aborted)),
            (signal(libc::SIGSEGV), Outcome::Failed(Failure::Crashed)),
        ];
        for (status, expected) in cases {
            assert_eq!(
                interpret(status, None, Mode::Copy, 0).0,
                expected,
                "{status:?}"
            );
        }
        for failure in [Failure::Killed, Failure::SystemMemory] {
            assert!(!failure.counts_against_file());
        }
    }

    #[test]
    fn truncated_or_foreign_answers_are_failures() {
        let full = answer(&samples::pdf("protocolo"), Report::default());
        for broken in [
            full[..full.len() - 1].to_vec(),
            full[..header().len()].to_vec(),
            line("copia 1\nx"),
            line("copia 1 -1 0\nx"),
            line("copia 0 0 0\n"),
            line("recusa malware\n"),
            line("recusa uninspectable\nresto"),
            [header(), b"copia 1 0 0\nx".to_vec()].concat(),
            [
                header(),
                b"isolamento x 1 0\nrecusa uninspectable\n".to_vec(),
            ]
            .concat(),
            [header(), b"isolamento 1 1\nrecusa uninspectable\n".to_vec()].concat(),
            [
                header(),
                b"isolamento 1 1 2 1000\nrecusa uninspectable\n".to_vec(),
            ]
            .concat(),
            [
                header(),
                b"isolamento 1 1 0\nrecusa uninspectable\n".to_vec(),
            ]
            .concat(),
            [
                header(),
                b"isolamento 1 1 0 1001\nrecusa uninspectable\n".to_vec(),
            ]
            .concat(),
            Vec::new(),
        ] {
            assert_eq!(parse(&broken), Outcome::Failed(Failure::Protocol));
        }
        // Outra versão do protocolo ou outra compilação do programa.
        for other in [
            b"canteiro-pdf-sandbox 1\ncopia 1 0 0\nx".to_vec(),
            format!("canteiro-pdf-sandbox {PROTOCOL} {} 0000000000000000\nisolamento 1 1\nrecusa uninspectable\n", env!("CARGO_PKG_VERSION")).into_bytes(),
        ] {
            assert_eq!(parse(&other), Outcome::Failed(Failure::Version));
        }
    }

    /// Revisão 010-fix6 (I2): memória nula do sistema só é falha do servidor quando o
    /// mapeado mais o pedido deixam pelo menos um quarto do limite imposto livre.
    #[test]
    fn memory_denial_is_attributed_by_what_the_allocator_mapped() {
        const MIB: u64 = 1024 * 1024;
        let limit = 1536 * MIB;
        // Bem abaixo do limite: o sistema negou.
        assert_eq!(
            memory_exit_code(200 * MIB, 64 * MIB, 20 * MIB, limit),
            SYSTEM_MEMORY_EXIT
        );
        // Exatamente no limiar de três quartos: ainda do sistema.
        assert_eq!(
            memory_exit_code(1100 * MIB, 32 * MIB, 20 * MIB, limit),
            SYSTEM_MEMORY_EXIT
        );
        // Acima de três quartos (heap fragmentado, pedido grande): o limite do arquivo.
        assert_eq!(
            memory_exit_code(1100 * MIB, 33 * MIB, 20 * MIB, limit),
            MEMORY_EXIT
        );
        assert_eq!(
            memory_exit_code(1400 * MIB, 200 * MIB, 20 * MIB, limit),
            MEMORY_EXIT
        );
        // Limite de 160 MiB imposto pelo pai: um pedido de 64 MiB com 60 MiB mapeados
        // passa de três quartos.
        assert_eq!(
            memory_exit_code(60 * MIB, 64 * MIB, 8 * MIB, 160 * MIB),
            MEMORY_EXIT
        );
        // Sem limite conhecido, toda recusa é do sistema.
        assert_eq!(memory_exit_code(u64::MAX, 1, 0, 0), SYSTEM_MEMORY_EXIT);
    }

    /// Revisão 010-fix6 (m8): o segundo filho recebe só o que sobrou.
    #[test]
    fn second_child_gets_what_the_first_left() {
        let limits = Limits::default();
        let left = limits.remaining(Duration::from_millis(7_200)).unwrap();
        assert_eq!(left.cpu_seconds, 12);
        assert_eq!(left.wall, Duration::from_millis(17_800));
        assert_eq!(left.address_space, limits.address_space);
        assert_eq!(
            limits
                .remaining(Duration::from_secs(19))
                .map(|l| l.cpu_seconds),
            Some(1)
        );
        assert_eq!(limits.remaining(Duration::from_millis(19_001)), None);
        let short = Limits {
            wall: Duration::from_secs(3),
            ..limits
        };
        assert_eq!(short.remaining(Duration::from_millis(2_500)), None);
    }

    #[test]
    fn identity_accepts_only_numeric_non_root_pairs() {
        assert_eq!(Identity::parse("65534:65534"), Some(Identity::default()));
        assert_eq!(
            Identity::parse("1001:1002").map(|i| (i.uid, i.gid)),
            Some((1001, 1002))
        );
        for bad in ["0:0", "1000:0", "nobody", "1000", "1000:x", ""] {
            assert_eq!(Identity::parse(bad), None, "{bad}");
        }
    }

    /// Revisão 010-fix6 (m8 e m4 de 010-fix5): o prazo externo (`Cancelled`) mede tempo
    /// do servidor e não conta contra o arquivo; só o prazo dos próprios filhos conta.
    #[test]
    fn only_deadline_counts_against_the_file() {
        assert!(Failure::Deadline.counts_against_file());
        for failure in [
            Failure::Cancelled,
            Failure::Filtered,
            Failure::Aborted,
            Failure::Crashed,
            Failure::Killed,
            Failure::SystemMemory,
            Failure::Protocol,
            Failure::Unavailable,
            Failure::Version,
        ] {
            assert!(!failure.counts_against_file(), "{failure:?}");
            assert_ne!(failure.reason(), Failure::Deadline.reason());
        }
    }
}
