//! Leitura segura e ida e volta (issue 19, critério 3 e parte do critério 4).
use canteiro_spreadsheet::*;
use std::io::{Cursor, Write};

fn zip_of(entries: &[(&str, &[u8])], method: zip::CompressionMethod) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(method);
    for (n, d) in entries {
        z.start_file(*n, o).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

const TYPES: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#;
const WORKBOOK: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Planilha1" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
const RELS: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId9" Type="externalLink" Target="file:///C:/segredo.xlsx" TargetMode="External"/></Relationships>"#;

fn book(sheet: &str) -> Vec<u8> {
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet}</sheetData></worksheet>"#
    );
    zip_of(
        &[
            ("[Content_Types].xml", TYPES),
            ("xl/workbook.xml", WORKBOOK),
            ("xl/_rels/workbook.xml.rels", RELS),
            ("xl/sharedStrings.xml", r#"<sst xmlns="x"><si><t>Concreto &amp; a&#231;o</t></si><si><r><t>Rico </t></r><r><t>texto</t></r></si></sst>"#.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ],
        zip::CompressionMethod::Deflated,
    )
}

#[test]
fn cells_keep_the_exact_text_and_formulas_are_never_evaluated() {
    let bytes = book(concat!(
        r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>"#,
        r#"<row r="2"><c r="A2"><v>1234.56</v></c><c r="B2"><v>1.5E-7</v></c><c r="C2" t="inlineStr"><is><t>=HYPERLINK("x")</t></is></c></row>"#,
        r#"<row r="3"><c r="A3"><f>1+1</f><v>2</v></c><c r="B3"><f>[1]Plan!A1</f><v>7</v></c><c r="C3"><f>SOMA(A1:A2)</f></c></row>"#,
    ));
    let w = read_xlsx(&bytes, "Orçamento", &Limits::default()).unwrap();
    assert_eq!(w.sheet, "Planilha1");
    assert_eq!(w.rows[0].cells[0], Cell::Text("Concreto & aço".into()));
    assert_eq!(w.rows[0].cells[1], Cell::Empty);
    assert_eq!(w.rows[0].cells[2], Cell::Text("Rico texto".into()));
    assert_eq!(w.rows[1].cells[0], Cell::Number("1234.56".into()));
    assert_eq!(w.rows[1].cells[1], Cell::Number("1.5E-7".into()));
    assert_eq!(w.rows[1].cells[2], Cell::Text("=HYPERLINK(\"x\")".into()));
    // O livro tem relação de vínculo externo (revisão 019, M2): toda fórmula dele é
    // tratada como externa, mesmo a que parece só interna.
    assert_eq!(
        w.rows[2].cells[0],
        Cell::Formula {
            cached: Some(Box::new(Cell::Number("2".into()))),
            external: true
        }
    );
    assert_eq!(
        w.rows[2].cells[1],
        Cell::Formula {
            cached: Some(Box::new(Cell::Number("7".into()))),
            external: true
        }
    );
    assert_eq!(
        w.rows[2].cells[2],
        Cell::Formula {
            cached: None,
            external: true
        }
    );
}

#[test]
fn macros_password_and_hostile_archives_are_refused() {
    let limits = Limits::default();
    // Macro no pacote.
    let with_macro = zip_of(
        &[("[Content_Types].xml", TYPES), ("xl/vbaProject.bin", b"x")],
        zip::CompressionMethod::Deflated,
    );
    assert_eq!(
        read_xlsx(&with_macro, "", &limits).unwrap_err(),
        ReadError::Macro
    );
    let typed = zip_of(
        &[(
            "[Content_Types].xml",
            b"<Types>application/vnd.ms-excel.sheet.macroEnabled.main+xml</Types>",
        )],
        zip::CompressionMethod::Deflated,
    );
    assert_eq!(
        read_xlsx(&typed, "", &limits).unwrap_err(),
        ReadError::Macro
    );
    let ole = zip_of(
        &[("xl/embeddings/oleObject1.bin", b"x")],
        zip::CompressionMethod::Stored,
    );
    assert_eq!(read_xlsx(&ole, "", &limits).unwrap_err(), ReadError::Macro);
    // Contêiner OLE: XLSX protegido por senha ou .xls antigo.
    let mut cfb = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    cfb.extend([0; 100]);
    assert_eq!(
        detect("orcamento.xlsx", &cfb).unwrap_err(),
        ReadError::Encrypted
    );
    assert_eq!(
        detect("orcamento.xls", &cfb).unwrap_err(),
        ReadError::Unsupported
    );
    assert_eq!(
        detect("orcamento.xlsm", b"PK\x03\x04").unwrap_err(),
        ReadError::Macro
    );
    assert_eq!(
        detect("orcamento.xlsb", b"PK\x03\x04").unwrap_err(),
        ReadError::Unsupported
    );
    assert_eq!(
        detect("orcamento.csv", b"PK\x03\x04").unwrap_err(),
        ReadError::Unsupported
    );
    assert_eq!(
        detect("orcamento.exe", b"MZ").unwrap_err(),
        ReadError::Unsupported
    );
    assert_eq!(detect("orcamento.xlsx", b"").unwrap_err(), ReadError::Empty);
    // Bomba de compressão: 50 MB de zeros numa entrada pequena.
    let zeros = vec![0_u8; 50 * 1024 * 1024];
    let bomb = zip_of(
        &[
            ("[Content_Types].xml", TYPES),
            ("xl/worksheets/sheet1.xml", &zeros),
        ],
        zip::CompressionMethod::Deflated,
    );
    assert!(bomb.len() < 1024 * 1024);
    assert_eq!(
        read_xlsx(&bomb, "", &limits).unwrap_err(),
        ReadError::TooLarge
    );
    // Caminho para fora do pacote.
    let escape = zip_of(
        &[("../../etc/passwd", b"x")],
        zip::CompressionMethod::Stored,
    );
    assert_eq!(
        read_xlsx(&escape, "", &limits).unwrap_err(),
        ReadError::Malformed
    );
    // DOCTYPE (entidades externas) recusado.
    // Pasta completa e válida, com o DOCTYPE no livro: sem a recusa, ela seria lida.
    let with_doctype = String::from_utf8(WORKBOOK.to_vec()).unwrap().replace(
        "?><workbook",
        r#"?><!DOCTYPE workbook [<!ENTITY e SYSTEM "file:///etc/passwd">]><workbook"#,
    );
    let doctype = zip_of(
        &[
            ("[Content_Types].xml", TYPES),
            ("xl/workbook.xml", with_doctype.as_bytes()),
            ("xl/_rels/workbook.xml.rels", RELS),
            ("xl/worksheets/sheet1.xml", br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#),
        ],
        zip::CompressionMethod::Deflated,
    );
    assert_eq!(
        read_xlsx(&doctype, "", &limits).unwrap_err(),
        ReadError::Malformed
    );
    // Arquivo que não é ZIP.
    assert_eq!(
        read_xlsx(b"PK\x03\x04lixo", "", &limits).unwrap_err(),
        ReadError::Malformed
    );
    // Linhas demais e colunas demais.
    let tight = Limits {
        max_rows: 2,
        max_columns: 3,
        ..Limits::default()
    };
    let many = book(r#"<row r="1"/><row r="2"/><row r="3"/>"#);
    assert_eq!(
        read_xlsx(&many, "", &tight).unwrap_err(),
        ReadError::TooManyRows
    );
    let wide = book(r#"<row r="1"><c r="E1"><v>1</v></c></row>"#);
    assert_eq!(
        read_xlsx(&wide, "", &tight).unwrap_err(),
        ReadError::TooManyColumns
    );
}

#[test]
fn written_workbook_reads_back_exactly() {
    let rows = vec![
        vec![
            Out::Header("Item".into()),
            Out::Header("Preço".into()),
            Out::Header("Descrição".into()),
        ],
        vec![
            Out::Text("1.1".into()),
            Out::Number {
                canonical: "1234.56".into(),
                fallback: "1.234,56".into(),
                style: NumberStyle::Money,
            },
            Out::Text("Aço <CA-50> & \"concreto\" =1+1".into()),
        ],
        vec![
            Out::Text("1.2".into()),
            Out::Number {
                canonical: "99999999999999.99".into(),
                fallback: "99.999.999.999.999,99".into(),
                style: NumberStyle::Money,
            },
            Out::Empty,
        ],
    ];
    let bytes = write_xlsx(&[
        ("Orçamento", rows, vec![10, 14, 40]),
        ("Metadados", vec![vec![Out::Text("formato".into())]], vec![]),
    ])
    .unwrap();
    assert_eq!(detect("a.xlsx", &bytes).unwrap(), Kind::Xlsx);
    let w = read_xlsx(&bytes, "Orçamento", &Limits::default()).unwrap();
    assert_eq!(
        w.sheets,
        vec!["Orçamento".to_string(), "Metadados".to_string()]
    );
    assert_eq!(w.rows[1].cells[1], Cell::Number("1234.56".into()));
    assert_eq!(
        w.rows[1].cells[2],
        Cell::Text("Aço <CA-50> & \"concreto\" =1+1".into())
    );
    // 16 dígitos significativos: gravado como texto para não ser arredondado.
    assert_eq!(
        w.rows[2].cells[1],
        Cell::Text("99.999.999.999.999,99".into())
    );
    let meta = read_xlsx(&bytes, "Metadados", &Limits::default()).unwrap();
    assert_eq!(meta.rows[0].cells[0], Cell::Text("formato".into()));
}

#[test]
fn csv_neutralizes_formulas_and_reads_back_the_original_text() {
    let rows = vec![
        vec!["Descrição".to_string(), "Valor".to_string()],
        vec!["=SOMA(A1)".into(), "1.234,56".into()],
        vec!["'=já neutro".into(), "+5".into()],
        vec![
            "texto; com separador e \"aspas\"\nquebra".into(),
            "@x".into(),
        ],
        vec!["'comum".into(), "-1".into()],
    ];
    let bytes = write_csv(&rows, b';');
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.starts_with('\u{feff}'));
    assert!(text.contains("'=SOMA(A1)"));
    let read = read_csv(&bytes, b';', &Limits::default()).unwrap();
    for (r, row) in rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            assert_eq!(read[r].cells[c], Cell::Text(value.clone()), "{r},{c}");
        }
    }
    assert_eq!(
        read_csv(b"a;b\n\xff;c", b';', &Limits::default()).unwrap_err(),
        ReadError::Encoding { row: 2 }
    );
    assert_eq!(
        read_csv(b"a;\"b", b';', &Limits::default())
            .map(|r| r.len())
            .unwrap_or(0),
        1
    );
    let tight = Limits {
        max_rows: 1,
        ..Limits::default()
    };
    assert_eq!(
        read_csv(b"a\nb\n", b';', &tight).unwrap_err(),
        ReadError::TooManyRows
    );
}

#[test]
fn hidden_rows_columns_and_odd_number_formats_are_reported() {
    let styles = br##"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="2"><numFmt numFmtId="164" formatCode="#,##0.00"/><numFmt numFmtId="165" formatCode="&quot;10&quot;"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="10"/></cellXfs></styleSheet>"##;
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="3" max="4" hidden="1" width="0"/></cols><sheetData>{}</sheetData></worksheet>"#,
        concat!(
            r#"<row r="1"><c r="A1" s="1"><v>1234.5</v></c></row>"#,
            r#"<row r="2" hidden="1"><c r="A2" s="2"><v>99999</v></c><c r="B2" s="3"><v>0.5</v></c></row>"#,
            r#"<row r="3"><c r="A3" s="2"><v>7</v></c><c r="B3" s="2" t="inlineStr"><is><t>texto</t></is></c></row>"#,
        )
    );
    let bytes = zip_of(
        &[
            ("[Content_Types].xml", TYPES),
            ("xl/workbook.xml", WORKBOOK),
            ("xl/_rels/workbook.xml.rels", RELS),
            ("xl/styles.xml", styles),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ],
        zip::CompressionMethod::Deflated,
    );
    let w = read_xlsx(&bytes, "", &Limits::default()).unwrap();
    // Valores lidos como estão guardados; a planilha mostraria "10" e "50%".
    assert_eq!(w.rows[1].cells[0], Cell::Number("99999".into()));
    assert_eq!(w.notes.hidden_rows, vec![2]);
    assert_eq!(w.notes.hidden_row_count, 1);
    assert_eq!(w.notes.hidden_columns, vec![2, 3]);
    assert_eq!(
        w.notes.odd_formats.into_iter().collect::<Vec<_>>(),
        vec![(0, (2, 2)), (1, (2, 1))]
    );
    // O arquivo exportado pelo produto não tem nada disso.
    let own = write_xlsx(&[(
        "Orçamento",
        vec![vec![Out::Number {
            canonical: "1234.56".into(),
            fallback: "1234,56".into(),
            style: NumberStyle::Money,
        }]],
        vec![],
    )])
    .unwrap();
    assert_eq!(
        read_xlsx(&own, "", &Limits::default()).unwrap().notes,
        SheetNotes::default()
    );
}
