//! Cotações privadas e seleção de fornecedores (issue 22; ORC23; decisão 0020).
//!
//! - a solicitação parte de uma revisão finalizada ou aprovada do orçamento e guarda a
//!   fotografia dos serviços escolhidos; a planilha para proposta deriva dela (ORC23);
//! - quem conduz: Conduzir cotação no orçamento (orçamentista); quem aprova a escolha:
//!   Aprovar escolha de fornecedor (aprovador), com alçada para o total, verificação em
//!   duas etapas e sem ter proposto, sem responder por fornecedor e sem ligação por
//!   delegação com quem propôs; o administrador não recebe esses atos automaticamente;
//! - quem responde por fornecedor é pessoa da empresa sem vínculo no orçamento e só
//!   alcança o próprio convite: todo pedido fora dele recebe a mesma resposta;
//! - proposta enviada não muda: a nova versão substitui a anterior, que fica guardada;
//!   o conteúdo das propostas só aparece a quem conduz depois do encerramento;
//! - o quadro é calculado a cada leitura; proposta com item faltante sem equalização fica
//!   fora da classificação, com alerta; a comparação confirmada fica valendo só enquanto o
//!   escopo da revisão não muda;
//! - a escolha aprovada fica pronta para contrato, que não é criado aqui.
use super::*;
use crate::auth::organizations::inbox;
use canteiro_contracts::parties::Choice;
use canteiro_contracts::quotations::*;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::decimal::{Money, Quantity, UnitPrice};
use canteiro_domain::parties::{Capabilities, Capability};
use canteiro_domain::quotation::{
    self as rules, Criterion, DecisionState, Divergence, EqualizationMethod, LineStatus,
    QuotationError, RequestState,
};
use canteiro_persistence::budgets::{
    StoredBudget, StoredBudgetItem, StoredBudgetRevision, StoredVariation,
};
use canteiro_persistence::catalogs::Saved;
use canteiro_persistence::quotations::*;
use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

const ENTITY: &str = "quotation_request";

fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Forbidden, code, message)
}
/// Mesma resposta para orçamento ou cotação inexistente, de outra empresa ou fora do acesso.
fn unavailable() -> AuthError {
    forbidden(
        "quotation_unavailable",
        "Orçamento ou cotação não encontrado ou fora do seu acesso. Atualize a lista; se precisar, peça ao administrador o ato Conduzir cotação ou Aprovar escolha de fornecedor neste orçamento. Nada foi gravado.",
    )
}
/// Única resposta de recusa para quem responde por fornecedor fora do próprio convite.
fn not_found() -> AuthError {
    forbidden(
        "quotation_not_found",
        "Cotação não encontrada para sua conta. Atualize a página. Nada foi gravado.",
    )
}
fn manage_denied() -> AuthError {
    forbidden(
        "quotation_manage_denied",
        "Sua conta não conduz cotações neste orçamento. Peça ao administrador um vínculo de Orçamentista com o ato Conduzir cotação. Nada foi gravado.",
    )
}
fn approve_denied() -> AuthError {
    forbidden(
        "selection_approve_denied",
        "Decidir a escolha exige vínculo vigente de Aprovador com o ato Aprovar escolha de fornecedor neste orçamento. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}
fn mfa_required() -> AuthError {
    forbidden(
        "mfa_required",
        "Aprovar ou recusar a escolha de fornecedor exige a verificação em duas etapas. Ative e confirme na página de acesso e volte para decidir. Nada foi gravado.",
    )
}
fn registry_denied() -> AuthError {
    forbidden(
        "quotation_registry_denied",
        "Para escolher o fornecedor convidado, sua conta precisa também consultar os cadastros da empresa. Peça essa capacidade ao administrador. Nada foi gravado.",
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
        "A cotação foi alterada por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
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
fn rule(error: QuotationError) -> AuthError {
    match error {
        QuotationError::UnknownItem
        | QuotationError::RepeatedItem
        | QuotationError::MissingPrice
        | QuotationError::NothingQuoted
        | QuotationError::Overflow
        | QuotationError::ManualRequired
        | QuotationError::ReasonsRequired
        | QuotationError::NotLowestReasonRequired
        | QuotationError::SingleProposalReasonRequired => input(&error.to_string()),
        _ => conflict("quotation_rule", &error.to_string()),
    }
}
fn origin_changed() -> AuthError {
    conflict(
        "quotation_origin_changed",
        "A revisão do orçamento cotada voltou para conferência ou foi desaprovada depois que a cotação foi criada. Mesmo finalizada de novo, a escolha desta cotação não vira contrato, e por isso não é proposta nem aprovada. Recuse a escolha pendente, se houver, e faça nova cotação a partir da revisão atual do orçamento. Nada foi gravado.",
    )
}
fn scope_revised() -> AuthError {
    conflict(
        "scope_revised",
        "O escopo da revisão mudou depois que a cotação foi criada (nova revisão, devolução ou serviço alterado). A comparação antiga não vale para escolher. Abra uma nova rodada a partir da revisão atual. Nada foi gravado.",
    )
}
fn comparison_changed() -> AuthError {
    conflict(
        "comparison_changed",
        "O quadro mudou depois que você o abriu (proposta, equalização ou validade). Atualize, confira o quadro de novo e repita. Nada foi gravado.",
    )
}
fn refused() -> AuthError {
    conflict(
        "quotation_refused",
        "A situação da cotação não permite este ato agora. Atualize a página para ver a situação atual. Nada foi gravado.",
    )
}
fn hash_of(text: &str) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(text.as_bytes()))
}
fn brasilia() -> FixedOffset {
    FixedOffset::west_opt(3 * 3600).expect("fuso fixo de Brasília")
}
/// `AAAA-MM-DDTHH:MM` no horário de Brasília (UTC-3, sem horário de verão).
fn deadline(value: &str) -> Result<DateTime<Utc>, AuthError> {
    let naive = NaiveDateTime::parse_from_str(value.trim(), "%Y-%m-%dT%H:%M")
        .map_err(|_| input("Informe o prazo de envio com data e hora, no horário de Brasília."))?;
    brasilia()
        .from_local_datetime(&naive)
        .single()
        .map(|d| d.with_timezone(&Utc))
        .ok_or_else(|| input("Confira a data e a hora do prazo de envio."))
}
fn deadline_input(at: Option<DateTime<Utc>>) -> String {
    at.map(|d| {
        d.with_timezone(&brasilia())
            .format("%Y-%m-%dT%H:%M")
            .to_string()
    })
    .unwrap_or_default()
}
fn deadline_label(at: Option<DateTime<Utc>>) -> String {
    at.map(|d| {
        d.with_timezone(&brasilia())
            .format("%d/%m/%Y às %H:%M (horário de Brasília)")
            .to_string()
    })
    .unwrap_or_else(|| "Prazo ainda não definido".into())
}
fn instant_label(at: DateTime<Utc>) -> String {
    at.with_timezone(&brasilia())
        .format("%d/%m/%Y %H:%M")
        .to_string()
}
fn date(value: &str) -> Result<CivilDate, AuthError> {
    CivilDate::from_str(value).map_err(|_| AuthError::unavailable())
}
fn money(value: &str) -> Result<Money, AuthError> {
    value.parse().map_err(|_| AuthError::unavailable())
}
/// Texto de uma linha (sem quebras) com limites.
fn line_text(value: &str, low: usize, high: usize, message: &str) -> Result<String, AuthError> {
    let v = value.trim();
    let n = v.chars().count();
    if (low..=high).contains(&n) && !v.chars().any(char::is_control) {
        Ok(v.to_owned())
    } else {
        Err(input(message))
    }
}
/// Texto livre com quebras de linha, até `high` caracteres.
fn free_text(value: &str, high: usize, message: &str) -> Result<String, AuthError> {
    let v = value.trim();
    if v.chars().count() <= high && !v.chars().any(|c| c.is_control() && c != '\n') {
        Ok(v.to_owned())
    } else {
        Err(input(message))
    }
}
fn days(value: &str, message: &str) -> Result<Option<i32>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    match v.parse::<i32>() {
        Ok(d) if (1..=3660).contains(&d) => Ok(Some(d)),
        _ => Err(input(message)),
    }
}
fn request_state(q: &StoredQuotation) -> RequestState {
    RequestState::parse(&q.state).unwrap_or(RequestState::Cancelled)
}

/// Fatos lidos da solicitação para tela, quadro e atos.
struct Loaded {
    sealed: bool,
    request: StoredQuotation,
    items: Vec<StoredQuotationItem>,
    prices: BTreeMap<Uuid, UnitPrice>,
    invitations: Vec<StoredInvitation>,
    proposals: Vec<StoredProposal>,
    lines: Vec<StoredLine>,
    documents: Vec<StoredProposalDocument>,
    equalizations: Vec<StoredEqualization>,
    decisions: Vec<StoredDecision>,
    stale: bool,
    /// A revisão cotada voltou para conferência ou foi desaprovada depois da criação da
    /// cotação (revisão 025-fix, I-1). Só para quem conduz ou aprova.
    origin_changed: bool,
}

/// `buyer`: leitura de quem conduz ou aprova. Antes do encerramento efetivo do recebimento
/// (também em rodada substituída ou cancelada sem encerrar) as propostas ficam lacradas:
/// só quem enviou, a versão e quando, sem linhas nem documentos (revisão 022, B1). O banco
/// repete o lacre por linha.
async fn load(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    request: StoredQuotation,
    buyer: bool,
) -> Result<Loaded, AuthError> {
    let id = request.id;
    let sealed = buyer && request.closed_at.is_none();
    let items = tx.quotation_items(tenant, id).await?;
    let prices = tx
        .quotation_item_prices(tenant, id)
        .await?
        .into_iter()
        .map(|(i, p)| Ok((i, p.parse().map_err(|_| AuthError::unavailable())?)))
        .collect::<Result<_, AuthError>>()?;
    let invitations = tx.quotation_invitations(tenant, id).await?;
    let (proposals, lines, documents) = if sealed {
        (tx.quotation_receipts(tenant, id).await?, vec![], vec![])
    } else {
        (
            tx.quotation_proposals(tenant, id).await?,
            tx.quotation_lines(tenant, id).await?,
            tx.quotation_proposal_documents(tenant, id).await?,
        )
    };
    let equalizations = tx.quotation_equalizations(tenant, id).await?;
    let decisions = tx.quotation_decisions(tenant, id).await?;
    let stale = tx.quotation_stale(tenant, id).await?;
    let origin_changed = buyer && !tx.quotation_request_origin_intact(tenant, id).await?;
    Ok(Loaded {
        sealed,
        request,
        items,
        prices,
        invitations,
        proposals,
        lines,
        documents,
        equalizations,
        decisions,
        stale,
        origin_changed,
    })
}

impl Loaded {
    fn domain_items(&self) -> Result<Vec<rules::Item>, AuthError> {
        self.items
            .iter()
            .map(|i| {
                Ok(rules::Item {
                    id: i.id,
                    quantity: i
                        .quantity
                        .parse::<Quantity>()
                        .map_err(|_| AuthError::unavailable())?,
                    internal_unit_price: self.prices.get(&i.id).copied(),
                })
            })
            .collect()
    }
    /// Propostas vigentes de convites ativos: convite declinado ou retirado sai do quadro e
    /// da escolha (revisão 022, I1).
    fn current(&self) -> Vec<&StoredProposal> {
        self.proposals
            .iter()
            .filter(|p| {
                p.state == "submitted"
                    && self
                        .invitation(p.invitation_id)
                        .is_some_and(|i| i.state == "invited")
            })
            .collect()
    }
    fn lines_of(&self, proposal: Uuid) -> Result<Vec<rules::Line>, AuthError> {
        self.lines
            .iter()
            .filter(|l| l.proposal_id == proposal)
            .map(|l| {
                Ok(rules::Line {
                    item_id: l.item_id,
                    status: LineStatus::parse(&l.status).ok_or_else(AuthError::unavailable)?,
                    unit_price: l
                        .unit_price
                        .as_deref()
                        .map(|v| v.parse().map_err(|_| AuthError::unavailable()))
                        .transpose()?,
                    total: l.line_total.as_deref().map(money).transpose()?,
                })
            })
            .collect()
    }
    fn invitation(&self, id: Uuid) -> Option<&StoredInvitation> {
        self.invitations.iter().find(|i| i.id == id)
    }
    fn supplier_of(&self, proposal: &StoredProposal) -> String {
        self.invitation(proposal.invitation_id)
            .map(|i| i.supplier_name.clone())
            .unwrap_or_default()
    }
    fn responders(&self) -> Vec<Uuid> {
        self.invitations.iter().map(|i| i.responder_id).collect()
    }
    fn live_decision(&self) -> Option<&StoredDecision> {
        self.decisions
            .iter()
            .find(|d| d.state == "pending" || d.state == "approved")
    }

    /// Quadro e o resumo do que ele compara (propostas vigentes, linhas, equalizações).
    fn comparison(&self, today: CivilDate) -> Result<(rules::Comparison, String), AuthError> {
        let current = self.current();
        let mut facts = Vec::with_capacity(current.len());
        let mut material = format!("{}|{}\n", rules::RULESET, self.request.id);
        for i in &self.items {
            material.push_str(&format!("item|{}|{}\n", i.id, i.quantity));
        }
        let mut ordered = current.clone();
        ordered.sort_by_key(|p| p.id);
        for p in ordered {
            let lines = self.lines_of(p.id)?;
            let declared = p.declared_total.as_deref().map(money).transpose()?;
            let computed = money(&p.computed_total)?;
            material.push_str(&format!(
                "proposta|{}|{}|{}|{}|{}|{}\n",
                p.id,
                p.number,
                computed,
                p.valid_until,
                p.execution_days,
                declared.map(|d| d.to_string()).unwrap_or_default()
            ));
            let mut sorted = lines.clone();
            sorted.sort_by_key(|l| l.item_id);
            for l in &sorted {
                material.push_str(&format!(
                    "linha|{}|{}|{}|{}\n",
                    l.item_id,
                    l.status.as_str(),
                    l.unit_price.map(|v| v.to_string()).unwrap_or_default(),
                    l.total.map(|v| v.to_string()).unwrap_or_default()
                ));
            }
            facts.push(rules::ProposalFacts {
                id: p.id,
                lines,
                execution_days: p.execution_days,
                valid_until: date(&p.valid_until)?,
                declared_total: declared,
            });
        }
        let mut equalized = BTreeMap::new();
        let mut eq: Vec<&StoredEqualization> = self.equalizations.iter().collect();
        eq.sort_by_key(|e| (e.proposal_id, e.item_id));
        for e in eq {
            let amount = money(&e.amount)?;
            material.push_str(&format!(
                "equalizacao|{}|{}|{}|{}|{}\n",
                e.proposal_id, e.item_id, e.method, amount, e.reason
            ));
            equalized.insert((e.proposal_id, e.item_id), amount);
        }
        material.push_str(&format!("hoje|{today}\n"));
        let comparison =
            rules::compare(&facts, &equalized, self.request.requested_days, today).map_err(rule)?;
        Ok((comparison, hash_of(&material)))
    }
}

/// Atos da pessoa no orçamento agora. O administrador não recebe atos de cotação.
async fn abilities(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    budget: Uuid,
) -> Result<QuotationAbilities, AuthError> {
    let now = tx.now().await?;
    let acts = access::actions_on(tx, tenant, actor, budget, now).await?;
    Ok(QuotationAbilities {
        manage: acts.contains(&AccessAction::ManageQuotation),
        approve: acts.contains(&AccessAction::ApproveSupplierSelection),
    })
}

async fn registry(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    own: &StoredMember,
) -> Result<bool, AuthError> {
    let administrator = own.role == "administrator" && actor.mfa;
    let granted: Vec<Capability> = tx
        .party_capabilities(tenant, actor.id)
        .await?
        .iter()
        .filter_map(|c| Capability::parse(c))
        .collect();
    Ok(Capabilities::resolve(&granted, administrator, actor.mfa).view)
}

/// Quem responde por fornecedor só lê e age enquanto for membro sem administração, sem
/// vínculo nem gestão no orçamento e sem permissão de cadastros (revisão 022, I4; modelo
/// provisório até o portal externo da issue 58). O banco repete a condição em cada leitura.
async fn supplier_eligible(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    own: &StoredMember,
    budget: Uuid,
) -> Result<bool, AuthError> {
    Ok(own.role == "member"
        && tx.party_capabilities(tenant, own.user_id).await?.is_empty()
        && !tx.quotation_has_grant(tenant, own.user_id, budget).await?
        && !tx
            .quotation_budget_manager(tenant, budget, own.user_id)
            .await?)
}

/// Orçamentos em que a pessoa conduz ou aprova cotações.
async fn quotation_budgets(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
) -> Result<BTreeSet<Uuid>, AuthError> {
    let now = tx.now().await?;
    access::scopes_with_any(
        tx,
        tenant,
        actor,
        &[
            AccessAction::ManageQuotation,
            AccessAction::ApproveSupplierSelection,
        ],
        now,
    )
    .await
}

/// Filtros vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct QuotationQuery {
    pub budget: Option<String>,
    pub request: Option<String>,
    pub revision: Option<String>,
}

