//! Issue 25: empreitada global por etapas com papéis reais e banco isolado. Cobre os
//! critérios de aceite (grupo sem etapa, etapa sem item e item fora de etapa impedem
//! habilitar a medição, na aplicação e no banco; a soma das etapas fecha o preço global; a
//! decomposição interna não soma de novo; o regime não troca depois de efeitos), além de
//! critério de entrega só do gestor no rascunho, versão antiga, chave repetida com outro
//! conteúdo, concorrência, empresa errada, pessoa sem vínculo e instrução direta pelo papel
//! de execução.
use super::*;

impl Fixture {
    async fn gs_criterion(
        &self,
        p: &Person,
        c: &str,
        stage: &StageView,
        text: &str,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, c).await.version;
        self.ct_x(p, gs_command(self.ct_ctx(p).await, c, v, stage, text))
            .await
    }
    async fn gs_cover(&self, d: &Desk2, c: &str, regime: &str, declared: &str) {
        let mut cover = self.ready_cover(d, declared).await;
        cover.regime = regime.into();
        self.ct_save(&d.mgr, c, cover).await.unwrap();
    }
}

fn gs_command(
    context: ContractContext,
    c: &str,
    version: i64,
    stage: &StageView,
    text: &str,
) -> ContractCommand {
    ContractCommand::SaveStageCriterion {
        context,
        contract_id: c.into(),
        expected_version: version,
        stage_id: stage.id.clone(),
        stage_version: stage.version,
        criterion: text.into(),
    }
}

