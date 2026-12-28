//! Issue 18: orçamentos, variações e estrutura de serviços com base isolada e papéis reais.
//! Cobre os critérios de aceite (variação por obra, mover sem mudar quantidades nem total,
//! cópia com procedência, exclusão com referência, cronograma linearizado com fechamento),
//! empresa errada, acesso direto por identificador, vínculo só no contrato, versão antiga,
//! chave repetida e reaproveitada, corrida pela reserva e pela mesma versão, reserva
//! vencida, gestor inativado, vínculo perdido e desfazer.
use super::*;
use crate::auth::organizations::BudgetQuery;
use canteiro_contracts::access::{AccessCommand, AccessRole as Role, ScopeKind};
use canteiro_contracts::budgets::*;

struct Shop {
    admin: Person,
    editor: Person,
    second: Person,
    viewer: Person,
    contract_only: Person,
    work: String,
    other_work: String,
    contract: String,
    scope: String,
    group: String,
    company: String,
}

fn none() -> BudgetQuery {
    BudgetQuery::default()
}
fn open(budget: &str) -> BudgetQuery {
    BudgetQuery {
        budget: Some(budget.into()),
        ..BudgetQuery::default()
    }
}

impl Fixture {
    async fn bctx(&self, p: &Person) -> BudgetsContext {
        let s = self.current_scope(p).await;
        BudgetsContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn bstate(&self, p: &Person, q: &BudgetQuery) -> Result<BudgetsState, AuthError> {
        self.service
            .budgets_context(&p.token, q)
            .await
            .map(|r| r.state)
    }
    async fn bx(&self, p: &Person, c: BudgetCommand) -> Result<BudgetsResponse, AuthError> {
        self.service
            .budgets_execute(&p.token, c, Some(Uuid::new_v4()), &none())
            .await
    }
    async fn bcount(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn bscope(
        &self,
        owner: &Person,
        kind: ScopeKind,
        name: &str,
        parent: Option<&str>,
    ) -> String {
        let r = self
            .access_command(
                owner,
                AccessCommand::CreateScope {
                    context: self.current_scope(owner).await,
                    kind,
                    name: name.into(),
                    parent_id: parent.map(str::to_owned),
                },
            )
            .await
            .unwrap();
        r.state
            .scopes
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
            .clone()
    }
    /// Empresa com obra, contrato, segunda obra vinculada ao contrato, referência de
    /// orçamento livre, grupo de serviço e as pessoas: orçamentista gestor (e), segundo
    /// orçamentista (s), quem consulta (v) e quem tem vínculo só no contrato (c).
    async fn budget_shop(&self, label: &str) -> Shop {
        let admin = self.person(&format!("{label}-admin"), true).await;
        let editor = self.person(&format!("{label}-orcamentista"), true).await;
        let second = self.person(&format!("{label}-segundo"), true).await;
        let viewer = self.person(&format!("{label}-consulta"), true).await;
        let contract_only = self.person(&format!("{label}-contrato"), true).await;
        let (company, _) = self
            .create(&admin, &format!("Construtora Fictícia {label}"))
            .await;
        self.select(&admin, &company).await;
        for p in [&editor, &second, &viewer, &contract_only] {
            self.join_access_company(&admin, p, &company).await;
        }
        let work = self
            .bscope(&admin, ScopeKind::Work, "Obra fictícia A", None)
            .await;
        let other_work = self
            .bscope(&admin, ScopeKind::Work, "Obra fictícia B", None)
            .await;
        let contract = self
            .bscope(
                &admin,
                ScopeKind::Contract,
                "Contrato fictício",
                Some(&work),
            )
            .await;
        let scope = self
            .bscope(
                &admin,
                ScopeKind::Budget,
                "Orçamento fictício",
                Some(&contract),
            )
            .await;
        let tenant = Uuid::parse_str(&company).unwrap();
        sqlx::query("INSERT INTO canteiro.works(tenant_id,id,nature,created_by,updated_by) VALUES($1,$2,'building',$3,$3)")
            .bind(tenant).bind(Uuid::parse_str(&other_work).unwrap()).bind(admin.id)
            .execute(&self.admin).await.unwrap();
        sqlx::query("INSERT INTO canteiro.work_links(tenant_id,id,work_id,kind,target_id,created_by) VALUES($1,$2,$3,'contract',$4,$5)")
            .bind(tenant).bind(Uuid::new_v4()).bind(Uuid::parse_str(&other_work).unwrap())
            .bind(Uuid::parse_str(&contract).unwrap()).bind(admin.id)
            .execute(&self.admin).await.unwrap();
        for p in [&editor, &second] {
            self.give_access(&admin, p, &scope, Role::Budgeter, "0", false)
                .await;
        }
        self.give_access(&admin, &viewer, &scope, Role::Viewer, "0", false)
            .await;
        self.give_access(
            &admin,
            &contract_only,
            &contract,
            Role::Budgeter,
            "0",
            false,
        )
        .await;
        let context = self.bctx(&admin).await;
        let group = self
            .bx(
                &admin,
                BudgetCommand::CreateServiceGroup {
                    context,
                    code: "sg-01".into(),
                    name: "Serviços preliminares".into(),
                },
            )
            .await
            .unwrap()
            .subject
            .unwrap();
        Shop {
            admin,
            editor,
            second,
            viewer,
            contract_only,
            work,
            other_work,
            contract,
            scope,
            group,
            company,
        }
    }
    /// Orçamento criado com a obra A e o orçamentista como gestor.
    async fn new_budget(&self, s: &Shop) -> String {
        let context = self.bctx(&s.admin).await;
        let id = self
            .bx(
                &s.admin,
                BudgetCommand::CreateBudget {
                    context,
                    scope_id: s.scope.clone(),
                    nature: "work".into(),
                    title: "Reforma fictícia".into(),
                    work_id: s.work.clone(),
                    variation_name: "Bloco A".into(),
                },
            )
            .await
            .unwrap()
            .subject
            .unwrap();
        for p in [&s.editor] {
            let context = self.bctx(&s.admin).await;
            self.bx(
                &s.admin,
                BudgetCommand::AddManager {
                    context,
                    budget_id: id.clone(),
                    user_email: p.email.clone(),
                },
            )
            .await
            .unwrap();
        }
        id
    }
    async fn revision(&self, p: &Person, budget: &str) -> RevisionDetail {
        self.bstate(p, &open(budget))
            .await
            .unwrap()
            .budget
            .unwrap()
            .revision
            .unwrap()
    }
    async fn open_edit(&self, p: &Person, revision: &str) -> Result<String, AuthError> {
        let context = self.bctx(p).await;
        let r = self
            .bx(
                p,
                BudgetCommand::OpenEdit {
                    context,
                    revision_id: revision.into(),
                },
            )
            .await?;
        let budget = r.subject.unwrap();
        let rev = r
            .state
            .budget
            .filter(|b| b.id == budget)
            .and_then(|b| b.revision)
            .unwrap_or(self.revision(p, &budget).await);
        Ok(rev.allocation.unwrap().lease_id.unwrap())
    }
    async fn change(
        &self,
        p: &Person,
        budget: &str,
        lease: &str,
        change: SheetChange,
    ) -> Result<BudgetsResponse, AuthError> {
        let rev = self.revision(p, budget).await;
        let context = self.bctx(p).await;
        self.bx(
            p,
            BudgetCommand::Sheet {
                context,
                revision_id: rev.id,
                lease_id: lease.into(),
                expected_version: rev.version,
                change,
            },
        )
        .await
    }
}

fn group_b_probe(rev: &RevisionDetail) -> String {
    row(rev, "Fundações B").id.clone()
}

fn row<'a>(rev: &'a RevisionDetail, title: &str) -> &'a SheetRow {
    rev.rows.iter().find(|r| r.title == title).unwrap()
}
fn add_item(node: &str, code: &str, q: &str, pu: &str) -> SheetChange {
    SheetChange::AddItem {
        node_id: node.into(),
        code: code.into(),
        description: format!("Serviço fictício {code}"),
        unit: "m²".into(),
        quantity: q.into(),
        unit_price: pu.into(),
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn budget_structure_totals_move_copy_delete_and_schedule_follow_the_acceptance() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("orc1").await;
    // A referência livre aparece para o administrador; o orçamento nasce com variação 1.
    let state = f.bstate(&s.admin, &none()).await.unwrap();
    assert!(state.free_scopes.iter().any(|x| x.id == s.scope));
    let budget = f.new_budget(&s).await;
    assert_eq!(budget, s.scope);
    assert!(
        f.bstate(&s.admin, &none())
            .await
            .unwrap()
            .free_scopes
            .is_empty()
    );
    // Critério 1: duas obras, duas variações; a mesma obra de novo é recusada.
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::CreateVariation {
            context,
            budget_id: budget.clone(),
            work_id: s.other_work.clone(),
            name: "Bloco B".into(),
        },
    )
    .await
    .unwrap();
    let context = f.bctx(&s.editor).await;
    error(
        f.bx(
            &s.editor,
            BudgetCommand::CreateVariation {
                context,
                budget_id: budget.clone(),
                work_id: s.work.clone(),
                name: "Etapa 2 da obra A".into(),
            },
        )
        .await,
        "variation_same_work",
    );
    let detail = f
        .bstate(&s.editor, &open(&budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    assert_eq!(detail.variations.len(), 2);
    assert!(detail.can.edit);
    // Consulta por padrão: alterar sem reservar pede Editar planilha.
    let rev = f.revision(&s.editor, &budget).await;
    assert!(rev.allocation.is_none());
    error(
        f.change(
            &s.editor,
            &budget,
            &Uuid::new_v4().to_string(),
            add_item(&rev.id, "X", "1", "1"),
        )
        .await,
        "edit_lost",
    );
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    // Grupo, etapa, subetapa e serviços; total da linha trunc(Q × PU, 2).
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Fundações".into(),
            service_group_id: Some(s.group.clone()),
        },
    )
    .await
    .unwrap();
    let group = row(&f.revision(&s.editor, &budget).await, "Fundações")
        .id
        .clone();
    for title in ["Estacas", "Blocos"] {
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::AddNode {
                kind: "stage".into(),
                parent_id: Some(group.clone()),
                title: title.into(),
                service_group_id: None,
            },
        )
        .await
        .unwrap();
    }
    let rev = f.revision(&s.editor, &budget).await;
    let (estacas, blocos) = (
        row(&rev, "Estacas").id.clone(),
        row(&rev, "Blocos").id.clone(),
    );
    f.change(
        &s.editor,
        &budget,
        &lease,
        add_item(&estacas, "EST-1", "3,333333", "0,335"),
    )
    .await
    .unwrap();
    f.change(
        &s.editor,
        &budget,
        &lease,
        add_item(&estacas, "EST-2", "10", "2,50"),
    )
    .await
    .unwrap();
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::PasteRows {
            node_id: blocos.clone(),
            text: "BLC-1\tForma fictícia\tm²\t2\t50,00\nBLC-2\tAço fictício\tkg\t100\t0,10".into(),
        },
    )
    .await
    .unwrap();
    let rev = f.revision(&s.editor, &budget).await;
    let est1 = rev.rows.iter().find(|r| r.code == "EST-1").unwrap();
    assert_eq!(est1.total_text, "R$ 1,11");
    assert_eq!(rev.total, "R$ 136,11");
    assert!(rev.reconciled);
    // Colagem com uma linha ruim não inclui nenhuma.
    let bad = f
        .change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::PasteRows {
                node_id: blocos.clone(),
                text: "OK-1\tLinha boa\tm²\t1\t1,00\nRUIM\tLinha ruim\tcaixa\t1\t1,00".into(),
            },
        )
        .await;
    error(bad, "paste_invalid");
    assert_eq!(f.revision(&s.editor, &budget).await.total, "R$ 136,11");
    // Critério 2: mover a etapa Blocos para baixo de Estacas não é permitido (etapa em
    // etapa); mover os serviços recortando mantém quantidades e total.
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::MoveNode {
                node_id: blocos.clone(),
                parent_id: Some(estacas.clone()),
            },
        )
        .await,
        "invalid_level",
    );
    let rev = f.revision(&s.editor, &budget).await;
    let moved: Vec<String> = rev
        .rows
        .iter()
        .filter(|r| r.code.starts_with("BLC"))
        .map(|r| r.id.clone())
        .collect();
    let before: Vec<(String, String)> = rev
        .rows
        .iter()
        .filter(|r| r.code.starts_with("BLC"))
        .map(|r| (r.quantity.clone(), r.unit_price.clone()))
        .collect();
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::Paste {
            node_id: estacas.clone(),
            mode: PasteMode::Move,
            source_revision_id: rev.id.clone(),
            item_ids: moved.clone(),
        },
    )
    .await
    .unwrap();
    let after = f.revision(&s.editor, &budget).await;
    assert_eq!(after.total, "R$ 136,11");
    let now: Vec<(String, String)> = after
        .rows
        .iter()
        .filter(|r| r.code.starts_with("BLC"))
        .map(|r| (r.quantity.clone(), r.unit_price.clone()))
        .collect();
    assert_eq!(before, now);
    assert!(
        after
            .rows
            .iter()
            .filter(|r| r.code.starts_with("BLC"))
            .all(|r| r.parent_id == estacas)
    );
    // Desfazer a última operação da própria pessoa devolve os serviços à etapa Blocos.
    let undo = after.undo.clone().unwrap();
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::Undo {
            operation_id: undo.id,
        },
    )
    .await
    .unwrap();
    let back = f.revision(&s.editor, &budget).await;
    assert!(
        back.rows
            .iter()
            .filter(|r| r.code.starts_with("BLC"))
            .all(|r| r.parent_id == blocos)
    );
    assert_eq!(back.total, "R$ 136,11");
    assert!(back.undo.is_none(), "desfazer não se desfaz");
    // Critério 3: copiar para a variação B registra a procedência.
    let detail = f
        .bstate(&s.editor, &open(&budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    let b_revision = detail.variations[1].revisions[0].id.clone();
    let a_revision = back.id.clone();
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::SelectRevision {
            context,
            budget_id: budget.clone(),
            revision_id: b_revision.clone(),
        },
    )
    .await
    .unwrap();
    let lease_b = f.open_edit(&s.editor, &b_revision).await.unwrap();
    f.change(
        &s.editor,
        &budget,
        &lease_b,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Fundações B".into(),
            service_group_id: Some(s.group.clone()),
        },
    )
    .await
    .unwrap();
    let fundacoes_b = row(&f.revision(&s.editor, &budget).await, "Fundações B")
        .id
        .clone();
    // Serviço fica em etapa (revisão 018, I3).
    f.change(
        &s.editor,
        &budget,
        &lease_b,
        SheetChange::AddNode {
            kind: "stage".into(),
            parent_id: Some(fundacoes_b),
            title: "Estacas B".into(),
            service_group_id: None,
        },
    )
    .await
    .unwrap();
    let rb = f.revision(&s.editor, &budget).await;
    assert_eq!(rb.id, b_revision);
    let group_b = row(&rb, "Estacas B").id.clone();
    // ORC02: a aba antiga, ainda na revisão A, grava só na revisão A, com a versão de A;
    // a reserva de A não grava em B, que passou a ser a selecionada.
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::Sheet {
            context,
            revision_id: a_revision.clone(),
            lease_id: lease.clone(),
            expected_version: back.version,
            change: SheetChange::RenameNode {
                node_id: row(&back, "Estacas").id.clone(),
                title: "Estacas da aba antiga".into(),
            },
        },
    )
    .await
    .unwrap();
    let after_b = f.revision(&s.editor, &budget).await;
    assert_eq!(
        (after_b.id.as_str(), after_b.version),
        (b_revision.as_str(), rb.version)
    );
    assert!(
        after_b
            .rows
            .iter()
            .all(|r| r.title != "Estacas da aba antiga")
    );
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_nodes WHERE revision_id='{a_revision}' AND title='Estacas da aba antiga'")).await,
        1
    );
    let context = f.bctx(&s.editor).await;
    error(
        f.bx(
            &s.editor,
            BudgetCommand::Sheet {
                context,
                revision_id: b_revision.clone(),
                lease_id: lease.clone(),
                expected_version: rb.version,
                change: SheetChange::RenameNode {
                    node_id: group_b_probe(&rb),
                    title: "Nunca".into(),
                },
            },
        )
        .await,
        "edit_lost",
    );
    let est2 = back
        .rows
        .iter()
        .find(|r| r.code == "EST-2")
        .unwrap()
        .id
        .clone();
    f.change(
        &s.editor,
        &budget,
        &lease_b,
        SheetChange::Paste {
            node_id: group_b.clone(),
            mode: PasteMode::Copy,
            source_revision_id: a_revision.clone(),
            item_ids: vec![est2.clone()],
        },
    )
    .await
    .unwrap();
    let rb = f.revision(&s.editor, &budget).await;
    let copy = rb.rows.iter().find(|r| r.code == "EST-2").unwrap();
    assert_eq!(copy.origin, "Copiado de orçamento");
    assert_eq!(copy.total_text, "R$ 25,00");
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_items WHERE origin_kind='copy' AND origin_item_id='{est2}' AND origin_revision_id='{a_revision}'")).await,
        1
    );
    // Recortar entre revisões é recusado.
    error(
        f.change(
            &s.editor,
            &budget,
            &lease_b,
            SheetChange::Paste {
                node_id: group_b.clone(),
                mode: PasteMode::Move,
                source_revision_id: a_revision.clone(),
                item_ids: vec![est2.clone()],
            },
        )
        .await,
        "invalid_input",
    );
    // Critério 4: excluir a origem com cópia pede decisão; confirmada, a cópia fica.
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::SelectRevision {
            context,
            budget_id: budget.clone(),
            revision_id: a_revision.clone(),
        },
    )
    .await
    .unwrap();
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::DeleteItems {
                item_ids: vec![est2.clone()],
                keep_copies: false,
            },
        )
        .await,
        "item_in_use",
    );
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::DeleteItems {
            item_ids: vec![est2.clone()],
            keep_copies: true,
        },
    )
    .await
    .unwrap();
    let ra = f.revision(&s.editor, &budget).await;
    assert_eq!(ra.total, "R$ 111,11");
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_items WHERE id='{est2}' AND removed_at IS NOT NULL")).await,
        1,
        "exclusão lógica"
    );
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_items WHERE origin_item_id='{est2}' AND removed_at IS NULL")).await,
        1,
        "a cópia continua"
    );
    // Critério 5: 90 dias em três períodos de 30; linearizar dá 33,34/33,33/33,33.
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::SetSchedule {
            start: "2027-01-01".into(),
            duration_days: "90".into(),
            policy: "DIAS_FIXOS_SICOP".into(),
            civil_reason: String::new(),
            confirm_reset: false,
        },
    )
    .await
    .unwrap();
    let ra = f.revision(&s.editor, &budget).await;
    let schedule = ra.schedule.clone().unwrap();
    assert_eq!(schedule.periods.len(), 3);
    assert!(!schedule.closed);
    assert!(ra.pending.iter().any(|p| p.contains("Sem distribuição")));
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::Linearize { group_ids: vec![] },
    )
    .await
    .unwrap();
    let ra = f.revision(&s.editor, &budget).await;
    let schedule = ra.schedule.clone().unwrap();
    assert_eq!(schedule.groups[0].percents, ["33.34", "33.33", "33.33"]);
    assert!(schedule.closed);
    assert_eq!(
        (schedule.start_text.as_str(), schedule.end_text.as_str()),
        ("01/01/2027", "31/03/2027"),
        "90 dias a partir de 01/01/2027: último dia 31/03/2027"
    );
    // Desfazer a linearização devolve a distribuição anterior; refazer dá o mesmo resultado.
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::Undo {
            operation_id: ra.undo.clone().unwrap().id,
        },
    )
    .await
    .unwrap();
    let undone = f.revision(&s.editor, &budget).await.schedule.unwrap();
    assert_eq!(undone.groups[0].percents, ["0.00", "0.00", "0.00"]);
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::Linearize { group_ids: vec![] },
    )
    .await
    .unwrap();
    let ra = f.revision(&s.editor, &budget).await;
    assert_eq!(
        ra.schedule.clone().unwrap().groups[0].percents,
        ["33.34", "33.33", "33.33"]
    );
    // Mudar o prazo com percentuais exige confirmação.
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::SetSchedule {
                start: "2027-01-01".into(),
                duration_days: "120".into(),
                policy: "DIAS_FIXOS_SICOP".into(),
                civil_reason: String::new(),
                confirm_reset: false,
            },
        )
        .await,
        "schedule_reset_required",
    );
    // Calendário civil sem justificativa é recusado.
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::SetSchedule {
                start: "2027-01-01".into(),
                duration_days: "90".into(),
                policy: "CALENDARIO_CIVIL".into(),
                civil_reason: String::new(),
                confirm_reset: true,
            },
        )
        .await,
        "civil_reason_required",
    );
    // Percentual com três casas é recusado sem gravar.
    let cell = CellInput {
        group_id: schedule.groups[0].group_id.clone(),
        period_id: schedule.periods[0].id.clone(),
        percent: "33,333".into(),
    };
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::SetPercents { cells: vec![cell] },
        )
        .await,
        "invalid_input",
    );
    // Auditoria com escopo do orçamento e total antes e depois.
    assert!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}' AND action='budget_sheet_changed'")).await
            >= 5
    );
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::ReleaseEdit {
            context,
            revision_id: a_revision.clone(),
            lease_id: lease.clone(),
        },
    )
    .await
    .unwrap();
    assert!(f.revision(&s.editor, &budget).await.allocation.is_none());
    let _ = (&s.contract, &s.second, &s.viewer, &s.contract_only);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn budget_access_company_version_replay_races_lease_and_manager_are_enforced() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("orc2").await;
    let other = f.budget_shop("orc3").await;
    let budget = f.new_budget(&s).await;
    let rev = f.revision(&s.editor, &budget).await;
    // Quem consulta vê, sem poder editar; vínculo só no contrato não vê; outra empresa não vê.
    let seen = f
        .bstate(&s.viewer, &open(&budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    assert!(!seen.can.edit);
    assert!(
        seen.professionals.is_empty(),
        "lista de profissionais só para quem edita"
    );
    error(f.open_edit(&s.viewer, &rev.id).await, "budget_forbidden");
    error(
        f.bstate(&s.contract_only, &open(&budget)).await,
        "budget_unavailable",
    );
    assert!(
        f.bstate(&s.contract_only, &none())
            .await
            .unwrap()
            .budgets
            .is_empty()
    );
    error(
        f.bstate(&other.admin, &open(&budget)).await,
        "budget_unavailable",
    );
    error(
        f.open_edit(&other.admin, &rev.id).await,
        "budget_unavailable",
    );
    let bogus = Uuid::new_v4().to_string();
    error(
        f.bstate(&s.editor, &open(&bogus)).await,
        "budget_unavailable",
    );
    // Orçamentista sem ser gestor não edita; gestor e criação de orçamento só pelo admin.
    error(f.open_edit(&s.second, &rev.id).await, "budget_forbidden");
    let context = f.bctx(&s.editor).await;
    error(
        f.bx(
            &s.editor,
            BudgetCommand::AddManager {
                context,
                budget_id: budget.clone(),
                user_email: s.second.email.clone(),
            },
        )
        .await,
        "budget_admin_required",
    );
    let context = f.bctx(&s.admin).await;
    error(
        f.bx(
            &s.admin,
            BudgetCommand::AddManager {
                context,
                budget_id: budget.clone(),
                user_email: s.viewer.email.clone(),
            },
        )
        .await,
        "invalid_input",
    );
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::AddManager {
            context,
            budget_id: budget.clone(),
            user_email: s.second.email.clone(),
        },
    )
    .await
    .unwrap();
    // Corrida pela reserva: só um dos dois gestores fica com a edição.
    let (a, b) = tokio::join!(
        f.open_edit(&s.editor, &rev.id),
        f.open_edit(&s.second, &rev.id)
    );
    assert!(a.is_ok() != b.is_ok(), "uma única reserva");
    let (holder, waiting, lease) = match (a, b) {
        (Ok(lease), Err(e)) => {
            assert_eq!(e.code(), "edit_allocated");
            (&s.editor, &s.second, lease)
        }
        (Err(e), Ok(lease)) => {
            assert_eq!(e.code(), "edit_allocated");
            (&s.second, &s.editor, lease)
        }
        _ => unreachable!(),
    };
    let shown = f.revision(waiting, &budget).await.allocation.unwrap();
    assert!(!shown.mine && shown.lease_id.is_none());
    // Revisão 020, M1 (decisão 0018, R12): outro gestor vê o papel, não o e-mail de quem
    // edita; a própria pessoa e o administrador com segundo fator veem o e-mail.
    assert_eq!(shown.holder, "Gestor do orçamento");
    let own = f.revision(holder, &budget).await.allocation.unwrap();
    assert_eq!(own.holder, holder.email);
    let by_admin = f.revision(&s.admin, &budget).await.allocation.unwrap();
    assert_eq!(by_admin.holder, holder.email);
    let by_viewer = f.revision(&s.viewer, &budget).await.allocation.unwrap();
    assert_eq!(by_viewer.holder, "Gestor do orçamento");
    // A chave de reserva de outra pessoa não vale.
    error(
        f.change(waiting, &budget, &lease, add_item(&rev.id, "X", "1", "1"))
            .await,
        "edit_allocated",
    );
    f.change(
        holder,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Estrutura".into(),
            service_group_id: Some(s.group.clone()),
        },
    )
    .await
    .unwrap();
    let estrutura = row(&f.revision(holder, &budget).await, "Estrutura")
        .id
        .clone();
    // Serviço fica em etapa (revisão 018, I3).
    f.change(
        holder,
        &budget,
        &lease,
        SheetChange::AddNode {
            kind: "stage".into(),
            parent_id: Some(estrutura),
            title: "Pilares".into(),
            service_group_id: None,
        },
    )
    .await
    .unwrap();
    let rev = f.revision(holder, &budget).await;
    let group = row(&rev, "Pilares").id.clone();
    // Versão antiga: a tela que não viu a última mudança é recusada.
    let context = f.bctx(holder).await;
    error(
        f.bx(
            holder,
            BudgetCommand::Sheet {
                context,
                revision_id: rev.id.clone(),
                lease_id: lease.clone(),
                expected_version: rev.version - 1,
                change: add_item(&group, "OLD", "1", "1"),
            },
        )
        .await,
        "version_conflict",
    );
    // Mesma chave e mesmo pedido repetidos: a resposta volta sem gravar de novo.
    let key = Uuid::new_v4();
    let context = f.bctx(holder).await;
    let command = BudgetCommand::Sheet {
        context,
        revision_id: rev.id.clone(),
        lease_id: lease.clone(),
        expected_version: rev.version,
        change: add_item(&group, "UNI-1", "2", "10"),
    };
    let first = f
        .service
        .budgets_execute(&holder.token, command.clone(), Some(key), &none())
        .await
        .unwrap();
    assert!(!first.replayed);
    let again = f
        .service
        .budgets_execute(&holder.token, command.clone(), Some(key), &none())
        .await
        .unwrap();
    assert!(again.replayed);
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.budget_items WHERE revision_id='{}' AND code='UNI-1'",
            rev.id
        ))
        .await,
        1
    );
    // Mesma chave com conteúdo diferente é recusada.
    let mut changed = command.clone();
    if let BudgetCommand::Sheet { change, .. } = &mut changed {
        *change = add_item(&group, "UNI-2", "2", "10");
    }
    error(
        f.service
            .budgets_execute(&holder.token, changed, Some(key), &none())
            .await,
        "operation_key_reused",
    );
    // Sem chave de operação não grava.
    let context = f.bctx(holder).await;
    error(
        f.service
            .budgets_execute(
                &holder.token,
                BudgetCommand::OpenEdit {
                    context,
                    revision_id: rev.id.clone(),
                },
                None,
                &none(),
            )
            .await,
        "operation_key_required",
    );
    // Corrida pela mesma versão: dois envios da mesma tela, um vale.
    let rev = f.revision(holder, &budget).await;
    let context = f.bctx(holder).await;
    let race = |code: &'static str| BudgetCommand::Sheet {
        context: context.clone(),
        revision_id: rev.id.clone(),
        lease_id: lease.clone(),
        expected_version: rev.version,
        change: add_item(&group, code, "1", "1"),
    };
    let (x, y) = tokio::join!(f.bx(holder, race("RACE-1")), f.bx(holder, race("RACE-2")));
    assert!(x.is_ok() != y.is_ok(), "uma única gravação na mesma versão");
    let lost = if x.is_err() { x } else { y };
    error(lost, "version_conflict");
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_items WHERE revision_id='{}' AND code LIKE 'RACE-%'", rev.id)).await,
        1
    );
    // Renovar a própria reserva estende o vencimento e não grava evento de auditoria.
    let fx = &f;
    let renew = |lease: &str| {
        let (holder, revision, lease) = (holder, rev.id.clone(), lease.to_owned());
        async move {
            let context = fx.bctx(holder).await;
            fx.bx(
                holder,
                BudgetCommand::RenewEdit {
                    context,
                    revision_id: revision,
                    lease_id: lease,
                },
            )
            .await
        }
    };
    let expiry = |id: String| async move {
        fx.bcount(&format!("SELECT (extract(epoch FROM expires_at) * 1000000)::bigint FROM canteiro.edit_allocations WHERE entity_id='{id}'")).await
    };
    let audit_before = f
        .bcount(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}'"
        ))
        .await;
    let before = expiry(rev.id.clone()).await;
    renew(&lease).await.unwrap();
    assert!(
        expiry(rev.id.clone()).await > before,
        "renovar estende a reserva"
    );
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}'"
        ))
        .await,
        audit_before
    );
    error(renew(&Uuid::new_v4().to_string()).await, "edit_lost");
    // Reserva vencida: a alteração é recusada e pede nova reserva.
    // O banco recusa mexer na reserva de outra pessoa (0032); o vencimento é simulado com
    // os gatilhos desligados só nesta transação do superusuário de teste.
    let mut admin_tx = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *admin_tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.edit_allocations SET acquired_at=clock_timestamp()-interval '10 minutes',renewed_at=clock_timestamp()-interval '10 minutes',expires_at=clock_timestamp()-interval '5 minutes' WHERE entity_id=$1")
        .bind(Uuid::parse_str(&rev.id).unwrap()).execute(&mut *admin_tx).await.unwrap();
    admin_tx.commit().await.unwrap();
    error(
        f.change(holder, &budget, &lease, add_item(&group, "LATE", "1", "1"))
            .await,
        "edit_lost",
    );
    error(renew(&lease).await, "edit_lost");
    // A outra pessoa retoma a reserva vencida; a retomada fica na auditoria.
    let lease2 = f.open_edit(waiting, &rev.id).await.unwrap();
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}' AND action='budget_edit_taken_over'")).await,
        1
    );
    // Gestor inativado perde a edição na hora, e a reserva termina.
    let waiting_id = waiting.id.to_string();
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::InactivateManager {
            context,
            budget_id: budget.clone(),
            user_id: waiting_id,
            reason: "Troca de equipe fictícia".into(),
        },
    )
    .await
    .unwrap();
    error(
        f.change(
            waiting,
            &budget,
            &lease2,
            add_item(&group, "GONE", "1", "1"),
        )
        .await,
        "budget_forbidden",
    );
    assert!(f.revision(&s.viewer, &budget).await.allocation.is_none());
    // Repetir a chave já registrada revalida o direito: gestor inativado não recebe a
    // resposta gravada.
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::InactivateManager {
            context,
            budget_id: budget.clone(),
            user_id: holder.id.to_string(),
            reason: "Fim do trabalho fictício".into(),
        },
    )
    .await
    .unwrap();
    error(
        f.service
            .budgets_execute(&holder.token, command, Some(key), &none())
            .await,
        "budget_forbidden",
    );
    // Vínculo perdido na empresa: nada mais é visto.
    sqlx::query("UPDATE canteiro.organization_members SET valid_until=clock_timestamp()-interval '1 minute' WHERE user_id=$1")
        .bind(holder.id).execute(&f.admin).await.ok();
    let gone = f.bstate(holder, &open(&budget)).await;
    assert!(gone.is_err() || gone.unwrap().budget.is_none());
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn catalog_codes_moves_between_groups_and_deletion_preview_follow_the_rules() {
    let f = Fixture::new(8).await;
    // Empresa com catálogo disponibilizado (quem prepara e quem revisa) e o orçamento.
    let t = f.catalog_team("orc4").await;
    let catalog = f.new_catalog(&t.prep, "Base fictícia de orçamento").await;
    let csv = format!("{HEAD}SRV-10;Serviço fictício de catálogo;servico;m²;12,345678\n");
    let edition = f.published(&t, &catalog, "2026-03", &csv).await;
    let no_catalog = f.person("orc4-sem-catalogo", true).await;
    f.join_access_company(&t.admin, &no_catalog, &t.company)
        .await;
    let work = f
        .bscope(&t.admin, ScopeKind::Work, "Obra fictícia C", None)
        .await;
    let contract = f
        .bscope(
            &t.admin,
            ScopeKind::Contract,
            "Contrato fictício C",
            Some(&work),
        )
        .await;
    let scope = f
        .bscope(
            &t.admin,
            ScopeKind::Budget,
            "Orçamento fictício C",
            Some(&contract),
        )
        .await;
    for p in [&t.viewer, &no_catalog] {
        f.give_access(&t.admin, p, &scope, Role::Budgeter, "0", false)
            .await;
    }
    let context = f.bctx(&t.admin).await;
    let group_kind = f
        .bx(
            &t.admin,
            BudgetCommand::CreateServiceGroup {
                context,
                code: "SG-C".into(),
                name: "Estrutura fictícia".into(),
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let context = f.bctx(&t.admin).await;
    let budget = f
        .bx(
            &t.admin,
            BudgetCommand::CreateBudget {
                context,
                scope_id: scope.clone(),
                nature: "maintenance".into(),
                title: "Manutenção fictícia".into(),
                work_id: work.clone(),
                variation_name: "Única".into(),
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    for p in [&t.viewer, &no_catalog] {
        let context = f.bctx(&t.admin).await;
        f.bx(
            &t.admin,
            BudgetCommand::AddManager {
                context,
                budget_id: budget.clone(),
                user_email: p.email.clone(),
            },
        )
        .await
        .unwrap();
    }
    let rev = f.revision(&t.viewer, &budget).await;
    let lease = f.open_edit(&t.viewer, &rev.id).await.unwrap();
    let node = |kind: &str, parent: Option<String>, title: &str| SheetChange::AddNode {
        kind: kind.into(),
        parent_id: parent,
        title: title.into(),
        service_group_id: (kind == "group").then(|| group_kind.clone()),
    };
    for title in ["Grupo A", "Grupo B"] {
        f.change(&t.viewer, &budget, &lease, node("group", None, title))
            .await
            .unwrap();
    }
    let r = f.revision(&t.viewer, &budget).await;
    let (ga, gb) = (row(&r, "Grupo A").id.clone(), row(&r, "Grupo B").id.clone());
    f.change(
        &t.viewer,
        &budget,
        &lease,
        node("stage", Some(ga.clone()), "Etapa móvel"),
    )
    .await
    .unwrap();
    let stage = row(&f.revision(&t.viewer, &budget).await, "Etapa móvel")
        .id
        .clone();
    // ORC13: inclusão pelo código com o preço da edição e a procedência registrada.
    f.change(
        &t.viewer,
        &budget,
        &lease,
        SheetChange::AddCatalogItem {
            node_id: stage.clone(),
            edition_id: edition.clone(),
            code: "SRV-10".into(),
            quantity: "3".into(),
        },
    )
    .await
    .unwrap();
    let r = f.revision(&t.viewer, &budget).await;
    let line = r.rows.iter().find(|x| x.code == "SRV-10").unwrap();
    assert_eq!(line.unit_price, "12.345678");
    assert_eq!(line.unit_price_text, "R$ 12,345678");
    assert_eq!(line.total_text, "R$ 37,03", "trunc(3 × 12,345678; 2)");
    assert_eq!(line.origin, "Catálogo");
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_items WHERE origin_kind='catalog' AND origin_edition_id='{edition}' AND unit_price=12.345678")).await,
        1
    );
    error(
        f.change(
            &t.viewer,
            &budget,
            &lease,
            SheetChange::AddCatalogItem {
                node_id: stage.clone(),
                edition_id: edition.clone(),
                code: "NAO-EXISTE".into(),
                quantity: "1".into(),
            },
        )
        .await,
        "invalid_input",
    );
    // ORC12: mover a etapa para o grupo B mantém o total e leva os serviços; mover o grupo
    // para dentro da própria etapa é recusado.
    error(
        f.change(
            &t.viewer,
            &budget,
            &lease,
            SheetChange::MoveNode {
                node_id: ga.clone(),
                parent_id: Some(stage.clone()),
            },
        )
        .await,
        "move_into_self",
    );
    f.change(
        &t.viewer,
        &budget,
        &lease,
        SheetChange::MoveNode {
            node_id: stage.clone(),
            parent_id: Some(gb.clone()),
        },
    )
    .await
    .unwrap();
    let r = f.revision(&t.viewer, &budget).await;
    assert_eq!(r.total, "R$ 37,03");
    let by_group: Vec<(String, String)> = r
        .groups
        .iter()
        .map(|g| (g.title.clone(), g.total.clone()))
        .collect();
    assert_eq!(
        by_group,
        [
            ("Grupo A".to_owned(), "R$ 0,00".to_owned()),
            ("Grupo B".to_owned(), "R$ 37,03".to_owned())
        ]
    );
    assert_eq!(row(&r, "Etapa móvel").parent_id, gb);
    assert_eq!(row(&r, "Etapa móvel").number, "2.1");
    // Desfazer devolve a etapa ao grupo A com o mesmo total.
    f.change(
        &t.viewer,
        &budget,
        &lease,
        SheetChange::Undo {
            operation_id: r.undo.clone().unwrap().id,
        },
    )
    .await
    .unwrap();
    let r = f.revision(&t.viewer, &budget).await;
    assert_eq!(row(&r, "Etapa móvel").parent_id, ga);
    assert_eq!(r.total, "R$ 37,03");
    // ORC15: excluir mostra o impacto antes e não grava sem confirmação.
    let item = r
        .rows
        .iter()
        .find(|x| x.code == "SRV-10")
        .unwrap()
        .id
        .clone();
    let preview = f
        .change(
            &t.viewer,
            &budget,
            &lease,
            SheetChange::DeleteItems {
                item_ids: vec![item.clone()],
                keep_copies: false,
            },
        )
        .await;
    let preview = match preview {
        Err(e) => e,
        Ok(_) => panic!("exclusão sem confirmação"),
    };
    assert_eq!(preview.code(), "delete_confirm_required");
    assert!(
        preview.message().contains("R$ 37,03"),
        "{}",
        preview.message()
    );
    assert_eq!(f.revision(&t.viewer, &budget).await.total, "R$ 37,03");
    f.change(
        &t.viewer,
        &budget,
        &lease,
        SheetChange::DeleteItems {
            item_ids: vec![item],
            keep_copies: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(f.revision(&t.viewer, &budget).await.total, "R$ 0,00");
    // Sem a permissão de catálogo, incluir pelo código é recusado.
    let context = f.bctx(&t.viewer).await;
    f.bx(
        &t.viewer,
        BudgetCommand::ReleaseEdit {
            context,
            revision_id: r.id.clone(),
            lease_id: lease,
        },
    )
    .await
    .unwrap();
    let other = f.open_edit(&no_catalog, &r.id).await.unwrap();
    error(
        f.change(
            &no_catalog,
            &budget,
            &other,
            SheetChange::AddCatalogItem {
                node_id: stage,
                edition_id: edition,
                code: "SRV-10".into(),
                quantity: "1".into(),
            },
        )
        .await,
        "budget_catalog_denied",
    );
    f.close().await;
}

/// Revisão 018: dados de gestores para quem só consulta (I1/O16), serviço fora do grupo
/// e numeração sem repetição (I3), procedência com preço alterado (I2), exclusão que pede
/// confirmação (B1) e corrida ao criar variação (M4).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_018_manager_data_levels_origin_confirmation_and_variation_race() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("r18").await;
    let budget = f.new_budget(&s).await;
    // I1/O16: o segundo orçamentista entra como gestor e é inativado com motivo.
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::AddManager {
            context,
            budget_id: budget.clone(),
            user_email: s.second.email.clone(),
        },
    )
    .await
    .unwrap();
    // Revisão 019 da correção 018, M1: o segundo gestor pratica um ato antes de ser
    // inativado (reserva a edição); quem consulta não lê o e-mail dele como autor.
    let rev0 = f.revision(&s.second, &budget).await;
    f.open_edit(&s.second, &rev0.id).await.unwrap();
    let reason = "Motivo fictício reservado à administração";
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::InactivateManager {
            context,
            budget_id: budget.clone(),
            user_id: s.second.id.to_string(),
            reason: reason.into(),
        },
    )
    .await
    .unwrap();
    let seen = f
        .bstate(&s.viewer, &open(&budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    let text = serde_json::to_string(&seen).unwrap();
    assert!(
        !text.contains(&s.second.email),
        "e-mail do inativado: {text}"
    );
    assert!(!text.contains(reason), "motivo: {text}");
    assert!(
        !text.contains(&s.second.id.to_string()),
        "identificador: {text}"
    );
    assert!(
        seen.managers
            .iter()
            .all(|m| m.active && m.user_id.is_empty())
    );
    assert!(seen.technical_professional_id.is_empty());
    // Quem edita vê o inativado e a data, sem o motivo; o administrador vê o motivo.
    let edit = f
        .bstate(&s.editor, &open(&budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    // Revisão 020, M1: quem edita vê o inativado pelo papel, sem o e-mail.
    let gone = edit.managers.iter().find(|m| !m.active).unwrap();
    assert_eq!(gone.email, "Gestor do orçamento");
    assert!(!gone.ended.contains(reason) && gone.user_id.is_empty());
    assert!(
        edit.managers
            .iter()
            .any(|m| m.active && m.email == s.editor.email),
        "o próprio e-mail"
    );
    let admin = f
        .bstate(&s.admin, &open(&budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    assert!(admin.managers.iter().any(|m| m.ended.contains(reason)
        && m.user_id == s.second.id.to_string()
        && m.email == s.second.email));
    // No histórico, quem consulta não lê o e-mail nem o motivo, nem o identificador.
    let viewer_history = f
        .service
        .history_context(&s.viewer.token, None, false)
        .await
        .unwrap();
    let history = serde_json::to_string(&viewer_history.state.events).unwrap();
    assert!(!history.contains(&s.second.email), "{history}");
    assert!(!history.contains(reason), "{history}");
    let budget_events: Vec<_> = viewer_history
        .state
        .events
        .iter()
        .filter(|e| e.action.starts_with("budget_manager_"))
        .collect();
    assert_eq!(budget_events.len(), 3, "{history}");
    assert!(budget_events.iter().all(|e| {
        e.changes
            .iter()
            .all(|c| c.before != s.editor.email && c.after != s.editor.email)
    }));
    let admin_history = f
        .service
        .history_context(&s.admin.token, None, true)
        .await
        .unwrap();
    let full = serde_json::to_string(&admin_history.state.events).unwrap();
    assert!(full.contains(reason) && full.contains(&s.second.email));
    let opened: Vec<_> = viewer_history
        .state
        .events
        .iter()
        .filter(|e| e.action == "budget_edit_opened")
        .collect();
    assert_eq!(opened.len(), 1, "{history}");
    assert_eq!(opened[0].author, "Gestor do orçamento");

    // I3: serviço direto no grupo é recusado; a numeração não se repete.
    let rev = f.revision(&s.editor, &budget).await;
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    let node = |kind: &str, parent: Option<String>, title: &str| SheetChange::AddNode {
        kind: kind.into(),
        parent_id: parent,
        title: title.into(),
        service_group_id: (kind == "group").then(|| s.group.clone()),
    };
    f.change(&s.editor, &budget, &lease, node("group", None, "Grupo R18"))
        .await
        .unwrap();
    let group = row(&f.revision(&s.editor, &budget).await, "Grupo R18")
        .id
        .clone();
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            add_item(&group, "G-1", "1", "1"),
        )
        .await,
        "item_in_group",
    );
    error(
        f.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::PasteRows {
                node_id: group.clone(),
                text: "G-2\tServiço fictício\tm²\t1\t1,00".into(),
            },
        )
        .await,
        "item_in_group",
    );
    f.change(
        &s.editor,
        &budget,
        &lease,
        node("stage", Some(group.clone()), "Etapa R18"),
    )
    .await
    .unwrap();
    let stage = row(&f.revision(&s.editor, &budget).await, "Etapa R18")
        .id
        .clone();
    f.change(
        &s.editor,
        &budget,
        &lease,
        node("substage", Some(stage.clone()), "Subetapa R18"),
    )
    .await
    .unwrap();
    for code in ["S-1", "S-2"] {
        f.change(
            &s.editor,
            &budget,
            &lease,
            add_item(&stage, code, "2", "2,50"),
        )
        .await
        .unwrap();
    }
    let rev = f.revision(&s.editor, &budget).await;
    let numbers: Vec<&str> = rev.rows.iter().map(|r| r.number.as_str()).collect();
    let unique: std::collections::BTreeSet<&str> = numbers.iter().copied().collect();
    assert_eq!(numbers.len(), unique.len(), "{numbers:?}");
    assert_eq!(row(&rev, "Subetapa R18").number, "1.1.3");
    // I2: cópia cujo preço muda depois diz que o preço foi alterado e mostra a referência.
    let s1 = rev
        .rows
        .iter()
        .find(|r| r.code == "S-1")
        .unwrap()
        .id
        .clone();
    let substage = row(&rev, "Subetapa R18").id.clone();
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::Paste {
            node_id: substage.clone(),
            mode: PasteMode::Copy,
            source_revision_id: rev.id.clone(),
            item_ids: vec![s1.clone()],
        },
    )
    .await
    .unwrap();
    let rev = f.revision(&s.editor, &budget).await;
    let copy = rev
        .rows
        .iter()
        .find(|r| r.code == "S-1" && r.parent_id == substage)
        .unwrap()
        .clone();
    assert_eq!(copy.origin, "Copiado de orçamento");
    f.change(
        &s.editor,
        &budget,
        &lease,
        SheetChange::EditItem {
            item_id: copy.id.clone(),
            description: copy.title.clone(),
            quantity: "2".into(),
            unit_price: "3,00".into(),
        },
    )
    .await
    .unwrap();
    let rev = f.revision(&s.editor, &budget).await;
    let changed = rev.rows.iter().find(|r| r.id == copy.id).unwrap();
    assert_eq!(
        changed.origin,
        "Copiado de orçamento, preço alterado (referência R$ 2,50)"
    );
    // B1: excluir serviço sem cópia em outro orçamento pede confirmação, e a tela usa a
    // mesma lista de códigos que abre a confirmação.
    let s2 = rev
        .rows
        .iter()
        .find(|r| r.code == "S-2")
        .unwrap()
        .id
        .clone();
    let refused = f
        .change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::DeleteItems {
                item_ids: vec![s2.clone()],
                keep_copies: false,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "delete_confirm_required");
    assert!(canteiro_contracts::budgets::CONFIRMATION_CODES.contains(&refused.code()));
    assert!(
        f.revision(&s.editor, &budget)
            .await
            .rows
            .iter()
            .any(|r| r.id == s2)
    );

    // M4: duas pessoas (cada uma com a própria sessão) criam variações ao mesmo tempo. O
    // administrador passa a ser também gestor, com vínculo de edição.
    f.give_access(&s.admin, &s.admin, &s.scope, Role::Budgeter, "0", false)
        .await;
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::AddManager {
            context,
            budget_id: budget.clone(),
            user_email: s.admin.email.clone(),
        },
    )
    .await
    .unwrap();
    let command =
        |context: BudgetsContext, work: &str, name: &str| BudgetCommand::CreateVariation {
            context,
            budget_id: budget.clone(),
            work_id: work.to_owned(),
            name: name.into(),
        };
    // Mesma obra: uma grava, a outra recebe a recusa da regra, nunca a mensagem genérica
    // de código repetido.
    let (c1, c2) = (f.bctx(&s.editor).await, f.bctx(&s.admin).await);
    let (a, b) = tokio::join!(
        f.bx(&s.editor, command(c1, &s.other_work, "Bloco B corrida 1")),
        f.bx(&s.admin, command(c2, &s.other_work, "Bloco B corrida 2"))
    );
    let results = [a, b];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let lost = results.into_iter().find_map(Result::err).unwrap();
    assert_eq!(lost.code(), "variation_same_work", "{}", lost.message());
    // Obras diferentes: as duas gravam, cada uma na sua posição, porque a segunda espera a
    // trava do orçamento e vê a variação da primeira.
    let tenant = Uuid::parse_str(&s.company).unwrap();
    let mut works = Vec::new();
    for name in ["Obra fictícia C", "Obra fictícia D", "Obra fictícia E"] {
        let id = f.bscope(&s.admin, ScopeKind::Work, name, None).await;
        let work = Uuid::parse_str(&id).unwrap();
        sqlx::query("INSERT INTO canteiro.works(tenant_id,id,nature,created_by,updated_by) VALUES($1,$2,'building',$3,$3)")
            .bind(tenant).bind(work).bind(s.admin.id)
            .execute(&f.admin).await.unwrap();
        sqlx::query("INSERT INTO canteiro.work_links(tenant_id,id,work_id,kind,target_id,created_by) VALUES($1,$2,$3,'contract',$4,$5)")
            .bind(tenant).bind(Uuid::new_v4()).bind(work)
            .bind(Uuid::parse_str(&s.contract).unwrap()).bind(s.admin.id)
            .execute(&f.admin).await.unwrap();
        works.push(id);
    }
    let (c1, c2) = (f.bctx(&s.editor).await, f.bctx(&s.admin).await);
    let (a, b) = tokio::join!(
        f.bx(&s.editor, command(c1, &works[0], "Bloco C corrida")),
        f.bx(&s.admin, command(c2, &works[1], "Bloco D corrida"))
    );
    assert!(a.is_ok(), "{:?}", a.err().map(|e| e.message().to_owned()));
    assert!(b.is_ok(), "{:?}", b.err().map(|e| e.message().to_owned()));
    // A criação espera quem segura o orçamento: com o orçamento travado por outra
    // transação, ela não lê as variações nem grava até a outra terminar (a espera é
    // menor que o limite de 1,5 s de espera por trava dos testes). A trava de teste não
    // impede a conferência da chave estrangeira da variação, só a trava da criação.
    let mut holder = f.admin.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM canteiro.budgets WHERE tenant_id=$1 AND id=$2 FOR NO KEY UPDATE")
        .bind(tenant)
        .bind(Uuid::parse_str(&budget).unwrap())
        .execute(&mut *holder)
        .await
        .unwrap();
    {
        let context = f.bctx(&s.editor).await;
        let waiting = f.bx(&s.editor, command(context, &works[2], "Bloco E espera"));
        tokio::pin!(waiting);
        let early = tokio::time::timeout(std::time::Duration::from_millis(700), &mut waiting).await;
        assert!(
            early.is_err(),
            "a criação da variação não esperou a trava do orçamento: {:?}",
            early.map(|r| r.map(|_| ()).map_err(|e| e.message().to_owned()))
        );
        holder.commit().await.unwrap();
        waiting.await.unwrap();
    }
    f.close().await;
}

#[path = "budget_sheets_tests.rs"]
mod budget_sheets_tests;

#[path = "budget_revisions_tests.rs"]
mod budget_revisions_tests;

#[path = "budget_reviews_tests.rs"]
mod budget_reviews_tests;
