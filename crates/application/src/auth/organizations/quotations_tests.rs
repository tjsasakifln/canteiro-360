//! Issue 22: cotações privadas e seleção de fornecedores com papéis reais e banco isolado.
//! Cobre os critérios de aceite (proposta que omite item não aparece como menor sem alerta,
//! fornecedor A não alcança valores nem documentos de B, revisão de escopo invalida a
//! comparação até nova rodada, escolha aprovada guarda motivos e não cria contrato), além
//! de empresa errada, acesso direto por identificador, versão antiga, chave repetida com
//! outro conteúdo, verificação em duas etapas, alçada, segregação e corrida entre envios.
use super::*;
use canteiro_contracts::access::AccessAction as Action;
use canteiro_contracts::quotations::*;
use canteiro_domain::quotation::{Criterion, EqualizationMethod, LineStatus};
use chrono::{Duration, FixedOffset, Utc};

struct Bench {
    d: Desk,
    buyer: Person,
    chooser: Person,
    low: Person,
    r1: Person,
    r2: Person,
    p1: String,
    p2: String,
    revision: String,
}

fn when(days: i64) -> String {
    (Utc::now() + Duration::days(days))
        .with_timezone(&FixedOffset::west_opt(3 * 3600).unwrap())
        .format("%Y-%m-%dT%H:%M")
        .to_string()
}

/// Texto de todas as partes do XLSX, para conferir que o preço oculto não está em célula
/// escondida nem em metadados (ORC23).
fn xlsx_text(bytes: &[u8]) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut all = String::new();
    for i in 0..zip.len() {
        let mut part = String::new();
        zip.by_index(i).unwrap().read_to_string(&mut part).unwrap();
        all.push_str(&part);
    }
    all
}

fn proposal(lines: Vec<(&str, LineStatus, &str)>, valid_days: i64) -> ProposalInput {
    ProposalInput {
        valid_until: (Utc::now() + Duration::days(valid_days))
            .date_naive()
            .to_string(),
        execution_days: "30".into(),
        payment_terms: "30 dias após a medição".into(),
        exclusions: String::new(),
        declared_total: String::new(),
        lines: lines
            .into_iter()
            .map(|(item, status, price)| LineInput {
                item_id: item.into(),
                status,
                unit_price: price.into(),
                note: String::new(),
            })
            .collect(),
    }
}

