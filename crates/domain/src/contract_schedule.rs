//! Cronograma contratual e versões de planejamento (issue 26; CR-01 adaptada, CR-02,
//! cálculos 9 e 10; decisão 0024, pendente de confirmação).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - o cronograma zero representa a proposta original: início e término da execução e valor
//!   do contrato formalizado, sem aditivos; reprogramações têm número maior que zero, motivo,
//!   vigência e referência do contrato, e nunca apagam a versão anterior;
//! - períodos mensais a partir da âncora original: no calendário civil, mês a mês desde a
//!   data de início (31/01 vira 28/02 e depois 31/03); em 30 dias, blocos de 30 dias
//!   corridos; o último período termina no término e pode ser residual (CR-02);
//! - cada grupo fecha exatamente 100%; o valor do período é o valor-base do grupo repartido
//!   pelos percentuais por maiores restos, fechando o valor-base sem diferença (cálculos 10);
//! - a soma dos grupos é o total-base, igual ao total dos serviços e ao valor informado;
//! - numa reprogramação, o período encerrado até a vigência dela fica como estava na versão
//!   anterior: a nova programação não reescreve o passado nem pressupõe execução.
use crate::CivilDate;
use crate::budget::{self, Closure};
use crate::calendar::{self, Cadence, CalendarPeriod, CalendarPolicy};
use crate::decimal::{AllocationWeight, ExactDecimal, Money, allocate, allocate_money};
use std::str::FromStr;

/// Versão das regras gravada na auditoria, na ficha e na exportação.
pub const RULESET: &str = "C360-CRONOGRAMA-CONTRATO-1";
/// Maior número de períodos de uma versão (120 meses ou 3.660 dias em blocos de 30).
pub const MAX_PERIODS: usize = 130;
/// Maior número de grupos de uma versão.
pub const MAX_GROUPS: usize = 200;
/// Mensagem quando o contrato tem mais grupos do que uma versão comporta (revisão 026, m5).
/// Os serviços do contrato formalizado não mudam, então a mensagem não oferece reagrupá-los
/// (revisão 026-fix, m4).
pub const TOO_MANY_GROUPS: &str = "O contrato tem mais de 200 códigos de grupo nos serviços, e o cronograma comporta até 200 grupos. Os serviços do contrato formalizado não mudam, por isso o cronograma deste contrato não pode ser aberto nesta versão do sistema. A mudança dos serviços depende de aditivo, que ainda não existe nesta versão.";

/// Grupos que não fecham 100% depois da cópia, com a concordância certa (revisão 026-fix,
/// m6): "o grupo A não fecha 100%" ou "os grupos A, B e C não fecham 100%".
#[must_use]
pub fn incomplete_groups(titles: &[String]) -> String {
    match titles {
        [] => String::new(),
        [one] => format!("o grupo {one} não fecha 100%"),
        [rest @ .., last] => format!("os grupos {} e {last} não fecham 100%", rest.join(", ")),
    }
}
/// Maior número de versões por contrato.
pub const MAX_NUMBER: i32 = 999;
/// Motivo da reprogramação: de 20 a 1.000 caracteres, numa linha (também no banco).
pub const REASON_MIN: usize = 20;
pub const REASON_MAX: usize = 1000;
/// Memória do novo prazo: de 20 a 2.000 caracteres, numa linha (também no banco).
pub const MEMORY_MAX: usize = 2000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ScheduleError {
    #[error("O término do cronograma deve ser posterior ao início da execução.")]
    Reversed,
    #[error("O cronograma passa de 130 períodos. Confira o término.")]
    TooManyPeriods,
    #[error("As datas ultrapassam o calendário admitido, entre os anos 0001 e 9999.")]
    DateRange,
    #[error(
        "O término passa do fim da vigência do contrato. Uma reprogramação não estende a vigência: escolha um término até o fim da vigência atual. A ampliação da vigência por aditivo ainda não está disponível nesta versão do sistema."
    )]
    AfterValidity,
    #[error(
        "A vigência da reprogramação fica entre o início da execução e o término do cronograma."
    )]
    EffectiveOutside,
    #[error(
        "A vigência da reprogramação não pode anteceder a da versão vigente nem a data de hoje: a nova programação não reescreve o que já valeu."
    )]
    EffectiveBefore,
    #[error(
        "O motivo da reprogramação vai de 20 a 1.000 caracteres, numa linha. Diga o que mudou e por quê."
    )]
    Reason,
    #[error(
        "O término mudou: escolha o instrumento assinado que sustenta o novo prazo e registre a memória do cálculo (20 a 2.000 caracteres, numa linha)."
    )]
    TermChangeNeedsInstrument,
    #[error("Cada percentual vai de 0% a 100%, com até duas casas decimais.")]
    Percent,
    #[error("Informe um percentual para cada período da versão.")]
    PeriodCount,
    #[error(
        "O período já encerrado até a vigência da reprogramação fica como na versão anterior. Distribua só nos períodos seguintes."
    )]
    Frozen,
    #[error("O valor ultrapassa o limite de cálculo. Confira os valores do contrato.")]
    Overflow,
}

