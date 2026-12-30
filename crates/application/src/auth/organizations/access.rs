//! Configuração e decisões de alçada sob o mesmo bloqueio de organização da gestão de membros.
use super::*;
use canteiro_contracts::access::*;
use canteiro_domain::{UtcInstant, access as rules, decimal::Money};
use canteiro_persistence::access::{
    StoredApproval, StoredGrant, StoredPolicy, StoredRequest, StoredScope,
};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet};

fn access_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "access_denied",
        "Seu vínculo não permite esta ação nesta obra ou contrato. Peça ao administrador da empresa a conferência do papel, da validade e do limite de valor.",
    )
}
pub(super) fn responsibility_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "responsibility_required",
        "Cadastre outro titular ativo, sem vencimento, para a mesma responsabilidade antes de encerrar este vínculo.",
    )
}
fn rule_error(error: rules::AccessError) -> AuthError {
    use rules::AccessError as E;
    match error {
        E::ConflictOfInterest => AuthError::new(
            AuthErrorKind::Forbidden,
            "conflict_of_interest",
            "Este pedido precisa de outra pessoa, sem conflito de interesse. A delegação não elimina o impedimento de quem a concedeu.",
        ),
        E::ValueLimit => AuthError::new(
            AuthErrorKind::Forbidden,
            "authority_limit",
            "O maior valor entre acréscimo e redução ultrapassa sua alçada. Solicite a decisão de um responsável com limite suficiente.",
        ),
        E::InvalidAmount => invalid(
            "Acréscimo, redução e alçada devem ser valores não negativos, com até duas casas decimais.",
        ),
        E::InvalidPeriod | E::NotEffective => invalid(
            "Confira o início e o término do vínculo. A permissão precisa estar vigente no momento da operação.",
        ),
        E::InvalidPolicy => invalid(
            "A política deve exigir uma ou duas pessoas e ter um limite de valor não negativo.",
        ),
        E::SupportRequiresExpiry => invalid("O acesso de suporte precisa de uma data de término."),
        E::DelegationExceedsAuthority | E::InvalidDelegation | E::MissingSource => invalid(
            "A delegação exige outra pessoa e não pode ampliar os atos, o valor, a obra, o contrato ou a validade da concessão original. Não é permitido delegar uma delegação.",
        ),
        E::WorkActionScope => invalid(
            "Editar cadastro da obra só pode ser concedido numa obra, não em contrato ou orçamento.",
        ),
        E::ProjectActionScope => invalid(
            "Gerir projeto só pode ser concedido num projeto, ao gestor ou ao responsável técnico.",
        ),
        E::QuotationActionScope => invalid(
            "Conduzir cotação e Aprovar escolha de fornecedor só podem ser concedidos numa referência de orçamento.",
        ),
        E::ContractActionScope => invalid(
            "Gerir contrato só pode ser concedido ao gestor, e Formalizar contrato ao aprovador, numa referência de contrato.",
        ),
        E::InvalidGrant => invalid(
            "Selecione os atos permitidos ao papel, sem repetição, e mantenha o direito de consulta.",
        ),
        _ => access_denied(),
    }
}
fn parse<T: DeserializeOwned>(value: &str) -> Result<T, AuthError> {
    serde_json::from_value(serde_json::Value::String(value.to_owned()))
        .map_err(|_| AuthError::unavailable())
}
fn money(value: &str) -> Result<Money, AuthError> {
    value.parse().map_err(|_| AuthError::unavailable())
}
fn zero() -> Money {
    "0".parse().expect("zero monetário válido")
}
fn instant(value: &str) -> Result<DateTime<Utc>, AuthError> {
    value
        .parse::<UtcInstant>()
        .map(|v| v.as_datetime())
        .map_err(|_| {
            invalid("Informe data e horário com fuso explícito e até seis casas de segundo.")
        })
}
fn title(value: &str) -> Result<String, AuthError> {
    let value = value.trim();
    if !(2..=200).contains(&value.chars().count()) || value.chars().any(char::is_control) {
        return Err(invalid(
            "Descreva o pedido com 2 a 200 caracteres, sem quebras de linha.",
        ));
    }
    Ok(value.to_owned())
}
fn proposer_action(action: AccessAction) -> Result<AccessAction, AuthError> {
    match action {
        AccessAction::ApproveBudget => Ok(AccessAction::EditBudget),
        AccessAction::ApproveChange => Ok(AccessAction::ProposeChange),
        AccessAction::AuthorizePayment => Ok(AccessAction::RecordPayment),
        AccessAction::TechnicalAccept => Ok(AccessAction::ReviewMeasurement),
        _ => Err(invalid(
            "Selecione uma decisão de orçamento, alteração, pagamento ou aceite técnico.",
        )),
    }
}

