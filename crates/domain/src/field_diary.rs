//! Diário de obra, fotos e registros de campo (issue 28; OP16 adaptada; decisão 0026,
//! pendente de confirmação).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - uma folha por obra e dia, só para obra com contrato Em andamento, com data entre o
//!   início autorizado mais antigo desses contratos e hoje;
//! - a folha tem revisões numeradas; cada revisão passa por rascunho, em revisão e
//!   confirmada. Confirmada é definitiva: mudar exige nova revisão com motivo, que guarda a
//!   anterior inteira;
//! - quem confere e confirma não escreveu nem enviou a revisão;
//! - a coordenada de uma foto só vem do próprio arquivo (dados EXIF de localização), lida
//!   pelo servidor; sem coordenada no arquivo, nada é preenchido.
use crate::CivilDate;
use crate::decimal::ExactDecimal;
use crate::portfolio::{GeoPoint, parse_point};

/// Versão das regras gravada na auditoria e na ficha.
pub const RULESET: &str = "C360-DIARIO-1";
/// Limites de cada revisão (repetidos no banco).
pub const MAX_TEAMS: usize = 30;
pub const MAX_TEAM_PEOPLE: u32 = 999;
pub const MAX_SERVICES: usize = 50;
pub const MAX_IMPEDIMENTS: usize = 20;
pub const MAX_RESPONSIBLES: usize = 10;
pub const MAX_PHOTOS: usize = 30;
pub const MAX_REVISIONS: i32 = 99;
pub const NOTES_MAX: usize = 4000;
pub const REASON_MIN: usize = 10;
pub const REASON_MAX: usize = 1000;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum DiaryError {
    #[error(
        "A data do diário não pode estar no futuro. Registre o dia de hoje ou um dia anterior."
    )]
    DateInFuture,
    #[error(
        "A data do diário fica antes do início da execução autorizado nesta obra ({0}). Escolha um dia a partir dessa data."
    )]
    BeforeStart(String),
    #[error(
        "Esta obra não tem contrato Em andamento. O diário começa depois da autorização da ordem de início de um contrato da obra."
    )]
    NoExecution,
    #[error("Equipe {0}: informe a função com 2 a 80 caracteres, numa linha.")]
    TeamRole(usize),
    #[error("Equipe {0}: informe a quantidade de pessoas, um número inteiro de 1 a 999.")]
    TeamQuantity(usize),
    #[error("A revisão aceita até 30 linhas de equipe.")]
    TooManyTeams,
    #[error("A revisão aceita até 50 serviços executados.")]
    TooManyServices,
    #[error("Serviço {0}: a observação tem até 300 caracteres, numa linha.")]
    ServiceNote(usize),
    #[error("O mesmo serviço aparece mais de uma vez. Junte as observações numa linha só.")]
    DuplicateService,
    #[error("Impedimento {0}: descreva com 5 a 500 caracteres, numa linha.")]
    Impediment(usize),
    #[error("A revisão aceita até 20 impedimentos.")]
    TooManyImpediments,
    #[error("A revisão aceita até 10 responsáveis.")]
    TooManyResponsibles,
    #[error("A mesma pessoa aparece mais de uma vez entre os responsáveis.")]
    DuplicateResponsible,
    #[error("As observações têm até 4.000 caracteres.")]
    Notes,
    #[error("Escolha o tempo da manhã e o da tarde e a condição do terreno antes de enviar.")]
    ConditionsMissing,
    #[error(
        "Informe ao menos uma equipe no canteiro ou um impedimento que explique o dia sem equipe antes de enviar."
    )]
    NothingRecorded,
    #[error("Escolha ao menos um responsável pelo registro antes de enviar.")]
    NoResponsible,
    #[error("O motivo tem de 10 a 1.000 caracteres, numa linha.")]
    Reason,
    #[error("Legenda da foto: de 3 a 200 caracteres, numa linha.")]
    Caption,
    #[error("Local da foto: de 2 a 120 caracteres, numa linha.")]
    Place,
    #[error("Hora da foto: use o formato HH:MM, de 00:00 a 23:59, ou deixe em branco.")]
    Time,
    #[error("A revisão aceita até 30 fotos.")]
    TooManyPhotos,
}

macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name { $($variant,)+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text,)+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

choice!(
    /// Situação de cada revisão da folha.
    State {
        Draft = "draft", "Rascunho";
        InReview = "in_review", "Em conferência";
        Confirmed = "confirmed", "Confirmada";
    }
);
choice!(
    /// Tempo observado num período do dia.
    Weather {
        Clear = "clear", "Bom";
        Cloudy = "cloudy", "Nublado";
        LightRain = "light_rain", "Chuva fraca";
        HeavyRain = "heavy_rain", "Chuva forte";
    }
);
choice!(
    /// Condição do terreno para trabalhar.
    Site {
        Dry = "dry", "Seco e praticável";
        Wet = "wet", "Úmido, praticável com cuidado";
        Impractical = "impractical", "Alagado ou impraticável";
    }
);
choice!(
    /// Origem da coordenada de uma foto.
    CoordinateSource {
        File = "file", "Lida do próprio arquivo";
        Absent = "absent", "Sem coordenada no arquivo";
        // Revisão 028, M1: localização no arquivo que o servidor não leu (incompleta,
        // ilegível ou em formato não lido, como XMP). O original pode conter a localização.
        Unreadable = "unreadable", "Coordenada não lida do arquivo";
    }
);

/// Texto numa linha, sem controle, com quantidade de caracteres entre `min` e `max`.
pub fn line(value: &str, min: usize, max: usize) -> Option<String> {
    let value = value.trim();
    let count = value.chars().count();
    ((min..=max).contains(&count) && !value.chars().any(char::is_control)).then(|| value.to_owned())
}

/// Texto de várias linhas (observações): sem controles além de quebra de linha.
pub fn notes(value: &str) -> Result<String, DiaryError> {
    let value = value.replace("\r\n", "\n");
    let value = value.trim();
    if value.chars().count() > NOTES_MAX || value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(DiaryError::Notes);
    }
    Ok(value.to_owned())
}

/// Uma linha de equipe: função e quantidade de pessoas.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Team {
    pub role: String,
    pub quantity: u32,
}

pub fn teams(rows: &[(String, String)]) -> Result<Vec<Team>, DiaryError> {
    if rows.len() > MAX_TEAMS {
        return Err(DiaryError::TooManyTeams);
    }
    rows.iter()
        .enumerate()
        .map(|(i, (role, quantity))| {
            let role = line(role, 2, 80).ok_or(DiaryError::TeamRole(i + 1))?;
            let quantity = quantity
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|q| (1..=MAX_TEAM_PEOPLE).contains(q))
                .ok_or(DiaryError::TeamQuantity(i + 1))?;
            Ok(Team { role, quantity })
        })
        .collect()
}

pub fn impediments(rows: &[String]) -> Result<Vec<String>, DiaryError> {
    if rows.len() > MAX_IMPEDIMENTS {
        return Err(DiaryError::TooManyImpediments);
    }
    rows.iter()
        .enumerate()
        .map(|(i, v)| line(v, 5, 500).ok_or(DiaryError::Impediment(i + 1)))
        .collect()
}

/// Observação de serviço executado: até 300 caracteres, pode ficar em branco.
pub fn service_note(index: usize, value: &str) -> Result<String, DiaryError> {
    line(value, 0, 300).ok_or(DiaryError::ServiceNote(index))
}

pub fn reason(value: &str) -> Result<String, DiaryError> {
    line(value, REASON_MIN, REASON_MAX).ok_or(DiaryError::Reason)
}

pub fn caption(value: &str) -> Result<String, DiaryError> {
    line(value, 3, 200).ok_or(DiaryError::Caption)
}

