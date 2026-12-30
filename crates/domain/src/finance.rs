//! OP26, OP28, BR15 a BR17. Título, documento fiscal e baixa são fatos
//! distintos. Nenhum deles altera a execução reconhecida.
use crate::{
    CivilDate, EntityId,
    contracts::ContractPerspective,
    decimal::{DecimalError, ExactDecimal, Money, Percent},
    measurement_review::valid_text,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum FinanceError {
    #[error("Informe um valor positivo, em reais e centavos.")]
    Amount,
    #[error("O rateio entre obras precisa fechar 100%, sem repetir obra.")]
    Allocation,
    #[error("Informe descrição, contraparte, centro de custo e data válidos.")]
    Header,
    #[error("Escolha ao menos uma origem autorizada, sem repeti-la no mesmo título.")]
    Origins,
    #[error("O valor alocado ultrapassa o saldo disponível da origem.")]
    OriginBalance,
    #[error("Reúna no título somente origens do mesmo sentido, a pagar ou a receber.")]
    Direction,
    #[error(
        "Informe a taxa entre 0% e 100% e uma base que não ultrapasse o valor bruto do título."
    )]
    Rate,
    #[error(
        "As retenções superam o valor bruto. Ajuste a base ou registre a correção fundamentada antes de emitir o título."
    )]
    RetentionAboveGross,
    #[error("O crédito ou adiantamento não tem saldo disponível para amortizar.")]
    CreditBalance,
    #[error("A baixa ultrapassa o saldo aberto do título.")]
    SettlementAboveBalance,
    #[error("A data efetiva da baixa não pode estar no futuro.")]
    FutureSettlement,
    #[error("O extrato precisa ter até 5.000 linhas com data, identificador, descrição e valor.")]
    Statement,
    #[error("Linha {0} do extrato: {1}")]
    StatementLine(usize, &'static str),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

fn zero() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero")
}
fn hundred() -> ExactDecimal {
    "100".parse().expect("cem")
}
pub fn add(a: Money, b: Money) -> Result<Money, DecimalError> {
    Money::new(a.value().checked_add(b.value())?)
}
pub fn sub(a: Money, b: Money) -> Result<Money, DecimalError> {
    Money::new(a.value().checked_sub(b.value())?)
}
pub fn positive(value: Money) -> Result<Money, FinanceError> {
    if value.value() <= ExactDecimal::ZERO {
        return Err(FinanceError::Amount);
    }
    Ok(value)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Payable,
    Receivable,
}

impl Direction {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Payable => "payable",
            Self::Receivable => "receivable",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Payable => "A pagar",
            Self::Receivable => "A receber",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "payable" => Some(Self::Payable),
            "receivable" => Some(Self::Receivable),
            _ => None,
        }
    }
    /// Receita do contratado e despesa do contratante são perspectivas da
    /// empresa ativa, nunca duas parcelas do mesmo contrato.
    pub const fn of(perspective: ContractPerspective) -> Self {
        match perspective {
            ContractPerspective::Revenue => Self::Receivable,
            ContractPerspective::Expense => Self::Payable,
        }
    }
}

/// Natureza da origem financeira. Só serviço e reajuste dependem de medição.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
    Measurement,
    Adjustment,
    Commitment,
    Advance,
    RetentionRelease,
}

