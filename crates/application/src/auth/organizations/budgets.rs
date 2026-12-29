//! Orçamentos, variações e estrutura de serviços (issue 18; decisão 0016).
//!
//! - o orçamento é a referência de orçamento criada em Permissões (pai: contrato); só o
//!   administrador com segundo fator cria orçamento, gestores e grupos de serviço;
//! - consultar exige vínculo vigente de consulta ou edição na referência exata do
//!   orçamento; vínculo na obra ou no contrato não dá acesso;
//! - variação por obra do contrato, uma por obra (ORC06); etapas da mesma obra são grupos;
//! - a planilha abre em consulta (ORC11). Alterar exige gestor ativo com vínculo de edição,
//!   reserva de edição vigente da revisão em nome próprio, revisão em conferência sem
//!   contrato e a versão que a pessoa viu; o banco repete as mesmas conferências;
//! - total da linha `trunc(Q × PU, 2)` e somas exatas (`C360-ORCAMENTO-1`);
//! - cronograma com períodos de 30 dias por padrão; calendário civil só com justificativa.
use super::*;
use canteiro_contracts::budgets::*;
use canteiro_contracts::forms::format_decimal_pt_br;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::budget::{
    self as rules, BudgetError, BudgetNature, Closure, Item, Node, NodeKind, PeriodRef,
    RevisionState, SchedulePolicy, ScheduleSpec,
};
use canteiro_domain::catalog::{CatalogAbilities, CatalogCapability};
use canteiro_domain::concurrency::EDIT_LEASE_SECONDS;
use canteiro_domain::decimal::{ExactDecimal, Money, Quantity, UnitPrice};
use canteiro_domain::units::MeasureUnit;
use canteiro_persistence::budgets::*;
use canteiro_persistence::catalogs::Saved;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

mod review;
mod revisions;
mod sheet_files;
#[cfg(test)]
pub(crate) use sheet_files::races;
pub use sheet_files::{BudgetSheetWorker, SheetExportFile, SheetReadSummary};

const REVISION: &str = "budget_revision";
/// Papel mostrado no lugar do e-mail de gestor (decisão 0018, R12).
const MANAGER_ROLE: &str = "Gestor do orçamento";
/// Texto livre (motivo, nome do índice) que só quem edita e o administrador leem
/// (decisão 0018, R13).
const REASON_HIDDEN: &str = "Registrado; visível a quem edita este orçamento e ao administrador";

/// Regra única do e-mail de gestor nas telas do orçamento (revisão 020, M1; decisão
/// 0018, R12): o e-mail aparece só para o administrador com segundo fator e para a
/// própria pessoa; os demais, inclusive outros gestores, veem o papel. É a mesma regra
/// do histórico (revisão 019 da correção 018, M1).
fn manager_label(actor: &Actor, reach: &Reach, person: Uuid, email: &str) -> String {
    if reach.administrator || person == actor.id {
        email.to_owned()
    } else {
        MANAGER_ROLE.to_owned()
    }
}

fn unavailable_budget() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "budget_unavailable",
        "Orçamento não encontrado ou sem acesso para você. Confira a seleção ou peça ao administrador um vínculo neste orçamento.",
    )
}
fn edit_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "budget_forbidden",
        "Seu vínculo não permite alterar este orçamento. Alterar exige vínculo de edição neste orçamento e participação como gestor. Nada foi gravado.",
    )
}
fn admin_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "budget_admin_required",
        "Só o administrador da empresa, com a verificação em duas etapas confirmada, faz esta operação. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn conflict(code: &'static str, message: impl Into<std::borrow::Cow<'static, str>>) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, code, message)
}
fn edit_required() -> AuthError {
    conflict(
        "edit_required",
        "A planilha está em consulta. Clique em Editar planilha para reservar a edição antes de alterar. Nada foi gravado.",
    )
}
fn locked() -> AuthError {
    conflict(
        "revision_locked",
        "Esta revisão não está em conferência (finalizada, aprovada ou vinculada a contrato) e não pode ser alterada. Para mudar escopo ou preço, crie uma nova revisão desta variação; se ela sustenta contrato formalizado, a mudança do contrato segue por aditivo. Nada foi gravado.",
    )
}
fn version_conflict() -> AuthError {
    conflict(
        "version_conflict",
        "A planilha mudou depois que você a abriu. O que você digitou continua na tela; atualize para conferir a versão atual e envie de novo. Nada foi gravado.",
    )
}
fn refused() -> AuthError {
    conflict(
        "budget_refused",
        "A operação não atende às conferências do orçamento neste momento, provavelmente porque a reserva de edição, o vínculo ou a planilha mudaram. Atualize a tela e confira antes de tentar de novo. Nada foi gravado.",
    )
}
fn input(message: impl std::fmt::Display) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{message} Nada foi gravado."),
    )
}
fn rule(error: BudgetError) -> AuthError {
    let code = match &error {
        BudgetError::MoveIntoSelf | BudgetError::MoveIntoDescendant => "move_into_self",
        BudgetError::InvalidLevel => "invalid_level",
        BudgetError::ItemInGroup => "item_in_group",
        BudgetError::ServiceGroupRequired => "service_group_required",
        BudgetError::CivilReasonRequired => "civil_reason_required",
        BudgetError::Paste(_) | BudgetError::TooManyRows => "paste_invalid",
        _ => "invalid_input",
    };
    let text = error.to_string();
    let text = if text.contains("Nenhuma linha foi incluída") {
        text
    } else {
        format!("{text} Nada foi gravado.")
    };
    AuthError::new(AuthErrorKind::InvalidInput, code, text)
}
fn done(saved: Saved) -> Result<(), AuthError> {
    match saved {
        Saved::Done => Ok(()),
        Saved::Stale => Err(version_conflict()),
        Saved::Duplicate => Err(conflict(
            "budget_duplicate",
            "Já existe um registro com este código nesta empresa ou neste orçamento. Use outro ou abra o existente. Nada foi gravado.",
        )),
        Saved::Refused => Err(refused()),
    }
}

fn money(value: ExactDecimal) -> String {
    format!(
        "R$ {}",
        format_decimal_pt_br(&value.fixed_text(2).unwrap_or_else(|_| value.to_string()))
    )
}
fn number(value: &str) -> String {
    format_decimal_pt_br(value)
}
/// Preço unitário com ao menos 2 casas e as casas informadas além delas (até 6).
fn price_text(value: &str) -> String {
    let d = dec(value);
    let scale = value
        .split_once('.')
        .map_or(0, |(_, f)| f.trim_end_matches('0').len())
        .clamp(2, 6);
    format_decimal_pt_br(
        &d.fixed_text(scale as u32)
            .unwrap_or_else(|_| value.to_owned()),
    )
}
fn percent_text(value: ExactDecimal) -> String {
    format!(
        "{}%",
        format_decimal_pt_br(&value.fixed_text(2).unwrap_or_else(|_| value.to_string()))
    )
}
fn dec(value: &str) -> ExactDecimal {
    value.parse().unwrap_or(ExactDecimal::ZERO)
}
fn date_text(value: chrono::NaiveDate) -> String {
    value.format("%d/%m/%Y").to_string()
}
fn local_time(value: DateTime<Utc>) -> String {
    // Horário de Brasília sem horário de verão (UTC-3), como no restante do produto.
    (value - Duration::hours(3))
        .format("%d/%m/%Y às %H:%M")
        .to_string()
}
fn text(value: &str, low: usize, high: usize, what: &str) -> Result<String, AuthError> {
    let value = value.trim();
    let size = value.chars().count();
    if !(low..=high).contains(&size) || value.chars().any(char::is_control) {
        return Err(input(format!(
            "Informe {what} com {low} a {high} caracteres, sem quebras de linha."
        )));
    }
    Ok(value.to_owned())
}
fn uuid(value: &str) -> Result<Uuid, AuthError> {
    Uuid::parse_str(value.trim()).map_err(|_| unavailable_budget())
}
fn decimal_field(value: &str, what: &str) -> Result<ExactDecimal, AuthError> {
    rules::parse_br(value).map_err(|reason| {
        input(format!(
            "Confira {what}: {reason}. Use vírgula para decimais, como 1.234,56."
        ))
    })
}
fn quantity(value: &str) -> Result<Quantity, AuthError> {
    let v = decimal_field(value, "a quantidade")?;
    if v.truncate(6).map_err(|_| refused())? != v {
        return Err(input("A quantidade aceita até 6 casas decimais."));
    }
    Quantity::new(v).map_err(|_| input("A quantidade está fora do limite aceito."))
}
fn unit_price(value: &str) -> Result<UnitPrice, AuthError> {
    let v = decimal_field(value, "o preço unitário")?;
    if v.truncate(6).map_err(|_| refused())? != v {
        return Err(input("O preço unitário aceita até 6 casas decimais."));
    }
    UnitPrice::new(v).map_err(|_| input("O preço unitário está fora do limite aceito."))
}

/// O que a tela abriu.
#[derive(Clone, Debug, Default)]
pub struct BudgetQuery {
    pub budget: Option<String>,
    pub revision: Option<String>,
    pub find: Option<String>,
    pub source: Option<String>,
    /// Lote de importação aberto na tela.
    pub import: Option<String>,
}

fn check_query(q: &BudgetQuery) -> Result<(), AuthError> {
    for value in [&q.budget, &q.revision, &q.source, &q.import]
        .into_iter()
        .flatten()
    {
        uuid(value)?;
    }
    if let Some(find) = &q.find
        && (find.trim().is_empty()
            || find.chars().count() > 80
            || find.chars().any(char::is_control))
    {
        return Err(input("Informe de 1 a 80 caracteres para localizar."));
    }
    Ok(())
}

struct Reach {
    tenant: Uuid,
    administrator: bool,
    readable: BTreeSet<Uuid>,
    catalog: bool,
    now: DateTime<Utc>,
}

impl Reach {
    fn reads(&self, budget: Uuid) -> bool {
        self.administrator || self.readable.contains(&budget)
    }
}

async fn reach(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    own: &StoredMember,
) -> Result<Reach, AuthError> {
    let now = tx.now().await?;
    if own.valid_until.is_some_and(|end| end <= now) {
        return Err(denied());
    }
    let readable = access::scopes_with_any(
        tx,
        tenant,
        actor.id,
        &[
            AccessAction::View,
            AccessAction::EditBudget,
            AccessAction::ReviewBudget,
            AccessAction::ApproveBudget,
        ],
        now,
    )
    .await?;
    let granted: Vec<CatalogCapability> = tx
        .party_capabilities(tenant, actor.id)
        .await?
        .iter()
        .filter_map(|c| CatalogCapability::parse(c))
        .collect();
    Ok(Reach {
        tenant,
        administrator: own.role == "administrator" && actor.mfa,
        readable,
        catalog: CatalogAbilities::resolve(&granted, own.role == "administrator", actor.mfa).view,
        now,
    })
}

/// Gestor ativo com vínculo de edição vigente no orçamento.
async fn editor(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    budget: Uuid,
) -> Result<bool, AuthError> {
    let acts = access::actions_on(tx, reach.tenant, actor.id, budget, reach.now).await?;
    if !acts.contains(&AccessAction::EditBudget) {
        return Ok(false);
    }
    Ok(tx
        .budget_managers(reach.tenant, budget)
        .await?
        .iter()
        .any(|m| m.user_id == actor.id && m.inactivated_at.is_none()))
}

// Planilha carregada de uma vez.

struct Sheet {
    nodes: Vec<StoredNode>,
    items: Vec<StoredBudgetItem>,
    groups: BTreeMap<Uuid, String>,
}

