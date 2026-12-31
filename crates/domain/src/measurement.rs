//! Capa e cronologia das medições (issue 31; MED01, MED02, MED03 e MED06; cálculos 4.1;
//! decisão 0029, pendente de confirmação).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - a capa existe antes de qualquer quantitativo; quantitativos e valores do período são
//!   da etapa seguinte (MED05, issue 32) e não entram aqui;
//! - o período fica dentro de um mês civil, que é a competência; termina no último dia do
//!   mês ou no fim da vigência, o que vier antes, e só a medição final termina antes;
//! - a cronologia é contínua: a primeira medição começa no início da execução e cada nova
//!   começa no dia seguinte ao fim da última medição elegível (consolidada); período que se
//!   sobrepõe a ela, que deixa dias sem medição ou que começa antes da execução é recusado
//!   com a indicação do conflito;
//! - Sem avanço é registro de competência com valor zero e justificativa, que preserva o
//!   percentual físico acumulado e nunca gera parcela faturável; Medição financeira é a
//!   medição ordinária, que fica em rascunho até existirem os quantitativos;
//! - na medição financeira, o percentual físico acumulado informado não fica abaixo do
//!   anterior sem nova base de escopo formalmente aprovada (MED06); o aditivo que criaria
//!   essa base ainda não existe nesta versão;
//! - medição financeira de período inteiro dentro de paralisação do contrato inteiro é
//!   recusada (PA-01): o período sem execução é registrado como Sem avanço.
use crate::CivilDate;
use crate::decimal::ExactDecimal;
use chrono::{Datelike, NaiveDate};

/// Versão das regras gravada na auditoria e na ficha.
pub const RULESET: &str = "C360-MEDICAO-CAPA-1";
/// Limites também conferidos no banco.
pub const MAX_MEASUREMENTS: i32 = 999;
pub const MAX_EVIDENCE: usize = 50;
pub const JUSTIFICATION_MIN: usize = 20;
pub const JUSTIFICATION_MAX: usize = 2000;
pub const REASON_MIN: usize = 10;
pub const REASON_MAX: usize = 1000;

fn br(d: CivilDate) -> String {
    d.as_naive_date().format("%d/%m/%Y").to_string()
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum MeasurementError {
    #[error("As datas ultrapassam o calendário admitido, entre os anos 0001 e 9999.")]
    DateRange,
    #[error("A data final do período não pode ser anterior à data inicial.")]
    EndBeforeStart,
    #[error(
        "O período fica dentro de um mês civil, que é a competência da medição. Divida o intervalo em uma medição por mês."
    )]
    CrossesMonth,
    #[error(
        "O período desta medição termina em {expected}, último dia do mês ou fim da vigência, o que vier antes. Só a medição final termina antes."
    )]
    EndNotMonthEnd { expected: String },
    #[error(
        "A primeira medição começa no início da execução, {expected}, pela ordem de início autorizada."
    )]
    FirstStart { expected: String },
    #[error(
        "O período pedido se sobrepõe à medição nº {number} ({start} a {end}). A próxima medição começa em {expected}, o dia seguinte ao fim dela."
    )]
    Overlap {
        number: i32,
        start: String,
        end: String,
        expected: String,
    },
    #[error(
        "O período pedido deixa sem medição os dias de {expected} a {gap_end}, depois da medição nº {number} ({start} a {end}). A próxima medição começa em {expected}; registre um mês sem execução como Sem avanço."
    )]
    Gap {
        number: i32,
        start: String,
        end: String,
        expected: String,
        gap_end: String,
    },
    #[error("O período termina até o fim da vigência do contrato, {valid_to}.")]
    BeyondValidity { valid_to: String },
    #[error(
        "O período começa até o término formal da execução, {formal_end}. Depois dele, ampliar o prazo depende de aditivo, que ainda não existe nesta versão."
    )]
    AfterFormalEnd { formal_end: String },
    #[error(
        "O período ainda não começou: a capa é preparada a partir do primeiro dia do período, {start}."
    )]
    NotStarted { start: String },
    #[error(
        "O período termina em {end}: o registro Sem avanço é feito a partir desse dia, quando o mês inteiro já passou."
    )]
    NotEnded { end: String },
    #[error(
        "O período inteiro está dentro da paralisação nº {pause} do contrato inteiro, desde {start}: não houve execução a medir. Registre a competência como Sem avanço."
    )]
    Paused { pause: i32, start: String },
    #[error(
        "O percentual físico acumulado vai de 0 a 100, com até duas casas decimais, como 42,50."
    )]
    Percent,
    #[error(
        "O percentual físico acumulado informado, {informed}, fica abaixo do anterior, {previous}, da medição nº {number}. Reduzir o percentual exige nova base de escopo formalmente aprovada por aditivo, que ainda não existe nesta versão; informe {previous} ou mais."
    )]
    PercentBelow {
        informed: String,
        previous: String,
        number: i32,
    },
    #[error(
        "A justificativa vai de 20 a 2.000 caracteres. No Sem avanço, diga por que não houve execução no mês."
    )]
    Justification,
    #[error(
        "Com o cronograma atrasado, o motivo do atraso vai de 20 a 2.000 caracteres. Diga a causa e o que foi combinado."
    )]
    DelayReason,
    #[error("O motivo vai de 10 a 1.000 caracteres, numa linha.")]
    Reason,
    #[error("O registro Sem avanço é sempre parcial: só a medição financeira pode ser final.")]
    FinalNoProgress,
    #[error("Escolha uma opção da lista.")]
    Choice,
}

