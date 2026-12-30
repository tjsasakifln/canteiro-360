use super::*;
use canteiro_persistence::work_quality::StoredQualityVersion;

struct QualityProjection<'a> {
    access: &'a RecordAccess,
    scope: WorkQualityScope,
    now: OffsetDateTime,
}

impl QualityProjection<'_> {
    async fn staff_row(
        &self,
        tx: &mut AuthTransaction,
        row: StoredQualityVersion,
        current: bool,
    ) -> Result<QualityView, AuthError> {
        let a = self.access;
        let s = self.scope;
        let now = self.now;
        let mut revision = decoded(&row.payload)?;
        let can_view_project = revision
            .draft
            .project
            .is_none_or(|p| a.permits(p.id.as_uuid(), AccessAction::View, now));
        if !can_view_project {
            revision.draft.project = None;
        }
        let responsible = tx
            .org_member(s.tenant, revision.draft.responsible.as_uuid())
            .await?;
        let d = tx
            .quality_dispatch(
                WorkQualityKey {
                    scope: s,
                    occurrence: row.occurrence_id,
                },
                row.version,
                None,
            )
            .await?;
        let dispatch = if let Some(d) = d {
            Some(QualityDispatchView {
                recipient_email: d.recipient_email,
                snapshot_hash: d.snapshot_hash,
                report_hash: d.report_hash,
                queued_at: d.queued_at.to_rfc3339(),
                answer: d.answer,
                delivery: tx
                    .quality_delivery_history(s.tenant, d.id)
                    .await?
                    .into_iter()
                    .map(|event| QualityDeliveryEvent {
                        attempt: event.attempt,
                        event: event.event,
                        at: event.recorded_at.to_rfc3339(),
                        provider_receipt: event.provider_receipt,
                    })
                    .collect(),
            })
        } else {
            None
        };
        let can_record = can_record(&a.snapshot, a.actor.id, s, now);
        let can_send = can_send(&a.snapshot, a.actor.id, s, now);
        let is_open = current && revision.acceptance.is_none();
        let nonconformity = revision.draft.kind == QualityKind::Nonconformity;
        let me = ActorId::try_from(a.actor.id).map_err(|_| AuthError::unavailable())?;
        Ok(QualityView::Staff(Box::new(QualityStaffView {
            id: EntityId::try_from(row.occurrence_id).map_err(|_| AuthError::unavailable())?,
            version: stored_version(row.version)?,
            actor: ActorId::try_from(row.actor_id).map_err(|_| AuthError::unavailable())?,
            recorded_at: row.recorded_at.to_rfc3339(),
            reason: row.reason,
            responsible_name: responsible
                .map_or_else(|| "Responsável indisponível".to_owned(), |m| m.email),
            can_edit: is_open && can_view_project && (can_record || can_send),
            can_correct: is_open && nonconformity && can_record && revision.draft.responsible == me,
            can_accept: is_open
                && nonconformity
                && a.actor.mfa
                && can_accept(a, s, now)
                && me != revision.originator
                && me != revision.author
                && me != revision.draft.responsible
                && revision.correction.is_some(),
            can_dispatch: is_open
                && can_send
                && dispatch.is_none()
                && revision.can_dispatch().is_ok(),
            revision,
            dispatch,
        })))
    }

    async fn supplier_row(
        &self,
        tx: &mut AuthTransaction,
        row: StoredQualityVersion,
    ) -> Result<QualityView, AuthError> {
        let a = self.access;
        let s = self.scope;
        let state = decoded(&row.payload)?;
        let d = tx
            .quality_dispatch(
                WorkQualityKey {
                    scope: s,
                    occurrence: row.occurrence_id,
                },
                row.version,
                Some(a.actor.id),
            )
            .await?
            .ok_or_else(record_denied)?;
        if state.draft.kind != QualityKind::Warning
            || !d.recipient_email.eq_ignore_ascii_case(&a.actor.email)
        {
            return Err(record_denied());
        }
        Ok(QualityView::Recipient(Box::new(QualityRecipientView {
            id: EntityId::try_from(row.occurrence_id).map_err(|_| AuthError::unavailable())?,
            version: stored_version(row.version)?,
            title: state.draft.title,
            facts: state.draft.facts,
            occurred_on: state.draft.occurred_on,
            due_on: state.draft.due_on,
            attachments: state.draft.attachments,
            can_reply: d.answer.is_none()
                && supplier_permitted(a, s, AccessAction::RecordExecution, self.now),
            answer: d.answer,
        })))
    }
}

