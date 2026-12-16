//! Cópia segura de PDF: construções hostis das revisões da issue 10, estilos de
//! geradores reais e limites de recursos. Todos os arquivos são fictícios, montados em
//! memória.
use super::*;
use canteiro_domain::documents::{
    DocumentName, MediaFormat, Prepared, pdf, prepare,
    samples::{self, Generator, Hidden, HiddenTail},
};
use std::time::{Duration, Instant};

fn copy(bytes: &[u8]) -> Result<Vec<u8>, Rejection> {
    rewrite(bytes, &AtomicBool::new(false))
}

/// Caminho completo do servidor: conferência de formato, cópia e verificação da cópia.
fn pipeline(bytes: &[u8]) -> Result<Prepared, Rejection> {
    let cancel = AtomicBool::new(false);
    prepare(
        &DocumentName::parse("arquivo.pdf").unwrap(),
        bytes,
        |original| rewrite(original, &cancel),
        &cancel,
    )
}

/// Nomes e textos que não podem existir na cópia, nem nos dados decodificados.
const ACTIVE: [&[u8]; 22] = [
    b"JavaScript",
    b"/JS",
    b"OpenAction",
    b"/AA",
    b"EmbeddedFile",
    b"/EF",
    b"FileAttachment",
    b"Launch",
    b"/URI",
    b"AcroForm",
    b"XFA",
    b"/Names",
    b"/Annots",
    b"RichMedia",
    b"/Outlines",
    b"/Metadata",
    b"SubmitForm",
    b"/Info",
    b"app.alert",
    b"/Encrypt",
    b"ObjStm",
    b"/XRef",
];

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Bytes da cópia mais os dados decodificados de cada fluxo (lidos por outro leitor,
/// não pelo código da cópia).
fn everything(copy: &[u8]) -> Vec<u8> {
    let mut all = copy.to_vec();
    let doc = Document::load_mem(copy).expect("a cópia é um PDF legível");
    for object in doc.objects.values() {
        if let Object::Stream(s) = object
            && let Ok(data) = s.decompressed_content()
        {
            all.extend_from_slice(&data);
        }
    }
    all
}

fn assert_clean(label: &str, copy: &[u8]) {
    let all = everything(copy);
    for word in ACTIVE {
        assert!(
            !contains(&all, word),
            "{label}: a cópia contém {}",
            String::from_utf8_lossy(word)
        );
    }
    // Canônica: um único `xref`, um único `startxref`, nenhum comentário além do
    // cabeçalho e de `%%EOF`, todo `/Length` direto.
    let count = |w: &[u8]| copy.windows(w.len()).filter(|x| *x == w).count();
    assert_eq!(count(b"startxref"), 1, "{label}");
    assert_eq!(count(b"\nxref\n"), 1, "{label}");
    assert_eq!(count(b"%%EOF"), 1, "{label}");
    assert!(copy.starts_with(b"%PDF-1.7\n1 0 obj\n"), "{label}");
    assert!(!contains(copy, b"/Length 0 R"), "{label}");
    let doc = Document::load_mem(copy).unwrap();
    for object in doc.objects.values() {
        if let Object::Stream(s) = object {
            assert!(
                matches!(s.dict.get(b"Length"), Ok(Object::Integer(_))),
                "{label}: /Length indireto"
            );
        }
    }
}

/// Resultado aceitável para uma construção hostil: recusa, ou cópia aceita pela
/// verificação estrutural e sem nenhum conteúdo ativo.
fn refused_or_clean(label: &str, bytes: &[u8]) -> String {
    match pipeline(bytes) {
        Err(rejection) => format!("{label}: recusado ({})", rejection.as_str()),
        Ok(prepared) => {
            let served = prepared.served.expect("PDF sempre tem cópia");
            assert_clean(label, &served);
            assert_eq!(pdf::verify(&served, &AtomicBool::new(false)), Ok(()));
            format!("{label}: aceito como cópia limpa ({} bytes)", served.len())
        }
    }
}

fn hostile_corpus() -> Vec<(&'static str, Vec<u8>)> {
    let mut corpus = vec![
        (
            "B1 rodada 3: cabeçalho de objeto em comentário, sem tabela",
            samples::pdf_reconstruction(Hidden::Comment),
        ),
        (
            "B1 rodada 3: cabeçalho de objeto em cadeia, sem tabela",
            samples::pdf_reconstruction(Hidden::String),
        ),
        (
            "B1 rodada 3: .endobj. e cabeçalho em cadeia, sem tabela",
            samples::pdf_reconstruction(Hidden::EndobjInString),
        ),
        (
            "B1 rodada 3: tabela válida e %startxref falso",
            samples::pdf_reconstruction(Hidden::FalseStartxref),
        ),
        (
            "B1 rodada 2 (B1a): fluxo de objetos dentro de dados de imagem",
            samples::pdf_object_inside_stream_data(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray",
            ),
        ),
        (
            "B1 rodada 2 (B1a): fluxo de objetos dentro de dados de fluxo comum",
            samples::pdf_object_inside_stream_data(""),
        ),
        (
            "rodada 1: JavaScript em fluxo de objetos compactado",
            samples::pdf_compressed_javascript(),
        ),
        (
            "rodada 1: ação com nome disfarçado por #xx",
            samples::pdf_disguised_launch(),
        ),
        (
            "rodada 1: /AA em filtros encadeados",
            samples::pdf_chained_additional_actions(),
        ),
        (
            "rodada 1: fluxo de objetos com preditor PNG",
            samples::pdf_predicted_object_stream(),
        ),
        (
            "rodada 1: fluxo de objetos sem /Type",
            samples::pdf_hidden_object_stream(|d| d.to_owned()),
        ),
    ];
    for tail in [
        HiddenTail::Ascii85InComment,
        HiddenTail::AsciiHexInComment,
        HiddenTail::AsciiHexInString,
    ] {
        corpus.push((
            "B1 rodada 2 (B1b): /Length indireto escondendo o resto do fluxo",
            samples::pdf_indirect_length_tail(tail),
        ));
    }
    // Rodada 2: anexos, mídia, 3D, formulário e ações em catálogo, página e anotação.
    for (label, catalog, page_extra) in [
        (
            "rodada 2: arquivo incorporado e anexo em anotação",
            "/Names << /EmbeddedFiles << /Names [(a.exe) 7 0 R] >> >>",
            "/Annots [8 0 R]",
        ),
        (
            "rodada 2: formulário XFA e envio de formulário",
            "/AcroForm << /XFA 7 0 R /Fields [] >>",
            "/AA << /O << /S /SubmitForm /F (https://exemplo.invalid) >> >>",
        ),
        (
            "rodada 2: ação JavaScript na abertura e esquema de tópicos",
            "/OpenAction << /S /JavaScript /JS (app.alert\\(1\\)) >> /Outlines 7 0 R",
            "/Annots [8 0 R]",
        ),
    ] {
        let mut objects = samples::page_objects_for_tests();
        objects[0] = format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes();
        objects[2] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> {page_extra} >>"
        )
        .into_bytes();
        objects.push(b"<< /Type /Filespec /F (a.exe) /EF << /F 9 0 R >> >>".to_vec());
        objects.push(b"<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 10 10] /FS 7 0 R /AA << /E << /S /Launch /F (calc.exe) >> >> /A << /S /URI /URI (https://exemplo.invalid) >> >>".to_vec());
        objects.push(samples::stream_object(
            "/Type /EmbeddedFile",
            b"MZ programa ficticio",
        ));
        corpus.push((label, samples::pdf_from(&objects, "")));
    }
    corpus
}