macro_rules! choice {
    ($name:ident { $($v:ident => $s:literal, $l:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $name { $($v),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$v),+];
            pub const fn as_str(self) -> &'static str { match self { $(Self::$v => $s),+ } }
            pub const fn label(self) -> &'static str { match self { $(Self::$v => $l),+ } }
            pub fn parse(value: &str) -> Result<Self, MeasurementError> {
                Self::ALL.iter().copied().find(|c| c.as_str() == value).ok_or(MeasurementError::Choice)
            }
        }
    };
}

choice!(Kind {
    NoProgress => "no_progress", "Sem avanço",
    Financial => "financial", "Medição financeira",
});
choice!(Stage {
    Partial => "partial", "Parcial",
    Final => "final", "Final",
});
choice!(State {
    Draft => "draft", "Rascunho",
    Consolidated => "consolidated", "Consolidada",
    Discarded => "discarded", "Descartada",
});
choice!(Schedule {
    OnTime => "on_time", "Em dia",
    Delayed => "delayed", "Atrasado",
    Ahead => "ahead", "Adiantado",
});
choice!(Pace {
    Normal => "normal", "Normal",
    Slow => "slow", "Abaixo do previsto",
    Fast => "fast", "Acima do previsto",
});

/// Última medição elegível (consolidada) do contrato.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Previous {
    pub number: i32,
    pub start: CivilDate,
    pub end: CivilDate,
    /// Percentual físico acumulado, texto decimal canônico.
    pub physical: String,
}

/// Contexto do contrato para a cronologia.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    /// Início da execução pela ordem de início autorizada.
    pub execution_start: CivilDate,
    /// Término formal da execução do contrato inteiro.
    pub formal_end: CivilDate,
    pub valid_to: CivilDate,
    pub today: CivilDate,
}

/// Paralisação autorizada do contrato inteiro: número, início e retomada (aberta: `None`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WholePause {
    pub number: i32,
    pub start: CivilDate,
    pub resume: Option<CivilDate>,
}

fn date(n: NaiveDate) -> Result<CivilDate, MeasurementError> {
    CivilDate::from_naive_date(n).map_err(|_| MeasurementError::DateRange)
}

