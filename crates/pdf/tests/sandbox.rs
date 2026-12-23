//! Processo filho limitado (revisão 010-fix3, B1 e B2): arquivos hostis à leitura do
//! `lopdf` terminam rápido, com recusa ou falha controlada, sem afetar o processo pai.
//! Todos os arquivos são fictícios, montados em memória.
use canteiro_domain::documents::{Rejection, samples};
use canteiro_pdf::sandbox::{Failure, Limits, Outcome, Sandbox};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// Testes que montam arquivos grandes não correm juntos: o pico de memória do pai é
/// medido sem a montagem dos arquivos dos outros testes.
static HEAVY: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn sandbox() -> Sandbox {
    Sandbox::new(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox")).unwrap()
}

/// Diretório de trabalho do teste que o usuário de serviço do filho consegue atravessar
/// (o filho troca de usuário quando o teste roda como root).
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sandbox-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

/// Programa de teste executável pelo usuário de serviço do filho.
fn script(dir: &std::path::Path, name: &str, body: &str) -> Sandbox {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    Sandbox::new(path).unwrap()
}

fn root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(2) == Some("0"))
}

/// Cabeçalho e linha de isolamento como o filho verdadeiro escreve, para respostas
/// forjadas pelos programas de teste.
fn printf_header() -> String {
    let header = String::from_utf8(canteiro_pdf::sandbox::header()).unwrap();
    format!(
        "{}isolamento 65534 1 0 1000\\n",
        header.replace('\n', "\\n")
    )
}

/// Pico de memória residente do processo pai, em KiB.
fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap()
}

/// Fluxo de objetos com `pairs` pares no índice, todos no deslocamento 0, e no
/// deslocamento 0 uma lista com `ints` inteiros (fechada ou não). Compacta para poucos
/// KiB. Revisão 010-fix3, B1: o `lopdf` lê todos os pares, sem conferir `/N` nem
/// deslocamentos repetidos, e monta a lista inteira a cada par.
pub fn object_stream_bomb(pairs: usize, ints: usize, closed: bool) -> Vec<u8> {
    let mut index = String::new();
    for n in 0..pairs {
        index.push_str(&format!("{} 0 ", 100_000 + n));
    }
    let mut body = index.clone().into_bytes();
    body.push(b'[');
    body.extend(std::iter::repeat_n(b"0 ".as_slice(), ints).flatten());
    if closed {
        body.push(b']');
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&body, 9);
    let mut objects = samples::page_objects_for_tests();
    objects.push(samples::stream_object(
        &format!(
            "/Type /ObjStm /N 1 /First {} /Filter /FlateDecode",
            index.len()
        ),
        &compressed,
    ));
    samples::pdf_from(&objects, "")
}

/// Um único objeto com uma lista enorme de inteiros, sem compactação.
fn huge_array(ints: usize) -> Vec<u8> {
    let mut objects = samples::page_objects_for_tests();
    let mut list = b"[".to_vec();
    list.extend(std::iter::repeat_n(b"0 ".as_slice(), ints).flatten());
    list.push(b']');
    objects.push(list);
    samples::pdf_from(&objects, "")
}

#[test]
fn ordinary_files_are_copied_and_refusals_come_back() {
    let sandbox = sandbox();
    let free = AtomicBool::new(false);
    match sandbox.copy(&samples::pdf("Documento ficticio"), &free) {
        Outcome::Copied(copy, _) => assert!(copy.starts_with(b"%PDF-1.7\n1 0 obj\n")),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        sandbox.copy(&samples::pdf_encrypted(), &free),
        Outcome::Refused(Rejection::Encrypted)
    );
    assert_eq!(
        sandbox.copy(b"%PDF-1.7\n)))(((<<\n%%EOF\n", &free),
        Outcome::Refused(Rejection::Uninspectable)
    );
}