pub fn place(value: &str) -> Result<String, DiaryError> {
    line(value, 2, 120).ok_or(DiaryError::Place)
}

/// Hora local da foto, `HH:MM`, opcional.
pub fn time(value: &str) -> Result<Option<String>, DiaryError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let ok = value.len() == 5
        && value.as_bytes()[2] == b':'
        && value[..2].parse::<u8>().is_ok_and(|h| h < 24)
        && value[3..].parse::<u8>().is_ok_and(|m| m < 60)
        && value[..2]
            .bytes()
            .chain(value[3..].bytes())
            .all(|b| b.is_ascii_digit());
    ok.then(|| Some(value.to_owned())).ok_or(DiaryError::Time)
}

/// Data da folha: até hoje e a partir do início autorizado mais antigo da obra.
pub fn check_date(
    date: CivilDate,
    today: CivilDate,
    first_start: Option<CivilDate>,
) -> Result<(), DiaryError> {
    let start = first_start.ok_or(DiaryError::NoExecution)?;
    if date > today {
        return Err(DiaryError::DateInFuture);
    }
    if date < start {
        return Err(DiaryError::BeforeStart(
            start.as_naive_date().format("%d/%m/%Y").to_string(),
        ));
    }
    Ok(())
}

/// Resumo do que a revisão tem, para conferir antes de enviar.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filled {
    pub weather_morning: bool,
    pub weather_afternoon: bool,
    pub site: bool,
    pub teams: usize,
    pub impediments: usize,
    pub responsibles: usize,
}

/// Completo para conferência (também no banco).
pub fn ready(f: Filled) -> Result<(), DiaryError> {
    if !(f.weather_morning && f.weather_afternoon && f.site) {
        return Err(DiaryError::ConditionsMissing);
    }
    if f.teams == 0 && f.impediments == 0 {
        return Err(DiaryError::NothingRecorded);
    }
    if f.responsibles == 0 {
        return Err(DiaryError::NoResponsible);
    }
    Ok(())
}

/// Resultado da leitura da localização gravada no arquivo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileCoordinate {
    /// Latitude e longitude completas e dentro dos limites.
    Found(GeoPoint),
    /// O arquivo não traz localização.
    Absent,
    /// O arquivo traz dados de localização incompletos, ilegíveis ou fora dos limites:
    /// nada é preenchido.
    Unreadable,
}

/// Localização gravada no arquivo (JPEG com segmento EXIF ou PNG com bloco `eXIf`),
/// arredondada a 7 casas (metade para longe do zero). Nunca estima nem usa outra fonte.
pub fn file_coordinate(bytes: &[u8]) -> FileCoordinate {
    let found = exif_block(bytes).map_or(FileCoordinate::Absent, gps);
    // Revisão 028, M1: sem EXIF lido, um campo de localização em texto (XMP, por exemplo)
    // indica que o arquivo tem localização que não foi lida.
    if found == FileCoordinate::Absent && bytes.windows(11).any(|w| w == b"GPSLatitude") {
        return FileCoordinate::Unreadable;
    }
    found
}

impl FileCoordinate {
    /// Origem gravada com a foto.
    pub const fn source(self) -> CoordinateSource {
        match self {
            Self::Found(_) => CoordinateSource::File,
            Self::Absent => CoordinateSource::Absent,
            Self::Unreadable => CoordinateSource::Unreadable,
        }
    }
}

