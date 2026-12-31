//! Qualidade com papéis distintos, escopo real e provedor simulado sem rede.
use super::{
    contract_start_tests::{accepted_pdf, scoped_grant, seed_started},
    *,
};
use canteiro_contracts::{reliability::ReliabilityScope, work_quality::*};
use canteiro_domain::{ActorId, CivilDate, EntityId, EntityVersion, TenantId, work_quality::*};

fn entity() -> EntityId {
    EntityId::from_uuid(Uuid::new_v4()).unwrap()
}
fn attachment(id: EntityId, kind: QualityAttachmentKind) -> QualityAttachment {
    QualityAttachment {
        document_id: id,
        version: EntityVersion::INITIAL,
        kind,
    }
}
async fn selection(f: &Fixture, p: &Person) -> ReliabilityScope {
    let scope = f.current_scope(p).await;
    ReliabilityScope {
        organization_id: scope.organization_id,
        context_version: scope.context_version,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL local, com identidades distintas"]
async fn work_quality_closes_only_with_evidence_and_preserves_warning_delivery_and_privacy() {
    let f = Fixture::new(8).await;
    let g = seed_started(&f).await;
    let tenant = TenantId::from_uuid(g.tenant).unwrap();
    let responsible = f.person("quality-inspector", false).await;
    let tech = f.person("quality-technician", true).await;
    let other = f.person("quality-other", false).await;
    for p in [&responsible, &tech, &other] {
        f.add(&g.owner, p, OrganizationRole::Member).await;
        f.select(p, &g.tenant.to_string()).await;
    }
    for (holder, role, actions) in [
        (&responsible, "inspector", &["view", "record_execution"][..]),
        (
            &tech,
            "technical_responsible",
            &["view", "record_execution", "technical_accept"][..],
        ),
        (&g.supplier, "supplier", &["view", "record_execution"][..]),
        (&other, "supplier", &["view", "record_execution"][..]),
    ] {
        scoped_grant(&f, tenant, &g.owner, holder, g.work, (role, actions, 0)).await;
    }
    for p in [&responsible, &tech] {
        scoped_grant(
            &f,
            tenant,
            &g.owner,
            p,
            g.contract,
            ("viewer", &["view"], 0),
        )
        .await;
    }
    let different_work = entity();
    sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,created_by) VALUES($1,$2,'work','Segunda obra sintética',$3)")
        .bind(g.tenant).bind(different_work.as_uuid()).bind(g.owner.id).execute(&f.admin).await.unwrap();
    scoped_grant(
        &f,
        tenant,
        &g.owner,
        &g.supplier,
        different_work,
        ("supplier", &["view", "record_execution"], 0),
    )
    .await;
    let foreign_doc = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        different_work,
        "Relatório fora da obra",
        "contractual",
    )
    .await;
    let original = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.work,
        "Relatório da primeira vistoria",
        "evidence",
    )
    .await;
    let repaired = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.work,
        "Relatório da vistoria após a correção",
        "evidence",
    )
    .await;
    let report = accepted_pdf(
        &f,
        tenant,
        &g.owner,
        g.work,
        "Advertência sintética assinada",
        "contractual",
    )
    .await;
    let version = |n| Some(EntityVersion::new(n).unwrap());
    let make = |ctx: &ReliabilityScope, id, expected_version, change| QualityCommand {
        context: ctx.clone(),
        work_id: g.work,
        contract_id: g.contract,
        occurrence_id: id,
        expected_version,
        operation_key: Uuid::new_v4().to_string(),
        reason: "Teste sintético de qualidade".into(),
        change,
    };
    let owner_ctx = selection(&f, &g.owner).await;
    let resp_ctx = selection(&f, &responsible).await;
    let tech_ctx = selection(&f, &tech).await;
    let supplier_ctx = selection(&f, &g.supplier).await;
    let other_ctx = selection(&f, &other).await;
    let day = crate::auth::organizations::contract_start::today(OffsetDateTime::now_utc()).unwrap();
    let future: CivilDate = day
        .as_naive_date()
        .next_day()
        .unwrap()
        .to_string()
        .parse()
        .unwrap();
    let mut facts = QualityDraft {
        kind: QualityKind::Nonconformity,
        title: "Falha sintética na junta".into(),
        facts: "Vedação descontínua no encontro dos panos.".into(),
        requirement: "Vedação contínua no detalhe de execução.".into(),
        occurred_on: day,
        due_on: future,
        responsible: ActorId::from_uuid(responsible.id).unwrap(),
        service_id: None,
        project: None,
        diary: None,
        attachments: vec![attachment(foreign_doc, QualityAttachmentKind::Evidence)],
    };
    let nc = entity();
    let error = f
        .service
        .work_quality_execute(
            &g.owner.token,
            make(
                &owner_ctx,
                nc,
                None,
                QualityChange::Save {
                    draft: facts.clone(),
                },
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.kind(),
        AuthErrorKind::Forbidden,
        "anexo fora da própria obra não recebe acesso"
    );
    facts.attachments = vec![attachment(original, QualityAttachmentKind::Evidence)];
    facts.occurred_on = future;
    let error = f
        .service
        .work_quality_execute(
            &g.owner.token,
            make(
                &owner_ctx,
                nc,
                None,
                QualityChange::Save {
                    draft: facts.clone(),
                },
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), AuthErrorKind::InvalidInput);
    assert!(error.message().contains("futuro"));
    facts.occurred_on = day;
    f.service
        .work_quality_execute(
            &g.owner.token,
            make(
                &owner_ctx,
                nc,
                None,
                QualityChange::Save {
                    draft: facts.clone(),
                },
            ),
        )
        .await
        .unwrap();
    let accept = || QualityChange::Accept {
        note: "Correção conferida na visita de ensaio.".into(),
    };
    assert!(
        f.service
            .work_quality_execute(&tech.token, make(&tech_ctx, nc, version(1), accept()))
            .await
            .is_err()
    );
    let correction = |doc| QualityChange::Correct {
        correction: QualityCorrection {
            description: "Vedação refeita e fotografada.".into(),
            evidence: vec![attachment(doc, QualityAttachmentKind::Evidence)],
        },
    };
    assert!(
        f.service
            .work_quality_execute(
                &responsible.token,
                make(&resp_ctx, nc, version(1), correction(original))
            )
            .await
            .is_err()
    );
    f.service
        .work_quality_execute(
            &responsible.token,
            make(&resp_ctx, nc, version(1), correction(repaired)),
        )
        .await
        .unwrap();
    assert!(
        f.service
            .work_quality_execute(&tech.token, make(&tech_ctx, nc, version(1), accept()))
            .await
            .is_err()
    );
    assert!(
        f.service
            .work_quality_execute(&g.owner.token, make(&owner_ctx, nc, version(2), accept()))
            .await
            .is_err()
    );
    let closed = f
        .service
        .work_quality_execute(&tech.token, make(&tech_ctx, nc, version(2), accept()))
        .await
        .unwrap();
    assert_eq!(closed.version.get(), 3);
    assert!(
        f.service
            .work_quality_execute(
                &g.owner.token,
                make(
                    &owner_ctx,
                    nc,
                    version(3),
                    QualityChange::Save {
                        draft: facts.clone()
                    }
                )
            )
            .await
            .is_err()
    );

    let warning = entity();
    facts.kind = QualityKind::Warning;
    facts.title = "Advertência sintética ao contato contratual".into();
    facts.attachments = vec![attachment(report, QualityAttachmentKind::FormalReport)];
    f.service
        .work_quality_execute(
            &g.owner.token,
            make(
                &owner_ctx,
                warning,
                None,
                QualityChange::Save {
                    draft: facts.clone(),
                },
            ),
        )
        .await
        .unwrap();
    assert!(
        f.service
            .work_quality_context(
                &g.supplier.token,
                Some(g.work),
                Some(g.contract),
                None,
                None
            )
            .await
            .is_err()
    );
    let recipient = ActorId::from_uuid(g.supplier.id).unwrap();
    let wrong = QualityChange::Dispatch {
        recipient,
        confirmed_email: other.email.clone(),
    };
    assert!(
        f.service
            .work_quality_execute(&g.owner.token, make(&owner_ctx, warning, version(1), wrong))
            .await
            .is_err()
    );
    let right = || QualityChange::Dispatch {
        recipient,
        confirmed_email: g.supplier.email.clone(),
    };
    let payload = serde_json::to_value(make(&owner_ctx, warning, version(1), right())).unwrap();
    for repeated in [false, true] {
        let sent = f
            .service
            .work_quality_execute(
                &g.owner.token,
                serde_json::from_value(payload.clone()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(sent.repeated, repeated);
        assert_eq!(sent.version.get(), 1);
    }
    assert!(
        f.service
            .work_quality_execute(
                &g.owner.token,
                make(&owner_ctx, warning, version(1), right())
            )
            .await
            .is_err()
    );
    let (a, b) = tokio::join!(
        f.service.work_quality_pending_mail(),
        f.service.work_quality_pending_mail()
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(
        a.is_some(),
        b.is_some(),
        "uma única reserva pode sair da fila"
    );
    let (lease, mail) = a.or(b).unwrap();
    assert_eq!(mail.email, g.supplier.email);
    assert_eq!(mail.kind, "work_quality_warning");
    assert_eq!(mail.token, "1");
    assert!(
        f.service
            .work_quality_mail_result(lease, None)
            .await
            .unwrap()
    );
    sqlx::query("UPDATE canteiro_meta.work_quality_mail_queue SET ready_at=clock_timestamp() WHERE tenant_id=$1")
        .bind(g.tenant).execute(&f.admin).await.unwrap();
    let (retry, again) = f
        .service
        .work_quality_pending_mail()
        .await
        .unwrap()
        .unwrap();
    assert_ne!(lease.job_lease, retry.job_lease);
    assert_eq!(
        mail.id.split_once(':').unwrap().0,
        again.id.split_once(':').unwrap().0
    );
    assert!(
        !f.service
            .work_quality_mail_result(lease, Some("stale-receipt"))
            .await
            .unwrap()
    );
    assert!(
        f.service
            .work_quality_mail_result(retry, Some("synthetic-provider-receipt"))
            .await
            .unwrap()
    );
    assert!(
        f.service
            .work_quality_pending_mail()
            .await
            .unwrap()
            .is_none()
    );
    facts.facts = "Segunda vistoria, mantida separada do relatório enviado.".into();
    f.service
        .work_quality_execute(
            &g.owner.token,
            make(
                &owner_ctx,
                warning,
                version(1),
                QualityChange::Save { draft: facts },
            ),
        )
        .await
        .unwrap();
    let ws = f
        .service
        .work_quality_context(
            &g.owner.token,
            Some(g.work),
            Some(g.contract),
            Some(warning),
            None,
        )
        .await
        .unwrap();
    assert_eq!(ws.rows.len(), 2);
    let QualityView::Staff(old) = &ws.rows[1] else {
        panic!("faltou histórico interno")
    };
    let delivery = old.dispatch.as_ref().unwrap();
    assert_eq!(delivery.recipient_email, g.supplier.email);
    assert_eq!(
        delivery
            .delivery
            .iter()
            .map(|d| d.event.as_str())
            .collect::<Vec<_>>(),
        ["started", "unconfirmed", "started", "provider_accepted"]
    );
    assert_eq!(
        delivery.delivery[3].provider_receipt.as_deref(),
        Some("synthetic-provider-receipt")
    );
    let report_hash = delivery.report_hash.clone();
    let QualityView::Staff(draft) = &ws.rows[0] else {
        panic!("faltou revisão nova")
    };
    assert!(draft.dispatch.is_none());

    let view = f
        .service
        .work_quality_context(
            &g.supplier.token,
            Some(g.work),
            Some(g.contract),
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(view.rows.len(), 1);
    let QualityView::Recipient(view) = &view.rows[0] else {
        panic!("projeção interna exposta")
    };
    assert_eq!(view.version.get(), 1);
    assert_eq!(view.id, warning);
    assert!(
        f.service
            .work_quality_context(
                &other.token,
                Some(g.work),
                Some(g.contract),
                Some(warning),
                None
            )
            .await
            .is_err()
    );
    assert!(
        f.service
            .work_quality_context(
                &g.supplier.token,
                Some(different_work),
                Some(g.contract),
                Some(warning),
                None
            )
            .await
            .is_err()
    );
    let download = f
        .service
        .work_quality_attachment(
            &g.supplier.token,
            &supplier_ctx,
            g.work,
            g.contract,
            warning,
            EntityVersion::INITIAL,
            report,
            EntityVersion::INITIAL,
        )
        .await
        .unwrap();
    assert_eq!(download.sha256, report_hash);
    for (token, ctx, work, doc) in [
        (&g.supplier.token, &supplier_ctx, g.work, foreign_doc),
        (&g.supplier.token, &supplier_ctx, different_work, report),
        (&other.token, &other_ctx, g.work, report),
    ] {
        assert!(
            f.service
                .work_quality_attachment(
                    token,
                    ctx,
                    work,
                    g.contract,
                    warning,
                    EntityVersion::INITIAL,
                    doc,
                    EntityVersion::INITIAL
                )
                .await
                .is_err()
        );
    }
    f.service
        .work_quality_execute(
            &g.supplier.token,
            make(
                &supplier_ctx,
                warning,
                version(1),
                QualityChange::Reply {
                    answer: "Recebida. A equipe pedirá vistoria conjunta.".into(),
                },
            ),
        )
        .await
        .unwrap();
    let ws = f
        .service
        .work_quality_context(
            &g.supplier.token,
            Some(g.work),
            Some(g.contract),
            Some(warning),
            version(1),
        )
        .await
        .unwrap();
    let QualityView::Recipient(view) = &ws.rows[0] else {
        panic!("resposta não publicada para a conta")
    };
    assert_eq!(
        view.answer.as_deref(),
        Some("Recebida. A equipe pedirá vistoria conjunta.")
    );
    assert!(!view.can_reply);
    super::reports_tests::assert_listed(
        &f,
        &g.owner,
        &[canteiro_domain::reports::ReportKind::Quality],
    )
    .await;
    f.close().await;
}
