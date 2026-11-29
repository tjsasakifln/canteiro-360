//! Formatos de transporte e conversões de data sem depender do fuso da máquina.
use jiff::{
    Timestamp,
    tz::{AmbiguousOffset, TimeZone},
};
use std::fmt::{self, Write};
use time::{
    OffsetDateTime, PlainDateTime, UtcOffset, format_description::well_known::Rfc3339,
    formatting::Formattable,
};

// Formulários e relógio de negócio só precisam desta região. O pacote completo
// de fusos não deve entrar no WASM só para mostrar o horário de Brasília.
pub const SAO_PAULO_NAME: &str = "America/Sao_Paulo";
pub(crate) static SAO_PAULO: TimeZone = jiff::tz::get!("America/Sao_Paulo");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalTimeError {
    OutOfRange,
    Gap,
    Fold,
}

pub fn parse_rfc3339(value: &str) -> Result<OffsetDateTime, time::error::Parse> {
    OffsetDateTime::parse(value, &Rfc3339)
}

pub fn parse_utc_rfc3339(value: &str) -> Option<OffsetDateTime> {
    parse_rfc3339(value).ok()?.checked_to_offset(UtcOffset::UTC)
}

pub(crate) fn at_zone(value: OffsetDateTime, zone: &TimeZone) -> Option<OffsetDateTime> {
    let utc = value.checked_to_offset(UtcOffset::UTC)?;
    let timestamp = match Timestamp::from_nanosecond(utc.unix_timestamp_nanos()) {
        Ok(timestamp) => timestamp,
        Err(_) if utc.year() == 9999 => {
            // Jiff reserva espaço no fim da faixa para qualquer deslocamento.
            // Depois da última transição concreta, o TZif aplica uma regra POSIX
            // recorrente (ou um offset fixo), que repete a cada 400 anos gregorianos.
            let equivalent = utc.replace_year(9599).ok()?;
            Timestamp::from_nanosecond(equivalent.unix_timestamp_nanos()).ok()?
        }
        Err(_) => return None,
    };
    let offset = UtcOffset::from_whole_seconds(zone.to_offset(timestamp).seconds()).ok()?;
    value.checked_to_offset(offset)
}

pub(crate) fn local_at_zone(
    value: PlainDateTime,
    zone: &TimeZone,
) -> Result<OffsetDateTime, LocalTimeError> {
    let civil = jiff::civil::DateTime::new(
        i16::try_from(value.year()).map_err(|_| LocalTimeError::OutOfRange)?,
        value.month() as i8,
        value.day() as i8,
        value.hour() as i8,
        value.minute() as i8,
        value.second() as i8,
        value.nanosecond() as i32,
    )
    .map_err(|_| LocalTimeError::OutOfRange)?;
    let offset = match zone.to_ambiguous_timestamp(civil).offset() {
        AmbiguousOffset::Gap { .. } => return Err(LocalTimeError::Gap),
        AmbiguousOffset::Fold { .. } => return Err(LocalTimeError::Fold),
        AmbiguousOffset::Unambiguous { offset } => offset,
    };
    let offset =
        UtcOffset::from_whole_seconds(offset.seconds()).map_err(|_| LocalTimeError::OutOfRange)?;
    let local = value.assume_offset(offset);
    local
        .checked_to_offset(UtcOffset::UTC)
        .map(|_| local)
        .ok_or(LocalTimeError::OutOfRange)
}

pub fn sao_paulo_at(value: OffsetDateTime) -> Option<OffsetDateTime> {
    at_zone(value, &SAO_PAULO)
}

pub fn sao_paulo_local(value: PlainDateTime) -> Result<OffsetDateTime, LocalTimeError> {
    local_at_zone(value, &SAO_PAULO)
}

pub fn display_sao_paulo(value: &str, format: &(impl Formattable + ?Sized)) -> Option<String> {
    sao_paulo_at(parse_rfc3339(value).ok()?)?
        .format(format)
        .ok()
}

/// Produz o mesmo formato de DTO usado nas linhas do banco: offset explícito
/// e largura fracionária de 0, 3, 6 ou 9 dígitos. Se o offset IANA histórico
/// tiver segundos, usa UTC em vez de emitir texto que desloque o instante.
pub fn format_rfc3339(value: OffsetDateTime) -> String {
    let mut output = String::with_capacity(35);
    let value = if value.offset().whole_seconds() % 60 == 0 {
        value
    } else {
        value.to_offset(UtcOffset::UTC)
    };
    write_rfc3339(&mut output, value, None, false).expect("escrever em String é infalível");
    output
}

