//! Contratos privados: partes, regime e vigência (issue 23; CT-01, CT-02, CT-03, CT-06,
//! BR14; decisão 0021).
//!
//! - o contrato é a referência de contrato já cadastrada em Permissões; quem tem Gerir
//!   contrato abre o rascunho e vira o primeiro gestor;
//! - ler exige Consultar no contrato; associação à empresa ou administração não bastam;
//! - a outra parte vem do cadastro: cliente na receita, fornecedor na despesa; documento e
//!   e-mail só para quem consulta o cadastro, e nunca na trilha;
//! - o valor calculado soma as bases de cada obra (revisão aprovada do orçamento ou escolha
//!   de fornecedor aprovada); formalizar exige diferença exatamente zero;
//! - formalizar é ato próprio de quem tem Formalizar contrato, com segundo fator, alçada
//!   para o valor e sem ter editado, gerido, enviado ou participado da escolha ligada; a
//!   escolha aprovada não formaliza nada sozinha;
//! - enviado ou formalizado, a capa não muda; a situação de execução muda só por evento.
use super::*;
use crate::auth::organizations::inbox;
use canteiro_contracts::contracts::*;
use canteiro_contracts::forms::format_decimal_pt_br;
use canteiro_contracts::parties::Choice;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::budget::SchedulePolicy;
use canteiro_domain::contract::{
    self as rules, BaseKind, ContractKind, ExecutionStatus, InstrumentState, Perspective,
    Readiness, ReadjustKind, Regime, TermUnit,
};
use canteiro_domain::decimal::Money;
use canteiro_domain::parties::{Capabilities, Capability, PartyKind, TaxId};
use canteiro_persistence::catalogs::Saved;
use canteiro_persistence::contracts::*;
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

const ENTITY: &str = "contract";

// Issue 24: serviços contratados, incidências, rateios e dimensões.
#[path = "contract_services.rs"]
mod services;
use canteiro_contracts::contracts::{IncidenceInput, ServicesView};
use services::{Services, load_services};
// Issue 25: empreitada global por etapas.
#[path = "contract_stages.rs"]
mod stages;
use canteiro_contracts::contracts::StagesView;
use stages::{Stages, load_stages};
// Issue 26: cronograma contratual e versões de planejamento.
#[path = "contract_schedules.rs"]
mod schedules;
use canteiro_contracts::contracts::ScheduleView;
use schedules::{Schedules, load_schedules};
// Issue 27: autorização de início e ordem de serviço.
#[path = "contract_start_orders.rs"]
mod start_orders;
use canteiro_contracts::contracts::StartOrderView;
use start_orders::{StartOrders, load_start_orders};
// Issue 30: paralisação, retomada e ajuste de prazo.
#[path = "contract_pauses.rs"]
mod pauses;
use canteiro_contracts::contracts::PauseView;
use pauses::{Pauses, load_pauses};

#[path = "contract_measurements.rs"]
mod measurements;
use canteiro_contracts::contracts::MeasurementView;
use measurements::{Measurements, load_measurements};

fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Forbidden, code, message)
}
/// Mesma resposta para contrato inexistente, de outra empresa ou fora do acesso.
fn unavailable() -> AuthError {
    forbidden(
        "contract_unavailable",
        "Contrato não encontrado ou fora do seu acesso. Atualize a lista; se precisar, peça ao administrador o vínculo neste contrato. Nada foi gravado.",
    )
}
fn manage_denied() -> AuthError {
    forbidden(
        "contract_manage_denied",
        "Sua conta não gere este contrato. Peça ao administrador um vínculo de Gestor com o ato Gerir contrato e a indicação como gestor. Nada foi gravado.",
    )
}
fn schedule_approve_denied() -> AuthError {
    forbidden(
        "contract_schedule_approve_denied",
        "Aprovar o cronograma exige vínculo vigente com o ato Aprovar alteração neste contrato. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}
fn formalize_denied() -> AuthError {
    forbidden(
        "contract_formalize_denied",
        "Formalizar exige vínculo vigente de Aprovador com o ato Formalizar contrato nesta referência. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}
fn mfa_required() -> AuthError {
    forbidden(
        "mfa_required",
        "Este ato exige a verificação em duas etapas. Ative e confirme na página de acesso e volte para concluir. Nada foi gravado.",
    )
}
fn registry_denied() -> AuthError {
    forbidden(
        "contract_registry_denied",
        "Para escolher a outra parte, sua conta precisa também consultar os cadastros da empresa. Peça essa capacidade ao administrador. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn version_conflict() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "O contrato foi alterado por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
fn conflict(code: &'static str, message: &str) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, code, message.to_owned())
}
fn input(message: &str) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        message.to_owned(),
    )
}
fn refused() -> AuthError {
    conflict(
        "contract_refused",
        "A situação do contrato não permite este ato agora. Atualize a página para ver a situação atual. Nada foi gravado.",
    )
}
fn rule(error: rules::ContractError) -> AuthError {
    conflict("contract_rule", &format!("{error} Nada foi gravado."))
}
fn done(saved: Saved) -> Result<(), AuthError> {
    match saved {
        Saved::Done => Ok(()),
        Saved::Stale => Err(version_conflict()),
        Saved::Duplicate => Err(conflict(
            "contract_duplicate",
            "Já existe um registro igual neste contrato. Atualize a página. Nada foi gravado.",
        )),
        Saved::Refused => Err(refused()),
    }
}

fn date(value: &str) -> Result<CivilDate, AuthError> {
    CivilDate::from_str(value).map_err(|_| AuthError::unavailable())
}
fn opt_date(value: &str, message: &str) -> Result<Option<CivilDate>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    CivilDate::from_str(v).map(Some).map_err(|_| input(message))
}
fn br_date(value: &str) -> String {
    CivilDate::from_str(value)
        .map(|d| d.as_naive_date().format("%d/%m/%Y").to_string())
        .unwrap_or_default()
}
fn br_time(value: DateTime<Utc>) -> String {
    let offset = chrono::FixedOffset::west_opt(3 * 3600).expect("deslocamento válido");
    value
        .with_timezone(&offset)
        .format("%d/%m/%Y às %H:%M")
        .to_string()
}
fn money_label(value: &str) -> String {
    match value.parse::<Money>() {
        Ok(m) => format!(
            "R$ {}",
            format_decimal_pt_br(&m.value().fixed_text(2).unwrap_or_else(|_| m.to_string()))
        ),
        Err(_) => String::new(),
    }
}
fn line_text(value: &str, low: usize, high: usize, message: &str) -> Result<String, AuthError> {
    let v = value.trim();
    let n = v.chars().count();
    if (low..=high).contains(&n) && !v.chars().any(char::is_control) {
        Ok(v.to_owned())
    } else {
        Err(input(message))
    }
}
fn opt_line(
    value: &str,
    low: usize,
    high: usize,
    message: &str,
) -> Result<Option<String>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        line_text(value, low, high, message).map(Some)
    }
}
fn free_text(value: &str, low: usize, high: usize, message: &str) -> Result<String, AuthError> {
    let v = value.trim();
    let n = v.chars().count();
    if (low..=high).contains(&n) && !v.chars().any(|c| c.is_control() && c != '\n') {
        Ok(v.to_owned())
    } else {
        Err(input(message))
    }
}
fn opt_uuid(value: &str, message: &str) -> Result<Option<Uuid>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    Uuid::parse_str(v).map(Some).map_err(|_| input(message))
}
fn opt_int(value: &str, low: i32, high: i32, message: &str) -> Result<Option<i32>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    match v.parse::<i32>() {
        Ok(n) if (low..=high).contains(&n) => Ok(Some(n)),
        _ => Err(input(message)),
    }
}
fn opt_money(value: &str, message: &str) -> Result<Option<String>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    // Teto do valor (revisão 023, M3): até 18 dígitos antes da vírgula, como no banco.
    let whole = v.split(['.', ',']).next().unwrap_or_default();
    if whole.chars().all(|c| c.is_ascii_digit()) && whole.trim_start_matches('0').len() > 18 {
        return Err(input(
            "O valor passa do limite aceito (até 18 dígitos antes dos centavos). Confira as casas digitadas.",
        ));
    }
    match v.parse::<Money>() {
        Ok(m) if !m.value().is_negative() && !m.value().is_zero() => {
            Ok(Some(m.value().fixed_text(2).map_err(|_| input(message))?))
        }
        _ => Err(input(message)),
    }
}
fn opt_percent(value: &str, message: &str) -> Result<Option<String>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    let p = rules::percent(v).map_err(|_| input(message))?;
    Ok(Some(p.value().fixed_text(2).map_err(|_| input(message))?))
}
fn parse_money(value: &str) -> Option<Money> {
    value.parse().ok()
}

fn state_of(c: &StoredContract) -> InstrumentState {
    InstrumentState::parse(&c.state).unwrap_or(InstrumentState::Discarded)
}
fn status_of(c: &StoredContract) -> Option<ExecutionStatus> {
    c.execution_status
        .as_deref()
        .and_then(ExecutionStatus::parse)
}
fn perspective_of(c: &StoredContract) -> Perspective {
    Perspective::parse(&c.perspective).unwrap_or(Perspective::Expense)
}
fn kind_of(c: &StoredContract) -> ContractKind {
    ContractKind::parse(&c.kind).unwrap_or(ContractKind::Construction)
}
fn party_fits(p: &StoredContractParty, perspective: Perspective) -> bool {
    p.status == "active"
        && match perspective {
            Perspective::Revenue => p.is_client,
            Perspective::Expense => p.is_supplier,
        }
}
fn roles_label(p: &StoredContractParty) -> String {
    match (p.is_client, p.is_supplier) {
        (true, true) => "Cliente e fornecedor",
        (true, false) => "Cliente",
        (false, true) => "Fornecedor",
        _ => "Sem papel",
    }
    .into()
}
fn party_view(p: &StoredContractParty, caps: &Capabilities) -> PartyView {
    let kind = PartyKind::parse(&p.kind).unwrap_or(PartyKind::Company);
    PartyView {
        id: p.id.to_string(),
        name: p.name.clone(),
        document: caps
            .view
            .then(|| TaxId::stored(kind, &p.tax_id).ok())
            .flatten()
            .map(|t| t.display(caps.personal_data)),
        email: if caps.view { p.email.clone() } else { None },
        roles: roles_label(p),
    }
}

async fn capabilities(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    own: &StoredMember,
) -> Result<Capabilities, AuthError> {
    let administrator = own.role == "administrator" && actor.mfa;
    let granted: Vec<Capability> = tx
        .party_capabilities(tenant, actor.id)
        .await?
        .iter()
        .filter_map(|c| Capability::parse(c))
        .collect();
    Ok(Capabilities::resolve(&granted, administrator, actor.mfa))
}

/// Atos da pessoa na referência do contrato e se é gestora ativa.
struct Can {
    manage: bool,
    manager: bool,
    formalize: bool,
    /// Issue 26: Aprovar alteração no contrato (aprova versões do cronograma).
    approve: bool,
}

async fn can(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    contract: Uuid,
) -> Result<Can, AuthError> {
    let now = tx.now().await?;
    let acts = access::actions_on(tx, tenant, actor, contract, now).await?;
    let manage = acts.contains(&AccessAction::ManageContract);
    let manager = manage
        && tx
            .contract_managers(tenant, contract)
            .await?
            .iter()
            .any(|m| m.user_id == actor && m.inactivated_at.is_none());
    Ok(Can {
        manage,
        manager,
        formalize: acts.contains(&AccessAction::FormalizeContract),
        approve: acts.contains(&AccessAction::ApproveChange),
    })
}

