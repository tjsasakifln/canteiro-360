//! Leitura e escrita segura de planilhas CSV e XLSX (issue 19; decisão 0017).
//!
//! - nenhuma fórmula é avaliada: a célula com fórmula entrega só o valor guardado no
//!   arquivo e diz se a fórmula aponta para outro arquivo;
//! - números são texto decimal do arquivo, nunca ponto flutuante;
//! - arquivos com macro, conteúdo incorporado ou protegidos por senha são recusados;
//! - o ZIP é lido com limites de entradas, de tamanho descompactado e de razão de
//!   compressão, contados durante a leitura; XML com `DOCTYPE` é recusado;
//! - o CSV escrito neutraliza texto que uma planilha leria como fórmula, e a leitura
//!   desfaz exatamente essa neutralização.
use quick_xml::events::Event;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

mod xlsx_write;
pub use xlsx_write::{NumberStyle, Out, SheetOut, WriteError, significant_digits, write_xlsx};

/// Valor bruto de uma célula, sem interpretação.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    Empty,
    Text(String),
    /// Texto exato do número no arquivo (por exemplo `1234.56` ou `1.5E-7`).
    Number(String),
    Bool(bool),
    Error(String),
    /// Fórmula nunca avaliada: só o valor guardado, quando houver.
    Formula {
        cached: Option<Box<Cell>>,
        external: bool,
    },
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Text(t) => t.trim().is_empty(),
            _ => false,
        }
    }
}

/// Linha física do arquivo (numerada a partir de 1) e suas células, da coluna A em diante.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub number: u32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_bytes: usize,
    pub max_rows: u32,
    pub max_columns: usize,
    pub max_cell_chars: usize,
    pub max_entries: usize,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_ratio: u64,
    /// Quantidade de strings compartilhadas do XLSX.
    pub max_shared_strings: usize,
    /// Bytes de texto decodificado de todas as células, somadas as repetições de uma
    /// string compartilhada: o arquivo não se multiplica na memória.
    pub max_text_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 10 * 1024 * 1024,
            max_rows: 25_001,
            max_columns: 40,
            max_cell_chars: 2_000,
            max_entries: 200,
            max_entry_bytes: 64 * 1024 * 1024,
            max_total_bytes: 128 * 1024 * 1024,
            max_ratio: 100,
            max_shared_strings: 1_000_000,
            max_text_bytes: 16 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Xlsx,
    Csv,
}

/// Motivo de recusa do arquivo inteiro. Nenhuma mensagem cita conteúdo do arquivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("formato não aceito")]
    Unsupported,
    #[error("arquivo com macro ou conteúdo executável")]
    Macro,
    #[error("arquivo protegido por senha")]
    Encrypted,
    #[error("arquivo grande demais")]
    TooLarge,
    #[error("linhas demais")]
    TooManyRows,
    #[error("colunas demais")]
    TooManyColumns,
    #[error("célula longa demais")]
    CellTooLong { row: u32 },
    #[error("arquivo danificado ou fora do padrão")]
    Malformed,
    #[error("codificação diferente de UTF-8")]
    Encoding { row: u32 },
    #[error("arquivo vazio")]
    Empty,
}

impl ReadError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported_format",
            Self::Macro => "macro",
            Self::Encrypted => "encrypted",
            Self::TooLarge => "too_large",
            Self::TooManyRows => "too_many_rows",
            Self::TooManyColumns => "too_many_columns",
            Self::CellTooLong { .. } => "cell_too_long",
            Self::Malformed => "malformed",
            Self::Encoding { .. } => "encoding",
            Self::Empty => "empty",
        }
    }
}

/// Maior número de linha de uma planilha.
pub const MAX_SHEET_ROW: u32 = 1_048_576;
/// Maior nome de aba aceito.
const MAX_SHEET_NAME: usize = 200;
/// Maior texto de uma fórmula (a planilha aceita 8.192 caracteres).
const MAX_FORMULA_BYTES: usize = 8_192 * 4;

