//! Issue 20: revisões, cópia, duplicação e atualização de preços com base isolada e papéis
//! reais. Cobre os aceites de ORC07 (duplicar mantém 10,00; copiar com atualização usa
//! 11,00; a origem não muda), ORC21 (fator 1,10 sobre 100,00 dá 110,00 na revisão em
//! preparação; recusado na aprovada e vinculada) e ORC22 (dois entre dez; todos exige nova
//! confirmação e registra dez linhas), além de empresa errada, acesso direto, versão antiga,
//! chave repetida com outro conteúdo, corrida entre duas transações, vínculo perdido,
//! reserva vencida e prévia que mudou.
use super::*;
use canteiro_contracts::access::ScopeKind;
use canteiro_contracts::forms::format_decimal_pt_br;
use canteiro_domain::decimal::ExactDecimal;

fn at(budget: &str, revision: &str) -> BudgetQuery {
    BudgetQuery {
        budget: Some(budget.into()),
        revision: Some(revision.into()),
        ..BudgetQuery::default()
    }
}
fn d(v: &str) -> ExactDecimal {
    v.parse().unwrap()
}
fn price_of(rev: &RevisionDetail, code: &str) -> ExactDecimal {
    d(&rev.rows.iter().find(|r| r.code == code).unwrap().unit_price)
}

#[allow(clippy::too_many_arguments)]
fn prices(
    basis: &str,
    factor: &str,
    scope: &str,
    items: Vec<String>,
    confirm_all: bool,
    confirm_accumulate: bool,
    hash: &str,
) -> SheetChange {
    SheetChange::UpdatePrices {
        basis: basis.into(),
        factor: factor.into(),
        index_name: String::new(),
        index_base: String::new(),
        index_current: String::new(),
        base_month: String::new(),
        reference_month: "03/2026".into(),
        reason: "Reajuste fictício de teste".into(),
        scope: scope.into(),
        item_ids: items,
        confirm_all,
        confirm_accumulate,
        preview_hash: hash.into(),
    }
}

