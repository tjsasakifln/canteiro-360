//! Orçamentos, variações e estrutura de serviços (issue 18; ORC06, ORC11, ORC12, ORC15,
//! ORC19; decisão 0016, pendente de confirmação).
//!
//! Regras puras, usadas pelo servidor (que sempre recalcula) e pelo navegador (só para a
//! prévia):
//! - total da linha: `truncar2(quantidade × PU)` (`C360-ORCAMENTO-1`), somas exatas sem
//!   novo arredondamento; o total da revisão é a soma dos grupos;
//! - estrutura fixa grupo > etapa > subetapa, sem ciclo, grupo com grupo de serviço;
//! - cronograma com períodos de 30 dias por padrão (`DIAS_FIXOS_SICOP`), calendário civil
//!   só com justificativa; linearização por maiores restos com peso igual aos dias de cada
//!   período e desempate por posição, independente da ordem de entrada;
//! - colagem de linhas no formato brasileiro, sem converter valor inválido em zero.
use crate::CivilDate;
use crate::calendar::{self, Cadence, CalendarPeriod, CalendarPolicy};
use crate::decimal::{
    AllocationWeight, DecimalError, ExactDecimal, Money, Quantity, UnitPrice, allocate_money,
    allocate_percentages,
};
use crate::units::MeasureUnit;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// Política dos totais e do cronograma do orçamento.
pub const BUDGET_POLICY: &str = "C360-ORCAMENTO-1";
/// Prazo máximo do cronograma, em dias (122 períodos de 30 dias).
pub const MAX_DURATION_DAYS: u32 = 3_660;
/// Linhas por colagem.
pub const MAX_PASTE_ROWS: usize = 500;
/// Itens ativos por revisão.
pub const MAX_ITEMS: usize = 10_000;
/// Grupos, etapas e subetapas ativos por revisão.
pub const MAX_NODES: usize = 2_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BudgetError {
    MoveIntoSelf,
    MoveIntoDescendant,
    InvalidLevel,
    ServiceGroupRequired,
    UnknownNode,
    ItemInGroup,
    Overflow,
    InvalidDuration,
    CivilReasonRequired,
    Calendar,
    PercentRange,
    PercentScale,
    NoPeriods,
    TooManyRows,
    TooManyItems,
    TooManyNodes,
    Paste(Vec<PasteProblem>),
}

