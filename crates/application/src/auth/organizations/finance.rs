//! #44 a #47. Medição, título, documento, baixa e custo são fatos próprios.
use super::{
    access::zero,
    authorized_requests::{
        self, Proposal, entity, propose, repeated_request, stored_money, version,
    },
    contract_start::today,
    formal_amendments::amended_contract,
    measurement_corrections::signed_amount,
    measurement_review::evidence::verified_document,
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{authorized_requests::*, finance::*};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    contracts::{Contract, ContractPerspective, InstrumentState},
    decimal::{ExactDecimal, Money},
    finance::{
        DeductionKind, Direction, OriginKind, WorkShare, deduct, gross_from_allocations,
        parse_statement, positive, validate_shares,
    },
    measurement_review::{EvidenceDocument, valid_text},
};
use canteiro_persistence::{
    authorized_requests::StoredAuthorizedRequest,
    commercial::CommercialKind,
    finance::{
        DeductionWrite, FiscalDocumentWrite, OriginWrite, SettlementWrite, StoredStatementEntry,
        StoredTitle, TitleWrite,
    },
    measurement_review::ReviewScope,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(super) mod page;

const READERS: [AccessAction; 3] = [
    AccessAction::RecordPayment,
    AccessAction::AuthorizePayment,
    AccessAction::EditContractRecord,
];

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn civil(value: time::Date) -> Result<CivilDate, AuthError> {
    CivilDate::from_naive_date(value).map_err(|_| AuthError::unavailable())
}
fn negated(value: Money) -> Result<Money, AuthError> {
    canteiro_domain::finance::sub(zero(), value).map_err(failure)
}
fn direction(value: &str) -> Result<Direction, AuthError> {
    Direction::parse(value).ok_or_else(AuthError::unavailable)
}

pub(super) fn may_read(a: &RecordAccess, scope: Uuid, now: OffsetDateTime) -> bool {
    a.permits(scope, AccessAction::View, now)
        && READERS.iter().any(|act| a.permits(scope, *act, now))
}
fn may_record(a: &RecordAccess, scope: Uuid, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.permits(scope, AccessAction::View, now)
        && a.permits(scope, AccessAction::RecordPayment, now)
}

#[derive(Deserialize)]
struct Instrument {
    contract: Contract,
}

/// Contrato assinado, sem aditivos, para uso do servidor.
async fn signed(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Contract, AuthError> {
    let row = tx
        .commercial_current(tenant, CommercialKind::Contract, contract, contract, false)
        .await?
        .ok_or_else(record_denied)?;
    let Instrument { contract } =
        serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?;
    if contract.instrument_state() != InstrumentState::Formalized {
        return Err(invalid("Use um contrato formalizado."));
    }
    Ok(contract)
}

struct Terms {
    direction: Direction,
    party: Option<Uuid>,
    shares: Vec<WorkShare>,
    label: String,
}

async fn terms(tx: &mut AuthTransaction, tenant: Uuid, contract: Uuid) -> Result<Terms, AuthError> {
    let contract = signed(tx, tenant, contract).await?;
    let draft = contract.draft();
    let direction = Direction::of(draft.perspective);
    let other = match draft.perspective {
        ContractPerspective::Revenue => Some(draft.parties.client.id),
        ContractPerspective::Expense => draft.parties.contractor.map(|c| c.id),
    };
    // Contratos anteriores ao cadastro de partes seguem sem contraparte.
    let known = tx.party_names(tenant).await?;
    Ok(Terms {
        direction,
        party: other
            .map(|id| id.as_uuid())
            .filter(|id| known.iter().any(|(known, _)| known == id)),
        shares: draft
            .work_allocations
            .iter()
            .map(|w| WorkShare {
                work: w.work.id,
                percent: w.declared_percent,
            })
            .collect(),
        label: format!("{}/{}", contract.code().sequence, contract.code().year),
    })
}

fn json(value: &impl serde::Serialize) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}

/// Reflete parcelas já liberadas como origens a faturar, uma única vez.
pub(super) async fn sync_releases(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    contracts: &[Uuid],
) -> Result<(), AuthError> {
    let pending = tx.releases_without_origin(tenant, contracts).await?;
    if pending.is_empty() {
        return Ok(());
    }
    tx.financial_lock(tenant).await?;
    for release in pending {
        let t = terms(tx, tenant, release.contract_id).await?;
        let shares = json(&[WorkShare {
            work: entity(release.work_id)?,
            percent: "100".parse().map_err(|_| AuthError::unavailable())?,
        }])?;
        tx.origin_insert(&OriginWrite {
            tenant,
            id: Uuid::new_v4(),
            kind: OriginKind::Measurement.key(),
            source: release.id,
            scope: release.contract_id,
            contract: Some(release.contract_id),
            direction: t.direction.key(),
            party: t.party,
            amount: &release.amount,
            occurred_on: release.released_on,
            label: &format!("Medição {} · contrato {}", release.sequence, t.label),
            cost_centre: None,
            covered: false,
            shares: &shares,
            actor,
        })
        .await?;
    }
    Ok(())
}

/// Efeito de um pedido aprovado, na mesma transação da decisão.
pub(super) async fn apply_approved(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    row: &StoredAuthorizedRequest,
) -> Result<(), AuthError> {
    let kind = RequestKind::parse(&row.kind).ok_or_else(AuthError::unavailable)?;
    let origin = match kind {
        RequestKind::Suppression
        | RequestKind::SuppressionAnnulment
        | RequestKind::SuppressionRestore => return Ok(()),
        // O crédito não vira origem a faturar; ele reduz um título futuro.
        RequestKind::AdjustmentCorrection | RequestKind::Credit => OriginKind::Adjustment,
        RequestKind::Commitment => OriginKind::Commitment,
        RequestKind::Advance => OriginKind::Advance,
        RequestKind::RetentionRelease => OriginKind::RetentionRelease,
    };
    let amount = signed_amount(row)?;
    if let RequestMemory::Commitment(c) = authorized_requests::memory(row)? {
        tx.origin_insert(&OriginWrite {
            tenant: a.tenant,
            id: Uuid::new_v4(),
            kind: origin.key(),
            source: row.id,
            scope: row.scope_id,
            contract: row.contract_id,
            direction: Direction::Payable.key(),
            party: Some(c.party.as_uuid()),
            amount: &amount.to_string(),
            occurred_on: c.on.as_naive_date(),
            label: &c.description,
            cost_centre: Some(&c.cost_centre),
            covered: c.covered_by_contract,
            shares: &json(&c.shares)?,
            actor: a.actor.id,
        })
        .await?;
        return Ok(());
    }
    let contract = row.contract_id.ok_or_else(AuthError::unavailable)?;
    let t = terms(tx, a.tenant, contract).await?;
    let (label, on) = match authorized_requests::memory(row)? {
        RequestMemory::Contract(input) => (input.description, input.on),
        RequestMemory::Correction(memory) => (
            format!(
                "Diferença de reajuste da medição {} · contrato {}",
                memory.sequence, t.label
            ),
            today(tx.now().await?)?,
        ),
        _ => return Err(AuthError::unavailable()),
    };
    if kind == RequestKind::Credit || amount.value().is_negative() {
        let amount = if amount.value().is_negative() {
            negated(amount)?
        } else {
            amount
        };
        tx.credit_insert(
            a.tenant,
            row.id,
            contract,
            t.direction.key(),
            &amount.to_string(),
            &label,
            a.actor.id,
        )
        .await?;
        return Ok(());
    }
    let shares = match row.work_id {
        Some(work) if kind == RequestKind::AdjustmentCorrection => vec![WorkShare {
            work: entity(work)?,
            percent: "100".parse().map_err(|_| AuthError::unavailable())?,
        }],
        _ => t.shares,
    };
    tx.origin_insert(&OriginWrite {
        tenant: a.tenant,
        id: Uuid::new_v4(),
        kind: origin.key(),
        source: row.id,
        scope: contract,
        contract: Some(contract),
        direction: t.direction.key(),
        party: t.party,
        amount: &amount.to_string(),
        occurred_on: on.as_naive_date(),
        label: &label,
        cost_centre: None,
        covered: false,
        shares: &json(&shares)?,
        actor: a.actor.id,
    })
    .await?;
    Ok(())
}

async fn file(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    reference: Option<EvidenceDocument>,
) -> Result<Option<(Uuid, i64, String)>, AuthError> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let row = tx
        .measurement_review_document(
            ReviewScope {
                tenant,
                contract: scope,
                work: scope,
            },
            reference.id.as_uuid(),
            reference.version.get(),
        )
        .await?
        .ok_or_else(|| invalid("Selecione um PDF guardado neste contrato ou nesta obra."))?;
    Ok(Some((row.id, row.version, row.sha256)))
}