/// Primeiro dia do mês do dia informado: a competência.
pub fn competence(day: CivilDate) -> Result<CivilDate, MeasurementError> {
    let d = day.as_naive_date();
    date(d.with_day(1).ok_or(MeasurementError::DateRange)?)
}

/// Último dia do mês do dia informado.
pub fn month_end(day: CivilDate) -> Result<CivilDate, MeasurementError> {
    let d = day.as_naive_date();
    let next = if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1)
    }
    .ok_or(MeasurementError::DateRange)?;
    date(next.pred_opt().ok_or(MeasurementError::DateRange)?)
}

/// Competência como a ficha mostra: MM/AAAA.
pub fn competence_label(day: CivilDate) -> String {
    day.as_naive_date().format("%m/%Y").to_string()
}

fn next_day(d: CivilDate) -> Result<CivilDate, MeasurementError> {
    date(
        d.as_naive_date()
            .succ_opt()
            .ok_or(MeasurementError::DateRange)?,
    )
}

/// Início esperado da próxima medição e o fim do período quando parcial.
pub fn next_period(
    frame: &Frame,
    previous: Option<&Previous>,
) -> Result<(CivilDate, CivilDate), MeasurementError> {
    let start = match previous {
        Some(p) => next_day(p.end)?,
        None => frame.execution_start,
    };
    Ok((start, month_end(start)?.min(frame.valid_to)))
}

/// Confere o período da capa e devolve a competência. A ordem das conferências é estável:
/// datas, mês, cronologia, vigência e prazo, fim do mês, início não futuro.
pub fn check_period(
    start: CivilDate,
    end: CivilDate,
    stage: Stage,
    frame: &Frame,
    previous: Option<&Previous>,
) -> Result<CivilDate, MeasurementError> {
    if end < start {
        return Err(MeasurementError::EndBeforeStart);
    }
    let comp = competence(start)?;
    if competence(end)? != comp {
        return Err(MeasurementError::CrossesMonth);
    }
    let (expected, _) = next_period(frame, previous)?;
    match previous {
        None if start != expected => {
            return Err(MeasurementError::FirstStart {
                expected: br(expected),
            });
        }
        Some(p) if start <= p.end => {
            return Err(MeasurementError::Overlap {
                number: p.number,
                start: br(p.start),
                end: br(p.end),
                expected: br(expected),
            });
        }
        Some(p) if start > expected => {
            let gap_end = date(
                start
                    .as_naive_date()
                    .pred_opt()
                    .ok_or(MeasurementError::DateRange)?,
            )?;
            return Err(MeasurementError::Gap {
                number: p.number,
                start: br(p.start),
                end: br(p.end),
                expected: br(expected),
                gap_end: br(gap_end),
            });
        }
        _ => {}
    }
    if end > frame.valid_to {
        return Err(MeasurementError::BeyondValidity {
            valid_to: br(frame.valid_to),
        });
    }
    if start > frame.formal_end {
        return Err(MeasurementError::AfterFormalEnd {
            formal_end: br(frame.formal_end),
        });
    }
    let close = month_end(start)?.min(frame.valid_to);
    if stage == Stage::Partial && end != close {
        return Err(MeasurementError::EndNotMonthEnd {
            expected: br(close),
        });
    }
    if start > frame.today {
        return Err(MeasurementError::NotStarted { start: br(start) });
    }
    Ok(comp)
}

/// Registro Sem avanço só depois do último dia do período.
pub fn check_ended(end: CivilDate, today: CivilDate) -> Result<(), MeasurementError> {
    if end > today {
        return Err(MeasurementError::NotEnded { end: br(end) });
    }
    Ok(())
}

/// Paralisação do contrato inteiro que cobre o período inteiro (PA-01).
pub fn paused_whole(
    start: CivilDate,
    end: CivilDate,
    pauses: &[WholePause],
) -> Option<&WholePause> {
    pauses
        .iter()
        .filter(|p| p.start <= start && p.resume.is_none_or(|r| r > end))
        .min_by_key(|p| p.number)
}

