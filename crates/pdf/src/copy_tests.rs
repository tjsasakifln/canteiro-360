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

/// Revisão 010-fix3 (I2): carga do CVE-2024-4367 (pdf.js anterior a 4.2.67), cadeia
/// dentro de `/FontMatrix`, em fonte Type 1 e em fonte Type 3. A cadeia não chega à
/// cópia; valores de tipo errado em outras chaves também ficam fora.
#[test]
fn typed_values_drop_the_font_matrix_payload_and_wrong_types() {
    let payload = "(0\\); alert\\('canteiro'\\))";
    let mut objects = samples::page_objects_for_tests();
    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F3 6 0 R >> /ProcSet [/PDF (texto)] >> >>".to_vec();
    objects[4] = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontMatrix [1 2 3 4 5 {payload}] /Widths [500 (larga) 600] /FirstChar (a) >>"
    )
    .into_bytes();
    objects.push(
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [0.001 0 0 0.001 0 {payload}] /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a (b)] >> /FirstChar 97 /LastChar 97 /Widths [1000] >>"
        )
        .into_bytes(),
    );
    objects.push(samples::stream_object("", b"1000 0 d0"));
    let out = copy(&samples::pdf_from(&objects, "")).unwrap();
    assert_clean("CVE-2024-4367", &out);
    let all = everything(&out);
    for absent in [
        &b"alert"[..],
        b"canteiro",
        b"larga",
        b"texto",
        b"FontMatrix",
    ] {
        assert!(
            !contains(&all, absent),
            "sobrou {}",
            String::from_utf8_lossy(absent)
        );
    }
    let text = String::from_utf8_lossy(&out);
    // Valores do tipo certo continuam: largura da Type 3, caixa da Type 3 e nome base.
    for kept in [
        "/Widths [1000]",
        "/FontBBox [0 0 1 1]",
        "/BaseFont /Helvetica",
        "/CharProcs",
    ] {
        assert!(text.contains(kept), "falta {kept}: {text}");
    }
    // Matriz correta de fonte Type 3 continua; em fonte Type 1, nem a correta.
    objects[5] = b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [1000] >>".to_vec();
    objects[4] =
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontMatrix [0.001 0 0 0.001 0 0] >>"
            .to_vec();
    let out = copy(&samples::pdf_from(&objects, "")).unwrap();
    let text = String::from_utf8_lossy(&out);
    assert_eq!(
        text.matches("/FontMatrix [0.001 0 0 0.001 0 0]").count(),
        1,
        "{text}"
    );
    assert!(text.contains("/Differences [97 /a]"), "{text}");
}

/// Revisão 010-fix3 (B2): cópia que ampliaria a memória (cadeia longa referida muitas
/// vezes, lista grande referida muitas vezes) é recusada pelo limite de bytes da cópia,
/// com memória e tempo limitados.
#[test]
fn amplification_by_references_is_refused_by_the_copy_size_limit() {
    let mut big = b"<".to_vec();
    big.extend(std::iter::repeat_n(b'4', 2 * 11 * 1024 * 1024));
    big.push(b'>');
    let mut list = b"[".to_vec();
    list.extend(std::iter::repeat_n(b"0 ".as_slice(), 1_000_000).flatten());
    list.push(b']');
    // Tipo errado: a referência a cadeia ou lista em `/Widths` (números) e `/FontName`
    // (nome) não é copiada; nada é ampliado.
    for (label, target, times) in [
        (
            "cadeia de 11 MiB referida 10 mil vezes",
            big.clone(),
            10_000,
        ),
        (
            "lista de 1 milhão de inteiros referida 39 vezes",
            list.clone(),
            39,
        ),
    ] {
        let mut objects = samples::page_objects_for_tests();
        let references = vec!["6 0 R"; times].join(" ");
        objects[4] = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 0 /Widths [{references}] /FontName 6 0 R >>"
        )
        .into_bytes();
        objects.push(target);
        let bytes = samples::pdf_from(&objects, "");
        let started = Instant::now();
        let out = copy(&bytes).unwrap();
        println!(
            "{label} em chave de outro tipo ({} bytes): cópia de {} bytes em {:?}",
            bytes.len(),
            out.len(),
            started.elapsed()
        );
        assert!(out.len() < 64 * 1024, "{label}: {}", out.len());
        assert!(started.elapsed() < Duration::from_secs(20));
    }
    // Tipo certo: cadeia do tamanho máximo de texto (32 KiB; a de 11 MiB já não é texto
    // aceito, revisão 010-fix4, m4) como `/FontFamily` de 10 mil fontes diretas, e a mesma
    // lista como larguras de fonte CID (`/W`) referida 39 vezes. O limite de bytes da
    // cópia recusa antes de ampliar.
    let mut longest = b"<".to_vec();
    longest.extend(std::iter::repeat_n(b'4', 2 * crate::copy::MAX_TEXT));
    longest.push(b'>');
    let fonts: String = (0..10_000)
        .map(|n| format!("/F{n} << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontDescriptor << /Type /FontDescriptor /FontName /Helvetica /FontFamily 6 0 R >> >> "))
        .collect();
    let references = vec!["6 0 R"; 39].join(" ");
    for (label, page, font, target) in [
        (
            "cadeia de 32 KiB como texto de 10 mil fontes",
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << {fonts}>> >> >>"),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            longest,
        ),
        (
            "lista de 1 milhão de números como larguras CID referida 39 vezes",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Fic /W [0 {references}] >>"),
            list,
        ),
    ] {
        let mut objects = samples::page_objects_for_tests();
        objects[2] = page.into_bytes();
        objects[4] = font.into_bytes();
        objects.push(target);
        let bytes = samples::pdf_from(&objects, "");
        let started = Instant::now();
        let result = copy(&bytes);
        let elapsed = started.elapsed();
        println!(
            "{label} ({} bytes): {:?} em {elapsed:?}",
            bytes.len(),
            result.as_ref().map(Vec::len)
        );
        assert_eq!(result, Err(Rejection::Uninspectable), "{label}");
        assert!(elapsed < Duration::from_secs(20), "{label}: {elapsed:?}");
    }
}

