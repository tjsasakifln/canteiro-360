//! Documentos privados: nome, formato real, limites e inspeção estrutural do conteúdo.
//!
//! Tudo aqui é puro e determinístico. O formato é decidido pelos bytes, nunca pelo
//! tipo informado pelo navegador; a extensão do nome precisa coincidir com ele.
//! A inspeção falha fechada: o que não pode ser conferido com segurança é recusado.
use serde::{Deserialize, Serialize};

/// Limite por arquivo: 25 MiB.
pub const MAX_DOCUMENT_BYTES: u64 = 26_214_400;
/// Soma máxima de bytes expandidos ao abrir fluxos compactados de um PDF.
pub const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;
/// Quantidade máxima de fluxos inspecionados em um PDF.
pub const MAX_PDF_STREAMS: usize = 20_000;
/// Maior lado aceito para imagens e área máxima em pixels.
pub const MAX_IMAGE_SIDE: u32 = 20_000;
pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;
/// Nome original, em caracteres, depois da normalização.
pub const MAX_NAME_CHARS: usize = 180;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum DocumentCategory {
    Memorial,
    Projeto,
    Especificacao,
    Contrato,
    Fotografia,
    Comprovante,
    Outro,
}

impl DocumentCategory {
    pub const ALL: [Self; 7] = [
        Self::Memorial,
        Self::Projeto,
        Self::Especificacao,
        Self::Contrato,
        Self::Fotografia,
        Self::Comprovante,
        Self::Outro,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Memorial => "memorial",
            Self::Projeto => "projeto",
            Self::Especificacao => "especificacao",
            Self::Contrato => "contrato",
            Self::Fotografia => "fotografia",
            Self::Comprovante => "comprovante",
            Self::Outro => "outro",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Memorial => "Memorial",
            Self::Projeto => "Projeto",
            Self::Especificacao => "Especificação",
            Self::Contrato => "Contrato",
            Self::Fotografia => "Fotografia",
            Self::Comprovante => "Comprovante",
            Self::Outro => "Outro",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
}

/// Formatos aceitos nesta etapa. O tipo servido no download vem daqui.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    Pdf,
    Png,
    Jpeg,
}

impl MediaFormat {
    pub const ALL: [Self; 3] = [Self::Pdf, Self::Png, Self::Jpeg];
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Png => "Imagem PNG",
            Self::Jpeg => "Imagem JPEG",
        }
    }
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Pdf => &["pdf"],
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
        }
    }
    /// Somente imagens têm prévia. PDF é sempre baixado como anexo.
    pub const fn previewable(self) -> bool {
        matches!(self, Self::Png | Self::Jpeg)
    }
    pub fn from_mime(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.mime() == value)
    }
    fn for_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|f| f.extensions().contains(&extension))
    }
}

/// Motivo de recusa de um envio. Espelha a restrição do banco.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Rejection {
    FormatMismatch,
    UnsupportedFormat,
    ForbiddenContent,
    ActiveContent,
    Encrypted,
    Uninspectable,
    Truncated,
    TrailingData,
    Dimensions,
    TooLarge,
    Empty,
    Malware,
    ScanUnavailable,
    AccessRevoked,
    Identical,
}