/// Antes desta rodada, a verificação estrutural era a única barreira, aplicada ao
/// original. As construções B1 da revisão 010-fix2 passavam por ela (registro do estado
/// anterior). Agora o original nunca é entregue: só a cópia, que precisa passar pela
/// mesma verificação e não pode conter conteúdo ativo.
#[test]
fn hostile_constructions_are_refused_or_become_clean_copies() {
    let mut log = Vec::new();
    for hidden in [
        Hidden::Comment,
        Hidden::String,
        Hidden::EndobjInString,
        Hidden::FalseStartxref,
    ] {
        let bytes = samples::pdf_reconstruction(hidden);
        // Estado anterior: a verificação do original aceitava a construção.
        assert_eq!(
            pdf::verify(&bytes, &AtomicBool::new(false)),
            Ok(()),
            "{hidden:?}"
        );
        log.push(format!(
            "verificação estrutural do original ({hidden:?}): aceito (estado anterior)"
        ));
    }
    for (label, bytes) in hostile_corpus() {
        log.push(refused_or_clean(label, &bytes));
    }
    for line in &log {
        println!("{line}");
    }
}

/// A lista de permissão sozinha, sem a verificação estrutural depois dela, já não deixa
/// conteúdo ativo na cópia: a verificação é segunda barreira, não a garantia.
#[test]
fn the_copy_alone_has_no_active_content_before_any_verification() {
    let mut copied = 0;
    for (label, bytes) in hostile_corpus() {
        if let Ok(out) = copy(&bytes) {
            assert_clean(label, &out);
            copied += 1;
        }
    }
    // Ao menos as construções com catálogo, página e anotação ativos são copiadas.
    assert!(copied >= 3, "{copied}");
}