impl fmt::Display for BudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MoveIntoSelf => {
                f.write_str("Não é possível mover um grupo ou etapa para dentro de si mesmo.")
            }
            Self::MoveIntoDescendant => f.write_str(
                "Não é possível mover um grupo ou etapa para dentro de uma etapa que está abaixo dele.",
            ),
            Self::InvalidLevel => f.write_str(
                "Etapas ficam dentro de grupos e subetapas dentro de etapas. Grupos não ficam dentro de outro nível.",
            ),
            Self::ServiceGroupRequired => f.write_str("Escolha o grupo de serviço para criar o grupo."),
            Self::UnknownNode => f.write_str(
                "O grupo ou etapa escolhido não está nesta revisão. Atualize a planilha e escolha de novo.",
            ),
            Self::ItemInGroup => f.write_str(
                "Serviços ficam em etapa ou subetapa. Escolha ou crie uma etapa dentro do grupo.",
            ),
            Self::Overflow => f.write_str(
                "O valor ultrapassa o limite de cálculo do orçamento. Confira quantidade e preço.",
            ),
            Self::InvalidDuration => f.write_str("O prazo deve ficar entre 1 e 3.660 dias."),
            Self::CivilReasonRequired => f.write_str(
                "Explique, com 20 a 500 caracteres, por que o cronograma usará meses do calendário civil em vez de períodos de 30 dias.",
            ),
            Self::Calendar => f.write_str("Confira a data de início e o prazo do cronograma."),
            Self::PercentRange => f.write_str("Cada percentual deve ficar entre 0% e 100%."),
            Self::PercentScale => f.write_str("Use no máximo duas casas decimais nos percentuais."),
            Self::NoPeriods => f.write_str("Defina início e prazo do cronograma antes de distribuir percentuais."),
            Self::TooManyRows => f.write_str("Cole no máximo 500 linhas por vez."),
            Self::TooManyItems => f.write_str("A revisão chegou ao limite de 10.000 serviços."),
            Self::TooManyNodes => {
                f.write_str("A revisão chegou ao limite de 2.000 grupos, etapas e subetapas.")
            }
            Self::Paste(problems) => {
                f.write_str("Nenhuma linha foi incluída. ")?;
                let shown: Vec<String> = problems.iter().take(5).map(|p| p.to_string()).collect();
                f.write_str(&shown.join(" "))?;
                if problems.len() > 5 {
                    write!(f, " E outros {} problemas.", problems.len() - 5)?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for BudgetError {}

impl From<DecimalError> for BudgetError {
    fn from(_: DecimalError) -> Self {
        Self::Overflow
    }
}

macro_rules! text_enum {
    ($name:ident { $($variant:ident => $code:literal, $label:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $code),+ } }
            pub fn label(self) -> &'static str { match self { $(Self::$variant => $label),+ } }
            pub fn parse(value: &str) -> Option<Self> {
                match value { $($code => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

text_enum!(BudgetNature {
    Work => "work", "Obra",
    Project => "project", "Projeto",
    Maintenance => "maintenance", "Manutenção",
    Services => "services", "Serviços",
});

text_enum!(NodeKind {
    Group => "group", "Grupo",
    Stage => "stage", "Etapa",
    Substage => "substage", "Subetapa",
});

text_enum!(RevisionState {
    InReview => "in_review", "Em conferência",
    Finalized => "finalized", "Finalizada",
    Approved => "approved", "Aprovada",
});

text_enum!(ItemOrigin {
    Manual => "manual", "Digitado",
    Catalog => "catalog", "Catálogo",
    Composition => "composition", "Composição",
    Copy => "copy", "Copiado de orçamento",
});

impl RevisionState {
    /// Só a revisão em conferência e ainda não vinculada a contrato muda.
    pub fn editable(self, contract_linked: bool) -> bool {
        self == Self::InReview && !contract_linked
    }
}

impl NodeKind {
    /// Nível que pode conter este: grupo na raiz, etapa em grupo, subetapa em etapa.
    pub fn parent_kind(self) -> Option<Self> {
        match self {
            Self::Group => None,
            Self::Stage => Some(Self::Group),
            Self::Substage => Some(Self::Stage),
        }
    }
}

/// Nó da estrutura (grupo, etapa ou subetapa) ativo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub parent: Option<String>,
    pub position: u32,
}

/// Serviço ativo da planilha.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    pub id: String,
    pub node: String,
    pub position: u32,
    pub quantity: Quantity,
    pub unit_price: UnitPrice,
}

/// Total da linha: `truncar2(quantidade × PU)`.
pub fn line_total(quantity: Quantity, unit_price: UnitPrice) -> Result<Money, BudgetError> {
    let product = quantity.value().checked_mul(unit_price.value())?;
    Ok(Money::new(product.truncate(2)?)?)
}

/// Confere o nível pedido para o pai informado.
pub fn check_level(kind: NodeKind, parent: Option<NodeKind>) -> Result<(), BudgetError> {
    if kind.parent_kind() == parent {
        Ok(())
    } else {
        Err(BudgetError::InvalidLevel)
    }
}

fn index(nodes: &[Node]) -> BTreeMap<&str, &Node> {
    nodes.iter().map(|n| (n.id.as_str(), n)).collect()
}

/// Mover um nó para outro pai: recusa mover para si, para um descendente e para um nível
/// incompatível (etapa só em grupo, subetapa só em etapa, grupo só na raiz).
pub fn check_move(nodes: &[Node], node: &str, new_parent: Option<&str>) -> Result<(), BudgetError> {
    let by_id = index(nodes);
    let moved = by_id.get(node).ok_or(BudgetError::UnknownNode)?;
    if new_parent == Some(node) {
        return Err(BudgetError::MoveIntoSelf);
    }
    let parent_kind = match new_parent {
        None => None,
        Some(p) => {
            let target = by_id.get(p).ok_or(BudgetError::UnknownNode)?;
            // Sobe a partir do destino: se encontrar o nó movido, é descendente.
            let mut cursor = Some(*target);
            let mut steps = 0;
            while let Some(c) = cursor {
                if c.id == node {
                    return Err(BudgetError::MoveIntoDescendant);
                }
                steps += 1;
                if steps > 3 {
                    break;
                }
                cursor = c.parent.as_deref().and_then(|x| by_id.get(x).copied());
            }
            Some(target.kind)
        }
    };
    check_level(moved.kind, parent_kind)
}

/// Serviço fica em etapa ou subetapa, nunca direto no grupo (decisão 0016, O8).
pub fn check_item_level(kind: NodeKind) -> Result<(), BudgetError> {
    if kind == NodeKind::Group {
        Err(BudgetError::ItemInGroup)
    } else {
        Ok(())
    }
}

/// Numeração exibida (1, 1.2, 1.2.3), derivada da posição; não é identidade. Dentro de
/// cada nível, os serviços vêm primeiro e os níveis abaixo continuam a mesma sequência
/// (revisão 018, I3): uma etapa com dois serviços e uma subetapa numera 1.1.1, 1.1.2 e
/// 1.1.3, na ordem em que a planilha mostra as linhas. Nenhum número se repete.
pub fn numbering(nodes: &[Node], items: &[Item]) -> BTreeMap<String, String> {
    let mut children: BTreeMap<Option<&str>, Vec<&Node>> = BTreeMap::new();
    for n in nodes {
        children.entry(n.parent.as_deref()).or_default().push(n);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    }
    let mut services: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for i in items {
        services.entry(i.node.as_str()).or_default().push(i);
    }
    for list in services.values_mut() {
        list.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    }
    let mut out = BTreeMap::new();
    let mut stack: Vec<(Option<&str>, String)> = vec![(None, String::new())];
    while let Some((parent, prefix)) = stack.pop() {
        let join = |k: usize| {
            if prefix.is_empty() {
                format!("{k}")
            } else {
                format!("{prefix}.{k}")
            }
        };
        let mut next = 1;
        if let Some(list) = parent.and_then(|p| services.get(p)) {
            for i in list {
                out.insert(i.id.clone(), join(next));
                next += 1;
            }
        }
        if let Some(list) = children.get(&parent) {
            for n in list {
                let number = join(next);
                next += 1;
                out.insert(n.id.clone(), number.clone());
                stack.push((Some(n.id.as_str()), number));
            }
        }
    }
    out
}

/// Totais da revisão.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Totals {
    /// Total de cada nó (inclui os nós abaixo dele).
    pub by_node: BTreeMap<String, ExactDecimal>,
    /// Total de cada grupo.
    pub by_group: BTreeMap<String, ExactDecimal>,
    /// Soma de todas as linhas ativas.
    pub revision_total: ExactDecimal,
    /// A soma dos grupos é igual à soma das linhas.
    pub reconciled: bool,
    /// Linhas cujo nó não está na estrutura ativa (não deveria ocorrer).
    pub orphans: usize,
}

fn group_of<'a>(by_id: &BTreeMap<&'a str, &'a Node>, node: &'a str) -> Option<&'a str> {
    let mut cursor = by_id.get(node).copied();
    for _ in 0..4 {
        let c = cursor?;
        if c.kind == NodeKind::Group {
            return Some(c.id.as_str());
        }
        cursor = c.parent.as_deref().and_then(|p| by_id.get(p).copied());
    }
    None
}

/// Soma as linhas uma vez, sem novo arredondamento.
pub fn totals(nodes: &[Node], items: &[Item]) -> Result<Totals, BudgetError> {
    let by_id = index(nodes);
    let mut by_node: BTreeMap<String, ExactDecimal> = nodes
        .iter()
        .map(|n| (n.id.clone(), ExactDecimal::ZERO))
        .collect();
    let mut by_group: BTreeMap<String, ExactDecimal> = nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Group)
        .map(|n| (n.id.clone(), ExactDecimal::ZERO))
        .collect();
    let mut revision_total = ExactDecimal::ZERO;
    let mut orphans = 0;
    for item in items {
        let value = line_total(item.quantity, item.unit_price)?.value();
        revision_total = revision_total.checked_add(value)?;
        let Some(group) = group_of(&by_id, &item.node) else {
            orphans += 1;
            continue;
        };
        let g = by_group.get_mut(group).ok_or(BudgetError::UnknownNode)?;
        *g = g.checked_add(value)?;
        let mut cursor = by_id.get(item.node.as_str()).copied();
        for _ in 0..4 {
            let Some(c) = cursor else { break };
            let total = by_node.get_mut(&c.id).ok_or(BudgetError::UnknownNode)?;
            *total = total.checked_add(value)?;
            cursor = c.parent.as_deref().and_then(|p| by_id.get(p).copied());
        }
    }
    let groups = by_group
        .values()
        .try_fold(ExactDecimal::ZERO, |acc, v| acc.checked_add(*v))?;
    Ok(Totals {
        by_node,
        by_group,
        revision_total,
        reconciled: groups == revision_total && orphans == 0,
        orphans,
    })
}

