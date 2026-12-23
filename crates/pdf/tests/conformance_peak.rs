//! Revisão 010-fix5 (I4): pico de memória do servidor com uma cópia de muitos valores.
//! Um PDF com uma lista de 1 milhão de larguras é aceito; até a rodada 5 o servidor lia a
//! cópia inteira e copiava de novo na própria memória, sem teto. Agora a conferência roda
//! num segundo filho, com os mesmos limites, e o servidor guarda só os bytes. A medida
//! roda num processo próprio (exemplo `conformance_peak`).
use canteiro_domain::documents::samples;
use std::sync::atomic::AtomicBool;

fn example() -> std::path::PathBuf {
    let status = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--quiet",
            "-p",
            "canteiro-pdf",
            "--example",
            "conformance_peak",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success());
    let bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"));
    bin.parent()
        .unwrap()
        .join("examples")
        .join("conformance_peak")
}

/// Página simples cuja fonte tem `/Widths` com `values` zeros.
fn many_widths(values: usize) -> Vec<u8> {
    let mut objects = samples::page_objects_for_tests();
    let mut font = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 0 /LastChar {} /Widths [",
        values - 1
    )
    .into_bytes();
    font.extend(std::iter::repeat_n(b"0 ".as_slice(), values).flatten());
    font.extend_from_slice(b"] >>");
    objects[4] = font;
    samples::pdf_from(&objects, "")
}

fn measure(file: &std::path::Path, mode: &str) -> (String, u64) {
    let output = std::process::Command::new(example())
        .arg(env!("CARGO_BIN_EXE_canteiro-pdf-sandbox"))
        .arg(file)
        .arg(mode)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let kib = text
        .rsplit("pico cresceu ")
        .next()
        .and_then(|rest| rest.trim().trim_end_matches("KiB").trim().parse().ok())
        .unwrap_or(u64::MAX);
    (text.trim().to_owned(), kib)
}

#[test]
fn server_peak_does_not_grow_with_the_values_of_the_copy() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sandbox-pico-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let original = many_widths(1_000_000);
    let copy = canteiro_pdf::copy::rewrite(&original, &AtomicBool::new(false)).unwrap();
    assert!(copy.windows(8).any(|w| w == b"/Widths "));
    let (original_file, copy_file) = (dir.join("original.pdf"), dir.join("copia.pdf"));
    std::fs::write(&original_file, &original).unwrap();
    std::fs::write(&copy_file, &copy).unwrap();
    let (in_parent, parent_kib) = measure(&copy_file, "conferencia-no-pai");
    let (served, served_kib) = measure(&original_file, "servidor");
    std::fs::remove_dir_all(&dir).unwrap();
    println!(
        "original de {} bytes, cópia de {} bytes com 1 milhão de larguras",
        original.len(),
        copy.len()
    );
    println!("referência, conferência no próprio processo: {in_parent}");
    println!("servidor: {served}");
    assert!(served.contains("aceita"), "{served}");
    // O servidor guarda o original, a cópia e a resposta, e verifica a cópia (expansão
    // limitada): bem abaixo do que a leitura da cópia custava no próprio processo.
    assert!(served_kib < 48 * 1024, "{served_kib} KiB");
    assert!(
        parent_kib > 2 * served_kib,
        "{parent_kib} KiB / {served_kib} KiB"
    );
}
