//! Cotações privadas e seleção de fornecedores (issue 22; ORC23; decisão 0020).
//!
//! Regras puras, sem consulta nem relógio implícito:
//! - toda proposta tem uma linha por item da solicitação, com os mesmos identificadores;
//!   item não informado vira "não cotado" pelo próprio cálculo, nunca some (ORC23);
//! - total da linha `trunc(Q × PU, 2)`, o mesmo do orçamento (`C360-ORCAMENTO-1`);
//! - proposta com item não cotado ou excluído e sem equalização fica fora da classificação
//!   por menor total, com alerta; equalizar é sempre um ato explícito com método escolhido
//!   (maior valor cotado pelos demais, preço interno ou valor informado com motivo);
//! - a classificação ordena só pelo total equalizado, mostra empates e nunca escolhe: não
//!   há nota nem peso subjetivo;
//! - a escolha exige motivos; escolher proposta que não é a de menor total, ou seguir com
//!   uma única proposta válida, exige justificativa própria.
use crate::CivilDate;
use crate::budget::line_total;
use crate::decimal::{Money, Quantity, UnitPrice};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Versão das regras gravada na auditoria.
pub const RULESET: &str = "C360-COTACAO-1";
/// Limites da solicitação (decisão 0020, C13).
pub const MAX_ITEMS: usize = 2000;
pub const MAX_INVITATIONS: usize = 30;
pub const MAX_ROUNDS: i32 = 10;
pub const MAX_DOCUMENTS: usize = 20;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum RequestState {
    Draft,
    Open,
    Closed,
    Superseded,
    Cancelled,
}

impl RequestState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Superseded => "superseded",
            Self::Cancelled => "cancelled",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Draft,
            Self::Open,
            Self::Closed,
            Self::Superseded,
            Self::Cancelled,
        ]
        .into_iter()
        .find(|s| s.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Em preparação",
            Self::Open => "Recebendo propostas",
            Self::Closed => "Em análise",
            Self::Superseded => "Substituída por nova rodada",
            Self::Cancelled => "Cancelada",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum LineStatus {
    Quoted,
    Omitted,
    Excluded,
}

impl LineStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quoted => "quoted",
            Self::Omitted => "omitted",
            Self::Excluded => "excluded",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Quoted, Self::Omitted, Self::Excluded]
            .into_iter()
            .find(|s| s.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quoted => "Cotado",
            Self::Omitted => "Não cotou",
            Self::Excluded => "Excluiu",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum EqualizationMethod {
    /// Maior total da linha entre as demais propostas vigentes que cotaram o item.
    HighestQuoted,
    /// `trunc(Q × PU interno, 2)`.
    InternalPrice,
    /// Valor informado, com motivo.
    Manual,
}

impl EqualizationMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HighestQuoted => "highest_quoted",
            Self::InternalPrice => "internal_price",
            Self::Manual => "manual",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::HighestQuoted, Self::InternalPrice, Self::Manual]
            .into_iter()
            .find(|s| s.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::HighestQuoted => "Maior valor cotado pelos demais",
            Self::InternalPrice => "Preço interno do orçamento",
            Self::Manual => "Valor informado",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Criterion {
    Price,
    Deadline,
    CompleteScope,
    Qualification,
    History,
    Conditions,
    Other,
}

impl Criterion {
    pub const ALL: [Self; 7] = [
        Self::Price,
        Self::Deadline,
        Self::CompleteScope,
        Self::Qualification,
        Self::History,
        Self::Conditions,
        Self::Other,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Price => "price",
            Self::Deadline => "deadline",
            Self::CompleteScope => "complete_scope",
            Self::Qualification => "qualification",
            Self::History => "history",
            Self::Conditions => "conditions",
            Self::Other => "other",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Price => "Preço",
            Self::Deadline => "Prazo",
            Self::CompleteScope => "Escopo completo",
            Self::Qualification => "Qualificação técnica",
            Self::History => "Histórico com o fornecedor",
            Self::Conditions => "Condições de pagamento",
            Self::Other => "Outro motivo",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum DecisionState {
    Pending,
    Approved,
    Rejected,
    Invalidated,
}

impl DecisionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Invalidated => "invalidated",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Pending,
            Self::Approved,
            Self::Rejected,
            Self::Invalidated,
        ]
        .into_iter()
        .find(|s| s.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Aguardando aprovação",
            Self::Approved => "Escolha aprovada; contrato ainda não formalizado",
            Self::Rejected => "Escolha recusada",
            Self::Invalidated => "Escolha anulada por nova rodada ou cancelamento",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QuotationError {
    #[error("O item informado não pertence a esta solicitação.")]
    UnknownItem,
    #[error("O mesmo item aparece mais de uma vez na proposta.")]
    RepeatedItem,
    #[error("Informe o preço unitário de cada item cotado.")]
    MissingPrice,
    #[error("A proposta precisa cotar ao menos um item.")]
    NothingQuoted,
    #[error("O valor calculado ultrapassa o limite permitido.")]
    Overflow,
    #[error(
        "Ninguém cotou este item e não há preço interno. Informe o valor de equalização e o motivo."
    )]
    ReferenceMissing,
    #[error("Informe o valor de equalização e um motivo de 10 a 1.000 caracteres.")]
    ManualRequired,
    #[error("Só itens não cotados ou excluídos são equalizados.")]
    NotMissing,
    #[error(
        "Esta proposta não cotou {0} item(ns). Equalize os itens faltantes antes de escolhê-la."
    )]
    IncompleteProposal(usize),
    #[error(
        "A validade desta proposta terminou. Peça ao fornecedor uma renovação antes de escolher."
    )]
    ProposalExpired,
    #[error("A proposta escolhida não tem o menor total equalizado. Explique o motivo da escolha.")]
    NotLowestReasonRequired,
    #[error("Há uma única proposta comparável. Explique por que a escolha pode seguir assim.")]
    SingleProposalReasonRequired,
    #[error(
        "Marque ao menos um critério e escreva os motivos da escolha, com 10 a 2.000 caracteres."
    )]
    ReasonsRequired,
    #[error("A proposta escolhida não está no quadro desta solicitação.")]
    UnknownProposal,
}