// --- Cronograma -------------------------------------------------------------------------

/// Calendário do cronograma.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SchedulePolicy {
    /// Períodos de 30 dias (padrão).
    #[serde(rename = "DIAS_FIXOS_SICOP")]
    FixedDays,
    /// Meses do calendário civil, adaptação que exige justificativa.
    #[serde(rename = "CALENDARIO_CIVIL")]
    Civil,
}

impl SchedulePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FixedDays => "DIAS_FIXOS_SICOP",
            Self::Civil => "CALENDARIO_CIVIL",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "DIAS_FIXOS_SICOP" => Some(Self::FixedDays),
            "CALENDARIO_CIVIL" => Some(Self::Civil),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::FixedDays => "Períodos de 30 dias",
            Self::Civil => "Meses do calendário civil (adaptação registrada)",
        }
    }
    fn calendar(self) -> CalendarPolicy {
        match self {
            Self::FixedDays => CalendarPolicy::FixedDays,
            Self::Civil => CalendarPolicy::Civil,
        }
    }
}

/// Início, prazo e calendário do cronograma.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduleSpec {
    pub start: CivilDate,
    pub duration_days: u32,
    pub policy: SchedulePolicy,
    pub civil_reason: Option<String>,
}

/// Períodos do cronograma: término exclusivo = início + prazo; cadência mensal.
pub fn periods(spec: &ScheduleSpec) -> Result<Vec<CalendarPeriod>, BudgetError> {
    if !(1..=MAX_DURATION_DAYS).contains(&spec.duration_days) {
        return Err(BudgetError::InvalidDuration);
    }
    if spec.policy == SchedulePolicy::Civil {
        let reason = spec.civil_reason.as_deref().map(str::trim).unwrap_or("");
        let size = reason.chars().count();
        if !(20..=500).contains(&size) || reason.chars().any(char::is_control) {
            return Err(BudgetError::CivilReasonRequired);
        }
    }
    let end = calendar::execution_end(spec.start, spec.duration_days)
        .map_err(|_| BudgetError::Calendar)?;
    calendar::schedule(spec.start, end, spec.policy.calendar(), Cadence::Monthly)
        .map_err(|_| BudgetError::Calendar)
}

