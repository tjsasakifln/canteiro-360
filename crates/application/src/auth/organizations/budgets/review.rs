//! Conferência, finalização e aprovação da revisão (issue 21; decisão 0019).
//!
//! - a conferência (ORC20) é calculada a cada leitura, com o mesmo cálculo da gravação,
//!   e lista o que impede finalizar, o que impede aprovar e os avisos, cada um com o
//!   lugar onde se corrige;
//! - finalizar (ORC08) exige Conferir orçamento no orçamento e nenhum impedimento;
//!   devolver exige Conferir ou Aprovar e motivo;
//! - aprovar (ORC09) exige Aprovar orçamento, segundo fator, a regra de aprovação do
//!   orçamento, alçada para o total e, quando a regra exige segregação, que a pessoa não
//!   tenha alterado nem finalizado a revisão nem esteja ligada a quem o fez por delegação;
//! - a prévia é resumida por seção; qualquer mudança entre a prévia e o clique recusa o
//!   ato e diz o que mudou (ORC08, aceite); a aprovação trava o que confere;
//! - desaprovar só a revisão aprovada mais recente da variação, sem contrato vinculado e
//!   sem outra revisão em preparação, com motivo, alçada para o total aprovado, a mesma
//!   segregação da aprovação e o mesmo número de pessoas independentes (decisão 0019,
//!   A11 e A15); quem aprovou é avisado pela caixa de pendências;
//! - quando a regra exige segregação (ou ainda não existe), quem alterou a revisão,
//!   inclusive o cabeçalho e a responsabilidade técnica, não finaliza (A6);
//! - os atos são definitivos.
use super::*;
use crate::auth::organizations::inbox;
use crate::auth::organizations::technical::{GateItem, budget_gate};
use canteiro_domain::access::{AccessAction, ApprovalRule};
use canteiro_domain::budget_review::{
    self as review_rules, Conference, ConferenceFacts, GroupFacts, ItemFacts, Level, Responsible,
    ReviewAction, ReviewError, Section, Target, TechnicalFacts,
};
use canteiro_domain::technical::Gate;
use canteiro_persistence::budget_reviews::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn hash_of(text: &str) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(text.as_bytes()))
}

fn review_error(error: ReviewError) -> AuthError {
    match error {
        ReviewError::Reason => input(error),
        _ => conflict("review_state", error.to_string()),
    }
}

fn review_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "review_denied",
        "Finalizar ou devolver a conferência exige vínculo vigente com Conferir orçamento (ou Aprovar orçamento, para devolver) neste orçamento. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}

fn approve_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "approve_denied",
        "Aprovar ou desaprovar exige vínculo vigente com Aprovar orçamento neste orçamento. Peça esse acesso ao administrador. Nada foi gravado.",
    )
}

fn approve_mfa() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "mfa_required",
        "Aprovar ou desaprovar orçamento exige a verificação em duas etapas. Ative e confirme na página de acesso e volte para aprovar. Nada foi gravado.",
    )
}

fn rule_required() -> AuthError {
    conflict(
        "policy_required",
        "Este orçamento ainda não tem regra de aprovação. Peça ao administrador para definir, em Permissões, na referência deste orçamento, o valor a partir do qual são exigidas duas aprovações e se quem alterou fica impedido. Nada foi gravado.",
    )
}

/// Ordem fixa das seções do resumo da conferência.
const SECTIONS: [Section; 7] = Section::ALL;

/// Revisão 025-fix, I-2: a saída real para mudar o orçamento quando a origem da escolha
/// ligada a contrato formalizado não volta para conferência. Enquanto ela estiver
/// finalizada, nenhuma outra revisão da variação é criada; a aprovação dela libera a nova.
const LOCKED_ORIGIN_WAY: &str = "Para mudar o orçamento, a revisão precisa antes ser aprovada por quem tem a alçada; depois, crie uma nova revisão a partir dela. Enquanto ela estiver finalizada, nenhuma outra revisão desta variação é criada. Se ninguém puder aprová-la (alçada ou segregação), a variação fica sem nova revisão até a decisão pendente do responsável pelo produto; fale com o administrador.";
const LOCKED_ORIGIN_NOTE: &str = "Esta revisão é a origem da cotação da escolha que sustenta um contrato formalizado e não volta para conferência. A mudança do contrato segue por aditivo. Para mudar o orçamento, a revisão precisa antes ser aprovada por quem tem a alçada; depois, crie uma nova revisão a partir dela. Enquanto ela estiver finalizada, nenhuma outra revisão desta variação é criada. Se ninguém puder aprová-la (alçada ou segregação), a variação fica sem nova revisão até a decisão pendente do responsável pelo produto; fale com o administrador.";
/// Revisão 025-fix, I-1: aviso antes de devolver ou desaprovar a origem de cotação.
const QUOTED_NOTE: &str = "Esta revisão é a origem de cotação em andamento ou de escolha pendente ou aprovada. Se for devolvida ou desaprovada, mesmo sem mudança, a escolha dessa cotação não poderá virar contrato: será preciso fazer nova cotação a partir da revisão atual.";
const QUOTED_DONE: &str = " Esta revisão é origem de cotação: a escolha dessa cotação não vira mais contrato; faça nova cotação depois de finalizar a revisão de novo.";

/// O que foi conferido, por seção, com o resumo de cada uma e o resumo geral.
pub(super) struct Review {
    pub content: Value,
    pub hashes: Vec<String>,
    pub hash: String,
    pub conference: Conference,
    pub total: ExactDecimal,
    pub rule: Option<StoredApprovalRule>,
    pub required: Option<u8>,
    pub responsible: Option<StoredResponsible>,
    pub gate: Vec<GateItem>,
}

fn level_text(level: Level) -> &'static str {
    level.as_str()
}

fn target_parts(t: &Target) -> (&'static str, String) {
    match t {
        Target::Header => ("header", String::new()),
        Target::Managers => ("managers", String::new()),
        Target::Sheet => ("sheet", String::new()),
        Target::Item(id) => ("item", id.clone()),
        Target::Group(id) => ("group", id.clone()),
        Target::Schedule => ("schedule", String::new()),
        Target::Technical => ("technical", String::new()),
        Target::Revision(s) => ("revision", s.to_string()),
    }
}

fn group_of(sheet: &Sheet, node: Uuid) -> Option<Uuid> {
    let mut cursor = sheet.node(node);
    // Até três níveis (grupo, etapa, subetapa).
    for _ in 0..4 {
        let c = cursor?;
        if c.parent_id.is_none() {
            return Some(c.id);
        }
        cursor = c.parent_id.and_then(|p| sheet.node(p));
    }
    None
}