/// Situação de uma versão.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Draft,
    Approved,
    Discarded,
}

impl State {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            "approved" => Some(Self::Approved),
            "discarded" => Some(Self::Discarded),
            _ => None,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Approved => "approved",
            Self::Discarded => "discarded",
        }
    }
}

/// Papel da versão na leitura: o que a tela, a exportação e a comparação indicam.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    /// Cronograma zero aprovado e ainda o único: original e vigente.
    OriginalCurrent,
    /// Cronograma zero aprovado, já substituído por reprogramação.
    Original,
    /// Reprogramação aprovada de número mais alto.
    Current,
    /// Reprogramação aprovada depois substituída.
    Superseded,
    /// Cronograma zero em preparação.
    ZeroDraft,
    /// Reprogramação em preparação.
    Proposal,
    Discarded,
}

impl Role {
    pub const fn label(self) -> &'static str {
        match self {
            Self::OriginalCurrent => "Original e vigente",
            Self::Original => "Original",
            Self::Current => "Vigente",
            Self::Superseded => "Substituída",
            Self::ZeroDraft => "Cronograma zero em preparação",
            Self::Proposal => "Proposta de revisão",
            Self::Discarded => "Descartada",
        }
    }
    pub const fn code(self) -> &'static str {
        match self {
            Self::OriginalCurrent => "original_current",
            Self::Original => "original",
            Self::Current => "current",
            Self::Superseded => "superseded",
            Self::ZeroDraft => "zero_draft",
            Self::Proposal => "proposal",
            Self::Discarded => "discarded",
        }
    }
}

/// `current` é o número da versão aprovada de número mais alto, quando houver.
pub fn role(number: i32, state: State, current: Option<i32>) -> Role {
    match state {
        State::Discarded => Role::Discarded,
        State::Draft if number == 0 => Role::ZeroDraft,
        State::Draft => Role::Proposal,
        State::Approved if number == 0 && current == Some(0) => Role::OriginalCurrent,
        State::Approved if number == 0 => Role::Original,
        State::Approved if current == Some(number) => Role::Current,
        State::Approved => Role::Superseded,
    }
}

/// Política de calendário do contrato (a mesma da capa).
pub fn calendar_label(policy: CalendarPolicy) -> &'static str {
    match policy {
        CalendarPolicy::Civil => {
            "Mensal civil: cada período vai até o mesmo dia do mês seguinte, contado sempre da data de início"
        }
        CalendarPolicy::FixedDays => "Mensal de 30 dias: cada período tem 30 dias corridos",
    }
}

pub fn parse_policy(value: &str) -> Option<CalendarPolicy> {
    budget::SchedulePolicy::parse(value).map(|p| match p {
        budget::SchedulePolicy::FixedDays => CalendarPolicy::FixedDays,
        budget::SchedulePolicy::Civil => CalendarPolicy::Civil,
    })
}

/// Períodos mensais de `[start, end)`, a partir da âncora original (CR-02).
pub fn periods(
    start: CivilDate,
    end: CivilDate,
    policy: CalendarPolicy,
) -> Result<Vec<CalendarPeriod>, ScheduleError> {
    if end <= start {
        return Err(ScheduleError::Reversed);
    }
    let out = calendar::schedule(start, end, policy, Cadence::Monthly)
        .map_err(|_| ScheduleError::DateRange)?;
    if out.len() > MAX_PERIODS {
        return Err(ScheduleError::TooManyPeriods);
    }
    Ok(out)
}

/// O que a pessoa informa para abrir uma reprogramação.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reprogramming<'a> {
    pub reason: &'a str,
    pub effective_from: CivilDate,
    pub end: CivilDate,
    /// Instrumento assinado escolhido e memória do prazo, quando o término muda.
    pub instrument: bool,
    pub memory: &'a str,
}

/// Datas fixas que a reprogramação respeita.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    pub start: CivilDate,
    pub valid_to: CivilDate,
    /// Término e vigência da versão vigente.
    pub current_end: CivilDate,
    pub current_effective: CivilDate,
    pub today: CivilDate,
}

fn line(text: &str, low: usize, high: usize) -> Option<String> {
    let t = text.trim();
    let n = t.chars().count();
    ((low..=high).contains(&n) && !t.chars().any(char::is_control)).then(|| t.to_owned())
}

pub fn reason(text: &str) -> Option<String> {
    line(text, REASON_MIN, REASON_MAX)
}

pub fn memory(text: &str) -> Option<String> {
    line(text, REASON_MIN, MEMORY_MAX)
}

/// Confere a reprogramação antes de abrir a versão.
pub fn check_reprogramming(r: &Reprogramming<'_>, f: &Frame) -> Result<(), ScheduleError> {
    reason(r.reason).ok_or(ScheduleError::Reason)?;
    if r.end <= f.start {
        return Err(ScheduleError::Reversed);
    }
    if r.end > f.valid_to {
        return Err(ScheduleError::AfterValidity);
    }
    if r.effective_from < f.start || r.effective_from >= r.end {
        return Err(ScheduleError::EffectiveOutside);
    }
    if r.effective_from < f.current_effective || r.effective_from < f.today {
        return Err(ScheduleError::EffectiveBefore);
    }
    if r.end != f.current_end && (!r.instrument || memory(r.memory).is_none()) {
        return Err(ScheduleError::TermChangeNeedsInstrument);
    }
    Ok(())
}

