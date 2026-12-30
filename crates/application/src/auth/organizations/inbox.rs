//! Caixa de pendências, lembretes e comunicação (issue 15).
//!
//! - O item nasce na transação do fato, para destinatários explícitos (ato na referência,
//!   autoria do convite); ninguém recebe item só por ser membro da empresa.
//! - A ocorrência do produtor tem chave própria gravada uma vez; um só item aberto por
//!   pessoa e dever. Repetir o evento não gera nova cobrança nem novo aviso.
//! - A elegibilidade é conferida de novo na leitura, no envio e na varredura: quem perdeu
//!   o acesso deixa de ver o item e o aviso pendente não é entregue.
//! - O texto do aviso não traz dados do objeto; os detalhes só aparecem na tela, depois
//!   da revalidação. Nenhum link nem comando desta caixa executa ato de negócio.
use super::*;
use canteiro_contracts::inbox::*;
use canteiro_contracts::parties::Choice;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::decimal::Money;
use canteiro_domain::notifications::{
    self as rules, Category, Impact, InboxAct, InboxError, ItemStatus, PriorityFacts, Stage,
};
use canteiro_persistence::inbox::{NewInboxItem, Raised, StoredDelivery, StoredInboxItem};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

/// Atos pelos quais quem pediu uma exceção técnica participou (mesma regra da decisão).
const TECHNICAL_VIA: [AccessAction; 2] = [
    AccessAction::ManageTechnical,
    AccessAction::ApproveTechnicalException,
];

/// Atos pelos quais quem alterou, finalizou ou pediu a desaprovação de uma revisão de
/// orçamento participou (mesma regra da aprovação, decisão 0019).
pub(super) const BUDGET_VIA: [AccessAction; 3] = [
    AccessAction::EditBudget,
    AccessAction::ReviewBudget,
    AccessAction::ApproveBudget,
];

/// Atos pelos quais quem gere ou formaliza um contrato participa dele (issue 23).
pub(super) const CONTRACT_VIA: [AccessAction; 2] = [
    AccessAction::ManageContract,
    AccessAction::FormalizeContract,
];

/// Issue 30: atos pelos quais alguém participa da paralisação e do ajuste de prazo.
pub(super) const PAUSE_VIA: [AccessAction; 3] = [
    AccessAction::ManageContract,
    AccessAction::FormalizeContract,
    AccessAction::ApproveChange,
];

/// Atos pelos quais quem conduz ou aprova uma cotação participa da escolha (issue 22).
pub(super) const QUOTATION_VIA: [AccessAction; 2] = [
    AccessAction::ManageQuotation,
    AccessAction::ApproveSupplierSelection,
];

fn unavailable_item() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "inbox_unavailable",
        "Este item não está disponível para você. Ele pode ter sido resolvido, encaminhado ou o seu acesso mudou. Confira sua caixa de pendências.",
    )
}
fn item_changed() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "Este item mudou desde que você abriu a página. Nada foi gravado. Confira a situação atual e repita a ação se ainda fizer sentido; o recado de encaminhamento continua preenchido.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página e tente novamente. A operação não foi gravada.",
    )
}
fn rule(error: InboxError) -> AuthError {
    let code = match error {
        InboxError::NotOpen => "inbox_state",
        InboxError::EssentialCannotBeMuted => "essential_cannot_be_muted",
        InboxError::OnlyNoticesCanBeDismissed => "only_notices_dismissed",
        InboxError::NoticesAreNotForwarded | InboxError::ForwardToSelf => "invalid_input",
    };
    let kind = match error {
        InboxError::NotOpen => AuthErrorKind::Conflict,
        _ => AuthErrorKind::InvalidInput,
    };
    AuthError::new(kind, code, error.to_string())
}

fn day(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}

fn br_date(value: &str) -> String {
    day(value)
        .map(|d| d.as_naive_date().format("%d/%m/%Y").to_string())
        .unwrap_or_default()
}

fn br_time(value: DateTime<Utc>) -> String {
    // O Brasil não adota horário de verão desde 2019; Brasília é UTC-3.
    let offset = chrono::FixedOffset::west_opt(3 * 3600).expect("deslocamento válido");
    value
        .with_timezone(&offset)
        .format("%d/%m/%Y às %H:%M")
        .to_string()
}

/// Dever a cobrar de destinatários explícitos.
pub(super) struct Duty<'a> {
    pub duty_key: String,
    pub event_key: String,
    pub category: Category,
    pub impact: Impact,
    pub source_type: &'static str,
    pub source_id: Uuid,
    pub scope_id: Option<Uuid>,
    pub required_action: Option<AccessAction>,
    pub excluded: &'a [Uuid],
    pub admin_only: bool,
    pub due_on: Option<String>,
}

fn action_str(action: AccessAction) -> Option<&'static str> {
    match action {
        AccessAction::ManageTechnical => Some("manage_technical"),
        AccessAction::ApproveTechnicalException => Some("approve_technical_exception"),
        AccessAction::ApproveBudget => Some("approve_budget"),
        AccessAction::ApproveSupplierSelection => Some("approve_supplier_selection"),
        AccessAction::FormalizeContract => Some("formalize_contract"),
        AccessAction::ManageContract => Some("manage_contract"),
        _ => None,
    }
}
fn action_parse(value: &str) -> Option<AccessAction> {
    match value {
        "manage_technical" => Some(AccessAction::ManageTechnical),
        "approve_technical_exception" => Some(AccessAction::ApproveTechnicalException),
        "approve_budget" => Some(AccessAction::ApproveBudget),
        "approve_supplier_selection" => Some(AccessAction::ApproveSupplierSelection),
        "formalize_contract" => Some(AccessAction::FormalizeContract),
        "manage_contract" => Some(AccessAction::ManageContract),
        "approve_change" => Some(AccessAction::ApproveChange),
        _ => None,
    }
}

async fn quiet(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    user: Uuid,
    category: Category,
) -> Result<bool, AuthError> {
    Ok(tx
        .inbox_preferences(tenant, user)
        .await?
        .iter()
        .any(|p| p.category == category.as_str() && p.quiet))
}

async fn enqueue(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    recipient: Uuid,
    item: Uuid,
    stage: &str,
    dedup: &str,
) -> Result<(), AuthError> {
    let payload =
        serde_json::json!({"recipient_id": recipient, "item_id": item, "stage": stage}).to_string();
    tx.outbox_enqueue(tenant, "inbox_notice", dedup, &payload, None)
        .await?;
    Ok(())
}

/// Registra a ocorrência e cria ou conta o item de cada destinatário. Devolve falso
/// quando o mesmo evento já tinha sido registrado (nada muda).
pub(super) async fn raise(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    duty: &Duty<'_>,
    recipients: &BTreeSet<Uuid>,
    actor: Option<Uuid>,
) -> Result<bool, AuthError> {
    let count = i32::try_from(recipients.len()).unwrap_or(i32::MAX);
    if !tx
        .inbox_event(
            tenant,
            &duty.event_key,
            &duty.duty_key,
            "raised",
            count,
            actor,
        )
        .await?
    {
        return Ok(false);
    }
    let essential = rules::is_essential(duty.category, duty.impact);
    for recipient in recipients {
        let raised = tx
            .inbox_raise(
                tenant,
                &NewInboxItem {
                    recipient: *recipient,
                    duty_key: &duty.duty_key,
                    category: duty.category.as_str(),
                    impact: duty.impact.as_str(),
                    essential,
                    source_type: duty.source_type,
                    source_id: duty.source_id,
                    scope_id: duty.scope_id,
                    required_action: duty.required_action.and_then(action_str),
                    excluded_users: duty.excluded,
                    admin_only: duty.admin_only,
                    due_on: duty.due_on.as_deref(),
                    forwarded_by: None,
                    forward_note: None,
                },
            )
            .await?;
        // Ocorrência nova de um dever já aberto não gera nova cobrança.
        if let Raised::Created(item) = raised
            && rules::should_communicate(
                essential,
                quiet(tx, tenant, *recipient, duty.category).await?,
                false,
            )
        {
            enqueue(
                tx,
                tenant,
                *recipient,
                item,
                "created",
                &format!("inbox:{item}:created"),
            )
            .await?;
        }
    }
    Ok(true)
}

