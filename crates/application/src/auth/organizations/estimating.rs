//! Preços, composições e orçamento pertencem a escopo orçamentário explícito.
use super::{
    projects::{
        RecordAccess, operation_id, reason, record_conflict, record_denied, repeated_conflict,
    },
    *,
};
use canteiro_contracts::{access::AccessAction, estimating::*, reliability::ReliabilityScope};
use canteiro_domain::{
    budget_csv::{compare, export_csv, preview_import},
    budgets::{BudgetRevision, BudgetState},
    catalogs::{CatalogEdition, CatalogItem, CatalogLibrary, CostCategory, CostSource},
    compositions::{ComponentSource, Composition, CompositionBook},
};
use canteiro_persistence::{
    budgets::{BudgetWrite, StoredBudgetVersion},
    catalogs::{NewCatalogEdition, NewCatalogLine, StoredCatalogHeader},
    compositions::{CompositionWrite, StoredCompositionVersion},
};
use std::collections::BTreeSet;

mod budgets;
mod catalogs;
mod compositions;
mod workflow;

fn require_budget(
    access: &RecordAccess,
    scope: Uuid,
    action: AccessAction,
    now: OffsetDateTime,
) -> Result<(), AuthError> {
    if !access
        .snapshot
        .scopes
        .iter()
        .any(|s| s.id == scope && s.kind == "budget")
    {
        return Err(record_denied());
    }
    access.require(scope, action, now)
}
fn budget_view(row: StoredBudgetVersion) -> Result<BudgetRecord, AuthError> {
    let snapshot: BudgetRevision =
        serde_json::from_str(&row.payload).map_err(|_| AuthError::unavailable())?;
    let state = match snapshot.status {
        BudgetState::Draft => "draft",
        BudgetState::Review => "review",
        BudgetState::Finalized => "finalized",
        BudgetState::Approved => "approved",
    };
    if snapshot.budget_id != row.scope_id.to_string()
        || i64::from(snapshot.revision) != row.version
        || state != row.state
    {
        return Err(AuthError::unavailable());
    }
    snapshot.validate().map_err(|_| AuthError::unavailable())?;
    let origin = if matches!(
        row.action.as_str(),
        "duplicate" | "refresh" | "index" | "create_variation"
    ) {
        let value: serde_json::Value =
            serde_json::from_str(&row.evidence).map_err(|_| AuthError::unavailable())?;
        Some(BudgetRevisionOrigin {
            revision: serde_json::from_value(value["source_revision"].clone())
                .map_err(|_| AuthError::unavailable())?,
            documents: serde_json::from_value(value["source_documents"].clone())
                .map_err(|_| AuthError::unavailable())?,
            catalogs: if value.get("catalog_sources").is_some() {
                serde_json::from_value(value["catalog_sources"].clone())
                    .map_err(|_| AuthError::unavailable())?
            } else {
                Vec::new()
            },
        })
    } else {
        None
    };
    Ok(BudgetRecord {
        scope_id: row.scope_id.to_string(),
        version: row.version,
        snapshot,
        operation_key: row.operation_key.to_string(),
        actor_id: row.actor_id.to_string(),
        reason: row.reason,
        recorded_at: row.created_at.to_rfc3339(),
        workflow_action: row.action,
        origin,
    })
}
/// A identidade da revisão persistida não pode divergir do conteúdo JSON.
fn composition_payload(code: &str, payload: &str) -> Result<Composition, AuthError> {
    let composition: Composition =
        serde_json::from_str(payload).map_err(|_| AuthError::unavailable())?;
    if composition.code != code {
        return Err(AuthError::unavailable());
    }
    composition
        .validate()
        .map_err(|_| AuthError::unavailable())?;
    Ok(composition)
}
fn composition_view(row: StoredCompositionVersion) -> Result<CompositionRecord, AuthError> {
    let composition = composition_payload(&row.code, &row.payload)?;
    Ok(CompositionRecord {
        scope_id: row.scope_id.to_string(),
        code: row.code,
        version: row.version,
        composition,
        actor_id: row.actor_id.to_string(),
        reason: row.reason,
        recorded_at: row.recorded_at.to_rfc3339(),
    })
}
fn catalog_header(row: StoredCatalogHeader) -> CatalogHeader {
    CatalogHeader {
        scope_id: row.scope_id.to_string(),
        catalog_id: row.catalog_id,
        edition: row.edition as u32,
        published_on: row.published_on.to_string(),
        source: CostSource {
            title: row.source_title,
            organization: row.source_organization,
            license: row.license,
            locality: row.locality,
            tax_regime: row.tax_regime,
            competence: format!(
                "{:04}-{:02}",
                row.competence.year(),
                row.competence.month() as u8
            ),
        },
    }
}
impl AuthService {
    pub async fn estimating_context(&self, token: &str) -> Result<EstimatingContext, AuthError> {
        self.limit("estimating-context", token, 60, 60).await?;
        let (mut tx, access) = self.record_access(token, None).await?;
        let mut out = EstimatingContext {
            csrf: self.csrf(token),
            context: None,
            organization_name: String::new(),
            scopes: vec![],
            catalogs: vec![],
            budgets: vec![],
            compositions: vec![],
        };
        if let Some(a) = access {
            let now = tx.now().await?;
            out.scopes = a
                .snapshot
                .scopes
                .iter()
                .filter(|scope| {
                    scope.kind == "budget" && a.permits(scope.id, AccessAction::View, now)
                })
                .map(|scope| EstimatingScope {
                    id: scope.id.to_string(),
                    name: scope.name.clone(),
                    can_edit: a.permits(scope.id, AccessAction::EditBudget, now),
                    can_review: a.permits(scope.id, AccessAction::ReviewBudget, now),
                    can_approve: a.permits(scope.id, AccessAction::ApproveBudget, now),
                })
                .collect();
            let scopes = out
                .scopes
                .iter()
                .map(|scope| id(&scope.id))
                .collect::<Result<Vec<_>, _>>()?;
            out.catalogs = tx
                .catalog_headers(a.tenant, &scopes)
                .await?
                .into_iter()
                .map(catalog_header)
                .collect();
            out.budgets = tx
                .budget_list(a.tenant, &scopes)
                .await?
                .into_iter()
                .map(budget_view)
                .collect::<Result<_, _>>()?;
            out.compositions = tx
                .composition_list(a.tenant, &scopes)
                .await?
                .into_iter()
                .map(composition_view)
                .collect::<Result<_, _>>()?;
            self.locked(&mut tx, token).await?;
            let final_now = tx.now().await?;
            if a.member_until.is_some_and(|until| until <= final_now)
                || scopes
                    .iter()
                    .any(|scope| !a.permits(*scope, AccessAction::View, final_now))
            {
                return Err(record_denied());
            }
            out.context = Some(a.context);
            out.organization_name = a.organization_name;
        }
        tx.commit().await?;
        Ok(out)
    }
    /// Consulta pontual do cronograma vigente, sem carregar os demais orçamentos,
    /// catálogos ou composições da empresa.
    pub async fn estimating_budget_schedule(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope_text: &str,
        version: i64,
    ) -> Result<Option<BudgetRecord>, AuthError> {
        self.limit("estimating-budget-schedule", token, 60, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, None).await?;
        let scope = id(scope_text)?;
        let Some(a) = access.filter(|access| &access.context == context) else {
            return Ok(None);
        };
        if version <= 0 || require_budget(&a, scope, AccessAction::View, tx.now().await?).is_err() {
            return Ok(None);
        }
        let record = tx
            .budget_list(a.tenant, &[scope])
            .await?
            .into_iter()
            .next()
            .map(budget_view)
            .transpose()?
            .filter(|record| record.version == version && record.snapshot.schedule.is_some());
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::View)
            .await?;
        tx.commit().await?;
        Ok(record)
    }

    pub async fn estimating_budget_history(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope_text: &str,
    ) -> Result<Vec<BudgetRecord>, AuthError> {
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(scope_text)?;
        require_budget(&a, scope, AccessAction::View, tx.now().await?)?;
        let rows = tx.budget_history(a.tenant, scope).await?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::View)
            .await?;
        let result = rows
            .into_iter()
            .map(budget_view)
            .collect::<Result<_, _>>()?;
        tx.commit().await?;
        Ok(result)
    }
}