/// Número como uma planilha grava: sinal opcional, até 30 dígitos inteiros e 30
/// decimais, expoente opcional de até 3 dígitos. Qualquer outra forma deixa o arquivo
/// fora do padrão, antes de qualquer conversão.
pub fn valid_sheet_number(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (body, None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    let digits = |t: &str, max: usize| t.len() <= max && t.bytes().all(|b| b.is_ascii_digit());
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['-', '+']).unwrap_or(e);
        (1..=3).contains(&e.len()) && digits(e, 3)
    });
    digits(int, 30)
        && frac.is_none_or(|f| digits(f, 30))
        && (int.len() + frac.map_or(0, str::len)) > 0
        && exponent_ok
}

const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Decide o formato pelos bytes, conferindo a extensão declarada. `.xls`, `.xlsb`,
/// `.xlsm` e contêiner OLE (inclusive XLSX protegido por senha) são recusados.
pub fn detect(name: &str, bytes: &[u8]) -> Result<Kind, ReadError> {
    if bytes.is_empty() {
        return Err(ReadError::Empty);
    }
    let lower = name.to_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    if bytes.starts_with(OLE) {
        return Err(if ext == "xlsx" {
            ReadError::Encrypted
        } else {
            ReadError::Unsupported
        });
    }
    match ext {
        "xlsm" | "xltm" | "xlam" => Err(ReadError::Macro),
        "xlsx" if bytes.starts_with(b"PK\x03\x04") => Ok(Kind::Xlsx),
        "csv" | "txt" if !bytes.starts_with(b"PK\x03\x04") => Ok(Kind::Csv),
        _ => Err(ReadError::Unsupported),
    }
}

fn too_long(text: &str, limits: &Limits) -> bool {
    text.chars().count() > limits.max_cell_chars
}

// ---------------------------------------------------------------- CSV

/// Lê CSV em UTF-8 (com ou sem BOM), aspas no padrão RFC 4180.
pub fn read_csv(bytes: &[u8], delimiter: u8, limits: &Limits) -> Result<Vec<Row>, ReadError> {
    if bytes.len() > limits.max_bytes {
        return Err(ReadError::TooLarge);
    }
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if let Err(e) = std::str::from_utf8(body) {
        let row = body[..e.valid_up_to()]
            .iter()
            .filter(|b| **b == b'\n')
            .count() as u32
            + 1;
        return Err(ReadError::Encoding { row });
    }
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(body);
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|_| ReadError::Malformed)?;
        let number = record
            .position()
            .map(|p| p.line() as u32)
            .unwrap_or(rows.len() as u32 + 1);
        if rows.len() as u32 >= limits.max_rows {
            return Err(ReadError::TooManyRows);
        }
        if record.len() > limits.max_columns {
            return Err(ReadError::TooManyColumns);
        }
        let mut cells = Vec::with_capacity(record.len());
        for field in record.iter() {
            if too_long(field, limits) {
                return Err(ReadError::CellTooLong { row: number });
            }
            let text = unneutralize(field);
            cells.push(if text.is_empty() {
                Cell::Empty
            } else {
                Cell::Text(text)
            });
        }
        rows.push(Row { number, cells });
    }
    Ok(rows)
}

const FORMULA_STARTS: [char; 7] = ['=', '+', '-', '@', '\t', '\r', '\''];