fn only_stage(d: &ContractDetail) -> StageView {
    d.stages.groups[0].stages[0].clone()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn global_stages_structure_criterion_and_formalization_follow_the_rules() {
    Box::pin(global_stages_structure_criterion_and_formalization_follow_the_rules_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn global_stages_structure_criterion_and_formalization_follow_the_rules_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("gs1")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let c = Box::pin(draft(&f, &d)).await;

    // Rascunho em preço unitário: o regime aparece antes de qualquer percentual e as
    // etapas não se aplicam; a estrutura já está fotografada para a troca no rascunho.
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(!det.stages.global);
    assert!(det.stages.regime_note.starts_with("Preço unitário"));
    assert!(det.stages.groups.is_empty());
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}'"
        ))
        .await,
        2
    );
    // Critério de entrega só no regime global.
    let (stage_id, stage_version): (Uuid, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, version FROM canteiro.contract_stages WHERE contract_id='{c}' AND kind='stage'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let probe = StageView {
        id: stage_id.to_string(),
        version: stage_version,
        ..StageView::default()
    };
    error(
        f.gs_criterion(&d.mgr, &c, &probe, "Canteiro montado e vistoriado")
            .await,
        "contract_not_global",
    );

    // Troca para preço global no rascunho (edição da capa registrada no histórico).
    f.gs_cover(&d, &c, "global_price", "532.00").await;
    f.ct_justify(&d.mgr, &c).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let st = det.stages.clone();
    assert!(st.global && st.regime_note.starts_with("Preço global"));
    assert_eq!(st.ruleset, "C360-CONTRATO-ETAPAS-1");
    assert_eq!(st.groups.len(), 1);
    let g = &st.groups[0];
    assert!(g.title.ends_with("Serviços preliminares"), "{}", g.title);
    assert!(g.loose_items.is_empty());
    let e = only_stage(&det);
    assert_eq!(e.title, "Canteiro");
    // Critério 2: o valor-base da etapa é a soma exata dos itens e fecha o preço global.
    assert_eq!(e.base, "R$ 532,00");
    assert_eq!(e.weight, "100,00%");
    assert_eq!(st.total, "R$ 532,00");
    assert_eq!(st.contract_total, "R$ 532,00");
    // Critério 3: a decomposição interna é informativa e não soma de novo ao contrato.
    let shares: Vec<(&str, &str, &str)> = e
        .items
        .iter()
        .map(|i| (i.code.as_str(), i.total.as_str(), i.share.as_str()))
        .collect();
    assert_eq!(
        shares,
        [
            ("SRV-1", "R$ 502,00", "94,36%"),
            ("SRV-2", "R$ 30,00", "5,64%")
        ]
    );
    assert_eq!(det.values.calculated, "R$ 532,00");
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_services WHERE contract_id='{c}'"
        ))
        .await,
        2
    );
    // Falta só o critério de entrega: envio recusado na aplicação e no banco.
    assert_eq!(e.issues, ["sem critério de entrega"]);
    assert!(!st.closes);
    assert!(
        det.missing
            .iter()
            .any(|m| m.contains("critério de entrega")),
        "{:?}",
        det.missing
    );
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");
    let ready = format!(
        "SELECT count(*) FROM (SELECT canteiro.contract_stage_checks('{t}','{c}') AS ok) x WHERE ok"
    );
    assert_eq!(f.ct_seen(&t, &d.mgr, &ready).await, 0);
    let send = format!(
        "UPDATE canteiro.contracts SET state='submitted', submitted_by='{0}', version=version+1, updated_by='{0}' WHERE id='{c}'",
        d.mgr.id
    );
    assert!(f.ct_direct(&t, &d.mgr, &send).await.is_some());

    // Critério de entrega: texto, versão, gestão, chave repetida e concorrência.
    error(
        f.gs_criterion(&d.mgr, &c, &e, "curto").await,
        "invalid_input",
    );
    let stale = StageView {
        version: e.version + 1,
        ..e.clone()
    };
    error(
        f.gs_criterion(&d.mgr, &c, &stale, "Canteiro montado e vistoriado")
            .await,
        "version_conflict",
    );
    error(
        f.ct_x(
            &d.mgr,
            gs_command(
                f.ct_ctx(&d.mgr).await,
                &c,
                det.version - 1,
                &e,
                "Canteiro montado e vistoriado",
            ),
        )
        .await,
        "version_conflict",
    );
    for p in [&d.reader, &d.formal] {
        error(
            f.gs_criterion(p, &c, &e, "Canteiro montado e vistoriado")
                .await,
            "contract_manage_denied",
        );
    }
    let stranger = f.person("gs1-outra", true).await;
    let (other, _) = f
        .create(&stranger, "Outra Construtora Fictícia Etapas")
        .await;
    f.select(&stranger, &other).await;
    let e2 = f
        .ct_x(
            &stranger,
            gs_command(
                f.ct_ctx(&stranger).await,
                &c,
                det.version,
                &e,
                "Tentativa de outra empresa",
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(e2.code(), "contract_unavailable");
    let key = Uuid::new_v4();
    let good = gs_command(
        f.ct_ctx(&d.mgr).await,
        &c,
        det.version,
        &e,
        "Canteiro montado, ligado e vistoriado pela fiscalização",
    );
    let saved = f.ct_keyed(&d.mgr, good.clone(), key).await.unwrap();
    assert!(saved.message.contains("não mudaram"), "{}", saved.message);
    assert!(f.ct_keyed(&d.mgr, good, key).await.unwrap().replayed);
    error(
        f.ct_keyed(
            &d.mgr,
            gs_command(
                f.ct_ctx(&d.mgr).await,
                &c,
                det.version,
                &e,
                "Outro critério fictício para a mesma chave",
            ),
            key,
        )
        .await,
        "operation_key_reused",
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    let e = only_stage(&det);
    assert_eq!(
        e.criterion,
        "Canteiro montado, ligado e vistoriado pela fiscalização"
    );
    assert_eq!(e.base, "R$ 532,00", "o critério não muda o valor-base");
    // Duas gravações simultâneas na mesma versão: uma só passa.
    let ctx = f.ct_ctx(&d.mgr).await;
    let (a, b) = tokio::join!(
        f.ct_x(
            &d.mgr,
            gs_command(
                ctx.clone(),
                &c,
                det.version,
                &e,
                "Primeira versão concorrente fictícia"
            )
        ),
        f.ct_x(
            &d.mgr,
            gs_command(
                ctx.clone(),
                &c,
                det.version,
                &e,
                "Segunda versão concorrente fictícia"
            )
        )
    );
    let codes: Vec<String> = [&a, &b]
        .iter()
        .filter_map(|r| r.as_ref().err().map(|e| e.code().to_owned()))
        .collect();
    assert_eq!(codes, ["version_conflict"], "{a:?} {b:?}");
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.stages.closes, "{:?}", det.stages.issues);
    assert!(det.missing.is_empty(), "{:?}", det.missing);
    assert_eq!(f.ct_seen(&t, &d.mgr, &ready).await, 1);
    // A trilha guarda o ato; o texto livre só aparece a quem participa do contrato.
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{t}' AND action='contract_stage_criterion_saved'"
        ))
        .await,
        2
    );

    let seen = trail(&f, &d.mgr).await;
    assert!(
        seen.contains("Critério de entrega da etapa gravado")
            && seen.contains("versão concorrente fictícia"),
        "{seen}"
    );
    let seen = trail(&f, &d.reader).await;
    assert!(
        !seen.contains("versão concorrente fictícia")
            && !seen.contains("vistoriado pela fiscalização"),
        "{seen}"
    );
    // Revisão 025, m4: na ficha vale a mesma regra do histórico (S15).
    let theirs = f.ct_detail(&d.reader, &c).await;
    let mine = only_stage(&det).criterion;
    assert!(mine.contains("versão concorrente fictícia"), "{mine}");
    assert!(
        only_stage(&theirs)
            .criterion
            .contains("visível a quem gere"),
        "{}",
        only_stage(&theirs).criterion
    );
    assert!(
        !serde_json::to_string(&theirs)
            .unwrap()
            .contains("versão concorrente fictícia"),
        "critério para quem só consulta"
    );

    // Incidência percentual não entra em contrato global (aplicação e banco).
    let work = det.services.works[0].work_id.clone();
    let title = det.services.titles[0].value.clone();
    let mut inc = incidence(&title, "ADM-1", "10", &work, "100");
    inc.titles = vec![title.clone()];
    error(
        f.cs_save(&d.mgr, &c, "", inc).await,
        "contract_global_incidence",
    );
    let direct_inc = format!(
        "INSERT INTO canteiro.contract_services(tenant_id,id,contract_id,kind,position,group_code,group_title,code,description,unit,quantity,unit_price,line_total,source_kind,rate,base_amount,list_version,list_changed_at,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{c}','incidence',50,'ADM','Administração fictícia','ADM-9','Incidência fictícia direta','un',1,53.20,53.20,'incidence',10,532,1,now(),'{0}','{0}')",
        d.mgr.id
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &direct_inc).await,
        "não recebe incidência percentual",
    );

    // Envio e formalização do contrato global pronto.
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    let e = only_stage(&det);
    error(
        f.gs_criterion(&d.mgr, &c, &e, "Critério depois do envio fictício")
            .await,
        "contract_locked",
    );
    f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    let det = f.ct_detail(&d.formal, &c).await;
    assert_eq!(det.state, "formalized");
    assert!(f.ct_operable(&t, &d.formal, &c).await);
    assert!(!det.stages.can_edit);
    assert!(det.stages.freeze_note.contains("suplemento formal"));

    // Critério 4 e registro definitivo: nada muda por instrução direta depois da
    // formalização, nem o regime, nem a etapa.
    for sql in [
        format!(
            "UPDATE canteiro.contracts SET regime='unit_price', version=version+1, updated_by='{0}' WHERE id='{c}'",
            d.mgr.id
        ),
        format!(
            "UPDATE canteiro.contract_stages SET criterion='Critério trocado depois fictício', criterion_by='{0}', version=version+1, updated_by='{0}' WHERE contract_id='{c}' AND kind='stage'",
            d.mgr.id
        ),
    ] {
        assert!(f.ct_direct(&t, &d.mgr, &sql).await.is_some(), "{sql}");
    }
    let mut back = f.ready_cover(&d, "532.00").await;
    back.regime = "unit_price".into();
    error(f.ct_save(&d.mgr, &c, back).await, "contract_locked");
    assert_eq!(det.regime_label, "Preço global");
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn global_stages_inconsistent_structure_and_direct_changes_are_refused() {
    Box::pin(global_stages_inconsistent_structure_and_direct_changes_are_refused_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn global_stages_inconsistent_structure_and_direct_changes_are_refused_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("gs2")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let rev = d.b.revision.clone();
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    // Base com a estrutura a corrigir (montada direto no orçamento de teste): etapa vazia,
    // grupo sem etapa e item direto no grupo.
    let (group, service_group): (Uuid, Uuid) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, service_group_id FROM canteiro.budget_nodes WHERE revision_id='{rev}' AND kind='group'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let a = s.admin.id;
    f.sql(&format!("
        INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,title,created_by) VALUES('{t}',gen_random_uuid(),'{rev}','stage','{group}',90,'Etapa vazia fictícia','{a}');
        INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,position,service_group_id,title,created_by) VALUES('{t}',gen_random_uuid(),'{rev}','group',91,'{service_group}','Grupo sem etapa fictício','{a}');
        UPDATE canteiro.budget_items SET node_id='{group}' WHERE revision_id='{rev}' AND code='SRV-2';"))
        .await;
    let c = s.contract.clone();
    f.ct_x(
        &d.mgr,
        ContractCommand::Create {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            perspective: "revenue".into(),
            kind: "construction".into(),
            regime: "global_price".into(),
            object: "Construção fictícia por etapas".into(),
        },
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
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
            contract_id: c.clone(),
            expected_version: det.version,
            work_id: o.work_id,
            budget_id: o.budget_id,
            base_kind: o.base_kind,
            base_id: o.base_id,
        },
    )
    .await
    .unwrap();
    f.gs_cover(&d, &c, "global_price", "532.00").await;
    f.ct_justify(&d.mgr, &c).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let st = &det.stages;
    // Critério 1: grupo sem etapa, etapa sem item e item fora de etapa são inconsistentes,
    // com a estrutura a corrigir.
    let has = |part: &str| st.issues.iter().any(|m| m.contains(part));
    assert!(
        has("Grupo sem etapa fictício não tem etapa"),
        "{:?}",
        st.issues
    );
    assert!(has("Etapa vazia fictícia"), "{:?}", st.issues);
    assert!(has("fora de etapa"), "{:?}", st.issues);
    assert!(!st.closes);
    let canteiro = st.groups[0]
        .stages
        .iter()
        .find(|x| x.title == "Canteiro")
        .unwrap()
        .clone();
    assert_eq!(canteiro.base, "R$ 502,00");
    assert_eq!(st.groups[0].loose_items.len(), 1);
    // O critério nas duas etapas não resolve a estrutura.
    for x in st.groups[0].stages.clone() {
        f.gs_criterion(&d.mgr, &c, &x, "Etapa conferida e aceita pela fiscalização")
            .await
            .unwrap();
    }
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(!det.missing.is_empty());
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");
    let ready = format!(
        "SELECT count(*) FROM (SELECT canteiro.contract_stage_checks('{t}','{c}') AS ok) x WHERE ok"
    );
    assert_eq!(f.ct_seen(&t, &d.mgr, &ready).await, 0);
    let send = format!(
        "UPDATE canteiro.contracts SET state='submitted', submitted_by='{0}', version=version+1, updated_by='{0}' WHERE id='{c}'",
        d.mgr.id
    );
    assert!(f.ct_direct(&t, &d.mgr, &send).await.is_some());

    // Pelo papel de execução: quem não tem vínculo não lê a estrutura nem a conferência;
    // ninguém fotografa, apaga, move item de etapa nem muda valor-base.
    let stranger = f.person("gs2-outra", true).await;
    let (other, _) = f
        .create(&stranger, "Outra Construtora Fictícia Etapas Dois")
        .await;
    f.select(&stranger, &other).await;
    let nolink = f.person("gs2-sem-vinculo", true).await;
    f.join_access_company(&s.admin, &nolink, &s.company).await;
    let rows = format!("SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}'");
    let links =
        format!("SELECT count(*) FROM canteiro.contract_stage_items WHERE contract_id='{c}'");
    for who in [&stranger, &nolink, &s.viewer, &s.admin] {
        assert_eq!(f.ct_seen(&t, who, &rows).await, 0, "{}", who.email);
        assert_eq!(f.ct_seen(&t, who, &links).await, 0, "{}", who.email);
    }
    assert_eq!(f.ct_seen(&t, &d.reader, &rows).await, 4);
    assert_eq!(f.ct_seen(&t, &d.reader, &links).await, 1);
    let m = d.mgr.id;
    let attempts = [
        (
            format!(
                "UPDATE canteiro.contract_stages SET base_amount=1, version=version+1, updated_by='{m}' WHERE contract_id='{c}' AND kind='stage'"
            ),
            "42501",
        ),
        (
            format!(
                "UPDATE canteiro.contract_stages SET criterion='Critério de quem não gere fictício', criterion_by='{0}', version=version+1, updated_by='{0}' WHERE contract_id='{c}' AND kind='stage'",
                d.reader.id
            ),
            "42501",
        ),
        (
            format!(
                "INSERT INTO canteiro.contract_stages(tenant_id,id,contract_id,contract_work_id,work_id,kind,position,group_code,title,source_revision_id,source_node_id,base_amount,created_by,updated_by) SELECT tenant_id,gen_random_uuid(),contract_id,contract_work_id,work_id,'group',99,group_code,'Grupo digitado',source_revision_id,source_node_id,0,'{m}','{m}' FROM canteiro.contract_stages WHERE contract_id='{c}' LIMIT 1"
            ),
            "42501",
        ),
        (
            format!("DELETE FROM canteiro.contract_stage_items WHERE contract_id='{c}'"),
            "42501",
        ),
        (
            format!(
                "UPDATE canteiro.contract_stage_items SET stage_id=stage_id WHERE contract_id='{c}'"
            ),
            "42501",
        ),
        (
            format!(
                "DELETE FROM canteiro.contract_stages WHERE contract_id='{c}' AND kind='stage'"
            ),
            "42501",
        ),
    ];
    for (who, (sql, code)) in [&d.mgr, &d.reader, &d.mgr, &d.mgr, &d.mgr, &d.mgr]
        .into_iter()
        .zip(attempts.iter())
    {
        refused_with(f.ct_statement(&t, who, sql).await, code);
    }
    // Funções internas não respondem ao papel de execução.
    for sql in [
        format!("SELECT canteiro.contract_stages_ready('{t}','{c}')"),
        format!("SELECT count(*) FROM canteiro.contract_stage_map('{t}','{c}')"),
    ] {
        refused_with(f.ct_statement(&t, &d.mgr, &sql).await, "42501");
    }

    // Retirar a obra leva a estrutura junto; incluir de novo fotografa outra vez.
    let det = f.ct_detail(&d.mgr, &c).await;
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            link_id: det.works[0].id.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}'"
        ))
        .await,
        0
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.stages.groups.is_empty());
}