impl Rejection {
    pub const ALL: [Self; 15] = [
        Self::FormatMismatch,
        Self::UnsupportedFormat,
        Self::ForbiddenContent,
        Self::ActiveContent,
        Self::Encrypted,
        Self::Uninspectable,
        Self::Truncated,
        Self::TrailingData,
        Self::Dimensions,
        Self::TooLarge,
        Self::Empty,
        Self::Malware,
        Self::ScanUnavailable,
        Self::AccessRevoked,
        Self::Identical,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FormatMismatch => "format_mismatch",
            Self::UnsupportedFormat => "unsupported_format",
            Self::ForbiddenContent => "forbidden_content",
            Self::ActiveContent => "active_content",
            Self::Encrypted => "encrypted",
            Self::Uninspectable => "uninspectable",
            Self::Truncated => "truncated",
            Self::TrailingData => "trailing_data",
            Self::Dimensions => "dimensions",
            Self::TooLarge => "too_large",
            Self::Empty => "empty",
            Self::Malware => "malware",
            Self::ScanUnavailable => "scan_unavailable",
            Self::AccessRevoked => "access_revoked",
            Self::Identical => "identical",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == value)
    }
    /// Explicação para a pessoa: o que aconteceu, por quê e como resolver.
    pub const fn message(self) -> &'static str {
        match self {
            Self::FormatMismatch => {
                "O arquivo não foi aceito: a extensão do nome não corresponde ao conteúdo. Envie o arquivo original no formato indicado pela extensão."
            }
            Self::UnsupportedFormat => {
                "O arquivo não foi aceito: este tipo não é permitido. Envie PDF, PNG ou JPEG; planilhas e textos podem ser exportados em PDF."
            }
            Self::ForbiddenContent => {
                "O arquivo não foi aceito: o conteúdo é de programa, página da internet ou outro tipo proibido. Envie um PDF, PNG ou JPEG gerado de novo."
            }
            Self::ActiveContent => {
                "O PDF não foi aceito: contém scripts, ações automáticas, formulário ativo ou arquivos incorporados. Gere o documento de novo sem esses elementos, por exemplo imprimindo em PDF."
            }
            Self::Encrypted => {
                "O PDF não foi aceito: está protegido por senha e não pode ser verificado. Envie uma cópia sem proteção."
            }
            Self::Uninspectable => {
                "O PDF não foi aceito: parte do conteúdo usa compactação desconhecida, danificada ou grande demais para ser verificada com segurança. Gere o documento de novo, por exemplo imprimindo em PDF."
            }
            Self::Truncated => {
                "O arquivo não foi aceito: está incompleto ou danificado. Confira o arquivo no seu computador e envie de novo."
            }
            Self::TrailingData => {
                "O arquivo não foi aceito: há dados escondidos depois do fim do conteúdo. Gere o arquivo de novo a partir do original."
            }
            Self::Dimensions => {
                "A imagem não foi aceita: as dimensões passam do limite de 20.000 pixels por lado ou 100 milhões de pixels. Reduza a imagem e envie de novo."
            }
            Self::TooLarge => {
                "O arquivo não foi aceito: passa do limite de 25,0 MB. Reduza ou divida o arquivo e envie de novo."
            }
            Self::Empty => "O arquivo está vazio. Escolha o arquivo correto e envie de novo.",
            Self::Malware => {
                "O arquivo não foi aceito: a verificação de segurança encontrou conteúdo malicioso. Não abra o arquivo no seu computador e avise o responsável pela segurança."
            }
            Self::ScanUnavailable => {
                "O arquivo não foi aceito: a verificação de segurança ficou indisponível por tempo demais. Envie o arquivo de novo mais tarde."
            }
            Self::AccessRevoked => {
                "O arquivo não foi registrado: seu direito de anexar documentos nesta referência terminou antes da verificação. Peça o direito ao administrador e envie de novo."
            }
            Self::Identical => {
                "Nenhuma versão nova foi criada: o arquivo é idêntico à versão ativa."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SignatureKind {
    ExternalElectronic,
    DigitizedHandwritten,
}

impl SignatureKind {
    pub const ALL: [Self; 2] = [Self::ExternalElectronic, Self::DigitizedHandwritten];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExternalElectronic => "external_electronic",
            Self::DigitizedHandwritten => "digitized_handwritten",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::ExternalElectronic => "Assinatura eletrônica externa",
            Self::DigitizedHandwritten => "Assinatura manuscrita digitalizada",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum UploadStatus {
    Open,
    Receiving,
    Quarantined,
    Accepted,
    Rejected,
    Conflict,
    Expired,
    Abandoned,
}

impl UploadStatus {
    pub const ALL: [Self; 8] = [
        Self::Open,
        Self::Receiving,
        Self::Quarantined,
        Self::Accepted,
        Self::Rejected,
        Self::Conflict,
        Self::Expired,
        Self::Abandoned,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Receiving => "receiving",
            Self::Quarantined => "quarantined",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Conflict => "conflict",
            Self::Expired => "expired",
            Self::Abandoned => "abandoned",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Open => "Aguardando o arquivo",
            Self::Receiving => "Recebendo o arquivo",
            Self::Quarantined => "Em verificação de segurança",
            Self::Accepted => "Aceito",
            Self::Rejected => "Não aceito",
            Self::Conflict => "Verificado; outra versão foi registrada antes",
            Self::Expired => "Prazo de envio encerrado",
            Self::Abandoned => "Descartado",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == value)
    }
}

/// Erros de entrada que não dependem do conteúdo.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum DocumentError {
    #[error("Informe o nome do arquivo com até 180 caracteres, sem caracteres de controle.")]
    InvalidName,
}

/// Nome original normalizado. É apenas metadado: nunca vira caminho de arquivo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentName {
    name: String,
    extension: Option<String>,
}

