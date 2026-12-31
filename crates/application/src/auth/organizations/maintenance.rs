//! #51 a #54. Acordos, pedidos, ordens, execução e medição da manutenção.
//! O papel no ativo vem de vínculo com prazo, além da consulta concedida.
mod agreements;
mod trail;

use super::{
    authorized_requests::{self, Proposal, entity, stored_money},
    contract_start::today,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{
    authorized_requests::{RequestKind as FinancialRequest, RequestMemory},
    maintenance::*,
};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    decimal::Money,
    finance::{DirectCommitment, WorkShare, add},
    maintenance::*,
};
use canteiro_persistence::{
    maintenance::{
        LinkWrite, MaintenanceOperation, MeasurementWrite, OrderWrite, ReportWrite, RequestWrite,
        StoredOrder,
    },
    notifications::NewNotice,
};
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn read<T: DeserializeOwned>(raw: &str) -> Result<T, AuthError> {
    serde_json::from_str(raw).map_err(|_| AuthError::unavailable())
}
fn read_all<T: DeserializeOwned>(rows: Vec<String>) -> Result<Vec<T>, AuthError> {
    rows.iter().map(|row| read(row)).collect()
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn civil(day: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(day).map_err(|_| AuthError::unavailable())
}

/// Tentativa repetida com o mesmo conteúdo devolve o registro já criado.
async fn repeated(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    operation: Uuid,
    fingerprint: &[u8],
) -> Result<Option<Uuid>, AuthError> {
    let Some((actor, print, id)) = tx.maintenance_operation(a.tenant, operation).await? else {
        return Ok(None);
    };
    if actor != a.actor.id || print != fingerprint {
        return Err(repeated_conflict());
    }
    Ok(Some(id))
}

/// Quem a pessoa é neste ativo, conferido na transação do ato.
struct Standing {
    roles: Vec<MaintenanceRole>,
    manages: bool,
}

impl Standing {
    async fn load(
        tx: &mut AuthTransaction,
        a: &RecordAccess,
        work: Uuid,
    ) -> Result<Self, AuthError> {
        let now = tx.now().await?;
        a.require(work, AccessAction::View, now)?;
        let roles = tx
            .maintenance_roles(a.tenant, work, a.actor.id)
            .await?
            .iter()
            .map(|r| MaintenanceRole::parse(r).ok_or_else(AuthError::unavailable))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            roles,
            manages: a.permits(work, AccessAction::ManagePortfolio, now),
        })
    }
    fn is(&self, role: MaintenanceRole) -> bool {
        self.roles.contains(&role)
    }
}

fn needs(change: &MaintenanceChange) -> &'static [MaintenanceRole] {
    use MaintenanceRole::{Coordinator, Executor, Inspector, Requester};
    match change {
        MaintenanceChange::Link { .. } | MaintenanceChange::EndLink { .. } => &[],
        MaintenanceChange::SaveRequest { .. } => &[Requester],
        MaintenanceChange::MoveRequest { to, .. } => match to {
            RequestState::Approved | RequestState::Cancelled => &[Coordinator],
            _ => &[Requester],
        },
        MaintenanceChange::SaveOrder { .. } | MaintenanceChange::Measure { .. } => &[Inspector],
        MaintenanceChange::MoveOrder { to, .. } => match to {
            OrderState::Submitted | OrderState::Concluded => &[Inspector],
            _ => &[Coordinator],
        },
        MaintenanceChange::Report { .. } => &[Executor, Inspector],
        MaintenanceChange::Decide { .. } => &[Inspector],
        MaintenanceChange::MoveMeasurement { to, .. } => match to {
            MeasurementState::Divergent | MeasurementState::Validated => &[Executor],
            _ => &[Inspector],
        },
        MaintenanceChange::Bill { .. } | MaintenanceChange::ReturnBilling { .. } => &[],
    }
}