/// Item da solicitação: identidade, quantidade e preço interno (nunca exposto ao fornecedor
/// quando o comprador oculta).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Item {
    pub id: Uuid,
    pub quantity: Quantity,
    pub internal_unit_price: Option<UnitPrice>,
}

/// O que o fornecedor informou para um item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Entry {
    Quoted(UnitPrice),
    Excluded,
    Omitted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Line {
    pub item_id: Uuid,
    pub status: LineStatus,
    pub unit_price: Option<UnitPrice>,
    pub total: Option<Money>,
}

/// Proposta normalizada: uma linha por item, na ordem dos itens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sheet {
    pub lines: Vec<Line>,
    pub computed_total: Money,
}

fn zero() -> Money {
    "0".parse::<Money>().expect("zero válido")
}

fn add(a: Money, b: Money) -> Result<Money, QuotationError> {
    Money::new(
        a.value()
            .checked_add(b.value())
            .map_err(|_| QuotationError::Overflow)?,
    )
    .map_err(|_| QuotationError::Overflow)
}

/// Linha da proposta para cada item, recusando item estranho ou repetido. Item ausente
/// fica "não cotado" (critério 1: a omissão é visível, não um zero escondido).
pub fn normalize(items: &[Item], entries: &[(Uuid, Entry)]) -> Result<Sheet, QuotationError> {
    let known: BTreeMap<Uuid, &Item> = items.iter().map(|i| (i.id, i)).collect();
    let mut given: BTreeMap<Uuid, Entry> = BTreeMap::new();
    for (id, entry) in entries {
        if !known.contains_key(id) {
            return Err(QuotationError::UnknownItem);
        }
        if given.insert(*id, *entry).is_some() {
            return Err(QuotationError::RepeatedItem);
        }
    }
    let mut total = zero();
    let mut lines = Vec::with_capacity(items.len());
    for item in items {
        let line = match given.get(&item.id).copied().unwrap_or(Entry::Omitted) {
            Entry::Quoted(price) => {
                let value =
                    line_total(item.quantity, price).map_err(|_| QuotationError::Overflow)?;
                total = add(total, value)?;
                Line {
                    item_id: item.id,
                    status: LineStatus::Quoted,
                    unit_price: Some(price),
                    total: Some(value),
                }
            }
            Entry::Excluded => Line {
                item_id: item.id,
                status: LineStatus::Excluded,
                unit_price: None,
                total: None,
            },
            Entry::Omitted => Line {
                item_id: item.id,
                status: LineStatus::Omitted,
                unit_price: None,
                total: None,
            },
        };
        lines.push(line);
    }
    if !lines.iter().any(|l| l.status == LineStatus::Quoted) {
        return Err(QuotationError::NothingQuoted);
    }
    Ok(Sheet {
        lines,
        computed_total: total,
    })
}