fn invisible_direction(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

impl DocumentName {
    /// Remove componentes de caminho e espaços externos; recusa controles e marcas de direção
    /// que poderiam disfarçar a extensão.
    pub fn parse(raw: &str) -> Result<Self, DocumentError> {
        let last = raw.rsplit(['/', '\\']).next().unwrap_or_default().trim();
        if last.is_empty()
            || last.chars().count() > MAX_NAME_CHARS
            || last
                .chars()
                .any(|c| c.is_control() || invisible_direction(c))
            || last == "."
            || last == ".."
        {
            return Err(DocumentError::InvalidName);
        }
        let extension = last
            .rsplit_once('.')
            .filter(|(stem, ext)| !stem.trim().is_empty() && !ext.is_empty())
            .map(|(_, ext)| ext.to_lowercase());
        Ok(Self {
            name: last.to_owned(),
            extension,
        })
    }
    pub fn as_str(&self) -> &str {
        &self.name
    }
    pub fn extension(&self) -> Option<&str> {
        self.extension.as_deref()
    }
}

/// Resultado da inspeção aprovada.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inspected {
    pub format: MediaFormat,
    pub dimensions: Option<(u32, u32)>,
}

/// Tamanho recebido conferido com o declarado antes do envio.
pub fn ensure_size(declared: u64, received: u64) -> Result<(), Rejection> {
    if received == 0 {
        return Err(Rejection::Empty);
    }
    if received > MAX_DOCUMENT_BYTES {
        return Err(Rejection::TooLarge);
    }
    if received != declared {
        return Err(Rejection::Truncated);
    }
    Ok(())
}

/// Confere tamanho declarado antes de aceitar o envio.
pub fn ensure_declared_size(declared: u64) -> Result<(), Rejection> {
    match declared {
        0 => Err(Rejection::Empty),
        size if size > MAX_DOCUMENT_BYTES => Err(Rejection::TooLarge),
        _ => Ok(()),
    }
}

/// Formato pelo conteúdo, extensão coerente e estrutura conferida.
pub fn inspect(name: &DocumentName, bytes: &[u8]) -> Result<Inspected, Rejection> {
    if bytes.is_empty() {
        return Err(Rejection::Empty);
    }
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(Rejection::TooLarge);
    }
    let format = detect(bytes)?;
    match name.extension().map(MediaFormat::for_extension) {
        Some(Some(declared)) if declared == format => {}
        Some(Some(_)) => return Err(Rejection::FormatMismatch),
        _ => return Err(Rejection::UnsupportedFormat),
    }
    let dimensions = match format {
        MediaFormat::Pdf => {
            pdf::inspect(bytes)?;
            None
        }
        MediaFormat::Png => Some(png(bytes)?),
        MediaFormat::Jpeg => Some(jpeg(bytes)?),
    };
    Ok(Inspected { format, dimensions })
}

/// Identifica o formato pelos primeiros bytes. Executáveis e marcações são proibidos.
fn detect(bytes: &[u8]) -> Result<MediaFormat, Rejection> {
    const EXECUTABLES: [&[u8]; 8] = [
        b"MZ",
        b"\x7fELF",
        b"#!",
        b"\xca\xfe\xba\xbe",
        b"\xfe\xed\xfa\xce",
        b"\xfe\xed\xfa\xcf",
        b"\xcf\xfa\xed\xfe",
        b"\xce\xfa\xed\xfe",
    ];
    const ARCHIVES: [&[u8]; 6] = [
        b"PK\x03\x04",
        b"PK\x05\x06",
        b"Rar!",
        b"7z\xbc\xaf\x27\x1c",
        b"\x1f\x8b",
        b"\xd0\xcf\x11\xe0",
    ];
    if bytes.starts_with(b"%PDF-") {
        return Ok(MediaFormat::Pdf);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(MediaFormat::Png);
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(MediaFormat::Jpeg);
    }
    if EXECUTABLES.iter().any(|m| bytes.starts_with(m)) || markup(bytes) {
        return Err(Rejection::ForbiddenContent);
    }
    if ARCHIVES.iter().any(|m| bytes.starts_with(m)) {
        return Err(Rejection::UnsupportedFormat);
    }
    Err(Rejection::UnsupportedFormat)
}

