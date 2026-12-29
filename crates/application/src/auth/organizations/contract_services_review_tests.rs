//! Revisões 023-fix e 024: o que a correção passou a garantir nos serviços contratados.
//! Preço do catálogo alterado ou reajustado conta como digitado, com a data da aprovação
//! e justificativa exigida (B1); a justificativa só aparece a quem gere ou formaliza (I1);
//! revisão aprovada de novo depois da inclusão deixa a base sem valer (I2); escolha de
//! fornecedor com item não cotado não vira base (I3).
use super::*;

/// Contrato de receita em rascunho; `prepare` roda (sem as conferências) depois da
/// aprovação da revisão e antes da inclusão da obra.
async fn draft_after(f: &Fixture, d: &Desk2, prepare: &str) -> String {
    let s = &d.b.d.s;
    let c = s.contract.clone();
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    if !prepare.is_empty() {
        f.sql(prepare).await;
    }
    f.ct_x(
        &d.mgr,
        ContractCommand::Create {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            perspective: "revenue".into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Construção fictícia do bloco D".into(),
        },
    )
    .await
    .unwrap();
    add_revision_work(f, d, &c).await;
    c
}

async fn add_revision_work(f: &Fixture, d: &Desk2, c: &str) {
    let det = f.ct_detail(&d.mgr, c).await;
    let o = det
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .unwrap()
        .clone();
    f.ct_x(
        &d.mgr,
        ContractCommand::AddWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.into(),
            expected_version: det.version,
            work_id: o.work_id,
            budget_id: o.budget_id,
            base_kind: o.base_kind,
            base_id: o.base_id,
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_services_catalog_price_changed_counts_as_typed_and_note_is_hidden() {
    Box::pin(contract_services_catalog_price_changed_counts_as_typed_and_note_is_hidden_body())
        .await;
}

async fn contract_services_catalog_price_changed_counts_as_typed_and_note_is_hidden_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("cs4")).await;
    let s = &d.b.d.s;
    let (t, a, rev) = (&s.company, s.admin.id, &d.b.revision);
    let (catalog, edition) = (Uuid::new_v4(), Uuid::new_v4());
    // SRV-1 vem do catálogo com o preço da edição (125,50); SRV-2 veio do catálogo por 8,00
    // e teve o preço alterado para 10,00 no orçamento (gravado direto no teste).
    let c = Box::pin(draft_after(
        &f,
        &d,
        &format!(
            "INSERT INTO canteiro.cost_catalogs(tenant_id,id,name,source_name,license_kind,created_by,updated_by) VALUES('{t}','{catalog}','Catálogo fictício','Fonte fictícia','own','{a}','{a}');
             INSERT INTO canteiro.catalog_editions(tenant_id,id,catalog_id,competence,uf,locality_label,regime,revision,created_by,updated_by) VALUES('{t}','{edition}','{catalog}','2025-03-01','SC','Estado SC','not_applicable',1,'{a}','{a}');
             UPDATE canteiro.budget_items SET origin_kind='catalog', origin_edition_id='{edition}', origin_unit_price=125.50 WHERE revision_id='{rev}' AND code='SRV-1';
             UPDATE canteiro.budget_items SET origin_kind='catalog', origin_edition_id='{edition}', origin_unit_price=8 WHERE revision_id='{rev}' AND code='SRV-2';"
        ),
    ))
    .await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let items = &det.services.works[0].items;
    let (one, two) = (&items[0], &items[1]);
    assert_eq!(one.code, "SRV-1");
    assert!(one.origin.contains("catálogo de custos"), "{}", one.origin);
    assert_eq!(one.price_date, "01/03/2025");
    assert!(one.issues.is_empty(), "{:?}", one.issues);
    // B1: o preço alterado não é atribuído ao catálogo; leva a data da aprovação e pede
    // justificativa.
    assert_eq!(two.code, "SRV-2");
    assert!(
        two.origin.contains("digitado ou alterado"),
        "{}",
        two.origin
    );
    assert_ne!(two.price_date, "01/03/2025");
    assert_eq!(two.issues, ["origem sem justificativa"]);
    assert_eq!(det.services.pending_notes, std::slice::from_ref(&two.id));
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_services WHERE contract_id='{c}' AND source_origin='manual' AND source_catalog_edition_id IS NULL AND code='SRV-2'"
        ))
        .await,
        1
    );
    assert!(
        det.missing
            .iter()
            .any(|m| m.contains("digitado ou alterado")),
        "{:?}",
        det.missing
    );
    f.ct_justify(&d.mgr, &c).await;

    // I1: a justificativa aparece a quem gere; para quem só consulta, fica registrada sem
    // o texto, na ficha e no histórico.
    let mine = f.ct_detail(&d.mgr, &c).await.services.works[0].items[1].clone();
    assert!(
        !mine.note.is_empty() && !mine.note.contains("visível"),
        "{}",
        mine.note
    );
    let theirs = f.ct_detail(&d.reader, &c).await;
    let note = &theirs.services.works[0].items[1].note;
    assert!(note.contains("visível a quem gere"), "{note}");
    let text = serde_json::to_string(&theirs).unwrap();
    assert!(
        !text.contains(&mine.note),
        "justificativa para quem só consulta"
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_services_base_approved_again_stops_counting() {
    Box::pin(contract_services_base_approved_again_stops_counting_body()).await;
}

async fn contract_services_base_approved_again_stops_counting_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("cs5")).await;
    let s = &d.b.d.s;
    let c = Box::pin(draft_after(&f, &d, "")).await;
    let current = format!(
        "SELECT count(*) FROM canteiro.contract_checks('{}','{c}') WHERE bases_current",
        s.company
    );
    let warned = |m: &[String]| m.iter().any(|x| x.contains("aprovada de novo"));
    assert!(!warned(&f.ct_detail(&d.mgr, &c).await.missing));
    assert_eq!(f.ct_seen(&s.company, &d.mgr, &current).await, 1);
    // Desaprovada, mudada só na descrição (valor igual) e aprovada de novo: a fotografia
    // é da aprovação anterior e deixa de valer.
    let back = f
        .rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Unapprove {
                reason: "Descrição fictícia revista pelo cliente".into(),
            },
        )
        .await
        .unwrap();
    assert!(back.message.contains("desaprovada"), "{}", back.message);
    f.sql(&format!(
        "UPDATE canteiro.budget_items SET description = description || ' revista' WHERE revision_id='{}' AND code='SRV-1'",
        d.b.revision
    ))
    .await;
    let (_, step) = f.seen(&s.second, &d.b.d.budget, false).await;
    f.rx(&s.second, &d.b.d.budget, step).await.unwrap();
    Box::pin(f.approve_revision(&d.b)).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(warned(&det.missing), "{:?}", det.missing);
    assert!(!det.works[0].current);
    assert_eq!(f.ct_seen(&s.company, &d.mgr, &current).await, 0);
    let v = det.version;
    assert!(
        f.ct_x(&d.mgr, submit(f.ct_ctx(&d.mgr).await, c.clone(), v))
            .await
            .is_err()
    );
    // Retirada e incluída de novo, a obra copia a aprovação atual e a base volta a valer.
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: v,
            link_id: det.works[0].id.clone(),
        },
    )
    .await
    .unwrap();
    add_revision_work(&f, &d, &c).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(!warned(&det.missing), "{:?}", det.missing);
    assert!(
        det.services.works[0].items[0]
            .description
            .ends_with("revista")
    );
    assert_eq!(f.ct_seen(&s.company, &d.mgr, &current).await, 1);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_services_choice_with_unquoted_item_is_not_a_base() {
    Box::pin(contract_services_choice_with_unquoted_item_is_not_a_base_body()).await;
}