impl Fixture {
    async fn rev_at(&self, p: &Person, budget: &str, revision: &str) -> RevisionDetail {
        self.bstate(p, &at(budget, revision))
            .await
            .unwrap()
            .budget
            .unwrap()
            .revision
            .unwrap()
    }
    /// Estado que a etapa seguinte do fluxo ainda não grava (aprovação e vínculo com
    /// contrato): simulado com os gatilhos desligados só nesta transação do superusuário.
    async fn force_state(&self, revision: &str, state: &str, linked: bool) {
        let mut tx = self.admin.begin().await.unwrap();
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE canteiro.budget_revisions SET state=$2, contract_linked=$3 WHERE id=$1",
        )
        .bind(Uuid::parse_str(revision).unwrap())
        .bind(state)
        .bind(linked)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    #[allow(clippy::too_many_arguments)]
    async fn new_revision(
        &self,
        p: &Person,
        source: &RevisionDetail,
        mode: &str,
        edition: &str,
        hash: &str,
        key: Uuid,
    ) -> Result<BudgetsResponse, AuthError> {
        let context = self.bctx(p).await;
        self.service
            .budgets_execute(
                &p.token,
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id: source.id.clone(),
                    expected_version: source.version,
                    mode: mode.into(),
                    edition_id: edition.into(),
                    reason: "Revisão fictícia por mudança de preços".into(),
                    preview_hash: hash.into(),
                },
                Some(key),
                &none(),
            )
            .await
    }
    /// Prévia e confirmação com o resumo devolvido.
    async fn create_from(
        &self,
        p: &Person,
        source: &RevisionDetail,
        mode: &str,
        edition: &str,
    ) -> (ChangePreview, String) {
        let preview = self
            .new_revision(p, source, mode, edition, "", Uuid::new_v4())
            .await
            .unwrap()
            .preview
            .unwrap();
        let created = self
            .new_revision(p, source, mode, edition, &preview.hash, Uuid::new_v4())
            .await
            .unwrap();
        assert!(created.preview.is_none());
        (*preview, created.subject.unwrap())
    }
    async fn on_rev(
        &self,
        p: &Person,
        rev: &RevisionDetail,
        lease: &str,
        change: SheetChange,
    ) -> Result<BudgetsResponse, AuthError> {
        let context = self.bctx(p).await;
        self.bx(
            p,
            BudgetCommand::Sheet {
                context,
                revision_id: rev.id.clone(),
                lease_id: lease.into(),
                expected_version: rev.version,
                change,
            },
        )
        .await
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn new_revisions_duplicate_or_update_prices_and_never_touch_the_source() {
    let f = Fixture::new(8).await;
    let t = f.catalog_team("rev1").await;
    let catalog = f.new_catalog(&t.prep, "Base fictícia de revisões").await;
    let march = f
        .published(
            &t,
            &catalog,
            "2026-03",
            &format!("{HEAD}SRV-10;Serviço fictício de catálogo;servico;m²;10,00\nSRV-30;Serviço fictício sem reajuste;servico;m²;7,00\n"),
        )
        .await;
    let april = f
        .published(
            &t,
            &catalog,
            "2026-04",
            // Revisão 020, I2: SRV-40 está na edição de abril em outra unidade.
            &format!("{HEAD}SRV-10;Serviço fictício de catálogo;servico;m²;11,00\nSRV-40;Serviço fictício em outra unidade;servico;m;6,00\n"),
        )
        .await;
    let no_catalog = f.person("rev1-sem-catalogo", true).await;
    let reader = f.person("rev1-consulta", true).await;
    for p in [&no_catalog, &reader] {
        f.join_access_company(&t.admin, p, &t.company).await;
    }
    let work = f
        .bscope(&t.admin, ScopeKind::Work, "Obra fictícia R", None)
        .await;
    let contract = f
        .bscope(
            &t.admin,
            ScopeKind::Contract,
            "Contrato fictício R",
            Some(&work),
        )
        .await;
    let scope = f
        .bscope(
            &t.admin,
            ScopeKind::Budget,
            "Orçamento fictício R",
            Some(&contract),
        )
        .await;
    for p in [&t.viewer, &no_catalog] {
        f.give_access(&t.admin, p, &scope, Role::Budgeter, "0", false)
            .await;
    }
    f.give_access(&t.admin, &reader, &scope, Role::Viewer, "0", false)
        .await;
    let context = f.bctx(&t.admin).await;
    let kind = f
        .bx(
            &t.admin,
            BudgetCommand::CreateServiceGroup {
                context,
                code: "SG-R".into(),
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
                nature: "work".into(),
                title: "Reforma fictícia R".into(),
                work_id: work.clone(),
                variation_name: "Bloco R".into(),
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
    let m = &t.viewer;
    let r1 = f.revision(m, &budget).await;
    let lease = f.open_edit(m, &r1.id).await.unwrap();
    f.on_rev(
        m,
        &r1,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Grupo R".into(),
            service_group_id: Some(kind.clone()),
        },
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &r1.id).await;
    let group = row(&r, "Grupo R").id.clone();
    f.on_rev(
        m,
        &r,
        &lease,
        SheetChange::AddNode {
            kind: "stage".into(),
            parent_id: Some(group.clone()),
            title: "Etapa R".into(),
            service_group_id: None,
        },
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &r1.id).await;
    let stage = row(&r, "Etapa R").id.clone();
    f.on_rev(
        m,
        &r,
        &lease,
        SheetChange::AddCatalogItem {
            node_id: stage.clone(),
            edition_id: march.clone(),
            code: "SRV-10".into(),
            quantity: "2".into(),
        },
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &r1.id).await;
    f.on_rev(m, &r, &lease, add_item(&stage, "SRV-30", "3", "7"))
        .await
        .unwrap();
    let r = f.rev_at(m, &budget, &r1.id).await;
    f.on_rev(m, &r, &lease, add_item(&stage, "SRV-40", "2", "5"))
        .await
        .unwrap();
    let r = f.rev_at(m, &budget, &r1.id).await;
    f.on_rev(
        m,
        &r,
        &lease,
        SheetChange::SetSchedule {
            start: "2026-03-02".into(),
            duration_days: "60".into(),
            policy: "DIAS_FIXOS_SICOP".into(),
            civil_reason: String::new(),
            confirm_reset: false,
        },
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &r1.id).await;
    f.on_rev(m, &r, &lease, SheetChange::Linearize { group_ids: vec![] })
        .await
        .unwrap();
    let r1 = f.rev_at(m, &budget, &r1.id).await;
    assert_eq!(price_of(&r1, "SRV-10"), d("10"));
    // Uma revisão em preparação por variação: com a revisão 1 em conferência, nova
    // revisão é recusada, e a tela explica.
    assert!(!r1.new_revision.as_ref().unwrap().allowed);
    error(
        f.new_revision(m, &r1, "duplicate", "", "", Uuid::new_v4())
            .await,
        "revision_in_preparation",
    );
    // A revisão 1 é aprovada (estado da issue seguinte, simulado aqui) e fica travada.
    f.force_state(&r1.id, "approved", false).await;
    let r1 = f.rev_at(m, &budget, &r1.id).await;
    assert!(!r1.editable);
    assert!(r1.new_revision.as_ref().unwrap().allowed);
    let rows_before = r1.rows.clone();
    let audit_before = f
        .bcount(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}'"
        ))
        .await;
    // Prévia não grava nada e não pede chave de operação.
    let preview = f
        .service
        .budgets_execute(
            &m.token,
            BudgetCommand::CreateRevision {
                context: f.bctx(m).await,
                source_revision_id: r1.id.clone(),
                expected_version: r1.version,
                mode: "duplicate".into(),
                edition_id: String::new(),
                reason: "Revisão fictícia por mudança de preços".into(),
                preview_hash: String::new(),
            },
            None,
            &none(),
        )
        .await
        .unwrap()
        .preview
        .unwrap();
    assert_eq!(preview.affected, 0);
    assert_eq!(preview.unchanged, 3);
    assert_eq!(preview.total_before, preview.total_after);
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{budget}'"
        ))
        .await,
        audit_before
    );
    // Versão antiga e prévia diferente: recusadas.
    let mut old = r1.clone();
    old.version -= 1;
    error(
        f.new_revision(m, &old, "duplicate", "", "", Uuid::new_v4())
            .await,
        "version_conflict",
    );
    error(
        f.new_revision(m, &r1, "duplicate", "", &"0".repeat(64), Uuid::new_v4())
            .await,
        "preview_changed",
    );
    // Revisão 020, M8: documento anexado no alcance do orçamento antes da nova revisão.
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    f.give_access(&t.admin, &t.admin, &scope, Role::Manager, "0", false)
        .await;
    let memorial = samples::pdf("Memorial fictício do orçamento");
    let (_, sent) = f
        .send(
            &t.admin,
            files,
            Send {
                bytes: memorial.clone(),
                ..pdf_send(&scope, "")
            },
        )
        .await
        .unwrap();
    assert_eq!(
        sent.settled,
        Settled::Accepted {
            number: 1,
            copied: true
        }
    );
    let documents_before = f.docs(&t.admin, Some(&scope), None).await.state.documents;
    assert_eq!(documents_before.len(), 1);
    let document_rows = |f: &Fixture| {
        let admin = f.admin.clone();
        let scope = scope.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "SELECT d.id::text||'|'||d.scope_id::text||'|'||d.version::text||'|'||(SELECT count(*) FROM canteiro.document_versions v WHERE v.document_id=d.id)::text FROM canteiro.documents d WHERE d.scope_id=$1 ORDER BY d.id",
            )
            .bind(Uuid::parse_str(&scope).unwrap())
            .fetch_all(&admin)
            .await
            .unwrap()
        }
    };
    let rows_of_documents = document_rows(&f).await;
    // Duplicar mantém 10,00 (ORC07); a mesma chave com o mesmo conteúdo repete a resposta;
    // com outro conteúdo é recusada.
    let key = Uuid::new_v4();
    let created = f
        .new_revision(m, &r1, "duplicate", "", &preview.hash, key)
        .await
        .unwrap();
    let r2_id = created.subject.clone().unwrap();
    let again = f
        .new_revision(m, &r1, "duplicate", "", &preview.hash, key)
        .await
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.subject.as_deref(), Some(r2_id.as_str()));
    error(
        f.new_revision(m, &r1, "update", &april, "", key).await,
        "revision_in_preparation",
    );
    let context = f.bctx(m).await;
    error(
        f.service
            .budgets_execute(
                &m.token,
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id: r1.id.clone(),
                    expected_version: r1.version,
                    mode: "duplicate".into(),
                    edition_id: String::new(),
                    reason: "Outro motivo fictício de revisão".into(),
                    preview_hash: preview.hash.clone(),
                },
                Some(key),
                &none(),
            )
            .await,
        "operation_key_reused",
    );
    let r2 = f.rev_at(m, &budget, &r2_id).await;
    assert_eq!(r2.sequence, 2);
    assert!(r2.editable);
    assert_eq!(price_of(&r2, "SRV-10"), d("10"));
    assert_eq!(price_of(&r2, "SRV-30"), d("7"));
    assert_eq!(r2.total, r1.total);
    assert_eq!(r2.rows.len(), r1.rows.len());
    let lineage = r2.lineage.clone().unwrap();
    assert_eq!(lineage.source_sequence, 1);
    assert_eq!(lineage.mode_label, "Duplicada mantendo preços");
    assert_eq!(lineage.author, m.email);
    let s1 = r1.schedule.clone().unwrap();
    let s2 = r2.schedule.clone().unwrap();
    assert_eq!(s1.periods.len(), s2.periods.len());
    assert!(
        s2.groups.iter().all(|g| g.closed),
        "cronograma copiado fecha"
    );
    // Revisão 020, M8: o documento do orçamento continua o mesmo, na mesma versão e no
    // mesmo alcance; a revisão 2 não herda nem copia documento.
    assert_eq!(document_rows(&f).await, rows_of_documents);
    let documents_after = f.docs(&t.admin, Some(&scope), None).await.state.documents;
    assert_eq!(documents_after, documents_before);
    let detail = f
        .docs(&t.admin, None, Some(&documents_after[0].id))
        .await
        .state
        .detail
        .unwrap();
    assert_eq!(detail.versions.len(), 1);
    assert_eq!(detail.versions[0].sha256, sha_hex(&memorial));
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.documents WHERE scope_id::text IN ('{r2_id}','{}')",
            r1.id
        ))
        .await,
        0
    );
    // A edição da nova revisão fica reservada para quem criou.
    assert!(r2.allocation.as_ref().is_some_and(|a| a.mine));
    // Quem só consulta vê a origem sem o e-mail do autor e não pode criar revisão.
    let seen = f.rev_at(&reader, &budget, &r2_id).await;
    assert_eq!(seen.lineage.unwrap().author, "Gestor do orçamento");
    assert!(seen.new_revision.is_none());
    error(
        f.new_revision(&reader, &r1, "duplicate", "", "", Uuid::new_v4())
            .await,
        "budget_forbidden",
    );
    // Copiar com atualização usa 11,00 da edição de abril; SRV-30 não está nela e mantém
    // o preço. A revisão 1 continua com 10,00.
    f.force_state(&r2_id, "approved", false).await;
    let (p3, r3_id) = f.create_from(m, &r1, "update", &april).await;
    assert_eq!(p3.affected, 1);
    assert_eq!(p3.warnings.len(), 1);
    assert!(
        p3.warnings[0].starts_with("2 serviço(s) mantêm o preço"),
        "{:?}",
        p3.warnings
    );
    let r3 = f.rev_at(m, &budget, &r3_id).await;
    assert_eq!(r3.sequence, 3);
    assert_eq!(price_of(&r3, "SRV-10"), d("11"));
    assert_eq!(price_of(&r3, "SRV-30"), d("7"));
    // Revisão 020, I2: unidade diferente na edição; mantém o preço e a procedência da
    // origem (manual), sem receber o preço de 6,00.
    assert_eq!(price_of(&r3, "SRV-40"), d("5"));
    let kept: (String, Option<String>) = sqlx::query_as(
        "SELECT origin_kind,origin_edition_id::text FROM canteiro.budget_items WHERE revision_id=$1 AND code='SRV-40' AND removed_at IS NULL",
    )
    .bind(Uuid::parse_str(&r3_id).unwrap())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!((kept.0.as_str(), kept.1), ("manual", None));
    assert_eq!(
        r3.lineage.unwrap().mode_label,
        "Criada com preços atualizados"
    );
    let r1_after = f.rev_at(m, &budget, &r1.id).await;
    assert_eq!(r1_after.rows, rows_before);
    assert_eq!(r1_after.version, r1.version);
    assert_eq!(price_of(&r1_after, "SRV-10"), d("10"));
    // Sem consulta ao catálogo: atualizar é recusado; duplicar continua possível.
    f.force_state(&r3_id, "approved", false).await;
    error(
        f.new_revision(&no_catalog, &r1, "update", &april, "", Uuid::new_v4())
            .await,
        "catalog_required",
    );
    // Duas transações ao mesmo tempo, de origens diferentes na mesma variação: uma cria.
    let r3 = f.rev_at(m, &budget, &r3_id).await;
    let pa = f
        .new_revision(m, &r1, "duplicate", "", "", Uuid::new_v4())
        .await
        .unwrap()
        .preview
        .unwrap();
    let pb = f
        .new_revision(m, &r3, "duplicate", "", "", Uuid::new_v4())
        .await
        .unwrap()
        .preview
        .unwrap();
    let (a, b) = tokio::join!(
        f.new_revision(m, &r1, "duplicate", "", &pa.hash, Uuid::new_v4()),
        f.new_revision(m, &r3, "duplicate", "", &pb.hash, Uuid::new_v4())
    );
    assert_eq!(
        [a.is_ok(), b.is_ok()].iter().filter(|x| **x).count(),
        1,
        "uma só revisão em preparação"
    );
    let failed = if a.is_err() { a } else { b };
    error(failed, "revision_in_preparation");
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.budget_revisions WHERE budget_id='{budget}' AND state='in_review'"
        ))
        .await,
        1
    );
    // Empresa errada e acesso direto por identificador: a mesma resposta de inexistente.
    let other = f.budget_shop("rev1-outra").await;
    error(
        f.new_revision(&other.editor, &r1, "duplicate", "", "", Uuid::new_v4())
            .await,
        "budget_unavailable",
    );
    let mut ghost = r1.clone();
    ghost.id = Uuid::new_v4().to_string();
    error(
        f.new_revision(m, &ghost, "duplicate", "", "", Uuid::new_v4())
            .await,
        "budget_unavailable",
    );
    // Auditoria com origem, modo, motivo e totais; sem lista de linhas.
    let audited: String = sqlx::query_scalar(
        "SELECT after::text FROM canteiro.audit_events WHERE action='budget_revision_created' AND entity_id=$1",
    )
    .bind(Uuid::parse_str(&r3_id).unwrap())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert!(audited.contains("\"revisao_origem\": 1"), "{audited}");
    assert!(audited.contains("Criada com preços atualizados"));
    assert!(audited.contains("\"precos_alterados\": 1"));
    // Vínculo perdido: o gestor inativado não cria revisão.
    let in_review: String = sqlx::query_scalar(
        "SELECT id::text FROM canteiro.budget_revisions WHERE budget_id=$1 AND state='in_review'",
    )
    .bind(Uuid::parse_str(&budget).unwrap())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    f.force_state(&in_review, "approved", false).await;
    let context = f.bctx(&t.admin).await;
    f.bx(
        &t.admin,
        BudgetCommand::InactivateManager {
            context,
            budget_id: budget.clone(),
            user_id: no_catalog.id.to_string(),
            reason: "Troca de equipe fictícia".into(),
        },
    )
    .await
    .unwrap();
    error(
        f.new_revision(&no_catalog, &r1, "duplicate", "", "", Uuid::new_v4())
            .await,
        "budget_forbidden",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn factor_and_index_update_only_the_chosen_lines_of_the_revision_in_preparation() {
    let f = Fixture::new(8).await;
    let s = f.budget_shop("rev2").await;
    let budget = f.new_budget(&s).await;
    let m = &s.editor;
    let r = f.revision(m, &budget).await;
    let rid = r.id.clone();
    let lease = f.open_edit(m, &rid).await.unwrap();
    f.on_rev(
        m,
        &r,
        &lease,
        SheetChange::AddNode {
            kind: "group".into(),
            parent_id: None,
            title: "Grupo P".into(),
            service_group_id: Some(s.group.clone()),
        },
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &rid).await;
    let group = row(&r, "Grupo P").id.clone();
    f.on_rev(
        m,
        &r,
        &lease,
        SheetChange::AddNode {
            kind: "stage".into(),
            parent_id: Some(group),
            title: "Etapa P".into(),
            service_group_id: None,
        },
    )
    .await
    .unwrap();
    let stage = row(&f.rev_at(m, &budget, &rid).await, "Etapa P").id.clone();
    for n in 1..=10 {
        let r = f.rev_at(m, &budget, &rid).await;
        f.on_rev(
            m,
            &r,
            &lease,
            add_item(&stage, &format!("P-{n:02}"), "1", "100"),
        )
        .await
        .unwrap();
    }
    let r = f.rev_at(m, &budget, &rid).await;
    let id_of =
        |r: &RevisionDetail, code: &str| r.rows.iter().find(|x| x.code == code).unwrap().id.clone();
    let two = vec![id_of(&r, "P-01"), id_of(&r, "P-02")];
    // ORC22: dois entre dez. Prévia sem chave, depois confirmação.
    let preview = f
        .on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,10", "selection", two.clone(), false, false, ""),
        )
        .await
        .unwrap()
        .preview
        .unwrap();
    assert_eq!((preview.affected, preview.lines.len()), (2, 2));
    assert!(!preview.needs_all_confirmation);
    assert_eq!(preview.total_before, "R$ 200,00");
    assert_eq!(preview.total_after, "R$ 220,00");
    // Fator fora da faixa e competência inválida: recusados com explicação.
    for bad in ["0", "11", "-1", "abc"] {
        error(
            f.on_rev(
                m,
                &r,
                &lease,
                prices("factor", bad, "selection", two.clone(), false, false, ""),
            )
            .await,
            "invalid_input",
        );
    }
    let mut month = prices("factor", "1,1", "selection", two.clone(), false, false, "");
    if let SheetChange::UpdatePrices {
        reference_month, ..
    } = &mut month
    {
        *reference_month = "13/2026".into();
    }
    error(f.on_rev(m, &r, &lease, month).await, "invalid_input");
    // Prévia e gravação com a mesma conta: 100,00 × 1,10 = 110,00 (ORC21).
    f.on_rev(
        m,
        &r,
        &lease,
        prices(
            "factor",
            "1,10",
            "selection",
            two.clone(),
            false,
            false,
            &preview.hash,
        ),
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &rid).await;
    assert_eq!(price_of(&r, "P-01"), d("110"));
    assert_eq!(price_of(&r, "P-02"), d("110"));
    assert_eq!(price_of(&r, "P-03"), d("100"));
    assert_eq!(r.price_updates.len(), 1);
    assert_eq!(r.price_updates[0].lines, 2);
    // Versão antiga: a prévia guardada não vale mais.
    error(
        f.on_rev(
            m,
            &r,
            &lease,
            prices(
                "factor",
                "1,10",
                "selection",
                two.clone(),
                false,
                false,
                &preview.hash,
            ),
        )
        .await,
        "preview_changed",
    );
    let mut stale = r.clone();
    stale.version -= 1;
    error(
        f.on_rev(
            m,
            &stale,
            &lease,
            prices("factor", "1,10", "all", vec![], false, false, ""),
        )
        .await,
        "version_conflict",
    );
    // Todos: prévia avisa os dez serviços e o acúmulo; cada confirmação é exigida.
    let all = f
        .on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,10", "all", vec![], false, false, ""),
        )
        .await
        .unwrap()
        .preview
        .unwrap();
    assert!(all.needs_all_confirmation);
    assert_eq!(all.all_count, 10);
    assert!(all.needs_accumulate_confirmation);
    assert_eq!(all.accumulated_count, 2);
    error(
        f.on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,10", "all", vec![], false, true, &all.hash),
        )
        .await,
        "all_confirm_required",
    );
    error(
        f.on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,10", "all", vec![], true, false, &all.hash),
        )
        .await,
        "accumulate_confirm_required",
    );
    // Duas confirmações iguais ao mesmo tempo: uma grava, a outra encontra a versão nova.
    let (a, b) = tokio::join!(
        f.on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,10", "all", vec![], true, true, &all.hash)
        ),
        f.on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,10", "all", vec![], true, true, &all.hash)
        )
    );
    assert_eq!([a.is_ok(), b.is_ok()].iter().filter(|x| **x).count(), 1);
    let failed = if a.is_err() { a } else { b };
    match failed {
        Err(e) => assert!(
            ["version_conflict", "preview_changed", "budget_refused"].contains(&e.code()),
            "{}",
            e.code()
        ),
        Ok(_) => unreachable!(),
    }
    let r = f.rev_at(m, &budget, &rid).await;
    assert_eq!(price_of(&r, "P-01"), d("121"));
    assert_eq!(price_of(&r, "P-10"), d("110"));
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.budget_price_update_lines l JOIN canteiro.budget_price_updates u ON u.tenant_id=l.tenant_id AND u.id=l.update_id WHERE u.revision_id='{rid}' AND u.scope='all'"
        ))
        .await,
        10,
        "a ação em todos registra dez linhas atingidas"
    );
    // Desfazer volta os preços; o registro fica e aparece como desfeito.
    let undo = r.undo.clone().unwrap();
    f.on_rev(
        m,
        &r,
        &lease,
        SheetChange::Undo {
            operation_id: undo.id,
        },
    )
    .await
    .unwrap();
    let r = f.rev_at(m, &budget, &rid).await;
    assert_eq!(price_of(&r, "P-01"), d("110"));
    assert_eq!(price_of(&r, "P-10"), d("100"));
    assert!(r.price_updates.iter().any(|u| u.undone));
    // Por índice: 105 ÷ 100 = 1,05 sobre um serviço ainda não atualizado.
    let mut index = prices(
        "index",
        "",
        "selection",
        vec![id_of(&r, "P-03")],
        false,
        false,
        "",
    );
    if let SheetChange::UpdatePrices {
        index_name,
        index_base,
        index_current,
        base_month,
        ..
    } = &mut index
    {
        *index_name = "Índice fictício".into();
        *index_base = "100".into();
        *index_current = "105".into();
        *base_month = "01/2026".into();
    }
    let p = f
        .on_rev(m, &r, &lease, index.clone())
        .await
        .unwrap()
        .preview
        .unwrap();
    assert!(
        !p.needs_accumulate_confirmation,
        "atualização desfeita não acumula"
    );
    if let SheetChange::UpdatePrices { preview_hash, .. } = &mut index {
        *preview_hash = p.hash.clone();
    }
    let before_index = r.clone();
    f.on_rev(m, &r, &lease, index).await.unwrap();
    let r = f.rev_at(m, &budget, &rid).await;
    assert_eq!(price_of(&r, "P-03"), d("105"));
    assert_eq!(r.price_updates[0].factor, "1,05");
    // Revisão 020, M5: só a linha escolhida muda; as outras nove ficam como estavam e o
    // total sobe exatamente 5,00.
    for n in (1..=10).filter(|n| *n != 3) {
        let code = format!("P-{n:02}");
        assert_eq!(
            price_of(&r, &code),
            price_of(&before_index, &code),
            "{code}"
        );
    }
    let sum = |rev: &RevisionDetail| {
        rev.rows
            .iter()
            .filter(|x| x.code.starts_with("P-"))
            .fold(ExactDecimal::ZERO, |acc, x| {
                acc.checked_add(price_of(rev, &x.code)).unwrap()
            })
    };
    assert_eq!(sum(&r), sum(&before_index).checked_add(d("5")).unwrap());
    assert_eq!(
        r.total,
        format!(
            "R$ {}",
            format_decimal_pt_br(&sum(&r).fixed_text(2).unwrap())
        )
    );
    // Quem edita lê o motivo e o índice informado.
    assert!(
        r.price_updates[0].index.contains("Índice fictício"),
        "{}",
        r.price_updates[0].index
    );
    // Quem só consulta vê o histórico sem o e-mail de quem atualizou, sem o motivo e sem
    // o nome do índice, textos livres (revisão 020, M2).
    let seen = f.rev_at(&s.viewer, &budget, &rid).await;
    assert!(
        seen.price_updates
            .iter()
            .all(|u| u.author == "Gestor do orçamento")
    );
    assert!(
        seen.price_updates
            .iter()
            .all(|u| u.reason.is_empty() || u.reason.starts_with("Registrado; visível")),
        "{:?}",
        seen.price_updates
    );
    assert!(
        !seen.price_updates[0].index.contains("Índice fictício"),
        "{}",
        seen.price_updates[0].index
    );
    // Reserva vencida: nem a prévia vale.
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.edit_allocations SET acquired_at=clock_timestamp()-interval '10 minutes',renewed_at=clock_timestamp()-interval '10 minutes',expires_at=clock_timestamp()-interval '5 minutes' WHERE entity_id=$1")
        .bind(Uuid::parse_str(&rid).unwrap()).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    error(
        f.on_rev(
            m,
            &r,
            &lease,
            prices("factor", "1,1", "selection", two.clone(), false, false, ""),
        )
        .await,
        "edit_lost",
    );
    let lease = f.open_edit(m, &rid).await.unwrap();
    // Quem só consulta e outra empresa não atualizam.
    error(
        f.on_rev(
            &s.viewer,
            &r,
            &lease,
            prices("factor", "1,1", "selection", two.clone(), false, false, ""),
        )
        .await,
        "budget_forbidden",
    );
    let other = f.budget_shop("rev2-outra").await;
    error(
        f.on_rev(
            &other.editor,
            &r,
            &lease,
            prices("factor", "1,1", "selection", two.clone(), false, false, ""),
        )
        .await,
        "budget_unavailable",
    );
    // ORC21: a mesma operação é recusada na revisão aprovada sem contrato, na revisão em
    // conferência já vinculada e na aprovada e vinculada (revisão 020, I3: cada estado
    // conferido em separado).
    let r = f.rev_at(m, &budget, &rid).await;
    for (state, linked) in [("approved", false), ("in_review", true), ("approved", true)] {
        f.force_state(&rid, state, linked).await;
        error(
            f.on_rev(
                m,
                &r,
                &lease,
                prices("factor", "1,10", "selection", two.clone(), false, false, ""),
            )
            .await,
            "revision_locked",
        );
        let locked = f.rev_at(m, &budget, &rid).await;
        assert!(!locked.editable, "{state} {linked}");
        assert!(
            locked.locked_reason.contains("nova revisão"),
            "{state} {linked}: {}",
            locked.locked_reason
        );
        assert!(
            f.open_edit(m, &rid).await.is_err(),
            "reserva: {state} {linked}"
        );
    }
    // Histórico em linguagem do produto.
    let labels: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM canteiro.audit_events WHERE scope_id=$1 AND action='budget_sheet_prices_updated'",
    )
    .bind(Uuid::parse_str(&budget).unwrap())
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(labels.len(), 3);
    f.close().await;
}