/// Páginas, SVG e XML podem carregar scripts e nunca são aceitos.
fn markup(bytes: &[u8]) -> bool {
    let mut start = bytes;
    for bom in [&b"\xef\xbb\xbf"[..], b"\xff\xfe", b"\xfe\xff"] {
        if let Some(rest) = start.strip_prefix(bom) {
            start = rest;
        }
    }
    let text: Vec<u8> = start
        .iter()
        .copied()
        .filter(|b| *b != 0)
        .skip_while(u8::is_ascii_whitespace)
        .take(16)
        .map(|b| b.to_ascii_lowercase())
        .collect();
    [
        &b"<?xml"[..],
        b"<svg",
        b"<html",
        b"<!doctype",
        b"<head",
        b"<body",
        b"<scr",
        b"<iframe",
    ]
    .iter()
    .any(|m| text.starts_with(m))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn image_limits(width: u32, height: u32) -> Result<(u32, u32), Rejection> {
    if width == 0
        || height == 0
        || width > MAX_IMAGE_SIDE
        || height > MAX_IMAGE_SIDE
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err(Rejection::Dimensions);
    }
    Ok((width, height))
}

/// PNG: cabeçalho primeiro, todos os blocos com CRC válido, dados de imagem e nada após o fim.
fn png(bytes: &[u8]) -> Result<(u32, u32), Rejection> {
    let mut at = 8;
    let mut dimensions = None;
    let mut image_data = false;
    loop {
        let header = bytes.get(at..at + 8).ok_or(Rejection::Truncated)?;
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        if length > 0x7fff_ffff {
            return Err(Rejection::Truncated);
        }
        let length = length as usize;
        let kind = &header[4..8];
        let data_end = at
            .checked_add(8)
            .and_then(|v| v.checked_add(length))
            .ok_or(Rejection::Truncated)?;
        let crc_bytes = bytes
            .get(data_end..data_end + 4)
            .ok_or(Rejection::Truncated)?;
        let stored = u32::from_be_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);
        if crc32(&bytes[at + 4..data_end]) != stored {
            return Err(Rejection::Truncated);
        }
        let data = &bytes[at + 8..data_end];
        match (kind, dimensions) {
            (b"IHDR", None) if length == 13 => {
                let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                dimensions = Some(image_limits(width, height)?);
            }
            (_, None) | (b"IHDR", Some(_)) => return Err(Rejection::Truncated),
            (b"IDAT", Some(_)) => image_data = true,
            (b"IEND", Some(found)) => {
                if !image_data {
                    return Err(Rejection::Truncated);
                }
                if data_end + 4 != bytes.len() {
                    return Err(Rejection::TrailingData);
                }
                return Ok(found);
            }
            _ => {}
        }
        at = data_end + 4;
    }
}