fn check_query(query: &QuotationQuery) -> Result<(), AuthError> {
    for v in [&query.budget, &query.request, &query.revision]
        .into_iter()
        .flatten()
    {
        id(v)?;
    }
    Ok(())
}

fn line_views(l: &Loaded, proposal: Uuid) -> Vec<LineView> {
    let mut lines: Vec<&StoredLine> = l
        .lines
        .iter()
        .filter(|x| x.proposal_id == proposal)
        .collect();
    let pos: BTreeMap<Uuid, i32> = l.items.iter().map(|i| (i.id, i.position)).collect();
    lines.sort_by_key(|x| pos.get(&x.item_id).copied().unwrap_or(i32::MAX));
    lines
        .into_iter()
        .map(|x| {
            let status = LineStatus::parse(&x.status).unwrap_or(LineStatus::Omitted);
            LineView {
                item_id: x.item_id.to_string(),
                status,
                status_label: status.label().into(),
                unit_price: x
                    .unit_price
                    .as_deref()
                    .and_then(|v| v.parse::<UnitPrice>().ok())
                    .map(|v| v.to_string()),
                line_total: x
                    .line_total
                    .as_deref()
                    .and_then(|v| v.parse::<Money>().ok())
                    .map(|v| v.to_string()),
                note: x.note.clone(),
            }
        })
        .collect()
}

fn proposal_state_label(state: &str) -> &'static str {
    match state {
        "submitted" => "Vigente",
        "superseded" => "Substituída por versão mais nova",
        _ => "Retirada pelo fornecedor",
    }
}

fn proposal_view(l: &Loaded, p: &StoredProposal, contents: bool) -> ProposalView {
    ProposalView {
        id: p.id.to_string(),
        number: p.number,
        source_label: if p.source == "buyer" {
            "Registrada por quem conduz, com o documento recebido".into()
        } else {
            "Enviada pelo fornecedor".into()
        },
        state: p.state.clone(),
        state_label: proposal_state_label(&p.state).into(),
        valid_until: if contents {
            p.valid_until.clone()
        } else {
            String::new()
        },
        execution_days: if contents { p.execution_days } else { 0 },
        payment_terms: if contents {
            p.payment_terms.clone()
        } else {
            String::new()
        },
        exclusions: if contents {
            p.exclusions.clone()
        } else {
            String::new()
        },
        declared_total: if contents {
            p.declared_total
                .as_deref()
                .and_then(|v| v.parse::<Money>().ok())
                .map(|v| v.to_string())
        } else {
            None
        },
        computed_total: if contents {
            p.computed_total
                .parse::<Money>()
                .map(|v| v.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        },
        submitted_at: instant_label(p.submitted_at),
        lines: if contents {
            line_views(l, p.id)
        } else {
            vec![]
        },
        documents: if contents {
            l.documents
                .iter()
                .filter(|d| d.proposal_id == p.id)
                .map(|d| Choice {
                    value: d.document_id.to_string(),
                    label: d.title.clone(),
                })
                .collect()
        } else {
            vec![]
        },
    }
}

fn divergence_label(d: Divergence) -> &'static str {
    match d {
        Divergence::Omission => "Item não cotado",
        Divergence::Exclusion => "Item excluído pelo fornecedor",
        Divergence::Deadline => "Prazo de execução maior que o pedido",
        Divergence::Expired => "Validade vencida",
        Divergence::DeclaredTotal => "Total declarado diferente do calculado",
    }
}

fn decision_label(state: &str) -> String {
    DecisionState::parse(state)
        .map(|s| s.label().to_owned())
        .unwrap_or_default()
}

fn criterion_labels(list: &[String]) -> Vec<String> {
    list.iter()
        .filter_map(|c| Criterion::parse(c))
        .map(|c| c.label().to_owned())
        .collect()
}

