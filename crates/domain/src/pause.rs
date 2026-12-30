//! Paralisação, retomada e ajuste de prazo (issue 30; PA-01 e PA-02 adaptadas; cálculos 9 e
//! 9.3; decisão 0028, pendente de confirmação).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - a frente é o contrato inteiro ou um grupo de serviço do cronograma aprovado; o
//!   intervalo parado é `[início, retomada)` e conta `retomada - início` dias corridos
//!   (10/03 a 13/03 são 3 dias; 01/07 a 04/07 são 3 dias);
//! - intervalos da mesma frente não se sobrepõem, e o do contrato inteiro conflita com o de
//!   qualquer grupo; a paralisação aberta ocupa tudo a partir do início;
//! - a projeção soma ao prazo formal da frente os dias de paralisações retomadas ainda não
//!   consolidadas; ela nunca altera a vigência, e a que passa do fim da vigência bloqueia a
//!   retomada e a consolidação (ampliar a vigência depende de aditivo);
//! - o registro de ajuste muda o prazo formal da frente uma única vez: novo término =
//!   término anterior + dias da paralisação.
use crate::CivilDate;
use crate::calendar::{days_between, execution_end};
use crate::decimal::ExactDecimal;

/// Versão das regras gravada na auditoria e na ficha.
pub const RULESET: &str = "C360-PARALISACAO-2";
/// Limites também conferidos no banco.
pub const MAX_PAUSES: i32 = 99;
pub const JUSTIFICATION_MIN: usize = 20;
pub const JUSTIFICATION_MAX: usize = 2000;
pub const COMMUNICATION_MIN: usize = 10;
pub const COMMUNICATION_MAX: usize = 1000;
pub const DISCARD_MIN: usize = 10;
pub const DISCARD_MAX: usize = 1000;
pub const CAPTION_MIN: usize = 3;
pub const CAPTION_MAX: usize = 200;
pub const MAX_PHOTOS: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PauseError {
    #[error("As datas ultrapassam o calendário admitido, entre os anos 0001 e 9999.")]
    DateRange,
    #[error(
        "A data de emissão não pode estar no futuro: a ordem registra um documento já assinado."
    )]
    IssuedInFuture,
    #[error(
        "O início da paralisação não pode ser anterior à emissão da ordem. Confira as duas datas no documento assinado."
    )]
    StartBeforeIssue,
    #[error("A data estimada de retomada fica depois do início da paralisação.")]
    EstimateBeforeStart,
    #[error(
        "A retomada fica depois do início da paralisação: o dia do início já conta como parado."
    )]
    ResumeNotAfterStart,
    #[error(
        "A data de emissão da retomada fica entre o início da paralisação e hoje, e não depois da retomada."
    )]
    ResumeIssue,
    #[error(
        "O percentual físico executado vai de 0 a 100, com até duas casas decimais, como 42,50."
    )]
    Percent,
    #[error(
        "A justificativa vai de 20 a 2.000 caracteres. Diga o fato, a causa e o que foi combinado."
    )]
    Justification,
    #[error(
        "A evidência de comunicação vai de 10 a 1.000 caracteres, numa linha: diga a quem, quando e por qual meio a parte foi avisada."
    )]
    Communication,
    #[error(
        "O motivo do descarte vai de 10 a 1.000 caracteres, numa linha. Diga por que o registro não segue."
    )]
    DiscardReason,
    #[error("A legenda da foto vai de 3 a 200 caracteres, numa linha.")]
    Caption,
    #[error("Escolha a causa da paralisação na lista.")]
    Cause,
}

/// Causa da paralisação.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    ClientRequest,
    Payment,
    Weather,
    Technical,
    Safety,
    Legal,
    Supply,
    Other,
}

impl Cause {
    pub const ALL: [Self; 8] = [
        Self::ClientRequest,
        Self::Payment,
        Self::Weather,
        Self::Technical,
        Self::Safety,
        Self::Legal,
        Self::Supply,
        Self::Other,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClientRequest => "client_request",
            Self::Payment => "payment",
            Self::Weather => "weather",
            Self::Technical => "technical",
            Self::Safety => "safety",
            Self::Legal => "legal",
            Self::Supply => "supply",
            Self::Other => "other",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::ClientRequest => "Pedido do contratante",
            Self::Payment => "Falta de pagamento",
            Self::Weather => "Condição climática",
            Self::Technical => "Problema técnico ou de projeto",
            Self::Safety => "Segurança do trabalho",
            Self::Legal => "Ordem judicial ou administrativa",
            Self::Supply => "Falta de material ou equipamento",
            Self::Other => "Outra causa, descrita na justificativa",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
}

/// Situação da ordem de paralisação.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Draft,
    Paused,
    Resumed,
    Discarded,
}