/// Fecha os itens abertos de um dever, uma vez por evento.
pub(super) async fn settle(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    duty_key: &str,
    event_key: &str,
    resolved: bool,
    actor: Option<Uuid>,
) -> Result<(), AuthError> {
    let reason = if resolved {
        "source_resolved"
    } else {
        "source_cancelled"
    };
    let closed = tx.inbox_settle(tenant, duty_key, reason).await?;
    tx.inbox_event(
        tenant,
        event_key,
        duty_key,
        if resolved { "resolved" } else { "cancelled" },
        i32::try_from(closed.len()).unwrap_or(i32::MAX),
        actor,
    )
    .await?;
    Ok(())
}

/// Fecha os itens de convites que deixaram de estar pendentes.
pub(super) async fn settle_invitations(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Option<Uuid>,
) -> Result<u32, AuthError> {
    let mut closed = 0;
    for (invitation, accepted) in tx.inbox_finished_invitations(tenant).await? {
        settle(
            tx,
            tenant,
            &format!("invitation:{invitation}:follow"),
            &format!("invitation:{invitation}:closed"),
            accepted,
            actor,
        )
        .await?;
        closed += 1;
    }
    Ok(closed)
}

/// Convite criado: o autor acompanha até o aceite ou o vencimento.
pub(super) async fn invitation_created(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    invitation: Uuid,
    author: Uuid,
) -> Result<(), AuthError> {
    settle_invitations(tx, tenant, Some(author)).await?;
    let due = tx.inbox_invitation_due(tenant, invitation).await?;
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("invitation:{invitation}:follow"),
            event_key: format!("invitation:{invitation}:created"),
            category: Category::Deadline,
            impact: Impact::Low,
            source_type: "invitation",
            source_id: invitation,
            scope_id: None,
            required_action: None,
            excluded: &[],
            admin_only: true,
            due_on: due,
        },
        &BTreeSet::from([author]),
        Some(author),
    )
    .await?;
    Ok(())
}

/// Convite aceito: aviso a quem convidou e fim do acompanhamento.
pub(super) async fn invitation_accepted(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    invitation: Uuid,
    author: Uuid,
    actor: Uuid,
) -> Result<(), AuthError> {
    settle_invitations(tx, tenant, Some(actor)).await?;
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("invitation:{invitation}:accepted"),
            event_key: format!("invitation:{invitation}:accepted"),
            category: Category::Notice,
            impact: Impact::Low,
            source_type: "invitation",
            source_id: invitation,
            scope_id: None,
            required_action: None,
            excluded: &[],
            admin_only: true,
            due_on: None,
        },
        &BTreeSet::from([author]),
        Some(actor),
    )
    .await?;
    Ok(())
}

/// Pedido de exceção técnica: cobra quem pode decidir, sem quem pediu nem quem está
/// ligado a essa pessoa por delegação. Devolve quantas pessoas foram cobradas, para avisar
/// quem pede quando ninguém pode decidir agora (revisão 015, M-6).
pub(super) async fn exception_requested(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    exception: Uuid,
    requester: Uuid,
) -> Result<usize, AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let excluded = [requester];
    let people = rights.holders(
        scope,
        AccessAction::ApproveTechnicalException,
        &excluded,
        &TECHNICAL_VIA,
        now,
    );
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("technical_exception:{exception}:decide"),
            event_key: format!("technical_exception:{exception}:requested"),
            category: Category::Approval,
            impact: Impact::High,
            source_type: "technical_exception",
            source_id: exception,
            scope_id: Some(scope),
            required_action: Some(AccessAction::ApproveTechnicalException),
            excluded: &excluded,
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(requester),
    )
    .await?;
    Ok(people.len())
}

pub(super) async fn exception_decided(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    exception: Uuid,
    actor: Uuid,
) -> Result<(), AuthError> {
    settle(
        tx,
        tenant,
        &format!("technical_exception:{exception}:decide"),
        &format!("technical_exception:{exception}:decided"),
        true,
        Some(actor),
    )
    .await
}

/// Pedido de desaprovação de uma revisão aprovada (decisão 0019, A11): quem pode
/// confirmar (Aprovar orçamento com alçada para o total, sem o impedimento da aprovação)
/// recebe o item. Devolve quantas pessoas podem confirmar.
#[allow(clippy::too_many_arguments)]
pub(super) async fn unapproval_requested(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    budget: Uuid,
    revision: Uuid,
    approval: Uuid,
    requester: Uuid,
    impeded: &[Uuid],
    total: Money,
) -> Result<usize, AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let mut excluded: Vec<Uuid> = impeded.iter().copied().chain([requester]).collect();
    excluded.sort();
    excluded.dedup();
    // Destinatários escolhidos com a lista inteira; o item guarda só as 50 primeiras.
    let people: BTreeSet<Uuid> = rights
        .holders_up_to(
            budget,
            AccessAction::ApproveBudget,
            total,
            &excluded,
            &BUDGET_VIA,
            now,
        )
        .into_iter()
        .collect();
    excluded.truncate(50);
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("budget_unapproval:{approval}:confirm"),
            event_key: format!("budget_unapproval:{approval}:requested:{requester}"),
            category: Category::Approval,
            impact: Impact::High,
            source_type: "budget_revision",
            source_id: revision,
            scope_id: Some(budget),
            required_action: Some(AccessAction::ApproveBudget),
            excluded: &excluded,
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(requester),
    )
    .await?;
    Ok(people.len())
}

/// Escolha de fornecedor proposta: quem tem Aprovar escolha de fornecedor no orçamento,
/// com alçada para o total, sem ser quem propôs, alguém ligado a ela por delegação ou
/// quem responde por fornecedor na cotação, recebe o item. Devolve quantas pessoas podem
/// decidir.
pub(super) async fn selection_proposed(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    budget: Uuid,
    decision: Uuid,
    proposer: Uuid,
    impeded: &[Uuid],
    total: Money,
) -> Result<usize, AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let mut excluded: Vec<Uuid> = impeded.iter().copied().chain([proposer]).collect();
    excluded.sort();
    excluded.dedup();
    let people: BTreeSet<Uuid> = rights
        .holders_up_to(
            budget,
            AccessAction::ApproveSupplierSelection,
            total,
            &excluded,
            &QUOTATION_VIA,
            now,
        )
        .into_iter()
        .collect();
    excluded.truncate(50);
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("quotation_decision:{decision}:decide"),
            event_key: format!("quotation_decision:{decision}:proposed"),
            category: Category::Approval,
            impact: Impact::High,
            source_type: "quotation_decision",
            source_id: decision,
            scope_id: Some(budget),
            required_action: Some(AccessAction::ApproveSupplierSelection),
            excluded: &excluded,
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(proposer),
    )
    .await?;
    Ok(people.len())
}

