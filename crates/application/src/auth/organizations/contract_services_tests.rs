//! Issue 24: serviços contratados e orçamento de referência com papéis reais e banco
//! isolado. Cobre os critérios de aceite (fotografia separada do orçamento e do catálogo,
//! nas duas camadas; rastreio do item até a revisão; item sem unidade, sem preço ou sem
//! origem justificada impede formalizar, no servidor e no banco; incidência sem incluir a
//! si mesma, sem ciclo, com lista versionada, exclusões e rateio de 100%; dimensões só
//! na mesma unidade; formalizado é definitivo; revisão marcada como vinculada a contrato),
//! além de empresa errada, pessoa sem vínculo, versão antiga, chave repetida e instrução
//! direta pelo papel de execução.
use super::*;

/// Contrato de receita em rascunho com a revisão aprovada como base da obra.
async fn draft(f: &Fixture, d: &Desk2) -> String {
    let s = &d.b.d.s;
    let c = s.contract.clone();
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    f.ct_x(
        &d.mgr,
        ContractCommand::Create {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            perspective: "revenue".into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Construção fictícia do bloco C".into(),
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
    c
}

fn incidence(title: &str, code: &str, rate: &str, work: &str, share: &str) -> IncidenceInput {
    IncidenceInput {
        title_code: title.into(),
        title_name: "Despesas indiretas fictícias".into(),
        code: code.into(),
        description: format!("Incidência fictícia {code}"),
        unit: "un".into(),
        rate: rate.into(),
        titles: vec![],
        excluded: vec![],
        included: vec![],
        shares: vec![ShareInput {
            work_id: work.into(),
            percent: share.into(),
        }],
    }
}

impl Fixture {
    async fn cs_save(
        &self,
        p: &Person,
        c: &str,
        id: &str,
        input: IncidenceInput,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, c).await.version;
        self.ct_x(
            p,
            ContractCommand::SaveIncidence {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: v,
                incidence_id: id.into(),
                incidence: Box::new(input),
            },
        )
        .await
    }
    async fn cs_dimension(
        &self,
        p: &Person,
        c: &str,
        unit: &str,
        quantity: &str,
    ) -> Result<ContractResponse, AuthError> {
        let det = self.ct_detail(p, c).await;
        self.ct_x(
            p,
            ContractCommand::SaveDimension {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: det.version,
                link_id: det.services.works[0].link_id.clone(),
                unit: unit.into(),
                quantity: quantity.into(),
            },
        )
        .await
    }
    async fn cs_count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_services_snapshot_incidences_and_formalization_follow_the_rules() {
    Box::pin(contract_services_snapshot_incidences_and_formalization_follow_the_rules_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn contract_services_snapshot_incidences_and_formalization_follow_the_rules_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("cs1")).await;
    let s = &d.b.d.s;
    let c = Box::pin(draft(&f, &d)).await;
    let base = d.b.revision.clone();

    // Fotografia da base: itens, totais e rastreio até a revisão aprovada.
    let det = f.ct_detail(&d.mgr, &c).await;
    let sv = det.services.clone();
    assert_eq!(sv.ruleset, "C360-CONTRATO-SERVICOS-1");
    assert_eq!(sv.works.len(), 1);
    let w = &sv.works[0];
    let codes: Vec<&str> = w.items.iter().map(|i| i.code.as_str()).collect();
    assert_eq!(codes, ["SRV-1", "SRV-2"]);
    let totals: Vec<&str> = w.items.iter().map(|i| i.total.as_str()).collect();
    assert_eq!(totals, ["R$ 502,00", "R$ 30,00"]);
    assert!(w.reconciled && w.total == "R$ 532,00", "{w:?}");
    assert_eq!(w.participation, "100,00%");
    assert_eq!(det.values.calculated, "R$ 532,00");
    let first = &w.items[0];
    assert!(
        first.origin.contains("revisão 1") && first.origin.contains("preço digitado"),
        "{}",
        first.origin
    );
    assert!(!first.price_date.is_empty() && !first.unit.is_empty());
    assert_eq!(first.issues, ["origem sem justificativa"]);
    assert_eq!(sv.pending_notes.len(), 2);
    let title = sv.titles[0].value.clone();
    let work = w.work_id.clone();

    // Mudança posterior no orçamento (mesmo na fonte) não altera o item contratado, nem
    // no banco nem na ficha.
    f.sql(&format!(
        "UPDATE canteiro.budget_items SET unit_price=999, line_total=trunc(quantity*999,2) WHERE revision_id='{base}'"
    ))
    .await;
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.budget_items WHERE revision_id='{base}' AND unit_price=999"
        ))
        .await,
        2
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_services WHERE contract_id='{c}' AND unit_price IN (125.50, 10.00)"
        ))
        .await,
        2
    );
    let again = f.ct_detail(&d.mgr, &c).await.services.works[0].clone();
    assert_eq!(again.items, w.items);

    // Justificativa da origem: só o gestor, no rascunho, com texto suficiente.
    let justify = |ctx: ContractContext, v: i64, ids: Vec<String>, note: &str| {
        ContractCommand::JustifyOrigins {
            context: ctx,
            contract_id: c.clone(),
            expected_version: v,
            service_ids: ids,
            note: note.into(),
        }
    };
    let ids = sv.pending_notes.clone();
    error(
        f.ct_x(
            &d.mgr,
            justify(f.ct_ctx(&d.mgr).await, det.version, ids.clone(), "curta"),
        )
        .await,
        "invalid_input",
    );
    error(
        f.ct_x(
            &d.mgr,
            justify(
                f.ct_ctx(&d.mgr).await,
                det.version - 1,
                ids.clone(),
                "Cotação avulsa fictícia arquivada",
            ),
        )
        .await,
        "version_conflict",
    );
    error(
        f.ct_x(
            &d.reader,
            justify(
                f.ct_ctx(&d.reader).await,
                det.version,
                ids.clone(),
                "Cotação avulsa fictícia arquivada",
            ),
        )
        .await,
        "contract_manage_denied",
    );
    error(
        f.ct_x(
            &d.mgr,
            justify(
                f.ct_ctx(&d.mgr).await,
                det.version,
                vec![Uuid::new_v4().to_string()],
                "Cotação avulsa fictícia arquivada",
            ),
        )
        .await,
        "contract_service_missing",
    );
    let key = Uuid::new_v4();
    let good = justify(
        f.ct_ctx(&d.mgr).await,
        det.version,
        ids.clone(),
        "Cotação avulsa fictícia arquivada",
    );
    f.ct_keyed(&d.mgr, good.clone(), key).await.unwrap();
    assert!(f.ct_keyed(&d.mgr, good, key).await.unwrap().replayed);
    error(
        f.ct_keyed(
            &d.mgr,
            justify(
                f.ct_ctx(&d.mgr).await,
                det.version,
                ids,
                "Outra justificativa fictícia",
            ),
            key,
        )
        .await,
        "operation_key_reused",
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.services.pending_notes.is_empty());
    assert_eq!(
        det.services.works[0].items[0].note,
        "Cotação avulsa fictícia arquivada"
    );
    assert!(det.services.works[0].items[0].issues.is_empty());

    // Incidência percentual (cálculos 5.1): base nos títulos elegíveis, valor truncado.
    let mut sup = incidence("ADM", "INC-1", "10", &work, "100");
    sup.titles = vec![title.clone()];
    let mut wrong = sup.clone();
    wrong.rate = "0".into();
    error(f.cs_save(&d.mgr, &c, "", wrong).await, "invalid_input");
    let mut wrong = sup.clone();
    wrong.shares[0].percent = "90".into();
    let e = f.cs_save(&d.mgr, &c, "", wrong).await.unwrap_err();
    assert!(e.message().contains("soma 90%"), "{}", e.message());
    let mut wrong = sup.clone();
    wrong.titles = vec!["NAO-EXISTE".into()];
    error(f.cs_save(&d.mgr, &c, "", wrong).await, "invalid_input");
    error(
        f.cs_save(&d.reader, &c, "", sup.clone()).await,
        "contract_manage_denied",
    );
    let done = f.cs_save(&d.mgr, &c, "", sup.clone()).await.unwrap();
    assert!(done.message.contains("R$ 53,20"), "{}", done.message);
    let det = f.ct_detail(&d.mgr, &c).await;
    let one = det.services.incidences[0].clone();
    assert_eq!(
        (one.base.as_str(), one.total.as_str()),
        ("R$ 532,00", "R$ 53,20")
    );
    assert_eq!(one.list_version, 1);
    assert_eq!(one.shares[0].amount, "R$ 53,20");
    assert_eq!(det.values.calculated, "R$ 585,20");
    // A própria incidência não entra na base.
    let mut own = sup.clone();
    own.included = vec![one.id.clone()];
    error(f.cs_save(&d.mgr, &c, &one.id, own).await, "invalid_input");
    // Outra incidência só entra quando escolhida; ciclo é recusado.
    let mut adm = incidence("ADM", "INC-2", "5", &work, "100");
    adm.titles = vec![title.clone()];
    adm.included = vec![one.id.clone()];
    f.cs_save(&d.mgr, &c, "", adm).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    let two = det.services.incidences[1].clone();
    assert_eq!(
        (two.base.as_str(), two.total.as_str()),
        ("R$ 585,20", "R$ 29,26")
    );
    let mut cycle = sup.clone();
    cycle.included = vec![two.id.clone()];
    let e = f.cs_save(&d.mgr, &c, &one.id, cycle).await.unwrap_err();
    assert!(e.message().contains("ciclo"), "{}", e.message());
    // Exclusão de item: nova versão da lista; quem inclui esta é recalculada.
    let srv2 = det.services.works[0].items[1].id.clone();
    let mut excl = sup.clone();
    excl.excluded = vec![srv2.clone()];
    f.cs_save(&d.mgr, &c, &one.id, excl).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    let (one, two) = (
        det.services.incidences[0].clone(),
        det.services.incidences[1].clone(),
    );
    assert_eq!(
        (one.base.as_str(), one.total.as_str()),
        ("R$ 502,00", "R$ 50,20")
    );
    assert_eq!(one.list_version, 2);
    assert_eq!(one.input.excluded, [srv2]);
    assert_eq!(
        (two.base.as_str(), two.total.as_str()),
        ("R$ 582,20", "R$ 29,11")
    );
    // A versão anterior da lista fica preservada.
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_incidence_bases WHERE incidence_id='{}' AND list_version=1",
            one.id
        ))
        .await,
        1
    );
    error(
        f.ct_x(
            &d.mgr,
            ContractCommand::RemoveIncidence {
                context: f.ct_ctx(&d.mgr).await,
                contract_id: c.clone(),
                expected_version: det.version,
                incidence_id: one.id.clone(),
            },
        )
        .await,
        "contract_incidence_included",
    );
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveIncidence {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            incidence_id: two.id.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.services.incidences.len(), 1);
    assert_eq!(det.values.calculated, "R$ 582,20");

    // Dimensões da obra: só somam na mesma unidade.
    f.cs_dimension(&d.mgr, &c, "km", "2").await.unwrap();
    f.cs_dimension(&d.mgr, &c, "m²", "150.5").await.unwrap();
    error(f.cs_dimension(&d.mgr, &c, "km", "0").await, "invalid_input");
    error(
        f.cs_dimension(&d.mgr, &c, "légua", "1").await,
        "invalid_input",
    );
    f.cs_dimension(&d.mgr, &c, "km", "5").await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.services.dimension_totals, ["5 km", "150,5 m²"]);
    f.cs_dimension(&d.mgr, &c, "m²", "").await.unwrap();
    assert_eq!(
        f.ct_detail(&d.mgr, &c).await.services.dimension_totals,
        ["5 km"]
    );

    // Valor informado igual ao calculado (itens mais incidência): envia e formaliza.
    f.ct_save(&d.mgr, &c, f.ready_cover(&d, "582.20").await)
        .await
        .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.missing.is_empty(), "{:?}", det.missing);
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    let locked = f.cs_save(&d.mgr, &c, "", sup.clone()).await;
    error(locked, "contract_locked");
    error(
        f.cs_dimension(&d.mgr, &c, "km", "7").await,
        "contract_locked",
    );
    f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    let det = f.ct_detail(&d.formal, &c).await;
    assert_eq!(det.state, "formalized");
    assert_eq!(det.services.total, "R$ 582,20");
    assert!(det.services.units.is_empty() && det.services.pending_notes.is_empty());
    assert!(det.services.balance.contains("582,20"));
    // A revisão base passa a constar como vinculada a contrato.
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.budget_revisions WHERE id='{base}' AND contract_linked"
        ))
        .await,
        1
    );
    // Formalizado é definitivo: nada muda pela aplicação nem pelo banco.
    error(
        f.cs_dimension(&d.mgr, &c, "km", "9").await,
        "contract_locked",
    );
    let t = s.company.clone();
    for sql in [
        format!(
            "UPDATE canteiro.contract_services SET origin_note='Outra origem fictícia', version=version+1 WHERE contract_id='{c}' AND kind='priced'"
        ),
        format!(
            "UPDATE canteiro.contract_services SET rate=1, version=version+1 WHERE contract_id='{c}' AND kind='incidence'"
        ),
        format!(
            "DELETE FROM canteiro.contract_services WHERE contract_id='{c}' AND kind='incidence'"
        ),
        format!(
            "DELETE FROM canteiro.contract_work_dimensions WHERE contract_work_id IN (SELECT id FROM canteiro.contract_works WHERE contract_id='{c}')"
        ),
    ] {
        refused_with(f.ct_statement(&t, &d.mgr, &sql).await, "42501");
    }
    // Trilha: atos classificados; a justificativa fica visível a quem gere o contrato.
    let seen = trail(&f, &d.mgr).await;
    for label in [
        "Origem de itens contratados justificada",
        "Incidência percentual gravada",
        "Incidência percentual retirada",
        "Dimensão da obra do contrato gravada",
    ] {
        assert!(seen.contains(label), "{label}");
    }
    assert!(seen.contains("Cotação avulsa fictícia arquivada"));
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_services_database_refuses_direct_changes_and_strangers() {
    Box::pin(contract_services_database_refuses_direct_changes_and_strangers_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn contract_services_database_refuses_direct_changes_and_strangers_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("cs2")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let c = Box::pin(draft(&f, &d)).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let item = det.services.works[0].items[0].id.clone();
    let link = det.services.works[0].link_id.clone();
    let work = det.services.works[0].work_id.clone();
    let stranger = f.person("cs2-outra", true).await;
    let (other, _) = f.create(&stranger, "Outra Construtora Fictícia Dois").await;
    f.select(&stranger, &other).await;
    let nolink = f.person("cs2-sem-vinculo", true).await;
    f.join_access_company(&s.admin, &nolink, &s.company).await;

    // Pelo papel de execução, quem é de outra empresa ou não tem vínculo no contrato não
    // lê itens, listas, rateios nem a conferência.
    let exposed = [
        format!("SELECT count(*) FROM canteiro.contract_services WHERE contract_id='{c}'"),
        format!(
            "SELECT count(*) FROM canteiro.contract_service_checks('{t}','{c}') WHERE services_ready OR services_total IS NOT NULL"
        ),
        format!(
            "SELECT count(*) FROM canteiro.contract_work_dimensions WHERE contract_work_id='{link}'"
        ),
    ];
    f.cs_dimension(&d.mgr, &c, "km", "3").await.unwrap();
    for who in [&stranger, &nolink, &s.viewer] {
        for sql in &exposed {
            assert_eq!(f.ct_seen(&t, who, sql).await, 0, "{} {sql}", who.email);
        }
    }
    assert_eq!(f.ct_seen(&t, &d.reader, &exposed[0]).await, 2);
    assert_eq!(f.ct_seen(&t, &d.mgr, &exposed[2]).await, 1);
    // Pela aplicação, a mesma recusa.
    let e = f
        .ct_x(
            &nolink,
            ContractCommand::JustifyOrigins {
                context: f.ct_ctx(&nolink).await,
                contract_id: c.clone(),
                expected_version: det.version + 1,
                service_ids: vec![item.clone()],
                note: "Tentativa fictícia sem vínculo".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.code(), "contract_unavailable", "{}", e.message());

    // O gestor não fotografa, troca preço nem copia itens por instrução direta.
    let priced = format!(
        "INSERT INTO canteiro.contract_services(tenant_id,id,contract_id,contract_work_id,work_id,kind,position,group_code,group_title,code,description,unit,quantity,unit_price,line_total,source_kind,source_budget_id,source_revision_id,source_number,source_item_id,source_origin,created_by,updated_by) SELECT tenant_id,gen_random_uuid(),contract_id,contract_work_id,work_id,'priced',99,group_code,group_title,'SRV-9',description,unit,quantity,unit_price,line_total,source_kind,source_budget_id,source_revision_id,source_number,source_item_id,source_origin,'{0}','{0}' FROM canteiro.contract_services WHERE id='{item}'",
        d.mgr.id
    );
    refused_with(f.ct_statement(&t, &d.mgr, &priced).await, "42501");
    for sql in [
        format!(
            "UPDATE canteiro.contract_services SET unit_price=1, line_total=4 WHERE id='{item}'"
        ),
        format!("UPDATE canteiro.contract_services SET quantity=9 WHERE id='{item}'"),
        // Revisão 024, m2: a unidade também não muda.
        format!("UPDATE canteiro.contract_services SET unit='m' WHERE id='{item}'"),
        format!("DELETE FROM canteiro.contract_services WHERE id='{item}'"),
    ] {
        refused_with(f.ct_statement(&t, &d.mgr, &sql).await, "42501");
    }
    // Incidência por instrução direta: a própria incidência na base e ciclo.
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let inc = |id: Uuid, pos: i32| {
        format!(
            "INSERT INTO canteiro.contract_services(tenant_id,id,contract_id,kind,position,group_code,group_title,code,description,unit,quantity,unit_price,line_total,source_kind,rate,base_amount,list_version,list_changed_at,created_by,updated_by) VALUES('{t}','{id}','{c}','incidence',{pos},'ADM','Indiretas','INC-{pos}','Incidência fictícia','un',1,0.10,0.10,'incidence',10,1.00,1,now(),'{0}','{0}');",
            d.mgr.id
        )
    };
    let title = det.services.titles[0].value.clone();
    let entry = |inc: Uuid, kind: &str, title: &str, service: &str| {
        format!(
            "INSERT INTO canteiro.contract_incidence_bases(tenant_id,id,incidence_id,list_version,entry_kind,title_code,service_id,created_by) VALUES('{t}','{}','{inc}',1,'{kind}',{title},{service},'{}');",
            Uuid::new_v4(),
            d.mgr.id
        )
    };
    let share = |inc: Uuid| {
        format!(
            "INSERT INTO canteiro.contract_service_allocations(tenant_id,service_id,list_version,work_id,percent,created_by) VALUES('{t}','{inc}',1,'{work}',100,'{}');",
            d.mgr.id
        )
    };
    let quoted = format!("'{title}'");
    let pair = format!(
        "{}{}{}{}{}{}{}{}",
        inc(a, 50),
        inc(b, 51),
        entry(a, "title", &quoted, "NULL"),
        entry(b, "title", &quoted, "NULL"),
        share(a),
        share(b),
        entry(a, "incidence", "NULL", &format!("'{b}'")),
        entry(b, "incidence", "NULL", &format!("'{a}'")),
    );
    refused_with(f.ct_statement(&t, &d.mgr, &pair).await, "ciclo");
    let own = format!(
        "{}{}",
        inc(a, 50),
        entry(a, "incidence", "NULL", &format!("'{a}'"))
    );
    // Revisão 024, m2: a autoinclusão é recusada pela restrição própria.
    refused_with(
        f.ct_statement(&t, &d.mgr, &own).await,
        "não inclui nem exclui a si mesma",
    );
    // Controle: a mesma incidência, coerente e sem ciclo, é aceita pelo banco.
    let fine = format!(
        "{}{}{}",
        inc(a, 50),
        entry(a, "title", &quoted, "NULL"),
        share(a)
    );
    assert!(f.ct_direct(&t, &d.mgr, &fine).await.is_none());
    // Revisão 024, m1: o banco limita o contrato a 20 incidências (aqui, 20 gravadas
    // direto no teste; a 21ª é recusada pelo papel de execução).
    let many: String = (0..20).map(|i| inc(Uuid::new_v4(), 60 + i)).collect();
    f.sql(&many).await;
    refused_with(
        f.ct_statement(&t, &d.mgr, &inc(Uuid::new_v4(), 90)).await,
        "limite de 20 incidências",
    );
    f.sql(&format!(
        "DELETE FROM canteiro.contract_services WHERE contract_id='{c}' AND kind='incidence' AND position BETWEEN 60 AND 79"
    ))
    .await;

    // Duas gravações simultâneas na mesma versão: só uma entra, a outra pede atualizar.
    let v = f.ct_detail(&d.mgr, &c).await.version;
    let ctx = f.ct_ctx(&d.mgr).await;
    let save = |code: &str| {
        let mut i = incidence("ADM", code, "2", &work, "100");
        i.titles = vec![title.clone()];
        ContractCommand::SaveIncidence {
            context: ctx.clone(),
            contract_id: c.clone(),
            expected_version: v,
            incidence_id: String::new(),
            incidence: Box::new(i),
        }
    };
    let (x, y) = tokio::join!(f.ct_x(&d.mgr, save("INC-A")), f.ct_x(&d.mgr, save("INC-B")));
    assert_eq!(
        [x.is_ok(), y.is_ok()].iter().filter(|o| **o).count(),
        1,
        "{x:?} {y:?}"
    );
    let lost = if x.is_ok() { y } else { x };
    error(lost, "version_conflict");
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.services.incidences.len(), 1);
    f.ct_x(
        &d.mgr,
        ContractCommand::RemoveIncidence {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            incidence_id: det.services.incidences[0].id.clone(),
        },
    )
    .await
    .unwrap();

    // Item sem unidade ou sem preço impede formalizar no servidor e no banco.
    let c2 = c.clone();
    f.ct_justify(&d.mgr, &c2).await;
    f.ct_save(&d.mgr, &c2, f.ready_cover(&d, "532.00").await)
        .await
        .unwrap();
    assert!(f.ct_detail(&d.mgr, &c2).await.missing.is_empty());
    f.ct_simple(&d.mgr, &c2, submit).await.unwrap();
    let grant = grant_with(&f, &d.formal, &c2, "formalize_contract").await;
    let restore: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT format('UPDATE canteiro.contract_services SET unit=%L, unit_price=%s, line_total=%s, origin_note=%L, origin_noted_by=%L, origin_noted_at=%L WHERE id=%L', unit, unit_price, line_total, origin_note, origin_noted_by, origin_noted_at, id) FROM canteiro.contract_services WHERE id='{item}'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    for (broken, says) in [
        (
            format!("UPDATE canteiro.contract_services SET unit=NULL WHERE id='{item}'"),
            "sem unidade",
        ),
        (
            format!(
                "UPDATE canteiro.contract_services SET unit_price=NULL, line_total=0 WHERE id='{item}'"
            ),
            "sem preço",
        ),
        (
            format!(
                "UPDATE canteiro.contract_services SET origin_note=NULL, origin_noted_by=NULL, origin_noted_at=NULL WHERE id='{item}'"
            ),
            "sem justificativa de origem",
        ),
    ] {
        f.sql(&broken).await;
        let e = f.ct_simple(&d.formal, &c2, formalize).await.unwrap_err();
        assert_eq!(e.code(), "contract_not_ready", "{}", e.message());
        assert!(e.message().contains(says), "{says}: {}", e.message());
        refused_with(
            f.ct_direct(&t, &d.formal, &formalize_sql(&c2, &d.formal, &grant))
                .await,
            "deixou de estar pronto",
        );
        f.sql(&restore).await;
    }
    assert!(
        f.ct_detail(&d.formal, &c2).await.missing.is_empty(),
        "restaurado"
    );
    f.ct_simple(&d.formal, &c2, formalize).await.unwrap();
    f.close().await;
}

// Revisões 023-fix e 024: correções dos serviços contratados.
#[path = "contract_services_review_tests.rs"]
mod contract_services_review_tests;

// Issue 25: empreitada global por etapas, sobre a mesma fotografia dos serviços.
#[path = "contract_stages_tests.rs"]
mod contract_stages_tests;