/// JPEG: segmentos com tamanho, quadro com dimensões e marcador final sem bytes posteriores.
fn jpeg(bytes: &[u8]) -> Result<(u32, u32), Rejection> {
    let mut at = 2;
    let mut dimensions = None;
    loop {
        if bytes.get(at) != Some(&0xff) {
            return Err(Rejection::Truncated);
        }
        while bytes.get(at) == Some(&0xff) {
            at += 1;
        }
        let marker = *bytes.get(at).ok_or(Rejection::Truncated)?;
        at += 1;
        match marker {
            0xd9 => {
                let found = dimensions.ok_or(Rejection::Truncated)?;
                if at != bytes.len() {
                    return Err(Rejection::TrailingData);
                }
                return Ok(found);
            }
            0x01 | 0xd0..=0xd7 => continue,
            0x00 | 0xd8 => return Err(Rejection::Truncated),
            _ => {}
        }
        let length = bytes
            .get(at..at + 2)
            .map(|v| usize::from(u16::from_be_bytes([v[0], v[1]])))
            .ok_or(Rejection::Truncated)?;
        if length < 2 {
            return Err(Rejection::Truncated);
        }
        let segment = bytes.get(at + 2..at + length).ok_or(Rejection::Truncated)?;
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let frame = segment.get(..5).ok_or(Rejection::Truncated)?;
            let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
            let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
            dimensions = Some(image_limits(width, height)?);
        }
        at += length;
        if marker == 0xda {
            if dimensions.is_none() {
                return Err(Rejection::Truncated);
            }
            // Dados codificados até o próximo marcador que não seja enchimento ou reinício.
            loop {
                let ff = bytes[at..]
                    .iter()
                    .position(|b| *b == 0xff)
                    .ok_or(Rejection::Truncated)?;
                at += ff;
                match bytes.get(at + 1) {
                    None => return Err(Rejection::Truncated),
                    Some(0x00 | 0xd0..=0xd7 | 0xff) => at += 1,
                    Some(_) => break,
                }
            }
        }
    }
}

/// Inspeção de PDF sem executar nada. Procura nomes que disparam conteúdo ativo no
/// texto do arquivo e dentro dos fluxos compactados, com limite de bytes expandidos.
pub mod pdf {
    use super::{MAX_EXPANDED_BYTES, MAX_PDF_STREAMS, Rejection};

    /// Nomes longos o bastante para procurar em qualquer posição, inclusive dados binários.
    const ACTIVE: [&[u8]; 10] = [
        b"JavaScript",
        b"OpenAction",
        b"Launch",
        b"EmbeddedFile",
        b"EmbeddedFiles",
        b"RichMedia",
        b"XFA",
        b"SubmitForm",
        b"ImportData",
        b"GoToE",
    ];
    /// Chaves curtas: procuradas somente em texto de objetos, não em dados binários.
    const ACTIVE_KEYS: [&[u8]; 2] = [b"JS", b"AA"];
    /// Trecho máximo examinado antes de `stream` para achar o dicionário do fluxo.
    const DICTIONARY_WINDOW: usize = 65_536;
    const NAME_LIMIT: usize = 128;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Scope {
        /// Dados binários: somente nomes longos.
        Binary,
        /// Texto de objetos e dicionários: todos os nomes.
        Objects,
    }

    struct Budget {
        expanded: usize,
        streams: usize,
        limit: usize,
    }