struct Snapshot {
    tenant: Uuid,
    scopes: Vec<StoredScope>,
    grants: Vec<StoredGrant>,
    rights: Vec<rules::AccessGrant>,
    right_index: BTreeMap<Uuid, usize>,
    policies: Vec<StoredPolicy>,
    requests: Vec<StoredRequest>,
    approvals: Vec<StoredApproval>,
}
impl Snapshot {
    async fn load(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Self, AuthError> {
        let scopes = tx.access_scopes(tenant).await?;
        let grants = tx.access_grants(tenant).await?;
        let mut data = Self {
            tenant,
            scopes,
            grants,
            rights: vec![],
            right_index: BTreeMap::new(),
            policies: tx.access_policies(tenant).await?,
            requests: tx.access_requests(tenant).await?,
            approvals: tx.access_approvals(tenant).await?,
        };
        data.rights = data
            .grants
            .iter()
            .map(|g| data.right(g))
            .collect::<Result<_, _>>()?;
        data.right_index = data
            .rights
            .iter()
            .enumerate()
            .map(|(i, g)| (g.id, i))
            .collect();
        let source_ends: BTreeMap<_, _> = data
            .rights
            .iter()
            .filter(|g| g.source_grant_id.is_none())
            .map(|g| (g.id, g.valid_until))
            .collect();
        for grant in &mut data.rights {
            if let Some(Some(source_end)) =
                grant.source_grant_id.and_then(|id| source_ends.get(&id))
            {
                grant.valid_until = Some(
                    grant
                        .valid_until
                        .map_or(*source_end, |end| end.min(*source_end)),
                );
            }
        }
        Ok(data)
    }
    fn scope(&self, id: Uuid) -> Result<rules::AccessScope, AuthError> {
        let scope = self
            .scopes
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(access_denied)?;
        Ok(rules::AccessScope {
            tenant_id: self.tenant,
            kind: parse(&scope.kind)?,
            id,
        })
    }
    fn right(&self, g: &StoredGrant) -> Result<rules::AccessGrant, AuthError> {
        Ok(rules::AccessGrant {
            id: g.id,
            user_id: g.user_id,
            scope: self.scope(g.scope_id)?,
            role: parse(&g.role)?,
            actions: g
                .actions
                .iter()
                .map(|a| parse(a))
                .collect::<Result<_, _>>()?,
            max_amount: money(&g.max_amount)?,
            valid_from: g.valid_from,
            valid_until: match (g.valid_until, g.member_valid_until) {
                (Some(grant), Some(member)) => Some(grant.min(member)),
                (grant, member) => grant.or(member),
            },
            revoked: g.revoked_at.is_some() || !g.member_effective,
            source_grant_id: g.source_grant_id,
        })
    }
    fn source(&self, g: &rules::AccessGrant) -> Option<&rules::AccessGrant> {
        g.source_grant_id
            .and_then(|id| self.right_index.get(&id))
            .and_then(|i| self.rights.get(*i))
    }
    fn permits(
        &self,
        user: Uuid,
        scope: Uuid,
        action: AccessAction,
        amount: Money,
        now: DateTime<Utc>,
    ) -> bool {
        let Ok(scope) = self.scope(scope) else {
            return false;
        };
        self.rights
            .iter()
            .filter(|g| g.user_id == user && g.scope == scope)
            .any(|g| {
                rules::authorize(
                    g,
                    self.source(g),
                    &rules::PermissionRequest {
                        actor_id: user,
                        scope,
                        action,
                        amount,
                        at: now,
                    },
                )
                .is_ok()
            })
    }
    /// As pessoas informadas e as ligadas a elas por delegação na referência, nos vínculos
    /// com algum dos atos: quem concedeu a elas e quem recebeu delas.
    fn delegation_peers(&self, scope: Uuid, users: Vec<Uuid>, via: &[AccessAction]) -> Vec<Uuid> {
        let mut out: BTreeSet<Uuid> = users.iter().copied().collect();
        let names: Vec<&str> = via.iter().map(|a| a.as_str()).collect();
        let carries = |g: &StoredGrant| g.actions.iter().any(|a| names.contains(&a.as_str()));
        for g in self
            .grants
            .iter()
            .filter(|g| g.scope_id == scope && carries(g))
        {
            let Some(source) = g
                .source_grant_id
                .and_then(|id| self.grants.iter().find(|s| s.id == id))
            else {
                continue;
            };
            if users.contains(&g.user_id) {
                out.insert(source.user_id);
            }
            if users.contains(&source.user_id) {
                out.insert(g.user_id);
            }
        }
        out.into_iter().collect()
    }
    fn approval_context(&self, r: &StoredRequest) -> Result<rules::ApprovalContext, AuthError> {
        Ok(rules::ApprovalContext {
            proposal_id: r.id,
            scope: self.scope(r.scope_id)?,
            action: parse(&r.action)?,
            version: r.version,
            proposer_id: r.proposer_id,
            impact: rules::MonetaryImpact::new(money(&r.increase)?, money(&r.decrease)?)
                .map_err(rule_error)?,
            rule: rules::ApprovalRule {
                threshold: money(&r.threshold)?,
                approvals_above_threshold: u8::try_from(r.approvals_above_threshold)
                    .map_err(|_| AuthError::unavailable())?,
                segregate_proposer: r.segregate_proposer,
            },
            conflicted_users: r.conflicted_users.clone(),
        })
    }
    fn records(&self) -> Vec<rules::RecordedApproval> {
        let versions: BTreeMap<_, _> = self.grants.iter().map(|g| (g.id, g.version)).collect();
        self.approvals
            .iter()
            .filter(|a| a.approved && versions.get(&a.grant_id) == Some(&a.grant_version))
            .map(|a| rules::RecordedApproval {
                proposal_id: a.request_id,
                actor_id: a.actor_id,
                grant_id: a.grant_id,
                version: a.request_version,
            })
            .collect()
    }
    fn policy(&self, scope: Uuid, action: AccessAction) -> Result<&StoredPolicy, AuthError> {
        self.policies.iter().find(|p|p.scope_id==scope && p.action==action.as_str()).ok_or_else(||AuthError::new(AuthErrorKind::Conflict,"policy_required","Peça ao administrador para definir a regra de aprovação desta obra ou contrato antes de enviar o pedido."))
    }
}

async fn recipient(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    email: &str,
    end: Option<DateTime<Utc>>,
) -> Result<StoredMember, AuthError> {
    let email = crypto::email(email)?;
    let member=tx.org_active_member_by_email(tenant,&email).await?.ok_or_else(||invalid("O destinatário precisa ser um membro ativo desta empresa. Confira o e-mail com o administrador."))?;
    if member
        .valid_until
        .is_some_and(|limit| end.is_none_or(|end| end > limit))
    {
        return Err(invalid(
            "O acesso não pode terminar depois do vínculo da pessoa com a empresa.",
        ));
    }
    Ok(member)
}
fn validate_actions(actions: &[AccessAction]) -> Result<(), AuthError> {
    if !actions.contains(&AccessAction::View) {
        return Err(invalid(
            "Inclua o direito de consulta junto aos demais atos do vínculo.",
        ));
    }
    Ok(())
}
fn conflicts(
    data: &Snapshot,
    ids: &[String],
    scope: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>, AuthError> {
    if ids.len() > 100 {
        return Err(invalid("Confira a lista de pessoas impedidas de decidir."));
    }
    let mut result = BTreeSet::new();
    for text in ids {
        let user = id(text)?;
        if !data.permits(user, scope, AccessAction::View, zero(), now) {
            return Err(access_denied());
        }
        result.insert(user);
    }
    Ok(result.into_iter().collect())
}

fn access_act(command: &AccessCommand) -> &'static str {
    match command {
        AccessCommand::CreateScope { .. } => "access.create_scope",
        AccessCommand::Grant { .. } => "access.grant",
        AccessCommand::Delegate { .. } => "access.delegate",
        AccessCommand::RevokeGrant { .. } => "access.revoke_grant",
        AccessCommand::SetPolicy { .. } => "access.set_policy",
        AccessCommand::Propose { .. } => "access.propose",
        AccessCommand::ReviseRequest { .. } => "access.revise_request",
        AccessCommand::Decide { .. } => "access.decide",
    }
}

/// A repetição de um ato que não é de administrador revalida o mesmo direito que o
/// comando original exigiu, e não apenas a consulta à referência afetada.
fn replay_permitted(
    data: &Snapshot,
    actor: Uuid,
    command: &AccessCommand,
    scope: Option<Uuid>,
    now: DateTime<Utc>,
) -> bool {
    let amount = |increase: Money, decrease: Money| {
        rules::MonetaryImpact::new(increase, decrease)
            .ok()
            .map(|i| i.authority_amount())
    };
    // O vínculo de origem continua da pessoa e vigente para o ato indicado.
    let own_grant = |grant: Uuid, action: AccessAction| {
        data.grants
            .iter()
            .any(|g| g.id == grant && g.user_id == actor)
            && data
                .right_index
                .get(&grant)
                .and_then(|i| data.rights.get(*i))
                .is_some_and(|right| {
                    rules::authorize(
                        right,
                        data.source(right),
                        &rules::PermissionRequest {
                            actor_id: actor,
                            scope: right.scope,
                            action,
                            amount: zero(),
                            at: now,
                        },
                    )
                    .is_ok()
                })
    };
    let Some(scope) = scope else {
        return false;
    };
    match command {
        AccessCommand::Propose {
            action,
            increase,
            decrease,
            ..
        } => proposer_action(*action).is_ok_and(|act| {
            amount(*increase, *decrease)
                .is_some_and(|value| data.permits(actor, scope, act, value, now))
        }),
        AccessCommand::ReviseRequest {
            request_id,
            increase,
            decrease,
            ..
        } => data
            .requests
            .iter()
            .find(|r| id(request_id).is_ok_and(|v| v == r.id) && r.proposer_id == actor)
            .and_then(|r| parse::<AccessAction>(&r.action).ok())
            .and_then(|a| proposer_action(a).ok())
            .is_some_and(|act| {
                amount(*increase, *decrease)
                    .is_some_and(|value| data.permits(actor, scope, act, value, now))
            }),
        AccessCommand::Delegate {
            source_grant_id, ..
        } => id(source_grant_id).is_ok_and(|g| own_grant(g, AccessAction::View)),
        AccessCommand::RevokeGrant { grant_id, .. } => id(grant_id).is_ok_and(|target| {
            data.grants
                .iter()
                .find(|g| g.id == target)
                .and_then(|g| g.source_grant_id)
                .is_some_and(|source| own_grant(source, AccessAction::View))
        }),
        AccessCommand::Decide {
            request_id,
            grant_id,
            ..
        } => data
            .requests
            .iter()
            .find(|r| id(request_id).is_ok_and(|v| v == r.id))
            .and_then(|r| data.approval_context(r).ok())
            .is_some_and(|context| {
                // Como no ato original: o vínculo de decisão vigente precisa alcançar o
                // valor do pedido, e não apenas o tipo de ato.
                data.permits(actor, scope, AccessAction::View, zero(), now)
                    && id(grant_id).is_ok_and(|grant| {
                        data.grants
                            .iter()
                            .any(|g| g.id == grant && g.user_id == actor)
                            && data
                                .right_index
                                .get(&grant)
                                .and_then(|i| data.rights.get(*i))
                                .is_some_and(|right| {
                                    rules::authorize_approval(
                                        &context,
                                        right,
                                        data.source(right),
                                        actor,
                                        now,
                                    )
                                    .is_ok()
                                })
                    })
            }),
        // Atos de administrador já foram revalidados pelo papel e pelo segundo fator.
        AccessCommand::CreateScope { .. }
        | AccessCommand::Grant { .. }
        | AccessCommand::SetPolicy { .. } => false,
    }
}

/// Referências que a pessoa pode consultar agora, usadas para filtrar o histórico.
pub(super) async fn readable_scopes(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    Ok(data
        .scopes
        .iter()
        .filter(|s| data.permits(actor, s.id, AccessAction::View, zero(), now))
        .map(|s| s.id)
        .collect())
}

/// Referências que a pessoa pode consultar agora, com nome legível e se pode anexar
/// documentos. Direito exato na referência, sem herança (decisão da issue 08).
pub(super) async fn document_scopes(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<(Uuid, String, bool)>, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    Ok(data
        .scopes
        .iter()
        .filter(|s| data.permits(actor, s.id, AccessAction::View, zero(), now))
        .map(|s| {
            let kind = parse::<rules::ScopeKind>(&s.kind)
                .map(|k| k.label())
                .unwrap_or("Referência");
            (
                s.id,
                format!("{kind}: {}", s.name),
                data.permits(actor, s.id, AccessAction::AttachDocument, zero(), now),
            )
        })
        .collect())
}

/// O ato está permitido agora para a pessoa na referência exata.
pub(super) async fn permitted(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    action: AccessAction,
    now: DateTime<Utc>,
) -> Result<bool, AuthError> {
    Ok(Snapshot::load(tx, tenant)
        .await?
        .permits(actor, scope, action, zero(), now))
}

/// Pessoas com Consultar agora na referência exata.
pub(super) async fn scope_viewers(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    now: DateTime<Utc>,
) -> Result<BTreeSet<Uuid>, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let people: BTreeSet<Uuid> = data
        .grants
        .iter()
        .filter(|g| g.scope_id == scope)
        .map(|g| g.user_id)
        .collect();
    Ok(people
        .into_iter()
        .filter(|u| data.permits(*u, scope, AccessAction::View, zero(), now))
        .collect())
}