/// Escolha aprovada pelo fluxo real das cotações (SRV-1 a 90,00 e SRV-2 a 8,00, do
/// segundo fornecedor); devolve a cotação.
async fn gs_choice(f: &Fixture, d: &Desk2) -> String {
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
    let det = f.qdetail(&d.b.buyer, &id).await;
    let dec = det.decisions[0].clone();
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
    id
}

async fn gs_add_choice(f: &Fixture, d: &Desk2, c: &str) -> Result<ContractResponse, AuthError> {
    let det = f.ct_detail(&d.mgr, c).await;
    let o = det
        .base_options
        .iter()
        .find(|o| o.base_kind == "supplier_choice")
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
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn global_stages_from_supplier_choice_follow_the_quoted_structure() {
    Box::pin(global_stages_from_supplier_choice_follow_the_quoted_structure_body()).await;
}

/// Revisões 024-fix e 025, I-1: base em escolha de fornecedor com duas etapas, uma
/// subetapa e um grupo sem item cotado; a revisão cotada devolvida, editada e finalizada de
/// novo depois da inclusão faz a obra deixar de valer, e a escolha não entra de novo.
#[allow(clippy::too_many_lines)]
async fn global_stages_from_supplier_choice_follow_the_quoted_structure_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("gs3")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let rev = d.b.revision.clone();
    // Antes da cotação: segunda etapa com uma subetapa (SRV-2 vai para ela) e um grupo sem
    // item, fora do que é cotado.
    let (group, service_group, canteiro): (Uuid, Uuid, Uuid) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT g.id, g.service_group_id, st.id FROM canteiro.budget_nodes g JOIN canteiro.budget_nodes st ON st.parent_id = g.id WHERE g.revision_id='{rev}' AND g.kind='group' AND st.kind='stage'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let (stage2, sub) = (Uuid::new_v4(), Uuid::new_v4());
    let a = s.admin.id;
    f.sql(&format!("
        INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,title,created_by) VALUES('{t}','{stage2}','{rev}','stage','{group}',80,'Estrutura fictícia','{a}');
        INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,title,created_by) VALUES('{t}','{sub}','{rev}','substage','{stage2}',1,'Subetapa fictícia','{a}');
        INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,position,service_group_id,title,created_by) VALUES('{t}',gen_random_uuid(),'{rev}','group',92,'{service_group}','Grupo não cotado fictício','{a}');
        UPDATE canteiro.budget_items SET node_id='{sub}' WHERE revision_id='{rev}' AND code='SRV-2';"))
        .await;
    let id = Box::pin(gs_choice(&f, &d)).await;
    f.grant_on(
        s,
        &s.scope,
        &d.mgr,
        Role::Budgeter,
        vec![Action::ManageQuotation],
        "0",
    )
    .await;
    let c = s.contract.clone();
    f.ct_x(
        &d.mgr,
        ContractCommand::Create {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            perspective: "expense".into(),
            kind: "construction".into(),
            regime: "global_price".into(),
            object: "Construção fictícia por etapas cotadas".into(),
        },
    )
    .await
    .unwrap();
    let mut cover = f.ready_cover(&d, "").await;
    cover.perspective = "expense".into();
    cover.regime = "global_price".into();
    cover.counterparty_id = d.b.p2.clone();
    f.ct_save(&d.mgr, &c, cover.clone()).await.unwrap();
    Box::pin(gs_add_choice(&f, &d, &c)).await.unwrap();
    cover.declared_value = "384.00".into();
    f.ct_save(&d.mgr, &c, cover).await.unwrap();

    // Estrutura da escolha: só o grupo com item cotado, com as duas etapas; o item da
    // subetapa conta para a etapa de cima; preços da proposta.
    let det = f.ct_detail(&d.mgr, &c).await;
    let st = det.stages.clone();
    assert_eq!(st.groups.len(), 1, "{:?}", st.groups);
    assert!(st.groups[0].loose_items.is_empty());
    let found: Vec<(&str, &str, &str)> = st.groups[0]
        .stages
        .iter()
        .map(|x| (x.title.as_str(), x.base.as_str(), x.weight.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("Canteiro", "R$ 360,00", "93,75%"),
            ("Estrutura fictícia", "R$ 24,00", "6,25%")
        ]
    );
    assert_eq!(st.total, "R$ 384,00");
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}' AND title='Grupo não cotado fictício'"
        ))
        .await,
        0
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stage_items x JOIN canteiro.contract_stages st ON st.id = x.stage_id WHERE x.contract_id='{c}' AND st.source_node_id IN ('{canteiro}','{stage2}')"
        ))
        .await,
        2
    );
    for x in st.groups[0].stages.clone() {
        f.gs_criterion(&d.mgr, &c, &x, "Etapa conferida e aceita pela fiscalização")
            .await
            .unwrap();
    }
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.missing.is_empty(), "{:?}", det.missing);

    // A revisão cotada volta para conferência (o contrato ainda é rascunho), o item muda de
    // etapa e a revisão é finalizada de novo: a cotação não fica obsoleta (o escopo é o
    // mesmo), mas a obra do contrato deixa de valer e o envio é recusado.
    f.rx(
        &d.b.d.first,
        &d.b.d.budget,
        ReviewStep::Return {
            reason: "Revisão fictícia devolvida para mudar a etapa".into(),
        },
    )
    .await
    .unwrap();
    f.sql(&format!(
        "UPDATE canteiro.budget_items SET node_id='{canteiro}' WHERE revision_id='{rev}' AND code='SRV-2';"
    ))
    .await;
    let (_, step) = f.seen(&d.b.d.s.second, &d.b.d.budget, false).await;
    f.rx(&d.b.d.s.second, &d.b.d.budget, step).await.unwrap();
    assert!(!f.qdetail(&d.b.buyer, &id).await.stale);
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.missing
            .iter()
            .any(|m| m.contains("revisão cotada devolvida")),
        "{:?}",
        det.missing
    );
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");
    let send = format!(
        "UPDATE canteiro.contracts SET state='submitted', submitted_by='{0}', version=version+1, updated_by='{0}' WHERE id='{c}'",
        d.mgr.id
    );
    refused_with(f.ct_statement(&t, &d.mgr, &send).await, "não está pronto");
    // A obra fotografada antes continua com a estrutura cotada.
    assert_eq!(
        f.ct_detail(&d.mgr, &c).await.stages.groups[0].stages.len(),
        2
    );

    // Retirada, a escolha não entra de novo: na aplicação e direto no banco.
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            link_id: det.works[0].id.clone(),
        },
    )
    .await
    .unwrap();
    // Revisão 025-fix, m5: a opção aparece marcada como indisponível, com a saída.
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.base_options
            .iter()
            .any(|o| o.base_kind == "supplier_choice" && o.label.contains("indisponível")),
        "{:?}",
        det.base_options
    );
    error(
        Box::pin(gs_add_choice(&f, &d, &c)).await,
        "contract_choice_origin_changed",
    );
    let decision: Uuid = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM canteiro.quotation_decisions WHERE request_id='{id}' AND state='approved'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let insert = format!(
        "INSERT INTO canteiro.contract_works(tenant_id,id,contract_id,work_id,budget_id,base_kind,base_id,base_amount,created_by) VALUES('{t}',gen_random_uuid(),'{c}','{}','{}','supplier_choice','{decision}',384.00,'{}')",
        s.work, d.b.d.budget, d.mgr.id
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert).await,
        "voltou para conferência ou foi desaprovada depois da cotação",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn global_stages_regime_switch_guards_and_reinclusion() {
    Box::pin(global_stages_regime_switch_guards_and_reinclusion_body()).await;
}