    fn whitespace(b: u8) -> bool {
        matches!(b, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
    }
    fn delimiter(b: u8) -> bool {
        matches!(
            b,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
    }
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }

    /// Nome lido a partir de uma barra, com `#xx` decodificado, sem alocação.
    struct Name {
        bytes: [u8; NAME_LIMIT],
        len: usize,
        /// Primeira posição depois do nome.
        end: usize,
    }
    impl Name {
        fn as_slice(&self) -> &[u8] {
            &self.bytes[..self.len]
        }
    }

    fn name_at(bytes: &[u8], slash: usize) -> Name {
        let mut name = Name {
            bytes: [0; NAME_LIMIT],
            len: 0,
            end: slash + 1,
        };
        let mut at = slash + 1;
        let mut overflow = false;
        while let Some(&b) = bytes.get(at) {
            if whitespace(b) || delimiter(b) {
                break;
            }
            let (value, step) = match (
                b,
                bytes.get(at + 1).copied().and_then(hex),
                bytes.get(at + 2).copied().and_then(hex),
            ) {
                (b'#', Some(h), Some(l)) => (h * 16 + l, 3),
                _ => (b, 1),
            };
            if name.len < NAME_LIMIT {
                name.bytes[name.len] = value;
                name.len += 1;
            } else {
                overflow = true;
            }
            at += step;
        }
        if overflow {
            // Nome longo demais não coincide com nenhum nome procurado.
            name.len = 0;
        }
        name.end = at;
        name
    }

    /// Percorre os nomes de um trecho sem guardá-los.
    fn each_name(
        bytes: &[u8],
        mut visit: impl FnMut(&Name) -> Result<(), Rejection>,
    ) -> Result<(), Rejection> {
        let mut at = 0;
        while let Some(found) = bytes
            .get(at..)
            .and_then(|r| r.iter().position(|b| *b == b'/'))
        {
            let name = name_at(bytes, at + found);
            visit(&name)?;
            at = name.end.max(at + found + 1);
        }
        Ok(())
    }

    fn check_names(bytes: &[u8], scope: Scope) -> Result<(), Rejection> {
        each_name(bytes, |name| {
            let name = name.as_slice();
            if name == b"Encrypt" {
                return Err(Rejection::Encrypted);
            }
            if ACTIVE.contains(&name) || (scope == Scope::Objects && ACTIVE_KEYS.contains(&name)) {
                return Err(Rejection::ActiveContent);
            }
            Ok(())
        })
    }

    fn has_name(bytes: &[u8], wanted: &[u8]) -> bool {
        each_name(bytes, |name| {
            if name.as_slice() == wanted {
                Err(Rejection::Uninspectable)
            } else {
                Ok(())
            }
        })
        .is_err()
    }

    fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
        haystack
            .get(from..)?
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|p| p + from)
    }

    fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).rposition(|w| w == needle)
    }

    /// Palavra-chave isolada (não parte de outro nome ou palavra).
    fn keyword(bytes: &[u8], at: usize, word: &[u8]) -> bool {
        let before = at == 0 || {
            let b = bytes[at - 1];
            whitespace(b) || delimiter(b)
        };
        let after = bytes
            .get(at + word.len())
            .is_none_or(|b| whitespace(*b) || delimiter(*b));
        before && after && bytes.get(at..at + word.len()) == Some(word)
    }

    pub(super) fn inspect(bytes: &[u8]) -> Result<(), Rejection> {
        inspect_limited(bytes, MAX_EXPANDED_BYTES)
    }

    /// Mesma inspeção com limite de expansão informado (testes usam limites menores).
    pub(super) fn inspect_limited(bytes: &[u8], limit: usize) -> Result<(), Rejection> {
        let version = bytes.get(5..8).ok_or(Rejection::Truncated)?;
        if !(version[0] == b'1' && version[1] == b'.' && (b'0'..=b'7').contains(&version[2])
            || version == b"2.0")
        {
            return Err(Rejection::Uninspectable);
        }
        let tail_start = bytes.len().saturating_sub(1024);
        let end = rfind(&bytes[tail_start..], b"%%EOF").ok_or(Rejection::Truncated)? + tail_start;
        if bytes[end + 5..].iter().any(|b| !whitespace(*b)) {
            return Err(Rejection::TrailingData);
        }
        // Proteção por senha impede conferir o conteúdo; nomes longos são procurados em
        // qualquer posição, inclusive dentro de dados binários e fluxos não decodificados.
        check_names(bytes, Scope::Binary)?;
        let mut budget = Budget {
            expanded: 0,
            streams: 0,
            limit: limit.min(MAX_EXPANDED_BYTES),
        };
        let mut at = 0;
        let mut objects_from = 0;
        while let Some(found) = find(bytes, b"stream", at) {
            if !keyword(bytes, found, b"stream") {
                at = found + 6;
                continue;
            }
            // Texto de objetos antes do fluxo: todos os nomes.
            check_names(&bytes[objects_from..found], Scope::Objects)?;
            let mut data_start = found + 6;
            if bytes.get(data_start) == Some(&b'\r') {
                data_start += 1;
            }
            if bytes.get(data_start) == Some(&b'\n') {
                data_start += 1;
            }
            let data_end = find(bytes, b"endstream", data_start).ok_or(Rejection::Truncated)?;
            let window = found.saturating_sub(DICTIONARY_WINDOW).max(objects_from);
            let header_start = rfind(&bytes[window..found], b"obj")
                .map(|p| window + p + 3)
                .unwrap_or(window);
            stream(
                &bytes[header_start..found],
                &bytes[data_start..data_end],
                &mut budget,
            )?;
            at = data_end + 9;
            objects_from = at;
        }
        check_names(&bytes[objects_from.min(bytes.len())..], Scope::Objects)
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Filter {
        Flate,
        AsciiHex,
        Ascii85,
        /// Codificação de imagem: dados de pixel, não contêm objetos.
        Image,
    }

    fn filter(name: &[u8]) -> Option<Filter> {
        match name {
            b"FlateDecode" | b"Fl" => Some(Filter::Flate),
            b"ASCIIHexDecode" | b"AHx" => Some(Filter::AsciiHex),
            b"ASCII85Decode" | b"A85" => Some(Filter::Ascii85),
            b"DCTDecode" | b"DCT" | b"JPXDecode" | b"CCITTFaxDecode" | b"CCF" | b"JBIG2Decode" => {
                Some(Filter::Image)
            }
            _ => None,
        }
    }

    /// Filtros do dicionário do fluxo, na ordem de decodificação. Filtro desconhecido,
    /// referência indireta ou lista malformada tornam o fluxo impossível de conferir.
    fn filters(dictionary: &[u8]) -> Result<Vec<Filter>, Rejection> {
        let mut key_end = None;
        each_name(dictionary, |name| {
            if name.as_slice() == b"Filter" && key_end.is_none() {
                key_end = Some(name.end);
            }
            Ok(())
        })?;
        let Some(key_end) = key_end else {
            return Ok(vec![]);
        };
        let rest = &dictionary[key_end..];
        let value_start = rest
            .iter()
            .position(|b| !whitespace(*b))
            .ok_or(Rejection::Uninspectable)?;
        let value = &rest[value_start..];
        let mut list = Vec::new();
        match value.first() {
            Some(b'/') => list.push(filter(name_at(value, 0).as_slice())),
            Some(b'[') => {
                let close = value
                    .iter()
                    .position(|b| *b == b']')
                    .ok_or(Rejection::Uninspectable)?;
                let inner = &value[1..close];
                if inner
                    .iter()
                    .any(|b| !(whitespace(*b) || *b == b'/' || b.is_ascii_alphanumeric()))
                {
                    return Err(Rejection::Uninspectable);
                }
                each_name(inner, |name| {
                    list.push(filter(name.as_slice()));
                    Ok(())
                })?;
            }
            _ => return Err(Rejection::Uninspectable),
        }
        if list.is_empty() || list.len() > 4 {
            return Err(Rejection::Uninspectable);
        }
        list.into_iter()
            .map(|f| f.ok_or(Rejection::Uninspectable))
            .collect()
    }

    fn stream(dictionary: &[u8], data: &[u8], budget: &mut Budget) -> Result<(), Rejection> {
        budget.streams += 1;
        if budget.streams > MAX_PDF_STREAMS {
            return Err(Rejection::Uninspectable);
        }
        let object_stream = has_name(dictionary, b"ObjStm");
        let image = has_name(dictionary, b"Image");
        let chain = filters(dictionary)?;
        if !object_stream && (image || chain.contains(&Filter::Image)) {
            // Dados de pixel não contêm objetos; os nomes longos já foram procurados nos bytes.
            return Ok(());
        }
        if chain.contains(&Filter::Image) || (object_stream && has_name(dictionary, b"Predictor")) {
            return Err(Rejection::Uninspectable);
        }
        if chain.is_empty() {
            return check_names(data, Scope::Objects);
        }
        let mut current = data.to_vec();
        for step in chain {
            let remaining = budget.limit.saturating_sub(budget.expanded);
            let decoded = match step {
                Filter::Flate => {
                    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&current, remaining)
                        .map_err(|_| Rejection::Uninspectable)?
                }
                Filter::AsciiHex => ascii_hex(&current, remaining)?,
                Filter::Ascii85 => ascii85(&current, remaining)?,
                Filter::Image => return Err(Rejection::Uninspectable),
            };
            budget.expanded = budget.expanded.saturating_add(decoded.len());
            if budget.expanded > budget.limit {
                return Err(Rejection::Uninspectable);
            }
            current = decoded;
        }
        check_names(&current, Scope::Objects)
    }

    fn ascii_hex(data: &[u8], limit: usize) -> Result<Vec<u8>, Rejection> {
        let mut out = Vec::new();
        let mut high = None;
        for &b in data {
            if whitespace(b) {
                continue;
            }
            if b == b'>' {
                break;
            }
            let v = hex(b).ok_or(Rejection::Uninspectable)?;
            match high.take() {
                None => high = Some(v),
                Some(h) => out.push(h * 16 + v),
            }
            if out.len() > limit {
                return Err(Rejection::Uninspectable);
            }
        }
        if let Some(h) = high {
            out.push(h * 16);
        }
        Ok(out)
    }

    fn base85(group: &[u8; 5]) -> Result<[u8; 4], Rejection> {
        group
            .iter()
            .try_fold(0u32, |acc, d| {
                acc.checked_mul(85)?.checked_add(u32::from(*d))
            })
            .map(u32::to_be_bytes)
            .ok_or(Rejection::Uninspectable)
    }

    fn ascii85(data: &[u8], limit: usize) -> Result<Vec<u8>, Rejection> {
        let mut out = Vec::new();
        let mut group = [0u8; 5];
        let mut count = 0;
        let data = data.strip_prefix(b"<~").unwrap_or(data);
        let mut iter = data.iter().copied();
        while let Some(b) = iter.next() {
            if whitespace(b) {
                continue;
            }
            if b == b'~' {
                if iter.next() != Some(b'>') {
                    return Err(Rejection::Uninspectable);
                }
                break;
            }
            if b == b'z' && count == 0 {
                out.extend_from_slice(&[0; 4]);
            } else if (b'!'..=b'u').contains(&b) {
                group[count] = b - b'!';
                count += 1;
                if count == 5 {
                    out.extend_from_slice(&base85(&group)?);
                    count = 0;
                }
            } else {
                return Err(Rejection::Uninspectable);
            }
            if out.len() > limit {
                return Err(Rejection::Uninspectable);
            }
        }
        match count {
            0 => {}
            1 => return Err(Rejection::Uninspectable),
            _ => {
                for slot in group.iter_mut().skip(count) {
                    *slot = 84;
                }
                out.extend_from_slice(&base85(&group)?[..count - 1]);
            }
        }
        Ok(out)
    }
}