/// Seção a seção, o mesmo cálculo para a tela, para finalizar e para aprovar.
#[allow(clippy::too_many_arguments)]
pub(super) async fn compute(
    tx: &mut AuthTransaction,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    variation: Option<&StoredVariation>,
    sheet: &Sheet,
    plan: &Plan,
    acts: &[StoredReviewAct],
) -> Result<Review, AuthError> {
    let tenant = reach.tenant;
    let numbers = sheet.numbers()?;
    let totals = sheet.totals()?;
    let rows = sheet.rows()?;
    let responsible = tx.budget_responsible(tenant, b.id).await?;
    let managers = tx
        .budget_managers(tenant, b.id)
        .await?
        .iter()
        .filter(|m| m.inactivated_at.is_none())
        .count();
    let gate = Box::pin(budget_gate(tx, tenant, b.id, Gate::BudgetFinalize)).await?;
    let rule = tx.budget_approval_rule(tenant, b.id).await?;
    let approved: Vec<i32> = tx
        .budget_variation_approved(tenant, r.variation_id)
        .await?
        .into_iter()
        .filter(|(id, _)| *id != r.id)
        .map(|(_, s)| s)
        .collect();
    let total = totals.revision_total;
    let required = rule.as_ref().map(|p| {
        if total >= dec(&p.threshold) {
            u8::try_from(p.approvals_above_threshold).unwrap_or(2)
        } else {
            1
        }
    });

    // Seções.
    let revision = json!({
        "orcamento": b.id.to_string(),
        "titulo": b.title,
        "natureza": b.nature,
        "versao_orcamento": b.version.to_string(),
        "revisao_id": r.id.to_string(),
        "revisao": r.sequence.to_string(),
        "versao_revisao": r.version.to_string(),
        "variacao": variation.map(|v| v.name.clone()).unwrap_or_default(),
        "obra": variation.map(|v| v.work_name.clone()).unwrap_or_default(),
        "politica_calculo": rules::BUDGET_POLICY,
    });
    let person = match &responsible {
        Some(p) => json!({
            "id": p.id.to_string(),
            "nome": p.name,
            "conselho": p.council.clone().unwrap_or_default(),
            "registro": p.registration.clone().unwrap_or_default(),
            "uf": p.registration_uf.clone().unwrap_or_default(),
            "profissao": p.profession.clone().unwrap_or_default(),
            "ativo": p.active,
        }),
        None => Value::Null,
    };
    let mut levels = vec![];
    let mut services = vec![];
    for row in &rows {
        if row.kind == "item" {
            let Some(i) = Uuid::parse_str(&row.id).ok().and_then(|id| sheet.item(id)) else {
                return Err(refused());
            };
            services.push(json!({
                "numero": row.number,
                "codigo": i.code,
                "descricao": i.description,
                "unidade": i.unit,
                "quantidade": i.quantity,
                "preco_unitario": i.unit_price,
                "total": i.line_total,
            }));
        } else {
            levels.push(json!({
                "numero": row.number,
                "tipo": row.kind,
                "titulo": row.title,
                "grupo_servico": row.service_group,
                "total": totals.by_node.get(&row.id).copied().unwrap_or(ExactDecimal::ZERO).to_string(),
            }));
        }
    }
    let sheet_section = json!({
        "niveis": levels,
        "servicos": services,
        "total": total.to_string(),
        "conferido": totals.reconciled,
    });
    let number_of = |id: Uuid| numbers.get(&id.to_string()).cloned().unwrap_or_default();
    let mut cells: Vec<(String, i32, String)> = plan
        .cells
        .iter()
        .filter_map(|c| {
            let period = plan.periods.iter().find(|p| p.id == c.period_id)?;
            Some((number_of(c.group_id), period.position, c.percent.clone()))
        })
        .collect();
    cells.sort();
    let percents: Vec<Value> = cells
        .into_iter()
        .map(|(g, p, v)| json!({"grupo": g, "periodo": p.to_string(), "percentual": v}))
        .collect();
    let periods: Vec<Value> = plan
        .periods
        .iter()
        .map(|p| {
            json!({
                "numero": p.position.to_string(),
                "inicio": p.start_date.to_string(),
                "fim": p.end_date.to_string(),
                "dias": p.days.to_string(),
            })
        })
        .collect();
    let schedule = match &plan.spec {
        Some(s) => json!({
            "inicio": s.start_date.to_string(),
            "prazo_dias": s.duration_days.to_string(),
            "calendario": s.calendar_policy,
            "periodos": periods,
            "percentuais": percents,
        }),
        None => Value::Null,
    };
    let technical = Value::Array(
        gate.iter()
            .map(|g| {
                json!({
                    "exigencia": g.obligation.to_string(),
                    "versao": g.version.to_string(),
                    "descricao": g.label,
                    "evento": if g.blocking { "finalizar" } else { "aprovar" },
                    "situacao": g.state,
                    "atendida_por": g.satisfied_by,
                    "evidencia": g.evidence.map(|(id, v, d)| json!({
                        "id": id.to_string(),
                        "versao": v.to_string(),
                        "documento": d.map(|d| d.to_string()).unwrap_or_default(),
                    })).unwrap_or(Value::Null),
                })
            })
            .collect(),
    );
    let rule_section = match &rule {
        Some(p) => json!({
            "versao": p.version.to_string(),
            "limiar": p.threshold,
            "aprovacoes_acima_do_limiar": p.approvals_above_threshold.to_string(),
            "segregacao": p.segregate_proposer,
            "aprovacoes_exigidas": required.unwrap_or(1).to_string(),
        }),
        None => Value::Null,
    };
    let early = [
        hash_of(&protection::canonical_json(&revision)),
        hash_of(&protection::canonical_json(&person)),
        hash_of(&protection::canonical_json(&sheet_section)),
        hash_of(&protection::canonical_json(&schedule)),
    ];

    // Conferência.
    let mut groups = vec![];
    let mut has: BTreeSet<Uuid> = BTreeSet::new();
    for i in &sheet.items {
        if let Some(g) = group_of(sheet, i.node_id) {
            has.insert(g);
        }
    }
    let mut ordered: Vec<&StoredNode> = sheet.nodes.iter().filter(|n| n.kind == "group").collect();
    ordered.sort_by(|a, b| a.position.cmp(&b.position).then(a.id.cmp(&b.id)));
    for g in ordered {
        groups.push(GroupFacts {
            id: g.id.to_string(),
            number: number_of(g.id),
            title: g.title.clone(),
            has_items: has.contains(&g.id),
            closure: if plan.spec.is_some() {
                Some(plan.closure(g.id)?)
            } else {
                None
            },
        });
    }
    let mut items = vec![];
    for row in rows.iter().filter(|x| x.kind == "item") {
        let Some(i) = Uuid::parse_str(&row.id).ok().and_then(|id| sheet.item(id)) else {
            return Err(refused());
        };
        items.push(ItemFacts {
            id: row.id.clone(),
            number: row.number.clone(),
            code: i.code.clone(),
            quantity_zero: dec(&i.quantity).is_zero(),
            price_zero: dec(&i.unit_price).is_zero(),
        });
    }
    // O cabeçalho, o responsável, a planilha e o cronograma não mudam depois da
    // finalização sem nova conferência.
    let mut changed = vec![];
    if RevisionState::parse(&r.state) == Some(RevisionState::Finalized)
        && let Some(f) = acts
            .iter()
            .rev()
            .find(|a| a.action == "finalize" && a.revision_version == r.version - 1)
    {
        let then: Vec<String> = f
            .sections
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        for (n, now) in early.iter().enumerate() {
            // A versão da revisão avança com a finalização: compara-se o restante.
            if n == 0 {
                let mut was = revision.clone();
                if let Some(m) = was.as_object_mut() {
                    m.insert(
                        "versao_revisao".into(),
                        Value::String((r.version - 1).to_string()),
                    );
                }
                if then.first().map(String::as_str)
                    != Some(hash_of(&protection::canonical_json(&was)).as_str())
                {
                    changed.push(SECTIONS[n]);
                }
            } else if then.get(n) != Some(now) {
                changed.push(SECTIONS[n]);
            }
        }
    }
    let conference = review_rules::conference(&ConferenceFacts {
        items,
        groups,
        schedule: plan.spec.is_some(),
        reconciled: totals.reconciled,
        responsible: match &responsible {
            None => Responsible::Missing,
            Some(p) if !p.active => Responsible::Inactive,
            Some(_) => Responsible::Active,
        },
        managers,
        technical: gate
            .iter()
            .map(|g| TechnicalFacts {
                label: g.label.clone(),
                at_finalize: g.blocking,
                pending: g.state == "pending",
                missing: g.missing.clone(),
            })
            .collect(),
        other_approved: approved,
        changed_since_finalize: changed,
    });
    let findings = Value::Array(
        conference
            .findings
            .iter()
            .map(|f| {
                let (kind, id) = target_parts(&f.target);
                json!({"codigo": f.code, "peso": level_text(f.level), "alvo": kind, "id": id, "texto": f.message})
            })
            .collect(),
    );
    let content = json!({
        "revisao": revision,
        "responsavel": person,
        "servicos": sheet_section,
        "cronograma": schedule,
        "tecnico": technical,
        "regra": rule_section,
        "conferencia": findings,
    });
    let mut hashes: Vec<String> = early.to_vec();
    for section in &SECTIONS[4..] {
        hashes.push(hash_of(&protection::canonical_json(
            &content[section.key()],
        )));
    }
    let hash = hash_of(
        &SECTIONS
            .iter()
            .zip(&hashes)
            .map(|(s, h)| format!("{}={h}", s.key()))
            .collect::<Vec<_>>()
            .join(";"),
    );
    Ok(Review {
        content,
        hashes,
        hash,
        conference,
        total,
        rule,
        required,
        responsible,
        gate,
    })
}