/// Revisão 020, M4: teto de tamanho do comando, da resposta e do futuro de
/// `budgets_execute`. O estouro de pilha da issue 20 em depuração veio de dados grandes
/// carregados por valor nos futuros; uma variante nova grande demais falha aqui antes de
/// estourar a pilha de 2 MiB dos testes. Medido em depuração na correção da revisão 020
/// (comando 360 B, resposta 1.984 B, futuro 9.864 B); o teto deixa folga para as próximas
/// variantes sem esconder um salto.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn budget_command_response_and_future_sizes_stay_under_the_ceiling() {
    let f = Fixture::new(2).await;
    let s = f.budget_shop("tamanho").await;
    let p = s.admin;
    let context = f.bctx(&p).await;
    let command = BudgetCommand::CreateServiceGroup {
        context,
        code: "SG-T".into(),
        name: "Estrutura fictícia".into(),
    };
    let command_size = std::mem::size_of::<BudgetCommand>();
    let response_size = std::mem::size_of::<BudgetsResponse>();
    let query = none();
    let future = f.service.budgets_execute(&p.token, command, None, &query);
    let future_size = std::mem::size_of_val(&future);
    drop(future);
    println!(
        "tamanhos: comando {command_size} B, resposta {response_size} B, futuro de budgets_execute {future_size} B"
    );
    assert!(command_size <= 512, "comando: {command_size} B");
    assert!(response_size <= 3_072, "resposta: {response_size} B");
    assert!(future_size <= 16_384, "futuro: {future_size} B");
    f.close().await;
}
