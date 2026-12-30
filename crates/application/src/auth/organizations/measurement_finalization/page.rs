use super::*;

impl AuthService {
    pub async fn measurement_final_page(
        &self,
        token: &str,
        query: FinalizationQuery,
    ) -> Result<FinalizationPage, AuthError> {
        self.limit("measurement-final-page", token, 120, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let mut page = FinalizationPage {
            context: None,
            organization: String::new(),
            csrf: self.csrf(token),
            detail: None,
        };
        if let Some(a) = a {
            if let Some(target) = query.target() {
                let now = tx.now().await?;
                scope(&a, target, now)?;
                let k = parts(&a, target, query.version.unwrap_or(EntityVersion::INITIAL));
                let row = if query.version.is_some() {
                    tx.measurement_version(k.tenant, k.contract, k.work, k.measurement, k.version)
                        .await?
                        .ok_or_else(record_denied)?
                } else {
                    current(&mut tx, k).await?
                };
                page.detail = Some(page_detail(&mut tx, &a, target, row, now).await?);
                self.locked(&mut tx, token).await?;
                scope(&a, target, tx.now().await?)?;
            }
            page.context = Some(a.context);
            page.organization = a.organization_name;
        }
        tx.commit().await?;
        Ok(page)
    }
}

async fn page_detail(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    target: ReviewTarget,
    row: StoredMeasurementVersion,
    now: OffsetDateTime,
) -> Result<FinalizationDetail, AuthError> {
    let version = version(row.version)?;
    let k = parts(a, target, version);
    let mut detail = FinalizationDetail {
        target,
        version,
        sequence: row.sequence,
        current: row.is_current,
        financial: row.kind == "financial",
        consolidated: None,
        may_preview: false,
        approval_options: vec![],
        decisions: vec![],
        valid_approvals: 0,
        required_approvals: None,
        decision: FinancialDecision::Pending,
        release: ReleaseStatus::NotReleased,
        release_id: None,
        can_reopen: false,
        impediment: None,
    };
    if !detail.financial {
        detail.impediment =
            Some("Sem avanço não passa pelo cálculo definitivo e não gera cobrança.".into());
    } else if row.state == "definitive" {
        tx.measurement_chain_lock(k.tenant, k.contract, k.work)
            .await?;
        let (_, snapshot) = saved_snapshot(tx, k).await?;
        let journal = decisions(tx, k).await?;
        let (decision, release, release_id) = outcome(tx, k, &snapshot, &journal).await?;
        detail.decision = decision;
        detail.release = release;
        detail.release_id = release_id;
        detail.can_reopen = row.is_current
            && can_reopen(a, target, now)
            && tx.measurement_final_can_reopen(k).await?;
        let ctx = authority_context(&snapshot)?;
        let versions = grant_versions(tx, k.tenant).await?;
        let grants = a.snapshot.commercial_rights();
        let approvals = records(&snapshot, &journal, &versions, a, now);
        let q = quorum(&ctx, &approvals, grants, now)?;
        detail.required_approvals = Some(q.required);
        detail.valid_approvals = usize::from(if decision == FinancialDecision::Pending {
            q.valid
        } else {
            journal
                .iter()
                .find(|r| r.outcome != "pending")
                .and_then(|r| u8::try_from(r.valid_approvals).ok())
                .unwrap_or(0)
        });
        if row.is_current && decision == FinancialDecision::Pending {
            match authority(tx,k.tenant,k.work).await{
                Ok(rule) if rule==snapshot.authority=>{
                    if a.actor.mfa && !journal.iter().any(|r| r.actor_id==a.actor.id){
                        for g in grants.iter().filter(|g|g.user_id==a.actor.id){
                            if let Some(grant_version)=versions.get(&g.id)
                                && eligible_grant(&ctx,grants,a.actor.id,now,g.id).is_ok()
                            {
                                detail.approval_options.push(FinalizationGrantChoice{
                                    id:entity(g.id)?,version:*grant_version,label:if g.source_grant_id.is_some(){
                                        format!("Delegação vigente, limite R$ {}",g.max_amount)
                                    }else{
                                        format!("Concessão direta, limite R$ {}",g.max_amount)
                                    }
                                });
                            }
                        }
                    }
                }
                _=>detail.impediment=Some("A regra de aprovação mudou. Reabra a última medição, se ainda elegível, e confira a nova versão.".into()),
            }
        }
        detail.decisions = journal
            .into_iter()
            .map(|entry| {
                Ok(FinalizationDecisionEvent {
                    actor: actor(entry.actor_id)?,
                    approved: entry.approved,
                    reason: entry.reason,
                    recorded_at: entry.recorded_at.to_rfc3339(),
                })
            })
            .collect::<Result<_, AuthError>>()?;
        detail.consolidated = Some(snapshot);
    } else if row.state == "draft" && row.is_current {
        if can_prepare(a, target, now) {
            tx.measurement_chain_lock(k.tenant, k.contract, k.work)
                .await?;
            match prepare(tx, a, target, &row, version, now).await {
                Ok(_) => detail.may_preview = true,
                Err(error)
                    if matches!(
                        error.kind(),
                        AuthErrorKind::InvalidInput | AuthErrorKind::Conflict
                    ) =>
                {
                    detail.impediment = Some(error.message().to_owned());
                }
                Err(error) => return Err(error),
            }
        } else {
            detail.impediment=Some("O cálculo definitivo exige a permissão de conferência desta obra e verificação em duas etapas.".into());
        }
    } else {
        detail.impediment = Some(
            "Esta edição foi preservada no histórico. Abra a versão atual para praticar outro ato."
                .into(),
        );
    }
    Ok(detail)
}