/// SHA-256 em hexadecimal minúsculo.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 15)] as char);
    }
    out
}

/// Lê um SHA-256 em hexadecimal (64 dígitos).
pub fn parse_sha256(value: &str) -> Option<[u8; 32]> {
    let value = value.trim();
    if value.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, pair) in value.as_bytes().chunks(2).enumerate() {
        let digit = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        };
        out[i] = digit(pair[0])? * 16 + digit(pair[1])?;
    }
    Some(out)
}

/// Tamanho legível com aritmética inteira, vírgula decimal e arredondamento meio para cima.
pub fn format_size(bytes: u64) -> String {
    fn thousands(value: u64) -> String {
        let digits = value.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push('.');
            }
            out.push(c);
        }
        out
    }
    fn one_decimal(bytes: u64, unit: u64, suffix: &str) -> String {
        let tenths = (u128::from(bytes) * 10 + u128::from(unit) / 2) / u128::from(unit);
        format!(
            "{},{} {suffix}",
            thousands((tenths / 10) as u64),
            tenths % 10
        )
    }
    match bytes {
        1 => "1 byte".into(),
        0..1024 => format!("{} bytes", thousands(bytes)),
        1024..1_048_576 => one_decimal(bytes, 1024, "KB"),
        _ => one_decimal(bytes, 1_048_576, "MB"),
    }
}

/// Uma assinatura vale apenas para a versão exata que referencia.
pub fn signature_applies(signed_version: uuid::Uuid, active_version: uuid::Uuid) -> bool {
    signed_version == active_version
}

/// Substituição: versão esperada igual à atual e conteúdo diferente do ativo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplacementError {
    Stale,
    Identical,
}

pub fn ensure_replacement(
    expected_version: i64,
    current_version: i64,
    active_sha256: &[u8],
    new_sha256: &[u8],
) -> Result<(), ReplacementError> {
    if expected_version != current_version {
        return Err(ReplacementError::Stale);
    }
    if active_sha256 == new_sha256 {
        return Err(ReplacementError::Identical);
    }
    Ok(())
}

#[cfg(any(test, feature = "samples"))]
pub mod samples;

#[cfg(test)]
#[path = "documents/tests.rs"]
mod tests;
