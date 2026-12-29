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