impl Fixture {
    async fn qctx(&self, p: &Person) -> QuotationContext {
        let s = self.current_scope(p).await;
        QuotationContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn qstate(
        &self,
        p: &Person,
        budget: Option<&str>,
        request: Option<&str>,
    ) -> Result<QuotationState, AuthError> {
        let query = QuotationQuery {
            budget: budget.map(str::to_owned),
            request: request.map(str::to_owned),
            revision: None,
        };
        self.service
            .quotation_context(&p.token, &query)
            .await
            .map(|r| r.state)
    }
    async fn qdetail(&self, p: &Person, request: &str) -> RequestDetail {
        self.qstate(p, None, Some(request))
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn qx(&self, p: &Person, c: QuotationCommand) -> Result<QuotationResponse, AuthError> {
        self.service
            .quotation_execute(&p.token, c, Some(Uuid::new_v4()))
            .await
    }
    async fn sstate(&self, p: &Person) -> SupplierState {
        self.service.supplier_context(&p.token).await.unwrap().state
    }
    async fn sx(&self, p: &Person, c: SupplierCommand) -> Result<SupplierResponse, AuthError> {
        self.service
            .supplier_execute(&p.token, c, Some(Uuid::new_v4()))
            .await
    }
    async fn quote_grant(&self, s: &Shop, p: &Person, role: Role, action: Action, maximum: &str) {
        self.access_command(
            &s.admin,
            AccessCommand::Grant {
                context: self.current_scope(&s.admin).await,
                scope_id: s.scope.clone(),
                user_email: p.email.clone(),
                role,
                actions: vec![Action::View, action],
                max_amount: money(maximum),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await
        .unwrap();
    }
    async fn sql(&self, sql: &str) {
        let mut tx = self.admin.begin().await.unwrap();
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    /// Revisão finalizada com SRV-1 (4 m² a 125,50) e SRV-2 (3 un a 10,00); quem conduz
    /// (orçamentista com Conduzir cotação e consulta de cadastros), aprovador com alçada de
    /// R$ 100.000,00, aprovador com alçada de R$ 10,00, dois fornecedores e duas pessoas que
    /// respondem por eles, sem vínculo no orçamento.
    async fn bench(&self, label: &str) -> Bench {
        let d = self.review_desk(label).await;
        let s = &d.s;
        let rev = self.revision(&s.editor, &d.budget).await;
        let stage = row(&rev, "Canteiro").id.clone();
        let lease = self.open_edit(&s.editor, &rev.id).await.unwrap();
        self.change(
            &s.editor,
            &d.budget,
            &lease,
            add_item(&stage, "SRV-2", "3", "10,00"),
        )
        .await
        .unwrap();
        self.release(&s.editor, &d.budget, &lease).await;
        self.fix_quantity(&d, "4").await;
        let pro = self
            .engineer(
                &s.admin,
                "Engenheira Fictícia Lima",
                Council::Crea,
                "SC112233",
            )
            .await;
        self.set_responsible(s, &d.budget, Some(&pro)).await;
        let (_, step) = self.seen(&s.second, &d.budget, false).await;
        self.rx(&s.second, &d.budget, step).await.unwrap();
        let rev = self.revision(&s.editor, &d.budget).await;
        assert_eq!(rev.state, "Finalizada");
        let buyer = self.person(&format!("{label}-compras"), true).await;
        let chooser = self.person(&format!("{label}-escolhe"), true).await;
        let low = self.person(&format!("{label}-alcada-baixa"), true).await;
        let r1 = self.person(&format!("{label}-fornecedor1"), true).await;
        let r2 = self.person(&format!("{label}-fornecedor2"), true).await;
        for p in [&buyer, &chooser, &low, &r1, &r2] {
            self.join_access_company(&s.admin, p, &s.company).await;
        }
        self.quote_grant(s, &buyer, Role::Budgeter, Action::ManageQuotation, "0")
            .await;
        self.quote_grant(
            s,
            &chooser,
            Role::Approver,
            Action::ApproveSupplierSelection,
            "100000",
        )
        .await;
        self.quote_grant(
            s,
            &low,
            Role::Approver,
            Action::ApproveSupplierSelection,
            "10",
        )
        .await;
        let (p1, p2) = (Uuid::new_v4(), Uuid::new_v4());
        let t = &s.company;
        let a = s.admin.id;
        self.sql(&format!("
            INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{t}','{}','parties_view','Concessão de teste','{a}');
            INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{t}','{p1}','company','11222333000181','Fornecedor Fictício Um','fornecedor ficticio um',false,true,'{a}','{a}');
            INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{t}','{p2}','company','11444777000161','Fornecedor Fictício Dois','fornecedor ficticio dois',false,true,'{a}','{a}');",
            buyer.id)).await;
        Bench {
            revision: rev.id.clone(),
            d,
            buyer,
            chooser,
            low,
            r1,
            r2,
            p1: p1.to_string(),
            p2: p2.to_string(),
        }
    }
    /// Cotação aberta com os dois fornecedores convidados.
    async fn opened(&self, b: &Bench, hide: bool) -> String {
        let created = self
            .qx(
                &b.buyer,
                QuotationCommand::Create {
                    context: self.qctx(&b.buyer).await,
                    budget_id: b.d.budget.clone(),
                    revision_id: b.revision.clone(),
                    title: "Cotação fictícia do canteiro".into(),
                    criteria: "Menor preço com escopo completo.".into(),
                    requested_days: "45".into(),
                    hide_internal_prices: hide,
                    item_ids: vec![],
                },
            )
            .await
            .unwrap();
        let id = created.subject.unwrap();
        for (party, who) in [(&b.p1, &b.r1), (&b.p2, &b.r2)] {
            let v = self.qdetail(&b.buyer, &id).await.version;
            self.qx(
                &b.buyer,
                QuotationCommand::Invite {
                    context: self.qctx(&b.buyer).await,
                    request_id: id.clone(),
                    expected_version: v,
                    supplier_id: party.clone(),
                    responder_email: who.email.clone(),
                },
            )
            .await
            .unwrap();
        }
        let v = self.qdetail(&b.buyer, &id).await.version;
        self.qx(
            &b.buyer,
            QuotationCommand::Open {
                context: self.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: v,
                deadline: when(2),
            },
        )
        .await
        .unwrap();
        id
    }
    async fn qsubmit(
        &self,
        who: &Person,
        expected: i32,
        p: ProposalInput,
    ) -> Result<SupplierResponse, AuthError> {
        let state = self.sstate(who).await;
        assert!(
            !state.invitations.is_empty(),
            "{} sem convite visível",
            who.email
        );
        let inv = state.invitations[0].invitation_id.clone();
        // As linhas usam o código do serviço; aqui vira o item da cotação.
        let mut p = p;
        for l in &mut p.lines {
            if let Some(i) = state.invitations[0]
                .items
                .iter()
                .find(|i| i.code == l.item_id)
            {
                l.item_id = i.id.clone();
            }
        }
        let context = self.qctx(who).await;
        self.sx(
            who,
            SupplierCommand::Submit {
                context,
                invitation_id: inv,
                expected_number: expected,
                proposal: p,
            },
        )
        .await
    }
    async fn close_request(&self, b: &Bench, id: &str) {
        let v = self.qdetail(&b.buyer, id).await.version;
        self.qx(
            &b.buyer,
            QuotationCommand::Close {
                context: self.qctx(&b.buyer).await,
                request_id: id.into(),
                expected_version: v,
            },
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quotation_compares_with_alerts_keeps_suppliers_apart_and_segregates_the_choice() {
    let f = Fixture::new(10).await;
    let b = f.bench("qt1").await;
    let s = &b.d.s;
    // Sem o ato, administrador, orçamentista comum e outra empresa recebem a mesma resposta.
    let budget = Some(b.d.budget.as_str());
    error(
        f.qstate(&s.admin, budget, None).await,
        "quotation_unavailable",
    );
    error(
        f.qstate(&s.editor, budget, None).await,
        "quotation_unavailable",
    );
    let other = f.budget_shop("qt1-outra").await;
    error(
        f.qstate(&other.admin, budget, None).await,
        "quotation_unavailable",
    );
    let st = f.qstate(&b.buyer, budget, None).await.unwrap();
    assert!(st.abilities.manage && !st.abilities.approve);
    assert_eq!(st.revisions.len(), 1);
    assert_eq!(st.suppliers.len(), 2);

    // Quem responde por fornecedor não pode ter vínculo no orçamento.
    let created = f
        .qx(
            &b.buyer,
            QuotationCommand::Create {
                context: f.qctx(&b.buyer).await,
                budget_id: b.d.budget.clone(),
                revision_id: b.revision.clone(),
                title: "Cotação recusada".into(),
                criteria: String::new(),
                requested_days: String::new(),
                hide_internal_prices: true,
                item_ids: vec![],
            },
        )
        .await
        .unwrap();
    let draft = created.subject.unwrap();
    let v = f.qdetail(&b.buyer, &draft).await.version;
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Invite {
                context: f.qctx(&b.buyer).await,
                request_id: draft.clone(),
                expected_version: v,
                supplier_id: b.p1.clone(),
                responder_email: s.viewer.email.clone(),
            },
        )
        .await,
        "invalid_input",
    );
    // Abrir sem convidado é recusado; cancelar guarda o motivo.
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Open {
                context: f.qctx(&b.buyer).await,
                request_id: draft.clone(),
                expected_version: v,
                deadline: when(2),
            },
        )
        .await,
        "invalid_input",
    );
    f.qx(
        &b.buyer,
        QuotationCommand::Cancel {
            context: f.qctx(&b.buyer).await,
            request_id: draft.clone(),
            expected_version: v,
            reason: "Cotação de teste sem convidados".into(),
        },
    )
    .await
    .unwrap();

    let id = f.opened(&b, true).await;
    // Fornecedores veem só o próprio convite, sem preço interno oculto.
    let one = f.sstate(&b.r1).await;
    assert_eq!(one.invitations.len(), 1);
    assert!(one.invitations[0].open);
    assert!(
        one.invitations[0]
            .items
            .iter()
            .all(|i| i.internal_unit_price.is_none())
    );
    assert_eq!(one.invitations[0].supplier, "Fornecedor Fictício Um");
    let inv1 = one.invitations[0].invitation_id.clone();
    // A cota tudo: 4 x 100 + 3 x 9 = 427,00. B omite SRV-2: 4 x 90 = 360,00.
    f.qsubmit(
        &b.r1,
        0,
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, "100"),
                ("SRV-2", LineStatus::Quoted, "9"),
            ],
            30,
        ),
    )
    .await
    .unwrap();
    f.qsubmit(
        &b.r2,
        0,
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, "90"),
                ("SRV-2", LineStatus::Omitted, ""),
            ],
            30,
        ),
    )
    .await
    .unwrap();
    // B tentando o convite de A, convite inexistente e identificador inválido: mesma
    // resposta, nada gravado.
    for target in [inv1.clone(), Uuid::new_v4().to_string(), "x".into()] {
        let context = f.qctx(&b.r2).await;
        error(
            f.sx(
                &b.r2,
                SupplierCommand::Submit {
                    context,
                    invitation_id: target,
                    expected_number: 0,
                    proposal: proposal(vec![("SRV-1", LineStatus::Quoted, "1")], 30),
                },
            )
            .await,
            "quotation_not_found",
        );
    }
    let two = f.sstate(&b.r2).await;
    assert_eq!(two.invitations.len(), 1);
    assert_eq!(two.invitations[0].proposals.len(), 1);
    assert_eq!(two.invitations[0].proposals[0].computed_total, "360.00");
    // Nova versão de A substitui a anterior, que fica guardada; versão antiga é recusada.
    f.qsubmit(
        &b.r1,
        1,
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, "100"),
                ("SRV-2", LineStatus::Quoted, "9"),
            ],
            30,
        ),
    )
    .await
    .unwrap();
    error(
        f.qsubmit(
            &b.r1,
            1,
            proposal(
                vec![
                    ("SRV-1", LineStatus::Quoted, "1"),
                    ("SRV-2", LineStatus::Quoted, "1"),
                ],
                30,
            ),
        )
        .await,
        "version_conflict",
    );
    let mine = &f.sstate(&b.r1).await.invitations[0];
    assert_eq!(mine.proposals.len(), 2);
    assert_eq!(mine.proposals[1].state, "superseded");
    // Planilha para proposta do fornecedor sem preço de referência; B não baixa a de A
    // por outra cotação.
    let sheet = f
        .service
        .quotation_sheet(&b.r1.token, &inv1, true)
        .await
        .unwrap();
    assert!(sheet.file_name.ends_with(".xlsx"));
    let own = f
        .service
        .quotation_sheet(&b.buyer.token, &id, false)
        .await
        .unwrap();
    for text in [xlsx_text(&sheet.bytes), xlsx_text(&own.bytes)] {
        assert!(text.contains("SRV-2"));
        assert!(!text.contains("125.5") && !text.contains("125,5") && !text.contains("referência"));
    }
    error(
        f.service
            .quotation_sheet(&b.buyer.token, &draft, true)
            .await,
        "quotation_not_found",
    );
    error(
        f.service
            .quotation_sheet(&b.r2.token, &Uuid::new_v4().to_string(), true)
            .await,
        "quotation_not_found",
    );

    // Antes do encerramento, quem conduz não vê o conteúdo das propostas.
    let sealed = f.qdetail(&b.buyer, &id).await;
    assert!(sealed.comparison.is_none());
    assert!(sealed.invitations.iter().all(|i| {
        i.proposals
            .iter()
            .all(|p| p.lines.is_empty() && p.computed_total.is_empty())
    }));
    f.close_request(&b, &id).await;
    // Envio depois do encerramento é recusado.
    error(
        f.qsubmit(
            &b.r2,
            1,
            proposal(
                vec![
                    ("SRV-1", LineStatus::Quoted, "1"),
                    ("SRV-2", LineStatus::Quoted, "1"),
                ],
                30,
            ),
        )
        .await,
        "submission_closed",
    );

    // Critério 1: B tem o menor total cotado, mas omite um item: fica fora da classificação,
    // com alerta, e A é o menor comparável.
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    let col = |sup: &str| {
        cmp.columns
            .iter()
            .find(|c| c.supplier == sup)
            .unwrap()
            .clone()
    };
    let (a, bb) = (
        col("Fornecedor Fictício Um"),
        col("Fornecedor Fictício Dois"),
    );
    assert_eq!(
        (a.quoted_total.as_str(), a.rank, a.lowest),
        ("427.00", Some(1), true)
    );
    assert_eq!(
        (
            bb.quoted_total.as_str(),
            bb.missing,
            bb.pending_equalization
        ),
        ("360.00", 1, 1)
    );
    assert!(bb.rank.is_none() && !bb.lowest && bb.equalized_total.is_none());
    assert!(
        bb.divergences.iter().any(|d| d == "Item não cotado"),
        "{:?}",
        bb.divergences
    );
    assert_eq!(cmp.lowest.as_deref(), Some("427.00"));
    // Propor sem confirmar é recusado.
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Propose {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                comparison_hash: cmp.hash.clone(),
                proposal_id: a.proposal_id.clone(),
                criteria: vec![Criterion::Price],
                reasons: "Menor preço comparável".into(),
                not_lowest_reason: String::new(),
                single_reason: String::new(),
            },
        )
        .await,
        "comparison_required",
    );
    // Equaliza o item faltante de B pelo maior preço cotado (27,00): B passa a 387,00.
    f.qx(
        &b.buyer,
        QuotationCommand::Equalize {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            proposal_id: bb.proposal_id.clone(),
            item_id: det
                .items
                .iter()
                .find(|i| i.code == "SRV-2")
                .unwrap()
                .id
                .clone(),
            method: EqualizationMethod::HighestQuoted,
            amount: String::new(),
            reason: String::new(),
        },
    )
    .await
    .unwrap();
    // O resumo anterior ficou velho.
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Confirm {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                comparison_hash: cmp.hash.clone(),
            },
        )
        .await,
        "comparison_changed",
    );
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    let bb = cmp
        .columns
        .iter()
        .find(|c| c.proposal_id == bb.proposal_id)
        .unwrap()
        .clone();
    assert_eq!(
        (bb.equalized_total.as_deref(), bb.rank, bb.lowest),
        (Some("387.00"), Some(1), true)
    );
    f.qx(
        &b.buyer,
        QuotationCommand::Confirm {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    // Escolher quem não é o menor exige o motivo próprio.
    let propose = |not_lowest: &str| QuotationCommand::Propose {
        context: QuotationContext {
            organization_id: String::new(),
            context_version: 0,
        },
        request_id: id.clone(),
        expected_version: det.version,
        comparison_hash: cmp.hash.clone(),
        proposal_id: a.proposal_id.clone(),
        criteria: vec![Criterion::CompleteScope, Criterion::Price],
        reasons: "Cotou todos os serviços sem depender de equalização".into(),
        not_lowest_reason: not_lowest.into(),
        single_reason: String::new(),
    };
    let with_context = |c: QuotationCommand, ctx: QuotationContext| match c {
        QuotationCommand::Propose {
            request_id,
            expected_version,
            comparison_hash,
            proposal_id,
            criteria,
            reasons,
            not_lowest_reason,
            single_reason,
            ..
        } => QuotationCommand::Propose {
            context: ctx,
            request_id,
            expected_version,
            comparison_hash,
            proposal_id,
            criteria,
            reasons,
            not_lowest_reason,
            single_reason,
        },
        other => other,
    };
    error(
        f.qx(&b.buyer, with_context(propose(""), f.qctx(&b.buyer).await))
            .await,
        "invalid_input",
    );
    // Mesma chave com outro conteúdo é recusada; repetida com o mesmo, devolve o resultado.
    let key = Uuid::new_v4();
    let good = with_context(
        propose("Equalização de B depende de preço que B não ofereceu"),
        f.qctx(&b.buyer).await,
    );
    let first = f
        .service
        .quotation_execute(&b.buyer.token, good.clone(), Some(key))
        .await
        .unwrap();
    assert!(
        first.message.contains("aguardando aprovação"),
        "{}",
        first.message
    );
    let again = f
        .service
        .quotation_execute(&b.buyer.token, good, Some(key))
        .await
        .unwrap();
    assert!(again.replayed);
    error(
        f.service
            .quotation_execute(
                &b.buyer.token,
                with_context(
                    propose("Outro motivo qualquer para escolher"),
                    f.qctx(&b.buyer).await,
                ),
                Some(key),
            )
            .await,
        "operation_key_reused",
    );
    let det = f.qdetail(&b.buyer, &id).await;
    let dec = det.decisions[0].clone();
    assert_eq!(
        (dec.state.as_str(), dec.amount.as_str()),
        ("pending", "427.00")
    );
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{}' AND source_type='quotation_decision' AND status='open'", b.chooser.id)).await, 1);
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{}' AND source_type='quotation_decision'", b.buyer.id)).await, 0);
    let decide = |ctx: QuotationContext, approve: bool| QuotationCommand::Decide {
        context: ctx,
        request_id: id.clone(),
        decision_id: dec.id.clone(),
        expected_version: dec.version,
        approve,
        reason: if approve {
            String::new()
        } else {
            "Prazo de execução precisa ser revisto".into()
        },
        comparison_hash: cmp.hash.clone(),
    };
    // Quem conduz não decide; alçada de R$ 10,00 não cobre; quem tem alçada aprova.
    error(
        f.qx(&b.buyer, decide(f.qctx(&b.buyer).await, true)).await,
        "selection_approve_denied",
    );
    error(
        f.qx(&b.low, decide(f.qctx(&b.low).await, true)).await,
        "selection_limit",
    );
    error(
        f.qx(&b.r1, decide(f.qctx(&b.r1).await, true)).await,
        "quotation_unavailable",
    );
    let ok = f
        .qx(&b.chooser, decide(f.qctx(&b.chooser).await, true))
        .await
        .unwrap();
    assert!(
        ok.message.contains("formalizar o contrato"),
        "{}",
        ok.message
    );
    // Critério 4: motivos guardados, pronta para contrato, nenhum contrato criado.
    let det = f.qdetail(&b.chooser, &id).await;
    let dec = &det.decisions[0];
    assert_eq!(dec.state, "approved");
    assert!(dec.ready_for_contract);
    assert!(dec.reasons.contains("Cotou todos"));
    assert!(!dec.not_lowest_reason.is_empty());
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{}' AND source_type='quotation_decision' AND status='open'", b.chooser.id)).await, 0);
    // A trilha não guarda preços das propostas enviadas pelos fornecedores.
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{}' AND action LIKE 'quotation\\_proposal%' AND (after::text LIKE '%100.000000%' OR after::text LIKE '%427%')", s.company)).await, 0);

    // Critério 3: a revisão é devolvida e alterada; a comparação deixa de valer e a escolha
    // deixa de estar pronta até a nova rodada.
    f.rx(
        &b.d.first,
        &b.d.budget,
        ReviewStep::Return {
            reason: "Quantidade do canteiro mudou".into(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    assert!(det.stale);
    assert!(!det.decisions[0].ready_for_contract);
    f.fix_quantity(&b.d, "6").await;
    let (_, step) = f.seen(&s.second, &b.d.budget, false).await;
    f.rx(&s.second, &b.d.budget, step).await.unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    assert!(
        det.stale,
        "a quantidade mudou: a fotografia antiga não vale"
    );
    let round = f
        .qx(
            &b.buyer,
            QuotationCommand::NewRound {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                revision_id: b.revision.clone(),
                reason: "Escopo revisto pela engenharia".into(),
            },
        )
        .await
        .unwrap();
    let next = round.subject.unwrap();
    let old = f.qdetail(&b.buyer, &id).await;
    assert_eq!(old.state, "superseded");
    assert_eq!(old.decisions[0].state, "invalidated");
    let new = f.qdetail(&b.buyer, &next).await;
    assert_eq!(
        (new.round, new.state.as_str(), new.stale),
        (2, "draft", false)
    );
    assert_eq!(new.invitations.len(), 2);
    assert_eq!(
        new.items
            .iter()
            .find(|i| i.code == "SRV-1")
            .unwrap()
            .quantity,
        "6"
    );
    // Rodada encerrada não aceita ato com versão antiga.
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Cancel {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                reason: "Tentativa com versão antiga".into(),
            },
        )
        .await,
        "version_conflict",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn supplier_races_decline_and_visible_prices_follow_the_rules() {
    let f = Fixture::new(10).await;
    let b = f.bench("qt2").await;
    let id = f.opened(&b, false).await;
    // Com preços internos visíveis por escolha de quem conduz, o fornecedor vê o preço.
    let one = f.sstate(&b.r1).await;
    assert!(
        one.invitations[0]
            .items
            .iter()
            .any(|i| i.internal_unit_price.as_deref() == Some("125.500000"))
    );
    let sheet = f
        .service
        .quotation_sheet(&b.buyer.token, &id, false)
        .await
        .unwrap();
    assert!(xlsx_text(&sheet.bytes).contains("125.5"));
    // Dois envios simultâneos com a mesma versão esperada: um grava, o outro é recusado.
    let p = || {
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, "100"),
                ("SRV-2", LineStatus::Excluded, ""),
            ],
            30,
        )
    };
    let (x, y) = tokio::join!(f.qsubmit(&b.r1, 0, p()), f.qsubmit(&b.r1, 0, p()));
    assert_eq!(
        usize::from(x.is_ok()) + usize::from(y.is_ok()),
        1,
        "{x:?} {y:?}"
    );
    let failed = x.err().or(y.err()).unwrap();
    assert!(
        ["version_conflict", "quotation_refused"].contains(&failed.code()),
        "{}",
        failed.code()
    );
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.quotation_proposals WHERE request_id='{id}'"
        ))
        .await,
        1
    );
    // B declina com motivo; não envia mais.
    let two = f.sstate(&b.r2).await;
    let inv = &two.invitations[0];
    f.sx(
        &b.r2,
        SupplierCommand::Decline {
            context: f.qctx(&b.r2).await,
            invitation_id: inv.invitation_id.clone(),
            expected_version: inv.version,
            reason: "Sem equipe disponível no período".into(),
        },
    )
    .await
    .unwrap();
    error(f.qsubmit(&b.r2, 0, p()).await, "submission_closed");
    // Com todos respondidos, encerra antes do prazo. Proposta única com exclusão: fica fora
    // da classificação e a escolha dela é recusada.
    f.close_request(&b, &id).await;
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    assert_eq!(cmp.comparable, 0);
    assert!(
        cmp.columns[0]
            .divergences
            .iter()
            .any(|d| d.contains("excluído"))
    );
    let invite = det
        .invitations
        .iter()
        .find(|i| i.supplier == "Fornecedor Fictício Dois")
        .unwrap();
    assert_eq!(invite.outcome_label, "Declinou");
    assert_eq!(
        invite.state_reason.as_deref(),
        Some("Sem equipe disponível no período")
    );
    f.qx(
        &b.buyer,
        QuotationCommand::Confirm {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Propose {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                comparison_hash: cmp.hash.clone(),
                proposal_id: cmp.columns[0].proposal_id.clone(),
                criteria: vec![Criterion::Price],
                reasons: "Única proposta recebida".into(),
                not_lowest_reason: String::new(),
                single_reason: "Só um fornecedor respondeu".into(),
            },
        )
        .await,
        "quotation_rule",
    );
    // Sem verificação em duas etapas, quem aprova não decide.
    let nomfa = f.person("qt2-sem-mfa", false).await;
    f.join_access_company(&b.d.s.admin, &nomfa, &b.d.s.company)
        .await;
    f.quote_grant(
        &b.d.s,
        &nomfa,
        Role::Approver,
        Action::ApproveSupplierSelection,
        "100000",
    )
    .await;
    error(
        f.qx(
            &nomfa,
            QuotationCommand::Decide {
                context: f.qctx(&nomfa).await,
                request_id: id.clone(),
                decision_id: Uuid::new_v4().to_string(),
                expected_version: 1,
                approve: true,
                reason: String::new(),
                comparison_hash: cmp.hash.clone(),
            },
        )
        .await,
        "mfa_required",
    );
    // Fornecedor não alcança a tela de quem conduz.
    error(
        f.qstate(&b.r1, None, Some(&id)).await,
        "quotation_unavailable",
    );
    f.close().await;
}