#[test]
fn memory_bombs_are_refused_quickly_without_touching_the_parent() {
    let sandbox = sandbox();
    let free = AtomicBool::new(false);
    let _heavy = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let files = [
        (
            "fluxo de objetos: 64 pares no deslocamento 0, lista de 30 milhões de inteiros",
            object_stream_bomb(64, 30_000_000, true),
        ),
        (
            "objeto direto: lista de 12 milhões de inteiros",
            huge_array(12_000_000),
        ),
    ];
    // Medido depois de montar os arquivos: só a leitura conta.
    let before = peak_kib();
    for (label, bytes) in files {
        let started = Instant::now();
        let outcome = sandbox.copy(&bytes, &free);
        let elapsed = started.elapsed();
        println!(
            "{label} ({} bytes): {outcome:?} em {elapsed:?}",
            bytes.len()
        );
        assert_eq!(outcome, Outcome::MemoryExceeded, "{label}");
        assert!(elapsed < Duration::from_secs(20), "{label}: {elapsed:?}");
    }
    let growth = peak_kib().saturating_sub(before);
    println!("pico de memória do processo pai cresceu {growth} KiB");
    // O pai guarda só uma cópia do arquivo (até 25 MiB) e a resposta.
    assert!(growth < 64 * 1024, "{growth} KiB");
}

#[test]
fn slow_files_are_killed_at_the_deadline_and_cancellation_kills_too() {
    let _heavy = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = object_stream_bomb(400_000, 30_000_000, false);
    let limits = Limits {
        wall: Duration::from_secs(3),
        ..Limits::default()
    };
    let limited = sandbox().with_limits(limits);
    let started = Instant::now();
    let outcome = limited.copy(&bytes, &AtomicBool::new(false));
    let elapsed = started.elapsed();
    println!(
        "lista sem fim, 400 mil pares ({} bytes): {outcome:?} em {elapsed:?}",
        bytes.len()
    );
    assert!(
        matches!(
            outcome,
            Outcome::Failed(Failure::Deadline) | Outcome::MemoryExceeded
        ),
        "{outcome:?}"
    );
    assert!(elapsed < Duration::from_secs(6), "{elapsed:?}");

    // Limite de processador do sistema, mesmo com prazo de relógio folgado.
    let cpu = sandbox().with_limits(Limits {
        cpu_seconds: 1,
        wall: Duration::from_secs(30),
        ..Limits::default()
    });
    let started = Instant::now();
    let outcome = cpu.copy(
        &object_stream_bomb(400_000, 2_000_000, false),
        &AtomicBool::new(false),
    );
    println!(
        "limite de processador de 1 s: {outcome:?} em {:?}",
        started.elapsed()
    );
    assert_eq!(outcome, Outcome::Failed(Failure::Deadline));
    assert!(started.elapsed() < Duration::from_secs(10));

    let cancelled = AtomicBool::new(true);
    assert_eq!(
        limited.copy(&bytes, &cancelled),
        Outcome::Failed(Failure::Cancelled)
    );
}

