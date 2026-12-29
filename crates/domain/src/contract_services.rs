//! Serviços contratados e orçamento de referência (issue 24; CT-07, CT-08, CT-09; cálculos
//! 5.1 e 10; decisão 0022).
//!
//! Regras puras, sem consulta:
//! - o item contratado é fotografia da base (revisão aprovada ou proposta escolhida); o
//!   total da linha é `truncar2(quantidade × PU)` e o calculado do contrato é a soma exata
//!   das linhas, sem novo arredondamento (CT-07);
//! - item sem unidade, sem preço ou de origem digitada sem justificativa impede formalizar;
//! - incidência percentual (5.1): base = itens com preço dos títulos elegíveis, menos os
//!   excluídos, mais as incidências incluídas explicitamente; nunca a própria incidência
//!   nem o total do contrato; `H = truncar2(B × taxa / 100)`; inclusões sem ciclo,
//!   avaliadas em ordem topológica estável;
//! - participação de cada obra no valor: percentuais de 6 casas pelos maiores restos,
//!   somando exatamente 100 (CT-08, cálculos 10); o rateio da incidência informado soma
//!   exatamente 100 e o valor é repartido em centavos pelos maiores restos;
//! - dimensões somam só na mesma unidade (CT-08).
use crate::decimal::{
    Allocation, AllocationWeight, DecimalError, ExactDecimal, Money, Percent, Quantity, allocate,
    allocate_money,
};
use crate::units::MeasureUnit;
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

/// Versão das regras gravada na auditoria e na ficha.
pub const RULESET: &str = "C360-CONTRATO-SERVICOS-1";
/// Maior número de incidências por contrato nesta etapa.
pub const MAX_INCIDENCES: usize = 20;
/// Maior taxa de incidência (limite do produto, não legal).
pub const MAX_RATE: u32 = 1000;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ServiceError {
    #[error("A incidência não entra na própria base. Retire-a da lista de inclusões.")]
    SelfIncluded,
    #[error(
        "As incidências não podem incidir uma sobre a outra em ciclo. Retire uma das inclusões."
    )]
    Cycle,
    #[error("A incidência inclui outra que não está mais neste contrato. Grave a lista de novo.")]
    UnknownIncluded,
    #[error("Escolha ao menos um título elegível para a base da incidência.")]
    NoTitles,
    #[error("O título {0} não tem itens com preço neste contrato. Escolha um título da lista.")]
    UnknownTitle(String),
    #[error("Só se exclui item com preço que pertence a um título elegível da incidência.")]
    BadExclusion,
    #[error("Taxa maior que zero e até 1.000%, com até seis casas decimais.")]
    Rate,
    #[error(
        "O rateio entre as obras soma {0}%; precisa somar exatamente 100%. Ajuste os percentuais."
    )]
    NotHundred(String),
    #[error("Percentual de rateio de 0 a 100, com até seis casas decimais.")]
    Percent,
    #[error("O rateio vale só entre as obras do contrato.")]
    UnknownWork,
    #[error("Informe quanto cada obra recebe da incidência.")]
    NoAllocation,
    #[error("Informe a quantidade da dimensão, maior que zero, com até seis casas decimais.")]
    Dimension,
    #[error("Escolha a unidade da lista.")]
    Unit,
    #[error("O contrato não tem valor nas obras para calcular a participação.")]
    NoValue,
    #[error("O valor passa do limite admitido.")]
    Overflow,
}

impl From<DecimalError> for ServiceError {
    fn from(_: DecimalError) -> Self {
        Self::Overflow
    }
}

/// Item com preço, pelo título (código do grupo de serviço) e total da linha.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PricedLine {
    pub id: String,
    pub title: String,
    pub total: Money,
}

/// Incidência com a lista vigente.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IncidenceRule {
    pub id: String,
    pub rate: Percent,
    pub titles: BTreeSet<String>,
    pub excluded: BTreeSet<String>,
    pub included: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IncidenceValue {
    pub base: Money,
    pub total: Money,
}

/// Inteiro exato (sempre representável).
fn whole(n: u32) -> ExactDecimal {
    ExactDecimal::from_str(&n.to_string()).unwrap_or(ExactDecimal::ZERO)
}