impl Fixture {
    async fn pstart(
        &self,
        files: &DocumentFiles,
        who: &Person,
        scope: &str,
        title: &str,
        category: &str,
    ) -> Result<DocumentsResponse, AuthError> {
        let context = dcontext(&self.docs(who, None, None).await);
        self.doc_command(
            who,
            files,
            DocumentCommand::StartUpload {
                context,
                scope_id: scope.into(),
                document_id: None,
                expected_version: None,
                title: Some(title.into()),
                category: Some(category.into()),
                description: "Arquivo fictício para teste".into(),
                file_name: "proposta.pdf".into(),
                size: samples::pdf("Proposta fictícia").len() as u64,
            },
            None,
        )
        .await
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn buyer_records_a_received_proposal_only_with_a_proposal_document() {
    let f = Fixture::new(10).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let b = f.bench("qt-registro").await;
    let id = f.opened(&b, true).await;
    let t = &b.d.s.company;
    // Anexar documentos para quem conduz; outra pessoa anexa documentos sem conduzir a cotação.
    f.sql(&format!(
        "UPDATE canteiro.access_grants SET actions = actions || ARRAY['attach_document'] WHERE tenant_id='{t}' AND scope_id='{}' AND user_id='{}' AND revoked_at IS NULL",
        b.d.budget, b.buyer.id
    ))
    .await;
    let clerk = f.person("qt-registro-anexa", true).await;
    f.join_access_company(&b.d.s.admin, &clerk, &b.d.s.company)
        .await;
    f.quote_grant(&b.d.s, &clerk, Role::Budgeter, Action::AttachDocument, "0")
        .await;
    // Quem não conduz a cotação não envia documento de proposta, mesmo podendo anexar.
    refused_doc(
        f.pstart(files, &clerk, &b.d.budget, "Proposta recebida", "proposta")
            .await,
        "document_attach_denied",
    );
    // Quem conduz envia; o memorial do mesmo orçamento não serve como proposta.
    for (title, category) in [
        ("Proposta recebida", "proposta"),
        ("Memorial fictício", "memorial"),
    ] {
        let started = f
            .pstart(files, &b.buyer, &b.d.budget, title, category)
            .await
            .unwrap();
        let upload = started.upload.unwrap().upload_id;
        f.transfer(&b.buyer, files, &upload, &samples::pdf("Proposta fictícia"))
            .await
            .unwrap();
    }
    let det = f.qdetail(&b.buyer, &id).await;
    assert_eq!(
        det.documents.len(),
        1,
        "só documentos da categoria proposta"
    );
    let doc = det.documents[0].value.clone();
    let memorial: Vec<String> = f
        .docs(&b.buyer, Some(&b.d.budget), None)
        .await
        .state
        .documents
        .iter()
        .filter(|d| d.id != doc)
        .map(|d| d.id.clone())
        .collect();
    assert_eq!(memorial.len(), 1);
    let inv = det
        .invitations
        .iter()
        .find(|i| i.supplier == "Fornecedor Fictício Dois")
        .unwrap()
        .id
        .clone();
    let lines = |p: ProposalInput| {
        let mut p = p;
        for l in &mut p.lines {
            l.item_id = det
                .items
                .iter()
                .find(|i| i.code == l.item_id)
                .unwrap()
                .id
                .clone();
        }
        p
    };
    let input = lines(proposal(
        vec![
            ("SRV-1", LineStatus::Quoted, "9.50"),
            ("SRV-2", LineStatus::Quoted, "11.00"),
        ],
        30,
    ));
    let record = |docs: Vec<String>| QuotationCommand::Record {
        context: QuotationContext {
            organization_id: String::new(),
            context_version: 0,
        },
        request_id: id.clone(),
        expected_version: det.version,
        invitation_id: inv.clone(),
        expected_number: 0,
        proposal: input.clone(),
        document_ids: docs,
    };
    let with_context = |c: QuotationCommand, ctx: QuotationContext| match c {
        QuotationCommand::Record {
            request_id,
            expected_version,
            invitation_id,
            expected_number,
            proposal,
            document_ids,
            ..
        } => QuotationCommand::Record {
            context: ctx,
            request_id,
            expected_version,
            invitation_id,
            expected_number,
            proposal,
            document_ids,
        },
        other => other,
    };
    for docs in [
        vec![],
        memorial.clone(),
        vec![Uuid::new_v4().to_string()],
        vec![doc.clone(), doc.clone()],
    ] {
        error(
            f.qx(&b.buyer, with_context(record(docs), f.qctx(&b.buyer).await))
                .await,
            "invalid_input",
        );
    }
    // Quem só aprova não registra proposta.
    error(
        f.qx(
            &b.chooser,
            with_context(record(vec![doc.clone()]), f.qctx(&b.chooser).await),
        )
        .await,
        "quotation_manage_denied",
    );
    f.qx(
        &b.buyer,
        with_context(record(vec![doc.clone()]), f.qctx(&b.buyer).await),
    )
    .await
    .unwrap();
    // O fornecedor dois vê a proposta registrada em seu nome; o um, nada dela.
    let two = f.sstate(&b.r2).await;
    assert_eq!(two.invitations[0].proposals.len(), 1);
    assert_eq!(two.invitations[0].proposals[0].computed_total, "71.00");
    let one = f.sstate(&b.r1).await;
    assert_eq!(one.invitations.len(), 1);
    assert!(one.invitations[0].proposals.is_empty());
    // Nem o documento da proposta chega a quem responde por fornecedor.
    for who in [&b.r1, &b.r2] {
        match f
            .service
            .documents_context(&who.token, Some(&b.d.budget), Some(&doc), None)
            .await
        {
            Ok(r) => {
                assert!(r.state.documents.is_empty());
                assert!(r.state.detail.is_none());
                assert!(r.state.scopes.iter().all(|s| s.id != b.d.budget));
            }
            Err(e) => assert!(!e.message().contains("Proposta recebida")),
        }
    }
    // Quem conduz vê o documento na proposta registrada, depois do encerramento.
    let mine = &one.invitations[0];
    f.sx(
        &b.r1,
        SupplierCommand::Decline {
            context: f.qctx(&b.r1).await,
            invitation_id: mine.invitation_id.clone(),
            expected_version: mine.version,
            reason: "Sem equipe disponível no período".into(),
        },
    )
    .await
    .unwrap();
    // Revisão 022-fix, I-1: proposta registrada por quem conduz não conta como resposta do
    // convidado; antes do prazo, o recebimento não se encerra.
    let v = f.qdetail(&b.buyer, &id).await.version;
    let early = f
        .qx(
            &b.buyer,
            QuotationCommand::Close {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: v,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(early.code(), "deadline_running");
    assert!(
        early.message().contains("proposta registrada"),
        "{}",
        early.message()
    );
    // Prazo vencido (ajustado direto no teste): o encerramento segue.
    f.sql(&format!("UPDATE canteiro.quotation_requests SET deadline_at = clock_timestamp() - interval '1 minute' WHERE id='{id}'")).await;
    f.close_request(&b, &id).await;
    let det = f.qdetail(&b.buyer, &id).await;
    let recorded = det.invitations.iter().find(|i| i.id == inv).unwrap();
    assert_eq!(recorded.proposals[0].documents.len(), 1);
    assert_eq!(recorded.proposals[0].documents[0].value, doc);
}

impl Fixture {
    /// Cotação nova aberta com os dois convites, a partir da mesma revisão.
    async fn reopened(&self, b: &Bench, title: &str) -> String {
        let created = self
            .qx(
                &b.buyer,
                QuotationCommand::Create {
                    context: self.qctx(&b.buyer).await,
                    budget_id: b.d.budget.clone(),
                    revision_id: b.revision.clone(),
                    title: title.into(),
                    criteria: String::new(),
                    requested_days: String::new(),
                    hide_internal_prices: true,
                    item_ids: vec![],
                },
            )
            .await
            .unwrap();
        let id = created.subject.unwrap();
        for (party, who) in [(&b.p1, &b.r1), (&b.p2, &b.r2)] {
            let v = self.qdetail(&b.buyer, &id).await.version;
            self.qx(
                &b.buyer,
                QuotationCommand::Invite {
                    context: self.qctx(&b.buyer).await,
                    request_id: id.clone(),
                    expected_version: v,
                    supplier_id: party.clone(),
                    responder_email: who.email.clone(),
                },
            )
            .await
            .unwrap();
        }
        let v = self.qdetail(&b.buyer, &id).await.version;
        self.qx(
            &b.buyer,
            QuotationCommand::Open {
                context: self.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: v,
                deadline: when(2),
            },
        )
        .await
        .unwrap();
        id
    }
    fn assert_sealed(d: &RequestDetail) {
        assert!(d.comparison.is_none(), "{}", d.state);
        assert!(
            d.invitations.iter().all(|i| i.proposals.iter().all(|p| {
                p.lines.is_empty()
                    && p.computed_total.is_empty()
                    && p.valid_until.is_empty()
                    && p.payment_terms.is_empty()
                    && p.documents.is_empty()
            })),
            "{}",
            d.state
        );
    }
}

/// Revisão 022: lacre até o encerramento efetivo também em rodada substituída ou cancelada
/// (B1), proposta de convite declinado ou retirado fora do quadro (I1), registro por quem
/// conduz limitado (I2), segregação ampliada (I3), aptidão do fornecedor em cada leitura e
/// ato (I4), nova rodada sem anular escolha aprovada com o escopo igual (I7), rótulo da
/// lista (M1) e limite da validade (M3).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_022_seal_withdrawals_segregation_and_supplier_conditions() {
    let f = Fixture::new(10).await;
    let b = f.bench("qt4").await;
    let s = &b.d.s;
    let full = |a: &str, b2: &str| {
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, a),
                ("SRV-2", LineStatus::Quoted, b2),
            ],
            30,
        )
    };