/// Percentual físico acumulado exato, de 0 a 100 com até duas casas; aceita vírgula ou
/// ponto e devolve o texto canônico com ponto.
pub fn percent(raw: &str) -> Result<String, MeasurementError> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 12 || (t.contains(',') && t.contains('.')) {
        return Err(MeasurementError::Percent);
    }
    let v: ExactDecimal = t
        .replace(',', ".")
        .parse()
        .map_err(|_| MeasurementError::Percent)?;
    let hundred: ExactDecimal = "100".parse().map_err(|_| MeasurementError::Percent)?;
    if v.is_negative() || v.scale() > 2 || v > hundred {
        return Err(MeasurementError::Percent);
    }
    Ok(v.to_string())
}

/// Percentual como a ficha mostra: vírgula e duas casas, sem ponto flutuante.
pub fn percent_label(canonical: &str) -> String {
    let (int, frac) = canonical.split_once('.').unwrap_or((canonical, ""));
    format!("{int},{frac:0<2}%")
}

/// MED06: no fluxo ordinário, o acumulado informado não fica abaixo do anterior.
pub fn check_physical(raw: &str, previous: Option<&Previous>) -> Result<String, MeasurementError> {
    let informed = percent(raw)?;
    if let Some(p) = previous {
        let a: ExactDecimal = informed.parse().map_err(|_| MeasurementError::Percent)?;
        let b: ExactDecimal = p.physical.parse().map_err(|_| MeasurementError::Percent)?;
        if a < b {
            return Err(MeasurementError::PercentBelow {
                informed: percent_label(&informed),
                previous: percent_label(&p.physical),
                number: p.number,
            });
        }
    }
    Ok(informed)
}

fn text(raw: &str, min: usize, max: usize, lines: bool) -> Option<String> {
    let t = raw.trim();
    let n = t.chars().count();
    let bad = t.chars().any(|c| c.is_control() && !(lines && c == '\n'));
    ((min..=max).contains(&n) && !bad).then(|| t.to_owned())
}