/// Taxa de incidência: maior que zero, até 1.000%, até 6 casas.
pub fn parse_rate(text: &str) -> Result<Percent, ServiceError> {
    let rate = Percent::from_str(text.trim()).map_err(|_| ServiceError::Rate)?;
    if rate.value().is_zero() || rate.value() > whole(MAX_RATE) {
        return Err(ServiceError::Rate);
    }
    Ok(rate)
}

/// `truncar2(B × taxa / 100)`.
pub fn incidence_total(base: Money, rate: Percent) -> Result<Money, ServiceError> {
    let product = base.value().checked_mul(rate.value())?;
    let value = product.checked_div_exact(whole(100))?.truncate(2)?;
    Ok(Money::new(value)?)
}

/// Soma exata de valores.
pub fn sum(values: impl IntoIterator<Item = Money>) -> Result<Money, ServiceError> {
    let mut total = ExactDecimal::ZERO;
    for v in values {
        total = total.checked_add(v.value())?;
    }
    Ok(Money::new(total)?)
}

/// Bases e totais das incidências, conferindo títulos, exclusões, inclusões e ciclos. A
/// avaliação segue a ordem topológica das inclusões, com desempate pelo identificador.
pub fn incidences(
    priced: &[PricedLine],
    rules: &[IncidenceRule],
) -> Result<BTreeMap<String, IncidenceValue>, ServiceError> {
    let titles: BTreeSet<&str> = priced.iter().map(|p| p.title.as_str()).collect();
    let known: BTreeSet<&str> = rules.iter().map(|r| r.id.as_str()).collect();
    for r in rules {
        if r.titles.is_empty() {
            return Err(ServiceError::NoTitles);
        }
        if let Some(t) = r.titles.iter().find(|t| !titles.contains(t.as_str())) {
            return Err(ServiceError::UnknownTitle(t.clone()));
        }
        if r.included.contains(&r.id) || r.excluded.contains(&r.id) {
            return Err(ServiceError::SelfIncluded);
        }
        if r.included.iter().any(|i| !known.contains(i.as_str())) {
            return Err(ServiceError::UnknownIncluded);
        }
        for e in &r.excluded {
            let ok = priced
                .iter()
                .any(|p| &p.id == e && r.titles.contains(&p.title));
            if !ok {
                return Err(ServiceError::BadExclusion);
            }
        }
    }
    // Kahn: incidência pronta quando todas as incluídas já foram avaliadas.
    let mut pending: BTreeMap<&str, &IncidenceRule> =
        rules.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut out: BTreeMap<String, IncidenceValue> = BTreeMap::new();
    while !pending.is_empty() {
        let ready: Vec<&str> = pending
            .iter()
            .filter(|(_, r)| r.included.iter().all(|i| out.contains_key(i)))
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            return Err(ServiceError::Cycle);
        }
        for id in ready {
            let r = pending.remove(id).ok_or(ServiceError::Overflow)?;
            let own = priced
                .iter()
                .filter(|p| r.titles.contains(&p.title) && !r.excluded.contains(&p.id))
                .map(|p| p.total);
            let others = r
                .included
                .iter()
                .filter_map(|i| out.get(i))
                .map(|v| v.total);
            let base = sum(own.chain(others))?;
            let total = incidence_total(base, r.rate)?;
            out.insert(r.id.clone(), IncidenceValue { base, total });
        }
    }
    Ok(out)
}

fn weights<'a>(rows: impl Iterator<Item = (&'a str, ExactDecimal)>) -> Vec<AllocationWeight> {
    rows.enumerate()
        .map(|(i, (id, w))| AllocationWeight {
            id: id.to_owned(),
            position: u32::try_from(i + 1).unwrap_or(u32::MAX),
            weight: w,
        })
        .collect()
}

/// Participação de cada obra no valor dos serviços, em percentuais de 6 casas que somam
/// exatamente 100 (maiores restos; desempate pela posição e pelo identificador).
/// `scale` 6 para guardar e conferir, 2 para exibir (o resíduo vai pelos maiores restos).
pub fn participation(works: &[(String, Money)], scale: u32) -> Result<Allocation, ServiceError> {
    if works.is_empty() || works.iter().all(|(_, v)| v.value().is_zero()) {
        return Err(ServiceError::NoValue);
    }
    allocate(
        whole(100),
        &weights(works.iter().map(|(id, v)| (id.as_str(), v.value()))),
        scale,
    )
    .map_err(|_| ServiceError::NoValue)
}

