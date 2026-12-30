//! Ordem de início da execução (issue 27; CT-05 adaptada; cálculos 9.2; decisão 0025,
//! pendente de confirmação).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - a ordem de início (OS) tem número, data de emissão, data de início da execução
//!   (`InícioD`), o prazo pactuado no contrato (dias ou meses, sem conversão para 30 dias),
//!   o término calculado, o escopo (contrato e cronograma aprovado, com código e versão),
//!   as partes do contrato e o documento formal assinado;
//! - a execução começa pela OS e a contagem parte do dia seguinte: em dias, término =
//!   `InícioD + n`; em meses, o mesmo dia do mês civil a partir da âncora (último dia do
//!   mês quando não existe), nunca 30 dias por mês;
//! - execução e vigência são independentes: a OS precisa caber inteira na vigência e
//!   nunca a altera; depois, cabe no cronograma aprovado vigente;
//! - a emissão não antecede o início e nada é autorizado para o futuro: a OS é autorizada
//!   a partir do dia de início, que não fica depois de hoje;
//! - a autorização transiciona a situação para Em andamento uma única vez; repetir não
//!   inicia de novo nem duplica o prazo.
use crate::CivilDate;
use crate::contract::{ContractError, Term, TermUnit, execution_term};

/// Versão das regras gravada na auditoria e na ficha.
pub const RULESET: &str = "C360-ORDEM-INICIO-1";
/// Maior número de ordens de início por contrato (descartadas incluídas; também no banco).
pub const MAX_NUMBER: i32 = 99;
/// Motivo do descarte: de 10 a 1.000 caracteres, numa linha (também no banco).
pub const DISCARD_MIN: usize = 10;
pub const DISCARD_MAX: usize = 1000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum StartOrderError {
    #[error(
        "O prazo pactuado no contrato vai de 1 a 3.660 dias ou de 1 a 120 meses. Confira a capa do contrato formalizado."
    )]
    Term,
    #[error("As datas ultrapassam o calendário admitido, entre os anos 0001 e 9999.")]
    DateRange,
    #[error(
        "A data de emissão da ordem de início não pode estar no futuro: a ordem registra um documento já assinado."
    )]
    IssuedInFuture,
    #[error(
        "O início da execução não pode ser anterior à emissão da ordem de início. Confira as duas datas no documento assinado."
    )]
    StartBeforeIssue,
    #[error(
        "O início da execução ainda não chegou. A ordem fica em preparação e só pode ser autorizada a partir do dia de início."
    )]
    StartInFuture,
    #[error(
        "O início da execução fica antes do início da vigência do contrato. A ordem de início não altera a vigência: escolha um início dentro dela."
    )]
    BeforeValidity,
    #[error(
        "O término da execução passa do fim da vigência do contrato. A ordem de início não altera a vigência, e a ampliação da vigência por aditivo ainda não está disponível nesta versão do sistema: escolha um início que termine dentro da vigência."
    )]
    AfterValidity,
    #[error(
        "O início da execução fica antes do início do cronograma aprovado. Escolha um início a partir da data do cronograma."
    )]
    BeforeSchedule,
    #[error(
        "O término da execução passa do término do cronograma aprovado. Para começar depois do previsto, aprove antes uma reprogramação do cronograma com o novo término e o instrumento assinado."
    )]
    AfterSchedule,
    #[error(
        "O motivo do descarte vai de 10 a 1.000 caracteres, numa linha. Diga por que a ordem não segue."
    )]
    DiscardReason,
}

/// Situação da ordem de início.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Draft,
    Authorized,
    Discarded,
}

impl State {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Authorized => "authorized",
            Self::Discarded => "discarded",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Em preparação",
            Self::Authorized => "Autorizada",
            Self::Discarded => "Descartada",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Draft, Self::Authorized, Self::Discarded]
            .into_iter()
            .find(|s| s.as_str() == value)
    }
}