/// Seções que mudaram entre a prévia vista e a atual.
fn changed_sections(seen: &[String], now: &[String]) -> String {
    let names: Vec<&str> = SECTIONS
        .iter()
        .zip(now)
        .enumerate()
        .filter(|(n, (_, h))| seen.get(*n) != Some(*h))
        .map(|(_, (s, _))| s.label())
        .collect();
    if names.is_empty() || seen.len() != SECTIONS.len() {
        "o conteúdo conferido".into()
    } else {
        names.join("; ")
    }
}

fn review_changed(seen: &[String], now: &[String]) -> AuthError {
    conflict(
        "review_changed",
        format!(
            "A revisão mudou depois da conferência que você viu. Mudou: {}. Confira a conferência atual e repita o ato. Nada foi gravado.",
            changed_sections(seen, now)
        ),
    )
}

fn check_seen(hash: &str, sections: &[String]) -> Result<(), AuthError> {
    let hex = |h: &str| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit());
    if !hex(hash.trim()) || sections.len() > SECTIONS.len() || !sections.iter().all(|s| hex(s)) {
        return Err(input(
            "Confira de novo a revisão: a conferência enviada não é válida. Nada foi gravado.",
        ));
    }
    Ok(())
}

/// Atos de conferir e aprovar que a pessoa tem neste orçamento.
pub(super) struct Powers {
    pub review: bool,
    pub approve: bool,
}

pub(super) async fn powers(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    budget: Uuid,
) -> Result<Powers, AuthError> {
    let acts = access::actions_on(tx, reach.tenant, actor.id, budget, reach.now).await?;
    Ok(Powers {
        review: acts.contains(&AccessAction::ReviewBudget),
        approve: acts.contains(&AccessAction::ApproveBudget),
    })
}

/// Antes da chave de operação: o mesmo direito do ato original.
pub(super) async fn authorize_step(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    budget: Uuid,
    step: &ReviewStep,
) -> Result<(), AuthError> {
    let can = Box::pin(powers(tx, actor, reach, budget)).await?;
    match step {
        ReviewStep::Finalize { .. } if !can.review => Err(review_denied()),
        ReviewStep::Return { .. } if !(can.review || can.approve) => Err(review_denied()),
        ReviewStep::Approve { .. } | ReviewStep::Unapprove { .. } if !can.approve => {
            Err(approve_denied())
        }
        ReviewStep::Approve { .. } | ReviewStep::Unapprove { .. } if !actor.mfa => {
            Err(approve_mfa())
        }
        _ => Ok(()),
    }
}

/// Quem alterou a revisão e quem a finalizou na versão atual.
async fn involved(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    acts: &[StoredReviewAct],
) -> Result<(Uuid, Vec<Uuid>), AuthError> {
    let mut people = tx.budget_revision_editors(tenant, r.id).await?;
    let finalizer = acts
        .iter()
        .rev()
        .find(|a| a.action == "finalize" && a.revision_version == r.version - 1)
        .map(|a| a.actor_id);
    if let Some(f) = finalizer {
        people.push(f);
    }
    people.sort();
    people.dedup();
    let proposer = finalizer
        .or_else(|| people.first().copied())
        .ok_or_else(refused)?;
    Ok((proposer, people))
}

fn signatures(r: &StoredBudgetRevision, acts: &[StoredReviewAct], hash: &str) -> Vec<(Uuid, Uuid)> {
    acts.iter()
        .filter(|a| {
            a.action == "sign"
                && a.revision_version == r.version
                && a.review_hash.as_deref() == Some(hash)
        })
        .filter_map(|a| a.grant_id.map(|g| (a.actor_id, g)))
        .collect()
}

fn approval_rule(p: &StoredApprovalRule) -> Result<ApprovalRule, AuthError> {
    Ok(ApprovalRule {
        threshold: Money::new(dec(&p.threshold)).map_err(|_| refused())?,
        approvals_above_threshold: u8::try_from(p.approvals_above_threshold)
            .map_err(|_| refused())?,
        segregate_proposer: p.segregate_proposer,
    })
}

#[allow(clippy::too_many_arguments)]
async fn approval(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    acts: &[StoredReviewAct],
    review: &Review,
) -> Result<Option<access::BudgetApproval>, AuthError> {
    let Some(p) = &review.rule else {
        return Ok(None);
    };
    let (proposer, people) = involved(tx, reach.tenant, r, acts).await?;
    Ok(Some(
        Box::pin(access::budget_approval(
            tx,
            reach.tenant,
            actor.id,
            b.id,
            (r.id, r.version),
            proposer,
            people,
            Money::new(review.total).map_err(|_| refused())?,
            approval_rule(p)?,
            &signatures(r, acts, &review.hash),
            reach.now,
        ))
        .await?,
    ))
}

/// A regra exige segregação, ou ainda não existe: quem alterou a revisão não a finaliza.
fn segregates(rule: Option<&StoredApprovalRule>) -> bool {
    rule.is_none_or(|p| p.segregate_proposer)
}

/// Quem alterou a revisão ou está ligado por delegação a essa pessoa (impedido de
/// finalizar quando a regra segrega).
async fn finalize_conflict(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    rule: Option<&StoredApprovalRule>,
) -> Result<bool, AuthError> {
    if !segregates(rule) {
        return Ok(false);
    }
    let authors = tx.budget_revision_editors(reach.tenant, r.id).await?;
    let linked = Box::pin(access::delegation_linked(
        tx,
        reach.tenant,
        b.id,
        authors.clone(),
        &inbox::BUDGET_VIA,
    ))
    .await?;
    Ok(authors.contains(&actor.id) || linked.contains(&actor.id))
}

fn finalize_conflict_error() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "review_conflict",
        "Você alterou esta revisão, ou está ligado por delegação a quem a alterou. Pela regra deste orçamento, outra pessoa com Conferir orçamento finaliza a conferência. Nada foi gravado.",
    )
}

/// Desaprovação em curso da aprovação vigente.
struct Unapproval {
    approval: Uuid,
    total: ExactDecimal,
    required: u8,
    authority: access::BudgetApproval,
    mine_signed: bool,
    /// Quem assinou a aprovação vigente.
    approvers: BTreeSet<Uuid>,
    /// Quem alterou ou finalizou a revisão.
    involved: Vec<Uuid>,
    /// Confirmações válidas registradas.
    pending: usize,
}

async fn unapproval(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    acts: &[StoredReviewAct],
    rule: Option<&StoredApprovalRule>,
) -> Result<Option<Unapproval>, AuthError> {
    let Some(ap) = acts.iter().rev().find(|a| {
        a.action == "approve"
            && a.revision_version == r.version - 1
            && !acts
                .iter()
                .any(|u| u.action == "unapprove" && u.approval_id == Some(a.id))
    }) else {
        return Ok(None);
    };
    let total = dec(ap.total.as_deref().unwrap_or("0"));
    let recorded = u8::try_from(ap.required_approvals.unwrap_or(1)).unwrap_or(2);
    let current = rule.map_or(1, |p| {
        if total >= dec(&p.threshold) {
            u8::try_from(p.approvals_above_threshold).unwrap_or(2)
        } else {
            1
        }
    });
    let required = recorded.max(current);
    let mut people = tx.budget_revision_editors(reach.tenant, r.id).await?;
    let finalizer = acts
        .iter()
        .rev()
        .find(|a| a.action == "finalize" && a.revision_version == ap.revision_version - 1)
        .map(|a| a.actor_id);
    if let Some(f) = finalizer {
        people.push(f);
    }
    people.sort();
    people.dedup();
    let proposer = finalizer
        .or_else(|| people.first().copied())
        .ok_or_else(refused)?;
    let signed: Vec<(Uuid, Uuid)> = acts
        .iter()
        .filter(|a| {
            a.action == "unapprove_sign"
                && a.approval_id == Some(ap.id)
                && a.revision_version == r.version
        })
        .filter_map(|a| a.grant_id.map(|g| (a.actor_id, g)))
        .collect();
    let approvers = acts
        .iter()
        .filter(|a| {
            a.action == "sign"
                && a.revision_version == ap.revision_version
                && a.review_hash == ap.review_hash
        })
        .map(|a| a.actor_id)
        .collect();
    let authority = Box::pin(access::budget_approval(
        tx,
        reach.tenant,
        actor.id,
        b.id,
        (ap.id, r.version),
        proposer,
        people.clone(),
        Money::new(total).map_err(|_| refused())?,
        ApprovalRule {
            threshold: Money::new(ExactDecimal::ZERO).map_err(|_| refused())?,
            approvals_above_threshold: required,
            segregate_proposer: segregates(rule),
        },
        &signed,
        reach.now,
    ))
    .await?;
    Ok(Some(Unapproval {
        approval: ap.id,
        total,
        required,
        mine_signed: signed.iter().any(|(who, _)| *who == actor.id),
        pending: usize::from(authority.valid),
        authority,
        approvers,
        involved: people,
    }))
}

