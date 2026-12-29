//! Issue 21: conferência e aprovação de orçamentos com base isolada e papéis reais.
//! Cobre os critérios de aceite (pendências que impedem finalizar, segregação entre quem
//! alterou e quem aprova, devolução e desaprovação com motivo, conflito entre a prévia e o
//! clique, ART pendente que deixa finalizar e impede aprovar), ir à linha exata, empresa
//! errada, acesso direto por identificador, versão antiga, chave repetida com outro
//! conteúdo, verificação em duas etapas, vínculo perdido, corrida entre aprovadores e o
//! resumo aprovado reproduzível.
use super::*;
use canteiro_contracts::access::AccessAction as Action;
use sha2::{Digest, Sha256};

struct Desk {
    s: Shop,
    budget: String,
    first: Person,
    second: Person,
    item: String,
}

fn review_of(rev: &RevisionDetail) -> &ReviewView {
    rev.review
        .as_deref()
        .expect("a conferência acompanha a revisão")
}

fn finding<'a>(rev: &'a RevisionDetail, code: &str) -> Option<&'a FindingView> {
    review_of(rev).findings.iter().find(|f| f.code == code)
}

impl Fixture {
    async fn rx(
        &self,
        p: &Person,
        budget: &str,
        step: ReviewStep,
    ) -> Result<BudgetsResponse, AuthError> {
        let rev = self.revision(p, budget).await;
        self.rx_at(p, &rev, step).await
    }
    async fn rx_at(
        &self,
        p: &Person,
        rev: &RevisionDetail,
        step: ReviewStep,
    ) -> Result<BudgetsResponse, AuthError> {
        let context = self.bctx(p).await;
        self.bx(
            p,
            BudgetCommand::Review {
                context,
                revision_id: rev.id.clone(),
                expected_version: rev.version,
                step,
            },
        )
        .await
    }
    /// Passo com o resumo que a pessoa vê agora.
    async fn seen(&self, p: &Person, budget: &str, approve: bool) -> (RevisionDetail, ReviewStep) {
        let rev = self.revision(p, budget).await;
        let r = review_of(&rev);
        let (review_hash, sections) = (
            r.hash.clone(),
            r.sections.iter().map(|s| s.hash.clone()).collect(),
        );
        let step = if approve {
            ReviewStep::Approve {
                review_hash,
                sections,
            }
        } else {
            ReviewStep::Finalize {
                review_hash,
                sections,
            }
        };
        (rev, step)
    }
    /// Passo com o resumo de uma revisão escolhida.
    async fn seen_rev(
        &self,
        p: &Person,
        budget: &str,
        revision: &str,
        approve: bool,
    ) -> (RevisionDetail, ReviewStep) {
        let rev = self
            .bstate(
                p,
                &BudgetQuery {
                    budget: Some(budget.into()),
                    revision: Some(revision.into()),
                    ..BudgetQuery::default()
                },
            )
            .await
            .unwrap()
            .budget
            .unwrap()
            .revision
            .unwrap();
        let r = review_of(&rev);
        let (review_hash, sections) = (
            r.hash.clone(),
            r.sections.iter().map(|s| s.hash.clone()).collect(),
        );
        let step = if approve {
            ReviewStep::Approve {
                review_hash,
                sections,
            }
        } else {
            ReviewStep::Finalize {
                review_hash,
                sections,
            }
        };
        (rev, step)
    }
    async fn budget_policy(&self, s: &Shop, threshold: &str, approvals: u8, segregate: bool) {
        let current = self
            .access(&s.admin)
            .await
            .state
            .policies
            .iter()
            .find(|p| p.scope_id == s.scope && p.action == Action::ApproveBudget)
            .map(|p| p.version);
        self.access_command(
            &s.admin,
            AccessCommand::SetPolicy {
                context: self.current_scope(&s.admin).await,
                scope_id: s.scope.clone(),
                action: Action::ApproveBudget,
                threshold: money(threshold),
                approvals_above_threshold: approvals,
                segregate_proposer: segregate,
                expected_version: current,
            },
        )
        .await
        .unwrap();
    }
    async fn set_responsible(&self, s: &Shop, budget: &str, professional: Option<&str>) {
        let b = self
            .bstate(&s.editor, &open(budget))
            .await
            .unwrap()
            .budget
            .unwrap();
        let context = self.bctx(&s.editor).await;
        self.bx(
            &s.editor,
            BudgetCommand::UpdateHeader {
                context,
                budget_id: budget.into(),
                expected_version: b.version,
                title: b.title.clone(),
                nature: b.nature.clone(),
                technical_professional_id: professional.map(str::to_owned),
            },
        )
        .await
        .unwrap();
    }
    async fn release(&self, p: &Person, budget: &str, lease: &str) {
        let rev = self.revision(p, budget).await;
        let context = self.bctx(p).await;
        self.bx(
            p,
            BudgetCommand::ReleaseEdit {
                context,
                revision_id: rev.id,
                lease_id: lease.into(),
            },
        )
        .await
        .unwrap();
    }
    /// Orçamento com grupo, etapa, um serviço com quantidade zero, cronograma de 30 dias
    /// distribuído, sem responsável técnico; conferente (o segundo orçamentista, sem ser
    /// gestor) e dois aprovadores com alçada de R$ 100.000,00. A edição fica liberada.
    async fn review_desk(&self, label: &str) -> Desk {
        let s = self.budget_shop(label).await;
        let budget = self.new_budget(&s).await;
        let first = self.person(&format!("{label}-aprovador1"), true).await;
        let second = self.person(&format!("{label}-aprovador2"), true).await;
        for p in [&first, &second] {
            self.join_access_company(&s.admin, p, &s.company).await;
            self.give_access(&s.admin, p, &s.scope, Role::Approver, "100000", false)
                .await;
        }
        let rev = self.revision(&s.editor, &budget).await;
        let lease = self.open_edit(&s.editor, &rev.id).await.unwrap();
        self.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::AddNode {
                kind: "group".into(),
                parent_id: None,
                title: "Serviços preliminares".into(),
                service_group_id: Some(s.group.clone()),
            },
        )
        .await
        .unwrap();
        let group_row = row(
            &self.revision(&s.editor, &budget).await,
            "Serviços preliminares",
        )
        .id
        .clone();
        self.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::AddNode {
                kind: "stage".into(),
                parent_id: Some(group_row.clone()),
                title: "Canteiro".into(),
                service_group_id: None,
            },
        )
        .await
        .unwrap();
        let stage = row(&self.revision(&s.editor, &budget).await, "Canteiro")
            .id
            .clone();
        self.change(
            &s.editor,
            &budget,
            &lease,
            add_item(&stage, "SRV-1", "0", "125,50"),
        )
        .await
        .unwrap();
        let item = self
            .revision(&s.editor, &budget)
            .await
            .rows
            .iter()
            .find(|r| r.code == "SRV-1")
            .unwrap()
            .id
            .clone();
        self.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::SetSchedule {
                start: "2027-03-01".into(),
                duration_days: "30".into(),
                policy: "DIAS_FIXOS_SICOP".into(),
                civil_reason: String::new(),
                confirm_reset: false,
            },
        )
        .await
        .unwrap();
        self.change(
            &s.editor,
            &budget,
            &lease,
            SheetChange::Linearize { group_ids: vec![] },
        )
        .await
        .unwrap();
        self.release(&s.editor, &budget, &lease).await;
        Desk {
            s,
            budget,
            first,
            second,
            item,
        }
    }
    async fn fix_quantity(&self, d: &Desk, quantity: &str) {
        let rev = self.revision(&d.s.editor, &d.budget).await;
        let lease = self.open_edit(&d.s.editor, &rev.id).await.unwrap();
        self.change(
            &d.s.editor,
            &d.budget,
            &lease,
            SheetChange::EditItem {
                item_id: d.item.clone(),
                description: "Serviço fictício SRV-1".into(),
                quantity: quantity.into(),
                unit_price: "125,50".into(),
            },
        )
        .await
        .unwrap();
        self.release(&d.s.editor, &d.budget, &lease).await;
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_blocks_finalize_segregates_approval_and_detects_changes_after_preview() {
    let f = Fixture::new(10).await;
    let d = f.review_desk("rv1").await;
    let s = &d.s;
    // Critério 1 e ORC20: sem responsável e com quantidade zero não finaliza; cada pendência
    // leva ao lugar exato.
    let rev = f.revision(&d.s.second, &d.budget).await;
    let r = review_of(&rev);
    assert!(!r.can_finalize);
    assert_eq!(r.finalize_blockers, 2, "{:?}", r.findings);
    let zero = finding(&rev, "item_quantity_zero").unwrap();
    assert_eq!(
        (zero.target_kind.as_str(), zero.target_id.as_str()),
        ("item", d.item.as_str())
    );
    assert_eq!(
        finding(&rev, "responsible_missing").unwrap().target_kind,
        "header"
    );
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    error(f.rx(&d.s.second, &d.budget, step).await, "review_blocked");
    // Corrigida a linha, o resultado se atualiza.
    f.fix_quantity(&d, "4").await;
    let rev = f.revision(&d.s.second, &d.budget).await;
    assert!(finding(&rev, "item_quantity_zero").is_none());
    assert_eq!(review_of(&rev).finalize_blockers, 1);
    let pro = f
        .engineer(
            &s.admin,
            "Engenheira Fictícia Prado",
            Council::Crea,
            "SC765432",
        )
        .await;
    f.set_responsible(s, &d.budget, Some(&pro)).await;
    // Quem só consulta e quem tem vínculo em outra empresa não finalizam.
    let (rev, step) = f.seen(&d.s.second, &d.budget, false).await;
    assert!(
        review_of(&rev).can_finalize,
        "{:?}",
        review_of(&rev).findings
    );
    error(
        f.rx_at(&s.viewer, &rev, step.clone()).await,
        "review_denied",
    );
    let other = f.budget_shop("rv1-outra").await;
    error(
        f.rx_at(&other.admin, &rev, step.clone()).await,
        "budget_unavailable",
    );
    // Critério 4: mudou o serviço depois da prévia; o ato é recusado e diz o que mudou.
    f.fix_quantity(&d, "5").await;
    let stale = f
        .rx(&d.s.second, &d.budget, step.clone())
        .await
        .unwrap_err();
    assert_eq!(stale.code(), "review_changed");
    assert!(stale.to_string().contains("serviços"), "{stale}");
    // Versão antiga da revisão: conflito de versão.
    error(f.rx_at(&d.s.second, &rev, step).await, "version_conflict");
    // Finaliza com o resumo atual; a planilha fica só para consulta.
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    let done = f.rx(&d.s.second, &d.budget, step).await.unwrap();
    assert!(done.message.contains("finalizada"), "{}", done.message);
    let rev = f.revision(&s.editor, &d.budget).await;
    assert_eq!(rev.state, "Finalizada");
    error(f.open_edit(&s.editor, &rev.id).await, "revision_locked");

    // Sem regra de aprovação, aprovar é recusado com o caminho para resolver.
    let (_, approve) = f.seen(&d.first, &d.budget, true).await;
    error(f.rx(&d.first, &d.budget, approve).await, "policy_required");
    // Regra: a partir de R$ 500,00, duas aprovações, com segregação.
    f.budget_policy(s, "500", 2, true).await;
    // Critério 2: quem alterou a revisão (com vínculo de aprovação) e quem finalizou não
    // aprovam; a regra vale também para quem é só administrador sem vínculo.
    for p in [&s.editor, &d.s.second] {
        f.give_access(&s.admin, p, &s.scope, Role::Approver, "100000", false)
            .await;
        let (rev, approve) = f.seen(p, &d.budget, true).await;
        assert!(!review_of(&rev).can_approve);
        error(f.rx(p, &d.budget, approve).await, "approval_conflict");
    }
    let (_, approve) = f.seen(&s.admin, &d.budget, true).await;
    error(f.rx(&s.admin, &d.budget, approve).await, "approve_denied");
    // Sem verificação em duas etapas, não aprova.
    let weak = f.person("rv1-sem-mfa", false).await;
    f.join_access_company(&s.admin, &weak, &s.company).await;
    f.give_access(&s.admin, &weak, &s.scope, Role::Approver, "100000", false)
        .await;
    let (_, approve) = f.seen(&weak, &d.budget, true).await;
    error(f.rx(&weak, &d.budget, approve).await, "mfa_required");
    // Alçada abaixo do total (5 × 125,50 = 627,50).
    let low = f.person("rv1-alcada", true).await;
    f.join_access_company(&s.admin, &low, &s.company).await;
    f.give_access(&s.admin, &low, &s.scope, Role::Approver, "600", false)
        .await;
    let (_, approve) = f.seen(&low, &d.budget, true).await;
    error(f.rx(&low, &d.budget, approve).await, "approval_limit");
    // Primeira aprovação: falta outra; repetir é recusado.
    let (rev, approve) = f.seen(&d.first, &d.budget, true).await;
    assert!(review_of(&rev).can_approve);
    assert!(
        review_of(&rev)
            .summary
            .iter()
            .any(|l| l.value.contains("627,50")),
        "{:?}",
        review_of(&rev).summary
    );
    let one = f.rx(&d.first, &d.budget, approve.clone()).await.unwrap();
    assert!(one.message.contains("falta 1"), "{}", one.message);
    error(f.rx(&d.first, &d.budget, approve).await, "approval_signed");
    // Critério 4 na aprovação: o responsável técnico muda entre a prévia e o clique.
    let (_, approve) = f.seen(&d.second, &d.budget, true).await;
    let other_pro = f
        .engineer(
            &s.admin,
            "Engenheiro Fictício Souza",
            Council::Crea,
            "SC112233",
        )
        .await;
    f.set_responsible(s, &d.budget, Some(&other_pro)).await;
    let changed = f.rx(&d.second, &d.budget, approve).await.unwrap_err();
    assert_eq!(changed.code(), "review_changed");
    assert!(changed.to_string().contains("responsável"), "{changed}");
    // ORC08: o que mudou depois da finalização exige nova conferência; a assinatura
    // anterior não vale para o conteúdo novo.
    let (rev, approve) = f.seen(&d.second, &d.budget, true).await;
    let after = finding(&rev, "changed_since_finalize").unwrap();
    assert!(
        after.message.contains("responsável técnico"),
        "{}",
        after.message
    );
    assert!(!review_of(&rev).can_approve);
    error(f.rx(&d.second, &d.budget, approve).await, "review_blocked");
    let back = f
        .rx(
            &d.first,
            &d.budget,
            ReviewStep::Return {
                reason: "Responsável técnico trocado depois da conferência".into(),
            },
        )
        .await
        .unwrap();
    assert!(back.message.contains("devolvida"), "{}", back.message);
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    f.rx(&d.s.second, &d.budget, step).await.unwrap();
    let (rev, approve) = f.seen(&d.second, &d.budget, true).await;
    assert!(
        review_of(&rev).signatures.contains("0 de 2"),
        "{}",
        review_of(&rev).signatures
    );
    let again = f.rx(&d.second, &d.budget, approve).await.unwrap();
    assert!(again.message.contains("falta 1"), "{}", again.message);
    let (_, approve) = f.seen(&d.first, &d.budget, true).await;
    let ok = f.rx(&d.first, &d.budget, approve).await.unwrap();
    assert!(ok.message.contains("aprovada"), "{}", ok.message);
    let rev = f.revision(&s.viewer, &d.budget).await;
    assert_eq!(rev.state, "Aprovada");
    let approved = review_of(&rev).approved.clone().unwrap();
    // Resumo aprovado: o SHA-256 do arquivo é o mostrado; traz responsável e cronograma,
    // sem e-mail de ninguém.
    let file = f
        .service
        .budget_approved_summary(&s.viewer.token, &d.budget, &rev.id)
        .await
        .unwrap();
    let digest = data_encoding::HEXLOWER.encode(&Sha256::digest(&file.bytes));
    assert_eq!(digest, approved.sha256);
    let text = String::from_utf8(file.bytes.clone()).unwrap();
    assert!(text.contains("Engenheiro Fictício Souza") && text.contains("SC112233"));
    assert!(
        text.contains("2027-03-01") && text.contains("627.50"),
        "{text}"
    );
    for p in [&s.editor, &d.s.second, &d.first, &d.second, &s.admin] {
        assert!(!text.contains(&p.email), "e-mail no resumo aprovado");
    }
    let stored: String = sqlx::query_scalar(
        "SELECT snapshot_sha256 FROM canteiro.budget_review_acts WHERE revision_id=$1 AND action='approve'",
    )
    .bind(Uuid::parse_str(&rev.id).unwrap())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(stored, digest, "o resumo é reproduzível pelo texto gravado");
    // Outra empresa não baixa.
    error(
        f.service
            .budget_approved_summary(&other.admin.token, &d.budget, &rev.id)
            .await,
        "budget_unavailable",
    );
    // Aprovada não aceita edição nem devolução; desaprovar exige motivo.
    error(f.open_edit(&s.editor, &rev.id).await, "revision_locked");
    error(
        f.rx(
            &d.first,
            &d.budget,
            ReviewStep::Return {
                reason: "Ajustar quantidade do canteiro".into(),
            },
        )
        .await,
        "review_state",
    );
    error(
        f.rx(
            &d.first,
            &d.budget,
            ReviewStep::Unapprove {
                reason: "curto".into(),
            },
        )
        .await,
        "invalid_input",
    );
    // Critério 3: sem contrato, volta para conferência com motivo. A aprovação exigiu duas
    // pessoas; a desaprovação também (decisão 0019, A11).
    let asked = f
        .rx(
            &d.second,
            &d.budget,
            ReviewStep::Unapprove {
                reason: "Valor revisto pelo cliente fictício".into(),
            },
        )
        .await
        .unwrap();
    assert!(
        asked.message.contains("falta a confirmação")
            && asked.message.contains("continua aprovada"),
        "{}",
        asked.message
    );
    assert_eq!(f.revision(&s.viewer, &d.budget).await.state, "Aprovada");
    let back = f
        .rx(
            &d.first,
            &d.budget,
            ReviewStep::Unapprove {
                reason: "Valor revisto pelo cliente fictício".into(),
            },
        )
        .await
        .unwrap();
    assert!(back.message.contains("desaprovada"), "{}", back.message);
    let rev = f.revision(&s.editor, &d.budget).await;
    assert_eq!(rev.state, "Em conferência");
    // A aprovação anterior continua registrada.
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id='{}' AND action='approve'", rev.id)).await,
        1
    );
    // Motivo e autoria: aparecem para quem edita, mascarados no histórico de quem só consulta.
    let acts = &review_of(&rev).acts;
    assert!(acts.iter().any(|a| a.reason.contains("cliente fictício")));
    let seen = serde_json::to_string(&f.revision(&s.viewer, &d.budget).await).unwrap();
    assert!(
        !seen.contains("cliente fictício"),
        "motivo para quem só consulta"
    );
    for p in [&s.editor, &d.s.second, &d.first, &d.second] {
        assert!(!seen.contains(&p.email), "e-mail para quem só consulta");
    }
    // Auditoria dos atos.
    for action in [
        "budget_revision_finalized",
        "budget_revision_approval_signed",
        "budget_revision_approved",
        "budget_revision_unapproval_signed",
        "budget_revision_unapproved",
    ] {
        assert!(
            f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE scope_id='{}' AND action='{action}'", d.budget)).await >= 1,
            "{action}"
        );
    }
    f.close().await;
}