/// Datas que a ordem precisa respeitar, lidas do contrato formalizado e do cronograma
/// aprovado vigente.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub valid_from: CivilDate,
    pub valid_to: CivilDate,
    pub schedule_start: CivilDate,
    pub schedule_end: CivilDate,
    pub today: CivilDate,
}

/// O que a ordem informa: emissão, início e o prazo pactuado no contrato.
#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub issued_on: CivilDate,
    pub start: CivilDate,
    pub quantity: u32,
    pub unit: TermUnit,
}

/// Término da execução pela política documentada (cálculos 9.2): `InícioD + n` em dias
/// corridos; em meses, a data civil a partir da âncora, sem converter mês em 30 dias.
pub fn term(start: CivilDate, quantity: u32, unit: TermUnit) -> Result<Term, StartOrderError> {
    execution_term(start, quantity, unit).map_err(|e| match e {
        ContractError::Term => StartOrderError::Term,
        _ => StartOrderError::DateRange,
    })
}

/// Confere a ordem, na ordem estável das recusas, e devolve o término calculado. A
/// vigência vem antes do cronograma: é a regra CT-05, e o cronograma nunca passa dela.
pub fn check(order: &Order, frame: &Frame) -> Result<Term, StartOrderError> {
    let t = term(order.start, order.quantity, order.unit)?;
    if order.issued_on > frame.today {
        return Err(StartOrderError::IssuedInFuture);
    }
    if order.start < order.issued_on {
        return Err(StartOrderError::StartBeforeIssue);
    }
    if order.start < frame.valid_from {
        return Err(StartOrderError::BeforeValidity);
    }
    if t.end > frame.valid_to {
        return Err(StartOrderError::AfterValidity);
    }
    if order.start < frame.schedule_start {
        return Err(StartOrderError::BeforeSchedule);
    }
    if t.end > frame.schedule_end {
        return Err(StartOrderError::AfterSchedule);
    }
    Ok(t)
}

/// Para autorizar, além de `check`: o dia de início já chegou. A preparação aceita início
/// futuro; a autorização espera o dia.
pub fn check_authorize(order: &Order, frame: &Frame) -> Result<Term, StartOrderError> {
    let t = check(order, frame)?;
    if order.start > frame.today {
        return Err(StartOrderError::StartInFuture);
    }
    Ok(t)
}

/// Motivo do descarte numa linha, sem caracteres de controle, com o limite do banco.
pub fn discard_reason(raw: &str) -> Result<String, StartOrderError> {
    let t = raw.trim();
    let n = t.chars().count();
    if !(DISCARD_MIN..=DISCARD_MAX).contains(&n) || t.chars().any(char::is_control) {
        return Err(StartOrderError::DiscardReason);
    }
    Ok(t.to_owned())
}