impl Sheet {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Self, AuthError> {
        let nodes = tx.budget_nodes(tenant, revision, false).await?;
        let items = tx.budget_items(tenant, revision).await?;
        let groups = tx
            .budget_service_groups(tenant)
            .await?
            .into_iter()
            .map(|g| (g.id, format!("{} {}", g.code, g.name)))
            .collect();
        Ok(Self {
            nodes,
            items,
            groups,
        })
    }
    fn domain_nodes(&self) -> Vec<Node> {
        self.nodes
            .iter()
            .map(|n| Node {
                id: n.id.to_string(),
                kind: NodeKind::parse(&n.kind).unwrap_or(NodeKind::Group),
                parent: n.parent_id.map(|p| p.to_string()),
                position: n.position.max(0) as u32,
            })
            .collect()
    }
    fn domain_items(&self) -> Result<Vec<Item>, AuthError> {
        self.items
            .iter()
            .map(|i| {
                Ok(Item {
                    id: i.id.to_string(),
                    node: i.node_id.to_string(),
                    position: i.position.max(0) as u32,
                    quantity: Quantity::new(dec(&i.quantity)).map_err(|_| refused())?,
                    unit_price: UnitPrice::new(dec(&i.unit_price)).map_err(|_| refused())?,
                })
            })
            .collect()
    }
    fn totals(&self) -> Result<rules::Totals, AuthError> {
        rules::totals(&self.domain_nodes(), &self.domain_items()?).map_err(rule)
    }
    fn numbers(&self) -> Result<BTreeMap<String, String>, AuthError> {
        Ok(rules::numbering(
            &self.domain_nodes(),
            &self.domain_items()?,
        ))
    }
    fn node(&self, id: Uuid) -> Option<&StoredNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    fn item(&self, id: Uuid) -> Option<&StoredBudgetItem> {
        self.items.iter().find(|i| i.id == id)
    }
    fn next_node_position(&self, parent: Option<Uuid>) -> i32 {
        self.nodes
            .iter()
            .filter(|n| n.parent_id == parent)
            .map(|n| n.position)
            .max()
            .unwrap_or(0)
            + 1
    }
    fn next_item_position(&self, node: Uuid) -> i32 {
        self.items
            .iter()
            .filter(|i| i.node_id == node)
            .map(|i| i.position)
            .max()
            .unwrap_or(0)
            + 1
    }
    /// Linhas em ordem de leitura: nível, seus serviços e depois os níveis abaixo.
    fn rows(&self) -> Result<Vec<SheetRow>, AuthError> {
        let numbers = self.numbers()?;
        let totals = self.totals()?;
        let mut children: BTreeMap<Option<Uuid>, Vec<&StoredNode>> = BTreeMap::new();
        for n in &self.nodes {
            children.entry(n.parent_id).or_default().push(n);
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
        }
        let mut out = vec![];
        let mut stack: Vec<(&StoredNode, u8)> = children
            .get(&None)
            .map(|l| l.iter().rev().map(|n| (*n, 0)).collect())
            .unwrap_or_default();
        while let Some((n, depth)) = stack.pop() {
            let key = n.id.to_string();
            let node_number = numbers.get(&key).cloned().unwrap_or_default();
            let total = totals
                .by_node
                .get(&key)
                .copied()
                .unwrap_or(ExactDecimal::ZERO);
            out.push(SheetRow {
                kind: n.kind.clone(),
                id: key.clone(),
                parent_id: n.parent_id.map(|p| p.to_string()).unwrap_or_default(),
                depth,
                number: node_number.clone(),
                title: n.title.clone(),
                total_text: money(total),
                service_group: n
                    .service_group_id
                    .and_then(|g| self.groups.get(&g).cloned())
                    .unwrap_or_default(),
                ..SheetRow::default()
            });
            let mut items: Vec<&StoredBudgetItem> =
                self.items.iter().filter(|i| i.node_id == n.id).collect();
            items.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
            for i in &items {
                out.push(SheetRow {
                    kind: "item".into(),
                    id: i.id.to_string(),
                    parent_id: key.clone(),
                    depth: depth + 1,
                    number: numbers.get(&i.id.to_string()).cloned().unwrap_or_default(),
                    code: i.code.clone(),
                    title: i.description.clone(),
                    unit: i.unit.clone(),
                    quantity: i.quantity.clone(),
                    unit_price: i.unit_price.clone(),
                    quantity_text: number(&i.quantity),
                    unit_price_text: format!("R$ {}", price_text(&i.unit_price)),
                    total_text: money(dec(&i.line_total)),
                    origin: origin_text(i),
                    ..SheetRow::default()
                });
            }
            if let Some(list) = children.get(&Some(n.id)) {
                for c in list.iter().rev() {
                    stack.push((c, depth + 1));
                }
            }
        }
        Ok(out)
    }
}

/// Procedência da linha. Linha do catálogo ou copiada cujo preço mudou depois da
/// inclusão diz que o preço foi alterado e mostra o de referência (revisão 018, I2).
fn origin_text(i: &StoredBudgetItem) -> String {
    let label = origin_label(&i.origin_kind);
    match i.origin_unit_price.as_deref() {
        Some(reference) if dec(reference) != dec(&i.unit_price) => format!(
            "{label}, preço alterado (referência R$ {})",
            price_text(reference)
        ),
        _ => label.into(),
    }
}

fn origin_label(kind: &str) -> &'static str {
    match kind {
        "catalog" => "Catálogo",
        "copy" => "Copiado de orçamento",
        _ => "Digitado",
    }
}

fn nature_label(value: &str) -> String {
    BudgetNature::parse(value)
        .map(|n| n.label().to_owned())
        .unwrap_or_default()
}

// Cronograma.

struct Plan {
    spec: Option<StoredSchedule>,
    periods: Vec<StoredPeriod>,
    cells: Vec<StoredCell>,
}

impl Plan {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        revision: Uuid,
    ) -> Result<Self, AuthError> {
        Ok(Self {
            spec: tx.budget_schedule(tenant, revision).await?,
            periods: tx.budget_periods(tenant, revision).await?,
            cells: tx.budget_cells(tenant, revision).await?,
        })
    }
    fn refs(&self) -> Vec<PeriodRef> {
        self.periods
            .iter()
            .map(|p| PeriodRef {
                id: p.id.to_string(),
                position: p.position.max(0) as u32,
                days: p.days.max(0) as u32,
            })
            .collect()
    }
    fn percent(&self, group: Uuid, period: Uuid) -> ExactDecimal {
        self.cells
            .iter()
            .find(|c| c.group_id == group && c.period_id == period)
            .map(|c| dec(&c.percent))
            .unwrap_or(ExactDecimal::ZERO)
    }
    fn closure(&self, group: Uuid) -> Result<Closure, AuthError> {
        let values: Vec<ExactDecimal> = self
            .periods
            .iter()
            .map(|p| self.percent(group, p.id))
            .collect();
        rules::closure(&values).map_err(rule)
    }
}

fn schedule_view(sheet: &Sheet, plan: &Plan) -> Result<Option<ScheduleView>, AuthError> {
    let Some(spec) = &plan.spec else {
        return Ok(None);
    };
    let policy = SchedulePolicy::parse(&spec.calendar_policy).unwrap_or(SchedulePolicy::FixedDays);
    let totals = sheet.totals()?;
    let numbers = sheet.numbers()?;
    let refs = plan.refs();
    let mut groups = vec![];
    let mut all_closed = true;
    let mut ordered: Vec<&StoredNode> = sheet.nodes.iter().filter(|n| n.kind == "group").collect();
    ordered.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    for g in ordered {
        let total = totals
            .by_group
            .get(&g.id.to_string())
            .copied()
            .unwrap_or(ExactDecimal::ZERO);
        let percents: Vec<ExactDecimal> = plan
            .periods
            .iter()
            .map(|p| plan.percent(g.id, p.id))
            .collect();
        let closure = plan.closure(g.id)?;
        let closed = closure == Closure::Closed;
        all_closed &= closed;
        let cells: Vec<(PeriodRef, ExactDecimal)> =
            refs.iter().cloned().zip(percents.iter().copied()).collect();
        let values = if closed {
            rules::period_values(Money::new(total).map_err(|_| refused())?, &cells)
                .map_err(rule)?
                .into_iter()
                .map(|(_, v)| money(v))
                .collect()
        } else {
            vec![String::new(); plan.periods.len()]
        };
        groups.push(ScheduleGroup {
            group_id: g.id.to_string(),
            number: numbers.get(&g.id.to_string()).cloned().unwrap_or_default(),
            title: g.title.clone(),
            total: money(total),
            percents: percents
                .iter()
                .map(|p| p.fixed_text(2).unwrap_or_default())
                .collect(),
            percents_text: percents.iter().map(|p| percent_text(*p)).collect(),
            values_text: values,
            closure: closure.text(),
            closed,
        });
    }
    let end = plan
        .periods
        .last()
        .map(|p| date_text(p.end_date - chrono::Days::new(1)))
        .unwrap_or_default();
    Ok(Some(ScheduleView {
        start: spec.start_date.format("%Y-%m-%d").to_string(),
        duration_days: spec.duration_days.max(0) as u32,
        policy: policy.as_str().into(),
        policy_label: policy.label().into(),
        civil_reason: spec.civil_reason.clone().unwrap_or_default(),
        start_text: date_text(spec.start_date),
        end_text: end,
        periods: plan
            .periods
            .iter()
            .map(|p| PeriodView {
                id: p.id.to_string(),
                position: p.position.max(0) as u32,
                label: format!(
                    "{} a {}",
                    date_text(p.start_date),
                    date_text(p.end_date - chrono::Days::new(1))
                ),
                days: p.days.max(0) as u32,
                residual: p.residual,
            })
            .collect(),
        closed: all_closed && !groups.is_empty(),
        groups,
    }))
}

// Estado da tela.

async fn budgets_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &BudgetQuery,
) -> Result<BudgetsState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = BudgetsState {
        current_user_email: actor.email.clone(),
        context_version: selection.generation,
        policy: rules::BUDGET_POLICY.into(),
        natures: BudgetNature::ALL
            .iter()
            .map(|n| OptionView {
                id: n.as_str().into(),
                label: n.label().into(),
            })
            .collect(),
        units: MeasureUnit::ALL
            .iter()
            .map(|u| u.symbol().to_owned())
            .collect(),
        ..BudgetsState::default()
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
    state.organization = Some(BudgetOrganization {
        id: org.tenant_id.to_string(),
        name: org.name.clone(),
    });
    let reach = reach(tx, actor, tenant, &own).await?;
    state.administer = reach.administrator;
    let all = tx.budgets(tenant).await?;
    let readable: Vec<&StoredBudget> = all.iter().filter(|b| reach.reads(b.id)).collect();
    for b in &readable {
        let variations = tx.budget_variations(tenant, b.id).await?.len();
        state.budgets.push(BudgetSummary {
            id: b.id.to_string(),
            title: b.title.clone(),
            nature: nature_label(&b.nature),
            contract: b.contract_name.clone(),
            variations,
        });
    }
    state.service_groups = tx
        .budget_service_groups(tenant)
        .await?
        .into_iter()
        .filter(|g| g.active)
        .map(|g| OptionView {
            id: g.id.to_string(),
            label: format!("{} {}", g.code, g.name),
        })
        .collect();
    if reach.administrator {
        for s in tx.budget_free_scopes(tenant).await? {
            let works = tx
                .budget_contract_works(tenant, s.contract_id)
                .await?
                .into_iter()
                .map(|(id, name)| OptionView {
                    id: id.to_string(),
                    label: name,
                })
                .collect();
            state.free_scopes.push(FreeScopeView {
                id: s.id.to_string(),
                label: format!("{} (contrato {})", s.name, s.contract_name),
                works,
            });
        }
    }
    // Orçamento aberto: o pedido da tela ou a última escolha da pessoa, se ainda legível.
    let saved = tx.budget_selection(tenant, actor.id).await?;
    let opened = match &query.budget {
        Some(b) => {
            let id = uuid(b)?;
            if !readable.iter().any(|x| x.id == id) {
                return Err(unavailable_budget());
            }
            Some(id)
        }
        None => saved
            .map(|(b, _)| b)
            .filter(|b| readable.iter().any(|x| x.id == *b)),
    };
    let Some(budget_id) = opened else {
        return Ok(state);
    };
    let budget = all
        .iter()
        .find(|b| b.id == budget_id)
        .cloned()
        .ok_or_else(unavailable_budget)?;
    state.budget = Some(budget_detail(tx, actor, &reach, &budget, query, saved).await?);
    Ok(state)
}