/// Período do cronograma com identidade estável.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PeriodRef {
    pub id: String,
    pub position: u32,
    pub days: u32,
}

/// Linearização: 100% distribuído pelos dias de cada período, por maiores restos, com
/// desempate por posição e identificador. A ordem de entrada não muda o resultado.
pub fn linearize(periods: &[PeriodRef]) -> Result<Vec<(String, ExactDecimal)>, BudgetError> {
    if periods.is_empty() {
        return Err(BudgetError::NoPeriods);
    }
    let weights = periods
        .iter()
        .map(|p| {
            Ok(AllocationWeight {
                id: p.id.clone(),
                position: p.position,
                weight: ExactDecimal::from_str(&p.days.to_string())?,
            })
        })
        .collect::<Result<Vec<_>, DecimalError>>()?;
    let allocation = allocate_percentages(&weights)?;
    Ok(allocation
        .parts
        .into_iter()
        .map(|p| (p.id, p.value))
        .collect())
}

/// Fechamento dos percentuais de um grupo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Closure {
    /// Nenhum percentual informado.
    Empty,
    Closed,
    /// Falta para 100%.
    Missing(ExactDecimal),
    /// Passa de 100%.
    Exceeds(ExactDecimal),
}

impl Closure {
    pub fn text(&self) -> String {
        match self {
            Self::Empty => "Sem distribuição".into(),
            Self::Closed => "Fecha 100%".into(),
            Self::Missing(v) => format!("Faltam {} pontos", crate::portfolio::display(*v)),
            Self::Exceeds(v) => format!("Passa {} pontos de 100%", crate::portfolio::display(*v)),
        }
    }
}

