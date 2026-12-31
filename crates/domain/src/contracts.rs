//! Contratos privados: instrumento, prazos e pendências sem efeitos de execução ou caixa.
//! As referências são verificadas pelo servidor no repositório, no escopo e na
//! transação do comando. Este módulo não transforma identificadores em autorização.
mod amended;
mod snapshot;

pub use snapshot::{
    ApprovedBudgetSource, BudgetLink, ContractService, ContractWork, IncidenceCalculation,
    IncidenceExclusion, IncidenceInput, ServicePriceOrigin,
};

use crate::{
    ActorId, CivilDate, EntityId, EntityVersion, TenantId, UtcInstant,
    calendar::{CalendarError, CalendarPolicy, civil_months_after, days_between, execution_end},
    decimal::{
        AllocationWeight, CalculationPolicy, DecimalError, ExactDecimal, Money, Percent,
        allocate_money, allocate_percentages,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_WORKS: usize = 500;
const MAX_DOCUMENTS: usize = 100;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ContractError {
    #[error("Não foi possível confirmar o vínculo na empresa deste contrato.")]
    Scope,
    #[error("Somente um gestor autorizado deste contrato pode realizar esta ação.")]
    Manager,
    #[error("Substitua o último gestor no mesmo ato antes de removê-lo.")]
    LastManager,
    #[error("Informe a identificação do contrato, suas partes e condições válidas.")]
    Header,
    #[error("Preencha os prazos e mantenha toda a execução prevista dentro da vigência.")]
    Dates,
    #[error("O prazo calculado e o término registrado no instrumento não coincidem.")]
    FormalTerm,
    #[error("Configure as políticas do contrato e associe documentos válidos antes de formalizar.")]
    Policy,
    #[error("As obras vinculadas precisam ser distintas e o rateio declarado deve fechar 100%.")]
    Allocation,
    #[error("Vincule a variação aprovada e seus serviços à obra indicada no contrato.")]
    Budget,
    #[error("Confira os serviços, suas unidades, preços e origens justificadas.")]
    Services,
    #[error("Confira a taxa, a versão e os títulos da incidência, sem duplicidade ou ciclos.")]
    Incidence,
    #[error("A incidência calculada diverge do valor da linha no orçamento aprovado.")]
    IncidenceTotal,
    #[error("O contrato não está em rascunho. Alterações exigem um instrumento próprio.")]
    NotDraft,
    #[error("Associe os serviços de todas as obras do contrato antes de formalizar.")]
    MissingWorks,
    #[error("Concilie o valor informado e o calculado antes de formalizar.")]
    Divergence,
    #[error("Informe a justificativa e a data eficaz dentro da vigência do contrato formalizado.")]
    Pending,
    #[error(transparent)]
    Calendar(#[from] CalendarError),
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TenantRef {
    pub tenant: TenantId,
    pub id: EntityId,
}

impl TenantRef {
    pub fn require_tenant(self, tenant: TenantId) -> Result<(), ContractError> {
        if self.tenant != tenant {
            return Err(ContractError::Scope);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractCode {
    pub sequence: u32,
    pub year: u16,
}

impl std::fmt::Display for ContractCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "CT-{:05}/{:04}", self.sequence, self.year)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractPerspective {
    Revenue,
    Expense,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractKind {
    Construction,
    TechnicalServices,
    Supervision,
    DirectAdministration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractRegime {
    UnitPrice,
    GlobalPrice,
    DirectAdministration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractParties {
    pub client: TenantRef,
    pub contractor: Option<TenantRef>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TermDuration {
    Days(u32),
    Months(u32),
    Years(u32),
}

impl TermDuration {
    pub fn end_from(self, start: CivilDate) -> Result<CivilDate, CalendarError> {
        match self {
            Self::Days(days) => execution_end(start, days),
            Self::Months(months) => civil_months_after(start, months),
            Self::Years(years) => civil_months_after(
                start,
                years.checked_mul(12).ok_or(CalendarError::DateRange)?,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedExecution {
    pub start_on: CivilDate,
    pub duration: TermDuration,
    pub formal_end_on: CivilDate,
}

impl PlannedExecution {
    pub fn equivalent_days(self) -> Result<u32, ContractError> {
        let end = self.duration.end_from(self.start_on)?;
        if end != self.formal_end_on {
            return Err(ContractError::FormalTerm);
        }
        Ok(days_between(self.start_on, end)?)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractDates {
    pub signed_on: Option<CivilDate>,
    pub valid_from: CivilDate,
    pub valid_to: CivilDate,
    pub execution: PlannedExecution,
}

impl ContractDates {
    fn validate(self) -> Result<(), ContractError> {
        if self.valid_from > self.valid_to
            || self.execution.start_on < self.valid_from
            || self.execution.formal_end_on > self.valid_to
            || self.execution.equivalent_days()? == 0
        {
            return Err(ContractError::Dates);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractDocumentKind {
    Instrument,
    Conditions,
    Proposal,
    LegalReview,
    Evidence,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractDocument {
    pub document: TenantRef,
    pub version: EntityVersion,
    pub kind: ContractDocumentKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignaturePolicy {
    Physical,
    ElectronicAgreed,
    ElectronicQualified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetentionPolicy {
    None,
    Contractual { percent: Percent },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdjustmentMode {
    PerWork,
    PerService,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AdjustmentPolicy {
    None,
    Index {
        mode: AdjustmentMode,
        source: String,
        price_base_on: CivilDate,
        reference_on: CivilDate,
        interval_months: u16,
        allow_negative: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractPolicies {
    pub calendar: CalendarPolicy,
    pub calculation: CalculationPolicy,
    pub authority: TenantRef,
    pub adjustment: AdjustmentPolicy,
    pub retention: RetentionPolicy,
    pub signature: SignaturePolicy,
}

impl ContractPolicies {
    fn validate(&self, draft: &ContractDraft, tenant: TenantId) -> Result<(), ContractError> {
        self.authority.require_tenant(tenant)?;
        if let RetentionPolicy::Contractual { percent } = self.retention
            && (percent.value().is_zero() || percent.value() > hundred())
        {
            return Err(ContractError::Policy);
        }
        if let AdjustmentPolicy::Index {
            source,
            interval_months,
            ..
        } = &self.adjustment
            && (!text_is_valid(source, 180)
                || *interval_months == 0
                || (*interval_months != 12
                    && !draft
                        .documents
                        .iter()
                        .any(|doc| doc.kind == ContractDocumentKind::LegalReview)))
        {
            return Err(ContractError::Policy);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkAllocation {
    pub work: TenantRef,
    pub declared_percent: Percent,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractDraft {
    pub external_reference: Option<String>,
    pub perspective: ContractPerspective,
    pub kind: ContractKind,
    pub regime: ContractRegime,
    pub object: String,
    pub parties: ContractParties,
    pub proposal: Option<TenantRef>,
    pub accepted_proposal_on: Option<CivilDate>,
    pub dates: ContractDates,
    pub conditions: String,
    pub documents: Vec<ContractDocument>,
    pub policies: ContractPolicies,
    pub work_allocations: Vec<WorkAllocation>,
    pub declared_value: Money,
}

impl ContractDraft {
    fn validate(&self, tenant: TenantId) -> Result<(), ContractError> {
        if !text_is_valid(&self.object, 800)
            || !conditions_are_valid(&self.conditions)
            || self
                .external_reference
                .as_ref()
                .is_some_and(|reference| !text_is_valid(reference, 160))
            || self.declared_value.value().is_negative()
        {
            return Err(ContractError::Header);
        }
        self.parties.client.require_tenant(tenant)?;
        let direct = self.kind == ContractKind::DirectAdministration;
        if direct != (self.regime == ContractRegime::DirectAdministration)
            || direct == self.parties.contractor.is_some()
            || (direct && self.perspective != ContractPerspective::Expense)
        {
            return Err(ContractError::Header);
        }
        if let Some(contractor) = self.parties.contractor {
            contractor.require_tenant(tenant)?;
            if contractor.id == self.parties.client.id {
                return Err(ContractError::Header);
            }
        }
        if self.proposal.is_some() != self.accepted_proposal_on.is_some()
            || matches!((self.accepted_proposal_on, self.dates.signed_on), (Some(a), Some(b)) if a > b)
        {
            return Err(ContractError::Header);
        }
        if let Some(proposal) = self.proposal {
            proposal.require_tenant(tenant)?;
        }
        self.dates.validate()?;
        let mut documents = BTreeSet::new();
        if self.documents.len() > MAX_DOCUMENTS {
            return Err(ContractError::Policy);
        }
        for document in &self.documents {
            document.document.require_tenant(tenant)?;
            if !documents.insert((document.document.id, document.version)) {
                return Err(ContractError::Policy);
            }
        }
        self.policies.validate(self, tenant)?;
        if self.work_allocations.is_empty() || self.work_allocations.len() > MAX_WORKS {
            return Err(ContractError::Allocation);
        }
        let mut works = BTreeSet::new();
        let mut total = ExactDecimal::ZERO;
        for allocation in &self.work_allocations {
            allocation.work.require_tenant(tenant)?;
            if !works.insert(allocation.work.id) {
                return Err(ContractError::Allocation);
            }
            total = total.checked_add(allocation.declared_percent.value())?;
        }
        if total != hundred() {
            return Err(ContractError::Allocation);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentState {
    Draft,
    Formalized,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionState {
    NotStarted,
    Authorized,
    InProgress,
    Paused,
    Completed,
    Ended,
}

impl ExecutionState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "A iniciar",
            Self::Authorized => "Início autorizado, data futura",
            Self::InProgress => "Em andamento",
            Self::Paused => "Paralisado",
            Self::Completed => "Execução concluída, recebimento separado",
            Self::Ended => "Encerrado, com saldos e obrigações preservados",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdministrativePending {
    pub actor: ActorId,
    pub effective_on: CivilDate,
    pub recorded_at: UtcInstant,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkValue {
    pub work: EntityId,
    pub declared_percent: Percent,
    pub value_at_declared_percent: Money,
    pub calculated_percent: ExactDecimal,
    pub calculated_value: Money,
    pub percentage_residual: bool,
    pub declared_value_residual: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractValues {
    pub declared: Money,
    pub calculated: Money,
    pub difference: Money,
    pub all_works_linked: bool,
    pub works: Vec<WorkValue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Formalization {
    pub actor: ActorId,
    pub recorded_at: UtcInstant,
}

/// Aggregate persisted privately. Deserialize only authoritative stored records;
/// no endpoint should accept this type as a write request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    tenant: TenantId,
    id: EntityId,
    code: ContractCode,
    draft: ContractDraft,
    managers: BTreeSet<ActorId>,
    works: BTreeMap<EntityId, ContractWork>,
    formalization: Option<Formalization>,
    pending_events: Vec<AdministrativePending>,
}

impl Contract {
    pub fn create(
        tenant: TenantId,
        id: EntityId,
        sequence: u32,
        year: u16,
        actor: ActorId,
        mut draft: ContractDraft,
    ) -> Result<Self, ContractError> {
        if sequence == 0 || !(1..=9999).contains(&year) {
            return Err(ContractError::Header);
        }
        draft.conditions = draft.conditions.replace("\r\n", "\n");
        draft.validate(tenant)?;
        Ok(Self {
            tenant,
            id,
            code: ContractCode { sequence, year },
            draft,
            managers: BTreeSet::from([actor]),
            works: BTreeMap::new(),
            formalization: None,
            pending_events: Vec::new(),
        })
    }

    pub const fn tenant(&self) -> TenantId {
        self.tenant
    }

    pub const fn id(&self) -> EntityId {
        self.id
    }

    pub const fn code(&self) -> ContractCode {
        self.code
    }

    pub fn draft(&self) -> &ContractDraft {
        &self.draft
    }

    pub fn works(&self) -> &BTreeMap<EntityId, ContractWork> {
        &self.works
    }

    pub fn managers(&self) -> &BTreeSet<ActorId> {
        &self.managers
    }

    /// Sincroniza a projeção com as concessões efetivas do contrato. A aplicação
    /// carrega estes titulares da empresa sob bloqueio, nunca do corpo da requisição.
    /// Os snapshots anteriores conservam os titulares vigentes no respectivo ato.
    pub fn update_managers_from_authority(
        &mut self,
        effective: BTreeSet<ActorId>,
    ) -> Result<(), ContractError> {
        if effective.is_empty() {
            return Err(ContractError::LastManager);
        }
        self.managers = effective;
        Ok(())
    }

    pub fn pending_events(&self) -> &[AdministrativePending] {
        &self.pending_events
    }

    pub const fn instrument_state(&self) -> InstrumentState {
        if self.formalization.is_some() {
            InstrumentState::Formalized
        } else {
            InstrumentState::Draft
        }
    }

    pub const fn execution_state(&self) -> ExecutionState {
        // Ordem de serviço e transições de execução têm atos próprios (#27+).
        ExecutionState::NotStarted
    }

    pub fn require_manager(&self, actor: ActorId) -> Result<(), ContractError> {
        if !self.managers.contains(&actor) {
            return Err(ContractError::Manager);
        }
        Ok(())
    }

    fn require_draft(&self) -> Result<(), ContractError> {
        if self.formalization.is_some() {
            return Err(ContractError::NotDraft);
        }
        Ok(())
    }

    pub fn update_draft(
        &mut self,
        actor: ActorId,
        mut draft: ContractDraft,
        reason: impl AsRef<str>,
    ) -> Result<(), ContractError> {
        self.require_manager(actor)?;
        self.require_draft()?;
        if !text_is_valid(reason.as_ref(), 800) {
            return Err(ContractError::Header);
        }
        draft.conditions = draft.conditions.replace("\r\n", "\n");
        draft.validate(self.tenant)?;
        // A retirada de obra com orçamento vinculado precisa de ato explícito,
        // em vez de apenas sumir de uma substituição da capa.
        let work_ids = draft
            .work_allocations
            .iter()
            .map(|allocation| allocation.work.id)
            .collect::<BTreeSet<_>>();
        if self.works.keys().any(|id| !work_ids.contains(id)) {
            return Err(ContractError::MissingWorks);
        }
        self.draft = draft;
        Ok(())
    }

    /// The service validates membership and role for the replacement actor.
    pub fn replace_manager(
        &mut self,
        actor: ActorId,
        outgoing: ActorId,
        incoming: Option<ActorId>,
    ) -> Result<(), ContractError> {
        self.require_manager(actor)?;
        self.require_manager(outgoing)?;
        let mut next = self.managers.clone();
        next.remove(&outgoing);
        if let Some(incoming) = incoming {
            next.insert(incoming);
        }
        if next.is_empty() {
            return Err(ContractError::LastManager);
        }
        self.managers = next;
        Ok(())
    }

    pub fn add_manager(&mut self, actor: ActorId, incoming: ActorId) -> Result<(), ContractError> {
        self.require_manager(actor)?;
        self.managers.insert(incoming);
        Ok(())
    }

    pub fn attach_work(&mut self, actor: ActorId, work: ContractWork) -> Result<(), ContractError> {
        self.require_manager(actor)?;
        self.require_draft()?;
        work.work().require_tenant(self.tenant)?;
        if !self
            .draft
            .work_allocations
            .iter()
            .any(|allocation| allocation.work == work.work())
        {
            return Err(ContractError::Scope);
        }
        // Calcula os totais antecipadamente sem duplicar os snapshots de
        // todas as obras. Se houver estouro, o vínculo anterior fica intacto.
        self.values_including(Some(&work))?;
        self.works.insert(work.work().id, work);
        Ok(())
    }

    pub fn values(&self) -> Result<ContractValues, ContractError> {
        self.values_including(None)
    }

    fn values_including(
        &self,
        candidate: Option<&ContractWork>,
    ) -> Result<ContractValues, ContractError> {
        let zero = Money::new(ExactDecimal::ZERO)?;
        let mut calculated = ExactDecimal::ZERO;
        let mut declared_shares = Vec::new();
        let mut calculated_shares = Vec::new();
        let mut works = Vec::new();
        let mut all_works_linked = true;
        let mut sorted = self.draft.work_allocations.iter().collect::<Vec<_>>();
        sorted.sort_by_key(|allocation| allocation.work.id);
        for allocation in sorted {
            let id = allocation.work.id;
            let bound = candidate
                .filter(|work| work.work().id == id)
                .or_else(|| self.works.get(&id));
            all_works_linked &= bound.is_some();
            let calculated_value = bound.map_or(zero, ContractWork::total);
            calculated = calculated.checked_add(calculated_value.value())?;
            // All positions equal: UUID is a deterministic and stable tie-break.
            declared_shares.push(AllocationWeight {
                id: id.to_string(),
                position: 0,
                weight: allocation.declared_percent.value(),
            });
            calculated_shares.push(AllocationWeight {
                id: id.to_string(),
                position: 0,
                weight: calculated_value.value(),
            });
            works.push(WorkValue {
                work: id,
                declared_percent: allocation.declared_percent,
                value_at_declared_percent: zero,
                calculated_percent: ExactDecimal::ZERO,
                calculated_value,
                percentage_residual: false,
                declared_value_residual: false,
            });
        }
        let declared = self.draft.declared_value;
        let money_parts = allocate_money(declared, &declared_shares)?;
        for (work, allocated) in works.iter_mut().zip(money_parts.parts) {
            work.value_at_declared_percent = Money::new(allocated.value)?;
            work.declared_value_residual = allocated.received_residual;
        }
        if all_works_linked {
            // Contratos integralmente gratuitos não têm peso financeiro; manter
            // o rateio declarado explícito é melhor que exibir uma divisão 0/0.
            let weights = if calculated.is_zero() {
                &declared_shares
            } else {
                &calculated_shares
            };
            let share_parts = allocate_percentages(weights)?;
            for (work, allocated) in works.iter_mut().zip(share_parts.parts) {
                work.calculated_percent = allocated.value;
                work.percentage_residual = allocated.received_residual;
            }
        }
        Ok(ContractValues {
            declared,
            calculated: Money::new(calculated)?,
            difference: Money::new(declared.value().checked_sub(calculated)?)?,
            all_works_linked,
            works,
        })
    }

    pub fn formalize(&mut self, actor: ActorId, at: UtcInstant) -> Result<(), ContractError> {
        self.require_manager(actor)?;
        self.require_draft()?;
        self.draft.validate(self.tenant)?;
        if self.draft.dates.signed_on.is_none()
            || self
                .draft
                .documents
                .iter()
                .filter(|doc| doc.kind == ContractDocumentKind::Instrument)
                .count()
                != 1
        {
            return Err(ContractError::Policy);
        }
        let amounts = self.values()?;
        if !amounts.all_works_linked {
            return Err(ContractError::MissingWorks);
        }
        if !amounts.difference.value().is_zero() {
            return Err(ContractError::Divergence);
        }
        self.formalization = Some(Formalization {
            actor,
            recorded_at: at,
        });
        Ok(())
    }

    pub fn record_pending(
        &mut self,
        actor: ActorId,
        effective_on: CivilDate,
        at: UtcInstant,
        reason: String,
    ) -> Result<(), ContractError> {
        self.require_manager(actor)?;
        let dates = self.draft.dates;
        if self.formalization.is_none_or(|act| at < act.recorded_at)
            || effective_on < dates.valid_from
            || effective_on > dates.valid_to
            || !text_is_valid(&reason, 800)
        {
            return Err(ContractError::Pending);
        }
        self.pending_events.push(AdministrativePending {
            actor,
            effective_on,
            recorded_at: at,
            reason,
        });
        Ok(())
    }
}

fn text_is_valid(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value == value.trim()
        && value.chars().count() <= max
        && !value.chars().any(char::is_control)
}

fn conditions_are_valid(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= 8_000
        && !value.chars().any(|ch| ch.is_control() && ch != '\n')
}

fn hundred() -> ExactDecimal {
    // Constante exata definida na política de cálculo.
    "100".parse().expect("100 é um decimal válido")
}

#[cfg(test)]
mod tests;