/// Prazo como foi pactuado, para a ficha: "10 dias corridos" ou "1 mês".
pub fn term_label(quantity: u32, unit: TermUnit) -> String {
    match (unit, quantity) {
        (TermUnit::Days, 1) => "1 dia corrido".into(),
        (TermUnit::Days, n) => format!("{n} dias corridos"),
        (TermUnit::Months, 1) => "1 mês".into(),
        (TermUnit::Months, n) => format!("{n} meses"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(v: &str) -> CivilDate {
        CivilDate::from_str(v).unwrap()
    }

    /// Contrato vigente de 01/03/2026 a 31/05/2026 (aceite de CT-05).
    fn frame() -> Frame {
        Frame {
            valid_from: d("2026-03-01"),
            valid_to: d("2026-05-31"),
            schedule_start: d("2026-03-01"),
            schedule_end: d("2026-05-31"),
            today: d("2026-03-01"),
        }
    }

    fn order(issued: &str, start: &str, quantity: u32, unit: TermUnit) -> Order {
        Order {
            issued_on: d(issued),
            start: d(start),
            quantity,
            unit,
        }
    }

    #[test]
    fn os_on_march_first_with_ten_days_ends_on_march_eleventh() {
        let t = check(
            &order("2026-03-01", "2026-03-01", 10, TermUnit::Days),
            &frame(),
        )
        .unwrap();
        assert_eq!(t.end, d("2026-03-11"));
        assert_eq!(t.days, 10);
    }

    #[test]
    fn a_civil_month_is_not_thirty_days() {
        // 31/01 + 1 mês civil = 28/02 (não 02/03, que seria 31/01 + 30 dias).
        let t = term(d("2027-01-31"), 1, TermUnit::Months).unwrap();
        assert_eq!(t.end, d("2027-02-28"));
        assert_eq!(t.days, 28);
        assert_ne!(t.end, d("2027-03-02"));
        // Bissexto: 31/01/2028 + 1 mês = 29/02/2028; 2 meses volta à âncora, 31/03.
        assert_eq!(
            term(d("2028-01-31"), 1, TermUnit::Months).unwrap().end,
            d("2028-02-29")
        );
        assert_eq!(
            term(d("2027-01-31"), 2, TermUnit::Months).unwrap().end,
            d("2027-03-31")
        );
    }

    #[test]
    fn execution_outside_validity_is_refused_before_the_schedule() {
        let mut f = frame();
        f.today = d("2026-05-31");
        assert_eq!(
            check(&order("2026-02-27", "2026-02-28", 10, TermUnit::Days), &f),
            Err(StartOrderError::BeforeValidity)
        );
        assert_eq!(
            check(&order("2026-05-25", "2026-05-25", 10, TermUnit::Days), &f),
            Err(StartOrderError::AfterValidity)
        );
        // Dentro da vigência, mas fora do cronograma aprovado.
        f.schedule_start = d("2026-03-05");
        f.schedule_end = d("2026-04-30");
        assert_eq!(
            check(&order("2026-03-01", "2026-03-02", 10, TermUnit::Days), &f),
            Err(StartOrderError::BeforeSchedule)
        );
        assert_eq!(
            check(&order("2026-04-25", "2026-04-25", 10, TermUnit::Days), &f),
            Err(StartOrderError::AfterSchedule)
        );
    }

    #[test]
    fn dates_are_checked_in_order() {
        let f = frame();
        assert_eq!(
            check(&order("2026-03-02", "2026-03-02", 10, TermUnit::Days), &f),
            Err(StartOrderError::IssuedInFuture)
        );
        let mut later = f;
        later.today = d("2026-03-10");
        assert_eq!(
            check(
                &order("2026-03-05", "2026-03-04", 10, TermUnit::Days),
                &later
            ),
            Err(StartOrderError::StartBeforeIssue)
        );
        let future = order("2026-03-01", "2026-03-11", 10, TermUnit::Days);
        assert!(check(&future, &later).is_ok());
        assert_eq!(
            check_authorize(&future, &later),
            Err(StartOrderError::StartInFuture)
        );
        assert_eq!(
            check(&order("2026-03-01", "2026-03-01", 0, TermUnit::Days), &f),
            Err(StartOrderError::Term)
        );
        assert_eq!(
            check(
                &order("2026-03-01", "2026-03-01", 121, TermUnit::Months),
                &f
            ),
            Err(StartOrderError::Term)
        );
    }

    #[test]
    fn discard_reason_has_the_database_limits() {
        assert_eq!(discard_reason("curto"), Err(StartOrderError::DiscardReason));
        assert_eq!(
            discard_reason("linha\nquebrada aqui"),
            Err(StartOrderError::DiscardReason)
        );
        assert!(discard_reason(&"x".repeat(1001)).is_err());
        assert_eq!(
            discard_reason("  Documento com data errada  ").unwrap(),
            "Documento com data errada"
        );
    }

    #[test]
    fn labels() {
        assert_eq!(term_label(10, TermUnit::Days), "10 dias corridos");
        assert_eq!(term_label(1, TermUnit::Months), "1 mês");
        assert_eq!(State::parse("authorized"), Some(State::Authorized));
        assert_eq!(State::Draft.label(), "Em preparação");
    }
}