/// Contrato enviado para formalização: quem tem Formalizar contrato na referência, com
/// alçada para o valor, sem ter editado, gerido, enviado ou participado da escolha ligada
/// e sem ligação por delegação com essas pessoas, recebe o item. O item não leva parte,
/// valor nem documento. Devolve quantas pessoas podem formalizar.
pub(super) async fn contract_submitted(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    submitter: Uuid,
    impeded: &[Uuid],
    value: Money,
    round: i64,
) -> Result<usize, AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let mut excluded: Vec<Uuid> = impeded.iter().copied().chain([submitter]).collect();
    excluded.sort();
    excluded.dedup();
    let people: BTreeSet<Uuid> = rights
        .holders_up_to(
            contract,
            AccessAction::FormalizeContract,
            value,
            &excluded,
            &CONTRACT_VIA,
            now,
        )
        .into_iter()
        .collect();
    // Revisão 023, M10: quem não consulta o contrato não abriria a pendência.
    let mut people = people;
    for p in people.clone() {
        if !access::actions_on(tx, tenant, p, contract, now)
            .await?
            .contains(&AccessAction::View)
        {
            people.remove(&p);
        }
    }
    excluded.truncate(50);
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("contract:{contract}:{round}:formalize"),
            event_key: format!("contract:{contract}:{round}:submitted"),
            category: Category::Approval,
            impact: Impact::High,
            source_type: "contract",
            source_id: contract,
            scope_id: Some(contract),
            required_action: Some(AccessAction::FormalizeContract),
            excluded: &excluded,
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(submitter),
    )
    .await?;
    Ok(people.len())
}

/// Contrato formalizado, devolvido ou descartado: encerra o item de formalização.
pub(super) async fn contract_settled(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    round: i64,
    outcome: &str,
    resolved: bool,
    actor: Uuid,
) -> Result<(), AuthError> {
    settle(
        tx,
        tenant,
        &format!("contract:{contract}:{round}:formalize"),
        &format!("contract:{contract}:{round}:{outcome}"),
        resolved,
        Some(actor),
    )
    .await
}

/// Issue 27: ordem de início preparada. Quem tem Formalizar contrato na referência, com
/// alçada para o valor, que não preparou a ordem, não gere nem geriu o contrato e não tem
/// ligação por delegação com essas pessoas, e consulta o contrato, recebe o item. O item
/// não leva datas, parte, valor nem documento. Devolve quantas pessoas podem autorizar.
pub(super) async fn start_order_prepared(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    order: Uuid,
    preparer: Uuid,
    impeded: &[Uuid],
    value: Money,
) -> Result<usize, AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let mut excluded: Vec<Uuid> = impeded.iter().copied().chain([preparer]).collect();
    excluded.sort();
    excluded.dedup();
    let mut people: BTreeSet<Uuid> = rights
        .holders_up_to(
            contract,
            AccessAction::FormalizeContract,
            value,
            &excluded,
            &CONTRACT_VIA,
            now,
        )
        .into_iter()
        .collect();
    for p in people.clone() {
        let acts = access::actions_on(tx, tenant, p, contract, now).await?;
        // Quem também gere o contrato não autoriza o início (decisão 0025, O7).
        if !acts.contains(&AccessAction::View) || acts.contains(&AccessAction::ManageContract) {
            people.remove(&p);
        }
    }
    excluded.truncate(50);
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("contract_start:{order}:authorize"),
            event_key: format!("contract_start:{order}:prepared"),
            category: Category::Approval,
            impact: Impact::High,
            source_type: "contract_start_order",
            source_id: order,
            scope_id: Some(contract),
            required_action: Some(AccessAction::FormalizeContract),
            excluded: &excluded,
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(preparer),
    )
    .await?;
    Ok(people.len())
}

/// Issue 27: ordem autorizada ou descartada encerra o item de autorização; autorizada,
/// avisa os gestores ativos de que a execução começou.
pub(super) async fn start_order_settled(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    order: Uuid,
    managers: &BTreeSet<Uuid>,
    authorized: bool,
    actor: Uuid,
) -> Result<(), AuthError> {
    let outcome = if authorized {
        "authorized"
    } else {
        "discarded"
    };
    settle(
        tx,
        tenant,
        &format!("contract_start:{order}:authorize"),
        &format!("contract_start:{order}:{outcome}"),
        authorized,
        Some(actor),
    )
    .await?;
    if authorized {
        raise(
            tx,
            tenant,
            &Duty {
                duty_key: format!("contract_start:{order}:started"),
                event_key: format!("contract_start:{order}:started"),
                category: Category::Notice,
                impact: Impact::Normal,
                source_type: "contract_start_order",
                source_id: order,
                scope_id: Some(contract),
                required_action: Some(AccessAction::ManageContract),
                excluded: &[],
                admin_only: false,
                due_on: None,
            },
            managers,
            Some(actor),
        )
        .await?;
    }
    Ok(())
}

/// Issue 30: ato da paralisação (ordem de paralisação, de retomada ou registro de ajuste)
/// preparado. Quem pode decidir (Formalizar contrato com alçada, ou Aprovar alteração para o
/// ajuste), sem ter preparado, sem gerir nem ter gerido o contrato e sem ligação por
/// delegação, e consulta o contrato, recebe o item, sem datas, causa nem documento. Devolve
/// quantas pessoas podem decidir.
#[allow(clippy::too_many_arguments)]
pub(super) async fn pause_prepared(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    subject: Uuid,
    kind: &str,
    action: AccessAction,
    preparer: Uuid,
    impeded: &[Uuid],
    value: Money,
) -> Result<usize, AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let mut excluded: Vec<Uuid> = impeded.iter().copied().chain([preparer]).collect();
    excluded.sort();
    excluded.dedup();
    let mut people: BTreeSet<Uuid> = if action == AccessAction::FormalizeContract {
        rights.holders_up_to(contract, action, value, &excluded, &PAUSE_VIA, now)
    } else {
        rights.holders(contract, action, &excluded, &PAUSE_VIA, now)
    }
    .into_iter()
    .collect();
    for p in people.clone() {
        let acts = access::actions_on(tx, tenant, p, contract, now).await?;
        if !acts.contains(&AccessAction::View) || acts.contains(&AccessAction::ManageContract) {
            people.remove(&p);
        }
    }
    excluded.truncate(50);
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("contract_pause:{subject}:{kind}"),
            event_key: format!("contract_pause:{subject}:{kind}:prepared"),
            category: Category::Approval,
            impact: Impact::High,
            source_type: "contract_pause",
            source_id: subject,
            scope_id: Some(contract),
            required_action: Some(action),
            excluded: &excluded,
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(preparer),
    )
    .await?;
    Ok(people.len())
}

/// Issue 30: ato decidido ou descartado encerra o item.
pub(super) async fn pause_settled(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    subject: Uuid,
    kind: &str,
    outcome: &str,
    resolved: bool,
    actor: Uuid,
) -> Result<(), AuthError> {
    settle(
        tx,
        tenant,
        &format!("contract_pause:{subject}:{kind}"),
        &format!("contract_pause:{subject}:{kind}:{outcome}"),
        resolved,
        Some(actor),
    )
    .await
}

/// Revisão 030, M7: registro de ajuste aprovado aguarda a aplicação pela gestão ativa do
/// contrato. A aplicação ou o descarte encerra o item.
pub(super) async fn adjustment_to_apply(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    subject: Uuid,
    managers: &BTreeSet<Uuid>,
    actor: Uuid,
) -> Result<(), AuthError> {
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("contract_pause:{subject}:apply"),
            event_key: format!("contract_pause:{subject}:apply:approved"),
            category: Category::Task,
            impact: Impact::High,
            source_type: "contract_pause",
            source_id: subject,
            scope_id: Some(contract),
            required_action: Some(AccessAction::ManageContract),
            excluded: &[],
            admin_only: false,
            due_on: None,
        },
        managers,
        Some(actor),
    )
    .await?;
    Ok(())
}

/// Escolha decidida, anulada ou cotação cancelada: encerra o item de aprovação.
pub(super) async fn selection_settled(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    decision: Uuid,
    outcome: &str,
    resolved: bool,
    actor: Uuid,
) -> Result<(), AuthError> {
    settle(
        tx,
        tenant,
        &format!("quotation_decision:{decision}:decide"),
        &format!("quotation_decision:{decision}:{outcome}"),
        resolved,
        Some(actor),
    )
    .await
}

