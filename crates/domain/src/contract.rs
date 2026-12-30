//! Contratos privados: partes, regime, vigência e situação (issue 23; CT-01, CT-02, CT-03,
//! CT-06 e BR14; decisão 0021).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - o código interno segue `CT-00001/2026`, com sequência por empresa e ano (CT-01);
//! - vigência e execução têm datas próprias; o término da execução é `D+n` em dias ou o
//!   mês civil a partir da âncora original, com os dias equivalentes contados entre as
//!   datas, e precisa caber na vigência (CT-05, adiantado aqui só para o cadastro);
//! - valor informado, calculado e diferença ficam separados; consolidar exige diferença
//!   zero, sem tolerância (cálculos §10);
//! - estado do instrumento e situação de execução são dimensões distintas; só o contrato
//!   formalizado autoriza atos de execução ou faturamento dos módulos seguintes;
//! - situação muda por evento anexado; repetir a mesma situação só é admitido para a
//!   pendência administrativa, que não muda nada além da própria situação (CT-03).
use crate::CivilDate;
use crate::calendar::{civil_months_after, days_between, execution_end};
use crate::decimal::{ExactDecimal, Money, Percent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Versão das regras gravada na auditoria.
pub const RULESET: &str = "C360-CONTRATO-1";
/// Maior prazo de execução aceito: 3.660 dias ou 120 meses.
pub const MAX_TERM_DAYS: u32 = 3660;
pub const MAX_TERM_MONTHS: u32 = 120;
/// Maior número de obras por contrato nesta etapa.
pub const MAX_WORKS: usize = 50;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ContractError {
    #[error("O número do contrato vai de 1 a 99.999 por ano.")]
    Sequence,
    #[error("O prazo de execução vai de 1 a 3.660 dias ou de 1 a 120 meses.")]
    Term,
    #[error("O fim da vigência deve ser igual ou posterior ao início.")]
    ValidityReversed,
    #[error("A execução começa antes do início da vigência. Confira as datas do instrumento.")]
    ExecutionBeforeValidity,
    #[error(
        "O término da execução passa do fim da vigência. Ajuste o prazo ou registre o instrumento que estende a vigência."
    )]
    ExecutionAfterValidity,
    #[error("As datas ultrapassam o calendário admitido, entre os anos 0001 e 9999.")]
    DateRange,
    #[error("Percentual de 0 a 100, com até duas casas decimais.")]
    Percent,
    #[error("A situação já é esta. Só a pendência administrativa pode ser registrada de novo.")]
    RepeatedState,
    #[error(
        "Esta situação decorre de registro próprio: Em andamento vem da ordem de início autorizada, na seção Ordem de início, ou da ordem de retomada autorizada; Paralisado, da ordem de paralisação autorizada, na seção Paralisação do contrato; medição final e encerramento chegam em etapa posterior."
    )]
    OwnRecord,
    #[error("Só um contrato formalizado recebe eventos de situação.")]
    NotFormalized,
    #[error("Encerrar a pendência volta à situação anterior a ela.")]
    ResumeTarget,
    #[error("A data do evento fica fora da vigência. Fora dela, só por correção justificada.")]
    OutsideValidity,
    #[error("A mudança de estado do instrumento não é permitida.")]
    Instrument,
    #[error("O contrato base da remuneração percentual formaria um ciclo de bases.")]
    BaseCycle,
}

macro_rules! labeled {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $code:literal, $label:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $code),+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

labeled!(
    /// Posição da empresa no contrato: o mesmo instrumento é receita para uma e despesa para
    /// outra (PRD §1).
    Perspective {
        Revenue => "revenue", "Receita: a empresa é contratada",
        Expense => "expense", "Despesa: a empresa é contratante",
    }
);

labeled!(ContractKind {
    Construction => "construction", "Construção",
    Renovation => "renovation", "Reforma",
    Design => "design", "Projeto",
    Supervision => "supervision", "Supervisão",
    Consulting => "consulting", "Consultoria",
    Maintenance => "maintenance", "Manutenção",
});

labeled!(Regime {
    UnitPrice => "unit_price", "Preço unitário",
    GlobalPrice => "global_price", "Preço global",
});