fn detail(
    l: &Loaded,
    revision_label: String,
    today: CivilDate,
    documents: Vec<Choice>,
) -> Result<RequestDetail, AuthError> {
    let q = &l.request;
    let state = request_state(q);
    // O conteúdo das propostas aparece a quem conduz ou aprova só depois do encerramento.
    let sealed = l.sealed;
    let items: Vec<ItemView> = l
        .items
        .iter()
        .map(|i| ItemView {
            id: i.id.to_string(),
            position: i.position,
            code: i.code.clone(),
            description: i.description.clone(),
            unit: i.unit.clone(),
            quantity: i
                .quantity
                .parse::<Quantity>()
                .map(|v| v.to_string())
                .unwrap_or_default(),
            internal_unit_price: l.prices.get(&i.id).map(|p| p.to_string()),
        })
        .collect();
    let chosen: Option<Uuid> = l
        .decisions
        .iter()
        .find(|d| d.state == "approved")
        .map(|d| d.proposal_id);
    let invitations = l
        .invitations
        .iter()
        .map(|i| {
            let mine: Vec<&StoredProposal> = l
                .proposals
                .iter()
                .filter(|p| p.invitation_id == i.id)
                .collect();
            let current = mine.iter().find(|p| p.state == "submitted");
            let outcome = match (i.state.as_str(), current) {
                ("withdrawn", _) => "Convite retirado",
                ("declined", _) => "Declinou",
                (_, Some(p)) if chosen == Some(p.id) => "Proposta escolhida",
                (_, Some(_)) => "Proposta enviada",
                _ if mine.iter().any(|p| p.state == "withdrawn") => "Proposta retirada",
                _ => "Aguardando proposta",
            };
            InvitationView {
                id: i.id.to_string(),
                supplier: i.supplier_name.clone(),
                responder_email: i.responder_email.clone(),
                state: i.state.clone(),
                state_label: match i.state.as_str() {
                    "invited" => "Convidado",
                    "declined" => "Declinou",
                    _ => "Retirado",
                }
                .into(),
                state_reason: i.state_reason.clone(),
                outcome_label: outcome.into(),
                version: i.version,
                current_number: mine.iter().map(|p| p.number).max().unwrap_or(0),
                proposals: mine
                    .iter()
                    .rev()
                    .map(|p| proposal_view(l, p, !sealed))
                    .collect(),
            }
        })
        .collect();
    let comparison = if sealed {
        None
    } else {
        let (cmp, hash) = l.comparison(today)?;
        let lowest = cmp.lowest();
        let current = l.current();
        let columns = cmp
            .columns
            .iter()
            .map(|c| {
                let p = current.iter().find(|p| p.id == c.proposal_id);
                ColumnView {
                    proposal_id: c.proposal_id.to_string(),
                    supplier: p.map(|p| l.supplier_of(p)).unwrap_or_default(),
                    number: p.map(|p| p.number).unwrap_or(0),
                    quoted_total: c.quoted_total.to_string(),
                    equalized_total: c.equalized_total.map(|v| v.to_string()),
                    missing: c.missing.len(),
                    pending_equalization: c.missing.len() - c.equalized.len(),
                    execution_days: p.map(|p| p.execution_days).unwrap_or(0),
                    valid_until: p.map(|p| p.valid_until.clone()).unwrap_or_default(),
                    expired: c.expired,
                    divergences: c
                        .divergences
                        .iter()
                        .map(|d| divergence_label(*d).to_owned())
                        .collect(),
                    rank: c.rank,
                    tie: c.tie,
                    lowest: c.comparable() && c.equalized_total == lowest,
                }
            })
            .collect();
        let domain_items = l.domain_items()?;
        let rows = l
            .items
            .iter()
            .zip(domain_items.iter())
            .map(|(i, di)| {
                let cells = cmp
                    .columns
                    .iter()
                    .map(|c| {
                        let line = l
                            .lines
                            .iter()
                            .find(|x| x.proposal_id == c.proposal_id && x.item_id == i.id);
                        let status = line
                            .and_then(|x| LineStatus::parse(&x.status))
                            .unwrap_or(LineStatus::Omitted);
                        let equalization = l
                            .equalizations
                            .iter()
                            .find(|e| e.proposal_id == c.proposal_id && e.item_id == i.id)
                            .map(|e| {
                                let method = EqualizationMethod::parse(&e.method)
                                    .unwrap_or(EqualizationMethod::Manual);
                                EqualizationView {
                                    method,
                                    method_label: method.label().into(),
                                    amount: e
                                        .amount
                                        .parse::<Money>()
                                        .map(|v| v.to_string())
                                        .unwrap_or_default(),
                                    reason: e.reason.clone(),
                                }
                            });
                        let suggestions = if status == LineStatus::Quoted {
                            vec![]
                        } else {
                            let others = others_for(l, c.proposal_id, i.id);
                            [
                                EqualizationMethod::HighestQuoted,
                                EqualizationMethod::InternalPrice,
                            ]
                            .into_iter()
                            .filter_map(|m| {
                                rules::equalization_amount(m, di, &others, None)
                                    .ok()
                                    .map(|v| Choice {
                                        value: m.as_str().into(),
                                        label: v.to_string(),
                                    })
                            })
                            .collect()
                        };
                        CellView {
                            proposal_id: c.proposal_id.to_string(),
                            status,
                            unit_price: line
                                .and_then(|x| x.unit_price.as_deref())
                                .and_then(|v| v.parse::<UnitPrice>().ok())
                                .map(|v| v.to_string()),
                            line_total: line
                                .and_then(|x| x.line_total.as_deref())
                                .and_then(|v| v.parse::<Money>().ok())
                                .map(|v| v.to_string()),
                            equalization,
                            suggestions,
                        }
                    })
                    .collect();
                RowView {
                    item_id: i.id.to_string(),
                    code: i.code.clone(),
                    description: i.description.clone(),
                    unit: i.unit.clone(),
                    quantity: i
                        .quantity
                        .parse::<Quantity>()
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                    cells,
                }
            })
            .collect();
        Some(ComparisonView {
            hash,
            confirmed: q.comparison_hash.is_some(),
            confirmed_by: None,
            confirmed_at: q.comparison_at.map(instant_label),
            columns,
            rows,
            lowest: lowest.map(|v| v.to_string()),
            comparable: cmp.comparable_count(),
        })
    };
    let decisions = l
        .decisions
        .iter()
        .map(|d| DecisionView {
            id: d.id.to_string(),
            proposal_id: d.proposal_id.to_string(),
            supplier: l
                .proposals
                .iter()
                .find(|p| p.id == d.proposal_id)
                .map(|p| l.supplier_of(p))
                .unwrap_or_default(),
            amount: d
                .amount
                .parse::<Money>()
                .map(|v| v.to_string())
                .unwrap_or_default(),
            criteria: criterion_labels(&d.criteria),
            reasons: d.reasons.clone(),
            not_lowest_reason: d.not_lowest_reason.clone(),
            single_reason: d.single_reason.clone(),
            state: d.state.clone(),
            state_label: decision_label(&d.state),
            proposed_by: d.proposed_email.clone(),
            proposed_at: instant_label(d.proposed_at),
            decided_by: d.decided_email.clone(),
            decided_at: d.decided_at.map(instant_label),
            decision_reason: d.decision_reason.clone(),
            version: d.version,
            ready_for_contract: d.state == "approved" && !l.stale && !l.origin_changed,
        })
        .collect();
    Ok(RequestDetail {
        id: q.id.to_string(),
        title: q.title.clone(),
        criteria: q.criteria.clone(),
        requested_days: q.requested_days,
        hide_internal_prices: q.hide_internal_prices,
        round: q.round,
        previous_id: q.previous_id.map(|v| v.to_string()),
        round_reason: q.round_reason.clone(),
        state: q.state.clone(),
        state_label: state.label().into(),
        version: q.version,
        deadline_input: deadline_input(q.deadline_at),
        deadline_label: deadline_label(q.deadline_at),
        revision_label,
        stale: l.stale,
        origin_changed: l.origin_changed,
        cancel_reason: q.cancel_reason.clone(),
        items,
        invitations,
        comparison,
        decisions,
        documents,
    })
}

/// Totais da linha das demais propostas vigentes que cotaram o item.
fn others_for(l: &Loaded, proposal: Uuid, item: Uuid) -> Vec<Money> {
    let current: BTreeSet<Uuid> = l.current().iter().map(|p| p.id).collect();
    l.lines
        .iter()
        .filter(|x| {
            x.item_id == item
                && x.proposal_id != proposal
                && current.contains(&x.proposal_id)
                && x.status == "quoted"
        })
        .filter_map(|x| {
            x.line_total
                .as_deref()
                .and_then(|v| v.parse::<Money>().ok())
        })
        .collect()
}

fn revision_label(r: &StoredBudgetRevision, variations: &[StoredVariation]) -> String {
    let name = variations
        .iter()
        .find(|v| v.id == r.variation_id)
        .map(|v| v.name.clone())
        .unwrap_or_default();
    let state = match r.state.as_str() {
        "approved" => "aprovada",
        "finalized" => "finalizada",
        "in_review" => "em conferência",
        _ => "em preparação",
    };
    format!("{name}, revisão {} ({state})", r.sequence)
}

async fn quotation_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &QuotationQuery,
) -> Result<QuotationState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = QuotationState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        budgets: vec![],
        selected_budget: None,
        abilities: QuotationAbilities {
            manage: false,
            approve: false,
        },
        revisions: vec![],
        revision_items: vec![],
        suppliers: vec![],
        requests: vec![],
        detail: None,
        criteria: Criterion::ALL
            .iter()
            .map(|c| Choice {
                value: c.as_str().into(),
                label: c.label().into(),
            })
            .collect(),
        methods: [
            EqualizationMethod::HighestQuoted,
            EqualizationMethod::InternalPrice,
            EqualizationMethod::Manual,
        ]
        .iter()
        .map(|m| Choice {
            value: m.as_str().into(),
            label: m.label().into(),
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
    state.today = tx.quotation_today().await?;
    let today = date(&state.today)?;
    let reachable = quotation_budgets(tx, tenant, actor.id).await?;
    let budgets: Vec<StoredBudget> = tx
        .budgets(tenant)
        .await?
        .into_iter()
        .filter(|b| reachable.contains(&b.id))
        .collect();
    state.budgets = budgets
        .iter()
        .map(|b| Choice {
            value: b.id.to_string(),
            label: format!("{} ({})", b.title, b.contract_name),
        })
        .collect();
    let request = match &query.request {
        Some(r) => Some(
            tx.quotation_request(tenant, id(r)?, false)
                .await?
                .filter(|q| reachable.contains(&q.budget_id))
                .ok_or_else(unavailable)?,
        ),
        None => None,
    };
    let budget = match (&query.budget, &request) {
        (_, Some(q)) => Some(q.budget_id),
        (Some(b), None) => Some(id(b)?),
        _ => None,
    };
    let Some(budget) = budget else {
        return Ok(state);
    };
    if !budgets.iter().any(|b| b.id == budget) {
        return Err(unavailable());
    }
    state.selected_budget = Some(budget.to_string());
    state.abilities = abilities(tx, tenant, actor.id, budget).await?;
    let variations = tx.budget_variations(tenant, budget).await?;
    let revisions = tx.budget_revisions(tenant, budget).await?;
    if state.abilities.manage {
        state.revisions = revisions
            .iter()
            .filter(|r| r.state == "finalized" || r.state == "approved")
            .map(|r| Choice {
                value: r.id.to_string(),
                label: revision_label(r, &variations),
            })
            .collect();
        if let Some(r) = &query.revision {
            let r = id(r)?;
            if revisions
                .iter()
                .any(|x| x.id == r && (x.state == "finalized" || x.state == "approved"))
            {
                state.revision_items = tx
                    .budget_items(tenant, r)
                    .await?
                    .iter()
                    .map(|i| Choice {
                        value: i.id.to_string(),
                        label: format!("{} {}", i.code, i.description),
                    })
                    .collect();
            }
        }
        if registry(tx, actor, tenant, &own).await? {
            state.suppliers = tx
                .quotation_suppliers(tenant)
                .await?
                .into_iter()
                .map(|s| Choice {
                    value: s.id.to_string(),
                    label: s.name,
                })
                .collect();
        }
    }
    let list = tx.quotation_requests(tenant, budget).await?;
    for q in &list {
        let stale = tx.quotation_stale(tenant, q.id).await?;
        let s = request_state(q);
        // A lista mostra o próximo ato: escolha pendente ou aprovada aparece no lugar de
        // "Em análise" (revisão 022, M1).
        let decisions = tx.quotation_decisions(tenant, q.id).await?;
        let label = match decisions
            .iter()
            .find(|d| d.state == "pending" || d.state == "approved")
            .map(|d| d.state.as_str())
        {
            Some("pending") => "Escolha aguardando aprovação",
            Some(_) if stale => "Escolha aprovada; o escopo mudou",
            Some(_) => "Escolha aprovada, pronta para contrato",
            None => s.label(),
        };
        state.requests.push(RequestSummary {
            id: q.id.to_string(),
            title: q.title.clone(),
            round: q.round,
            state: q.state.clone(),
            state_label: label.into(),
            deadline_label: deadline_label(q.deadline_at),
            stale,
        });
    }
    if let Some(q) = request {
        let label = revisions
            .iter()
            .find(|r| r.id == q.revision_id)
            .map(|r| revision_label(r, &variations))
            .unwrap_or_default();
        let documents = if state.abilities.manage {
            proposal_documents(tx, tenant, budget).await?
        } else {
            vec![]
        };
        let loaded = load(tx, tenant, q, true).await?;
        state.detail = Some(detail(&loaded, label, today, documents)?);
    }
    Ok(state)
}

/// Documentos ativos da categoria Proposta de fornecedor no orçamento.
async fn proposal_documents(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    budget: Uuid,
) -> Result<Vec<Choice>, AuthError> {
    Ok(tx
        .documents_in_scope(tenant, budget, 500)
        .await?
        .into_iter()
        .filter(|d| d.category == "proposta" && d.status == "active")
        .map(|d| Choice {
            value: d.id.to_string(),
            label: d.title,
        })
        .collect())
}

fn act(command: &QuotationCommand) -> &'static str {
    match command {
        QuotationCommand::Create { .. } => "quotations.create",
        QuotationCommand::EditDraft { .. } => "quotations.edit_draft",
        QuotationCommand::Invite { .. } => "quotations.invite",
        QuotationCommand::Withdraw { .. } => "quotations.withdraw_invitation",
        QuotationCommand::Open { .. } => "quotations.open",
        QuotationCommand::Extend { .. } => "quotations.extend",
        QuotationCommand::Close { .. } => "quotations.close",
        QuotationCommand::Record { .. } => "quotations.record_proposal",
        QuotationCommand::Equalize { .. } => "quotations.equalize",
        QuotationCommand::Confirm { .. } => "quotations.confirm",
        QuotationCommand::Propose { .. } => "quotations.propose",
        QuotationCommand::Decide { .. } => "quotations.decide",
        QuotationCommand::NewRound { .. } => "quotations.new_round",
        QuotationCommand::Cancel { .. } => "quotations.cancel",
    }
}