/// Aprovação desfeita: encerra o pedido de confirmação e avisa quem tinha aprovado.
pub(super) async fn unapproval_done(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    budget: Uuid,
    revision: Uuid,
    approval: Uuid,
    actor: Uuid,
    approvers: &BTreeSet<Uuid>,
) -> Result<(), AuthError> {
    settle(
        tx,
        tenant,
        &format!("budget_unapproval:{approval}:confirm"),
        &format!("budget_unapproval:{approval}:done"),
        true,
        Some(actor),
    )
    .await?;
    let people: BTreeSet<Uuid> = approvers.iter().copied().filter(|u| *u != actor).collect();
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("budget_approval:{approval}:undone"),
            event_key: format!("budget_approval:{approval}:undone"),
            category: Category::Notice,
            impact: Impact::High,
            source_type: "budget_revision",
            source_id: revision,
            scope_id: Some(budget),
            required_action: Some(AccessAction::ApproveBudget),
            excluded: &[],
            admin_only: false,
            due_on: None,
        },
        &people,
        Some(actor),
    )
    .await?;
    Ok(())
}

/// Registro técnico com fim de vigência: quem gere obrigações técnicas na referência
/// acompanha a renovação ou substituição.
pub(super) async fn record_expires(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    record: Uuid,
    valid_until: &str,
    actor: Uuid,
) -> Result<(), AuthError> {
    let now = tx.now().await?;
    let rights = access::rights(tx, tenant).await?;
    let people = rights.holders(scope, AccessAction::ManageTechnical, &[], &[], now);
    raise(
        tx,
        tenant,
        &Duty {
            duty_key: format!("technical_record:{record}:renew"),
            event_key: format!("technical_record:{record}:expires"),
            category: Category::Deadline,
            impact: Impact::High,
            source_type: "technical_record",
            source_id: record,
            scope_id: Some(scope),
            required_action: Some(AccessAction::ManageTechnical),
            excluded: &[],
            admin_only: false,
            due_on: Some(valid_until.to_owned()),
        },
        &people,
        Some(actor),
    )
    .await?;
    Ok(())
}

/// Registro encerrado, invalidado ou substituído: fim do acompanhamento.
pub(super) async fn record_closed(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    record: Uuid,
    actor: Uuid,
) -> Result<(), AuthError> {
    settle(
        tx,
        tenant,
        &format!("technical_record:{record}:renew"),
        &format!("technical_record:{record}:closed"),
        true,
        Some(actor),
    )
    .await
}

/// Estado das origens e direitos da empresa, carregados uma vez.
pub(crate) struct Gate {
    rights: access::Rights,
    members: BTreeMap<Uuid, (bool, bool)>,
    requests: BTreeSet<Uuid>,
    records: BTreeSet<Uuid>,
    now: DateTime<Utc>,
}

impl Gate {
    pub(crate) async fn load(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Self, AuthError> {
        let now = tx.now().await?;
        let rights = access::rights(tx, tenant).await?;
        let members = tx
            .inbox_members(tenant)
            .await?
            .into_iter()
            .map(|m| (m.user_id, (m.effective, m.role == "administrator")))
            .collect();
        let requests = tx
            .inbox_open_exception_requests(tenant)
            .await?
            .into_iter()
            .collect();
        let records = tx.inbox_open_records(tenant).await?.into_iter().collect();
        Ok(Self {
            rights,
            members,
            requests,
            records,
            now,
        })
    }

    /// A origem ainda pede a ação (pedido não decidido, registro sem substituto).
    fn source_open(&self, item: &StoredInboxItem) -> bool {
        match item.source_type.as_str() {
            "technical_exception" => self.requests.contains(&item.source_id),
            "technical_record" => self.records.contains(&item.source_id),
            _ => true,
        }
    }

    /// A pessoa pode receber agora o dever do item.
    fn person_eligible(&self, item: &StoredInboxItem, user: Uuid) -> bool {
        let Some((effective, admin)) = self.members.get(&user).copied() else {
            return false;
        };
        if !effective || (item.admin_only && !admin) {
            return false;
        }
        match (item.scope_id, item.required_action.as_deref()) {
            (Some(scope), Some(action)) => action_parse(action).is_some_and(|a| {
                let via: &[AccessAction] = match item.source_type.as_str() {
                    "technical_exception" => &TECHNICAL_VIA,
                    "budget_revision" => &BUDGET_VIA,
                    "quotation_decision" => &QUOTATION_VIA,
                    "contract" | "contract_start_order" => &CONTRACT_VIA,
                    "contract_pause" => &PAUSE_VIA,
                    _ => &[],
                };
                self.rights
                    .holds(user, scope, a, &item.excluded_users, via, self.now)
            }),
            (None, None) => true,
            _ => false,
        }
    }

    /// O item aberto continua valendo para o seu destinatário.
    pub(crate) fn deliverable(&self, item: &StoredInboxItem) -> bool {
        item.status == "open"
            && self.source_open(item)
            && self.person_eligible(item, item.recipient_id)
    }

    fn candidates(&self, item: &StoredInboxItem) -> BTreeSet<Uuid> {
        if item.category == "notice" {
            return BTreeSet::new();
        }
        self.members
            .keys()
            .copied()
            .filter(|u| *u != item.recipient_id && self.person_eligible(item, *u))
            .collect()
    }
}

/// Título fixo do aviso, sem dados do objeto.
pub(crate) fn notice_title(category: &str, stage: &str) -> &'static str {
    match (category, stage) {
        ("approval", _) => "Aprovação aguardando você",
        (_, "due_7" | "due_1") => "Lembrete: um prazo se aproxima",
        (_, "due_0") => "Lembrete: um prazo vence hoje",
        (_, s) if s.starts_with("overdue_") => "Lembrete: um prazo venceu",
        (_, "forward") => "Uma pendência foi encaminhada a você",
        ("deadline", _) => "Novo prazo na sua caixa",
        ("task", _) => "Nova tarefa na sua caixa",
        _ => "Novo aviso na sua caixa",
    }
}

/// Corpo fixo do aviso: empresa e categoria, nunca obra, contrato, valor, pessoa,
/// documento ou número de registro.
pub(crate) fn notice_body(organization: &str, category: &str) -> String {
    let what = match category {
        "approval" => "uma aprovação que depende de você",
        "deadline" => "um prazo sob sua responsabilidade",
        "task" => "uma tarefa sob sua responsabilidade",
        _ => "um aviso para você",
    };
    format!(
        "Em {organization}, há {what}. Entre no Canteiro 360 e abra Pendências para ver os detalhes. Se o seu acesso tiver mudado, o item não aparece. Nenhum ato é feito por este aviso."
    )
}

/// Varredura de uma empresa: retira itens que deixaram de valer e grava os lembretes
/// devidos hoje, deduplicados pela etapa.
pub(crate) async fn sweep_tenant(
    tx: &mut AuthTransaction,
    tenant: Uuid,
) -> Result<(u32, u32), AuthError> {
    let mut withdrawn = settle_invitations(tx, tenant, None).await?;
    let mut reminders = 0;
    let today = day(&tx.technical_today().await?).ok_or_else(AuthError::unavailable)?;
    let gate = Gate::load(tx, tenant).await?;
    let mut prefs: BTreeMap<Uuid, BTreeSet<String>> = BTreeMap::new();
    // Revisão 015, M-1: itens em páginas, sem teto de 5.000 por empresa.
    let mut after = None;
    loop {
        let items = tx.inbox_open(tenant, after, SWEEP_ITEMS).await?;
        let Some(last) = items.last() else {
            break;
        };
        after = Some((last.created_at, last.id));
        let full = items.len() >= usize::try_from(SWEEP_ITEMS).unwrap_or(usize::MAX);
        let (r, w) = sweep_page(tx, tenant, &gate, &items, today, &mut prefs).await?;
        reminders += r;
        withdrawn += w;
        if !full {
            break;
        }
    }
    Ok((reminders, withdrawn))
}