/// Percentual de rateio informado: de 0 a 100, até 6 casas.
pub fn parse_share(text: &str) -> Result<Percent, ServiceError> {
    let p = Percent::from_str(text.trim()).map_err(|_| ServiceError::Percent)?;
    if p.value() > whole(100) {
        return Err(ServiceError::Percent);
    }
    Ok(p)
}

/// Rateio informado: só obras do contrato, sem repetição, somando exatamente 100%.
pub fn check_shares(
    shares: &[(String, Percent)],
    works: &BTreeSet<String>,
) -> Result<(), ServiceError> {
    if shares.is_empty() {
        return Err(ServiceError::NoAllocation);
    }
    let mut seen = BTreeSet::new();
    for (w, _) in shares {
        if !works.contains(w) || !seen.insert(w) {
            return Err(ServiceError::UnknownWork);
        }
    }
    let mut total = ExactDecimal::ZERO;
    for (_, p) in shares {
        total = total.checked_add(p.value())?;
    }
    if total != whole(100) {
        return Err(ServiceError::NotHundred(total.to_string()));
    }
    Ok(())
}

/// Valor da incidência repartido entre as obras pelos percentuais, em centavos, pelos
/// maiores restos: a soma é exatamente o valor.
pub fn allocate_shares(
    total: Money,
    shares: &[(String, Percent)],
) -> Result<Allocation, ServiceError> {
    if shares.iter().all(|(_, p)| p.value().is_zero()) {
        return Err(ServiceError::NoAllocation);
    }
    Ok(allocate_money(
        total,
        &weights(shares.iter().map(|(id, p)| (id.as_str(), p.value()))),
    )?)
}

/// Dimensão por obra: unidade da lista e quantidade maior que zero.
pub fn parse_dimension(
    unit: &str,
    quantity: &str,
) -> Result<(MeasureUnit, Quantity), ServiceError> {
    let u = MeasureUnit::from_str(unit.trim()).map_err(|_| ServiceError::Unit)?;
    let q = Quantity::from_str(quantity.trim()).map_err(|_| ServiceError::Dimension)?;
    if q.value().is_zero() {
        return Err(ServiceError::Dimension);
    }
    Ok((u, q))
}

/// Soma das dimensões só dentro da mesma unidade (CT-08).
pub fn dimension_totals(
    dimensions: &[(MeasureUnit, Quantity)],
) -> Result<BTreeMap<&'static str, Quantity>, ServiceError> {
    let mut out: BTreeMap<&'static str, ExactDecimal> = BTreeMap::new();
    for (u, q) in dimensions {
        let e = out.entry(u.symbol()).or_insert(ExactDecimal::ZERO);
        *e = e.checked_add(q.value())?;
    }
    out.into_iter()
        .map(|(u, v)| Ok((u, Quantity::new(v)?)))
        .collect()
}

/// O que falta num item com preço para formalizar.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ItemIssues {
    pub unit: bool,
    pub price: bool,
    pub origin: bool,
}

