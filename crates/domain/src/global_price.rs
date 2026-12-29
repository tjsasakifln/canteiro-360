//! Empreitada por preço global (issue 25; EPG01, EPG02; cálculos 5 e 10; decisão 0023).
//!
//! Regras puras, sem consulta:
//! - o regime global é explícito no contrato e habilita a medição por etapas (EPG01);
//! - grupo contém etapas e cada etapa contém itens; grupo sem etapa, etapa sem item, item
//!   fora de etapa, etapa sem critério de entrega ou sem valor impedem habilitar a medição
//!   (EPG02); incidência percentual não entra em contrato global (decisão 0023, E5);
//! - valor-base da etapa = soma exata dos totais dos itens dela, sem novo arredondamento;
//!   a soma das etapas fecha o preço global; o rateio interno aos itens é só informação e
//!   nunca soma de novo ao contrato (cálculos 5);
//! - peso da etapa no preço global e participação do item na etapa em percentuais de duas
//!   casas pelos maiores restos, somando exatamente 100 (cálculos 10);
//! - depois da primeira medição, valor-base e composição da etapa ficam congelados;
//!   acréscimo é suplemento formal com valor próprio, sem reprecificar a etapa medida;
//! - preço unitário não vira global (nem o contrário) depois de efeitos sem revisão
//!   formal e rastreável.
use crate::contract::Regime;
use crate::contract_services::{ServiceError, participation, sum};
use crate::decimal::{Allocation, Money};

/// Versão das regras gravada na auditoria e na ficha.
pub const RULESET: &str = "C360-CONTRATO-ETAPAS-1";
/// Critério de entrega: de 10 a 1.000 caracteres numa linha (também no banco).
pub const CRITERION_MIN: usize = 10;
pub const CRITERION_MAX: usize = 1000;

/// Item da etapa (ou do grupo, quando fora de etapa), pelo total da linha.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageLine {
    pub id: String,
    pub total: Money,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stage {
    pub id: String,
    pub title: String,
    pub items: Vec<StageLine>,
    /// Valor-base gravado na fotografia; conferido com a soma dos itens.
    pub stored_base: Money,
    pub has_criterion: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Group {
    pub id: String,
    pub title: String,
    pub stages: Vec<Stage>,
    /// Itens ligados direto ao grupo, sem etapa.
    pub loose: Vec<StageLine>,
}

/// Estrutura do preço global de um contrato.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Structure {
    pub groups: Vec<Group>,
    /// Incidências percentuais no contrato.
    pub incidences: usize,
}

/// O que impede habilitar a medição por etapas, com a estrutura a corrigir.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum StageIssue {
    #[error(
        "O contrato ainda não tem etapas. Inclua a obra com a base do orçamento organizada em grupos e etapas."
    )]
    NoStages,
    #[error(
        "O grupo {0} não tem etapa. No orçamento, crie a etapa e mova os itens para ela; aprove nova revisão e inclua a obra de novo."
    )]
    GroupWithoutStage(String),
    #[error(
        "A etapa {0} não tem itens. No orçamento, inclua itens na etapa ou retire a etapa; aprove nova revisão e inclua a obra de novo."
    )]
    EmptyStage(String),
    #[error(
        "O grupo {0} tem {1} item(ns) fora de etapa. No orçamento, mova esses itens para uma etapa; aprove nova revisão e inclua a obra de novo."
    )]
    LooseItems(String, usize),
    #[error(
        "A etapa {0} está sem critério de entrega. Informe como a etapa será aceita antes de enviar."
    )]
    NoCriterion(String),
    #[error(
        "A etapa {0} tem valor zero. Etapa sem valor não pode ser medida; corrija as quantidades no orçamento."
    )]
    ZeroStage(String),
    #[error(
        "O valor-base da etapa {0} não confere com a soma dos itens. Retire a obra e inclua de novo."
    )]
    BaseMismatch(String),
    #[error(
        "O contrato por preço global tem {0} incidência(s) percentual(is). Retire as incidências ou use o regime de preço unitário."
    )]
    Incidences(usize),
}

impl Stage {
    /// Soma exata dos itens da etapa.
    pub fn base(&self) -> Result<Money, ServiceError> {
        sum(self.items.iter().map(|i| i.total))
    }
}