/// Revisão 025: troca para preço global com incidência já gravada (m2), ramos das guardas
/// do banco com o privilégio concedido no teste (m3) e nova inclusão da obra (m3).
#[allow(clippy::too_many_lines)]
async fn global_stages_regime_switch_guards_and_reinclusion_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("gs4")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let c = Box::pin(draft(&f, &d)).await;
    f.ct_justify(&d.mgr, &c).await;

    // m2: incidência gravada em preço unitário; a troca para preço global no rascunho
    // deixa a pendência da incidência, e o envio é recusado até retirá-la.
    let det = f.ct_detail(&d.mgr, &c).await;
    let work = det.services.works[0].work_id.clone();
    let title = det.services.titles[0].value.clone();
    let mut inc = incidence(&title, "ADM-1", "10", &work, "100");
    inc.titles = vec![title.clone()];
    f.cs_save(&d.mgr, &c, "", inc).await.unwrap();
    f.gs_cover(&d, &c, "global_price", "585.20").await;
    let det = f.ct_detail(&d.mgr, &c).await;
    for x in det.stages.groups[0].stages.clone() {
        f.gs_criterion(&d.mgr, &c, &x, "Etapa conferida e aceita pela fiscalização")
            .await
            .unwrap();
    }
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.stages
            .issues
            .iter()
            .any(|m| m.contains("incidência(s) percentual(is)")),
        "{:?}",
        det.stages.issues
    );
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");
    let send = format!(
        "UPDATE canteiro.contracts SET state='submitted', submitted_by='{0}', version=version+1, updated_by='{0}' WHERE id='{c}'",
        d.mgr.id
    );
    refused_with(f.ct_statement(&t, &d.mgr, &send).await, "não está pronto");
    let one = det.services.incidences[0].id.clone();
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveIncidence {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            incidence_id: one,
        },
    )
    .await
    .unwrap();
    f.gs_cover(&d, &c, "global_price", "532.00").await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.missing.is_empty(), "{:?}", det.missing);

    // m3: com o privilégio concedido só neste banco de teste, cada ramo da guarda recusa
    // com o próprio texto (sem o privilégio, a recusa viria antes, do privilégio).
    let m = d.mgr.id;
    f.sql(&format!(
        "GRANT INSERT, UPDATE, DELETE ON canteiro.contract_stages, canteiro.contract_stage_items TO {}",
        f.runtime
    ))
    .await;
    let attempts = [
        (
            format!(
                "UPDATE canteiro.contract_stages SET base_amount=1, version=version+1, updated_by='{m}' WHERE contract_id='{c}' AND kind='stage'"
            ),
            "não mudam; só o critério de entrega muda",
        ),
        (
            format!(
                "INSERT INTO canteiro.contract_stages(tenant_id,id,contract_id,contract_work_id,work_id,kind,position,group_code,title,source_revision_id,source_node_id,base_amount,created_by,updated_by) SELECT tenant_id,gen_random_uuid(),contract_id,contract_work_id,work_id,'group',99,group_code,'Grupo digitado',source_revision_id,source_node_id,0,'{m}','{m}' FROM canteiro.contract_stages WHERE contract_id='{c}' LIMIT 1"
            ),
            "vêm só da base incluída no rascunho",
        ),
        (
            format!(
                "DELETE FROM canteiro.contract_stages WHERE contract_id='{c}' AND kind='stage'"
            ),
            "sai do rascunho só junto com a obra",
        ),
        (
            format!(
                "INSERT INTO canteiro.contract_stage_items(tenant_id,service_id,stage_id,contract_id) SELECT tenant_id,service_id,stage_id,contract_id FROM canteiro.contract_stage_items WHERE contract_id='{c}' LIMIT 1"
            ),
            "entra na etapa só pela fotografia",
        ),
        (
            format!(
                "UPDATE canteiro.contract_stage_items SET stage_id=stage_id WHERE contract_id='{c}'"
            ),
            "não muda de etapa",
        ),
        (
            format!("DELETE FROM canteiro.contract_stage_items WHERE contract_id='{c}'"),
            "sai da etapa só junto com a obra",
        ),
    ];
    for (sql, part) in &attempts {
        refused_with(f.ct_statement(&t, &d.mgr, sql).await, part);
    }
    f.sql(&format!(
        "REVOKE INSERT, UPDATE, DELETE ON canteiro.contract_stages, canteiro.contract_stage_items FROM {}",
        f.runtime
    ))
    .await;

    // m3: retirada e incluída de novo, a obra traz outra fotografia da mesma base, com os
    // critérios em branco.
    let before = f
        .cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}'"
        ))
        .await;
    let old_link = det.works[0].id.clone();
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            link_id: old_link.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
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
            contract_id: c.clone(),
            expected_version: det.version,
            work_id: o.work_id,
            budget_id: o.budget_id,
            base_kind: o.base_kind,
            base_id: o.base_id,
        },
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_ne!(det.works[0].id, old_link);
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}'"
        ))
        .await,
        before
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stages WHERE contract_id='{c}' AND criterion IS NOT NULL"
        ))
        .await,
        0
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_stage_items WHERE contract_id='{c}'"
        ))
        .await,
        2
    );
    assert!(
        det.stages.groups[0].stages[0]
            .issues
            .iter()
            .any(|m| m == "sem critério de entrega")
    );
    // Revisão 025, m1: obra sem estrutura fotografada (como as incluídas antes da 0047,
    // simuladas aqui apagando a estrutura direto no teste) pede nova inclusão, não mudança
    // no orçamento.
    f.sql(&format!(
        "DELETE FROM canteiro.contract_stage_items WHERE contract_id='{c}'; DELETE FROM canteiro.contract_stages WHERE contract_id='{c}' AND kind='stage'; DELETE FROM canteiro.contract_stages WHERE contract_id='{c}';"
    ))
    .await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.stages.issues.len(), 1, "{:?}", det.stages.issues);
    assert!(
        det.stages.issues[0].contains("foi incluída antes da estrutura por etapas")
            && det.stages.issues[0].contains("retire a obra e inclua de novo"),
        "{:?}",
        det.stages.issues
    );
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");
    // Revisão 025-fix, m5: num contrato formalizado assim (estado montado direto, sem
    // gatilhos, como os formalizados antes da 0047), a pendência não oferece a nova
    // inclusão, que não existe depois da formalização.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.contracts SET state='formalized', execution_status='not_started', formalized_at=clock_timestamp(), formalized_by='{0}', formalization_grant_id=gen_random_uuid(), formalization_grant_version=1 WHERE id='{c}'; COMMIT;",
        d.formal.id
    )))
    .execute(&f.admin)
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.stages.issues.len(), 1, "{:?}", det.stages.issues);
    assert!(
        det.stages.issues[0].contains("formalizado antes da estrutura por etapas")
            && !det.stages.issues[0].contains("retire a obra"),
        "{:?}",
        det.stages.issues
    );
    f.close().await;
}