    // B1: nova rodada com a cotação aberta não abre o conteúdo da rodada anterior.
    let id = f.reopened(&b, "Cotação fictícia lacrada").await;
    f.qsubmit(&b.r1, 0, full("100", "9")).await.unwrap();
    f.qsubmit(&b.r2, 0, full("90", "8")).await.unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    Fixture::assert_sealed(&det);
    let round = f
        .qx(
            &b.buyer,
            QuotationCommand::NewRound {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                revision_id: b.revision.clone(),
                reason: "Rodada nova antes do prazo".into(),
            },
        )
        .await
        .unwrap();
    let next = round.subject.unwrap();
    for who in [&b.buyer, &b.chooser] {
        let old = f.qdetail(who, &id).await;
        assert_eq!(old.state, "superseded");
        Fixture::assert_sealed(&old);
        assert!(old.invitations.iter().all(|i| i.current_number == 1));
    }
    // Cancelar com a cotação aberta também mantém o lacre.
    let v = f.qdetail(&b.buyer, &next).await.version;
    f.qx(
        &b.buyer,
        QuotationCommand::Open {
            context: f.qctx(&b.buyer).await,
            request_id: next.clone(),
            expected_version: v,
            deadline: when(2),
        },
    )
    .await
    .unwrap();
    f.qsubmit(&b.r1, 0, full("101", "9")).await.unwrap();
    let v = f.qdetail(&b.buyer, &next).await.version;
    f.qx(
        &b.buyer,
        QuotationCommand::Cancel {
            context: f.qctx(&b.buyer).await,
            request_id: next.clone(),
            expected_version: v,
            reason: "Cancelada antes do prazo".into(),
        },
    )
    .await
    .unwrap();
    for who in [&b.buyer, &b.chooser] {
        let old = f.qdetail(who, &next).await;
        assert_eq!(old.state, "cancelled");
        Fixture::assert_sealed(&old);
    }
    // O fornecedor continua vendo a própria proposta.
    assert!(
        f.sstate(&b.r1)
            .await
            .invitations
            .iter()
            .any(|i| i.proposals.iter().any(|p| !p.lines.is_empty()))
    );