/// Bloco TIFF do EXIF dentro do arquivo, quando existe.
fn exif_block(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut at = 2usize;
        // Segmentos antes dos dados da imagem; o EXIF fica num APP1.
        for _ in 0..4096 {
            if *bytes.get(at)? != 0xff {
                return None;
            }
            let marker = *bytes.get(at + 1)?;
            if matches!(marker, 0xd9 | 0xda) {
                return None;
            }
            let length = usize::from(u16::from_be_bytes([
                *bytes.get(at + 2)?,
                *bytes.get(at + 3)?,
            ]));
            let data = bytes.get(at + 4..at + 2 + length.max(2))?;
            if marker == 0xe1 && data.starts_with(b"Exif\0\0") {
                return Some(&data[6..]);
            }
            at += 2 + length;
        }
        None
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut at = 8usize;
        for _ in 0..100_000 {
            let length = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
            let kind = bytes.get(at + 4..at + 8)?;
            // Revisão 028, M4: somas conferidas também em alvo de 32 bits.
            let data = bytes.get(at + 8..at.checked_add(8)?.checked_add(length)?)?;
            if kind == b"eXIf" {
                return Some(data);
            }
            if kind == b"IEND" {
                return None;
            }
            at = at.checked_add(12)?.checked_add(length)?;
        }
        None
    } else {
        None
    }
}

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

impl Tiff<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at + 2)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }
    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }
    /// Entradas de um diretório: (etiqueta, tipo, quantidade, posição do valor).
    fn entries(&self, ifd: usize) -> Option<Vec<(u16, u16, u32, usize)>> {
        let count = usize::from(self.u16(ifd)?);
        if count > 512 {
            return None;
        }
        (0..count)
            .map(|i| {
                let at = ifd + 2 + i * 12;
                Some((self.u16(at)?, self.u16(at + 2)?, self.u32(at + 4)?, at + 8))
            })
            .collect()
    }
    fn reference(&self, entry: (u16, u16, u32, usize)) -> Option<u8> {
        // ASCII de 2 bytes ("N\0"), sempre dentro da própria entrada.
        (entry.1 == 2 && (1..=4).contains(&entry.2)).then(|| self.data.get(entry.3).copied())?
    }
    /// Graus, minutos e segundos como três racionais sem sinal.
    fn degrees(&self, entry: (u16, u16, u32, usize)) -> Option<[(u32, u32); 3]> {
        if entry.1 != 5 || entry.2 != 3 {
            return None;
        }
        let at = self.u32(entry.3)? as usize;
        let mut out = [(0, 0); 3];
        for (i, v) in out.iter_mut().enumerate() {
            *v = (self.u32(at + i * 8)?, self.u32(at + i * 8 + 4)?);
        }
        Some(out)
    }
}

fn gps(data: &[u8]) -> FileCoordinate {
    let little = match data.get(..4) {
        Some([b'I', b'I', 42, 0]) => true,
        Some([b'M', b'M', 0, 42]) => false,
        _ => return FileCoordinate::Absent,
    };
    let t = Tiff { data, little };
    let Some(ifd0) = t.u32(4).and_then(|o| t.entries(o as usize)) else {
        return FileCoordinate::Absent;
    };
    // Ponteiro do diretório de localização (0x8825).
    let Some(pointer) = ifd0.iter().find(|e| e.0 == 0x8825) else {
        return FileCoordinate::Absent;
    };
    let Some(gps) = t.u32(pointer.3).and_then(|o| t.entries(o as usize)) else {
        return FileCoordinate::Unreadable;
    };
    let find = |tag: u16| gps.iter().copied().find(|e| e.0 == tag);
    let parts = (find(1), find(2), find(3), find(4));
    if parts == (None, None, None, None) {
        return FileCoordinate::Absent;
    }
    let read = || -> Option<GeoPoint> {
        let (lat_ref, lat, lon_ref, lon) = (
            t.reference(parts.0?)?,
            t.degrees(parts.1?)?,
            t.reference(parts.2?)?,
            t.degrees(parts.3?)?,
        );
        let lat = signed(value(lat, 90)?, lat_ref, b'N', b'S')?;
        let lon = signed(value(lon, 180)?, lon_ref, b'E', b'W')?;
        parse_point(&lat.to_string(), &lon.to_string())
            .ok()
            .flatten()
    };
    read().map_or(FileCoordinate::Unreadable, FileCoordinate::Found)
}