/// Valor de equalização do item faltante, pelo método escolhido. `others` são os totais da
/// linha das demais propostas vigentes que cotaram o item.
pub fn equalization_amount(
    method: EqualizationMethod,
    item: &Item,
    others: &[Money],
    manual: Option<Money>,
) -> Result<Money, QuotationError> {
    match method {
        EqualizationMethod::HighestQuoted => others
            .iter()
            .copied()
            .max()
            .ok_or(QuotationError::ReferenceMissing),
        EqualizationMethod::InternalPrice => {
            let price = item
                .internal_unit_price
                .ok_or(QuotationError::ReferenceMissing)?;
            line_total(item.quantity, price).map_err(|_| QuotationError::Overflow)
        }
        EqualizationMethod::Manual => {
            let amount = manual.ok_or(QuotationError::ManualRequired)?;
            if amount.value().is_negative() {
                return Err(QuotationError::ManualRequired);
            }
            Ok(amount)
        }
    }
}

/// Fatos de uma proposta vigente para o quadro.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalFacts {
    pub id: Uuid,
    pub lines: Vec<Line>,
    pub execution_days: i32,
    pub valid_until: CivilDate,
    pub declared_total: Option<Money>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Divergence {
    /// Itens não cotados.
    Omission,
    /// Itens excluídos pelo fornecedor.
    Exclusion,
    /// Prazo de execução maior que o pedido.
    Deadline,
    /// Validade vencida na data de referência.
    Expired,
    /// Total declarado diferente do calculado.
    DeclaredTotal,
}

/// Coluna do quadro de uma proposta.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Column {
    pub proposal_id: Uuid,
    pub quoted_total: Money,
    /// Itens sem preço (não cotados ou excluídos).
    pub missing: Vec<Uuid>,
    /// Itens faltantes que já têm equalização.
    pub equalized: Vec<Uuid>,
    /// Total cotado mais equalizações, quando todos os faltantes estão equalizados.
    pub equalized_total: Option<Money>,
    pub expired: bool,
    pub divergences: Vec<Divergence>,
    /// Posição na classificação por total equalizado; `None` fica fora, com alerta.
    pub rank: Option<usize>,
    pub tie: bool,
}