impl AuthService {
    pub async fn work_quality_context(
        &self,
        token: &str,
        work: Option<EntityId>,
        contract: Option<EntityId>,
        occurrence: Option<EntityId>,
        version: Option<EntityVersion>,
    ) -> Result<QualityContext, AuthError> {
        self.limit("work-quality-context", token, 90, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let mut out = QualityContext {
            context: None,
            csrf: self.csrf(token),
            organization_name: String::new(),
            works: vec![],
            contracts: vec![],
            people: vec![],
            recipients: vec![],
            services: vec![],
            documents: vec![],
            can_create: false,
            staff: false,
            rows: vec![],
        };
        let Some(a) = a else {
            tx.commit().await?;
            return Ok(out);
        };
        let now = tx.now().await?;
        // A lista não revela o nome de uma obra a um fornecedor sem concessão nela.
        for scope in a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "work" && a.permits(s.id, AccessAction::View, now))
        {
            if matches_role(
                &a.snapshot,
                a.actor.id,
                scope.id,
                STAFF,
                AccessAction::View,
                now,
            ) || matches_role(
                &a.snapshot,
                a.actor.id,
                scope.id,
                SUPPLIER,
                AccessAction::View,
                now,
            ) || a.snapshot.commercial_rights().iter().any(|g| {
                g.user_id == a.actor.id
                    && g.role == AccessRole::Manager
                    && g.scope.kind == canteiro_domain::access::ScopeKind::Contract
            }) {
                out.works.push(QualityChoice {
                    id: scope.id.to_string(),
                    name: scope.name.clone(),
                });
            }
        }
        if let Some(work) = work {
            let work_id = work.as_uuid();
            a.require(work_id, AccessAction::View, now)?;
            if !out.works.iter().any(|w| w.id == work_id.to_string()) {
                return Err(record_denied());
            }
            let candidate = tx.quality_work_contracts(a.tenant, work_id, None).await?;
            let private = if matches_role(
                &a.snapshot,
                a.actor.id,
                work_id,
                SUPPLIER,
                AccessAction::View,
                now,
            ) {
                tx.quality_work_contracts(a.tenant, work_id, Some(a.actor.id))
                    .await?
            } else {
                vec![]
            };
            for c in candidate {
                let scope = WorkQualityScope {
                    tenant: a.tenant,
                    work: work_id,
                    contract: c,
                };
                let staff = can_staff(&a, scope, now);
                if !staff && !private.contains(&c) {
                    continue;
                }
                // Fornecedor vê o identificador do contrato do próprio envio, sem nomes reservados.
                let Some(metadata) = a
                    .snapshot
                    .scopes
                    .iter()
                    .find(|v| v.id == c && v.kind == "contract")
                else {
                    continue;
                };
                out.contracts.push(QualityChoice {
                    id: c.to_string(),
                    name: if staff {
                        metadata.name.clone()
                    } else {
                        "Contrato da advertência".into()
                    },
                });
            }
            if let Some(contract) = contract {
                if !out.contracts.iter().any(|v| v.id == contract.to_string()) {
                    return Err(record_denied());
                }
                let s = WorkQualityScope {
                    tenant: a.tenant,
                    work: work_id,
                    contract: contract.as_uuid(),
                };
                let stored = started_contract(&mut tx, s).await?;
                let staff = can_staff(&a, s, now);
                out.staff = staff;
                let recipient = (!staff).then_some(a.actor.id);
                if !staff
                    && (!supplier_permitted(&a, s, AccessAction::View, now)
                        || !valid_recipient(
                            &mut tx,
                            &a.snapshot,
                            s,
                            &stored,
                            a.actor.id,
                            &a.actor.email,
                        )
                        .await?)
                {
                    return Err(record_denied());
                }
                if staff {
                    let sender = can_send(&a.snapshot, a.actor.id, s, now);
                    out.can_create = sender || can_record(&a.snapshot, a.actor.id, s, now);
                    let active: BTreeSet<_> = a
                        .snapshot
                        .commercial_rights()
                        .iter()
                        .filter(|g| g.scope.id == s.work && RECORDERS.contains(&g.role))
                        .map(|g| g.user_id)
                        .collect();
                    for actor in active {
                        if can_record(&a.snapshot, actor, s, now)
                            && let Some(m) = tx
                                .org_member(s.tenant, actor)
                                .await?
                                .filter(|m| m.effective)
                        {
                            out.people.push(QualityChoice {
                                id: actor.to_string(),
                                name: m.email,
                            });
                        }
                    }
                    if let Some(work) = stored.works().get(&work) {
                        out.services = work
                            .services()
                            .iter()
                            .map(|svc| QualityChoice {
                                id: svc.budget_line_id.clone(),
                                name: format!("{} · {}", svc.item, svc.description),
                            })
                            .collect();
                    }
                    if out.can_create {
                        out.documents = tx
                            .document_metadata(s.tenant, s.work, None)
                            .await?
                            .into_iter()
                            .filter(|doc| doc.category != "field_photo")
                            .map(|doc| QualityChoice {
                                id: format!("{} {}", doc.document_id, doc.version),
                                name: format!("{} · versão {}", doc.file_name, doc.version),
                            })
                            .collect();
                    }
                    if sender {
                        for email in contractor_contacts(&mut tx, s, &stored).await? {
                            if let Some(m) = tx.org_active_member_by_email(s.tenant, &email).await?
                                && m.user_id != a.actor.id
                                && valid_recipient(
                                    &mut tx,
                                    &a.snapshot,
                                    s,
                                    &stored,
                                    m.user_id,
                                    &m.email,
                                )
                                .await?
                            {
                                out.recipients.push(QualityChoice {
                                    id: m.user_id.to_string(),
                                    name: m.email,
                                });
                            }
                        }
                    }
                }
                let projection = QualityProjection {
                    access: &a,
                    scope: s,
                    now,
                };
                let entries = tx
                    .quality_versions(
                        s,
                        recipient,
                        occurrence.map(EntityId::as_uuid),
                        version.map(EntityVersion::get),
                    )
                    .await?;
                for (position, row) in entries.into_iter().enumerate() {
                    let current = if version.is_some() {
                        tx.quality_current(WorkQualityKey {
                            scope: s,
                            occurrence: row.occurrence_id,
                        })
                        .await?
                        .is_some_and(|v| v.version == row.version)
                    } else {
                        occurrence.is_none() || position == 0
                    };
                    out.rows.push(if staff {
                        projection.staff_row(&mut tx, row, current).await?
                    } else {
                        projection.supplier_row(&mut tx, row).await?
                    });
                }
                // Protege consultas pesadas contra autorização que vence durante a leitura.
                self.locked(&mut tx, token).await?;
                let now = tx.now().await?;
                if (staff && !can_staff(&a, s, now))
                    || (!staff && !supplier_permitted(&a, s, AccessAction::View, now))
                {
                    return Err(record_denied());
                }
            }
        }
        self.locked(&mut tx, token).await?;
        let now = tx.now().await?;
        if a.member_until.is_some_and(|t| t <= now) {
            return Err(record_denied());
        }
        out.works
            .retain(|w| id(&w.id).is_ok_and(|key| a.permits(key, AccessAction::View, now)));
        out.context = Some(a.context);
        out.organization_name = a.organization_name;
        tx.commit().await?;
        Ok(out)
    }
}