labeled!(TermUnit {
    Days => "days", "Dias corridos",
    Months => "months", "Meses",
});

labeled!(ReadjustKind {
    NoReadjust => "none", "Sem reajuste",
    Index => "index", "Por índice",
});

labeled!(
    /// Estado do instrumento, separado da execução e do saldo financeiro.
    InstrumentState {
        Draft => "draft", "Rascunho",
        Submitted => "submitted", "Aguardando formalização",
        Formalized => "formalized", "Formalizado",
        Discarded => "discarded", "Rascunho descartado",
    }
);

labeled!(
    /// Situação de execução (CT-03), só para o contrato formalizado.
    ExecutionStatus {
        NotStarted => "not_started", "A iniciar",
        InProgress => "in_progress", "Em andamento",
        Paused => "paused", "Paralisado",
        Completed => "completed", "Concluído",
        AdministrativePending => "administrative_pending", "Pendência administrativa",
        Closed => "closed", "Encerrado",
    }
);

labeled!(
    /// Origem do valor calculado de cada obra do contrato nesta etapa (decisão 0021, K9).
    BaseKind {
        BudgetRevision => "budget_revision", "Revisão aprovada do orçamento",
        SupplierChoice => "supplier_choice", "Escolha de fornecedor aprovada",
    }
);

impl ContractKind {
    /// Campos próprios do tipo, exigidos antes de formalizar.
    pub const fn needs_limit(self) -> bool {
        matches!(self, Self::Maintenance)
    }
    pub const fn needs_deliverables(self) -> bool {
        matches!(self, Self::Design)
    }
    pub const fn admits_fee(self) -> bool {
        matches!(self, Self::Consulting)
    }
}

impl InstrumentState {
    /// Só o contrato formalizado autoriza executar, medir ou faturar. Os módulos seguintes
    /// consultam esta regra (e a função `contract_operable` do banco), nunca o rascunho.
    pub const fn allows_execution(self) -> bool {
        matches!(self, Self::Formalized)
    }
    pub const fn allows_billing(self) -> bool {
        matches!(self, Self::Formalized)
    }
    /// A capa só muda no rascunho; depois do envio, só por devolução; depois da
    /// formalização, só por aditivo ou correção controlada em etapa posterior (CT-06).
    pub const fn editable(self) -> bool {
        matches!(self, Self::Draft)
    }
}

/// Transições do instrumento.
pub fn instrument_change(from: InstrumentState, to: InstrumentState) -> Result<(), ContractError> {
    use InstrumentState as S;
    match (from, to) {
        (S::Draft, S::Submitted | S::Discarded)
        | (S::Submitted, S::Draft | S::Formalized | S::Discarded) => Ok(()),
        _ => Err(ContractError::Instrument),
    }
}

/// `CT-00001/2026`.
pub fn code(sequence: u32, year: i32) -> Result<String, ContractError> {
    if !(1..=99_999).contains(&sequence) || !(1..=9999).contains(&year) {
        return Err(ContractError::Sequence);
    }
    Ok(format!("CT-{sequence:05}/{year:04}"))
}

/// Prazo de execução calculado a partir do início previsto.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Term {
    pub end: CivilDate,
    /// Dias corridos equivalentes entre início e término.
    pub days: u32,
}

/// Término `D+n` em dias; em meses, o mês civil a partir da âncora original (31/01 + 1 mês
/// = 28/02), com os dias equivalentes contados entre as datas e nunca 30 por mês.
pub fn execution_term(
    start: CivilDate,
    quantity: u32,
    unit: TermUnit,
) -> Result<Term, ContractError> {
    let range = |_| ContractError::DateRange;
    let end = match unit {
        TermUnit::Days if (1..=MAX_TERM_DAYS).contains(&quantity) => {
            execution_end(start, quantity).map_err(range)?
        }
        TermUnit::Months if (1..=MAX_TERM_MONTHS).contains(&quantity) => {
            civil_months_after(start, quantity).map_err(range)?
        }
        _ => return Err(ContractError::Term),
    };
    Ok(Term {
        end,
        days: days_between(start, end).map_err(range)?,
    })
}

