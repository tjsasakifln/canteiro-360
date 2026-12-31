//! #50. Rescisão, vencimento, cancelamento e restabelecimento documentados.
use super::{
    access::zero,
    authorized_requests::{entity, stored_money},
    contract_start::today,
    finance,
    formal_amendments::amended_contract,
    measurement_review::evidence::verified_document,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{contract_closure::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    contract_closure::{ClosureBalances, ClosureKind, ClosureRecord, ClosureSituation},
    contracts::{Contract, InstrumentState},
    finance::{add, sub},
};
use canteiro_persistence::{
    commercial::CommercialKind,
    contract_closure::{ClosureWrite, StoredClosure},
    measurement_review::ReviewScope,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Instrument {
    contract: Contract,
}

fn civil(day: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(day).map_err(|_| AuthError::unavailable())
}
fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn may_close(a: &RecordAccess, contract: Uuid, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.permits(contract, AccessAction::View, now)
        && a.permits(contract, AccessAction::EditContractRecord, now)
}
/// Documentos do próprio contrato, sem depender de uma obra vinculada.
fn documents_scope(tenant: Uuid, contract: Uuid) -> ReviewScope {
    ReviewScope {
        tenant,
        contract,
        work: contract,
    }
}

async fn contract(tx: &mut AuthTransaction, tenant: Uuid, id: Uuid) -> Result<Contract, AuthError> {
    let row = tx
        .commercial_current(tenant, CommercialKind::Contract, id, id, false)
        .await?
        .ok_or_else(record_denied)?;
    let current = serde_json::from_str::<Instrument>(&row.payload)
        .map_err(|_| AuthError::unavailable())?
        .contract;
    if current.instrument_state() == InstrumentState::Formalized {
        amended_contract(tx, current).await
    } else {
        Ok(current)
    }
}

async fn situation(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    current: &Contract,
    today: CivilDate,
) -> Result<ClosureSituation, AuthError> {
    let id = current.id().as_uuid();
    Ok(ClosureSituation {
        formalized: current.instrument_state() == InstrumentState::Formalized,
        starts_on: tx
            .contract_start_order(tenant, id)
            .await?
            .map(|o| civil(o.starts_on))
            .transpose()?,
        valid_until: current.draft().dates.valid_to,
        last_activity: tx
            .contract_last_activity(tenant, id)
            .await?
            .map(civil)
            .transpose()?,
        completed: tx.measurement_final_contract_complete(tenant, id).await?,
        closed_on: tx
            .contract_closed_on(tenant, id)
            .await?
            .map(civil)
            .transpose()?,
        today,
    })
}

async fn balances(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    current: &Contract,
) -> Result<ClosureBalances, AuthError> {
    let id = current.id().as_uuid();
    finance::sync_releases(tx, tenant, actor, &[id]).await?;
    let contracted = current.draft().declared_value;
    let (mut measured, mut to_invoice, mut open_titles) = (zero(), zero(), zero());
    let (mut advances, mut credits) = (zero(), zero());
    for row in tx.measured_totals(tenant, &[id]).await? {
        measured = add(measured, stored_money(&row.base_amount)?).map_err(failure)?;
    }
    // A manutenção é executada fora da medição comum e reduz o mesmo saldo.
    let consumed = stored_money(&tx.maintenance_consumed(tenant, id).await?)?;
    let unexecuted = sub(sub(contracted, measured).map_err(failure)?, consumed).map_err(failure)?;
    for (_, _, _, amount) in tx.maintenance_measured(tenant, &[id]).await? {
        measured = add(measured, stored_money(&amount)?).map_err(failure)?;
    }
    for origin in tx.financial_origins(tenant, &[id]).await? {
        to_invoice = add(to_invoice, stored_money(&origin.open)?).map_err(failure)?;
    }
    for title in tx
        .financial_titles(tenant, &[id])
        .await?
        .iter()
        .filter(|t| t.active)
    {
        let left =
            sub(stored_money(&title.net)?, stored_money(&title.settled)?).map_err(failure)?;
        open_titles = add(open_titles, left).map_err(failure)?;
    }
    for credit in tx.financial_credits(tenant, &[id]).await? {
        let total = if credit.kind == "advance" {
            &mut advances
        } else {
            &mut credits
        };
        *total = add(*total, stored_money(&credit.open)?).map_err(failure)?;
    }
    Ok(ClosureBalances {
        contracted,
        measured,
        unexecuted,
        to_invoice,
        open_titles,
        retained: stored_money(&tx.retention_open(tenant, id).await?)?,
        advances,
        credits,
    })
}

fn view(row: StoredClosure) -> Result<ClosureView, AuthError> {
    Ok(ClosureView {
        version: row.version,
        kind: ClosureKind::parse(&row.kind).ok_or_else(AuthError::unavailable)?,
        effective_on: civil(row.effective_on)?,
        reason: row.reason,
        record: serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?,
        recorded_at: row.recorded_at.to_rfc3339(),
    })
}

impl AuthService {
    pub async fn closure_execute(
        &self,
        token: &str,
        command: ClosureCommand,
    ) -> Result<ClosureReceipt, AuthError> {
        self.limit("contract-closure", token, 20, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash(
            "contract-closure-v1",
            &serde_json::to_string(&command).map_err(|_| AuthError::unavailable())?,
        );
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let id = command.contract.as_uuid();
        if !may_close(&a, id, tx.now().await?) {
            return Err(record_denied());
        }
        // Os atos em curso neste contrato terminam antes, e os próximos esperam.
        tx.contract_closure_lock(a.tenant, id).await?;
        let rows = tx.contract_closures(a.tenant, id).await?;
        if let Some(row) = rows.iter().find(|r| r.operation_key == operation) {
            if row.actor_id != a.actor.id || row.fingerprint != fingerprint {
                return Err(repeated_conflict());
            }
            let receipt = ClosureReceipt {
                id: entity(row.id)?,
                repeated: true,
            };
            tx.commit().await?;
            return Ok(receipt);
        }
        let version = rows.last().map_or(0, |r| r.version);
        if version != command.expected_version {
            return Err(record_conflict());
        }
        let current = contract(&mut tx, a.tenant, id).await?;
        let day = today(tx.now().await?)?;
        situation(&mut tx, a.tenant, &current, day)
            .await?
            .check(
                command.kind,
                command.form,
                command.effective_on,
                command.document.is_some(),
            )
            .map_err(failure)?;
        let document = match command.document {
            Some(reference) => Some(verified_document(
                tx.measurement_review_document(
                    documents_scope(a.tenant, id),
                    reference.id.as_uuid(),
                    reference.version.get(),
                )
                .await?
                .ok_or_else(|| {
                    invalid("Selecione um PDF guardado neste contrato, na revisão correta.")
                })?,
            )?),
            None => None,
        };
        let record = ClosureRecord {
            form: command.form,
            document,
            balances: balances(&mut tx, a.tenant, a.actor.id, &current).await?,
        };
        let payload = serde_json::to_string(&record).map_err(|_| AuthError::unavailable())?;
        self.locked(&mut tx, token).await?;
        if !may_close(&a, id, tx.now().await?) {
            return Err(record_denied());
        }
        let saved = Uuid::new_v4();
        tx.contract_closure_insert(&ClosureWrite {
            tenant: a.tenant,
            contract: id,
            version: version + 1,
            id: saved,
            kind: command.kind.key(),
            form: command.form.map(|f| f.key()),
            effective_on: command.effective_on.as_naive_date(),
            document: record.document.as_ref().map(|d| {
                (
                    d.reference.id.as_uuid(),
                    d.reference.version.get(),
                    d.sha256.as_str(),
                )
            }),
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
            reason: why,
            payload: &payload,
        })
        .await?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "contrato_encerramento",
            Some(id),
            &format!(
                "{} em {}. Saldo não executado de {}. Títulos e retenções mantidos.",
                command.kind.label(),
                command.effective_on,
                record.balances.unexecuted
            ),
        )
        .await?;
        tx.commit().await?;
        Ok(ClosureReceipt {
            id: entity(saved)?,
            repeated: false,
        })
    }

    pub async fn closure_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<ClosurePage, AuthError> {
        self.limit("contract-closure-page", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = ClosurePage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            contracts: vec![],
            detail: None,
        };
        let Some(a) = access else {
            if selected.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        page.contracts = contract_choices(&mut tx, &a).await?;
        if let Some(contract) = selected {
            let label = page
                .contracts
                .iter()
                .find(|c| c.0 == contract)
                .map(|c| c.1.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(detail(&mut tx, &a, contract, label).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

/// Contratos que a pessoa consulta, com número e objeto.
pub(super) async fn contract_choices(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
) -> Result<Vec<(EntityId, String)>, AuthError> {
    let now = tx.now().await?;
    let scopes = a
        .snapshot
        .scopes
        .iter()
        .filter(|s| s.kind == "contract" && a.permits(s.id, AccessAction::View, now))
        .map(|s| s.id)
        .collect::<Vec<_>>();
    tx.contract_choices(a.tenant, &scopes)
        .await?
        .into_iter()
        .map(|(id, label)| Ok((entity(id)?, label)))
        .collect()
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    label: String,
) -> Result<ClosureDetail, AuthError> {
    let scope = id.as_uuid();
    let now = tx.now().await?;
    let current = contract(tx, a.tenant, scope).await?;
    let situation = situation(tx, a.tenant, &current, today(now)?).await?;
    let may_close = may_close(a, scope, now);
    let sees_finance = finance::may_read(a, scope, now);
    let rows = tx.contract_closures(a.tenant, scope).await?;
    let mut history = rows.into_iter().map(view).collect::<Result<Vec<_>, _>>()?;
    let balances = if sees_finance {
        Some(balances(tx, a.tenant, a.actor.id, &current).await?)
    } else {
        // Sem papel financeiro, nem o retrato do ato expõe valores.
        for item in &mut history {
            item.record.balances = blank();
        }
        None
    };
    let documents = if may_close {
        tx.measurement_review_documents(documents_scope(a.tenant, scope))
            .await?
            .into_iter()
            .map(verified_document)
            .collect::<Result<_, _>>()?
    } else {
        vec![]
    };
    Ok(ClosureDetail {
        contract: id,
        label,
        version: history.last().map_or(0, |h| h.version),
        available: situation.available(),
        situation,
        balances,
        history,
        documents,
        may_close,
        pending: if sees_finance {
            tx.contract_pending_commitments(a.tenant, scope).await?
        } else {
            0
        },
    })
}

fn blank() -> ClosureBalances {
    ClosureBalances {
        contracted: zero(),
        measured: zero(),
        unexecuted: zero(),
        to_invoice: zero(),
        open_titles: zero(),
        retained: zero(),
        advances: zero(),
        credits: zero(),
    }
}