/// Período encerrado até a vigência da reprogramação: fica como na versão anterior.
pub fn frozen(number: i32, period_end: CivilDate, effective_from: Option<CivilDate>) -> bool {
    number > 0 && effective_from.is_some_and(|e| period_end <= e)
}

/// Percentual da célula: 0 a 100, até duas casas.
pub fn percent(text: &str) -> Result<ExactDecimal, ScheduleError> {
    let v = ExactDecimal::from_str(text.trim()).map_err(|_| ScheduleError::Percent)?;
    budget::percent(v).map_err(|_| ScheduleError::Percent)
}

/// Fechamento dos percentuais de um grupo.
pub fn closure(percents: &[ExactDecimal]) -> Result<Closure, ScheduleError> {
    budget::closure(percents).map_err(|_| ScheduleError::Overflow)
}

/// Distribuição pelos dias de cada período, por maiores restos, somando exatamente 100.
pub fn linear(periods: &[CalendarPeriod]) -> Result<Vec<ExactDecimal>, ScheduleError> {
    let refs: Vec<budget::PeriodRef> = periods
        .iter()
        .enumerate()
        .map(|(i, p)| budget::PeriodRef {
            id: format!("p{:04}", i + 1),
            position: u32::try_from(i + 1).unwrap_or(u32::MAX),
            days: p.days,
        })
        .collect();
    Ok(budget::linearize(&refs)
        .map_err(|_| ScheduleError::Overflow)?
        .into_iter()
        .map(|(_, v)| v)
        .collect())
}

/// Distribuição pelos dias quando há períodos travados (reprogramação): o percentual
/// travado fica, e o que falta para 100 é repartido pelos dias dos demais períodos, por
/// maiores restos.
pub fn linear_remaining(
    periods: &[CalendarPeriod],
    kept: &[Option<ExactDecimal>],
) -> Result<Vec<ExactDecimal>, ScheduleError> {
    if kept.len() != periods.len() {
        return Err(ScheduleError::PeriodCount);
    }
    let fixed = sum(kept.iter().flatten().copied()).ok_or(ScheduleError::Overflow)?;
    let rest = budget::hundred()
        .checked_sub(fixed)
        .map_err(|_| ScheduleError::Overflow)?;
    if rest.is_negative() {
        return Err(ScheduleError::Percent);
    }
    let weights: Vec<AllocationWeight> = periods
        .iter()
        .zip(kept)
        .enumerate()
        .filter(|(_, (_, k))| k.is_none())
        .map(|(i, (p, _))| AllocationWeight {
            id: format!("p{:04}", i + 1),
            position: u32::try_from(i + 1).unwrap_or(u32::MAX),
            weight: ExactDecimal::from_str(&p.days.to_string()).unwrap_or(ExactDecimal::ZERO),
        })
        .collect();
    if weights.is_empty() {
        return if rest.is_zero() {
            Ok(kept
                .iter()
                .map(|k| k.unwrap_or(ExactDecimal::ZERO))
                .collect())
        } else {
            Err(ScheduleError::Frozen)
        };
    }
    let parts = allocate(rest, &weights, 2).map_err(|_| ScheduleError::Overflow)?;
    let mut free = parts.parts.into_iter().map(|p| p.value);
    Ok(kept
        .iter()
        .map(|k| k.unwrap_or_else(|| free.next().unwrap_or(ExactDecimal::ZERO)))
        .collect())
}

/// Valor de cada período do grupo. Com o grupo fechando 100%, o valor-base repartido pelos
/// percentuais por maiores restos, fechando o valor-base sem diferença; enquanto não fecha,
/// a parte exata de cada percentual truncada em centavos (nenhum resíduo é atribuído a uma
/// distribuição incompleta). Sem distribuição, todos zero.
pub fn amounts(base: Money, percents: &[ExactDecimal]) -> Result<Vec<ExactDecimal>, ScheduleError> {
    if !matches!(closure(percents)?, Closure::Closed) {
        let hundred = budget::hundred();
        return percents
            .iter()
            .map(|p| {
                base.value()
                    .checked_mul(*p)
                    .and_then(|v| v.checked_div_exact(hundred))
                    .and_then(|v| v.truncate(2))
                    .map_err(|_| ScheduleError::Overflow)
            })
            .collect();
    }
    let weights: Vec<AllocationWeight> = percents
        .iter()
        .enumerate()
        .map(|(i, p)| AllocationWeight {
            id: format!("p{:04}", i + 1),
            position: u32::try_from(i + 1).unwrap_or(u32::MAX),
            weight: *p,
        })
        .collect();
    Ok(allocate_money(base, &weights)
        .map_err(|_| ScheduleError::Overflow)?
        .parts
        .into_iter()
        .map(|p| p.value)
        .collect())
}

