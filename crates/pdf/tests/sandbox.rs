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
    let dir = std::env::temp_dir().join(format!("canteiro-sandbox-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = |name: &str, body: &str| {
        let path = dir.join(name);
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "#!/bin/sh\n{body}").unwrap();
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        Sandbox::new(path).unwrap()
    };
    let free = AtomicBool::new(false);
    let pdf = samples::pdf("x");
    // Resposta truncada (tamanho declarado maior que o enviado).
    let truncated = script(
        "truncada",
        "cat >/dev/null; printf 'canteiro-pdf-sandbox 1\\ncopia 100 0 0\\n%%PDF-1.7'",
    );
    assert_eq!(
        truncated.copy(&pdf, &free),
        Outcome::Failed(Failure::Protocol)
    );
    // Saída sem fim: o pai para de ler no máximo permitido e mata o filho.
    let endless = script(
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
    let crashed = script("queda", "kill -SEGV $$");
    assert_eq!(crashed.copy(&pdf, &free), Outcome::Failed(Failure::Crashed));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// O filho recebe ambiente vazio, diretório `/`, só as três saídas padrão e os limites
/// do sistema. Conferido com um programa de teste que descreve o próprio processo usando
/// só comandos internos do interpretador (o filho não pode criar processos).
#[test]
fn child_has_empty_environment_and_system_limits() {
    let dir = std::env::temp_dir().join(format!("canteiro-sandbox-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("descreve");
    std::fs::write(
        &path,
        "#!/bin/bash\necho \"pwd=$PWD\"\nexport -p\necho fds= /proc/self/fd/*\nprintf 'as='; ulimit -v\nprintf 'cpu='; ulimit -t\nprintf 'fsize='; ulimit -f\nprintf 'nofile='; ulimit -n\nprintf 'core='; ulimit -c\nprintf 'nproc='; ulimit -u\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let described = Sandbox::new(&path).unwrap();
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