/// Prefixa `'` em texto que uma planilha leria como fórmula.
pub fn neutralize(text: &str) -> String {
    if text.starts_with(FORMULA_STARTS) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

/// Desfaz exatamente uma neutralização: `'` seguido de um dos caracteres neutralizados.
pub fn unneutralize(text: &str) -> String {
    match text.strip_prefix('\'') {
        Some(rest) if rest.starts_with(FORMULA_STARTS) => rest.to_owned(),
        _ => text.to_owned(),
    }
}

/// CSV em UTF-8 com BOM, separador escolhido e texto neutralizado.
pub fn write_csv(rows: &[Vec<String>], delimiter: u8) -> Vec<u8> {
    let mut out = b"\xEF\xBB\xBF".to_vec();
    {
        let mut writer = csv::WriterBuilder::new()
            .delimiter(delimiter)
            .terminator(csv::Terminator::CRLF)
            .flexible(true)
            .from_writer(&mut out);
        for row in rows {
            let cells: Vec<String> = row.iter().map(|c| neutralize(c)).collect();
            // Escrever em memória não falha.
            let _ = writer.write_record(&cells);
        }
        let _ = writer.flush();
    }
    out
}

// ---------------------------------------------------------------- XLSX

/// Planilha lida: nome da aba escolhida e linhas.
#[derive(Clone, Debug)]
pub struct Workbook {
    pub sheet: String,
    pub sheets: Vec<String>,
    pub rows: Vec<Row>,
    pub notes: SheetNotes,
}

/// O que a planilha mostra de modo diferente do que guarda: linhas e colunas ocultas e
/// formatos de número que podem exibir outro valor. A leitura não muda por isso; a
/// prévia avisa.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetNotes {
    /// Até 50 linhas ocultas, na ordem do arquivo.
    pub hidden_rows: Vec<u32>,
    pub hidden_row_count: u32,
    /// Colunas ocultas (0 = A), até a última coluna lida.
    pub hidden_columns: Vec<usize>,
    /// Por coluna: primeira linha e quantidade de números com formato que pode exibir
    /// outro valor (texto fixo, escala, percentual, data, fração ou notação científica).
    pub odd_formats: BTreeMap<usize, (u32, u32)>,
}

struct Archive {
    entries: BTreeMap<String, Vec<u8>>,
    /// O pacote tem parte de vínculo externo, mesmo que nunca lida.
    external_parts: bool,
}

fn open_zip(bytes: &[u8], limits: &Limits) -> Result<Archive, ReadError> {
    if bytes.len() > limits.max_bytes {
        return Err(ReadError::TooLarge);
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| ReadError::Malformed)?;
    if zip.len() > limits.max_entries {
        return Err(ReadError::TooLarge);
    }
    let mut entries = BTreeMap::new();
    let mut external_parts = false;
    let mut total = 0_u64;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| match e {
            zip::result::ZipError::UnsupportedArchive(m) if m.contains("assword") => {
                ReadError::Encrypted
            }
            _ => ReadError::Malformed,
        })?;
        if file.encrypted() {
            return Err(ReadError::Encrypted);
        }
        if !matches!(
            file.compression(),
            zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
        ) {
            return Err(ReadError::Malformed);
        }
        let name = file
            .name()
            .map_err(|_| ReadError::Malformed)?
            .replace('\\', "/");
        if name.starts_with('/') || name.split('/').any(|p| p == "..") || name.contains('\0') {
            return Err(ReadError::Malformed);
        }
        let lower = name.to_lowercase();
        if lower.contains("vbaproject")
            || lower.contains("activex")
            || lower.contains("oleobject")
            || lower.contains("/embeddings/")
            || lower.ends_with(".bin")
        {
            return Err(ReadError::Macro);
        }
        if file.is_dir() {
            continue;
        }
        if lower.starts_with("xl/externallinks/") {
            external_parts = true;
        }
        // Partes que nunca são lidas: vínculos externos, imagens, desenhos e afins.
        let needed = lower == "[content_types].xml"
            || lower.ends_with(".rels")
            || lower == "xl/workbook.xml"
            || lower == "xl/sharedstrings.xml"
            || lower == "xl/styles.xml"
            || lower.starts_with("xl/worksheets/sheet");
        let compressed = file.compressed_size().max(1);
        let mut data = Vec::new();
        let read = (&mut file)
            .take(limits.max_entry_bytes + 1)
            .read_to_end(&mut data)
            .map_err(|_| ReadError::Malformed)? as u64;
        if read > limits.max_entry_bytes || read / compressed > limits.max_ratio && read > 65_536 {
            return Err(ReadError::TooLarge);
        }
        total += read;
        if total > limits.max_total_bytes {
            return Err(ReadError::TooLarge);
        }
        if needed && entries.insert(lower, data).is_some() {
            return Err(ReadError::Malformed);
        }
    }
    Ok(Archive {
        entries,
        external_parts,
    })
}

