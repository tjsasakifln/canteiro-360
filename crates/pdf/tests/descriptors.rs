//! Revisão 010-fix5 (m2): descritores herdados de número alto. O filtro do leitor libera
//! `mmap` com qualquer descritor; um descritor herdado sem `O_CLOEXEC` (de uma dependência
//! futura do servidor) seria legível pelo filho. O isolamento fecha todos, de qualquer
//! número, e confere a lista antes do filtro. Arquivo de teste próprio: o descritor
//! aberto aqui sem `O_CLOEXEC` não vaza para os filhos dos outros testes.
use canteiro_pdf::sandbox::Sandbox;
use std::os::fd::AsRawFd;
use std::sync::atomic::AtomicBool;

/// Programa de teste do isolamento, compilado na hora (exemplo do pacote).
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

#[test]
fn inherited_descriptors_of_any_number_are_closed() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sandbox-descritores-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stored = dir.join("objeto");
    std::fs::write(&stored, vec![b'x'; 8192]).unwrap();
    let file = std::fs::File::open(&stored).unwrap();
    let mut outcomes = Vec::new();
    for target in [40, 300, 1000] {
        // SAFETY: `dup2` copia um descritor aberto deste processo para um número livre;
        // o número de destino não é usado por nenhum outro código do teste. A cópia não
        // tem `O_CLOEXEC`, como um descritor vazado por uma dependência.
        #[allow(unsafe_code)]
        let duplicated = unsafe { libc::dup2(file.as_raw_fd(), target) };
        assert_eq!(duplicated, target);
        let (_, answer) = Sandbox::new(probe())
            .unwrap()
            .exchange(
                format!("descritor {target}\n").as_bytes(),
                &AtomicBool::new(false),
            )
            .unwrap();
        let text = String::from_utf8(answer.unwrap_or_default()).unwrap();
        // SAFETY: fecha o descritor duplicado acima.
        #[allow(unsafe_code)]
        unsafe {
            libc::close(target);
        }
        println!("descritor herdado {target}: {}", text.trim());
        outcomes.push((target, text));
    }
    std::fs::remove_dir_all(&dir).unwrap();
    for (target, text) in outcomes {
        assert!(text.contains("descritor: falhou"), "{target}: {text}");
    }
}