/// Revisão vinculada a contrato não é desaprovada (a vinculação real vem na issue 24).
async fn link_contract(f: &Fixture, revision: &str) {
    link_contract_as(f, revision, true).await;
}

async fn link_contract_as(f: &Fixture, revision: &str, linked: bool) {
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.budget_revisions SET contract_linked=$2 WHERE id=$1")
        .bind(Uuid::parse_str(revision).unwrap())
        .bind(linked)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn return_key_replay_technical_pending_race_and_linked_revision_follow_the_rules() {
    let f = Fixture::new(10).await;
    let storage = Storage::new(Scanner::Structural);
    let files = &storage.files;
    let d = f.review_desk("rv2").await;
    let s = &d.s;
    f.fix_quantity(&d, "2").await;
    let pro = f
        .engineer(
            &s.admin,
            "Engenheira Fictícia Prado",
            Council::Crea,
            "SC765432",
        )
        .await;
    f.set_responsible(s, &d.budget, Some(&pro)).await;
    // Abaixo do valor da regra, uma aprovação basta.
    f.budget_policy(s, "1000000", 2, true).await;
    // Quem cuida das obrigações técnicas na referência do orçamento.
    let tech = f.person("rv2-tecnico", true).await;
    f.join_access_company(&s.admin, &tech, &s.company).await;
    f.grant_tc(
        &s.admin,
        &tech,
        &s.scope,
        Role::Manager,
        vec![
            Action::View,
            Action::AttachDocument,
            Action::ManageTechnical,
        ],
    )
    .await;
    f.registry(&s.admin, &tech).await;
    // Critério 5: ART do orçamento exigida para aprovar; finalizar fica com aviso.
    let obligation = f
        .obligation(
            &tech,
            &s.scope,
            Requirement::Art,
            Activity::Budget,
            Gate::BudgetApprove,
        )
        .await;
    let rev = f.revision(&d.s.second, &d.budget).await;
    let r = review_of(&rev);
    assert!(r.can_finalize, "{:?}", r.findings);
    let pending = finding(&rev, "technical_approve").unwrap();
    assert_eq!(pending.level, "approve");
    assert_eq!(pending.target_kind, "technical");
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    let done = f.rx(&d.s.second, &d.budget, step).await.unwrap();
    assert!(done.message.contains("impedem aprovar"), "{}", done.message);
    let (rev, approve) = f.seen(&d.first, &d.budget, true).await;
    assert!(!review_of(&rev).can_approve);
    error(f.rx(&d.first, &d.budget, approve).await, "review_blocked");

    // Devolver: quem só consulta não devolve; o motivo é exigido; a mesma chave com outro
    // motivo é recusada; repetir a mesma chave devolve a resposta gravada.
    error(
        f.rx(
            &s.viewer,
            &d.budget,
            ReviewStep::Return {
                reason: "Rever o canteiro fictício".into(),
            },
        )
        .await,
        "review_denied",
    );
    error(
        f.rx(
            &d.s.second,
            &d.budget,
            ReviewStep::Return {
                reason: "ok".into(),
            },
        )
        .await,
        "invalid_input",
    );
    let rev = f.revision(&d.s.second, &d.budget).await;
    let key = Uuid::new_v4();
    let command = |reason: &str| BudgetCommand::Review {
        context: BudgetsContext {
            organization_id: String::new(),
            context_version: 0,
        },
        revision_id: rev.id.clone(),
        expected_version: rev.version,
        step: ReviewStep::Return {
            reason: reason.into(),
        },
    };
    let ctx = f.bctx(&d.s.second).await;
    let with = |c: BudgetCommand| match c {
        BudgetCommand::Review {
            revision_id,
            expected_version,
            step,
            ..
        } => BudgetCommand::Review {
            context: ctx.clone(),
            revision_id,
            expected_version,
            step,
        },
        other => other,
    };
    let first = f
        .service
        .budgets_execute(
            &d.s.second.token,
            with(command("Rever o canteiro fictício")),
            Some(key),
            &none(),
        )
        .await
        .unwrap();
    let replay = f
        .service
        .budgets_execute(
            &d.s.second.token,
            with(command("Rever o canteiro fictício")),
            Some(key),
            &none(),
        )
        .await
        .unwrap();
    assert_eq!(first.message, replay.message);
    error(
        f.service
            .budgets_execute(
                &d.s.second.token,
                with(command("Outro motivo fictício qualquer")),
                Some(key),
                &none(),
            )
            .await,
        "operation_key_reused",
    );
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id='{}' AND action='return'", rev.id)).await,
        1
    );
    let rev = f.revision(&s.editor, &d.budget).await;
    assert_eq!(rev.state, "Em conferência");
    // Devolvida, a planilha volta a ser editável por quem é gestor.
    let lease = f.open_edit(&s.editor, &rev.id).await.unwrap();
    f.release(&s.editor, &d.budget, &lease).await;

    // ART com documento na referência do orçamento: a aprovação deixa de ser impedida.
    let doc = f
        .technical_pdf(&tech, files, &s.scope, "ART de orcamento ficticia")
        .await;
    f.designate(&tech, &s.scope, &pro, Activity::Budget, "2026-01-01")
        .await
        .unwrap();
    f.record(
        &tech,
        &s.scope,
        RecordKind::Art,
        "SC2026/0009876-1",
        &pro,
        &[Activity::Budget],
        "2026-01-01",
        "",
        &doc,
    )
    .await
    .unwrap();
    let rev = f.revision(&d.s.second, &d.budget).await;
    assert!(
        finding(&rev, "technical_approve").is_none(),
        "{:?}",
        review_of(&rev).findings
    );
    let _ = obligation;
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    f.rx(&d.s.second, &d.budget, step).await.unwrap();
    // I1: quem registrou a ART na referência do orçamento também alterou a revisão e não
    // a aprova, mesmo com Aprovar orçamento.
    f.give_access(&s.admin, &tech, &s.scope, Role::Approver, "100000", false)
        .await;
    let (rev, approve) = f.seen(&tech, &d.budget, true).await;
    assert!(!review_of(&rev).can_approve, "{:?}", review_of(&rev).notes);
    error(f.rx(&tech, &d.budget, approve).await, "approval_conflict");

    // Corrida: dois aprovadores com a mesma prévia; um aprova, o outro é recusado.
    let (_, a1) = f.seen(&d.first, &d.budget, true).await;
    let (rev, a2) = f.seen(&d.second, &d.budget, true).await;
    let c1 = f.bctx(&d.first).await;
    let c2 = f.bctx(&d.second).await;
    let q = none();
    let command = |c: BudgetsContext, step: ReviewStep| BudgetCommand::Review {
        context: c,
        revision_id: rev.id.clone(),
        expected_version: rev.version,
        step,
    };
    let (r1, r2) = tokio::join!(
        Box::pin(f.service.budgets_execute(
            &d.first.token,
            command(c1, a1),
            Some(Uuid::new_v4()),
            &q
        )),
        Box::pin(f.service.budgets_execute(
            &d.second.token,
            command(c2, a2),
            Some(Uuid::new_v4()),
            &q
        ))
    );
    let oks = [&r1, &r2].iter().filter(|r| r.is_ok()).count();
    assert_eq!(oks, 1, "{r1:?} {r2:?}");
    let loser = if r1.is_err() {
        r1.unwrap_err()
    } else {
        r2.unwrap_err()
    };
    assert!(
        ["version_conflict", "review_state"].contains(&loser.code()),
        "{}",
        loser.code()
    );
    let rev = f.revision(&s.viewer, &d.budget).await;
    assert_eq!(rev.state, "Aprovada");
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id='{}' AND action='approve'", rev.id)).await,
        1
    );
    // Vinculada a contrato: não desaprova (ORC09).
    link_contract(&f, &rev.id).await;
    error(
        f.rx(
            &d.first,
            &d.budget,
            ReviewStep::Unapprove {
                reason: "Valor revisto pelo cliente fictício".into(),
            },
        )
        .await,
        "review_state",
    );
    // Vínculo com a empresa perdido: a pessoa não desaprova, não aprova nem vê o orçamento.
    link_contract_as(&f, &rev.id, false).await;
    let unlinked = f.revision(&d.first, &d.budget).await;
    let ctx = f.bctx(&d.second).await;
    let ended = sqlx::query("UPDATE canteiro.organization_members SET valid_until=clock_timestamp()-interval '1 minute' WHERE user_id=$1 AND tenant_id=$2")
        .bind(d.second.id)
        .bind(Uuid::parse_str(&s.company).unwrap())
        .execute(&f.admin)
        .await
        .unwrap();
    assert_eq!(ended.rows_affected(), 1);
    for step in [
        ReviewStep::Unapprove {
            reason: "Valor revisto pelo cliente fictício".into(),
        },
        ReviewStep::Approve {
            review_hash: "0".repeat(64),
            sections: vec![],
        },
    ] {
        let gone = f
            .service
            .budgets_execute(
                &d.second.token,
                BudgetCommand::Review {
                    context: ctx.clone(),
                    revision_id: unlinked.id.clone(),
                    expected_version: unlinked.version,
                    step,
                },
                Some(Uuid::new_v4()),
                &none(),
            )
            .await
            .unwrap_err();
        assert!(
            [
                "organization_unavailable",
                "budget_unavailable",
                "context_changed",
                "forbidden"
            ]
            .contains(&gone.code()),
            "{}: {gone}",
            gone.code()
        );
    }
    assert_eq!(
        f.bcount(&format!("SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id='{}' AND actor_id='{}' AND action LIKE 'unapprove%'", rev.id, d.second.id)).await,
        0
    );
    f.close().await;
}

