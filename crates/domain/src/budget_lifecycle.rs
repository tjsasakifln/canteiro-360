//! Revisões e decisões orçamentárias. O serviço recebe fatos autenticados e os
//! persiste junto do snapshot imutável, com a versão esperada no mesmo ato.
use crate::{
    ActorId, EntityId,
    budgets::{BudgetError, BudgetRevision, BudgetState, BudgetVariation, bounded},
    catalogs::CatalogEdition,
    decimal::{DecimalError, ExactDecimal, Factor, Money, UnitPrice},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum BudgetLifecycleError {
    #[error("A revisão mudou. Abra uma nova prévia antes de confirmar.")]
    Stale,
    #[error("O orçamento atingiu o limite de revisões.")]
    RevisionLimit,
    #[error("A ação não está disponível no estado atual do orçamento.")]
    State,
    #[error("Selecione serviços existentes sem repetição, ou escolha explicitamente todos.")]
    Selection,
    #[error("Confira a fonte, a competência e o fator positivo de atualização.")]
    Index,
    #[error(
        "A edição escolhida não atualiza uma fonte existente com códigos e unidades compatíveis."
    )]
    Catalog,
    #[error("Resolva as pendências impeditivas da conferência.")]
    Checklist,
    #[error("A aprovação exige alçada vigente e respeito à segregação de quem propõe e aprova.")]
    Authority,
    #[error("Esta revisão está vinculada a contrato e não pode ser desaprovada.")]
    ContractLinked,
    #[error("Informe o motivo de devolver ou desaprovar.")]
    Reason,
    #[error(transparent)]
    Budget(#[from] BudgetError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceIndex {
    pub source: String,
    pub competence: String,
    pub factor: ExactDecimal,
}