async fn budget_detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    query: &BudgetQuery,
    saved: Option<(Uuid, Uuid)>,
) -> Result<BudgetDetail, AuthError> {
    let tenant = reach.tenant;
    let edit = editor(tx, actor, reach, b.id).await?;
    let variations = tx.budget_variations(tenant, b.id).await?;
    let revisions = tx.budget_revisions(tenant, b.id).await?;
    let mut views = vec![];
    for v in &variations {
        let mut list = vec![];
        for r in revisions.iter().filter(|r| r.variation_id == v.id) {
            let sheet = Sheet::load(tx, tenant, r.id).await?;
            list.push(RevisionSummary {
                id: r.id.to_string(),
                sequence: r.sequence,
                state: state_label(r),
                total: money(sheet.totals()?.revision_total),
            });
        }
        views.push(VariationView {
            id: v.id.to_string(),
            name: v.name.clone(),
            work: v.work_name.clone(),
            revisions: list,
        });
    }
    let used: BTreeSet<Uuid> = variations.iter().map(|v| v.work_id).collect();
    let works = if edit || reach.administrator {
        tx.budget_contract_works(tenant, b.contract_scope_id)
            .await?
            .into_iter()
            .filter(|(id, _)| !used.contains(id))
            .map(|(id, name)| OptionView {
                id: id.to_string(),
                label: name,
            })
            .collect()
    } else {
        vec![]
    };
    let professionals = if edit {
        tx.budget_professionals(tenant)
            .await?
            .into_iter()
            .map(|(id, name)| OptionView {
                id: id.to_string(),
                label: name,
            })
            .collect()
    } else {
        vec![]
    };
    // Revisão 018, I1 (decisão 0016, O16): quem só consulta vê os gestores ativos, com o
    // e-mail para saber com quem falar; gestor inativado, data e motivo da inativação e o
    // identificador interno ficam para quem edita (sem o motivo) e para o administrador.
    let managers = tx
        .budget_managers(tenant, b.id)
        .await?
        .into_iter()
        .filter(|m| m.inactivated_at.is_none() || edit || reach.administrator)
        .map(|m| ManagerView {
            user_id: if reach.administrator {
                m.user_id.to_string()
            } else {
                String::new()
            },
            email: manager_label(actor, reach, m.user_id, &m.email),
            active: m.inactivated_at.is_none(),
            since: local_time(m.added_at),
            ended: m
                .inactivated_at
                .map(|t| {
                    if reach.administrator {
                        format!(
                            "{}: {}",
                            local_time(t),
                            m.reason.clone().unwrap_or_default()
                        )
                    } else {
                        local_time(t)
                    }
                })
                .unwrap_or_default(),
        })
        .collect();
    let chosen = match &query.revision {
        Some(r) => {
            let id = uuid(r)?;
            if !revisions.iter().any(|x| x.id == id) {
                return Err(unavailable_budget());
            }
            Some(id)
        }
        None => saved
            .filter(|(sb, _)| *sb == b.id)
            .map(|(_, r)| r)
            .filter(|r| revisions.iter().any(|x| x.id == *r))
            .or_else(|| {
                variations
                    .first()
                    .and_then(|v| revisions.iter().find(|r| r.variation_id == v.id))
                    .map(|r| r.id)
            }),
    };
    let revision = match chosen.and_then(|id| revisions.iter().find(|r| r.id == id)) {
        Some(r) => {
            let variation = variations.iter().find(|v| v.id == r.variation_id);
            Some(revision_detail(tx, actor, reach, b, r, variation, edit, query).await?)
        }
        None => None,
    };
    Ok(BudgetDetail {
        id: b.id.to_string(),
        title: b.title.clone(),
        nature: b.nature.clone(),
        nature_label: nature_label(&b.nature),
        contract: b.contract_name.clone(),
        version: b.version,
        // Identificador interno só para quem pode trocar o responsável.
        technical_professional_id: b
            .technical_professional_id
            .filter(|_| edit)
            .map(|p| p.to_string())
            .unwrap_or_default(),
        technical_professional: b.technical_professional.clone().unwrap_or_default(),
        created_by: String::new(),
        professionals,
        managers,
        variations: views,
        works,
        can: BudgetAbilities {
            administer: reach.administrator,
            edit,
            catalog: reach.catalog && edit,
        },
        revision,
    })
}

fn state_label(r: &StoredBudgetRevision) -> String {
    let state = RevisionState::parse(&r.state)
        .map(|s| s.label())
        .unwrap_or("Em conferência");
    if r.contract_linked {
        format!("{state}, vinculada a contrato")
    } else {
        state.to_owned()
    }
}

#[allow(clippy::too_many_arguments)]
async fn revision_detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    variation: Option<&StoredVariation>,
    edit: bool,
    query: &BudgetQuery,
) -> Result<RevisionDetail, AuthError> {
    let tenant = reach.tenant;
    let sheet = Sheet::load(tx, tenant, r.id).await?;
    let plan = Plan::load(tx, tenant, r.id).await?;
    let totals = sheet.totals()?;
    let numbers = sheet.numbers()?;
    let editable = RevisionState::parse(&r.state).is_some_and(|s| s.editable(r.contract_linked));
    let allocation = tx.allocation_peek(tenant, REVISION, r.id).await?;
    let allocation = allocation.filter(|a| a.live).map(|a| AllocationView {
        holder: manager_label(actor, reach, a.holder_id, &a.holder_email),
        until: local_time(a.expires_at),
        mine: a.holder_id == actor.id && a.session_id == actor.session,
        lease_id: (a.holder_id == actor.id && a.session_id == actor.session)
            .then(|| a.lease_id.to_string()),
    });
    let mut groups = vec![];
    let mut ordered: Vec<&StoredNode> = sheet.nodes.iter().filter(|n| n.kind == "group").collect();
    ordered.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    for g in &ordered {
        groups.push(GroupTotal {
            id: g.id.to_string(),
            number: numbers.get(&g.id.to_string()).cloned().unwrap_or_default(),
            title: g.title.clone(),
            total: money(
                totals
                    .by_group
                    .get(&g.id.to_string())
                    .copied()
                    .unwrap_or(ExactDecimal::ZERO),
            ),
        });
    }
    let schedule = schedule_view(&sheet, &plan)?;
    let mut pending = vec![];
    if b.technical_professional_id.is_none() {
        pending.push("Defina o responsável técnico pelo orçamento.".to_owned());
    }
    if ordered.is_empty() {
        pending.push("Inclua ao menos um grupo de serviços.".into());
    }
    for g in &ordered {
        if !sheet.items.iter().any(|i| {
            let mut cursor = sheet.node(i.node_id);
            while let Some(c) = cursor {
                if c.id == g.id {
                    return true;
                }
                cursor = c.parent_id.and_then(|p| sheet.node(p));
            }
            false
        }) {
            pending.push(format!("O grupo {} não tem serviços.", g.title));
        }
    }
    let zero = sheet
        .items
        .iter()
        .filter(|i| dec(&i.unit_price).is_zero())
        .count();
    if zero > 0 {
        pending.push(format!("{zero} serviço(s) com preço unitário zero."));
    }
    match &schedule {
        None => pending.push("Defina início e prazo do cronograma orçamentário.".into()),
        Some(s) => {
            for g in s.groups.iter().filter(|g| !g.closed) {
                pending.push(format!(
                    "Cronograma do grupo {} {}: {}.",
                    g.number, g.title, g.closure
                ));
            }
        }
    }
    if !totals.reconciled {
        pending.push("A soma dos grupos não confere com o total da revisão. Atualize a planilha e avise o suporte se continuar.".into());
    }
    let undo = match tx.budget_operation_at(tenant, r.id, r.version).await? {
        Some(op) if op.actor_id == actor.id && !op.undone && op.inverse != "null" && edit => {
            Some(OptionView {
                id: op.id.to_string(),
                label: op.summary,
            })
        }
        _ => None,
    };
    let found = match &query.find {
        Some(term) => {
            let needle = term.trim().to_lowercase();
            let rows = sheet.rows()?;
            let mut out = vec![];
            for row in rows.iter().filter(|x| x.kind == "item") {
                if row.code.to_lowercase().contains(&needle)
                    || row.title.to_lowercase().contains(&needle)
                {
                    let path = path_of(&sheet, &row.parent_id);
                    out.push(FoundRow {
                        id: row.id.clone(),
                        number: row.number.clone(),
                        code: row.code.clone(),
                        description: row.title.clone(),
                        path,
                    });
                }
                if out.len() >= 50 {
                    break;
                }
            }
            Some(out)
        }
        None => None,
    };
    // Revisões legíveis de onde copiar: deste e de outros orçamentos autorizados.
    let mut sources = vec![];
    let mut source = None;
    if edit && editable {
        for other in tx.budgets(tenant).await? {
            if !reach.reads(other.id) {
                continue;
            }
            let vars = tx.budget_variations(tenant, other.id).await?;
            for rev in tx.budget_revisions(tenant, other.id).await? {
                let vname = vars
                    .iter()
                    .find(|v| v.id == rev.variation_id)
                    .map(|v| v.name.clone())
                    .unwrap_or_default();
                sources.push(OptionView {
                    id: rev.id.to_string(),
                    label: format!("{}: {vname}, revisão {}", other.title, rev.sequence),
                });
            }
        }
        if let Some(s) = &query.source {
            let id = uuid(s)?;
            let label = sources
                .iter()
                .find(|o| o.id == id.to_string())
                .map(|o| o.label.clone())
                .ok_or_else(unavailable_budget)?;
            let other = Sheet::load(tx, tenant, id).await?;
            source = Some(SourceView {
                revision_id: id.to_string(),
                label,
                rows: other.rows()?,
            });
        }
    }
    let editions = if edit && editable && reach.catalog {
        tx.budget_catalog_editions(tenant)
            .await?
            .into_iter()
            .map(|(id, label)| OptionView {
                id: id.to_string(),
                label,
            })
            .collect()
    } else {
        vec![]
    };
    let editing = allocation.as_ref().is_some_and(|a| a.mine) && editable;
    let (imports, import) = if edit {
        sheet_files::revision_imports(tx, actor, tenant, r, &sheet, query, editing).await?
    } else {
        (vec![], None)
    };
    let export = sheet_files::export_view(&sheet)?;
    let (lineage, price_updates, new_revision) =
        Box::pin(revisions::revision_extras(tx, actor, reach, b, r, edit)).await?;
    let review = Box::pin(review::view(
        tx, actor, reach, b, r, variation, &sheet, &plan, edit,
    ))
    .await?;
    Ok(RevisionDetail {
        id: r.id.to_string(),
        sequence: r.sequence,
        variation: variation.map(|v| v.name.clone()).unwrap_or_default(),
        work: variation.map(|v| v.work_name.clone()).unwrap_or_default(),
        state: state_label(r),
        editable,
        locked_reason: if editable {
            String::new()
        } else if r.state == "finalized" && !r.contract_linked {
            "A conferência desta revisão foi finalizada; a planilha fica só para consulta. Para ajustar, quem confere ou aprova devolve a revisão com motivo.".into()
        } else {
            "Esta revisão não está em conferência ou já está vinculada a contrato; fica só para consulta. Para mudar preço ou escopo, crie uma nova revisão desta variação, duplicando ou com preços atualizados.".into()
        },
        version: r.version,
        allocation,
        rows: sheet.rows()?,
        total: money(totals.revision_total),
        reconciled: totals.reconciled,
        groups,
        pending,
        schedule,
        undo,
        found,
        source,
        sources,
        editions,
        imports,
        import,
        export,
        lineage: lineage.map(Box::new),
        price_updates,
        new_revision: new_revision.map(Box::new),
        review: Some(Box::new(review)),
    })
}