impl State {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Paused => "paused",
            Self::Resumed => "resumed",
            Self::Discarded => "discarded",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Em preparação",
            Self::Paused => "Paralisada",
            Self::Resumed => "Retomada",
            Self::Discarded => "Descartada",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Draft, Self::Paused, Self::Resumed, Self::Discarded]
            .into_iter()
            .find(|s| s.as_str() == value)
    }
}

/// Situação do registro de ajuste de prazo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdjustmentState {
    Draft,
    Approved,
    Applied,
    Discarded,
}

impl AdjustmentState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Approved => "approved",
            Self::Applied => "applied",
            Self::Discarded => "discarded",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Em preparação",
            Self::Approved => "Aprovado",
            Self::Applied => "Aplicado",
            Self::Discarded => "Descartado",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Draft, Self::Approved, Self::Applied, Self::Discarded]
            .into_iter()
            .find(|s| s.as_str() == value)
    }
}

/// Intervalo de uma paralisação não descartada: frente (`None` é o contrato inteiro),
/// início e retomada (`None` enquanto aberta).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Interval {
    pub number: i32,
    pub front: Option<String>,
    pub start: CivilDate,
    pub resume: Option<CivilDate>,
}

impl Interval {
    /// O dia está parado nesta frente: `início <= dia < retomada` (revisão 030, I1: uma
    /// paralisação de grupo não para o contrato inteiro).
    pub fn covers(&self, front: Option<&str>, day: CivilDate) -> bool {
        self.affects(front) && day >= self.start && self.resume.is_none_or(|r| day < r)
    }
    /// A paralisação afeta a frente: a do contrato inteiro afeta todas; a de um grupo, só o
    /// próprio grupo (revisão 030, I1). Para conflito, vale [`Interval::reaches`].
    pub fn affects(&self, front: Option<&str>) -> bool {
        self.front.is_none() || self.front.as_deref() == front
    }
    /// A paralisação alcança a frente: contrato inteiro alcança todas; um grupo, o mesmo
    /// grupo e o contrato inteiro.
    pub fn reaches(&self, front: Option<&str>) -> bool {
        match (self.front.as_deref(), front) {
            (None, _) | (_, None) => true,
            (Some(a), Some(b)) => a == b,
        }
    }
}

/// Paralisação já registrada que conflita com uma nova a partir de `start` na frente: o
/// intervalo novo fica aberto até a retomada, então conflita com tudo o que ainda está
/// parado em `start` ou começa depois dele.
pub fn conflict<'a>(
    existing: &'a [Interval],
    front: Option<&str>,
    start: CivilDate,
) -> Option<&'a Interval> {
    existing
        .iter()
        .filter(|i| i.reaches(front) && i.resume.is_none_or(|r| r > start))
        .min_by_key(|i| i.number)
}

/// Dias parados de `[início, retomada)`.
pub fn days(start: CivilDate, resume: CivilDate) -> Result<u32, PauseError> {
    if resume <= start {
        return Err(PauseError::ResumeNotAfterStart);
    }
    days_between(start, resume).map_err(|_| PauseError::DateRange)
}

/// Projeção do término da frente: prazo formal mais dias ainda não consolidados mais os da
/// retomada pedida. Devolve o término e se cabe na vigência.
pub fn project(
    formal_end: CivilDate,
    pending: u32,
    days: u32,
    valid_to: CivilDate,
) -> Result<(CivilDate, bool), PauseError> {
    let total = pending.checked_add(days).ok_or(PauseError::DateRange)?;
    let end = execution_end(formal_end, total).map_err(|_| PauseError::DateRange)?;
    Ok((end, end <= valid_to))
}

/// Datas da ordem de paralisação: emissão não futura, início a partir da emissão e
/// estimativa, quando houver, depois do início.
pub fn check_order(
    issued_on: CivilDate,
    start: CivilDate,
    estimate: Option<CivilDate>,
    today: CivilDate,
) -> Result<(), PauseError> {
    if issued_on > today {
        return Err(PauseError::IssuedInFuture);
    }
    if start < issued_on {
        return Err(PauseError::StartBeforeIssue);
    }
    if estimate.is_some_and(|e| e <= start) {
        return Err(PauseError::EstimateBeforeStart);
    }
    Ok(())
}

/// Datas da ordem de retomada: emissão entre o início da paralisação e hoje, até a
/// retomada (revisão 030, I3 e M5; decisão 0028, P7, pendente de confirmação).
pub fn check_resume(
    issued_on: CivilDate,
    resume: CivilDate,
    start: CivilDate,
    today: CivilDate,
) -> Result<u32, PauseError> {
    if issued_on > today || issued_on > resume || issued_on < start {
        return Err(PauseError::ResumeIssue);
    }
    days(start, resume)
}

