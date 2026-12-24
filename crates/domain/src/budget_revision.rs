//! Revisões, cópia, duplicação e atualização de preços do orçamento (issue 20; ORC07,
//! ORC21, ORC22; decisão 0018, pendente de confirmação).
//!
//! Regras puras da política `C360-ATUALIZACAO-1`, usadas pelo servidor, que sempre
//! recalcula; o banco repete as mesmas contas na gravação:
//! - duplicar mantém o preço de cada linha; copiar com atualização usa o preço da edição de
//!   referência escolhida quando ela tem o mesmo código na mesma unidade, e mantém o preço
//!   (com o motivo) quando não tem;
//! - fator informado de 0 (exclusive) a 10, até 10 casas; fator por índice =
//!   `arredondar10(índice da competência ÷ índice-base)`, empate afastando de zero;
//! - preço novo = `arredondar6(preço × fator)`, empate afastando de zero, uma só vez;
//!   total da linha = `truncar2(quantidade × preço novo)`; somas exatas.
use crate::budget::{BudgetError, line_total};
use crate::decimal::{ExactDecimal, Factor, IndexValue, Money, Quantity, UnitPrice};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Política das contas de atualização de preço.
pub const PRICE_UPDATE_POLICY: &str = "C360-ATUALIZACAO-1";
/// Maior fator aceito (decisão 0018, R5): limite do produto, não legal.
pub const MAX_FACTOR: u32 = 10;

/// Como a nova revisão trata os preços da revisão de origem.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionMode {
    /// Duplicar mantendo preços.
    Duplicate,
    /// Criar revisão com preços atualizados pela edição de referência escolhida.
    Update,
}

impl RevisionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate",
            Self::Update => "update",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "duplicate" => Some(Self::Duplicate),
            "update" => Some(Self::Update),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Duplicate => "Duplicada mantendo preços",
            Self::Update => "Criada com preços atualizados",
        }
    }
}

/// Base da atualização de preços em revisão em preparação.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceBasis {
    Factor,
    Index,
}

impl PriceBasis {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Factor => "factor",
            Self::Index => "index",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "factor" => Some(Self::Factor),
            "index" => Some(Self::Index),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Factor => "Fator informado",
            Self::Index => "Índice informado",
        }
    }
}

/// Alcance da atualização: os serviços marcados ou, por escolha explícita, todos.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceScope {
    Selection,
    All,
}

impl PriceScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Selection => "selection",
            Self::All => "all",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "selection" => Some(Self::Selection),
            "all" => Some(Self::All),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Selection => "Serviços marcados",
            Self::All => "Todos os serviços da revisão",
        }
    }
}

/// Recusas próprias da atualização de preços.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PriceUpdateError {
    FactorRange,
    FactorScale,
    IndexRange,
    Overflow,
}

impl fmt::Display for PriceUpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::FactorRange => {
                "O fator deve ser maior que 0 e no máximo 10. Exemplo: 1,10 aumenta 10%."
            }
            Self::FactorScale => "Use no máximo 10 casas decimais no fator.",
            Self::IndexRange => {
                "Os índices devem ser maiores que zero, com até 10 casas, e o fator resultante deve ficar entre 0 e 10."
            }
            Self::Overflow => {
                "O preço atualizado passaria do limite aceito. Confira o fator e o preço dos serviços."
            }
        })
    }
}

impl std::error::Error for PriceUpdateError {}

impl From<BudgetError> for PriceUpdateError {
    fn from(_: BudgetError) -> Self {
        Self::Overflow
    }
}

fn in_range(factor: ExactDecimal) -> bool {
    let Ok(maximum) = ExactDecimal::from_str(&MAX_FACTOR.to_string()) else {
        return false;
    };
    !factor.is_zero() && !factor.is_negative() && factor <= maximum
}

/// Fator informado: maior que zero, no máximo 10, até 10 casas.
pub fn informed_factor(value: ExactDecimal) -> Result<Factor, PriceUpdateError> {
    if value.scale() > 10 {
        return Err(PriceUpdateError::FactorScale);
    }
    if !in_range(value) {
        return Err(PriceUpdateError::FactorRange);
    }
    Factor::new(value).map_err(|_| PriceUpdateError::FactorRange)
}

/// Fator por índice: `arredondar10(atual ÷ base)`, com o resultado na faixa do fator.
pub fn index_factor(base: ExactDecimal, current: ExactDecimal) -> Result<Factor, PriceUpdateError> {
    let base = IndexValue::new(base).map_err(|_| PriceUpdateError::IndexRange)?;
    let current = IndexValue::new(current).map_err(|_| PriceUpdateError::IndexRange)?;
    let factor = current
        .value()
        .divide_rounded(base.value(), 10)
        .map_err(|_| PriceUpdateError::IndexRange)?;
    if !in_range(factor) {
        return Err(PriceUpdateError::IndexRange);
    }
    Factor::new(factor).map_err(|_| PriceUpdateError::IndexRange)
}