impl Column {
    /// Entra na comparação de menor total: completa (ou toda equalizada) e válida.
    pub fn comparable(&self) -> bool {
        self.equalized_total.is_some() && !self.expired
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Comparison {
    pub columns: Vec<Column>,
}

impl Comparison {
    pub fn column(&self, id: Uuid) -> Option<&Column> {
        self.columns.iter().find(|c| c.proposal_id == id)
    }
    /// Menor total equalizado entre as comparáveis.
    pub fn lowest(&self) -> Option<Money> {
        self.columns
            .iter()
            .filter(|c| c.comparable())
            .filter_map(|c| c.equalized_total)
            .min()
    }
    pub fn comparable_count(&self) -> usize {
        self.columns.iter().filter(|c| c.comparable()).count()
    }
}

/// Monta o quadro. `equalizations` são os valores ativos por (proposta, item). A ordem
/// das propostas e itens de entrada não muda o resultado.
pub fn compare(
    proposals: &[ProposalFacts],
    equalizations: &BTreeMap<(Uuid, Uuid), Money>,
    requested_days: Option<i32>,
    today: CivilDate,
) -> Result<Comparison, QuotationError> {
    let mut columns = Vec::with_capacity(proposals.len());
    let mut ordered: Vec<&ProposalFacts> = proposals.iter().collect();
    ordered.sort_by_key(|p| p.id);
    for p in ordered {
        let mut quoted = zero();
        let mut extra = zero();
        let mut missing = Vec::new();
        let mut equalized = Vec::new();
        let mut divergences = BTreeSet::new();
        let mut lines: Vec<&Line> = p.lines.iter().collect();
        lines.sort_by_key(|l| l.item_id);
        for line in lines {
            match (line.status, line.total) {
                (LineStatus::Quoted, Some(value)) => quoted = add(quoted, value)?,
                (status, _) => {
                    missing.push(line.item_id);
                    divergences.insert(if status == LineStatus::Excluded {
                        Divergence::Exclusion
                    } else {
                        Divergence::Omission
                    });
                    if let Some(value) = equalizations.get(&(p.id, line.item_id)) {
                        extra = add(extra, *value)?;
                        equalized.push(line.item_id);
                    }
                }
            }
        }
        if requested_days.is_some_and(|days| p.execution_days > days) {
            divergences.insert(Divergence::Deadline);
        }
        let expired = p.valid_until < today;
        if expired {
            divergences.insert(Divergence::Expired);
        }
        if p.declared_total.is_some_and(|d| d != quoted) {
            divergences.insert(Divergence::DeclaredTotal);
        }
        let equalized_total = if equalized.len() == missing.len() {
            Some(add(quoted, extra)?)
        } else {
            None
        };
        columns.push(Column {
            proposal_id: p.id,
            quoted_total: quoted,
            missing,
            equalized,
            equalized_total,
            expired,
            divergences: divergences.into_iter().collect(),
            rank: None,
            tie: false,
        });
    }
    // Classificação só por total equalizado; empate explícito, posição compartilhada.
    let mut totals: Vec<Money> = columns
        .iter()
        .filter(|c| c.comparable())
        .filter_map(|c| c.equalized_total)
        .collect();
    totals.sort();
    for c in columns.iter_mut().filter(|c| c.comparable()) {
        let Some(total) = c.equalized_total else {
            continue;
        };
        let position = totals.iter().position(|t| *t == total).unwrap_or(0) + 1;
        c.rank = Some(position);
        c.tie = totals.iter().filter(|t| **t == total).count() > 1;
    }
    Ok(Comparison { columns })
}

/// Pedido de escolha.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Choice<'a> {
    pub proposal_id: Uuid,
    pub criteria: &'a [Criterion],
    pub reasons: &'a str,
    pub not_lowest_reason: &'a str,
    pub single_reason: &'a str,
}

fn text_ok(value: &str, low: usize, high: usize) -> bool {
    let n = value.trim().chars().count();
    (low..=high).contains(&n) && !value.chars().any(|c| c.is_control() && c != '\n')
}

/// Confere a escolha contra o quadro. Devolve o total equalizado da escolhida.
pub fn validate_choice(
    comparison: &Comparison,
    choice: &Choice<'_>,
) -> Result<Money, QuotationError> {
    if choice.criteria.is_empty() || !text_ok(choice.reasons, 10, 2000) {
        return Err(QuotationError::ReasonsRequired);
    }
    let column = comparison
        .column(choice.proposal_id)
        .ok_or(QuotationError::UnknownProposal)?;
    let Some(total) = column.equalized_total else {
        return Err(QuotationError::IncompleteProposal(
            column.missing.len() - column.equalized.len(),
        ));
    };
    if column.expired {
        return Err(QuotationError::ProposalExpired);
    }
    if comparison.lowest().is_some_and(|low| total > low)
        && !text_ok(choice.not_lowest_reason, 10, 2000)
    {
        return Err(QuotationError::NotLowestReasonRequired);
    }
    if comparison.comparable_count() == 1 && !text_ok(choice.single_reason, 10, 2000) {
        return Err(QuotationError::SingleProposalReasonRequired);
    }
    Ok(total)
}

/// Texto de motivo dentro dos limites (motivos de equalização, recusa e cancelamento).
pub fn reason_ok(value: &str, low: usize, high: usize) -> bool {
    text_ok(value, low, high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn m(v: &str) -> Money {
        Money::from_str(v).unwrap()
    }
    fn q(v: &str) -> Quantity {
        Quantity::from_str(v).unwrap()
    }
    fn p(v: &str) -> UnitPrice {
        UnitPrice::from_str(v).unwrap()
    }
    fn day(v: &str) -> CivilDate {
        CivilDate::from_str(v).unwrap()
    }
    fn ids() -> (Uuid, Uuid, Uuid) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let base = u128::from(NEXT.fetch_add(3, Ordering::Relaxed));
        (
            Uuid::from_u128(base),
            Uuid::from_u128(base + 1),
            Uuid::from_u128(base + 2),
        )
    }
    fn items(i: (Uuid, Uuid, Uuid)) -> Vec<Item> {
        vec![
            Item {
                id: i.0,
                quantity: q("10"),
                internal_unit_price: Some(p("390")),
            },
            Item {
                id: i.1,
                quantity: q("50"),
                internal_unit_price: Some(p("56")),
            },
            Item {
                id: i.2,
                quantity: q("200"),
                internal_unit_price: Some(p("7.999999")),
            },
        ]
    }
    fn facts(id: Uuid, sheet: &Sheet, days: i32) -> ProposalFacts {
        ProposalFacts {
            id,
            lines: sheet.lines.clone(),
            execution_days: days,
            valid_until: day("2027-03-10"),
            declared_total: None,
        }
    }

    /// Casos A (incompleta), B e C do plano, com equalização, empate e escolha.
    #[test]
    fn omitted_item_never_ranks_as_lowest_without_explicit_equalization() {
        let i = ids();
        let items = items(i);
        let a = normalize(
            &items,
            &[
                (i.0, Entry::Quoted(p("400"))),
                (i.1, Entry::Quoted(p("60"))),
            ],
        )
        .unwrap();
        assert_eq!(a.computed_total, m("7000.00"));
        assert_eq!(a.lines[2].status, LineStatus::Omitted);
        let b = normalize(
            &items,
            &[
                (i.0, Entry::Quoted(p("420"))),
                (i.1, Entry::Quoted(p("55.50"))),
                (i.2, Entry::Quoted(p("8.123456"))),
            ],
        )
        .unwrap();
        // 200 × 8,123456 = 1.624,6912 → 1.624,69 (truncado).
        assert_eq!(b.lines[2].total, Some(m("1624.69")));
        assert_eq!(b.computed_total, m("8599.69"));
        let c = normalize(
            &items,
            &[
                (i.0, Entry::Quoted(p("410"))),
                (i.1, Entry::Quoted(p("58"))),
                (i.2, Entry::Quoted(p("8"))),
            ],
        )
        .unwrap();
        assert_eq!(c.computed_total, m("8600.00"));
        let (pa, pb, pc) = ids();
        let today = day("2027-03-01");
        let props = [facts(pa, &a, 90), facts(pb, &b, 90), facts(pc, &c, 120)];
        let none = BTreeMap::new();
        let cmp = compare(&props, &none, Some(90), today).unwrap();
        let ca = cmp.column(pa).unwrap();
        assert_eq!((ca.rank, ca.equalized_total), (None, None));
        assert_eq!(ca.missing, vec![i.2]);
        assert!(ca.divergences.contains(&Divergence::Omission));
        assert_eq!(cmp.column(pb).unwrap().rank, Some(1));
        assert_eq!(cmp.column(pc).unwrap().rank, Some(2));
        assert!(
            cmp.column(pc)
                .unwrap()
                .divergences
                .contains(&Divergence::Deadline)
        );
        assert_eq!(cmp.lowest(), Some(m("8599.69")));
        // Escolher A sem equalizar é recusado.
        let choice = |id, not_lowest: &'static str| Choice {
            proposal_id: id,
            criteria: &[Criterion::Price],
            reasons: "Motivo fictício da escolha registrada.",
            not_lowest_reason: not_lowest,
            single_reason: "",
        };
        assert_eq!(
            validate_choice(&cmp, &choice(pa, "")),
            Err(QuotationError::IncompleteProposal(1))
        );
        // C não é a menor: exige justificativa.
        assert_eq!(
            validate_choice(&cmp, &choice(pc, "")),
            Err(QuotationError::NotLowestReasonRequired)
        );
        assert_eq!(
            validate_choice(&cmp, &choice(pc, "Prazo conhecido e melhor histórico.")),
            Ok(m("8600.00"))
        );
        assert_eq!(validate_choice(&cmp, &choice(pb, "")), Ok(m("8599.69")));
        // Equalizar A pelo maior cotado: max(1.624,69; 1.600,00) = 1.624,69 → 3º.
        let others = [b.lines[2].total.unwrap(), c.lines[2].total.unwrap()];
        let high = equalization_amount(EqualizationMethod::HighestQuoted, &items[2], &others, None)
            .unwrap();
        assert_eq!(high, m("1624.69"));
        let eq: BTreeMap<_, _> = [((pa, i.2), high)].into_iter().collect();
        let cmp = compare(&props, &eq, Some(90), today).unwrap();
        let ca = cmp.column(pa).unwrap();
        assert_eq!(ca.equalized_total, Some(m("8624.69")));
        assert_eq!((ca.rank, ca.equalized.len()), (Some(3), 1));
        // Preço interno: trunc(200 × 7,999999) = 1.599,99 → A 8.599,99, 2º.
        let internal =
            equalization_amount(EqualizationMethod::InternalPrice, &items[2], &[], None).unwrap();
        assert_eq!(internal, m("1599.99"));
        let eq: BTreeMap<_, _> = [((pa, i.2), internal)].into_iter().collect();
        let cmp = compare(&props, &eq, Some(90), today).unwrap();
        assert_eq!(cmp.column(pa).unwrap().rank, Some(2));
    }