/// Revisão 021 (B1, I1, I2, M1): quem altera só o cabeçalho ou a responsabilidade técnica
/// também alterou a revisão; quem alterou não finaliza nem aprova; desaprovar exige
/// alçada para o total, a mesma segregação e o mesmo número de pessoas da aprovação, e
/// avisa quem aprovou pela caixa de pendências; só a revisão aprovada mais recente, sem
/// outra em preparação, é desaprovada.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn header_authors_unapproval_quorum_and_latest_revision_follow_the_rules() {
    let f = Fixture::new(10).await;
    let d = f.review_desk("rv3").await;
    let s = &d.s;
    f.fix_quantity(&d, "4").await;
    f.budget_policy(s, "500", 2, true).await;
    // G: aprovador que também é gestor do orçamento e só troca o responsável técnico.
    f.give_access(&s.admin, &d.first, &s.scope, Role::Budgeter, "0", false)
        .await;
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::AddManager {
            context,
            budget_id: d.budget.clone(),
            user_email: d.first.email.clone(),
        },
    )
    .await
    .unwrap();
    let pro = f
        .engineer(
            &s.admin,
            "Engenheira Fictícia Prado",
            Council::Crea,
            "SC765432",
        )
        .await;
    let b = f
        .bstate(&d.first, &open(&d.budget))
        .await
        .unwrap()
        .budget
        .unwrap();
    let context = f.bctx(&d.first).await;
    f.bx(
        &d.first,
        BudgetCommand::UpdateHeader {
            context,
            budget_id: d.budget.clone(),
            expected_version: b.version,
            title: b.title.clone(),
            nature: b.nature.clone(),
            technical_professional_id: Some(pro.clone()),
        },
    )
    .await
    .unwrap();
    // I2: quem alterou (planilha ou cabeçalho) não finaliza; o conferente independente sim.
    for p in [&s.editor, &d.first] {
        let (rev, step) = f.seen(p, &d.budget, false).await;
        assert!(!review_of(&rev).can_finalize, "{:?}", review_of(&rev).notes);
        error(f.rx(p, &d.budget, step).await, "review_conflict");
    }
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    f.rx(&d.s.second, &d.budget, step).await.unwrap();
    // I1: quem só trocou o responsável técnico não aprova.
    let (rev, approve) = f.seen(&d.first, &d.budget, true).await;
    assert!(!review_of(&rev).can_approve);
    error(
        f.rx(&d.first, &d.budget, approve).await,
        "approval_conflict",
    );
    // Total 502,00 a partir de 500,00: duas aprovações independentes.
    let third = f.person("rv3-aprovador3", true).await;
    let low = f.person("rv3-alcada", true).await;
    for (p, limit) in [(&third, "100000"), (&low, "100")] {
        f.join_access_company(&s.admin, p, &s.company).await;
        f.give_access(&s.admin, p, &s.scope, Role::Approver, limit, false)
            .await;
    }
    f.give_access(
        &s.admin,
        &s.editor,
        &s.scope,
        Role::Approver,
        "100000",
        false,
    )
    .await;
    for p in [&d.second, &third] {
        let (_, approve) = f.seen(p, &d.budget, true).await;
        f.rx(p, &d.budget, approve).await.unwrap();
    }
    let rev = f.revision(&s.viewer, &d.budget).await;
    assert_eq!(rev.state, "Aprovada");
    let unapprove = || ReviewStep::Unapprove {
        reason: "Cliente fictício pediu revisão do escopo".into(),
    };
    // B1: alçada abaixo do total, quem alterou a planilha e quem só trocou o responsável não
    // desaprovam; nada é gravado.
    error(f.rx(&low, &d.budget, unapprove()).await, "approval_limit");
    error(
        f.rx(&s.editor, &d.budget, unapprove()).await,
        "approval_conflict",
    );
    error(
        f.rx(&d.first, &d.budget, unapprove()).await,
        "approval_conflict",
    );
    for p in [&low, &s.editor, &d.first] {
        assert!(!review_of(&f.revision(p, &d.budget).await).can_unapprove);
    }
    let sql = |action: &str| {
        format!(
            "SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id='{}' AND action='{action}'",
            rev.id
        )
    };
    assert_eq!(f.bcount(&sql("unapprove_sign")).await, 0);
    // Uma pessoa sozinha não desfaz a aprovação de duas: o pedido fica registrado e vai
    // para a caixa de quem pode confirmar; quem aprovou também recebe.
    let first = f.rx(&d.second, &d.budget, unapprove()).await.unwrap();
    assert!(
        first.message.contains("continua aprovada")
            && first.message.contains("caixa de pendências"),
        "{}",
        first.message
    );
    error(
        f.rx(&d.second, &d.budget, unapprove()).await,
        "unapproval_signed",
    );
    let pending = review_of(&f.revision(&third, &d.budget).await).clone();
    assert!(pending.can_unapprove);
    assert!(
        pending.signatures.contains("1 de 2"),
        "{}",
        pending.signatures
    );
    let inbox = |who: Uuid, category: &str| {
        format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{who}' AND source_type='budget_revision' AND category='{category}' AND status='open'"
        )
    };
    assert_eq!(f.bcount(&inbox(third.id, "approval")).await, 1);
    // Impedidos e quem não tem alçada não recebem o pedido.
    for p in [&s.editor, &d.first, &low, &d.second] {
        assert_eq!(f.bcount(&inbox(p.id, "approval")).await, 0, "{}", p.email);
    }
    let done = f.rx(&third, &d.budget, unapprove()).await.unwrap();
    assert!(done.message.contains("desaprovada"), "{}", done.message);
    assert_eq!(
        f.revision(&s.viewer, &d.budget).await.state,
        "Em conferência"
    );
    assert_eq!(f.bcount(&sql("unapprove_sign")).await, 2);
    assert_eq!(f.bcount(&sql("unapprove")).await, 1);
    // O pedido se encerra; quem aprovou e não confirmou é avisado.
    assert_eq!(f.bcount(&inbox(third.id, "approval")).await, 0);
    assert_eq!(f.bcount(&inbox(d.second.id, "notice")).await, 1);

    // M1: com outra revisão da variação em preparação, a aprovada não se desaprova.
    let (_, step) = f.seen(&d.s.second, &d.budget, false).await;
    f.rx(&d.s.second, &d.budget, step).await.unwrap();
    for p in [&d.second, &third] {
        let (_, approve) = f.seen(p, &d.budget, true).await;
        f.rx(p, &d.budget, approve).await.unwrap();
    }
    let approved = f.revision(&s.editor, &d.budget).await;
    let mut hash = String::new();
    for _ in 0..2 {
        let context = f.bctx(&s.editor).await;
        let out = f
            .service
            .budgets_execute(
                &s.editor.token,
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id: approved.id.clone(),
                    expected_version: approved.version,
                    mode: "duplicate".into(),
                    edition_id: String::new(),
                    reason: "Revisão fictícia por mudança de escopo".into(),
                    preview_hash: hash.clone(),
                },
                Some(Uuid::new_v4()),
                &none(),
            )
            .await
            .unwrap();
        if let Some(p) = out.preview {
            hash = p.hash.clone();
        }
    }
    let old = f
        .bstate(
            &third,
            &BudgetQuery {
                budget: Some(d.budget.clone()),
                revision: Some(approved.id.clone()),
                ..BudgetQuery::default()
            },
        )
        .await
        .unwrap()
        .budget
        .unwrap()
        .revision
        .unwrap();
    assert_eq!(old.state, "Aprovada");
    let r = review_of(&old);
    assert!(!r.can_unapprove);
    assert!(
        r.notes.iter().any(|n| n.contains("revisão 2")),
        "{:?}",
        r.notes
    );
    let blocked = f.rx_at(&third, &old, unapprove()).await.unwrap_err();
    assert_eq!(blocked.code(), "unapprove_blocked");
    assert!(blocked.to_string().contains("revisão 2"), "{blocked}");
    f.close().await;
}