fn supplier_act(command: &SupplierCommand) -> &'static str {
    match command {
        SupplierCommand::Submit { .. } => "quotation_supplier.submit",
        SupplierCommand::Withdraw { .. } => "quotation_supplier.withdraw",
        SupplierCommand::Decline { .. } => "quotation_supplier.decline",
    }
}

/// Converte a proposta digitada nas linhas normalizadas e confere prazo e validade.
struct Typed {
    sheet: rules::Sheet,
    valid_until: CivilDate,
    execution_days: i32,
    payment_terms: String,
    exclusions: String,
    declared_total: Option<Money>,
    notes: BTreeMap<Uuid, String>,
}

fn typed(
    items: &[rules::Item],
    input: &ProposalInput,
    today: CivilDate,
) -> Result<Typed, AuthError> {
    let valid_until = CivilDate::from_str(input.valid_until.trim())
        .map_err(|_| self::input("Informe a validade da proposta (data)."))?;
    if valid_until < today {
        return Err(self::input(
            "A validade da proposta não pode ser anterior a hoje.",
        ));
    }
    // Mesmo limite do banco (revisão 022, M3).
    if valid_until > CivilDate::from_str("2999-12-31").map_err(|_| AuthError::unavailable())? {
        return Err(self::input(
            "A validade da proposta vai no máximo até 31/12/2999. Confira a data digitada.",
        ));
    }
    let execution_days = days(
        &input.execution_days,
        "Informe o prazo de execução em dias corridos, de 1 a 3.660.",
    )?
    .ok_or_else(|| self::input("Informe o prazo de execução em dias corridos, de 1 a 3.660."))?;
    let payment_terms = free_text(
        &input.payment_terms,
        2000,
        "Condições de pagamento: até 2.000 caracteres.",
    )?;
    let exclusions = free_text(&input.exclusions, 4000, "Exclusões: até 4.000 caracteres.")?;
    let declared_total = if input.declared_total.trim().is_empty() {
        None
    } else {
        let v: Money =
            input.declared_total.trim().parse().map_err(|_| {
                self::input("Confira o total declarado: número com até duas casas.")
            })?;
        if v.value().is_negative() {
            return Err(self::input("O total declarado não pode ser negativo."));
        }
        Some(v)
    };
    let mut entries = Vec::with_capacity(input.lines.len());
    let mut notes = BTreeMap::new();
    for l in &input.lines {
        let item = Uuid::parse_str(&l.item_id).map_err(|_| rule(QuotationError::UnknownItem))?;
        let entry = match l.status {
            LineStatus::Quoted => {
                let price: UnitPrice = l
                    .unit_price
                    .trim()
                    .parse()
                    .map_err(|_| rule(QuotationError::MissingPrice))?;
                rules::Entry::Quoted(price)
            }
            LineStatus::Excluded => rules::Entry::Excluded,
            LineStatus::Omitted => rules::Entry::Omitted,
        };
        entries.push((item, entry));
        let note = line_text(
            &l.note,
            0,
            500,
            "Observação do item: até 500 caracteres, numa linha.",
        )?;
        notes.insert(item, note);
    }
    let sheet = rules::normalize(items, &entries).map_err(rule)?;
    Ok(Typed {
        sheet,
        valid_until,
        execution_days,
        payment_terms,
        exclusions,
        declared_total,
        notes,
    })
}

#[allow(clippy::too_many_arguments)]
async fn save_proposal(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    l: &Loaded,
    invitation: &StoredInvitation,
    t: &Typed,
    source: &str,
    documents: &[Uuid],
    actor: Uuid,
) -> Result<(Uuid, i32), AuthError> {
    let mine: Vec<&StoredProposal> = l
        .proposals
        .iter()
        .filter(|p| p.invitation_id == invitation.id)
        .collect();
    let number = mine.iter().map(|p| p.number).max().unwrap_or(0) + 1;
    let previous = mine.iter().find(|p| p.state == "submitted").map(|p| p.id);
    let id = Uuid::new_v4();
    let valid = t.valid_until.to_string();
    let computed = t.sheet.computed_total.to_string();
    let declared = t.declared_total.map(|v| v.to_string());
    let prices: Vec<(Option<String>, Option<String>)> = t
        .sheet
        .lines
        .iter()
        .map(|x| {
            (
                x.unit_price.map(|v| v.to_string()),
                x.total.map(|v| v.to_string()),
            )
        })
        .collect();
    let lines: Vec<NewLine<'_>> = t
        .sheet
        .lines
        .iter()
        .zip(prices.iter())
        .map(|(x, (price, total))| NewLine {
            item_id: x.item_id,
            status: x.status.as_str(),
            unit_price: price.as_deref(),
            line_total: total.as_deref(),
            note: t.notes.get(&x.item_id).map(String::as_str).unwrap_or(""),
        })
        .collect();
    let saved = tx
        .quotation_proposal_insert(
            tenant,
            &NewProposal {
                id,
                invitation_id: invitation.id,
                request_id: l.request.id,
                budget_id: l.request.budget_id,
                number,
                source,
                valid_until: &valid,
                execution_days: t.execution_days,
                payment_terms: &t.payment_terms,
                exclusions: &t.exclusions,
                declared_total: declared.as_deref(),
                computed_total: &computed,
                actor,
            },
            previous,
            &lines,
            documents,
        )
        .await?;
    match saved {
        Saved::Done => Ok((id, number)),
        Saved::Duplicate | Saved::Stale => Err(version_conflict()),
        Saved::Refused => Err(refused()),
    }
}

fn done(saved: Saved) -> Result<(), AuthError> {
    match saved {
        Saved::Done => Ok(()),
        Saved::Stale => Err(version_conflict()),
        Saved::Duplicate => Err(conflict(
            "quotation_duplicate",
            "Já existe um registro igual nesta cotação. Atualize a página. Nada foi gravado.",
        )),
        Saved::Refused => Err(refused()),
    }
}