/// Preço novo: `arredondar6(preço × fator)`, empate afastando de zero, dentro do limite
/// do preço unitário.
pub fn updated_price(price: UnitPrice, factor: Factor) -> Result<UnitPrice, PriceUpdateError> {
    let value = price
        .value()
        .checked_mul_rounded(factor.value(), 6)
        .map_err(|_| PriceUpdateError::Overflow)?;
    UnitPrice::new(value).map_err(|_| PriceUpdateError::Overflow)
}

/// Antes e depois de uma linha.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PriceChange {
    pub price_before: UnitPrice,
    pub price_after: UnitPrice,
    pub total_before: Money,
    pub total_after: Money,
}

impl PriceChange {
    pub fn changed(&self) -> bool {
        self.price_before != self.price_after
    }
    /// Diferença do total da linha (depois menos antes).
    pub fn difference(&self) -> Result<ExactDecimal, PriceUpdateError> {
        self.total_after
            .value()
            .checked_sub(self.total_before.value())
            .map_err(|_| PriceUpdateError::Overflow)
    }
}

fn change(
    quantity: Quantity,
    before: UnitPrice,
    after: UnitPrice,
) -> Result<PriceChange, PriceUpdateError> {
    Ok(PriceChange {
        price_before: before,
        price_after: after,
        total_before: line_total(quantity, before)?,
        total_after: line_total(quantity, after)?,
    })
}

/// Aplica o fator a uma linha.
pub fn factor_change(
    quantity: Quantity,
    price: UnitPrice,
    factor: Factor,
) -> Result<PriceChange, PriceUpdateError> {
    change(quantity, price, updated_price(price, factor)?)
}

/// O que a edição de referência tem para o código da linha.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogMatch<'a> {
    /// O código não está na edição (ou está com problema).
    Missing,
    /// O código está na edição, com o preço e a unidade informados.
    Found { unit: &'a str, price: UnitPrice },
}

/// Resultado de copiar uma linha.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopyOutcome {
    /// Mantido por duplicação.
    Kept,
    /// Atualizado pela edição de referência.
    Updated,
    /// Mantido: a edição não tem o código.
    NotInEdition,
    /// Mantido: a edição tem o código em outra unidade; preço não é convertido.
    OtherUnit,
}

impl CopyOutcome {
    pub fn note(self) -> &'static str {
        match self {
            Self::Kept => "Preço mantido",
            Self::Updated => "Preço da edição de referência",
            Self::NotInEdition => "Preço mantido: o código não está na edição escolhida",
            Self::OtherUnit => {
                "Preço mantido: a edição tem o código em outra unidade e o preço não é convertido"
            }
        }
    }
}

/// Preço da linha na nova revisão (ORC07).
pub fn copied_price(
    mode: RevisionMode,
    unit: &str,
    quantity: Quantity,
    price: UnitPrice,
    catalog: CatalogMatch<'_>,
) -> Result<(PriceChange, CopyOutcome), PriceUpdateError> {
    let (after, outcome) = match (mode, catalog) {
        (RevisionMode::Duplicate, _) => (price, CopyOutcome::Kept),
        (RevisionMode::Update, CatalogMatch::Missing) => (price, CopyOutcome::NotInEdition),
        (RevisionMode::Update, CatalogMatch::Found { unit: u, price: p }) if u == unit => {
            (p, CopyOutcome::Updated)
        }
        (RevisionMode::Update, CatalogMatch::Found { .. }) => (price, CopyOutcome::OtherUnit),
    };
    Ok((change(quantity, price, after)?, outcome))
}

/// Soma exata dos totais antes e depois.
pub fn sum_changes(changes: &[PriceChange]) -> Result<(Money, Money), PriceUpdateError> {
    let mut before = ExactDecimal::ZERO;
    let mut after = ExactDecimal::ZERO;
    for c in changes {
        before = before
            .checked_add(c.total_before.value())
            .map_err(|_| PriceUpdateError::Overflow)?;
        after = after
            .checked_add(c.total_after.value())
            .map_err(|_| PriceUpdateError::Overflow)?;
    }
    Ok((
        Money::new(before).map_err(|_| PriceUpdateError::Overflow)?,
        Money::new(after).map_err(|_| PriceUpdateError::Overflow)?,
    ))
}

/// Competência no formato `MM/AAAA` (ou `AAAA-MM`), devolvida como `(ano, mês)`.
pub fn parse_month(value: &str) -> Option<(i32, u32)> {
    let value = value.trim();
    let (year, month) = if let Some((m, y)) = value.split_once('/') {
        (y, m)
    } else {
        value.split_once('-')?
    };
    if year.len() != 4
        || !(1..=2).contains(&month.len())
        || !year.bytes().all(|b| b.is_ascii_digit())
        || !month.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year: i32 = year.parse().ok()?;
    let month: u32 = month.parse().ok()?;
    ((1900..=2200).contains(&year) && (1..=12).contains(&month)).then_some((year, month))
}