/// Pessoas que têm agora o ato na referência exata.
pub(super) async fn scope_holders(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    action: AccessAction,
    now: DateTime<Utc>,
) -> Result<BTreeSet<Uuid>, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let people: BTreeSet<Uuid> = data
        .grants
        .iter()
        .filter(|g| g.scope_id == scope)
        .map(|g| g.user_id)
        .collect();
    Ok(people
        .into_iter()
        .filter(|u| data.permits(*u, scope, action, zero(), now))
        .collect())
}

/// As pessoas informadas e as ligadas a elas por delegação na referência, nos vínculos
/// com algum dos atos (mesma regra de `canteiro.delegation_peers`).
pub(super) async fn delegation_linked(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    users: Vec<Uuid>,
    via: &[AccessAction],
) -> Result<Vec<Uuid>, AuthError> {
    Ok(Snapshot::load(tx, tenant)
        .await?
        .delegation_peers(scope, users, via))
}

/// Direitos da empresa carregados uma vez, para conferir vários itens da caixa de
/// pendências (issue 15) com a mesma regra das decisões.
pub(super) struct Rights(Snapshot);

pub(super) async fn rights(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Rights, AuthError> {
    Ok(Rights(Snapshot::load(tx, tenant).await?))
}

impl Rights {
    /// A pessoa tem agora o ato na referência e não está impedida: não é uma das
    /// pessoas excluídas nem está ligada a elas por delegação nos atos informados.
    pub(super) fn holds(
        &self,
        user: Uuid,
        scope: Uuid,
        action: AccessAction,
        excluded: &[Uuid],
        via: &[AccessAction],
        now: DateTime<Utc>,
    ) -> bool {
        self.0.permits(user, scope, action, zero(), now)
            && !self
                .0
                .delegation_peers(scope, excluded.to_vec(), via)
                .contains(&user)
            && !excluded.contains(&user)
    }

    /// Pessoas com algum vínculo, vigente ou não (revogado, vencido ou delegado), que
    /// carrega o ato na referência: quem tem ou teve o ato (revisão 027, I2).
    pub(super) fn ever_held(&self, scope: Uuid, action: AccessAction) -> BTreeSet<Uuid> {
        self.0
            .grants
            .iter()
            .filter(|g| g.scope_id == scope && g.actions.iter().any(|a| a == action.as_str()))
            .map(|g| g.user_id)
            .collect()
    }

    /// Pessoas que passam em `holds` agora e têm alçada para o valor.
    pub(super) fn holders_up_to(
        &self,
        scope: Uuid,
        action: AccessAction,
        amount: Money,
        excluded: &[Uuid],
        via: &[AccessAction],
        now: DateTime<Utc>,
    ) -> BTreeSet<Uuid> {
        self.holders(scope, action, excluded, via, now)
            .into_iter()
            .filter(|u| self.0.permits(*u, scope, action, amount, now))
            .collect()
    }

    /// Pessoas que passam em `holds` agora.
    pub(super) fn holders(
        &self,
        scope: Uuid,
        action: AccessAction,
        excluded: &[Uuid],
        via: &[AccessAction],
        now: DateTime<Utc>,
    ) -> BTreeSet<Uuid> {
        let people: BTreeSet<Uuid> = self
            .0
            .grants
            .iter()
            .filter(|g| g.scope_id == scope)
            .map(|g| g.user_id)
            .collect();
        people
            .into_iter()
            .filter(|u| self.holds(*u, scope, action, excluded, via, now))
            .collect()
    }
}

/// Referências em que a pessoa tem agora algum dos atos.
pub(super) async fn scopes_with_any(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    actions: &[AccessAction],
    now: DateTime<Utc>,
) -> Result<BTreeSet<Uuid>, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    Ok(data
        .scopes
        .iter()
        .filter(|s| {
            actions
                .iter()
                .any(|a| data.permits(actor, s.id, *a, zero(), now))
        })
        .map(|s| s.id)
        .collect())
}

/// Atos que a pessoa tem agora na referência exata.
pub(super) async fn actions_on(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    now: DateTime<Utc>,
) -> Result<BTreeSet<AccessAction>, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    Ok(AccessAction::ALL
        .into_iter()
        .filter(|a| data.permits(actor, scope, *a, zero(), now))
        .collect())
}

/// Verdadeiro quando a pessoa consulta a referência só por vínculos de Fornecedor
/// (revisão 029, I3): a mesma regra da política de leitura das não conformidades.
pub(super) async fn views_only_as_supplier(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let Ok(target) = data.scope(scope) else {
        return Ok(false);
    };
    let mut any = false;
    for g in data
        .rights
        .iter()
        .filter(|g| g.user_id == actor && g.scope == target)
    {
        let ok = rules::authorize(
            g,
            data.source(g),
            &rules::PermissionRequest {
                actor_id: actor,
                scope: target,
                action: AccessAction::View,
                amount: zero(),
                at: now,
            },
        )
        .is_ok();
        if ok {
            if g.role != rules::AccessRole::Supplier {
                return Ok(false);
            }
            any = true;
        }
    }
    Ok(any)
}

/// Resultado de uma decisão sem valor (aprovação de escopo ou aceite de entrega).
pub(super) enum Decision {
    /// Vínculo usado e sua versão.
    Granted((Uuid, i64)),
    Conflict,
    Denied,
}

/// Decisão de uma pessoa, sem valor monetário, na referência exata: mesma regra das
/// alçadas (vínculo vigente, delegação sem ampliar, impedimento de quem propôs e de quem
/// delegou a quem está impedido), com uma aprovação.
///
/// `via` são os atos pelos quais quem está impedido participou (por exemplo, Gerir
/// projeto para quem editou): quem concedeu a essas pessoas um vínculo com algum desses
/// atos na referência, ou recebeu delas, também fica impedido. Vínculos revogados ou
/// vencidos contam, porque a participação já aconteceu. O banco confere a mesma regra.
#[allow(clippy::too_many_arguments)]
pub(super) async fn decision_grant(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    action: AccessAction,
    subject: (Uuid, i64),
    proposer: Uuid,
    conflicted: Vec<Uuid>,
    via: &[AccessAction],
    now: DateTime<Utc>,
) -> Result<Decision, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let Ok(target) = data.scope(scope) else {
        return Ok(Decision::Denied);
    };
    let conflicted = data.delegation_peers(scope, conflicted, via);
    let context = rules::ApprovalContext {
        proposal_id: subject.0,
        scope: target,
        action,
        version: subject.1,
        proposer_id: proposer,
        impact: rules::MonetaryImpact::new(zero(), zero()).map_err(rule_error)?,
        rule: rules::ApprovalRule {
            threshold: zero(),
            approvals_above_threshold: 1,
            segregate_proposer: true,
        },
        conflicted_users: conflicted,
    };
    let mut conflict = false;
    for right in data
        .rights
        .iter()
        .filter(|g| g.user_id == actor && g.scope == target)
    {
        match rules::authorize_approval(&context, right, data.source(right), actor, now) {
            Ok(done) => {
                let version = data
                    .grants
                    .iter()
                    .find(|g| g.id == done.grant_id)
                    .map(|g| g.version)
                    .ok_or_else(AuthError::unavailable)?;
                return Ok(Decision::Granted((done.grant_id, version)));
            }
            Err(rules::AccessError::ConflictOfInterest) => conflict = true,
            Err(_) => {}
        }
    }
    Ok(if conflict {
        Decision::Conflict
    } else {
        Decision::Denied
    })
}