fn finding_view(f: &review_rules::Finding) -> FindingView {
    let (kind, id) = target_parts(&f.target);
    FindingView {
        code: f.code.to_owned(),
        level: f.level.as_str().to_owned(),
        level_label: f.level.label().to_owned(),
        message: f.message.clone(),
        target_kind: kind.to_owned(),
        target_id: id,
        action_label: match &f.target {
            Target::Header => "Ir para o cabeçalho",
            Target::Managers => "Ver gestores",
            Target::Sheet => "Ir para a planilha",
            Target::Item(_) => "Ir para a linha",
            Target::Group(_) => "Ir para o cronograma do grupo",
            Target::Schedule => "Ir para o cronograma",
            Target::Technical => "Abrir obrigações técnicas",
            Target::Revision(_) => "Ver revisões",
        }
        .to_owned(),
    }
}

/// Rótulo de quem agiu (decisão 0018, R12; decisão 0019): e-mail só para o administrador
/// com segundo fator e para a própria pessoa.
fn author_label(actor: &Actor, reach: &Reach, a: &StoredReviewAct) -> String {
    if reach.administrator || a.actor_id == actor.id {
        a.actor_email.clone()
    } else {
        match a.action.as_str() {
            "finalize" => "Conferente do orçamento",
            "return" => "Conferente ou aprovador do orçamento",
            _ => "Aprovador do orçamento",
        }
        .to_owned()
    }
}

fn act_label(action: &str) -> &'static str {
    match action {
        "finalize" => "Conferência finalizada",
        "return" => "Devolvida para ajuste",
        "sign" => "Aprovação registrada",
        "approve" => "Revisão aprovada",
        "unapprove_sign" => "Desaprovação pedida ou confirmada",
        "unapprove" => "Revisão desaprovada",
        _ => "Ato da conferência",
    }
}

/// Conferência da revisão para a tela.
#[allow(clippy::too_many_arguments)]
pub(super) async fn view(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    variation: Option<&StoredVariation>,
    sheet: &Sheet,
    plan: &Plan,
    edit: bool,
) -> Result<ReviewView, AuthError> {
    let tenant = reach.tenant;
    let acts = tx.budget_review_acts(tenant, r.id).await?;
    let review = Box::pin(compute(tx, reach, b, r, variation, sheet, plan, &acts)).await?;
    let can = Box::pin(powers(tx, actor, reach, b.id)).await?;
    let state = RevisionState::parse(&r.state).unwrap_or(RevisionState::InReview);
    let lease = tx.allocation_peek(tenant, REVISION, r.id).await?;
    let other_editing = lease
        .as_ref()
        .is_some_and(|a| a.live && a.holder_id != actor.id);
    let full = reach.administrator || edit || can.review || can.approve;
    let mut notes = vec![];
    let conflicted = can.review
        && state.editable(r.contract_linked)
        && Box::pin(finalize_conflict(
            tx,
            actor,
            reach,
            b,
            r,
            review.rule.as_ref(),
        ))
        .await?;
    if conflicted {
        notes.push("Você alterou esta revisão, ou está ligado por delegação a quem a alterou. Pela regra deste orçamento, outra pessoa com Conferir orçamento finaliza a conferência.".into());
    }
    let can_finalize = can.review
        && state.editable(r.contract_linked)
        && review.conference.can_finalize()
        && !other_editing
        && !conflicted;
    if state == RevisionState::InReview && can.review && other_editing {
        notes.push(
            "Outra pessoa está editando a planilha. Finalize depois que a edição terminar."
                .to_owned(),
        );
    }
    let mut can_approve = false;
    let mut signed = String::new();
    if state == RevisionState::Finalized && !r.contract_linked && can.approve {
        if !actor.mfa {
            notes.push(
                "Para aprovar, ative a verificação em duas etapas na página de acesso.".into(),
            );
        } else if review.rule.is_none() {
            notes.push("Este orçamento ainda não tem regra de aprovação. O administrador a define em Permissões, na referência deste orçamento.".into());
        } else if !review.conference.can_approve() {
            notes.push("Resolva o que impede aprovar antes de aprovar.".into());
        } else if let Some(a) = Box::pin(approval(tx, actor, reach, b, r, &acts, &review)).await? {
            let mine_signed = signatures(r, &acts, &review.hash)
                .iter()
                .any(|(who, _)| *who == actor.id);
            match a.mine {
                access::Authority::Granted(_) if mine_signed => notes.push(
                    "Sua aprovação deste conteúdo já está registrada. Falta a aprovação de outra pessoa com alçada.".into(),
                ),
                access::Authority::Granted(_) => can_approve = true,
                access::Authority::Conflict => notes.push(
                    "Você alterou ou finalizou esta revisão, ou está ligado por delegação a quem o fez. Pela regra deste orçamento, outra pessoa aprova.".into(),
                ),
                access::Authority::Limit => notes.push(format!(
                    "Sua alçada não cobre o total desta revisão ({}). Peça a aprovação a quem tem alçada para esse valor.",
                    money(review.total)
                )),
                access::Authority::Denied => notes.push(
                    "Seu vínculo de aprovação não vale agora. Confira em Permissões.".into(),
                ),
            }
            if a.required > 1 {
                signed = format!(
                    "{} de {} aprovações independentes registradas para este conteúdo.",
                    a.valid, a.required
                );
            }
        }
    }
    let mut can_unapprove = false;
    if state == RevisionState::Approved && !r.contract_linked && can.approve {
        let others = tx
            .budget_variation_revisions(tenant, r.variation_id)
            .await?;
        let others: Vec<(i32, RevisionState, bool)> = others
            .into_iter()
            .filter(|(id, ..)| *id != r.id)
            .filter_map(|(_, n, st, linked)| RevisionState::parse(&st).map(|st| (n, st, linked)))
            .collect();
        if let Err(e) = review_rules::unapprove_allowed(r.sequence, &others) {
            notes.push(e.to_string());
        } else if tx.contract_base_locked(reach.tenant, b.id, r.id).await? {
            notes.push(
                "Esta revisão é a base de valor de um contrato formalizado e não é desaprovada. A mudança do contrato segue por aditivo.".into(),
            );
        } else if !actor.mfa {
            notes.push(
                "Para desaprovar, ative a verificação em duas etapas na página de acesso.".into(),
            );
        } else if let Some(u) = Box::pin(unapproval(
            tx,
            actor,
            reach,
            b,
            r,
            &acts,
            review.rule.as_ref(),
        ))
        .await?
        {
            match u.authority.mine {
                access::Authority::Granted(_) if u.mine_signed => notes.push(format!(
                    "Seu pedido de desaprovação está registrado. Falta a confirmação de outra pessoa com Aprovar orçamento e alçada para {}.",
                    money(u.total)
                )),
                access::Authority::Granted(_) => can_unapprove = true,
                access::Authority::Conflict => notes.push(
                    "Você alterou ou finalizou esta revisão, ou está ligado por delegação a quem o fez. Pela regra deste orçamento, outra pessoa desaprova.".into(),
                ),
                access::Authority::Limit => notes.push(format!(
                    "Sua alçada não cobre o total aprovado desta revisão ({}). Peça a desaprovação a quem tem alçada para esse valor.",
                    money(u.total)
                )),
                access::Authority::Denied => notes.push(
                    "Seu vínculo de aprovação não vale agora. Confira em Permissões.".into(),
                ),
            }
            if u.required > 1 {
                signed = format!(
                    "{} de {} confirmações independentes registradas para desaprovar esta revisão.",
                    u.pending, u.required
                );
            }
        }
    }
    // Revisões 024-fix e 025, I-1: origem da escolha ligada a contrato formalizado.
    let returns_locked = state == RevisionState::Finalized
        && !r.contract_linked
        && (can.review || can.approve)
        && tx.contract_base_locked(reach.tenant, b.id, r.id).await?;
    if returns_locked {
        notes.push(LOCKED_ORIGIN_NOTE.into());
    }
    // Revisão 025-fix, I-1: devolver ou desaprovar a origem de cotação em andamento derruba
    // a escolha dela, mesmo sem mudança; o aviso vem antes do ato.
    if ((state == RevisionState::Finalized
        && !returns_locked
        && !r.contract_linked
        && (can.review || can.approve))
        || can_unapprove)
        && tx.budget_revision_quoted(reach.tenant, b.id, r.id).await?
    {
        notes.push(QUOTED_NOTE.into());
    }
    let approved = if state == RevisionState::Approved {
        tx.budget_approval_current(tenant, r.id).await?
    } else {
        None
    };
    let approved_view = approved.as_ref().and_then(|(id, sha)| {
        let act = acts.iter().find(|a| a.id == *id)?;
        Some(ApprovedView {
            act_id: id.to_string(),
            sha256: sha.clone(),
            at: local_time(act.created_at),
            author: author_label(actor, reach, act),
            total: act
                .total
                .as_deref()
                .map(|t| money(dec(t)))
                .unwrap_or_default(),
            download: format!(
                "/api/orcamentos/aprovacao?orcamento={}&revisao={}",
                b.id, r.id
            ),
        })
    });
    let hidden = |text: &str| {
        if full || text.is_empty() {
            text.to_owned()
        } else {
            "Registrado; visível a quem edita, confere ou aprova este orçamento e ao administrador"
                .to_owned()
        }
    };
    let summary = summary_lines(r, sheet, plan, &review)?;
    Ok(ReviewView {
        hash: review.hash.clone(),
        sections: SECTIONS
            .iter()
            .zip(&review.hashes)
            .map(|(s, h)| ReviewSectionView {
                key: s.key().to_owned(),
                label: s.label().to_owned(),
                hash: h.clone(),
            })
            .collect(),
        findings: review
            .conference
            .findings
            .iter()
            .map(finding_view)
            .collect(),
        finalize_blockers: u32::try_from(review.conference.finalize_blockers).unwrap_or(u32::MAX),
        approve_blockers: u32::try_from(review.conference.approve_blockers).unwrap_or(u32::MAX),
        notices: u32::try_from(review.conference.notices).unwrap_or(u32::MAX),
        summary,
        comparison: Box::pin(comparison(tx, reach, r, sheet)).await?,
        can_finalize,
        can_return: state == RevisionState::Finalized
            && !r.contract_linked
            && (can.review || can.approve)
            && !returns_locked,
        can_approve,
        can_unapprove,
        notes,
        signatures: signed,
        acts: acts
            .iter()
            .map(|a| ReviewActView {
                label: act_label(&a.action).to_owned(),
                version: a.revision_version,
                author: author_label(actor, reach, a),
                at: local_time(a.created_at),
                reason: hidden(a.reason.as_deref().unwrap_or_default()),
                hash: a.review_hash.clone().unwrap_or_default(),
            })
            .collect(),
        approved: approved_view,
    })
}