/// Revisão 010-fix3 (I3): texto de página com palavras de estrutura é aceito no caminho
/// completo (cópia e verificação da cópia).
#[test]
fn page_text_with_structure_words_is_accepted() {
    for text in ["trailer de obra", "xref", "endobj endstream", "stream"] {
        let prepared = pipeline(&samples::pdf(text)).unwrap_or_else(|r| panic!("{text}: {r:?}"));
        assert_clean(text, &prepared.served.unwrap());
    }
    let mut objects = samples::page_objects_for_tests();
    objects[3] = samples::stream_object(
        "",
        b"BT /F1 12 Tf 72 720 Td [(trailer)] TJ (trailer de obra) Tj ET",
    );
    assert!(pipeline(&samples::pdf_from(&objects, "")).is_ok());
}

/// Revisão 010-fix3 (I3): dados de imagem copiados como estão que formariam palavra de
/// estrutura ou nome ativo nos bytes da cópia vão em hexadecimal; a cópia é aceita e
/// copiar a cópia dá a mesma cópia.
#[test]
fn image_bytes_that_look_like_structure_are_shielded() {
    let mut objects = samples::page_objects_for_tests();
    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /XObject << /Im1 6 0 R >> >> >>".to_vec();
    objects.push(samples::stream_object(
        "/Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode",
        b"\xff\xd8 1 0 obj /JavaScript trailer \xff\xd9",
    ));
    let prepared = pipeline(&samples::pdf_from(&objects, "")).unwrap();
    let served = prepared.served.unwrap();
    let text = String::from_utf8_lossy(&served);
    assert!(
        text.contains("/Filter [/ASCIIHexDecode /DCTDecode]"),
        "{text}"
    );
    assert!(!contains(&served, b"JavaScript") && !contains(&served, b"trailer <"));
    let again = copy(&served).unwrap();
    assert_eq!(again, served);
}

/// Revisão 010-fix3 (m3): o limite de fluxos da verificação comporta a maior cópia
/// aceita (10.000 páginas com conteúdo, imagem, máscara e fonte próprias).
#[test]
fn stream_limit_matches_the_page_limit() {
    const { assert!(MAX_PDF_STREAMS >= 4 * MAX_PAGES) };
}

/// Revisão 010-fix4 (I4): toda cópia produzida passa pela conferência do pai (leitura
/// estrita e regravação idêntica), inclusive as dos estilos de geradores reais.
#[test]
fn every_copy_conforms_when_read_strictly() {
    let mut inputs = vec![
        samples::pdf("Documento ficticio"),
        samples::pdf_modern("Documento ficticio"),
        samples::pdf_without_xref("Documento ficticio"),
        samples::pdf_pages(3),
        samples::pdf_predicted_object_stream(),
    ];
    for generator in [
        Generator::Quartz,
        Generator::LibreOffice,
        Generator::Cairo,
        Generator::Ghostscript,
    ] {
        inputs.push(samples::pdf_generator_style(generator, "Memorial ficticio"));
    }
    let free = AtomicBool::new(false);
    for (index, input) in inputs.iter().enumerate() {
        let Ok(first) = copy(input) else { continue };
        conforms(&first, &free).unwrap_or_else(|r| panic!("entrada {index}: {r:?}"));
    }
}