/// Quem propôs ou aprovou a escolha ligada e quem registrou a assinatura do instrumento
/// (revisão 023, M2). O banco só responde a quem gere ou formaliza o contrato.
async fn participants(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Vec<Uuid>, AuthError> {
    let mut people = tx.contract_choice_people(tenant, contract).await?;
    people.extend(tx.contract_signers(tenant, contract).await?);
    Ok(people)
}

pub(super) const REASON_HIDDEN: &str =
    "Registrado; visível a quem gere ou formaliza o contrato e ao administrador";

/// Resta gestor ativo com Gerir contrato vigente (revisão 023, I4).
async fn effective_manager(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    l: &Loaded,
) -> Result<bool, AuthError> {
    let now = tx.now().await?;
    for m in l.managers.iter().filter(|m| m.inactivated_at.is_none()) {
        if access::actions_on(tx, tenant, m.user_id, l.c.id, now)
            .await?
            .contains(&AccessAction::ManageContract)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Tudo o que a ficha e os atos usam do contrato.
struct Loaded {
    c: StoredContract,
    works: Vec<StoredContractWork>,
    managers: Vec<StoredContractManager>,
    events: Vec<StoredStatusEvent>,
    policies: Vec<String>,
    documents: Vec<StoredContractDocument>,
    party: Option<StoredContractParty>,
    choice_parties: Vec<Option<Uuid>>,
    bases_current: bool,
    today: CivilDate,
    services: Services,
    stages: Stages,
    schedules: Schedules,
    starts: StartOrders,
    pauses: Pauses,
    measurements: Measurements,
}

async fn load(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    lock: bool,
) -> Result<Loaded, AuthError> {
    let c = tx
        .contract(tenant, contract, lock)
        .await?
        .ok_or_else(unavailable)?;
    let works = tx.contract_works(tenant, contract).await?;
    let managers = tx.contract_managers(tenant, contract).await?;
    let events = tx.contract_events(tenant, contract).await?;
    let policies = tx.contract_policies(tenant, contract).await?;
    let documents = tx.contract_documents(tenant, contract).await?;
    let party = match c.counterparty_id {
        Some(p) => tx.contract_party(tenant, p).await?,
        None => None,
    };
    let mut choice_parties = Vec::new();
    for w in works.iter().filter(|w| w.base_kind == "supplier_choice") {
        choice_parties.push(tx.contract_choice_party(tenant, w.base_id).await?);
    }
    let (_, bases_current, _) = tx.contract_checks(tenant, contract).await?;
    let today = date(&tx.contract_today().await?)?;
    let services = load_services(tx, tenant, contract).await?;
    let stages = Box::pin(load_stages(tx, tenant, contract)).await?;
    let schedules = Box::pin(load_schedules(tx, tenant, contract)).await?;
    let starts = Box::pin(load_start_orders(tx, tenant, contract)).await?;
    let pauses = Box::pin(load_pauses(tx, tenant, contract)).await?;
    let measurements = Box::pin(load_measurements(tx, tenant, contract)).await?;
    Ok(Loaded {
        c,
        works,
        managers,
        events,
        policies,
        documents,
        party,
        choice_parties,
        bases_current,
        today,
        services,
        stages,
        schedules,
        starts,
        pauses,
        measurements,
    })
}

impl Loaded {
    /// Issue 24 (CT-07): o calculado é a soma exata dos itens contratados e das
    /// incidências, sem novo arredondamento; cada obra concilia itens com a base.
    fn values(&self) -> rules::Values {
        let bases: Vec<Option<Money>> = if self.works.is_empty() {
            vec![]
        } else {
            vec![self.services.total()]
        };
        rules::values(
            self.c.declared_value.as_deref().and_then(parse_money),
            &bases,
        )
    }

    fn dates(&self) -> Option<Result<(), rules::ContractError>> {
        let c = &self.c;
        let (Some(from), Some(to), Some(start), Some(q), Some(u)) = (
            c.valid_from
                .as_deref()
                .and_then(|v| CivilDate::from_str(v).ok()),
            c.valid_to
                .as_deref()
                .and_then(|v| CivilDate::from_str(v).ok()),
            c.execution_start
                .as_deref()
                .and_then(|v| CivilDate::from_str(v).ok()),
            c.term_quantity,
            c.term_unit.as_deref().and_then(TermUnit::parse),
        ) else {
            return None;
        };
        let term = match rules::execution_term(start, u32::try_from(q).unwrap_or(0), u) {
            Ok(t) => t,
            Err(e) => return Some(Err(e)),
        };
        Some(rules::check_dates(from, to, start, term))
    }

    fn choices_fit(&self) -> bool {
        let p = perspective_of(&self.c);
        self.choice_parties
            .iter()
            .all(|cp| p == Perspective::Expense && cp.is_some() && *cp == self.c.counterparty_id)
    }

    fn signed(&self) -> bool {
        match (self.c.document_id, self.c.document_version_id) {
            (Some(d), Some(v)) => self
                .documents
                .iter()
                .any(|x| x.id == d && x.version_id == v && x.signed),
            _ => false,
        }
    }

    fn readiness(&self) -> Readiness {
        let c = &self.c;
        let kind = kind_of(c);
        Readiness {
            counterparty: self
                .party
                .as_ref()
                .is_some_and(|p| party_fits(p, perspective_of(c))),
            object: !c.object.trim().is_empty(),
            signature_date: c
                .signature_date
                .as_deref()
                .and_then(|v| CivilDate::from_str(v).ok())
                .is_some_and(|d| d <= self.today),
            dates: self.dates(),
            readjust: c.readjust_kind.is_some(),
            calendar: c.calendar_policy.is_some(),
            retention: c.retention_percent.is_some() && c.retention_basis.is_some(),
            approval_policies: self.policies.iter().any(|p| p == "approve_change")
                && self.policies.iter().any(|p| p == "authorize_payment"),
            kind_fields: (!kind.needs_limit() || c.maintenance_limit.is_some())
                && (!kind.needs_deliverables() || c.deliverables.is_some()),
            works: !self.works.is_empty() && self.choices_fit() && self.bases_current,
            values: Some(self.values()),
            signed_document: self.signed(),
            managers: self.managers.iter().any(|m| m.inactivated_at.is_none()),
        }
    }

    fn missing(&self) -> Vec<String> {
        let mut out = self.readiness().missing();
        if !self.bases_current && !self.works.is_empty() {
            out.push("Uma base do valor deixou de valer (revisão desaprovada ou aprovada de novo depois da inclusão, escolha anulada, escopo revisto ou revisão cotada devolvida para conferência ou desaprovada depois da cotação). Os serviços contratados são a fotografia anterior. Retire a obra e inclua de novo com a base atual; se a base era a escolha de fornecedor, use a revisão aprovada ou faça nova cotação.".into());
        }
        if !self.choices_fit() {
            out.push("Base em escolha de fornecedor exige contrato de despesa com o fornecedor escolhido como outra parte.".into());
        }
        out.extend(self.services.issues(&self.works));
        out.extend(self.stages.issues(
            &self.c.regime,
            &self.services,
            state_of(&self.c) == InstrumentState::Formalized,
        ));
        out
    }

    /// Pessoas impedidas de formalizar: quem editou, gere ou geriu, enviou e quem propôs ou
    /// aprovou a escolha ligada.
    fn impeded(&self, editors: &[Uuid], choice_people: &[Uuid]) -> Vec<Uuid> {
        let mut out: BTreeSet<Uuid> = editors.iter().copied().collect();
        out.extend(self.managers.iter().map(|m| m.user_id));
        out.extend(choice_people.iter().copied());
        out.extend(self.c.submitted_by);
        out.insert(self.c.created_by);
        out.into_iter().collect()
    }

    /// Situação anterior à pendência administrativa aberta.
    fn resume_to(&self) -> Option<ExecutionStatus> {
        self.events
            .iter()
            .rev()
            .find(|e| e.kind == "normal")
            .filter(|e| e.to_state == "administrative_pending")
            .and_then(|e| e.resume_to.as_deref())
            .and_then(ExecutionStatus::parse)
    }
}

fn choices<T: Copy>(
    all: &[T],
    code: fn(T) -> &'static str,
    label: fn(T) -> &'static str,
) -> Vec<Choice> {
    all.iter()
        .map(|v| Choice {
            value: code(*v).into(),
            label: label(*v).into(),
        })
        .collect()
}

fn cover_of(c: &StoredContract) -> CoverInput {
    let s = |v: &Option<String>| v.clone().unwrap_or_default();
    let n = |v: Option<i32>| v.map(|n| n.to_string()).unwrap_or_default();
    let u = |v: Option<Uuid>| v.map(|n| n.to_string()).unwrap_or_default();
    CoverInput {
        perspective: c.perspective.clone(),
        kind: c.kind.clone(),
        regime: c.regime.clone(),
        object: c.object.clone(),
        external_reference: s(&c.external_reference),
        counterparty_id: u(c.counterparty_id),
        proposal_date: s(&c.proposal_date),
        signature_date: s(&c.signature_date),
        valid_from: s(&c.valid_from),
        valid_to: s(&c.valid_to),
        execution_start: s(&c.execution_start),
        term_quantity: n(c.term_quantity),
        term_unit: s(&c.term_unit),
        declared_value: s(&c.declared_value),
        readjust_kind: s(&c.readjust_kind),
        readjust_index: s(&c.readjust_index),
        readjust_base_date: s(&c.readjust_base_date),
        readjust_months: n(c.readjust_months),
        calendar_policy: s(&c.calendar_policy),
        retention_percent: s(&c.retention_percent),
        retention_basis: s(&c.retention_basis),
        maintenance_limit: s(&c.maintenance_limit),
        deliverables: s(&c.deliverables),
        fee_percent: s(&c.fee_percent),
        fee_base_contract_id: u(c.fee_base_contract_id),
        document_id: u(c.document_id),
    }
}

fn status_label(value: &str) -> String {
    ExecutionStatus::parse(value)
        .map(|s| s.label().to_owned())
        .unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
pub struct ContractQuery {
    pub contract: Option<String>,
}

async fn reachable(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
) -> Result<BTreeSet<Uuid>, AuthError> {
    let now = tx.now().await?;
    access::scopes_with_any(tx, tenant, actor, &[AccessAction::View], now).await
}

#[allow(clippy::too_many_lines)]
async fn contract_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &ContractQuery,
) -> Result<ContractState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = ContractState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        contracts: vec![],
        creatable: vec![],
        selected: None,
        abilities: ContractAbilities {
            manage: false,
            manager: false,
            formalize: false,
            registry: false,
            personal_data: false,
            mfa: actor.mfa,
        },
        detail: None,
        parties: vec![],
        perspectives: choices(Perspective::ALL, Perspective::as_str, Perspective::label),
        kinds: choices(ContractKind::ALL, ContractKind::as_str, ContractKind::label),
        regimes: choices(Regime::ALL, Regime::as_str, Regime::label),
        term_units: choices(TermUnit::ALL, TermUnit::as_str, TermUnit::label),
        readjust_kinds: choices(ReadjustKind::ALL, ReadjustKind::as_str, ReadjustKind::label),
        calendar_policies: [SchedulePolicy::FixedDays, SchedulePolicy::Civil]
            .iter()
            .map(|p| Choice {
                value: p.as_str().into(),
                label: p.label().into(),
            })
            .collect(),
        ruleset: rules::RULESET.into(),
        today: String::new(),
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(state);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(summary(&org, &own)?);
    state.today = tx.contract_today().await?;
    let caps = capabilities(tx, actor, tenant, &own).await?;
    state.abilities.registry = caps.view;
    state.abilities.personal_data = caps.personal_data;
    let reach = reachable(tx, tenant, actor.id).await?;
    let stored: Vec<StoredContract> = tx
        .contracts(tenant)
        .await?
        .into_iter()
        .filter(|c| reach.contains(&c.id))
        .collect();
    // Uma consulta para os nomes das outras partes (revisão 023, M8).
    let party_ids: Vec<Uuid> = stored.iter().filter_map(|c| c.counterparty_id).collect();
    let party_names: BTreeMap<Uuid, String> = tx
        .contract_party_names(tenant, &party_ids)
        .await?
        .into_iter()
        .collect();
    let names: BTreeMap<Uuid, String> = stored
        .iter()
        .map(|c| {
            let name = c
                .counterparty_id
                .and_then(|p| party_names.get(&p).cloned())
                .unwrap_or_default();
            (c.id, name)
        })
        .collect();
    state.contracts = stored
        .iter()
        .map(|c| ContractSummary {
            id: c.id.to_string(),
            code: c.code.clone(),
            object: c.object.chars().take(120).collect(),
            kind: kind_of(c).label().into(),
            state: c.state.clone(),
            state_label: state_of(c).label().into(),
            execution_label: c
                .execution_status
                .as_deref()
                .map(status_label)
                .unwrap_or_else(|| "Sem execução: contrato não formalizado".into()),
            counterparty: names.get(&c.id).cloned().unwrap_or_default(),
            declared_value: c
                .declared_value
                .as_deref()
                .map(money_label)
                .unwrap_or_else(|| "Valor não informado".into()),
        })
        .collect();
    let now = tx.now().await?;
    let managed =
        access::scopes_with_any(tx, tenant, actor.id, &[AccessAction::ManageContract], now).await?;
    // Sem o limite da lista: referência com contrato não reaparece como abrível (M9).
    let managed_ids: Vec<Uuid> = managed.iter().copied().collect();
    let existing: BTreeSet<Uuid> = tx
        .contract_ids_among(tenant, &managed_ids)
        .await?
        .into_iter()
        .collect();
    state.creatable = tx
        .access_scopes(tenant)
        .await?
        .into_iter()
        .filter(|s| s.kind == "contract" && managed.contains(&s.id) && !existing.contains(&s.id))
        .map(|s| Choice {
            value: s.id.to_string(),
            label: s.name,
        })
        .collect();
    let Some(selected) = &query.contract else {
        return Ok(state);
    };
    let contract = id(selected)?;
    if !reach.contains(&contract) {
        return Err(unavailable());
    }
    let l = Box::pin(load(tx, tenant, contract, false)).await?;
    let me = can(tx, tenant, actor.id, contract).await?;
    state.selected = Some(contract.to_string());
    state.abilities.manage = me.manage;
    state.abilities.manager = me.manager;
    state.abilities.formalize = me.formalize;
    let instrument = state_of(&l.c);
    let full = own.role == "administrator" && actor.mfa;
    let see_people = full || me.manager;
    if me.manager && instrument == InstrumentState::Draft && caps.view {
        let perspective = perspective_of(&l.c);
        state.parties = tx
            .contract_parties(tenant)
            .await?
            .iter()
            .filter(|p| party_fits(p, perspective))
            .map(|p| party_view(p, &caps))
            .collect();
    }
    let values = l.values();
    let missing = l.missing();
    let editors = tx.contract_editors(tenant, contract).await?;
    let choice_people = if me.formalize && instrument == InstrumentState::Submitted {
        participants(tx, tenant, contract).await?
    } else {
        vec![]
    };
    let mut blocker = String::new();
    let mut can_formalize = false;
    if me.formalize && instrument == InstrumentState::Submitted {
        if !actor.mfa {
            blocker = "Formalizar exige a verificação em duas etapas nesta sessão.".into();
        } else if !missing.is_empty() {
            blocker =
                "O contrato deixou de estar pronto. Devolva ao rascunho para a gestão corrigir."
                    .into();
        } else {
            let amount = values.declared.ok_or_else(AuthError::unavailable)?;
            match access::formalize_authority(
                tx,
                tenant,
                actor.id,
                contract,
                (contract, l.c.version),
                l.c.submitted_by.unwrap_or(l.c.created_by),
                l.impeded(&editors, &choice_people),
                amount,
                now,
            )
            .await?
            {
                access::Authority::Granted(_) => can_formalize = true,
                access::Authority::Conflict => {
                    blocker = "Você editou, gere ou enviou este contrato, participou da escolha de fornecedor ligada, registrou a assinatura do instrumento ou tem ligação por delegação com essas pessoas. Outra pessoa com Formalizar contrato precisa formalizar.".into()
                }
                access::Authority::Limit => {
                    blocker = "Sua alçada não cobre o valor deste contrato.".into()
                }
                access::Authority::Denied => {
                    blocker = "Seu vínculo não permite formalizar agora.".into()
                }
            }
        }
    }
    let mut base_options = vec![];
    if me.manager && instrument == InstrumentState::Draft {
        let works: BTreeMap<Uuid, String> = tx
            .contract_candidate_works(tenant, contract)
            .await?
            .into_iter()
            .collect();
        let budgets: BTreeMap<Uuid, String> = tx
            .contract_budgets(tenant, contract)
            .await?
            .into_iter()
            .collect();
        let perspective = perspective_of(&l.c);
        // O banco devolve só as bases que o gestor pode usar: revisão de orçamento que
        // consulta ou edita, escolha de cotação que conduz ou aprova (revisão 023, I1 e M8).
        for o in tx.contract_base_options(tenant, contract).await? {
            let kind = BaseKind::parse(&o.base_kind).unwrap_or(BaseKind::BudgetRevision);
            let usable = match kind {
                BaseKind::BudgetRevision => true,
                BaseKind::SupplierChoice => perspective == Perspective::Expense,
            };
            if !usable || l.works.iter().any(|w| w.work_id == o.work_id) {
                continue;
            }
            // Revisão 025-fix, m5: a escolha cuja revisão cotada voltou para conferência
            // ou foi desaprovada depois da cotação não sai da lista sem explicação; fica
            // marcada como indisponível, com a saída.
            let label = match kind {
                BaseKind::BudgetRevision => format!("Revisão {} aprovada", o.ordinal),
                BaseKind::SupplierChoice
                    if !tx.contract_choice_origin_intact(tenant, o.base_id).await? =>
                {
                    format!(
                        "Escolha aprovada da cotação, rodada {} (indisponível: a revisão cotada voltou para conferência ou foi desaprovada depois da cotação; faça nova cotação)",
                        o.ordinal
                    )
                }
                BaseKind::SupplierChoice => {
                    format!("Escolha aprovada da cotação, rodada {}", o.ordinal)
                }
            };
            base_options.push(BaseOption {
                work_id: o.work_id.to_string(),
                work: works.get(&o.work_id).cloned().unwrap_or_default(),
                budget_id: o.budget_id.to_string(),
                budget: budgets.get(&o.budget_id).cloned().unwrap_or_default(),
                base_kind: o.base_kind.clone(),
                base_id: o.base_id.to_string(),
                label: format!("{label}: {}", money_label(&o.amount)),
                amount: o.amount.clone(),
            });
        }
    }
    let mut fee_bases = vec![];
    if me.manager && instrument == InstrumentState::Draft && kind_of(&l.c).admits_fee() {
        fee_bases = stored
            .iter()
            .filter(|o| o.id != contract && o.state != "discarded")
            .map(|o| Choice {
                value: o.id.to_string(),
                label: format!(
                    "{} {}",
                    o.code,
                    o.object.chars().take(60).collect::<String>()
                ),
            })
            .collect();
    }
    let manager_label = |user: Uuid, email: &str| {
        if see_people || user == actor.id {
            email.to_owned()
        } else {
            "Gestor do contrato".to_owned()
        }
    };
    let emails: BTreeMap<Uuid, String> = l
        .managers
        .iter()
        .map(|m| (m.user_id, m.email.clone()))
        .collect();
    let mut effective: BTreeMap<Uuid, String> = BTreeMap::new();
    for e in &l.events {
        if let Some(target) = e.corrects_id {
            effective.insert(target, e.effective_on.clone());
        } else {
            effective.insert(e.id, e.effective_on.clone());
        }
    }
    let sequences: BTreeMap<Uuid, i32> = l.events.iter().map(|e| (e.id, e.sequence)).collect();
    let document_label = match (l.c.document_id, l.c.document_version_id) {
        (Some(d), Some(v)) => l
            .documents
            .iter()
            .find(|x| x.id == d)
            .map(|x| {
                if x.version_id == v {
                    format!(
                        "{} (versão {}){}",
                        x.title,
                        x.number,
                        if x.signed {
                            ", assinatura externa registrada"
                        } else {
                            ", sem assinatura registrada na versão vigente"
                        }
                    )
                } else {
                    format!(
                        "{}: a versão escolhida não é mais a vigente. Escolha de novo.",
                        x.title
                    )
                }
            })
            .unwrap_or_else(|| "Documento fora do seu acesso ou retirado".into()),
        _ => "Nenhum instrumento escolhido".into(),
    };
    // Justificativas e motivos: quem gere ou formaliza o contrato, o administrador com
    // segundo fator e quem registrou, como no histórico (revisão 023, M1).
    let see_reasons = full || me.manage || me.formalize;
    let reason_text = |text: &str, author: Option<Uuid>| {
        if text.is_empty() || see_reasons || author == Some(actor.id) {
            text.to_owned()
        } else {
            REASON_HIDDEN.to_owned()
        }
    };
    let add_manager = me.manager || (full && !effective_manager(tx, tenant, &l).await?);
    // Issue 26: quem aprova alterações lê o motivo da reprogramação que vai decidir.
    let approval = Box::pin(schedules::approval_state(
        tx,
        actor,
        tenant,
        &l,
        me.approve,
        me.manage || me.manager,
    ))
    .await?;
    let schedule = l.schedules.view(&l, me.manager, &approval, &|author| {
        see_reasons || me.approve || author == Some(actor.id)
    });
    let company = state
        .organization
        .as_ref()
        .map(|o| o.name.clone())
        .unwrap_or_default();
    let start_order = Box::pin(start_orders::start_order_view(
        tx,
        actor,
        tenant,
        &l,
        &me,
        &company,
        &|author| see_reasons || author == Some(actor.id),
    ))
    .await?;
    let pause = Box::pin(pauses::pause_view(
        tx,
        actor,
        tenant,
        &l,
        &me,
        see_people,
        &|author| see_reasons || author == Some(actor.id),
    ))
    .await?;
    let measurement = Box::pin(measurements::measurement_view(
        tx,
        actor,
        tenant,
        &l,
        see_people,
        &|author| see_reasons || author == Some(actor.id),
    ))
    .await?;
    let status = status_of(&l.c);
    let c = &l.c;
    let base_warning = if instrument == InstrumentState::Formalized && !l.bases_current {
        "Uma base de valor deste contrato deixou de valer no orçamento ou na cotação. O contrato continua formalizado com os valores fotografados; a mudança segue por aditivo, em etapa própria.".to_owned()
    } else {
        String::new()
    };
    let next_step = match instrument {
        InstrumentState::Draft if missing.is_empty() => {
            "Pronto para enviar à formalização.".to_owned()
        }
        InstrumentState::Draft => missing.first().cloned().unwrap_or_default(),
        InstrumentState::Submitted => {
            "Aguardando quem tem Formalizar contrato, com alçada para o valor e sem participação no rascunho.".into()
        }
        InstrumentState::Formalized => {
            "Contrato formalizado. Execução, medição e faturamento passam a poder referenciá-lo nas etapas próprias.".into()
        }
        InstrumentState::Discarded => "Rascunho descartado. Nada foi apagado; o registro fica no histórico.".into(),
    };
    state.detail = Some(ContractDetail {
        id: c.id.to_string(),
        code: c.code.clone(),
        version: c.version,
        state: c.state.clone(),
        state_label: instrument.label().into(),
        execution_status: c.execution_status.clone().unwrap_or_default(),
        execution_label: status
            .map(|s| s.label().to_owned())
            .unwrap_or_else(|| "Sem execução: contrato não formalizado".into()),
        operable: instrument.allows_execution(),
        cover: cover_of(c),
        perspective_label: perspective_of(c).label().into(),
        kind_label: kind_of(c).label().into(),
        regime_label: Regime::parse(&c.regime)
            .map(|r| r.label())
            .unwrap_or_default()
            .into(),
        counterparty: l.party.as_ref().map(|p| party_view(p, &caps)),
        execution_end: c.execution_end.as_deref().map(br_date).unwrap_or_default(),
        term_days: c
            .term_days
            .map(|d| format!("{d} dias corridos"))
            .unwrap_or_default(),
        values: ValuesView {
            declared: values
                .declared
                .map(|v| money_label(&v.to_string()))
                .unwrap_or_else(|| "Não informado".into()),
            calculated: values
                .calculated
                .map(|v| money_label(&v.to_string()))
                .unwrap_or_else(|| "Sem bases".into()),
            difference: values
                .difference
                .map(|v| money_label(&v.to_string()))
                .unwrap_or_else(|| "Não calculada".into()),
            consolidable: values.consolidable,
        },
        works: l
            .works
            .iter()
            .map(|w| WorkView {
                id: w.id.to_string(),
                work: w.work_name.clone(),
                budget: w.budget_name.clone(),
                base_kind: w.base_kind.clone(),
                base_label: BaseKind::parse(&w.base_kind)
                    .map(|k| k.label())
                    .unwrap_or_default()
                    .into(),
                amount: w.base_amount.clone(),
                amount_label: money_label(&w.base_amount),
                current: l.bases_current,
            })
            .collect(),
        managers: l
            .managers
            .iter()
            .map(|m| ManagerView {
                user_id: m.user_id.to_string(),
                label: manager_label(m.user_id, &m.email),
                active: m.inactivated_at.is_none(),
                since: br_time(m.added_at),
                until: m.inactivated_at.map(br_time).unwrap_or_default(),
            })
            .collect(),
        events: l
            .events
            .iter()
            .map(|e| StatusEventView {
                id: e.id.to_string(),
                sequence: e.sequence,
                correction: e.kind == "correction",
                from_label: status_label(&e.from_state),
                to_label: status_label(&e.to_state),
                effective_on: br_date(&e.effective_on),
                justification: reason_text(&e.justification, Some(e.actor_id)),
                // Issue 27: o início vem da ordem autorizada por quem formaliza.
                author: match emails.get(&e.actor_id) {
                    Some(m) => manager_label(e.actor_id, m),
                    None if e.from_state == "not_started" && e.to_state == "in_progress" => {
                        if e.actor_id == actor.id {
                            actor.email.clone()
                        } else {
                            "Quem formaliza o contrato, pela ordem de início".to_owned()
                        }
                    }
                    None => manager_label(e.actor_id, "Gestor do contrato"),
                },
                correctable: e.kind == "normal"
                    && !(e.from_state == "not_started" && e.to_state == "in_progress"),
                recorded_at: br_time(e.recorded_at),
                corrects: e.corrects_id.and_then(|t| sequences.get(&t).copied()),
                effective_now: effective.get(&e.id).map(|d| br_date(d)).unwrap_or_default(),
            })
            .collect(),
        missing: if instrument == InstrumentState::Draft {
            missing.clone()
        } else {
            vec![]
        },
        next_step,
        document_label,
        return_reason: reason_text(c.return_reason.as_deref().unwrap_or_default(), None),
        discard_reason: reason_text(c.discard_reason.as_deref().unwrap_or_default(), None),
        formalized_label: match (c.formalized_at, c.formalized_by) {
            (Some(at), Some(by)) => format!(
                "Formalizado em {} por {}",
                br_time(at),
                if see_people || by == actor.id {
                    tx.org_member(tenant, by)
                        .await?
                        .map(|m| m.email)
                        .unwrap_or_else(|| "pessoa sem vínculo atual".into())
                } else {
                    "quem formaliza o contrato".into()
                }
            ),
            _ => String::new(),
        },
        created_label: format!("Rascunho aberto em {}", br_time(c.created_at)),
        resume_label: l
            .resume_to()
            .map(|s| s.label().to_owned())
            .unwrap_or_default(),
        base_options,
        documents: if me.manager && instrument == InstrumentState::Draft {
            l.documents
                .iter()
                .map(|d| DocumentChoice {
                    id: d.id.to_string(),
                    label: format!(
                        "{} (versão {}){}",
                        d.title,
                        d.number,
                        if d.signed {
                            ", assinada"
                        } else {
                            ", sem assinatura registrada"
                        }
                    ),
                    signed: d.signed,
                })
                .collect()
        } else {
            vec![]
        },
        fee_bases,
        can_edit: me.manager && instrument == InstrumentState::Draft,
        can_submit: me.manager && instrument == InstrumentState::Draft && missing.is_empty(),
        can_return: (me.manager || me.formalize) && instrument == InstrumentState::Submitted,
        can_discard: me.manager
            && matches!(
                instrument,
                InstrumentState::Draft | InstrumentState::Submitted
            ),
        can_formalize,
        formalize_blocker: blocker,
        can_record_status: me.manager && instrument == InstrumentState::Formalized,
        can_add_manager: add_manager && instrument != InstrumentState::Discarded,
        base_warning,
        services: l.services.view(
            &l.works,
            me.manager && instrument == InstrumentState::Draft,
            instrument,
            &|author| see_reasons || author == Some(actor.id),
        ),
        stages: Box::new(l.stages.view(
            &l.c.regime,
            &l.services,
            &l.works,
            me.manager && instrument == InstrumentState::Draft,
            instrument == InstrumentState::Formalized,
            &|author| see_reasons || author == Some(actor.id),
        )),
        schedule: Box::new(schedule),
        start_order: Box::new(start_order),
        pause: Box::new(pause),
        measurement: Box::new(measurement),
    });
    Ok(state)
}

fn act(command: &ContractCommand) -> &'static str {
    match command {
        ContractCommand::Create { .. } => "contracts.create",
        ContractCommand::SaveCover { .. } => "contracts.save_cover",
        ContractCommand::AddWork { .. } => "contracts.add_work",
        ContractCommand::RemoveWork { .. } => "contracts.remove_work",
        ContractCommand::AddManager { .. } => "contracts.add_manager",
        ContractCommand::RemoveManager { .. } => "contracts.remove_manager",
        ContractCommand::Submit { .. } => "contracts.submit",
        ContractCommand::Return { .. } => "contracts.return",
        ContractCommand::Discard { .. } => "contracts.discard",
        ContractCommand::Formalize { .. } => "contracts.formalize",
        ContractCommand::RecordStatus { .. } => "contracts.record_status",
        ContractCommand::CorrectStatus { .. } => "contracts.correct_status",
        ContractCommand::JustifyOrigins { .. } => "contracts.justify_origins",
        ContractCommand::SaveIncidence { .. } => "contracts.save_incidence",
        ContractCommand::RemoveIncidence { .. } => "contracts.remove_incidence",
        ContractCommand::SaveDimension { .. } => "contracts.save_dimension",
        ContractCommand::SaveStageCriterion { .. } => "contracts.save_stage_criterion",
        ContractCommand::OpenSchedule { .. } => "contracts.open_schedule",
        ContractCommand::SaveScheduleGroup { .. } => "contracts.save_schedule_group",
        ContractCommand::ApproveSchedule { .. } => "contracts.approve_schedule",
        ContractCommand::DiscardSchedule { .. } => "contracts.discard_schedule",
        ContractCommand::PrepareStartOrder { .. } => "contracts.prepare_start_order",
        ContractCommand::AuthorizeStartOrder { .. } => "contracts.authorize_start_order",
        ContractCommand::DiscardStartOrder { .. } => "contracts.discard_start_order",
        ContractCommand::PreparePause { .. } => "contracts.prepare_pause",
        ContractCommand::DecidePause { .. } => "contracts.decide_pause",
        ContractCommand::PrepareResume { .. } => "contracts.prepare_resume",
        ContractCommand::PrepareAdjustment { .. } => "contracts.prepare_adjustment",
        ContractCommand::RecordIrregular { .. } => "contracts.record_irregular",
        ContractCommand::PrepareMeasurement { .. } => "contracts.prepare_measurement",
        ContractCommand::SaveMeasurement { .. } => "contracts.save_measurement",
        ContractCommand::DecideMeasurement { .. } => "contracts.decide_measurement",
    }
}

fn head(
    perspective: &str,
    kind: &str,
    regime: &str,
) -> Result<(Perspective, ContractKind, Regime), AuthError> {
    let p = Perspective::parse(perspective)
        .ok_or_else(|| input("Escolha se o contrato é receita ou despesa para a empresa."))?;
    let k = ContractKind::parse(kind).ok_or_else(|| input("Escolha o tipo de contrato."))?;
    let r = Regime::parse(regime)
        .ok_or_else(|| input("Escolha o regime: preço unitário ou preço global."))?;
    Ok((p, k, r))
}

/// Capa validada e os rótulos dos campos que mudaram, para a trilha.
async fn cover(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    l: &Loaded,
    input_cover: &CoverInput,
    registry: bool,
) -> Result<(ContractCover, Vec<&'static str>, Option<String>), AuthError> {
    let c = &l.c;
    let (perspective, kind, regime) = head(
        &input_cover.perspective,
        &input_cover.kind,
        &input_cover.regime,
    )?;
    let object = free_text(
        &input_cover.object,
        3,
        4000,
        "Objeto: de 3 a 4.000 caracteres.",
    )?;
    let external_reference = opt_line(
        &input_cover.external_reference,
        1,
        80,
        "Referência externa: até 80 caracteres, numa linha.",
    )?;
    let counterparty_id = opt_uuid(
        &input_cover.counterparty_id,
        "Escolha a outra parte na lista.",
    )?;
    let mut party_name = None;
    if counterparty_id != c.counterparty_id || perspective.as_str() != c.perspective {
        if let Some(p) = counterparty_id {
            if !registry {
                return Err(registry_denied());
            }
            let party = tx
                .contract_party(tenant, p)
                .await?
                .filter(|x| party_fits(x, perspective))
                .ok_or_else(|| input(match perspective {
                    Perspective::Revenue => "Na receita, a outra parte é um cliente ativo do cadastro. Escolha outra ou atualize o cadastro.",
                    Perspective::Expense => "Na despesa, a outra parte é um fornecedor ativo do cadastro. Escolha outra ou atualize o cadastro.",
                }))?;
            party_name = Some(party.name);
        }
        if l.works.iter().any(|w| w.base_kind == "supplier_choice") {
            return Err(conflict(
                "contract_choice_bound",
                "Há obra com base em escolha de fornecedor, que fixa a outra parte e a despesa. Retire essa obra antes de mudar a outra parte ou a perspectiva. Nada foi gravado.",
            ));
        }
    }
    let proposal_date = opt_date(&input_cover.proposal_date, "Confira a data da proposta.")?;
    let signature_date = opt_date(&input_cover.signature_date, "Confira a data de assinatura.")?;
    if signature_date.is_some_and(|d| d > l.today) {
        return Err(input("A data de assinatura não pode estar no futuro."));
    }
    if let (Some(p), Some(s)) = (proposal_date, signature_date)
        && p > s
    {
        return Err(input(
            "A data da proposta vem antes ou no mesmo dia da assinatura.",
        ));
    }
    let valid_from = opt_date(&input_cover.valid_from, "Confira o início da vigência.")?;
    let valid_to = opt_date(&input_cover.valid_to, "Confira o fim da vigência.")?;
    let execution_start = opt_date(
        &input_cover.execution_start,
        "Confira o início previsto da execução.",
    )?;
    let term_unit = if input_cover.term_unit.trim().is_empty() {
        None
    } else {
        Some(
            TermUnit::parse(input_cover.term_unit.trim())
                .ok_or_else(|| input("Escolha a unidade do prazo."))?,
        )
    };
    let term_quantity = opt_int(
        &input_cover.term_quantity,
        1,
        3660,
        "Prazo: de 1 a 3.660 dias corridos ou de 1 a 120 meses.",
    )?;
    let mut execution_end = None;
    let mut term_days = None;
    match (term_quantity, term_unit) {
        (Some(q), Some(u)) => {
            let start = execution_start
                .ok_or_else(|| input("Informe o início previsto para calcular o término."))?;
            let term =
                rules::execution_term(start, u32::try_from(q).unwrap_or(0), u).map_err(rule)?;
            if let (Some(from), Some(to)) = (valid_from, valid_to) {
                rules::check_dates(from, to, start, term).map_err(rule)?;
            }
            execution_end = Some(term.end.to_string());
            term_days = Some(i32::try_from(term.days).map_err(|_| AuthError::unavailable())?);
        }
        (None, None) => {}
        _ => return Err(input("Informe o prazo com a quantidade e a unidade.")),
    }
    if let (Some(from), Some(to)) = (valid_from, valid_to)
        && to < from
    {
        return Err(rule(rules::ContractError::ValidityReversed));
    }
    let declared_value = opt_money(
        &input_cover.declared_value,
        "Valor do contrato: maior que zero, com até duas casas decimais.",
    )?;
    let readjust_kind = if input_cover.readjust_kind.trim().is_empty() {
        None
    } else {
        Some(
            ReadjustKind::parse(input_cover.readjust_kind.trim())
                .ok_or_else(|| input("Escolha a política de reajuste."))?,
        )
    };
    let (readjust_index, readjust_base_date, readjust_months) = match readjust_kind {
        Some(ReadjustKind::Index) => (
            Some(line_text(
                &input_cover.readjust_index,
                2,
                80,
                "Nome do índice: de 2 a 80 caracteres.",
            )?),
            Some(
                opt_date(
                    &input_cover.readjust_base_date,
                    "Confira a data-base do reajuste.",
                )?
                .ok_or_else(|| input("Informe a data-base do reajuste."))?
                .to_string(),
            ),
            Some(
                opt_int(
                    &input_cover.readjust_months,
                    1,
                    120,
                    "Periodicidade: de 1 a 120 meses.",
                )?
                .ok_or_else(|| input("Informe a periodicidade do reajuste em meses."))?,
            ),
        ),
        _ => (None, None, None),
    };
    let calendar_policy = if input_cover.calendar_policy.trim().is_empty() {
        None
    } else {
        Some(
            SchedulePolicy::parse(input_cover.calendar_policy.trim())
                .ok_or_else(|| input("Escolha a política de calendário."))?
                .as_str()
                .to_owned(),
        )
    };
    let retention_percent = opt_percent(
        &input_cover.retention_percent,
        "Retenção: de 0 a 100%, com até duas casas decimais.",
    )?;
    let retention_basis = opt_line(
        &input_cover.retention_basis,
        2,
        500,
        "Base da retenção: de 2 a 500 caracteres, numa linha.",
    )?;
    if retention_percent.is_some() != retention_basis.is_some() {
        return Err(input("Informe juntos o percentual e a base da retenção."));
    }
    let maintenance_limit = if kind.needs_limit() {
        opt_money(
            &input_cover.maintenance_limit,
            "Limite da manutenção: maior que zero, com até duas casas decimais.",
        )?
    } else {
        None
    };
    let deliverables = if kind.needs_deliverables() && !input_cover.deliverables.trim().is_empty() {
        Some(free_text(
            &input_cover.deliverables,
            3,
            4000,
            "Entregáveis: de 3 a 4.000 caracteres.",
        )?)
    } else {
        None
    };
    let (fee_percent, fee_base_contract_id) = if kind.admits_fee() {
        let fee = if input_cover.fee_percent.trim().is_empty() {
            None
        } else {
            let p = opt_percent(
                &input_cover.fee_percent,
                "Remuneração: de 0,01 a 100%, com até duas casas.",
            )?;
            if p.as_deref()
                .is_some_and(|v| v.parse::<Money>().is_ok_and(|m| m.value().is_zero()))
            {
                return Err(input("Remuneração: de 0,01 a 100%, com até duas casas."));
            }
            p
        };
        let base = opt_uuid(
            &input_cover.fee_base_contract_id,
            "Escolha o contrato base na lista.",
        )?;
        if fee.is_some() != base.is_some() {
            return Err(input(
                "Remuneração percentual exige o percentual e o contrato base.",
            ));
        }
        if let Some(b) = base {
            if b == c.id {
                return Err(rule(rules::ContractError::BaseCycle));
            }
            tx.contract(tenant, b, false)
                .await?
                .filter(|o| o.state != "discarded")
                .ok_or_else(|| {
                    input("O contrato base precisa estar no seu acesso e não descartado.")
                })?;
            let bases: BTreeMap<Uuid, Uuid> =
                tx.contract_fee_bases(tenant).await?.into_iter().collect();
            if rules::base_cycle(c.id, b, &bases) {
                return Err(rule(rules::ContractError::BaseCycle));
            }
        }
        (fee, base)
    } else {
        (None, None)
    };
    let document = match opt_uuid(&input_cover.document_id, "Escolha o instrumento na lista.")? {
        Some(d) => {
            let x = l
                .documents
                .iter()
                .find(|x| x.id == d)
                .ok_or_else(|| input("O instrumento é um documento ativo da categoria Contrato nesta referência. Anexe em Documentos e escolha de novo."))?;
            Some((x.id, x.version_id, x.sha256.clone()))
        }
        None => None,
    };
    let next = ContractCover {
        perspective: perspective.as_str().into(),
        kind: kind.as_str().into(),
        regime: regime.as_str().into(),
        object,
        external_reference,
        counterparty_id,
        proposal_date: proposal_date.map(|d| d.to_string()),
        signature_date: signature_date.map(|d| d.to_string()),
        valid_from: valid_from.map(|d| d.to_string()),
        valid_to: valid_to.map(|d| d.to_string()),
        execution_start: execution_start.map(|d| d.to_string()),
        term_quantity,
        term_unit: term_unit.map(|u| u.as_str().into()),
        execution_end,
        term_days,
        declared_value,
        readjust_kind: readjust_kind.map(|k| k.as_str().into()),
        readjust_index,
        readjust_base_date,
        readjust_months,
        calendar_policy,
        retention_percent,
        retention_basis,
        maintenance_limit,
        deliverables,
        fee_percent,
        fee_base_contract_id,
        document,
    };
    let mut changed = vec![];
    let mut note = |same: bool, label: &'static str| {
        if !same {
            changed.push(label);
        }
    };
    note(next.perspective == c.perspective, "Perspectiva");
    note(next.kind == c.kind, "Tipo");
    note(next.regime == c.regime, "Regime");
    note(next.object == c.object, "Objeto");
    note(
        next.external_reference == c.external_reference,
        "Referência externa",
    );
    note(next.counterparty_id == c.counterparty_id, "Outra parte");
    note(
        next.proposal_date == c.proposal_date && next.signature_date == c.signature_date,
        "Datas do instrumento",
    );
    note(
        next.valid_from == c.valid_from && next.valid_to == c.valid_to,
        "Vigência",
    );
    note(
        next.execution_start == c.execution_start
            && next.term_quantity == c.term_quantity
            && next.term_unit == c.term_unit,
        "Execução",
    );
    note(next.declared_value == c.declared_value, "Valor informado");
    note(
        next.readjust_kind == c.readjust_kind
            && next.readjust_index == c.readjust_index
            && next.readjust_base_date == c.readjust_base_date
            && next.readjust_months == c.readjust_months,
        "Reajuste",
    );
    note(
        next.calendar_policy == c.calendar_policy,
        "Política de calendário",
    );
    note(
        next.retention_percent == c.retention_percent && next.retention_basis == c.retention_basis,
        "Retenção",
    );
    note(
        next.maintenance_limit == c.maintenance_limit
            && next.deliverables == c.deliverables
            && next.fee_percent == c.fee_percent
            && next.fee_base_contract_id == c.fee_base_contract_id,
        "Campos do tipo",
    );
    note(
        next.document.as_ref().map(|d| d.1) == c.document_version_id,
        "Instrumento assinado",
    );
    Ok((next, changed, party_name))
}

