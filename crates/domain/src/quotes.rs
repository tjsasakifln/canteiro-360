//! Cotações privadas de uma variação orçamentária imutável. ORC23.
//!
//! O serviço fornece a revisão atual carregada no escopo, o ator autenticado,
//! os documentos autorizados e o relógio do servidor. Nunca desserializar uma
//! solicitação ou proposta persistida a partir do corpo enviado pelo navegador.

use crate::{
    ActorId, CivilDate, EntityId, EntityVersion, UtcInstant,
    access::{
        AccessAction, AccessError, AccessGrant, AccessScope, ApprovalContext, ApprovalRule,
        MonetaryImpact, RecordedApproval, ScopeKind, approval_quorum,
    },
    budget_csv::{csv_row, safe},
    budgets::{BudgetError, BudgetRevision, bounded},
    decimal::{DecimalError, ExactDecimal, Money, Quantity, UnitPrice},
    units::MeasureUnit,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_ITEMS: usize = 10_000;
const MAX_INVITEES: usize = 100;
const MAX_ATTACHMENTS: usize = 20;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum QuoteError {
    #[error("Confira os dados da solicitação e os limites de itens, fornecedores e datas.")]
    InvalidRequest,
    #[error("A solicitação não está disponível para esta pessoa.")]
    NotInvited,
    #[error("O escopo mudou. Envie nova solicitação e peça uma proposta para a revisão atual.")]
    StaleScope,
    #[error("O período de envio de propostas está encerrado ou ainda não começou.")]
    SubmissionClosed,
    #[error("Confira os itens, o prazo, a validade e as exclusões da proposta.")]
    InvalidProposal,
    #[error("Um documento não pertence à proposta ou não está autorizado para este fornecedor.")]
    InvalidAttachment,
    #[error("Não foi possível comparar as propostas da mesma solicitação. Atualize a consulta.")]
    InvalidComparison,
    #[error("Use uma proposta válida que contemple todos os itens da solicitação.")]
    IncompleteProposal,
    #[error("Antes de escolher, registre o motivo e confirme a leitura das exclusões.")]
    MissingJustification,
    #[error("A escolha ainda precisa das aprovações exigidas pela alçada.")]
    InsufficientApprovals,
    #[error("Um item contém texto incompatível com planilhas. Corrija o item antes de exportar.")]
    UnsafeExport,
    #[error(transparent)]
    Budget(#[from] BudgetError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
    #[error(transparent)]
    Access(#[from] AccessError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteKey {
    pub id: EntityId,
    pub version: EntityVersion,
}

/// Revisão e escopo são verificados no servidor, além da organização e da obra.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteSource {
    pub scope: AccessScope,
    pub budget_id: String,
    pub revision: u32,
    pub variation_id: String,
    pub work_id: EntityId,
}

impl QuoteSource {
    pub fn from_budget(
        scope: AccessScope,
        budget: &BudgetRevision,
        variation_id: &str,
    ) -> Result<Self, QuoteError> {
        scope.validate()?;
        if scope.kind != ScopeKind::Budget || budget.budget_id != scope.id.to_string() {
            return Err(QuoteError::InvalidRequest);
        }
        budget.validate()?;
        let variation = budget
            .variations
            .iter()
            .find(|variation| variation.id == variation_id)
            .ok_or(QuoteError::InvalidRequest)?;
        Ok(Self {
            scope,
            budget_id: budget.budget_id.clone(),
            revision: budget.revision,
            variation_id: variation.id.clone(),
            work_id: variation.work_id,
        })
    }
}

/// Associação conferida com o cadastro e a conta vigente no escopo comprador.
/// A submissão recebe somente a identidade autenticada, nunca um fornecedor
/// escolhido pelo cliente da API.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierInvitation {
    pub supplier_id: EntityId,
    pub actor_id: ActorId,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteRequestInput {
    pub key: QuoteKey,
    pub scope: AccessScope,
    pub initiator: ActorId,
    pub variation_id: String,
    pub opens_on: CivilDate,
    pub closes_on: CivilDate,
    pub invitations: Vec<SupplierInvitation>,
    #[serde(default)]
    pub publish_reference_prices: bool,
}

/// Projeção pública do item para o fornecedor convidado. O preço oculto não
/// está presente no objeto de resposta, nem como coluna, valor ou metadado.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteItem {
    pub id: String,
    pub code: String,
    pub description: String,
    pub unit: MeasureUnit,
    pub quantity: Quantity,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub reference_price: Option<UnitPrice>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SupplierQuote {
    pub key: QuoteKey,
    pub opens_on: CivilDate,
    pub closes_on: CivilDate,
    pub items: Vec<QuoteItem>,
}

impl SupplierQuote {
    /// Exporta somente a projeção do convidado, com decimais pt-BR. Sem preço
    /// divulgado não há coluna vazia, fórmula, planilha oculta ou metadados.
    pub fn export_csv(&self) -> Result<String, QuoteError> {
        let mut out = String::new();
        let price_visible = self.items.iter().any(|item| item.reference_price.is_some());
        let mut header = ["Item", "Código", "Descrição", "Unidade", "Quantidade"]
            .map(str::to_owned)
            .to_vec();
        if price_visible {
            header.push("Preço unitário de referência".into());
        }
        csv_row(&header, &mut out);
        for item in &self.items {
            let mut cells = vec![
                item.id.clone(),
                item.code.clone(),
                item.description.clone(),
                item.unit.to_string(),
                item.quantity.to_string().replace('.', ","),
            ];
            if price_visible {
                cells.push(
                    item.reference_price
                        .map_or_else(String::new, |price| price.to_string().replace('.', ",")),
                );
            }
            if cells
                .iter()
                .any(|cell| !safe(cell) || cell.trim_start().starts_with(['＝', '＋', '－', '＠']))
            {
                return Err(QuoteError::UnsafeExport);
            }
            csv_row(&cells, &mut out);
        }
        Ok(out)
    }
}

/// Esta representação é da persistência interna, não da resposta externa.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteRequest {
    key: QuoteKey,
    source: QuoteSource,
    initiator: ActorId,
    opens_on: CivilDate,
    closes_on: CivilDate,
    invitations: Vec<SupplierInvitation>,
    supplier_items: Vec<QuoteItem>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalAttachment {
    pub document_id: EntityId,
    pub version: EntityVersion,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferedItem {
    pub item_id: String,
    pub unit_price: UnitPrice,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalInput {
    pub id: EntityId,
    pub request: QuoteKey,
    pub valid_until: CivilDate,
    pub lead_time_days: u32,
    pub items: Vec<OfferedItem>,
    #[serde(default)]
    pub exclusions: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<ProposalAttachment>,
}

/// A proposta conserva a versão do escopo e a autoria. Persistir como registro
/// imutável e selecionar a última proposta válida de cada fornecedor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteProposal {
    quote: QuoteKey,
    scope: AccessScope,
    supplier: SupplierInvitation,
    submitted_on: CivilDate,
    terms: ProposalInput,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SupplierProposal<'a> {
    pub submitted_on: CivilDate,
    pub terms: &'a ProposalInput,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ComparisonItem {
    pub item_id: String,
    pub unit_price: Option<UnitPrice>,
    pub amount: Option<Money>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProposalComparison {
    pub proposal_id: EntityId,
    pub supplier_id: EntityId,
    pub items: Vec<ComparisonItem>,
    pub omitted_items: Vec<String>,
    pub exclusions: Vec<String>,
    pub attachments: Vec<ProposalAttachment>,
    pub valid_until: CivilDate,
    pub lead_time_days: u32,
    pub in_force: bool,
    /// Soma apenas os itens precificados. Não implica equivalência de escopo.
    pub offered_total: Money,
    /// Inexistente se a oferta não estiver vigente, tiver omissões ou ressalvas.
    pub equivalent_total: Option<Money>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionIntent {
    pub id: EntityId,
    pub version: EntityVersion,
    pub quote: QuoteKey,
    pub proposal_id: EntityId,
    pub proposer: ActorId,
    pub reason: String,
    pub acknowledged_exclusions: bool,
}

/// Entradas de alçada vêm do servidor, pela política e vínculos atuais do escopo.
pub struct SelectionApproval<'a> {
    pub on: CivilDate,
    pub now: UtcInstant,
    pub rule: ApprovalRule,
    pub approvals: &'a [RecordedApproval],
    pub grants: &'a [AccessGrant],
}

/// Origem para um ato contratual separado. Não é contrato, ordem ou empenho.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedProposal {
    pub decision: SelectionIntent,
    pub source: QuoteSource,
    pub supplier_id: EntityId,
    pub offered_total: Money,
    pub approvers: Vec<ActorId>,
    pub decided_at: UtcInstant,
}

impl QuoteProposal {
    pub fn id(&self) -> EntityId {
        self.terms.id
    }

    pub fn supplier_id(&self) -> EntityId {
        self.supplier.supplier_id
    }

    /// Identidade interna para revalidar uma versão exata de anexo em uma
    /// leitura autorizada. Não divulgar este dado a outros fornecedores.
    pub fn attachment_owner(&self, attachment: ProposalAttachment) -> Option<ActorId> {
        self.terms
            .attachments
            .contains(&attachment)
            .then_some(self.supplier.actor_id)
    }
}

impl QuoteRequest {
    pub fn from_budget(
        input: QuoteRequestInput,
        budget: &BudgetRevision,
    ) -> Result<Self, QuoteError> {
        let source = QuoteSource::from_budget(input.scope, budget, &input.variation_id)?;
        let mut suppliers = BTreeSet::new();
        let mut actors = BTreeSet::new();
        if input.closes_on < input.opens_on
            || !(1..=MAX_INVITEES).contains(&input.invitations.len())
            || input.invitations.iter().any(|invite| {
                invite.actor_id == input.initiator
                    || !suppliers.insert(invite.supplier_id)
                    || !actors.insert(invite.actor_id)
            })
        {
            return Err(QuoteError::InvalidRequest);
        }
        let supplier_items: Vec<_> = budget
            .lines
            .iter()
            .filter(|line| line.variation_id == input.variation_id)
            .map(|line| QuoteItem {
                id: line.id.clone(),
                code: line.code.clone(),
                description: line.description.clone(),
                unit: line.unit,
                quantity: line.quantity,
                reference_price: input.publish_reference_prices.then_some(line.price),
            })
            .collect();
        if supplier_items.is_empty()
            || supplier_items.len() > MAX_ITEMS
            || supplier_items
                .iter()
                .any(|line| line.quantity.value().is_zero())
        {
            return Err(QuoteError::InvalidRequest);
        }
        Ok(Self {
            key: input.key,
            source,
            initiator: input.initiator,
            opens_on: input.opens_on,
            closes_on: input.closes_on,
            invitations: input.invitations,
            supplier_items,
        })
    }

    pub fn key(&self) -> QuoteKey {
        self.key
    }

    pub fn source(&self) -> &QuoteSource {
        &self.source
    }

    pub fn initiator(&self) -> ActorId {
        self.initiator
    }

    /// Dados internos para revalidar os vínculos e indexar o acesso. Nunca
    /// acrescentar os convidados à projeção divulgada para fornecedores.
    pub fn invitations(&self) -> &[SupplierInvitation] {
        &self.invitations
    }

    pub fn invited_actor_ids(&self) -> impl Iterator<Item = ActorId> + '_ {
        self.invitations.iter().map(|invite| invite.actor_id)
    }

    /// Reabrir após mudança de escopo cria uma rodada nova. As propostas
    /// antigas permanecem no histórico e nunca são copiadas nem reaprovadas.
    pub fn reconfirm(
        &self,
        next: QuoteRequestInput,
        budget: &BudgetRevision,
    ) -> Result<Self, QuoteError> {
        if next.key.id != self.key.id
            || self.key.version.next().ok() != Some(next.key.version)
            || next.scope != self.source.scope
            || next.variation_id != self.source.variation_id
            || budget.budget_id != self.source.budget_id
            || budget.revision <= self.source.revision
        {
            return Err(QuoteError::StaleScope);
        }
        let updated = Self::from_budget(next, budget)?;
        if updated.source.work_id != self.source.work_id {
            return Err(QuoteError::StaleScope);
        }
        Ok(updated)
    }

    /// Atalho para reconstruir a solicitação nas mesmas condições de acesso.
    /// Antes de gravar esta rodada, o serviço reconfirma os vínculos convidados.
    pub fn copy_reconfirm(
        &self,
        budget: &BudgetRevision,
        initiator: ActorId,
        opens_on: CivilDate,
        closes_on: CivilDate,
    ) -> Result<Self, QuoteError> {
        self.reconfirm(
            QuoteRequestInput {
                key: QuoteKey {
                    id: self.key.id,
                    version: self
                        .key
                        .version
                        .next()
                        .map_err(|_| QuoteError::StaleScope)?,
                },
                scope: self.source.scope,
                initiator,
                variation_id: self.source.variation_id.clone(),
                opens_on,
                closes_on,
                invitations: self.invitations.clone(),
                publish_reference_prices: self
                    .supplier_items
                    .iter()
                    .all(|item| item.reference_price.is_some()),
            },
            budget,
        )
    }

    fn invited(&self, actor: ActorId) -> Result<SupplierInvitation, QuoteError> {
        self.invitations
            .iter()
            .find(|invite| invite.actor_id == actor)
            .copied()
            .ok_or(QuoteError::NotInvited)
    }

    fn ensure_current(&self, current: &QuoteSource) -> Result<(), QuoteError> {
        if self.source != *current {
            return Err(QuoteError::StaleScope);
        }
        Ok(())
    }

    pub fn supplier_view(&self, actor: ActorId) -> Result<SupplierQuote, QuoteError> {
        self.invited(actor)?;
        Ok(SupplierQuote {
            key: self.key,
            opens_on: self.opens_on,
            closes_on: self.closes_on,
            items: self.supplier_items.clone(),
        })
    }

    pub fn submit(
        &self,
        actor: ActorId,
        current: &QuoteSource,
        now: CivilDate,
        terms: ProposalInput,
        verified_attachments: &BTreeSet<ProposalAttachment>,
    ) -> Result<QuoteProposal, QuoteError> {
        let supplier = self.invited(actor)?;
        self.ensure_current(current)?;
        if now < self.opens_on || now > self.closes_on {
            return Err(QuoteError::SubmissionClosed);
        }
        let proposal = QuoteProposal {
            quote: self.key,
            scope: self.source.scope,
            supplier,
            submitted_on: now,
            terms,
        };
        // O comprador não deve receber uma proposta que só falharia ao calcular.
        self.compare_one(&proposal, now)?;
        if proposal
            .terms
            .attachments
            .iter()
            .any(|attachment| !verified_attachments.contains(attachment))
        {
            return Err(QuoteError::InvalidAttachment);
        }
        Ok(proposal)
    }

    pub fn supplier_proposal<'a>(
        &self,
        actor: ActorId,
        proposal: &'a QuoteProposal,
    ) -> Result<SupplierProposal<'a>, QuoteError> {
        let supplier = self.invited(actor)?;
        if proposal.supplier != supplier || !self.owns(proposal) {
            return Err(QuoteError::NotInvited);
        }
        Ok(SupplierProposal {
            submitted_on: proposal.submitted_on,
            terms: &proposal.terms,
        })
    }

    fn owns(&self, proposal: &QuoteProposal) -> bool {
        proposal.quote == self.key
            && proposal.terms.request == self.key
            && proposal.scope == self.source.scope
            && self.invitations.contains(&proposal.supplier)
    }

    /// Manter somente no fluxo comprador autorizado. Mesmo um fornecedor com
    /// acesso de consulta ao orçamento não recebe esta projeção.
    pub fn compare(
        &self,
        current: &QuoteSource,
        proposals: &[QuoteProposal],
        on: CivilDate,
    ) -> Result<Vec<ProposalComparison>, QuoteError> {
        self.ensure_current(current)?;
        let mut ids = BTreeSet::new();
        let mut suppliers = BTreeSet::new();
        if proposals.len() > self.invitations.len() {
            return Err(QuoteError::InvalidComparison);
        }
        proposals
            .iter()
            .map(|proposal| {
                if !ids.insert(proposal.id()) || !suppliers.insert(proposal.supplier_id()) {
                    return Err(QuoteError::InvalidComparison);
                }
                self.compare_one(proposal, on)
            })
            .collect()
    }

    fn compare_one(
        &self,
        proposal: &QuoteProposal,
        on: CivilDate,
    ) -> Result<ProposalComparison, QuoteError> {
        let terms = &proposal.terms;
        if !self.owns(proposal)
            || proposal.submitted_on < self.opens_on
            || proposal.submitted_on > self.closes_on
            || terms.valid_until < proposal.submitted_on
            || terms.lead_time_days > 36_525
            || terms.items.is_empty()
            || terms.items.len() > self.supplier_items.len()
            || terms.exclusions.len() > 20
            || terms.exclusions.iter().any(|text| !bounded(text, 800))
        {
            return Err(QuoteError::InvalidProposal);
        }
        if terms.attachments.len() > MAX_ATTACHMENTS
            || terms.attachments.iter().collect::<BTreeSet<_>>().len() != terms.attachments.len()
        {
            return Err(QuoteError::InvalidAttachment);
        }

        let mut offered_prices = BTreeMap::new();
        for offered in &terms.items {
            if offered_prices
                .insert(offered.item_id.as_str(), offered.unit_price)
                .is_some()
            {
                return Err(QuoteError::InvalidProposal);
            }
        }
        let mut items = Vec::with_capacity(self.supplier_items.len());
        let mut omitted_items = Vec::new();
        let mut total = ExactDecimal::ZERO;
        for item in &self.supplier_items {
            let unit_price = offered_prices.remove(item.id.as_str());
            let amount = if let Some(price) = unit_price {
                let amount = item
                    .quantity
                    .value()
                    .checked_mul(price.value())?
                    .truncate(2)?;
                total = total.checked_add(amount)?;
                Some(Money::new(amount)?)
            } else {
                omitted_items.push(item.id.clone());
                None
            };
            items.push(ComparisonItem {
                item_id: item.id.clone(),
                unit_price,
                amount,
            });
        }
        if !offered_prices.is_empty() {
            return Err(QuoteError::InvalidProposal);
        }
        let in_force = proposal.submitted_on <= on && on <= terms.valid_until;
        let offered_total = Money::new(total)?;
        let equivalent_total =
            (in_force && omitted_items.is_empty() && terms.exclusions.is_empty())
                .then_some(offered_total);
        Ok(ProposalComparison {
            proposal_id: proposal.id(),
            supplier_id: proposal.supplier_id(),
            items,
            omitted_items,
            exclusions: terms.exclusions.clone(),
            attachments: terms.attachments.clone(),
            valid_until: terms.valid_until,
            lead_time_days: terms.lead_time_days,
            in_force,
            offered_total,
            equivalent_total,
        })
    }

    pub fn selection_context(
        &self,
        current: &QuoteSource,
        proposal: &QuoteProposal,
        intent: &SelectionIntent,
        on: CivilDate,
        rule: ApprovalRule,
    ) -> Result<ApprovalContext, QuoteError> {
        self.ensure_current(current)?;
        if intent.quote != self.key || intent.proposal_id != proposal.id() {
            return Err(QuoteError::InvalidComparison);
        }
        let comparison = self.compare_one(proposal, on)?;
        if !comparison.in_force || !comparison.omitted_items.is_empty() {
            return Err(QuoteError::IncompleteProposal);
        }
        if !bounded(&intent.reason, 1_000)
            || (!comparison.exclusions.is_empty() && !intent.acknowledged_exclusions)
        {
            return Err(QuoteError::MissingJustification);
        }
        let conflicted_users: Vec<_> = self
            .invitations
            .iter()
            .map(|invite| invite.actor_id.as_uuid())
            .collect();
        if conflicted_users.contains(&intent.proposer.as_uuid()) {
            return Err(AccessError::ConflictOfInterest.into());
        }
        let context = ApprovalContext {
            proposal_id: intent.id.as_uuid(),
            scope: self.source.scope,
            action: AccessAction::ApproveChange,
            version: intent.version.get(),
            proposer_id: intent.proposer.as_uuid(),
            impact: MonetaryImpact::new(comparison.offered_total, Money::new(ExactDecimal::ZERO)?)?,
            rule,
            conflicted_users,
        };
        context.validate()?;
        Ok(context)
    }

    /// O serviço deve persistir a escolha uma única vez por solicitação/rodada
    /// na mesma transação em que relê escopo, proposta e concessões correntes.
    pub fn select(
        &self,
        current: &QuoteSource,
        proposal: &QuoteProposal,
        intent: SelectionIntent,
        approval: SelectionApproval<'_>,
    ) -> Result<SelectedProposal, QuoteError> {
        let context =
            self.selection_context(current, proposal, &intent, approval.on, approval.rule)?;
        let quorum = approval_quorum(
            &context,
            approval.approvals,
            approval.grants,
            approval.now.as_datetime(),
        )?;
        if !quorum.approved {
            return Err(QuoteError::InsufficientApprovals);
        }
        let approvers = quorum
            .approvers
            .into_iter()
            .map(|actor| ActorId::from_uuid(actor).map_err(|_| AccessError::InvalidIdentity))
            .collect::<Result<_, _>>()?;
        Ok(SelectedProposal {
            decision: intent,
            source: self.source.clone(),
            supplier_id: proposal.supplier_id(),
            offered_total: context.impact.authority_amount(),
            approvers,
            decided_at: approval.now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        access::AccessRole,
        budgets::{BudgetLine, BudgetState, BudgetVariation},
    };
    use uuid::Uuid;

    fn id(value: u128) -> EntityId {
        EntityId::from_uuid(Uuid::from_u128(value)).unwrap()
    }

    fn actor(value: u128) -> ActorId {
        ActorId::from_uuid(Uuid::from_u128(value)).unwrap()
    }

    fn day(value: &str) -> CivilDate {
        value.parse().unwrap()
    }

    fn scope() -> AccessScope {
        AccessScope {
            tenant_id: id(1).as_uuid(),
            kind: ScopeKind::Budget,
            id: id(2).as_uuid(),
        }
    }

    fn budget() -> BudgetRevision {
        let line = |id: &str, variation: &str, quantity: &str| BudgetLine {
            id: id.into(),
            variation_id: variation.into(),
            group: "Estrutura".into(),
            stage: "Preparo".into(),
            substage: "Medição inicial".into(),
            code: format!("Cód. {id}"),
            description: "Material e mão de obra".into(),
            unit: MeasureUnit::SquareMetre,
            quantity: quantity.parse().unwrap(),
            price: "123456.789123".parse().unwrap(),
            catalog_id: None,
            catalog_edition: None,
            price_adjustment: None,
        };
        BudgetRevision {
            budget_id: scope().id.to_string(),
            revision: 1,
            status: BudgetState::Draft,
            responsible_id: actor(10),
            variations: vec![
                BudgetVariation {
                    id: "a".into(),
                    work_id: id(3),
                    scope: "Edifício A".into(),
                },
                BudgetVariation {
                    id: "b".into(),
                    work_id: id(4),
                    scope: "Edifício B".into(),
                },
            ],
            lines: vec![
                line("A-1", "a", "2"),
                line("A-2", "a", "3"),
                line("B-1", "b", "1"),
            ],
            schedule: None,
        }
    }

    fn request_input() -> QuoteRequestInput {
        QuoteRequestInput {
            key: QuoteKey {
                id: id(5),
                version: EntityVersion::INITIAL,
            },
            scope: scope(),
            initiator: actor(10),
            variation_id: "a".into(),
            opens_on: day("2026-12-01"),
            closes_on: day("2026-12-05"),
            invitations: vec![
                SupplierInvitation {
                    supplier_id: id(21),
                    actor_id: actor(11),
                },
                SupplierInvitation {
                    supplier_id: id(22),
                    actor_id: actor(12),
                },
            ],
            publish_reference_prices: false,
        }
    }

    fn request() -> QuoteRequest {
        QuoteRequest::from_budget(request_input(), &budget()).unwrap()
    }

    fn terms(request: &QuoteRequest, proposal: u128) -> ProposalInput {
        ProposalInput {
            id: id(proposal),
            request: request.key(),
            valid_until: day("2026-12-20"),
            lead_time_days: 30,
            items: vec![
                OfferedItem {
                    item_id: "A-1".into(),
                    unit_price: "10.335".parse().unwrap(),
                },
                OfferedItem {
                    item_id: "A-2".into(),
                    unit_price: "6.335".parse().unwrap(),
                },
            ],
            exclusions: vec![],
            attachments: vec![],
        }
    }

    fn submit(request: &QuoteRequest, bidder: u128, terms: ProposalInput) -> QuoteProposal {
        request
            .submit(
                actor(bidder),
                request.source(),
                day("2026-12-03"),
                terms,
                &BTreeSet::new(),
            )
            .unwrap()
    }

    #[test]
    fn omitted_item_is_not_the_cheapest_equivalent_and_totals_are_exact() {
        let quote = request();
        let mut incomplete = terms(&quote, 32);
        incomplete.items.pop();
        let proposals = [
            submit(&quote, 11, terms(&quote, 31)),
            submit(&quote, 12, incomplete),
        ];
        let results = quote
            .compare(quote.source(), &proposals, day("2026-12-06"))
            .unwrap();
        assert_eq!(results[0].equivalent_total.unwrap().to_string(), "39.67");
        assert_eq!(results[1].offered_total.to_string(), "20.67");
        assert_eq!(results[1].equivalent_total, None);
        assert_eq!(results[1].omitted_items, ["A-2"]);
        assert_eq!(results[1].items[1].amount, None);
        let item_ids = |result: &ProposalComparison| {
            result
                .items
                .iter()
                .map(|row| row.item_id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(item_ids(&results[0]), item_ids(&results[1]));
    }

    #[test]
    fn projection_cannot_reveal_another_supplier_or_hidden_prices() {
        let request = request();
        let other_participant = id(22);
        let mut other = terms(&request, 32);
        other.items[0].unit_price = "42.17".parse().unwrap();
        let attachment = ProposalAttachment {
            document_id: id(33),
            version: EntityVersion::INITIAL,
        };
        other.attachments = vec![attachment];
        let own = submit(&request, 11, terms(&request, 31));
        let competing = request
            .submit(
                actor(12),
                request.source(),
                day("2026-12-05"),
                other,
                &BTreeSet::from([attachment]),
            )
            .unwrap();
        let published = serde_json::to_string(&request.supplier_view(actor(11)).unwrap()).unwrap();
        for value in [
            "reference_price".into(),
            "123456.789123".into(),
            "B-1".into(),
            other_participant.to_string(),
            actor(12).to_string(),
        ] {
            assert!(!published.contains(&value));
        }
        let proposal = request.supplier_proposal(actor(11), &own).unwrap();
        let own_reply = serde_json::to_string(&proposal).unwrap();
        assert!(!own_reply.contains("42.17"));
        assert!(!own_reply.contains(&attachment.document_id.to_string()));
        assert_eq!(
            request.supplier_proposal(actor(11), &competing),
            Err(QuoteError::NotInvited)
        );
        assert_eq!(
            request.supplier_view(actor(99)),
            Err(QuoteError::NotInvited)
        );
        assert_eq!(
            request.supplier_proposal(actor(99), &own),
            Err(QuoteError::NotInvited)
        );

        let mut explicit = request_input();
        explicit.publish_reference_prices = true;
        let open = QuoteRequest::from_budget(explicit, &budget()).unwrap();
        assert_eq!(
            open.supplier_view(actor(11)).unwrap().items[0]
                .reference_price
                .unwrap()
                .to_string(),
            "123456.789123"
        );
    }

    #[test]
    fn supplier_csv_omits_unpublished_prices_and_rejects_formulas() {
        let quote = request();
        let mut shared = quote.supplier_view(actor(11)).unwrap();
        let csv = shared.export_csv().unwrap();
        assert_eq!(
            csv.lines().next(),
            Some("Item;Código;Descrição;Unidade;Quantidade")
        );
        assert_eq!(csv.lines().count(), 3);
        assert!(!csv.contains("123456"));
        assert!(!csv.contains("B-1"));
        assert!(!csv.contains(&quote.key().id.to_string()));
        for formula in ["=SUM(1)", " ＋1", "\u{200b}@SUM(1)"] {
            shared.items[0].description = formula.into();
            assert_eq!(shared.export_csv(), Err(QuoteError::UnsafeExport));
        }
        let mut request = request_input();
        request.publish_reference_prices = true;
        let published = QuoteRequest::from_budget(request, &budget()).unwrap();
        let csv = published
            .supplier_view(actor(11))
            .unwrap()
            .export_csv()
            .unwrap();
        assert!(csv.contains(";Preço unitário de referência\r\n"));
        assert!(csv.contains(";123456,789123\r\n"));
    }

    #[test]
    fn proposal_documents_must_be_authorized_at_exact_version_and_input_cannot_select_supplier() {
        let quote = request();
        let mut proposal = terms(&quote, 31);
        let attachment = ProposalAttachment {
            document_id: id(33),
            version: EntityVersion::INITIAL,
        };
        proposal.attachments = vec![attachment];
        let other_version = ProposalAttachment {
            version: EntityVersion::new(2).unwrap(),
            ..attachment
        };
        assert_eq!(
            quote.submit(
                actor(11),
                quote.source(),
                day("2026-12-03"),
                proposal.clone(),
                &BTreeSet::from([other_version])
            ),
            Err(QuoteError::InvalidAttachment)
        );
        let mut forged_json = serde_json::to_value(proposal).unwrap();
        forged_json["supplier_id"] = serde_json::to_value(id(22)).unwrap();
        assert!(serde_json::from_value::<ProposalInput>(forged_json).is_err());
    }

    #[test]
    fn obsolete_scope_and_cross_tenant_round_cannot_be_compared_even_with_same_ids() {
        let quote = request();
        let proposal = submit(&quote, 11, terms(&quote, 31));
        let mut updated_budget = budget();
        updated_budget.revision = 2;
        let updated_scope = QuoteSource::from_budget(scope(), &updated_budget, "a").unwrap();
        assert_eq!(
            QuoteSource::from_budget(
                AccessScope {
                    id: id(900).as_uuid(),
                    ..scope()
                },
                &updated_budget,
                "a"
            ),
            Err(QuoteError::InvalidRequest)
        );
        let now = day("2026-12-03");
        assert_eq!(
            quote.compare(&updated_scope, std::slice::from_ref(&proposal), now),
            Err(QuoteError::StaleScope)
        );
        assert_eq!(
            quote.submit(
                actor(11),
                &updated_scope,
                now,
                terms(&quote, 31),
                &BTreeSet::new()
            ),
            Err(QuoteError::StaleScope)
        );
        let mut next = request_input();
        next.key.version = quote.key().version.next().unwrap();
        let reopened = quote.reconfirm(next.clone(), &updated_budget).unwrap();
        assert_eq!(
            reopened.compare(&updated_scope, std::slice::from_ref(&proposal), now),
            Err(QuoteError::InvalidProposal)
        );
        next.scope.tenant_id = id(100).as_uuid();
        assert_eq!(
            quote.reconfirm(next.clone(), &updated_budget),
            Err(QuoteError::StaleScope)
        );
        next.key = quote.key();
        let other_company = QuoteRequest::from_budget(next, &budget()).unwrap();
        assert_eq!(
            other_company.supplier_proposal(actor(11), &proposal),
            Err(QuoteError::NotInvited)
        );
        assert_eq!(
            other_company.compare(other_company.source(), &[proposal], now),
            Err(QuoteError::InvalidProposal)
        );
    }

    #[test]
    fn malformed_proposals_and_duplicate_comparison_rows_fail_without_silent_reconciliation() {
        let quote = request();
        let mut invalid = terms(&quote, 31);
        let on_time = day("2026-12-03");
        let submit_as_requested =
            |on, terms| quote.submit(actor(11), quote.source(), on, terms, &BTreeSet::new());
        assert_eq!(
            submit_as_requested(day("2026-12-06"), invalid.clone()),
            Err(QuoteError::SubmissionClosed)
        );
        invalid.valid_until = day("2026-12-02");
        assert_eq!(
            submit_as_requested(on_time, invalid),
            Err(QuoteError::InvalidProposal)
        );
        invalid = terms(&quote, 31);
        invalid.items[1].item_id = "A-1".into();
        assert_eq!(
            submit_as_requested(on_time, invalid.clone()),
            Err(QuoteError::InvalidProposal)
        );
        invalid.items[1].item_id = "B-1".into();
        assert_eq!(
            submit_as_requested(on_time, invalid),
            Err(QuoteError::InvalidProposal)
        );
        let both = [
            submit(&quote, 11, terms(&quote, 31)),
            submit(&quote, 11, terms(&quote, 32)),
        ];
        assert_eq!(
            quote.compare(quote.source(), &both, on_time),
            Err(QuoteError::InvalidComparison)
        );
        let expired = quote
            .compare(quote.source(), &both[..1], day("2026-12-21"))
            .unwrap();
        assert!(!expired[0].in_force);
        assert!(expired[0].equivalent_total.is_none());
    }

    #[test]
    fn selection_needs_reason_acknowledgment_and_live_independent_authority_for_exact_version() {
        let quote = request();
        let mut caveats = terms(&quote, 31);
        caveats.exclusions.push("Não inclui frete".into());
        let candidate = submit(&quote, 11, caveats);
        let mut intent = SelectionIntent {
            id: id(40),
            version: EntityVersion::new(2).unwrap(),
            quote: quote.key(),
            proposal_id: id(31),
            proposer: actor(10),
            reason: "Prazo compatível; frete será tratado separadamente.".into(),
            acknowledged_exclusions: false,
        };
        let on = day("2026-12-06");
        let rule = ApprovalRule {
            threshold: "39.67".parse().unwrap(),
            approvals_above_threshold: 2,
            segregate_proposer: true,
        };
        assert_eq!(
            quote.selection_context(quote.source(), &candidate, &intent, on, rule),
            Err(QuoteError::MissingJustification)
        );
        intent.acknowledged_exclusions = true;
        let comparison = quote
            .compare(quote.source(), std::slice::from_ref(&candidate), on)
            .unwrap();
        assert_eq!(comparison[0].offered_total.to_string(), "39.67");
        assert!(comparison[0].equivalent_total.is_none());

        let now: UtcInstant = "2026-12-06T15:00:00Z".parse().unwrap();
        let context = quote
            .selection_context(quote.source(), &candidate, &intent, on, rule)
            .unwrap();
        let grant = |holder, grant_id, value: &str| AccessGrant {
            id: id(grant_id).as_uuid(),
            user_id: actor(holder).as_uuid(),
            scope: scope(),
            role: AccessRole::Approver,
            actions: vec![AccessAction::ApproveChange],
            valid_from: crate::temporal::parse_rfc3339("2026-12-01T00:00:00Z").unwrap(),
            valid_until: None,
            max_amount: value.parse().unwrap(),
            revoked: false,
            source_grant_id: None,
        };
        let approval = |grant: &AccessGrant, version| RecordedApproval {
            proposal_id: context.proposal_id,
            version,
            actor_id: grant.user_id,
            grant_id: grant.id,
        };
        // A autoridade de fornecedor ou proponente não serve. Tampouco serve
        // uma autoridade de 39,66, uma versão anterior ou uma concessão revogada.
        let mut grants = [
            grant(10, 50, "40"),
            grant(11, 51, "40"),
            grant(13, 52, "39.66"),
            grant(14, 53, "40"),
            grant(15, 54, "40"),
        ];
        let mut approvals: Vec<_> = grants.iter().map(|grant| approval(grant, 2)).collect();
        approvals[4].version = 1;
        let choose = |grants: &[AccessGrant], approvals: &[RecordedApproval]| {
            quote.select(
                quote.source(),
                &candidate,
                intent.clone(),
                SelectionApproval {
                    on,
                    now,
                    rule,
                    approvals,
                    grants,
                },
            )
        };
        assert_eq!(
            choose(&grants, &approvals),
            Err(QuoteError::InsufficientApprovals)
        );
        approvals[4].version = 2;
        grants[4].revoked = true;
        assert_eq!(
            choose(&grants, &approvals),
            Err(QuoteError::InsufficientApprovals)
        );
        grants[4].revoked = false;
        let result = choose(&grants, &approvals).unwrap();
        assert_eq!(result.decision.proposal_id, id(31));
        assert_eq!(result.supplier_id, id(21));
        assert_eq!(result.approvers, [actor(14), actor(15)]);
        assert_eq!(result.decision.reason, intent.reason);
        assert_eq!(result.source, quote.source().clone());
    }
}
