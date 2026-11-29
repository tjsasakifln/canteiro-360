use super::*;

impl AuthService {
    pub async fn measurement_final_preview(
        &self,
        token: &str,
        request: FinalizationPreviewRequest,
    ) -> Result<FinalizationPreview, AuthError> {
        self.limit("measurement-final-preview", token, 60, 60)
            .await?;
        let why = reason(&request.reason)?;
        let (mut tx, a) = self.record_access(token, Some(&request.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        scope(&a, request.target, now)?;
        require_mfa(&a.actor)?;
        if !can_prepare(&a, request.target, now) {
            return Err(record_denied());
        }
        let k = parts(&a, request.target, request.expected_version);
        tx.measurement_chain_lock(k.tenant, k.contract, k.work)
            .await?;
        let row = current(&mut tx, k).await?;
        let prepared = prepare(
            &mut tx,
            &a,
            request.target,
            &row,
            request.expected_version,
            now,
        )
        .await?;
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        scope(&a, request.target, now)?;
        if !can_prepare(&a, request.target, now) {
            return Err(record_denied());
        }
        let result = FinalizationPreview {
            confirmation: proof(&prepared, why)?,
            totals: prepared.totals,
            header: prepared.header,
            review_version: prepared.review_version,
            commission_version: prepared.commission_version,
            adjustment: prepared.adjustment,
        };
        tx.commit().await?;
        Ok(result)
    }

    pub async fn measurement_final_execute(
        &self,
        token: &str,
        command: FinalizationCommand,
    ) -> Result<FinalizationReceipt, AuthError> {
        self.limit("measurement-final-act", token, 60, 60).await?;
        let op = operation_id(&command.operation_key)?;
        let why = reason(&command.reason)?;
        let fingerprint = crypto::hash("measurement-final-act-v1", &encode(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        let k = parts(&a, command.target, command.expected_version);
        require_execution_access(&a, &command, tx.now().await?)?;
        tx.measurement_chain_lock(k.tenant, k.contract, k.work)
            .await?;
        if let Some(old) = tx.measurement_final_operation(k.tenant, op).await? {
            if (old.contract_id, old.work_id, old.measurement_id)
                != (k.contract, k.work, k.measurement)
                || old.fingerprint != fingerprint
            {
                return Err(repeated_conflict());
            }
            let mut receipt: FinalizationReceipt = decode(&old.result)?;
            if receipt.finalization.as_uuid() != old.finalization_id {
                return Err(AuthError::unavailable());
            }
            self.locked(&mut tx, token).await?;
            let now = tx.now().await?;
            require_execution_access(&a, &command, now)?;
            if let FinalizationChange::Decide {
                grant,
                grant_version,
                ..
            } = command.change
            {
                let (_, f) = saved_snapshot(
                    &mut tx,
                    FinalizationKey {
                        version: old.definitive_version,
                        ..k
                    },
                )
                .await?;
                let versions = grant_versions(&mut tx, k.tenant).await?;
                if versions.get(&grant.as_uuid()) != Some(&grant_version) {
                    return Err(record_denied());
                }
                eligible_grant(
                    &authority_context(&f)?,
                    a.snapshot.commercial_rights(),
                    a.actor.id,
                    now,
                    grant.as_uuid(),
                )?;
            }
            receipt.repeated = true;
            tx.commit().await?;
            return Ok(receipt);
        }
        let row = current(&mut tx, k).await?;
        if row.version != k.version {
            return Err(record_conflict());
        }
        let now = tx.now().await?;
        let (receipt, effect_key, audit) = match command.change.clone() {
            FinalizationChange::Consolidate { confirmation } => {
                let mut snapshot = prepare(
                    &mut tx,
                    &a,
                    command.target,
                    &row,
                    command.expected_version,
                    now,
                )
                .await?;
                if confirmation.len() != 43 || proof(&snapshot, why)? != confirmation {
                    return Err(invalid(
                        "A conferência, a base ou a regra de aprovação mudou. Gere uma nova prévia antes de confirmar.",
                    ));
                }
                self.locked(&mut tx, token).await?;
                let write_time = tx.now().await?;
                require_execution_access(&a, &command, write_time)?;
                if today(now)? != today(write_time)? {
                    return Err(record_conflict());
                }
                snapshot.id = entity(Uuid::new_v4())?;
                snapshot.recorded_at = write_time.to_rfc3339();
                let result = encode(&snapshot)?;
                if result.len() > 15_000_000 {
                    return Err(invalid(
                        "A memória desta medição é longa demais. Confira o período e reduza a quantidade de linhas ou evidências por medição.",
                    ));
                }
                if !tx
                    .measurement_append(&MeasurementVersionWrite::definitive(&row, a.actor.id, why))
                    .await?
                {
                    return Err(record_conflict());
                }
                let revised = FinalizationKey {
                    version: snapshot.definitive_version.get(),
                    ..k
                };
                tx.measurement_final_save(FinalSnapshotWrite {
                    key: revised,
                    id: snapshot.id.as_uuid(),
                    actor: a.actor.id,
                    source_version: snapshot.source_version.get(),
                    review_version: snapshot.review_version.get(),
                    commission_version: snapshot.commission_version.get(),
                    policy_version: snapshot.authority.version,
                    purpose: snapshot.header.purpose.as_str(),
                    base_amount: &snapshot.totals.base.to_string(),
                    total_amount: &snapshot.totals.period.to_string(),
                    payload: &result,
                    recorded_at: write_time,
                })
                .await?;
                let release = ReleaseStatus::for_measurement(
                    snapshot.header.purpose,
                    FinancialDecision::Pending,
                );
                (
                    FinalizationReceipt {
                        version: snapshot.definitive_version,
                        finalization: snapshot.id,
                        decision: FinancialDecision::Pending,
                        release,
                        reopened: false,
                        repeated: false,
                    },
                    revised,
                    "measurement_consolidated",
                )
            }
            FinalizationChange::Decide {
                finalization,
                grant,
                grant_version,
                approve,
            } => {
                if row.state != "definitive" {
                    return Err(record_conflict());
                }
                let (_, snapshot) = saved_snapshot(&mut tx, k).await?;
                if snapshot.id != finalization {
                    return Err(record_conflict());
                }
                let previous = decisions(&mut tx, k).await?;
                if decided(&previous) != FinancialDecision::Pending
                    || previous.iter().any(|d| d.actor_id == a.actor.id)
                {
                    return Err(invalid(
                        "Já há uma decisão registrada. Atualize a página para ver a situação desta revisão.",
                    ));
                }
                if authority(&mut tx, k.tenant, k.work).await? != snapshot.authority {
                    return Err(invalid(
                        "A regra de aprovação mudou. Peça a reabertura controlada e confira a nova versão antes de decidir.",
                    ));
                }
                let ctx = authority_context(&snapshot)?;
                let grants = a.snapshot.commercial_rights();
                let versions = grant_versions(&mut tx, k.tenant).await?;
                if versions.get(&grant.as_uuid()) != Some(&grant_version) {
                    return Err(record_conflict());
                }
                self.locked(&mut tx, token).await?;
                let at = tx.now().await?;
                require_execution_access(&a, &command, at)?;
                eligible_grant(&ctx, grants, a.actor.id, at, grant.as_uuid())?;
                let mut approvals = records(&snapshot, &previous, &versions, &a, at);
                if approve {
                    approvals.push(RecordedApproval {
                        proposal_id: finalization.as_uuid(),
                        actor_id: a.actor.id,
                        grant_id: grant.as_uuid(),
                        version: k.version,
                    });
                }
                let q = quorum(&ctx, &approvals, grants, at)?;
                let decision = if !approve {
                    FinancialDecision::Rejected
                } else if q.approved {
                    FinancialDecision::Approved
                } else {
                    FinancialDecision::Pending
                };
                let write = FinalDecisionWrite {
                    key: k,
                    id: Uuid::new_v4(),
                    finalization: finalization.as_uuid(),
                    actor: a.actor.id,
                    grant: grant.as_uuid(),
                    grant_version,
                    approved: approve,
                    outcome: decision_fields(decision),
                    valid_approvals: q.valid,
                    reason: why,
                };
                if !tx.measurement_final_save_decision(&write).await? {
                    return Err(record_conflict());
                }
                let release = ReleaseStatus::for_measurement(snapshot.header.purpose, decision);
                if release == ReleaseStatus::Released {
                    tx.measurement_final_insert_release(
                        &write,
                        Uuid::new_v4(),
                        &snapshot.totals.period.to_string(),
                    )
                    .await?;
                }
                (
                    FinalizationReceipt {
                        version: command.expected_version,
                        finalization,
                        decision,
                        release,
                        reopened: false,
                        repeated: false,
                    },
                    k,
                    "measurement_financial_decision",
                )
            }
            FinalizationChange::Reopen { finalization } => {
                if row.state != "definitive" {
                    return Err(record_conflict());
                }
                let (_, snapshot) = saved_snapshot(&mut tx, k).await?;
                if snapshot.id != finalization {
                    return Err(record_conflict());
                }
                if !tx.measurement_final_can_reopen(k).await? {
                    return Err(invalid(
                        "Somente a última medição, sem sucessora ou parcela liberada, pode voltar à conferência. Solicite uma correção vinculada.",
                    ));
                }
                self.locked(&mut tx, token).await?;
                require_execution_access(&a, &command, tx.now().await?)?;
                if !tx
                    .measurement_append(&MeasurementVersionWrite::reopen(&row, a.actor.id, why))
                    .await?
                {
                    return Err(record_conflict());
                }
                (
                    FinalizationReceipt {
                        version: command
                            .expected_version
                            .next()
                            .map_err(|_| record_conflict())?,
                        finalization,
                        decision: FinancialDecision::Pending,
                        release: ReleaseStatus::NotReleased,
                        reopened: true,
                        repeated: false,
                    },
                    k,
                    "measurement_reopened",
                )
            }
        };
        if !tx
            .measurement_final_save_operation(FinalOperationWrite {
                key: effect_key,
                finalization: receipt.finalization.as_uuid(),
                actor: a.actor.id,
                operation: op,
                fingerprint: &fingerprint,
                result: &encode(&receipt)?,
            })
            .await?
        {
            return Err(repeated_conflict());
        }
        tx.org_audit(
            k.tenant,
            a.actor.id,
            audit,
            Some(k.measurement),
            &format!(
                "Versão {} registrada com situação {}. Nenhum pagamento foi realizado.",
                receipt.version,
                receipt.release.label()
            ),
        )
        .await?;
        self.locked(&mut tx, token).await?;
        require_execution_access(&a, &command, tx.now().await?)?;
        tx.commit().await?;
        Ok(receipt)
    }
}