#[cfg(test)]
mod persisted_payload_tests {
    use super::*;
    use canteiro_domain::{compositions::CostMode, units::MeasureUnit};

    #[test]
    fn persisted_budget_state_and_structure_must_match_its_payload() {
        let scope = Uuid::nil();
        let mut snapshot = BudgetRevision {
            budget_id: scope.to_string(),
            revision: 1,
            status: BudgetState::Draft,
            responsible_id: "00000000000000000000000000000001".parse().unwrap(),
            variations: vec![canteiro_domain::budgets::BudgetVariation {
                id: "v1".into(),
                work_id: "00000000000000000000000000000002".parse().unwrap(),
                scope: "Obra".into(),
            }],
            lines: vec![],
            schedule: None,
        };
        let mut row = StoredBudgetVersion {
            scope_id: scope,
            version: 1,
            payload: serde_json::to_string(&snapshot).unwrap(),
            state: "draft".into(),
            actor_id: Uuid::nil(),
            operation_key: Uuid::nil(),
            fingerprint: vec![],
            reason: "Teste".into(),
            action: "save".into(),
            evidence: "{}".into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
        };
        assert!(budget_view(row.clone()).is_ok());
        row.state = "review".into();
        assert!(budget_view(row.clone()).is_err());
        row.state = "draft".into();
        snapshot.variations.clear();
        row.payload = serde_json::to_string(&snapshot).unwrap();
        assert!(budget_view(row).is_err());
    }

    #[test]
    fn persisted_composition_identity_must_match_its_payload() {
        let composition = Composition {
            code: "A".into(),
            description: "Composição de teste".into(),
            unit: MeasureUnit::SquareMetre,
            cost_mode: CostMode::Informed {
                cost: "100".parse().unwrap(),
                reason: "Custo de teste".into(),
            },
            lines: vec![],
            incidences: vec![],
            bdi: "0".parse().unwrap(),
            discount: "0".parse().unwrap(),
        };
        let payload = serde_json::to_string(&composition).unwrap();
        assert_eq!(composition_payload("A", &payload).unwrap(), composition);
        assert!(composition_payload("B", &payload).is_err());
        assert!(composition_payload("A", "{}").is_err());
        let mut invalid = composition;
        invalid.description.clear();
        let payload = serde_json::to_string(&invalid).unwrap();
        assert!(composition_payload("A", &payload).is_err());
    }
}