impl AuthService {
    pub async fn access_context(&self, token: &str) -> Result<AccessResponse, AuthError> {
        self.limit("access-context", token, 120, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = access_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(AccessResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
        })
    }
    pub async fn access_execute(
        &self,
        token: &str,
        command: AccessCommand,
    ) -> Result<AccessResponse, AuthError> {
        self.access_execute_keyed(token, command, None).await
    }

    /// Com chave de operação, a mesma chave e entrada devolvem o resultado anterior
    /// depois de revalidar vínculo, papel, segundo fator e consulta à referência afetada.
    pub async fn access_execute_keyed(
        &self,
        token: &str,
        command: AccessCommand,
        operation_key: Option<Uuid>,
    ) -> Result<AccessResponse, AuthError> {
        self.limit("access-command", token, 120, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let admin = matches!(
            &command,
            AccessCommand::CreateScope { .. }
                | AccessCommand::Grant { .. }
                | AccessCommand::SetPolicy { .. }
        );
        let act = access_act(&command);
        let mut operation = protection::Operation::Untracked;
        if operation_key.is_some() {
            let context = command.context();
            let tenant = id(&context.organization_id)?;
            let selection = tx.org_selection(actor.session).await?;
            if selection.tenant_id != Some(tenant)
                || selection.generation != context.context_version
            {
                return Err(context_changed());
            }
            let (_, own) = authorize(&mut tx, &actor, tenant).await?;
            if admin {
                require_mfa(&actor)?;
                if own.role != "administrator" {
                    return Err(denied());
                }
            }
            if matches!(
                &command,
                AccessCommand::Delegate { .. }
                    | AccessCommand::RevokeGrant { .. }
                    | AccessCommand::Decide { .. }
            ) {
                require_mfa(&actor)?;
            }
            let hash = protection::request_hash(act, tenant, actor.id, &command)?;
            operation =
                protection::begin_operation(&mut tx, tenant, act, operation_key, actor.id, &hash)
                    .await?;
            if let protection::Operation::Replay(result) = &operation {
                let now = tx.now().await?;
                if own.valid_until.is_some_and(|end| end <= now) {
                    return Err(access_denied());
                }
                if own.role != "administrator" {
                    let data = Snapshot::load(&mut tx, tenant).await?;
                    if !replay_permitted(&data, actor.id, &command, result.scope_id, now) {
                        return Err(access_denied());
                    }
                }
                let state = access_state(&mut tx, &actor).await?;
                tx.commit().await?;
                return Ok(AccessResponse {
                    state,
                    csrf: self.csrf(token),
                    message: result.replay_text(),
                    replayed: true,
                });
            }
        }
        let (org, own) = scoped(&mut tx, &actor, command.context(), admin).await?;
        let tenant = org.tenant_id;
        let data = Snapshot::load(&mut tx, tenant).await?;
        let now = tx.now().await?;
        if own.valid_until.is_some_and(|end| end <= now) {
            return Err(access_denied());
        }
        let (draft, message, notice): (AuditDraft, &str, Option<(Uuid, &'static str)>) =
            match command {
                AccessCommand::CreateScope {
                    kind,
                    name: input,
                    parent_id,
                    ..
                } => {
                    if data.scopes.len() >= 500 {
                        return Err(invalid(
                            "O limite desta configuração é de 500 obras, contratos e orçamentos por empresa.",
                        ));
                    }
                    if kind == ScopeKind::Project {
                        return Err(invalid(
                            "Projetos são criados na página de projetos, junto com o cadastro do projeto.",
                        ));
                    }
                    let name = name(&input)?;
                    let parent = parent_id.as_deref().map(id).transpose()?;
                    if match kind {
                        ScopeKind::Work | ScopeKind::Project => parent.is_some(),
                        ScopeKind::Contract => parent.is_none_or(|p| {
                            !data.scopes.iter().any(|s| s.id == p && s.kind == "work")
                        }),
                        ScopeKind::Budget => parent.is_none_or(|p| {
                            !data
                                .scopes
                                .iter()
                                .any(|s| s.id == p && s.kind == "contract")
                        }),
                    } {
                        return Err(invalid(
                            "Vincule o contrato a uma obra, e o orçamento a um contrato desta empresa.",
                        ));
                    }
                    let new_id = Uuid::new_v4();
                    tx.access_create_scope(tenant, new_id, kind.as_str(), &name, parent, actor.id)
                        .await?;
                    (
                        AuditDraft::new("access_scope_created", "access_scope", Some(new_id))
                            .scope(Some(new_id))
                            .detail(&format!(
                                "kind:{};parent:{}",
                                kind.as_str(),
                                parent.map(|p| p.to_string()).unwrap_or_default()
                            )),
                        "Referência criada. Conceda os acessos necessários à equipe.",
                        None,
                    )
                }
                AccessCommand::Grant {
                    scope_id,
                    user_email,
                    role,
                    actions,
                    max_amount,
                    valid_from,
                    valid_until,
                    required,
                    ..
                } => {
                    if data.grants.len() >= 2000 {
                        return Err(invalid(
                            "O limite desta configuração é de 2000 vínculos por empresa.",
                        ));
                    }
                    validate_actions(&actions)?;
                    let scope_id = id(&scope_id)?;
                    let start = instant(&valid_from)?;
                    let end = valid_until.as_deref().map(instant).transpose()?;
                    if end.is_some_and(|e| e <= now) {
                        return Err(invalid("O término do acesso precisa estar no futuro."));
                    }
                    let member = recipient(&mut tx, tenant, &user_email, end).await?;
                    let new_id = Uuid::new_v4();
                    let grant = rules::AccessGrant {
                        id: new_id,
                        user_id: member.user_id,
                        scope: data.scope(scope_id)?,
                        role,
                        actions: actions.clone(),
                        max_amount,
                        valid_from: start,
                        valid_until: end,
                        revoked: false,
                        source_grant_id: None,
                    };
                    rules::validate_grant(&grant).map_err(rule_error)?;
                    if required
                        && (actions.iter().all(|a| *a == AccessAction::View)
                            || end.is_some()
                            || start > now
                            || member.valid_until.is_some()
                            || !matches!(
                                role,
                                AccessRole::Manager
                                    | AccessRole::TechnicalResponsible
                                    | AccessRole::Approver
                            ))
                    {
                        return Err(invalid(
                            "A responsabilidade obrigatória exige gestor, responsável técnico ou aprovador ativo, sem vencimento do acesso ou da participação na empresa.",
                        ));
                    }
                    let stored = StoredGrant {
                        id: new_id,
                        scope_id,
                        user_id: member.user_id,
                        email: member.email,
                        role: role.as_str().into(),
                        actions: actions.iter().map(|a| a.as_str().into()).collect(),
                        max_amount: max_amount.to_string(),
                        valid_from: start,
                        valid_until: end,
                        revoked_at: None,
                        source_grant_id: None,
                        substitution: false,
                        reason: String::new(),
                        version: 1,
                        member_effective: true,
                        member_valid_until: member.valid_until,
                        required,
                    };
                    tx.access_insert_grant(tenant, &stored, actor.id).await?;
                    (
                    AuditDraft::new("access_grant_created", "access_grant", Some(new_id))
                        .scope(Some(scope_id))
                        .detail(&format!(
                        "scope:{scope_id};person:{};role:{};limit:{max_amount};required:{required}",
                        member.user_id,
                        role.as_str()
                    )),
                    "Acesso concedido. A pessoa só poderá atuar nesta obra ou contrato, nos atos e limites definidos.",
                    Some((member.user_id, "access_granted")),
                )
                }
                AccessCommand::Delegate {
                    source_grant_id,
                    source_version,
                    user_email,
                    actions,
                    max_amount,
                    valid_from,
                    valid_until,
                    substitution,
                    reason: input_reason,
                    ..
                } => {
                    require_mfa(&actor)?;
                    if data.grants.len() >= 2000 {
                        return Err(invalid(
                            "O limite desta configuração é de 2000 vínculos por empresa.",
                        ));
                    }
                    let reason = input_reason.trim().to_owned();
                    if !(2..=200).contains(&reason.chars().count())
                        || reason.chars().any(char::is_control)
                    {
                        return Err(invalid(
                            "Informe o motivo da delegação ou substituição com 2 a 200 caracteres, sem quebras de linha.",
                        ));
                    }
                    let source_id = id(&source_grant_id)?;
                    let source = data
                        .grants
                        .iter()
                        .find(|g| g.id == source_id && g.user_id == actor.id)
                        .ok_or_else(access_denied)?;
                    if source.version != source_version {
                        return Err(stale());
                    }
                    validate_actions(&actions)?;
                    let start = instant(&valid_from)?;
                    let end = instant(&valid_until)?;
                    if end <= now {
                        return Err(invalid("O término da delegação precisa estar no futuro."));
                    }
                    let member = recipient(&mut tx, tenant, &user_email, Some(end)).await?;
                    let new_id = Uuid::new_v4();
                    let mut grant = data.right(source)?;
                    grant.id = new_id;
                    grant.user_id = member.user_id;
                    grant.actions = actions.clone();
                    grant.max_amount = max_amount;
                    grant.valid_from = start;
                    grant.valid_until = Some(end);
                    grant.source_grant_id = Some(source.id);
                    rules::validate_delegation(&grant, &data.right(source)?, now)
                        .map_err(rule_error)?;
                    let stored = StoredGrant {
                        id: new_id,
                        scope_id: source.scope_id,
                        user_id: member.user_id,
                        email: member.email,
                        role: source.role.clone(),
                        actions: actions.iter().map(|a| a.as_str().into()).collect(),
                        max_amount: max_amount.to_string(),
                        valid_from: start,
                        valid_until: Some(end),
                        revoked_at: None,
                        source_grant_id: Some(source.id),
                        substitution,
                        reason: reason.clone(),
                        version: 1,
                        member_effective: true,
                        member_valid_until: member.valid_until,
                        required: false,
                    };
                    tx.access_insert_grant(tenant, &stored, actor.id).await?;
                    (
                    AuditDraft::new("access_delegated", "access_grant", Some(new_id))
                        .scope(Some(source.scope_id)).reason(&reason)
                        .detail(&format!(
                        "source:{};person:{};limit:{max_amount};substitution:{substitution}",
                        source.id, member.user_id
                    )),
                    "Delegação registrada. Ela depende da validade do vínculo original e termina na data definida.",
                    Some((member.user_id, "access_delegated")),
                )
                }
                AccessCommand::RevokeGrant {
                    grant_id,
                    grant_version,
                    ..
                } => {
                    require_mfa(&actor)?;
                    let grant_id = id(&grant_id)?;
                    let grant = data
                        .grants
                        .iter()
                        .find(|g| g.id == grant_id)
                        .ok_or_else(access_denied)?;
                    let delegated_by_actor = grant.source_grant_id.is_some_and(|id| {
                        data.grants
                            .iter()
                            .any(|s| s.id == id && s.user_id == actor.id)
                    });
                    if own.role != "administrator" && !delegated_by_actor {
                        return Err(access_denied());
                    }
                    if grant.version != grant_version {
                        return Err(stale());
                    }
                    if tx
                        .access_removal_blocked(tenant, None, Some(grant_id))
                        .await?
                    {
                        return Err(responsibility_required());
                    }
                    if !tx
                        .access_revoke_grant(tenant, grant_id, grant_version)
                        .await?
                    {
                        return Err(stale());
                    }
                    (
                        AuditDraft::new("access_revoked", "access_grant", Some(grant_id))
                            .scope(Some(grant.scope_id))
                            .detail(&format!(
                                "scope:{};person:{};version:{grant_version}",
                                grant.scope_id, grant.user_id
                            )),
                        "Acesso encerrado. Delegações que dependem dele também deixam de autorizar operações.",
                        Some((grant.user_id, "access_revoked")),
                    )
                }
                AccessCommand::SetPolicy {
                    scope_id,
                    action,
                    threshold,
                    approvals_above_threshold,
                    segregate_proposer,
                    expected_version,
                    ..
                } => {
                    proposer_action(action)?;
                    let scope_id = id(&scope_id)?;
                    data.scope(scope_id)?;
                    rules::ApprovalRule {
                        threshold,
                        approvals_above_threshold,
                        segregate_proposer,
                    }
                    .validate()
                    .map_err(rule_error)?;
                    let previous = data
                        .policies
                        .iter()
                        .find(|p| p.scope_id == scope_id && p.action == action.as_str());
                    if previous.map(|p| p.version) != expected_version {
                        return Err(stale());
                    }
                    let version =
                        previous.map_or(Ok(1), |p| p.version.checked_add(1).ok_or_else(stale))?;
                    tx.access_put_policy(
                        tenant,
                        &StoredPolicy {
                            scope_id,
                            action: action.as_str().into(),
                            threshold: threshold.to_string(),
                            approvals_above_threshold: i16::from(approvals_above_threshold),
                            segregate_proposer,
                            version,
                        },
                    )
                    .await?;
                    let before = previous
                        .map(|p| {
                            format!(
                                "{}/{}/{}",
                                p.threshold, p.approvals_above_threshold, p.segregate_proposer
                            )
                        })
                        .unwrap_or_else(|| "none".into());
                    (
                    AuditDraft::new("access_policy_changed", "access_policy", Some(scope_id))
                        .scope(Some(scope_id))
                        .detail(&format!(
                        "act:{};version:{version};before:{before};after:{threshold}/{approvals_above_threshold}/{segregate_proposer}",
                        action.as_str()
                    )),
                    "Regra de aprovação salva. Pedidos pendentes que usavam outra versão precisam ser revisados antes da decisão.",
                    None,
                )
                }
                AccessCommand::Propose {
                    scope_id,
                    action,
                    title: input,
                    increase,
                    decrease,
                    conflicted_user_ids,
                    ..
                } => {
                    if data.requests.len() >= 1000 {
                        return Err(invalid(
                            "O limite desta etapa é de 1000 pedidos de decisão por empresa.",
                        ));
                    }
                    let scope_id = id(&scope_id)?;
                    let impact =
                        rules::MonetaryImpact::new(increase, decrease).map_err(rule_error)?;
                    if !data.permits(
                        actor.id,
                        scope_id,
                        proposer_action(action)?,
                        impact.authority_amount(),
                        now,
                    ) {
                        return Err(access_denied());
                    }
                    let policy = data.policy(scope_id, action)?;
                    let request = StoredRequest {
                        id: Uuid::new_v4(),
                        scope_id,
                        version: 1,
                        status: "pending".into(),
                        valid_approvals: 0,
                        proposer_id: actor.id,
                        proposer_email: actor.email.clone(),
                        title: title(&input)?,
                        action: action.as_str().into(),
                        increase: increase.to_string(),
                        decrease: decrease.to_string(),
                        policy_version: policy.version,
                        threshold: policy.threshold.clone(),
                        approvals_above_threshold: policy.approvals_above_threshold,
                        segregate_proposer: policy.segregate_proposer,
                        conflicted_users: conflicts(&data, &conflicted_user_ids, scope_id, now)?,
                    };
                    tx.access_save_request(tenant, &request, true).await?;
                    (
                    AuditDraft::new("authority_requested", "authority_request", Some(request.id))
                        .scope(Some(scope_id)).versions(None, 1)
                        .detail(&format!(
                        "scope:{scope_id};act:{};increase:{increase};decrease:{decrease};policy:{}",
                        action.as_str(),
                        policy.version
                    )),
                    "Pedido registrado para decisão. Esse registro não executa pagamento nem altera o contrato.",
                    None,
                )
                }
                AccessCommand::ReviseRequest {
                    request_id,
                    request_version,
                    title: input,
                    increase,
                    decrease,
                    conflicted_user_ids,
                    ..
                } => {
                    let request_id = id(&request_id)?;
                    let mut request = data
                        .requests
                        .iter()
                        .find(|r| r.id == request_id && r.proposer_id == actor.id)
                        .cloned()
                        .ok_or_else(access_denied)?;
                    if request.version != request_version || request.status != "pending" {
                        return Err(stale());
                    }
                    let action: AccessAction = parse(&request.action)?;
                    let impact =
                        rules::MonetaryImpact::new(increase, decrease).map_err(rule_error)?;
                    if !data.permits(
                        actor.id,
                        request.scope_id,
                        proposer_action(action)?,
                        impact.authority_amount(),
                        now,
                    ) {
                        return Err(access_denied());
                    }
                    let policy = data.policy(request.scope_id, action)?;
                    request.version = request.version.checked_add(1).ok_or_else(stale)?;
                    request.title = title(&input)?;
                    request.increase = increase.to_string();
                    request.decrease = decrease.to_string();
                    request.policy_version = policy.version;
                    request.threshold = policy.threshold.clone();
                    request.approvals_above_threshold = policy.approvals_above_threshold;
                    request.segregate_proposer = policy.segregate_proposer;
                    request.conflicted_users =
                        conflicts(&data, &conflicted_user_ids, request.scope_id, now)?;
                    tx.access_save_request(tenant, &request, false).await?;
                    (
                        AuditDraft::new("authority_revised", "authority_request", Some(request.id))
                            .scope(Some(request.scope_id))
                            .versions(Some(request.version - 1), request.version)
                            .detail(&format!(
                                "version:{};increase:{increase};decrease:{decrease};policy:{}",
                                request.version, policy.version
                            )),
                        "Nova versão registrada. As decisões anteriores permanecem no histórico e não aprovam esta versão.",
                        None,
                    )
                }
                AccessCommand::Decide {
                    request_id,
                    request_version,
                    grant_id,
                    grant_version,
                    approve,
                    ..
                } => {
                    require_mfa(&actor)?;
                    let request_id = id(&request_id)?;
                    let request = data
                        .requests
                        .iter()
                        .find(|r| r.id == request_id)
                        .ok_or_else(access_denied)?;
                    if !data.permits(actor.id, request.scope_id, AccessAction::View, zero(), now) {
                        return Err(access_denied());
                    }
                    if request.version != request_version || request.status != "pending" {
                        return Err(stale());
                    }
                    let policy = data.policy(request.scope_id, parse(&request.action)?)?;
                    if policy.version != request.policy_version {
                        return Err(AuthError::new(
                            AuthErrorKind::Conflict,
                            "policy_changed",
                            "A regra de aprovação mudou. O proponente precisa revisar o pedido antes de uma nova decisão.",
                        ));
                    }
                    let grant_id = id(&grant_id)?;
                    let grant = data
                        .grants
                        .iter()
                        .find(|g| g.id == grant_id && g.user_id == actor.id)
                        .ok_or_else(access_denied)?;
                    if grant.version != grant_version {
                        return Err(stale());
                    }
                    let right = data
                        .right_index
                        .get(&grant.id)
                        .and_then(|i| data.rights.get(*i))
                        .cloned()
                        .ok_or_else(access_denied)?;
                    let context = data.approval_context(request)?;
                    rules::authorize_approval(&context, &right, data.source(&right), actor.id, now)
                        .map_err(rule_error)?;
                    let approval = StoredApproval {
                        request_id,
                        request_version,
                        actor_id: actor.id,
                        email: actor.email.clone(),
                        grant_id,
                        grant_version,
                        approved: approve,
                        created_at: now,
                    };
                    if !tx.access_decide(tenant, &approval).await? {
                        return Err(AuthError::new(
                            AuthErrorKind::Conflict,
                            "already_decided",
                            "Sua decisão já foi registrada nesta versão. Atualize o pedido para conferir o resultado.",
                        ));
                    }
                    let mut records = data.records();
                    if approve {
                        records.push(rules::RecordedApproval {
                            proposal_id: request_id,
                            actor_id: actor.id,
                            grant_id,
                            version: request_version,
                        });
                    }
                    let quorum = rules::approval_quorum(&context, &records, &data.rights, now)
                        .map_err(rule_error)?;
                    let status = if !approve {
                        "rejected"
                    } else if quorum.approved {
                        "approved"
                    } else {
                        "pending"
                    };
                    tx.access_request_status(tenant, request_id, status, quorum.valid)
                        .await?;
                    (
                    AuditDraft::new("authority_decided", "authority_request", Some(request_id))
                        .scope(Some(request.scope_id))
                        .detail(&format!(
                        "version:{request_version};grant:{grant_id};grant_version:{grant_version};approve:{approve};status:{status};valid:{};required:{}",
                        quorum.valid, quorum.required
                    )),
                    if !approve {
                        "Pedido recusado. A decisão e a versão foram preservadas."
                    } else if quorum.approved {
                        "Alçada atendida para esta versão. A decisão não executa pagamento nem altera o contrato."
                    } else {
                        "Decisão registrada. Ainda falta outra aprovação independente e válida."
                    },
                    None,
                )
                }
            };
        let scope_id = draft.scope_id;
        let entity = (draft.entity_type, draft.entity_id);
        let sequence = finish(&mut tx, &actor, &org, draft).await?;
        if let Some((recipient, topic)) = notice {
            protection::notify(&mut tx, tenant, recipient, topic, sequence).await?;
        }
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &protection::OperationResult {
                message: message.into(),
                subject: entity.1.map(|v| v.to_string()),
                replay_message: None,
                scope_id: None,
            },
            scope_id,
            Some(entity.0),
            entity.1,
        )
        .await?;
        let state = access_state(&mut tx, &actor).await?;
        tx.commit().await?;
        Ok(AccessResponse {
            state,
            csrf: self.csrf(token),
            message: message.into(),
            replayed: false,
        })
    }
}

async fn access_state(tx: &mut AuthTransaction, actor: &Actor) -> Result<AccessState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = AccessState {
        current_user_id: actor.id.to_string(),
        organization: None,
        context_version: selection.generation,
        mfa_verified: actor.mfa,
        can_manage: false,
        scopes: vec![],
        members: vec![],
        grants: vec![],
        policies: vec![],
        requests: vec![],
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
    let (org, own) = authorize(tx, actor, tenant).await?;
    let data = Snapshot::load(tx, tenant).await?;
    let now = tx.now().await?;
    if own.valid_until.is_some_and(|end| end <= now) {
        return Ok(state);
    }
    state.organization = Some(summary(&org, &own)?);
    state.can_manage = own.role == "administrator" && actor.mfa;
    let readable: BTreeSet<Uuid> = data
        .scopes
        .iter()
        .filter(|s| data.permits(actor.id, s.id, AccessAction::View, zero(), now))
        .map(|s| s.id)
        .collect();
    for scope in &data.scopes {
        if state.can_manage || readable.contains(&scope.id) {
            state.scopes.push(ScopeView {
                id: scope.id.to_string(),
                kind: parse(&scope.kind)?,
                name: scope.name.clone(),
                parent_id: scope
                    .parent_id
                    .filter(|p| state.can_manage || readable.contains(p))
                    .map(|p| p.to_string()),
                version: scope.version,
            });
        }
    }
    let mut visible_users = BTreeSet::from([actor.id]);
    for (g, right) in data.grants.iter().zip(data.rights.iter()) {
        if !state.can_manage && !readable.contains(&g.scope_id) {
            continue;
        }
        let effective = rules::authorize(
            right,
            data.source(right),
            &rules::PermissionRequest {
                actor_id: g.user_id,
                scope: right.scope,
                action: AccessAction::View,
                amount: zero(),
                at: now,
            },
        )
        .is_ok();
        visible_users.insert(g.user_id);
        let source_owned = g.source_grant_id.is_some_and(|id| {
            data.grants
                .iter()
                .any(|s| s.id == id && s.user_id == actor.id)
        });
        state.grants.push(GrantView {
            id: g.id.to_string(),
            scope_id: g.scope_id.to_string(),
            user_id: g.user_id.to_string(),
            user_email: g.email.clone(),
            role: right.role,
            actions: right.actions.clone(),
            max_amount: right.max_amount,
            valid_from: g.valid_from.to_rfc3339(),
            valid_until: right.valid_until.map(|d| d.to_rfc3339()),
            effective,
            revoked: g.revoked_at.is_some(),
            source_grant_id: g.source_grant_id.map(|id| id.to_string()),
            substitution: g.substitution,
            reason: g.reason.clone(),
            required: g.required,
            version: g.version,
            can_delegate: actor.mfa
                && g.user_id == actor.id
                && effective
                && g.source_grant_id.is_none()
                && right.actions.iter().any(|a| *a != AccessAction::View),
            can_revoke: actor.mfa && g.revoked_at.is_none() && (state.can_manage || source_owned),
        });
    }
    for p in &data.policies {
        if state.can_manage || readable.contains(&p.scope_id) {
            state.policies.push(PolicyView {
                scope_id: p.scope_id.to_string(),
                action: parse(&p.action)?,
                threshold: money(&p.threshold)?,
                approvals_above_threshold: u8::try_from(p.approvals_above_threshold)
                    .map_err(|_| AuthError::unavailable())?,
                segregate_proposer: p.segregate_proposer,
                version: p.version,
            });
        }
    }
    let members = if state.can_manage {
        tx.org_members(tenant, "", 500, 0).await?
    } else {
        let mut members = vec![];
        for user in &visible_users {
            if let Some(m) = tx.org_member(tenant, *user).await? {
                members.push(m);
            }
        }
        members
    };
    for m in members {
        if m.effective {
            state.members.push(member_view(m)?);
        }
    }
    let records = data.records();
    for r in &data.requests {
        if !readable.contains(&r.scope_id) {
            continue;
        }
        let context = data.approval_context(r)?;
        let policy_changed = data.policy(r.scope_id, context.action)?.version != r.policy_version;
        let quorum =
            rules::approval_quorum(&context, &records, &data.rights, now).map_err(rule_error)?;
        let already_decided = data.approvals.iter().any(|a| {
            a.request_id == r.id && a.request_version == r.version && a.actor_id == actor.id
        });
        let mut allowed = vec![];
        let mut resolvers = BTreeSet::new();
        let mut reason = None;
        for (g, right) in data
            .grants
            .iter()
            .zip(data.rights.iter())
            .filter(|(_, right)| right.scope == context.scope)
        {
            match rules::authorize_approval(&context, right, data.source(right), right.user_id, now)
            {
                Ok(_) => {
                    resolvers.insert(g.email.clone());
                    if right.user_id == actor.id
                        && actor.mfa
                        && !already_decided
                        && !policy_changed
                        && r.status == "pending"
                    {
                        allowed.push(g.id.to_string());
                    }
                }
                Err(e)
                    if right.user_id == actor.id
                        && right.scope == context.scope
                        && right.actions.contains(&context.action) =>
                {
                    reason = Some(e);
                }
                _ => {}
            }
        }
        let denial = if !allowed.is_empty() || r.status != "pending" {
            None
        } else {
            let (code, message, next) = if policy_changed {
                (
                    "policy_changed",
                    "A regra de aprovação mudou.",
                    "O proponente precisa revisar este pedido.",
                )
            } else if already_decided {
                (
                    "already_decided",
                    "Sua decisão já consta nesta versão.",
                    "Aguarde outra pessoa autorizada ou confira o resultado.",
                )
            } else if !actor.mfa {
                (
                    "mfa_required",
                    "A decisão exige confirmação em duas etapas.",
                    "Ative a proteção na página de acesso e entre novamente.",
                )
            } else if reason == Some(rules::AccessError::ConflictOfInterest) {
                (
                    "conflict_of_interest",
                    "Você ou o titular da delegação está impedido de decidir este pedido.",
                    "Solicite a decisão de outra pessoa sem o conflito identificado.",
                )
            } else {
                (
                    "access_denied",
                    "Seu vínculo não autoriza esta decisão ou não tem limite suficiente.",
                    "Peça a um responsável listado para decidir ou ao administrador para conferir os acessos.",
                )
            };
            Some(AccessExplanation {
                code: code.into(),
                message: message.into(),
                next_step: next.into(),
                resolvers: resolvers.into_iter().collect(),
            })
        };
        let approvals = data
            .approvals
            .iter()
            .filter(|a| a.request_id == r.id)
            .map(|a| ApprovalView {
                user_email: a.email.clone(),
                approved: a.approved,
                decided_at: a.created_at.to_rfc3339(),
                request_version: a.request_version,
            })
            .collect();
        state.requests.push(RequestView {
            id: r.id.to_string(),
            scope_id: r.scope_id.to_string(),
            title: r.title.clone(),
            action: context.action,
            proposer_id: r.proposer_id.to_string(),
            proposer_email: r.proposer_email.clone(),
            conflicted_user_ids: r.conflicted_users.iter().map(|id| id.to_string()).collect(),
            increase: context.impact.increase(),
            decrease: context.impact.decrease(),
            authority_amount: context.impact.authority_amount(),
            contains_increase: context.impact.is_increase(),
            status: r.status.clone(),
            version: r.version,
            policy_version: r.policy_version,
            policy_changed,
            required_approvals: quorum.required,
            valid_approvals: if r.status == "pending" {
                quorum.valid
            } else {
                u8::try_from(r.valid_approvals).map_err(|_| AuthError::unavailable())?
            },
            approvals,
            allowed_grant_ids: allowed,
            can_revise: r.status == "pending"
                && r.proposer_id == actor.id
                && data.permits(
                    actor.id,
                    r.scope_id,
                    proposer_action(context.action)?,
                    context.impact.authority_amount(),
                    now,
                ),
            denial,
        });
    }
    Ok(state)
}

/// Alçada de quem age na aprovação de uma revisão de orçamento (issue 21; decisão 0019).
pub(super) enum Authority {
    /// Vínculo usado, sua versão e o titular da alçada.
    Granted((Uuid, i64)),
    /// Impedido pela segregação ou por conflito declarado.
    Conflict,
    /// Tem o ato, mas a alçada não cobre o total.
    Limit,
    Denied,
}

/// Situação da aprovação: o que vale da pessoa e quantas aprovações independentes valem
/// agora, sem e com a dela.
pub(super) struct BudgetApproval {
    pub mine: Authority,
    pub required: u8,
    pub valid: u8,
    pub valid_with_mine: u8,
}

/// Mesma regra da aprovação de pedidos (permissões e alçadas): vínculo vigente no
/// orçamento com Aprovar orçamento, alçada para o total, impedimento de quem alterou ou
/// finalizou a revisão e de quem está ligado a essas pessoas por delegação quando a regra
/// exige segregação, e aprovações de titulares independentes. Assinaturas anteriores
/// contam só se o vínculo ainda vale.
#[allow(clippy::too_many_arguments)]
pub(super) async fn budget_approval(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    subject: (Uuid, i64),
    proposer: Uuid,
    involved: Vec<Uuid>,
    amount: Money,
    rule: rules::ApprovalRule,
    signatures: &[(Uuid, Uuid)],
    now: DateTime<Utc>,
) -> Result<BudgetApproval, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let Ok(target) = data.scope(scope) else {
        return Ok(BudgetApproval {
            mine: Authority::Denied,
            required: 1,
            valid: 0,
            valid_with_mine: 0,
        });
    };
    let conflicted = if rule.segregate_proposer {
        data.delegation_peers(
            scope,
            involved,
            &[
                AccessAction::EditBudget,
                AccessAction::ReviewBudget,
                AccessAction::ApproveBudget,
            ],
        )
    } else {
        vec![]
    };
    let context = rules::ApprovalContext {
        proposal_id: subject.0,
        scope: target,
        action: AccessAction::ApproveBudget,
        version: subject.1,
        proposer_id: proposer,
        impact: rules::MonetaryImpact::new(amount, zero()).map_err(rule_error)?,
        rule,
        conflicted_users: conflicted,
    };
    let mut mine = Authority::Denied;
    for right in data
        .rights
        .iter()
        .filter(|g| g.user_id == actor && g.scope == target)
    {
        match rules::authorize_approval(&context, right, data.source(right), actor, now) {
            Ok(done) => {
                let version = data
                    .grants
                    .iter()
                    .find(|g| g.id == done.grant_id)
                    .map(|g| g.version)
                    .ok_or_else(AuthError::unavailable)?;
                mine = Authority::Granted((done.grant_id, version));
                break;
            }
            Err(rules::AccessError::ConflictOfInterest) => mine = Authority::Conflict,
            Err(rules::AccessError::ValueLimit) if !matches!(mine, Authority::Conflict) => {
                mine = Authority::Limit
            }
            Err(_) => {}
        }
    }
    let recorded = |extra: Option<(Uuid, Uuid)>| -> Vec<rules::RecordedApproval> {
        signatures
            .iter()
            .copied()
            .chain(extra)
            .map(|(actor_id, grant_id)| rules::RecordedApproval {
                proposal_id: subject.0,
                actor_id,
                grant_id,
                version: subject.1,
            })
            .collect()
    };
    let before =
        rules::approval_quorum(&context, &recorded(None), &data.rights, now).map_err(rule_error)?;
    let with = match &mine {
        Authority::Granted((grant, _)) => {
            rules::approval_quorum(
                &context,
                &recorded(Some((actor, *grant))),
                &data.rights,
                now,
            )
            .map_err(rule_error)?
            .valid
        }
        _ => before.valid,
    };
    Ok(BudgetApproval {
        mine,
        required: before.required,
        valid: before.valid,
        valid_with_mine: with,
    })
}

/// Alçada para aprovar a escolha de fornecedor (issue 22; decisão 0020): vínculo vigente
/// no orçamento com Aprovar escolha de fornecedor, alçada para o total equalizado e
/// impedimento de quem propôs, de quem responde por fornecedor e de quem está ligado a
/// essas pessoas por delegação nos atos da cotação. Uma aprovação.
#[allow(clippy::too_many_arguments)]
pub(super) async fn selection_authority(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    subject: (Uuid, i64),
    proposer: Uuid,
    involved: Vec<Uuid>,
    amount: Money,
    now: DateTime<Utc>,
) -> Result<Authority, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let Ok(target) = data.scope(scope) else {
        return Ok(Authority::Denied);
    };
    let conflicted = data.delegation_peers(
        scope,
        involved,
        &[
            AccessAction::ManageQuotation,
            AccessAction::ApproveSupplierSelection,
        ],
    );
    let context = rules::ApprovalContext {
        proposal_id: subject.0,
        scope: target,
        action: AccessAction::ApproveSupplierSelection,
        version: subject.1,
        proposer_id: proposer,
        impact: rules::MonetaryImpact::new(amount, zero()).map_err(rule_error)?,
        rule: rules::ApprovalRule {
            threshold: zero(),
            approvals_above_threshold: 1,
            segregate_proposer: true,
        },
        conflicted_users: conflicted,
    };
    let mut mine = Authority::Denied;
    for right in data
        .rights
        .iter()
        .filter(|g| g.user_id == actor && g.scope == target)
    {
        match rules::authorize_approval(&context, right, data.source(right), actor, now) {
            Ok(done) => {
                let version = data
                    .grants
                    .iter()
                    .find(|g| g.id == done.grant_id)
                    .map(|g| g.version)
                    .ok_or_else(AuthError::unavailable)?;
                return Ok(Authority::Granted((done.grant_id, version)));
            }
            Err(rules::AccessError::ConflictOfInterest) => mine = Authority::Conflict,
            Err(rules::AccessError::ValueLimit) if !matches!(mine, Authority::Conflict) => {
                mine = Authority::Limit
            }
            Err(_) => {}
        }
    }
    Ok(mine)
}

