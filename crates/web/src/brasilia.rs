//! Horário de Brasília (America/Sao_Paulo) no navegador, sem a base completa de fusos.
//!
//! A tela só mostra e lê horários de Brasília. A base completa de fusos regionais ocupava
//! a maior parte dos dados do pacote WebAssembly; aqui ficam só as mudanças de horário de
//! America/Sao_Paulo, copiadas da base de fusos IANA (a mesma do `chrono-tz` 0.10.4, que o
//! teste compara instante a instante). Desde 2019 não há horário de verão: -03:00.
use chrono::{DateTime, FixedOffset, NaiveDateTime, Offset, TimeZone};

/// Instantes UTC (segundos) em que o horário mudou; a partir do primeiro, alternam
/// -03:00 (índice par) e -02:00 (índice ímpar). Antes do primeiro, hora média local.
const CHANGES: &[i64] = &[
    -1767214412,
    -1206957600,
    -1191362400,
    -1175374800,
    -1159826400,
    -633819600,
    -622069200,
    -602283600,
    -591832800,
    -570747600,
    -560210400,
    -539125200,
    -531352800,
    -195426000,
    -184197600,
    -155163600,
    -150069600,
    -128898000,
    -121125600,
    -99954000,
    -89589600,
    -68418000,
    -57967200,
    499748400,
    511236000,
    530593200,
    540266400,
    562129200,
    571197600,
    592974000,
    602042400,
    624423600,
    634701600,
    656478000,
    666756000,
    687927600,
    697600800,
    719982000,
    728445600,
    750826800,
    761709600,
    782276400,
    793159200,
    813726000,
    824004000,
    844570800,
    856058400,
    876106800,
    888717600,
    908074800,
    919562400,
    938919600,
    951616800,
    970974000,
    982461600,
    1003028400,
    1013911200,
    1036292400,
    1045360800,
    1066532400,
    1076810400,
    1099364400,
    1108864800,
    1129431600,
    1140314400,
    1162695600,
    1172368800,
    1192330800,
    1203213600,
    1224385200,
    1234663200,
    1255834800,
    1266717600,
    1287284400,
    1298167200,
    1318734000,
    1330221600,
    1350788400,
    1361066400,
    1382238000,
    1392516000,
    1413687600,
    1424570400,
    1445137200,
    1456020000,
    1476586800,
    1487469600,
    1508036400,
    1518919200,
    1541300400,
    1550368800,
];
const LOCAL_MEAN: i32 = -11_188;
const STANDARD: i32 = -10_800;
const SUMMER: i32 = -7_200;

fn offset_at(utc: i64) -> i32 {
    match CHANGES.partition_point(|t| *t <= utc) {
        0 => LOCAL_MEAN,
        n if n % 2 == 1 => STANDARD,
        _ => SUMMER,
    }
}

fn fixed(seconds: i32) -> FixedOffset {
    FixedOffset::east_opt(seconds).unwrap_or_else(|| chrono::Utc.fix())
}

/// O instante no horário de Brasília.
pub fn local<T: TimeZone>(value: &DateTime<T>) -> DateTime<FixedOffset> {
    value.with_timezone(&fixed(offset_at(value.timestamp())))
}

/// Data e hora de Brasília como único instante; `None` na hora que não existe (início do
/// horário de verão) ou que se repete (fim dele), como `single()` do `chrono-tz`.
pub fn from_local(naive: &NaiveDateTime) -> Option<DateTime<FixedOffset>> {
    let mut found = [LOCAL_MEAN, STANDARD, SUMMER].into_iter().filter_map(|o| {
        let utc = naive.and_utc().timestamp() - i64::from(o);
        (offset_at(utc) == o).then(|| fixed(o).from_local_datetime(naive).single())?
    });
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// Texto RFC 3339 como "31/01/2027 às 14:05" no horário de Brasília.
pub fn instant(value: &str) -> String {
    DateTime::parse_from_rfc3339(value)
        .map(|date| local(&date).format("%d/%m/%Y às %H:%M").to_string())
        .unwrap_or_else(|_| "Data indisponível".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use chrono_tz::America::Sao_Paulo;

    /// Mesmo resultado da base completa em cada mudança, nas horas em volta, a cada
    /// 15 minutos, e em instantes espalhados de 1900 a 2100.
    #[test]
    fn matches_the_full_time_zone_database() {
        let mut instants: Vec<i64> = CHANGES
            .iter()
            .flat_map(|t| (-12 * 4..=12 * 4).map(move |q| t + q * 900))
            .collect();
        instants.extend((-2_208_988_800_i64..4_102_444_800).step_by(86_413 * 37));
        for t in instants {
            let utc = Utc.timestamp_opt(t, 0).single().expect("instante");
            let ours = local(&utc);
            let theirs = utc.with_timezone(&Sao_Paulo);
            assert_eq!(ours.naive_local(), theirs.naive_local(), "{t}");
            let naive = ours.naive_local();
            assert_eq!(
                from_local(&naive).map(|d| d.timestamp()),
                Sao_Paulo
                    .from_local_datetime(&naive)
                    .single()
                    .map(|d| d.timestamp()),
                "{naive}"
            );
            let shifted = naive + Duration::minutes(30);
            assert_eq!(
                from_local(&shifted).map(|d| d.timestamp()),
                Sao_Paulo
                    .from_local_datetime(&shifted)
                    .single()
                    .map(|d| d.timestamp()),
                "{shifted}"
            );
        }
        assert_eq!(instant("2026-12-30T17:05:00Z"), "30/12/2026 às 14:05");
        assert_eq!(instant("2018-12-30T17:05:00Z"), "30/12/2018 às 15:05");
        assert_eq!(instant("ontem"), "Data indisponível");
    }
}