fn value(parts: [(u32, u32); 3], max_degrees: u32) -> Option<ExactDecimal> {
    let [(dn, dd), (mn, md), (sn, sd)] = parts;
    if dd == 0 || md == 0 || sd == 0 {
        return None;
    }
    let n = |v: u32| v.to_string().parse::<ExactDecimal>().ok();
    let deg = n(dn)?.divide_rounded(n(dd)?, 12).ok()?;
    let min = n(mn)?.divide_rounded(n(md)?, 12).ok()?;
    let sec = n(sn)?.divide_rounded(n(sd)?, 12).ok()?;
    let limit = |v: ExactDecimal, max: u32| {
        v.as_decimal() < n(max).map(ExactDecimal::as_decimal).unwrap_or_default()
    };
    if !limit(min, 60) || !limit(sec, 60) || deg.as_decimal() > n(max_degrees)?.as_decimal() {
        return None;
    }
    let total = deg
        .checked_add(min.divide_rounded(n(60)?, 12).ok()?)
        .ok()?
        .checked_add(sec.divide_rounded(n(3600)?, 12).ok()?)
        .ok()?;
    total.round_away(7).ok()
}

fn signed(v: ExactDecimal, reference: u8, positive: u8, negative: u8) -> Option<ExactDecimal> {
    match reference {
        r if r == positive => Some(v),
        r if r == negative => ExactDecimal::ZERO.checked_sub(v).ok(),
        _ => None,
    }
}

/// Arquivos fictícios gerados em memória para testes (nenhuma foto real, nenhuma
/// localização de pessoa: os pontos de exemplo ficam em alto-mar).
#[cfg(any(test, feature = "samples"))]
pub mod samples {
    /// Localização de exemplo: referência e graus, minutos e segundos como racionais.
    pub type Dms = [(u32, u32); 3];