impl OriginKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Measurement => "measurement",
            Self::Adjustment => "adjustment",
            Self::Commitment => "commitment",
            Self::Advance => "advance",
            Self::RetentionRelease => "retention_release",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Measurement => "Parcela de medição liberada",
            Self::Adjustment => "Complemento de reajuste aprovado",
            Self::Commitment => "Compra ou despesa direta aprovada",
            Self::Advance => "Adiantamento autorizado",
            Self::RetentionRelease => "Retenção liberada",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Measurement,
            Self::Adjustment,
            Self::Commitment,
            Self::Advance,
            Self::RetentionRelease,
        ]
        .into_iter()
        .find(|k| k.key() == value)
    }
    /// O adiantamento é crédito a compensar e a retenção já integrou o custo
    /// da parcela original. Nenhum dos dois é novo custo da obra.
    pub const fn is_cost(self) -> bool {
        matches!(
            self,
            Self::Measurement | Self::Adjustment | Self::Commitment
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkShare {
    pub work: EntityId,
    pub percent: Percent,
}

pub fn validate_shares(shares: &[WorkShare]) -> Result<(), FinanceError> {
    let mut works = BTreeSet::new();
    let mut total = ExactDecimal::ZERO;
    for share in shares {
        if !works.insert(share.work) || share.percent.value().is_zero() {
            return Err(FinanceError::Allocation);
        }
        total = total.checked_add(share.percent.value())?;
    }
    if total != hundred() {
        return Err(FinanceError::Allocation);
    }
    Ok(())
}

/// Compra ou despesa de obra que não passa por medição.
/// Divide um valor por pesos sem perder centavos. A soma das partes é sempre
/// o valor original, porque cada parte sai do acumulado truncado.
pub fn split(
    amount: Money,
    weights: &[(EntityId, ExactDecimal)],
) -> Result<Vec<(EntityId, Money)>, FinanceError> {
    let mut total = ExactDecimal::ZERO;
    for (_, weight) in weights {
        total = total.checked_add(*weight)?;
    }
    if total <= ExactDecimal::ZERO {
        return Err(FinanceError::Allocation);
    }
    let mut weighed = ExactDecimal::ZERO;
    let mut assigned = zero();
    let mut parts = Vec::with_capacity(weights.len());
    for (work, weight) in weights {
        weighed = weighed.checked_add(*weight)?;
        let reached = Money::new(
            amount
                .value()
                .checked_mul(weighed)?
                .divide_truncated(total, 2)?,
        )?;
        parts.push((*work, sub(reached, assigned)?));
        assigned = reached;
    }
    Ok(parts)
}

/// Rateio declarado, que precisa fechar 100% entre obras distintas.
pub fn apportion(
    amount: Money,
    shares: &[WorkShare],
) -> Result<Vec<(EntityId, Money)>, FinanceError> {
    validate_shares(shares)?;
    let weights = shares
        .iter()
        .map(|s| (s.work, s.percent.value()))
        .collect::<Vec<_>>();
    split(amount, &weights)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectCommitment {
    pub description: String,
    pub party: EntityId,
    pub cost_centre: String,
    pub on: CivilDate,
    pub amount: Money,
    pub shares: Vec<WorkShare>,
    /// Contrato que já contém esta despesa. Nesse caso ela não soma ao
    /// compromisso previsto da obra.
    pub covered_by_contract: bool,
}

impl DirectCommitment {
    pub fn validate(&self, today: CivilDate) -> Result<(), FinanceError> {
        positive(self.amount)?;
        if !valid_text(&self.description, 2, 300)
            || !valid_text(&self.cost_centre, 2, 120)
            || self.on > today
        {
            return Err(FinanceError::Header);
        }
        validate_shares(&self.shares)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginAllocation {
    pub origin: EntityId,
    pub amount: Money,
}

pub fn gross_from_allocations(
    allocations: &[OriginAllocation],
    available: &BTreeMap<EntityId, (Direction, Money)>,
) -> Result<(Direction, Money), FinanceError> {
    let mut seen = BTreeSet::new();
    let mut direction = None;
    let mut gross = zero();
    for item in allocations {
        positive(item.amount)?;
        let (way, balance) = available.get(&item.origin).ok_or(FinanceError::Origins)?;
        if !seen.insert(item.origin) {
            return Err(FinanceError::Origins);
        }
        if *direction.get_or_insert(*way) != *way {
            return Err(FinanceError::Direction);
        }
        if item.amount > *balance {
            return Err(FinanceError::OriginBalance);
        }
        gross = add(gross, item.amount)?;
    }
    Ok((direction.ok_or(FinanceError::Origins)?, gross))
}

/// A ordem dos valores é a ordem de alocação da política operacional.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeductionKind {
    Tax,
    Retention,
    Credit,
    Advance,
}

impl DeductionKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Tax => "tax",
            Self::Retention => "retention",
            Self::Credit => "credit",
            Self::Advance => "advance",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tax => "Retenção tributária informada",
            Self::Retention => "Retenção contratual a liberar",
            Self::Credit => "Crédito compensado",
            Self::Advance => "Adiantamento amortizado",
        }
    }
    pub const fn consumes_source(self) -> bool {
        matches!(self, Self::Credit | Self::Advance)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeductionInput {
    Rate {
        kind: DeductionKind,
        nature: String,
        base: Money,
        rate: Percent,
    },
    Source {
        kind: DeductionKind,
        source: EntityId,
        requested: Money,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliedDeduction {
    pub kind: DeductionKind,
    pub nature: String,
    pub base: Option<Money>,
    pub rate: Option<Percent>,
    pub source: Option<EntityId>,
    pub amount: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleAmounts {
    pub gross: Money,
    pub deductions: Vec<AppliedDeduction>,
    pub net: Money,
}

/// Deduz tributos, retenção contratual, créditos e adiantamentos, nessa
/// ordem. Crédito e adiantamento param no líquido elegível e no saldo da
/// origem; o excesso continua disponível.
pub fn deduct(
    gross: Money,
    inputs: &[DeductionInput],
    balances: &BTreeMap<EntityId, (DeductionKind, Money)>,
) -> Result<TitleAmounts, FinanceError> {
    positive(gross)?;
    let kind = |input: &DeductionInput| match input {
        DeductionInput::Rate { kind, .. } | DeductionInput::Source { kind, .. } => *kind,
    };
    let mut ordered = inputs.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|input| kind(input));
    let mut net = gross;
    let mut used = BTreeSet::new();
    let mut natures = BTreeSet::new();
    let mut deductions = Vec::new();
    for input in ordered {
        let entry = match input {
            DeductionInput::Rate {
                kind,
                nature,
                base,
                rate,
            } => {
                if kind.consumes_source()
                    || !valid_text(nature, 2, 120)
                    || !natures.insert((*kind, nature.trim().to_lowercase()))
                    || base.value() <= ExactDecimal::ZERO
                    || *base > gross
                    || rate.value().is_zero()
                    || rate.value() > hundred()
                {
                    return Err(FinanceError::Rate);
                }
                let amount = Money::new(
                    base.value()
                        .checked_mul(rate.value())?
                        .divide_truncated(hundred(), 2)?,
                )?;
                if amount > net {
                    return Err(FinanceError::RetentionAboveGross);
                }
                AppliedDeduction {
                    kind: *kind,
                    nature: nature.trim().to_owned(),
                    base: Some(*base),
                    rate: Some(*rate),
                    source: None,
                    amount,
                }
            }
            DeductionInput::Source {
                kind,
                source,
                requested,
            } => {
                positive(*requested)?;
                let (stored, balance) = balances.get(source).ok_or(FinanceError::CreditBalance)?;
                if !kind.consumes_source()
                    || stored != kind
                    || !used.insert(*source)
                    || balance.value() <= ExactDecimal::ZERO
                {
                    return Err(FinanceError::CreditBalance);
                }
                AppliedDeduction {
                    kind: *kind,
                    nature: kind.label().to_owned(),
                    base: None,
                    rate: None,
                    source: Some(*source),
                    amount: (*requested).min(*balance).min(net),
                }
            }
        };
        if entry.amount.value().is_zero() {
            continue;
        }
        net = sub(net, entry.amount)?;
        deductions.push(entry);
    }
    Ok(TitleAmounts {
        gross,
        deductions,
        net,
    })
}

/// Linha de extrato. O identificador do banco impede reconhecer duas vezes o
/// mesmo evento, mesmo em outro arquivo.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatementEntry {
    pub on: CivilDate,
    pub external_id: String,
    pub description: String,
    /// Positivo para entrada e negativo para saída da conta.
    pub amount: Money,
}

/// CSV próprio, separado por ponto e vírgula: data;identificador;descrição;valor.
/// Datas em AAAA-MM-DD e valores no formato 1.234,56.
pub fn parse_statement(text: &str) -> Result<Vec<StatementEntry>, FinanceError> {
    let mut lines = text.trim_start_matches('\u{feff}').lines().enumerate();
    let header = lines.next().map(|(_, l)| l.trim().to_lowercase());
    if !matches!(
        header.as_deref(),
        Some("data;identificador;descrição;valor" | "data;identificador;descricao;valor")
    ) {
        return Err(FinanceError::Statement);
    }
    let mut ids = BTreeSet::new();
    let mut entries = Vec::new();
    for (index, line) in lines.filter(|(_, l)| !l.trim().is_empty()) {
        let number = index + 1;
        let cells = line.split(';').map(str::trim).collect::<Vec<_>>();
        let [on, id, description, amount] = cells[..] else {
            return Err(FinanceError::StatementLine(number, "use quatro colunas."));
        };
        let fail = |message| FinanceError::StatementLine(number, message);
        let on = on.parse().map_err(|_| fail("confira a data."))?;
        if !valid_text(id, 1, 120) || !valid_text(description, 1, 300) {
            return Err(fail("confira o identificador e a descrição."));
        }
        let amount = brazilian_money(amount).ok_or_else(|| fail("confira o valor."))?;
        if amount.value().is_zero() {
            return Err(fail("o valor não pode ser zero."));
        }
        if !ids.insert(id.to_owned()) {
            return Err(fail("o identificador está repetido neste arquivo."));
        }
        entries.push(StatementEntry {
            on,
            external_id: id.to_owned(),
            description: description.to_owned(),
            amount,
        });
        if entries.len() > 5_000 {
            return Err(FinanceError::Statement);
        }
    }
    if entries.is_empty() {
        return Err(FinanceError::Statement);
    }
    Ok(entries)
}

fn brazilian_money(raw: &str) -> Option<Money> {
    let (sign, body) = raw.strip_prefix('-').map_or(("", raw), |rest| ("-", rest));
    let (whole, cents) = body.split_once(',')?;
    if cents.len() != 2 || !cents.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut groups = whole.split('.');
    let first = groups.next()?;
    let rest = groups.collect::<Vec<_>>();
    if first.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || (!rest.is_empty() && (first.len() > 3 || rest.iter().any(|g| g.len() != 3)))
    {
        return None;
    }
    format!("{sign}{}.{cents}", whole.replace('.', ""))
        .parse()
        .ok()
}

/// Estágios da mesma despesa ou receita, mostrados lado a lado (OP28). Não há
/// operação que os some.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EconomicStages {
    /// Orçamento aprovado de origem.
    pub budgeted: Money,
    /// Contrato vigente, reajustes reconhecidos e compras diretas próprias.
    pub committed: Money,
    pub measured: Money,
    pub invoiced: Money,
    pub settled: Money,
    pub open: Money,
    pub overdue: Money,
    pub retained: Money,
}

impl EconomicStages {
    pub fn empty() -> Self {
        Self {
            budgeted: zero(),
            committed: zero(),
            measured: zero(),
            invoiced: zero(),
            settled: zero(),
            open: zero(),
            overdue: zero(),
            retained: zero(),
        }
    }

    /// Consolida obras na carteira, estágio por estágio.
    pub fn combine(self, other: Self) -> Result<Self, DecimalError> {
        Ok(Self {
            budgeted: add(self.budgeted, other.budgeted)?,
            committed: add(self.committed, other.committed)?,
            measured: add(self.measured, other.measured)?,
            invoiced: add(self.invoiced, other.invoiced)?,
            settled: add(self.settled, other.settled)?,
            open: add(self.open, other.open)?,
            overdue: add(self.overdue, other.overdue)?,
            retained: add(self.retained, other.retained)?,
        })
    }

    /// Previsão de término: compromisso assumido mais o que ainda será
    /// contratado. Medição, fatura e caixa não entram como novas parcelas.
    pub fn final_forecast(&self, uncontracted: Money) -> Result<Money, DecimalError> {
        add(self.committed, uncontracted)
    }

    pub fn deviation(&self, uncontracted: Money) -> Result<Money, DecimalError> {
        sub(self.final_forecast(uncontracted)?, self.budgeted)
    }
}

#[cfg(test)]
mod tests;