fn summary_lines(
    r: &StoredBudgetRevision,
    sheet: &Sheet,
    plan: &Plan,
    review: &Review,
) -> Result<Vec<SummaryLine>, AuthError> {
    let groups = sheet.nodes.iter().filter(|n| n.kind == "group").count();
    let line = |label: &str, value: String| SummaryLine {
        label: label.to_owned(),
        value,
    };
    let responsible = match &review.responsible {
        Some(p) => {
            let reg = match (&p.council, &p.registration, &p.registration_uf) {
                (Some(c), Some(n), Some(uf)) => format!(", {} {n}/{uf}", c.to_uppercase()),
                _ => String::new(),
            };
            format!(
                "{}{reg}{}",
                p.name,
                if p.active {
                    ""
                } else {
                    " (inativo no cadastro)"
                }
            )
        }
        None => "Não definido".into(),
    };
    let schedule = match &plan.spec {
        Some(s) => format!(
            "Início em {}, {} dias em {} período(s)",
            date_text(s.start_date),
            s.duration_days,
            plan.periods.len()
        ),
        None => "Não definido".into(),
    };
    let technical = {
        let pending = review.gate.iter().filter(|g| g.state == "pending").count();
        match (review.gate.len(), pending) {
            (0, _) => {
                "Nenhuma exigência cadastrada para finalizar ou aprovar este orçamento".to_owned()
            }
            (n, 0) => format!("{n} exigência(s), todas atendidas"),
            (n, p) => format!("{n} exigência(s), {p} pendente(s)"),
        }
    };
    let rule = match (&review.rule, review.required) {
        (Some(p), Some(req)) => format!(
            "A partir de {} exige {} aprovação(ões); esta revisão exige {req}. {}",
            money(dec(&p.threshold)),
            p.approvals_above_threshold,
            if p.segregate_proposer {
                "Quem alterou ou finalizou a revisão não aprova."
            } else {
                "Sem impedimento de quem alterou."
            }
        ),
        _ => "Sem regra de aprovação definida".into(),
    };
    Ok(vec![
        line(
            "Revisão",
            format!("Revisão {}, versão {}", r.sequence, r.version),
        ),
        line(
            "Escopo",
            format!("{groups} grupo(s) e {} serviço(s)", sheet.items.len()),
        ),
        line("Preço", money(review.total)),
        line("Prazo", schedule),
        line("Responsável técnico", responsible),
        line("Responsabilidade técnica", technical),
        line("Regra de aprovação", rule),
    ])
}

/// Linhas mostradas na comparação; as demais entram na contagem.
const COMPARISON_LINES: usize = 50;

/// Comparação com a última revisão aprovada da variação ou, sem ela, com a de origem.
async fn comparison(
    tx: &mut AuthTransaction,
    reach: &Reach,
    r: &StoredBudgetRevision,
    sheet: &Sheet,
) -> Result<Option<ComparisonView>, AuthError> {
    let tenant = reach.tenant;
    let approved = tx.budget_variation_approved(tenant, r.variation_id).await?;
    let against = match approved.iter().rev().find(|(id, _)| *id != r.id) {
        Some((id, s)) => Some((*id, format!("revisão {s}, aprovada"))),
        None => match tx.budget_revision_lineage(tenant, r.id).await? {
            Some(l) => match (l.source_revision_id, l.source_sequence) {
                (Some(id), Some(s)) => Some((id, format!("revisão {s}, de origem"))),
                _ => None,
            },
            None => None,
        },
    };
    let Some((other_id, label)) = against else {
        return Ok(None);
    };
    let other = Sheet::load(tx, tenant, other_id).await?;
    let key = |i: &StoredBudgetItem| (i.code.clone(), i.unit.clone());
    let mut before: BTreeMap<(String, String), Vec<&StoredBudgetItem>> = BTreeMap::new();
    for i in &other.items {
        before.entry(key(i)).or_default().push(i);
    }
    let mut after: BTreeMap<(String, String), Vec<&StoredBudgetItem>> = BTreeMap::new();
    for i in &sheet.items {
        after.entry(key(i)).or_default().push(i);
    }
    let (mut added, mut removed, mut changed) = (0u32, 0u32, 0u32);
    let mut lines = vec![];
    let sum = |list: &[&StoredBudgetItem]| -> (ExactDecimal, ExactDecimal) {
        list.iter()
            .fold((ExactDecimal::ZERO, ExactDecimal::ZERO), |(q, t), i| {
                (
                    q.checked_add(dec(&i.quantity)).unwrap_or(q),
                    t.checked_add(dec(&i.line_total)).unwrap_or(t),
                )
            })
    };
    let keys: BTreeSet<&(String, String)> = before.keys().chain(after.keys()).collect();
    for k in keys {
        let (b, a) = (before.get(k), after.get(k));
        let text = match (b, a) {
            (None, Some(a)) => {
                added += 1;
                format!("Incluído: {} {}", money(sum(a).1), a[0].description)
            }
            (Some(b), None) => {
                removed += 1;
                format!("Retirado: {} {}", money(sum(b).1), b[0].description)
            }
            (Some(b), Some(a)) => {
                let (bq, bt) = sum(b);
                let (aq, at) = sum(a);
                if bq == aq && bt == at {
                    continue;
                }
                changed += 1;
                format!(
                    "Alterado: quantidade {} para {}, total {} para {}",
                    number(&bq.to_string()),
                    number(&aq.to_string()),
                    money(bt),
                    money(at)
                )
            }
            (None, None) => continue,
        };
        if lines.len() < COMPARISON_LINES {
            lines.push(ComparisonLine {
                code: k.0.clone(),
                unit: k.1.clone(),
                change: text,
            });
        }
    }
    let total_before = other.totals()?.revision_total;
    let total_after = sheet.totals()?.revision_total;
    let difference = total_after
        .checked_sub(total_before)
        .map_err(|_| refused())?;
    let shown = u32::try_from(lines.len()).unwrap_or(u32::MAX);
    Ok(Some(ComparisonView {
        against: label,
        total_before: money(total_before),
        total_after: money(total_after),
        difference: money(difference),
        added,
        removed,
        changed,
        omitted: (added + removed + changed).saturating_sub(shown),
        lines,
    }))
}

