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
        // Também dentro de fluxo de objetos compactado (lido como objetos).
        let mut objects = objects[..2].to_vec();
        objects.push(samples::stream_object(
            "/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode",
            &miniz_oxide::deflate::compress_to_vec_zlib(format!("3 0 << {name} >>").as_bytes(), 6),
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

/// Revisão da issue 10 (B1): o dicionário do fluxo é delimitado pela sintaxe do PDF.
/// Cada variante esconde JavaScript num fluxo de objetos compactado.
#[test]
fn stream_dictionary_is_found_by_syntax_not_by_loose_words() {
    let pad = format!("/Pad [{}]", "0 ".repeat(40_000));
    let cases: Vec<(&str, Vec<u8>, Rejection)> = vec![
        (
            "texto (obj) no dicionário",
            samples::pdf_hidden_object_stream(|d| format!("{d} /Type /ObjStm /X (obj)")),
            Rejection::ActiveContent,
        ),
        (
            "nome /Xobj no dicionário",
            samples::pdf_hidden_object_stream(|d| format!("{d} /Type /ObjStm /Xobj 1")),
            Rejection::ActiveContent,
        ),
        (
            "comentário com obj no dicionário",
            samples::pdf_hidden_object_stream(|d| format!("{d} /Type /ObjStm % obj\n")),
            Rejection::ActiveContent,
        ),
        (
            "dicionário maior que a janela de inspeção",
            samples::pdf_hidden_object_stream(|d| format!("{d} /Type /ObjStm {pad}")),
            Rejection::Uninspectable,
        ),
        (
            "fluxo de objetos sem /Type com nome /Image",
            samples::pdf_hidden_object_stream(|d| format!("{d} /Subtype /Image")),
            Rejection::ActiveContent,
        ),
        (
            "fluxo de objetos sem /Type nem nome",
            samples::pdf_hidden_object_stream(|d| d.to_owned()),
            Rejection::ActiveContent,
        ),
        (
            "fluxo de objetos sem /Type com preditor PNG",
            samples::pdf_predicted_object_stream(),
            Rejection::ActiveContent,
        ),
    ];
    let mut wrong = Vec::new();
    for (label, bytes, expected) in cases {
        let result = inspect(&named("x.pdf"), &bytes);
        println!("{label}: {result:?}");
        if result != Err(expected) {
            wrong.push(format!("{label}: {result:?}, esperado {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Revisão da issue 10 (B1): o que não pode ser delimitado com certeza é recusado, e
/// arquivos legítimos com imagens, preditor e comprimento indireto continuam aceitos.
#[test]
fn ambiguous_stream_structure_is_refused_and_legitimate_variants_pass() {
    let base = || samples::page_objects_for_tests();
    let with = |extra: Vec<u8>| {
        let mut objects = base();
        objects.push(extra);
        samples::pdf_from(&objects, "")
    };
    let flate = |text: &[u8]| miniz_oxide::deflate::compress_to_vec_zlib(text, 6);
    let pixels = [0x12_u8, 0x34, 0x56, 0x78, 0x9a];
    let ambiguous: Vec<(&str, Vec<u8>)> = vec![
        (
            "palavra stream em cadeia de texto",
            with(b"<< /Title (relatorio\nstream\nfinal) >>".to_vec()),
        ),
        (
            "stream sem dicionário imediatamente antes",
            with(b"<< /Length 3 >> 5 stream\nabc\nendstream".to_vec()),
        ),
        (
            "endstream dentro dos dados declarados",
            with(
                b"<< /Length 30 >>\nstream\nabc\nendstream\n<< /JS 1 >> 12345\nendstream".to_vec(),
            ),
        ),
        (
            "comprimento direto que não termina no endstream",
            with(b"<< /Length 2 >>\nstream\nabcdef\nendstream".to_vec()),
        ),
        (
            "codificação de imagem em fluxo que não é imagem",
            with(samples::stream_object("/Filter /DCTDecode", &pixels)),
        ),
        (
            "fluxo de objetos disfarçado de imagem",
            with(samples::stream_object(
                "/Subtype /Image /N 1 /First 4 /Filter /DCTDecode",
                &pixels,
            )),
        ),
        (
            "dados em arquivo externo",
            with(samples::stream_object("/F (dados.bin)", b"")),
        ),
        (
            "filtro repetido no dicionário",
            with(samples::stream_object(
                "/Filter /FlateDecode /Filter /ASCIIHexDecode",
                &flate(b"x"),
            )),
        ),
        (
            "parâmetros indiretos",
            with(samples::stream_object(
                "/Filter /FlateDecode /DecodeParms 9 0 R",
                &flate(b"x"),
            )),
        ),
        (
            "comprimento indireto",
            with(
                b"<< /Length 9 0 R /Filter /FlateDecode >>\nstream\n"
                    .iter()
                    .copied()
                    .chain(flate(b"BT ET"))
                    .chain(b"\nendstream".iter().copied())
                    .collect(),
            ),
        ),
        (
            "espaço além do fim de linha antes do endstream",
            with(b"<< /Length 3 >>\nstream\nabc \nendstream".to_vec()),
        ),
        ("cadeia sem fim", with(b"<< /Title (sem fim >>".to_vec())),
        ("dicionário sem fim", with(b"<< /Title (x)".to_vec())),
        ("fechamento solto", with(b"<< /A 1 >> >>".to_vec())),
    ];
    for (label, bytes) in ambiguous {
        assert_eq!(
            inspect(&named("x.pdf"), &bytes),
            Err(Rejection::Uninspectable),
            "{label}"
        );
    }
    let legitimate: Vec<(&str, Vec<u8>)> = vec![
        (
            "imagem JPEG declarada",
            with(samples::stream_object(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
                &pixels,
            )),
        ),
        (
            "imagem compactada com preditor",
            with(samples::stream_object(
                "/Subtype /Image /Width 1 /Height 1 /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors 3 /Columns 1 >>",
                &flate(&[2, 1, 2, 3]),
            )),
        ),
        (
            "tabelas de referências e objetos em fluxos compactados com preditor",
            samples::pdf_modern("Documento ficticio"),
        ),
        (
            "comentário no dicionário",
            with(
                format!(
                    "<< /Length {} % tamanho dos dados\n /Filter /FlateDecode >>\nstream\n",
                    flate(b"BT ET").len()
                )
                .bytes()
                .chain(flate(b"BT ET"))
                .chain(b"\nendstream".iter().copied())
                .collect(),
            ),
        ),
        (
            "texto com parênteses, escapes e nomes semelhantes",
            with(b"<< /Title (obra \\(fase 2\\) obj objeto) /Xobj (a) /Note <4f626a> >>".to_vec()),
        ),
    ];
    for (label, bytes) in legitimate {
        assert_eq!(
            inspect(&named("x.pdf"), &bytes).map(|i| i.format),
            Ok(MediaFormat::Pdf),
            "{label}"
        );
    }
}

fn refused(label: &str, bytes: &[u8], wrong: &mut Vec<String>) {
    let result = inspect(&named("x.pdf"), bytes).map(|i| i.format);
    println!("{label}: {result:?}");
    if !matches!(
        result,
        Err(Rejection::Uninspectable | Rejection::ActiveContent)
    ) {
        wrong.push(format!("{label}: {result:?}"));
    }
}

/// Revisão da correção da issue 10 (B1a): fluxo de objetos inteiro escondido nos dados
/// brutos de outro fluxo e alcançado pela tabela de referências em fluxo.
#[test]
fn object_stream_hidden_inside_raw_stream_data_is_refused() {
    let mut wrong = Vec::new();
    for (label, carrier) in [
        ("dentro de fluxo sem filtro", ""),
        (
            "dentro de imagem declarada",
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
        ),
    ] {
        let bytes = samples::pdf_object_inside_stream_data(carrier);
        // Nenhum nome ativo aparece em texto claro.
        for word in [&b"JavaScript"[..], b"OpenAction"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word), "{label}");
        }
        refused(label, &bytes, &mut wrong);
    }
    assert!(wrong.is_empty(), "aceitos: {wrong:#?}");
}

/// Revisão da correção da issue 10 (B1b): `/Length` indireto estende o fluxo além do
/// primeiro `endstream`, e o restante fica num comentário ou numa cadeia.
#[test]
fn indirect_length_hiding_the_rest_of_a_stream_is_refused() {
    let mut wrong = Vec::new();
    for tail in [
        samples::HiddenTail::Ascii85InComment,
        samples::HiddenTail::AsciiHexInComment,
        samples::HiddenTail::AsciiHexInString,
    ] {
        let bytes = samples::pdf_indirect_length_tail(tail);
        for word in [&b"JavaScript"[..], b"/AA"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word), "{tail:?}");
        }
        refused(&format!("{tail:?}"), &bytes, &mut wrong);
    }
    assert!(wrong.is_empty(), "aceitos: {wrong:#?}");
}

/// Decisão D2: arquivos e mídia incorporados, 3D e ações que enviam, importam ou
/// abrem arquivos são recusados, em texto claro e dentro de fluxo compactado.
#[test]
fn embedded_files_media_3d_and_file_actions_are_refused() {
    let mut wrong = Vec::new();
    for name in [
        "/Subtype /FileAttachment /FS << /Type /Filespec /F (planilha.bin) >>",
        "/Type /Filespec /F (planilha.bin) /EF << /F 9 0 R >>",
        "/Names << /EmbeddedFiles 9 0 R >>",
        "/Type /EmbeddedFile",
        "/Subtype /3D /3DD 9 0 R",
        "/3DD 9 0 R",
        "/Type /3D /Subtype /U3D",
        "/Subtype /PRC",
        "/OnInstantiate 10 0 R",
        "/Subtype /Screen",
        "/S /Rendition /R 9 0 R",
        "/Type /MediaClip",
        "/Subtype /Movie",
        "/Subtype /Sound",
        "/S /GoToE /T << /R /C >>",
        "/S /ImportData /F (dados.fdf)",
        "/S /SubmitForm /F (https://exemplo.invalid)",
        "/Subtype /RichMedia",
        "/S /Launch",
    ] {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
        ];
        objects.push(format!("<< {name} >>").into_bytes());
        refused(name, &samples::pdf_from(&objects, ""), &mut wrong);
        let mut objects = objects[..2].to_vec();
        objects.push(samples::stream_object(
            "/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode",
            &miniz_oxide::deflate::compress_to_vec_zlib(format!("3 0 << {name} >>").as_bytes(), 6),
        ));
        refused(
            &format!("{name} compactado"),
            &samples::pdf_from(&objects, ""),
            &mut wrong,
        );
    }
    assert!(wrong.is_empty(), "aceitos: {wrong:#?}");
}

/// A tabela de referências precisa apontar para objetos reconhecidos no nível superior,
/// e objeto comprimido precisa estar num fluxo de objetos inspecionado.
#[test]
fn cross_reference_must_point_to_recognized_objects() {
    let mut wrong = Vec::new();
    // Tabela clássica com um deslocamento deslocado em um byte.
    let mut shifted = samples::pdf("x");
    let table = shifted.windows(6).position(|w| w == b"\nxref\n").unwrap() + 1;
    let entry = table + "xref\n0 6\n0000000000 65535 f \n".len();
    let original = std::str::from_utf8(&shifted[entry..entry + 10])
        .unwrap()
        .parse::<usize>()
        .unwrap();
    shifted[entry..entry + 10].copy_from_slice(format!("{:010}", original + 1).as_bytes());
    refused("deslocamento clássico errado", &shifted, &mut wrong);
    // Objeto comprimido apontado para fluxo que não é fluxo de objetos.
    let page = samples::page_objects_for_tests();
    let bytes = samples::pdf_xref_stream(
        &[
            (1, page[0].clone()),
            (2, page[1].clone()),
            (4, page[3].clone()),
            (5, page[4].clone()),
        ],
        &[(3, 4, 0)],
    );
    refused("objeto comprimido em fluxo comum", &bytes, &mut wrong);
    // Objeto comprimido apontado para fluxo de objetos inexistente.
    let bytes = samples::pdf_xref_stream(
        &[
            (1, page[0].clone()),
            (2, page[1].clone()),
            (4, page[3].clone()),
            (5, page[4].clone()),
        ],
        &[(3, 9, 0)],
    );
    refused("objeto comprimido em fluxo inexistente", &bytes, &mut wrong);
    // Palavras de estrutura dentro de cadeia ou comentário.
    for (label, extra) in [
        ("endobj em cadeia", &b"<< /Title (fim endobj) >>"[..]),
        ("objeto em comentário", b"<< /A 1 >> % 9 0 obj\n"),
        ("trailer em cadeia", b"<< /Title (trailer) >>"),
        ("xref em comentário", b"<< /A 1 >> % xref\n"),
    ] {
        let mut objects = samples::page_objects_for_tests();
        objects.push(extra.to_vec());
        refused(label, &samples::pdf_from(&objects, ""), &mut wrong);
    }
    assert!(wrong.is_empty(), "aceitos: {wrong:#?}");
}

/// PDF moderno (fluxo de objetos e tabela de referências em fluxo) continua aceito.
#[test]
fn modern_pdf_with_object_and_cross_reference_streams_is_accepted() {
    let bytes = samples::pdf_modern("Documento ficticio moderno");
    assert_eq!(
        inspect(&named("x.pdf"), &bytes).map(|i| i.format),
        Ok(MediaFormat::Pdf)
    );
    assert!(!String::from_utf8_lossy(&bytes).contains("JavaScript"));
    // Revisão 010-fix2 (m2): catálogo com ação JavaScript dentro de fluxo de objetos
    // compactado é recusado pela verificação.
    assert_eq!(
        inspect(&named("x.pdf"), &samples::pdf_compressed_javascript()).map(|i| i.format),
        Err(Rejection::ActiveContent)
    );
}

/// Revisão 010-fix3 (I3): dados decodificados de fluxo que não é de objetos nunca são
/// lidos como estrutura; palavras como `trailer` ou `xref` no texto de uma página não
/// recusam o arquivo. A mesma palavra nos bytes do arquivo, fora da estrutura
/// reconhecida, continua recusada (ver os testes de reconstrução).
#[test]
fn structure_words_inside_decoded_streams_are_not_structure() {
    let with = |content: &[u8]| {
        let mut objects = samples::page_objects_for_tests();
        objects.push(samples::stream_object(
            "/Filter /FlateDecode",
            &miniz_oxide::deflate::compress_to_vec_zlib(content, 6),
        ));
        samples::pdf_from(&objects, "")
    };
    for content in [
        &b"BT (trailer de obra) Tj ET"[..],
        b"BT [(trailer)] TJ ET",
        b"BT (xref) Tj (endobj) Tj ET",
        b"BT (stream\n) Tj ET",
        b"BT ET\nendstream",
        b"BT (stream de obra 3 2) Tj ET",
    ] {
        assert_eq!(
            pdf::verify(&with(content), &std::sync::atomic::AtomicBool::new(false)),
            Ok(()),
            "{:?}",
            String::from_utf8_lossy(content)
        );
    }
    // Sem compactação, a palavra está nos bytes do arquivo e continua recusada.
    let mut objects = samples::page_objects_for_tests();
    objects.push(samples::stream_object("", b"BT ET trailer << >>"));
    assert_eq!(
        pdf::verify(
            &samples::pdf_from(&objects, ""),
            &std::sync::atomic::AtomicBool::new(false)
        ),
        Err(Rejection::Uninspectable)
    );
}

/// Revisão 010-fix2 (m1): chaves curtas (`/JS`, `/AA`, `/EF`, `/3D`) só valem em texto de
/// objetos e em fluxos de objetos. Em dados decodificados de outros fluxos (fontes,
/// perfis de cor, conteúdo), coincidências por acaso não recusam o arquivo; nomes longos
/// continuam recusados em qualquer fluxo.
#[test]
fn short_keys_in_binary_stream_data_do_not_refuse_the_file() {
    let with = |data: &[u8]| {
        let mut objects = samples::page_objects_for_tests();
        objects.push(samples::stream_object(
            "/Length1 40 /Filter /FlateDecode",
            &miniz_oxide::deflate::compress_to_vec_zlib(data, 6),
        ));
        samples::pdf_from(&objects, "")
    };
    assert_eq!(
        inspect(
            &named("x.pdf"),
            &with(b"\x00\x01/JS \x02/AA\x00/EF /3D\xff")
        )
        .map(|i| i.format),
        Ok(MediaFormat::Pdf)
    );
    assert_eq!(
        inspect(&named("x.pdf"), &with(b"\x00/JavaScript \x01")),
        Err(Rejection::ActiveContent)
    );
}

/// Revisão 010-fix2 (I1): conferências que eram quadráticas terminam rápido, e o
/// orçamento de passos corta a verificação.
#[test]
fn hostile_structures_are_checked_in_linear_time_and_within_the_step_budget() {
    let started = std::time::Instant::now();
    assert_eq!(
        pdf::inspect_limited(
            &samples::pdf_many_tables(200_000, 250_000),
            MAX_EXPANDED_BYTES
        ),
        Err(Rejection::Uninspectable)
    );
    assert_eq!(
        pdf::inspect_limited(&samples::pdf_huge_trailer(300_000), MAX_EXPANDED_BYTES),
        Ok(())
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    let bytes = samples::pdf("x");
    assert_eq!(
        pdf::verify_with(&bytes, MAX_EXPANDED_BYTES, pdf::MAX_STEPS, None),
        Ok(())
    );
    assert_eq!(
        pdf::verify_with(&bytes, MAX_EXPANDED_BYTES, 10, None),
        Err(Rejection::Uninspectable)
    );
    let cancel = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(pdf::verify(&bytes, &cancel), Err(Rejection::Uninspectable));
}

/// Revisão 010-fix2 (B1): a verificação estrutural sozinha aceita as construções que só
/// a reconstrução da tabela por expressão regular (pdf.js) enxerga. Por isso ela deixou
/// de ser a garantia: o arquivo entregue é sempre a cópia regravada (decisão 0007), e os
/// testes da cópia ficam em `canteiro-application` (`pdf_copy`).
#[test]
fn verifier_alone_accepts_reconstruction_constructions() {
    for hidden in [
        samples::Hidden::Comment,
        samples::Hidden::String,
        samples::Hidden::EndobjInString,
        samples::Hidden::FalseStartxref,
    ] {
        assert_eq!(
            pdf::inspect(&samples::pdf_reconstruction(hidden)),
            Ok(()),
            "{hidden:?}"
        );
    }
}

/// A preparação de PDF entrega a cópia, e a cópia passa pela verificação estrutural.
#[test]
fn preparation_serves_the_copy_and_verifies_it() {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let clean = samples::pdf("x");
    let prepared = prepare(
        &named("x.pdf"),
        &samples::pdf_generator_style(samples::Generator::Quartz, "x"),
        |_| Ok(clean.clone()),
        &cancel,
    )
    .unwrap();
    assert_eq!(prepared.served.as_deref(), Some(clean.as_slice()));
    // Cópia recusada pela verificação: arquivo recusado.
    assert_eq!(
        prepare(
            &named("x.pdf"),
            &clean,
            |_| Ok(samples::pdf_compressed_javascript()),
            &cancel
        ),
        Err(Rejection::ActiveContent)
    );
    // Falha da cópia: arquivo recusado com o motivo dela.
    assert_eq!(
        prepare(
            &named("x.pdf"),
            &clean,
            |_| Err(Rejection::Encrypted),
            &cancel
        ),
        Err(Rejection::Encrypted)
    );
    // Formato e extensão continuam conferidos antes da cópia.
    assert_eq!(
        prepare(&named("x.png"), &clean, |_| unreachable!(), &cancel),
        Err(Rejection::FormatMismatch)
    );
    let mut trailing = clean.clone();
    trailing.extend_from_slice(b"MZ");
    assert_eq!(
        prepare(&named("x.pdf"), &trailing, |_| unreachable!(), &cancel),
        Err(Rejection::TrailingData)
    );
    // Imagens são entregues como enviadas.
    let png = prepare(
        &named("a.png"),
        &samples::png(4, 3),
        |_| unreachable!(),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        (png.format, png.dimensions, png.served),
        (MediaFormat::Png, Some((4, 3)), None)
    );
    let big = vec![b'%'; (MAX_SERVED_BYTES + 1) as usize];
    assert_eq!(
        prepare(&named("x.pdf"), &clean, |_| Ok(big), &cancel),
        Err(Rejection::Uninspectable)
    );
}