pub fn hundred() -> ExactDecimal {
    ExactDecimal::from_str("100").unwrap_or(ExactDecimal::ZERO)
}

/// Percentual da célula: 0 a 100, até 2 casas.
pub fn percent(value: ExactDecimal) -> Result<ExactDecimal, BudgetError> {
    if value.is_negative() || value > hundred() {
        return Err(BudgetError::PercentRange);
    }
    if value.truncate(2)? != value {
        return Err(BudgetError::PercentScale);
    }
    Ok(value)
}

pub fn closure(percents: &[ExactDecimal]) -> Result<Closure, BudgetError> {
    if percents.is_empty() || percents.iter().all(|p| p.is_zero()) {
        return Ok(Closure::Empty);
    }
    let sum = percents
        .iter()
        .try_fold(ExactDecimal::ZERO, |acc, v| acc.checked_add(*v))?;
    let h = hundred();
    Ok(if sum == h {
        Closure::Closed
    } else if sum < h {
        Closure::Missing(h.checked_sub(sum)?)
    } else {
        Closure::Exceeds(sum.checked_sub(h)?)
    })
}

/// Valor de cada período de um grupo: o total do grupo distribuído pelos percentuais por
/// maiores restos, fechando exatamente o total. Sem distribuição, nenhum valor.
pub fn period_values(
    group_total: Money,
    cells: &[(PeriodRef, ExactDecimal)],
) -> Result<Vec<(String, ExactDecimal)>, BudgetError> {
    if cells.iter().all(|(_, p)| p.is_zero()) {
        return Ok(vec![]);
    }
    let weights: Vec<AllocationWeight> = cells
        .iter()
        .map(|(p, pct)| AllocationWeight {
            id: p.id.clone(),
            position: p.position,
            weight: *pct,
        })
        .collect();
    Ok(allocate_money(group_total, &weights)?
        .parts
        .into_iter()
        .map(|p| (p.id, p.value))
        .collect())
}

// --- Colagem de linhas ------------------------------------------------------------------

/// Problema em uma célula colada.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PasteProblem {
    pub line: usize,
    pub column: &'static str,
    pub reason: String,
}

impl fmt::Display for PasteProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Linha {}, {}: {}", self.line, self.column, self.reason)
    }
}

/// Linha colada e conferida.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PastedRow {
    pub code: String,
    pub description: String,
    pub unit: MeasureUnit,
    pub quantity: Quantity,
    pub unit_price: UnitPrice,
}