// Atos.

fn sections_json(hashes: &[String]) -> String {
    serde_json::to_string(hashes).unwrap_or_default()
}

/// Avisa quem alterou a revisão, menos quem age (no máximo 50 pessoas).
async fn notify_people(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    people: &[Uuid],
    seq: i64,
) -> Result<(), AuthError> {
    for person in people.iter().filter(|p| **p != actor).take(50) {
        protection::notify(tx, tenant, *person, "budget_review_decided", seq).await?;
    }
    Ok(())
}

pub(super) async fn act(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    expected_version: i64,
    step: &ReviewStep,
) -> Result<(String, Option<Uuid>, Option<Uuid>), AuthError> {
    let tenant = reach.tenant;
    if r.version != expected_version {
        return Err(version_conflict());
    }
    let state = RevisionState::parse(&r.state).ok_or_else(refused)?;
    let action = match step {
        ReviewStep::Finalize { .. } => ReviewAction::Finalize,
        ReviewStep::Return { .. } => ReviewAction::Return,
        ReviewStep::Approve { .. } => ReviewAction::Approve,
        ReviewStep::Unapprove { .. } => ReviewAction::Unapprove,
    };
    // Revisão 023, I3: revisão que sustenta contrato formalizado, como base ou como origem
    // da cotação da escolha ligada (revisão 023-fix, I-A), não é desaprovada; o banco repete
    // e espera a formalização em curso. Conferida antes da regra da situação, para dizer a
    // saída (aditivo) também quando a revisão já está marcada como vinculada (revisão 024,
    // m3).
    if action == ReviewAction::Unapprove && tx.contract_base_locked(tenant, b.id, r.id).await? {
        return Err(conflict(
            "revision_in_contract",
            "Esta revisão sustenta um contrato formalizado (como base de valor ou como origem da cotação da escolha ligada) e não é desaprovada. A mudança do contrato segue por aditivo, em etapa própria. Nada foi gravado.",
        ));
    }
    // Revisões 024-fix e 025, I-1: a origem da cotação da escolha ligada a contrato
    // formalizado também não volta para conferência; editada, o rastreio e as etapas do
    // contrato apontariam para outro conteúdo. O banco repete.
    if action == ReviewAction::Return && tx.contract_base_locked(tenant, b.id, r.id).await? {
        return Err(conflict(
            "revision_in_contract",
            format!(
                "Esta revisão é a origem da cotação da escolha que sustenta um contrato formalizado e não volta para conferência: os serviços e as etapas do contrato apontam para ela como foi cotada. A mudança do contrato segue por aditivo, em etapa própria. {LOCKED_ORIGIN_WAY} Nada foi gravado."
            ),
        ));
    }
    let to = review_rules::transition(state, r.contract_linked, action).map_err(review_error)?;
    let quoted = matches!(action, ReviewAction::Return | ReviewAction::Unapprove)
        && tx.budget_revision_quoted(tenant, b.id, r.id).await?;
    // Trava o que a conferência lê e carrega depois da trava.
    tx.budget_review_lock(tenant, b.id).await?;
    let b = tx
        .budget(tenant, b.id, false)
        .await?
        .ok_or_else(unavailable_budget)?;
    let acts = tx.budget_review_acts(tenant, r.id).await?;
    let base = AuditDraft::new("", "budget_revision", Some(r.id))
        .scope(Some(b.id))
        .versions(Some(r.version), r.version + 1)
        .after("politica_orcamento", rules::BUDGET_POLICY)
        .after("revisao", r.sequence);
    let people = tx.budget_revision_editors(tenant, r.id).await?;
    let transition = |saved: Saved| -> Result<(), AuthError> {
        match saved {
            Saved::Done => Ok(()),
            Saved::Stale => Err(version_conflict()),
            // Outra revisão da variação ficou em preparação enquanto esta estava parada.
            Saved::Duplicate => Err(conflict(
                "revision_in_preparation",
                "Esta variação já tem outra revisão em conferência. Finalize ou conclua aquela antes de devolver esta. Nada foi gravado.",
            )),
            Saved::Refused => Err(refused()),
        }
    };
    match step {
        ReviewStep::Finalize {
            review_hash,
            sections,
        }
        | ReviewStep::Approve {
            review_hash,
            sections,
        } => {
            check_seen(review_hash, sections)?;
            let variations = tx.budget_variations(tenant, b.id).await?;
            let variation = variations.iter().find(|v| v.id == r.variation_id);
            let sheet = Sheet::load(tx, tenant, r.id).await?;
            let plan = Plan::load(tx, tenant, r.id).await?;
            let review =
                Box::pin(compute(tx, reach, &b, r, variation, &sheet, &plan, &acts)).await?;
            if review.hash != review_hash.trim() {
                return Err(review_changed(sections, &review.hashes));
            }
            if action == ReviewAction::Finalize {
                if !review.conference.can_finalize() {
                    return Err(conflict(
                        "review_blocked",
                        format!(
                            "A conferência tem {} pendência(s) que impedem finalizar. Corrija cada uma pelo atalho da lista e confira de novo. Nada foi gravado.",
                            review.conference.finalize_blockers
                        ),
                    ));
                }
                if Box::pin(finalize_conflict(
                    tx,
                    actor,
                    reach,
                    &b,
                    r,
                    review.rule.as_ref(),
                ))
                .await?
                {
                    return Err(finalize_conflict_error());
                }
                match tx.allocation_peek(tenant, REVISION, r.id).await? {
                    Some(a) if a.live && a.holder_id != actor.id => {
                        return Err(protection::edit_allocated());
                    }
                    Some(a) => {
                        tx.allocation_release(tenant, REVISION, r.id, a.lease_id)
                            .await?;
                    }
                    None => {}
                }
                done(
                    tx.budget_review_act_insert(
                        tenant,
                        &ReviewAct {
                            id: Uuid::new_v4(),
                            budget_id: b.id,
                            revision_id: r.id,
                            action: "finalize",
                            revision_version: r.version,
                            review_hash: Some(&review.hash),
                            sections: Some(&sections_json(&review.hashes)),
                            reason: None,
                            grant: None,
                            total: None,
                            required_approvals: None,
                            policy_version: None,
                            snapshot: None,
                            approval_id: None,
                            actor: actor.id,
                        },
                    )
                    .await?,
                )?;
                transition(
                    tx.budget_revision_transition(tenant, r.id, r.version, to.as_str(), actor.id)
                        .await?,
                )?;
                let mut draft = base
                    .after("situacao", to.label())
                    .after("resumo_conferencia", review.hash.as_str())
                    .after("total", review.total.fixed_text(2).unwrap_or_default())
                    .after("avisos", review.conference.notices);
                draft.action = "budget_revision_finalized";
                protection::record(tx, tenant, actor.id, draft).await?;
                let warn = if review.conference.approve_blockers > 0 {
                    format!(
                        " Ainda há {} pendência(s) que impedem aprovar; a aprovação fica bloqueada até resolvê-las.",
                        review.conference.approve_blockers
                    )
                } else {
                    String::new()
                };
                return Ok((
                    format!(
                        "Conferência da revisão {} finalizada. A planilha fica só para consulta; para ajustar, devolva a revisão com motivo.{warn}",
                        r.sequence
                    ),
                    Some(b.id),
                    Some(b.id),
                ));
            }
            // Aprovar.
            if !review.conference.can_approve() {
                return Err(conflict(
                    "review_blocked",
                    format!(
                        "A revisão tem {} pendência(s) que impedem aprovar. Resolva cada uma e confira de novo. Nada foi gravado.",
                        review.conference.finalize_blockers + review.conference.approve_blockers
                    ),
                ));
            }
            let rule = review.rule.clone().ok_or_else(rule_required)?;
            let a = Box::pin(approval(tx, actor, reach, &b, r, &acts, &review))
                .await?
                .ok_or_else(rule_required)?;
            let grant = match a.mine {
                access::Authority::Granted(g) => g,
                access::Authority::Conflict => {
                    return Err(AuthError::new(
                        AuthErrorKind::Forbidden,
                        "approval_conflict",
                        "Você alterou ou finalizou esta revisão, ou está ligado por delegação a quem o fez. Pela regra deste orçamento, outra pessoa aprova. Nada foi gravado.",
                    ));
                }
                access::Authority::Limit => {
                    return Err(AuthError::new(
                        AuthErrorKind::Forbidden,
                        "approval_limit",
                        format!(
                            "Sua alçada não cobre o total desta revisão ({}). Peça a aprovação a quem tem alçada para esse valor. Nada foi gravado.",
                            money(review.total)
                        ),
                    ));
                }
                access::Authority::Denied => return Err(approve_denied()),
            };
            if signatures(r, &acts, &review.hash)
                .iter()
                .any(|(who, _)| *who == actor.id)
            {
                return Err(conflict(
                    "approval_signed",
                    "Sua aprovação deste conteúdo já está registrada. Falta a aprovação de outra pessoa com alçada. Nada foi gravado.",
                ));
            }
            let total = review.total.fixed_text(2).map_err(|_| refused())?;
            let required = review.required.unwrap_or(1);
            let required_db = i16::from(required);
            let sign_id = Uuid::new_v4();
            match tx
                .budget_review_act_insert(
                    tenant,
                    &ReviewAct {
                        id: sign_id,
                        budget_id: b.id,
                        revision_id: r.id,
                        action: "sign",
                        revision_version: r.version,
                        review_hash: Some(&review.hash),
                        sections: Some(&sections_json(&review.hashes)),
                        reason: None,
                        grant: Some(grant),
                        total: Some(&total),
                        required_approvals: Some(required_db),
                        policy_version: Some(rule.version),
                        snapshot: None,
                        approval_id: None,
                        actor: actor.id,
                    },
                )
                .await?
            {
                Saved::Done => {}
                Saved::Duplicate => {
                    return Err(conflict(
                        "approval_signed",
                        "Sua aprovação deste conteúdo já está registrada. Nada foi gravado.",
                    ));
                }
                other => done(other)?,
            }
            let mut draft = base
                .clone()
                .versions(None, r.version)
                .after("resumo_conferencia", review.hash.as_str())
                .after("total", total.as_str())
                .after("aprovacoes_exigidas", required)
                .after("versao_regra", rule.version);
            draft.action = "budget_revision_approval_signed";
            let seq = protection::record(tx, tenant, actor.id, draft).await?;
            if a.valid_with_mine < required {
                let _ = seq;
                return Ok((
                    format!(
                        "Sua aprovação da revisão {} foi registrada. Esta revisão exige {required} aprovações independentes; falta {}. A revisão continua finalizada.",
                        r.sequence,
                        required - a.valid_with_mine
                    ),
                    Some(b.id),
                    Some(b.id),
                ));
            }
            // Quem aprovou aparece pela função, sem e-mail (A13); a data é a desta transação.
            let when = tx.now().await?;
            let snapshot = protection::canonical_json(&json!({
                "documento": "Resumo aprovado da revisão de orçamento",
                "aprovacao": {
                    "data": local_time(when),
                    "aprovacoes_exigidas": required.to_string(),
                    "aprovacoes_registradas": a.valid_with_mine.to_string(),
                    "papeis": (0..a.valid_with_mine).map(|_| "Aprovador do orçamento").collect::<Vec<_>>(),
                    "versao_regra": rule.version.to_string(),
                },
                "resumo_conferencia": review.hash,
                "secoes": SECTIONS.iter().zip(&review.hashes).map(|(s, h)| json!({"secao": s.key(), "sha256": h})).collect::<Vec<_>>(),
                "conteudo": review.content,
            }));
            let snapshot_sha = hash_of(&snapshot);
            let approve_id = Uuid::new_v4();
            done(
                tx.budget_review_act_insert(
                    tenant,
                    &ReviewAct {
                        id: approve_id,
                        budget_id: b.id,
                        revision_id: r.id,
                        action: "approve",
                        revision_version: r.version,
                        review_hash: Some(&review.hash),
                        sections: Some(&sections_json(&review.hashes)),
                        reason: None,
                        grant: Some(grant),
                        total: Some(&total),
                        required_approvals: Some(required_db),
                        policy_version: Some(rule.version),
                        snapshot: Some((&snapshot, &snapshot_sha)),
                        approval_id: None,
                        actor: actor.id,
                    },
                )
                .await?,
            )?;
            transition(
                tx.budget_revision_transition(tenant, r.id, r.version, to.as_str(), actor.id)
                    .await?,
            )?;
            let mut draft = base
                .after("situacao", to.label())
                .after("resumo_conferencia", review.hash.as_str())
                .after("resumo_aprovado", snapshot_sha.as_str())
                .after("total", total.as_str())
                .after("aprovacoes_exigidas", required)
                .after("versao_regra", rule.version);
            draft.action = "budget_revision_approved";
            let seq = protection::record(tx, tenant, actor.id, draft).await?;
            notify_people(tx, tenant, actor.id, &people, seq).await?;
            Ok((
                format!(
                    "Revisão {} aprovada. Total {}. O resumo aprovado tem o código SHA-256 {snapshot_sha}. A revisão fica só para consulta; enquanto não estiver vinculada a contrato, pode ser desaprovada com motivo.",
                    r.sequence,
                    money(review.total)
                ),
                Some(b.id),
                Some(b.id),
            ))
        }
        ReviewStep::Unapprove { reason } => {
            let reason = review_rules::reason(reason).map_err(review_error)?;
            Box::pin(unapprove(tx, actor, reach, &b, r, &acts, &people, &reason))
                .await
                .map(|(m, x, y)| {
                    (
                        if quoted {
                            format!("{m}{QUOTED_DONE}")
                        } else {
                            m
                        },
                        x,
                        y,
                    )
                })
        }
        ReviewStep::Return { reason } => {
            let reason = review_rules::reason(reason).map_err(review_error)?;
            done(
                tx.budget_review_act_insert(
                    tenant,
                    &ReviewAct {
                        id: Uuid::new_v4(),
                        budget_id: b.id,
                        revision_id: r.id,
                        action: action.as_str(),
                        revision_version: r.version,
                        review_hash: None,
                        sections: None,
                        reason: Some(&reason),
                        grant: None,
                        total: None,
                        required_approvals: None,
                        policy_version: None,
                        snapshot: None,
                        approval_id: None,
                        actor: actor.id,
                    },
                )
                .await?,
            )?;
            transition(
                tx.budget_revision_transition(tenant, r.id, r.version, to.as_str(), actor.id)
                    .await?,
            )?;
            let mut draft = base
                .after("situacao", to.label())
                .after("motivo_devolucao", reason.as_str());
            draft.action = "budget_revision_returned";
            let seq = protection::record(tx, tenant, actor.id, draft).await?;
            notify_people(tx, tenant, actor.id, &people, seq).await?;
            Ok((
                format!(
                    "Revisão {} devolvida para ajuste. Quem edita o orçamento pode reservar a edição; depois, a conferência é finalizada de novo.{}",
                    r.sequence,
                    if quoted { QUOTED_DONE } else { "" }
                ),
                Some(b.id),
                Some(b.id),
            ))
        }
    }
}