const SWEEP_ITEMS: i64 = 2_000;

async fn sweep_page(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    gate: &Gate,
    items: &[StoredInboxItem],
    today: CivilDate,
    prefs: &mut BTreeMap<Uuid, BTreeSet<String>>,
) -> Result<(u32, u32), AuthError> {
    let (mut reminders, mut withdrawn) = (0, 0);
    let ids: Vec<Uuid> = items.iter().map(|i| i.id).collect();
    let deliveries = tx.inbox_deliveries(tenant, &ids).await?;
    for item in items {
        if !gate.deliverable(item) {
            let reason = if gate.source_open(item) {
                "access_revoked"
            } else {
                "source_cancelled"
            };
            if tx
                .inbox_close(tenant, item.id, item.version, "withdrawn", reason, None)
                .await?
            {
                protection::record_job(
                    tx,
                    tenant,
                    AuditDraft::new("inbox_withdrawn", "inbox_item", Some(item.id))
                        .versions(Some(item.version), item.version + 1)
                        .after("motivo", reason),
                )
                .await?;
                withdrawn += 1;
            }
            continue;
        }
        let Some(due) = item.due_on.as_deref().and_then(day) else {
            continue;
        };
        let category = Category::parse(&item.category).unwrap_or(Category::Notice);
        if let std::collections::btree_map::Entry::Vacant(slot) = prefs.entry(item.recipient_id) {
            let quiet: BTreeSet<String> = tx
                .inbox_preferences(tenant, item.recipient_id)
                .await?
                .into_iter()
                .filter(|p| p.quiet)
                .map(|p| p.category)
                .collect();
            slot.insert(quiet);
        }
        let quiet = prefs
            .get(&item.recipient_id)
            .is_some_and(|q| q.contains(category.as_str()));
        if !rules::should_communicate(item.essential, quiet, item.muted) {
            continue;
        }
        let own: Vec<&StoredDelivery> = deliveries
            .iter()
            .filter(|d| d.item_id == item.id.to_string())
            .collect();
        let sent: Vec<Stage> = own.iter().filter_map(|d| Stage::parse(&d.stage)).collect();
        let sent_today = own.iter().any(|d| day(&d.created_day) == Some(today));
        if let Some(stage) = rules::next_stage(Some(due), today, &sent, sent_today) {
            let name = stage.as_str();
            enqueue(
                tx,
                tenant,
                item.recipient_id,
                item.id,
                &name,
                &format!("inbox:{}:{name}", item.id),
            )
            .await?;
            reminders += 1;
        }
    }
    Ok((reminders, withdrawn))
}

struct Labels {
    scopes: BTreeMap<Uuid, String>,
    emails: BTreeMap<Uuid, String>,
}

