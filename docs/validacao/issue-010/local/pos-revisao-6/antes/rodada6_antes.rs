//! Rodada 6 da issue 10: cenários dos achados da revisão 010-fix5 contra o código anterior
//! (f30bdb2), adaptados à API de então. Dados fictícios.
use canteiro_domain::documents::samples;
use canteiro_pdf::sandbox::{Limits, Outcome, Sandbox};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("r6-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn script(dir: &std::path::Path, name: &str, body: &str) -> Sandbox {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    Sandbox::new(&path).unwrap()
}

fn probe() -> std::path::PathBuf {
    let status = std::process::Command::new(env!("CARGO"))
        .args(["build", "--locked", "--quiet", "-p", "canteiro-pdf", "--example", "sandbox_probe"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success());
    let bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"));
    bin.parent().unwrap().join("examples").join("sandbox_probe")
}

/// I2: leitor encerrado pelo sistema (SIGKILL sem pedido do servidor) não pode contar
/// contra o arquivo.
#[test]
fn r6_sigkill_from_the_system_does_not_count_against_the_file() {
    let dir = scratch("sigkill");
    let killed = script(&dir, "morto", "kill -KILL $$");
    let outcome = killed.copy(b"entrada", &AtomicBool::new(false));
    std::fs::remove_dir_all(&dir).unwrap();
    println!("leitor encerrado com SIGKILL: {outcome:?}");
    let Outcome::Failed(failure) = outcome else { panic!("{outcome:?}") };
    println!("conta contra o arquivo: {}", failure.counts_against_file());
    assert!(!failure.counts_against_file(), "SIGKILL contado contra o arquivo");
}

/// I2: memória negada pelo sistema abaixo do teto próprio do filho (espaço de
/// endereçamento menor que o necessário) é falha do servidor, não recusa do arquivo.
#[test]
fn r6_memory_denied_by_the_system_is_not_a_refusal() {
    let mut objects = samples::page_objects_for_tests();
    let mut font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 0 /LastChar 999999 /Widths [".to_vec();
    font.extend(std::iter::repeat_n(b"0 ".as_slice(), 1_000_000).flatten());
    font.extend_from_slice(b"] >>");
    objects[4] = font;
    let original = samples::pdf_from(&objects, "");
    let tight = Sandbox::new(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"))
        .unwrap()
        .with_limits(Limits {
            address_space: 160 * 1024 * 1024,
            ..Limits::default()
        });
    let outcome = tight.copy(&original, &AtomicBool::new(false));
    println!("espaço de endereçamento de 160 MiB, teto próprio de 768 MiB: {outcome:?}");
    assert!(
        !matches!(outcome, Outcome::MemoryExceeded),
        "memória negada pelo sistema virou recusa do arquivo"
    );
}

/// I1: `abort` (e pilha esgotada) aparece como SIGABRT, distinto do filtro (SIGSYS).
#[test]
fn r6_abort_is_told_apart_from_the_filter() {
    use std::os::unix::process::ExitStatusExt;
    let served = Sandbox::new(probe()).unwrap();
    let mut seen = Vec::new();
    for operation in ["aborta", "pilha", "arquivo /etc/hostname"] {
        let (status, _) = served
            .exchange(format!("{operation}\n").as_bytes(), &AtomicBool::new(false))
            .unwrap();
        println!("{operation}: {status:?}");
        seen.push((operation, status.signal()));
    }
    assert_eq!(seen[0].1, Some(6), "abort: {:?}", seen[0]);
    assert_eq!(seen[1].1, Some(6), "pilha: {:?}", seen[1]);
}

/// m3: em modo estrito como root, sem rede própria o servidor não inicia.
#[test]
fn r6_strict_check_requires_own_network_as_root() {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: consulta sem efeito colateral.
    #[allow(unsafe_code)]
    let root = unsafe { libc::geteuid() } == 0;
    assert!(root, "requer root");
    let network = std::fs::metadata("/proc/self/ns/net").unwrap().ino();
    let header = String::from_utf8(canteiro_pdf::sandbox::header()).unwrap();
    let dir = scratch("rede");
    let shared = script(
        &dir,
        "rede",
        &format!(
            "printf '{}isolamento 65534 {network}\\nrecusa uninspectable\\n'",
            header.replace('\n', "\\n")
        ),
    );
    // O código anterior exige instalação sem permissão de grupo nem de outros.
    let strict = shared.check(true);
    std::fs::remove_dir_all(&dir).unwrap();
    println!("rede do servidor, conferência estrita: {strict:?}");
    assert!(strict.is_err(), "aceito sem rede própria");
}