/// Desaprovar (decisão 0019, A11 e A15): cada pessoa registra a própria confirmação, com
/// alçada para o total aprovado e sem o impedimento da aprovação; quando as confirmações
/// independentes alcançam o número exigido pela aprovação, a revisão volta para
/// conferência na mesma transação.
#[allow(clippy::too_many_arguments)]
async fn unapprove(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    acts: &[StoredReviewAct],
    people: &[Uuid],
    reason: &str,
) -> Result<(String, Option<Uuid>, Option<Uuid>), AuthError> {
    let tenant = reach.tenant;
    let others: Vec<(i32, RevisionState, bool)> = tx
        .budget_variation_revisions(tenant, r.variation_id)
        .await?
        .into_iter()
        .filter(|(id, ..)| *id != r.id)
        .filter_map(|(_, n, st, linked)| RevisionState::parse(&st).map(|st| (n, st, linked)))
        .collect();
    review_rules::unapprove_allowed(r.sequence, &others)
        .map_err(|e| conflict("unapprove_blocked", format!("{e} Nada foi gravado.")))?;
    let rule = tx.budget_approval_rule(tenant, b.id).await?;
    let u = Box::pin(unapproval(tx, actor, reach, b, r, acts, rule.as_ref()))
        .await?
        .ok_or_else(refused)?;
    let grant = match u.authority.mine {
        access::Authority::Granted(g) => g,
        access::Authority::Conflict => {
            return Err(AuthError::new(
                AuthErrorKind::Forbidden,
                "approval_conflict",
                "Você alterou ou finalizou esta revisão, ou está ligado por delegação a quem o fez. Pela regra deste orçamento, outra pessoa desaprova. Nada foi gravado.",
            ));
        }
        access::Authority::Limit => {
            return Err(AuthError::new(
                AuthErrorKind::Forbidden,
                "approval_limit",
                format!(
                    "Sua alçada não cobre o total aprovado desta revisão ({}). Peça a desaprovação a quem tem alçada para esse valor. Nada foi gravado.",
                    money(u.total)
                ),
            ));
        }
        access::Authority::Denied => return Err(approve_denied()),
    };
    let signed_conflict = || {
        conflict(
            "unapproval_signed",
            "Sua confirmação da desaprovação já está registrada. Falta a confirmação de outra pessoa com Aprovar orçamento e alçada. Nada foi gravado.",
        )
    };
    if u.mine_signed {
        return Err(signed_conflict());
    }
    let sign = ReviewAct {
        id: Uuid::new_v4(),
        budget_id: b.id,
        revision_id: r.id,
        action: "unapprove_sign",
        revision_version: r.version,
        review_hash: None,
        sections: None,
        reason: Some(reason),
        grant: Some(grant),
        total: None,
        required_approvals: None,
        policy_version: None,
        snapshot: None,
        approval_id: Some(u.approval),
        actor: actor.id,
    };
    match tx.budget_review_act_insert(tenant, &sign).await? {
        Saved::Done => {}
        Saved::Duplicate => return Err(signed_conflict()),
        other => done(other)?,
    }
    let base = AuditDraft::new("", "budget_revision", Some(r.id))
        .scope(Some(b.id))
        .after("politica_orcamento", rules::BUDGET_POLICY)
        .after("revisao", r.sequence);
    let mut draft = base
        .clone()
        .versions(None, r.version)
        .after("motivo_desaprovacao", reason)
        .after("confirmacoes_exigidas", u.required);
    draft.action = "budget_revision_unapproval_signed";
    protection::record(tx, tenant, actor.id, draft).await?;
    if u.authority.valid_with_mine < u.required {
        let impeded = if segregates(rule.as_ref()) {
            Box::pin(access::delegation_linked(
                tx,
                tenant,
                b.id,
                u.involved.clone(),
                &inbox::BUDGET_VIA,
            ))
            .await?
        } else {
            vec![]
        };
        let reached = Box::pin(inbox::unapproval_requested(
            tx,
            tenant,
            b.id,
            r.id,
            u.approval,
            actor.id,
            &impeded,
            Money::new(u.total).map_err(|_| refused())?,
        ))
        .await?;
        let missing = u.required - u.authority.valid_with_mine;
        return Ok((
            format!(
                "Seu pedido de desaprovação da revisão {} foi registrado. A aprovação exigiu {} aprovações independentes; para desfazê-la falta a confirmação de {missing} outra pessoa com Aprovar orçamento e alçada para {}. A revisão continua aprovada.{}",
                r.sequence,
                u.required,
                money(u.total),
                if reached > 0 {
                    " O pedido foi para a caixa de pendências de quem pode confirmar."
                } else {
                    " Ninguém mais pode confirmar agora; peça ao administrador um vínculo de aprovação para outra pessoa."
                }
            ),
            Some(b.id),
            Some(b.id),
        ));
    }
    done(
        tx.budget_review_act_insert(
            tenant,
            &ReviewAct {
                id: Uuid::new_v4(),
                action: "unapprove",
                ..sign
            },
        )
        .await?,
    )?;
    let to = RevisionState::InReview;
    match tx
        .budget_revision_transition(tenant, r.id, r.version, to.as_str(), actor.id)
        .await?
    {
        Saved::Done => {}
        Saved::Stale => return Err(version_conflict()),
        Saved::Duplicate => {
            return Err(conflict(
                "unapprove_blocked",
                "Outra revisão desta variação ficou em preparação. Só a revisão aprovada mais recente, sem outra em preparação, pode ser desaprovada. Nada foi gravado.",
            ));
        }
        Saved::Refused => return Err(refused()),
    }
    let mut draft = base
        .versions(Some(r.version), r.version + 1)
        .after("situacao", to.label())
        .after("motivo_desaprovacao", reason)
        .after("confirmacoes_exigidas", u.required);
    draft.action = "budget_revision_unapproved";
    let seq = protection::record(tx, tenant, actor.id, draft).await?;
    notify_people(tx, tenant, actor.id, people, seq).await?;
    Box::pin(inbox::unapproval_done(
        tx,
        tenant,
        b.id,
        r.id,
        u.approval,
        actor.id,
        &u.approvers,
    ))
    .await?;
    Ok((
        format!(
            "Revisão {} desaprovada e devolvida para conferência. A aprovação anterior continua no histórico, e quem a assinou foi avisado. Para valer de novo, ajuste se preciso, finalize e aprove.",
            r.sequence
        ),
        Some(b.id),
        Some(b.id),
    ))
}