async fn labels(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Labels, AuthError> {
    let scopes = tx
        .access_scopes(tenant)
        .await?
        .into_iter()
        .map(|s| {
            let kind = match s.kind.as_str() {
                "work" => "Obra",
                "contract" => "Contrato",
                "budget" => "Orçamento",
                "project" => "Projeto",
                _ => "Referência",
            };
            (s.id, format!("{kind}: {}", s.name))
        })
        .collect();
    let emails = tx
        .inbox_members(tenant)
        .await?
        .into_iter()
        .map(|m| (m.user_id, m.email))
        .collect();
    Ok(Labels { scopes, emails })
}

fn communication(item: &StoredInboxItem, deliveries: &[StoredDelivery]) -> (String, String) {
    let own = deliveries.iter().find(|d| d.item_id == item.id.to_string());
    match own {
        None => (
            "none".into(),
            "Sem aviso enviado: a categoria estava silenciada nas suas preferências quando o item foi registrado. O item está na caixa."
                .into(),
        ),
        Some(d) if d.status == "delivered" => (
            "delivered".into(),
            format!(
                "Aviso entregue em {}",
                d.delivered_at.map(br_time).unwrap_or_default()
            ),
        ),
        Some(d) if d.status == "failed" => (
            "failed".into(),
            "Aviso não entregue; a pendência continua aqui.".into(),
        ),
        Some(d) if d.attempts > 0 => (
            "retrying".into(),
            "Aviso aguardando nova tentativa de envio; a pendência já está registrada.".into(),
        ),
        Some(_) => ("queued".into(), "Aviso na fila de envio.".into()),
    }
}

async fn view(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    item: &StoredInboxItem,
    gate: &Gate,
    labels: &Labels,
    deliveries: &[StoredDelivery],
    today: CivilDate,
) -> Result<InboxItemView, AuthError> {
    let category = Category::parse(&item.category).unwrap_or(Category::Notice);
    let impact = Impact::parse(&item.impact).unwrap_or(Impact::Low);
    let due = item.due_on.as_deref().and_then(day);
    let urgency = rules::urgency(due, today);
    let scope = item
        .scope_id
        .and_then(|s| labels.scopes.get(&s).cloned())
        .unwrap_or_default();
    let (title, context, reason, destination, destination_label) = match (
        item.source_type.as_str(),
        category,
    ) {
        ("technical_exception", _) => (
            "Exceção técnica aguardando sua decisão".to_owned(),
            scope.clone(),
            "Você tem Aprovar exceção técnica nesta referência e não pediu a exceção.".to_owned(),
            item.scope_id
                .map(|s| format!("/obrigacoes-tecnicas?referencia={s}")),
            "Abrir Obrigações técnicas para decidir".to_owned(),
        ),
        ("technical_record", _) => {
            let label = tx
                .inbox_record_label(tenant, item.source_id)
                .await?
                .map(|(kind, number)| {
                    let kind = match kind.as_str() {
                        "art" => "ART",
                        "rrt" => "RRT",
                        "license" => "Licença ou alvará",
                        "insurance" => "Seguro",
                        "guarantee" => "Garantia",
                        _ => "CNO",
                    };
                    format!("{kind} {number}")
                })
                .unwrap_or_else(|| "Documento técnico".into());
            (
                format!("Fim da vigência: {label}"),
                scope.clone(),
                "Você tem Gerir obrigações técnicas nesta referência. Renove, substitua ou encerre o registro.".to_owned(),
                item.scope_id
                    .map(|s| format!("/obrigacoes-tecnicas?referencia={s}")),
                "Abrir Obrigações técnicas".to_owned(),
            )
        }
        ("budget_revision", Category::Approval) => (
            "Desaprovação de revisão de orçamento aguardando sua confirmação".to_owned(),
            scope.clone(),
            "Outra pessoa pediu para desfazer a aprovação de uma revisão deste orçamento. A aprovação exigiu mais de uma pessoa; a desaprovação também. Você tem Aprovar orçamento nesta referência e não alterou nem finalizou a revisão.".to_owned(),
            item.scope_id.map(|s| format!("/orcamentos?orcamento={s}")),
            "Abrir Orçamentos para ver o motivo e decidir".to_owned(),
        ),
        ("budget_revision", _) => (
            "Uma aprovação sua de revisão de orçamento foi desfeita".to_owned(),
            scope.clone(),
            "Você aprovou esta revisão. Ela voltou para conferência; o motivo e quem confirmou estão em Orçamentos e no histórico.".to_owned(),
            item.scope_id.map(|s| format!("/orcamentos?orcamento={s}")),
            "Abrir Orçamentos".to_owned(),
        ),
        ("quotation_decision", _) => (
            "Escolha de fornecedor aguardando sua aprovação".to_owned(),
            scope.clone(),
            "Outra pessoa propôs a escolha de um fornecedor neste orçamento. Você tem Aprovar escolha de fornecedor nesta referência, com alçada para o total, e não propôs a escolha. Aprovar não cria contrato.".to_owned(),
            item.scope_id.map(|s| format!("/cotacoes?orcamento={s}")),
            "Abrir Cotações para conferir e decidir".to_owned(),
        ),
        ("contract", _) => (
            "Contrato aguardando formalização".to_owned(),
            scope.clone(),
            "A gestão do contrato enviou o rascunho para formalização. Você tem Formalizar contrato nesta referência, com alçada para o valor, e não editou nem gere o contrato. Confira o instrumento assinado antes de formalizar.".to_owned(),
            item.scope_id.map(|s| format!("/contratos?contrato={s}")),
            "Abrir Contratos para conferir e formalizar".to_owned(),
        ),
        ("contract_start_order", Category::Approval) => (
            "Ordem de início aguardando sua autorização".to_owned(),
            scope.clone(),
            "A gestão do contrato preparou a ordem de início da execução. Você tem Formalizar contrato nesta referência, com alçada para o valor, e não preparou a ordem nem gere o contrato. Confira o resumo, o documento assinado e as pendências antes de autorizar.".to_owned(),
            item.scope_id.map(|s| format!("/contratos?contrato={s}#ordem-inicio")),
            "Abrir a ordem de início para conferir e autorizar".to_owned(),
        ),
        ("contract_start_order", _) => (
            "Execução do contrato iniciada".to_owned(),
            scope.clone(),
            "A ordem de início foi autorizada e a situação do contrato passou para Em andamento. Você é gestor deste contrato; o início, o término e quem autorizou estão na ordem de início e no histórico.".to_owned(),
            item.scope_id.map(|s| format!("/contratos?contrato={s}#ordem-inicio")),
            "Abrir a ordem de início".to_owned(),
        ),
        ("contract_pause", Category::Task) => (
            "Registro de ajuste aprovado aguardando aplicação".to_owned(),
            scope.clone(),
            "O registro de ajuste de prazo foi aprovado. Você gere este contrato: aplique o registro ao prazo formal quando o cronograma aprovado cobrir o novo término. Até a aplicação, o prazo formal continua o anterior e a vigência não muda.".to_owned(),
            item.scope_id.map(|s| format!("/contratos?contrato={s}#paralisacao")),
            "Abrir a paralisação para aplicar o registro".to_owned(),
        ),
        ("contract_pause", _) => (
            "Paralisação do contrato aguardando sua decisão".to_owned(),
            scope.clone(),
            "A gestão do contrato preparou um ato de paralisação, retomada ou ajuste de prazo. Você pode decidir nesta referência e não preparou o ato nem gere o contrato. Confira o termo assinado, as datas e as pendências antes de decidir.".to_owned(),
            item.scope_id.map(|s| format!("/contratos?contrato={s}#paralisacao")),
            "Abrir a paralisação para conferir e decidir".to_owned(),
        ),
        ("invitation", Category::Notice) => {
            let email = tx
                .inbox_invitation(tenant, item.source_id)
                .await?
                .map(|(e, _)| e)
                .unwrap_or_default();
            (
                "Convite aceito".to_owned(),
                format!("{email} aceitou o convite e entrou na empresa."),
                "Você criou este convite.".to_owned(),
                Some("/organizacoes".to_owned()),
                "Abrir Empresas".to_owned(),
            )
        }
        _ => {
            let email = tx
                .inbox_invitation(tenant, item.source_id)
                .await?
                .map(|(e, _)| e)
                .unwrap_or_default();
            (
                "Convite aguardando aceite".to_owned(),
                format!("Convite para {email}."),
                "Você criou este convite. Se a pessoa não aceitar até o vencimento, crie outro."
                    .to_owned(),
                Some("/organizacoes".to_owned()),
                "Abrir Empresas".to_owned(),
            )
        }
    };
    let (state, communication_text) = communication(item, deliveries);
    let status = ItemStatus::parse(&item.status).unwrap_or(ItemStatus::Withdrawn);
    let open = status == ItemStatus::Open;
    // O motivo de ser da pessoa só vale para o item aberto (revisão 015, M-4).
    let reason = if open {
        reason
    } else {
        closed_reason_text(status, item.closed_reason.as_deref()).to_owned()
    };
    let candidates = if open && category != Category::Notice {
        gate.candidates(item)
            .into_iter()
            .filter_map(|u| {
                labels.emails.get(&u).map(|e| Choice {
                    value: u.to_string(),
                    label: e.clone(),
                })
            })
            .collect()
    } else {
        vec![]
    };
    let essential = item.essential;
    Ok(InboxItemView {
        id: item.id.to_string(),
        version: item.version,
        link: format!("/pendencias/{tenant}/{}", item.id),
        category: category.as_str().into(),
        category_label: category.label().into(),
        impact_label: impact.label().into(),
        essential,
        title,
        context,
        reason,
        due_text: urgency.text(due),
        group: rules::group_title(
            &PriorityFacts {
                category,
                impact,
                due,
                created: item.created_at.timestamp(),
            },
            today,
        )
        .into(),
        occurrences_text: (item.occurrences > 1).then(|| {
            format!(
                "Repetido {} vezes; última ocorrência em {}.",
                item.occurrences,
                br_time(item.last_event_at)
            )
        }),
        forwarded_text: item.forwarded_by.map(|by| {
            let who = labels
                .emails
                .get(&by)
                .cloned()
                .unwrap_or_else(|| "Outra pessoa".into());
            match &item.forward_note {
                Some(note) => format!("Encaminhado por {who}: {note}"),
                None => format!("Encaminhado por {who}."),
            }
        }),
        recorded_text: format!("Registrada na sua caixa em {}.", br_date(&item.created_day)),
        communication_text,
        communication_state: state,
        destination,
        destination_label,
        status: item.status.clone(),
        status_label: match status {
            ItemStatus::Open if item.muted => "Aberta, lembretes silenciados",
            ItemStatus::Open => "Aberta",
            ItemStatus::Resolved => "Resolvida",
            ItemStatus::Withdrawn if item.closed_reason.as_deref() == Some("access_revoked") => {
                "Retirada porque o seu acesso mudou"
            }
            ItemStatus::Withdrawn => "Retirada porque a origem foi cancelada ou mudou",
            ItemStatus::Forwarded => "Encaminhada",
            ItemStatus::Dismissed => "Lida",
        }
        .into(),
        muted: item.muted,
        // Aviso informativo não tem prazo nem lembrete: basta marcá-lo como lido.
        can_mute: open && !essential && category != Category::Notice,
        mute_note: if essential {
            InboxError::EssentialCannotBeMuted.to_string()
        } else {
            String::new()
        },
        can_dismiss: open && category == Category::Notice,
        can_forward: open && category != Category::Notice,
        forward_hint: (open && category != Category::Notice && candidates.is_empty()).then(|| {
            if item.admin_only {
                "Só outro administrador da empresa pode receber este acompanhamento, e não há outro administrador agora."
            } else {
                "Ninguém mais pode resolver este item agora. Para encaminhar, um administrador precisa dar a outra pessoa a permissão necessária."
            }
            .to_owned()
        }),
        forward_candidates: candidates,
    })
}

fn closed_reason_text(status: ItemStatus, reason: Option<&str>) -> &'static str {
    match (status, reason) {
        (ItemStatus::Resolved, _) => "A origem foi resolvida na tela do módulo.",
        (ItemStatus::Withdrawn, Some("access_revoked")) => {
            "Você deixou de ter o acesso que este item pedia."
        }
        (ItemStatus::Withdrawn, _) => "A origem foi cancelada ou deixou de pedir esta ação.",
        (ItemStatus::Forwarded, _) => "Você encaminhou este item a outra pessoa.",
        _ => "Você marcou este aviso como lido.",
    }
}

