use super::*;
use canteiro_domain::{
    ActorId, EntityId,
    access::{self as rights, ScopeKind},
    budget_lifecycle::{
        self as rules, BudgetApprovalAuthorization, PriceIndex, PriceSelection, ReviewEvidence,
        ReviewSeverity, TechnicalRecord,
    },
    decimal::Money,
    obligations::{ObligationKind, ObligationSpec, TechnicalActivity},
};
use canteiro_persistence::{
    access::{StoredPolicy, StoredRequest},
    authority_history::NewAuthorityEvent,
    budgets::BudgetTransition,
    reliability::OperationReceipt,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn encode<T: Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, AuthError> {
    serde_json::from_str(text).map_err(|_| AuthError::unavailable())
}
fn actor_id(id: Uuid) -> Result<ActorId, AuthError> {
    ActorId::from_uuid(id).map_err(|_| AuthError::unavailable())
}
fn hex_digest(domain: &str, contents: &str) -> String {
    crypto::hash(domain, contents)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct ReviewOrigin {
    proposer_id: ActorId,
    responsible_professional: EntityId,
}
fn review_origin(row: &StoredBudgetVersion) -> Result<ReviewOrigin, AuthError> {
    decode(&row.evidence).map_err(|_| {
        invalid("Esta conferência não tem elaborador identificado. Abra uma revisão em rascunho e inicie a conferência com o responsável técnico.")
    })
}
fn artifact(row: &StoredBudgetVersion) -> Option<BudgetApprovalArtifact> {
    if row.state != "approved" {
        return None;
    }
    let evidence: Value = serde_json::from_str(&row.evidence).ok()?;
    let content = evidence.get("content")?.clone();
    let mut reviewed_budget: BudgetRevision = serde_json::from_str(&row.payload).ok()?;
    reviewed_budget.revision = u32::try_from(content.get("finalized_version")?.as_u64()?).ok()?;
    reviewed_budget.status = BudgetState::Finalized;
    let expected_digest = content.get("budget_sha256")?.as_str()?;
    let reconstructed_digest = hex_digest(
        "budget-finalized-snapshot-v1",
        &encode(&reviewed_budget).ok()?,
    );
    if !crypto::equal(expected_digest, &reconstructed_digest) {
        return None;
    }
    // O documento entrega também a versão exata conferida, sem duplicar
    // milhares de itens no JSON indexado de evidência.
    Some(BudgetApprovalArtifact {
        approval_id: evidence.get("approval_id")?.as_str()?.into(),
        approved_hash: evidence.get("approved_hash")?.as_str()?.into(),
        content,
        reviewed_budget,
    })
}

fn action(change: &BudgetWorkflowAction) -> AccessAction {
    match change {
        BudgetWorkflowAction::Duplicate
        | BudgetWorkflowAction::Refresh { .. }
        | BudgetWorkflowAction::Index { .. }
        | BudgetWorkflowAction::CreateVariation { .. } => AccessAction::EditBudget,
        BudgetWorkflowAction::BeginReview { .. }
        | BudgetWorkflowAction::Finalize
        | BudgetWorkflowAction::RequestApproval { .. }
        | BudgetWorkflowAction::ReturnToReview => AccessAction::ReviewBudget,
        BudgetWorkflowAction::Approve { .. } | BudgetWorkflowAction::Deapprove => {
            AccessAction::ApproveBudget
        }
    }
}

struct Review {
    trusted: ReviewEvidence,
    details: Value,
    responsible_name: Option<String>,
}
async fn review(
    tx: &mut AuthTransaction,
    access: &RecordAccess,
    scope: Uuid,
    source: &BudgetRevision,
    origin: ReviewOrigin,
    obligation: Option<EntityId>,
) -> Result<Review, AuthError> {
    let today = tx
        .now()
        .await?
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .date_naive();
    let professional = tx
        .project_party(access.tenant, origin.responsible_professional.as_uuid())
        .await?
        .filter(|profile| profile.effective_on(today));
    let responsible_name = professional.as_ref().map(|p| p.name.clone());
    let professional_data = professional.as_ref().map(|p| {
        json!({
            "id": p.id, "name": p.name, "council": p.council,
            "registration": p.registration, "uf": p.uf
        })
    });

    let mut technical = TechnicalRecord::Pending;
    let mut document = None;
    if let Some(obligation_id) = obligation {
        let record = tx
            .obligation_current(access.tenant, obligation_id.as_uuid())
            .await?
            .filter(|r| r.scope_id == scope && r.confirmed && r.replaced_by.is_none())
            .ok_or_else(record_denied)?;
        let spec: ObligationSpec = decode(&record.payload)?;
        if spec.activity == TechnicalActivity::Budget
            && matches!(spec.kind, ObligationKind::Art | ObligationKind::Rrt)
            && spec.professional_id == Some(origin.responsible_professional)
            && spec.exception.is_none()
            && spec
                .registered_on
                .is_some_and(|d| d.as_naive_date() <= today)
            && professional.as_ref().is_some_and(|p| {
                p.effective_on(spec.activity_on.as_naive_date())
                    && match spec.kind {
                        ObligationKind::Art => p.council.to_uppercase().starts_with("CREA"),
                        ObligationKind::Rrt => p.council.to_uppercase().starts_with("CAU"),
                        _ => false,
                    }
            })
            && spec.valid_from.as_naive_date() <= today
            && spec.valid_until.is_none_or(|d| today <= d.as_naive_date())
            && spec.validate(true).is_ok()
            && let (Some(document_id), Some(document_version), Some(sha256)) = (
                spec.document_id,
                spec.document_version,
                record.document_sha256,
            )
        {
            technical = TechnicalRecord::Valid {
                document_id,
                version: u32::try_from(document_version).map_err(|_| AuthError::unavailable())?,
            };
            document = Some(json!({
                "obligation_id": obligation_id, "obligation_version": record.version,
                "kind": spec.kind, "number": spec.number, "document_id": document_id,
                "document_version": document_version, "sha256": sha256
            }));
        }
    }

    // A projeção antiga de orçamento não tem campo específico de composição.
    // Uma composição de mesmo código no escopo é validada para o item manual;
    // catálogo explícito continua usando a edição imutável do próprio item.
    tx.composition_lock_scope(access.tenant, scope).await?;
    let graph = tx.composition_graph(access.tenant, scope).await?;
    let mut book = CompositionBook::default();
    let mut units = BTreeMap::new();
    let mut versions = BTreeMap::new();
    for row in graph {
        let value: Composition = decode(&row.payload)?;
        if value.code != row.code || units.insert(row.code.clone(), value.unit).is_some() {
            return Err(AuthError::unavailable());
        }
        versions.insert(row.code, row.version);
        book.insert(value).map_err(|_| AuthError::unavailable())?;
    }
    let relevant = source
        .lines
        .iter()
        .filter(|item| item.catalog_id.is_none() && versions.contains_key(&item.code))
        .collect::<Vec<_>>();
    let mut dependencies = BTreeSet::new();
    for code in relevant
        .iter()
        .map(|item| item.code.as_str())
        .collect::<BTreeSet<_>>()
    {
        if let Ok(sources) = book.catalog_dependencies(code) {
            dependencies.extend(sources);
        }
    }
    let mut catalogs = CatalogLibrary::default();
    for (catalog, edition) in dependencies {
        let source =
            super::catalogs::load_catalog(tx, access.tenant, scope, &catalog, edition).await?;
        catalogs
            .publish(source)
            .map_err(|_| AuthError::unavailable())?;
    }
    let mut computed = BTreeMap::new();
    let mut inconsistent_composition_lines = BTreeSet::new();
    for line in relevant {
        let result = computed.entry(line.code.as_str()).or_insert_with(|| {
            book.calculate(&line.code, &catalogs)
                .ok()
                .map(|value| value.selling_price)
        });
        if units.get(&line.code) != Some(&line.unit)
            || Some(
                line.price_adjustment
                    .as_ref()
                    .map_or(line.price, |adj| adj.base_price),
            ) != *result
        {
            inconsistent_composition_lines.insert(line.id.clone());
        }
    }

    let documents = budget_documents(tx, access.tenant, scope).await?;
    let details = json!({
        "responsible": professional_data,
        "obligation": document,
        "composition_versions": if computed.is_empty() { None } else { Some(versions) },
        "documents": documents,
    });
    Ok(Review {
        trusted: ReviewEvidence {
            proposer: origin.proposer_id,
            responsible_professional: professional.map(|_| origin.responsible_professional),
            inconsistent_composition_lines,
            technical_record: technical,
        },
        details,
        responsible_name,
    })
}

async fn budget_documents(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
) -> Result<Vec<Value>, AuthError> {
    let rows = tx.document_metadata(tenant, scope, None).await?;
    // Não emitir documento definitivo baseado em uma lista truncada.
    if rows.len() >= 101 {
        return Err(invalid(
            "Há mais revisões de anexos do que esta conferência pode apresentar. Confira o histórico de documentos antes de continuar.",
        ));
    }
    let rows = rows.into_iter().filter(|d| d.category == "budget" && d.version == d.active_version)
        .map(|d| (d.document_id, json!({"id":d.document_id,"version":d.version,"sha256":d.sha256,"name":d.file_name})))
        .collect::<BTreeMap<_, _>>();
    Ok(rows.into_values().collect())
}

const REQUEST_ACT: &str = "budget_authority_request";

struct Planned {
    target: BudgetRevision,
    transition: Option<BudgetTransition>,
    evidence: Value,
    authority: Option<StoredRequest>,
    final_seal: Option<StoredRequest>,
    preview: BudgetWorkflowPreview,
}
fn approval_policy(policies: Vec<StoredPolicy>, scope: Uuid) -> Result<StoredPolicy, AuthError> {
    policies
        .into_iter()
        .find(|p| p.scope_id == scope && p.action == AccessAction::ApproveBudget.as_str())
        .ok_or_else(|| {
            AuthError::new(
                AuthErrorKind::Conflict,
                "policy_required",
                "Defina a regra de alçada deste orçamento antes de solicitar a aprovação.",
            )
        })
}
fn authority_request(
    access: &RecordAccess,
    scope: Uuid,
    version: u32,
    proposer: ActorId,
    policy: &StoredPolicy,
    total: Money,
    artifact_hash: &str,
) -> StoredRequest {
    let input = format!(
        "{}:{scope}:{version}:{}:{artifact_hash}",
        access.tenant, policy.version
    );
    let hash = crypto::hash("budget-authority-request-v1", &input);
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    // Não confundir com pedidos genéricos da tela de alçadas, que usam UUIDv4.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    StoredRequest {
        id: Uuid::from_bytes(bytes),
        scope_id: scope,
        version: 1,
        status: "pending".into(),
        valid_approvals: 0,
        proposer_id: proposer.as_uuid(),
        proposer_email: String::new(),
        title: format!(
            "Orçamento revisão {version} · conferência {}",
            &artifact_hash[..16]
        ),
        action: AccessAction::ApproveBudget.as_str().into(),
        increase: total.to_string(),
        decrease: "0.00".into(),
        policy_version: policy.version,
        threshold: policy.threshold.clone(),
        approvals_above_threshold: policy.approvals_above_threshold,
        segregate_proposer: policy.segregate_proposer,
        conflicted_users: vec![proposer.as_uuid()],
    }
}
fn same_request(a: &StoredRequest, b: &StoredRequest) -> bool {
    a.id == b.id
        && a.scope_id == b.scope_id
        && a.version == b.version
        && a.proposer_id == b.proposer_id
        && a.title == b.title
        && a.action == b.action
        && a.policy_version == b.policy_version
        && a.increase.parse::<Money>().ok() == b.increase.parse::<Money>().ok()
        && a.decrease.parse::<Money>().ok() == b.decrease.parse::<Money>().ok()
        && a.threshold == b.threshold
        && a.approvals_above_threshold == b.approvals_above_threshold
        && a.segregate_proposer == b.segregate_proposer
        && a.conflicted_users == b.conflicted_users
}
async fn authority_quorum(
    tx: &mut AuthTransaction,
    access: &RecordAccess,
    request: &StoredRequest,
    total: Money,
) -> Result<Option<Vec<Uuid>>, AuthError> {
    let found = tx
        .access_requests(access.tenant)
        .await?
        .into_iter()
        .find(|row| row.id == request.id);
    if !found.is_some_and(|r| r.status == "approved" && same_request(&r, request)) {
        return Ok(None);
    }
    let amount = rights::MonetaryImpact::new(total, "0.00".parse().expect("zero válido"))
        .map_err(|_| AuthError::unavailable())?;
    let context = rights::ApprovalContext {
        proposal_id: request.id,
        scope: rights::AccessScope {
            tenant_id: access.tenant,
            kind: ScopeKind::Budget,
            id: request.scope_id,
        },
        action: AccessAction::ApproveBudget,
        version: 1,
        proposer_id: request.proposer_id,
        impact: amount,
        rule: rights::ApprovalRule {
            threshold: request
                .threshold
                .parse()
                .map_err(|_| AuthError::unavailable())?,
            approvals_above_threshold: u8::try_from(request.approvals_above_threshold)
                .map_err(|_| AuthError::unavailable())?,
            segregate_proposer: request.segregate_proposer,
        },
        conflicted_users: request.conflicted_users.clone(),
    };
    let grants = tx
        .access_grants(access.tenant)
        .await?
        .into_iter()
        .map(|g| (g.id, g.version))
        .collect::<BTreeMap<_, _>>();
    let decisions = tx
        .access_approvals(access.tenant)
        .await?
        .into_iter()
        .filter(|a| a.approved && grants.get(&a.grant_id) == Some(&a.grant_version))
        .map(|a| rights::RecordedApproval {
            proposal_id: a.request_id,
            actor_id: a.actor_id,
            grant_id: a.grant_id,
            version: a.request_version,
        })
        .collect::<Vec<_>>();
    let now = tx.now().await?;
    let live = access.snapshot.commercial_rights();
    let quorum = rights::approval_quorum(&context, &decisions, live, now)
        .map_err(|_| AuthError::unavailable())?;
    // O ato que sela o resultado também precisa de limite e independência.
    let signer = live
        .iter()
        .filter(|g| g.user_id == access.actor.id)
        .any(|g| {
            rights::authorize_approval(
                &context,
                g,
                g.source_grant_id
                    .and_then(|id| live.iter().find(|s| s.id == id)),
                access.actor.id,
                now,
            )
            .is_ok()
        });
    Ok(
        (quorum.approved && signer && quorum.approvers.contains(&access.actor.id))
            .then_some(quorum.approvers),
    )
}

fn findings(list: rules::BudgetChecklist) -> Vec<BudgetWorkflowFinding> {
    list.findings
        .into_iter()
        .map(|f| BudgetWorkflowFinding {
            severity: match f.severity {
                ReviewSeverity::BlocksFinalization => "Impede finalizar",
                ReviewSeverity::BlocksApproval => "Impede aprovar",
                ReviewSeverity::Information => "Informativo",
            }
            .into(),
            message: f.code.message().into(),
            line_id: f.line_id,
            correction: match f.code {
                rules::ReviewCode::Schedule => Some("schedule".into()),
                rules::ReviewCode::TechnicalDocument
                | rules::ReviewCode::TechnicalClassification => Some("obligation".into()),
                rules::ReviewCode::Responsible => Some("professional".into()),
                rules::ReviewCode::EmptyVariation | rules::ReviewCode::NoServices => {
                    Some("structure".into())
                }
                _ => None,
            },
        })
        .collect()
}
fn issue(message: &str) -> BudgetWorkflowFinding {
    BudgetWorkflowFinding {
        severity: "Ação bloqueada".into(),
        message: message.into(),
        line_id: None,
        correction: None,
    }
}

async fn planned(
    tx: &mut AuthTransaction,
    access: &RecordAccess,
    scope: Uuid,
    current: &StoredBudgetVersion,
    input: BudgetWorkflowPreviewInput,
    why: &str,
) -> Result<Planned, AuthError> {
    let source = budget_view(current.clone())?.snapshot;
    let expected = u32::try_from(input.expected_version).map_err(|_| record_conflict())?;
    if source.revision != expected {
        return Err(record_conflict());
    }
    let before = source
        .summarize()
        .map_err(|e| invalid(e.to_string()))?
        .total;
    let mut issues = Vec::new();
    let mut evidence = json!({});
    let mut responsible_name = None;
    let mut authority = None;
    let mut final_seal = None;
    let mut authority_request_id = None;
    let mut changes = Vec::new();
    let mut can_apply = true;
    let linked_contract = tx
        .budget_has_contract_binding(access.tenant, scope, current.version)
        .await?;
    let err = |e: rules::BudgetLifecycleError| invalid(e.to_string());
    let (transition, target) = match &input.change {
        BudgetWorkflowAction::Duplicate
        | BudgetWorkflowAction::Refresh { .. }
        | BudgetWorkflowAction::Index { .. }
        | BudgetWorkflowAction::CreateVariation { .. } => {
            let (transition, plan) = match &input.change {
                BudgetWorkflowAction::Duplicate => (
                    BudgetTransition::Duplicate,
                    rules::duplicate(&source, expected).map_err(err)?,
                ),
                BudgetWorkflowAction::Refresh { editions } => {
                    if editions.is_empty() || editions.len() > 64 {
                        return Err(invalid("Escolha de uma a 64 edições de preços publicadas."));
                    }
                    let mut sources = Vec::new();
                    for choice in editions {
                        if !tx
                            .composition_catalog_published(
                                access.tenant,
                                scope,
                                &choice.catalog_id,
                                choice.edition,
                            )
                            .await?
                        {
                            return Err(record_denied());
                        }
                        sources.push(
                            super::catalogs::load_catalog(
                                tx,
                                access.tenant,
                                scope,
                                &choice.catalog_id,
                                choice.edition,
                            )
                            .await?,
                        );
                    }
                    evidence["catalog_sources"] = json!(
                        sources
                            .iter()
                            .map(|s| (&s.catalog_id, s.edition, &s.source.competence))
                            .collect::<Vec<_>>()
                    );
                    (
                        BudgetTransition::Refresh,
                        rules::refresh_catalog_prices(&source, expected, &sources).map_err(err)?,
                    )
                }
                BudgetWorkflowAction::Index {
                    source: name,
                    competence,
                    factor,
                    selection,
                } => {
                    let selection = match selection {
                        BudgetIndexSelection::Selected { line_ids } => {
                            PriceSelection::Selected(line_ids.clone())
                        }
                        BudgetIndexSelection::All => PriceSelection::All,
                    };
                    (
                        BudgetTransition::Index,
                        rules::apply_price_index(
                            &source,
                            expected,
                            &PriceIndex {
                                source: name.clone(),
                                competence: competence.clone(),
                                factor: *factor,
                            },
                            &selection,
                        )
                        .map_err(err)?,
                    )
                }
                BudgetWorkflowAction::CreateVariation { variation } => {
                    let work = variation.work_id.as_uuid();
                    access.require(work, AccessAction::View, tx.now().await?)?;
                    if !tx.project_work_exists(access.tenant, work).await? {
                        return Err(record_denied());
                    }
                    (
                        BudgetTransition::CreateVariation,
                        rules::create_variation(&source, expected, variation.clone())
                            .map_err(err)?,
                    )
                }
                _ => unreachable!(),
            };
            let descriptions = source
                .lines
                .iter()
                .map(|line| (&line.id, &line.description))
                .collect::<BTreeMap<_, _>>();
            changes = plan
                .difference
                .changes
                .iter()
                .map(|c| BudgetPriceDifference {
                    line_id: c.line_id.clone(),
                    description: descriptions
                        .get(&c.line_id)
                        .map_or_else(String::new, |s| (*s).clone()),
                    before: c.before_price,
                    after: c.after_price,
                })
                .collect();
            evidence["source_revision"] = json!(source.revision);
            evidence["operation"] = json!(input.change);
            evidence["before_total"] = json!(plan.difference.before_total);
            evidence["after_total"] = json!(plan.difference.after_total);
            evidence["source_documents"] = if let Some(artifact) = artifact(current) {
                artifact.content["review"]["documents"].clone()
            } else {
                json!(budget_documents(tx, access.tenant, scope).await?)
            };
            (Some(transition), plan.snapshot)
        }
        BudgetWorkflowAction::BeginReview {
            responsible_professional,
        } => {
            let origin = ReviewOrigin {
                proposer_id: actor_id(current.actor_id)?,
                responsible_professional: *responsible_professional,
            };
            let result = review(tx, access, scope, &source, origin, None).await?;
            responsible_name = result.responsible_name;
            if responsible_name.is_none() {
                issues.push(issue(
                    "Indique um profissional cadastrado, ativo e com registro vigente.",
                ));
                can_apply = false;
            }
            evidence = json!(origin);
            (
                Some(BudgetTransition::StartReview),
                rules::begin_review(&source, expected).map_err(err)?,
            )
        }
        BudgetWorkflowAction::Finalize
        | BudgetWorkflowAction::RequestApproval { .. }
        | BudgetWorkflowAction::Approve { .. } => {
            let origin = review_origin(current)?;
            let obligation = match &input.change {
                BudgetWorkflowAction::RequestApproval { obligation_id }
                | BudgetWorkflowAction::Approve { obligation_id } => Some(*obligation_id),
                _ => None,
            };
            let rev = review(tx, access, scope, &source, origin, obligation).await?;
            let checklist = rules::budget_checklist(&source, &rev.trusted);
            let can_finalize = checklist.can_finalize();
            let can_approve = checklist.can_approve();
            issues = findings(checklist);
            responsible_name = rev.responsible_name;
            let composition_fingerprint = hex_digest(
                "budget-review-compositions-v1",
                &encode(&rev.details["composition_versions"])?,
            );
            evidence = json!(origin);
            evidence["composition_fingerprint"] = json!(composition_fingerprint);
            evidence["review"] = rev.details.clone();
            if matches!(input.change, BudgetWorkflowAction::Finalize) {
                can_apply = can_finalize;
                let next = if can_apply {
                    rules::finalize(&source, expected, &rev.trusted).map_err(err)?
                } else {
                    source.clone()
                };
                (Some(BudgetTransition::Finalize), next)
            } else {
                if source.status != BudgetState::Finalized {
                    return Err(invalid(
                        "Finalize a conferência desta revisão antes de solicitar a decisão de alçada.",
                    ));
                }
                let previous: Value = decode(&current.evidence)?;
                if previous
                    .get("composition_fingerprint")
                    .and_then(Value::as_str)
                    != Some(composition_fingerprint.as_str())
                {
                    issues.push(issue("Os dados de composição mudaram. Devolva a revisão para conferência antes de solicitar aprovação."));
                    can_apply = false;
                }
                let content = json!({
                    "policy": "C360-DECIMAL-1",
                    "organization_id": access.tenant,
                    "scope_id": scope,
                    "finalized_version": expected,
                    "approved_version": expected.checked_add(1).ok_or_else(record_conflict)?,
                    "budget_sha256": hex_digest("budget-finalized-snapshot-v1", &encode(&source)?),
                    "total": before,
                    "proposer_id": origin.proposer_id,
                    "review": rev.details,
                });
                let approval_hash = hex_digest("budget-approval-content-v1", &encode(&content)?);
                let policy = approval_policy(tx.access_policies(access.tenant).await?, scope)?;
                let request = authority_request(
                    access,
                    scope,
                    expected,
                    origin.proposer_id,
                    &policy,
                    before,
                    &approval_hash,
                );
                authority_request_id = Some(request.id.to_string());
                can_apply &= can_approve;
                if matches!(input.change, BudgetWorkflowAction::RequestApproval { .. }) {
                    evidence["approval_request_id"] = json!(request.id);
                    evidence["approval_content_hash"] = json!(approval_hash);
                    authority = Some(request);
                    (None, source.clone())
                } else {
                    let signers = authority_quorum(tx, access, &request, before).await?;
                    if signers.is_none() {
                        issues.push(issue("Conclua a decisão de alçada deste orçamento antes de aprovar. A conclusão exige uma das pessoas que aprovaram o pedido válido."));
                        can_apply = false;
                    }
                    let next = if can_apply {
                        rules::approve(
                            &source,
                            expected,
                            &rev.trusted,
                            &BudgetApprovalAuthorization {
                                actor: actor_id(access.actor.id)?,
                                authorized_quorum: true,
                                segregate_proposer: true,
                            },
                        )
                        .map_err(err)?
                    } else {
                        source.clone()
                    };
                    evidence = json!({"proposer_id":origin.proposer_id,"responsible_professional":origin.responsible_professional,"approval_id":request.id,"approved_hash":approval_hash,"content":content,"approved_by":signers});
                    final_seal = Some(request);
                    (Some(BudgetTransition::Approve), next)
                }
            }
        }
        BudgetWorkflowAction::ReturnToReview | BudgetWorkflowAction::Deapprove => {
            let is_deapproval = matches!(input.change, BudgetWorkflowAction::Deapprove);
            if is_deapproval
                && !access.snapshot.permits(
                    access.actor.id,
                    scope,
                    AccessAction::ApproveBudget,
                    before,
                    tx.now().await?,
                )
            {
                return Err(record_denied());
            }
            if (source.status == BudgetState::Approved) != is_deapproval {
                return Err(invalid(
                    "A ação escolhida não corresponde ao estado desta revisão.",
                ));
            }
            evidence = json!(review_origin(current)?);
            let next = if linked_contract {
                can_apply = false;
                issues.push(issue("Esta revisão já está vinculada a contrato. Abra uma nova revisão sem alterar o orçamento de referência do contrato."));
                source.clone()
            } else {
                rules::return_to_review(&source, expected, false, why).map_err(err)?
            };
            (
                Some(if is_deapproval {
                    BudgetTransition::Deapprove
                } else {
                    BudgetTransition::ReturnToReview
                }),
                next,
            )
        }
    };
    let after = target
        .summarize()
        .map_err(|e| invalid(e.to_string()))?
        .total;
    // Inclui intenção, versão, conteúdo recalculado e referências externas. O
    // motivo é auditado no comando, mas não altera a prévia numérica.
    let signature = encode(&(
        access.tenant,
        access.actor.id,
        &input,
        &target,
        &evidence,
        can_apply,
    ))?;
    let preview_digest = hex_digest("budget-workflow-preview-v1", &signature);
    let schedule_days = target
        .schedule
        .as_ref()
        .map(|schedule| schedule.deadline_days);
    let variation_scopes = target
        .variations
        .iter()
        .map(|variation| variation.scope.clone())
        .collect();
    Ok(Planned {
        target,
        transition,
        evidence,
        authority,
        final_seal,
        preview: BudgetWorkflowPreview {
            input,
            preview_digest,
            before_total: before,
            after_total: after,
            changed_lines: changes.len(),
            price_differences: changes,
            findings: issues,
            responsible_name,
            linked_contract,
            can_apply,
            schedule_days,
            variation_scopes,
            authority_request_id,
        },
    })
}

impl AuthService {
    pub async fn estimating_budget_workflow_choices(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope: &str,
    ) -> Result<BudgetWorkflowChoices, AuthError> {
        self.limit("budget-workflow-read", token, 40, 60).await?;
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(scope)?;
        let now = tx.now().await?;
        require_budget(&a, scope, AccessAction::View, now)?;
        let current = tx
            .budget_current(a.tenant, scope)
            .await?
            .ok_or_else(record_denied)?;
        let mut professionals = Vec::new();
        let mut obligations = Vec::new();
        if a.permits(scope, AccessAction::ReviewBudget, now) {
            professionals = tx
                .project_choices(a.tenant, true)
                .await?
                .into_iter()
                .map(|(id, label)| (id.to_string(), label))
                .collect();
        }
        if a.permits(scope, AccessAction::ReviewBudget, now)
            || a.permits(scope, AccessAction::ApproveBudget, now)
        {
            for row in tx.obligation_list(a.tenant, &[scope]).await? {
                let spec: ObligationSpec = decode(&row.payload)?;
                if row.confirmed
                    && row.replaced_by.is_none()
                    && spec.activity == TechnicalActivity::Budget
                    && matches!(spec.kind, ObligationKind::Art | ObligationKind::Rrt)
                {
                    let id = EntityId::from_uuid(row.obligation_id)
                        .map_err(|_| AuthError::unavailable())?;
                    obligations.push((
                        id,
                        format!(
                            "{} {} · {}",
                            spec.kind.label(),
                            spec.number,
                            row.professional_name.unwrap_or_default()
                        ),
                    ));
                }
            }
        }
        let works = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "work" && a.permits(s.id, AccessAction::View, now))
            .map(|s| (s.id.to_string(), s.name.clone()))
            .collect();
        let approval = artifact(&current);
        let budget = budget_view(current)?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::View)
            .await?;
        tx.commit().await?;
        Ok(BudgetWorkflowChoices {
            budget,
            professionals,
            obligations,
            works,
            approval,
        })
    }

    pub async fn estimating_budget_approval_artifact(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope_id: &str,
        version: i64,
    ) -> Result<BudgetApprovalArtifact, AuthError> {
        self.limit("budget-approval-artifact", token, 25, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(scope_id)?;
        require_budget(&a, scope, AccessAction::View, tx.now().await?)?;
        let row = tx
            .budget_version(a.tenant, scope, version)
            .await?
            .ok_or_else(record_denied)?;
        let document = artifact(&row).ok_or_else(record_denied)?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::View)
            .await?;
        tx.commit().await?;
        Ok(document)
    }

    pub async fn estimating_budget_workflow_preview(
        &self,
        token: &str,
        input: BudgetWorkflowPreviewInput,
    ) -> Result<BudgetWorkflowPreview, AuthError> {
        self.limit("budget-workflow-preview", token, 25, 60).await?;
        let (mut tx, access) = self.record_access(token, Some(&input.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(&input.scope_id)?;
        let act = action(&input.change);
        require_budget(&a, scope, act, tx.now().await?)?;
        let row = tx
            .budget_current(a.tenant, scope)
            .await?
            .ok_or_else(record_denied)?;
        let mut plan = planned(&mut tx, &a, scope, &row, input, "Prévia de conferência").await?;
        plan.preview.preview_digest = crypto::mac(
            self.key.as_ref().as_ref(),
            "budget-confirm-v1",
            &plan.preview.preview_digest,
        );
        self.record_revalidate(&mut tx, token, &a, scope, act)
            .await?;
        tx.commit().await?;
        Ok(plan.preview)
    }

    pub async fn estimating_budget_workflow_apply(
        &self,
        token: &str,
        input: BudgetWorkflowCommand,
    ) -> Result<BudgetWorkflowResult, AuthError> {
        self.limit("budget-workflow-apply", token, 25, 60).await?;
        let key = operation_id(&input.operation_key)?;
        let why = reason(&input.reason)?.to_owned();
        let fingerprint = crypto::hash("budget-workflow-command-v1", &encode(&input)?);
        let (mut tx, access) = self
            .record_access(token, Some(&input.preview.context))
            .await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(&input.preview.scope_id)?;
        let act = action(&input.preview.change);
        if act == AccessAction::ApproveBudget {
            require_mfa(&a.actor)?;
        }
        require_budget(&a, scope, act, tx.now().await?)?;
        if let Some(saved) = tx.budget_operation(a.tenant, key).await? {
            if saved.scope_id != scope
                || saved.actor_id != a.actor.id
                || saved.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            let approval = artifact(&saved);
            let budget = budget_view(saved)?;
            self.record_revalidate(&mut tx, token, &a, scope, act)
                .await?;
            tx.commit().await?;
            return Ok(BudgetWorkflowResult {
                budget,
                approval_request_id: None,
                approval,
                repeated: true,
            });
        }
        if let Some(receipt) = tx.operation_receipt(a.tenant, REQUEST_ACT, key).await? {
            if receipt.scope_id != scope
                || receipt.actor_id != a.actor.id
                || receipt.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            let saved = tx
                .budget_version(a.tenant, scope, receipt.result_version)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            let budget = budget_view(saved)?;
            self.record_revalidate(&mut tx, token, &a, scope, act)
                .await?;
            tx.commit().await?;
            return Ok(BudgetWorkflowResult {
                budget,
                approval_request_id: Some(receipt.result_id.to_string()),
                approval: None,
                repeated: true,
            });
        }
        let row = tx
            .budget_current(a.tenant, scope)
            .await?
            .ok_or_else(record_denied)?;
        let plan = planned(&mut tx, &a, scope, &row, input.preview, &why).await?;
        let commitment = crypto::mac(
            self.key.as_ref().as_ref(),
            "budget-confirm-v1",
            &plan.preview.preview_digest,
        );
        if !crypto::equal(&commitment, &input.preview_digest) {
            return Err(record_conflict());
        }
        if !plan.preview.can_apply {
            return Err(invalid(
                "A conferência tem pendências. Resolva os itens indicados antes de confirmar.",
            ));
        }
        let (saved, approval_request_id, repeated) = if let Some(request) = plan.authority {
            let prior = tx
                .access_requests(a.tenant)
                .await?
                .into_iter()
                .find(|r| r.id == request.id);
            let repeated = if let Some(previous) = prior {
                if !same_request(&previous, &request) || previous.status == "rejected" {
                    return Err(invalid(
                        "A decisão anterior não pode ser reaproveitada. Devolva o orçamento à conferência para emitir novo pedido.",
                    ));
                }
                true
            } else {
                if !tx.access_save_request(a.tenant, &request, None).await? {
                    return Err(record_conflict());
                }
                tx.append_authority_event(NewAuthorityEvent {
                    tenant_id: a.tenant,
                    actor_id: a.actor.id,
                    scope_id: scope,
                    request_id: request.id,
                    request_version: request.version,
                    event_kind: "proposed",
                    before: None,
                    after_status: "pending",
                    after_valid_approvals: 0,
                    grant_id: None,
                    reason: "request_registered",
                })
                .await?;
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    "budget_authority_requested",
                    Some(scope),
                    &format!(
                        "revision:{};request:{};reason:{why}",
                        row.version, request.id
                    ),
                )
                .await?;
                false
            };
            if !tx
                .insert_operation_receipt(
                    a.tenant,
                    REQUEST_ACT,
                    key,
                    &OperationReceipt {
                        actor_id: a.actor.id,
                        scope_id: scope,
                        fingerprint,
                        result_id: request.id,
                        result_version: row.version,
                    },
                )
                .await?
            {
                return Err(record_conflict());
            }
            (row, Some(request.id.to_string()), repeated)
        } else {
            let transition = plan.transition.ok_or_else(AuthError::unavailable)?;
            let state = match plan.target.status {
                BudgetState::Draft => "draft",
                BudgetState::Review => "review",
                BudgetState::Finalized => "finalized",
                BudgetState::Approved => "approved",
            };
            let payload = encode(&plan.target)?;
            let evidence = encode(&plan.evidence)?;
            let saved = tx
                .budget_write_transition(
                    &BudgetWrite {
                        tenant: a.tenant,
                        scope,
                        expected: Some(row.version),
                        actor: a.actor.id,
                        operation_key: key,
                        fingerprint: &fingerprint,
                        reason: &why,
                        payload: &payload,
                        state,
                    },
                    transition,
                    &evidence,
                )
                .await?
                .ok_or_else(record_conflict)?;
            tx.org_audit(
                a.tenant,
                a.actor.id,
                "budget_workflow",
                Some(scope),
                &format!("revision:{};state:{state}", saved.version),
            )
            .await?;
            (saved, None, false)
        };
        if let Some(request) = plan.final_seal
            && authority_quorum(&mut tx, &a, &request, plan.preview.before_total)
                .await?
                .is_none()
        {
            return Err(record_conflict());
        }
        self.record_revalidate(&mut tx, token, &a, scope, act)
            .await?;
        let approval = artifact(&saved);
        let budget = budget_view(saved)?;
        tx.commit().await?;
        Ok(BudgetWorkflowResult {
            budget,
            approval_request_id,
            approval,
            repeated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_digest_depends_on_exact_documents_and_version() {
        let first = json!({"version":3,"document": {"id":"a","version":1}});
        let replaced_document = json!({"version":3,"document":{"id":"a","version":2}});
        let next_revision = json!({"version":4,"document":{"id":"a","version":1}});
        let digest = |x| hex_digest("budget-approval-content-v1", &encode(x).unwrap());
        assert_eq!(digest(&first).len(), 64);
        assert_ne!(digest(&first), digest(&replaced_document));
        assert_ne!(digest(&first), digest(&next_revision));
    }
}