impl Structure {
    pub fn stages(&self) -> impl Iterator<Item = (&Group, &Stage)> {
        self.groups
            .iter()
            .flat_map(|g| g.stages.iter().map(move |s| (g, s)))
    }

    /// Pendências, na ordem da estrutura.
    pub fn issues(&self) -> Vec<StageIssue> {
        let mut out = Vec::new();
        if self.stages().next().is_none() {
            out.push(StageIssue::NoStages);
        }
        for g in &self.groups {
            if g.stages.is_empty() {
                out.push(StageIssue::GroupWithoutStage(g.title.clone()));
            }
            if !g.loose.is_empty() {
                out.push(StageIssue::LooseItems(g.title.clone(), g.loose.len()));
            }
            for s in &g.stages {
                let name = format!("{} ({})", s.title, g.title);
                if s.items.is_empty() {
                    out.push(StageIssue::EmptyStage(name.clone()));
                } else if s.base().ok() != Some(s.stored_base) {
                    out.push(StageIssue::BaseMismatch(name.clone()));
                } else if s.stored_base.value().is_zero() {
                    out.push(StageIssue::ZeroStage(name.clone()));
                }
                if !s.has_criterion {
                    out.push(StageIssue::NoCriterion(name));
                }
            }
        }
        if self.incidences > 0 {
            out.push(StageIssue::Incidences(self.incidences));
        }
        out
    }

    /// Preço global = soma exata dos valores-base das etapas. O rateio interno não entra.
    pub fn global_price(&self) -> Result<Money, ServiceError> {
        sum(self.stages().map(|(_, s)| s.stored_base))
    }

    /// A soma das etapas fecha o total contratado (soma dos itens), sem diferença.
    pub fn closes(&self, contract_total: Money) -> bool {
        self.issues().is_empty() && self.global_price().ok() == Some(contract_total)
    }

    /// Peso de cada etapa no preço global, em percentuais que somam exatamente 100 pelos
    /// maiores restos (`scale` 2 para exibir).
    pub fn weights(&self, scale: u32) -> Result<Allocation, ServiceError> {
        let rows: Vec<(String, Money)> = self
            .stages()
            .map(|(_, s)| (s.id.clone(), s.stored_base))
            .collect();
        participation(&rows, scale)
    }
}

/// Participação de cada item na própria etapa: informação para conferência, que não soma
/// ao contrato nem à etapa.
pub fn internal_shares(stage: &Stage, scale: u32) -> Result<Allocation, ServiceError> {
    let rows: Vec<(String, Money)> = stage
        .items
        .iter()
        .map(|i| (i.id.clone(), i.total))
        .collect();
    participation(&rows, scale)
}

/// Situação da base econômica da etapa.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BaseState {
    /// Rascunho: só o critério de entrega muda; a estrutura vem da base incluída.
    Open,
    /// Enviado ou formalizado: registro definitivo, sem medição ainda.
    Definitive,
    /// Depois da primeira medição (issue 33): base e composição congeladas.
    Measured,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum FreezeError {
    #[error(
        "O contrato já foi enviado ou formalizado: o valor-base e os itens da etapa são definitivos. A mudança segue por aditivo, em etapa própria."
    )]
    Definitive,
    #[error(
        "A etapa já foi medida: o valor-base e a composição ficam congelados. Acréscimo vira suplemento formal com valor próprio, sem reprecificar a etapa medida."
    )]
    Measured,
    #[error(
        "O suplemento formal só existe para contrato formalizado; no rascunho, corrija a base no orçamento."
    )]
    NotFormalized,
    #[error("O suplemento precisa de valor maior que zero.")]
    NoValue,
}

/// Mudança direta do valor-base ou dos itens da etapa.
pub fn change_base(state: BaseState) -> Result<(), FreezeError> {
    match state {
        BaseState::Open => Ok(()),
        BaseState::Definitive => Err(FreezeError::Definitive),
        BaseState::Measured => Err(FreezeError::Measured),
    }
}

