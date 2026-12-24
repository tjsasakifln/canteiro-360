//! Arquivos hostis (revisão 019: B1, I1, M1 e M2): números fora do padrão, strings
//! compartilhadas que multiplicam o arquivo, linhas fora de ordem, nome de aba longo e
//! vínculos externos por nome definido. A memória de pico da leitura amplificada é
//! medida pelo pico residente de um processo próprio (Linux).
use canteiro_spreadsheet::*;
use std::io::{Cursor, Write};

/// Pico de memória residente do processo (VmHWM), em bytes.
fn high_water() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<usize>().ok())
        })
        .map_or(0, |kib| kib * 1024)
}

/// Roda o teste num processo próprio, para medir o pico de memória só dele. Devolve
/// verdadeiro dentro do processo filho.
fn in_own_process(name: &str) -> bool {
    if std::env::var("CANTEIRO_HOSTILE_CHILD").as_deref() == Ok(name) {
        return true;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env("CANTEIRO_HOSTILE_CHILD", name)
        .status()
        .unwrap();
    assert!(status.success(), "processo filho de {name}: {status}");
    false
}

fn zip_of(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (n, d) in entries {
        z.start_file(*n, o).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#;
const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;

fn workbook(sheet_name: &str, extra: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{sheet_name}" sheetId="1" r:id="rId1"/></sheets>{extra}</workbook>"#
    )
}

fn book_with(sheet: &str, shared: Option<&str>, wb: &str, rels: &str) -> Vec<u8> {
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet}</sheetData></worksheet>"#
    );
    let mut parts = vec![
        ("[Content_Types].xml", TYPES.as_bytes().to_vec()),
        ("xl/workbook.xml", wb.as_bytes().to_vec()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes().to_vec()),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ];
    if let Some(s) = shared {
        parts.push(("xl/sharedStrings.xml", s.as_bytes().to_vec()));
    }
    zip_of(&parts)
}

fn book(sheet: &str) -> Vec<u8> {
    book_with(sheet, None, &workbook("Planilha1", ""), RELS)
}