#[test]
fn missing_program_and_foreign_answers_are_failures() {
    assert!(Sandbox::new("/inexistente/canteiro-pdf-sandbox").is_err());
    assert!(Sandbox::new("relativo").is_err());
    let dir = scratch("respostas");
    let free = AtomicBool::new(false);
    let pdf = samples::pdf("x");
    // Resposta truncada (tamanho declarado maior que o enviado).
    let truncated = script(
        &dir,
        "truncada",
        &format!("printf '{}copia 100 0 0\\n%%PDF-1.7'", printf_header()),
    );
    assert_eq!(
        truncated.copy(&pdf, &free),
        Outcome::Failed(Failure::Protocol)
    );
    // Saída sem fim: o pai para de ler no máximo permitido e mata o filho.
    let endless = script(
        &dir,
        "sem-fim",
        "while :; do echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; done",
    );
    let started = Instant::now();
    assert_eq!(
        endless.copy(&pdf, &free),
        Outcome::Failed(Failure::Protocol)
    );
    println!("saída sem fim interrompida em {:?}", started.elapsed());
    // Término anormal.
    let crashed = script(&dir, "queda", "kill -SEGV $$");
    assert_eq!(crashed.copy(&pdf, &free), Outcome::Failed(Failure::Crashed));
    // Revisão 010-fix5 (I2): encerrado pelo sistema (SIGKILL sem pedido do pai) e
    // memória negada pelo sistema abaixo do teto próprio são falhas do servidor, nunca
    // recusa do arquivo nem tentativa contra ele. Só o teto próprio recusa.
    let killed = script(&dir, "morto", "kill -KILL $$");
    let denied = script(
        &dir,
        "sem-memoria",
        &format!("exit {}", canteiro_pdf::sandbox::SYSTEM_MEMORY_EXIT),
    );
    let exceeded = script(
        &dir,
        "teto",
        &format!("exit {}", canteiro_pdf::sandbox::MEMORY_EXIT),
    );
    let outcomes = [
        killed.copy(&pdf, &free),
        denied.copy(&pdf, &free),
        exceeded.copy(&pdf, &free),
    ];
    println!("SIGKILL, memória negada pelo sistema e teto próprio: {outcomes:?}");
    assert_eq!(outcomes[0], Outcome::Failed(Failure::Killed));
    assert_eq!(outcomes[1], Outcome::Failed(Failure::SystemMemory));
    assert_eq!(outcomes[2], Outcome::MemoryExceeded);
    assert!(!Failure::Killed.counts_against_file());
    assert!(!Failure::SystemMemory.counts_against_file());
    // Leitor de outra versão (protocolo da rodada 4, sem versão do programa).
    let older = script(
        &dir,
        "anterior",
        "printf 'canteiro-pdf-sandbox 1\\nrecusa uninspectable\\n'",
    );
    assert_eq!(older.copy(&pdf, &free), Outcome::Failed(Failure::Version));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Revisão 010-fix4 (I3): o programa que some depois de configurado aparece como
/// indisponível (o canal de erro do `exec` continua aberto até o `exec`), e não como
/// queda nem como defeito do arquivo.
#[test]
fn program_removed_after_configuration_is_unavailable() {
    let dir = scratch("ausente");
    let program = dir.join("canteiro-pdf-sandbox");
    std::fs::copy("/bin/true", &program).unwrap();
    let sandbox = Sandbox::new(&program).unwrap();
    std::fs::remove_file(&program).unwrap();
    let outcome = sandbox.copy(&samples::pdf("x"), &AtomicBool::new(false));
    println!("programa apagado: {outcome:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(outcome, Outcome::Failed(Failure::Unavailable));
    assert!(!Failure::Unavailable.counts_against_file());
}

/// Revisão 010-fix4 (I2): o processo filho, como o servidor o inicia, não lê o ambiente
/// do pai (`/proc/<pai>/environ`, onde estão o endereço do banco e as chaves), não abre
/// conexão e não lê arquivo do armazenamento. Camada 1, para qualquer programa iniciado
/// pelo servidor como root: usuário de serviço e rede vazia. Sem root (CI comum) a camada
/// 1 não existe e o teste só registra o limite; a camada 2 (filtro) está no teste
/// seguinte.
#[test]
fn child_cannot_read_parent_environment_network_or_storage() {
    let dir = scratch("isolamento");
    let storage = dir.join("armazenamento");
    std::fs::create_dir_all(&storage).unwrap();
    std::fs::set_permissions(&storage, std::fs::Permissions::from_mode(0o700)).unwrap();
    let stored = storage.join("objeto");
    std::fs::write(&stored, b"conteudo ficticio de outra empresa").unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o600)).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let probe = script(
        &dir,
        "sonda",
        "read -r port\nread -r file\n{ exec 3</proc/$PPID/environ; } 2>/dev/null && echo environ=aberto || echo environ=negado\n{ exec 4<>/dev/tcp/127.0.0.1/$port; } 2>/dev/null && echo rede=aberta || echo rede=negada\n{ exec 5<\"$file\"; } 2>/dev/null && echo arquivo=aberto || echo arquivo=negado\necho uid=$EUID",
    );
    let input = format!("{port}\n{}\n", stored.display());
    let (_, answer) = probe
        .exchange(input.as_bytes(), &AtomicBool::new(false))
        .unwrap();
    let text = String::from_utf8(answer.unwrap()).unwrap();
    println!("{text}");
    drop(listener);
    std::fs::remove_dir_all(&dir).unwrap();
    if !root() {
        println!("limite: sem root o filho fica com o usuário do servidor; a barreira é o filtro");
        return;
    }
    assert!(text.contains("uid=65534"), "{text}");
    assert!(text.contains("environ=negado"), "{text}");
    assert!(text.contains("arquivo=negado"), "{text}");
    // A rede própria depende do núcleo permitir `unshare(CLONE_NEWNET)`.
    let isolation = sandbox().check(false).unwrap();
    println!("isolamento conferido: {}", isolation.describe());
    if isolation.own_network {
        assert!(text.contains("rede=negada"), "{text}");
    } else {
        println!("limite: núcleo sem rede própria para o filho; a rede é bloqueada só pelo filtro");
    }
}