/// Valor de cada período quando há períodos encerrados (reprogramação; revisão 026, B-1).
/// O período encerrado (`kept[i]` com o valor gravado) fica como estava, com percentual e
/// valor; só o que sobra do valor-base (valor-base menos os valores travados) é repartido
/// entre os períodos livres, na proporção dos percentuais deles sobre os pontos livres
/// (100 menos os percentuais travados). Com o grupo fechado, por maiores restos com
/// desempate pela posição, fechando o valor-base sem diferença; enquanto não fecha, a parte
/// exata truncada em centavos. Sem período travado, é exatamente [`amounts`]. A mesma
/// fórmula é a do banco (migração 0050).
pub fn amounts_kept(
    base: Money,
    percents: &[ExactDecimal],
    kept: &[Option<ExactDecimal>],
) -> Result<Vec<ExactDecimal>, ScheduleError> {
    if kept.len() != percents.len() {
        return Err(ScheduleError::PeriodCount);
    }
    if kept.iter().all(Option::is_none) {
        return amounts(base, percents);
    }
    let fixed_points = sum(percents
        .iter()
        .zip(kept)
        .filter(|(_, k)| k.is_some())
        .map(|(p, _)| *p))
    .ok_or(ScheduleError::Overflow)?;
    let fixed_value = sum(kept.iter().flatten().copied()).ok_or(ScheduleError::Overflow)?;
    let rest = base
        .value()
        .checked_sub(fixed_value)
        .map_err(|_| ScheduleError::Overflow)?;
    let free_points = budget::hundred()
        .checked_sub(fixed_points)
        .map_err(|_| ScheduleError::Overflow)?;
    if rest.is_negative() || free_points.is_negative() {
        return Err(ScheduleError::Frozen);
    }
    let free: Vec<(usize, ExactDecimal)> = percents
        .iter()
        .zip(kept)
        .enumerate()
        .filter(|(_, (_, k))| k.is_none())
        .map(|(i, (p, _))| (i, *p))
        .collect();
    let mut out: Vec<ExactDecimal> = kept
        .iter()
        .map(|k| k.unwrap_or(ExactDecimal::ZERO))
        .collect();
    if free_points.is_zero() || free.iter().all(|(_, p)| p.is_zero()) {
        // Nada a repartir: os períodos livres ficam em zero. Se ainda sobrar valor, a
        // pendência de valores aparece na conferência.
        return Ok(out);
    }
    if matches!(closure(percents)?, Closure::Closed) {
        let weights: Vec<AllocationWeight> = free
            .iter()
            .map(|(i, p)| AllocationWeight {
                id: format!("p{:04}", i + 1),
                position: u32::try_from(i + 1).unwrap_or(u32::MAX),
                weight: *p,
            })
            .collect();
        let parts = allocate(rest, &weights, 2).map_err(|_| ScheduleError::Overflow)?;
        for ((i, _), part) in free.iter().zip(parts.parts) {
            out[*i] = part.value;
        }
        return Ok(out);
    }
    // Incompleto: a parte exata de cada percentual livre sobre o que sobra, truncada. Os
    // pontos livres têm duas casas, então a divisão não exata fica a mais de um milionésimo
    // de qualquer centavo e o arredondamento a doze casas não cruza o centavo.
    for (i, p) in &free {
        out[*i] = rest
            .checked_mul(*p)
            .and_then(|v| v.divide_rounded(free_points, 12))
            .and_then(|v| v.truncate(2))
            .map_err(|_| ScheduleError::Overflow)?;
    }
    Ok(out)
}

/// Grupo de uma versão como gravado.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Group {
    pub title: String,
    pub base: Money,
    pub percents: Vec<ExactDecimal>,
    pub amounts: Vec<ExactDecimal>,
    /// Período encerrado até a vigência da reprogramação, que fica como estava.
    pub frozen: Vec<bool>,
}

impl Group {
    /// Valores que a regra espera para os percentuais gravados, com os encerrados mantidos.
    pub fn expected(&self) -> Result<Vec<ExactDecimal>, ScheduleError> {
        let kept: Vec<Option<ExactDecimal>> = (0..self.percents.len())
            .map(|i| {
                self.frozen
                    .get(i)
                    .copied()
                    .unwrap_or(false)
                    .then(|| self.amounts.get(i).copied().unwrap_or(ExactDecimal::ZERO))
            })
            .collect();
        amounts_kept(self.base, &self.percents, &kept)
    }
}

/// O que impede aprovar a versão.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Issue {
    #[error("O contrato não tem serviços com valor para distribuir.")]
    NoGroups,
    #[error("O grupo {0} ainda não tem distribuição. Informe os percentuais por período.")]
    Empty(String),
    #[error("O grupo {0} soma {1}% e precisa fechar exatamente 100%.")]
    NotClosed(String, String),
    #[error(
        "Os valores por período do grupo {0} não fecham o valor-base. Grave a distribuição desse grupo para recalcular os valores."
    )]
    Amounts(String),
    #[error(
        "A soma dos grupos ({0}) não coincide com o valor do contrato ({1}). Abra nova versão a partir do contrato formalizado."
    )]
    Total(String, String),
}