impl PriceIndex {
    pub fn validate(&self) -> Result<(), BudgetLifecycleError> {
        let bytes = self.competence.as_bytes();
        if !bounded(&self.source, 240)
            || bytes.len() != 7
            || bytes[4] != b'-'
            || !bytes[..4].iter().all(u8::is_ascii_digit)
            || !bytes[5..].iter().all(u8::is_ascii_digit)
            || !self.competence[..4]
                .parse::<u16>()
                .is_ok_and(|year| (1900..=9999).contains(&year))
            || !self.competence[5..]
                .parse::<u8>()
                .is_ok_and(|month| (1..=12).contains(&month))
            || self.factor <= ExactDecimal::ZERO
            || Factor::new(self.factor).is_err()
        {
            return Err(BudgetLifecycleError::Index);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceAdjustment {
    pub base_price: UnitPrice,
    pub previous_price: UnitPrice,
    pub index: PriceIndex,
}

impl PriceAdjustment {
    pub fn adjusted_price(&self) -> Result<UnitPrice, BudgetLifecycleError> {
        self.index.validate()?;
        Ok(UnitPrice::new(
            self.previous_price
                .value()
                .checked_mul(self.index.factor)?
                .round_away(6)?,
        )?)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "reach", content = "line_ids")]
pub enum PriceSelection {
    Selected(Vec<String>),
    All,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PriceChange {
    pub line_id: String,
    pub catalog_id: Option<String>,
    pub before_edition: Option<u32>,
    pub after_edition: Option<u32>,
    pub before_price: UnitPrice,
    pub after_price: UnitPrice,
    pub before_amount: Money,
    pub after_amount: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RevisionDifference {
    pub before_total: Money,
    pub after_total: Money,
    pub delta: Money,
    pub changes: Vec<PriceChange>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RevisionPlan {
    pub source_revision: u32,
    pub snapshot: BudgetRevision,
    pub difference: RevisionDifference,
}

fn next_revision(
    source: &BudgetRevision,
    expected: u32,
    target: BudgetState,
) -> Result<BudgetRevision, BudgetLifecycleError> {
    if source.revision != expected || expected == 0 {
        return Err(BudgetLifecycleError::Stale);
    }
    let mut result = source.clone();
    result.revision = expected
        .checked_add(1)
        .ok_or(BudgetLifecycleError::RevisionLimit)?;
    result.status = target;
    Ok(result)
}

fn ensure_editable(source: &BudgetRevision) -> Result<(), BudgetLifecycleError> {
    if !source.status.is_editable() {
        return Err(BudgetLifecycleError::State);
    }
    Ok(())
}

fn plan(
    source: &BudgetRevision,
    snapshot: BudgetRevision,
) -> Result<RevisionPlan, BudgetLifecycleError> {
    let before_total = source.summarize()?.total;
    let after_total = snapshot.summarize()?.total;
    let mut changes = Vec::new();
    for (before, after) in source.lines.iter().zip(&snapshot.lines) {
        if before.price != after.price
            || before.catalog_edition != after.catalog_edition
            || before.price_adjustment != after.price_adjustment
        {
            changes.push(PriceChange {
                line_id: before.id.clone(),
                catalog_id: before.catalog_id.clone(),
                before_edition: before.catalog_edition,
                after_edition: after.catalog_edition,
                before_price: before.price,
                after_price: after.price,
                before_amount: before.total()?,
                after_amount: after.total()?,
            });
        }
    }
    Ok(RevisionPlan {
        source_revision: source.revision,
        snapshot,
        difference: RevisionDifference {
            before_total,
            after_total,
            delta: Money::new(after_total.value().checked_sub(before_total.value())?)?,
            changes,
        },
    })
}

/// Cria uma revisão temporal em preparação sem reaproveitar aprovação.
pub fn duplicate(
    source: &BudgetRevision,
    expected: u32,
) -> Result<RevisionPlan, BudgetLifecycleError> {
    let next = next_revision(source, expected, BudgetState::Draft)?;
    plan(source, next)
}

/// Abre uma variação de escopo nova, sem transformar uma revisão temporal em obra distinta.
pub fn create_variation(
    source: &BudgetRevision,
    expected: u32,
    variation: BudgetVariation,
) -> Result<RevisionPlan, BudgetLifecycleError> {
    ensure_editable(source)?;
    let mut next = next_revision(source, expected, BudgetState::Draft)?;
    next.variations.push(variation);
    plan(source, next)
}

/// As edições selecionadas devem vir da consulta a edições publicadas, na
/// mesma empresa e escopo. Unidades incompatíveis e preços omissos bloqueiam
/// o lote; serviços de fontes não selecionadas permanecem como estavam.
pub fn refresh_catalog_prices(
    source: &BudgetRevision,
    expected: u32,
    editions: &[CatalogEdition],
) -> Result<RevisionPlan, BudgetLifecycleError> {
    let mut next = next_revision(source, expected, BudgetState::Draft)?;
    let mut by_catalog = BTreeMap::new();
    for edition in editions {
        if edition.edition == 0
            || edition.source.validate().is_err()
            || by_catalog
                .insert(edition.catalog_id.as_str(), edition)
                .is_some()
        {
            return Err(BudgetLifecycleError::Catalog);
        }
    }
    let mut used = BTreeSet::new();
    for line in &mut next.lines {
        let Some((catalog, current)) = line.catalog_id.as_deref().zip(line.catalog_edition) else {
            continue;
        };
        let Some(edition) = by_catalog.get(catalog) else {
            continue;
        };
        if edition.edition < current {
            return Err(BudgetLifecycleError::Catalog);
        }
        if edition.edition == current {
            continue;
        }
        let replacement = edition
            .items
            .get(&line.code)
            .filter(|item| item.code == line.code && item.unit == line.unit)
            .ok_or(BudgetLifecycleError::Catalog)?;
        line.price = replacement.price;
        line.catalog_edition = Some(edition.edition);
        line.price_adjustment = None;
        used.insert(catalog);
    }
    if used.is_empty() || used.len() != by_catalog.len() {
        return Err(BudgetLifecycleError::Catalog);
    }
    plan(source, next)
}

/// Um índice modifica somente os serviços da escolha informada. O preço de
/// catálogo continua identificado como base histórica à parte do valor adotado.
pub fn apply_price_index(
    source: &BudgetRevision,
    expected: u32,
    index: &PriceIndex,
    selection: &PriceSelection,
) -> Result<RevisionPlan, BudgetLifecycleError> {
    ensure_editable(source)?;
    let mut next = next_revision(source, expected, BudgetState::Draft)?;
    index.validate()?;
    let ids = match selection {
        PriceSelection::Selected(selected) => {
            let ids = selected.iter().map(String::as_str).collect::<BTreeSet<_>>();
            if ids.is_empty() || ids.len() != selected.len() || ids.len() > next.lines.len() {
                return Err(BudgetLifecycleError::Selection);
            }
            Some(ids)
        }
        PriceSelection::All => None,
    };
    let mut changed = 0;
    for line in &mut next.lines {
        if ids
            .as_ref()
            .is_some_and(|ids| !ids.contains(line.id.as_str()))
        {
            continue;
        }
        let adjustment = PriceAdjustment {
            base_price: line.catalog_base_price(),
            previous_price: line.price,
            index: index.clone(),
        };
        line.price = adjustment.adjusted_price()?;
        line.price_adjustment = Some(adjustment);
        changed += 1;
    }
    if changed == 0 || ids.is_some_and(|ids| changed != ids.len()) {
        return Err(BudgetLifecycleError::Selection);
    }
    plan(source, next)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum TechnicalRecord {
    Unclassified,
    Pending,
    Valid { document_id: EntityId, version: u32 },
    NotApplicable { basis: String },
}

/// Prepare exclusivamente a partir de registros verificados no servidor.
/// O proponente é o autor da proposta técnica, nunca o último ator por inferência.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewEvidence {
    pub proposer: ActorId,
    pub responsible_professional: Option<EntityId>,
    pub inconsistent_composition_lines: BTreeSet<String>,
    pub technical_record: TechnicalRecord,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSeverity {
    BlocksFinalization,
    BlocksApproval,
    Information,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCode {
    Structure,
    Schedule,
    NoServices,
    EmptyVariation,
    Quantity,
    Composition,
    Calculation,
    Responsible,
    TechnicalClassification,
    TechnicalDocument,
    TechnicalExemption,
}

impl ReviewCode {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Structure => "Confira os dados, códigos e variações do orçamento.",
            Self::Schedule => "Cadastre um cronograma válido, com início, prazo e rateio de 100%.",
            Self::NoServices => "Inclua ao menos um serviço no orçamento.",
            Self::EmptyVariation => "Inclua os serviços da variação de escopo.",
            Self::Quantity => "Informe a quantidade deste serviço.",
            Self::Composition => "Confira a composição ou a origem de preço deste serviço.",
            Self::Calculation => "Corrija os valores para reconciliar o total e o rateio.",
            Self::Responsible => "Identifique o profissional responsável pelo orçamento.",
            Self::TechnicalClassification => {
                "Classifique a exigência de ART ou RRT para a atividade."
            }
            Self::TechnicalDocument => "Vincule um documento técnico válido antes de aprovar.",
            Self::TechnicalExemption => {
                "A não aplicabilidade do documento técnico está fundamentada."
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReviewFinding {
    pub severity: ReviewSeverity,
    pub code: ReviewCode,
    pub line_id: Option<String>,
    pub variation_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BudgetChecklist {
    pub findings: Vec<ReviewFinding>,
    pub total: Option<Money>,
}

impl BudgetChecklist {
    pub fn can_finalize(&self) -> bool {
        !self
            .findings
            .iter()
            .any(|finding| finding.severity == ReviewSeverity::BlocksFinalization)
    }

    pub fn can_approve(&self) -> bool {
        self.findings
            .iter()
            .all(|finding| finding.severity == ReviewSeverity::Information)
    }
}

/// Não trata a falta de documento aplicável como falta de responsável. Pode
/// finalizar com ART/RRT pendente, mas não aprovar enquanto não houver evidência.
pub fn budget_checklist(source: &BudgetRevision, evidence: &ReviewEvidence) -> BudgetChecklist {
    use ReviewCode as Code;
    use ReviewSeverity as Severity;
    let mut findings = Vec::new();
    let mut push = |severity, code, line_id, variation_id| {
        findings.push(ReviewFinding {
            severity,
            code,
            line_id,
            variation_id,
        });
    };
    let schedule_valid = source
        .schedule
        .as_ref()
        .is_some_and(|schedule| schedule.calendar_periods().is_ok());
    if !schedule_valid {
        push(Severity::BlocksFinalization, Code::Schedule, None, None);
    }
    if source.lines.is_empty() {
        push(Severity::BlocksFinalization, Code::NoServices, None, None);
    }
    if evidence.responsible_professional.is_none() {
        push(Severity::BlocksFinalization, Code::Responsible, None, None);
    }
    let mut populated = BTreeSet::new();
    for line in &source.lines {
        populated.insert(line.variation_id.as_str());
        if line.quantity.value().is_zero() {
            push(
                Severity::BlocksFinalization,
                Code::Quantity,
                Some(line.id.clone()),
                Some(line.variation_id.clone()),
            );
        }
        if evidence.inconsistent_composition_lines.contains(&line.id) {
            push(
                Severity::BlocksFinalization,
                Code::Composition,
                Some(line.id.clone()),
                Some(line.variation_id.clone()),
            );
        }
    }
    if !source.lines.is_empty() {
        for variation in &source.variations {
            if !populated.contains(variation.id.as_str()) {
                push(
                    Severity::BlocksFinalization,
                    Code::EmptyVariation,
                    None,
                    Some(variation.id.clone()),
                );
            }
        }
    }
    let total = match source.summarize() {
        Ok(summary) => {
            if schedule_valid
                && let Some(schedule) = &source.schedule
                && schedule.financial_allocation(summary.total).is_err()
            {
                push(Severity::BlocksFinalization, Code::Calculation, None, None);
            }
            Some(summary.total)
        }
        Err(BudgetError::Schedule) => None,
        Err(BudgetError::Decimal(_)) => {
            push(Severity::BlocksFinalization, Code::Calculation, None, None);
            None
        }
        Err(_) => {
            push(Severity::BlocksFinalization, Code::Structure, None, None);
            None
        }
    };
    match &evidence.technical_record {
        TechnicalRecord::Unclassified => push(
            Severity::BlocksFinalization,
            Code::TechnicalClassification,
            None,
            None,
        ),
        TechnicalRecord::Pending | TechnicalRecord::Valid { version: 0, .. } => {
            push(
                Severity::BlocksApproval,
                Code::TechnicalDocument,
                None,
                None,
            );
        }
        TechnicalRecord::Valid { .. } => {}
        TechnicalRecord::NotApplicable { basis } if bounded(basis, 2000) => {
            push(Severity::Information, Code::TechnicalExemption, None, None);
        }
        TechnicalRecord::NotApplicable { .. } => push(
            Severity::BlocksFinalization,
            Code::TechnicalClassification,
            None,
            None,
        ),
    }
    BudgetChecklist { findings, total }
}

pub fn begin_review(
    source: &BudgetRevision,
    expected: u32,
) -> Result<BudgetRevision, BudgetLifecycleError> {
    if source.status != BudgetState::Draft {
        return Err(BudgetLifecycleError::State);
    }
    let next = next_revision(source, expected, BudgetState::Review)?;
    next.validate()?;
    Ok(next)
}

pub fn finalize(
    source: &BudgetRevision,
    expected: u32,
    evidence: &ReviewEvidence,
) -> Result<BudgetRevision, BudgetLifecycleError> {
    let next = next_revision(source, expected, BudgetState::Finalized)?;
    if source.status != BudgetState::Review {
        return Err(BudgetLifecycleError::State);
    }
    if !budget_checklist(source, evidence).can_finalize() {
        return Err(BudgetLifecycleError::Checklist);
    }
    Ok(next)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BudgetApprovalAuthorization {
    pub actor: ActorId,
    pub authorized_quorum: bool,
    pub segregate_proposer: bool,
}

pub fn approve(
    source: &BudgetRevision,
    expected: u32,
    evidence: &ReviewEvidence,
    authorization: &BudgetApprovalAuthorization,
) -> Result<BudgetRevision, BudgetLifecycleError> {
    let next = next_revision(source, expected, BudgetState::Approved)?;
    if source.status != BudgetState::Finalized {
        return Err(BudgetLifecycleError::State);
    }
    if !authorization.authorized_quorum
        || authorization.segregate_proposer && authorization.actor == evidence.proposer
    {
        return Err(BudgetLifecycleError::Authority);
    }
    if !budget_checklist(source, evidence).can_approve() {
        return Err(BudgetLifecycleError::Checklist);
    }
    Ok(next)
}

/// O vínculo deve ser consultado na mesma transação que protege a revisão-base.
pub fn return_to_review(
    source: &BudgetRevision,
    expected: u32,
    contract_linked: bool,
    reason: &str,
) -> Result<BudgetRevision, BudgetLifecycleError> {
    let next = next_revision(source, expected, BudgetState::Review)?;
    if !matches!(
        source.status,
        BudgetState::Finalized | BudgetState::Approved
    ) {
        return Err(BudgetLifecycleError::State);
    }
    if contract_linked {
        return Err(BudgetLifecycleError::ContractLinked);
    }
    if !bounded(reason, 2000) || reason.chars().count() < 5 {
        return Err(BudgetLifecycleError::Reason);
    }
    next.validate()?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        budget_csv::{
            FORMAT_VERSION, FORMAT_VERSION_WITH_INDEX, NumberLocale, export_csv, import_format,
            preview_import,
        },
        budgets::{BudgetLine, BudgetSchedule, PeriodBasis},
        catalogs::{CatalogItem, CostCategory, CostSource},
        units::MeasureUnit,
    };

    fn entity(n: u8) -> EntityId {
        format!("{n:032x}").parse().unwrap()
    }

    fn actor(n: u8) -> ActorId {
        format!("{n:032x}").parse().unwrap()
    }

    fn budget() -> BudgetRevision {
        BudgetRevision {
            budget_id: "orcamento-obra".into(),
            revision: 7,
            status: BudgetState::Review,
            responsible_id: actor(1),
            variations: vec![BudgetVariation {
                id: "obra1".into(),
                work_id: entity(1),
                scope: "Reforma térreo".into(),
            }],
            lines: vec![
                BudgetLine {
                    id: "servico1".into(),
                    variation_id: "obra1".into(),
                    group: "Estrutura".into(),
                    stage: "Fundações".into(),
                    substage: "Escavação".into(),
                    code: "ESC".into(),
                    description: "Escavação manual".into(),
                    unit: MeasureUnit::CubicMetre,
                    quantity: "2".parse().unwrap(),
                    price: "10".parse().unwrap(),
                    catalog_id: Some("custos".into()),
                    catalog_edition: Some(1),
                    price_adjustment: None,
                },
                BudgetLine {
                    id: "servico2".into(),
                    variation_id: "obra1".into(),
                    group: "Canteiro".into(),
                    stage: "Mobilização".into(),
                    substage: "Instalação".into(),
                    code: "MOB".into(),
                    description: "Mobilização de canteiro".into(),
                    unit: MeasureUnit::SquareMetre,
                    quantity: "1".parse().unwrap(),
                    price: "100".parse().unwrap(),
                    catalog_id: None,
                    catalog_edition: None,
                    price_adjustment: None,
                },
            ],
            schedule: Some(
                BudgetSchedule::linear(
                    "2027-01-01".parse().unwrap(),
                    90,
                    PeriodBasis::Fixed30Days,
                    3,
                )
                .unwrap(),
            ),
        }
    }

    fn edition(unit: MeasureUnit) -> CatalogEdition {
        CatalogEdition::assemble(
            "custos".into(),
            2,
            "2027-02-15".parse().unwrap(),
            CostSource {
                title: "Custos de referência".into(),
                organization: "Empresa Exemplo".into(),
                license: "Uso autorizado".into(),
                locality: "SC".into(),
                tax_regime: "Com desoneração".into(),
                competence: "2027-02".into(),
            },
            vec![CatalogItem {
                code: "ESC".into(),
                description: "Escavação manual".into(),
                category: CostCategory::Service,
                unit,
                price: "11".parse().unwrap(),
            }],
        )
        .unwrap()
    }

    fn index() -> PriceIndex {
        PriceIndex {
            source: "Índice adotado na revisão".into(),
            competence: "2027-02".into(),
            factor: "1.10".parse().unwrap(),
        }
    }

    fn evidence(technical_record: TechnicalRecord) -> ReviewEvidence {
        ReviewEvidence {
            proposer: actor(1),
            responsible_professional: Some(entity(4)),
            inconsistent_composition_lines: BTreeSet::new(),
            technical_record,
        }
    }

    fn approval(actor: ActorId) -> BudgetApprovalAuthorization {
        BudgetApprovalAuthorization {
            actor,
            authorized_quorum: true,
            segregate_proposer: true,
        }
    }

    #[test]
    fn duplication_and_price_refresh_preserve_origin_and_are_different_acts() {
        let mut source = budget();
        source.status = BudgetState::Approved;
        let unchanged = source.clone();
        let copy = duplicate(&source, 7).unwrap();
        let refresh =
            refresh_catalog_prices(&source, 7, &[edition(MeasureUnit::CubicMetre)]).unwrap();
        assert_eq!(source, unchanged);
        assert_eq!(copy.snapshot.status, BudgetState::Draft);
        assert_eq!(refresh.snapshot.status, BudgetState::Draft);
        assert_eq!(copy.source_revision, 7);
        assert_eq!(refresh.snapshot.revision, 8);
        assert_eq!(copy.snapshot.variations, source.variations);
        assert_eq!(refresh.snapshot.schedule, source.schedule);
        assert_eq!(copy.snapshot.lines[0].price, "10".parse().unwrap());
        assert_eq!(refresh.snapshot.lines[0].price, "11".parse().unwrap());
        assert_eq!(refresh.snapshot.lines[0].catalog_edition, Some(2));
        assert_eq!(refresh.snapshot.lines[1], source.lines[1]);
        assert_eq!(refresh.difference.before_total.to_string(), "120.00");
        assert_eq!(refresh.difference.after_total.to_string(), "122.00");
        assert_eq!(refresh.difference.delta.to_string(), "2.00");
        assert_eq!(refresh.difference.changes.len(), 1);
        assert_eq!(refresh.difference.changes[0].line_id, "servico1");
        assert!(copy.difference.changes.is_empty());
    }

    #[test]
    fn stale_and_incompatible_catalog_actions_fail_without_mutating_source() {
        let source = budget();
        let mut missing = edition(MeasureUnit::CubicMetre);
        missing.items.clear();
        assert_eq!(duplicate(&source, 6), Err(BudgetLifecycleError::Stale));
        for selected in [
            vec![],
            vec![edition(MeasureUnit::SquareMetre)],
            vec![missing],
            vec![
                edition(MeasureUnit::CubicMetre),
                edition(MeasureUnit::CubicMetre),
            ],
        ] {
            assert_eq!(
                refresh_catalog_prices(&source, 7, &selected),
                Err(BudgetLifecycleError::Catalog)
            );
        }
        assert_eq!(source, budget());
    }

    #[test]
    fn index_selection_is_explicit_and_original_catalog_price_is_preserved() {
        let source = budget();
        let selected = apply_price_index(
            &source,
            7,
            &index(),
            &PriceSelection::Selected(vec!["servico1".into()]),
        )
        .unwrap();
        assert_eq!(selected.snapshot.lines[0].price, "11".parse().unwrap());
        assert_eq!(
            selected.snapshot.lines[0].catalog_base_price(),
            "10".parse().unwrap()
        );
        let official = BTreeMap::from([(
            ("custos".into(), 1, "ESC".into()),
            (MeasureUnit::CubicMetre, "10".parse().unwrap()),
        )]);
        assert!(
            selected
                .snapshot
                .validate_catalog_references(&official)
                .is_ok()
        );
        assert_eq!(selected.snapshot.lines[1], source.lines[1]);
        assert_eq!(selected.difference.changes.len(), 1);
        assert!(
            selected
                .snapshot
                .validate_adjustment_lineage(Some(&source))
                .is_err()
        );
        let all = apply_price_index(&source, 7, &index(), &PriceSelection::All).unwrap();
        assert_eq!(all.snapshot.lines[1].price, "110".parse().unwrap());
        assert_eq!(all.difference.changes.len(), 2);
        assert_eq!(all.difference.after_total.to_string(), "132.00");
        for selection in [
            vec![],
            vec!["servico1".into(), "servico1".into()],
            vec!["servico1".into(), "inexistente".into()],
        ] {
            assert_eq!(
                apply_price_index(&source, 7, &index(), &PriceSelection::Selected(selection)),
                Err(BudgetLifecycleError::Selection)
            );
        }
        let mut approved = source.clone();
        approved.status = BudgetState::Approved;
        assert_eq!(
            apply_price_index(&approved, 7, &index(), &PriceSelection::All),
            Err(BudgetLifecycleError::State)
        );
        assert_eq!(source, budget());
    }

    #[test]
    fn adjustment_rounds_a_unit_price_to_six_places_and_rejects_invalid_factors() {
        let mut source = budget();
        source.lines[1].price = "0.000001".parse().unwrap();
        let mut low = index();
        low.factor = "0.5".parse().unwrap();
        let result = apply_price_index(
            &source,
            7,
            &low,
            &PriceSelection::Selected(vec!["servico2".into()]),
        )
        .unwrap();
        assert_eq!(result.snapshot.lines[1].price, "0.000001".parse().unwrap());
        for invalid in ["0", "-1", "0.00000000001"] {
            low.factor = invalid.parse().unwrap();
            assert_eq!(
                apply_price_index(&source, 7, &low, &PriceSelection::All),
                Err(BudgetLifecycleError::Index)
            );
        }
        low.factor = "1.2".parse().unwrap();
        low.competence = "2027-00".into();
        assert_eq!(
            apply_price_index(&source, 7, &low, &PriceSelection::All),
            Err(BudgetLifecycleError::Index)
        );
    }

    #[test]
    fn exports_and_reimports_the_exact_price_memory_without_permitting_rewrite() {
        let source = budget();
        let changed = apply_price_index(&source, 7, &index(), &PriceSelection::All)
            .unwrap()
            .snapshot;
        for locale in [NumberLocale::Canonical, NumberLocale::PtBr] {
            let csv = export_csv(&changed, locale).unwrap();
            assert_eq!(import_format(&csv), Some(FORMAT_VERSION_WITH_INDEX));
            assert_eq!(preview_import(&csv, locale).unwrap(), changed);
            let mislabeled = csv.replacen(FORMAT_VERSION_WITH_INDEX, FORMAT_VERSION, 1);
            assert!(preview_import(&mislabeled, locale).is_err());
            assert_eq!(
                import_format(&export_csv(&source, locale).unwrap()),
                Some(FORMAT_VERSION)
            );
            let xlsx = crate::budget_xlsx::export_from_csv(&csv, locale).unwrap();
            assert_eq!(
                crate::budget_xlsx::preview_import_with_format(&xlsx).unwrap(),
                (
                    changed.clone(),
                    locale,
                    crate::budget_xlsx::XLSX_VERSION_WITH_INDEX
                )
            );
        }
        let mut changed_price = changed.clone();
        changed_price.lines[0]
            .price_adjustment
            .as_mut()
            .unwrap()
            .base_price = "120".parse().unwrap();
        assert!(
            changed_price
                .validate_adjustment_lineage(Some(&changed))
                .is_err()
        );
        assert!(changed.validate_adjustment_lineage(None).is_err());
        assert!(changed.validate_adjustment_lineage(Some(&changed)).is_ok());
    }

    #[test]
    fn variation_creation_changes_scope_but_duplicate_only_changes_revision() {
        let source = budget();
        let variation = BudgetVariation {
            id: "obra2".into(),
            work_id: entity(2),
            scope: "Ampliação cobertura".into(),
        };
        let next = create_variation(&source, 7, variation.clone())
            .unwrap()
            .snapshot;
        assert_eq!(
            next.variations,
            vec![source.variations[0].clone(), variation.clone()]
        );
        assert_eq!(next.lines, source.lines);
        assert!(create_variation(&next, 8, variation).is_err());
        assert_eq!(
            duplicate(&source, 7).unwrap().snapshot.variations,
            source.variations
        );
    }

    #[test]
    fn finalization_reports_line_specific_inconsistency_and_missing_schedule_or_responsible() {
        let mut source = budget();
        let mut facts = evidence(TechnicalRecord::Pending);
        source.lines[0].quantity = "0".parse().unwrap();
        source.schedule = None;
        facts.responsible_professional = None;
        facts.inconsistent_composition_lines = BTreeSet::from(["servico2".into()]);
        let checklist = budget_checklist(&source, &facts);
        assert!(!checklist.can_finalize());
        for (code, line) in [
            (ReviewCode::Schedule, None),
            (ReviewCode::Responsible, None),
            (ReviewCode::Quantity, Some("servico1")),
            (ReviewCode::Composition, Some("servico2")),
        ] {
            assert!(checklist.findings.iter().any(|finding| {
                finding.code == code
                    && finding.line_id.as_deref() == line
                    && finding.severity == ReviewSeverity::BlocksFinalization
            }));
        }
        assert_eq!(
            finalize(&source, 7, &facts),
            Err(BudgetLifecycleError::Checklist)
        );
    }

    #[test]
    fn approve_only_the_finalized_current_revision_and_valid_technical_record() {
        let source = budget();
        let pending = evidence(TechnicalRecord::Pending);
        let valid = evidence(TechnicalRecord::Valid {
            document_id: entity(5),
            version: 4,
        });
        assert!(budget_checklist(&source, &pending).can_finalize());
        assert!(!budget_checklist(&source, &pending).can_approve());
        assert_eq!(
            approve(&source, 7, &valid, &approval(actor(2))),
            Err(BudgetLifecycleError::State)
        );
        let finalized = finalize(&source, 7, &pending).unwrap();
        assert_eq!(finalized.status, BudgetState::Finalized);
        assert_eq!(
            approve(&finalized, 7, &valid, &approval(actor(2))),
            Err(BudgetLifecycleError::Stale)
        );
        assert_eq!(
            approve(&finalized, 8, &pending, &approval(actor(2))),
            Err(BudgetLifecycleError::Checklist)
        );
        assert_eq!(
            approve(&finalized, 8, &valid, &approval(actor(1))),
            Err(BudgetLifecycleError::Authority)
        );
        let mut no_quorum = approval(actor(2));
        no_quorum.authorized_quorum = false;
        assert_eq!(
            approve(&finalized, 8, &valid, &no_quorum),
            Err(BudgetLifecycleError::Authority)
        );
        let approved = approve(&finalized, 8, &valid, &approval(actor(2))).unwrap();
        assert_eq!(approved.status, BudgetState::Approved);
        assert_eq!(approved.revision, 9);
        assert_eq!(approved.lines, source.lines);
        assert_eq!(approved.schedule, source.schedule);
        assert_eq!(source.status, BudgetState::Review);
    }

    #[test]
    fn deapproval_requires_reason_and_no_contract_and_freezes_earlier_snapshot() {
        let mut source = budget();
        source.status = BudgetState::Approved;
        assert_eq!(
            return_to_review(&source, 7, true, "Ajuste dos dados de escopo"),
            Err(BudgetLifecycleError::ContractLinked)
        );
        assert_eq!(
            return_to_review(&source, 7, false, ""),
            Err(BudgetLifecycleError::Reason)
        );
        let resumed = return_to_review(&source, 7, false, "Ajuste dos dados de escopo").unwrap();
        assert_eq!(source.status, BudgetState::Approved);
        assert_eq!(resumed.status, BudgetState::Review);
        assert_eq!(resumed.revision, 8);
        assert_eq!(resumed.lines, source.lines);
    }
}