/// Revisão 021-fix, I-B: quem troca o responsável técnico depois da aprovação da revisão 1
/// e antes da criação da revisão 2 conta como autor da revisão 2.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn header_change_between_approval_and_new_revision_counts_as_authorship() {
    let f = Fixture::new(10).await;
    let d = f.review_desk("rv4").await;
    let s = &d.s;
    f.fix_quantity(&d, "4").await;
    f.budget_policy(s, "100000", 1, true).await;
    let pro = f
        .engineer(
            &s.admin,
            "Engenheira Fictícia Alves",
            Council::Crea,
            "SC445566",
        )
        .await;
    f.set_responsible(s, &d.budget, Some(&pro)).await;
    let (_, step) = f.seen(&s.second, &d.budget, false).await;
    f.rx(&s.second, &d.budget, step).await.unwrap();
    let (_, approve) = f.seen(&d.first, &d.budget, true).await;
    f.rx(&d.first, &d.budget, approve).await.unwrap();
    let approved = f.revision(&s.editor, &d.budget).await;
    assert_eq!(approved.state, "Aprovada");
    // G: aprovador que também é gestor; troca o responsável sem revisão em preparação.
    let g = &d.second;
    f.give_access(&s.admin, g, &s.scope, Role::Budgeter, "0", false)
        .await;
    let context = f.bctx(&s.admin).await;
    f.bx(
        &s.admin,
        BudgetCommand::AddManager {
            context,
            budget_id: d.budget.clone(),
            user_email: g.email.clone(),
        },
    )
    .await
    .unwrap();
    let other = f
        .engineer(
            &s.admin,
            "Engenheiro Fictício Costa",
            Council::Crea,
            "SC778899",
        )
        .await;
    let b = f.bstate(g, &open(&d.budget)).await.unwrap().budget.unwrap();
    let context = f.bctx(g).await;
    f.bx(
        g,
        BudgetCommand::UpdateHeader {
            context,
            budget_id: d.budget.clone(),
            expected_version: b.version,
            title: b.title.clone(),
            nature: b.nature.clone(),
            technical_professional_id: Some(other.clone()),
        },
    )
    .await
    .unwrap();
    // Outra pessoa cria a revisão 2 por duplicação, sem tocar no cabeçalho.
    let mut hash = String::new();
    let mut created = None;
    for _ in 0..2 {
        let context = f.bctx(&s.editor).await;
        let out = f
            .service
            .budgets_execute(
                &s.editor.token,
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id: approved.id.clone(),
                    expected_version: approved.version,
                    mode: "duplicate".into(),
                    edition_id: String::new(),
                    reason: "Revisão fictícia depois da troca do responsável".into(),
                    preview_hash: hash.clone(),
                },
                Some(Uuid::new_v4()),
                &none(),
            )
            .await
            .unwrap();
        if let Some(p) = out.preview {
            hash = p.hash.clone();
        } else {
            created = out.subject;
        }
    }
    let rev2_id = created.expect("revisão 2 criada");
    let rev2 = f
        .bstate(
            &s.editor,
            &BudgetQuery {
                budget: Some(d.budget.clone()),
                revision: Some(rev2_id.clone()),
                ..BudgetQuery::default()
            },
        )
        .await
        .unwrap()
        .budget
        .unwrap()
        .revision
        .unwrap();
    assert_ne!(rev2.id, approved.id);
    // Quem cria a revisão recebe a edição; libera sem alterar nada.
    let lease = rev2
        .allocation
        .as_ref()
        .and_then(|a| a.lease_id.clone())
        .expect("edição de quem criou");
    let context = f.bctx(&s.editor).await;
    f.bx(
        &s.editor,
        BudgetCommand::ReleaseEdit {
            context,
            revision_id: rev2_id.clone(),
            lease_id: lease,
        },
    )
    .await
    .unwrap();
    // G não finaliza nem aprova a revisão 2; o conferente finaliza e outro aprovador aprova.
    let (rev, step) = f.seen_rev(g, &d.budget, &rev2_id, false).await;
    assert!(!review_of(&rev).can_finalize);
    error(f.rx_at(g, &rev, step).await, "review_conflict");
    let (rev, step) = f.seen_rev(&s.second, &d.budget, &rev2_id, false).await;
    f.rx_at(&s.second, &rev, step).await.unwrap();
    let (rev, approve) = f.seen_rev(g, &d.budget, &rev2_id, true).await;
    assert!(!review_of(&rev).can_approve);
    error(f.rx_at(g, &rev, approve).await, "approval_conflict");
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id='{rev2_id}' AND action='approve'"
        ))
        .await,
        0
    );
    let (rev, approve) = f.seen_rev(&d.first, &d.budget, &rev2_id, true).await;
    f.rx_at(&d.first, &rev, approve).await.unwrap();
    let (rev, _) = f.seen_rev(&s.viewer, &d.budget, &rev2_id, true).await;
    assert_eq!(rev.state, "Aprovada");
    f.close().await;
}

#[path = "quotations_tests.rs"]
mod quotations_tests;