/// Alçada para formalizar o contrato (issue 23; decisão 0021): vínculo vigente no contrato
/// com Formalizar contrato, alçada para o valor informado e impedimento de quem editou,
/// gere, enviou, propôs ou aprovou a escolha de fornecedor ligada, e de quem está ligado a
/// essas pessoas por delegação nos atos do contrato. Uma formalização.
#[allow(clippy::too_many_arguments)]
pub(super) async fn formalize_authority(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    subject: (Uuid, i64),
    proposer: Uuid,
    involved: Vec<Uuid>,
    amount: Money,
    now: DateTime<Utc>,
) -> Result<Authority, AuthError> {
    contract_authority(
        tx,
        tenant,
        actor,
        scope,
        subject,
        proposer,
        involved,
        amount,
        now,
        AccessAction::FormalizeContract,
    )
    .await
}

/// Issue 26 (decisão 0024): aprovação de versão do cronograma contratual por quem tem
/// Aprovar alteração no contrato, com a mesma segregação da formalização: quem editou a
/// versão, os gestores do contrato e quem está ligado a essas pessoas por delegação não
/// aprovam. O cronograma não muda o valor do contrato; a alçada é conferida sobre zero.
#[allow(clippy::too_many_arguments)]
pub(super) async fn schedule_authority(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    subject: (Uuid, i64),
    proposer: Uuid,
    involved: Vec<Uuid>,
    now: DateTime<Utc>,
) -> Result<Authority, AuthError> {
    contract_authority(
        tx,
        tenant,
        actor,
        scope,
        subject,
        proposer,
        involved,
        zero(),
        now,
        AccessAction::ApproveChange,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn contract_authority(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    scope: Uuid,
    subject: (Uuid, i64),
    proposer: Uuid,
    involved: Vec<Uuid>,
    amount: Money,
    now: DateTime<Utc>,
    action: AccessAction,
) -> Result<Authority, AuthError> {
    let data = Snapshot::load(tx, tenant).await?;
    let Ok(target) = data.scope(scope) else {
        return Ok(Authority::Denied);
    };
    let impeded = involved.contains(&actor);
    let mut conflicted = data.delegation_peers(
        scope,
        involved.clone(),
        &[AccessAction::ManageContract, action],
    );
    conflicted.extend(involved);
    let context = rules::ApprovalContext {
        proposal_id: subject.0,
        scope: target,
        action,
        version: subject.1,
        proposer_id: proposer,
        impact: rules::MonetaryImpact::new(amount, zero()).map_err(rule_error)?,
        rule: rules::ApprovalRule {
            threshold: zero(),
            approvals_above_threshold: 1,
            segregate_proposer: true,
        },
        conflicted_users: conflicted,
    };
    let mut mine = if impeded {
        Authority::Conflict
    } else {
        Authority::Denied
    };
    for right in data
        .rights
        .iter()
        .filter(|g| g.user_id == actor && g.scope == target)
    {
        match rules::authorize_approval(&context, right, data.source(right), actor, now) {
            Ok(done) if !impeded => {
                let version = data
                    .grants
                    .iter()
                    .find(|g| g.id == done.grant_id)
                    .map(|g| g.version)
                    .ok_or_else(AuthError::unavailable)?;
                return Ok(Authority::Granted((done.grant_id, version)));
            }
            Ok(_) | Err(rules::AccessError::ConflictOfInterest) => mine = Authority::Conflict,
            Err(rules::AccessError::ValueLimit) if !matches!(mine, Authority::Conflict) => {
                mine = Authority::Limit
            }
            Err(_) => {}
        }
    }
    Ok(mine)
}

#[cfg(test)]
mod expiry_tests {
    use super::*;

    #[test]
    fn membership_expiry_remains_binding_after_the_database_snapshot() {
        let tenant = Uuid::new_v4();
        let scope_id = Uuid::new_v4();
        let user = Uuid::new_v4();
        let end = instant("2026-11-14T12:00:00Z").unwrap();
        let data = Snapshot {
            tenant,
            scopes: vec![StoredScope {
                id: scope_id,
                kind: "contract".into(),
                name: "Contrato fictício".into(),
                parent_id: Some(Uuid::new_v4()),
                version: 1,
            }],
            grants: vec![],
            rights: vec![],
            right_index: BTreeMap::new(),
            policies: vec![],
            requests: vec![],
            approvals: vec![],
        };
        // The SELECT ran just before membership expiry; the final authorization
        // uses the later database clock, not this previously computed boolean.
        let raw = StoredGrant {
            id: Uuid::new_v4(),
            scope_id,
            user_id: user,
            email: "fiscal@example.test".into(),
            role: "approver".into(),
            actions: vec!["view".into(), "approve_change".into()],
            max_amount: "100.00".into(),
            valid_from: end - Duration::days(1),
            valid_until: Some(end + Duration::days(10)),
            revoked_at: None,
            source_grant_id: None,
            substitution: false,
            reason: String::new(),
            version: 1,
            member_effective: true,
            member_valid_until: Some(end),
            required: false,
        };
        let grant = data.right(&raw).unwrap();
        let mut request = rules::PermissionRequest {
            actor_id: user,
            scope: grant.scope,
            action: AccessAction::ApproveChange,
            amount: "100.00".parse().unwrap(),
            at: end - Duration::microseconds(1),
        };
        assert!(rules::authorize(&grant, None, &request).is_ok());
        request.at = end;
        assert_eq!(
            rules::authorize(&grant, None, &request),
            Err(rules::AccessError::NotEffective)
        );
        // A delegated vote is equally dependent on the source person's expiry.
        let mut delegated = grant.clone();
        delegated.id = Uuid::new_v4();
        delegated.user_id = Uuid::new_v4();
        delegated.valid_until = Some(end);
        delegated.source_grant_id = Some(grant.id);
        request.actor_id = delegated.user_id;
        assert_eq!(
            rules::authorize(&delegated, Some(&grant), &request),
            Err(rules::AccessError::NotEffective)
        );
    }
}