    // I1 e I2: B envia e depois declina; quem conduz não substitui a proposta de A.
    let id = f.reopened(&b, "Cotação fictícia com declínio").await;
    f.qsubmit(&b.r1, 0, full("100", "9")).await.unwrap();
    f.qsubmit(
        &b.r2,
        0,
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, "50"),
                ("SRV-2", LineStatus::Omitted, ""),
            ],
            30,
        ),
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    let inv_a = det
        .invitations
        .iter()
        .find(|i| i.supplier == "Fornecedor Fictício Um")
        .unwrap()
        .clone();
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Record {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                invitation_id: inv_a.id.clone(),
                expected_number: 1,
                proposal: full("1", "1"),
                document_ids: vec![Uuid::new_v4().to_string()],
            },
        )
        .await,
        "supplier_proposal",
    );
    // M3: validade acima do limite do banco recebe mensagem própria.
    let mut far = full("1", "1");
    far.valid_until = "3000-01-01".into();
    let refused = f.qsubmit(&b.r1, 1, far).await.unwrap_err();
    assert!(refused.to_string().contains("31/12/2999"), "{refused}");
    let mine = f.sstate(&b.r2).await;
    let inv_b = mine.invitations[0].clone();
    f.sx(
        &b.r2,
        SupplierCommand::Decline {
            context: f.qctx(&b.r2).await,
            invitation_id: inv_b.invitation_id.clone(),
            expected_version: inv_b.version,
            reason: "Sem equipe no período pedido".into(),
        },
    )
    .await
    .unwrap();
    f.close_request(&b, &id).await;
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    assert_eq!(cmp.columns.len(), 1, "proposta de quem declinou fica fora");
    assert_eq!(cmp.columns[0].supplier, "Fornecedor Fictício Um");

    // I1: convite retirado depois da abertura não encurta o prazo.
    let id = f.reopened(&b, "Cotação fictícia com retirada").await;
    f.qsubmit(&b.r1, 0, full("100", "9")).await.unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    let inv_b = det
        .invitations
        .iter()
        .find(|i| i.supplier == "Fornecedor Fictício Dois")
        .unwrap()
        .clone();
    f.qx(
        &b.buyer,
        QuotationCommand::Withdraw {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            invitation_id: inv_b.id.clone(),
            invitation_version: inv_b.version,
            reason: "Fornecedor fora da região".into(),
        },
    )
    .await
    .unwrap();
    let v = f.qdetail(&b.buyer, &id).await.version;
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Close {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: v,
            },
        )
        .await,
        "deadline_running",
    );
    // I2: depois do prazo, quem conduz não registra proposta.
    f.sql(&format!(
        "UPDATE canteiro.quotation_requests SET deadline_at=clock_timestamp()-interval '1 minute' WHERE id='{id}'"
    ))
    .await;
    let det = f.qdetail(&b.buyer, &id).await;
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::Record {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                invitation_id: det.invitations[0].id.clone(),
                expected_number: det.invitations[0].current_number,
                proposal: full("1", "1"),
                document_ids: vec![Uuid::new_v4().to_string()],
            },
        )
        .await,
        "deadline_passed",
    );

    // I3: quem equalizou, mesmo com vínculo de aprovador, não decide.
    let dual = f.person("qt4-duplo", true).await;
    f.join_access_company(&s.admin, &dual, &s.company).await;
    f.quote_grant(s, &dual, Role::Budgeter, Action::ManageQuotation, "0")
        .await;
    f.quote_grant(
        s,
        &dual,
        Role::Approver,
        Action::ApproveSupplierSelection,
        "100000",
    )
    .await;
    let id = f.reopened(&b, "Cotação fictícia segregada").await;
    f.qsubmit(&b.r1, 0, full("100", "9")).await.unwrap();
    f.qsubmit(
        &b.r2,
        0,
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, "50"),
                ("SRV-2", LineStatus::Omitted, ""),
            ],
            30,
        ),
    )
    .await
    .unwrap();
    f.close_request(&b, &id).await;
    let det = f.qdetail(&dual, &id).await;
    let cmp = det.comparison.clone().unwrap();
    let col_b = cmp
        .columns
        .iter()
        .find(|c| c.supplier == "Fornecedor Fictício Dois")
        .unwrap()
        .clone();
    f.qx(
        &dual,
        QuotationCommand::Equalize {
            context: f.qctx(&dual).await,
            request_id: id.clone(),
            expected_version: det.version,
            proposal_id: col_b.proposal_id.clone(),
            item_id: det
                .items
                .iter()
                .find(|i| i.code == "SRV-2")
                .unwrap()
                .id
                .clone(),
            method: EqualizationMethod::Manual,
            amount: "0.00".into(),
            reason: "Item fictício sem custo para B".into(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    f.qx(
        &b.buyer,
        QuotationCommand::Confirm {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&b.buyer, &id).await;
    f.qx(
        &b.buyer,
        QuotationCommand::Propose {
            context: f.qctx(&b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
            proposal_id: col_b.proposal_id.clone(),
            criteria: vec![Criterion::Price],
            reasons: "Menor total equalizado".into(),
            not_lowest_reason: String::new(),
            single_reason: String::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{}' AND source_type='quotation_decision'", dual.id)).await, 0);
    let det = f.qdetail(&b.chooser, &id).await;
    let dec = det.decisions[0].clone();
    let decide = |ctx: QuotationContext| QuotationCommand::Decide {
        context: ctx,
        request_id: id.clone(),
        decision_id: dec.id.clone(),
        expected_version: dec.version,
        approve: true,
        reason: String::new(),
        comparison_hash: cmp.hash.clone(),
    };
    error(
        f.qx(&dual, decide(f.qctx(&dual).await)).await,
        "selection_conflict",
    );
    f.qx(&b.chooser, decide(f.qctx(&b.chooser).await))
        .await
        .unwrap();
    // M1: a lista mostra a escolha aprovada.
    let list = f
        .qstate(&b.buyer, Some(&b.d.budget), None)
        .await
        .unwrap()
        .requests;
    assert_eq!(
        list.iter().find(|r| r.id == id).unwrap().state_label,
        "Escolha aprovada, pronta para contrato"
    );
    // I7: com o escopo igual, a nova rodada não anula a escolha aprovada.
    let det = f.qdetail(&b.buyer, &id).await;
    error(
        f.qx(
            &b.buyer,
            QuotationCommand::NewRound {
                context: f.qctx(&b.buyer).await,
                request_id: id.clone(),
                expected_version: det.version,
                revision_id: b.revision.clone(),
                reason: "Quero outra rodada sem mudar nada".into(),
            },
        )
        .await,
        "approved_selection",
    );
    assert_eq!(
        f.qdetail(&b.buyer, &id).await.decisions[0].state,
        "approved"
    );

    // I4: quem responde perde a aptidão (permissão de cadastros gravada por fora): deixa
    // de ver a cotação e não age, na aplicação e no banco.
    let id = f.reopened(&b, "Cotação fictícia de aptidão").await;
    let inv = f.sstate(&b.r1).await.invitations[0].invitation_id.clone();
    // Pela aplicação, a concessão é recusada com o motivo e o caminho.
    let scope = f.current_scope(&s.admin).await;
    let refused = f
        .service
        .parties_execute(
            &s.admin.token,
            canteiro_contracts::parties::PartyCommand::SetCapability {
                context: canteiro_contracts::parties::PartiesContext {
                    organization_id: scope.organization_id.clone(),
                    context_version: scope.context_version,
                },
                user_id: b.r1.id.to_string(),
                capability: canteiro_domain::parties::Capability::PartiesView,
                granted: true,
                reason: "Concessão fictícia indevida".into(),
            },
            Some(Uuid::new_v4()),
            &crate::auth::organizations::parties::PartiesQuery::default(),
        )
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("responde por um fornecedor"),
        "{refused}"
    );
    f.sql(&format!("INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{}','{}','parties_view','Concessão fictícia indevida','{}')", s.company, b.r1.id, s.admin.id)).await;
    assert!(
        f.sstate(&b.r1)
            .await
            .invitations
            .iter()
            .all(|i| i.invitation_id != inv)
    );
    error(
        f.sx(
            &b.r1,
            SupplierCommand::Submit {
                context: f.qctx(&b.r1).await,
                invitation_id: inv.clone(),
                expected_number: 0,
                proposal: full("1", "1"),
            },
        )
        .await,
        "quotation_not_found",
    );
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.quotation_proposals WHERE invitation_id='{inv}'"
        ))
        .await,
        0
    );
    error(
        f.service.quotation_sheet(&b.r1.token, &inv, true).await,
        "quotation_not_found",
    );
    let _ = id;
    f.close().await;
}

#[path = "contracts_tests.rs"]
mod contracts_tests;