async fn qo_text(f: &Fixture, sql: &str) -> String {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&f.admin)
        .await
        .unwrap()
}

/// Cotação até a escolha proposta (pendente), com os mesmos preços de `gs_choice`;
/// devolve a cotação.
async fn qo_pending(f: &Fixture, d: &Desk2) -> String {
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
    id
}

fn qo_decide(
    id: &str,
    dec: &DecisionView,
    hash: &str,
    approve: bool,
    ctx: QuotationContext,
) -> QuotationCommand {
    QuotationCommand::Decide {
        context: ctx,
        request_id: id.into(),
        decision_id: dec.id.clone(),
        expected_version: dec.version,
        approve,
        reason: if approve {
            String::new()
        } else {
            "Escolha fictícia recusada porque a origem mudou".into()
        },
        comparison_hash: hash.into(),
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quotation_origin_returned_is_announced_and_blocks_the_choice() {
    Box::pin(quotation_origin_returned_is_announced_and_blocks_the_choice_body()).await;
}

/// Revisão 025-fix, I-1: a conferência avisa antes de devolver a origem de cotação em
/// andamento; devolvida e finalizada de novo sem mudança, a cotação mostra que a origem
/// mudou, a escolha pendente não é aprovada (aplicação e banco) e a saída anunciada
/// (recusar e cancelar, ou nova cotação) funciona; m1, a hora de criação é do banco.
#[allow(clippy::too_many_lines)]
async fn quotation_origin_returned_is_announced_and_blocks_the_choice_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("qo1")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let id = Box::pin(qo_pending(&f, &d)).await;
    // m1: a hora de criação gravada pelo papel de execução vem do relógio do banco. A
    // divisão por zero só acontece, na execução, se a hora gravada for a do banco (a
    // divisão não é constante, então o planejador não a avalia antes).
    let ahead = f
        .cs_count(&format!(
            "SELECT count(*) FROM canteiro.quotation_requests WHERE id='{id}' AND created_at > clock_timestamp()"
        ))
        .await;
    assert_eq!(ahead, 0);
    let future = format!(
        "INSERT INTO canteiro.quotation_requests(tenant_id,id,budget_id,variation_id,revision_id,revision_sequence,scope_hash,title,criteria,hide_internal_prices,created_by,updated_by,created_at) SELECT tenant_id,'{0}',budget_id,variation_id,revision_id,revision_sequence,scope_hash,'Cotação fictícia com data futura',criteria,hide_internal_prices,'{1}','{1}','2099-01-01' FROM canteiro.quotation_requests WHERE id='{id}'; SELECT CASE WHEN created_at < '2099-01-01' THEN 1/(extract(year FROM created_at)::int - extract(year FROM created_at)::int) END FROM canteiro.quotation_requests WHERE id='{0}'",
        Uuid::new_v4(),
        d.b.buyer.id
    );
    refused_with(f.ct_statement(&t, &d.b.buyer, &future).await, "22012");
    // A conferência avisa antes do ato.
    let rev = f.revision(&d.b.d.first, &d.b.d.budget).await;
    assert!(review_of(&rev).can_return);
    assert!(
        review_of(&rev)
            .notes
            .iter()
            .any(|n| n.contains("origem de cotação em andamento ou de escolha pendente")),
        "{:?}",
        review_of(&rev).notes
    );
    // Quem não confere nem aprova o orçamento não tem a resposta do banco.
    let quoted = format!(
        "SELECT count(*) FROM (SELECT canteiro.budget_revision_quoted('{t}','{}','{}') AS x) q WHERE x",
        d.b.d.budget, d.b.revision
    );
    assert_eq!(f.ct_seen(&t, &d.b.d.first, &quoted).await, 1);
    assert_eq!(f.ct_seen(&t, &d.b.r1, &quoted).await, 0);
    let back = f
        .rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Return {
                reason: "Revisão fictícia devolvida sem mudança de escopo".into(),
            },
        )
        .await
        .unwrap();
    assert!(
        back.message
            .contains("a escolha dessa cotação não vira mais contrato"),
        "{}",
        back.message
    );
    let (_, step) = f.seen(&d.b.d.s.second, &d.b.d.budget, false).await;
    f.rx(&d.b.d.s.second, &d.b.d.budget, step).await.unwrap();
    // A cotação mostra a mudança; a escolha não fica pronta nem é aprovada.
    let det = f.qdetail(&d.b.buyer, &id).await;
    assert!(!det.stale && det.origin_changed);
    assert!(!det.decisions[0].ready_for_contract);
    assert!(f.qdetail(&d.b.chooser, &id).await.origin_changed);
    let cmp = det.comparison.clone().unwrap();
    let dec = det.decisions[0].clone();
    let Err(e) = f
        .qx(
            &d.b.chooser,
            qo_decide(&id, &dec, &cmp.hash, true, f.qctx(&d.b.chooser).await),
        )
        .await
    else {
        panic!("a escolha com origem devolvida não devia ser aprovada");
    };
    assert_eq!(e.code(), "quotation_origin_changed");
    assert!(
        e.message().contains("Recuse a escolha pendente") && e.message().contains("nova cotação"),
        "{}",
        e.message()
    );
    let grant: String = qo_text(
            &f,
            &format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND 'approve_supplier_selection'=ANY(actions) ORDER BY id LIMIT 1",
            d.b.chooser.id
        ))
        .await;
    let approve = format!(
        "UPDATE canteiro.quotation_decisions SET state='approved', decided_by='{0}', decision_grant_id='{grant}', decision_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant}'), version=version+1 WHERE id='{1}'",
        d.b.chooser.id, dec.id
    );
    refused_with(
        f.ct_statement(&t, &d.b.chooser, &approve).await,
        "a escolha não é aprovada",
    );
    // A saída anunciada: recusar a escolha e cancelar a cotação.
    f.qx(
        &d.b.chooser,
        qo_decide(&id, &dec, &cmp.hash, false, f.qctx(&d.b.chooser).await),
    )
    .await
    .unwrap();
    let det = f.qdetail(&d.b.buyer, &id).await;
    f.qx(
        &d.b.buyer,
        QuotationCommand::Cancel {
            context: f.qctx(&d.b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            reason: "Cotação fictícia cancelada porque a origem mudou".into(),
        },
    )
    .await
    .unwrap();
    // Nova cotação depois da devolução: a origem vale para ela.
    let fresh = Box::pin(f.opened(&d.b, false)).await;
    assert!(!f.qdetail(&d.b.buyer, &fresh).await.origin_changed);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quotation_origin_unapproved_after_choice_is_announced() {
    Box::pin(quotation_origin_unapproved_after_choice_is_announced_body()).await;
}

/// Revisão 025-fix, I-1 e m5: desaprovar a origem depois da escolha aprovada (ramo da
/// desaprovação) é avisado antes, derruba a escolha e a saída é nova cotação.
async fn quotation_origin_unapproved_after_choice_is_announced_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("qo2")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let id = Box::pin(gs_choice(&f, &d)).await;
    let dec: String = qo_text(
            &f,
            &format!(
            "SELECT id::text FROM canteiro.quotation_decisions WHERE request_id='{id}' AND state='approved'"
        ))
        .await;
    assert!(f.qdetail(&d.b.buyer, &id).await.decisions[0].ready_for_contract);
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    // A conferência exposta da 0048 (ramo da desaprovação de `quotation_origin_intact`),
    // lida por quem conduz a cotação.
    let intact = format!(
        "SELECT count(*) FROM (SELECT canteiro.contract_choice_origin_intact('{t}','{dec}') AS x) q WHERE x"
    );
    assert_eq!(f.ct_seen(&t, &d.b.buyer, &intact).await, 1);
    let rev = f.revision(&d.b.d.first, &d.b.d.budget).await;
    assert!(review_of(&rev).can_unapprove, "{:?}", review_of(&rev).notes);
    assert!(
        review_of(&rev)
            .notes
            .iter()
            .any(|n| n.contains("origem de cotação em andamento ou de escolha pendente")),
        "{:?}",
        review_of(&rev).notes
    );
    let back = f
        .rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Unapprove {
                reason: "Valor revisto pelo cliente fictício".into(),
            },
        )
        .await
        .unwrap();
    assert!(
        back.message
            .contains("a escolha dessa cotação não vira mais contrato"),
        "{}",
        back.message
    );
    assert_eq!(f.ct_seen(&t, &d.b.buyer, &intact).await, 0);
    let det = f.qdetail(&d.b.buyer, &id).await;
    assert!(det.origin_changed);
    assert!(!det.decisions[0].ready_for_contract);
    f.close().await;
}