fn path_of(sheet: &Sheet, node: &str) -> String {
    let mut parts = vec![];
    let mut cursor = Uuid::parse_str(node).ok().and_then(|id| sheet.node(id));
    while let Some(c) = cursor {
        parts.push(c.title.clone());
        cursor = c.parent_id.and_then(|p| sheet.node(p));
    }
    parts.reverse();
    parts.join(" > ")
}

// Atos.

fn act(command: &BudgetCommand) -> &'static str {
    match command {
        BudgetCommand::CreateServiceGroup { .. } => "budget.service_group",
        BudgetCommand::CreateBudget { .. } => "budget.create",
        BudgetCommand::UpdateHeader { .. } => "budget.header",
        BudgetCommand::AddManager { .. } => "budget.manager_add",
        BudgetCommand::InactivateManager { .. } => "budget.manager_inactivate",
        BudgetCommand::CreateVariation { .. } => "budget.variation",
        BudgetCommand::SelectRevision { .. } => "budget.select",
        BudgetCommand::OpenEdit { .. } => "budget.edit_open",
        BudgetCommand::RenewEdit { .. } => "budget.edit_renew",
        BudgetCommand::ReleaseEdit { .. } => "budget.edit_release",
        BudgetCommand::Sheet { change, .. } => change.act(),
        BudgetCommand::Import { step, .. } => step.act(),
        BudgetCommand::CreateRevision { .. } => "budget.revision_create",
        BudgetCommand::Review { step, .. } => step.act(),
    }
}

/// Orçamento e revisão de um comando, conferidos antes da chave de operação: a mesma
/// resposta para inexistente, de outra empresa e sem acesso.
async fn target(
    tx: &mut AuthTransaction,
    reach: &Reach,
    budget: Option<Uuid>,
    revision: Option<Uuid>,
    lock_revision: bool,
) -> Result<(Option<StoredBudget>, Option<StoredBudgetRevision>), AuthError> {
    let rev = match revision {
        Some(id) => Some(
            tx.budget_revision(reach.tenant, id, lock_revision)
                .await?
                .ok_or_else(unavailable_budget)?,
        ),
        None => None,
    };
    let budget_id = budget.or(rev.as_ref().map(|r| r.budget_id));
    let b = match budget_id {
        Some(id) => {
            if !reach.reads(id) {
                return Err(unavailable_budget());
            }
            Some(
                tx.budget(reach.tenant, id, false)
                    .await?
                    .ok_or_else(unavailable_budget)?,
            )
        }
        None => None,
    };
    if let (Some(r), Some(b)) = (&rev, &b)
        && r.budget_id != b.id
    {
        return Err(unavailable_budget());
    }
    Ok((b, rev))
}

/// Conferências de quem altera a planilha antes da chave (repetição exige o mesmo
/// direito do ato original): gestor com vínculo de edição e revisão em conferência.
fn require_editable(r: &StoredBudgetRevision) -> Result<(), AuthError> {
    if RevisionState::parse(&r.state).is_some_and(|s| s.editable(r.contract_linked)) {
        Ok(())
    } else {
        Err(locked())
    }
}

/// Reserva de edição vigente da própria pessoa, nesta sessão, com a chave informada.
async fn require_lease(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    revision: Uuid,
    lease: &str,
) -> Result<(), AuthError> {
    let Ok(lease) = Uuid::parse_str(lease.trim()) else {
        return Err(edit_required());
    };
    match tx.allocation_lock(tenant, REVISION, revision).await? {
        Some(current)
            if current.live
                && current.lease_id == lease
                && current.holder_id == actor.id
                && current.session_id == actor.session =>
        {
            Ok(())
        }
        Some(current) if current.live && current.holder_id != actor.id => {
            Err(protection::edit_allocated())
        }
        _ => Err(protection::edit_lost()),
    }
}

impl AuthService {
    pub async fn budgets_context(
        &self,
        token: &str,
        query: &BudgetQuery,
    ) -> Result<BudgetsResponse, AuthError> {
        self.limit("budgets-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = Box::pin(budgets_state(&mut tx, &actor, query)).await?;
        tx.commit().await?;
        Ok(BudgetsResponse {
            state,
            csrf: self.csrf(token),
            ..BudgetsResponse::default()
        })
    }

    pub async fn budgets_execute(
        &self,
        token: &str,
        command: BudgetCommand,
        operation_key: Option<Uuid>,
        query: &BudgetQuery,
    ) -> Result<BudgetsResponse, AuthError> {
        self.limit("budgets-command", token, 120, 60).await?;
        check_query(query)?;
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
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        // Renovar a reserva não é um ato registrado: só confirma a reserva vigente.
        if let BudgetCommand::RenewEdit {
            revision_id,
            lease_id,
            ..
        } = &command
        {
            let (b, _) = target(&mut tx, &reach, None, Some(uuid(revision_id)?), false).await?;
            let b = b.ok_or_else(unavailable_budget)?;
            if !editor(&mut tx, &actor, &reach, b.id).await? {
                return Err(edit_denied());
            }
            let lease = Uuid::parse_str(lease_id).map_err(|_| edit_required())?;
            if !tx
                .allocation_renew(
                    tenant,
                    REVISION,
                    uuid(revision_id)?,
                    lease,
                    EDIT_LEASE_SECONDS,
                )
                .await?
            {
                return Err(protection::edit_lost());
            }
            let state = Box::pin(budgets_state(&mut tx, &actor, query)).await?;
            tx.commit().await?;
            return Ok(BudgetsResponse {
                state,
                csrf: self.csrf(token),
                ..BudgetsResponse::default()
            });
        }
        // Prévia de nova revisão ou de atualização de preços: mesmas conferências, nada é
        // gravado e não há chave de operação.
        if revisions::is_preview(&command) {
            let checked = Box::pin(authorize(&mut tx, &actor, &reach, &command)).await?;
            let preview = Box::pin(revisions::preview(
                &mut tx, &actor, &reach, &command, checked,
            ))
            .await?;
            let state = Box::pin(budgets_state(&mut tx, &actor, query)).await?;
            tx.commit().await?;
            return Ok(BudgetsResponse {
                state,
                csrf: self.csrf(token),
                preview: Some(Box::new(preview)),
                ..BudgetsResponse::default()
            });
        }
        let operation_key = operation_key.ok_or_else(key_required)?;
        let checked = Box::pin(authorize(&mut tx, &actor, &reach, &command)).await?;
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            let state = Box::pin(budgets_state(&mut tx, &actor, query)).await?;
            tx.commit().await?;
            return Ok(BudgetsResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
                preview: None,
            });
        }
        let (message, subject, scope) =
            Box::pin(apply(&mut tx, &actor, &reach, &command, checked)).await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: scope,
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            scope,
            Some("budget"),
            subject,
        )
        .await?;
        let state = Box::pin(budgets_state(&mut tx, &actor, query)).await?;
        tx.commit().await?;
        Ok(BudgetsResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
            preview: None,
        })
    }
}

/// O que foi conferido antes da chave de operação.
struct Checked {
    budget: Option<StoredBudget>,
    revision: Option<StoredBudgetRevision>,
}

async fn authorize(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    command: &BudgetCommand,
) -> Result<Checked, AuthError> {
    use BudgetCommand as C;
    let admin = || {
        if reach.administrator {
            Ok(())
        } else {
            Err(admin_required())
        }
    };
    let (budget, revision) = match command {
        C::CreateServiceGroup { .. } | C::CreateBudget { .. } => {
            admin()?;
            (None, None)
        }
        C::AddManager { budget_id, .. } | C::InactivateManager { budget_id, .. } => {
            admin()?;
            target(tx, reach, Some(uuid(budget_id)?), None, false).await?
        }
        C::UpdateHeader { budget_id, .. } | C::CreateVariation { budget_id, .. } => {
            let found = target(tx, reach, Some(uuid(budget_id)?), None, false).await?;
            if let Some(b) = &found.0
                && !editor(tx, actor, reach, b.id).await?
            {
                return Err(edit_denied());
            }
            found
        }
        C::SelectRevision {
            budget_id,
            revision_id,
            ..
        } => {
            target(
                tx,
                reach,
                Some(uuid(budget_id)?),
                Some(uuid(revision_id)?),
                false,
            )
            .await?
        }
        // Nova revisão parte de qualquer revisão da variação, inclusive aprovada ou
        // vinculada; a origem fica travada até o fim da transação.
        C::CreateRevision {
            source_revision_id, ..
        } => {
            let found = target(tx, reach, None, Some(uuid(source_revision_id)?), true).await?;
            if let Some(b) = &found.0
                && !editor(tx, actor, reach, b.id).await?
            {
                return Err(edit_denied());
            }
            found
        }
        // Conferência e aprovação (issue 21): o direito de cada ato, antes da chave; a
        // revisão fica travada até o fim da transação.
        C::Review {
            revision_id, step, ..
        } => {
            let found = target(tx, reach, None, Some(uuid(revision_id)?), true).await?;
            if let Some(b) = &found.0 {
                review::authorize_step(tx, actor, reach, b.id, step).await?;
            }
            found
        }
        C::OpenEdit { revision_id, .. }
        | C::ReleaseEdit { revision_id, .. }
        | C::RenewEdit { revision_id, .. }
        | C::Sheet { revision_id, .. }
        | C::Import { revision_id, .. } => {
            let found = target(tx, reach, None, Some(uuid(revision_id)?), true).await?;
            if let Some(b) = &found.0
                && !editor(tx, actor, reach, b.id).await?
            {
                return Err(edit_denied());
            }
            if !matches!(
                command,
                C::ReleaseEdit { .. }
                    | C::Import {
                        step: ImportStep::Discard { .. },
                        ..
                    }
            ) && let Some(r) = &found.1
            {
                require_editable(r)?;
            }
            found
        }
    };
    Ok(Checked { budget, revision })
}