fn check_role(
    a: &RecordAccess,
    who: &Standing,
    change: &MaintenanceChange,
) -> Result<(), AuthError> {
    let wanted = needs(change);
    let decisive = matches!(
        change,
        MaintenanceChange::Link { .. }
            | MaintenanceChange::EndLink { .. }
            | MaintenanceChange::Bill { .. }
            | MaintenanceChange::ReturnBilling { .. }
            | MaintenanceChange::Decide { .. }
            | MaintenanceChange::MoveOrder {
                to: OrderState::Issued | OrderState::Cancelled | OrderState::Concluded,
                ..
            }
    );
    if decisive {
        require_mfa(&a.actor)?;
    }
    let allowed = match change {
        MaintenanceChange::Link { .. } | MaintenanceChange::EndLink { .. } => who.manages,
        // A permissão financeira é conferida no contrato da medição.
        MaintenanceChange::Bill { .. } | MaintenanceChange::ReturnBilling { .. } => true,
        _ => wanted.iter().any(|r| who.is(*r)),
    };
    if allowed {
        Ok(())
    } else {
        Err(record_denied())
    }
}

struct Outcome {
    id: Uuid,
    note: String,
    /// Pedido a abrir pelo aviso, papel avisado e prazo.
    notify: Vec<(Uuid, MaintenanceRole, Option<CivilDate>)>,
    /// Fornecedora do lote, para não avisar a executora de outra.
    supplier: Option<Uuid>,
}