// Issue 26: cronograma contratual e versões de planejamento.
/// Revisão 026-fix, m1: a aprovação da escolha trava a revisão de origem antes de conferir.
/// Uma transação trava a revisão como a devolução faz e grava o ato de devolução; a
/// aprovação, em paralelo pelo papel de execução, espera e depois vê o ato e é recusada.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quotation_choice_approval_waits_for_a_concurrent_return_of_the_origin() {
    Box::pin(quotation_choice_approval_waits_for_a_concurrent_return_of_the_origin_body()).await;
}

async fn quotation_choice_approval_waits_for_a_concurrent_return_of_the_origin_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("qo5")).await;
    let t = d.b.d.s.company.clone();
    let id = Box::pin(qo_pending(&f, &d)).await;
    let dec = f.qdetail(&d.b.buyer, &id).await.decisions[0].clone();
    let grant: String = qo_text(
        &f,
        &format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND 'approve_supplier_selection'=ANY(actions) ORDER BY id LIMIT 1",
            d.b.chooser.id
        ),
    )
    .await;
    let approve = format!(
        "UPDATE canteiro.quotation_decisions SET state='approved', decided_by='{0}', decision_grant_id='{grant}', decision_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant}'), version=version+1 WHERE id='{1}'",
        d.b.chooser.id, dec.id
    );
    let rev = d.b.revision.clone();
    let mut a = f.admin.begin().await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SELECT 1 FROM canteiro.budget_revisions WHERE id='{rev}' FOR UPDATE"
    )))
    .execute(&mut *a)
    .await
    .unwrap();
    let pause = std::time::Duration::from_millis(1500);
    let approving = async {
        let begin = std::time::Instant::now();
        let r = f.ct_statement(&t, &d.b.chooser, &approve).await;
        (r, begin.elapsed())
    };
    let returning = async {
        tokio::time::sleep(pause).await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica; INSERT INTO canteiro.budget_review_acts(tenant_id,id,budget_id,revision_id,action,revision_version,reason,actor_id) SELECT tenant_id,gen_random_uuid(),budget_id,id,'return',version+1000,'Devolução fictícia concorrente','{}' FROM canteiro.budget_revisions WHERE id='{rev}'",
            d.b.d.first.id
        )))
        .execute(&mut *a)
        .await
        .unwrap();
        a.commit().await.unwrap();
    };
    let ((refusal, waited), ()) = tokio::join!(approving, returning);
    refused_with(refusal, "a escolha não é aprovada");
    assert!(
        waited >= pause,
        "a aprovação devia esperar a devolução: {waited:?}"
    );
    f.close().await;
}

#[path = "contract_schedules_tests.rs"]
mod contract_schedules_tests;
