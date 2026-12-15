use super::{samples, *};

fn named(name: &str) -> DocumentName {
    DocumentName::parse(name).unwrap()
}

#[test]
fn names_drop_paths_and_refuse_disguises() {
    assert_eq!(named("C:\\obra\\Memorial.PDF").as_str(), "Memorial.PDF");
    assert_eq!(named("../../etc/planta.pdf").extension(), Some("pdf"));
    assert_eq!(named("sem_extensao").extension(), None);
    assert_eq!(named(".pdf").extension(), None);
    for bad in [
        "",
        "   ",
        "..",
        "relatorio\u{202e}fdp.exe",
        "linha\nquebrada.pdf",
        &"a".repeat(181),
    ] {
        assert_eq!(
            DocumentName::parse(bad),
            Err(DocumentError::InvalidName),
            "{bad:?}"
        );
    }
}

#[test]
fn accepts_clean_pdf_png_and_jpeg_by_content() {
    let pdf = samples::pdf("Memorial descritivo ficticio");
    assert_eq!(
        inspect(&named("memorial.pdf"), &pdf).unwrap(),
        Inspected {
            format: MediaFormat::Pdf,
            dimensions: None
        }
    );
    assert_eq!(
        inspect(&named("foto.PNG"), &samples::png(40, 30))
            .unwrap()
            .dimensions,
        Some((40, 30))
    );
    assert_eq!(
        inspect(&named("foto.jpeg"), &samples::jpeg(640, 480)).unwrap(),
        Inspected {
            format: MediaFormat::Jpeg,
            dimensions: Some((640, 480))
        }
    );
    assert_eq!(
        inspect(&named("foto.jpg"), &samples::jpeg(1, 1))
            .unwrap()
            .format,
        MediaFormat::Jpeg
    );
}

#[test]
fn type_comes_from_content_never_from_the_name() {
    let cases: [(&str, Vec<u8>, Rejection); 9] = [
        ("planta.pdf", samples::png(4, 4), Rejection::FormatMismatch),
        ("foto.png", samples::pdf("x"), Rejection::FormatMismatch),
        ("foto.jpg", samples::png(4, 4), Rejection::FormatMismatch),
        (
            "memorial.exe",
            samples::pdf("x"),
            Rejection::UnsupportedFormat,
        ),
        ("memorial", samples::pdf("x"), Rejection::UnsupportedFormat),
        ("memorial.pdf", samples::html(), Rejection::ForbiddenContent),
        ("foto.png", samples::svg(), Rejection::ForbiddenContent),
        (
            "memorial.pdf",
            samples::executable(),
            Rejection::ForbiddenContent,
        ),
        (
            "pacote.pdf",
            b"PK\x03\x04conteudo compactado".to_vec(),
            Rejection::UnsupportedFormat,
        ),
    ];
    for (name, bytes, expected) in cases {
        assert_eq!(inspect(&named(name), &bytes), Err(expected), "{name}");
    }
    let padded: Vec<u8> = [b"\xef\xbb\xbf  \n".as_slice(), b"<HTML><scr"].concat();
    assert_eq!(
        inspect(&named("x.pdf"), &padded),
        Err(Rejection::ForbiddenContent)
    );
    assert_eq!(inspect(&named("x.pdf"), b""), Err(Rejection::Empty));
}

#[test]
fn active_pdf_content_is_rejected_in_clear_text_and_inside_compressed_streams() {
    for (label, bytes) in [
        (
            "javascript em fluxo de objetos compactado",
            samples::pdf_compressed_javascript(),
        ),
        ("nome disfarçado com #xx", samples::pdf_disguised_launch()),
        (
            "/AA em filtros encadeados",
            samples::pdf_chained_additional_actions(),
        ),
    ] {
        assert_eq!(
            inspect(&named("x.pdf"), &bytes),
            Err(Rejection::ActiveContent),
            "{label}"
        );
    }
    // O exemplo compactado não mostra nenhum nome ativo em texto claro.
    let hidden = samples::pdf_compressed_javascript();
    for word in [&b"JavaScript"[..], b"OpenAction", b"/JS"] {
        assert!(!hidden.windows(word.len()).any(|w| w == word));
    }
    for name in [
        "/JavaScript",
        "/OpenAction 3 0 R",
        "/Launch",
        "/EmbeddedFile",
        "/EmbeddedFiles",
        "/AA << >>",
        "/XFA 4 0 R",
        "/RichMedia",
        "/SubmitForm",
        "/JS (x)",
    ] {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
        ];
        objects.push(format!("<< {name} >>").into_bytes());
        let bytes = samples::pdf_from(&objects, "");
        assert_eq!(
            inspect(&named("x.pdf"), &bytes),
            Err(Rejection::ActiveContent),
            "{name}"
        );
        // Também dentro de fluxo compactado comum.
        let mut objects = objects[..2].to_vec();
        objects.push(samples::stream_object(
            "/Filter /FlateDecode",
            &miniz_oxide::deflate::compress_to_vec_zlib(format!("<< {name} >>").as_bytes(), 6),
        ));
        let bytes = samples::pdf_from(&objects, "");
        assert_eq!(
            inspect(&named("x.pdf"), &bytes),
            Err(Rejection::ActiveContent),
            "{name} compactado"
        );
    }
}

