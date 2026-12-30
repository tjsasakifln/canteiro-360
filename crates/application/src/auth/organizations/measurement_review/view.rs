use super::*;

impl AuthService {
    pub async fn measurement_review_context(
        &self,
        token: &str,
        expected_context: Option<&ReliabilityScope>,
        target: Option<ReviewTarget>,
        selected_version: Option<EntityVersion>,
    ) -> Result<ReviewPage, AuthError> {
        self.limit("measurement-review-view", token, 120, 60)
            .await?;
        let (mut tx, access) = self.record_access(token, expected_context).await?;
        let mut page = ReviewPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            detail: None,
        };
        let Some(a) = access else {
            if target.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization = a.organization_name.clone();
        let Some(target) = target else {
            tx.commit().await?;
            return Ok(page);
        };
        let now = tx.now().await?;
        let s = key(&a, target, 1).scope;
        if !can_view(&a, s, now) {
            return Err(record_denied());
        }
        // O mesmo bloqueio da capa impede que leitura da versão e indicação
        // de possibilidade de edição sejam montadas a partir de duas capas.
        tx.measurement_chain_lock(s.tenant, s.contract, s.work)
            .await?;
        let current = tx
            .measurement_current(s.tenant, s.contract, s.work, target.measurement.as_uuid())
            .await?
            .ok_or_else(record_denied)?;
        let current_version = current.version;
        let row = if let Some(v) = selected_version.filter(|v| v.get() != current_version) {
            tx.measurement_version(
                s.tenant,
                s.contract,
                s.work,
                target.measurement.as_uuid(),
                v.get(),
            )
            .await?
            .ok_or_else(record_denied)?
        } else {
            current
        };
        let k = key(&a, target, row.version);
        let (first, last) = dates(&row)?;
        let day = today(now)?;
        let contract = evidence::instrument(&mut tx, s, row.contract_version).await?;
        let items = items(&row)?;
        let (state, history, last_commission) = replay(
            tx.measurement_review_history(k).await?,
            &items,
            (first, last),
        )?;
        let historical = row.version != current_version
            || row.state != "draft"
            || state.status != ReviewStatus::Open;
        let commission = if historical {
            if let Some(v) = last_commission {
                tx.measurement_commission(s, Some(v)).await?
            } else {
                None
            }
        } else {
            tx.measurement_commission(s, None).await?
        }
        .map(commission_projection)
        .transpose()?;
        let commission_version = commission.as_ref().map(|c| c.version);
        let summary = state.summary(&items, first, last, commission_version);
        let may_configure = can_configure(&a, s, now) && !historical;
        let works = tx.work_diary_works(s.tenant, &[s.work]).await?;
        let work_name = works
            .into_iter()
            .find(|(id, _)| *id == s.work)
            .map(|(_, name)| name)
            .ok_or_else(record_denied)?;
        let mut accounts = Vec::new();
        let (responsibilities, documents) = if may_configure {
            for member in tx
                .org_members(s.tenant, "", 240, 0)
                .await?
                .into_iter()
                .filter(|m| m.effective)
            {
                let id = member.user_id;
                if a.snapshot
                    .permits(id, s.work, AccessAction::View, zero(), now)
                    && a.snapshot
                        .permits(id, s.contract, AccessAction::View, zero(), now)
                {
                    accounts.push(ReviewChoice {
                        id: id.to_string(),
                        label: member.email,
                    });
                }
            }
            (
                evidence::responsibility_choices(&mut tx, s, day).await?,
                tx.measurement_review_documents(s)
                    .await?
                    .into_iter()
                    .map(evidence::verified_document)
                    .collect::<Result<Vec<_>, _>>()?,
            )
        } else {
            (vec![], vec![])
        };
        let mut effective = false;
        let mut reviewer = false;
        if !historical && let Some(c) = &commission {
            reviewer = c.value.reviewer(actor_id(a.actor.id)?);
            if reviewer && can_evaluate(&a, s, now) {
                effective =
                    evidence::check_commission(&mut tx, s, &contract, &c.value, (first, last, day))
                        .await
                        .is_ok();
            } else {
                effective = c.value.covers(first, last, day);
            }
        }
        let can_review =
            !historical && !items.is_empty() && reviewer && effective && can_evaluate(&a, s, now);
        let photos = if can_review {
            let groups = items
                .iter()
                .map(|i| i.group.as_str())
                .collect::<BTreeSet<_>>();
            tx.measurement_review_photos(s, row.starts_on, row.ends_on)
                .await?
                .into_iter()
                .map(evidence::photo)
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|p| {
                    groups.contains(p.group.as_str())
                        && !state
                            .photos
                            .iter()
                            .any(|saved| saved.reference == p.reference)
                })
                .collect()
        } else {
            vec![]
        };
        page.detail = Some(ReviewDetail {
            target,
            measurement_version: version(row.version)?,
            sequence: row.sequence,
            work_name,
            starts_on: first,
            ends_on: last,
            direct_execution: evidence::direct(&contract),
            needs_consultant: evidence::contract_needs_consultant(&contract)
                || commission
                    .as_ref()
                    .is_some_and(|c| c.value.requires_consultant),
            commission,
            commission_effective: effective,
            review_version: history.last().map(|h| h.version),
            state,
            summary,
            items,
            has_calculation: row.calculation.is_some(),
            photos,
            documents,
            responsibilities,
            accounts,
            history,
            historical,
            can_configure: may_configure,
            can_review,
            can_validate: can_review && can_validate(&a, s, now) && row.actor_id != a.actor.id,
            can_approve_exception: !historical && can_approve_exception(&a, s, now),
        });
        self.locked(&mut tx, token).await?;
        if !can_view(&a, s, tx.now().await?) {
            return Err(record_denied());
        }
        tx.commit().await?;
        Ok(page)
    }
}