    /// Bloco TIFF (pequeno, "II") com o diretório de localização.
    pub fn tiff(lat_ref: u8, lat: Dms, lon_ref: u8, lon: Dms) -> Vec<u8> {
        let mut out = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
        // IFD0 em 8: uma entrada (ponteiro de localização), próximo = 0.
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&0x8825u16.to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&26u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        // Diretório de localização em 26: quatro entradas; racionais a partir de 80.
        out.extend_from_slice(&4u16.to_le_bytes());
        let entry = |out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]| {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&value);
        };
        entry(&mut out, 1, 2, 2, [lat_ref, 0, 0, 0]);
        entry(&mut out, 2, 5, 3, 80u32.to_le_bytes());
        entry(&mut out, 3, 2, 2, [lon_ref, 0, 0, 0]);
        entry(&mut out, 4, 5, 3, 104u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for (n, d) in lat.iter().chain(lon.iter()) {
            out.extend_from_slice(&n.to_le_bytes());
            out.extend_from_slice(&d.to_le_bytes());
        }
        out
    }

    /// JPEG estrutural com segmento EXIF de localização logo depois do início.
    pub fn jpeg_with_exif(tiff: &[u8]) -> Vec<u8> {
        let plain = crate::documents::samples::jpeg(8, 8);
        let mut out = plain[..2].to_vec();
        let length = u16::try_from(tiff.len() + 8).expect("bloco pequeno");
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(tiff);
        out.extend_from_slice(&plain[2..]);
        out
    }

    /// JPEG estrutural com localização só em XMP (texto), que o servidor não lê.
    pub fn jpeg_with_xmp() -> Vec<u8> {
        let plain = crate::documents::samples::jpeg(8, 8);
        let xmp: &[u8] = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:Description exif:GPSLatitude=\"30,15.5S\" exif:GPSLongitude=\"40,30.25W\"/></x:xmpmeta>";
        let mut out = plain[..2].to_vec();
        let length = u16::try_from(xmp.len() + 2).expect("bloco pequeno");
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(xmp);
        out.extend_from_slice(&plain[2..]);
        out
    }

    /// Ponto de exemplo em alto-mar: 30°15'30,5" S e 40°30'15,25" O.
    pub fn sea() -> Vec<u8> {
        tiff(
            b'S',
            [(30, 1), (15, 1), (305, 10)],
            b'W',
            [(40, 1), (30, 1), (1525, 100)],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::samples::*;
    use super::*;
    use std::str::FromStr;

    fn date(v: &str) -> CivilDate {
        CivilDate::from_str(v).unwrap()
    }

    #[test]
    fn coordinate_comes_only_from_the_file() {
        let plain = crate::documents::samples::jpeg(8, 8);
        assert_eq!(file_coordinate(&plain), FileCoordinate::Absent);
        assert_eq!(
            file_coordinate(&crate::documents::samples::png(4, 4)),
            FileCoordinate::Absent
        );
        let FileCoordinate::Found(p) = file_coordinate(&jpeg_with_exif(&sea())) else {
            panic!("coordenada esperada");
        };
        // 30 + 15/60 + 30,5/3600 = 30,2584722(2) -> 7 casas.
        assert_eq!(p.latitude.to_string(), "-30.2584722");
        assert_eq!(p.longitude.to_string(), "-40.5042361");
        // A imagem continua válida para a inspeção de documentos.
        let name = crate::documents::DocumentName::parse("foto.jpg").unwrap();
        assert!(crate::documents::inspect(&name, &jpeg_with_exif(&sea())).is_ok());
    }

    #[test]
    fn unreadable_or_placeholder_location_is_not_filled() {
        let zero_den = tiff(
            b'S',
            [(30, 0), (0, 1), (0, 1)],
            b'W',
            [(40, 1), (0, 1), (0, 1)],
        );
        assert_eq!(
            file_coordinate(&jpeg_with_exif(&zero_den)),
            FileCoordinate::Unreadable
        );
        let null = tiff(
            b'N',
            [(0, 1), (0, 1), (0, 1)],
            b'E',
            [(0, 1), (0, 1), (0, 1)],
        );
        assert_eq!(
            file_coordinate(&jpeg_with_exif(&null)),
            FileCoordinate::Unreadable
        );
        let far = tiff(
            b'N',
            [(91, 1), (0, 1), (0, 1)],
            b'E',
            [(10, 1), (0, 1), (0, 1)],
        );
        assert_eq!(
            file_coordinate(&jpeg_with_exif(&far)),
            FileCoordinate::Unreadable
        );
        let minutes = tiff(
            b'N',
            [(10, 1), (60, 1), (0, 1)],
            b'E',
            [(10, 1), (0, 1), (0, 1)],
        );
        assert_eq!(
            file_coordinate(&jpeg_with_exif(&minutes)),
            FileCoordinate::Unreadable
        );
        let reference = tiff(
            b'X',
            [(10, 1), (0, 1), (0, 1)],
            b'E',
            [(10, 1), (0, 1), (0, 1)],
        );
        assert_eq!(
            file_coordinate(&jpeg_with_exif(&reference)),
            FileCoordinate::Unreadable
        );
        // Bloco truncado: nada é lido nem estimado.
        let cut = &sea()[..40];
        assert_eq!(
            file_coordinate(&jpeg_with_exif(cut)),
            FileCoordinate::Unreadable
        );
        assert_eq!(file_coordinate(b"texto"), FileCoordinate::Absent);
    }

    /// Revisão 028, M1 e M4: localização em XMP não é lida e não passa por "sem
    /// coordenada"; bloco PNG com tamanho no limite não estoura a soma.
    #[test]
    fn location_not_read_is_distinguished_and_sizes_are_checked() {
        let xmp = jpeg_with_xmp();
        assert_eq!(file_coordinate(&xmp), FileCoordinate::Unreadable);
        assert_eq!(
            FileCoordinate::Unreadable.source(),
            CoordinateSource::Unreadable
        );
        assert_eq!(
            CoordinateSource::Unreadable.label(),
            "Coordenada não lida do arquivo"
        );
        assert_eq!(
            CoordinateSource::parse("unreadable"),
            Some(CoordinateSource::Unreadable)
        );
        assert_eq!(
            file_coordinate(&crate::documents::samples::jpeg(8, 8)).source(),
            CoordinateSource::Absent
        );
        let name = crate::documents::DocumentName::parse("foto.jpg").unwrap();
        assert!(crate::documents::inspect(&name, &xmp).is_ok());
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&u32::MAX.to_be_bytes());
        png.extend_from_slice(b"tEXt");
        assert_eq!(file_coordinate(&png), FileCoordinate::Absent);
    }

    #[test]
    fn png_exif_block_is_read() {
        let png = crate::documents::samples::png(4, 4);
        // eXIf antes do IEND final.
        let end = png.len() - 12;
        let mut out = png[..end].to_vec();
        let data = sea();
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        out.extend_from_slice(b"eXIf");
        out.extend_from_slice(&data);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&png[end..]);
        assert!(matches!(file_coordinate(&out), FileCoordinate::Found(_)));
    }

    #[test]
    fn dates_contents_and_limits() {
        let today = date("2026-05-10");
        assert_eq!(check_date(today, today, None), Err(DiaryError::NoExecution));
        assert_eq!(
            check_date(date("2026-05-11"), today, Some(date("2026-05-01"))),
            Err(DiaryError::DateInFuture)
        );
        assert!(matches!(
            check_date(date("2026-04-30"), today, Some(date("2026-05-01"))),
            Err(DiaryError::BeforeStart(d)) if d == "01/05/2026"
        ));
        assert!(check_date(date("2026-05-01"), today, Some(date("2026-05-01"))).is_ok());
        let rows = vec![
            ("Pedreiro".into(), "4".into()),
            ("Servente".into(), "0".into()),
        ];
        assert_eq!(teams(&rows), Err(DiaryError::TeamQuantity(2)));
        assert_eq!(
            teams(&[("P".into(), "1".into())]),
            Err(DiaryError::TeamRole(1))
        );
        assert_eq!(
            teams(&[("Pedreiro".into(), "1000".into())]),
            Err(DiaryError::TeamQuantity(1))
        );
        assert_eq!(
            teams(&vec![("Pedreiro".into(), "1".into()); 31]),
            Err(DiaryError::TooManyTeams)
        );
        assert_eq!(
            impediments(&["Chuva".into(), "x".into()]),
            Err(DiaryError::Impediment(2))
        );
        assert_eq!(notes(&"a".repeat(4001)), Err(DiaryError::Notes));
        assert_eq!(notes("linha 1\r\nlinha 2").unwrap(), "linha 1\nlinha 2");
        assert_eq!(notes("linha 1\rlinha 2"), Err(DiaryError::Notes));
        assert_eq!(notes("com\ttabulação"), Err(DiaryError::Notes));
        assert_eq!(time("07:30").unwrap().as_deref(), Some("07:30"));
        for bad in ["7:30", "24:00", "12:60", "ab:cd", "12-30"] {
            assert_eq!(time(bad), Err(DiaryError::Time), "{bad}");
        }
        assert_eq!(time(" ").unwrap(), None);
        assert_eq!(reason("curto"), Err(DiaryError::Reason));
        assert_eq!(caption("ok"), Err(DiaryError::Caption));
        let mut f = Filled::default();
        assert_eq!(ready(f), Err(DiaryError::ConditionsMissing));
        f.weather_morning = true;
        f.weather_afternoon = true;
        f.site = true;
        assert_eq!(ready(f), Err(DiaryError::NothingRecorded));
        f.impediments = 1;
        assert_eq!(ready(f), Err(DiaryError::NoResponsible));
        f.responsibles = 1;
        assert!(ready(f).is_ok());
        assert_eq!(State::parse("confirmed"), Some(State::Confirmed));
        assert_eq!(Weather::parse("x"), None);
    }
}