/// Item encerrado de quem perdeu o acesso à origem: sem obra, número, e-mail, destino,
/// recado nem motivo antigo (revisão 015, I-1).
fn redacted(full: InboxItemView) -> InboxItemView {
    InboxItemView {
        title: match full.status.as_str() {
            "withdrawn" => "Pendência retirada",
            "forwarded" => "Pendência encaminhada",
            "dismissed" => "Aviso lido",
            _ => "Pendência encerrada",
        }
        .into(),
        context: "Os detalhes não aparecem porque o seu acesso à origem mudou.".into(),
        destination: None,
        destination_label: String::new(),
        forwarded_text: None,
        occurrences_text: None,
        forward_candidates: vec![],
        forward_hint: None,
        ..full
    }
}

fn preference_views(
    stored: &[canteiro_persistence::inbox::StoredPreference],
) -> Vec<PreferenceView> {
    Category::ALL
        .into_iter()
        .map(|c| {
            let saved = stored.iter().find(|p| p.category == c.as_str());
            PreferenceView {
                category: c.as_str().into(),
                label: c.label().into(),
                quiet: saved.is_some_and(|p| p.quiet),
                version: saved.map_or(0, |p| p.version),
                toggle_label: match c {
                    Category::Notice => "Silenciar avisos informativos".into(),
                    other => format!(
                        "Silenciar avisos não essenciais de {}",
                        other.label().to_lowercase()
                    ),
                },
                note: match c {
                    Category::Approval => "Aprovações são essenciais: continuam gerando aviso mesmo com a categoria silenciada.",
                    Category::Deadline => "Prazos que bloqueiam uma etapa ou de impacto alto continuam gerando aviso.",
                    Category::Task => "Tarefas que bloqueiam uma etapa continuam gerando aviso.",
                    Category::Notice => "Avisos informativos ficam só na caixa quando silenciados.",
                }
                .into(),
            }
        })
        .collect()
}

async fn inbox_state(tx: &mut AuthTransaction, actor: &Actor) -> Result<InboxState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let today_text = tx.technical_today().await?;
    let today = day(&today_text).ok_or_else(AuthError::unavailable)?;
    let mut state = InboxState {
        organization: None,
        context_version: selection.generation,
        today: br_date(&today_text),
        counts: InboxCounts::default(),
        groups: vec![],
        closed: vec![],
        preferences: preference_views(&[]),
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    if tx
        .org_member(tenant, actor.id)
        .await?
        .is_none_or(|m| !m.effective)
    {
        return Ok(state);
    }
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(InboxOrganization {
        id: tenant.to_string(),
        name: org.name.clone(),
    });
    let gate = Gate::load(tx, tenant).await?;
    let labels = labels(tx, tenant).await?;
    let items = tx.inbox_items_for(tenant, actor.id, 20).await?;
    let ids: Vec<Uuid> = items.iter().map(|i| i.id).collect();
    let deliveries = tx.inbox_deliveries(tenant, &ids).await?;
    type Ranked<'a> = (&'a StoredInboxItem, (u8, u8, Option<CivilDate>, i64));
    let mut open: Vec<Ranked> = items
        .iter()
        .filter(|i| i.status == "open" && gate.deliverable(i))
        .map(|i| {
            let facts = PriorityFacts {
                category: Category::parse(&i.category).unwrap_or(Category::Notice),
                impact: Impact::parse(&i.impact).unwrap_or(Impact::Low),
                due: i.due_on.as_deref().and_then(day),
                created: i.created_at.timestamp(),
            };
            (i, rules::priority_key(&facts, today))
        })
        .collect();
    open.sort_by_key(|(_, k)| *k);
    let mut groups: Vec<InboxGroup> = vec![];
    for (item, _) in open {
        let v = view(tx, tenant, item, &gate, &labels, &deliveries, today).await?;
        state.counts.open += 1;
        if v.group == "Vencidas" {
            state.counts.overdue += 1;
        }
        if v.muted {
            state.counts.muted += 1;
        }
        match groups.iter_mut().find(|g| g.title == v.group) {
            Some(g) => g.items.push(v),
            None => groups.push(InboxGroup {
                title: v.group.clone(),
                items: vec![v],
            }),
        }
    }
    state.groups = groups;
    // Revisão 015, I-1: o item encerrado só mostra título, contexto e destino a quem ainda
    // tem acesso à origem; os demais recebem um texto genérico.
    for item in items.iter().filter(|i| i.status != "open") {
        let full = view(tx, tenant, item, &gate, &labels, &deliveries, today).await?;
        state.closed.push(if gate.person_eligible(item, actor.id) {
            full
        } else {
            redacted(full)
        });
    }
    state.preferences = preference_views(&tx.inbox_preferences(tenant, actor.id).await?);
    Ok(state)
}

impl AuthService {
    pub async fn inbox_context(&self, token: &str) -> Result<InboxResponse, AuthError> {
        self.limit("inbox-context", token, 120, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = inbox_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(InboxResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
        })
    }

    /// Contagem para o cabeçalho, na empresa selecionada.
    pub async fn inbox_summary(&self, token: &str) -> Result<InboxSummary, AuthError> {
        self.limit("inbox-context", token, 120, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = inbox_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(InboxSummary {
            open: state.counts.open,
            overdue: state.counts.overdue,
        })
    }

    /// Destino do link de um item. Só lê. Inexistente, de outra pessoa, fechado ou sem
    /// acesso recebe a mesma resposta.
    pub async fn inbox_item(
        &self,
        token: &str,
        organization_id: &str,
        item_id: &str,
    ) -> Result<InboxItemResponse, AuthError> {
        self.limit("inbox-context", token, 120, 60).await?;
        let (Ok(tenant), Ok(target)) = (Uuid::parse_str(organization_id), Uuid::parse_str(item_id))
        else {
            return Err(unavailable_item());
        };
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        tx.org_set_tenant(tenant).await?;
        let member = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective);
        let Some(_) = member else {
            return Err(unavailable_item());
        };
        let Some(org) = tx.org_get(tenant, false).await? else {
            return Err(unavailable_item());
        };
        if selection.tenant_id != Some(tenant) {
            return Err(AuthError::new(
                AuthErrorKind::Conflict,
                "inbox_other_organization",
                format!(
                    "Este item pertence a {}. Selecione essa empresa em Empresas para abri-lo. Nada foi alterado.",
                    org.name
                ),
            ));
        }
        let gate = Gate::load(&mut tx, tenant).await?;
        let item = tx
            .inbox_item(tenant, target, false)
            .await?
            .filter(|i| i.recipient_id == actor.id && gate.deliverable(i))
            .ok_or_else(unavailable_item)?;
        let today = day(&tx.technical_today().await?).ok_or_else(AuthError::unavailable)?;
        let labels = labels(&mut tx, tenant).await?;
        let deliveries = tx.inbox_deliveries(tenant, &[item.id]).await?;
        let view = view(&mut tx, tenant, &item, &gate, &labels, &deliveries, today).await?;
        tx.commit().await?;
        Ok(InboxItemResponse {
            item: view,
            organization: InboxOrganization {
                id: tenant.to_string(),
                name: org.name,
            },
            csrf: self.csrf(token),
        })
    }