#[test]
fn reconstruction_construction_loses_every_active_object_in_the_copy() {
    // A leitura tolerante reconstrói a tabela e pode até enxergar o catálogo escondido;
    // a cópia só tem páginas, sem `/OpenAction`.
    for hidden in [
        Hidden::Comment,
        Hidden::String,
        Hidden::EndobjInString,
        Hidden::FalseStartxref,
    ] {
        let bytes = samples::pdf_reconstruction(hidden);
        let out = copy(&bytes).unwrap_or_default();
        if !out.is_empty() {
            assert_clean(&format!("{hidden:?}"), &out);
        }
    }
}

#[test]
fn files_without_cross_reference_table_are_copied_with_a_single_table() {
    let prepared = pipeline(&samples::pdf_without_xref("Documento ficticio")).unwrap();
    let served = prepared.served.unwrap();
    assert_clean("sem tabela", &served);
    assert!(contains(&everything(&served), b"Documento ficticio"));
}

#[test]
fn common_generator_styles_are_accepted_and_rewritten() {
    for generator in [
        Generator::Quartz,
        Generator::LibreOffice,
        Generator::Cairo,
        Generator::Ghostscript,
    ] {
        let original = samples::pdf_generator_style(generator, "Memorial ficticio");
        // A verificação do original sozinha recusava `/Length` indireto (I2).
        let before = pdf::verify(&original, &AtomicBool::new(false));
        assert!(before.is_err(), "{generator:?}");
        println!("{generator:?}: verificação do original sozinha: {before:?}; agora: cópia aceita");
        let prepared = pipeline(&original).unwrap_or_else(|e| panic!("{generator:?}: {e:?}"));
        assert_eq!(prepared.format, MediaFormat::Pdf);
        let served = prepared.served.unwrap();
        assert_clean(&format!("{generator:?}"), &served);
        let all = everything(&served);
        assert!(contains(&all, b"Memorial ficticio"), "{generator:?}");
        assert!(
            contains(&served, b"/MediaBox [0 0 595.28 841.89]"),
            "{generator:?}"
        );
        assert!(contains(&served, b"/BaseFont /Helvetica"), "{generator:?}");
    }
}

#[test]
fn rewriting_the_copy_gives_the_same_copy() {
    let mut inputs = vec![
        samples::pdf("Documento ficticio"),
        samples::pdf_modern("Documento ficticio"),
        samples::pdf_without_xref("Documento ficticio"),
        samples::pdf_pages(3),
    ];
    for generator in [
        Generator::Quartz,
        Generator::LibreOffice,
        Generator::Cairo,
        Generator::Ghostscript,
    ] {
        inputs.push(samples::pdf_generator_style(generator, "Memorial ficticio"));
    }
    for (index, input) in inputs.iter().enumerate() {
        let first = copy(input).unwrap();
        let second = copy(&first).unwrap();
        assert_eq!(first, second, "entrada {index}");
    }
}