/// Percentual físico executado, exato, de 0 a 100 com até duas casas. Aceita vírgula ou
/// ponto decimal; devolve o texto canônico com ponto.
pub fn percent(raw: &str) -> Result<String, PauseError> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 12 || (t.contains(',') && t.contains('.')) {
        return Err(PauseError::Percent);
    }
    let v: ExactDecimal = t
        .replace(',', ".")
        .parse()
        .map_err(|_| PauseError::Percent)?;
    let hundred: ExactDecimal = "100".parse().map_err(|_| PauseError::Percent)?;
    if v.is_negative() || v.scale() > 2 || v > hundred {
        return Err(PauseError::Percent);
    }
    Ok(v.to_string())
}

/// Percentual como a ficha mostra: vírgula e duas casas, sem passar por ponto flutuante.
pub fn percent_label(canonical: &str) -> String {
    let (int, frac) = canonical.split_once('.').unwrap_or((canonical, ""));
    format!("{int},{frac:0<2}%")
}

fn text(raw: &str, min: usize, max: usize, lines: bool) -> Option<String> {
    let t = raw.trim();
    let n = t.chars().count();
    let bad = t.chars().any(|c| c.is_control() && !(lines && c == '\n'));
    ((min..=max).contains(&n) && !bad).then(|| t.to_owned())
}

pub fn justification(raw: &str) -> Result<String, PauseError> {
    text(raw, JUSTIFICATION_MIN, JUSTIFICATION_MAX, true).ok_or(PauseError::Justification)
}
pub fn communication(raw: &str) -> Result<String, PauseError> {
    text(raw, COMMUNICATION_MIN, COMMUNICATION_MAX, false).ok_or(PauseError::Communication)
}
pub fn discard_reason(raw: &str) -> Result<String, PauseError> {
    text(raw, DISCARD_MIN, DISCARD_MAX, false).ok_or(PauseError::DiscardReason)
}
pub fn caption(raw: &str) -> Result<String, PauseError> {
    text(raw, CAPTION_MIN, CAPTION_MAX, false).ok_or(PauseError::Caption)
}