fn number(v: &str) -> Result<Cell, ReadError> {
    read_xlsx(
        &book(&format!(r#"<row r="1"><c r="A1"><v>{v}</v></c></row>"#)),
        "",
        &Limits::default(),
    )
    .map(|w| w.rows[0].cells[0].clone())
}

#[test]
fn numbers_outside_the_spreadsheet_format_refuse_the_file() {
    // Números que uma planilha grava continuam lidos como texto exato.
    for ok in ["1234.56", "1.5E-7", "-0.25", "2E+3", "0", "1e10"] {
        assert_eq!(number(ok), Ok(Cell::Number(ok.into())), "{ok}");
    }
    // Expoentes extremos, mantissa longa e lixo: arquivo fora do padrão.
    let long = "9".repeat(10_000);
    for bad in [
        "1E-2147483648",
        "1E2147483647",
        "1E-99999999999999999999",
        "9E-41000",
        long.as_str(),
        "1.2.3",
        "abc",
        "1E",
        "--1",
    ] {
        // O número de 10.000 dígitos para já no tamanho da célula.
        assert!(
            matches!(
                number(bad),
                Err(ReadError::Malformed | ReadError::CellTooLong { .. })
            ),
            "{bad:.40}"
        );
    }
    // Erro de planilha com texto longo também é recusado.
    let error = format!(
        r#"<row r="1"><c r="A1" t="e"><v>{}</v></c></row>"#,
        "#".repeat(500)
    );
    assert_eq!(
        read_xlsx(&book(&error), "", &Limits::default()).unwrap_err(),
        ReadError::Malformed
    );
}

#[test]
fn shared_strings_cannot_multiply_the_file_in_memory() {
    if !in_own_process("shared_strings_cannot_multiply_the_file_in_memory") {
        return;
    }
    // Uma string de 2.000 caracteres de 4 bytes repetida em 13.050 × 40 células: cerca de
    // 4 GB se cada célula clonar a string. A razão de compressão é liberada aqui para
    // mostrar que o limite vem do texto decodificado, não só da compressão.
    let shared = format!(
        r#"<sst xmlns="x"><si><t>{}</t></si></sst>"#,
        "\u{1F9F1}".repeat(2_000)
    );
    let mut sheet = String::new();
    for r in 1..=13_050_u32 {
        sheet.push_str(&format!(r#"<row r="{r}">"#));
        for c in 0..40 {
            sheet.push_str(&format!(
                r#"<c r="{}{r}" t="s"><v>0</v></c>"#,
                column_name(c)
            ));
        }
        sheet.push_str("</row>");
    }
    let bytes = book_with(&sheet, Some(&shared), &workbook("Planilha1", ""), RELS);
    drop(sheet);
    // Milhões de strings vazias: recusado pela quantidade.
    let empty = format!(r#"<sst xmlns="x">{}</sst>"#, "<si/>".repeat(3_000_000));
    let many = book_with(
        r#"<row r="1"><c r="A1"><v>1</v></c></row>"#,
        Some(&empty),
        &workbook("Planilha1", ""),
        RELS,
    );
    drop(empty);
    let limits = Limits {
        max_ratio: u64::MAX,
        max_rows: 13_100,
        ..Limits::default()
    };
    let base = high_water();
    assert_eq!(
        read_xlsx(&bytes, "", &limits).map(|w| w.rows.len()),
        Err(ReadError::TooLarge)
    );
    assert_eq!(
        read_xlsx(&many, "", &limits).map(|w| w.rows.len()),
        Err(ReadError::TooLarge)
    );
    let used = high_water().saturating_sub(base);
    println!("pico acima da base: {} MiB", used / 1024 / 1024);
    assert!(
        used < 160 * 1024 * 1024,
        "pico de {} MiB",
        used / 1024 / 1024
    );
}

#[test]
fn row_numbers_and_sheet_name_outside_the_format_refuse_the_file() {
    let limits = Limits::default();
    for sheet in [
        r#"<row r="5"><c r="A5"><v>1</v></c></row><row r="5"><c r="A5"><v>2</v></c></row>"#,
        r#"<row r="3"/><row r="2"/>"#,
        r#"<row r="0"><c r="A1"><v>1</v></c></row>"#,
        r#"<row r="2000000"><c r="A1"><v>1</v></c></row>"#,
        r#"<row r="4294967295"/><row/>"#,
    ] {
        assert_eq!(
            read_xlsx(&book(sheet), "", &limits).map(|w| w.rows.len()),
            Err(ReadError::Malformed),
            "{sheet}"
        );
    }
    // Linhas sem número seguem a anterior.
    let w = read_xlsx(&book(r#"<row r="2"/><row/><row r="9"/>"#), "", &limits).unwrap();
    assert_eq!(
        w.rows.iter().map(|r| r.number).collect::<Vec<_>>(),
        vec![2, 3, 9]
    );
    let long = "A".repeat(300);
    let bytes = book_with(
        r#"<row r="1"><c r="A1"><v>1</v></c></row>"#,
        None,
        &workbook(&long, ""),
        RELS,
    );
    assert_eq!(
        read_xlsx(&bytes, "", &limits).map(|w| w.rows.len()),
        Err(ReadError::Malformed)
    );
}

fn formula_external(wb: &str, rels: &str, extra: &[(&str, Vec<u8>)], f: &str) -> bool {
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><f>{f}</f><v>7</v></c></row></sheetData></worksheet>"#
    );
    let mut parts = vec![
        ("[Content_Types].xml", TYPES.as_bytes().to_vec()),
        ("xl/workbook.xml", wb.as_bytes().to_vec()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes().to_vec()),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ];
    parts.extend(extra.iter().cloned());
    match &read_xlsx(&zip_of(&parts), "", &Limits::default())
        .unwrap()
        .rows[0]
        .cells[0]
    {
        Cell::Formula { external, .. } => *external,
        other => panic!("{other:?}"),
    }
}

#[test]
fn external_links_by_defined_name_part_or_dde_are_recognized() {
    let plain = workbook("Planilha1", "");
    // Fórmula comum, inclusive com "dde" no meio de um nome: interna.
    assert!(!formula_external(&plain, RELS, &[], "SOMA(HIDDEN_RANGE)"));
    assert!(!formula_external(&plain, RELS, &[], "Addendum*2"));
    // DDE pela forma programa|tópico!item.
    assert!(formula_external(&plain, RELS, &[], "Servidor|Topico!A1"));
    // Nome definido que aponta para outro arquivo: toda fórmula do livro é externa.
    let named = workbook(
        "Planilha1",
        r#"<definedNames><definedName name="Preco">[1]Tabela!$A$1</definedName></definedNames>"#,
    );
    assert!(formula_external(&named, RELS, &[], "Preco"));
    // Relação de vínculo externo ou parte de vínculo externo no pacote.
    let rels = RELS.replace(
        "</Relationships>",
        r#"<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#,
    );
    assert!(formula_external(&plain, &rels, &[], "Preco"));
    assert!(formula_external(
        &plain,
        RELS,
        &[(
            "xl/externalLinks/externalLink1.xml",
            b"<externalLink/>".to_vec()
        )],
        "Preco"
    ));
}
