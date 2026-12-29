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
/// Quantidade máxima de fluxos inspecionados em um PDF. Alinhada ao limite de páginas da
/// cópia segura (10.000 páginas): até quatro fluxos por página (conteúdo, imagem,
/// máscara e fonte), conferidos também durante a cópia (revisão 010-fix3, m3).
pub const MAX_PDF_STREAMS: usize = 40_000;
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
    /// Proposta de fornecedor (issue 22): leitura restrita a quem conduz ou aprova a cotação.
    Proposta,
}

impl DocumentCategory {
    pub const ALL: [Self; 8] = [
        Self::Memorial,
        Self::Projeto,
        Self::Especificacao,
        Self::Contrato,
        Self::Fotografia,
        Self::Comprovante,
        Self::Outro,
        Self::Proposta,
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
            Self::Proposta => "proposta",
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
            Self::Proposta => "Proposta de fornecedor",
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
                "O PDF não foi aceito: a estrutura ou a compactação do arquivo está fora do padrão, danificada ou grande demais para ser verificada com segurança. Gere o documento de novo pela opção de salvar como PDF do editor ou do navegador."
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

/// Aviso mostrado a quem envia e a quem baixa um PDF (decisão 0007).
pub const PDF_COPY_NOTICE: &str = "O PDF foi convertido para uma cópia segura: ficam as páginas, sem scripts, anexos, formulários, ligações, comentários e marcadores. Assinaturas digitais embutidas no PDF não valem na cópia, que é o arquivo baixado; guarde o original assinado com você se precisar dele.";

/// Tamanho máximo da cópia segura de um PDF. A cópia pode passar do original quando
/// dados com outra compactação são gravados de novo.
pub const MAX_SERVED_BYTES: u64 = 2 * MAX_DOCUMENT_BYTES;

/// Resultado da preparação de um envio: formato conferido e, para PDF, a cópia segura
/// que passa a ser o arquivo entregue (decisão 0007). Imagens são entregues como foram
/// enviadas.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prepared {
    pub format: MediaFormat,
    pub dimensions: Option<(u32, u32)>,
    pub served: Option<Vec<u8>>,
}

/// Confere formato e extensão e, para PDF, produz a cópia segura com `copy` (regravação
/// canônica por lista de permissão, feita no servidor) e passa a cópia pela verificação
/// estrutural ([`pdf::verify`]). Se a cópia for recusada, o arquivo é recusado. O
/// original não é verificado estruturalmente: nunca é entregue.
pub fn prepare(
    name: &DocumentName,
    bytes: &[u8],
    copy: impl FnOnce(&[u8]) -> Result<Vec<u8>, Rejection>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Prepared, Rejection> {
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
    match format {
        MediaFormat::Pdf => {
            pdf::ending(bytes)?;
            let served = copy(bytes)?;
            if served.len() as u64 > MAX_SERVED_BYTES {
                return Err(Rejection::Uninspectable);
            }
            pdf::verify(&served, cancel)?;
            Ok(Prepared {
                format,
                dimensions: None,
                served: Some(served),
            })
        }
        MediaFormat::Png => Ok(Prepared {
            format,
            dimensions: Some(png(bytes)?),
            served: None,
        }),
        MediaFormat::Jpeg => Ok(Prepared {
            format,
            dimensions: Some(jpeg(bytes)?),
            served: None,
        }),
    }
}

/// Formato aceito identificado pelos primeiros bytes, sem nenhuma outra conferência
/// (usado para guardar o formato de um envio cuja inspeção foi adiada).
pub fn sniff(bytes: &[u8]) -> Option<MediaFormat> {
    detect(bytes).ok()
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
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Nomes longos o bastante para procurar em qualquer posição, inclusive dados
    /// binários. Cada um corresponde a um item da decisão D2:
    ///
    /// - Código executável: `JavaScript` (ação e árvore de nomes).
    /// - Ações automáticas e que abrem programas: `OpenAction`, `Launch`.
    /// - Arquivos incorporados: `EmbeddedFile` (tipo do fluxo), `EmbeddedFiles` (árvore
    ///   de nomes), `FileAttachment` (anotação de anexo, que não precisa de nenhum dos
    ///   dois anteriores).
    /// - Salto para arquivo incorporado: `GoToE`.
    /// - Mídia e 3D incorporados: `RichMedia`, `RichMediaExecute`, `Screen` (anotação
    ///   que reproduz mídia), `Rendition` (ação de reprodução), `MediaClip`, `Movie`,
    ///   `Sound`, `OnInstantiate` (JavaScript de modelo 3D, sem nome de ação),
    ///   `GoTo3DView`.
    /// - Formulário XFA e envio ou importação de formulário: `XFA`, `SubmitForm`,
    ///   `ImportData`.
    ///
    /// Não entram: `Hide` (só mostra ou esconde anotações), `Named` (comando do leitor
    /// disparado por clique, nunca automático: `/OpenAction` e `/AA` já são recusados),
    /// `URI` e `GoToR` (ligações que o leitor confirma com a pessoa) e assinatura
    /// (`Sig`), que não executa nada.
    const ACTIVE: [&[u8]; 19] = [
        b"JavaScript",
        b"OpenAction",
        b"Launch",
        b"EmbeddedFile",
        b"EmbeddedFiles",
        b"FileAttachment",
        b"GoToE",
        b"RichMedia",
        b"RichMediaExecute",
        b"Screen",
        b"Rendition",
        b"MediaClip",
        b"Movie",
        b"Sound",
        b"OnInstantiate",
        b"GoTo3DView",
        b"XFA",
        b"SubmitForm",
        b"ImportData",
    ];
    /// Chaves curtas: procuradas somente em texto de objetos e dados decodificados, não
    /// em dados binários, onde coincidiriam por acaso. `JS` (código da ação), `AA`
    /// (ações automáticas), `EF` (arquivo incorporado numa especificação de arquivo),
    /// `3D`, `3DD`, `U3D` e `PRC` (anotação e modelo 3D, que podem levar JavaScript).
    const ACTIVE_KEYS: [&[u8]; 7] = [b"JS", b"AA", b"EF", b"3D", b"3DD", b"U3D", b"PRC"];
    /// Tamanho máximo do dicionário de um fluxo; maior que isso é recusado.
    const MAX_STREAM_DICTIONARY: usize = 65_536;
    const NAME_LIMIT: usize = 128;
    /// Máximo de objetos e de entradas de tabela de referências guardados para
    /// conferência; limita a memória usada por arquivos com tabelas enormes.
    const MAX_OBJECTS: usize = 1_000_000;
    /// Itens léxicos lidos no máximo numa verificação (orçamento de passos). Um arquivo
    /// de 25 MiB tem bem menos itens que isso; o limite só corta construções feitas para
    /// prender a verificação.
    pub const MAX_STEPS: u64 = 30_000_000;
    /// Intervalo, em passos, entre consultas ao pedido de cancelamento.
    const CANCEL_EVERY: u64 = 4_096;
    /// Tabelas de referências e apontadores (`startxref`, `/Prev`, `/XRefStm`) no máximo.
    /// Arquivos com muitas atualizações incrementais têm dezenas.
    const MAX_TABLES: usize = 256;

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

    /// Item léxico do PDF. Cadeias e comentários são consumidos inteiros, de modo que
    /// nada dentro deles é confundido com estrutura.
    enum Token<'a> {
        Name(Vec<u8>),
        /// Cadeia literal `(...)` ou hexadecimal `<...>`.
        Text,
        DictOpen,
        DictClose,
        ArrayOpen,
        ArrayClose,
        Brace,
        /// Número, palavra-chave ou referência (`obj`, `stream`, `R`, `true`...).
        Word(&'a [u8]),
    }

    struct Lexer<'a> {
        bytes: &'a [u8],
        at: usize,
        /// Passos restantes e pedido de cancelamento consultado periodicamente.
        steps: u64,
        cancel: Option<&'a AtomicBool>,
    }

    impl<'a> Lexer<'a> {
        /// Próximo item e sua posição inicial. Sintaxe que não fecha (cadeia sem fim,
        /// `)` ou `>` soltos, caractere inválido em cadeia hexadecimal) é recusada.
        fn next(&mut self) -> Result<Option<(usize, Token<'a>)>, Rejection> {
            self.steps = self.steps.checked_sub(1).ok_or(Rejection::Uninspectable)?;
            if self.steps.is_multiple_of(CANCEL_EVERY)
                && self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
            {
                return Err(Rejection::Uninspectable);
            }
            loop {
                let Some(&b) = self.bytes.get(self.at) else {
                    return Ok(None);
                };
                if whitespace(b) {
                    self.at += 1;
                } else if b == b'%' {
                    while self
                        .bytes
                        .get(self.at)
                        .is_some_and(|c| *c != b'\r' && *c != b'\n')
                    {
                        self.at += 1;
                    }
                } else {
                    break;
                }
            }
            let start = self.at;
            let next = self.bytes.get(start + 1).copied();
            let token = match self.bytes[start] {
                b'(' => {
                    self.literal()?;
                    Token::Text
                }
                b'<' if next == Some(b'<') => {
                    self.at += 2;
                    Token::DictOpen
                }
                b'<' => {
                    self.hex_string()?;
                    Token::Text
                }
                b'>' if next == Some(b'>') => {
                    self.at += 2;
                    Token::DictClose
                }
                b'[' => {
                    self.at += 1;
                    Token::ArrayOpen
                }
                b']' => {
                    self.at += 1;
                    Token::ArrayClose
                }
                b'{' | b'}' => {
                    self.at += 1;
                    Token::Brace
                }
                b'/' => {
                    let name = name_at(self.bytes, start);
                    self.at = name.end;
                    Token::Name(name.as_slice().to_vec())
                }
                b')' | b'>' => return Err(Rejection::Uninspectable),
                _ => {
                    while self
                        .bytes
                        .get(self.at)
                        .is_some_and(|c| !whitespace(*c) && !delimiter(*c))
                    {
                        self.at += 1;
                    }
                    Token::Word(&self.bytes[start..self.at])
                }
            };
            Ok(Some((start, token)))
        }

        /// Cadeia literal com parênteses aninhados e escapes.
        fn literal(&mut self) -> Result<(), Rejection> {
            let mut depth = 0_usize;
            while let Some(&c) = self.bytes.get(self.at) {
                self.at += 1;
                match c {
                    b'\\' => self.at += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
            Err(Rejection::Uninspectable)
        }

        fn hex_string(&mut self) -> Result<(), Rejection> {
            self.at += 1;
            while let Some(&c) = self.bytes.get(self.at) {
                self.at += 1;
                if c == b'>' {
                    return Ok(());
                }
                if !(whitespace(c) || hex(c).is_some()) {
                    return Err(Rejection::Uninspectable);
                }
            }
            Err(Rejection::Uninspectable)
        }
    }

    /// Valor de um dicionário de fluxo, só com o necessário para decidir a decodificação.
    enum Value {
        Name(Vec<u8>),
        Integer(i64),
        Null,
        Reference,
        Dictionary(Dictionary),
        Array(Vec<Value>),
        Other,
    }

    struct Dictionary(Vec<(Vec<u8>, Value)>);

    impl Dictionary {
        fn get(&self, key: &[u8]) -> Option<&Value> {
            self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
        }
        fn name(&self, key: &[u8]) -> Option<&[u8]> {
            match self.get(key) {
                Some(Value::Name(name)) => Some(name),
                _ => None,
            }
        }
    }

    const VALUE_DEPTH: usize = 32;

    fn integer(word: &[u8]) -> Option<i64> {
        std::str::from_utf8(word).ok()?.parse().ok()
    }

    fn value(lexer: &mut Lexer, token: Token, depth: usize) -> Result<Value, Rejection> {
        if depth > VALUE_DEPTH {
            return Err(Rejection::Uninspectable);
        }
        Ok(match token {
            Token::Name(name) => Value::Name(name),
            Token::Text => Value::Other,
            Token::DictOpen => Value::Dictionary(dictionary_body(lexer, depth + 1)?),
            Token::ArrayOpen => {
                let mut items = Vec::new();
                loop {
                    match lexer.next()?.ok_or(Rejection::Uninspectable)? {
                        (_, Token::ArrayClose) => break,
                        (_, token) => items.push(value(lexer, token, depth + 1)?),
                    }
                }
                Value::Array(items)
            }
            Token::Word(b"null") => Value::Null,
            Token::Word(word) => match integer(word) {
                Some(number) => {
                    // Referência indireta `N G R`: confere à frente sem consumir se não for.
                    let saved = lexer.at;
                    let reference = matches!(lexer.next()?, Some((_, Token::Word(g))) if integer(g).is_some())
                        && matches!(lexer.next()?, Some((_, Token::Word(b"R"))));
                    if reference {
                        Value::Reference
                    } else {
                        lexer.at = saved;
                        Value::Integer(number)
                    }
                }
                None => Value::Other,
            },
            Token::DictClose | Token::ArrayClose | Token::Brace => {
                return Err(Rejection::Uninspectable);
            }
        })
    }

    /// Entradas até o `>>` correspondente. Chave repetida é ambígua e é recusada. As
    /// chaves já vistas ficam num conjunto: dicionário enorme não custa tempo quadrático.
    fn dictionary_body(lexer: &mut Lexer, depth: usize) -> Result<Dictionary, Rejection> {
        let mut entries: Vec<(Vec<u8>, Value)> = Vec::new();
        let mut seen: HashSet<Vec<u8>> = HashSet::new();
        loop {
            match lexer.next()?.ok_or(Rejection::Uninspectable)? {
                (_, Token::DictClose) => return Ok(Dictionary(entries)),
                (_, Token::Name(key)) => {
                    let (_, token) = lexer.next()?.ok_or(Rejection::Uninspectable)?;
                    let item = value(lexer, token, depth)?;
                    if !seen.insert(key.clone()) {
                        return Err(Rejection::Uninspectable);
                    }
                    entries.push((key, item));
                }
                _ => return Err(Rejection::Uninspectable),
            }
        }
    }

    /// Lê o dicionário que ocupa exatamente o trecho informado (de `<<` a `>>`).
    fn parse_dictionary(span: &[u8]) -> Result<Dictionary, Rejection> {
        let mut lexer = Lexer {
            bytes: span,
            at: 0,
            steps: MAX_STEPS,
            cancel: None,
        };
        let Some((_, Token::DictOpen)) = lexer.next()? else {
            return Err(Rejection::Uninspectable);
        };
        let dictionary = dictionary_body(&mut lexer, 0)?;
        if lexer.next()?.is_some() {
            return Err(Rejection::Uninspectable);
        }
        Ok(dictionary)
    }

    /// Dados de fluxo que, gravados como estão entre `stream` e `endstream`, teriam
    /// palavra de estrutura ou nome ativo nos bytes do arquivo, e a verificação recusaria
    /// a cópia (revisão 010-fix3, I3: bloco não compactado com `(trailer de obra) Tj`).
    /// A cópia grava esses dados em hexadecimal, que não forma nenhuma das palavras.
    pub fn exposes_structure(data: &[u8]) -> bool {
        structure_words(data, false, |_| Err(Rejection::Uninspectable)).is_err()
            || check_names(data, Scope::Objects).is_err()
    }

    pub(super) fn inspect(bytes: &[u8]) -> Result<(), Rejection> {
        inspect_limited(bytes, MAX_EXPANDED_BYTES)
    }

    /// Verificação estrutural com orçamento de passos e cancelamento cooperativo:
    /// `cancel` é consultado periodicamente e interrompe com recusa.
    pub fn verify(bytes: &[u8], cancel: &AtomicBool) -> Result<(), Rejection> {
        verify_with(bytes, MAX_EXPANDED_BYTES, MAX_STEPS, Some(cancel))
    }

    /// Entrada de tabela de referências (clássica ou em fluxo) que aponta um objeto.
    enum Entry {
        /// Objeto no nível superior do arquivo, no deslocamento informado.
        At {
            number: i64,
            generation: i64,
            offset: i64,
        },
        /// Objeto comprimido dentro de um fluxo de objetos.
        In { stream: i64, index: i64 },
    }

    /// O que a inspeção de um fluxo descobriu sobre ele.
    enum Kind {
        /// Fluxo de objetos, com `/N` quando direto.
        Objects(Option<i64>),
        /// Tabela de referências em fluxo: entradas e `/Prev`.
        Xref(Vec<Entry>, Option<i64>),
        Other,
    }

    /// Palavras de estrutura do PDF: `N G obj`, `endobj`, `stream`, `endstream`, `xref`
    /// e `trailer`, como palavras isoladas. Com `stream_needs_eol`, `stream` só conta
    /// seguido de fim de linha (forma como um leitor reconhece o início de dados).
    fn structure_words(
        bytes: &[u8],
        stream_needs_eol: bool,
        mut visit: impl FnMut(usize) -> Result<(), Rejection>,
    ) -> Result<(), Rejection> {
        for at in 0..bytes.len() {
            let found = match bytes[at] {
                b's' => {
                    keyword(bytes, at, b"stream")
                        && (!stream_needs_eol || matches!(bytes.get(at + 6), Some(b'\r' | b'\n')))
                }
                b'e' => keyword(bytes, at, b"endstream") || keyword(bytes, at, b"endobj"),
                b'x' => keyword(bytes, at, b"xref"),
                b't' => keyword(bytes, at, b"trailer"),
                b'o' => keyword(bytes, at, b"obj") && object_header_before(bytes, at),
                _ => false,
            };
            if found {
                visit(at)?;
            }
        }
        Ok(())
    }

    /// `inteiro espaço inteiro espaço` imediatamente antes de `obj`.
    fn object_header_before(bytes: &[u8], obj: usize) -> bool {
        let mut at = obj;
        for _ in 0..2 {
            let spaces = at;
            while at > 0 && whitespace(bytes[at - 1]) {
                at -= 1;
            }
            if at == spaces {
                return false;
            }
            let digits = at;
            while at > 0 && bytes[at - 1].is_ascii_digit() {
                at -= 1;
            }
            if at == digits {
                return false;
            }
        }
        at == 0 || whitespace(bytes[at - 1]) || delimiter(bytes[at - 1])
    }

    /// Conferências baratas do arquivo inteiro: versão do cabeçalho, `%%EOF` nos 1024
    /// bytes finais e nada além de espaços depois dele (dados escondidos no fim).
    pub(super) fn ending(bytes: &[u8]) -> Result<(), Rejection> {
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
        Ok(())
    }

    /// Mesma inspeção com limite de expansão informado (testes usam limites menores).
    ///
    /// O arquivo é percorrido pela sintaxe do PDF: comentários, cadeias e nomes não são
    /// confundidos com estrutura. Cada objeto `N G obj` precisa estar no nível superior;
    /// cada `stream` precisa vir logo depois do `>>` que fecha o dicionário do objeto,
    /// com `/Length` direto que termina exatamente antes do `endstream`. Depois:
    ///
    /// - toda palavra de estrutura do arquivo (ver [`structure_words`]) precisa ser uma
    ///   das reconhecidas nessa leitura; dentro de dados de fluxo, cadeia ou comentário,
    ///   ela tornaria o arquivo legível de outro jeito por algum leitor;
    /// - toda entrada das tabelas de referências precisa apontar exatamente para o início
    ///   de um objeto reconhecido, com o mesmo número, e todo objeto comprimido precisa
    ///   estar num fluxo de objetos inspecionado;
    /// - todo `startxref`, `/Prev` e `/XRefStm` precisa apontar para uma tabela
    ///   reconhecida.
    pub(super) fn inspect_limited(bytes: &[u8], limit: usize) -> Result<(), Rejection> {
        verify_with(bytes, limit, MAX_STEPS, None)
    }

    /// Verificação com limites informados (testes usam orçamentos menores).
    pub(super) fn verify_with(
        bytes: &[u8],
        limit: usize,
        steps: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<(), Rejection> {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(Rejection::Uninspectable);
        }
        ending(bytes)?;
        // Proteção por senha impede conferir o conteúdo; nomes longos são procurados em
        // qualquer posição, inclusive dentro de dados binários e fluxos não decodificados.
        check_names(bytes, Scope::Binary)?;
        let mut budget = Budget {
            expanded: 0,
            streams: 0,
            limit: limit.min(MAX_EXPANDED_BYTES),
        };
        let mut lexer = Lexer {
            bytes,
            at: 0,
            steps,
            cancel,
        };
        let mut open: Vec<usize> = Vec::new();
        let mut arrays = 0_usize;
        let mut last_dictionary: Option<(usize, usize)> = None;
        // Dois últimos inteiros seguidos no nível superior (posição e valor).
        let mut recent: [Option<(usize, i64)>; 2] = [None, None];
        // Objeto aberto: número e deslocamento.
        let mut current: Option<(i64, usize)> = None;
        // Posições das palavras de estrutura reconhecidas, em ordem crescente.
        let mut recognized: Vec<usize> = Vec::new();
        // Início de cada objeto do nível superior: deslocamento -> (número, geração).
        let mut objects: HashMap<usize, (i64, i64)> = HashMap::new();
        // Fluxos de objetos inspecionados: número -> `/N`.
        let mut object_streams: HashMap<i64, Option<i64>> = HashMap::new();
        let mut entries: Vec<Entry> = Vec::new();
        // Tabelas reconhecidas: posição de `xref` ou início do objeto do fluxo XRef.
        let mut tables: Vec<usize> = Vec::new();
        let mut xref_streams: Vec<usize> = Vec::new();
        // Apontadores para tabelas (`startxref`, `/Prev`) e para fluxos XRef (`/XRefStm`).
        let mut pointers: Vec<(i64, bool)> = Vec::new();
        let mut objects_from = 0;
        while let Some((start, token)) = lexer.next()? {
            let top = open.is_empty() && arrays == 0;
            let integer_word = match &token {
                Token::Word(word) if top => integer(word),
                _ => None,
            };
            let closed = match token {
                Token::DictOpen => {
                    open.push(start);
                    None
                }
                Token::DictClose => {
                    let from = open.pop().ok_or(Rejection::Uninspectable)?;
                    (open.is_empty() && arrays == 0).then_some((from, lexer.at))
                }
                Token::ArrayOpen => {
                    arrays += 1;
                    None
                }
                Token::ArrayClose => {
                    arrays = arrays.checked_sub(1).ok_or(Rejection::Uninspectable)?;
                    None
                }
                Token::Word(b"obj") => {
                    let (Some((offset, number)), Some((_, generation))) = (recent[0], recent[1])
                    else {
                        return Err(Rejection::Uninspectable);
                    };
                    if !top || current.is_some() || number < 0 || generation < 0 {
                        return Err(Rejection::Uninspectable);
                    }
                    objects.insert(offset, (number, generation));
                    if objects.len() > MAX_OBJECTS {
                        return Err(Rejection::Uninspectable);
                    }
                    current = Some((number, offset));
                    recognized.push(start);
                    None
                }
                Token::Word(b"endobj") => {
                    if !top || current.take().is_none() {
                        return Err(Rejection::Uninspectable);
                    }
                    recognized.push(start);
                    None
                }
                Token::Word(b"stream") => {
                    let (from, to) = last_dictionary.ok_or(Rejection::Uninspectable)?;
                    let (number, offset) = current.ok_or(Rejection::Uninspectable)?;
                    if to - from > MAX_STREAM_DICTIONARY {
                        return Err(Rejection::Uninspectable);
                    }
                    // Texto de objetos antes do fluxo: todos os nomes.
                    check_names(&bytes[objects_from..lexer.at], Scope::Objects)?;
                    let mut data_start = lexer.at;
                    if bytes.get(data_start) == Some(&b'\r') {
                        data_start += 1;
                    }
                    if bytes.get(data_start) == Some(&b'\n') {
                        data_start += 1;
                    }
                    let dictionary = parse_dictionary(&bytes[from..to])?;
                    let (data_end, keyword_at) = stream_end(&dictionary, bytes, data_start)?;
                    match stream(&dictionary, &bytes[data_start..data_end], &mut budget)? {
                        Kind::Objects(count) => {
                            object_streams.insert(number, count);
                        }
                        Kind::Xref(found, prev) => {
                            entries.extend(found);
                            if entries.len() > MAX_OBJECTS {
                                return Err(Rejection::Uninspectable);
                            }
                            pointers.extend(prev.map(|p| (p, false)));
                            tables.push(offset);
                            xref_streams.push(offset);
                        }
                        Kind::Other => {}
                    }
                    recognized.push(start);
                    recognized.push(keyword_at);
                    lexer.at = keyword_at + 9;
                    objects_from = lexer.at;
                    None
                }
                Token::Word(b"xref") => {
                    if !top || current.is_some() {
                        return Err(Rejection::Uninspectable);
                    }
                    recognized.push(start);
                    tables.push(start);
                    let trailer = xref_table(&mut lexer, &mut entries)?;
                    recognized.push(trailer.0);
                    pointers.extend(trailer.1.map(|p| (p, false)));
                    pointers.extend(trailer.2.map(|p| (p, true)));
                    None
                }
                Token::Word(b"startxref") => {
                    if !top || current.is_some() {
                        return Err(Rejection::Uninspectable);
                    }
                    match lexer.next()? {
                        Some((_, Token::Word(word))) => {
                            let value = integer(word).ok_or(Rejection::Uninspectable)?;
                            pointers.push((value, false));
                        }
                        _ => return Err(Rejection::Uninspectable),
                    }
                    None
                }
                Token::Word(b"endstream" | b"trailer") => return Err(Rejection::Uninspectable),
                _ => None,
            };
            recent = match integer_word {
                Some(value) => [recent[1], Some((start, value))],
                None => [None, None],
            };
            last_dictionary = closed;
        }
        if !open.is_empty() || arrays > 0 || current.is_some() {
            return Err(Rejection::Uninspectable);
        }
        check_names(&bytes[objects_from.min(bytes.len())..], Scope::Objects)?;
        // Palavra de estrutura que a leitura acima não reconheceu (dentro de dados de
        // fluxo, cadeia ou comentário) pode ser lida como estrutura por outro leitor.
        structure_words(bytes, false, |at| {
            if recognized.binary_search(&at).is_ok() {
                Ok(())
            } else {
                Err(Rejection::Uninspectable)
            }
        })?;
        for entry in &entries {
            let valid = match *entry {
                Entry::At {
                    number,
                    generation,
                    offset,
                } => {
                    usize::try_from(offset)
                        .ok()
                        .and_then(|offset| objects.get(&offset))
                        == Some(&(number, generation))
                }
                Entry::In { stream, index } => match object_streams.get(&stream) {
                    Some(Some(count)) => (0..*count).contains(&index),
                    Some(None) => index >= 0,
                    None => false,
                },
            };
            if !valid {
                return Err(Rejection::Uninspectable);
            }
        }
        // Muitas tabelas ou apontadores só servem para prender a verificação; a
        // conferência usa conjuntos, sem custo quadrático.
        if tables.len() > MAX_TABLES || pointers.len() > MAX_TABLES * 2 {
            return Err(Rejection::Uninspectable);
        }
        let tables: HashSet<usize> = tables.into_iter().collect();
        let xref_streams: HashSet<usize> = xref_streams.into_iter().collect();
        for (pointer, stream_only) in pointers {
            let target = usize::try_from(pointer).map_err(|_| Rejection::Uninspectable)?;
            let list = if stream_only { &xref_streams } else { &tables };
            if !list.contains(&target) {
                return Err(Rejection::Uninspectable);
            }
        }
        Ok(())
    }

    /// Tabela de referências clássica, depois de `xref`: subseções `início quantidade`
    /// com entradas `deslocamento geração n|f`, até `trailer` e seu dicionário. Devolve a
    /// posição de `trailer`, `/Prev` e `/XRefStm`.
    fn xref_table(
        lexer: &mut Lexer,
        entries: &mut Vec<Entry>,
    ) -> Result<(usize, Option<i64>, Option<i64>), Rejection> {
        let number = |lexer: &mut Lexer| match lexer.next()? {
            Some((_, Token::Word(word))) => integer(word).ok_or(Rejection::Uninspectable),
            _ => Err(Rejection::Uninspectable),
        };
        loop {
            let saved = lexer.at;
            match lexer.next()?.ok_or(Rejection::Truncated)? {
                (at, Token::Word(b"trailer")) => {
                    let Some((_, Token::DictOpen)) = lexer.next()? else {
                        return Err(Rejection::Uninspectable);
                    };
                    let trailer = dictionary_body(lexer, 0)?;
                    let pointer = |key: &[u8]| match trailer.get(key) {
                        None => Ok(None),
                        Some(Value::Integer(value)) => Ok(Some(*value)),
                        _ => Err(Rejection::Uninspectable),
                    };
                    return Ok((at, pointer(b"Prev")?, pointer(b"XRefStm")?));
                }
                (_, Token::Word(_)) => {
                    lexer.at = saved;
                    let first = number(lexer)?;
                    let count = number(lexer)?;
                    if first < 0 || count < 0 {
                        return Err(Rejection::Uninspectable);
                    }
                    for index in 0..count {
                        if entries.len() >= MAX_OBJECTS {
                            return Err(Rejection::Uninspectable);
                        }
                        let offset = number(lexer)?;
                        let generation = number(lexer)?;
                        match lexer.next()? {
                            Some((_, Token::Word(b"n"))) => entries.push(Entry::At {
                                number: first.checked_add(index).ok_or(Rejection::Uninspectable)?,
                                generation,
                                offset,
                            }),
                            Some((_, Token::Word(b"f"))) => {}
                            _ => return Err(Rejection::Uninspectable),
                        }
                    }
                }
                _ => return Err(Rejection::Uninspectable),
            }
        }
    }

    /// `/Length` precisa ser inteiro direto. Os dados terminam exatamente nele, e depois
    /// só pode vir um fim de linha e `endstream`. Comprimento indireto é recusado: ele
    /// pode cobrir mais que o trecho até o primeiro `endstream`, e o restante ficaria
    /// escondido da inspeção. Devolve o fim dos dados e a posição de `endstream`.
    fn stream_end(
        dictionary: &Dictionary,
        bytes: &[u8],
        data_start: usize,
    ) -> Result<(usize, usize), Rejection> {
        let Some(Value::Integer(length)) = dictionary.get(b"Length") else {
            return Err(Rejection::Uninspectable);
        };
        let wrong = || {
            if find(bytes, b"endstream", data_start).is_none() {
                Rejection::Truncated
            } else {
                Rejection::Uninspectable
            }
        };
        let data_end = usize::try_from(*length)
            .ok()
            .and_then(|l| data_start.checked_add(l))
            .filter(|end| *end <= bytes.len())
            .ok_or_else(wrong)?;
        let mut at = data_end;
        if bytes.get(at) == Some(&b'\r') {
            at += 1;
        }
        if bytes.get(at) == Some(&b'\n') {
            at += 1;
        }
        let closes = bytes.get(at..at + 9) == Some(b"endstream")
            && bytes
                .get(at + 9)
                .is_none_or(|b| whitespace(*b) || delimiter(*b));
        if closes {
            Ok((data_end, at))
        } else {
            Err(wrong())
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Filter {
        Flate,
        AsciiHex,
        Ascii85,
        /// Codificação de imagem: dados de pixel, não contêm objetos.
        Image,
    }

    fn filter(name: &[u8]) -> Result<Filter, Rejection> {
        match name {
            b"FlateDecode" | b"Fl" => Ok(Filter::Flate),
            b"ASCIIHexDecode" | b"AHx" => Ok(Filter::AsciiHex),
            b"ASCII85Decode" | b"A85" => Ok(Filter::Ascii85),
            b"DCTDecode" | b"DCT" | b"JPXDecode" | b"CCITTFaxDecode" | b"CCF" | b"JBIG2Decode" => {
                Ok(Filter::Image)
            }
            _ => Err(Rejection::Uninspectable),
        }
    }

    /// Filtros do dicionário do fluxo, na ordem de decodificação. Filtro desconhecido,
    /// referência indireta ou lista malformada tornam o fluxo impossível de conferir.
    fn filters(dictionary: &Dictionary) -> Result<Vec<Filter>, Rejection> {
        let list = match dictionary.get(b"Filter") {
            None | Some(Value::Null) => return Ok(vec![]),
            Some(Value::Name(name)) => vec![filter(name)?],
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Value::Name(name) => filter(name),
                    _ => Err(Rejection::Uninspectable),
                })
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err(Rejection::Uninspectable),
        };
        if list.is_empty() || list.len() > 4 {
            return Err(Rejection::Uninspectable);
        }
        Ok(list)
    }

    /// Preditor de `/DecodeParms` (PNG 10 a 15 ou TIFF 2).
    struct Predictor {
        kind: i64,
        colors: usize,
        bits: usize,
        columns: usize,
    }

    fn predictor(parms: &Dictionary) -> Result<Option<Predictor>, Rejection> {
        let int = |key: &[u8], default: i64| match parms.get(key) {
            None => Ok(default),
            Some(Value::Integer(v)) => Ok(*v),
            _ => Err(Rejection::Uninspectable),
        };
        let kind = int(b"Predictor", 1)?;
        if kind == 1 {
            return Ok(None);
        }
        let colors = int(b"Colors", 1)?;
        let bits = int(b"BitsPerComponent", 8)?;
        let columns = int(b"Columns", 1)?;
        if !(kind == 2 || (10..=15).contains(&kind))
            || !(1..=32).contains(&colors)
            || ![1, 2, 4, 8, 16].contains(&bits)
            || !(1..=65_536).contains(&columns)
        {
            return Err(Rejection::Uninspectable);
        }
        Ok(Some(Predictor {
            kind,
            colors: colors as usize,
            bits: bits as usize,
            columns: columns as usize,
        }))
    }

    /// Preditores por filtro. Parâmetros indiretos ou em quantidade diferente dos filtros
    /// são recusados.
    fn predictors(
        dictionary: &Dictionary,
        count: usize,
    ) -> Result<Vec<Option<Predictor>>, Rejection> {
        match dictionary.get(b"DecodeParms") {
            None | Some(Value::Null) => Ok((0..count).map(|_| None).collect()),
            Some(Value::Dictionary(parms)) if count == 1 => Ok(vec![predictor(parms)?]),
            Some(Value::Array(items)) if items.len() == count => items
                .iter()
                .map(|item| match item {
                    Value::Null => Ok(None),
                    Value::Dictionary(parms) => predictor(parms),
                    _ => Err(Rejection::Uninspectable),
                })
                .collect(),
            _ => Err(Rejection::Uninspectable),
        }
    }

    fn paeth(left: u8, up: u8, corner: u8) -> u8 {
        let p = i16::from(left) + i16::from(up) - i16::from(corner);
        let (a, b, c) = (
            (p - i16::from(left)).abs(),
            (p - i16::from(up)).abs(),
            (p - i16::from(corner)).abs(),
        );
        if a <= b && a <= c {
            left
        } else if b <= c {
            up
        } else {
            corner
        }
    }

    /// Desfaz o preditor; o resultado nunca é maior que a entrada.
    fn unpredict(data: &[u8], predictor: &Predictor) -> Result<Vec<u8>, Rejection> {
        let pixel_bits = predictor.colors * predictor.bits;
        let row = (pixel_bits * predictor.columns).div_ceil(8);
        let step = pixel_bits.div_ceil(8);
        if predictor.kind == 2 {
            // TIFF: somente 8 bits por componente.
            if predictor.bits != 8 {
                return Err(Rejection::Uninspectable);
            }
            let mut out = data.to_vec();
            for line in out.chunks_mut(row) {
                for i in step..line.len() {
                    line[i] = line[i].wrapping_add(line[i - step]);
                }
            }
            return Ok(out);
        }
        let mut out = Vec::with_capacity(data.len());
        let mut prior = vec![0_u8; row.min(data.len())];
        for chunk in data.chunks(row + 1) {
            let (&kind, line) = chunk.split_first().ok_or(Rejection::Uninspectable)?;
            let mut current = line.to_vec();
            for i in 0..current.len() {
                let left = if i >= step { current[i - step] } else { 0 };
                let up = prior[i];
                let corner = if i >= step { prior[i - step] } else { 0 };
                let add = match kind {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                    4 => paeth(left, up, corner),
                    _ => return Err(Rejection::Uninspectable),
                };
                current[i] = current[i].wrapping_add(add);
            }
            prior[..current.len()].copy_from_slice(&current);
            out.extend_from_slice(&current);
        }
        Ok(out)
    }

    /// Decodifica o fluxo e procura nomes ativos. Dados externos (`/F`) não podem ser
    /// conferidos. Só imagem declarada pula a decodificação: fluxo com `/Type /ObjStm`,
    /// `/N` ou `/First` é tratado como fluxo de objetos, que todo leitor precisa
    /// decodificar por inteiro, e nunca como imagem. Os dados decodificados de fluxo que
    /// não é de objetos não podem conter palavras de estrutura; os da tabela de
    /// referências em fluxo são lidos para conferir as entradas.
    fn stream(
        dictionary: &Dictionary,
        data: &[u8],
        budget: &mut Budget,
    ) -> Result<Kind, Rejection> {
        budget.streams += 1;
        if budget.streams > MAX_PDF_STREAMS {
            return Err(Rejection::Uninspectable);
        }
        if [&b"F"[..], b"FFilter", b"FDecodeParms"]
            .iter()
            .any(|key| dictionary.get(key).is_some())
        {
            return Err(Rejection::Uninspectable);
        }
        let chain = filters(dictionary)?;
        let object_stream = dictionary.name(b"Type") == Some(b"ObjStm")
            || dictionary.get(b"N").is_some()
            || dictionary.get(b"First").is_some();
        let image = !object_stream
            && dictionary.name(b"Subtype") == Some(b"Image")
            && (dictionary.get(b"Type").is_none() || dictionary.name(b"Type") == Some(b"XObject"));
        if image {
            // Dados de pixel não contêm objetos; os nomes longos e as palavras de
            // estrutura são procurados nos bytes do arquivo inteiro.
            return Ok(Kind::Other);
        }
        if chain.contains(&Filter::Image) {
            // Codificação de imagem em fluxo que não é imagem declarada: não há como conferir.
            return Err(Rejection::Uninspectable);
        }
        let predictors = predictors(dictionary, chain.len())?;
        let mut current = data.to_vec();
        for (step, predictor) in chain.into_iter().zip(predictors) {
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
            let decoded = match predictor {
                None => decoded,
                Some(p) if step == Filter::Flate => unpredict(&decoded, &p)?,
                Some(_) => return Err(Rejection::Uninspectable),
            };
            budget.expanded = budget.expanded.saturating_add(decoded.len());
            if budget.expanded > budget.limit {
                return Err(Rejection::Uninspectable);
            }
            current = decoded;
        }
        // Só dados de fluxo de objetos são lidos como objetos: neles valem todos os nomes.
        // Nos demais (conteúdo, fontes, perfis de cor), chaves curtas coincidiriam por
        // acaso em dados binários; os nomes longos continuam valendo.
        check_names(
            &current,
            if object_stream {
                Scope::Objects
            } else {
                Scope::Binary
            },
        )?;
        if object_stream {
            return match dictionary.get(b"N") {
                Some(Value::Integer(count)) => Ok(Kind::Objects(Some(*count))),
                _ => Ok(Kind::Objects(None)),
            };
        }
        // Dados decodificados de conteúdo, fonte, perfil ou imagem nunca são lidos como
        // estrutura por um leitor: a verificação não procura palavras de estrutura neles
        // (revisão 010-fix3, I3). Texto de página como `(trailer de obra) Tj` é legítimo.
        // As palavras continuam conferidas nos bytes do arquivo.
        if dictionary.name(b"Type") == Some(b"XRef") {
            return xref_stream(dictionary, &current);
        }
        Ok(Kind::Other)
    }

    /// Entradas da tabela de referências em fluxo (`/W`, `/Size`, `/Index`) e `/Prev`.
    /// Tamanho dos dados diferente do declarado ou tipo de entrada desconhecido são
    /// recusados.
    fn xref_stream(dictionary: &Dictionary, data: &[u8]) -> Result<Kind, Rejection> {
        let ints = |value: Option<&Value>| -> Result<Vec<i64>, Rejection> {
            match value {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| match item {
                        Value::Integer(v) => Ok(*v),
                        _ => Err(Rejection::Uninspectable),
                    })
                    .collect(),
                _ => Err(Rejection::Uninspectable),
            }
        };
        let widths = ints(dictionary.get(b"W"))?;
        if widths.len() != 3 || widths.iter().any(|w| !(0..=8).contains(w)) || widths[1] == 0 {
            return Err(Rejection::Uninspectable);
        }
        let widths: Vec<usize> = widths.iter().map(|w| *w as usize).collect();
        let row = widths.iter().sum::<usize>();
        let Some(Value::Integer(size)) = dictionary.get(b"Size") else {
            return Err(Rejection::Uninspectable);
        };
        let index = match dictionary.get(b"Index") {
            None => vec![0, *size],
            value => ints(value)?,
        };
        if !index.len().is_multiple_of(2) || index.iter().any(|v| *v < 0) {
            return Err(Rejection::Uninspectable);
        }
        let total = index
            .chunks(2)
            .try_fold(0_usize, |acc, pair| {
                acc.checked_add(usize::try_from(pair[1]).ok()?)
            })
            .ok_or(Rejection::Uninspectable)?;
        if total.checked_mul(row) != Some(data.len()) {
            return Err(Rejection::Uninspectable);
        }
        let field = |bytes: &[u8]| {
            bytes
                .iter()
                .fold(0_i64, |acc, b| (acc << 8) | i64::from(*b))
        };
        let mut rows = data.chunks(row);
        let mut entries = Vec::new();
        for pair in index.chunks(2) {
            let last = pair[0]
                .checked_add(pair[1])
                .ok_or(Rejection::Uninspectable)?;
            for number in pair[0]..last {
                let row = rows.next().ok_or(Rejection::Uninspectable)?;
                let (kind, rest) = row.split_at(widths[0]);
                let (second, third) = rest.split_at(widths[1]);
                let kind = if widths[0] == 0 { 1 } else { field(kind) };
                let (second, third) = (field(second), field(third));
                match kind {
                    0 => {}
                    _ if entries.len() >= MAX_OBJECTS => return Err(Rejection::Uninspectable),
                    1 => entries.push(Entry::At {
                        number,
                        generation: third,
                        offset: second,
                    }),
                    2 => entries.push(Entry::In {
                        stream: second,
                        index: third,
                    }),
                    _ => return Err(Rejection::Uninspectable),
                }
            }
        }
        let prev = match dictionary.get(b"Prev") {
            None => None,
            Some(Value::Integer(value)) => Some(*value),
            _ => return Err(Rejection::Uninspectable),
        };
        Ok(Kind::Xref(entries, prev))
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