    #[test]
    fn ties_are_explicit_and_order_does_not_change_results() {
        let i = ids();
        let items = items(i);
        let full = |a: &str| {
            normalize(
                &items,
                &[
                    (i.0, Entry::Quoted(p(a))),
                    (i.1, Entry::Quoted(p("58"))),
                    (i.2, Entry::Quoted(p("8"))),
                ],
            )
            .unwrap()
        };
        let (x, y, z) = ids();
        let props = vec![
            facts(x, &full("410"), 60),
            facts(y, &full("410"), 60),
            facts(z, &full("409"), 60),
        ];
        let today = day("2027-03-01");
        let none = BTreeMap::new();
        let one = compare(&props, &none, None, today).unwrap();
        let mut reversed = props.clone();
        reversed.reverse();
        let two = compare(&reversed, &none, None, today).unwrap();
        assert_eq!(one, two);
        assert_eq!(one.column(z).unwrap().rank, Some(1));
        let cx = one.column(x).unwrap();
        assert_eq!((cx.rank, cx.tie), (Some(2), true));
        assert_eq!(one.column(y).unwrap().rank, Some(2));
        // Itens fora de ordem na entrada: mesmas linhas, na ordem da solicitação.
        let shuffled = normalize(
            &items,
            &[
                (i.2, Entry::Quoted(p("8"))),
                (i.0, Entry::Quoted(p("410"))),
                (i.1, Entry::Quoted(p("58"))),
            ],
        )
        .unwrap();
        assert_eq!(shuffled, full("410"));
        // Soma das linhas igual ao total.
        let sum = shuffled
            .lines
            .iter()
            .filter_map(|l| l.total)
            .fold(m("0"), |a, b| add(a, b).unwrap());
        assert_eq!(sum, shuffled.computed_total);
    }