/// Revisão 010-fix4 (I4): cópia forjada por um filho comprometido ou de outra versão é
/// recusada pela conferência do pai, sem o leitor completo: carga do CVE-2024-4367 em
/// fonte Type 1, chave fora da lista, objeto solto, cadeia literal (fora da forma
/// canônica), tabela de referências que não confere, dados depois do fim e o original
/// em vez da cópia.
#[test]
fn forged_copies_do_not_conform() {
    let free = AtomicBool::new(false);
    // Página sem conteúdo: a cópia não tem fluxo e pode ser montada como texto.
    let mut objects = samples::page_objects_for_tests();
    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> >>".to_vec();
    let good = copy(&samples::pdf_from(&objects, "")).unwrap();
    let text = String::from_utf8(good.clone()).unwrap();
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    assert!(text.contains(font), "{text}");
    // Troca de objeto sem mudar o tamanho total não é possível em geral: a cópia forjada
    // é montada de novo com tabela correta pela escrita canônica do próprio teste.
    let forge = |object: &str| -> Vec<u8> {
        let objects: Vec<String> = text
            .split(" 0 obj\n")
            .skip(1)
            .map(|chunk| chunk.split("\nendobj\n").next().unwrap().to_owned())
            .map(|body| {
                if body == font {
                    object.to_owned()
                } else {
                    body
                }
            })
            .collect();
        canonical_for_tests(&objects, 1)
    };
    // A própria montagem do teste reproduz a cópia verdadeira.
    assert_eq!(forge(font), good);
    for (label, forged) in [
        (
            "cadeia em /FontMatrix de fonte Type 1",
            forge(
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FontMatrix [1 2 3 4 5 <30293B616C65727428292F2F>] >>",
            ),
        ),
        (
            "chave fora da lista",
            forge("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /URI <68747470> >>"),
        ),
        (
            "subtipo fora da norma",
            forge("<< /Type /Font /Subtype /Bogus /BaseFont /Helvetica >>"),
        ),
        (
            "cadeia literal",
            forge("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar (a) >>"),
        ),
        (
            "original em vez da cópia",
            samples::pdf("Documento ficticio"),
        ),
        (
            "dados depois do fim",
            [good.clone(), b"%extra\n".to_vec()].concat(),
        ),
        (
            "tabela de referências deslocada",
            String::from_utf8_lossy(&good)
                .replacen("0000000009 00000 n", "0000000010 00000 n", 1)
                .into_bytes(),
        ),
    ] {
        assert_eq!(
            conforms(&forged, &free),
            Err(Rejection::Uninspectable),
            "{label}"
        );
    }
    let mut loose: Vec<String> = text
        .split(" 0 obj\n")
        .skip(1)
        .map(|chunk| chunk.split("\nendobj\n").next().unwrap().to_owned())
        .collect();
    loose.push("<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_owned());
    assert_eq!(
        conforms(&canonical_for_tests(&loose, 1), &free),
        Err(Rejection::Uninspectable),
        "objeto solto"
    );
}

/// Escrita canônica de objetos já em texto (sem fluxos), para montar cópias forjadas.
fn canonical_for_tests(objects: &[String], root: u32) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// Revisão 010-fix4 (m4): nomes fora dos conjuntos fechados da norma, nomes acima de 127
/// bytes e textos de sistema de caracteres não imprimíveis não chegam à cópia; os valores
/// da norma continuam.
#[test]
fn names_and_texts_outside_closed_sets_are_dropped() {
    let long = "N".repeat(400);
    let mut objects = samples::page_objects_for_tests();
    objects[2] = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /{long} 5 0 R >> /ExtGState << /G1 << /BM /Feitico /RI /Perceptual >> /G2 << /BM [/Multiply /Inventado] >> /G3 << /BM /Multiply /TR /Qualquer >> >> >> >>").into_bytes();
    objects[4] = format!("<< /Type /Font /Subtype /Bogus /BaseFont /{long} /Encoding << /BaseEncoding /Inventada /Differences [97 /a] >> /FontDescriptor << /FontName /Helvetica /FontStretch /Esticada /FontFamily <{}> >> >>", "41".repeat(crate::copy::MAX_TEXT + 1)).into_bytes();
    objects.push(b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Fic /CIDSystemInfo << /Registry <41646F62650A> /Ordering (Identity) /Supplement 0 >> >>".to_vec());
    objects[2] = String::from_utf8(objects[2].clone())
        .unwrap()
        .replace("/F1 5 0 R", "/F1 5 0 R /F2 6 0 R")
        .into_bytes();
    let out = copy(&samples::pdf_from(&objects, "")).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    // Só os objetos de página e recursos, sem o fluxo compactado.
    for line in text
        .lines()
        .filter(|l| l.starts_with("<<") && !l.contains("/Length"))
    {
        println!("{line}");
    }
    for absent in [
        "/Bogus",
        long.as_str(),
        "/Feitico",
        "/Inventado",
        "/Inventada",
        "/Esticada",
        "/Qualquer",
        "/FontFamily",
        "/Registry",
    ] {
        assert!(!text.contains(absent), "{absent} copiado");
    }
    for present in [
        "/RI /Perceptual",
        "/BM /Multiply",
        "/Differences [97 /a]",
        "/FontName /Helvetica",
        "/Ordering <4964656E74697479>",
    ] {
        assert!(text.contains(present), "{present} ausente: {text}");
    }
    conforms(&out, &AtomicBool::new(false)).unwrap();
}