impl ItemIssues {
    /// `origin` é a origem raiz (catálogo, digitada ou proposta); a digitada exige
    /// justificativa.
    pub fn of(unit: Option<&str>, price: Option<&str>, origin: Option<&str>, noted: bool) -> Self {
        Self {
            unit: unit.is_none_or(|u| MeasureUnit::from_str(u).is_err()),
            price: price.is_none(),
            origin: match origin {
                Some("catalog" | "proposal") => false,
                Some("manual") => !noted,
                _ => true,
            },
        }
    }
    pub fn any(self) -> bool {
        self.unit || self.price || self.origin
    }
    pub fn labels(self) -> Vec<&'static str> {
        let mut out = vec![];
        if self.unit {
            out.push("sem unidade");
        }
        if self.price {
            out.push("sem preço");
        }
        if self.origin {
            out.push("origem sem justificativa");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(v: &str) -> Money {
        v.parse().unwrap()
    }
    fn line(id: &str, title: &str, total: &str) -> PricedLine {
        PricedLine {
            id: id.into(),
            title: title.into(),
            total: m(total),
        }
    }
    fn rule(id: &str, rate: &str, titles: &[&str], included: &[&str]) -> IncidenceRule {
        IncidenceRule {
            id: id.into(),
            rate: parse_rate(rate).unwrap(),
            titles: titles.iter().map(|t| (*t).to_owned()).collect(),
            excluded: BTreeSet::new(),
            included: included.iter().map(|t| (*t).to_owned()).collect(),
        }
    }

    #[test]
    fn incidence_follows_the_worked_example_and_never_includes_itself() {
        // Cálculos 5.1: título contratado de R$ 10.000,00 a 20% dá R$ 2.000,00.
        let priced = [line("a", "OBRA", "10000.00"), line("b", "OUTRO", "5000.00")];
        let v = incidences(&priced, &[rule("sup", "20", &["OBRA"], &[])]).unwrap();
        assert_eq!(v["sup"].base, m("10000.00"));
        assert_eq!(v["sup"].total, m("2000.00"));
        // A base não inclui a própria incidência nem o total do contrato.
        let mut own = rule("sup", "20", &["OBRA"], &["sup"]);
        assert_eq!(
            incidences(&priced, &[own.clone()]),
            Err(ServiceError::SelfIncluded)
        );
        own.included.clear();
        own.excluded.insert("sup".into());
        assert_eq!(incidences(&priced, &[own]), Err(ServiceError::SelfIncluded));
        // Truncagem: 333,33 × 3,333333% = 11,1110988... -> 11,11.
        assert_eq!(
            incidence_total(m("333.33"), parse_rate("3.333333").unwrap()).unwrap(),
            m("11.11")
        );
    }

    #[test]
    fn other_incidences_enter_only_when_selected_in_topological_order_without_cycles() {
        let priced = [line("a", "OBRA", "1000.00"), line("x", "OBRA", "1.00")];
        let admin = rule("adm", "10", &["OBRA"], &[]);
        let mut sup = rule("sup", "5", &["OBRA"], &["adm"]);
        sup.excluded.insert("x".into());
        let v = incidences(&priced, &[sup.clone(), admin.clone()]).unwrap();
        assert_eq!(v["adm"].base, m("1001.00"));
        assert_eq!(v["adm"].total, m("100.10"));
        // 1000,00 (sem o item excluído) + 100,10 da incidência incluída = 1100,10 × 5%.
        assert_eq!(v["sup"].base, m("1100.10"));
        assert_eq!(v["sup"].total, m("55.00"));
        // Sem seleção explícita, outra incidência não entra.
        let plain = rule("sup", "5", &["OBRA"], &[]);
        assert_eq!(
            incidences(&priced, &[plain, admin.clone()]).unwrap()["sup"].base,
            m("1001.00")
        );
        let a = rule("adm", "10", &["OBRA"], &["sup"]);
        assert_eq!(incidences(&priced, &[sup, a]), Err(ServiceError::Cycle));
        assert_eq!(
            incidences(&priced, &[rule("s", "5", &["OBRA"], &["fora"])]),
            Err(ServiceError::UnknownIncluded)
        );
        assert_eq!(
            incidences(&priced, &[rule("s", "5", &["NADA"], &[])]),
            Err(ServiceError::UnknownTitle("NADA".into()))
        );
        assert_eq!(
            incidences(&priced, &[rule("s", "5", &[], &[])]),
            Err(ServiceError::NoTitles)
        );
        let mut bad = rule("s", "5", &["OBRA"], &[]);
        bad.excluded.insert("fora".into());
        assert_eq!(incidences(&priced, &[bad]), Err(ServiceError::BadExclusion));
    }

    #[test]
    fn rate_and_share_inputs_have_explicit_ranges() {
        for bad in ["0", "-1", "1000.000001", "abc", "1,5", "10.1234567"] {
            assert_eq!(parse_rate(bad), Err(ServiceError::Rate), "{bad}");
        }
        assert!(parse_rate("1000").is_ok());
        assert!(parse_share("100.000001").is_err());
        assert!(parse_share("0").is_ok());
    }

    #[test]
    fn participation_sums_exactly_one_hundred_and_shares_reconcile_the_value() {
        // CT-08: obras de R$ 60.000,00 e R$ 40.000,00 dão 60% e 40%.
        let p = participation(
            &[("a".into(), m("60000.00")), ("b".into(), m("40000.00"))],
            6,
        )
        .unwrap();
        let values: Vec<String> = p.parts.iter().map(|x| x.value.to_string()).collect();
        assert_eq!(values, ["60", "40"]);
        // Três obras iguais: 33,333334 + 33,333333 + 33,333333 = 100.
        let p = participation(
            &[
                ("a".into(), m("1.00")),
                ("b".into(), m("1.00")),
                ("c".into(), m("1.00")),
            ],
            6,
        )
        .unwrap();
        let total = p
            .parts
            .iter()
            .try_fold(ExactDecimal::ZERO, |s, x| s.checked_add(x.value))
            .unwrap();
        assert_eq!(total, whole(100));
        assert_eq!(p.parts[0].value.to_string(), "33.333334");
        assert_eq!(participation(&[], 6), Err(ServiceError::NoValue));
        // Rateio manual de 60% e 30% não passa.
        let works: BTreeSet<String> = ["a".into(), "b".into()].into();
        let manual = [
            ("a".to_owned(), parse_share("60").unwrap()),
            ("b".to_owned(), parse_share("30").unwrap()),
        ];
        assert_eq!(
            check_shares(&manual, &works),
            Err(ServiceError::NotHundred("90".into()))
        );
        let fine = [
            ("a".to_owned(), parse_share("60").unwrap()),
            ("b".to_owned(), parse_share("40").unwrap()),
        ];
        check_shares(&fine, &works).unwrap();
        assert_eq!(
            check_shares(&[("z".into(), parse_share("100").unwrap())], &works),
            Err(ServiceError::UnknownWork)
        );
        let dup = [
            ("a".to_owned(), parse_share("50").unwrap()),
            ("a".to_owned(), parse_share("50").unwrap()),
        ];
        assert_eq!(check_shares(&dup, &works), Err(ServiceError::UnknownWork));
        // R$ 100,00 em três terços: 33,34 + 33,33 + 33,33, soma exata.
        let thirds = [
            ("a".to_owned(), parse_share("33.333334").unwrap()),
            ("b".to_owned(), parse_share("33.333333").unwrap()),
            ("c".to_owned(), parse_share("33.333333").unwrap()),
        ];
        let a = allocate_shares(m("100.00"), &thirds).unwrap();
        let parts: Vec<String> = a.parts.iter().map(|x| x.value.to_string()).collect();
        assert_eq!(parts, ["33.34", "33.33", "33.33"]);
    }

    #[test]
    fn calculated_value_is_the_exact_sum_of_lines() {
        // CT-07: 2 × 10,00 e 3 × 7,50 = 42,50; informado 43,00 mostra 0,50.
        let lines = [m("20.00"), m("22.50")];
        let calc = sum(lines).unwrap();
        assert_eq!(calc, m("42.50"));
        let v = crate::contract::values(Some(m("43.00")), &[Some(calc)]);
        assert_eq!(v.difference, Some(m("0.50")));
        assert!(!v.consolidable);
    }

    #[test]
    fn dimensions_sum_only_within_the_same_unit() {
        let d = [
            parse_dimension("km", "2").unwrap(),
            parse_dimension("km", "3").unwrap(),
            parse_dimension("m²", "150").unwrap(),
        ];
        let t = dimension_totals(&d).unwrap();
        assert_eq!(t["km"].to_string(), "5");
        assert_eq!(t["m²"].to_string(), "150");
        assert_eq!(t.len(), 2);
        assert_eq!(parse_dimension("légua", "1"), Err(ServiceError::Unit));
        assert_eq!(parse_dimension("km", "0"), Err(ServiceError::Dimension));
    }

    #[test]
    fn item_without_unit_price_or_justified_origin_is_listed() {
        assert!(!ItemIssues::of(Some("m²"), Some("1"), Some("catalog"), false).any());
        assert!(!ItemIssues::of(Some("m²"), Some("1"), Some("proposal"), false).any());
        assert!(!ItemIssues::of(Some("m²"), Some("1"), Some("manual"), true).any());
        let i = ItemIssues::of(None, None, Some("manual"), false);
        assert_eq!(
            i.labels(),
            ["sem unidade", "sem preço", "origem sem justificativa"]
        );
        assert!(ItemIssues::of(Some("x"), Some("1"), None, true).unit);
        assert!(ItemIssues::of(Some("un"), Some("1"), None, true).origin);
    }
}