async fn apply(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    command: &BudgetCommand,
    checked: Checked,
) -> Result<(String, Option<Uuid>, Option<Uuid>), AuthError> {
    use BudgetCommand as C;
    let tenant = reach.tenant;
    let audit = |action: &'static str, entity: &'static str, subject: Uuid, scope: Uuid| {
        AuditDraft::new(action, entity, Some(subject))
            .scope(Some(scope))
            .after("politica_orcamento", rules::BUDGET_POLICY)
    };
    match command {
        C::CreateServiceGroup { code, name, .. } => {
            let code = code.trim().to_uppercase();
            if code.is_empty()
                || code.len() > 20
                || !code
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                return Err(input(
                    "Informe o código do grupo de serviço com até 20 letras, números, ponto, hífen ou sublinhado.",
                ));
            }
            let name = text(name, 2, 120, "o nome do grupo de serviço")?;
            let new = Uuid::new_v4();
            done(
                tx.budget_service_group_insert(tenant, new, &code, &name, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new(
                    "budget_service_group_created",
                    "budget_service_group",
                    Some(new),
                )
                .versions(None, 1)
                .after("codigo", code.as_str())
                .after("nome", name.as_str()),
            )
            .await?;
            Ok((
                format!(
                    "Grupo de serviço {code} cadastrado. Ele já pode ser escolhido ao criar grupos na planilha."
                ),
                Some(new),
                None,
            ))
        }
        C::CreateBudget {
            scope_id,
            nature,
            title,
            work_id,
            variation_name,
            ..
        } => {
            let scope = uuid(scope_id)?;
            let nature = BudgetNature::parse(nature)
                .ok_or_else(|| input("Escolha a natureza do orçamento na lista."))?;
            let title = text(title, 2, 160, "o título do orçamento")?;
            let vname = text(variation_name, 2, 120, "o nome da primeira variação")?;
            let work = uuid(work_id)?;
            let found = tx.budget_scope(tenant, scope).await?.ok_or_else(|| {
                input("Escolha uma referência de orçamento criada em Permissões.")
            })?;
            if tx.budget(tenant, scope, false).await?.is_some() {
                return Err(conflict(
                    "budget_duplicate",
                    "Esta referência já tem um orçamento. Abra o orçamento existente. Nada foi gravado.",
                ));
            }
            let works = tx.budget_contract_works(tenant, found.contract_id).await?;
            if !works.iter().any(|(id, _)| *id == work) {
                return Err(input(
                    "A primeira variação é de uma obra do contrato: a obra da referência de contrato ou uma obra vinculada a ele na Carteira.",
                ));
            }
            done(
                tx.budget_insert(
                    tenant,
                    scope,
                    found.contract_id,
                    nature.as_str(),
                    &title,
                    actor.id,
                )
                .await?,
            )?;
            let variation = Uuid::new_v4();
            done(
                tx.budget_variation_insert(tenant, variation, scope, work, &vname, 1, actor.id)
                    .await?,
            )?;
            let revision = Uuid::new_v4();
            done(
                tx.budget_revision_insert(tenant, revision, scope, variation, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_created", "budget", scope, scope)
                    .versions(None, 1)
                    .after("titulo", title.as_str())
                    .after("natureza_orcamento", nature.label())
                    .after("referencia_orcamento", found.name.as_str())
                    .after("variacao", vname.as_str()),
            )
            .await?;
            Ok((
                format!(
                    "Orçamento {title} criado com a variação {vname} e a revisão 1 em conferência. Inclua gestores com vínculo de edição para montar a planilha."
                ),
                Some(scope),
                Some(scope),
            ))
        }
        C::UpdateHeader {
            expected_version,
            title,
            nature,
            technical_professional_id,
            ..
        } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let title = text(title, 2, 160, "o título do orçamento")?;
            let nature = BudgetNature::parse(nature)
                .ok_or_else(|| input("Escolha a natureza do orçamento na lista."))?;
            let professional = match technical_professional_id.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(p) => {
                    let p = uuid(p)?;
                    if !tx
                        .budget_professionals(tenant)
                        .await?
                        .iter()
                        .any(|(id, _)| *id == p)
                    {
                        return Err(input(
                            "Escolha como responsável técnico um profissional ativo do cadastro da empresa.",
                        ));
                    }
                    Some(p)
                }
            };
            let professional_name = match professional {
                Some(p) => tx
                    .budget_professionals(tenant)
                    .await?
                    .into_iter()
                    .find(|(id, _)| *id == p)
                    .map(|(_, name)| name)
                    .unwrap_or_default(),
                None => String::new(),
            };
            if b.version != *expected_version {
                return Err(version_conflict());
            }
            done(
                tx.budget_update_header(
                    tenant,
                    b.id,
                    *expected_version,
                    &title,
                    nature.as_str(),
                    professional,
                    actor.id,
                )
                .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_header_updated", "budget", b.id, b.id)
                    .versions(Some(b.version), b.version + 1)
                    .before("titulo", b.title.as_str())
                    .after("titulo", title.as_str())
                    .before("natureza_orcamento", nature_label(&b.nature))
                    .after("natureza_orcamento", nature.label())
                    .before(
                        "responsavel_tecnico",
                        b.technical_professional.clone().unwrap_or_default(),
                    )
                    .after("responsavel_tecnico", professional_name),
            )
            .await?;
            Ok((
                "Cabeçalho do orçamento salvo.".into(),
                Some(b.id),
                Some(b.id),
            ))
        }
        C::AddManager { user_email, .. } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let email = user_email.trim().to_lowercase();
            let user = tx
                .budget_member_by_email(tenant, &email)
                .await?
                .ok_or_else(|| {
                    input("Informe o e-mail de acesso de um membro vigente da empresa.")
                })?;
            let acts = access::actions_on(tx, tenant, user, b.id, reach.now).await?;
            if !acts.contains(&AccessAction::EditBudget) {
                return Err(input(
                    "Esta pessoa ainda não tem vínculo de edição neste orçamento. Conceda o vínculo em Permissões e inclua o gestor depois.",
                ));
            }
            if tx
                .budget_managers(tenant, b.id)
                .await?
                .iter()
                .any(|m| m.user_id == user && m.inactivated_at.is_none())
            {
                return Err(conflict(
                    "budget_duplicate",
                    "Esta pessoa já é gestora ativa deste orçamento. Nada foi gravado.",
                ));
            }
            done(
                tx.budget_manager_insert(tenant, b.id, user, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_manager_added", "budget", b.id, b.id).after("gestor", email.as_str()),
            )
            .await?;
            Ok((
                format!(
                    "{email} passou a ser gestor do orçamento e pode reservar a edição da planilha."
                ),
                Some(b.id),
                Some(b.id),
            ))
        }
        C::InactivateManager {
            user_id, reason, ..
        } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let user = uuid(user_id)?;
            let reason = text(reason, 3, 200, "o motivo da inativação")?;
            let managers = tx.budget_managers(tenant, b.id).await?;
            let Some(m) = managers
                .iter()
                .find(|m| m.user_id == user && m.inactivated_at.is_none())
            else {
                return Err(input("Esta pessoa não é gestora ativa deste orçamento."));
            };
            let email = m.email.clone();
            done(
                tx.budget_manager_inactivate(tenant, b.id, user, &reason, actor.id)
                    .await?,
            )?;
            // A reserva de edição do gestor inativado termina agora, em todas as revisões.
            let mut released = 0;
            for r in tx.budget_revisions(tenant, b.id).await? {
                if let Some(a) = tx.allocation_lock(tenant, REVISION, r.id).await?
                    && a.holder_id == user
                    && tx
                        .allocation_release(tenant, REVISION, r.id, a.lease_id)
                        .await?
                {
                    released += 1;
                }
            }
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_manager_inactivated", "budget", b.id, b.id)
                    .reason(&reason)
                    .before("gestor", email.as_str())
                    .after("reservas_encerradas", released),
            )
            .await?;
            Ok((
                format!(
                    "{email} deixou de ser gestor do orçamento. Reservas de edição encerradas: {released}."
                ),
                Some(b.id),
                Some(b.id),
            ))
        }
        C::CreateVariation { work_id, name, .. } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let work = uuid(work_id)?;
            let name = text(name, 2, 120, "o nome da variação")?;
            // Revisão 018, M4: duas criações ao mesmo tempo esperam uma pela outra, e a
            // segunda vê a variação da primeira.
            let b = tx
                .budget(tenant, b.id, true)
                .await?
                .ok_or_else(unavailable_budget)?;
            let variations = tx.budget_variations(tenant, b.id).await?;
            if variations.iter().any(|v| v.work_id == work) {
                return Err(AuthError::new(
                    AuthErrorKind::InvalidInput,
                    "variation_same_work",
                    "Esta obra já tem uma variação neste orçamento. Etapas da mesma obra são grupos ou etapas da planilha, não variações. Nada foi gravado.",
                ));
            }
            if !tx
                .budget_contract_works(tenant, b.contract_scope_id)
                .await?
                .iter()
                .any(|(id, _)| *id == work)
            {
                return Err(input(
                    "A variação é de uma obra do contrato: a obra da referência de contrato ou uma obra vinculada a ele na Carteira.",
                ));
            }
            let position = variations.iter().map(|v| v.position).max().unwrap_or(0) + 1;
            let new = Uuid::new_v4();
            match tx
                .budget_variation_insert(tenant, new, b.id, work, &name, position, actor.id)
                .await?
            {
                Saved::Duplicate => {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "variation_same_work",
                        "Esta obra já tem uma variação neste orçamento, criada agora por outra pessoa. Atualize a tela. Etapas da mesma obra são grupos ou etapas da planilha. Nada foi gravado.",
                    ));
                }
                other => done(other)?,
            }
            let revision = Uuid::new_v4();
            done(
                tx.budget_revision_insert(tenant, revision, b.id, new, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_variation_created", "budget", b.id, b.id)
                    .after("variacao", name.as_str())
                    .after("revisao", 1),
            )
            .await?;
            Ok((
                format!(
                    "Variação {name} criada com a revisão 1 em conferência. A planilha desta variação é separada das outras."
                ),
                Some(b.id),
                Some(b.id),
            ))
        }
        C::SelectRevision { .. } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            done(tx.budget_select(tenant, actor.id, b.id, r.id).await?)?;
            Ok((String::new(), Some(b.id), None))
        }
        C::OpenEdit { .. } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            let previous = tx.allocation_lock(tenant, REVISION, r.id).await?;
            protection::allocate(
                tx,
                tenant,
                REVISION,
                r.id,
                actor.id,
                actor.session,
                r.version,
                EDIT_LEASE_SECONDS,
            )
            .await?;
            let takeover = previous.as_ref().is_some_and(|p| p.holder_id != actor.id);
            protection::record(
                tx,
                tenant,
                actor.id,
                audit(
                    if takeover {
                        "budget_edit_taken_over"
                    } else {
                        "budget_edit_opened"
                    },
                    "budget_revision",
                    r.id,
                    b.id,
                )
                .after("versao", r.version),
            )
            .await?;
            Ok((
                "Edição reservada para você por 5 minutos, renovada enquanto esta página estiver aberta. Outras pessoas consultam, mas não alteram.".into(),
                Some(b.id),
                Some(b.id),
            ))
        }
        C::ReleaseEdit { lease_id, .. } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            let lease = Uuid::parse_str(lease_id).map_err(|_| edit_required())?;
            let released = tx.allocation_release(tenant, REVISION, r.id, lease).await?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("budget_edit_released", "budget_revision", r.id, b.id)
                    .after("liberada", released),
            )
            .await?;
            Ok((
                if released {
                    "Edição concluída. A planilha voltou a ficar só para consulta e outra pessoa pode reservar a edição.".into()
                } else {
                    "Sua reserva já tinha terminado, por prazo ou porque outra pessoa a retomou. Nada mudou na planilha.".into()
                },
                Some(b.id),
                Some(b.id),
            ))
        }
        C::RenewEdit { .. } => Err(AuthError::unavailable()),
        C::Sheet {
            lease_id,
            expected_version,
            change,
            ..
        } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            require_lease(tx, actor, tenant, r.id, lease_id).await?;
            if r.version != *expected_version {
                return Err(version_conflict());
            }
            let message = sheet_change(tx, actor, reach, &b, &r, change).await?;
            Ok((message, Some(b.id), Some(b.id)))
        }
        C::CreateRevision { .. } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            Box::pin(revisions::create_revision(
                tx, actor, reach, &b, &r, command,
            ))
            .await
        }
        C::Review {
            expected_version,
            step,
            ..
        } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            Box::pin(review::act(
                tx,
                actor,
                reach,
                &b,
                &r,
                *expected_version,
                step,
            ))
            .await
        }
        C::Import {
            lease_id,
            expected_version,
            step,
            ..
        } => {
            let b = checked.budget.ok_or_else(unavailable_budget)?;
            let r = checked.revision.ok_or_else(unavailable_budget)?;
            let (message, subject) = sheet_files::apply_import(
                tx,
                actor,
                reach,
                &b,
                &r,
                lease_id,
                *expected_version,
                step,
            )
            .await?;
            Ok((message, subject, Some(b.id)))
        }
    }
}

/// Estado anterior de linhas e níveis, para desfazer.
fn item_state(i: &StoredBudgetItem) -> Value {
    json!({"id": i.id, "node": i.node_id, "position": i.position, "description": i.description,
        "quantity": i.quantity, "unit_price": i.unit_price, "removed": i.removed})
}
fn node_state(n: &StoredNode) -> Value {
    json!({"id": n.id, "parent": n.parent_id, "position": n.position, "title": n.title, "removed": n.removed})
}

/// Soma exata das linhas; estouro é erro, nunca parcela descartada (revisão 018, M3).
fn total_of(rows: &[&StoredBudgetItem]) -> Result<ExactDecimal, AuthError> {
    rows.iter().try_fold(ExactDecimal::ZERO, |acc, i| {
        acc.checked_add(dec(&i.line_total))
            .map_err(|_| rule(BudgetError::Overflow))
    })
}