fn sum(mut values: impl Iterator<Item = ExactDecimal>) -> Option<ExactDecimal> {
    values.try_fold(ExactDecimal::ZERO, |a, v| a.checked_add(v).ok())
}

/// Pendências da versão, na ordem dos grupos (critério 2 da issue).
pub fn issues(groups: &[Group], contract_total: Money) -> Vec<Issue> {
    let mut out = Vec::new();
    if groups.is_empty() {
        out.push(Issue::NoGroups);
    }
    for g in groups {
        match closure(&g.percents) {
            Ok(Closure::Closed) => {}
            Ok(Closure::Empty) => out.push(Issue::Empty(g.title.clone())),
            _ => out.push(Issue::NotClosed(
                g.title.clone(),
                sum(g.percents.iter().copied())
                    .and_then(|v| v.fixed_text(2).ok())
                    .unwrap_or_default()
                    .replace('.', ","),
            )),
        }
        // Só a distribuição fechada tem de repartir o valor-base inteiro; com períodos
        // encerrados, o que sobra deles é repartido entre os livres (revisão 026, B-1).
        let expected = g.expected().ok();
        if matches!(closure(&g.percents), Ok(Closure::Closed))
            && (sum(g.amounts.iter().copied()) != Some(g.base.value())
                || expected.as_deref() != Some(g.amounts.as_slice()))
        {
            out.push(Issue::Amounts(g.title.clone()));
        }
    }
    let total = sum(groups.iter().map(|g| g.base.value()));
    if !groups.is_empty() && total != Some(contract_total.value()) {
        out.push(Issue::Total(
            total.and_then(|v| v.fixed_text(2).ok()).unwrap_or_default(),
            contract_total.value().fixed_text(2).unwrap_or_default(),
        ));
    }
    out
}

/// Valor total de cada período (soma dos grupos) e percentual financeiro acumulado sobre o
/// total, com duas casas, para a curva e a tabela equivalente.
pub fn totals(groups: &[Group], periods: usize) -> Vec<ExactDecimal> {
    (0..periods)
        .map(|i| {
            sum(groups
                .iter()
                .map(|g| g.amounts.get(i).copied().unwrap_or(ExactDecimal::ZERO)))
            .unwrap_or(ExactDecimal::ZERO)
        })
        .collect()
}

/// Percentual acumulado de cada período sobre `total`, truncado em duas casas; o último
/// período com distribuição completa mostra exatamente 100.
pub fn cumulative(values: &[ExactDecimal], total: ExactDecimal) -> Vec<ExactDecimal> {
    let hundred = budget::hundred();
    let mut acc = ExactDecimal::ZERO;
    values
        .iter()
        .map(|v| {
            acc = acc.checked_add(*v).unwrap_or(acc);
            if total.is_zero() {
                return ExactDecimal::ZERO;
            }
            acc.checked_mul(hundred)
                .and_then(|x| x.divide_rounded(total, 6))
                .and_then(|x| x.truncate(2))
                .unwrap_or(ExactDecimal::ZERO)
        })
        .collect()
}

/// Marco derivado das datas e da distribuição, sem cadastro próprio.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Milestone {
    pub on: CivilDate,
    pub label: String,
}