pub fn justification(raw: &str) -> Result<String, MeasurementError> {
    text(raw, JUSTIFICATION_MIN, JUSTIFICATION_MAX, true).ok_or(MeasurementError::Justification)
}
pub fn delay_reason(raw: &str) -> Result<String, MeasurementError> {
    text(raw, JUSTIFICATION_MIN, JUSTIFICATION_MAX, true).ok_or(MeasurementError::DelayReason)
}
pub fn reason(raw: &str) -> Result<String, MeasurementError> {
    text(raw, REASON_MIN, REASON_MAX, false).ok_or(MeasurementError::Reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> CivilDate {
        s.parse().unwrap()
    }
    fn frame() -> Frame {
        Frame {
            execution_start: d("2026-03-10"),
            formal_end: d("2026-12-31"),
            valid_to: d("2027-01-15"),
            today: d("2026-12-30"),
        }
    }
    fn prev(n: i32, s: &str, e: &str, p: &str) -> Previous {
        Previous {
            number: n,
            start: d(s),
            end: d(e),
            physical: p.into(),
        }
    }

    #[test]
    fn first_period_starts_at_execution_and_closes_the_month() {
        let f = frame();
        assert_eq!(
            check_period(d("2026-03-10"), d("2026-03-31"), Stage::Partial, &f, None),
            Ok(d("2026-03-01"))
        );
        assert_eq!(
            check_period(d("2026-03-11"), d("2026-03-31"), Stage::Partial, &f, None),
            Err(MeasurementError::FirstStart {
                expected: "10/03/2026".into()
            })
        );
        assert_eq!(
            check_period(d("2026-03-10"), d("2026-03-30"), Stage::Partial, &f, None),
            Err(MeasurementError::EndNotMonthEnd {
                expected: "31/03/2026".into()
            })
        );
        // A final pode terminar antes do fim do mês.
        assert!(check_period(d("2026-03-10"), d("2026-03-20"), Stage::Final, &f, None).is_ok());
        assert_eq!(
            check_period(d("2026-03-31"), d("2026-03-10"), Stage::Final, &f, None),
            Err(MeasurementError::EndBeforeStart)
        );
        assert_eq!(
            check_period(d("2026-03-10"), d("2026-04-30"), Stage::Partial, &f, None),
            Err(MeasurementError::CrossesMonth)
        );
    }

    #[test]
    fn overlap_and_gap_name_the_conflict() {
        let f = frame();
        let p = prev(2, "2026-04-01", "2026-04-30", "40");
        assert_eq!(
            check_period(
                d("2026-04-15"),
                d("2026-04-30"),
                Stage::Partial,
                &f,
                Some(&p)
            ),
            Err(MeasurementError::Overlap {
                number: 2,
                start: "01/04/2026".into(),
                end: "30/04/2026".into(),
                expected: "01/05/2026".into()
            })
        );
        // Anterior inconsistente: começar antes da última elegível também é sobreposição.
        assert!(matches!(
            check_period(
                d("2026-03-01"),
                d("2026-03-31"),
                Stage::Partial,
                &f,
                Some(&p)
            ),
            Err(MeasurementError::Overlap { number: 2, .. })
        ));
        assert_eq!(
            check_period(
                d("2026-06-01"),
                d("2026-06-30"),
                Stage::Partial,
                &f,
                Some(&p)
            ),
            Err(MeasurementError::Gap {
                number: 2,
                start: "01/04/2026".into(),
                end: "30/04/2026".into(),
                expected: "01/05/2026".into(),
                gap_end: "31/05/2026".into()
            })
        );
        assert_eq!(
            check_period(
                d("2026-05-01"),
                d("2026-05-31"),
                Stage::Partial,
                &f,
                Some(&p)
            ),
            Ok(d("2026-05-01"))
        );
        let msg = MeasurementError::Overlap {
            number: 2,
            start: "01/04/2026".into(),
            end: "30/04/2026".into(),
            expected: "01/05/2026".into(),
        }
        .to_string();
        assert!(
            msg.contains("medição nº 2") && msg.contains("01/05/2026"),
            "{msg}"
        );
    }

    #[test]
    fn validity_formal_end_and_today_bound_the_period() {
        let f = frame();
        let dec = prev(10, "2026-12-01", "2026-12-31", "90");
        // O último mês termina no fim da vigência, que vem antes do fim do mês.
        let late = Frame {
            today: d("2027-02-01"),
            formal_end: d("2027-01-31"),
            ..f
        };
        assert_eq!(
            check_period(
                d("2027-01-01"),
                d("2027-01-31"),
                Stage::Partial,
                &late,
                Some(&dec)
            ),
            Err(MeasurementError::BeyondValidity {
                valid_to: "15/01/2027".into()
            })
        );
        assert!(
            check_period(
                d("2027-01-01"),
                d("2027-01-15"),
                Stage::Partial,
                &late,
                Some(&dec)
            )
            .is_ok()
        );
        // Depois do término formal, sem aditivo, não há nova medição.
        let ended = Frame {
            formal_end: d("2026-12-31"),
            ..late
        };
        assert_eq!(
            check_period(
                d("2027-01-01"),
                d("2027-01-15"),
                Stage::Partial,
                &ended,
                Some(&dec)
            ),
            Err(MeasurementError::AfterFormalEnd {
                formal_end: "31/12/2026".into()
            })
        );
        // Período futuro não recebe capa; o registro sem avanço espera o fim do período.
        let nov = prev(9, "2026-11-01", "2026-11-30", "80");
        let early = Frame {
            today: d("2026-11-30"),
            ..f
        };
        assert_eq!(
            check_period(
                d("2026-12-01"),
                d("2026-12-31"),
                Stage::Partial,
                &early,
                Some(&nov)
            ),
            Err(MeasurementError::NotStarted {
                start: "01/12/2026".into()
            })
        );
        assert!(check_ended(d("2026-12-31"), d("2026-12-30")).is_err());
        assert!(check_ended(d("2026-12-31"), d("2026-12-31")).is_ok());
    }

    #[test]
    fn months_and_competence_follow_the_civil_calendar() {
        assert_eq!(month_end(d("2028-02-10")), Ok(d("2028-02-29")));
        assert_eq!(month_end(d("2026-12-31")), Ok(d("2026-12-31")));
        assert_eq!(competence(d("2026-07-19")), Ok(d("2026-07-01")));
        assert_eq!(competence_label(d("2026-07-01")), "07/2026");
        let f = frame();
        assert_eq!(
            next_period(&f, None),
            Ok((d("2026-03-10"), d("2026-03-31")))
        );
    }

    #[test]
    fn physical_percent_does_not_go_below_the_previous() {
        let p = prev(3, "2026-05-01", "2026-05-31", "40");
        assert_eq!(check_physical("40", Some(&p)).as_deref(), Ok("40"));
        assert_eq!(check_physical("40,5", Some(&p)).as_deref(), Ok("40.5"));
        let e = check_physical("39", Some(&p)).unwrap_err();
        assert_eq!(
            e,
            MeasurementError::PercentBelow {
                informed: "39,00%".into(),
                previous: "40,00%".into(),
                number: 3
            }
        );
        assert!(e.to_string().contains("aditivo, que ainda não existe"));
        assert_eq!(check_physical("0", None).as_deref(), Ok("0"));
        for bad in ["", "-1", "100.01", "1.234", "1,2.3", "abc", "1e2"] {
            assert_eq!(percent(bad), Err(MeasurementError::Percent), "{bad}");
        }
        assert_eq!(percent_label("42.5"), "42,50%");
    }

    #[test]
    fn whole_contract_pause_covering_the_period_is_found() {
        let pauses = [
            WholePause {
                number: 1,
                start: d("2026-04-10"),
                resume: Some(d("2026-06-02")),
            },
            WholePause {
                number: 2,
                start: d("2026-08-01"),
                resume: None,
            },
        ];
        assert_eq!(
            paused_whole(d("2026-05-01"), d("2026-05-31"), &pauses).map(|p| p.number),
            Some(1)
        );
        // Execução antes da paralisação: o período não está inteiro parado.
        assert!(paused_whole(d("2026-04-01"), d("2026-04-30"), &pauses).is_none());
        // O dia da retomada já é de execução.
        assert!(paused_whole(d("2026-06-01"), d("2026-06-30"), &pauses).is_none());
        assert_eq!(
            paused_whole(d("2026-09-01"), d("2026-09-30"), &pauses).map(|p| p.number),
            Some(2)
        );
    }

    #[test]
    fn choices_and_texts() {
        assert_eq!(Kind::parse("no_progress"), Ok(Kind::NoProgress));
        assert_eq!(Kind::NoProgress.label(), "Sem avanço");
        assert!(Kind::parse("zero").is_err());
        assert_eq!(Schedule::Delayed.label(), "Atrasado");
        assert!(justification("curta").is_err());
        assert!(justification("Chuva fictícia contínua impediu qualquer serviço.").is_ok());
        assert!(delay_reason("x").is_err());
        assert!(reason("Motivo fictício\ncom quebra").is_err());
        assert!(reason("Motivo fictício suficiente").is_ok());
        for e in [
            MeasurementError::Justification,
            MeasurementError::FinalNoProgress,
            MeasurementError::Paused {
                pause: 1,
                start: "01/04/2026".into(),
            },
        ] {
            let m = e.to_string();
            assert!(!m.contains('\u{2014}') && !m.contains('\u{2013}'), "{m}");
        }
    }
}