pub trait Rfc3339Text {
    fn to_rfc3339(self) -> String;
}

impl Rfc3339Text for OffsetDateTime {
    fn to_rfc3339(self) -> String {
        format_rfc3339(self)
    }
}

pub(crate) fn write_rfc3339(
    output: &mut impl Write,
    value: OffsetDateTime,
    precision: Option<usize>,
    use_z: bool,
) -> fmt::Result {
    write!(
        output,
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        value.year(),
        value.month() as u8,
        value.day(),
        value.hour(),
        value.minute(),
        value.second()
    )?;
    let nanos = value.nanosecond();
    let digits = precision.unwrap_or_else(|| {
        if nanos == 0 {
            0
        } else if nanos.is_multiple_of(1_000_000) {
            3
        } else if nanos.is_multiple_of(1_000) {
            6
        } else {
            9
        }
    });
    if digits > 0 {
        write!(
            output,
            ".{:0digits$}",
            nanos / 10_u32.pow((9 - digits) as u32)
        )?;
    }
    let offset = value.offset().whole_seconds();
    if offset == 0 && use_z {
        return output.write_char('Z');
    }
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.unsigned_abs() / 60;
    write!(output, "{sign}{:02}:{:02}", offset / 60, offset % 60)
}

/// Persistência de estruturas antigas que serializavam o UTC com 'Z'.
pub(crate) mod serde_utc {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
    use time::{OffsetDateTime, UtcOffset};

    fn format<E: serde::ser::Error>(value: OffsetDateTime) -> Result<String, E> {
        let mut output = String::with_capacity(30);
        let utc = value
            .checked_to_offset(UtcOffset::UTC)
            .ok_or_else(|| E::custom("Instante fora da faixa UTC."))?;
        super::write_rfc3339(&mut output, utc, None, true).expect("escrever em String é infalível");
        Ok(output)
    }

    pub fn serialize<S: Serializer>(
        value: &OffsetDateTime,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format::<S::Error>(*value)?)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<OffsetDateTime, D::Error> {
        super::parse_utc_rfc3339(&String::deserialize(deserializer)?)
            .ok_or_else(|| D::Error::custom("Instante inválido."))
    }

    pub mod option {
        use super::*;

        pub fn serialize<S: Serializer>(
            value: &Option<OffsetDateTime>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            value
                .map(format::<S::Error>)
                .transpose()?
                .serialize(serializer)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<OffsetDateTime>, D::Error> {
            Option::<String>::deserialize(deserializer)?
                .map(|value| {
                    super::super::parse_utc_rfc3339(&value)
                        .ok_or_else(|| D::Error::custom("Instante inválido."))
                })
                .transpose()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn fixed_sao_paulo_zone_matches_modern_and_historical_dates() {
        let at = |value: &str| sao_paulo_at(parse_rfc3339(value).unwrap()).unwrap();
        assert_eq!(
            format_rfc3339(at("2027-01-01T01:30:00Z")),
            "2026-12-31T22:30:00-03:00"
        );
        assert_eq!(
            format_rfc3339(at("2018-01-15T14:00:00Z")),
            "2018-01-15T12:00:00-02:00"
        );
        assert_eq!(
            format_rfc3339(at("1880-01-01T12:00:00Z")),
            "1880-01-01T12:00:00+00:00"
        );
    }

    #[test]
    fn fixed_sao_paulo_zone_rejects_both_clock_transition_errors() {
        assert_eq!(
            sao_paulo_local(datetime!(2018-11-04 00:30)),
            Err(LocalTimeError::Gap)
        );
        assert_eq!(
            sao_paulo_local(datetime!(2018-02-17 23:30)),
            Err(LocalTimeError::Fold)
        );
    }

    #[test]
    fn timestamp_output_preserves_the_existing_width_of_fractions() {
        for (input, expected) in [
            ("2026-01-01T12:30:00Z", "2026-01-01T12:30:00+00:00"),
            ("2026-01-01T12:30:00.1Z", "2026-01-01T12:30:00.100+00:00"),
            (
                "2026-01-01T12:30:00.0012Z",
                "2026-01-01T12:30:00.001200+00:00",
            ),
            (
                "2026-01-01T12:30:00.123456789-03:00",
                "2026-01-01T12:30:00.123456789-03:00",
            ),
        ] {
            let parsed = parse_rfc3339(input).unwrap();
            let text = format_rfc3339(parsed);
            assert_eq!(text, expected);
            assert_eq!(parse_rfc3339(&text).unwrap(), parsed);
        }
        assert!(parse_utc_rfc3339("9999-12-31T23:59:00-03:00").is_none());
    }
}