/// Plano de suplemento formal (interface para a issue 40): a etapa original fica como
/// está e o acréscimo vira segmento próprio, somado ao preço global.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupplementPlan {
    pub stage_id: String,
    pub original_base: Money,
    pub supplement: Money,
    pub global_after: Money,
}

pub fn plan_supplement(
    state: BaseState,
    stage: &Stage,
    supplement: Money,
    global_now: Money,
) -> Result<SupplementPlan, FreezeError> {
    if state == BaseState::Open {
        return Err(FreezeError::NotFormalized);
    }
    if supplement.value().is_zero() {
        return Err(FreezeError::NoValue);
    }
    let global_after = sum([global_now, supplement]).map_err(|_| FreezeError::NoValue)?;
    Ok(SupplementPlan {
        stage_id: stage.id.clone(),
        original_base: stage.stored_base,
        supplement,
        global_after,
    })
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RegimeError {
    #[error(
        "O regime não muda depois do envio, da formalização ou de medição. A troca exige revisão formal do contrato, com análise de impacto e histórico preservado, em etapa própria."
    )]
    FormalRevision,
}

/// Troca de regime: livre só no rascunho, sem efeitos; depois disso exige revisão formal.
pub fn change_regime(from: Regime, to: Regime, has_effects: bool) -> Result<(), RegimeError> {
    if from != to && has_effects {
        return Err(RegimeError::FormalRevision);
    }
    Ok(())
}