async fn insert_item(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    row: ItemRow<'_>,
) -> Result<(), AuthError> {
    done(tx.budget_item_insert(tenant, &row, actor).await?)
}

#[allow(clippy::too_many_lines)]
async fn sheet_change(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    change: &SheetChange,
) -> Result<String, AuthError> {
    use SheetChange as S;
    let tenant = reach.tenant;
    let sheet = Sheet::load(tx, tenant, r.id).await?;
    let before_total = sheet.totals()?.revision_total;
    let node_of = |id: &str| -> Result<&StoredNode, AuthError> {
        let id = uuid(id)?;
        sheet.node(id).ok_or_else(|| rule(BudgetError::UnknownNode))
    };
    // Revisão 018, I3: serviço só em etapa ou subetapa.
    let item_node_of = |id: &str| -> Result<&StoredNode, AuthError> {
        let n = node_of(id)?;
        rules::check_item_level(NodeKind::parse(&n.kind).unwrap_or(NodeKind::Group))
            .map_err(rule)?;
        Ok(n)
    };
    // (resumo, tipo, inverso, dados da auditoria)
    let mut inverse_items: Vec<Value> = vec![];
    let mut inverse_nodes: Vec<Value> = vec![];
    let mut inverse_cells: Vec<Value> = vec![];
    let mut undoable = true;
    let mut details: Vec<(&'static str, Value)> = vec![];
    let summary: String;
    let message: String;
    match change {
        S::UpdatePrices { .. } => {
            return Box::pin(revisions::update_prices(
                tx,
                actor,
                tenant,
                b,
                r,
                &sheet,
                change,
                before_total,
            ))
            .await;
        }
        S::AddNode {
            kind,
            parent_id,
            title,
            service_group_id,
        } => {
            if sheet.nodes.len() >= rules::MAX_NODES {
                return Err(rule(BudgetError::TooManyNodes));
            }
            let kind = NodeKind::parse(kind).ok_or_else(|| rule(BudgetError::InvalidLevel))?;
            let title = text(title, 1, 200, "o título")?;
            let parent = match parent_id.as_deref().filter(|p| !p.trim().is_empty()) {
                Some(p) => Some(node_of(p)?),
                None => None,
            };
            rules::check_level(kind, parent.and_then(|p| NodeKind::parse(&p.kind)))
                .map_err(rule)?;
            let group = if kind == NodeKind::Group {
                let g = service_group_id
                    .as_deref()
                    .filter(|g| !g.trim().is_empty())
                    .ok_or_else(|| rule(BudgetError::ServiceGroupRequired))?;
                let g = uuid(g)?;
                if !sheet.groups.contains_key(&g) {
                    return Err(rule(BudgetError::ServiceGroupRequired));
                }
                Some(g)
            } else {
                None
            };
            let new = Uuid::new_v4();
            let parent_id = parent.map(|p| p.id);
            done(
                tx.budget_node_insert(
                    tenant,
                    new,
                    r.id,
                    kind.as_str(),
                    parent_id,
                    sheet.next_node_position(parent_id),
                    group,
                    &title,
                    actor.id,
                )
                .await?,
            )?;
            inverse_nodes.push(json!({"id": new, "parent": parent_id, "position": sheet.next_node_position(parent_id), "title": title, "removed": true}));
            summary = format!("Inclusão de {} {title}", kind.label().to_lowercase());
            message = format!("{} {title} incluído.", kind.label());
            details.push(("nivel", json!(kind.as_str())));
            details.push(("titulo", json!(title)));
        }
        S::RenameNode { node_id, title } => {
            let n = node_of(node_id)?;
            let title = text(title, 1, 200, "o título")?;
            done(
                tx.budget_node_set(
                    tenant,
                    n.id,
                    n.parent_id,
                    n.position,
                    &title,
                    false,
                    actor.id,
                )
                .await?,
            )?;
            inverse_nodes.push(node_state(n));
            summary = format!("Renomeação de {}", n.title);
            message = format!("Título alterado para {title}.");
            details.push(("antes", json!(n.title)));
            details.push(("titulo", json!(title)));
        }
        S::MoveNode { node_id, parent_id } => {
            let n = node_of(node_id)?;
            let target = parent_id
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(uuid)
                .transpose()?;
            rules::check_move(
                &sheet.domain_nodes(),
                &n.id.to_string(),
                target.map(|t| t.to_string()).as_deref(),
            )
            .map_err(rule)?;
            let position = sheet.next_node_position(target);
            done(
                tx.budget_node_set(tenant, n.id, target, position, &n.title, false, actor.id)
                    .await?,
            )?;
            inverse_nodes.push(node_state(n));
            summary = format!("Movimentação de {}", n.title);
            message = format!(
                "{} {} movido. Os serviços foram junto e o total da revisão não mudou.",
                NodeKind::parse(&n.kind)
                    .map(|k| k.label())
                    .unwrap_or("Nível"),
                n.title
            );
            details.push(("nivel", json!(n.title)));
        }
        S::DeleteNode { node_id } => {
            let n = node_of(node_id)?;
            if sheet.nodes.iter().any(|c| c.parent_id == Some(n.id))
                || sheet.items.iter().any(|i| i.node_id == n.id)
            {
                return Err(input(
                    "Só um nível vazio é excluído. Mova ou exclua antes os serviços e os níveis abaixo dele.",
                ));
            }
            done(
                tx.budget_node_set(
                    tenant,
                    n.id,
                    n.parent_id,
                    n.position,
                    &n.title,
                    true,
                    actor.id,
                )
                .await?,
            )?;
            inverse_nodes.push(node_state(n));
            summary = format!("Exclusão de {}", n.title);
            message = format!("{} excluído. O registro continua no histórico.", n.title);
            details.push(("nivel", json!(n.title)));
        }
        S::AddItem {
            node_id,
            code,
            description,
            unit,
            quantity: q,
            unit_price: p,
        } => {
            let n = item_node_of(node_id)?;
            if sheet.items.len() >= rules::MAX_ITEMS {
                return Err(rule(BudgetError::TooManyItems));
            }
            let code = text(code, 1, 40, "o código do serviço")?;
            let description = text(description, 2, 500, "a descrição do serviço")?;
            let unit = MeasureUnit::from_str(unit.trim())
                .map_err(|_| input("Escolha a unidade na lista."))?;
            let q = quantity(q)?;
            let p = unit_price(p)?;
            let total = rules::line_total(q, p).map_err(rule)?;
            let new = Uuid::new_v4();
            let position = sheet.next_item_position(n.id);
            insert_item(
                tx,
                tenant,
                actor.id,
                ItemRow {
                    id: new,
                    revision_id: r.id,
                    node_id: n.id,
                    position,
                    code: &code,
                    description: &description,
                    unit: unit.symbol(),
                    quantity: &q.value().to_string(),
                    unit_price: &p.value().to_string(),
                    line_total: &total.value().fixed_text(2).map_err(|_| refused())?,
                    origin_kind: "manual",
                    origin_edition_id: None,
                    origin_item_id: None,
                    origin_revision_id: None,
                },
            )
            .await?;
            inverse_items.push(json!({"id": new, "node": n.id, "position": position, "description": description,
                "quantity": q.value().to_string(), "unit_price": p.value().to_string(), "removed": true}));
            summary = format!("Inclusão do serviço {code}");
            message = format!(
                "Serviço {code} incluído. Total da linha: {}.",
                money(total.value())
            );
            details.push(("codigo", json!(code)));
            details.push((
                "total_linha",
                json!(total.value().fixed_text(2).unwrap_or_default()),
            ));
        }
        S::AddCatalogItem {
            node_id,
            edition_id,
            code,
            quantity: q,
        } => {
            if !reach.catalog {
                return Err(AuthError::new(
                    AuthErrorKind::Forbidden,
                    "budget_catalog_denied",
                    "Incluir pelo código do catálogo exige a permissão Consultar catálogos. Peça ao administrador ou digite o serviço. Nada foi gravado.",
                ));
            }
            let n = item_node_of(node_id)?;
            if sheet.items.len() >= rules::MAX_ITEMS {
                return Err(rule(BudgetError::TooManyItems));
            }
            let edition = uuid(edition_id)?;
            let edition_label = tx
                .budget_catalog_editions(tenant)
                .await?
                .into_iter()
                .find(|(id, _)| *id == edition)
                .map(|(_, label)| label)
                .ok_or_else(|| {
                    input("Escolha uma edição de catálogo disponibilizada e não retirada.")
                })?;
            let code = text(code, 1, 40, "o código do item")?;
            let item = tx
                .budget_catalog_item(tenant, edition, &code)
                .await?
                .ok_or_else(|| {
                    input("Este código não está na edição escolhida, ou a edição foi retirada. Confira o código e a edição.")
                })?;
            let Some(price) = item.unit_price.as_deref() else {
                return Err(input(
                    "Este item do catálogo não tem preço de referência. Digite o serviço com o preço que vale para o orçamento.",
                ));
            };
            let unit = canteiro_domain::catalog::file_unit(&item.unit).ok_or_else(|| {
                input("A unidade deste item do catálogo não é aceita no orçamento.")
            })?;
            let q = quantity(q)?;
            let p = UnitPrice::new(dec(price)).map_err(|_| refused())?;
            let total = rules::line_total(q, p).map_err(rule)?;
            let description: String = item.description.chars().take(500).collect();
            let description = if description.trim().chars().count() < 2 {
                format!("Item {code}")
            } else {
                description
            };
            let new = Uuid::new_v4();
            let position = sheet.next_item_position(n.id);
            insert_item(
                tx,
                tenant,
                actor.id,
                ItemRow {
                    id: new,
                    revision_id: r.id,
                    node_id: n.id,
                    position,
                    code: &code,
                    description: &description,
                    unit: unit.symbol(),
                    quantity: &q.value().to_string(),
                    unit_price: &p.value().to_string(),
                    line_total: &total.value().fixed_text(2).map_err(|_| refused())?,
                    origin_kind: "catalog",
                    origin_edition_id: Some(edition),
                    origin_item_id: None,
                    origin_revision_id: None,
                },
            )
            .await?;
            inverse_items.push(json!({"id": new, "node": n.id, "position": position, "description": description,
                "quantity": q.value().to_string(), "unit_price": p.value().to_string(), "removed": true}));
            summary = format!("Inclusão do item {code} do catálogo");
            message = format!(
                "Item {code} incluído com o preço da edição escolhida (R$ {}). Mudanças futuras no catálogo não alteram esta linha.",
                number(&p.value().to_string())
            );
            details.push(("codigo", json!(code)));
            details.push(("edicao", json!(edition_label)));
        }
        S::EditItem {
            item_id,
            description,
            quantity: q,
            unit_price: p,
        } => {
            let id = uuid(item_id)?;
            let i = sheet
                .item(id)
                .ok_or_else(|| input("Este serviço não está mais na planilha. Atualize a tela."))?;
            let description = text(description, 2, 500, "a descrição do serviço")?;
            let q = quantity(q)?;
            let p = unit_price(p)?;
            let total = rules::line_total(q, p).map_err(rule)?;
            done(
                tx.budget_item_set(
                    tenant,
                    i.id,
                    i.node_id,
                    i.position,
                    &description,
                    &q.value().to_string(),
                    &p.value().to_string(),
                    &total.value().fixed_text(2).map_err(|_| refused())?,
                    false,
                    actor.id,
                )
                .await?,
            )?;
            inverse_items.push(item_state(i));
            summary = format!("Alteração do serviço {}", i.code);
            message = format!(
                "Serviço {} salvo. Total da linha: {} (antes {}).",
                i.code,
                money(total.value()),
                money(dec(&i.line_total))
            );
            details.push(("codigo", json!(i.code)));
            details.push((
                "antes",
                json!(format!(
                    "{} × R$ {} = {}",
                    number(&i.quantity),
                    number(&i.unit_price),
                    money(dec(&i.line_total))
                )),
            ));
            details.push((
                "depois",
                json!(format!(
                    "{} × R$ {} = {}",
                    number(&q.value().to_string()),
                    number(&p.value().to_string()),
                    money(total.value())
                )),
            ));
        }
        S::PasteRows {
            node_id,
            text: pasted,
        } => {
            let n = item_node_of(node_id)?;
            if pasted.len() > 200_000 {
                return Err(rule(BudgetError::TooManyRows));
            }
            let rows = rules::parse_pasted_rows(pasted).map_err(rule)?;
            if rows.is_empty() {
                return Err(input(
                    "Cole ao menos uma linha com código, descrição, unidade, quantidade e preço unitário separados por tabulação.",
                ));
            }
            if sheet.items.len() + rows.len() > rules::MAX_ITEMS {
                return Err(rule(BudgetError::TooManyItems));
            }
            let mut added = ExactDecimal::ZERO;
            for (position, row) in (sheet.next_item_position(n.id)..).zip(rows.iter()) {
                let total = rules::line_total(row.quantity, row.unit_price).map_err(rule)?;
                added = added.checked_add(total.value()).map_err(|_| refused())?;
                let new = Uuid::new_v4();
                insert_item(
                    tx,
                    tenant,
                    actor.id,
                    ItemRow {
                        id: new,
                        revision_id: r.id,
                        node_id: n.id,
                        position,
                        code: &row.code,
                        description: &row.description,
                        unit: row.unit.symbol(),
                        quantity: &row.quantity.value().to_string(),
                        unit_price: &row.unit_price.value().to_string(),
                        line_total: &total.value().fixed_text(2).map_err(|_| refused())?,
                        origin_kind: "manual",
                        origin_edition_id: None,
                        origin_item_id: None,
                        origin_revision_id: None,
                    },
                )
                .await?;
                inverse_items.push(json!({"id": new, "node": n.id, "position": position, "description": row.description,
                    "quantity": row.quantity.value().to_string(), "unit_price": row.unit_price.value().to_string(), "removed": true}));
            }
            summary = format!("Colagem de {} linhas", rows.len());
            message = format!(
                "{} linhas coladas em {}. Acréscimo no total: {}.",
                rows.len(),
                n.title,
                money(added)
            );
            details.push(("linhas", json!(rows.len())));
            details.push(("acrescimo", json!(added.fixed_text(2).unwrap_or_default())));
        }
        S::Paste {
            node_id,
            mode,
            source_revision_id,
            item_ids,
        } => {
            let n = item_node_of(node_id)?;
            if item_ids.is_empty() || item_ids.len() > rules::MAX_PASTE_ROWS {
                return Err(input("Selecione de 1 a 500 serviços para colar."));
            }
            let ids = item_ids
                .iter()
                .map(|i| uuid(i))
                .collect::<Result<Vec<_>, _>>()?;
            if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
                return Err(input("A seleção repete serviços. Atualize a seleção."));
            }
            let source = uuid(source_revision_id)?;
            if *mode == PasteMode::Move && source != r.id {
                return Err(input(
                    "Recortar e colar vale só dentro da mesma revisão. Para trazer serviços de outro orçamento, use Copiar.",
                ));
            }
            // A revisão de origem precisa estar legível agora para a pessoa.
            let origin = tx
                .budget_revision(tenant, source, false)
                .await?
                .filter(|o| reach.reads(o.budget_id))
                .ok_or_else(unavailable_budget)?;
            let origin_label = {
                let owner = tx
                    .budget(tenant, origin.budget_id, false)
                    .await?
                    .map(|o| o.title)
                    .unwrap_or_default();
                let variation = tx
                    .budget_variations(tenant, origin.budget_id)
                    .await?
                    .into_iter()
                    .find(|v| v.id == origin.variation_id)
                    .map(|v| v.name)
                    .unwrap_or_default();
                format!("{owner}: {variation}, revisão {}", origin.sequence)
            };
            let chosen: Vec<StoredBudgetItem> = tx
                .budget_items_in(tenant, origin.id, &ids)
                .await?
                .into_iter()
                .filter(|i| !i.removed)
                .collect();
            if chosen.len() != ids.len() {
                return Err(input(
                    "Algum serviço selecionado não está mais na revisão de origem. Atualize a seleção.",
                ));
            }
            if *mode == PasteMode::Copy && sheet.items.len() + chosen.len() > rules::MAX_ITEMS {
                return Err(rule(BudgetError::TooManyItems));
            }
            let refs: Vec<&StoredBudgetItem> = chosen.iter().collect();
            let moved_total = total_of(&refs)?;
            for (position, i) in (sheet.next_item_position(n.id)..).zip(chosen.iter()) {
                match mode {
                    PasteMode::Move => {
                        done(
                            tx.budget_item_set(
                                tenant,
                                i.id,
                                n.id,
                                position,
                                &i.description,
                                &i.quantity,
                                &i.unit_price,
                                &i.line_total,
                                false,
                                actor.id,
                            )
                            .await?,
                        )?;
                        inverse_items.push(item_state(i));
                    }
                    PasteMode::Copy => {
                        let new = Uuid::new_v4();
                        insert_item(
                            tx,
                            tenant,
                            actor.id,
                            ItemRow {
                                id: new,
                                revision_id: r.id,
                                node_id: n.id,
                                position,
                                code: &i.code,
                                description: &i.description,
                                unit: &i.unit,
                                quantity: &i.quantity,
                                unit_price: &i.unit_price,
                                line_total: &i.line_total,
                                origin_kind: "copy",
                                origin_edition_id: None,
                                origin_item_id: Some(i.id),
                                origin_revision_id: Some(origin.id),
                            },
                        )
                        .await?;
                        inverse_items.push(json!({"id": new, "node": n.id, "position": position, "description": i.description,
                            "quantity": i.quantity, "unit_price": i.unit_price, "removed": true}));
                    }
                }
            }
            let count = chosen.len();
            match mode {
                PasteMode::Move => {
                    summary = format!("Recorte e colagem de {count} serviços");
                    message = format!(
                        "{count} serviços movidos para {}. Quantidades e total da revisão não mudaram ({}).",
                        n.title,
                        money(moved_total)
                    );
                }
                PasteMode::Copy => {
                    summary = format!("Cópia de {count} serviços");
                    message = format!(
                        "{count} serviços copiados para {}, com a procedência registrada. Acréscimo no total: {}.",
                        n.title,
                        money(moved_total)
                    );
                }
            }
            details.push((
                "modo_colagem",
                json!(if *mode == PasteMode::Move {
                    "move"
                } else {
                    "copy"
                }),
            ));
            details.push(("linhas", json!(count)));
            details.push(("revisao_origem", json!(origin_label)));
        }
        S::DeleteItems {
            item_ids,
            keep_copies,
        } => {
            if item_ids.is_empty() || item_ids.len() > rules::MAX_PASTE_ROWS {
                return Err(input("Selecione de 1 a 500 serviços para excluir."));
            }
            let ids = item_ids
                .iter()
                .map(|i| uuid(i))
                .collect::<Result<Vec<_>, _>>()?;
            let chosen: Vec<&StoredBudgetItem> =
                ids.iter().filter_map(|id| sheet.item(*id)).collect();
            if chosen.len() != ids.len() || ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
                return Err(input(
                    "Algum serviço selecionado não está mais na planilha. Atualize a seleção.",
                ));
            }
            // Referências a estes serviços: cópias em outras revisões. A exclusão é lógica e
            // não as quebra, mas exige decisão explícita de quem exclui.
            let copies: Vec<StoredCopy> = tx
                .budget_item_copies(tenant, &ids)
                .await?
                .into_iter()
                .filter(|c| c.revision_id != r.id)
                .collect();
            let removed = total_of(&chosen)?;
            // Prévia de impacto antes de gravar (ORC15): sem confirmação, nada muda.
            if !keep_copies {
                let distinct = copies
                    .iter()
                    .map(|c| c.origin_item_id)
                    .collect::<BTreeSet<_>>()
                    .len();
                let (code, extra) = if copies.is_empty() {
                    ("delete_confirm_required", String::new())
                } else {
                    (
                        "item_in_use",
                        format!(
                            " {distinct} deles têm {} cópia(s) em outros orçamentos que você consulta. As cópias guardam seus próprios valores e continuam apontando para a origem, que fica registrada como excluída.",
                            copies.len()
                        ),
                    )
                };
                return Err(conflict(
                    code,
                    format!(
                        "Excluir {} serviço(s) reduz o total da revisão em {}.{extra} As linhas continuam no histórico e podem voltar com Desfazer logo em seguida. Confirme a exclusão ou cancele. Nada foi gravado.",
                        chosen.len(),
                        money(removed)
                    ),
                ));
            }
            for i in &chosen {
                done(
                    tx.budget_item_set(
                        tenant,
                        i.id,
                        i.node_id,
                        i.position,
                        &i.description,
                        &i.quantity,
                        &i.unit_price,
                        &i.line_total,
                        true,
                        actor.id,
                    )
                    .await?,
                )?;
                inverse_items.push(item_state(i));
            }
            summary = format!("Exclusão de {} serviços", chosen.len());
            message = format!(
                "{} serviço(s) excluído(s). Redução no total: {}. As linhas continuam no histórico{}.",
                chosen.len(),
                money(removed),
                if copies.is_empty() {
                    String::new()
                } else {
                    format!(
                        " e as {} cópias em outros orçamentos foram mantidas",
                        copies.len()
                    )
                }
            );
            details.push(("linhas", json!(chosen.len())));
            details.push(("reducao", json!(removed.fixed_text(2).unwrap_or_default())));
            details.push(("copias_mantidas", json!(copies.len())));
        }
        S::Undo { operation_id } => {
            let op_id = uuid(operation_id)?;
            let op = tx
                .budget_operation(tenant, r.id, op_id)
                .await?
                .filter(|op| {
                    op.actor_id == actor.id
                        && !op.undone
                        && op.to_version == r.version
                        && op.inverse != "null"
                })
                .ok_or_else(|| {
                    conflict(
                        "undo_unavailable",
                        "Desfazer não está disponível: houve outra alteração depois desta operação, ela é de outra pessoa ou já foi desfeita. Confira a planilha atual. Nada foi gravado.",
                    )
                })?;
            let inverse: Value = serde_json::from_str(&op.inverse).map_err(|_| refused())?;
            undo(tx, tenant, actor.id, r.id, &inverse).await?;
            summary = format!("Desfazer: {}", op.summary);
            message = format!(
                "Desfeito: {}. A planilha voltou ao estado anterior.",
                op.summary
            );
            let new_op = Uuid::new_v4();
            return finish_sheet(
                tx,
                actor,
                tenant,
                b,
                r,
                change,
                (new_op, "undo", &summary, Value::Null),
                before_total,
                details,
                message,
                Some(op.id),
            )
            .await;
        }
        S::SetSchedule {
            start,
            duration_days,
            policy,
            civil_reason,
            confirm_reset,
        } => {
            let start_date = CivilDate::from_str(start.trim())
                .map_err(|_| input("Informe a data de início do cronograma."))?;
            let days: u32 = duration_days
                .trim()
                .parse()
                .map_err(|_| rule(BudgetError::InvalidDuration))?;
            let policy = SchedulePolicy::parse(policy)
                .ok_or_else(|| input("Escolha o calendário do cronograma."))?;
            let reason = civil_reason.trim();
            let spec = ScheduleSpec {
                start: start_date,
                duration_days: days,
                policy,
                civil_reason: (policy == SchedulePolicy::Civil).then(|| reason.to_owned()),
            };
            let periods = rules::periods(&spec).map_err(rule)?;
            if periods.len() > 200 {
                return Err(rule(BudgetError::InvalidDuration));
            }
            let plan = Plan::load(tx, tenant, r.id).await?;
            let filled: BTreeSet<Uuid> = plan
                .cells
                .iter()
                .filter(|c| !dec(&c.percent).is_zero())
                .map(|c| c.group_id)
                .collect();
            let same = plan.spec.as_ref().is_some_and(|s| {
                s.start_date == start_date.as_naive_date()
                    && s.duration_days == days as i32
                    && s.calendar_policy == policy.as_str()
            });
            if !filled.is_empty() && !same && !confirm_reset {
                return Err(conflict(
                    "schedule_reset_required",
                    format!(
                        "Mudar início, prazo ou calendário zera os percentuais de {} grupo(s). Confirme para continuar. Nada foi gravado.",
                        filled.len()
                    ),
                ));
            }
            done(
                tx.budget_schedule_save(
                    tenant,
                    r.id,
                    start_date.as_naive_date(),
                    days as i32,
                    policy.as_str(),
                    (policy == SchedulePolicy::Civil).then_some(reason),
                    actor.id,
                )
                .await?,
            )?;
            if !same {
                tx.budget_periods_clear(tenant, r.id).await?;
                for (k, p) in periods.iter().enumerate() {
                    done(
                        tx.budget_period_insert(
                            tenant,
                            Uuid::new_v4(),
                            r.id,
                            k as i32 + 1,
                            p.start.as_naive_date(),
                            p.end.as_naive_date(),
                            p.days as i32,
                            p.residual,
                        )
                        .await?,
                    )?;
                }
            }
            undoable = false;
            summary = "Definição do cronograma".into();
            message = format!(
                "Cronograma definido: {} períodos, {}{}.",
                periods.len(),
                policy.label().to_lowercase(),
                if !filled.is_empty() && !same {
                    format!("; percentuais de {} grupo(s) zerados", filled.len())
                } else {
                    String::new()
                }
            );
            details.push(("inicio", json!(start_date.to_string())));
            details.push(("prazo_dias", json!(days)));
            details.push(("calendario", json!(policy.as_str())));
            if policy == SchedulePolicy::Civil {
                details.push(("justificativa", json!(reason)));
            }
            details.push(("grupos_zerados", json!(if same { 0 } else { filled.len() })));
        }
        S::SetPercents { cells } => {
            let plan = Plan::load(tx, tenant, r.id).await?;
            if plan.periods.is_empty() {
                return Err(rule(BudgetError::NoPeriods));
            }
            if cells.is_empty() || cells.len() > 5_000 {
                return Err(input("Informe de 1 a 5.000 percentuais."));
            }
            for c in cells {
                let group = uuid(&c.group_id)?;
                let period = uuid(&c.period_id)?;
                if !sheet
                    .nodes
                    .iter()
                    .any(|n| n.id == group && n.kind == "group")
                    || !plan.periods.iter().any(|p| p.id == period)
                {
                    return Err(input(
                        "O percentual é de um grupo e de um período desta revisão. Atualize a tela.",
                    ));
                }
                let value = if c.percent.trim().is_empty() {
                    ExactDecimal::ZERO
                } else {
                    decimal_field(&c.percent, "o percentual")?
                };
                let value = rules::percent(value).map_err(rule)?;
                inverse_cells.push(json!({"group": group, "period": period,
                    "percent": plan.percent(group, period).fixed_text(2).unwrap_or_default()}));
                done(
                    tx.budget_cell_save(
                        tenant,
                        r.id,
                        group,
                        period,
                        &value.fixed_text(2).map_err(|_| refused())?,
                    )
                    .await?,
                )?;
            }
            summary = format!("Alteração de {} percentuais do cronograma", cells.len());
            message =
                "Percentuais do cronograma salvos. Confira o fechamento de cada grupo.".into();
            details.push(("celulas", json!(cells.len())));
        }
        S::Linearize { group_ids } | S::ZeroSchedule { group_ids } => {
            let plan = Plan::load(tx, tenant, r.id).await?;
            if plan.periods.is_empty() {
                return Err(rule(BudgetError::NoPeriods));
            }
            let all_groups: Vec<Uuid> = sheet
                .nodes
                .iter()
                .filter(|n| n.kind == "group")
                .map(|n| n.id)
                .collect();
            let groups: Vec<Uuid> = if group_ids.is_empty() {
                all_groups.clone()
            } else {
                let ids = group_ids
                    .iter()
                    .map(|g| uuid(g))
                    .collect::<Result<Vec<_>, _>>()?;
                if ids.iter().any(|g| !all_groups.contains(g)) {
                    return Err(input("Escolha grupos desta revisão. Atualize a tela."));
                }
                ids
            };
            if groups.is_empty() {
                return Err(input(
                    "Inclua ao menos um grupo antes de distribuir o cronograma.",
                ));
            }
            let linear = matches!(change, S::Linearize { .. });
            let values: BTreeMap<String, ExactDecimal> = if linear {
                rules::linearize(&plan.refs())
                    .map_err(rule)?
                    .into_iter()
                    .collect()
            } else {
                BTreeMap::new()
            };
            for g in &groups {
                for p in &plan.periods {
                    let value = values
                        .get(&p.id.to_string())
                        .copied()
                        .unwrap_or(ExactDecimal::ZERO);
                    inverse_cells.push(json!({"group": g, "period": p.id,
                        "percent": plan.percent(*g, p.id).fixed_text(2).unwrap_or_default()}));
                    done(
                        tx.budget_cell_save(
                            tenant,
                            r.id,
                            *g,
                            p.id,
                            &value.fixed_text(2).map_err(|_| refused())?,
                        )
                        .await?,
                    )?;
                }
            }
            if linear {
                summary = format!("Linearização do cronograma de {} grupo(s)", groups.len());
                message = format!(
                    "Cronograma linearizado em {} grupo(s): 100% distribuídos pelos dias de cada período.",
                    groups.len()
                );
            } else {
                summary = format!("Zeragem do cronograma de {} grupo(s)", groups.len());
                message = format!("Percentuais zerados em {} grupo(s).", groups.len());
            }
            details.push(("grupos", json!(groups.len())));
        }
    }
    let inverse = if undoable {
        json!({"nodes": inverse_nodes, "items": inverse_items, "cells": inverse_cells})
    } else {
        Value::Null
    };
    let kind = change.act().trim_start_matches("budget.");
    finish_sheet(
        tx,
        actor,
        tenant,
        b,
        r,
        change,
        (Uuid::new_v4(), kind, &summary, inverse),
        before_total,
        details,
        message,
        None,
    )
    .await
}