impl AuthService {
    pub async fn maintenance_execute(
        &self,
        token: &str,
        command: MaintenanceCommand,
    ) -> Result<MaintenanceReceipt, AuthError> {
        self.limit("maintenance", token, 60, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("maintenance-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let work = command.work.as_uuid();
        let who = Standing::load(&mut tx, &a, work).await?;
        check_role(&a, &who, &command.change)?;
        if let Some(id) = repeated(&mut tx, &a, operation, &fingerprint).await? {
            tx.commit().await?;
            return Ok(MaintenanceReceipt {
                id: entity(id)?,
                repeated: true,
            });
        }
        let op = MaintenanceOperation {
            tenant: a.tenant,
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
            reason: why,
        };
        let done = record(&mut tx, &a, work, &command.change, &op).await?;
        self.locked(&mut tx, token).await?;
        let who = Standing::load(&mut tx, &a, work).await?;
        check_role(&a, &who, &command.change)?;
        for (request, role, due) in done.notify {
            for person in tx.maintenance_people(a.tenant, work, role.key()).await? {
                if person == a.actor.id {
                    continue;
                }
                if role == MaintenanceRole::Executor
                    && let Some(supplier) = done.supplier
                    && !tx
                        .maintenance_represents(a.tenant, work, person)
                        .await?
                        .contains(&supplier)
                {
                    continue;
                }
                tx.user_notice_send(&NewNotice {
                    tenant: a.tenant,
                    recipient: person,
                    event: Uuid::new_v4(),
                    kind: "maintenance",
                    scope: work,
                    target: request,
                    due: due.map(CivilDate::as_naive_date),
                    essential: true,
                })
                .await?;
            }
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "manutencao_registrada",
            Some(done.id),
            &done.note,
        )
        .await?;
        tx.commit().await?;
        Ok(MaintenanceReceipt {
            id: entity(done.id)?,
            repeated: false,
        })
    }
}

async fn request_at(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    work: Uuid,
    target: Target,
) -> Result<RequestView, AuthError> {
    let (owner, row) = tx
        .maintenance_request(a.tenant, target.id.as_uuid())
        .await?
        .ok_or_else(record_denied)?;
    if owner != work {
        return Err(record_denied());
    }
    let view: RequestView = read(&row)?;
    if view.version != target.expected_version {
        return Err(record_conflict());
    }
    Ok(view)
}

async fn order_at(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    work: Uuid,
    id: EntityId,
    expected: Option<i64>,
) -> Result<(StoredOrder, OrderView), AuthError> {
    let missing = || record_denied();
    let (first, _) = tx
        .maintenance_order(a.tenant, id.as_uuid())
        .await?
        .ok_or_else(missing)?;
    if first.work_id != work {
        return Err(record_denied());
    }
    // O saldo só é lido depois do bloqueio que serializa as reservas do contrato.
    tx.maintenance_lock(a.tenant, first.contract_id).await?;
    let (row, view) = tx
        .maintenance_order(a.tenant, id.as_uuid())
        .await?
        .ok_or_else(missing)?;
    if expected.is_some_and(|v| v != row.version) {
        return Err(record_conflict());
    }
    Ok((row, read(&view)?))
}

async fn lot(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    id: Uuid,
) -> Result<LotView, AuthError> {
    read_all::<LotView>(tx.maintenance_lots(tenant, contract).await?)?
        .into_iter()
        .find(|l| l.id.as_uuid() == id)
        .ok_or_else(record_denied)
}

#[allow(clippy::too_many_lines)]
async fn record(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    work: Uuid,
    change: &MaintenanceChange,
    op: &MaintenanceOperation<'_>,
) -> Result<Outcome, AuthError> {
    let day = today(tx.now().await?)?;
    let quiet = |id, note: String| Outcome {
        id,
        note,
        notify: vec![],
        supplier: None,
    };
    Ok(match change {
        MaintenanceChange::Link {
            user,
            role,
            starts_on,
            ends_on,
            approval_limit,
            supplier,
        } => {
            let person = user.as_uuid();
            if ends_on.is_some_and(|end| end < *starts_on)
                || (*role == MaintenanceRole::Coordinator)
                    != approval_limit.is_some_and(|v| !v.value().is_zero())
            {
                return Err(invalid(
                    "Confira o período. A coordenação exige alçada em reais; os outros papéis não usam alçada.",
                ));
            }
            if (*role == MaintenanceRole::Executor) != supplier.is_some() {
                return Err(invalid(
                    "Informe a fornecedora que a executora representa. Os outros papéis não usam fornecedora.",
                ));
            }
            if let Some(supplier) = supplier
                && !tx
                    .party_names(a.tenant)
                    .await?
                    .iter()
                    .any(|p| p.0 == supplier.as_uuid())
            {
                return Err(invalid("Selecione uma fornecedora do cadastro."));
            }
            let now = tx.now().await?;
            if !a
                .snapshot
                .permits(person, work, AccessAction::View, super::access::zero(), now)
            {
                return Err(invalid(
                    "Conceda antes a consulta desta obra à pessoa, em Permissões. O vínculo de manutenção não amplia o acesso.",
                ));
            }
            let id = Uuid::new_v4();
            tx.maintenance_link_insert(
                &LinkWrite {
                    id,
                    work,
                    user: person,
                    role: role.key(),
                    starts_on: starts_on.as_naive_date(),
                    ends_on: ends_on.map(CivilDate::as_naive_date),
                    approval_limit: approval_limit.map(|v| v.to_string()),
                    supplier: supplier.map(EntityId::as_uuid),
                },
                op,
            )
            .await?;
            quiet(
                id,
                format!("Vínculo de {} a partir de {starts_on}.", role.label()),
            )
        }
        MaintenanceChange::EndLink { link, on } => {
            if *on > day {
                return Err(invalid("Informe a data efetiva do término, até hoje."));
            }
            if !tx
                .maintenance_link_end(work, link.as_uuid(), on.as_naive_date(), op)
                .await?
            {
                return Err(record_conflict());
            }
            quiet(link.as_uuid(), format!("Vínculo encerrado em {on}."))
        }
        MaintenanceChange::SaveRequest { request, input } => {
            input.validate(day).map_err(failure)?;
            let next = tx.maintenance_next_request(a.tenant, work).await?;
            let (id, version, sequence) = match request {
                Some(target) => {
                    let current = request_at(tx, a, work, *target).await?;
                    if current.author.as_uuid() != a.actor.id {
                        return Err(record_denied());
                    }
                    if current.state != RequestState::Draft {
                        return Err(invalid(
                            "O pedido encaminhado não muda. Registre outro pedido se a necessidade for diferente.",
                        ));
                    }
                    (target.id.as_uuid(), current.version + 1, current.sequence)
                }
                None => (Uuid::new_v4(), 1, next),
            };
            write_request(
                tx,
                work,
                id,
                (version, sequence),
                RequestState::Draft,
                a.actor.id,
                input,
                op,
            )
            .await?;
            quiet(id, format!("Rascunho do pedido {sequence} salvo."))
        }
        MaintenanceChange::MoveRequest { request, to } => {
            tx.maintenance_next_request(a.tenant, work).await?;
            let current = request_at(tx, a, work, *request).await?;
            let input = RequestInput {
                kind: current.kind,
                priority: current.priority,
                observed_on: current.observed_on,
                description: current.description.clone(),
                photos: current.photos.clone(),
            };
            let allowed = matches!(
                (current.state, to),
                (
                    RequestState::Draft,
                    RequestState::Forwarded | RequestState::Discarded
                ) | (
                    RequestState::Forwarded,
                    RequestState::Approved | RequestState::Cancelled
                ) | (RequestState::Approved, RequestState::Cancelled)
            );
            if !allowed {
                return Err(invalid(format!(
                    "O pedido está em \"{}\" e não aceita esta ação.",
                    current.state.label()
                )));
            }
            if *to == RequestState::Approved && current.author.as_uuid() == a.actor.id {
                return Err(invalid(
                    "Quem fez o pedido não o aprova. Peça a análise a outra pessoa da coordenação.",
                ));
            }
            if *to == RequestState::Forwarded {
                input.ready().map_err(failure)?;
            }
            let id = request.id.as_uuid();
            write_request(
                tx,
                work,
                id,
                (current.version + 1, current.sequence),
                *to,
                current.author.as_uuid(),
                &input,
                op,
            )
            .await?;
            let notify = match to {
                RequestState::Forwarded => vec![(id, MaintenanceRole::Coordinator, None)],
                RequestState::Approved => vec![(id, MaintenanceRole::Inspector, None)],
                RequestState::Cancelled => vec![(id, MaintenanceRole::Requester, None)],
                _ => vec![],
            };
            Outcome {
                id,
                note: format!(
                    "Pedido {}: {}. Nenhum serviço foi autorizado por este ato.",
                    current.sequence,
                    to.label()
                ),
                notify,
                supplier: None,
            }
        }
        MaintenanceChange::SaveOrder {
            request,
            order,
            lot: chosen,
            due_on,
            items,
        } => {
            validate_quantities(items, 500).map_err(|_| failure(MaintenanceError::Items))?;
            if *due_on < day {
                return Err(invalid("O prazo da ordem precisa ser de hoje em diante."));
            }
            let (owner, row) = tx
                .maintenance_request(a.tenant, request.as_uuid())
                .await?
                .ok_or_else(record_denied)?;
            let demand: RequestView = read(&row)?;
            if owner != work {
                return Err(record_denied());
            }
            if demand.state != RequestState::Approved {
                return Err(invalid(
                    "A coordenação precisa aprovar a demanda antes da elaboração da ordem.",
                ));
            }
            let contract = tx
                .maintenance_work_lots(a.tenant, work)
                .await?
                .into_iter()
                .find(|l| l.0 == chosen.as_uuid())
                .map(|l| l.1)
                .ok_or_else(|| {
                    invalid("Escolha um lote liberado, em contrato vinculado a este ativo.")
                })?;
            tx.maintenance_lock(a.tenant, contract).await?;
            let (id, version, authorized) = match order {
                Some(target) => {
                    let (row, view) =
                        order_at(tx, a, work, target.id, Some(target.expected_version)).await?;
                    if row.request_id != request.as_uuid() || row.lot_id != chosen.as_uuid() {
                        return Err(invalid(
                            "A revisão conserva o pedido e o lote. Para usar outro lote, cancele a ordem.",
                        ));
                    }
                    if !matches!(
                        view.state,
                        OrderState::Preparing | OrderState::Returned | OrderState::Issued
                    ) {
                        return Err(invalid(format!(
                            "A ordem está em \"{}\" e não aceita revisão.",
                            view.state.label()
                        )));
                    }
                    (target.id.as_uuid(), row.version + 1, row.authorized)
                }
                None => (Uuid::new_v4(), 1, None),
            };
            let lines = priced(tx, a.tenant, id, chosen.as_uuid(), authorized, items).await?;
            tx.maintenance_order_items_insert(id, version, chosen.as_uuid(), &lines.0, op)
                .await?;
            write_order(
                tx,
                &OrderWrite {
                    work,
                    request: request.as_uuid(),
                    contract,
                    lot: chosen.as_uuid(),
                    order: id,
                    version,
                    state: OrderState::Preparing.key(),
                    content: version,
                    authorized,
                    total: &lines.1.to_string(),
                    due_on: due_on.as_naive_date(),
                    author: a.actor.id,
                },
                op,
            )
            .await?;
            quiet(
                id,
                format!(
                    "Ordem elaborada com total de {}. Sem reserva até o envio.",
                    lines.1
                ),
            )
        }
        MaintenanceChange::MoveOrder { order, to } => {
            let (row, view) = order_at(tx, a, work, order.id, Some(order.expected_version)).await?;
            let allowed = matches!(
                (view.state, to),
                (
                    OrderState::Preparing,
                    OrderState::Submitted | OrderState::Cancelled
                ) | (
                    OrderState::Submitted,
                    OrderState::Issued | OrderState::Returned | OrderState::Cancelled
                ) | (OrderState::Returned, OrderState::Cancelled)
                    | (
                        OrderState::Issued,
                        OrderState::Cancelled | OrderState::Concluded
                    )
            );
            if !allowed {
                return Err(invalid(format!(
                    "A ordem está em \"{}\" e não aceita esta ação.",
                    view.state.label()
                )));
            }
            if *to == OrderState::Issued && view.author.as_uuid() == a.actor.id {
                return Err(invalid(
                    "Quem elaborou a ordem não a autoriza. Peça a decisão a outra pessoa da coordenação.",
                ));
            }
            let balance = lot(tx, a.tenant, row.contract_id, row.lot_id)
                .await?
                .balance;
            if *to == OrderState::Submitted {
                let wanted = stored_money(&row.total)?;
                // A revisão compara com o que a ordem já reserva, sem somar os dois.
                let open = Money::max(
                    canteiro_domain::finance::sub(wanted, view.consumed).map_err(failure)?,
                    view.reserved,
                );
                balance.revise(view.reserved, open).map_err(failure)?;
            }
            write_order(
                tx,
                &OrderWrite {
                    work,
                    request: row.request_id,
                    contract: row.contract_id,
                    lot: row.lot_id,
                    order: order.id.as_uuid(),
                    version: row.version + 1,
                    state: to.key(),
                    content: row.content,
                    authorized: if *to == OrderState::Issued {
                        Some(row.content)
                    } else {
                        row.authorized
                    },
                    total: &row.total,
                    due_on: row.due_on,
                    author: row.author_id,
                },
                op,
            )
            .await?;
            let due = Some(civil(row.due_on)?);
            let to_role = match to {
                OrderState::Submitted => Some((MaintenanceRole::Coordinator, None)),
                OrderState::Returned => Some((MaintenanceRole::Inspector, None)),
                OrderState::Issued => Some((MaintenanceRole::Executor, due)),
                OrderState::Cancelled if row.authorized.is_some() => {
                    Some((MaintenanceRole::Executor, None))
                }
                _ => None,
            };
            Outcome {
                id: order.id.as_uuid(),
                note: format!(
                    "Ordem de {}: {}. Executado reconhecido de {}.",
                    row.total,
                    to.label(),
                    view.consumed
                ),
                notify: to_role
                    .map(|(role, due)| (row.request_id, role, due))
                    .into_iter()
                    .collect(),
                supplier: Some(tx.maintenance_lot_supplier(a.tenant, row.lot_id).await?),
            }
        }
        MaintenanceChange::Report {
            order,
            performed_on,
            items,
            evidence,
        } => {
            validate_quantities(items, 500).map_err(|_| failure(MaintenanceError::Items))?;
            if evidence.is_empty() || evidence.len() > 20 {
                return Err(invalid(
                    "Anexe de uma a 20 evidências da execução guardadas neste ativo.",
                ));
            }
            let (row, _) = order_at(tx, a, work, *order, None).await?;
            let content = row
                .authorized
                .ok_or_else(|| invalid("A execução exige uma ordem autorizada e ainda aberta."))?;
            let id = Uuid::new_v4();
            let lines = items
                .iter()
                .map(|i| (i.code.clone(), i.quantity.to_string()))
                .collect::<Vec<_>>();
            tx.maintenance_report_insert(
                &ReportWrite {
                    work,
                    contract: row.contract_id,
                    order: order.as_uuid(),
                    id,
                    content,
                    performed_on: performed_on.as_naive_date(),
                    photos: &json(evidence)?,
                },
                &lines,
                op,
            )
            .await?;
            Outcome {
                id,
                note: format!(
                    "Execução informada em {performed_on}. O saldo continua reservado até a confirmação técnica."
                ),
                notify: vec![(row.request_id, MaintenanceRole::Inspector, None)],
                supplier: None,
            }
        }
        MaintenanceChange::Decide {
            report,
            expected_version,
            outcome,
        } => {
            let id = report.as_uuid();
            let stored = tx
                .maintenance_report(a.tenant, id)
                .await?
                .filter(|r| r.0 == work)
                .ok_or_else(record_denied)?;
            tx.maintenance_lock(a.tenant, stored.1).await?;
            let stored = tx
                .maintenance_report(a.tenant, id)
                .await?
                .ok_or_else(record_denied)?;
            if stored.3 != *expected_version {
                return Err(record_conflict());
            }
            if *outcome == ReportOutcome::Pending {
                return Err(invalid(
                    "Escolha confirmar, apontar divergência ou recusar.",
                ));
            }
            tx.maintenance_decision_insert(id, stored.3 + 1, outcome.key(), op)
                .await?;
            let amount = tx
                .maintenance_report(a.tenant, id)
                .await?
                .ok_or_else(record_denied)?
                .4;
            quiet(
                id,
                format!(
                    "Execução: {}. Valor transferido da reserva para o consumo: {amount}.",
                    outcome.label()
                ),
            )
        }
        MaintenanceChange::Measure { reports } => {
            let ids = reports.iter().map(|r| r.as_uuid()).collect::<BTreeSet<_>>();
            if ids.is_empty() || ids.len() > 200 || ids.len() != reports.len() {
                return Err(invalid(
                    "Selecione de uma a 200 execuções confirmadas, sem repetir.",
                ));
            }
            let mut place = None;
            let mut amount = super::access::zero();
            for id in &ids {
                let r = tx
                    .maintenance_report(a.tenant, *id)
                    .await?
                    .filter(|r| r.0 == work)
                    .ok_or_else(record_denied)?;
                if *place.get_or_insert((r.1, r.2)) != (r.1, r.2) {
                    return Err(invalid(
                        "Cada medição reúne execuções de um só lote. Meça os outros lotes em separado.",
                    ));
                }
                amount = add(amount, stored_money(&r.4)?).map_err(failure)?;
            }
            let (contract, lot) = place.ok_or_else(AuthError::unavailable)?;
            if amount.value().is_zero() {
                return Err(invalid(
                    "As execuções selecionadas ainda não têm valor confirmado para medir.",
                ));
            }
            tx.maintenance_lock(a.tenant, contract).await?;
            let sequence = tx.maintenance_next_measurement(a.tenant, contract).await?;
            let id = Uuid::new_v4();
            tx.maintenance_measurement_insert(
                &MeasurementWrite {
                    contract,
                    lot,
                    work,
                    measurement: id,
                    version: 1,
                    sequence,
                    state: MeasurementState::Conference.key(),
                    amount: &amount.to_string(),
                    billing: None,
                },
                &ids.into_iter().collect::<Vec<_>>(),
                op,
            )
            .await?;
            quiet(
                id,
                format!("Medição de manutenção {sequence} no valor de {amount}, em conferência."),
            )
        }
        MaintenanceChange::MoveMeasurement { measurement, to } => {
            let row = measurement_at(tx, a, work, *measurement).await?;
            let state = MeasurementState::parse(&row.state).ok_or_else(AuthError::unavailable)?;
            let allowed = matches!(
                (state, to),
                (
                    MeasurementState::Conference,
                    MeasurementState::Divergent
                        | MeasurementState::Validated
                        | MeasurementState::Cancelled
                ) | (
                    MeasurementState::Divergent,
                    MeasurementState::Conference | MeasurementState::Cancelled
                ) | (MeasurementState::Validated, MeasurementState::Cancelled)
            );
            if !allowed {
                return Err(invalid(format!(
                    "A medição está em \"{}\" e não aceita esta ação.",
                    state.label()
                )));
            }
            write_measurement(tx, measurement.id.as_uuid(), &row, *to, None, op).await?;
            quiet(
                measurement.id.as_uuid(),
                format!("Medição de manutenção {}: {}.", row.sequence, to.label()),
            )
        }
        MaintenanceChange::ReturnBilling { measurement } => {
            let row = measurement_at(tx, a, work, *measurement).await?;
            let now = tx.now().await?;
            a.require(row.contract_id, AccessAction::RecordPayment, now)?;
            if !row.returnable {
                return Err(invalid(
                    "A medição só volta depois que a cobrança é recusada ou retirada em Decisões.",
                ));
            }
            write_measurement(
                tx,
                measurement.id.as_uuid(),
                &row,
                MeasurementState::Validated,
                None,
                op,
            )
            .await?;
            quiet(
                measurement.id.as_uuid(),
                format!(
                    "Medição de manutenção {} recuperada após recusa da cobrança.",
                    row.sequence
                ),
            )
        }
        MaintenanceChange::Bill {
            measurement,
            cost_centre,
        } => {
            let row = measurement_at(tx, a, work, *measurement).await?;
            let now = tx.now().await?;
            a.require(row.contract_id, AccessAction::RecordPayment, now)?;
            if row.state != MeasurementState::Validated.key() {
                return Err(invalid(
                    "Só uma medição validada pela executora segue para o financeiro.",
                ));
            }
            let amount = stored_money(&row.amount)?;
            let commitment = DirectCommitment {
                description: format!("Medição de manutenção {}", row.sequence),
                party: entity(row.supplier_id)?,
                cost_centre: cost_centre.trim().to_owned(),
                on: civil(row.performed_on.ok_or_else(AuthError::unavailable)?)?,
                amount,
                shares: vec![WorkShare {
                    work: entity(work)?,
                    percent: "100".parse().map_err(|_| AuthError::unavailable())?,
                }],
                covered_by_contract: true,
            };
            commitment.validate(day).map_err(failure)?;
            let billing = Uuid::new_v4();
            write_measurement(
                tx,
                measurement.id.as_uuid(),
                &row,
                MeasurementState::Billed,
                Some(billing),
                op,
            )
            .await?;
            authorized_requests::propose_as(
                tx,
                a,
                billing,
                Proposal {
                    kind: FinancialRequest::Commitment,
                    scope: row.contract_id,
                    contract: Some(row.contract_id),
                    work: None,
                    measurement: None,
                    related: None,
                    amount,
                    conflicted: BTreeSet::new(),
                    document: None,
                    memory: RequestMemory::Commitment(commitment),
                },
                op.reason,
                (op.operation, op.fingerprint),
            )
            .await?;
            quiet(
                measurement.id.as_uuid(),
                format!(
                    "Medição de manutenção {} enviada para autorização de {amount}. O limite do lote não muda.",
                    row.sequence
                ),
            )
        }
    })
}

#[allow(clippy::too_many_arguments)]
async fn write_request(
    tx: &mut AuthTransaction,
    work: Uuid,
    id: Uuid,
    (version, sequence): (i64, i64),
    state: RequestState,
    author: Uuid,
    input: &RequestInput,
    op: &MaintenanceOperation<'_>,
) -> Result<(), AuthError> {
    tx.maintenance_request_insert(
        &RequestWrite {
            work,
            request: id,
            version,
            sequence,
            state: state.key(),
            author,
            kind: input.kind.key(),
            priority: input.priority.key(),
            observed_on: input.observed_on.as_naive_date(),
            description: input.description.trim(),
            photos: &json(&input.photos)?,
        },
        op,
    )
    .await?;
    Ok(())
}

async fn write_order(
    tx: &mut AuthTransaction,
    w: &OrderWrite<'_>,
    op: &MaintenanceOperation<'_>,
) -> Result<(), AuthError> {
    tx.maintenance_order_insert(w, op).await?;
    Ok(())
}

async fn measurement_at(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    work: Uuid,
    target: Target,
) -> Result<canteiro_persistence::maintenance::StoredMaintenanceMeasurement, AuthError> {
    let id = target.id.as_uuid();
    let first = tx
        .maintenance_measurement(a.tenant, id)
        .await?
        .filter(|m| m.work_id == work)
        .ok_or_else(record_denied)?;
    tx.maintenance_lock(a.tenant, first.contract_id).await?;
    let row = tx
        .maintenance_measurement(a.tenant, id)
        .await?
        .ok_or_else(record_denied)?;
    if row.version != target.expected_version {
        return Err(record_conflict());
    }
    Ok(row)
}

async fn write_measurement(
    tx: &mut AuthTransaction,
    id: Uuid,
    row: &canteiro_persistence::maintenance::StoredMaintenanceMeasurement,
    to: MeasurementState,
    billing: Option<Uuid>,
    op: &MaintenanceOperation<'_>,
) -> Result<(), AuthError> {
    tx.maintenance_measurement_insert(
        &MeasurementWrite {
            contract: row.contract_id,
            lot: row.lot_id,
            work: row.work_id,
            measurement: id,
            version: row.version + 1,
            sequence: row.sequence,
            state: to.key(),
            amount: &row.amount,
            billing,
        },
        &[],
        op,
    )
    .await?;
    Ok(())
}

#[derive(serde::Deserialize)]
struct Price {
    code: String,
    sequence: i64,
    unit_price: canteiro_domain::decimal::UnitPrice,
}

/// Serviço já autorizado conserva a carga e o preço. Serviço novo usa a base vigente.
async fn priced(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    order: Uuid,
    lot: Uuid,
    authorized: Option<i64>,
    items: &[ServiceQuantity],
) -> Result<(Vec<(String, i64, String)>, Money), AuthError> {
    let codes = items.iter().map(|i| i.code.clone()).collect::<Vec<_>>();
    let prices = read_all::<Price>(tx.maintenance_prices(tenant, lot, Some(&codes)).await?)?;
    let mut kept = std::collections::BTreeMap::new();
    if let Some(content) = authorized {
        let view = tx
            .maintenance_order(tenant, order)
            .await?
            .ok_or_else(record_denied)?
            .1;
        let view: OrderView = read(&view)?;
        for (code, load, _) in tx.maintenance_order_content(tenant, order, content).await? {
            if let Some(item) = view.authorized.iter().find(|i| i.code == code) {
                kept.insert(code, (load, item.unit_price));
            }
        }
    }
    let mut lines = Vec::with_capacity(items.len());
    let mut total = super::access::zero();
    for item in items {
        let (load, price) = kept
            .get(&item.code)
            .copied()
            .or_else(|| {
                prices
                    .iter()
                    .find(|p| p.code == item.code)
                    .map(|p| (p.sequence, p.unit_price))
            })
            .ok_or_else(|| {
                invalid(format!(
                    "O código {} não está na base vigente deste lote.",
                    item.code
                ))
            })?;
        total =
            add(total, order_amount(item.quantity, price).map_err(failure)?).map_err(failure)?;
        lines.push((item.code.clone(), load, item.quantity.to_string()));
    }
    if total.value().is_zero() {
        return Err(failure(MaintenanceError::Items));
    }
    Ok((lines, total))
}