fn borrowed(file: Option<&(Uuid, i64, String)>) -> Option<(Uuid, i64, &str)> {
    file.map(|f| (f.0, f.1, f.2.as_str()))
}

fn open_amount(title: &StoredTitle) -> Result<Money, AuthError> {
    canteiro_domain::finance::sub(stored_money(&title.net)?, stored_money(&title.settled)?)
        .map_err(failure)
}

/// Título ativo em escopo autorizado para esta pessoa.
async fn recordable_title(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    now: OffsetDateTime,
) -> Result<StoredTitle, AuthError> {
    let title = tx
        .financial_title(a.tenant, id.as_uuid())
        .await?
        .filter(|t| may_record(a, t.scope_id, now))
        .ok_or_else(record_denied)?;
    if !title.active {
        return Err(invalid(
            "Este título foi cancelado e não aceita outra operação.",
        ));
    }
    Ok(title)
}

/// Escopo exigido antes de abrir qualquer registro.
fn command_scope(
    a: &RecordAccess,
    change: &FinanceChange,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    let require = |scope: Uuid| {
        if may_record(a, scope, now) {
            Ok(())
        } else {
            Err(record_denied())
        }
    };
    match change {
        FinanceChange::Commit {
            contract,
            commitment,
            ..
        } => {
            if let Some(contract) = contract {
                require(contract.as_uuid())?;
            }
            if commitment.shares.is_empty() {
                return Err(record_denied());
            }
            for share in &commitment.shares {
                if contract.is_none() {
                    require(share.work.as_uuid())?;
                } else {
                    a.require(share.work.as_uuid(), AccessAction::View, now)?;
                }
            }
            Ok(())
        }
        FinanceChange::Authorize { contract, .. } => require(contract.as_uuid()),
        FinanceChange::Title { scope, .. } | FinanceChange::Document { scope, .. } => {
            require(scope.as_uuid())
        }
        FinanceChange::Estimate { work, .. } => require(work.as_uuid()),
        // Conta e extrato são da empresa. Exigem função de registro em algum
        // contrato ou obra dela. Os demais conferem o escopo do registro.
        _ => {
            if a.snapshot.scopes.iter().any(|s| may_record(a, s.id, now)) {
                Ok(())
            } else {
                Err(record_denied())
            }
        }
    }
}