impl AuthService {
    /// Resumo aprovado vigente da revisão, como foi gravado na aprovação (JSON canônico);
    /// o SHA-256 do arquivo é o mostrado na tela e registrado no histórico.
    pub async fn budget_approved_summary(
        &self,
        token: &str,
        budget: &str,
        revision: &str,
    ) -> Result<SheetExportFile, AuthError> {
        self.limit("budgets-export", token, 30, 60).await?;
        let budget_id = uuid(budget)?;
        let revision_id = uuid(revision)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_budget)?;
        tx.org_set_tenant(tenant).await?;
        let own = tx
            .org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(unavailable_budget)?;
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        let (file_name, bytes, _) = approved_file(&mut tx, &reach, budget_id, revision_id).await?;
        tx.commit().await?;
        Ok(SheetExportFile {
            file_name,
            media_type: "application/json",
            bytes,
        })
    }
}

/// Resumo aprovado para baixar: o texto exato guardado, cujo SHA-256 é o mostrado.
pub(super) async fn approved_file(
    tx: &mut AuthTransaction,
    reach: &Reach,
    budget: Uuid,
    revision: Uuid,
) -> Result<(String, Vec<u8>, String), AuthError> {
    let (b, r) = target(tx, reach, Some(budget), Some(revision), false).await?;
    let (Some(_), Some(r)) = (b, r) else {
        return Err(unavailable_budget());
    };
    let not_approved = || {
        conflict(
            "not_approved",
            "Esta revisão não tem aprovação vigente; não há resumo aprovado para baixar.",
        )
    };
    if RevisionState::parse(&r.state) != Some(RevisionState::Approved) {
        return Err(not_approved());
    }
    let (act, sha) = tx
        .budget_approval_current(reach.tenant, r.id)
        .await?
        .ok_or_else(not_approved)?;
    let snapshot = tx
        .budget_approval_snapshot(reach.tenant, act)
        .await?
        .ok_or_else(not_approved)?;
    Ok((
        format!("resumo-aprovado-revisao-{}.json", r.sequence),
        snapshot.into_bytes(),
        sha,
    ))
}