#[test]
fn pdf_that_cannot_be_inspected_safely_is_never_released() {
    for (label, bytes, expected) in [
        (
            "filtro desconhecido",
            samples::pdf_unknown_filter(),
            Rejection::Uninspectable,
        ),
        (
            "fluxo malformado",
            samples::pdf_malformed_flate(),
            Rejection::Uninspectable,
        ),
        (
            "filtro indireto",
            samples::pdf_indirect_filter(),
            Rejection::Uninspectable,
        ),
        (
            "protegido por senha",
            samples::pdf_encrypted(),
            Rejection::Encrypted,
        ),
    ] {
        assert_eq!(inspect(&named("x.pdf"), &bytes), Err(expected), "{label}");
    }
    let mut truncated = samples::pdf("x");
    truncated.truncate(truncated.len() - 10);
    assert_eq!(
        inspect(&named("x.pdf"), &truncated),
        Err(Rejection::Truncated)
    );
    let mut trailing = samples::pdf("x");
    trailing.extend_from_slice(b"MZ dados posteriores");
    assert_eq!(
        inspect(&named("x.pdf"), &trailing),
        Err(Rejection::TrailingData)
    );
    let mut version = samples::pdf("x");
    version[5..8].copy_from_slice(b"9.9");
    assert_eq!(
        inspect(&named("x.pdf"), &version),
        Err(Rejection::Uninspectable)
    );
    let mut unterminated = samples::pdf("x");
    let at = unterminated
        .windows(9)
        .position(|w| w == b"endstream")
        .unwrap();
    unterminated[at..at + 9].copy_from_slice(b"endstreem");
    assert_eq!(
        inspect(&named("x.pdf"), &unterminated),
        Err(Rejection::Truncated)
    );
}

#[test]
fn decompression_bomb_stops_at_the_expansion_limit() {
    let bytes = samples::pdf_expanding(2 * 1024 * 1024);
    assert!(bytes.len() < 20_000, "compacta muito: {}", bytes.len());
    assert_eq!(pdf::inspect_limited(&bytes, 4 * 1024 * 1024), Ok(()));
    assert_eq!(
        pdf::inspect_limited(&bytes, 1024 * 1024),
        Err(Rejection::Uninspectable),
        "o mesmo arquivo passa do limite menor"
    );
    // O limite vale para a soma de todos os fluxos.
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
    ];
    let chunk = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0; 600 * 1024], 1);
    for _ in 0..2 {
        objects.push(samples::stream_object("/Filter /FlateDecode", &chunk));
    }
    let bytes = samples::pdf_from(&objects, "");
    assert_eq!(
        pdf::inspect_limited(&bytes, 1024 * 1024),
        Err(Rejection::Uninspectable)
    );
    assert_eq!(pdf::inspect_limited(&bytes, 2 * 1024 * 1024), Ok(()));
}

#[test]
fn real_limit_rejects_a_stream_larger_than_the_expansion_budget() {
    let bytes = samples::pdf_expanding(MAX_EXPANDED_BYTES + 1);
    assert!(bytes.len() < 400_000, "{}", bytes.len());
    assert_eq!(
        inspect(&named("bomba.pdf"), &bytes),
        Err(Rejection::Uninspectable)
    );
}