async fn contract_services_choice_with_unquoted_item_is_not_a_base_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("cs6")).await;
    let s = &d.b.d.s;
    let c = s.contract.clone();
    let full = |a: &str, b2: &str| {
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, a),
                ("SRV-2", LineStatus::Quoted, b2),
            ],
            30,
        )
    };
    let id = Box::pin(f.opened(&d.b, false)).await;
    f.qsubmit(&d.b.r1, 0, full("100", "9")).await.unwrap();
    f.qsubmit(&d.b.r2, 0, full("90", "8")).await.unwrap();
    f.close_request(&d.b, &id).await;
    let det = f.qdetail(&d.b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    f.qx(
        &d.b.buyer,
        QuotationCommand::Confirm {
            context: f.qctx(&d.b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&d.b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    let low = cmp.columns.iter().find(|x| x.lowest).unwrap().clone();
    f.qx(
        &d.b.buyer,
        QuotationCommand::Propose {
            context: f.qctx(&d.b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
            proposal_id: low.proposal_id.clone(),
            criteria: vec![Criterion::Price],
            reasons: "Menor preço comparável".into(),
            not_lowest_reason: String::new(),
            single_reason: String::new(),
        },
    )
    .await
    .unwrap();
    let dec = f.qdetail(&d.b.buyer, &id).await.decisions[0].clone();
    f.qx(
        &d.b.chooser,
        QuotationCommand::Decide {
            context: f.qctx(&d.b.chooser).await,
            request_id: id.clone(),
            decision_id: dec.id.clone(),
            expected_version: dec.version,
            approve: true,
            reason: String::new(),
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    f.grant_on(
        s,
        &s.scope,
        &d.mgr,
        Role::Budgeter,
        vec![Action::ManageQuotation],
        "0",
    )
    .await;
    f.ct_x(
        &d.mgr,
        ContractCommand::Create {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            perspective: "expense".into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Execução fictícia pelo fornecedor escolhido".into(),
        },
    )
    .await
    .unwrap();
    let mut cover = f.ready_cover(&d, "").await;
    cover.perspective = "expense".into();
    cover.counterparty_id = d.b.p2.clone();
    f.ct_save(&d.mgr, &c, cover).await.unwrap();
    let choice = |det: &ContractDetail| {
        det.base_options
            .iter()
            .find(|o| o.base_kind == "supplier_choice")
            .unwrap()
            .clone()
    };
    // A proposta escolhida passa a ter o SRV-2 omitido (gravado direto no teste, como
    // ficaria um item equalizado): a escolha não vira serviços contratados.
    f.sql(&format!(
        "UPDATE canteiro.quotation_proposal_lines l SET status='omitted', unit_price=NULL, line_total=NULL FROM canteiro.quotation_items qi WHERE qi.tenant_id=l.tenant_id AND qi.id=l.item_id AND l.proposal_id='{}' AND qi.code='SRV-2'",
        low.proposal_id
    ))
    .await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let o = choice(&det);
    let add = |ctx: ContractContext, v: i64| ContractCommand::AddWork {
        context: ctx,
        contract_id: c.clone(),
        expected_version: v,
        work_id: o.work_id.clone(),
        budget_id: o.budget_id.clone(),
        base_kind: o.base_kind.clone(),
        base_id: o.base_id.clone(),
    };
    let e = f
        .ct_x(&d.mgr, add(f.ct_ctx(&d.mgr).await, det.version))
        .await
        .unwrap_err();
    assert_eq!(e.code(), "contract_choice_incomplete", "{}", e.message());
    assert!(e.message().contains("revisão aprovada"), "{}", e.message());
    let direct = format!(
        "INSERT INTO canteiro.contract_works(tenant_id,id,contract_id,work_id,budget_id,base_kind,base_id,base_amount,created_by) VALUES('{0}','{1}','{c}','{2}','{3}','supplier_choice','{4}',{5},'{6}')",
        s.company,
        Uuid::new_v4(),
        o.work_id,
        o.budget_id,
        o.base_id,
        o.amount,
        d.mgr.id
    );
    let r = f
        .ct_statement(&s.company, &d.mgr, &direct)
        .await
        .expect("o banco devia recusar");
    assert!(r.contains("item não cotado"), "{r}");
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_works WHERE contract_id='{c}'"
        ))
        .await,
        0
    );
    // Com a linha cotada de novo, a mesma escolha vira base.
    f.sql(&format!(
        "UPDATE canteiro.quotation_proposal_lines l SET status='quoted', unit_price=8, line_total=trunc(qi.quantity*8,2) FROM canteiro.quotation_items qi WHERE qi.tenant_id=l.tenant_id AND qi.id=l.item_id AND l.proposal_id='{}' AND qi.code='SRV-2'",
        low.proposal_id
    ))
    .await;
    let v = f.ct_detail(&d.mgr, &c).await.version;
    f.ct_x(&d.mgr, add(f.ct_ctx(&d.mgr).await, v))
        .await
        .unwrap();
    assert_eq!(
        f.ct_detail(&d.mgr, &c).await.services.works[0].items.len(),
        2
    );
    // A conferência exposta responde só a quem conduz ou aprova a cotação do orçamento.
    let complete = format!(
        "SELECT count(*) WHERE canteiro.contract_choice_complete('{}','{}')",
        s.company, o.base_id
    );
    assert_eq!(f.ct_seen(&s.company, &d.mgr, &complete).await, 1);
    assert_eq!(f.ct_seen(&s.company, &d.reader, &complete).await, 0);
    f.close().await;
}