    #[test]
    fn foreign_or_repeated_items_expiry_declared_total_and_single_proposal() {
        let i = ids();
        let items = items(i);
        assert_eq!(
            normalize(
                &items,
                &[(Uuid::from_u128(u128::MAX - 7), Entry::Quoted(p("1")))]
            ),
            Err(QuotationError::UnknownItem)
        );
        assert_eq!(
            normalize(
                &items,
                &[(i.0, Entry::Quoted(p("1"))), (i.0, Entry::Excluded)]
            ),
            Err(QuotationError::RepeatedItem)
        );
        assert_eq!(
            normalize(&items, &[(i.0, Entry::Excluded)]),
            Err(QuotationError::NothingQuoted)
        );
        // Truncamento: 3,333333 × 0,335 = 1,116666555 → 1,11.
        let tiny = [Item {
            id: i.0,
            quantity: q("3.333333"),
            internal_unit_price: None,
        }];
        let s = normalize(&tiny, &[(i.0, Entry::Quoted(p("0.335")))]).unwrap();
        assert_eq!(s.computed_total, m("1.11"));
        assert_eq!(
            equalization_amount(EqualizationMethod::InternalPrice, &tiny[0], &[], None),
            Err(QuotationError::ReferenceMissing)
        );
        assert_eq!(
            equalization_amount(EqualizationMethod::HighestQuoted, &tiny[0], &[], None),
            Err(QuotationError::ReferenceMissing)
        );
        assert_eq!(
            equalization_amount(EqualizationMethod::Manual, &tiny[0], &[], None),
            Err(QuotationError::ManualRequired)
        );
        let full = normalize(
            &items,
            &[
                (i.0, Entry::Quoted(p("420"))),
                (i.1, Entry::Quoted(p("55.50"))),
                (i.2, Entry::Quoted(p("8.123456"))),
            ],
        )
        .unwrap();
        let id = Uuid::from_u128(u128::MAX - 9);
        let mut f = facts(id, &full, 30);
        f.declared_total = Some(m("8600.00"));
        let cmp = compare(&[f.clone()], &BTreeMap::new(), Some(90), day("2027-03-10")).unwrap();
        let col = cmp.column(id).unwrap();
        assert!(col.divergences.contains(&Divergence::DeclaredTotal));
        assert_eq!(col.equalized_total, Some(m("8599.69")));
        let choice = Choice {
            proposal_id: id,
            criteria: &[Criterion::Price],
            reasons: "Motivo fictício da escolha registrada.",
            not_lowest_reason: "",
            single_reason: "",
        };
        assert_eq!(
            validate_choice(&cmp, &choice),
            Err(QuotationError::SingleProposalReasonRequired)
        );
        let single = Choice {
            single_reason: "Mercado local com um único fornecedor fictício.",
            ..choice.clone()
        };
        assert!(validate_choice(&cmp, &single).is_ok());
        let no_reasons = Choice {
            criteria: &[],
            ..single.clone()
        };
        assert_eq!(
            validate_choice(&cmp, &no_reasons),
            Err(QuotationError::ReasonsRequired)
        );
        // Validade: até 10/03, hoje 11/03 → fora da classificação e não escolhível.
        let cmp = compare(&[f], &BTreeMap::new(), Some(90), day("2027-03-11")).unwrap();
        let col = cmp.column(id).unwrap();
        assert!(col.expired && col.rank.is_none());
        assert_eq!(
            validate_choice(&cmp, &single),
            Err(QuotationError::ProposalExpired)
        );
    }
}