#[test]
fn images_are_checked_structurally() {
    let mut png = samples::png(8, 8);
    let last = png.len() - 1;
    png[last] ^= 1;
    assert_eq!(inspect(&named("a.png"), &png), Err(Rejection::Truncated));
    let mut png = samples::png(8, 8);
    png.extend_from_slice(b"<html>");
    assert_eq!(inspect(&named("a.png"), &png), Err(Rejection::TrailingData));
    let png = samples::png(8, 8);
    assert_eq!(
        inspect(&named("a.png"), &png[..png.len() - 12]),
        Err(Rejection::Truncated)
    );
    assert_eq!(
        inspect(&named("a.jpg"), &samples::jpeg(0, 10)),
        Err(Rejection::Dimensions)
    );
    let mut jpeg = samples::jpeg(10, 10);
    jpeg.extend_from_slice(b"PK\x03\x04");
    assert_eq!(
        inspect(&named("a.jpg"), &jpeg),
        Err(Rejection::TrailingData)
    );
    let jpeg = samples::jpeg(10, 10);
    assert_eq!(
        inspect(&named("a.jpg"), &jpeg[..jpeg.len() - 2]),
        Err(Rejection::Truncated)
    );
    // Dimensões absurdas no cabeçalho (descompressão de imagem gigante).
    let mut wide = samples::png(1, 1);
    wide[16..20].copy_from_slice(&50_000_u32.to_be_bytes());
    let crc = crc32(&wide[12..29]);
    wide[29..33].copy_from_slice(&crc.to_be_bytes());
    assert_eq!(inspect(&named("a.png"), &wide), Err(Rejection::Dimensions));
}

#[test]
fn sizes_and_hashes_are_exact() {
    assert_eq!(ensure_size(10, 10), Ok(()));
    assert_eq!(ensure_size(10, 9), Err(Rejection::Truncated));
    assert_eq!(ensure_size(10, 0), Err(Rejection::Empty));
    assert_eq!(
        ensure_size(MAX_DOCUMENT_BYTES + 1, MAX_DOCUMENT_BYTES + 1),
        Err(Rejection::TooLarge)
    );
    assert_eq!(ensure_declared_size(MAX_DOCUMENT_BYTES), Ok(()));
    assert_eq!(
        ensure_declared_size(MAX_DOCUMENT_BYTES + 1),
        Err(Rejection::TooLarge)
    );
    let digest = [0xab_u8; 32];
    assert_eq!(parse_sha256(&hex(&digest)), Some(digest));
    assert_eq!(parse_sha256(&hex(&digest).to_uppercase()), Some(digest));
    assert_eq!(parse_sha256("abc"), None);
    assert_eq!(parse_sha256(&"g".repeat(64)), None);
    assert_eq!(format_size(1), "1 byte");
    assert_eq!(format_size(1023), "1.023 bytes");
    assert_eq!(format_size(1024), "1,0 KB");
    assert_eq!(format_size(2_621_440), "2,5 MB");
    assert_eq!(format_size(MAX_DOCUMENT_BYTES), "25,0 MB");
}

#[test]
fn replacement_requires_current_version_and_new_content() {
    assert_eq!(ensure_replacement(3, 3, &[1; 32], &[2; 32]), Ok(()));
    assert_eq!(
        ensure_replacement(2, 3, &[1; 32], &[2; 32]),
        Err(ReplacementError::Stale)
    );
    assert_eq!(
        ensure_replacement(3, 3, &[1; 32], &[1; 32]),
        Err(ReplacementError::Identical)
    );
    let a = uuid::Uuid::from_u128(1);
    let b = uuid::Uuid::from_u128(2);
    assert!(signature_applies(a, a));
    assert!(!signature_applies(a, b));
}

#[test]
fn codes_round_trip_and_messages_are_complete() {
    for rejection in Rejection::ALL {
        assert_eq!(Rejection::parse(rejection.as_str()), Some(rejection));
        let message = rejection.message();
        assert!(message.ends_with('.') && message.len() > 20, "{message}");
        assert!(!message.contains('\u{2014}') && !message.contains('\u{2013}'));
    }
    for category in DocumentCategory::ALL {
        assert_eq!(DocumentCategory::parse(category.as_str()), Some(category));
    }
    for status in UploadStatus::ALL {
        assert_eq!(UploadStatus::parse(status.as_str()), Some(status));
    }
    for kind in SignatureKind::ALL {
        assert_eq!(SignatureKind::parse(kind.as_str()), Some(kind));
    }
    for format in MediaFormat::ALL {
        assert_eq!(MediaFormat::from_mime(format.mime()), Some(format));
    }
    assert!(!MediaFormat::Pdf.previewable());
    assert!(MediaFormat::Png.previewable() && MediaFormat::Jpeg.previewable());
}