/// A execução fica integralmente contida na vigência.
pub fn check_dates(
    valid_from: CivilDate,
    valid_to: CivilDate,
    start: CivilDate,
    term: Term,
) -> Result<(), ContractError> {
    if valid_to < valid_from {
        return Err(ContractError::ValidityReversed);
    }
    if start < valid_from {
        return Err(ContractError::ExecutionBeforeValidity);
    }
    if term.end > valid_to {
        return Err(ContractError::ExecutionAfterValidity);
    }
    Ok(())
}

/// Percentual de 0 a 100 com até duas casas (retenção e remuneração percentual).
pub fn percent(value: &str) -> Result<Percent, ContractError> {
    let p: Percent = value.trim().parse().map_err(|_| ContractError::Percent)?;
    let v = p.value();
    if v.scale() > 2
        || v > "100"
            .parse::<ExactDecimal>()
            .map_err(|_| ContractError::Percent)?
    {
        return Err(ContractError::Percent);
    }
    Ok(p)
}

/// Valor informado, calculado e diferença.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Values {
    pub declared: Option<Money>,
    /// Soma das bases; ausente enquanto alguma obra não tem base.
    pub calculated: Option<Money>,
    /// Informado menos calculado.
    pub difference: Option<Money>,
    /// Pode consolidar: as duas parcelas existem e a diferença é exatamente zero.
    pub consolidable: bool,
}

pub fn values(declared: Option<Money>, bases: &[Option<Money>]) -> Values {
    let calculated = if bases.is_empty() || bases.iter().any(Option::is_none) {
        None
    } else {
        bases
            .iter()
            .flatten()
            .try_fold(ExactDecimal::ZERO, |sum, b| sum.checked_add(b.value()))
            .ok()
            .and_then(|v| Money::new(v).ok())
    };
    let difference = match (declared, calculated) {
        (Some(d), Some(c)) => d
            .value()
            .checked_sub(c.value())
            .ok()
            .and_then(|v| Money::new(v).ok()),
        _ => None,
    };
    Values {
        declared,
        calculated,
        difference,
        consolidable: difference.is_some_and(|d| d.value().is_zero()),
    }
}

/// Mudança de situação por evento (CT-03). `before_pending` é a situação anterior à
/// pendência administrativa aberta, quando houver.
pub fn status_change(
    state: InstrumentState,
    current: ExecutionStatus,
    target: ExecutionStatus,
    before_pending: Option<ExecutionStatus>,
) -> Result<(), ContractError> {
    use ExecutionStatus as E;
    if state != InstrumentState::Formalized {
        return Err(ContractError::NotFormalized);
    }
    if target == current && target != E::AdministrativePending {
        return Err(ContractError::RepeatedState);
    }
    match target {
        E::AdministrativePending if current != E::Closed => Ok(()),
        _ if current == E::AdministrativePending => {
            if before_pending == Some(target) {
                Ok(())
            } else {
                Err(ContractError::ResumeTarget)
            }
        }
        _ => Err(ContractError::OwnRecord),
    }
}

/// A data eficaz do evento cabe na vigência (fluxo normal).
pub fn within_validity(on: CivilDate, valid_from: CivilDate, valid_to: CivilDate) -> bool {
    on >= valid_from && on <= valid_to
}

/// O contrato base da remuneração percentual não pode depender, direta ou indiretamente,
/// do próprio contrato. `bases` liga cada contrato ao seu contrato base atual.
pub fn base_cycle(this: Uuid, base: Uuid, bases: &BTreeMap<Uuid, Uuid>) -> bool {
    let mut cursor = Some(base);
    let mut seen = 0_usize;
    while let Some(c) = cursor {
        if c == this || seen > bases.len() {
            return true;
        }
        seen += 1;
        cursor = bases.get(&c).copied();
    }
    false
}