/// Memória do registro de ajuste, como gravada e mostrada.
#[allow(clippy::too_many_arguments)]
pub fn memory(
    number: i32,
    start: CivilDate,
    resume: CivilDate,
    days: u32,
    original_days: u32,
    accumulated: u32,
    previous_end: CivilDate,
    new_end: CivilDate,
) -> String {
    let br = |d: CivilDate| d.as_naive_date().format("%d/%m/%Y").to_string();
    format!(
        "Paralisação nº {number}: de {} a {} (retomada), {days} dias corridos. Prazo original da ordem de início: {original_days} dias; dias já consolidados antes: {accumulated}. Término anterior {} mais {days} dias: novo término {}.",
        br(start),
        br(resume),
        br(previous_end),
        br(new_end)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> CivilDate {
        s.parse().unwrap()
    }

    #[test]
    fn criterion_dates_count_three_days() {
        assert_eq!(days(d("2026-03-10"), d("2026-03-13")), Ok(3));
        assert_eq!(days(d("2026-07-01"), d("2026-07-04")), Ok(3));
        // O dia da retomada já é de execução: o intervalo é semiaberto.
        assert_eq!(days(d("2026-03-10"), d("2026-03-11")), Ok(1));
        assert_eq!(
            days(d("2026-03-10"), d("2026-03-10")),
            Err(PauseError::ResumeNotAfterStart)
        );
        // Ano bissexto e virada de mês contam dias civis, sem fuso.
        assert_eq!(days(d("2028-02-28"), d("2028-03-01")), Ok(2));
    }

    #[test]
    fn intervals_cover_half_open_days_by_front() {
        let i = Interval {
            number: 1,
            front: Some("G1".into()),
            start: d("2026-03-10"),
            resume: Some(d("2026-03-13")),
        };
        assert!(i.covers(Some("G1"), d("2026-03-10")));
        assert!(i.covers(Some("G1"), d("2026-03-12")));
        assert!(!i.covers(Some("G1"), d("2026-03-13")));
        assert!(!i.covers(Some("G2"), d("2026-03-11")));
        // Revisão 030, I1: a paralisação do grupo não para o contrato inteiro, mas ocupa a
        // frente para conflito.
        assert!(!i.covers(None, d("2026-03-11")));
        assert!(!i.affects(None) && i.affects(Some("G1")) && i.reaches(None));
        let whole = Interval {
            front: None,
            ..i.clone()
        };
        assert!(whole.covers(Some("G9"), d("2026-03-11")));
    }

    #[test]
    fn overlapping_intervals_conflict_and_adjacent_do_not() {
        let existing = vec![
            Interval {
                number: 1,
                front: Some("G1".into()),
                start: d("2026-03-10"),
                resume: Some(d("2026-03-13")),
            },
            Interval {
                number: 2,
                front: Some("G2".into()),
                start: d("2026-03-20"),
                resume: None,
            },
        ];
        assert_eq!(
            conflict(&existing, Some("G1"), d("2026-03-12")).map(|i| i.number),
            Some(1)
        );
        // Adjacente: começa no dia da retomada.
        assert!(conflict(&existing, Some("G1"), d("2026-03-13")).is_none());
        // Outro grupo não conflita; o contrato inteiro conflita com o aberto do G2.
        assert!(conflict(&existing, Some("G3"), d("2026-03-11")).is_none());
        assert_eq!(
            conflict(&existing, None, d("2026-03-15")).map(|i| i.number),
            Some(2)
        );
        // Começar antes de uma paralisação já registrada também conflita: a nova fica aberta.
        assert_eq!(
            conflict(&existing, Some("G1"), d("2026-03-01")).map(|i| i.number),
            Some(1)
        );
    }

    #[test]
    fn projection_keeps_validity_and_blocks_beyond_it() {
        assert_eq!(
            project(d("2026-12-01"), 0, 3, d("2026-12-31")),
            Ok((d("2026-12-04"), true))
        );
        assert_eq!(
            project(d("2026-12-30"), 1, 3, d("2026-12-31")),
            Ok((d("2027-01-03"), false))
        );
    }

    #[test]
    fn order_dates_are_checked_in_stable_order() {
        let today = d("2026-03-20");
        assert_eq!(
            check_order(d("2026-03-21"), d("2026-03-22"), None, today),
            Err(PauseError::IssuedInFuture)
        );
        assert_eq!(
            check_order(d("2026-03-10"), d("2026-03-09"), None, today),
            Err(PauseError::StartBeforeIssue)
        );
        assert_eq!(
            check_order(
                d("2026-03-10"),
                d("2026-03-10"),
                Some(d("2026-03-10")),
                today
            ),
            Err(PauseError::EstimateBeforeStart)
        );
        assert!(
            check_order(
                d("2026-03-10"),
                d("2026-03-10"),
                Some(d("2026-03-13")),
                today
            )
            .is_ok()
        );
        assert_eq!(
            check_resume(d("2026-03-14"), d("2026-03-13"), d("2026-03-10"), today),
            Err(PauseError::ResumeIssue)
        );
        assert_eq!(
            check_resume(d("2026-03-13"), d("2026-03-13"), d("2026-03-10"), today),
            Ok(3)
        );
        // Emissão anterior ao início da paralisação: retroação além do intervalo.
        assert_eq!(
            check_resume(d("2026-03-09"), d("2026-03-13"), d("2026-03-10"), today),
            Err(PauseError::ResumeIssue)
        );
        assert_eq!(
            check_resume(d("2026-03-10"), d("2026-03-11"), d("2026-03-10"), today),
            Ok(1)
        );
    }

    #[test]
    fn percent_is_exact_text_with_two_places() {
        assert_eq!(percent("42,5").as_deref(), Ok("42.5"));
        assert_eq!(percent("0").as_deref(), Ok("0"));
        assert_eq!(percent("100.00").as_deref(), Ok("100"));
        assert_eq!(percent_label("42.5"), "42,50%");
        assert_eq!(percent_label("7"), "7,00%");
        for bad in ["", "-1", "100.01", "1.234", "1,2.3", "abc", "1e2", "50%"] {
            assert_eq!(percent(bad), Err(PauseError::Percent), "{bad}");
        }
    }

    #[test]
    fn texts_and_labels_follow_the_limits() {
        assert!(justification("curta").is_err());
        assert!(
            justification("Chuva forte impediu a concretagem da laje.\nCombinado aguardar.")
                .is_ok()
        );
        assert!(communication("linha\nquebrada aqui").is_err());
        assert!(caption("ok").is_err());
        assert_eq!(Cause::parse("weather"), Some(Cause::Weather));
        assert_eq!(Cause::parse("x"), None);
        for c in Cause::ALL {
            assert!(!c.label().contains('\u{2014}') && !c.label().contains('\u{2013}'));
        }
        let m = memory(
            1,
            d("2026-03-10"),
            d("2026-03-13"),
            3,
            180,
            0,
            d("2026-08-01"),
            d("2026-08-04"),
        );
        assert!(m.contains("10/03/2026 a 13/03/2026"), "{m}");
        assert!(m.contains("novo término 04/08/2026"), "{m}");
    }
}
