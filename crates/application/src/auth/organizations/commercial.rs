//! Contratação privada. A permissão de consulta de um fornecedor decorre do
//! convite para aquela cotação, e nunca do acesso ao orçamento ou às propostas dos demais.
use super::{
    access::zero,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{commercial::*, reliability::ReliabilityScope};
use canteiro_domain::{
    ActorId, CivilDate, EntityId, TenantId, UtcInstant,
    access::{AccessAction, AccessRole, AccessScope, ScopeKind},
    budgets::BudgetRevision,
    parties::{PartyInput, PartyRole},
};
use canteiro_persistence::commercial::{CommercialKind, CommercialWrite, StoredCommercialVersion};
use chrono::Datelike;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

mod instruments;
mod quotations;

fn typed<T: TryFrom<Uuid>>(value: Uuid) -> Result<T, AuthError> {
    T::try_from(value).map_err(|_| AuthError::unavailable())
}
fn decode<T: DeserializeOwned>(payload: &str) -> Result<T, AuthError> {
    serde_json::from_str(payload).map_err(|_| AuthError::unavailable())
}
fn civil(now: DateTime<Utc>) -> Result<CivilDate, AuthError> {
    let instant = instant(now)?;
    let zone = "America/Sao_Paulo"
        .parse()
        .map_err(|_| AuthError::unavailable())?;
    let local = canteiro_domain::calendar::utc_to_local(instant, zone)
        .map_err(|_| AuthError::unavailable())?;
    local
        .get(..10)
        .ok_or_else(AuthError::unavailable)?
        .parse()
        .map_err(|_| AuthError::unavailable())
}
fn instant(now: DateTime<Utc>) -> Result<UtcInstant, AuthError> {
    UtcInstant::from_datetime(now).map_err(|_| AuthError::unavailable())
}
fn require_kind(a: &RecordAccess, scope: Uuid, kind: &str) -> Result<(), AuthError> {
    if a.snapshot
        .scopes
        .iter()
        .any(|s| s.id == scope && s.kind == kind)
    {
        Ok(())
    } else {
        Err(record_denied())
    }
}
fn staff_view(a: &RecordAccess, scope: Uuid, now: DateTime<Utc>) -> bool {
    // Um vínculo de fornecedor, cliente ou suporte não dá acesso às propostas concorrentes.
    a.snapshot.commercial_rights().iter().any(|g| {
        g.scope.id == scope
            && g.user_id == a.actor.id
            && matches!(
                g.role,
                AccessRole::Manager
                    | AccessRole::Budgeter
                    | AccessRole::Approver
                    | AccessRole::Inspector
                    | AccessRole::TechnicalResponsible
                    | AccessRole::Finance
            )
            && canteiro_domain::access::authorize(
                g,
                g.source_grant_id.and_then(|parent| {
                    a.snapshot
                        .commercial_rights()
                        .iter()
                        .find(|right| right.id == parent)
                }),
                &canteiro_domain::access::PermissionRequest {
                    actor_id: a.actor.id,
                    scope: g.scope,
                    action: AccessAction::View,
                    amount: zero(),
                    at: now,
                },
            )
            .is_ok()
    }) && a.permits(scope, AccessAction::View, now)
}
fn budget_scope(a: &RecordAccess, scope: Uuid) -> AccessScope {
    AccessScope {
        tenant_id: a.tenant,
        kind: ScopeKind::Budget,
        id: scope,
    }
}
async fn active_party(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    party: EntityId,
) -> Result<PartyInput, AuthError> {
    let row = tx
        .party_get(tenant, party.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    let party: PartyInput = decode(&row.data)?;
    if !party.active {
        return Err(record_denied());
    }
    Ok(party)
}
async fn current_budget(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
) -> Result<BudgetRevision, AuthError> {
    let row = tx
        .budget_current(tenant, scope)
        .await?
        .ok_or_else(record_denied)?;
    let budget: BudgetRevision = decode(&row.payload)?;
    if budget.budget_id != scope.to_string() || i64::from(budget.revision) != row.version {
        return Err(AuthError::unavailable());
    }
    Ok(budget)
}

fn kind_and_action(change: &CommercialChange) -> (CommercialKind, &'static str) {
    use CommercialChange as C;
    match change {
        C::CreateQuote { .. } => (CommercialKind::Quote, "create_quote"),
        C::ReconfirmQuote { .. } => (CommercialKind::Quote, "reconfirm_quote"),
        C::SubmitProposal { .. } => (CommercialKind::Quote, "submit_proposal"),
        C::ProposeSupplier { .. } => (CommercialKind::Quote, "propose_supplier"),
        C::SelectSupplier => (CommercialKind::Quote, "select_supplier"),
        C::CreateContract { .. } => (CommercialKind::Contract, "create_contract"),
        C::UpdateContract { .. } => (CommercialKind::Contract, "update_contract"),
        C::BindBudget { .. } => (CommercialKind::Contract, "bind_budget"),
        C::Formalize => (CommercialKind::Contract, "formalize"),
        C::RecordPending { .. } => (CommercialKind::Contract, "record_pending"),
    }
}
fn write_permission(
    a: &RecordAccess,
    input: &CommercialCommand,
    now: DateTime<Utc>,
) -> Result<(), AuthError> {
    use CommercialChange as C;
    let scope = input.scope_id.as_uuid();
    match kind_and_action(&input.change).0 {
        CommercialKind::Quote => {
            require_kind(a, scope, "budget")?;
            let action = match input.change {
                C::SubmitProposal { .. } => return Ok(()), // convite é conferido no registro
                C::SelectSupplier => AccessAction::ApproveChange,
                _ => AccessAction::EditBudget,
            };
            if !staff_view(a, scope, now) {
                return Err(record_denied());
            }
            a.require(scope, action, now)
        }
        CommercialKind::Contract => {
            require_kind(a, scope, "contract")?;
            if input.entity_id.as_uuid() != scope {
                return Err(record_denied());
            }
            a.require(scope, AccessAction::EditContractRecord, now)
        }
    }
}

struct Mutation {
    payload: String,
    contract_number: Option<(u16, u32)>,
    budget_binding: Option<instruments::PendingBinding>,
}
impl Mutation {
    fn new<T: Serialize>(state: &T) -> Result<Self, AuthError> {
        Ok(Self {
            payload: serde_json::to_string(state).map_err(|_| AuthError::unavailable())?,
            contract_number: None,
            budget_binding: None,
        })
    }
}

impl AuthService {
    pub async fn commercial_context(&self, token: &str) -> Result<CommercialContext, AuthError> {
        self.limit("commercial-context", token, 60, 60).await?;
        let (mut tx, access) = self.record_access(token, None).await?;
        let mut out = CommercialContext {
            context: None,
            csrf: self.csrf(token),
            organization_name: String::new(),
            records: vec![],
            budget_scopes: vec![],
            contract_scopes: vec![],
            party_choices: vec![],
            work_choices: vec![],
        };
        if let Some(a) = access {
            let now = tx.now().await?;
            let mut budgets = Vec::new();
            let mut contracts = Vec::new();
            for s in &a.snapshot.scopes {
                let choice = || CommercialChoice {
                    id: s.id.to_string(),
                    label: s.name.clone(),
                };
                if !staff_view(&a, s.id, now) {
                    continue;
                }
                match s.kind.as_str() {
                    "budget" => {
                        budgets.push(s.id);
                        if a.permits(s.id, AccessAction::EditBudget, now) {
                            out.budget_scopes.push(choice());
                        }
                    }
                    "contract" => {
                        contracts.push(s.id);
                        if a.permits(s.id, AccessAction::EditContractRecord, now) {
                            out.contract_scopes.push(choice());
                        }
                    }
                    "work" => out.work_choices.push(choice()),
                    _ => {}
                }
            }
            if !out.budget_scopes.is_empty() || !out.contract_scopes.is_empty() {
                out.party_choices = tx
                    .project_choices(a.tenant, false)
                    .await?
                    .into_iter()
                    .map(|(id, label)| CommercialChoice {
                        id: id.to_string(),
                        label,
                    })
                    .collect();
            }
            for (kind, scopes) in [
                (CommercialKind::Quote, budgets),
                (CommercialKind::Contract, contracts),
            ] {
                let rows = tx
                    .commercial_list(a.tenant, kind, &scopes, None, 100)
                    .await?;
                for row in rows {
                    let kind = match kind {
                        CommercialKind::Quote => CommercialRecordKind::Quote,
                        CommercialKind::Contract => CommercialRecordKind::Contract,
                    };
                    let title = match (kind, row.contract_year, row.contract_sequence) {
                        (CommercialRecordKind::Contract, Some(year), Some(sequence)) => {
                            format!("CT-{sequence:05}/{year:04}")
                        }
                        _ => a
                            .snapshot
                            .scopes
                            .iter()
                            .find(|s| s.id == row.scope_id)
                            .map_or_else(|| "Cotação privada".into(), |s| s.name.clone()),
                    };
                    out.records.push(CommercialListing {
                        kind,
                        title,
                        scope_id: typed(row.scope_id)?,
                        id: typed(row.id)?,
                        version: Some(row.version),
                    });
                }
            }
            let invited = tx
                .commercial_invited_quotes(a.tenant, a.actor.id, 100)
                .await?;
            for (scope, entity) in invited {
                let scope_id: EntityId = typed(scope)?;
                let id: EntityId = typed(entity)?;
                out.records.retain(|r| {
                    r.kind != CommercialRecordKind::Quote || r.scope_id != scope_id || r.id != id
                });
                out.records.push(CommercialListing {
                    kind: CommercialRecordKind::Quote,
                    scope_id,
                    id,
                    title: "Solicitação de cotação".into(),
                    version: None,
                });
            }
            self.locked(&mut tx, token).await?;
            let now = tx.now().await?;
            if a.member_until.is_some_and(|until| until <= now)
                || out
                    .records
                    .iter()
                    .any(|r| r.version.is_some() && !staff_view(&a, r.scope_id.as_uuid(), now))
            {
                return Err(record_denied());
            }
            out.context = Some(a.context);
            out.organization_name = a.organization_name;
        }
        tx.commit().await?;
        Ok(out)
    }

    pub async fn commercial_execute(
        &self,
        token: &str,
        input: CommercialCommand,
    ) -> Result<CommercialReply, AuthError> {
        self.limit("commercial-write", token, 30, 60).await?;
        let key = operation_id(&input.operation_key)?;
        let why = reason(&input.reason)?;
        let fingerprint = crypto::hash(
            "commercial-command",
            &serde_json::to_string(&input).map_err(|_| AuthError::unavailable())?,
        );
        let (kind, action) = kind_and_action(&input.change);
        let scope = input.scope_id.as_uuid();
        let entity = input.entity_id.as_uuid();
        let (mut tx, access) = self.record_access(token, Some(&input.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        write_permission(&a, &input, now)?;
        let current = tx
            .commercial_current(a.tenant, kind, scope, entity, true)
            .await?;
        let submitting = matches!(input.change, CommercialChange::SubmitProposal { .. });
        if submitting {
            let quote: quotations::QuoteStored =
                decode(&current.as_ref().ok_or_else(record_denied)?.payload)?;
            quote
                .request
                .supplier_view(typed(a.actor.id)?)
                .map_err(|_| record_denied())?;
        }
        if let Some(saved) = tx.commercial_operation(a.tenant, kind, scope, key).await? {
            if saved.id != entity
                || saved.actor_id != a.actor.id
                || saved.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(CommercialReply {
                version: if submitting {
                    input.expected_version.ok_or_else(record_conflict)?
                } else {
                    saved.version
                },
                repeated: true,
            });
        }
        let actual = current.as_ref().map(|row| row.version);
        if !submitting && input.expected_version != actual {
            return Err(record_conflict());
        }
        let change = match kind {
            CommercialKind::Quote => {
                quotations::mutate(&mut tx, &a, &input, current.as_ref(), now, key).await?
            }
            CommercialKind::Contract => {
                instruments::mutate(&mut tx, &a, &input, current.as_ref(), now).await?
            }
        };
        self.locked(&mut tx, token).await?;
        let final_now = tx.now().await?;
        if a.member_until.is_some_and(|until| until <= final_now) {
            return Err(record_denied());
        }
        write_permission(&a, &input, final_now)?;
        let row = tx
            .commercial_write(&CommercialWrite {
                tenant: a.tenant,
                kind,
                scope,
                id: entity,
                expected: actual,
                actor: a.actor.id,
                operation_key: key,
                fingerprint: &fingerprint,
                reason: why,
                action,
                payload: &change.payload,
                contract_number: change.contract_number,
            })
            .await?
            .ok_or_else(record_conflict)?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            action,
            Some(entity),
            &format!("versão {}", row.version),
        )
        .await?;
        if let Some(binding) = change.budget_binding {
            binding
                .save(&mut tx, a.tenant, scope, entity, row.version)
                .await?;
        }
        tx.commit().await?;
        Ok(CommercialReply {
            version: if submitting {
                input.expected_version.ok_or_else(record_conflict)?
            } else {
                row.version
            },
            repeated: false,
        })
    }
}