    pub async fn inbox_execute(
        &self,
        token: &str,
        command: InboxCommand,
        operation_key: Option<Uuid>,
    ) -> Result<InboxResponse, AuthError> {
        self.limit("inbox-command", token, 120, 60).await?;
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
        tx.org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        let act = match &command {
            InboxCommand::Forward { .. } => "inbox.command",
            InboxCommand::Mute { .. } => "inbox.command",
            InboxCommand::Unmute { .. } => "inbox.command",
            InboxCommand::Dismiss { .. } => "inbox.command",
            InboxCommand::SetPreference { .. } => "inbox.command",
        };
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            let state = inbox_state(&mut tx, &actor).await?;
            tx.commit().await?;
            return Ok(InboxResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
            });
        }
        let (message, subject) = apply(&mut tx, &actor, tenant, &command).await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: None,
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            None,
            Some("inbox_item"),
            subject,
        )
        .await?;
        let state = inbox_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(InboxResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
        })
    }
}

/// Item aberto da própria pessoa, ainda válido, na versão esperada.
async fn own_item(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    item_id: &str,
    version: i64,
) -> Result<(StoredInboxItem, Gate), AuthError> {
    let target = Uuid::parse_str(item_id).map_err(|_| unavailable_item())?;
    let gate = Gate::load(tx, tenant).await?;
    let item = tx
        .inbox_item(tenant, target, true)
        .await?
        .filter(|i| i.recipient_id == actor.id)
        .ok_or_else(unavailable_item)?;
    if item.status == "open" && !gate.deliverable(&item) {
        return Err(unavailable_item());
    }
    if item.version != version {
        return Err(item_changed());
    }
    Ok((item, gate))
}

fn facts(item: &StoredInboxItem) -> (ItemStatus, Category, Impact) {
    (
        ItemStatus::parse(&item.status).unwrap_or(ItemStatus::Withdrawn),
        Category::parse(&item.category).unwrap_or(Category::Notice),
        Impact::parse(&item.impact).unwrap_or(Impact::Low),
    )
}

async fn apply(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    command: &InboxCommand,
) -> Result<(String, Option<Uuid>), AuthError> {
    match command {
        InboxCommand::Forward {
            item_id,
            item_version,
            to_user_id,
            note,
            ..
        } => {
            let (item, gate) = own_item(tx, actor, tenant, item_id, *item_version).await?;
            let (status, category, impact) = facts(&item);
            rules::transition(status, category, impact, InboxAct::Forward).map_err(rule)?;
            let to = Uuid::parse_str(to_user_id)
                .map_err(|_| invalid("Escolha a pessoa que vai receber o item."))?;
            if to == actor.id {
                return Err(rule(InboxError::ForwardToSelf));
            }
            if !gate.candidates(&item).contains(&to) {
                return Err(AuthError::new(
                    AuthErrorKind::InvalidInput,
                    "forward_not_eligible",
                    "Esta pessoa não pode resolver este item nesta referência. Escolha alguém da lista, que tem o mesmo ato e não está impedido, ou peça ao administrador o vínculo necessário. Nada foi gravado.",
                ));
            }
            let note = note.trim();
            let note = (!note.is_empty()).then_some(note);
            if note.is_some_and(|n| !(3..=500).contains(&n.chars().count())) {
                return Err(invalid(
                    "A observação do encaminhamento tem de 3 a 500 caracteres.",
                ));
            }
            if !tx
                .inbox_close(
                    tenant,
                    item.id,
                    item.version,
                    "forwarded",
                    "forwarded",
                    Some(to),
                )
                .await?
            {
                return Err(item_changed());
            }
            let raised = tx
                .inbox_raise(
                    tenant,
                    &NewInboxItem {
                        recipient: to,
                        duty_key: &item.duty_key,
                        category: &item.category,
                        impact: &item.impact,
                        essential: item.essential,
                        source_type: &item.source_type,
                        source_id: item.source_id,
                        scope_id: item.scope_id,
                        required_action: item.required_action.as_deref(),
                        excluded_users: &item.excluded_users,
                        admin_only: item.admin_only,
                        due_on: item.due_on.as_deref(),
                        forwarded_by: Some(actor.id),
                        forward_note: note,
                    },
                )
                .await?;
            let (target, existed) = match raised {
                Raised::Created(t) => (t, false),
                Raised::Repeated(t) => (t, true),
            };
            enqueue(
                tx,
                tenant,
                to,
                target,
                "forward",
                &format!("inbox:{target}:forward:{}", item.id),
            )
            .await?;
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("inbox_forwarded", "inbox_item", Some(item.id))
                    .scope(item.scope_id)
                    .versions(Some(item.version), item.version + 1)
                    .after("para", to.to_string())
                    .after("observacao", note.unwrap_or_default()),
            )
            .await?;
            Ok((
                if existed {
                    "Item encaminhado. A pessoa já tinha este item na caixa e recebeu um novo aviso. O encaminhamento não transfere autoridade: o ato continua conferido na tela do módulo."
                } else {
                    "Item encaminhado. Ele saiu da sua caixa e foi para a da pessoa escolhida. O encaminhamento não transfere autoridade: o ato continua conferido na tela do módulo."
                }
                .into(),
                Some(item.id),
            ))
        }
        InboxCommand::Mute {
            item_id,
            item_version,
            ..
        }
        | InboxCommand::Unmute {
            item_id,
            item_version,
            ..
        } => {
            let mute = matches!(command, InboxCommand::Mute { .. });
            let (item, _) = own_item(tx, actor, tenant, item_id, *item_version).await?;
            let (status, category, impact) = facts(&item);
            rules::transition(
                status,
                category,
                impact,
                if mute {
                    InboxAct::Mute
                } else {
                    InboxAct::Unmute
                },
            )
            .map_err(rule)?;
            if !tx
                .inbox_set_muted(tenant, item.id, item.version, mute)
                .await?
            {
                return Err(item_changed());
            }
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new(
                    if mute { "inbox_muted" } else { "inbox_unmuted" },
                    "inbox_item",
                    Some(item.id),
                )
                .scope(item.scope_id)
                .versions(Some(item.version), item.version + 1),
            )
            .await?;
            Ok((
                if mute {
                    "Lembretes silenciados. O item continua na sua caixa e você pode retomá-los quando quiser."
                } else {
                    "Lembretes retomados para este item."
                }
                .into(),
                Some(item.id),
            ))
        }
        InboxCommand::Dismiss {
            item_id,
            item_version,
            ..
        } => {
            let (item, _) = own_item(tx, actor, tenant, item_id, *item_version).await?;
            let (status, category, impact) = facts(&item);
            rules::transition(status, category, impact, InboxAct::Dismiss).map_err(rule)?;
            if !tx
                .inbox_close(tenant, item.id, item.version, "dismissed", "read", None)
                .await?
            {
                return Err(item_changed());
            }
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("inbox_dismissed", "inbox_item", Some(item.id))
                    .versions(Some(item.version), item.version + 1),
            )
            .await?;
            Ok(("Aviso marcado como lido.".into(), Some(item.id)))
        }
        InboxCommand::SetPreference {
            category,
            quiet,
            expected_version,
            ..
        } => {
            let category = Category::parse(category)
                .ok_or_else(|| invalid("Escolha uma categoria de avisos."))?;
            if !tx
                .inbox_put_preference(
                    tenant,
                    actor.id,
                    category.as_str(),
                    *quiet,
                    *expected_version,
                )
                .await?
            {
                return Err(item_changed());
            }
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("inbox_preference_changed", "notification_preference", None)
                    .after("categoria", category.as_str())
                    .after("silenciada", *quiet),
            )
            .await?;
            Ok((
                if *quiet {
                    format!(
                        "{} silenciados: itens não essenciais desta categoria ficam só na caixa, sem aviso. Itens essenciais continuam gerando aviso.",
                        category.label()
                    )
                } else {
                    format!("{}: avisos retomados.", category.label())
                },
                None,
            ))
        }
    }
}
