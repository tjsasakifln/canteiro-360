//! Testes da rodada 4 da issue 10 adaptados à API do código anterior (2b77c44), para
//! registrar o comportamento antes das correções. Não fazem parte do repositório.
use canteiro_application::pdf_copy::rewrite;
use canteiro_domain::documents::{MAX_PDF_STREAMS, pdf, samples};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn copy(bytes: &[u8]) -> Result<Vec<u8>, canteiro_domain::documents::Rejection> {
    rewrite(bytes, &AtomicBool::new(false))
}

fn object_stream_bomb(pairs: usize, ints: usize) -> Vec<u8> {
    let mut index = String::new();
    for n in 0..pairs {
        index.push_str(&format!("{} 0 ", 100_000 + n));
    }
    let mut body = index.clone().into_bytes();
    body.push(b'[');
    body.extend(std::iter::repeat_n(b"0 ".as_slice(), ints).flatten());
    body.push(b']');
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&body, 9);
    let mut objects = samples::page_objects_for_tests();
    objects.push(samples::stream_object(
        &format!("/Type /ObjStm /N 1 /First {} /Filter /FlateDecode", index.len()),
        &compressed,
    ));
    samples::pdf_from(&objects, "")
}

/// B1: a mesma bomba de memória do teste novo, lida no próprio processo.
#[test]
#[ignore = "rodar sob prlimit --as"]
fn b1_memory_bomb_in_process() {
    let bytes = object_stream_bomb(64, 30_000_000);
    let started = Instant::now();
    let result = copy(&bytes);
    println!("leitura no próprio processo: {:?} em {:?}", result.map(|c| c.len()), started.elapsed());
}

/// B2: o caso de tipo certo do teste novo `amplification_by_references...`.
#[test]
#[ignore = "rodar sob prlimit --as"]
fn b2_amplification_by_references() {
    let mut big = b"<".to_vec();
    big.extend(std::iter::repeat_n(b'4', 2 * 11 * 1024 * 1024));
    big.push(b'>');
    let fonts: String = (0..10_000)
        .map(|n| format!("/F{n} << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontDescriptor << /Type /FontDescriptor /FontName /Helvetica /FontFamily 6 0 R >> >> "))
        .collect();
    let mut objects = samples::page_objects_for_tests();
    objects[2] = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << {fonts}>> >> >>").into_bytes();
    objects[4] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec();
    objects.push(big);
    let bytes = samples::pdf_from(&objects, "");
    let started = Instant::now();
    let result = copy(&bytes);
    let elapsed = started.elapsed();
    println!("cadeia de 11 MiB como texto de 10 mil fontes: {:?} em {elapsed:?}", result.as_ref().map(Vec::len));
    assert!(result.is_err());
    assert!(elapsed < Duration::from_secs(20));
}

/// I2: carga do CVE-2024-4367 em `/FontMatrix`.
#[test]
fn i2_font_matrix_payload() {
    let payload = "(0\\); alert\\('canteiro'\\))";
    let mut objects = samples::page_objects_for_tests();
    objects[4] = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontMatrix [1 2 3 4 5 {payload}] /Widths [500 (larga) 600] /FirstChar (a) >>"
    )
    .into_bytes();
    let out = copy(&samples::pdf_from(&objects, "")).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let hex: String = b"alert".iter().map(|b| format!("{b:02x}")).collect();
    for line in text.lines().filter(|l| l.contains("FontMatrix") || l.contains("Widths")) {
        println!("cópia: {line}");
    }
    assert!(!text.contains("FontMatrix"), "FontMatrix copiada com cadeia");
    assert!(!text.to_lowercase().contains(&hex), "carga copiada");
}

/// I3: texto de página com palavras de estrutura, cópia e verificação da cópia.
#[test]
fn i3_page_text_with_structure_words() {
    let mut failures = Vec::new();
    for text in ["trailer de obra", "xref", "endobj endstream", "stream"] {
        let result = copy(&samples::pdf(text))
            .and_then(|c| pdf::verify(&c, &AtomicBool::new(false)).map(|()| c));
        println!("{text}: {:?}", result.as_ref().map(Vec::len));
        if result.is_err() {
            failures.push(text);
        }
    }
    let mut objects = samples::page_objects_for_tests();
    objects[3] = samples::stream_object("", b"BT /F1 12 Tf 72 720 Td [(trailer)] TJ (trailer de obra) Tj ET");
    let result = copy(&samples::pdf_from(&objects, ""))
        .and_then(|c| pdf::verify(&c, &AtomicBool::new(false)).map(|()| c));
    println!("conteúdo sem compactação com (trailer de obra) Tj: {:?}", result.as_ref().map(Vec::len));
    assert!(failures.is_empty() && result.is_ok(), "recusados: {failures:?}");
}

/// m3: limite de fluxos da verificação contra o limite de páginas da cópia.
#[test]
fn m3_stream_limit() {
    println!("MAX_PDF_STREAMS = {MAX_PDF_STREAMS}; 4 x 10.000 páginas = 40000");
    assert!(MAX_PDF_STREAMS >= 4 * 10_000);
}