impl AuthService {
    pub async fn finance_execute(
        &self,
        token: &str,
        command: FinanceCommand,
    ) -> Result<FinanceReceipt, AuthError> {
        self.limit("finance-act", token, 60, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("finance-act-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        require_mfa(&a.actor)?;
        command_scope(&a, &command.change, tx.now().await?)?;
        tx.financial_lock(a.tenant).await?;
        let now = tx.now().await?;
        if matches!(
            command.change,
            FinanceChange::Commit { .. } | FinanceChange::Authorize { .. }
        ) {
            if let Some(saved) = repeated_request(&mut tx, &a, operation, &fingerprint).await? {
                tx.commit().await?;
                return Ok(FinanceReceipt {
                    id: saved.id,
                    awaiting_decision: saved.outcome == RequestOutcome::Pending,
                    repeated: true,
                });
            }
            let proposal = proposal(&mut tx, &a, &command.change, now).await?;
            let saved = propose(&mut tx, &a, proposal, why, operation, &fingerprint).await?;
            self.locked(&mut tx, token).await?;
            command_scope(&a, &command.change, tx.now().await?)?;
            tx.commit().await?;
            return Ok(FinanceReceipt {
                id: saved.id,
                awaiting_decision: true,
                repeated: false,
            });
        }
        if let Some((actor, saved, result)) = tx.financial_operation(a.tenant, operation).await? {
            if actor != a.actor.id || saved != fingerprint {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(FinanceReceipt {
                id: entity(result)?,
                awaiting_decision: false,
                repeated: true,
            });
        }
        let (result, note) = record(&mut tx, &a, &command.change, why, now).await?;
        tx.financial_operation_insert(a.tenant, operation, a.actor.id, &fingerprint, result)
            .await?;
        self.locked(&mut tx, token).await?;
        command_scope(&a, &command.change, tx.now().await?)?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "financeiro_registrado",
            Some(result),
            &note,
        )
        .await?;
        tx.commit().await?;
        Ok(FinanceReceipt {
            id: entity(result)?,
            awaiting_decision: false,
            repeated: false,
        })
    }
}

async fn proposal(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    change: &FinanceChange,
    now: OffsetDateTime,
) -> Result<Proposal, AuthError> {
    match change {
        FinanceChange::Commit {
            contract,
            commitment,
            document,
        } => {
            commitment.validate(today(now)?).map_err(failure)?;
            if commitment.covered_by_contract && contract.is_none() {
                return Err(invalid(
                    "Informe o contrato que já inclui esta despesa, ou registre-a como compra própria da obra.",
                ));
            }
            if !tx
                .party_names(a.tenant)
                .await?
                .iter()
                .any(|(id, _)| *id == commitment.party.as_uuid())
            {
                return Err(invalid("Selecione um fornecedor do cadastro."));
            }
            let scope = if let Some(contract) = contract {
                let t = terms(tx, a.tenant, contract.as_uuid()).await?;
                if t.direction != Direction::Payable
                    || commitment
                        .shares
                        .iter()
                        .any(|s| !t.shares.iter().any(|own| own.work == s.work))
                {
                    return Err(invalid(
                        "Para vincular a compra, use um contrato de despesa e obras que façam parte dele.",
                    ));
                }
                contract.as_uuid()
            } else {
                commitment
                    .shares
                    .first()
                    .ok_or_else(record_denied)?
                    .work
                    .as_uuid()
            };
            Ok(Proposal {
                kind: RequestKind::Commitment,
                scope,
                contract: contract.map(|c| c.as_uuid()),
                work: None,
                measurement: None,
                related: None,
                amount: commitment.amount,
                conflicted: BTreeSet::new(),
                document: file(tx, a.tenant, scope, *document).await?,
                memory: RequestMemory::Commitment(commitment.clone()),
            })
        }
        FinanceChange::Authorize {
            kind,
            contract,
            input,
            document,
        } => {
            positive(input.amount).map_err(failure)?;
            if !valid_text(&input.description, 2, 300) || input.on > today(now)? {
                return Err(invalid(
                    "Descreva a autorização e use uma data de hoje ou anterior.",
                ));
            }
            let scope = contract.as_uuid();
            let t = terms(tx, a.tenant, scope).await?;
            validate_shares(&t.shares).map_err(failure)?;
            let kind = match kind {
                ContractAuthorizationKind::Advance => RequestKind::Advance,
                ContractAuthorizationKind::Credit => RequestKind::Credit,
                ContractAuthorizationKind::RetentionRelease => {
                    if input.amount > stored_money(&tx.retention_open(a.tenant, scope).await?)? {
                        return Err(invalid(
                            "A liberação ultrapassa a retenção contratual ainda disponível neste contrato.",
                        ));
                    }
                    RequestKind::RetentionRelease
                }
            };
            Ok(Proposal {
                kind,
                scope,
                contract: Some(scope),
                work: None,
                measurement: None,
                related: None,
                amount: input.amount,
                conflicted: BTreeSet::new(),
                document: file(tx, a.tenant, scope, *document).await?,
                memory: RequestMemory::Contract(input.clone()),
            })
        }
        _ => Err(AuthError::unavailable()),
    }
}

fn identifier(value: &str) -> String {
    value.trim().to_uppercase()
}

#[allow(clippy::too_many_lines)]
async fn record(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    change: &FinanceChange,
    why: &str,
    now: OffsetDateTime,
) -> Result<(Uuid, String), AuthError> {
    let (tenant, actor) = (a.tenant, a.actor.id);
    let id = Uuid::new_v4();
    let current = today(now)?;
    Ok(match change {
        FinanceChange::Title {
            scope,
            description,
            due_on,
            allocations,
            deductions,
        } => {
            let write = title(
                tx,
                a,
                id,
                scope.as_uuid(),
                (description, *due_on),
                allocations,
                deductions,
                why,
            )
            .await?;
            tx.title_insert(&write).await?;
            (
                id,
                format!(
                    "Título de {} bruto e {} líquido, com vencimento em {}. Sem baixa.",
                    write.gross, write.net, due_on
                ),
            )
        }
        FinanceChange::Due {
            title,
            expected_version,
            due_on,
        } => {
            let row = recordable_title(tx, a, *title, now).await?;
            if row.version != expected_version.get() {
                return Err(record_conflict());
            }
            if civil(row.due_on)? == *due_on {
                return Err(invalid("Informe um vencimento diferente do atual."));
            }
            tx.title_event(
                tenant,
                row.id,
                row.version + 1,
                Some(due_on.as_naive_date()),
                why,
                actor,
            )
            .await?;
            (
                row.id,
                format!("Vencimento previsto alterado para {due_on}. Baixas preservadas."),
            )
        }
        FinanceChange::CancelTitle {
            title,
            expected_version,
        } => {
            let row = recordable_title(tx, a, *title, now).await?;
            if row.version != expected_version.get() {
                return Err(record_conflict());
            }
            if !stored_money(&row.settled)?.value().is_zero() {
                return Err(invalid("Estorne as baixas antes de cancelar o título."));
            }
            if !stored_money(&tx.title_documented(tenant, row.id).await?)?
                .value()
                .is_zero()
            {
                return Err(invalid(
                    "Anule o registro do documento fiscal vinculado antes de cancelar o título.",
                ));
            }
            tx.title_event(tenant, row.id, row.version + 1, None, why, actor)
                .await?;
            (
                row.id,
                "Título cancelado. As origens voltaram ao saldo a faturar.".into(),
            )
        }
        FinanceChange::Document { .. } => fiscal_document(tx, a, id, change, now).await?,
        FinanceChange::AnnulDocument { document } => {
            let scopes = a
                .snapshot
                .scopes
                .iter()
                .filter(|s| may_record(a, s.id, now))
                .map(|s| s.id)
                .collect::<Vec<_>>();
            let row = tx
                .fiscal_documents(tenant, &scopes)
                .await?
                .into_iter()
                .find(|d| d.id == document.as_uuid())
                .ok_or_else(record_denied)?;
            if !tx.fiscal_document_annul(tenant, row.id, why, actor).await? {
                return Err(record_conflict());
            }
            (
                row.id,
                "Registro de documento fiscal anulado. O documento externo não foi alterado."
                    .into(),
            )
        }
        FinanceChange::Account { name } => {
            if !valid_text(name, 2, 120) || name.chars().filter(char::is_ascii_digit).count() > 4 {
                return Err(invalid(
                    "Dê um nome que identifique a conta internamente, sem número de agência ou conta.",
                ));
            }
            if !tx
                .financial_account_insert(tenant, id, name.trim(), actor)
                .await?
            {
                return Err(invalid("Já existe uma conta com este nome."));
            }
            (id, "Conta de controle criada.".into())
        }
        FinanceChange::Statement { account, text } => {
            statement(tx, a, account.as_uuid(), text).await?
        }
        FinanceChange::Settle {
            title,
            expected_open,
            account,
            on,
            amount,
            document,
        } => {
            let row = recordable_title(tx, a, *title, now).await?;
            if open_amount(&row)? != *expected_open {
                return Err(record_conflict());
            }
            positive(*amount).map_err(failure)?;
            if amount > expected_open {
                return Err(invalid("A baixa ultrapassa o saldo aberto do título."));
            }
            if *on > current {
                return Err(invalid(
                    "A baixa registra dinheiro que já circulou. Use a data efetiva.",
                ));
            }
            known_account(tx, tenant, account.as_uuid()).await?;
            let proof = file(tx, tenant, row.scope_id, *document).await?;
            tx.settlement_insert(&SettlementWrite {
                tenant,
                id,
                title: row.id,
                account: account.as_uuid(),
                reverses: None,
                on: on.as_naive_date(),
                amount: &amount.to_string(),
                reason: why,
                document: borrowed(proof.as_ref()),
                actor,
            })
            .await?;
            (
                id,
                format!("Baixa de {amount} em {on}, ainda por conciliar."),
            )
        }
        FinanceChange::SettleEntry {
            title,
            expected_open,
            entry,
        } => {
            let row = recordable_title(tx, a, *title, now).await?;
            if open_amount(&row)? != *expected_open {
                return Err(record_conflict());
            }
            let entry = open_entry(tx, tenant, entry.as_uuid()).await?;
            let value = stored_money(&entry.amount)?;
            let incoming = !value.value().is_negative();
            if incoming != (direction(&row.direction)? == Direction::Receivable) {
                return Err(invalid(
                    "O sentido da linha do extrato não corresponde ao título.",
                ));
            }
            let value = if incoming { value } else { negated(value)? };
            if value > *expected_open {
                return Err(invalid("A baixa ultrapassa o saldo aberto do título."));
            }
            tx.settlement_insert(&SettlementWrite {
                tenant,
                id,
                title: row.id,
                account: entry.account_id,
                reverses: None,
                on: entry.happened_on,
                amount: &value.to_string(),
                reason: why,
                document: None,
                actor,
            })
            .await?;
            if !tx
                .reconciliation_insert(tenant, id, Some(entry.id), why, actor)
                .await?
            {
                return Err(record_conflict());
            }
            (id, format!("Baixa de {value} conciliada com o extrato."))
        }
        FinanceChange::Reverse { settlement, on } => {
            let row = tx
                .settlement(tenant, settlement.as_uuid())
                .await?
                .ok_or_else(record_denied)?;
            recordable_title(tx, a, entity(row.title_id)?, now).await?;
            if row.reverses_id.is_some() || row.reversed {
                return Err(record_conflict());
            }
            if *on < civil(row.settled_on)? || *on > current {
                return Err(invalid(
                    "A data do estorno deve estar entre a baixa original e hoje.",
                ));
            }
            let contracts = contract_of(tx, tenant, row.title_id).await?;
            for item in tx.title_allocations(tenant, &[row.title_id]).await? {
                let used = tx
                    .financial_credits(tenant, &contracts)
                    .await?
                    .into_iter()
                    .find(|c| c.id == item.origin_id && c.kind == "advance");
                if let Some(credit) = used
                    && stored_money(&credit.open)? < stored_money(&row.amount)?
                {
                    return Err(invalid(
                        "Este adiantamento já foi amortizado. Cancele os títulos que o utilizaram antes do estorno.",
                    ));
                }
            }
            tx.settlement_insert(&SettlementWrite {
                tenant,
                id,
                title: row.title_id,
                account: row.account_id,
                reverses: Some(row.id),
                on: on.as_naive_date(),
                amount: &row.amount,
                reason: why,
                document: None,
                actor,
            })
            .await?;
            (
                id,
                format!(
                    "Estorno de {}. A baixa original foi preservada.",
                    row.amount
                ),
            )
        }
        FinanceChange::Reconcile { settlement, entry } => {
            let row = tx
                .settlement(tenant, settlement.as_uuid())
                .await?
                .ok_or_else(record_denied)?;
            let title = recordable_title(tx, a, entity(row.title_id)?, now).await?;
            if row.reconciled {
                return Err(record_conflict());
            }
            if let Some(entry) = entry {
                let entry = open_entry(tx, tenant, entry.as_uuid()).await?;
                let value = stored_money(&entry.amount)?;
                let incoming = (direction(&title.direction)? == Direction::Receivable)
                    == row.reverses_id.is_none();
                let expected = stored_money(&row.amount)?;
                let expected = if incoming {
                    expected
                } else {
                    negated(expected)?
                };
                if entry.account_id != row.account_id || value != expected {
                    return Err(invalid(
                        "A linha do extrato precisa ter a mesma conta, o mesmo valor e o sentido da baixa.",
                    ));
                }
            }
            if !tx
                .reconciliation_insert(tenant, row.id, entry.map(|e| e.as_uuid()), why, actor)
                .await?
            {
                return Err(record_conflict());
            }
            (row.id, "Baixa conciliada.".into())
        }
        FinanceChange::Estimate {
            work,
            expected_version,
            amount,
        } => {
            if amount.value().is_negative() {
                return Err(invalid(
                    "Informe zero ou um valor positivo ainda a contratar.",
                ));
            }
            let saved = tx
                .work_estimates(tenant, &[work.as_uuid()])
                .await?
                .first()
                .map_or(0, |e| e.1);
            if saved != *expected_version {
                return Err(record_conflict());
            }
            tx.work_estimate_insert(
                tenant,
                work.as_uuid(),
                saved + 1,
                &amount.to_string(),
                why,
                actor,
            )
            .await?;
            (
                work.as_uuid(),
                format!("Estimativa ainda não contratada revisada para {amount}."),
            )
        }
        FinanceChange::Commit { .. } | FinanceChange::Authorize { .. } => {
            return Err(AuthError::unavailable());
        }
    })
}

async fn contract_of(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    title: Uuid,
) -> Result<Vec<Uuid>, AuthError> {
    Ok(tx
        .financial_title(tenant, title)
        .await?
        .and_then(|t| t.contract_id)
        .into_iter()
        .collect())
}

async fn known_account(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    account: Uuid,
) -> Result<(), AuthError> {
    if tx
        .financial_accounts(tenant)
        .await?
        .iter()
        .any(|(id, _)| *id == account)
    {
        Ok(())
    } else {
        Err(invalid("Selecione uma conta de controle desta empresa."))
    }
}

async fn open_entry(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    id: Uuid,
) -> Result<StoredStatementEntry, AuthError> {
    tx.statement_entries_open(tenant)
        .await?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(record_conflict)
}

async fn statement(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    account: Uuid,
    text: &str,
) -> Result<(Uuid, String), AuthError> {
    known_account(tx, a.tenant, account).await?;
    let entries = parse_statement(text).map_err(failure)?;
    let (mut added, mut known) = (0_usize, 0_usize);
    for entry in entries {
        let row = StoredStatementEntry {
            id: Uuid::new_v4(),
            account_id: account,
            external_id: entry.external_id,
            happened_on: entry.on.as_naive_date(),
            description: entry.description,
            amount: entry.amount.to_string(),
        };
        match tx
            .statement_entry_by_identity(a.tenant, account, &row.external_id)
            .await?
        {
            Some(saved)
                if saved.happened_on == row.happened_on
                    && stored_money(&saved.amount)? == entry.amount =>
            {
                known += 1;
            }
            Some(_) => {
                return Err(invalid(format!(
                    "O lançamento {} já foi importado com outra data ou outro valor. Nada foi importado agora.",
                    row.external_id
                )));
            }
            None => {
                tx.statement_entry_insert(a.tenant, &row, a.actor.id)
                    .await?;
                added += 1;
            }
        }
    }
    Ok((
        account,
        format!(
            "Extrato importado: {added} novos, {known} já conhecidos. Nenhuma baixa automática."
        ),
    ))
}

#[allow(clippy::too_many_arguments)]
async fn title<'a>(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: Uuid,
    scope: Uuid,
    (description, due_on): (&'a str, CivilDate),
    allocations: &[canteiro_domain::finance::OriginAllocation],
    deductions: &[canteiro_domain::finance::DeductionInput],
    why: &'a str,
) -> Result<TitleWrite<'a>, AuthError> {
    if !valid_text(description, 2, 300) {
        return Err(invalid("Descreva o título em até 300 caracteres."));
    }
    let origins = tx
        .financial_origins(a.tenant, &[scope])
        .await?
        .into_iter()
        .map(|o| Ok((entity(o.id)?, o)))
        .collect::<Result<BTreeMap<_, _>, AuthError>>()?;
    let available = origins
        .iter()
        .map(|(id, o)| Ok((*id, (direction(&o.direction)?, stored_money(&o.open)?))))
        .collect::<Result<BTreeMap<_, _>, AuthError>>()?;
    let (way, gross) = gross_from_allocations(allocations, &available).map_err(failure)?;
    let chosen = allocations
        .iter()
        .filter_map(|x| origins.get(&x.origin))
        .collect::<Vec<_>>();
    let first = chosen.first().ok_or_else(AuthError::unavailable)?;
    if chosen
        .iter()
        .any(|o| o.party_id != first.party_id || o.contract_id != first.contract_id)
    {
        return Err(invalid(
            "Agrupe no mesmo título somente origens do mesmo contrato e da mesma parte.",
        ));
    }
    if chosen.iter().any(|o| o.kind == OriginKind::Advance.key())
        && (chosen.len() > 1 || !deductions.is_empty())
    {
        return Err(invalid(
            "O adiantamento usa um título próprio, sem deduções. A amortização entra no título da parcela.",
        ));
    }
    let contract = first.contract_id;
    let mut balances = BTreeMap::new();
    for credit in tx
        .financial_credits(a.tenant, &contract.into_iter().collect::<Vec<_>>())
        .await?
    {
        if direction(&credit.direction)? == way {
            balances.insert(
                entity(credit.id)?,
                (deduction_kind(&credit.kind)?, stored_money(&credit.open)?),
            );
        }
    }
    let amounts = deduct(gross, deductions, &balances).map_err(failure)?;
    Ok(TitleWrite {
        tenant: a.tenant,
        id,
        scope,
        contract,
        direction: way.key(),
        party: first.party_id,
        description: description.trim(),
        gross: amounts.gross.to_string(),
        net: amounts.net.to_string(),
        due_on: due_on.as_naive_date(),
        reason: why,
        allocations: allocations
            .iter()
            .map(|x| (x.origin.as_uuid(), x.amount.to_string()))
            .collect(),
        deductions: amounts
            .deductions
            .into_iter()
            .map(|d| DeductionWrite {
                kind: d.kind.key(),
                nature: d.nature,
                base: d.base.map(|v| v.to_string()),
                rate: d.rate.map(|v| v.to_string()),
                source: d.source.map(|v| v.as_uuid()),
                amount: d.amount.to_string(),
            })
            .collect(),
        actor: a.actor.id,
    })
}

fn deduction_kind(value: &str) -> Result<DeductionKind, AuthError> {
    [
        DeductionKind::Tax,
        DeductionKind::Retention,
        DeductionKind::Credit,
        DeductionKind::Advance,
    ]
    .into_iter()
    .find(|k| k.key() == value)
    .ok_or_else(AuthError::unavailable)
}

async fn fiscal_document(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: Uuid,
    change: &FinanceChange,
    now: OffsetDateTime,
) -> Result<(Uuid, String), AuthError> {
    let FinanceChange::Document {
        scope,
        issuer,
        nature,
        series,
        number,
        issued_on,
        external_reference,
        document,
        titles,
    } = change
    else {
        return Err(AuthError::unavailable());
    };
    let (series, number) = (identifier(series), identifier(number));
    if series.chars().count() > 20
        || series.chars().any(char::is_control)
        || !(1..=60).contains(&number.len())
        || !number
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase() || b"./-".contains(&b))
        || external_reference.chars().count() > 300
        || external_reference.chars().any(char::is_control)
    {
        return Err(invalid(
            "Confira a série, o número e a referência externa do documento.",
        ));
    }
    if *issued_on > today(now)? {
        return Err(invalid("Use a data de emissão que consta no documento."));
    }
    if !tx
        .party_names(a.tenant)
        .await?
        .iter()
        .any(|(id, _)| *id == issuer.as_uuid())
    {
        return Err(invalid("Selecione o emitente no cadastro."));
    }
    let (active, revision) = tx
        .fiscal_document_identity(a.tenant, issuer.as_uuid(), nature.key(), &series, &number)
        .await?;
    if active {
        return Err(AuthError::new(
            AuthErrorKind::Conflict,
            "fiscal_document_repeated",
            "Este documento já está registrado para o mesmo emitente, natureza, série e número. Consulte o registro existente. Para corrigir, anule-o com justificativa.",
        ));
    }
    let mut total = zero();
    let mut seen = BTreeSet::new();
    for item in titles {
        let row = recordable_title(tx, a, item.title, now).await?;
        positive(item.amount).map_err(failure)?;
        let linked = stored_money(&tx.title_documented(a.tenant, row.id).await?)?;
        let reached = canteiro_domain::finance::add(linked, item.amount).map_err(failure)?;
        if !seen.insert(item.title)
            || row.scope_id != scope.as_uuid()
            || reached > stored_money(&row.gross)?
        {
            return Err(invalid(
                "Vincule títulos deste mesmo registro, sem repetição e sem ultrapassar o bruto de cada um.",
            ));
        }
        total = canteiro_domain::finance::add(total, item.amount).map_err(failure)?;
    }
    if titles.is_empty() {
        return Err(invalid("Vincule o documento a pelo menos um título."));
    }
    let proof = file(tx, a.tenant, scope.as_uuid(), *document).await?;
    let reference = external_reference.trim();
    tx.fiscal_document_insert(
        &FiscalDocumentWrite {
            tenant: a.tenant,
            id,
            scope: scope.as_uuid(),
            issuer: issuer.as_uuid(),
            nature: nature.key(),
            series: &series,
            number: &number,
            issued_on: issued_on.as_naive_date(),
            amount: total.to_string(),
            external_reference: (!reference.is_empty()).then_some(reference),
            document: borrowed(proof.as_ref()),
            titles: titles
                .iter()
                .map(|t| (t.title.as_uuid(), t.amount.to_string()))
                .collect(),
            actor: a.actor.id,
        },
        revision + 1,
    )
    .await?;
    Ok((
        id,
        format!(
            "{} {number} de {total} registrado. Não é emissão fiscal nem baixa.",
            nature.label()
        ),
    ))
}