/// Início, vigência da reprogramação, conclusão prevista de cada grupo (fim do último
/// período com percentual) e término do cronograma, em ordem de data.
pub fn milestones(
    periods: &[CalendarPeriod],
    groups: &[Group],
    effective_from: Option<CivilDate>,
) -> Vec<Milestone> {
    let mut out = Vec::new();
    let (Some(first), Some(last)) = (periods.first(), periods.last()) else {
        return out;
    };
    out.push(Milestone {
        on: first.start,
        label: "Início da execução".into(),
    });
    if let Some(e) = effective_from {
        out.push(Milestone {
            on: e,
            label: "Vigência desta reprogramação".into(),
        });
    }
    for g in groups {
        if let Some(i) = g.percents.iter().rposition(|p| !p.is_zero())
            && let Some(p) = periods.get(i)
        {
            out.push(Milestone {
                on: p.end,
                label: format!("Conclusão prevista do grupo {}", g.title),
            });
        }
    }
    out.push(Milestone {
        on: last.end,
        label: "Término do cronograma".into(),
    });
    out.sort_by_key(|a| a.on);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn incomplete_groups_agree_in_number_and_limit_offers_no_refused_exit() {
        assert_eq!(super::incomplete_groups(&[]), "");
        assert_eq!(
            super::incomplete_groups(&["01 Serviços".into()]),
            "o grupo 01 Serviços não fecha 100%"
        );
        assert_eq!(
            super::incomplete_groups(&["01 A".into(), "02 B".into()]),
            "os grupos 01 A e 02 B não fecham 100%"
        );
        assert_eq!(
            super::incomplete_groups(&["01 A".into(), "02 B".into(), "03 C".into()]),
            "os grupos 01 A, 02 B e 03 C não fecham 100%"
        );
        // Revisão 026-fix, m4: os serviços do contrato formalizado não mudam; a mensagem
        // não manda reagrupá-los.
        assert!(!super::TOO_MANY_GROUPS.contains("Agrupe"));
        assert!(super::TOO_MANY_GROUPS.contains("não pode ser aberto nesta versão"));
        assert!(super::TOO_MANY_GROUPS.contains("aditivo, que ainda não existe"));
    }

    use super::*;

    fn d(v: &str) -> CivilDate {
        CivilDate::from_str(v).unwrap()
    }
    fn x(v: &str) -> ExactDecimal {
        ExactDecimal::from_str(v).unwrap()
    }
    fn m(v: &str) -> Money {
        Money::from_str(v).unwrap()
    }
    fn texts(v: &[ExactDecimal]) -> Vec<String> {
        v.iter().map(|p| p.fixed_text(2).unwrap()).collect()
    }

    #[test]
    fn civil_month_and_thirty_days_give_distinct_correctly_identified_dates() {
        let civil = periods(d("2027-01-31"), d("2027-04-30"), CalendarPolicy::Civil).unwrap();
        let ends: Vec<String> = civil.iter().map(|p| p.end.to_string()).collect();
        // Do dia 31 da âncora: 28/02, 31/03 (nunca 28/03) e o término.
        assert_eq!(ends, ["2027-02-28", "2027-03-31", "2027-04-30"]);
        let days: Vec<u32> = civil.iter().map(|p| p.days).collect();
        assert_eq!(days, [28, 31, 30]);
        // 31/01 + 3 meses = 30/04: o término coincide com a fronteira, sem resíduo.
        assert!(!civil[2].residual);
        let fixed = periods(d("2027-01-31"), d("2027-04-30"), CalendarPolicy::FixedDays).unwrap();
        let ends: Vec<String> = fixed.iter().map(|p| p.end.to_string()).collect();
        assert_eq!(ends, ["2027-03-02", "2027-04-01", "2027-04-30"]);
        assert_eq!(
            fixed.iter().map(|p| p.days).collect::<Vec<_>>(),
            [30, 30, 29]
        );
        assert!(fixed[2].residual && !fixed[1].residual);
        assert_ne!(civil, fixed);
        assert!(calendar_label(CalendarPolicy::Civil).starts_with("Mensal civil"));
        assert!(calendar_label(CalendarPolicy::FixedDays).starts_with("Mensal de 30 dias"));
        assert_eq!(
            parse_policy("CALENDARIO_CIVIL"),
            Some(CalendarPolicy::Civil)
        );
        assert_eq!(
            parse_policy("DIAS_FIXOS_SICOP"),
            Some(CalendarPolicy::FixedDays)
        );
        assert_eq!(
            periods(d("2027-01-31"), d("2027-01-31"), CalendarPolicy::Civil),
            Err(ScheduleError::Reversed)
        );
        assert_eq!(
            periods(d("2027-01-01"), d("2038-01-01"), CalendarPolicy::Civil),
            Err(ScheduleError::TooManyPeriods)
        );
    }

    #[test]
    fn each_group_closes_one_hundred_and_values_close_the_base() {
        let p = [x("33.33"), x("33.33"), x("33.34")];
        let a = amounts(m("100.00"), &p).unwrap();
        assert_eq!(texts(&a), ["33.33", "33.33", "33.34"]);
        // Incompleto: a parte exata de cada percentual, truncada, sem resíduo.
        assert_eq!(
            texts(&amounts(m("0.10"), &[x("50"), x("25"), x("0")]).unwrap()),
            ["0.05", "0.02", "0.00"]
        );
        let a = amounts(m("0.10"), &[x("50"), x("25"), x("25")]).unwrap();
        // 0,05 + 0,025 + 0,025: o centavo que sobra vai ao maior resto, desempate por posição.
        assert_eq!(texts(&a), ["0.05", "0.03", "0.02"]);
        let ok = Group {
            title: "01 Serviços".into(),
            base: m("100.00"),
            percents: p.to_vec(),
            amounts: amounts(m("100.00"), &p).unwrap(),
            frozen: vec![false; 3],
        };
        assert!(issues(std::slice::from_ref(&ok), m("100.00")).is_empty());
        let short = Group {
            percents: vec![x("50"), x("49.99"), x("0")],
            amounts: amounts(m("100.00"), &[x("50"), x("49.99"), x("0")]).unwrap(),
            ..ok.clone()
        };
        assert_eq!(
            issues(std::slice::from_ref(&short), m("100.00")),
            [Issue::NotClosed("01 Serviços".into(), "99,99".into())]
        );
        let empty = Group {
            percents: vec![x("0"); 3],
            amounts: vec![x("0"); 3],
            ..ok.clone()
        };
        assert_eq!(
            issues(&[empty], m("100.00")),
            [Issue::Empty("01 Serviços".into())]
        );
        // Valor gravado que não é o da repartição exata.
        let mut bad = ok.clone();
        bad.amounts = vec![x("33.34"), x("33.33"), x("33.33")];
        assert_eq!(
            issues(&[bad], m("100.00")),
            [Issue::Amounts("01 Serviços".into())]
        );
        // A soma dos grupos tem de coincidir com o valor do contrato.
        assert_eq!(
            issues(std::slice::from_ref(&ok), m("100.01")),
            [Issue::Total("100.00".into(), "100.01".into())]
        );
        assert_eq!(issues(&[], m("1.00")), [Issue::NoGroups]);
        assert_eq!(percent("100.01"), Err(ScheduleError::Percent));
        assert_eq!(percent("1.001"), Err(ScheduleError::Percent));
        assert_eq!(percent("-1"), Err(ScheduleError::Percent));
        assert_eq!(percent(" 12.5 ").unwrap(), x("12.5"));
    }

    /// Revisão 026, B-1: com período encerrado, só o que sobra do valor-base é repartido
    /// entre os livres; o encerrado mantém percentual e valor.
    #[test]
    fn frozen_periods_keep_their_value_and_only_the_rest_is_split() {
        // Caso do relatório: 532,00 com 33,33% (encerrado, 177,32), 33,30% e 33,37%.
        let base = m("532.00");
        let p = [x("33.33"), x("33.30"), x("33.37")];
        // A repartição global daria 177,31 ao encerrado: o resto dele (0,56) perde para
        // os outros dois (0,60 e 0,84), e o banco recusaria a célula encerrada.
        assert_eq!(
            texts(&amounts(base, &p).unwrap()),
            ["177.31", "177.16", "177.53"]
        );
        let kept = [Some(x("177.32")), None, None];
        let a = amounts_kept(base, &p, &kept).unwrap();
        // Sobram 354,68 para 66,67 pontos livres: 177,1538 e 177,5261, truncados somam
        // 354,67, e o centavo vai ao maior resto (0,0061 contra 0,0038).
        assert_eq!(texts(&a), ["177.32", "177.15", "177.53"]);
        let g = Group {
            title: "01 Serviços".into(),
            base,
            percents: p.to_vec(),
            amounts: a.clone(),
            frozen: vec![true, false, false],
        };
        assert!(issues(std::slice::from_ref(&g), base).is_empty());
        // A repartição global gravada com o encerrado mantido não confere.
        let mut global = g.clone();
        global.amounts = vec![x("177.32"), x("177.16"), x("177.53")];
        assert_eq!(
            issues(&[global], base),
            [Issue::Amounts("01 Serviços".into())]
        );
        // Sem encerrado, é a repartição global de sempre.
        assert_eq!(
            amounts_kept(base, &p, &[None, None, None]).unwrap(),
            amounts(base, &p).unwrap()
        );
        // Encerrados com centavos a mais: o livre absorve a diferença inteira, mais de um
        // centavo, e ainda fecha o valor-base.
        let p4 = [x("25"), x("25"), x("25"), x("25")];
        let kept4 = [Some(x("0.26")), Some(x("0.26")), Some(x("0.26")), None];
        let a4 = amounts_kept(m("1.01"), &p4, &kept4).unwrap();
        assert_eq!(texts(&a4), ["0.26", "0.26", "0.26", "0.23"]);
        // Incompleto: a parte truncada do que sobra pelos pontos livres.
        let a5 = amounts_kept(base, &[x("33.33"), x("10"), x("0")], &kept).unwrap();
        // 354,68 × 10 / 66,67 = 53,199...
        assert_eq!(texts(&a5), ["177.32", "53.19", "0.00"]);
        // Encerrados que passam do valor-base ou de 100 pontos são recusados.
        assert_eq!(
            amounts_kept(m("1.00"), &p4, &[Some(x("2")), None, None, None]),
            Err(ScheduleError::Frozen)
        );
        assert_eq!(
            amounts_kept(
                base,
                &[x("60"), x("50"), x("0")],
                &[Some(x("1")), Some(x("1")), None]
            ),
            Err(ScheduleError::Frozen)
        );
        assert_eq!(
            amounts_kept(base, &p, &[None]),
            Err(ScheduleError::PeriodCount)
        );
        // Tudo encerrado: nada a repartir.
        assert_eq!(
            texts(
                &amounts_kept(
                    base,
                    &p,
                    &[Some(x("177.32")), Some(x("177.15")), Some(x("177.53"))]
                )
                .unwrap()
            ),
            ["177.32", "177.15", "177.53"]
        );
    }

    #[test]
    fn linear_distribution_follows_the_days_and_sums_one_hundred() {
        let ps = periods(d("2027-01-31"), d("2027-04-30"), CalendarPolicy::Civil).unwrap();
        let l = linear(&ps).unwrap();
        assert_eq!(texts(&l), ["31.46", "34.83", "33.71"]);
        let total = l
            .iter()
            .try_fold(ExactDecimal::ZERO, |a, v| a.checked_add(*v));
        assert_eq!(total.unwrap(), x("100"));
        // Com o primeiro período travado em 10%, os 90 restantes seguem os dias (31 e 30):
        // 90 × 31/61 = 45,737 e 90 × 30/61 = 44,262; o centavo vai ao maior resto.
        let r = linear_remaining(&ps, &[Some(x("10")), None, None]).unwrap();
        assert_eq!(texts(&r), ["10.00", "45.74", "44.26"]);
        assert_eq!(
            linear_remaining(&ps, &[Some(x("60")), Some(x("50")), None]),
            Err(ScheduleError::Percent)
        );
        assert_eq!(
            linear_remaining(&ps, &[Some(x("10")), Some(x("10")), Some(x("10"))]),
            Err(ScheduleError::Frozen)
        );
    }

    #[test]
    fn reprogramming_needs_reason_effective_date_and_instrument_for_a_new_term() {
        let f = Frame {
            start: d("2027-01-01"),
            valid_to: d("2027-12-31"),
            current_end: d("2027-07-01"),
            current_effective: d("2027-01-01"),
            today: d("2027-03-10"),
        };
        let ok = Reprogramming {
            reason: "Chuvas fictícias acima da média atrasaram a fundação",
            effective_from: d("2027-03-10"),
            end: d("2027-07-01"),
            instrument: false,
            memory: "",
        };
        assert_eq!(check_reprogramming(&ok, &f), Ok(()));
        let short = Reprogramming {
            reason: "curto",
            ..ok.clone()
        };
        assert_eq!(check_reprogramming(&short, &f), Err(ScheduleError::Reason));
        let past = Reprogramming {
            effective_from: d("2027-03-09"),
            ..ok.clone()
        };
        assert_eq!(
            check_reprogramming(&past, &f),
            Err(ScheduleError::EffectiveBefore)
        );
        let longer = Reprogramming {
            end: d("2027-08-01"),
            ..ok.clone()
        };
        assert_eq!(
            check_reprogramming(&longer, &f),
            Err(ScheduleError::TermChangeNeedsInstrument)
        );
        let with = Reprogramming {
            instrument: true,
            memory: "Termo fictício de ajuste: 31 dias de paralisação por chuva",
            ..longer.clone()
        };
        assert_eq!(check_reprogramming(&with, &f), Ok(()));
        let beyond = Reprogramming {
            end: d("2028-01-01"),
            ..with.clone()
        };
        assert_eq!(
            check_reprogramming(&beyond, &f),
            Err(ScheduleError::AfterValidity)
        );
        let outside = Reprogramming {
            effective_from: d("2027-07-01"),
            ..ok.clone()
        };
        assert_eq!(
            check_reprogramming(&outside, &f),
            Err(ScheduleError::EffectiveOutside)
        );
        assert!(frozen(1, d("2027-02-01"), Some(d("2027-03-10"))));
        assert!(!frozen(1, d("2027-04-01"), Some(d("2027-03-10"))));
        // O cronograma zero não tem período travado: ele é a própria proposta.
        assert!(!frozen(0, d("2027-02-01"), Some(d("2027-03-10"))));
    }

    #[test]
    fn roles_tell_original_current_and_proposal_apart() {
        assert_eq!(role(0, State::Approved, Some(0)), Role::OriginalCurrent);
        assert_eq!(role(0, State::Approved, Some(2)), Role::Original);
        assert_eq!(role(2, State::Approved, Some(2)), Role::Current);
        assert_eq!(role(1, State::Approved, Some(2)), Role::Superseded);
        assert_eq!(role(3, State::Draft, Some(2)), Role::Proposal);
        assert_eq!(role(0, State::Draft, None), Role::ZeroDraft);
        assert_eq!(role(1, State::Discarded, Some(0)), Role::Discarded);
        assert_eq!(Role::Proposal.label(), "Proposta de revisão");
        assert_eq!(State::parse("approved"), Some(State::Approved));
        assert_eq!(State::Discarded.as_str(), "discarded");
    }

    #[test]
    fn curve_milestones_and_totals_come_from_the_distribution() {
        let ps = periods(d("2027-01-01"), d("2027-04-01"), CalendarPolicy::Civil).unwrap();
        let g1 = Group {
            title: "01".into(),
            base: m("300.00"),
            percents: vec![x("50"), x("50"), x("0")],
            amounts: vec![x("150.00"), x("150.00"), x("0")],
            frozen: vec![false; 3],
        };
        let g2 = Group {
            title: "02".into(),
            base: m("100.00"),
            percents: vec![x("0"), x("0"), x("100")],
            amounts: vec![x("0"), x("0"), x("100.00")],
            frozen: vec![false; 3],
        };
        let t = totals(&[g1.clone(), g2.clone()], 3);
        assert_eq!(texts(&t), ["150.00", "150.00", "100.00"]);
        assert_eq!(
            texts(&cumulative(&t, x("400.00"))),
            ["37.50", "75.00", "100.00"]
        );
        let ms = milestones(&ps, &[g1, g2], Some(d("2027-02-15")));
        let shown: Vec<(String, &str)> = ms
            .iter()
            .map(|m| (m.on.to_string(), m.label.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("2027-01-01".into(), "Início da execução"),
                ("2027-02-15".into(), "Vigência desta reprogramação"),
                ("2027-03-01".into(), "Conclusão prevista do grupo 01"),
                ("2027-04-01".into(), "Conclusão prevista do grupo 02"),
                ("2027-04-01".into(), "Término do cronograma"),
            ]
        );
    }
}
