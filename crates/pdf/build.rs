//! Identificador da compilação do leitor isolado de PDF (revisão 010-fix4, I4).
//!
//! O servidor e o processo filho comparam este identificador no cabeçalho do protocolo:
//! um filho de outra versão (outro código da cópia, da verificação ou do leitor) é
//! recusado. O identificador é um resumo do conteúdo das fontes que decidem a resposta
//! do filho e do Cargo.lock (versão do leitor completo), igual em qualquer perfil de
//! compilação com as mesmas fontes.
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn main() {
    let manifest =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("diretório do pacote"));
    let domain = manifest.join("../domain/src");
    let mut inputs = Vec::new();
    files(&manifest.join("src"), &mut inputs);
    inputs.push(domain.join("documents.rs"));
    files(&domain.join("documents"), &mut inputs);
    inputs.push(manifest.join("../../Cargo.lock"));
    inputs.sort();
    // FNV-1a de 64 bits sobre nome relativo e conteúdo de cada arquivo.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for path in &inputs {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.strip_prefix(&manifest).unwrap_or(path);
        mix(name.to_string_lossy().as_bytes());
        mix(&std::fs::read(path).unwrap_or_default());
    }
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../domain/src/documents");
    println!("cargo:rustc-env=CANTEIRO_PDF_BUILD={hash:016x}");
}