/// O que falta para formalizar, calculado pelo servidor e mostrado na ficha como próximo
/// ato. Ordem estável.
#[derive(Clone, Debug, Default)]
pub struct Readiness {
    pub counterparty: bool,
    pub object: bool,
    pub signature_date: bool,
    pub dates: Option<Result<(), ContractError>>,
    pub readjust: bool,
    pub calendar: bool,
    pub retention: bool,
    pub approval_policies: bool,
    pub kind_fields: bool,
    pub works: bool,
    pub values: Option<Values>,
    pub signed_document: bool,
    pub managers: bool,
}

impl Readiness {
    pub fn missing(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut need = |ok: bool, text: &str| {
            if !ok {
                out.push(text.to_owned());
            }
        };
        need(
            self.counterparty,
            "Escolha a outra parte, ativa no cadastro da empresa.",
        );
        need(self.object, "Descreva o objeto do contrato.");
        need(
            self.signature_date,
            "Informe a data de assinatura do instrumento, até hoje.",
        );
        match self.dates {
            None => need(
                false,
                "Informe a vigência, o início previsto e o prazo de execução.",
            ),
            Some(Err(e)) => need(false, &e.to_string()),
            Some(Ok(())) => {}
        }
        need(
            self.readjust,
            "Defina a política de reajuste (sem reajuste ou índice com data-base e periodicidade).",
        );
        need(
            self.calendar,
            "Escolha a política de calendário do cronograma.",
        );
        need(
            self.retention,
            "Informe a retenção contratual, mesmo que seja 0%.",
        );
        need(
            self.approval_policies,
            "Configure em Permissões as regras de Aprovar alteração e Autorizar pagamento neste contrato.",
        );
        need(
            self.kind_fields,
            "Preencha os campos próprios do tipo de contrato.",
        );
        need(
            self.works,
            "Inclua ao menos uma obra com a base do valor calculado.",
        );
        match self.values {
            Some(v) if v.consolidable => {}
            Some(Values {
                difference: Some(_),
                ..
            }) => need(
                false,
                "O valor informado difere do calculado. Corrija o valor ou a base antes de formalizar; não há tolerância.",
            ),
            _ => need(
                false,
                "Informe o valor do contrato e conclua as bases do valor calculado.",
            ),
        }
        need(
            self.signed_document,
            "Anexe o instrumento assinado (categoria Contrato) e registre a assinatura na versão vigente, em Documentos.",
        );
        need(
            self.managers,
            "O contrato precisa de ao menos um gestor ativo.",
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(v: &str) -> CivilDate {
        v.parse().unwrap()
    }
    fn m(v: &str) -> Money {
        v.parse().unwrap()
    }

    #[test]
    fn code_has_type_sequence_and_year() {
        assert_eq!(code(1, 2026).unwrap(), "CT-00001/2026");
        assert_eq!(code(99_999, 2027).unwrap(), "CT-99999/2027");
        assert_eq!(code(0, 2026), Err(ContractError::Sequence));
        assert_eq!(code(100_000, 2026), Err(ContractError::Sequence));
    }

    #[test]
    fn execution_counts_from_the_next_day_and_stays_inside_validity() {
        // CT-05: vigência 01/03 a 31/05, início 01/03 e 10 dias terminam em 11/03.
        let t = execution_term(d("2026-03-01"), 10, TermUnit::Days).unwrap();
        assert_eq!(t.end, d("2026-03-11"));
        assert_eq!(t.days, 10);
        assert!(check_dates(d("2026-03-01"), d("2026-05-31"), d("2026-03-01"), t).is_ok());
        assert_eq!(
            check_dates(d("2026-03-01"), d("2026-05-31"), d("2026-02-28"), t),
            Err(ContractError::ExecutionBeforeValidity)
        );
        let long = execution_term(d("2026-03-01"), 92, TermUnit::Days).unwrap();
        assert_eq!(long.end, d("2026-06-01"));
        assert_eq!(
            check_dates(d("2026-03-01"), d("2026-05-31"), d("2026-03-01"), long),
            Err(ContractError::ExecutionAfterValidity)
        );
        assert_eq!(
            check_dates(d("2026-05-31"), d("2026-03-01"), d("2026-03-01"), t),
            Err(ContractError::ValidityReversed)
        );
    }

    #[test]
    fn months_keep_the_formal_end_instead_of_thirty_days() {
        // 31/01 + 1 mês termina em 28/02 (28 dias), não em 02/03.
        let t = execution_term(d("2027-01-31"), 1, TermUnit::Months).unwrap();
        assert_eq!(t.end, d("2027-02-28"));
        assert_eq!(t.days, 28);
        // A âncora original vale para vários meses: 31/01 + 2 meses = 31/03.
        let t = execution_term(d("2027-01-31"), 2, TermUnit::Months).unwrap();
        assert_eq!(t.end, d("2027-03-31"));
        assert_eq!(t.days, 59);
        // Ano bissexto.
        let t = execution_term(d("2028-01-31"), 1, TermUnit::Months).unwrap();
        assert_eq!(t.end, d("2028-02-29"));
        assert_eq!(
            execution_term(d("2027-01-31"), 0, TermUnit::Months),
            Err(ContractError::Term)
        );
        assert_eq!(
            execution_term(d("2027-01-31"), 121, TermUnit::Months),
            Err(ContractError::Term)
        );
        assert_eq!(
            execution_term(d("2027-01-31"), 3661, TermUnit::Days),
            Err(ContractError::Term)
        );
        assert_eq!(
            execution_term(d("9999-12-01"), 1, TermUnit::Months),
            Err(ContractError::DateRange)
        );
    }

    #[test]
    fn declared_and_calculated_stay_apart_without_tolerance() {
        // CT-07: 2 × 10,00 + 3 × 7,50 = 42,50; declarado 43,00 deixa 0,50 de diferença.
        let v = values(Some(m("43.00")), &[Some(m("20.00")), Some(m("22.50"))]);
        assert_eq!(v.calculated, Some(m("42.50")));
        assert_eq!(v.difference, Some(m("0.50")));
        assert!(!v.consolidable);
        // Um centavo também impede.
        assert!(!values(Some(m("42.51")), &[Some(m("42.50"))]).consolidable);
        let ok = values(Some(m("42.50")), &[Some(m("20.00")), Some(m("22.50"))]);
        assert_eq!(ok.difference, Some(m("0.00")));
        assert!(ok.consolidable);
        // Base faltante: sem calculado e sem consolidação.
        let partial = values(Some(m("42.50")), &[Some(m("20.00")), None]);
        assert_eq!(partial.calculated, None);
        assert!(!partial.consolidable);
        assert!(!values(Some(m("1.00")), &[]).consolidable);
        assert!(!values(None, &[Some(m("1.00"))]).consolidable);
        // Diferença negativa também aparece.
        assert_eq!(
            values(Some(m("40.00")), &[Some(m("42.50"))]).difference,
            Some(m("-2.50"))
        );
    }

    #[test]
    fn only_a_formalized_instrument_authorizes_execution_or_billing() {
        for s in InstrumentState::ALL {
            let formal = *s == InstrumentState::Formalized;
            assert_eq!(s.allows_execution(), formal);
            assert_eq!(s.allows_billing(), formal);
        }
        assert!(instrument_change(InstrumentState::Draft, InstrumentState::Submitted).is_ok());
        assert!(instrument_change(InstrumentState::Submitted, InstrumentState::Formalized).is_ok());
        assert!(instrument_change(InstrumentState::Draft, InstrumentState::Formalized).is_err());
        assert!(instrument_change(InstrumentState::Formalized, InstrumentState::Draft).is_err());
        assert!(instrument_change(InstrumentState::Discarded, InstrumentState::Draft).is_err());
    }

    #[test]
    fn repeated_states_fail_except_administrative_pending() {
        use ExecutionStatus as E;
        let f = InstrumentState::Formalized;
        // Repetir Em andamento falha.
        assert_eq!(
            status_change(f, E::InProgress, E::InProgress, None),
            Err(ContractError::RepeatedState)
        );
        assert_eq!(
            status_change(f, E::NotStarted, E::NotStarted, None),
            Err(ContractError::RepeatedState)
        );
        // Duas pendências seguidas são admitidas.
        assert!(status_change(f, E::NotStarted, E::AdministrativePending, None).is_ok());
        assert!(
            status_change(
                f,
                E::AdministrativePending,
                E::AdministrativePending,
                Some(E::NotStarted)
            )
            .is_ok()
        );
        // Encerrar a pendência volta à situação anterior, e só a ela.
        assert!(
            status_change(
                f,
                E::AdministrativePending,
                E::NotStarted,
                Some(E::NotStarted)
            )
            .is_ok()
        );
        assert_eq!(
            status_change(
                f,
                E::AdministrativePending,
                E::InProgress,
                Some(E::NotStarted)
            ),
            Err(ContractError::ResumeTarget)
        );
        // Paralisação, conclusão, encerramento e início dependem de registros próprios.
        for t in [E::InProgress, E::Paused, E::Completed, E::Closed] {
            assert_eq!(
                status_change(f, E::NotStarted, t, None),
                Err(ContractError::OwnRecord)
            );
        }
        // Rascunho não recebe evento.
        assert_eq!(
            status_change(
                InstrumentState::Draft,
                E::NotStarted,
                E::AdministrativePending,
                None
            ),
            Err(ContractError::NotFormalized)
        );
    }

    #[test]
    fn event_dates_must_fit_validity() {
        assert!(within_validity(
            d("2026-03-01"),
            d("2026-03-01"),
            d("2026-05-31")
        ));
        assert!(within_validity(
            d("2026-05-31"),
            d("2026-03-01"),
            d("2026-05-31")
        ));
        assert!(!within_validity(
            d("2026-06-01"),
            d("2026-03-01"),
            d("2026-05-31")
        ));
        assert!(!within_validity(
            d("2026-02-28"),
            d("2026-03-01"),
            d("2026-05-31")
        ));
    }

    #[test]
    fn percent_base_cycles_are_refused() {
        let (a, b, c) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let mut bases = BTreeMap::new();
        assert!(base_cycle(a, a, &bases));
        assert!(!base_cycle(a, b, &bases));
        bases.insert(b, c);
        bases.insert(c, a);
        assert!(base_cycle(a, b, &bases));
        bases.insert(c, Uuid::from_u128(4));
        assert!(!base_cycle(a, b, &bases));
    }

    #[test]
    fn percent_is_exact_with_two_places() {
        assert_eq!(percent("5").unwrap().to_string(), "5");
        assert_eq!(
            percent("12.50").unwrap().value().fixed_text(2).unwrap(),
            "12.50"
        );
        assert_eq!(percent("100").unwrap().to_string(), "100");
        assert_eq!(percent("100.01"), Err(ContractError::Percent));
        assert_eq!(percent("1.234"), Err(ContractError::Percent));
        assert_eq!(percent("-1"), Err(ContractError::Percent));
    }

    #[test]
    fn readiness_lists_every_missing_step_in_order() {
        let none = Readiness::default().missing();
        assert_eq!(none.len(), 13);
        assert!(none[0].contains("outra parte"));
        let mut all = Readiness {
            counterparty: true,
            object: true,
            signature_date: true,
            dates: Some(Ok(())),
            readjust: true,
            calendar: true,
            retention: true,
            approval_policies: true,
            kind_fields: true,
            works: true,
            values: Some(values(Some(m("10.00")), &[Some(m("10.00"))])),
            signed_document: true,
            managers: true,
        };
        assert!(all.missing().is_empty());
        all.values = Some(values(Some(m("10.01")), &[Some(m("10.00"))]));
        assert_eq!(all.missing().len(), 1);
        assert!(all.missing()[0].contains("não há tolerância"));
        all.values = Some(values(Some(m("10.00")), &[Some(m("10.00"))]));
        all.dates = Some(Err(ContractError::ExecutionAfterValidity));
        assert!(all.missing()[0].contains("vigência"));
    }

    #[test]
    fn kind_fields_follow_the_type() {
        assert!(ContractKind::Maintenance.needs_limit());
        assert!(ContractKind::Design.needs_deliverables());
        assert!(ContractKind::Consulting.admits_fee());
        assert!(!ContractKind::Construction.needs_limit());
        for k in ContractKind::ALL {
            assert_eq!(ContractKind::parse(k.as_str()), Some(*k));
        }
    }
}