/// Critério de entrega como digitado: de 10 a 1.000 caracteres, numa linha.
pub fn criterion(text: &str) -> Option<String> {
    let t = text.trim();
    let n = t.chars().count();
    if (CRITERION_MIN..=CRITERION_MAX).contains(&n) && !t.chars().any(char::is_control) {
        Some(t.to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn m(v: &str) -> Money {
        Money::from_str(v).unwrap()
    }
    fn line(id: &str, v: &str) -> StageLine {
        StageLine {
            id: id.into(),
            total: m(v),
        }
    }
    fn stage(id: &str, items: Vec<StageLine>, criterion: bool) -> Stage {
        let stored_base = sum(items.iter().map(|i| i.total)).unwrap();
        Stage {
            id: id.into(),
            title: format!("Etapa {id}"),
            items,
            stored_base,
            has_criterion: criterion,
        }
    }
    fn group(id: &str, stages: Vec<Stage>) -> Group {
        Group {
            id: id.into(),
            title: format!("Grupo {id}"),
            stages,
            loose: vec![],
        }
    }
    fn ready() -> Structure {
        Structure {
            groups: vec![
                group(
                    "g1",
                    vec![
                        stage("e1", vec![line("a", "100.00"), line("b", "0.01")], true),
                        stage("e2", vec![line("c", "100.00")], true),
                    ],
                ),
                group("g2", vec![stage("e3", vec![line("d", "100.00")], true)]),
            ],
            incidences: 0,
        }
    }

    #[test]
    fn ready_structure_closes_the_global_price() {
        let s = ready();
        assert!(s.issues().is_empty());
        assert_eq!(s.global_price().unwrap(), m("300.01"));
        assert!(s.closes(m("300.01")));
        assert!(!s.closes(m("300.02")));
    }

    #[test]
    fn group_without_stage_empty_stage_and_loose_items_are_inconsistent() {
        let mut s = ready();
        s.groups.push(group("g3", vec![]));
        assert_eq!(
            s.issues(),
            [StageIssue::GroupWithoutStage("Grupo g3".into())]
        );
        let mut s = ready();
        s.groups[1].stages.push(stage("e4", vec![], true));
        assert_eq!(
            s.issues(),
            [StageIssue::EmptyStage("Etapa e4 (Grupo g2)".into())]
        );
        let mut s = ready();
        s.groups[0].loose.push(line("x", "5.00"));
        assert_eq!(s.issues(), [StageIssue::LooseItems("Grupo g1".into(), 1)]);
        // Item fora de etapa também não fecha: a soma das etapas fica menor que o total.
        assert!(!s.closes(m("305.01")));
        assert!(
            Structure::default()
                .issues()
                .contains(&StageIssue::NoStages)
        );
    }

    #[test]
    fn criterion_zero_value_mismatch_and_incidence_block_measurement() {
        let mut s = ready();
        s.groups[0].stages[1].has_criterion = false;
        s.groups[1].stages[0] = stage("e3", vec![line("d", "0.00")], true);
        s.groups[0].stages[0].stored_base = m("99.00");
        s.incidences = 1;
        assert_eq!(
            s.issues(),
            [
                StageIssue::BaseMismatch("Etapa e1 (Grupo g1)".into()),
                StageIssue::NoCriterion("Etapa e2 (Grupo g1)".into()),
                StageIssue::ZeroStage("Etapa e3 (Grupo g2)".into()),
                StageIssue::Incidences(1),
            ]
        );
    }

    #[test]
    fn internal_decomposition_does_not_add_value_again() {
        let s = ready();
        let e1 = &s.groups[0].stages[0];
        let shares = internal_shares(e1, 2).unwrap();
        let total: Vec<String> = shares
            .parts
            .iter()
            .map(|p| p.value.fixed_text(2).unwrap())
            .collect();
        assert_eq!(total, ["99.99", "0.01"]);
        // O preço global é a soma das etapas; somar também as linhas da decomposição
        // dobraria o valor, e a estrutura não faz isso.
        let lines = sum(s
            .stages()
            .flat_map(|(_, x)| x.items.iter().map(|i| i.total)))
        .unwrap();
        assert_eq!(s.global_price().unwrap(), lines);
    }

    #[test]
    fn weights_sum_one_hundred_with_the_residual_by_largest_remainder() {
        let s = Structure {
            groups: vec![group(
                "g1",
                vec![
                    stage("e1", vec![line("a", "1.00")], true),
                    stage("e2", vec![line("b", "1.00")], true),
                    stage("e3", vec![line("c", "1.00")], true),
                ],
            )],
            incidences: 0,
        };
        let w = s.weights(2).unwrap();
        let shown: Vec<(String, bool)> = w
            .parts
            .iter()
            .map(|p| (p.value.fixed_text(2).unwrap(), p.received_residual))
            .collect();
        assert_eq!(
            shown,
            [
                ("33.34".into(), true),
                ("33.33".into(), false),
                ("33.33".into(), false)
            ]
        );
    }

    #[test]
    fn base_freezes_after_measurement_and_supplement_keeps_the_stage() {
        let s = ready();
        let e1 = &s.groups[0].stages[0];
        assert!(change_base(BaseState::Open).is_ok());
        assert_eq!(
            change_base(BaseState::Definitive),
            Err(FreezeError::Definitive)
        );
        assert_eq!(change_base(BaseState::Measured), Err(FreezeError::Measured));
        assert_eq!(
            plan_supplement(BaseState::Open, e1, m("10.00"), m("300.01")),
            Err(FreezeError::NotFormalized)
        );
        assert_eq!(
            plan_supplement(BaseState::Measured, e1, m("0"), m("300.01")),
            Err(FreezeError::NoValue)
        );
        let p = plan_supplement(BaseState::Measured, e1, m("10.00"), m("300.01")).unwrap();
        assert_eq!(p.original_base, m("100.01"));
        assert_eq!(p.global_after, m("310.01"));
    }

    #[test]
    fn unit_price_does_not_become_global_after_effects() {
        assert!(change_regime(Regime::UnitPrice, Regime::GlobalPrice, false).is_ok());
        assert_eq!(
            change_regime(Regime::UnitPrice, Regime::GlobalPrice, true),
            Err(RegimeError::FormalRevision)
        );
        assert_eq!(
            change_regime(Regime::GlobalPrice, Regime::UnitPrice, true),
            Err(RegimeError::FormalRevision)
        );
        assert!(change_regime(Regime::GlobalPrice, Regime::GlobalPrice, true).is_ok());
    }

    #[test]
    fn criterion_text_limits() {
        assert_eq!(criterion("  curto "), None);
        assert_eq!(
            criterion(" Laje concretada e liberada "),
            Some("Laje concretada e liberada".into())
        );
        assert_eq!(criterion("Linha um\nlinha dois"), None);
        assert!(criterion(&"a".repeat(1000)).is_some());
        assert!(criterion(&"a".repeat(1001)).is_none());
    }
}