/// Programa de teste do filtro, compilado na hora (exemplo do pacote).
fn probe() -> std::path::PathBuf {
    let status = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--quiet",
            "-p",
            "canteiro-pdf",
            "--example",
            "sandbox_probe",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success());
    let bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"));
    bin.parent().unwrap().join("examples").join("sandbox_probe")
}

/// Revisão 010-fix4 (I2): camada 2, o filtro de chamadas de sistema do leitor. Com o
/// mesmo usuário do servidor (o caso sem root), o mesmo programa lê o ambiente do pai,
/// conecta e lê o arquivo guardado sem o filtro, e é encerrado com `SIGSYS` na primeira
/// tentativa com o filtro. Pelo servidor, com todas as camadas, também.
#[test]
fn system_call_filter_blocks_environment_network_and_files() {
    use std::os::unix::process::ExitStatusExt;
    let program = probe();
    let dir = scratch("filtro");
    let stored = dir.join("objeto");
    std::fs::write(&stored, b"conteudo ficticio").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let parent = std::process::id();
    let operations = [
        format!("ambiente {parent}"),
        format!("rede {port}"),
        format!("arquivo {}", stored.display()),
    ];
    let direct = |filtered: bool, operation: &str| {
        let mut command = std::process::Command::new(&program);
        if !filtered {
            command.arg("sem-filtro");
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(format!("{operation}\n").as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    for operation in &operations {
        let open = direct(false, operation);
        let closed = direct(true, operation);
        println!(
            "{operation}: sem filtro {:?} {}, com filtro {:?}",
            open.status,
            String::from_utf8_lossy(&open.stdout).trim(),
            closed.status
        );
        assert!(String::from_utf8_lossy(&open.stdout).contains("conseguiu"));
        assert_eq!(closed.status.signal(), Some(libc_sigsys()), "{operation}");
    }
    // Controle: com o filtro, a operação permitida responde normalmente.
    let control = direct(true, "nenhuma");
    assert!(control.status.success());
    // Pelo servidor (limites, troca de usuário e filtro).
    let served = Sandbox::new(&program).unwrap();
    for operation in &operations {
        let (status, _) = served
            .exchange(format!("{operation}\n").as_bytes(), &AtomicBool::new(false))
            .unwrap();
        assert_eq!(status.signal(), Some(libc_sigsys()), "{operation}");
    }
    drop(listener);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Número do sinal `SIGSYS` no Linux (x86_64 e aarch64).
fn libc_sigsys() -> i32 {
    31
}

/// Revisão 010-fix5 (I1): com o filtro, `abort` e pilha esgotada terminam com `SIGABRT`
/// (o filtro libera `tgkill` só com `SIGABRT` para o próprio processo), distintos do
/// encerramento pelo filtro (`SIGSYS`). Antes, os dois apareciam como `SIGSYS`.
#[test]
fn abort_and_stack_overflow_are_told_apart_from_the_filter() {
    use std::os::unix::process::ExitStatusExt;
    let served = Sandbox::new(probe()).unwrap();
    for operation in ["aborta", "pilha"] {
        let (status, _) = served
            .exchange(format!("{operation}\n").as_bytes(), &AtomicBool::new(false))
            .unwrap();
        println!("{operation}: {status:?}");
        assert_eq!(status.signal(), Some(6), "{operation}: {status:?}");
    }
    let (status, _) = served
        .exchange(b"arquivo /etc/hostname\n", &AtomicBool::new(false))
        .unwrap();
    assert_eq!(status.signal(), Some(libc_sigsys()));
}

/// Revisão 010-fix5 (m3): em homologação e produção, com o servidor como root, o filho
/// precisa ter rede própria. Programa de teste que informa a rede do servidor.
#[test]
fn strict_check_requires_own_network_as_root() {
    if !root() {
        println!("limite: sem root não há rede própria para conferir");
        return;
    }
    use std::os::unix::fs::MetadataExt;
    let network = std::fs::metadata("/proc/self/ns/net").unwrap().ino();
    let header = String::from_utf8(canteiro_pdf::sandbox::header()).unwrap();
    let dir = scratch("rede-do-servidor");
    let shared = script(
        &dir,
        "rede",
        &format!(
            "printf '{}isolamento 65534 {network} 0 1000\\nrecusa uninspectable\\n'",
            header.replace('\n', "\\n")
        ),
    );
    let lenient = shared.check(false);
    let strict = shared.check(true);
    println!("rede do servidor: desenvolvimento {lenient:?}, estrita {strict:?}");
    // Revisão 010-fix6 (m6): no modo estrito a rede própria é conferida em cada
    // execução, não só na inicialização. Fora dele, a mesma resposta é aceita.
    let free = AtomicBool::new(false);
    let each = shared.clone().strict(true).copy(b"%PDF-1.7\n", &free);
    let once = shared.copy(b"%PDF-1.7\n", &free);
    println!("rede do servidor em cada execução: estrita {each:?}, desenvolvimento {once:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(lenient.is_ok_and(|i| !i.own_network));
    assert!(strict.is_err());
    assert_eq!(each, Outcome::Failed(Failure::Unavailable));
    assert_eq!(once, Outcome::Refused(Rejection::Uninspectable));
}

/// Revisão 010-fix6 (m8): os dois filhos dividem um orçamento. Programa de teste que leva
/// 2 s na cópia e 1,5 s na conferência (espera ativa com comandos internos do
/// interpretador: o filho não pode criar processos), com prazo de 3 s: antes, a conferência recebia
/// outros 3 s e a cópia era aceita; agora recebe o que sobrou e a inspeção vence o prazo.
#[test]
fn both_children_share_one_budget() {
    let dir = scratch("orcamento");
    let header = printf_header();
    let slow = script(
        &dir,
        "lento",
        &format!(
            "pause() {{ local end=$(( ${{EPOCHREALTIME/./}} + $1 )); while (( ${{EPOCHREALTIME/./}} < end )); do :; done; }}\nif [ \"$1\" = conferir ]; then pause 1500000; printf '{header}conforme 5\\n'; else pause 2000000; printf '{header}copia 5 0 0\\nabcde'; fi"
        ),
    )
    .with_limits(Limits {
        wall: Duration::from_secs(3),
        ..Limits::default()
    });
    let started = Instant::now();
    let outcome = slow.copy(b"%PDF-1.7\n", &AtomicBool::new(false));
    let elapsed = started.elapsed();
    let roomy = slow
        .clone()
        .with_limits(Limits {
            wall: Duration::from_secs(6),
            ..Limits::default()
        })
        .copy(b"%PDF-1.7\n", &AtomicBool::new(false));
    println!(
        "cópia 2 s e conferência 1,5 s: prazo 3 s {outcome:?} em {elapsed:?}; prazo 6 s {roomy:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(outcome, Outcome::Failed(Failure::Deadline));
    assert!(elapsed < Duration::from_millis(3600), "{elapsed:?}");
    assert!(
        matches!(roomy, Outcome::Copied(ref c, _) if c == b"abcde"),
        "{roomy:?}"
    );
}

/// Revisão 010-fix4 (m2): um processo neto que segura a saída padrão não prende o pai.
/// O usuário de serviço do filho não pode criar processos (com o servidor como root o
/// limite passou a valer, porque o filho deixa de ser root): o interpretador fica tentando
/// criar o neto até o prazo, e o pai mata e recolhe o filho no prazo. Antes, como root, o
/// neto existia e a vaga ficava presa até ele terminar.
#[test]
fn grandchild_holding_output_does_not_hold_the_parent() {
    let dir = scratch("neto");
    let held = script(&dir, "neto", "(sleep 6) &\nexit 0").with_limits(Limits {
        wall: Duration::from_secs(3),
        ..Limits::default()
    });
    let started = Instant::now();
    let outcome = held.copy(b"entrada", &AtomicBool::new(false));
    let elapsed = started.elapsed();
    println!("neto com a saída aberta: {outcome:?} em {elapsed:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(elapsed < Duration::from_millis(5500), "{elapsed:?}");
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
}

/// Revisão 010-fix4 (I2): conferência de inicialização. O leitor verdadeiro responde com
/// filtro ativo; com o servidor como root, com o usuário de serviço.
#[test]
fn startup_check_reports_effective_isolation() {
    let isolation = sandbox().check(false).unwrap();
    println!("{}", isolation.describe());
    assert!(isolation.filter);
    // Revisão 010-fix5 (m1): o filho não fica inspecionável por outros processos do
    // mesmo usuário de serviço.
    assert!(!isolation.dumpable);
    assert!(isolation.memory_preferred, "{isolation:?}");
    if root() {
        assert!(isolation.other_user);
        assert_eq!(isolation.user, 65534);
    }
    // Em homologação e produção o programa do diretório de compilação (legível por
    // todos e, fora de root, do próprio usuário) não é aceito (revisão 010-fix6, m1).
    let strict = sandbox().check(true);
    println!("conferência estrita do programa de compilação: {strict:?}");
    assert!(strict.is_err());
    if root() {
        // Instalado com dono root e permissão 0711, com usuário de serviço dedicado:
        // aceito. Com o `nobody` compartilhado: recusado.
        let dir = scratch("instalado");
        let installed = dir.join("canteiro-pdf-sandbox");
        std::fs::copy(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"), &installed).unwrap();
        std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o711)).unwrap();
        let dedicated = canteiro_pdf::sandbox::Identity {
            uid: 65533,
            gid: 65533,
        };
        let accepted = Sandbox::new(&installed)
            .unwrap()
            .with_identity(dedicated)
            .check(true);
        let shared = Sandbox::new(&installed).unwrap().check(true);
        std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o755)).unwrap();
        let readable = Sandbox::new(&installed)
            .unwrap()
            .with_identity(dedicated)
            .check(true);
        println!(
            "0711 com usuário dedicado: {accepted:?}; 0711 com nobody: {shared:?}; 0755: {readable:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
        let accepted = accepted.unwrap();
        assert_eq!(accepted.user, 65533);
        assert!(accepted.other_user && accepted.own_network && !accepted.dumpable);
        // Revisão 010-fix7 (m1): com o programa 0711 o filho continua como primeiro alvo
        // do limitador de memória (valor gravado pelo pai antes do `exec`).
        assert!(accepted.memory_preferred, "{accepted:?}");
        assert!(shared.is_err_and(|e| e.contains("nobody")));
        assert!(readable.is_err_and(|e| e.contains("0711")));
    }
    // Programa que qualquer usuário pode alterar: recusado na conferência estrita.
    let dir = scratch("gravavel");
    let writable = dir.join("canteiro-pdf-sandbox");
    std::fs::copy(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"), &writable).unwrap();
    std::fs::set_permissions(&writable, std::fs::Permissions::from_mode(0o777)).unwrap();
    let open = Sandbox::new(&writable).unwrap().check(true);
    println!("programa gravável por todos: {open:?}");
    assert!(open.is_err());
    std::fs::remove_dir_all(&dir).unwrap();
    // Como root, filho configurado para continuar root: o servidor não inicia.
    if root() {
        let same = sandbox()
            .with_identity(canteiro_pdf::sandbox::Identity { uid: 0, gid: 0 })
            .check(true);
        println!("filho como root: {same:?}");
        assert!(same.is_err());
    }
    // Leitor quebrado: a conferência falha e o servidor não inicia.
    let dir = scratch("quebrado");
    let broken = script(&dir, "quebrado", "exit 1");
    assert!(broken.check(false).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// O filho recebe ambiente vazio, diretório `/`, só as três saídas padrão e os limites
/// do sistema. Conferido com um programa de teste que descreve o próprio processo usando
/// só comandos internos do interpretador (o filho não pode criar processos).
#[test]
fn child_has_empty_environment_and_system_limits() {
    let dir = scratch("ambiente");
    let described = script(
        &dir,
        "descreve",
        "echo \"pwd=$PWD\"\nexport -p\necho fds= /proc/self/fd/*\nprintf 'as='; ulimit -v\nprintf 'cpu='; ulimit -t\nprintf 'fsize='; ulimit -f\nprintf 'nofile='; ulimit -n\nprintf 'core='; ulimit -c\nprintf 'nproc='; ulimit -u",
    );
    let (status, answer) = described
        .exchange(b"entrada", &AtomicBool::new(false))
        .unwrap();
    let text = String::from_utf8(answer.unwrap()).unwrap();
    println!("{status:?}\n{text}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(text.contains("pwd=/\n"), "{text}");
    for secret in ["CANTEIRO", "DATABASE", "KEY", "HOME=", "USER="] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    let limits = Limits::default();
    assert!(
        text.contains(&format!("as={}", limits.address_space / 1024)),
        "{text}"
    );
    assert!(
        text.contains(&format!("cpu={}", limits.cpu_seconds)),
        "{text}"
    );
    assert!(
        text.contains("fsize=0") && text.contains("nofile=16"),
        "{text}"
    );
    assert!(
        text.contains("core=0") && text.contains("nproc=0"),
        "{text}"
    );
}

/// Demonstração manual, fora da suíte: a mesma leitura no próprio processo, sem o filho
/// (como até a rodada 3). Com limite de memória do sistema (`prlimit --as`), o processo
/// inteiro aborta; sem limite, consome vários GB.
#[test]
#[ignore = "demonstração manual: rodar sob prlimit --as"]
fn in_process_reading_aborts_the_whole_process() {
    let bytes = object_stream_bomb(64, 30_000_000, true);
    let started = Instant::now();
    let result = canteiro_pdf::copy::rewrite(&bytes, &AtomicBool::new(false));
    println!(
        "leitura no próprio processo terminou: {:?} em {:?}",
        result.map(|c| c.len()),
        started.elapsed()
    );
}

/// Revisão 010-fix6 (I2), no lugar do ensaio de 160 MiB da rodada 6: o espaço de
/// endereçamento é o limite que o pai impõe ao arquivo. Esgotado (aqui, 160 MiB), é recusa
/// por memória (código 86), não falha do servidor. A falha do servidor (código 88) só vale
/// quando o alocador prova que o mapeado estava bem abaixo do limite: aqui, o sistema
/// nega dados (`RLIMIT_DATA` de 160 MiB) com o espaço de endereçamento normal de 1,5 GiB.
/// Uma lista de 1 milhão de larguras cabe nos limites normais e é aceita.
#[test]
fn address_space_imposed_by_the_parent_counts_against_the_file() {
    let _heavy = HEAVY.lock().unwrap_or_else(|e| e.into_inner());
    let mut objects = samples::page_objects_for_tests();
    let mut font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 0 /LastChar 999999 /Widths [".to_vec();
    font.extend(std::iter::repeat_n(b"0 ".as_slice(), 1_000_000).flatten());
    font.extend_from_slice(b"] >>");
    objects[4] = font;
    let original = samples::pdf_from(&objects, "");
    let tight = sandbox().with_limits(Limits {
        address_space: 160 * 1024 * 1024,
        ..Limits::default()
    });
    let outcome = tight.copy(&original, &AtomicBool::new(false));
    let denied = sandbox()
        .with_data_limit_for_tests(160 * 1024 * 1024)
        .copy(&original, &AtomicBool::new(false));
    println!(
        "espaço de endereçamento de 160 MiB imposto pelo pai: {outcome:?}; sistema negando dados a 160 MiB com espaço de 1,5 GiB: {denied:?}"
    );
    assert_eq!(outcome, Outcome::MemoryExceeded);
    assert_eq!(denied, Outcome::Failed(Failure::SystemMemory));
    assert!(!Failure::SystemMemory.counts_against_file());
    let normal = sandbox().copy(&original, &AtomicBool::new(false));
    assert!(matches!(normal, Outcome::Copied(..)), "{normal:?}");
}

/// Revisão 010-fix5 (m1): filho que continua inspecionável por outros processos do mesmo
/// usuário impede a inicialização em qualquer modo, inclusive em desenvolvimento.
#[test]
fn inspectable_child_is_refused_in_every_mode() {
    let header = String::from_utf8(canteiro_pdf::sandbox::header()).unwrap();
    let dir = scratch("inspecionavel");
    let dumpable = script(
        &dir,
        "inspecionavel",
        &format!(
            "printf '{}isolamento 65534 1 1 1000\\nrecusa uninspectable\\n'",
            header.replace('\n', "\\n")
        ),
    );
    let lenient = dumpable.check(false);
    let strict = dumpable.check(true);
    println!("filho inspecionável: desenvolvimento {lenient:?}, estrita {strict:?}");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(lenient.is_err() && strict.is_err());
}