/// Avança a versão, registra a operação e a auditoria com o total antes e depois.
#[allow(clippy::too_many_arguments)]
async fn finish_sheet(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    change: &SheetChange,
    (op_id, kind, summary, inverse): (Uuid, &str, &str, Value),
    before_total: ExactDecimal,
    details: Vec<(&'static str, Value)>,
    message: String,
    undone: Option<Uuid>,
) -> Result<String, AuthError> {
    done(
        tx.budget_revision_advance(tenant, r.id, r.version, actor.id)
            .await?,
    )?;
    let inverse_text = serde_json::to_string(&inverse).map_err(|_| AuthError::unavailable())?;
    done(
        tx.budget_operation_insert(
            tenant,
            op_id,
            r.id,
            kind,
            summary,
            r.version,
            &inverse_text,
            actor.id,
        )
        .await?,
    )?;
    if let Some(previous) = undone {
        done(tx.budget_operation_undone(tenant, previous, op_id).await?)?;
    }
    let after_total = Sheet::load(tx, tenant, r.id)
        .await?
        .totals()?
        .revision_total;
    let action = match change {
        SheetChange::Undo { .. } => "budget_undone",
        SheetChange::SetSchedule { .. } => "budget_schedule_set",
        SheetChange::SetPercents { .. } => "budget_schedule_percents",
        SheetChange::Linearize { .. } => "budget_schedule_linearized",
        SheetChange::ZeroSchedule { .. } => "budget_schedule_zeroed",
        SheetChange::DeleteItems { .. } => "budget_items_deleted",
        SheetChange::UpdatePrices { .. } => "budget_sheet_prices_updated",
        _ => "budget_sheet_changed",
    };
    let mut draft = AuditDraft::new(action, "budget_revision", Some(r.id))
        .scope(Some(b.id))
        .versions(Some(r.version), r.version + 1)
        .after("politica_orcamento", rules::BUDGET_POLICY)
        .after("operacao", summary)
        .before("total", before_total.fixed_text(2).unwrap_or_default())
        .after("total", after_total.fixed_text(2).unwrap_or_default());
    for (key, value) in details {
        draft = draft.after(key, value);
    }
    protection::record(tx, tenant, actor.id, draft).await?;
    Ok(message)
}

/// Restaura o estado anterior gravado na operação: níveis reativados e movidos primeiro,
/// depois linhas, depois níveis a excluir (de baixo para cima) e por fim percentuais.
async fn undo(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    revision: Uuid,
    inverse: &Value,
) -> Result<(), AuthError> {
    let field = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let id_of = |v: &Value, k: &str| field(v, k).and_then(|s| Uuid::parse_str(&s).ok());
    let all_nodes = tx.budget_nodes(tenant, revision, true).await?;
    let kind_rank = |id: Uuid| {
        all_nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| match n.kind.as_str() {
                "group" => 0,
                "stage" => 1,
                _ => 2,
            })
            .unwrap_or(3)
    };
    let nodes: Vec<&Value> = inverse
        .get("nodes")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let mut live: Vec<&Value> = nodes
        .iter()
        .copied()
        .filter(|n| n.get("removed") != Some(&Value::Bool(true)))
        .collect();
    live.sort_by_key(|n| id_of(n, "id").map(kind_rank).unwrap_or(3));
    let mut dead: Vec<&Value> = nodes
        .iter()
        .copied()
        .filter(|n| n.get("removed") == Some(&Value::Bool(true)))
        .collect();
    dead.sort_by_key(|n| std::cmp::Reverse(id_of(n, "id").map(kind_rank).unwrap_or(3)));
    let set_node = |n: &Value| -> Option<(Uuid, Option<Uuid>, i32, String, bool)> {
        Some((
            id_of(n, "id")?,
            id_of(n, "parent"),
            n.get("position")?.as_i64()? as i32,
            field(n, "title")?,
            n.get("removed")?.as_bool()?,
        ))
    };
    for n in &live {
        let (id, parent, position, title, removed) = set_node(n).ok_or_else(refused)?;
        done(
            tx.budget_node_set(tenant, id, parent, position, &title, removed, actor)
                .await?,
        )?;
    }
    for i in inverse
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = id_of(i, "id").ok_or_else(refused)?;
        let node = id_of(i, "node").ok_or_else(refused)?;
        let position = i
            .get("position")
            .and_then(Value::as_i64)
            .ok_or_else(refused)? as i32;
        let description = field(i, "description").ok_or_else(refused)?;
        let q = field(i, "quantity").ok_or_else(refused)?;
        let p = field(i, "unit_price").ok_or_else(refused)?;
        let removed = i
            .get("removed")
            .and_then(Value::as_bool)
            .ok_or_else(refused)?;
        let total = rules::line_total(
            Quantity::new(dec(&q)).map_err(|_| refused())?,
            UnitPrice::new(dec(&p)).map_err(|_| refused())?,
        )
        .map_err(rule)?;
        done(
            tx.budget_item_set(
                tenant,
                id,
                node,
                position,
                &description,
                &q,
                &p,
                &total.value().fixed_text(2).map_err(|_| refused())?,
                removed,
                actor,
            )
            .await?,
        )?;
    }
    for n in &dead {
        let (id, parent, position, title, removed) = set_node(n).ok_or_else(refused)?;
        done(
            tx.budget_node_set(tenant, id, parent, position, &title, removed, actor)
                .await?,
        )?;
    }
    for c in inverse
        .get("cells")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let group = id_of(c, "group").ok_or_else(refused)?;
        let period = id_of(c, "period").ok_or_else(refused)?;
        let percent = field(c, "percent").ok_or_else(refused)?;
        done(
            tx.budget_cell_save(tenant, revision, group, period, &percent)
                .await?,
        )?;
    }
    Ok(())
}