#[test]
fn page_tree_is_flattened_with_inherited_attributes() {
    let mut objects = samples::page_objects_for_tests();
    // Recursos, tamanho e rotação herdados do nó intermediário.
    objects[1] = b"<< /Type /Pages /Kids [6 0 R] /Count 1 /Rotate 450 >>".to_vec();
    objects[2] = b"<< /Type /Page /Parent 6 0 R /Contents 4 0 R >>".to_vec();
    objects.push(b"<< /Type /Pages /Parent 2 0 R /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 400] /Resources << /Font << /F1 5 0 R >> /Properties << /P1 << /Type /OCG >> >> >> >>".to_vec());
    let out = copy(&samples::pdf_from(&objects, "")).unwrap();
    assert_clean("herança", &out);
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("/Type /Pages /Kids [3 0 R] /Count 1"),
        "{text}"
    );
    assert!(text.contains("/MediaBox [0 0 300 400]"), "{text}");
    assert!(text.contains("/Rotate 90"), "{text}");
    assert!(text.contains("/Font << /F1 4 0 R >>"), "{text}");
    assert!(!text.contains("Properties"), "{text}");
    assert!(!text.contains("OCG"), "{text}");
}

#[test]
fn whitelisted_resources_survive_and_unknown_keys_are_dropped() {
    let mut objects = samples::page_objects_for_tests();
    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R /Fm1 7 0 R /Ps 8 0 R >> /ExtGState << /G1 << /CA 0.5 /SMask /None /Desconhecida (x) >> >> /ColorSpace << /Cs1 [/ICCBased 9 0 R] >> >> /PieceInfo << >> /Thumb 6 0 R >>".to_vec();
    objects.push(samples::stream_object(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Metadata 9 0 R /OC 9 0 R /Alternates []",
        b"\x80",
    ));
    objects.push(samples::stream_object(
        "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Ref << /F (outro.pdf) /Page 0 >> /OPI << >>",
        b"0 0 m 10 10 l S",
    ));
    objects.push(samples::stream_object(
        "/Type /XObject /Subtype /PS",
        b"(postscript) print",
    ));
    objects.push(samples::stream_object(
        "/N 1 /Metadata 6 0 R",
        b"perfil ficticio",
    ));
    let out = copy(&samples::pdf_from(&objects, "")).unwrap();
    assert_clean("recursos", &out);
    let text = String::from_utf8_lossy(&out).into_owned();
    for expected in [
        "/Im1",
        "/Fm1",
        "/Subtype /Image",
        "/Subtype /Form",
        "/BBox [0 0 10 10]",
        "/CA 0.5",
        "/SMask /None",
        "/ICCBased",
        "/N 1",
    ] {
        assert!(text.contains(expected), "falta {expected}: {text}");
    }
    for dropped in [
        "/Ps",
        "PostScript",
        "/PS",
        "Desconhecida",
        "PieceInfo",
        "Thumb",
        "/Ref",
        "OPI",
        "/OC ",
        "Alternates",
    ] {
        assert!(!text.contains(dropped), "sobrou {dropped}: {text}");
    }
}