fn xml_text(bytes: &[u8]) -> Result<&str, ReadError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ReadError::Malformed)?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// Percorre o XML recusando `DOCTYPE` e limitando a profundidade.
fn walk<'a>(
    text: &'a str,
    mut visit: impl FnMut(&Event<'a>, usize) -> Result<(), ReadError>,
) -> Result<(), ReadError> {
    let mut reader = quick_xml::Reader::from_str(text);
    let mut depth = 0_usize;
    loop {
        let event = reader.read_event().map_err(|_| ReadError::Malformed)?;
        match &event {
            Event::DocType(_) => return Err(ReadError::Malformed),
            Event::Decl(d) => {
                if let Some(Ok(enc)) = d.encoding()
                    && !enc.eq_ignore_ascii_case("utf-8")
                {
                    return Err(ReadError::Malformed);
                }
            }
            Event::Start(_) => {
                depth += 1;
                if depth > 32 {
                    return Err(ReadError::Malformed);
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
        visit(&event, depth)?;
        if matches!(event, Event::End(_)) {
            depth = depth.saturating_sub(1);
        }
    }
}

fn attr(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        (a.key.local_name().as_ref() == key)
            .then(|| {
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .ok()
                    .map(|v| v.into_owned())
            })
            .flatten()
    })
}

fn push_text(out: &mut String, event: &Event<'_>) -> Result<(), ReadError> {
    match event {
        Event::Text(t) => out.push_str(&t.xml10_content()),
        Event::CData(c) => out.push_str(&c.xml10_content()),
        Event::GeneralRef(r) => {
            if r.is_char_ref() {
                match r.resolve_char_ref() {
                    Ok(Some(c)) => out.push(c),
                    _ => return Err(ReadError::Malformed),
                }
            } else {
                let name = r.xml10_content();
                out.push_str(
                    quick_xml::escape::resolve_predefined_entity(&name)
                        .ok_or(ReadError::Malformed)?,
                );
            }
        }
        _ => {}
    }
    Ok(())
}

fn shared_strings(archive: &Archive, limits: &Limits) -> Result<Vec<String>, ReadError> {
    let Some(bytes) = archive.entries.get("xl/sharedstrings.xml") else {
        return Ok(Vec::new());
    };
    let mut out: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    let mut in_t = false;
    let mut in_phonetic = false;
    let mut bytes_total = 0_usize;
    let mut push = |out: &mut Vec<String>, text: String| {
        bytes_total += text.len();
        if out.len() >= limits.max_shared_strings || bytes_total > limits.max_text_bytes {
            return Err(ReadError::TooLarge);
        }
        out.push(text);
        Ok(())
    };
    walk(xml_text(bytes)?, |event, _| {
        match event {
            Event::Start(e) => match e.local_name().as_ref() {
                "si" => current = Some(String::new()),
                "t" => in_t = true,
                "rPh" => in_phonetic = true,
                _ => {}
            },
            Event::Empty(e) if e.local_name().as_ref() == "si" => push(&mut out, String::new())?,
            Event::End(e) => match e.local_name().as_ref() {
                "si" => {
                    let text = current.take().unwrap_or_default();
                    if too_long(&text, limits) {
                        return Err(ReadError::CellTooLong { row: 0 });
                    }
                    push(&mut out, text)?;
                }
                "t" => in_t = false,
                "rPh" => in_phonetic = false,
                _ => {}
            },
            other if in_t && !in_phonetic => {
                if let Some(c) = current.as_mut() {
                    push_text(c, other)?;
                    if c.len() > limits.max_cell_chars * 4 {
                        return Err(ReadError::CellTooLong { row: 0 });
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(out)
}

/// Coluna (0 = A) da referência `B12`.
fn column_of(reference: &str) -> Option<usize> {
    let letters: String = reference
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let mut n = 0_usize;
    for c in letters.chars() {
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    Some(n - 1)
}

/// Nome da coluna a partir do índice (0 = A).
pub fn column_name(index: usize) -> String {
    let mut n = index + 1;
    let mut out = Vec::new();
    while n > 0 {
        let r = (n - 1) % 26;
        out.push((b'A' + r as u8) as char);
        n = (n - 1) / 26;
    }
    out.iter().rev().collect()
}

/// Aba escolhida: nome, todas as abas, caminho da parte e se o livro tem vínculo com
/// outro arquivo (relação ou parte de vínculo externo, ou nome definido com `[`).
struct SheetPart {
    name: String,
    names: Vec<String>,
    path: String,
    external: bool,
}

fn sheet_part(archive: &Archive, preferred: &str) -> Result<SheetPart, ReadError> {
    let workbook = archive
        .entries
        .get("xl/workbook.xml")
        .ok_or(ReadError::Malformed)?;
    let mut sheets: Vec<(String, String)> = Vec::new();
    let mut external = archive.external_parts;
    let mut in_name = false;
    walk(xml_text(workbook)?, |event, _| {
        match event {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "sheet" => {
                let name = attr(e, "name").unwrap_or_default();
                if name.chars().count() > MAX_SHEET_NAME || sheets.len() >= 1_000 {
                    return Err(ReadError::Malformed);
                }
                let id = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref().ends_with(":id") || a.key.as_ref() == "id")
                    .and_then(|a| {
                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()
                            .map(|v| v.into_owned())
                    })
                    .unwrap_or_default();
                sheets.push((name, id));
            }
            Event::Start(e) if e.local_name().as_ref() == "definedName" => in_name = true,
            Event::End(e) if e.local_name().as_ref() == "definedName" => in_name = false,
            Event::Text(t) if in_name && t.xml10_content().contains('[') => external = true,
            _ => {}
        }
        Ok(())
    })?;
    if sheets.is_empty() {
        return Err(ReadError::Malformed);
    }
    let mut targets = BTreeMap::new();
    if let Some(rels) = archive.entries.get("xl/_rels/workbook.xml.rels") {
        walk(xml_text(rels)?, |event, _| {
            if let Event::Start(e) | Event::Empty(e) = event
                && e.local_name().as_ref() == "Relationship"
            {
                if attr(e, "Type").is_some_and(|t| t.to_lowercase().ends_with("externallink")) {
                    external = true;
                }
                // Relações externas nunca são seguidas.
                if attr(e, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("external")) {
                    return Ok(());
                }
                if let (Some(id), Some(target)) = (attr(e, "Id"), attr(e, "Target")) {
                    targets.insert(id, target);
                }
            }
            Ok(())
        })?;
    }
    let chosen = sheets
        .iter()
        .find(|(n, _)| n == preferred)
        .unwrap_or(&sheets[0])
        .clone();
    let target = targets
        .get(&chosen.1)
        .cloned()
        .unwrap_or_else(|| "worksheets/sheet1.xml".into());
    let target = target.trim_start_matches('/');
    let path = if target.starts_with("xl/") {
        target.to_lowercase()
    } else {
        format!("xl/{}", target).to_lowercase()
    };
    if path.contains("..") || !path.starts_with("xl/worksheets/") {
        return Err(ReadError::Malformed);
    }
    Ok(SheetPart {
        name: chosen.0,
        names: sheets.into_iter().map(|s| s.0).collect(),
        path,
        external,
    })
}

/// Formato de número que mostra o valor como ele é (geral, inteiro, decimal, milhar ou
/// texto). Os demais (texto fixo, escala, percentual, data, fração, científico) podem
/// exibir outro valor.
fn plain_format(id: u32, custom: &BTreeMap<u32, String>) -> bool {
    match id {
        0..=4 | 49 => true,
        _ => custom.get(&id).is_some_and(|code| {
            let code = code.trim();
            !code.is_empty()
                && code.split(';').all(|section| {
                    !section.is_empty()
                        && section
                            .bytes()
                            .all(|b| matches!(b, b'#' | b'0' | b'.' | b',' | b'-'))
                        && !section.ends_with(',')
                        && !section.contains(",.")
                })
        }),
    }
}

/// Para cada estilo de célula (índice de `cellXfs`), se o formato mostra o valor como é.
fn styles(archive: &Archive) -> Result<Vec<bool>, ReadError> {
    let Some(bytes) = archive.entries.get("xl/styles.xml") else {
        return Ok(Vec::new());
    };
    let mut custom: BTreeMap<u32, String> = BTreeMap::new();
    let mut xfs: Vec<u32> = Vec::new();
    let mut in_xfs = false;
    walk(xml_text(bytes)?, |event, _| {
        match event {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "numFmt" => {
                    if let (Some(id), Some(code)) = (
                        attr(e, "numFmtId").and_then(|v| v.parse::<u32>().ok()),
                        attr(e, "formatCode"),
                    ) && custom.len() < 1_000
                    {
                        custom.insert(id, code.chars().take(200).collect());
                    }
                }
                "cellXfs" if matches!(event, Event::Start(_)) => in_xfs = true,
                "xf" if in_xfs && xfs.len() < 65_000 => xfs.push(
                    attr(e, "numFmtId")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0),
                ),
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == "cellXfs" => in_xfs = false,
            _ => {}
        }
        Ok(())
    })?;
    Ok(xfs
        .into_iter()
        .map(|id| plain_format(id, &custom))
        .collect())
}

/// Fórmula com DDE: `programa|tópico!item`.
fn dde(formula: &str) -> bool {
    formula
        .split_once('|')
        .is_some_and(|(_, rest)| rest.contains('!'))
}

fn flag(value: Option<String>) -> bool {
    value.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Lê a aba `preferred` (ou a primeira) de um XLSX.
#[allow(clippy::too_many_lines)]
pub fn read_xlsx(bytes: &[u8], preferred: &str, limits: &Limits) -> Result<Workbook, ReadError> {
    let archive = open_zip(bytes, limits)?;
    let types = archive
        .entries
        .get("[content_types].xml")
        .ok_or(ReadError::Malformed)?;
    let types_text = xml_text(types)?.to_lowercase();
    if types_text.contains("macroenabled") || types_text.contains("vbaproject") {
        return Err(ReadError::Macro);
    }
    let strings = shared_strings(&archive, limits)?;
    let plain_styles = styles(&archive)?;
    let part = sheet_part(&archive, preferred)?;
    let data = archive
        .entries
        .get(&part.path)
        .ok_or(ReadError::Malformed)?;
    let mut rows: Vec<Row> = Vec::new();
    let mut row: Option<Row> = None;
    let mut notes = SheetNotes::default();
    // Célula em leitura: coluna, tipo, estilo, valor, fórmula.
    struct Pending {
        column: usize,
        kind: String,
        plain_style: bool,
        value: Option<String>,
        formula: Option<String>,
        inline: String,
    }
    let mut cell: Option<Pending> = None;
    let mut target = 0_u8; // 1 = <v>, 2 = <f>, 3 = <t> de inlineStr
    let mut text = String::new();
    let mut last_row = 0_u32;
    let mut text_bytes = 0_usize;
    let max_value = limits.max_cell_chars * 4;
    let mut failure: Option<ReadError> = None;
    walk(xml_text(data)?, |event, _| {
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(event, Event::Empty(_));
                match e.local_name().as_ref() {
                    "col" => {
                        if flag(attr(e, "hidden")) {
                            let min = attr(e, "min").and_then(|v| v.parse::<usize>().ok());
                            let max = attr(e, "max").and_then(|v| v.parse::<usize>().ok());
                            if let (Some(min), Some(max)) = (min, max) {
                                for c in min.max(1)..=max.min(limits.max_columns) {
                                    if !notes.hidden_columns.contains(&(c - 1)) {
                                        notes.hidden_columns.push(c - 1);
                                    }
                                }
                            }
                        }
                    }
                    "row" => {
                        // Linhas em ordem crescente, de 1 até o limite da planilha; sem
                        // número, a linha segue a anterior.
                        let number = match attr(e, "r") {
                            Some(r) => r.trim().parse::<u32>().map_err(|_| ReadError::Malformed)?,
                            None => last_row.checked_add(1).ok_or(ReadError::Malformed)?,
                        };
                        if number == 0 || number > MAX_SHEET_ROW || number <= last_row {
                            return Err(ReadError::Malformed);
                        }
                        last_row = number;
                        if rows.len() as u32 >= limits.max_rows {
                            return Err(ReadError::TooManyRows);
                        }
                        if flag(attr(e, "hidden")) {
                            notes.hidden_row_count += 1;
                            if notes.hidden_rows.len() < 50 {
                                notes.hidden_rows.push(number);
                            }
                        }
                        let r = Row {
                            number,
                            cells: Vec::new(),
                        };
                        if empty {
                            rows.push(r);
                        } else {
                            row = Some(r);
                        }
                    }
                    "c" => {
                        let current = row.as_ref().map(|r| r.cells.len()).unwrap_or(0);
                        let column = attr(e, "r").and_then(|r| column_of(&r)).unwrap_or(current);
                        if column >= limits.max_columns {
                            return Err(ReadError::TooManyColumns);
                        }
                        let plain_style = attr(e, "s")
                            .and_then(|v| v.parse::<usize>().ok())
                            .is_none_or(|i| plain_styles.get(i).copied().unwrap_or(true));
                        let p = Pending {
                            column,
                            kind: attr(e, "t").unwrap_or_else(|| "n".into()),
                            plain_style,
                            value: None,
                            formula: None,
                            inline: String::new(),
                        };
                        if empty {
                            if let Some(r) = row.as_mut() {
                                place(r, p.column, Cell::Empty);
                            }
                        } else {
                            cell = Some(p);
                        }
                    }
                    "v" if !empty => {
                        target = 1;
                        text.clear();
                    }
                    "f" => {
                        if empty {
                            if let Some(c) = cell.as_mut() {
                                c.formula = Some(String::new());
                            }
                        } else {
                            target = 2;
                            text.clear();
                        }
                    }
                    "t" if !empty && cell.is_some() => {
                        target = 3;
                        text.clear();
                    }
                    _ => {}
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "v" => {
                    if let Some(c) = cell.as_mut() {
                        c.value = Some(std::mem::take(&mut text));
                    }
                    target = 0;
                }
                "f" => {
                    if let Some(c) = cell.as_mut() {
                        c.formula = Some(std::mem::take(&mut text));
                    }
                    target = 0;
                }
                "t" if target == 3 => {
                    if let Some(c) = cell.as_mut() {
                        c.inline.push_str(&text);
                        if c.inline.len() > max_value {
                            return Err(ReadError::CellTooLong {
                                row: row.as_ref().map_or(0, |r| r.number),
                            });
                        }
                    }
                    text.clear();
                    target = 0;
                }
                "c" => {
                    if let Some(p) = cell.take() {
                        let number = row.as_ref().map(|r| r.number).unwrap_or(0);
                        let value = match p.kind.as_str() {
                            "s" => match p
                                .value
                                .as_deref()
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .and_then(|i| strings.get(i))
                            {
                                // O texto conta antes de ser copiado para a célula.
                                Some(shared) => {
                                    text_bytes += shared.len();
                                    if text_bytes > limits.max_text_bytes {
                                        return Err(ReadError::TooLarge);
                                    }
                                    Some(Cell::Text(shared.clone()))
                                }
                                None => None,
                            },
                            "inlineStr" => Some(Cell::Text(p.inline.clone())),
                            "str" => p.value.clone().map(Cell::Text),
                            "b" => match p.value.as_deref().map(str::trim) {
                                Some("1") => Some(Cell::Bool(true)),
                                Some("0") => Some(Cell::Bool(false)),
                                None => None,
                                Some(_) => return Err(ReadError::Malformed),
                            },
                            "e" => match p.value.as_deref().map(str::trim) {
                                Some(v) if v.starts_with('#') && v.len() <= 32 => {
                                    Some(Cell::Error(v.to_owned()))
                                }
                                None => None,
                                Some(_) => return Err(ReadError::Malformed),
                            },
                            _ => match p.value.as_deref().map(str::trim) {
                                Some(v) if valid_sheet_number(v) => {
                                    if !p.plain_style {
                                        let entry = notes
                                            .odd_formats
                                            .entry(p.column)
                                            .or_insert((number, 0));
                                        entry.1 += 1;
                                    }
                                    Some(Cell::Number(v.to_owned()))
                                }
                                Some("") | None => None,
                                Some(_) => return Err(ReadError::Malformed),
                            },
                        };
                        if p.kind != "s" {
                            text_bytes += match &value {
                                Some(Cell::Text(t) | Cell::Number(t) | Cell::Error(t)) => t.len(),
                                _ => 0,
                            };
                            if text_bytes > limits.max_text_bytes {
                                return Err(ReadError::TooLarge);
                            }
                        }
                        if let Some(Cell::Text(t)) = &value
                            && too_long(t, limits)
                        {
                            failure = Some(ReadError::CellTooLong { row: number });
                        }
                        let built = match p.formula {
                            Some(f) => Cell::Formula {
                                external: part.external || f.contains('[') || dde(&f),
                                cached: value.filter(|v| !v.is_empty()).map(Box::new),
                            },
                            None => value.unwrap_or(Cell::Empty),
                        };
                        if let Some(r) = row.as_mut() {
                            place(r, p.column, built);
                        }
                    }
                }
                "row" => {
                    if let Some(r) = row.take() {
                        rows.push(r);
                    }
                }
                _ => {}
            },
            other if target != 0 => {
                push_text(&mut text, other)?;
                let max = if target == 2 {
                    MAX_FORMULA_BYTES
                } else {
                    max_value
                };
                if text.len() > max {
                    return Err(if target == 2 {
                        ReadError::Malformed
                    } else {
                        ReadError::CellTooLong {
                            row: row.as_ref().map_or(0, |r| r.number),
                        }
                    });
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    if let Some(f) = failure {
        return Err(f);
    }
    notes.hidden_columns.sort_unstable();
    Ok(Workbook {
        sheet: part.name,
        sheets: part.names,
        rows,
        notes,
    })
}

fn place(row: &mut Row, column: usize, cell: Cell) {
    if row.cells.len() <= column {
        row.cells.resize(column + 1, Cell::Empty);
    }
    row.cells[column] = cell;
}

/// Escreve bytes num ZIP em memória (usado pelo escritor de XLSX).
pub(crate) fn zip_entries(entries: &[(&str, Vec<u8>)]) -> Result<Vec<u8>, WriteError> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        zip.start_file(*name, options).map_err(|_| WriteError)?;
        zip.write_all(data).map_err(|_| WriteError)?;
    }
    Ok(zip.finish().map_err(|_| WriteError)?.into_inner())
}
