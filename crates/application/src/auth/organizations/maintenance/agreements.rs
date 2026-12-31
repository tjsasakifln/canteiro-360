//! #51. Lotes, base de preços e saldos do acordo.
use super::*;
use crate::auth::organizations::contract_closure::contract_choices;
use canteiro_contracts::reliability::ReliabilityScope;
use canteiro_persistence::{
    commercial::CommercialKind,
    maintenance::{LoadWrite, LotWrite},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct StoredLot {
    terms_version: i64,
    #[serde(flatten)]
    view: LotView,
}

fn may_manage(a: &RecordAccess, contract: Uuid, now: OffsetDateTime) -> bool {
    a.actor.mfa
        && a.permits(contract, AccessAction::View, now)
        && a.permits(contract, AccessAction::EditContractRecord, now)
}

/// Bases cujo cadastro a pessoa também pode consultar.
async fn catalogs(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    now: OffsetDateTime,
) -> Result<Vec<CatalogChoice>, AuthError> {
    let scopes = a
        .snapshot
        .scopes
        .iter()
        .filter(|s| a.permits(s.id, AccessAction::View, now))
        .map(|s| s.id)
        .collect::<Vec<_>>();
    tx.catalog_headers(a.tenant, &scopes)
        .await?
        .into_iter()
        .map(|h| {
            let competence = civil(h.competence)?;
            Ok(CatalogChoice {
                label: format!(
                    "{} · {} · {} · edição {}",
                    h.source_title, h.locality, h.tax_regime, h.edition
                ),
                catalog: h.catalog_id,
                edition: h.edition,
                competence,
            })
        })
        .collect()
}

impl AuthService {
    pub async fn agreement_execute(
        &self,
        token: &str,
        command: AgreementCommand,
    ) -> Result<MaintenanceReceipt, AuthError> {
        self.limit("maintenance-agreement", token, 30, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("maintenance-agreement-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let contract = command.contract.as_uuid();
        if !may_manage(&a, contract, tx.now().await?) {
            return Err(record_denied());
        }
        tx.maintenance_lock(a.tenant, contract).await?;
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
        let lots = read_all::<StoredLot>(tx.maintenance_lots(a.tenant, contract).await?)?;
        let find = |id: EntityId, expected: i64| {
            let lot = lots
                .iter()
                .find(|l| l.view.id == id)
                .ok_or_else(record_denied)?;
            if lot.view.version == expected {
                Ok(lot)
            } else {
                Err(record_conflict())
            }
        };
        let (id, note) = match &command.change {
            AgreementChange::SaveLot {
                lot,
                expected_version,
                terms,
            } => {
                terms.validate().map_err(failure)?;
                let current = lot.map(|id| find(id, *expected_version)).transpose()?;
                let version = current.map_or(1, |l| l.view.version + 1);
                let terms_version = current
                    .filter(|l| l.view.terms.same_prices(terms))
                    .map_or(version, |l| l.terms_version);
                let id = lot.map_or_else(Uuid::new_v4, |id| id.as_uuid());
                write_lot(
                    &mut tx,
                    contract,
                    id,
                    (version, terms_version),
                    current.map_or(LotState::Preparing, |l| l.view.state),
                    terms,
                    &op,
                )
                .await?;
                (
                    id,
                    format!("Lote {} com limite de {}.", terms.name.trim(), terms.limit),
                )
            }
            AgreementChange::Activate {
                lot,
                expected_version,
            } => {
                let current = find(*lot, *expected_version)?;
                if current.view.state == LotState::Active {
                    return Err(record_conflict());
                }
                write_lot(
                    &mut tx,
                    contract,
                    lot.as_uuid(),
                    (current.view.version + 1, current.terms_version),
                    LotState::Active,
                    &current.view.terms,
                    &op,
                )
                .await?;
                (
                    lot.as_uuid(),
                    format!(
                        "Lote {} liberado para pedidos. BDI e desconto fixados.",
                        current.view.terms.name
                    ),
                )
            }
            AgreementChange::Load {
                lot,
                expected_version,
                catalog,
                edition,
                quantities,
            } => {
                let current = find(*lot, *expected_version)?;
                let by_quantity = current.view.terms.regime == LotRegime::Quantity;
                if by_quantity {
                    validate_quantities(quantities, 5_000).map_err(failure)?;
                } else if !quantities.is_empty() {
                    return Err(invalid(
                        "Este lote usa limite por valor. A base entra sem quantidade contratada.",
                    ));
                }
                let now = tx.now().await?;
                if !catalogs(&mut tx, &a, now)
                    .await?
                    .iter()
                    .any(|c| c.catalog == *catalog && c.edition == *edition)
                {
                    return Err(record_denied());
                }
                let codes = quantities
                    .iter()
                    .map(|q| q.code.clone())
                    .collect::<Vec<_>>();
                let values = quantities
                    .iter()
                    .map(|q| q.quantity.to_string())
                    .collect::<Vec<_>>();
                let loaded = tx
                    .maintenance_load_insert(
                        &LoadWrite {
                            lot: lot.as_uuid(),
                            sequence: current.view.loads.first().map_or(1, |l| l.sequence + 1),
                            lot_version: current.view.version,
                            terms_version: current.terms_version,
                            catalog,
                            edition: *edition,
                            codes: &codes,
                            quantities: &values,
                        },
                        &op,
                    )
                    .await?;
                if loaded == 0 || (by_quantity && loaded != codes.len() as u64) {
                    return Err(invalid(
                        "Há código que não existe nesta edição da base. Confira a lista de serviços.",
                    ));
                }
                (
                    lot.as_uuid(),
                    format!(
                        "{loaded} serviços da edição {edition} acrescentados à base do lote. Ordens existentes não mudaram."
                    ),
                )
            }
        };
        self.locked(&mut tx, token).await?;
        if !may_manage(&a, contract, tx.now().await?) {
            return Err(record_denied());
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "acordo_manutencao",
            Some(contract),
            &note,
        )
        .await?;
        tx.commit().await?;
        Ok(MaintenanceReceipt {
            id: entity(id)?,
            repeated: false,
        })
    }

    pub async fn agreement_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        selected: Option<EntityId>,
    ) -> Result<AgreementPage, AuthError> {
        self.limit("maintenance-agreement-page", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = AgreementPage {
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
        if let Some(id) = selected {
            let label = page
                .contracts
                .iter()
                .find(|c| c.0 == id)
                .map(|c| c.1.clone())
                .ok_or_else(record_denied)?;
            page.detail = Some(detail(&mut tx, &a, id, label).await?);
        }
        tx.commit().await?;
        Ok(page)
    }
}

async fn write_lot(
    tx: &mut AuthTransaction,
    contract: Uuid,
    lot: Uuid,
    (version, terms_version): (i64, i64),
    state: LotState,
    terms: &LotTerms,
    op: &MaintenanceOperation<'_>,
) -> Result<(), AuthError> {
    tx.maintenance_lot_insert(
        &LotWrite {
            contract,
            lot,
            version,
            state: state.key(),
            name: terms.name.trim(),
            supplier: terms.supplier.as_uuid(),
            regime: terms.regime.key(),
            limit: &terms.limit.to_string(),
            bdi: &terms.bdi.to_string(),
            discount: &terms.discount.to_string(),
            terms_version,
        },
        op,
    )
    .await?;
    Ok(())
}

async fn detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    label: String,
) -> Result<AgreementDetail, AuthError> {
    let contract = id.as_uuid();
    let now = tx.now().await?;
    // O saldo do acordo é informação de quem gere ou acompanha o contrato.
    if !may_manage(a, contract, now) && !super::super::finance::may_read(a, contract, now) {
        return Err(record_denied());
    }
    let value = tx
        .contract_current_value(a.tenant, contract)
        .await?
        .ok_or_else(|| invalid("Formalize o contrato antes de criar lotes de manutenção."))?;
    let row = tx
        .commercial_current(
            a.tenant,
            CommercialKind::Contract,
            contract,
            contract,
            false,
        )
        .await?
        .ok_or_else(record_denied)?;
    let valid_until = tx
        .contract_valid_until(a.tenant, contract, row.version)
        .await?
        .ok_or_else(AuthError::unavailable)?;
    let mut lots = read_all::<LotView>(tx.maintenance_lots(a.tenant, contract).await?)?;
    for lot in &mut lots {
        lot.prices = read_all(
            tx.maintenance_prices(a.tenant, lot.id.as_uuid(), None)
                .await?,
        )?;
    }
    let manage = may_manage(a, contract, now);
    Ok(AgreementDetail {
        contract: id,
        label,
        value: stored_money(&value)?,
        valid_until: civil(valid_until)?,
        closed_on: tx
            .contract_closed_on(a.tenant, contract)
            .await?
            .map(civil)
            .transpose()?,
        lots,
        suppliers: if manage {
            tx.party_names(a.tenant)
                .await?
                .into_iter()
                .map(|(id, name)| Ok((entity(id)?, name)))
                .collect::<Result<_, AuthError>>()?
        } else {
            vec![]
        },
        catalogs: if manage {
            catalogs(tx, a, now).await?
        } else {
            vec![]
        },
        may_manage: manage,
    })
}