#[test]
fn unsupported_or_damaged_files_are_refused() {
    for (label, bytes, expected) in [
        (
            "protegido por senha",
            samples::pdf_encrypted(),
            Rejection::Encrypted,
        ),
        (
            "sem catálogo",
            b"%PDF-1.7\n1 0 obj << >> endobj\n%%EOF\n".to_vec(),
            Rejection::Uninspectable,
        ),
        (
            "lixo",
            b"%PDF-1.7\n)))(((<<<<\n%%EOF\n".to_vec(),
            Rejection::Uninspectable,
        ),
        (
            "sem páginas",
            samples::pdf_from(
                &[
                    b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                    b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
                ],
                "",
            ),
            Rejection::Uninspectable,
        ),
        (
            "filtro desconhecido no conteúdo",
            {
                let mut objects = samples::page_objects_for_tests();
                objects[3] = samples::stream_object("/Filter /Inventado", b"dados");
                samples::pdf_from(&objects, "")
            },
            Rejection::Uninspectable,
        ),
        (
            "dados externos",
            {
                let mut objects = samples::page_objects_for_tests();
                objects[3] = samples::stream_object("/F (fora.bin)", b"");
                samples::pdf_from(&objects, "")
            },
            Rejection::Uninspectable,
        ),
        (
            "bomba de descompressão no conteúdo",
            {
                let mut objects = samples::page_objects_for_tests();
                objects[3] = samples::stream_object(
                    "/Filter /FlateDecode",
                    &miniz_oxide::deflate::compress_to_vec_zlib(
                        &vec![b' '; MAX_EXPANDED_BYTES + 1],
                        9,
                    ),
                );
                samples::pdf_from(&objects, "")
            },
            Rejection::Uninspectable,
        ),
    ] {
        assert_eq!(pipeline(&bytes).map(|_| ()), Err(expected), "{label}");
    }
}

#[test]
fn page_tree_cycles_and_too_many_pages_are_refused() {
    let mut objects = samples::page_objects_for_tests();
    objects[1] = b"<< /Type /Pages /Kids [2 0 R 3 0 R] /Count 2 >>".to_vec();
    assert_eq!(
        copy(&samples::pdf_from(&objects, "")),
        Err(Rejection::Uninspectable)
    );
    let started = Instant::now();
    assert_eq!(
        copy(&samples::pdf_pages(MAX_PAGES + 1)),
        Err(Rejection::Uninspectable)
    );
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(copy(&samples::pdf_pages(50)).is_ok());
}

#[test]
fn cancellation_and_step_budget_stop_the_work() {
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        rewrite(&samples::pdf("x"), &cancelled),
        Err(Rejection::Uninspectable)
    );
    assert_eq!(
        pdf::verify(&samples::pdf("x"), &cancelled),
        Err(Rejection::Uninspectable)
    );
    // Orçamento de passos esgotado no meio da cópia.
    let free = AtomicBool::new(false);
    let pages = samples::pdf_pages(50);
    assert!(rewrite_with(&pages, &free, MAX_STEPS).is_ok());
    assert_eq!(
        rewrite_with(&pages, &free, 100),
        Err(Rejection::Uninspectable)
    );
}

/// Revisão 010-fix2 (I1): construções que custavam minutos ou horas de processador
/// terminam rápido, com recusa. O limite de tempo é folgado para compilação de teste.
#[test]
fn hostile_files_finish_quickly_with_refusal() {
    let many = samples::pdf_many_tables(200_000, 250_000);
    let started = Instant::now();
    assert_eq!(
        pdf::verify(&many, &AtomicBool::new(false)),
        Err(Rejection::Uninspectable)
    );
    assert_eq!(pipeline(&many).map(|_| ()), Err(Rejection::Uninspectable));
    let elapsed = started.elapsed();
    println!("muitas tabelas ({} bytes): {elapsed:?}", many.len());
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");

    let trailer = samples::pdf_huge_trailer(300_000);
    let started = Instant::now();
    // A verificação do original confere as chaves com um conjunto (antes: quadrático).
    let verified = pdf::verify(&trailer, &AtomicBool::new(false));
    let copied = pipeline(&trailer);
    let elapsed = started.elapsed();
    println!(
        "trailer com 300 mil chaves ({} bytes): verificação {:?}, cópia {}, {elapsed:?}",
        trailer.len(),
        verified,
        if copied.is_ok() { "limpa" } else { "recusada" }
    );
    if let Ok(prepared) = copied {
        assert_clean("trailer enorme", &prepared.served.unwrap());
    }
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
}