impl AuthService {
    pub async fn quotation_context(
        &self,
        token: &str,
        query: &QuotationQuery,
    ) -> Result<QuotationResponse, AuthError> {
        self.limit("quotation-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = quotation_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(QuotationResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn quotation_execute(
        &self,
        token: &str,
        command: QuotationCommand,
        operation_key: Option<Uuid>,
    ) -> Result<QuotationResponse, AuthError> {
        self.limit("quotation-command", token, 120, 60).await?;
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
        let reachable = quotation_budgets(&mut tx, tenant, actor.id).await?;
        let (budget, request) = match (&command, command.request_id()) {
            (QuotationCommand::Create { budget_id, .. }, _) => (id(budget_id)?, None),
            (_, Some(r)) => {
                let q = tx
                    .quotation_request(tenant, id(r)?, false)
                    .await?
                    .ok_or_else(unavailable)?;
                (q.budget_id, Some(q.id))
            }
            _ => return Err(unavailable()),
        };
        if !reachable.contains(&budget) || tx.budget(tenant, budget, false).await?.is_none() {
            return Err(unavailable());
        }
        let can = abilities(&mut tx, tenant, actor.id, budget).await?;
        match &command {
            QuotationCommand::Decide { .. } if !can.approve => return Err(approve_denied()),
            QuotationCommand::Decide { .. } if !actor.mfa => return Err(mfa_required()),
            QuotationCommand::Decide { .. } => {}
            _ if !can.manage => return Err(manage_denied()),
            _ => {}
        }
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        let mut query = QuotationQuery {
            budget: Some(budget.to_string()),
            request: request.map(|r| r.to_string()),
            revision: None,
        };
        if let protection::Operation::Replay(result) = &operation {
            if let Some(s) = &result.subject {
                query.request = Some(s.clone());
            }
            let state = quotation_state(&mut tx, &actor, &query).await?;
            tx.commit().await?;
            return Ok(QuotationResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
            });
        }
        let (message, subject) = self
            .quotation_apply(&mut tx, &actor, &own, tenant, budget, request, &command)
            .await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: Some(subject.to_string()),
            replay_message: None,
            scope_id: Some(budget),
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            Some(budget),
            Some(ENTITY),
            Some(subject),
        )
        .await?;
        query.request = Some(subject.to_string());
        let state = quotation_state(&mut tx, &actor, &query).await?;
        tx.commit().await?;
        Ok(QuotationResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn quotation_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        own: &StoredMember,
        tenant: Uuid,
        budget: Uuid,
        request: Option<Uuid>,
        command: &QuotationCommand,
    ) -> Result<(String, Uuid), AuthError> {
        let today = date(&tx.quotation_today().await?)?;
        let audit = |action: &'static str, subject: Uuid| {
            AuditDraft::new(action, ENTITY, Some(subject))
                .scope(Some(budget))
                .after("regras", rules::RULESET)
        };
        if let QuotationCommand::Create {
            revision_id,
            title,
            criteria,
            requested_days,
            hide_internal_prices,
            item_ids,
            ..
        } = command
        {
            let revision = tx
                .budget_revision(tenant, id(revision_id)?, true)
                .await?
                .filter(|r| r.budget_id == budget)
                .ok_or_else(unavailable)?;
            if revision.state != "finalized" && revision.state != "approved" {
                return Err(conflict(
                    "revision_not_ready",
                    "A cotação parte de uma revisão finalizada ou aprovada. Finalize a conferência da revisão antes. Nada foi gravado.",
                ));
            }
            let title = line_text(title, 2, 160, "Título: de 2 a 160 caracteres, numa linha.")?;
            let criteria = free_text(
                criteria,
                4000,
                "Condições e critérios: até 4.000 caracteres.",
            )?;
            let requested = days(
                requested_days,
                "Prazo pedido: dias corridos de 1 a 3.660, ou em branco.",
            )?;
            let id = Uuid::new_v4();
            let hash = tx.quotation_scope_hash(tenant, revision.id).await?;
            done(
                tx.quotation_insert(
                    tenant,
                    &NewQuotation {
                        id,
                        budget_id: budget,
                        variation_id: revision.variation_id,
                        revision_id: revision.id,
                        revision_sequence: revision.sequence,
                        scope_hash: &hash,
                        round: 1,
                        previous_id: None,
                        round_reason: None,
                        title: &title,
                        criteria: &criteria,
                        requested_days: requested,
                        hide_internal_prices: *hide_internal_prices,
                        actor: actor.id,
                    },
                )
                .await?,
            )?;
            let count = self
                .quotation_snapshot(
                    tx,
                    tenant,
                    budget,
                    id,
                    revision.id,
                    item_ids,
                    &BTreeMap::new(),
                )
                .await?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("quotation_created", id)
                    .versions(None, 1)
                    .after("revisao", revision.sequence.to_string())
                    .after("itens", count.to_string())
                    .after("precos_internos_ocultos", *hide_internal_prices),
            )
            .await?;
            return Ok((
                format!(
                    "Cotação criada em preparação com {count} serviço(s) da revisão. Convide os fornecedores e defina o prazo para abrir."
                ),
                id,
            ));
        }
        let request = request.ok_or_else(unavailable)?;
        let q = tx
            .quotation_request(tenant, request, true)
            .await?
            .ok_or_else(unavailable)?;
        let expected = match command {
            QuotationCommand::Decide { .. } => q.version,
            QuotationCommand::EditDraft {
                expected_version, ..
            }
            | QuotationCommand::Invite {
                expected_version, ..
            }
            | QuotationCommand::Withdraw {
                expected_version, ..
            }
            | QuotationCommand::Open {
                expected_version, ..
            }
            | QuotationCommand::Extend {
                expected_version, ..
            }
            | QuotationCommand::Close {
                expected_version, ..
            }
            | QuotationCommand::Record {
                expected_version, ..
            }
            | QuotationCommand::Equalize {
                expected_version, ..
            }
            | QuotationCommand::Confirm {
                expected_version, ..
            }
            | QuotationCommand::Propose {
                expected_version, ..
            }
            | QuotationCommand::NewRound {
                expected_version, ..
            }
            | QuotationCommand::Cancel {
                expected_version, ..
            } => *expected_version,
            QuotationCommand::Create { .. } => unreachable!("tratado acima"),
        };
        if expected != q.version {
            return Err(version_conflict());
        }
        let state = request_state(&q);
        let version = q.version;
        let l = load(tx, tenant, q, true).await?;
        let draft_only = || {
            conflict(
                "quotation_state",
                "Este ato só vale com a cotação em preparação. Atualize a página. Nada foi gravado.",
            )
        };
        match command {
            QuotationCommand::EditDraft {
                title,
                criteria,
                requested_days,
                hide_internal_prices,
                ..
            } => {
                if state != RequestState::Draft {
                    return Err(draft_only());
                }
                let title = line_text(title, 2, 160, "Título: de 2 a 160 caracteres, numa linha.")?;
                let criteria = free_text(
                    criteria,
                    4000,
                    "Condições e critérios: até 4.000 caracteres.",
                )?;
                let requested = days(
                    requested_days,
                    "Prazo pedido: dias corridos de 1 a 3.660, ou em branco.",
                )?;
                done(
                    tx.quotation_change(
                        tenant,
                        request,
                        version,
                        &RequestChange::Draft {
                            title: &title,
                            criteria: &criteria,
                            requested_days: requested,
                            hide_internal_prices: *hide_internal_prices,
                        },
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_draft_changed", request)
                        .versions(Some(version), version + 1)
                        .after("precos_internos_ocultos", *hide_internal_prices),
                )
                .await?;
                Ok(("Dados da cotação atualizados.".into(), request))
            }
            QuotationCommand::Invite {
                supplier_id,
                responder_email,
                ..
            } => {
                if state != RequestState::Draft {
                    return Err(draft_only());
                }
                if !registry(tx, actor, tenant, own).await? {
                    return Err(registry_denied());
                }
                if l.invitations.len() >= rules::MAX_INVITATIONS {
                    return Err(input("A cotação aceita até 30 convites."));
                }
                let supplier = tx
                    .quotation_supplier(tenant, id(supplier_id)?)
                    .await?
                    .ok_or_else(|| input("Escolha um fornecedor ativo do cadastro."))?;
                if l.invitations
                    .iter()
                    .any(|i| i.supplier_party_id == supplier.id)
                {
                    return Err(conflict(
                        "supplier_invited",
                        "Este fornecedor já foi convidado nesta cotação. Nada foi gravado.",
                    ));
                }
                let email = responder_email.trim().to_lowercase();
                let responder_problem = || {
                    input(
                        "Informe o e-mail de uma pessoa ativa da empresa que responda pelo fornecedor. Ela não pode ser administradora, ter vínculo neste orçamento, ser você nem responder por outro fornecedor nesta cotação.",
                    )
                };
                let (responder, role) = tx
                    .quotation_member(tenant, &email)
                    .await?
                    .ok_or_else(responder_problem)?;
                let now = tx.now().await?;
                let has_grant = !access::actions_on(tx, tenant, responder, budget, now)
                    .await?
                    .is_empty()
                    || tx.quotation_has_grant(tenant, responder, budget).await?;
                if role != "member"
                    || responder == actor.id
                    || has_grant
                    || tx
                        .quotation_budget_manager(tenant, budget, responder)
                        .await?
                    || l.invitations.iter().any(|i| i.responder_id == responder)
                {
                    return Err(responder_problem());
                }
                let invitation = Uuid::new_v4();
                done(
                    tx.quotation_invitation_insert(
                        tenant,
                        invitation,
                        request,
                        budget,
                        supplier.id,
                        responder,
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_invited", request).after("fornecedor", supplier.name.clone()),
                )
                .await?;
                Ok((
                    format!(
                        "{} convidado. Quem responde pelo fornecedor verá a cotação quando ela for aberta.",
                        supplier.name
                    ),
                    request,
                ))
            }
            QuotationCommand::Withdraw {
                invitation_id,
                invitation_version,
                reason,
                ..
            } => {
                if !matches!(state, RequestState::Draft | RequestState::Open) {
                    return Err(conflict(
                        "quotation_state",
                        "Convites só são retirados antes do encerramento. Nada foi gravado.",
                    ));
                }
                let reason = line_text(
                    reason,
                    10,
                    500,
                    "Explique a retirada do convite com 10 a 500 caracteres, numa linha.",
                )?;
                let inv = l.invitation(id(invitation_id)?).ok_or_else(unavailable)?;
                if inv.version != *invitation_version {
                    return Err(version_conflict());
                }
                done(
                    tx.quotation_invitation_state(
                        tenant,
                        inv.id,
                        inv.version,
                        "withdrawn",
                        &reason,
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_invitation_withdrawn", request)
                        .after("fornecedor", inv.supplier_name.clone())
                        .reason(&reason),
                )
                .await?;
                Ok((
                    "Convite retirado. Quem respondia pelo fornecedor deixa de ver esta cotação."
                        .into(),
                    request,
                ))
            }
            QuotationCommand::Open { deadline: at, .. } => {
                if state != RequestState::Draft {
                    return Err(draft_only());
                }
                if l.stale {
                    return Err(scope_revised());
                }
                let at = deadline(at)?;
                if at <= tx.now().await? + chrono::Duration::minutes(5) {
                    return Err(input(
                        "O prazo de envio precisa ser futuro, com ao menos 5 minutos a partir de agora.",
                    ));
                }
                if !l.invitations.iter().any(|i| i.state == "invited") {
                    return Err(input("Convide ao menos um fornecedor antes de abrir."));
                }
                done(
                    tx.quotation_change(
                        tenant,
                        request,
                        version,
                        &RequestChange::Open(at),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_opened", request)
                        .versions(Some(version), version + 1)
                        .after("prazo", at.to_rfc3339()),
                )
                .await?;
                Ok((
                    format!(
                        "Cotação aberta. Os convidados podem enviar proposta até {}.",
                        deadline_label(Some(at))
                    ),
                    request,
                ))
            }
            QuotationCommand::Extend { deadline: at, .. } => {
                if state != RequestState::Open {
                    return Err(conflict(
                        "quotation_state",
                        "Só a cotação aberta tem o prazo prorrogado. Nada foi gravado.",
                    ));
                }
                let at = deadline(at)?;
                let now = tx.now().await?;
                if l.request.deadline_at.is_some_and(|d| at <= d) || at <= now {
                    return Err(input(
                        "A prorrogação precisa de um prazo depois do atual e futuro. Vale para todos os convidados.",
                    ));
                }
                done(
                    tx.quotation_change(
                        tenant,
                        request,
                        version,
                        &RequestChange::Extend(at),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_extended", request)
                        .versions(Some(version), version + 1)
                        .after("prazo", at.to_rfc3339()),
                )
                .await?;
                Ok((
                    format!(
                        "Prazo prorrogado para {}, igual para todos os convidados.",
                        deadline_label(Some(at))
                    ),
                    request,
                ))
            }
            QuotationCommand::Close { .. } => {
                if state != RequestState::Open {
                    return Err(conflict(
                        "quotation_state",
                        "Só a cotação aberta é encerrada. Nada foi gravado.",
                    ));
                }
                let now = tx.now().await?;
                // Convite retirado depois da abertura conta como sem resposta: retirar não
                // encurta o prazo de quem ainda não enviou (revisão 022, I1). Proposta
                // registrada por quem conduz também não conta (revisão 022-fix, I-1).
                if l.request.deadline_at.is_some_and(|d| now < d)
                    && tx.quotation_unanswered(tenant, request).await?
                {
                    return Err(conflict(
                        "deadline_running",
                        "O prazo ainda corre e há convidado que não enviou pelo sistema nem declinou (convite retirado depois da abertura e proposta registrada por quem conduz também contam). Espere o prazo ou peça que enviem ou declinem. Nada foi gravado.",
                    ));
                }
                done(
                    tx.quotation_change(tenant, request, version, &RequestChange::Close, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_closed", request)
                        .versions(Some(version), version + 1)
                        .after("propostas", l.current().len().to_string()),
                )
                .await?;
                Ok(("Recebimento encerrado. O quadro comparativo está disponível; equalize os itens faltantes e confirme a comparação.".into(), request))
            }
            QuotationCommand::Record {
                invitation_id,
                expected_number,
                proposal,
                document_ids,
                ..
            } => {
                let now_before_record = tx.now().await?;
                if state != RequestState::Open {
                    return Err(conflict(
                        "quotation_state",
                        "Propostas só são registradas com a cotação aberta. Nada foi gravado.",
                    ));
                }
                if l.request
                    .deadline_at
                    .is_some_and(|d| d <= now_before_record)
                {
                    return Err(conflict(
                        "deadline_passed",
                        "O prazo de envio terminou. Proposta recebida depois do prazo não entra no quadro; prorrogue o prazo para todos se quiser recebê-la. Nada foi gravado.",
                    ));
                }
                let inv = l
                    .invitation(id(invitation_id)?)
                    .filter(|i| i.state == "invited")
                    .ok_or_else(unavailable)?;
                let vigente = l
                    .proposals
                    .iter()
                    .find(|p| p.invitation_id == inv.id && p.state == "submitted");
                if vigente.is_some_and(|p| p.source == "supplier") {
                    return Err(conflict(
                        "supplier_proposal",
                        "Este fornecedor já enviou proposta pelo sistema. Quem conduz não a substitui; o próprio fornecedor envia nova versão ou retira a atual antes do prazo. Nada foi gravado.",
                    ));
                }
                if vigente.is_some_and(|p| p.submitted_by != actor.id) {
                    return Err(conflict(
                        "sealed_record",
                        "A proposta vigente deste convite foi registrada por outra pessoa e está lacrada até o encerramento. Peça a quem a registrou que registre a nova versão. Nada foi gravado.",
                    ));
                }
                let current = l
                    .proposals
                    .iter()
                    .filter(|p| p.invitation_id == inv.id)
                    .map(|p| p.number)
                    .max()
                    .unwrap_or(0);
                if current != *expected_number {
                    return Err(version_conflict());
                }
                if document_ids.is_empty() || document_ids.len() > rules::MAX_DOCUMENTS {
                    return Err(input(
                        "Anexe de 1 a 20 documentos da categoria Proposta de fornecedor, enviados antes em Documentos deste orçamento.",
                    ));
                }
                let mut docs = BTreeSet::new();
                for d in document_ids {
                    let d = id(d)?;
                    if !tx.quotation_document(tenant, budget, d).await? || !docs.insert(d) {
                        return Err(input(
                            "Cada documento precisa ser da categoria Proposta de fornecedor, ativo, deste orçamento, sem repetir.",
                        ));
                    }
                }
                let docs: Vec<Uuid> = docs.into_iter().collect();
                let t = typed(&l.domain_items()?, proposal, today)?;
                let (_, number) =
                    save_proposal(tx, tenant, &l, inv, &t, "buyer", &docs, actor.id).await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_proposal_recorded", request)
                        .after("fornecedor", inv.supplier_name.clone())
                        .after("numero", number.to_string())
                        .after("documentos", docs.len().to_string()),
                )
                .await?;
                Ok((
                    format!(
                        "Proposta de {} registrada como versão {number}, com o documento recebido.",
                        inv.supplier_name
                    ),
                    request,
                ))
            }
            QuotationCommand::Equalize {
                proposal_id,
                item_id,
                method,
                amount,
                reason,
                ..
            } => {
                if state != RequestState::Closed || l.request.comparison_hash.is_some() {
                    return Err(conflict(
                        "quotation_state",
                        "Equalize com a cotação em análise, antes de confirmar a comparação. Nada foi gravado.",
                    ));
                }
                let pid = id(proposal_id)?;
                let item = id(item_id)?;
                let p = l
                    .current()
                    .into_iter()
                    .find(|p| p.id == pid)
                    .ok_or_else(unavailable)?;
                let line = l
                    .lines
                    .iter()
                    .find(|x| x.proposal_id == p.id && x.item_id == item)
                    .ok_or_else(unavailable)?;
                if line.status == "quoted" {
                    return Err(rule(QuotationError::NotMissing));
                }
                let items = l.domain_items()?;
                let di = items
                    .iter()
                    .find(|i| i.id == item)
                    .ok_or_else(unavailable)?;
                let manual = if *method == EqualizationMethod::Manual {
                    Some(
                        amount
                            .trim()
                            .parse::<Money>()
                            .map_err(|_| rule(QuotationError::ManualRequired))?,
                    )
                } else {
                    None
                };
                let reason = if *method == EqualizationMethod::Manual {
                    line_text(
                        reason,
                        10,
                        1000,
                        &QuotationError::ManualRequired.to_string(),
                    )?
                } else {
                    line_text(reason, 0, 1000, "Motivo: até 1.000 caracteres, numa linha.")?
                };
                let value =
                    rules::equalization_amount(*method, di, &others_for(&l, p.id, item), manual)
                        .map_err(rule)?;
                let value_text = value.to_string();
                done(
                    tx.quotation_equalize(
                        tenant,
                        Uuid::new_v4(),
                        request,
                        budget,
                        p.id,
                        item,
                        method.as_str(),
                        &value_text,
                        &reason,
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_equalized", request)
                        .after("fornecedor", l.supplier_of(p))
                        .after(
                            "item",
                            l.items
                                .iter()
                                .find(|i| i.id == item)
                                .map(|i| i.code.clone())
                                .unwrap_or_default(),
                        )
                        .after("metodo", method.as_str()),
                )
                .await?;
                Ok((
                    format!(
                        "Item equalizado em {} ({}).",
                        canteiro_contracts::forms::format_decimal_pt_br(&value_text),
                        method.label()
                    ),
                    request,
                ))
            }
            QuotationCommand::Confirm {
                comparison_hash, ..
            } => {
                if state != RequestState::Closed || l.request.comparison_hash.is_some() {
                    return Err(conflict(
                        "quotation_state",
                        "A comparação é confirmada uma vez, com a cotação em análise. Nada foi gravado.",
                    ));
                }
                if l.stale {
                    return Err(scope_revised());
                }
                let (cmp, hash) = l.comparison(today)?;
                if &hash != comparison_hash {
                    return Err(comparison_changed());
                }
                if cmp.columns.is_empty() {
                    return Err(conflict(
                        "no_proposals",
                        "Nenhuma proposta vigente para comparar. Abra uma nova rodada ou cancele a cotação. Nada foi gravado.",
                    ));
                }
                done(
                    tx.quotation_change(
                        tenant,
                        request,
                        version,
                        &RequestChange::Confirm(&hash),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_comparison_confirmed", request)
                        .versions(Some(version), version + 1)
                        .after("resumo_quadro", hash.clone())
                        .after("comparaveis", cmp.comparable_count().to_string()),
                )
                .await?;
                Ok((
                    "Comparação confirmada. Proponha a escolha com os motivos.".into(),
                    request,
                ))
            }
            QuotationCommand::Propose {
                comparison_hash,
                proposal_id,
                criteria,
                reasons,
                not_lowest_reason,
                single_reason,
                ..
            } => {
                if state != RequestState::Closed
                    || l.request.comparison_hash.as_deref() != Some(comparison_hash.as_str())
                {
                    return Err(conflict(
                        "comparison_required",
                        "Confirme a comparação atual antes de propor a escolha. Nada foi gravado.",
                    ));
                }
                if l.stale {
                    return Err(scope_revised());
                }
                if l.origin_changed {
                    return Err(origin_changed());
                }
                let (cmp, hash) = l.comparison(today)?;
                if &hash != comparison_hash {
                    return Err(comparison_changed());
                }
                if l.live_decision().is_some() {
                    return Err(conflict(
                        "decision_exists",
                        "Já há escolha pendente ou aprovada nesta cotação. Nada foi gravado.",
                    ));
                }
                let pid = id(proposal_id)?;
                let mut crit = criteria.clone();
                crit.sort();
                crit.dedup();
                let total = rules::validate_choice(
                    &cmp,
                    &rules::Choice {
                        proposal_id: pid,
                        criteria: &crit,
                        reasons,
                        not_lowest_reason,
                        single_reason,
                    },
                )
                .map_err(rule)?;
                let decision = Uuid::new_v4();
                let crit_text: Vec<String> = crit.iter().map(|c| c.as_str().to_owned()).collect();
                let total_text = total.to_string();
                let saved = tx
                    .quotation_decision_insert(
                        tenant,
                        decision,
                        request,
                        budget,
                        pid,
                        &hash,
                        &total_text,
                        &crit_text,
                        reasons.trim(),
                        not_lowest_reason.trim(),
                        single_reason.trim(),
                        actor.id,
                    )
                    .await?;
                if saved == Saved::Duplicate {
                    return Err(conflict(
                        "decision_exists",
                        "Outra pessoa propôs a escolha nesta cotação enquanto você preenchia. Atualize a página. Nada foi gravado.",
                    ));
                }
                done(saved)?;
                // A pendência vai só a quem pode decidir: sem quem criou, equalizou ou
                // confirmou (revisão 022, I3).
                let mut impeded = l.responders();
                impeded.extend(tx.quotation_involved(tenant, request, actor.id).await?);
                let people = inbox::selection_proposed(
                    tx, tenant, budget, decision, actor.id, &impeded, total,
                )
                .await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_selection_proposed", request)
                        .after(
                            "fornecedor",
                            l.proposals
                                .iter()
                                .find(|p| p.id == pid)
                                .map(|p| l.supplier_of(p))
                                .unwrap_or_default(),
                        )
                        .after("criterios_escolha", crit_text.join(","))
                        .after("total_escolhido", total_text.clone()),
                )
                .await?;
                let who = if people == 0 {
                    "Ninguém tem hoje Aprovar escolha de fornecedor com alçada para este total neste orçamento; peça ao administrador.".to_owned()
                } else {
                    format!("{people} pessoa(s) podem aprovar e receberam a pendência.")
                };
                Ok((
                    format!("Escolha proposta, aguardando aprovação. {who}"),
                    request,
                ))
            }
            QuotationCommand::Decide {
                decision_id,
                expected_version: dv,
                approve,
                reason,
                comparison_hash,
                ..
            } => {
                let d = l
                    .decisions
                    .iter()
                    .find(|d| d.id.to_string() == *decision_id)
                    .ok_or_else(unavailable)?;
                if d.version != *dv {
                    return Err(version_conflict());
                }
                if d.state != "pending" || state != RequestState::Closed {
                    return Err(conflict(
                        "decision_state",
                        "Esta escolha já foi decidida ou anulada. Atualize a página. Nada foi gravado.",
                    ));
                }
                if d.comparison_hash != *comparison_hash {
                    return Err(comparison_changed());
                }
                let now = tx.now().await?;
                let amount = money(&d.amount)?;
                let decided_supplier = l
                    .proposals
                    .iter()
                    .find(|p| p.id == d.proposal_id)
                    .map(|p| l.supplier_of(p))
                    .unwrap_or_default();
                // Quem criou a cotação, equalizou, confirmou a comparação ou propôs não decide,
                // nem quem está ligado a eles por delegação (revisão 022, I3; mesma função do
                // banco). Quem responde por fornecedor também não.
                let acted = tx
                    .quotation_involved(tenant, request, d.proposed_by)
                    .await?;
                let mut involved = l.responders();
                involved.extend(acted.iter().copied());
                if !*approve {
                    let reason = line_text(
                        reason,
                        10,
                        500,
                        "Explique a recusa com 10 a 500 caracteres, numa linha.",
                    )?;
                    if involved.contains(&actor.id)
                        || access::delegation_linked(
                            tx,
                            tenant,
                            budget,
                            acted.clone(),
                            &inbox::QUOTATION_VIA,
                        )
                        .await?
                        .contains(&actor.id)
                    {
                        return Err(conflict(
                            "selection_conflict",
                            "Quem criou a cotação, equalizou, confirmou a comparação ou propôs a escolha, e quem está ligado a essas pessoas por delegação, não decide. Peça a outro aprovador. Nada foi gravado.",
                        ));
                    }
                    done(
                        tx.quotation_decision_set(
                            tenant,
                            d.id,
                            d.version,
                            "rejected",
                            Some(&reason),
                            None,
                            actor.id,
                        )
                        .await?,
                    )?;
                    inbox::selection_settled(tx, tenant, d.id, "rejected", true, actor.id).await?;
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        audit("quotation_selection_rejected", request)
                            .after("fornecedor", decided_supplier.clone())
                            .reason(&reason),
                    )
                    .await?;
                    return Ok(("Escolha recusada. Quem conduz pode propor outra escolha com novos motivos.".into(), request));
                }
                if l.stale {
                    return Err(scope_revised());
                }
                if l.origin_changed {
                    return Err(origin_changed());
                }
                let p = l
                    .proposals
                    .iter()
                    .find(|p| p.id == d.proposal_id)
                    .ok_or_else(unavailable)?;
                if p.state != "submitted" {
                    return Err(refused());
                }
                if date(&p.valid_until)? < today {
                    return Err(rule(QuotationError::ProposalExpired));
                }
                let grant = match access::selection_authority(
                    tx,
                    tenant,
                    actor.id,
                    budget,
                    (d.id, d.version),
                    d.proposed_by,
                    involved,
                    amount,
                    now,
                )
                .await?
                {
                    access::Authority::Granted(g) => g,
                    access::Authority::Conflict => {
                        return Err(conflict(
                            "selection_conflict",
                            "Quem criou a cotação, equalizou, confirmou a comparação ou propôs a escolha, quem responde por fornecedor nesta cotação e quem está ligado a essas pessoas por delegação não aprovam. Peça a outro aprovador. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Limit => {
                        return Err(forbidden(
                            "selection_limit",
                            "Sua alçada não cobre o total equalizado desta escolha. A pendência continua para quem tem alçada. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Denied => return Err(approve_denied()),
                };
                done(
                    tx.quotation_decision_set(
                        tenant,
                        d.id,
                        d.version,
                        "approved",
                        None,
                        Some(grant),
                        actor.id,
                    )
                    .await?,
                )?;
                inbox::selection_settled(tx, tenant, d.id, "approved", true, actor.id).await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_selection_approved", request)
                        .after("fornecedor", decided_supplier.clone())
                        .after("total_escolhido", amount.to_string()),
                )
                .await?;
                Ok(("Escolha aprovada. A proposta está pronta para formalizar o contrato, que exige o seu próprio ato.".into(), request))
            }
            QuotationCommand::NewRound {
                revision_id,
                reason,
                ..
            } => {
                if !matches!(state, RequestState::Open | RequestState::Closed) {
                    return Err(conflict(
                        "quotation_state",
                        "Nova rodada parte de cotação aberta ou em análise. Nada foi gravado.",
                    ));
                }
                let approved = l.decisions.iter().find(|d| d.state == "approved");
                let same_scope = || {
                    conflict(
                        "approved_selection",
                        "Há escolha aprovada e o escopo da revisão não mudou. A nova rodada só anula a escolha aprovada quando parte de revisão com serviços ou quantidades diferentes; para seguir, revise o orçamento ou registre outra cotação depois da contratação. Nada foi gravado.",
                    )
                };
                // Escolha aprovada só cai pela nova rodada quando o escopo foi revisto; sem isso,
                // quem conduz não desfaz sozinho a decisão do aprovador (revisão 022, I7).
                if !l.stale && approved.is_some() {
                    if l.origin_changed {
                        return Err(conflict(
                            "approved_selection",
                            "A escolha aprovada não vira contrato: a revisão cotada voltou para conferência ou foi desaprovada depois da cotação. Com o mesmo escopo, ela não é anulada por nova rodada nem a cotação é cancelada (decisão pendente do responsável pelo produto). Para contratar, crie uma nova cotação a partir da revisão atual do orçamento. Nada foi gravado.",
                        ));
                    }
                    return Err(same_scope());
                }
                // Revisão 023, I3: escolha que sustenta contrato formalizado não é anulada.
                if let Some(d) = approved
                    && tx.contract_base_locked(tenant, budget, d.id).await?
                {
                    return Err(conflict(
                        "selection_in_contract",
                        "A escolha aprovada sustenta contrato formalizado e não é anulada por nova rodada. A mudança de escopo do contrato segue por aditivo, em etapa própria. Nada foi gravado.",
                    ));
                }
                if l.request.round >= rules::MAX_ROUNDS {
                    return Err(input(
                        "A cotação chegou ao limite de 10 rodadas. Cancele e crie outra.",
                    ));
                }
                let reason = line_text(
                    reason,
                    10,
                    500,
                    "Explique a nova rodada com 10 a 500 caracteres, numa linha.",
                )?;
                let revision = tx
                    .budget_revision(tenant, id(revision_id)?, true)
                    .await?
                    .filter(|r| r.budget_id == budget && r.variation_id == l.request.variation_id && r.sequence >= l.request.revision_sequence)
                    .ok_or_else(|| input("Escolha uma revisão finalizada ou aprovada da mesma variação, igual ou mais nova."))?;
                if revision.state != "finalized" && revision.state != "approved" {
                    return Err(conflict(
                        "revision_not_ready",
                        "A nova rodada parte de revisão finalizada ou aprovada. Nada foi gravado.",
                    ));
                }
                let new = Uuid::new_v4();
                let hash = tx.quotation_scope_hash(tenant, revision.id).await?;
                // Revisão 022-fix, I-4: duplicar a revisão sem mudança não conta como escopo
                // revisto, nem com papel duplo de gestor do orçamento.
                // Revisão 024-fix, m4: revisão que não sucede nenhum serviço cotado (por
                // exemplo, irmã da cotada) tem resumo nulo e não conta como escopo revisto.
                if approved.is_some() {
                    let now = tx
                        .quotation_scope_signature(tenant, request, Some(revision.id))
                        .await?;
                    if now.is_none() {
                        return Err(conflict(
                            "approved_selection",
                            "Há escolha aprovada e a revisão escolhida não tem os serviços desta cotação: ela não parte da revisão cotada ou retirou todos os serviços cotados. Escolha a revisão cotada ou uma criada a partir dela que mantenha algum serviço cotado. Nada foi gravado.",
                        ));
                    }
                    if now == tx.quotation_scope_signature(tenant, request, None).await? {
                        return Err(same_scope());
                    }
                }
                done(
                    tx.quotation_insert(
                        tenant,
                        &NewQuotation {
                            id: new,
                            budget_id: budget,
                            variation_id: revision.variation_id,
                            revision_id: revision.id,
                            revision_sequence: revision.sequence,
                            scope_hash: &hash,
                            round: l.request.round + 1,
                            previous_id: Some(request),
                            round_reason: Some(&reason),
                            title: &l.request.title,
                            criteria: &l.request.criteria,
                            requested_days: l.request.requested_days,
                            hide_internal_prices: l.request.hide_internal_prices,
                            actor: actor.id,
                        },
                    )
                    .await?,
                )?;
                // Revisão 023-fix, m2: os serviços da revisão que sucedem os cotados (pela
                // cadeia de criação das revisões, não pelo código, que pode repetir), cada um
                // com a chave do item da rodada anterior.
                let successors = tx
                    .quotation_successors(tenant, request, revision.id)
                    .await?;
                let keys: BTreeMap<Uuid, Uuid> = successors.iter().copied().collect();
                let wanted: Vec<String> = successors.iter().map(|(i, _)| i.to_string()).collect();
                if wanted.is_empty() {
                    return Err(input(
                        "A revisão escolhida não tem os serviços desta cotação. Crie uma cotação nova.",
                    ));
                }
                self.quotation_snapshot(tx, tenant, budget, new, revision.id, &wanted, &keys)
                    .await?;
                let mut invited = 0;
                // Revisão 023-fix, m6: quem não foi convidado de novo aparece na resposta.
                let mut skipped: Vec<String> = Vec::new();
                for i in l.invitations.iter().filter(|i| i.state != "withdrawn") {
                    let now = tx.now().await?;
                    if !access::actions_on(tx, tenant, i.responder_id, budget, now)
                        .await?
                        .is_empty()
                    {
                        skipped.push(format!(
                            "{} (quem responde passou a ter vínculo neste orçamento)",
                            i.supplier_name
                        ));
                        continue;
                    }
                    if tx
                        .quotation_invitation_insert(
                            tenant,
                            Uuid::new_v4(),
                            new,
                            budget,
                            i.supplier_party_id,
                            i.responder_id,
                            actor.id,
                        )
                        .await?
                        == Saved::Done
                    {
                        invited += 1;
                    } else {
                        skipped.push(format!(
                            "{} (o fornecedor ou quem responde por ele deixou de atender às condições do convite: cadastro inativo, administração, vínculo ou permissão de cadastros)",
                            i.supplier_name
                        ));
                    }
                }
                done(
                    tx.quotation_change(
                        tenant,
                        request,
                        version,
                        &RequestChange::Supersede,
                        actor.id,
                    )
                    .await?,
                )?;
                if let Some(d) = l.live_decision() {
                    done(
                        tx.quotation_decision_set(
                            tenant,
                            d.id,
                            d.version,
                            "invalidated",
                            Some("Escolha anulada pela nova rodada da cotação."),
                            None,
                            actor.id,
                        )
                        .await?,
                    )?;
                    inbox::selection_settled(tx, tenant, d.id, "invalidated", false, actor.id)
                        .await?;
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_round_opened", new)
                        .versions(None, 1)
                        .after("rodada_anterior", l.request.round.to_string())
                        .after("revisao", revision.sequence.to_string())
                        .after("convites", invited.to_string())
                        .after("convites_nao_copiados", skipped.len().to_string())
                        .reason(&reason),
                )
                .await?;
                let not_copied = if skipped.is_empty() {
                    String::new()
                } else {
                    format!(
                        " Não copiados: {}. Convide de novo depois de resolver, ou siga sem eles.",
                        skipped.join("; ")
                    )
                };
                Ok((
                    format!(
                        "Rodada {} criada em preparação, com {invited} convite(s) copiado(s). A rodada anterior fica guardada e a escolha dela, se havia, foi anulada.{not_copied} Defina o prazo e abra.",
                        l.request.round + 1
                    ),
                    new,
                ))
            }
            QuotationCommand::Cancel { reason, .. } => {
                if !matches!(
                    state,
                    RequestState::Draft | RequestState::Open | RequestState::Closed
                ) {
                    return Err(conflict(
                        "quotation_state",
                        "Esta cotação já foi encerrada por outra rodada ou cancelada. Nada foi gravado.",
                    ));
                }
                if let Some(live) = l.live_decision() {
                    // Revisão 025-fix, I-1: a escolha aprovada não é recusada; a mensagem diz
                    // a saída que funciona em cada caso.
                    return Err(conflict(
                        "decision_exists",
                        if live.state == "approved" {
                            "Há escolha aprovada nesta cotação, e ela não é cancelada. Para contratar outro fornecedor ou outro escopo, crie uma nova cotação a partir da revisão atual do orçamento. Nada foi gravado."
                        } else {
                            "Há escolha pendente nesta cotação. Para cancelar, peça antes a quem aprova escolhas que a recuse. Nada foi gravado."
                        },
                    ));
                }
                let reason = line_text(
                    reason,
                    10,
                    500,
                    "Explique o cancelamento com 10 a 500 caracteres, numa linha.",
                )?;
                done(
                    tx.quotation_change(
                        tenant,
                        request,
                        version,
                        &RequestChange::Cancel(&reason),
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quotation_cancelled", request)
                        .versions(Some(version), version + 1)
                        .reason(&reason),
                )
                .await?;
                Ok((
                    "Cotação cancelada. Propostas e histórico ficam guardados.".into(),
                    request,
                ))
            }
            QuotationCommand::Create { .. } => unreachable!("tratado acima"),
        }
    }

    /// Grava a fotografia dos serviços escolhidos (todos quando vazio) com o preço interno.
    #[allow(clippy::too_many_arguments)]
    async fn quotation_snapshot(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        budget: Uuid,
        request: Uuid,
        revision: Uuid,
        wanted: &[String],
        keys: &BTreeMap<Uuid, Uuid>,
    ) -> Result<usize, AuthError> {
        let items = tx.budget_items(tenant, revision).await?;
        let mut chosen = BTreeSet::new();
        for w in wanted {
            let v = id(w)?;
            if !items.iter().any(|i| i.id == v) || !chosen.insert(v) {
                return Err(input("Escolha serviços desta revisão, sem repetir."));
            }
        }
        let selected: Vec<&StoredBudgetItem> = items
            .iter()
            .filter(|i| chosen.is_empty() || chosen.contains(&i.id))
            .collect();
        if selected.is_empty() {
            return Err(input("A revisão não tem serviços para cotar."));
        }
        if selected.len() > rules::MAX_ITEMS {
            return Err(input("A cotação aceita até 2.000 serviços."));
        }
        let ids: Vec<(Uuid, Uuid)> = selected
            .iter()
            .map(|i| {
                (
                    Uuid::new_v4(),
                    keys.get(&i.id).copied().unwrap_or_else(Uuid::new_v4),
                )
            })
            .collect();
        let rows: Vec<NewItem<'_>> = selected
            .iter()
            .zip(ids.iter())
            .enumerate()
            .map(|(n, (i, (row, key)))| NewItem {
                id: *row,
                item_key: *key,
                budget_item_id: i.id,
                position: i32::try_from(n + 1).unwrap_or(i32::MAX),
                code: &i.code,
                description: &i.description,
                unit: &i.unit,
                quantity: &i.quantity,
                internal_unit_price: &i.unit_price,
            })
            .collect();
        done(
            tx.quotation_items_insert(tenant, request, budget, &rows)
                .await?,
        )?;
        Ok(rows.len())
    }

    /// Planilha para proposta (ORC23): serviços da cotação, sem preços internos ocultos,
    /// para quem conduz ou para quem responde pelo fornecedor convidado.
    pub async fn quotation_sheet(
        &self,
        token: &str,
        request: &str,
        supplier: bool,
    ) -> Result<QuotationSheetFile, AuthError> {
        self.limit("quotation-sheet", token, 30, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let fail = if supplier { not_found } else { unavailable };
        let tenant = selection.tenant_id.ok_or_else(fail)?;
        tx.org_set_tenant(tenant).await?;
        let member = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(fail)?;
        let rid = Uuid::parse_str(request).map_err(|_| fail())?;
        // Para quem responde por fornecedor, o identificador é o do próprio convite ativo
        // numa cotação já aberta; qualquer outro recebe a mesma resposta.
        let own = if supplier {
            let mine = tx.quotation_own_invitations(tenant, actor.id).await?;
            Some(
                mine.into_iter()
                    .find(|i| i.id == rid && i.state != "withdrawn")
                    .ok_or_else(fail)?,
            )
        } else {
            None
        };
        let request_id = own.as_ref().map_or(rid, |i| i.request_id);
        let q = tx
            .quotation_request(tenant, request_id, false)
            .await?
            .ok_or_else(fail)?;
        let state = request_state(&q);
        let (hide, who) = if let Some(inv) = &own {
            if state == RequestState::Draft
                || !supplier_eligible(&mut tx, tenant, &member, q.budget_id).await?
            {
                return Err(fail());
            }
            (true, inv.supplier_name.clone())
        } else {
            let reachable = quotation_budgets(&mut tx, tenant, actor.id).await?;
            if !reachable.contains(&q.budget_id) {
                return Err(fail());
            }
            if !abilities(&mut tx, tenant, actor.id, q.budget_id)
                .await?
                .manage
            {
                return Err(manage_denied());
            }
            (q.hide_internal_prices, String::new())
        };
        let items = tx.quotation_items(tenant, q.id).await?;
        // O banco já esconde os preços do fornecedor quando o comprador oculta.
        let prices: BTreeMap<Uuid, String> = if hide && !supplier {
            BTreeMap::new()
        } else {
            tx.quotation_item_prices(tenant, q.id)
                .await?
                .into_iter()
                .collect()
        };
        let show_prices = !q.hide_internal_prices && !prices.is_empty();
        use canteiro_spreadsheet::{NumberStyle, Out};
        let number = |v: &str, style| Out::Number {
            canonical: v.to_owned(),
            fallback: canteiro_contracts::forms::format_decimal_pt_br(v),
            style,
        };
        let mut header = vec![
            Out::Header("Item".into()),
            Out::Header("Código".into()),
            Out::Header("Descrição".into()),
            Out::Header("Unidade".into()),
            Out::Header("Quantidade".into()),
        ];
        if show_prices {
            header.push(Out::Header("Preço de referência (R$)".into()));
        }
        header.extend([
            Out::Header("Preço unitário proposto (R$)".into()),
            Out::Header("Situação (cotado, não cotado, excluído)".into()),
            Out::Header("Observação".into()),
        ]);
        let mut rows = vec![header];
        for i in &items {
            let qty = i
                .quantity
                .parse::<Quantity>()
                .map(|v| v.to_string())
                .unwrap_or_default();
            let mut row = vec![
                Out::Text(i.position.to_string()),
                Out::Text(i.code.clone()),
                Out::Text(i.description.clone()),
                Out::Text(i.unit.clone()),
                number(&qty, NumberStyle::Precise),
            ];
            if show_prices {
                let p = prices
                    .get(&i.id)
                    .and_then(|p| p.parse::<UnitPrice>().ok())
                    .map(|p| p.to_string())
                    .unwrap_or_default();
                row.push(number(&p, NumberStyle::Precise));
            }
            row.extend([Out::Empty, Out::Empty, Out::Empty]);
            rows.push(row);
        }
        let meta = vec![
            vec![Out::Header("Campo".into()), Out::Header("Valor".into())],
            vec![Out::Text("Cotação".into()), Out::Text(q.title.clone())],
            vec![Out::Text("Rodada".into()), Out::Text(q.round.to_string())],
            vec![Out::Text("Prazo de envio".into()), Out::Text(deadline_label(q.deadline_at))],
            vec![Out::Text("Fornecedor".into()), Out::Text(who)],
            vec![Out::Text("Regras".into()), Out::Text(rules::RULESET.into())],
            vec![Out::Text("Orientação".into()), Out::Text("Envie a proposta pelo Canteiro 360. O total de cada linha é a quantidade vezes o preço unitário, truncado em duas casas.".into())],
        ];
        let mut widths = vec![6, 14, 60, 9, 14];
        if show_prices {
            widths.push(18);
        }
        widths.extend([18, 22, 40]);
        let bytes = canteiro_spreadsheet::write_xlsx(&[
            ("Servicos", rows, widths),
            ("Cotacao", meta, vec![22, 70]),
        ])
        .map_err(|_| AuthError::unavailable())?;
        let draft = AuditDraft::new("quotation_sheet_issued", ENTITY, Some(q.id))
            .scope(Some(q.budget_id))
            .after("itens", items.len().to_string())
            .after("precos_de_referencia", show_prices);
        protection::record(&mut tx, tenant, actor.id, draft).await?;
        tx.commit().await?;
        Ok(QuotationSheetFile {
            file_name: format!("cotacao-rodada-{}.xlsx", q.round),
            media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            bytes,
        })
    }

    pub async fn supplier_context(&self, token: &str) -> Result<SupplierResponse, AuthError> {
        self.limit("supplier-context", token, 120, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = supplier_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(SupplierResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn supplier_execute(
        &self,
        token: &str,
        command: SupplierCommand,
        operation_key: Option<Uuid>,
    ) -> Result<SupplierResponse, AuthError> {
        self.limit("supplier-command", token, 60, 60).await?;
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
            .ok_or_else(not_found)?;
        let invitation = Uuid::parse_str(command.invitation_id()).map_err(|_| not_found())?;
        // O banco só devolve o convite ativo da própria pessoa; qualquer outro caso recebe
        // a mesma resposta.
        let inv = tx
            .quotation_invitation(tenant, invitation, true)
            .await?
            .filter(|i| i.responder_id == actor.id && i.state != "withdrawn")
            .ok_or_else(not_found)?;
        let q = tx
            .quotation_request(tenant, inv.request_id, false)
            .await?
            .ok_or_else(not_found)?;
        if request_state(&q) == RequestState::Draft
            || !supplier_eligible(&mut tx, tenant, &own, q.budget_id).await?
        {
            return Err(not_found());
        }
        let act = supplier_act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            let state = supplier_state(&mut tx, &actor).await?;
            tx.commit().await?;
            return Ok(SupplierResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
            });
        }
        let now = tx.now().await?;
        let open = request_state(&q) == RequestState::Open
            && q.deadline_at.is_some_and(|d| now < d)
            && inv.state == "invited";
        let closed = || {
            conflict(
                "submission_closed",
                "O envio desta cotação está encerrado (prazo terminou, recebimento encerrado ou convite declinado). Nada foi gravado.",
            )
        };
        let today = date(&tx.quotation_today().await?)?;
        let l = load(&mut tx, tenant, q, false).await?;
        let mine: Vec<&StoredProposal> = l
            .proposals
            .iter()
            .filter(|p| p.invitation_id == inv.id)
            .collect();
        let current_number = mine.iter().map(|p| p.number).max().unwrap_or(0);
        let audit = |action: &'static str| {
            AuditDraft::new(action, "quotation_invitation", Some(inv.id))
                .scope(Some(l.request.budget_id))
                .after("regras", rules::RULESET)
        };
        let message = match &command {
            SupplierCommand::Submit {
                expected_number,
                proposal,
                ..
            } => {
                if !open {
                    return Err(closed());
                }
                if *expected_number != current_number {
                    return Err(conflict(
                        "version_conflict",
                        "Você já enviou outra versão desta proposta em outra tela. O que você digitou continua aqui; atualize para conferir e envie de novo. Nada foi gravado.",
                    ));
                }
                let t = typed(&l.domain_items()?, proposal, today)?;
                let (_, number) =
                    save_proposal(&mut tx, tenant, &l, &inv, &t, "supplier", &[], actor.id).await?;
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    audit("quotation_proposal_submitted").after("numero", number.to_string()),
                )
                .await?;
                if number == 1 {
                    "Proposta enviada. Até o prazo, você pode enviar nova versão; a anterior fica guardada.".to_owned()
                } else {
                    format!("Versão {number} enviada. Ela substitui a anterior, que fica guardada.")
                }
            }
            SupplierCommand::Withdraw {
                expected_number, ..
            } => {
                if !open {
                    return Err(closed());
                }
                let current = mine.iter().find(|p| p.state == "submitted").filter(|p| p.number == *expected_number).ok_or_else(|| conflict("version_conflict", "Não há proposta vigente nesta versão. Atualize a página. Nada foi gravado."))?;
                done(
                    tx.quotation_proposal_withdraw(tenant, current.id, actor.id)
                        .await?,
                )?;
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    audit("quotation_proposal_withdrawn")
                        .after("numero", current.number.to_string()),
                )
                .await?;
                "Proposta retirada. Até o prazo, você pode enviar nova versão.".to_owned()
            }
            SupplierCommand::Decline {
                expected_version,
                reason,
                ..
            } => {
                if !open {
                    return Err(closed());
                }
                if inv.version != *expected_version {
                    return Err(version_conflict());
                }
                let reason = line_text(
                    reason,
                    10,
                    500,
                    "Explique o motivo com 10 a 500 caracteres, numa linha.",
                )?;
                done(
                    tx.quotation_invitation_state(
                        tenant,
                        inv.id,
                        inv.version,
                        "declined",
                        &reason,
                        actor.id,
                    )
                    .await?,
                )?;
                protection::record(
                    &mut tx,
                    tenant,
                    actor.id,
                    audit("quotation_declined").reason(&reason),
                )
                .await?;
                "Você declinou do convite. Quem conduz a cotação verá o motivo.".to_owned()
            }
        };
        let result = protection::OperationResult {
            message: message.clone(),
            subject: Some(inv.id.to_string()),
            replay_message: None,
            scope_id: None,
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            None,
            Some("quotation_invitation"),
            Some(inv.id),
        )
        .await?;
        let state = supplier_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(SupplierResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }
}

/// Planilha para proposta.
pub struct QuotationSheetFile {
    pub file_name: String,
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

async fn supplier_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
) -> Result<SupplierState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = SupplierState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        invitations: vec![],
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
    state.today = tx.quotation_today().await?;
    let now = tx.now().await?;
    for inv in tx.quotation_own_invitations(tenant, actor.id).await? {
        let Some(q) = tx.quotation_request(tenant, inv.request_id, false).await? else {
            continue;
        };
        if !supplier_eligible(tx, tenant, &own, q.budget_id).await? {
            continue;
        }
        let rs = request_state(&q);
        let open = rs == RequestState::Open
            && q.deadline_at.is_some_and(|d| now < d)
            && inv.state == "invited";
        let l = load(tx, tenant, q, false).await?;
        let mine: Vec<&StoredProposal> = l
            .proposals
            .iter()
            .filter(|p| p.invitation_id == inv.id)
            .collect();
        let label = match (rs, open, inv.state.as_str()) {
            (_, _, "declined") => "Você declinou",
            (_, true, _) => "Aberta para envio",
            (RequestState::Open, false, _) => "Prazo encerrado",
            (RequestState::Cancelled, _, _) => "Cancelada por quem conduz",
            (RequestState::Superseded, _, _) => "Substituída por nova rodada",
            _ => "Recebimento encerrado",
        };
        state.invitations.push(SupplierInvitation {
            invitation_id: inv.id.to_string(),
            supplier: inv.supplier_name.clone(),
            title: l.request.title.clone(),
            criteria: l.request.criteria.clone(),
            requested_days: l.request.requested_days,
            round: l.request.round,
            state_label: label.into(),
            open,
            declined: inv.state == "declined",
            deadline_label: deadline_label(l.request.deadline_at),
            version: inv.version,
            current_number: mine.iter().map(|p| p.number).max().unwrap_or(0),
            items: l
                .items
                .iter()
                .map(|i| ItemView {
                    id: i.id.to_string(),
                    position: i.position,
                    code: i.code.clone(),
                    description: i.description.clone(),
                    unit: i.unit.clone(),
                    quantity: i
                        .quantity
                        .parse::<Quantity>()
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                    // O banco só entrega o preço quando quem conduz decidiu mostrar.
                    internal_unit_price: l.prices.get(&i.id).map(|p| p.to_string()),
                })
                .collect(),
            proposals: mine
                .iter()
                .rev()
                .map(|p| proposal_view(&l, p, true))
                .collect(),
        });
    }
    Ok(state)
}