/// Número no formato brasileiro: vírgula decimal e ponto de milhar opcional em grupos de
/// três (`1.234,56`, `1234,56`, `1234`). Ponto sem vírgula é ambíguo e é recusado quando
/// pode ser milhar (`1.234`), para não trocar mil por um.
pub fn parse_br(value: &str) -> Result<ExactDecimal, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("vazio".into());
    }
    if value.starts_with('-') {
        return Err("valor negativo".into());
    }
    let (integer, fraction) = match value.split_once(',') {
        Some((i, f)) => (i, Some(f)),
        None => (value, None),
    };
    if fraction.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())) {
        return Err("número inválido".into());
    }
    let digits = if integer.contains('.') {
        if fraction.is_none() {
            return Err("ponto sem vírgula é ambíguo: use 1.234,00 ou 1234".into());
        }
        let groups: Vec<&str> = integer.split('.').collect();
        let first_ok = (1..=3).contains(&groups[0].len());
        if !first_ok || groups[1..].iter().any(|g| g.len() != 3) {
            return Err("separador de milhar fora do lugar".into());
        }
        groups.concat()
    } else {
        integer.to_owned()
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("número inválido".into());
    }
    let text = match fraction {
        Some(f) => format!("{digits}.{f}"),
        None => digits,
    };
    ExactDecimal::from_str(&text).map_err(|_| "número inválido".into())
}

/// Linhas coladas da área de transferência, separadas por tabulação: código, descrição,
/// unidade, quantidade e PU. Qualquer problema recusa a colagem inteira.
pub fn parse_pasted_rows(text: &str) -> Result<Vec<PastedRow>, BudgetError> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.len() > MAX_PASTE_ROWS {
        return Err(BudgetError::TooManyRows);
    }
    let mut rows = vec![];
    let mut problems = vec![];
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        let cells: Vec<&str> = line.split('\t').map(str::trim).collect();
        if cells.len() != 5 {
            problems.push(PasteProblem {
                line: n,
                column: "linha",
                reason: format!(
                    "esperadas 5 colunas (código, descrição, unidade, quantidade e preço unitário), encontradas {}",
                    cells.len()
                ),
            });
            continue;
        }
        let mut bad = |column: &'static str, reason: String| {
            problems.push(PasteProblem {
                line: n,
                column,
                reason,
            })
        };
        let code = cells[0];
        if code.is_empty() || code.chars().count() > 40 || code.chars().any(char::is_control) {
            bad("código", "informe de 1 a 40 caracteres".into());
        }
        let description = cells[1];
        let size = description.chars().count();
        if !(2..=500).contains(&size) || description.chars().any(char::is_control) {
            bad("descrição", "informe de 2 a 500 caracteres".into());
        }
        let unit = crate::catalog::file_unit(cells[2]);
        if unit.is_none() {
            bad(
                "unidade",
                format!("unidade \"{}\" não reconhecida", cells[2]),
            );
        }
        let quantity = parse_br(cells[3]).and_then(|v| {
            if v.scale() > 6 {
                Err("mais de 6 casas decimais".into())
            } else {
                Quantity::new(v).map_err(|_| "quantidade fora do limite".into())
            }
        });
        if let Err(reason) = &quantity {
            bad("quantidade", reason.clone());
        }
        let price = parse_br(cells[4]).and_then(|v| {
            if v.scale() > 6 {
                Err("mais de 6 casas decimais".into())
            } else {
                UnitPrice::new(v).map_err(|_| "preço fora do limite".into())
            }
        });
        if let Err(reason) = &price {
            bad("preço unitário", reason.clone());
        }
        if let (Some(unit), Ok(quantity), Ok(unit_price)) = (unit, quantity, price) {
            if line_total(quantity, unit_price).is_err() {
                bad(
                    "preço unitário",
                    "o total da linha ultrapassa o limite".into(),
                );
            } else {
                rows.push(PastedRow {
                    code: code.to_owned(),
                    description: description.to_owned(),
                    unit,
                    quantity,
                    unit_price,
                });
            }
        }
    }
    if problems.is_empty() {
        Ok(rows)
    } else {
        Err(BudgetError::Paste(problems))
    }
}

/// Identificadores distintos, para conferir seleção sem repetição.
pub fn distinct(ids: &[String]) -> bool {
    ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}