impl AuthService {
    pub async fn contract_context(
        &self,
        token: &str,
        query: &ContractQuery,
    ) -> Result<ContractResponse, AuthError> {
        self.limit("contract-context", token, 120, 60).await?;
        if let Some(c) = &query.contract {
            id(c)?;
        }
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = Box::pin(contract_state(&mut tx, &actor, query)).await?;
        tx.commit().await?;
        Ok(ContractResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn contract_execute(
        &self,
        token: &str,
        command: ContractCommand,
        operation_key: Option<Uuid>,
    ) -> Result<ContractResponse, AuthError> {
        self.limit("contract-command", token, 120, 60).await?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
            return Err(context_changed());
        }
        membership_before_lock(&mut tx, &actor, tenant).await?;
        if !tx.org_lock_shared(tenant).await? {
            return Err(denied());
        }
        let own = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        let contract = id(command.contract_id())?;
        let reach = reachable(&mut tx, tenant, actor.id).await?;
        if !reach.contains(&contract) {
            return Err(unavailable());
        }
        let me = can(&mut tx, tenant, actor.id, contract).await?;
        let full = own.role == "administrator" && actor.mfa;
        match &command {
            ContractCommand::Create { .. } if !me.manage => return Err(manage_denied()),
            ContractCommand::Formalize { .. } if !me.formalize => return Err(formalize_denied()),
            ContractCommand::Formalize { .. } if !actor.mfa => return Err(mfa_required()),
            ContractCommand::Return { .. } if !(me.manager || me.formalize) => {
                return Err(manage_denied());
            }
            ContractCommand::CorrectStatus { .. } if !me.manager => return Err(manage_denied()),
            ContractCommand::CorrectStatus { .. } if !actor.mfa => return Err(mfa_required()),
            ContractCommand::AddManager { .. } if !me.manager && !full => {
                return Err(manage_denied());
            }
            // Issue 26: aprovar o cronograma é de quem aprova alterações, com segundo fator.
            ContractCommand::ApproveSchedule { .. } if !me.approve => {
                return Err(schedule_approve_denied());
            }
            ContractCommand::ApproveSchedule { .. } if !actor.mfa => return Err(mfa_required()),
            // Decisão 0024: quem gere o contrato (indicação ou Gerir contrato) não aprova.
            ContractCommand::ApproveSchedule { .. } if me.manage || me.manager => {
                return Err(schedules::manager_conflict());
            }
            // Issue 27 (decisão 0025): autorizar o início é de quem formaliza, com segundo
            // fator; quem gere o contrato (indicação ou Gerir contrato) não autoriza.
            ContractCommand::AuthorizeStartOrder { .. } if !me.formalize => {
                return Err(start_orders::start_denied());
            }
            ContractCommand::AuthorizeStartOrder { .. } if !actor.mfa => {
                return Err(mfa_required());
            }
            ContractCommand::AuthorizeStartOrder { .. } if me.manage || me.manager => {
                return Err(start_orders::start_manager_conflict());
            }
            // Issue 30 (decisão 0028): cada ato da paralisação com o seu papel.
            ContractCommand::DecidePause { act, .. } => pauses::precheck(act, &me, actor.mfa)?,
            // Issue 31 (decisão 0029): os papéis da medição são da obra; conferidos no ato.
            ContractCommand::PrepareMeasurement { .. }
            | ContractCommand::SaveMeasurement { .. }
            | ContractCommand::DecideMeasurement { .. } => {}
            ContractCommand::Create { .. }
            | ContractCommand::Formalize { .. }
            | ContractCommand::Return { .. }
            | ContractCommand::CorrectStatus { .. }
            | ContractCommand::AddManager { .. }
            | ContractCommand::ApproveSchedule { .. }
            | ContractCommand::AuthorizeStartOrder { .. } => {}
            _ if !me.manager => return Err(manage_denied()),
            _ => {}
        }
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        let query = ContractQuery {
            contract: Some(contract.to_string()),
        };
        if let protection::Operation::Replay(result) = &operation {
            let state = Box::pin(contract_state(&mut tx, &actor, &query)).await?;
            tx.commit().await?;
            return Ok(ContractResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
            });
        }
        let caps = capabilities(&mut tx, &actor, tenant, &own).await?;
        let message = Box::pin(
            self.contract_apply(&mut tx, &actor, full, caps.view, tenant, contract, &command),
        )
        .await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: Some(contract.to_string()),
            replay_message: None,
            scope_id: Some(contract),
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            Some(contract),
            Some(ENTITY),
            Some(contract),
        )
        .await?;
        let state = Box::pin(contract_state(&mut tx, &actor, &query)).await?;
        tx.commit().await?;
        Ok(ContractResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn contract_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        full: bool,
        registry: bool,
        tenant: Uuid,
        contract: Uuid,
        command: &ContractCommand,
    ) -> Result<String, AuthError> {
        let audit = |action: &'static str| {
            AuditDraft::new(action, ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", rules::RULESET)
        };
        if let ContractCommand::Create {
            perspective,
            kind,
            regime,
            object,
            ..
        } = command
        {
            let scope = tx
                .access_scopes(tenant)
                .await?
                .into_iter()
                .find(|s| s.id == contract && s.kind == "contract")
                .ok_or_else(unavailable)?;
            let (p, k, r) = head(perspective, kind, regime)?;
            let object = free_text(object, 3, 4000, "Objeto: de 3 a 4.000 caracteres.")?;
            let cover = ContractCover {
                perspective: p.as_str().into(),
                kind: k.as_str().into(),
                regime: r.as_str().into(),
                object,
                ..ContractCover::default()
            };
            // Revisão 023, I7: o limite anual do código com motivo e saída próprios.
            let full_year = || {
                conflict(
                    "contract_sequence_full",
                    "A empresa já abriu 99.999 contratos neste ano, o limite do código CT-NNNNN/AAAA. O próximo contrato só pode ser aberto no ano seguinte; fale com o suporte se precisar antes. Nada foi gravado.",
                )
            };
            if tx.contract_sequence_full(tenant).await? {
                return Err(full_year());
            }
            match tx
                .contract_insert(tenant, contract, &cover, actor.id)
                .await?
            {
                Saved::Refused if tx.contract_sequence_full(tenant).await? => {
                    return Err(full_year());
                }
                Saved::Duplicate => {
                    return Err(conflict(
                        "contract_exists",
                        "Esta referência já tem contrato. Abra o contrato existente na lista. Nada foi gravado.",
                    ));
                }
                other => done(other)?,
            }
            done(
                tx.contract_manager_insert(tenant, contract, actor.id, actor.id)
                    .await?,
            )?;
            let code = tx
                .contract(tenant, contract, false)
                .await?
                .map(|c| c.code)
                .ok_or_else(AuthError::unavailable)?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("contract_created")
                    .versions(None, 1)
                    .after("codigo", code.clone())
                    .after("perspectiva", p.label())
                    .after("tipo_contrato", k.label())
                    .after("regime", r.label()),
            )
            .await?;
            return Ok(format!(
                "Contrato {code} aberto como rascunho na referência {}. Você é o primeiro gestor. O rascunho não autoriza execução nem faturamento.",
                scope.name
            ));
        }
        // Issue 31: a troca de contrato do rascunho trava os dois contratos em ordem.
        if let ContractCommand::SaveMeasurement { measurement, .. } = command
            && let Some((other, _)) =
                measurements::target_of(&measurement.target).filter(|(o, _)| *o != contract)
        {
            tx.measurement_lock_contracts(tenant, &[contract, other])
                .await?;
        }
        let l = Box::pin(load(tx, tenant, contract, true)).await?;
        if command.expected_version() != Some(l.c.version) {
            return Err(version_conflict());
        }
        let instrument = state_of(&l.c);
        let draft_only = || {
            if instrument == InstrumentState::Draft {
                Ok(())
            } else {
                Err(conflict(
                    "contract_locked",
                    "O contrato já foi enviado ou formalizado: a capa e as obras não mudam. Correções depois da formalização seguem por aditivo ou revisão controlada, em etapa própria. Nada foi gravado.",
                ))
            }
        };
        let version = l.c.version;
        if matches!(
            command,
            ContractCommand::JustifyOrigins { .. }
                | ContractCommand::SaveIncidence { .. }
                | ContractCommand::RemoveIncidence { .. }
                | ContractCommand::SaveDimension { .. }
        ) {
            draft_only()?;
            // Issue 25 (decisão 0023, E5): o preço global é a soma das etapas.
            if matches!(command, ContractCommand::SaveIncidence { .. })
                && Regime::parse(&l.c.regime) == Some(Regime::GlobalPrice)
            {
                return Err(conflict(
                    "contract_global_incidence",
                    "Contrato por preço global não recebe incidência percentual: o preço global é a soma das etapas. Use o regime de preço unitário para remunerar por incidência. Nada foi gravado.",
                ));
            }
            return Box::pin(
                self.contract_services_apply(tx, actor, tenant, contract, &l, command),
            )
            .await;
        }
        if matches!(
            command,
            ContractCommand::OpenSchedule { .. }
                | ContractCommand::SaveScheduleGroup { .. }
                | ContractCommand::ApproveSchedule { .. }
                | ContractCommand::DiscardSchedule { .. }
        ) {
            return Box::pin(
                self.contract_schedule_apply(tx, actor, tenant, contract, &l, command),
            )
            .await;
        }
        if matches!(
            command,
            ContractCommand::PrepareStartOrder { .. }
                | ContractCommand::AuthorizeStartOrder { .. }
                | ContractCommand::DiscardStartOrder { .. }
        ) {
            return Box::pin(self.contract_start_apply(tx, actor, tenant, contract, &l, command))
                .await;
        }
        if matches!(
            command,
            ContractCommand::PreparePause { .. }
                | ContractCommand::DecidePause { .. }
                | ContractCommand::PrepareResume { .. }
                | ContractCommand::PrepareAdjustment { .. }
                | ContractCommand::RecordIrregular { .. }
        ) {
            return Box::pin(self.contract_pause_apply(tx, actor, tenant, contract, &l, command))
                .await;
        }
        if matches!(
            command,
            ContractCommand::PrepareMeasurement { .. }
                | ContractCommand::SaveMeasurement { .. }
                | ContractCommand::DecideMeasurement { .. }
        ) {
            return Box::pin(
                self.contract_measurement_apply(tx, actor, tenant, contract, &l, command),
            )
            .await;
        }
        if matches!(command, ContractCommand::SaveStageCriterion { .. }) {
            draft_only()?;
            return Box::pin(self.contract_stage_apply(tx, actor, tenant, contract, &l, command))
                .await;
        }
        match command {
            ContractCommand::Create { .. }
            | ContractCommand::JustifyOrigins { .. }
            | ContractCommand::SaveIncidence { .. }
            | ContractCommand::RemoveIncidence { .. }
            | ContractCommand::SaveDimension { .. }
            | ContractCommand::SaveStageCriterion { .. }
            | ContractCommand::OpenSchedule { .. }
            | ContractCommand::SaveScheduleGroup { .. }
            | ContractCommand::ApproveSchedule { .. }
            | ContractCommand::DiscardSchedule { .. }
            | ContractCommand::PrepareStartOrder { .. }
            | ContractCommand::AuthorizeStartOrder { .. }
            | ContractCommand::DiscardStartOrder { .. }
            | ContractCommand::PreparePause { .. }
            | ContractCommand::DecidePause { .. }
            | ContractCommand::PrepareResume { .. }
            | ContractCommand::PrepareAdjustment { .. }
            | ContractCommand::RecordIrregular { .. }
            | ContractCommand::PrepareMeasurement { .. }
            | ContractCommand::SaveMeasurement { .. }
            | ContractCommand::DecideMeasurement { .. } => Err(AuthError::unavailable()),
            ContractCommand::SaveCover {
                cover: input_cover, ..
            } => {
                draft_only()?;
                let (next, changed, party_name) =
                    Box::pin(cover(tx, tenant, &l, input_cover, registry)).await?;
                if changed.is_empty() {
                    return Ok("Nada mudou no rascunho.".into());
                }
                done(
                    tx.contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Cover(&next),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_draft_changed")
                        .versions(Some(version), version + 1)
                        .after("campos_alterados", changed.join(", "))
                        .after_if(
                            party_name.is_some(),
                            "outra_parte",
                            party_name.unwrap_or_default(),
                        )
                        .after_if(
                            next.declared_value != l.c.declared_value,
                            "valor_informado",
                            next.declared_value
                                .as_deref()
                                .map(money_label)
                                .unwrap_or_default(),
                        ),
                )
                .await?;
                Ok(format!(
                    "Rascunho gravado ({}). Confira o próximo ato na ficha.",
                    changed.join(", ")
                ))
            }
            ContractCommand::AddWork {
                work_id,
                budget_id,
                base_kind,
                base_id,
                ..
            } => {
                draft_only()?;
                if l.works.len() >= rules::MAX_WORKS {
                    return Err(input("O contrato chegou ao limite de 50 obras."));
                }
                let work = id(work_id)?;
                let budget = id(budget_id)?;
                let base = id(base_id)?;
                let kind =
                    BaseKind::parse(base_kind).ok_or_else(|| input("Escolha a base do valor."))?;
                if l.works.iter().any(|w| w.work_id == work) {
                    return Err(conflict(
                        "contract_work_exists",
                        "Esta obra já está no contrato. Retire a linha atual para trocar a base. Nada foi gravado.",
                    ));
                }
                let option = tx
                    .contract_base_options(tenant, contract)
                    .await?
                    .into_iter()
                    .find(|o| {
                        o.work_id == work && o.budget_id == budget && o.base_id == base && o.base_kind == kind.as_str()
                    })
                    .ok_or_else(|| conflict(
                        "contract_base_invalid",
                        "A base escolhida não está mais aprovada, não é desta obra ou deste contrato, ou o escopo foi revisto. Atualize e escolha de novo. Nada foi gravado.",
                    ))?;
                let now = tx.now().await?;
                let acts = access::actions_on(tx, tenant, actor.id, budget, now).await?;
                match kind {
                    BaseKind::BudgetRevision
                        if !(acts.contains(&AccessAction::View)
                            || acts.contains(&AccessAction::EditBudget)) =>
                    {
                        return Err(forbidden(
                            "contract_base_denied",
                            "Para usar a revisão aprovada como base, sua conta precisa consultar este orçamento. Nada foi gravado.",
                        ));
                    }
                    BaseKind::SupplierChoice => {
                        if !(acts.contains(&AccessAction::ManageQuotation)
                            || acts.contains(&AccessAction::ApproveSupplierSelection))
                        {
                            return Err(forbidden(
                                "contract_base_denied",
                                "Para usar a escolha de fornecedor como base, sua conta precisa conduzir ou aprovar cotações neste orçamento. Nada foi gravado.",
                            ));
                        }
                        let chosen = tx.contract_choice_party(tenant, base).await?;
                        if perspective_of(&l.c) != Perspective::Expense
                            || chosen.is_none()
                            || chosen != l.c.counterparty_id
                        {
                            return Err(conflict(
                                "contract_choice_party",
                                "A escolha de fornecedor serve a contrato de despesa cuja outra parte é o fornecedor escolhido. Ajuste a capa antes. Nada foi gravado.",
                            ));
                        }
                        // Revisão 024, I3: cada serviço contratado precisa do preço da
                        // proposta; item omitido, excluído ou equalizado não tem.
                        if !tx.contract_choice_complete(tenant, base).await? {
                            return Err(conflict(
                                "contract_choice_incomplete",
                                "A proposta escolhida tem item não cotado (omitido, excluído ou equalizado) e não vira serviços contratados, porque cada item precisa do preço do fornecedor. Use a revisão aprovada do orçamento como base desta obra. Nada foi gravado.",
                            ));
                        }
                        // Revisões 024-fix e 025, I-1: a revisão cotada voltou para
                        // conferência ou foi desaprovada depois da cotação; a estrutura e o
                        // rastreio do item podem ter mudado.
                        if !tx.contract_choice_origin_intact(tenant, base).await? {
                            return Err(conflict(
                                "contract_choice_origin_changed",
                                "A revisão do orçamento cotada voltou para conferência ou foi desaprovada depois da cotação, e o que foi cotado pode ter mudado de etapa ou de texto. A escolha não vira serviços contratados. Use a revisão aprovada do orçamento como base desta obra ou faça nova cotação. Nada foi gravado.",
                            ));
                        }
                    }
                    BaseKind::BudgetRevision => {}
                }
                match tx
                    .contract_work_insert(
                        tenant,
                        contract,
                        work,
                        budget,
                        kind.as_str(),
                        base,
                        &option.amount,
                        actor.id,
                    )
                    .await?
                {
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_base_refused",
                            "A base não pôde ser usada: ela pode já ser base de outro contrato ou ter mudado agora. Atualize e confira. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                // Issue 24: o banco fotografou os itens da base; as incidências recalculam.
                services::refresh(tx, tenant, contract, actor.id).await?;
                done(
                    tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                        .await?,
                )?;
                let work_name = tx
                    .contract_candidate_works(tenant, contract)
                    .await?
                    .into_iter()
                    .find(|w| w.0 == work)
                    .map(|w| w.1)
                    .unwrap_or_default();
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_work_added")
                        .versions(Some(version), version + 1)
                        .after("obra", work_name.clone())
                        .after("base", kind.label())
                        .after("valor_base", money_label(&option.amount)),
                )
                .await?;
                Ok(format!(
                    "Obra {work_name} incluída com a base {} de {}. Os itens da base foram copiados para Serviços contratados; mudanças posteriores no orçamento ou no catálogo não os alteram. O valor calculado foi atualizado.",
                    kind.label().to_lowercase(),
                    money_label(&option.amount)
                ))
            }
            ContractCommand::RemoveWork { link_id, .. } => {
                draft_only()?;
                let link = id(link_id)?;
                let w = l.works.iter().find(|w| w.id == link).ok_or_else(|| {
                    conflict(
                        "contract_work_missing",
                        "Esta obra já não está no contrato. Atualize a página. Nada foi gravado.",
                    )
                })?;
                if let Some(code) = l.services.excluding(link) {
                    return Err(conflict(
                        "contract_work_excluded",
                        &format!(
                            "A incidência {code} exclui um item desta obra. Grave a incidência sem essa exclusão antes de retirar a obra. Nada foi gravado."
                        ),
                    ));
                }
                done(tx.contract_work_delete(tenant, contract, link).await?)?;
                services::refresh(tx, tenant, contract, actor.id).await?;
                done(
                    tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_work_removed")
                        .versions(Some(version), version + 1)
                        .after("obra", w.work_name.clone())
                        .after("valor_base", money_label(&w.base_amount)),
                )
                .await?;
                Ok(format!("Obra {} retirada do rascunho.", w.work_name))
            }
            ContractCommand::AddManager { email, .. } => {
                if instrument == InstrumentState::Discarded {
                    return Err(refused());
                }
                let me = can(tx, tenant, actor.id, contract).await?;
                let effective = effective_manager(tx, tenant, &l).await?;
                if !me.manager && !(full && !effective) {
                    return Err(forbidden(
                        "contract_manager_denied",
                        "Indicar gestor exige ser gestor ativo do contrato. O administrador com verificação em duas etapas só indica quando não resta gestor com Gerir contrato vigente. Nada foi gravado.",
                    ));
                }
                let email = line_text(email, 3, 254, "Informe o e-mail da pessoa da empresa.")?;
                let user = tx
                    .contract_member(tenant, &email)
                    .await?
                    .ok_or_else(|| input("Não há pessoa ativa da empresa com este e-mail."))?;
                let now = tx.now().await?;
                if !access::actions_on(tx, tenant, user, contract, now)
                    .await?
                    .contains(&AccessAction::ManageContract)
                {
                    return Err(input(
                        "A pessoa precisa ter, antes, vínculo de Gestor com Gerir contrato nesta referência. Conceda em Permissões.",
                    ));
                }
                if l.managers
                    .iter()
                    .any(|m| m.user_id == user && m.inactivated_at.is_none())
                {
                    return Err(conflict(
                        "contract_manager_exists",
                        "Esta pessoa já é gestora ativa do contrato. Nada foi gravado.",
                    ));
                }
                done(
                    tx.contract_manager_insert(tenant, contract, user, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    // O administrador que indica o sucessor aparece pela própria função.
                    audit(if me.manager {
                        "contract_manager_added"
                    } else {
                        "contract_manager_designated"
                    })
                    .after("gestor", email.to_lowercase()),
                )
                .await?;
                Ok(format!(
                    "{} agora é gestor do contrato.",
                    email.to_lowercase()
                ))
            }
            ContractCommand::RemoveManager {
                user_id,
                replacement,
                reason,
                ..
            } => {
                if instrument == InstrumentState::Discarded {
                    return Err(refused());
                }
                let user = id(user_id)?;
                let gone = l
                    .managers
                    .iter()
                    .find(|m| m.user_id == user && m.inactivated_at.is_none())
                    .ok_or_else(|| {
                        conflict(
                            "contract_manager_missing",
                            "Esta pessoa não é gestora ativa. Atualize a página. Nada foi gravado.",
                        )
                    })?;
                let reason =
                    line_text(reason, 3, 200, "Motivo: de 3 a 200 caracteres, numa linha.")?;
                let mut added = None;
                if !replacement.trim().is_empty() {
                    let email = line_text(replacement, 3, 254, "Informe o e-mail do substituto.")?;
                    let next = tx.contract_member(tenant, &email).await?.ok_or_else(|| {
                        input("Não há pessoa ativa da empresa com o e-mail do substituto.")
                    })?;
                    let now = tx.now().await?;
                    if !access::actions_on(tx, tenant, next, contract, now)
                        .await?
                        .contains(&AccessAction::ManageContract)
                    {
                        return Err(input(
                            "O substituto precisa ter, antes, vínculo de Gestor com Gerir contrato nesta referência.",
                        ));
                    }
                    if !l
                        .managers
                        .iter()
                        .any(|m| m.user_id == next && m.inactivated_at.is_none())
                    {
                        done(
                            tx.contract_manager_insert(tenant, contract, next, actor.id)
                                .await?,
                        )?;
                        added = Some(email.to_lowercase());
                    }
                }
                match tx
                    .contract_manager_inactivate(tenant, contract, user, &reason, actor.id)
                    .await?
                {
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_last_manager",
                            "O contrato não fica sem gestor. Indique o substituto na mesma operação. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                if let Some(email) = &added {
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        audit("contract_manager_added").after("gestor", email.clone()),
                    )
                    .await?;
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_manager_inactivated")
                        .after("gestor", gone.email.clone())
                        .reason(&reason),
                )
                .await?;
                Ok(match added {
                    Some(e) => format!("{} deixou a gestão; {e} assumiu.", gone.email),
                    None => format!("{} deixou a gestão do contrato.", gone.email),
                })
            }
            ContractCommand::Submit { .. } => {
                draft_only()?;
                let missing = l.missing();
                if !missing.is_empty() {
                    return Err(conflict(
                        "contract_not_ready",
                        &format!(
                            "O rascunho ainda não está pronto: {} Nada foi gravado.",
                            missing.join(" ")
                        ),
                    ));
                }
                done(
                    tx.contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Submit,
                        actor.id,
                    )
                    .await?,
                )?;
                let editors = tx.contract_editors(tenant, contract).await?;
                let choice_people = participants(tx, tenant, contract).await?;
                let value =
                    l.c.declared_value
                        .as_deref()
                        .and_then(parse_money)
                        .ok_or_else(AuthError::unavailable)?;
                let mut impeded = l.impeded(&editors, &choice_people);
                impeded.push(actor.id);
                let people = inbox::contract_submitted(
                    tx,
                    tenant,
                    contract,
                    actor.id,
                    &impeded,
                    value,
                    version + 1,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_submitted")
                        .versions(Some(version), version + 1)
                        .after("codigo", l.c.code.clone())
                        .after("valor_informado", money_label(&value.to_string()))
                        .after("pessoas_que_podem_formalizar", people as i64),
                )
                .await?;
                Ok(if people == 0 {
                    "Enviado para formalização. Ninguém tem hoje Formalizar contrato com alçada e sem impedimento nesta referência: peça ao administrador esse vínculo. A capa fica travada até a devolução ou a formalização.".into()
                } else {
                    format!(
                        "Enviado para formalização. {people} pessoa(s) receberam a pendência. A capa fica travada até a devolução ou a formalização."
                    )
                })
            }
            ContractCommand::Return { reason, .. } => {
                if instrument != InstrumentState::Submitted {
                    return Err(refused());
                }
                let reason = line_text(
                    reason,
                    10,
                    500,
                    "Explique a devolução com 10 a 500 caracteres, numa linha.",
                )?;
                done(
                    tx.contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Return(&reason),
                        actor.id,
                    )
                    .await?,
                )?;
                inbox::contract_settled(tx, tenant, contract, version, "returned", false, actor.id)
                    .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_returned")
                        .versions(Some(version), version + 1)
                        .after("estado_instrumento", InstrumentState::Draft.label())
                        .reason(&reason),
                )
                .await?;
                Ok(
                    "Contrato devolvido ao rascunho. A gestão pode corrigir e enviar de novo."
                        .into(),
                )
            }
            ContractCommand::Discard { reason, .. } => {
                if !matches!(
                    instrument,
                    InstrumentState::Draft | InstrumentState::Submitted
                ) {
                    return Err(conflict(
                        "contract_locked",
                        "Contrato formalizado não é descartado: o encerramento segue registro próprio, em etapa posterior. Nada foi gravado.",
                    ));
                }
                let reason = line_text(
                    reason,
                    10,
                    500,
                    "Explique o descarte com 10 a 500 caracteres, numa linha.",
                )?;
                done(
                    tx.contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Discard(&reason),
                        actor.id,
                    )
                    .await?,
                )?;
                if instrument == InstrumentState::Submitted {
                    inbox::contract_settled(
                        tx,
                        tenant,
                        contract,
                        version,
                        "discarded",
                        false,
                        actor.id,
                    )
                    .await?;
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_discarded")
                        .versions(Some(version), version + 1)
                        .after("estado_instrumento", InstrumentState::Discarded.label())
                        .reason(&reason),
                )
                .await?;
                Ok("Rascunho descartado. Nada foi apagado; as bases ligadas ficam livres para outro contrato.".into())
            }
            ContractCommand::Formalize { .. } => {
                if instrument != InstrumentState::Submitted {
                    return Err(conflict(
                        "contract_not_submitted",
                        "Só o contrato enviado pela gestão é formalizado. Atualize a página. Nada foi gravado.",
                    ));
                }
                let missing = l.missing();
                if !missing.is_empty() {
                    return Err(conflict(
                        "contract_not_ready",
                        &format!(
                            "O contrato deixou de estar pronto: {} Devolva ao rascunho para corrigir. Nada foi gravado.",
                            missing.join(" ")
                        ),
                    ));
                }
                let value =
                    l.c.declared_value
                        .as_deref()
                        .and_then(parse_money)
                        .ok_or_else(AuthError::unavailable)?;
                let editors = tx.contract_editors(tenant, contract).await?;
                let choice_people = participants(tx, tenant, contract).await?;
                let now = tx.now().await?;
                let (grant, grant_version) = match access::formalize_authority(
                    tx,
                    tenant,
                    actor.id,
                    contract,
                    (contract, version),
                    l.c.submitted_by.unwrap_or(l.c.created_by),
                    l.impeded(&editors, &choice_people),
                    value,
                    now,
                )
                .await?
                {
                    access::Authority::Granted(g) => g,
                    access::Authority::Conflict => {
                        return Err(conflict(
                            "contract_conflict",
                            "Quem editou, gere ou enviou o contrato, quem propôs ou aprovou a escolha de fornecedor ligada, quem registrou a assinatura do instrumento e quem está ligado a essas pessoas por delegação não formalizam. Peça a outra pessoa com Formalizar contrato. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Limit => {
                        return Err(forbidden(
                            "contract_limit",
                            "Sua alçada não cobre o valor deste contrato. A pendência continua para quem tem alçada. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Denied => return Err(formalize_denied()),
                };
                match tx
                    .contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Formalize {
                            grant,
                            grant_version,
                        },
                        actor.id,
                    )
                    .await?
                {
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_formalize_refused",
                            "A formalização foi recusada na conferência final: documento, bases, alçada ou segregação mudaram agora. Atualize e confira. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                inbox::contract_settled(
                    tx,
                    tenant,
                    contract,
                    version,
                    "formalized",
                    true,
                    actor.id,
                )
                .await?;
                let document = l
                    .documents
                    .iter()
                    .find(|d| Some(d.id) == l.c.document_id)
                    .map(|d| {
                        (
                            format!("{} (versão {})", d.title, d.number),
                            data_encoding::HEXLOWER.encode(&d.sha256),
                        )
                    })
                    .unwrap_or_default();
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_formalized")
                        .versions(Some(version), version + 1)
                        .after("codigo", l.c.code.clone())
                        .after("valor_informado", money_label(&value.to_string()))
                        .after("instrumento", document.0)
                        .after("resumo_instrumento", document.1)
                        .after("situacao", ExecutionStatus::NotStarted.label()),
                )
                .await?;
                Ok(format!(
                    "Contrato {} formalizado. A situação de execução começa em A iniciar. A formalização interna registra a decisão e não equivale a assinatura qualificada.",
                    l.c.code
                ))
            }
            ContractCommand::RecordStatus {
                target,
                effective_on,
                justification,
                ..
            } => {
                if instrument != InstrumentState::Formalized {
                    return Err(rule(rules::ContractError::NotFormalized));
                }
                let current = status_of(&l.c).ok_or_else(AuthError::unavailable)?;
                let before = l.resume_to();
                let target = match target.as_str() {
                    "administrative_pending" => ExecutionStatus::AdministrativePending,
                    "resume" => before.ok_or_else(|| rule(rules::ContractError::ResumeTarget))?,
                    other => {
                        ExecutionStatus::parse(other).ok_or_else(|| input("Escolha a situação."))?
                    }
                };
                rules::status_change(instrument, current, target, before).map_err(rule)?;
                let on = opt_date(effective_on, "Confira a data eficaz.")?
                    .ok_or_else(|| input("Informe a data eficaz do evento."))?;
                if on > l.today {
                    return Err(input("A data eficaz do evento não pode estar no futuro."));
                }
                let (Some(from), Some(to)) = (
                    l.c.valid_from.as_deref().map(date).transpose()?,
                    l.c.valid_to.as_deref().map(date).transpose()?,
                ) else {
                    return Err(AuthError::unavailable());
                };
                if !rules::within_validity(on, from, to) {
                    return Err(rule(rules::ContractError::OutsideValidity));
                }
                let justification = free_text(
                    justification,
                    10,
                    1000,
                    "Justificativa: de 10 a 1.000 caracteres.",
                )?;
                let resume_to = if target == ExecutionStatus::AdministrativePending {
                    Some(if current == ExecutionStatus::AdministrativePending {
                        before.ok_or_else(AuthError::unavailable)?
                    } else {
                        current
                    })
                } else {
                    None
                };
                let sequence = l.events.iter().map(|e| e.sequence).max().unwrap_or(0) + 1;
                let on_text = on.to_string();
                done(
                    tx.contract_event_insert(
                        tenant,
                        &NewStatusEvent {
                            id: Uuid::new_v4(),
                            contract_id: contract,
                            sequence,
                            kind: "normal",
                            from_state: current.as_str(),
                            to_state: target.as_str(),
                            resume_to: resume_to.map(|s| s.as_str()),
                            effective_on: &on_text,
                            justification: &justification,
                            corrects_id: None,
                            actor: actor.id,
                        },
                    )
                    .await?,
                )?;
                done(
                    tx.contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Status(target.as_str()),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_status_recorded")
                        .versions(Some(version), version + 1)
                        .before("situacao", current.label())
                        .after("situacao", target.label())
                        .after("data_eficaz", br_date(&on_text))
                        .after("justificativa_situacao", justification),
                )
                .await?;
                Ok(format!(
                    "Situação registrada: {} desde {}.",
                    target.label(),
                    br_date(&on_text)
                ))
            }
            ContractCommand::CorrectStatus {
                event_id,
                effective_on,
                justification,
                ..
            } => {
                if instrument != InstrumentState::Formalized {
                    return Err(rule(rules::ContractError::NotFormalized));
                }
                let target = id(event_id)?;
                let original = l
                    .events
                    .iter()
                    .find(|e| e.id == target && e.kind == "normal")
                    .ok_or_else(|| {
                        input("Escolha um evento normal deste contrato para corrigir.")
                    })?;
                // Issue 27 (decisão 0025): o início vem da ordem de início autorizada.
                if original.from_state == "not_started" && original.to_state == "in_progress" {
                    return Err(conflict(
                        "contract_start_event",
                        "O início da execução tem a data da ordem de início autorizada e não se corrige por evento. A ordem autorizada é definitiva e esta versão do sistema não corrige a data de início. Nada foi gravado.",
                    ));
                }
                let on = opt_date(effective_on, "Confira a data eficaz corrigida.")?
                    .ok_or_else(|| input("Informe a data eficaz corrigida."))?;
                if on > l.today {
                    return Err(input("A data eficaz não pode estar no futuro."));
                }
                let justification = free_text(
                    justification,
                    10,
                    1000,
                    "Justificativa da correção: de 10 a 1.000 caracteres.",
                )?;
                let sequence = l.events.iter().map(|e| e.sequence).max().unwrap_or(0) + 1;
                let on_text = on.to_string();
                let current = l.c.execution_status.clone().unwrap_or_default();
                done(
                    tx.contract_event_insert(
                        tenant,
                        &NewStatusEvent {
                            id: Uuid::new_v4(),
                            contract_id: contract,
                            sequence,
                            kind: "correction",
                            from_state: &original.from_state,
                            to_state: &original.to_state,
                            resume_to: None,
                            effective_on: &on_text,
                            justification: &justification,
                            corrects_id: Some(original.id),
                            actor: actor.id,
                        },
                    )
                    .await?,
                )?;
                done(
                    tx.contract_update(
                        tenant,
                        contract,
                        version,
                        &ContractChange::Status(&current),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_status_corrected")
                        .versions(Some(version), version + 1)
                        .before("data_eficaz", br_date(&original.effective_on))
                        .after("data_eficaz", br_date(&on_text))
                        .after("situacao", status_label(&original.to_state))
                        .after("justificativa_situacao", justification),
                )
                .await?;
                Ok(format!(
                    "Correção registrada para o evento {}. O evento original fica preservado.",
                    original.sequence
                ))
            }
        }
    }
}
