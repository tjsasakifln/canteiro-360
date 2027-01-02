//! #60 contra PostgreSQL real. MED04: o histórico com truncagem diferente
//! preserva o valor informado e a diferença exige aprovação de outra pessoa.
//! BR27: lote parcial inválido não libera a obra, repetir a carga não duplica
//! e reverter não apaga fato aprovado.
use super::{
    Fixture, Person,
    contract_start_tests::{StartedFixture, scoped_grant, seed_started},
    measurement_finalization_tests::{FinalFixture, seed_final_fixture},
};
use crate::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    implantation::*, measurement_records::MeasurementScope, organizations::OrganizationRole,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    CivilDate, EntityId, TenantId,
    decimal::Money,
    implantation::{BatchError, BatchState, COLUMNS, FORMAT},
    measurement_records::MeasurementPurpose,
};
use uuid::Uuid;

fn key() -> String {
    Uuid::new_v4().to_string()
}
fn money(v: &str) -> Money {
    v.parse().unwrap()
}

pub(super) fn implantation_file(cutoff: CivilDate, rows: &[String]) -> String {
    let mut out = format!(
        "formato;{FORMAT}\n{}\norigem;Sistema anterior fictício;;{cutoff};;;;;;Responsável fictícia pela carga;\n",
        COLUMNS.join(";")
    );
    for row in rows {
        out.push_str(row);
        out.push('\n');
    }
    out
}

async fn context(f: &Fixture, p: &Person) -> ReliabilityScope {
    let s = f.current_scope(p).await;
    ReliabilityScope {
        organization_id: s.organization_id,
        context_version: s.context_version,
    }
}

struct Opening<'a> {
    f: &'a Fixture,
    g: &'a StartedFixture,
    owner: ReliabilityScope,
    scope: ImplantationScope,
}

impl<'a> Opening<'a> {
    async fn new(f: &'a Fixture, g: &'a StartedFixture) -> Self {
        Self {
            f,
            g,
            owner: context(f, &g.owner).await,
            scope: ImplantationScope {
                contract: g.contract,
                work: g.work,
            },
        }
    }
    fn command(
        &self,
        context: &ReliabilityScope,
        version: i32,
        change: ImplantationChange,
    ) -> ImplantationCommand {
        ImplantationCommand {
            context: context.clone(),
            scope: self.scope,
            operation_key: key(),
            expected_version: version,
            reason: "Implantação do histórico fictício da obra.".into(),
            change,
        }
    }
    async fn run(
        &self,
        who: &Person,
        command: ImplantationCommand,
    ) -> Result<ImplantationReceipt, AuthError> {
        self.f
            .service
            .implantation_execute(&who.token, command)
            .await
    }
    async fn owner_run(
        &self,
        version: i32,
        change: ImplantationChange,
    ) -> Result<ImplantationReceipt, AuthError> {
        self.run(&self.g.owner, self.command(&self.owner, version, change))
            .await
    }
    async fn load(&self, content: &str) -> ImplantationReceipt {
        self.owner_run(
            0,
            ImplantationChange::Load {
                content: content.into(),
            },
        )
        .await
        .unwrap()
    }
    async fn detail(&self, batch: Option<EntityId>) -> ImplantationDetail {
        self.f
            .service
            .implantation_page(&self.g.owner.token, None, Some(self.scope), batch)
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn service(&self) -> String {
        self.detail(None).await.services[0].id.clone()
    }
    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
            .fetch_one(&self.f.admin)
            .await
            .unwrap()
    }
}

fn refused(result: Result<ImplantationReceipt, AuthError>, kind: AuthErrorKind) -> String {
    let error = result.unwrap_err();
    assert_eq!(error.kind(), kind, "{error:?}");
    error.message().to_owned()
}

/// Pessoa da empresa com alçada de aprovação de medição na obra.
async fn approver(f: &Fixture, g: &StartedFixture, tag: &str) -> (Person, ReliabilityScope) {
    let tenant = TenantId::from_uuid(g.tenant).unwrap();
    let p = f.person(tag, true).await;
    f.add(&g.owner, &p, OrganizationRole::Member).await;
    f.select(&p, &g.tenant.to_string()).await;
    scoped_grant(
        f,
        tenant,
        &g.owner,
        &p,
        g.contract,
        ("viewer", &["view"], 0),
    )
    .await;
    scoped_grant(
        f,
        tenant,
        &g.owner,
        &p,
        g.work,
        ("approver", &["view", "approve_measurement"], 1000),
    )
    .await;
    let c = context(f, &p).await;
    (p, c)
}

const OUTBOX: [&str; 12] = [
    "canteiro_auth.mail_outbox",
    "canteiro.user_notice_outbox",
    "canteiro.user_notices",
    "canteiro_meta.contract_notification_outbox",
    "canteiro_meta.user_notice_queue",
    "canteiro_meta.work_quality_mail_queue",
    "canteiro.financial_titles",
    "canteiro.financial_origins",
    "canteiro.financial_settlements",
    "canteiro.financial_statement_entries",
    "canteiro.financial_operations",
    "canteiro.authorized_requests",
];

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn med04_truncated_history_keeps_informed_value_and_first_measurement_charges_only_increment()
{
    let f = Fixture::new(12).await;
    let x: FinalFixture = seed_final_fixture(&f).await;
    let g = &x.graph;
    // Quem carrega também tem alçada de aprovação de medição na obra: só a
    // separação de funções pode recusar a aprovação da própria diferença.
    scoped_grant(
        &f,
        TenantId::from_uuid(g.tenant).unwrap(),
        &g.owner,
        &g.owner,
        g.work,
        ("approver", &["view", "approve_measurement"], 1000),
    )
    .await;
    let o = Opening::new(&f, g).await;
    let service = o.service().await;
    let content = implantation_file(
        g.day,
        &[
            format!("saldo;{service};;;1;;10,01;;;Acumulado com truncagem do sistema anterior;"),
            "titulo;NF-1;;2027-01-01;;;10,01;;em_aberto;;"
                .replace("2027-01-01", &g.day.to_string()),
        ],
    );
    let loaded = o.load(&content).await;
    assert_eq!(loaded.state, BatchState::Loaded);
    // Enquanto o lote estiver aberto, a obra não recebe medição nova.
    let next = CivilDate::from_naive_date(g.day.as_naive_date().next_day().unwrap()).unwrap();
    let blocked = x
        .try_open(&f, next, MeasurementPurpose::Partial)
        .await
        .unwrap_err();
    assert!(
        blocked.message().contains("em implantação"),
        "{}",
        blocked.message()
    );

    let simulated = o
        .owner_run(
            1,
            ImplantationChange::Simulate {
                batch: loaded.batch,
            },
        )
        .await
        .unwrap();
    assert_eq!(simulated.state, BatchState::Simulated);
    let view = o.detail(Some(loaded.batch)).await.batch.unwrap();
    let line = view.lines.iter().find(|l| l.reference == service).unwrap();
    assert_eq!(line.calculated, Some(money("10.00")));
    assert_eq!(line.difference, Some(money("0.01")));
    // Sem aprovação da diferença, o aceite é recusado pela regra própria.
    let pending = refused(
        o.owner_run(
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        )
        .await,
        AuthErrorKind::InvalidInput,
    );
    assert!(pending.contains("sem aprovação"), "{pending}");
    // Quem carregou não aprova a própria diferença, mesmo com as duas alçadas.
    let same = refused(
        o.run(
            &g.owner,
            ImplantationCommand {
                reason: "Diferença de truncagem conferida por quem carregou.".into(),
                ..o.command(
                    &o.owner,
                    2,
                    ImplantationChange::ApproveDifference {
                        batch: loaded.batch,
                        line: line.line,
                    },
                )
            },
        )
        .await,
        AuthErrorKind::InvalidInput,
    );
    assert_eq!(same, BatchError::SameActor.to_string());
    // O banco repete a separação, mesmo com a aplicação contornada.
    let direct = sqlx::query(
        "INSERT INTO canteiro.implantation_approvals(tenant_id,batch_id,line_no,difference,actor_id,reason,operation_key,fingerprint)
         VALUES($1,$2,$3,0.01,$4,'Aprovação direta de quem carregou o lote.',$5,$6)",
    )
    .bind(g.tenant)
    .bind(loaded.batch.as_uuid())
    .bind(i32::try_from(line.line).unwrap())
    .bind(g.owner.id)
    .bind(Uuid::new_v4())
    .bind(vec![7_u8; 32])
    .execute(&f.admin)
    .await
    .unwrap_err();
    assert!(
        direct
            .to_string()
            .contains("Quem carregou o lote não aprova as diferenças"),
        "{direct}"
    );
    let (decider, decider_context) = approver(&f, g, "impl-aprova").await;
    let mut approve = o.command(
        &decider_context,
        2,
        ImplantationChange::ApproveDifference {
            batch: loaded.batch,
            line: line.line,
        },
    );
    approve.reason = "Diferença de truncagem do sistema anterior conferida na planilha.".into();
    let approved = o.run(&decider, approve.clone()).await.unwrap();
    assert_eq!(approved.version, 3);
    assert!(o.run(&decider, approve).await.unwrap().repeated);

    let before = futures_counts(&o).await;
    let accepted = o
        .owner_run(
            3,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        )
        .await
        .unwrap();
    assert_eq!(accepted.state, BatchState::Accepted);
    // Aceitar não cria mensagem, aviso, título, baixa ou movimento de caixa.
    assert_eq!(futures_counts(&o).await, before);
    let view = o.detail(Some(loaded.batch)).await.batch.unwrap();
    let kept = view.lines.iter().find(|l| l.reference == service).unwrap();
    assert!(kept.approved_by.is_some());
    assert!(view.lines.iter().any(|l| {
        l.note
            .as_deref()
            .is_some_and(|n| n.contains("Nenhuma cobrança"))
    }));

    // A medição nova não pode começar dentro do período implantado.
    let inside = x
        .try_open(&f, g.day, MeasurementPurpose::Partial)
        .await
        .unwrap_err();
    assert!(
        inside.message().contains("data de corte"),
        "{}",
        inside.message()
    );

    // Primeira medição nova: o anterior é 10,01 informado e o período é só o acréscimo.
    let (target, version) = x.ready(&f, next, MeasurementPurpose::Partial, "3").await;
    let scope = MeasurementScope {
        work_id: target.work,
        contract_id: target.contract,
    };
    let workspace = f
        .service
        .measurement_workbench(&g.owner.token, scope, target.measurement)
        .await
        .unwrap();
    let saved = workspace.saved.unwrap().result;
    let first = saved.lines.iter().find(|l| l.id == service).unwrap();
    assert_eq!(first.previous_amount, money("10.01"));
    assert_eq!(first.current_amount, money("30.00"));
    assert_eq!(first.period_amount, money("19.99"));
    assert_eq!(saved.total, money("19.99"));
    let previous = workspace.previous.unwrap();
    assert_eq!(previous.lines[0].current_amount, money("10.01"));
    assert!(previous.lines[0].informed);
    // A consolidação refaz o cálculo no servidor e aceita a mesma cadeia.
    let receipt = x.consolidate(&f, target, version).await;
    assert!(!receipt.repeated);

    // Depois do uso, reverter é recusado e o lote continua registrado.
    let revert = refused(
        o.owner_run(
            4,
            ImplantationChange::Revert {
                batch: loaded.batch,
            },
        )
        .await,
        AuthErrorKind::InvalidInput,
    );
    assert!(
        revert.contains("já tem medição registrada no Canteiro 360, ainda que em rascunho"),
        "{revert}"
    );
    assert_eq!(o.detail(None).await.batches.len(), 1);
    f.close().await;
}

async fn futures_counts(o: &Opening<'_>) -> Vec<i64> {
    let mut out = Vec::new();
    for t in OUTBOX {
        out.push(o.count(t).await);
    }
    out
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn br27_invalid_partial_batch_blocks_whole_acceptance_and_repetition_does_not_duplicate() {
    let f = Fixture::new(12).await;
    let g = seed_started(&f).await;
    let o = Opening::new(&f, &g).await;
    let service = o.service().await;
    let content = implantation_file(
        g.day,
        &[
            format!("saldo;{service};;;1;;123,45;;;;"),
            // Índice de competência depois da data de corte: recusado na conferência.
            "indice;2099-01;;;;;1,5;;;Índice fictício;".into(),
            "titulo;NF-2;;2027-01-01;;;100.00;;liquidado;;".into(),
        ],
    );
    let loaded = o.load(&content).await;
    // Reenviar o mesmo arquivo devolve o mesmo lote, sem duplicar.
    let again = o.load(&content).await;
    assert_eq!(again.batch, loaded.batch);
    assert!(again.repeated);
    assert_eq!(
        o.count(&format!(
            "canteiro.implantation_batches WHERE tenant_id='{}'",
            g.tenant
        ))
        .await,
        1
    );
    // Outro arquivo para a mesma obra é recusado enquanto este estiver aberto.
    let other = refused(
        o.owner_run(
            0,
            ImplantationChange::Load {
                content: format!("{content}\n"),
            },
        )
        .await,
        AuthErrorKind::InvalidInput,
    );
    assert!(other.contains("já tem um lote"), "{other}");

    o.owner_run(
        1,
        ImplantationChange::Simulate {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();
    let view = o.detail(Some(loaded.batch)).await.batch.unwrap();
    let errors = view
        .lines
        .iter()
        .filter_map(|l| l.error_field.as_deref().map(|field| (l.line, field)))
        .collect::<Vec<_>>();
    assert_eq!(errors, vec![(5, "referencia"), (6, "valor")]);
    // Uma linha inválida impede o aceite do lote inteiro.
    let whole = refused(
        o.owner_run(
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        )
        .await,
        AuthErrorKind::InvalidInput,
    );
    assert!(whole.contains("recusada"), "{whole}");
    assert!(
        view.blocked
            .as_deref()
            .unwrap()
            .contains("2 linha(s) recusada(s)")
    );
    // Nada do lote passou a valer e a obra continua em implantação.
    let detail = o.detail(None).await;
    assert!(detail.in_implantation);
    let opening: Option<time::Date> =
        sqlx::query_scalar("SELECT canteiro.implantation_cutoff($1,$2,$3)")
            .bind(g.tenant)
            .bind(g.contract.as_uuid())
            .bind(g.work.as_uuid())
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert!(opening.is_none());
    // Versão antiga é recusada; descartar libera a obra sem apagar o lote.
    let stale = refused(
        o.owner_run(
            1,
            ImplantationChange::Discard {
                batch: loaded.batch,
            },
        )
        .await,
        AuthErrorKind::Conflict,
    );
    assert!(!stale.is_empty());
    let discarded = o
        .owner_run(
            2,
            ImplantationChange::Discard {
                batch: loaded.batch,
            },
        )
        .await
        .unwrap();
    assert_eq!(discarded.state, BatchState::Discarded);
    assert!(!o.detail(None).await.in_implantation);
    assert_eq!(
        o.count(&format!(
            "canteiro.implantation_lines WHERE batch_id='{}'",
            loaded.batch
        ))
        .await,
        4
    );
    // A exportação de controle traz identificadores para reconstruir as relações.
    let csv = f
        .service
        .implantation_export(&g.owner.token, o.scope, loaded.batch)
        .await
        .unwrap();
    assert!(csv.contains(&loaded.batch.to_string()));
    assert!(csv.contains(&g.contract.to_string()));
    assert!(csv.contains("\"erro_campo\""));
    assert!(csv.contains("2099-01") && csv.contains("\"referencia\""));
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn br27_concurrent_acceptance_other_company_id_swap_role_and_revert() {
    let f = Fixture::new(16).await;
    let g = seed_started(&f).await;
    let o = Opening::new(&f, &g).await;
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;1;;123,45;;;;")]);
    let loaded = o.load(&content).await;
    o.owner_run(
        1,
        ImplantationChange::Simulate {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();

    // Papel sem gestão do contrato não conduz o lote.
    let (decider, decider_context) = approver(&f, &g, "impl-sem-gestao").await;
    refused(
        o.run(
            &decider,
            o.command(
                &decider_context,
                2,
                ImplantationChange::Accept {
                    batch: loaded.batch,
                },
            ),
        )
        .await,
        AuthErrorKind::Forbidden,
    );
    // Sem diferença, não há o que aprovar.
    refused(
        o.run(
            &decider,
            ImplantationCommand {
                reason: "Aprovação sem diferença registrada no lote.".into(),
                ..o.command(
                    &decider_context,
                    2,
                    ImplantationChange::ApproveDifference {
                        batch: loaded.batch,
                        line: 4,
                    },
                )
            },
        )
        .await,
        AuthErrorKind::InvalidInput,
    );

    // Outra empresa não enxerga nem altera o lote.
    let h = seed_started(&f).await;
    let stranger = context(&f, &h.owner).await;
    refused(
        o.run(
            &h.owner,
            o.command(
                &stranger,
                2,
                ImplantationChange::Accept {
                    batch: loaded.batch,
                },
            ),
        )
        .await,
        AuthErrorKind::Forbidden,
    );
    assert_eq!(
        f.service
            .implantation_page(&h.owner.token, None, Some(o.scope), None)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    // Troca de identificador: o lote desta obra com a obra de outra empresa.
    let p = Opening::new(&f, &h).await;
    let swapped = ImplantationCommand {
        scope: p.scope,
        ..p.command(
            &stranger,
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        )
    };
    refused(o.run(&h.owner, swapped).await, AuthErrorKind::Forbidden);

    // Aceites simultâneos com a mesma versão: um vence, o outro vê conflito.
    let one = o.command(
        &o.owner,
        2,
        ImplantationChange::Accept {
            batch: loaded.batch,
        },
    );
    let two = o.command(
        &o.owner,
        2,
        ImplantationChange::Accept {
            batch: loaded.batch,
        },
    );
    let (a, b) = tokio::join!(o.run(&g.owner, one.clone()), o.run(&g.owner, two));
    let outcomes = [a.is_ok(), b.is_ok()];
    assert_eq!(outcomes.iter().filter(|ok| **ok).count(), 1, "{a:?} {b:?}");
    let loser = if a.is_ok() { b } else { a };
    assert_eq!(loser.unwrap_err().kind(), AuthErrorKind::Conflict);
    // Repetir a mesma tentativa devolve o aceite já registrado.
    assert!(o.run(&g.owner, one).await.unwrap().repeated);
    assert_eq!(
        o.count(&format!(
            "canteiro.implantation_events WHERE batch_id='{}' AND action='accept'",
            loaded.batch
        ))
        .await,
        1
    );

    // Reverter antes do uso desativa os saldos sem apagar nada.
    let reverted = o
        .owner_run(
            3,
            ImplantationChange::Revert {
                batch: loaded.batch,
            },
        )
        .await
        .unwrap();
    assert_eq!(reverted.state, BatchState::Reverted);
    assert_eq!(
        o.count(&format!(
            "canteiro.implantation_events WHERE batch_id='{}'",
            loaded.batch
        ))
        .await,
        4
    );
    let cutoff: Option<time::Date> =
        sqlx::query_scalar("SELECT canteiro.implantation_cutoff($1,$2,$3)")
            .bind(g.tenant)
            .bind(g.contract.as_uuid())
            .bind(g.work.as_uuid())
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert!(cutoff.is_none());
    // O banco recusa alterar ou apagar o histórico da implantação.
    assert!(
        sqlx::query("DELETE FROM canteiro.implantation_events WHERE batch_id=$1")
            .bind(loaded.batch.as_uuid())
            .execute(&f.admin)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE canteiro.implantation_lines SET reference='x' WHERE batch_id=$1")
            .bind(loaded.batch.as_uuid())
            .execute(&f.admin)
            .await
            .is_err()
    );
    f.close().await;
}

/// MED04 com diferença negativa (informado menor que o calculado) e reajuste
/// informado: o período da primeira medição é o valor atual pela regra vigente
/// menos o informado, e o reajuste entra no acumulado anterior da consolidação.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn med04_negative_difference_and_informed_adjustment_reach_first_consolidation() {
    let f = Fixture::new(12).await;
    let x: FinalFixture = seed_final_fixture(&f).await;
    let g = &x.graph;
    let o = Opening::new(&f, g).await;
    let service = o.service().await;
    let content = implantation_file(
        g.day,
        &[format!(
            "saldo;{service};;;1;;9,99;0,50;;Acumulado com arredondamento para baixo;"
        )],
    );
    let loaded = o.load(&content).await;
    o.owner_run(
        1,
        ImplantationChange::Simulate {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();
    let view = o.detail(Some(loaded.batch)).await.batch.unwrap();
    let line = view.lines.iter().find(|l| l.reference == service).unwrap();
    assert_eq!(line.calculated, Some(money("10.00")));
    assert_eq!(line.difference, Some(money("-0.01")));
    assert_eq!(
        view.totals.as_ref().unwrap().adjustment_informed,
        money("0.50")
    );
    let (decider, decider_context) = approver(&f, g, "impl-negativa").await;
    let mut approve = o.command(
        &decider_context,
        2,
        ImplantationChange::ApproveDifference {
            batch: loaded.batch,
            line: line.line,
        },
    );
    approve.reason = "Sistema anterior arredondava para baixo; diferença conferida.".into();
    o.run(&decider, approve).await.unwrap();
    o.owner_run(
        3,
        ImplantationChange::Accept {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();

    // A página de medições mostra o saldo aceito enquanto não há medição.
    let page = f
        .service
        .measurement_page(
            &g.owner.token,
            canteiro_contracts::measurement_records::MeasurementQuery {
                work_id: Some(g.work),
                contract_id: Some(g.contract),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(page.last_definitive.is_none());
    let opening = page.implantation_opening.unwrap();
    assert_eq!(
        (opening.base, opening.adjustment, opening.cutoff),
        (money("9.99"), money("0.50"), g.day)
    );

    let next = CivilDate::from_naive_date(g.day.as_naive_date().next_day().unwrap()).unwrap();
    let (target, version) = x.ready(&f, next, MeasurementPurpose::Partial, "3").await;
    let workspace = f
        .service
        .measurement_workbench(
            &g.owner.token,
            MeasurementScope {
                work_id: target.work,
                contract_id: target.contract,
            },
            target.measurement,
        )
        .await
        .unwrap();
    let saved = workspace.saved.unwrap().result;
    let first = saved.lines.iter().find(|l| l.id == service).unwrap();
    // Parte de 9,99 informado; o valor atual é 30,00 pela regra vigente e o
    // período cobra 20,01, compensando o centavo não cobrado no sistema anterior.
    assert_eq!(first.previous_amount, money("9.99"));
    assert_eq!(first.current_amount, money("30.00"));
    assert_eq!(first.period_amount, money("20.01"));
    assert!(workspace.previous.unwrap().lines[0].informed);
    // O reajuste informado entra no acumulado anterior da consolidação.
    let preview = f
        .service
        .measurement_final_preview(
            &g.owner.token,
            canteiro_contracts::measurement_finalization::FinalizationPreviewRequest {
                context: x.owner_context.clone(),
                target,
                expected_version: version,
                reason: "Conferir os totais da primeira consolidação.".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(preview.totals.previous_accumulated, money("10.49"));
    assert_eq!(preview.totals.base, money("20.01"));
    assert_eq!(preview.totals.accumulated, money("30.50"));
    let receipt = x.consolidate(&f, target, version).await;
    assert!(!receipt.repeated);
    f.close().await;
}

/// I1 e M4: o mesmo arquivo volta depois de descarte ou reversão; reenvio
/// simultâneo e quebra de linha diferente não criam outro lote vivo. M9:
/// lote de outra obra da mesma empresa recebe a mesma recusa de acesso.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn br27_same_file_reloads_after_discard_or_revert_and_resend_keeps_one_live_batch() {
    let f = Fixture::new(16).await;
    let g = seed_started(&f).await;
    let o = Opening::new(&f, &g).await;
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;1;;123,45;;;;")]);
    let live = format!(
        "canteiro.implantation_batches b WHERE b.tenant_id='{}' AND canteiro.implantation_state(b.tenant_id,b.id) IN ('loaded','simulated','accepted')",
        g.tenant
    );

    // Descartar e carregar o mesmo conteúdo, byte a byte, cria outro lote.
    let first = o.load(&content).await;
    o.owner_run(1, ImplantationChange::Discard { batch: first.batch })
        .await
        .unwrap();
    let second = o.load(&content).await;
    assert_ne!(second.batch, first.batch);
    assert!(!second.repeated);
    assert_eq!(second.state, BatchState::Loaded);

    // Aceitar, reverter e carregar o mesmo conteúdo de novo também.
    for (version, change) in [
        (
            1,
            ImplantationChange::Simulate {
                batch: second.batch,
            },
        ),
        (
            2,
            ImplantationChange::Accept {
                batch: second.batch,
            },
        ),
        (
            3,
            ImplantationChange::Revert {
                batch: second.batch,
            },
        ),
    ] {
        o.owner_run(version, change).await.unwrap();
    }
    let third = o.load(&content).await;
    assert!(third.batch != first.batch && third.batch != second.batch);
    assert!(!third.repeated);
    assert_eq!(o.detail(None).await.batches.len(), 3);

    // Reenvio simultâneo do mesmo arquivo, com chaves diferentes, depois do
    // descarte: um cria o lote e o outro recebe esse mesmo lote.
    o.owner_run(1, ImplantationChange::Discard { batch: third.batch })
        .await
        .unwrap();
    let load = || {
        o.command(
            &o.owner,
            0,
            ImplantationChange::Load {
                content: content.clone(),
            },
        )
    };
    let (a, b) = tokio::join!(o.run(&g.owner, load()), o.run(&g.owner, load()));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.batch, b.batch);
    assert_eq!([a.repeated, b.repeated].iter().filter(|r| **r).count(), 1);
    assert_eq!(o.count(&live).await, 1);
    assert_eq!(o.detail(None).await.batches.len(), 4);
    // O mesmo conteúdo com CRLF, como vem de planilha, é o mesmo lote vivo.
    let crlf = o.load(&content.replace('\n', "\r\n")).await;
    assert_eq!(crlf.batch, a.batch);
    assert!(crlf.repeated);
    // N7: o lote guarda o arquivo de origem byte a byte. A identificação usa o
    // texto com LF, a mesma do arquivo sem CRLF.
    o.owner_run(1, ImplantationChange::Discard { batch: a.batch })
        .await
        .unwrap();
    let original = content.replace('\n', "\r\n");
    let from_crlf = o.load(&original).await;
    assert!(!from_crlf.repeated);
    let admin_pool = &f.admin;
    let stored = |batch: EntityId| async move {
        sqlx::query_as::<_, (String, String)>(
            "SELECT content,sha256 FROM canteiro.implantation_batches WHERE id=$1",
        )
        .bind(batch.as_uuid())
        .fetch_one(admin_pool)
        .await
        .unwrap()
    };
    let (kept, code) = stored(from_crlf.batch).await;
    assert_eq!(kept.as_bytes(), original.as_bytes());
    assert_eq!(code, stored(a.batch).await.1);
    {
        use sha2::Digest;
        assert_eq!(
            code,
            format!("{:x}", sha2::Sha256::digest(content.as_bytes()))
        );
    }
    let lf = o.load(&content).await;
    assert!(lf.repeated && lf.batch == from_crlf.batch);

    // Lote de outra obra da mesma empresa, com o escopo desta obra: recusa de
    // acesso sem revelar o lote, na ação, na página e na exportação.
    let foreign = Uuid::new_v4();
    let mut admin = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *admin)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO canteiro.implantation_batches(tenant_id,id,contract_id,work_id,format,sha256,contract_version,
            mapping,content,actor_id,operation_key,fingerprint)
         VALUES($1,$2,$3,$4,'canteiro-implantacao/1',repeat('a',64),1,'{}'::JSONB,'x',$5,$6,$7)",
    )
    .bind(g.tenant)
    .bind(foreign)
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .bind(g.owner.id)
    .bind(Uuid::new_v4())
    .bind(vec![1_u8; 32])
    .execute(&mut *admin)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO canteiro.implantation_events(tenant_id,batch_id,version,state,action,actor_id,reason,operation_key,fingerprint,payload)
         VALUES($1,$2,1,'loaded','load',$3,'Lote de outra obra.',$4,$5,'{}'::JSONB)",
    )
    .bind(g.tenant)
    .bind(foreign)
    .bind(g.owner.id)
    .bind(Uuid::new_v4())
    .bind(vec![1_u8; 32])
    .execute(&mut *admin)
    .await
    .unwrap();
    admin.commit().await.unwrap();
    let swapped = EntityId::from_uuid(foreign).unwrap();
    refused(
        o.owner_run(1, ImplantationChange::Discard { batch: swapped })
            .await,
        AuthErrorKind::Forbidden,
    );
    assert_eq!(
        f.service
            .implantation_page(&g.owner.token, None, Some(o.scope), Some(swapped))
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    assert_eq!(
        f.service
            .implantation_export(&g.owner.token, o.scope, swapped)
            .await
            .unwrap_err()
            .kind(),
        AuthErrorKind::Forbidden
    );
    f.close().await;
}

/// I3: enquanto o lote estiver em conferência ou aceito, a decomposição não
/// muda. A aplicação explica a saída e o banco repete a regra.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn med04_live_batch_freezes_global_plan_in_application_and_database() {
    use canteiro_contracts::execution_planning::{PlanningChange, PlanningCommand};
    let f = Fixture::new(12).await;
    let g = seed_started(&f).await;
    let o = Opening::new(&f, &g).await;
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;1;;123,45;;;;")]);
    let loaded = o.load(&content).await;
    let save = || async {
        let view = f
            .service
            .execution_planning_view(&g.owner.token, None, Some(g.contract), None)
            .await
            .unwrap();
        let detail = view.detail.unwrap();
        f.service
            .execution_planning_execute(
                &g.owner.token,
                PlanningCommand {
                    context: view.context.unwrap(),
                    contract_id: g.contract,
                    expected_contract_version: detail.contract_version,
                    operation_key: key(),
                    reason: "Mudar as etapas depois da implantação.".into(),
                    change: PlanningChange::SaveGlobalPlan {
                        expected_plan_version: None,
                        stages: vec![],
                    },
                },
            )
            .await
    };
    let bound = |e: &AuthError| {
        assert_eq!(e.kind(), AuthErrorKind::InvalidInput, "{e:?}");
        e.message().contains("presa a uma implantação")
    };
    // Lote em conferência: recusa própria, com a única saída que existe.
    let open = save().await.unwrap_err();
    assert!(bound(&open), "{}", open.message());
    assert!(
        open.message().contains("descarte o lote em conferência")
            && !open.message().contains("revert"),
        "{}",
        open.message()
    );
    for (version, change) in [
        (
            1,
            ImplantationChange::Simulate {
                batch: loaded.batch,
            },
        ),
        (
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        ),
    ] {
        o.owner_run(version, change).await.unwrap();
    }
    // Lote aceito e ainda não usado: a decomposição continua presa e a saída
    // oferecida é a reversão, que ainda existe.
    let accepted = save().await.unwrap_err();
    assert!(bound(&accepted), "{}", accepted.message());
    assert!(
        accepted.message().contains("reverta a implantação aceita")
            && !accepted.message().contains("descarte"),
        "{}",
        accepted.message()
    );
    // O banco recusa a nova decomposição inserida sem passar pela aplicação,
    // com a mesma saída.
    let direct_plan = || async {
        sqlx::query(
            "INSERT INTO canteiro.contract_global_plans(tenant_id,contract_id,version) VALUES($1,$2,1)",
        )
        .bind(g.tenant)
        .bind(g.contract.as_uuid())
        .execute(&f.admin)
        .await
        .unwrap_err()
        .to_string()
    };
    let direct = direct_plan().await;
    assert!(
        direct.contains("A decomposição está presa a uma implantação")
            && direct.contains("reverta a implantação aceita"),
        "{direct}"
    );
    // Depois da reversão, a regra da implantação deixa de valer.
    o.owner_run(
        3,
        ImplantationChange::Revert {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();
    let after = save().await.unwrap_err();
    assert!(!bound(&after), "{}", after.message());

    // N3: lote aceito e já usado por um título posterior ao aceite. A reversão
    // não existe mais; a mensagem explica o motivo e o caminho formal, sem
    // oferecer reverter nem descartar.
    let again = o.load(&content).await;
    for (version, change) in [
        (1, ImplantationChange::Simulate { batch: again.batch }),
        (2, ImplantationChange::Accept { batch: again.batch }),
    ] {
        o.owner_run(version, change).await.unwrap();
    }
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO canteiro.financial_titles(tenant_id,id,scope_id,contract_id,direction,description,gross,net,actor_id)
         VALUES($1,gen_random_uuid(),$2,$2,'payable','Título posterior ao aceite',10,10,$3)",
    )
    .bind(g.tenant)
    .bind(g.contract.as_uuid())
    .bind(g.owner.id)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let used = save().await.unwrap_err();
    assert!(bound(&used), "{}", used.message());
    for text in [used.message().to_owned(), direct_plan().await] {
        assert!(
            text.contains("não pode mais ser revertida")
                && text.contains("suplemento formal")
                && !text.contains("reverta")
                && !text.contains("descarte"),
            "{text}"
        );
    }
    f.close().await;
}

/// I7: com lote aberto, o pedido é recusado pela aplicação com mensagem
/// própria e pedido, aditivo e pré-aditivo pelo banco; depois do aceite,
/// título, pedido ou aditivo impedem a reversão. A concorrência com um título
/// em curso está em `m1_real_title_insert_takes_the_contract_lock_and_revert_waits_then_refuses`.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
#[allow(clippy::too_many_lines)]
async fn br27_open_batch_blocks_acts_and_posterior_acts_stop_revert() {
    use super::finance_tests::seed_finance;
    use canteiro_contracts::finance::ContractAuthorizationKind;
    let f = Fixture::new(16).await;
    let x: FinalFixture = seed_final_fixture(&f).await;
    let g = &x.graph;
    let o = Opening::new(&f, g).await;
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;1;;10,00;;;;")]);
    let loaded = o.load(&content).await;
    let fin = seed_finance(&f, &x).await;

    // Pedido pela aplicação, com lote aberto: mensagem própria.
    let request = fin
        .authorize(ContractAuthorizationKind::Advance, "100")
        .await
        .unwrap_err();
    assert_eq!(request.kind(), AuthErrorKind::InvalidInput, "{request:?}");
    assert!(
        request
            .message()
            .contains("Aceite ou descarte o lote em Implantação de obra existente antes de registrar pedidos de autorização"),
        "{}",
        request.message()
    );
    // Pedido, aditivo e pré-aditivo inseridos direto no banco: a guarda recusa.
    for (table, columns) in [
        ("authorized_requests", "tenant_id,contract_id,work_id"),
        ("contract_amendments", "tenant_id,contract_id"),
        ("pre_amendment_versions", "tenant_id,contract_id"),
    ] {
        let values = if columns.ends_with("work_id") {
            "$1,$2,$3"
        } else {
            "$1,$2"
        };
        let mut query = sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO canteiro.{table}({columns}) VALUES({values})"
        )))
        .bind(g.tenant)
        .bind(g.contract.as_uuid());
        if columns.ends_with("work_id") {
            query = query.bind(g.work.as_uuid());
        }
        let error = query.execute(&f.admin).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Esta obra está em implantação. Aceite ou descarte o lote"),
            "{table}: {error}"
        );
    }

    for (version, change) in [
        (
            1,
            ImplantationChange::Simulate {
                batch: loaded.batch,
            },
        ),
        (
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        ),
    ] {
        o.owner_run(version, change).await.unwrap();
    }

    // Banco: título, pedido ou aditivo posterior ao aceite impede a reversão.
    for insert in [
        "INSERT INTO canteiro.financial_titles(tenant_id,id,scope_id,contract_id,direction,description,gross,net,actor_id)
         VALUES($1,gen_random_uuid(),$2,$2,'payable','Título posterior ao aceite',10,10,$3)",
        "INSERT INTO canteiro.authorized_requests(tenant_id,id,kind,action,scope_id,contract_id,amount,policy_version,threshold,
            approvals_required,conflicted,actor_id,operation_key,fingerprint,reason,payload)
         VALUES($1,gen_random_uuid(),'commitment','authorize_payment',$2,$2,1,1,0,1,'{}',$3,gen_random_uuid(),
            decode(repeat('ab',32),'hex'),'Pedido posterior ao aceite','{}'::JSONB)",
        "INSERT INTO canteiro.contract_amendments(tenant_id,contract_id,sequence,id,contract_version,proposal_id,proposal_version,
            effective_on,valid_until,document_id,document_version,document_sha256,actor_id,operation_key,fingerprint,reason,payload)
         VALUES($1,$2,1,gen_random_uuid(),1,gen_random_uuid(),1,CURRENT_DATE,CURRENT_DATE,gen_random_uuid(),1,'x',$3,
            gen_random_uuid(),decode(repeat('ab',32),'hex'),'Aditivo posterior ao aceite','{}'::JSONB)",
    ] {
        let mut tx = f.admin.begin().await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "SET LOCAL canteiro.tenant_id='{}'",
            g.tenant
        )))
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(insert))
            .bind(g.tenant)
            .bind(g.contract.as_uuid())
            .bind(g.owner.id)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("SET LOCAL session_replication_role=origin")
            .execute(&mut *tx)
            .await
            .unwrap();
        let error = sqlx::query(
            "INSERT INTO canteiro.implantation_events(tenant_id,batch_id,version,state,action,actor_id,reason,operation_key,fingerprint,payload)
             VALUES($1,$2,4,'reverted','revert',$3,'Reversão direta.',gen_random_uuid(),decode(repeat('cd',32),'hex'),'{}'::JSONB)",
        )
        .bind(g.tenant)
        .bind(loaded.batch.as_uuid())
        .bind(g.owner.id)
        .execute(&mut *tx)
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Depois do aceite, o contrato recebeu título financeiro, pedido ou aditivo"),
            "{error}"
        );
        tx.rollback().await.unwrap();
    }

    f.close().await;
}

/// Chave da trava de advisory de `contract_closure_lock` quebrada como o
/// PostgreSQL mostra em `pg_locks` (classid e objid).
const CONTRACT_KEY: &str = "hashtextextended($2::TEXT||$3::TEXT,54)";

/// Trava de advisory do contrato que a sessão `pid` segura (`granted`) ou
/// espera (`NOT granted`) no modo dado.
async fn contract_lock(
    f: &Fixture,
    pid: i32,
    tenant: Uuid,
    contract: Uuid,
    mode: &str,
    granted: bool,
) -> bool {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM pg_locks l WHERE l.locktype='advisory' AND l.objsubid=1
           AND ($1=0 OR l.pid=$1) AND ($1<>0 OR l.pid<>pg_backend_pid()) AND l.mode=$4 AND l.granted=$5
           AND l.classid=((({CONTRACT_KEY})>>32)&4294967295)::TEXT::OID
           AND l.objid=(({CONTRACT_KEY})&4294967295)::TEXT::OID)"
    )))
    .bind(pid)
    .bind(tenant)
    .bind(contract)
    .bind(mode)
    .bind(granted)
    .fetch_one(&f.admin)
    .await
    .unwrap()
}

/// N1 (M1 da primeira revisão): um título real do contrato, gravado com os
/// gatilhos ligados numa transação que fica aberta, toma a trava compartilhada
/// do contrato pelo gatilho `implantation_title_lock`. A reversão, em outra
/// transação, espera essa trava e, depois da confirmação do título, recusa.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
#[allow(clippy::too_many_lines)]
async fn m1_real_title_insert_takes_the_contract_lock_and_revert_waits_then_refuses() {
    use super::finance_tests::seed_finance;
    use canteiro_contracts::finance::ContractAuthorizationKind;
    use canteiro_domain::finance::OriginKind;
    let f = Fixture::new(16).await;
    let x: FinalFixture = seed_final_fixture(&f).await;
    let g = &x.graph;
    let o = Opening::new(&f, g).await;
    let fin = seed_finance(&f, &x).await;
    // Adiantamento autorizado antes da carga: origem válida para o título.
    let request = fin
        .authorize(ContractAuthorizationKind::Advance, "100")
        .await
        .unwrap();
    fin.approve(g.contract, request).await.unwrap();
    let origin = fin.origin(OriginKind::Advance).await.id.as_uuid();
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;1;;10,00;;;;")]);
    let loaded = o.load(&content).await;
    for (version, change) in [
        (
            1,
            ImplantationChange::Simulate {
                batch: loaded.batch,
            },
        ),
        (
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        ),
    ] {
        o.owner_run(version, change).await.unwrap();
    }

    // Título, alocação e vencimento gravados com todos os gatilhos ligados,
    // inclusive a conciliação diferida, que confere tudo na confirmação.
    let mut pending = f.admin.begin().await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SET LOCAL canteiro.tenant_id='{}'",
        g.tenant
    )))
    .execute(&mut *pending)
    .await
    .unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *pending)
        .await
        .unwrap();
    let title = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO canteiro.financial_titles(tenant_id,id,scope_id,contract_id,direction,party_id,description,gross,net,actor_id)
         SELECT o.tenant_id,$3,o.scope_id,o.contract_id,o.direction,o.party_id,'Título em curso',100,100,$4
           FROM canteiro.financial_origins o WHERE (o.tenant_id,o.id)=($1,$2)",
    )
    .bind(g.tenant)
    .bind(origin)
    .bind(title)
    .bind(g.owner.id)
    .execute(&mut *pending)
    .await
    .unwrap();
    for sql in [
        "INSERT INTO canteiro.financial_title_allocations(tenant_id,title_id,origin_id,amount,actor_id)
         VALUES($1,$3,$2,100,$4)",
        "INSERT INTO canteiro.financial_title_events(tenant_id,title_id,version,kind,due_on,reason,actor_id)
         VALUES($1,$3,1,'due',CURRENT_DATE+30,'Vencimento do título em curso',$4)",
    ] {
        sqlx::query(sql)
            .bind(g.tenant)
            .bind(origin)
            .bind(title)
            .bind(g.owner.id)
            .execute(&mut *pending)
            .await
            .unwrap();
    }
    // O gatilho do título, e não o teste, tomou a trava compartilhada.
    let held = contract_lock(&f, pid, g.tenant, g.contract.as_uuid(), "ShareLock", true).await;
    let revert = o.owner_run(
        3,
        ImplantationChange::Revert {
            batch: loaded.batch,
        },
    );
    let confirm = async {
        // A reversão fica esperando a trava exclusiva do contrato.
        let mut waited = false;
        for _ in 0..50 {
            if contract_lock(
                &f,
                0,
                g.tenant,
                g.contract.as_uuid(),
                "ExclusiveLock",
                false,
            )
            .await
            {
                waited = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        pending.commit().await.unwrap();
        waited
    };
    let (outcome, waited) = tokio::join!(revert, confirm);
    let message = refused(outcome, AuthErrorKind::InvalidInput);
    assert!(
        message.contains("Depois do aceite, o contrato recebeu título financeiro."),
        "{message}"
    );
    assert!(waited, "a reversão não esperou a trava do contrato");
    assert!(held, "o título em curso não segurava a trava do contrato");
    assert_eq!(
        o.detail(Some(loaded.batch)).await.batch.unwrap().state,
        BatchState::Accepted
    );
    let titles: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.financial_titles WHERE id=$1")
            .bind(title)
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(titles, 1);
    f.close().await;
}

/// N2: pedido de medição e versão de medição tomam a fila da obra antes de
/// qualquer trava do contrato, a mesma ordem do aceite e da reversão. Uma
/// gravação que espera a fila da obra não segura a trava do contrato, e quem
/// tem a fila consegue a trava exclusiva sem deadlock.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
async fn n2_measurement_acts_take_the_work_queue_before_the_contract_lock() {
    let f = Fixture::new(8).await;
    let g = seed_started(&f).await;
    let (tenant, contract, work) = (g.tenant, g.contract.as_uuid(), g.work.as_uuid());
    // Alçada válida para o pedido passar da primeira conferência e chegar à
    // fila da obra, como um pedido real.
    sqlx::query(
        "INSERT INTO canteiro.access_policies(tenant_id,scope_id,action,threshold,approvals_above_threshold,segregate_proposer,version)
         VALUES($1,$2,'approve_measurement',1000,1,true,1)",
    )
    .bind(tenant)
    .bind(work)
    .execute(&f.admin)
    .await
    .unwrap();
    let request = format!(
        "INSERT INTO canteiro.authorized_requests(tenant_id,contract_id,work_id,scope_id,action,amount,policy_version,threshold,
            approvals_required,conflicted,actor_id)
         VALUES($1,$2,$3,$3,'approve_measurement',1,1,1000,1,ARRAY['{0}']::UUID[],'{0}')",
        g.owner.id
    );
    for insert in [
        request.as_str(),
        "INSERT INTO canteiro.measurement_versions(tenant_id,contract_id,work_id) VALUES($1,$2,$3)",
    ] {
        let tenant_sql = format!("SET LOCAL canteiro.tenant_id='{tenant}'");
        let mut holder = f.admin.begin().await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(tenant_sql.clone()))
            .execute(&mut *holder)
            .await
            .unwrap();
        sqlx::query("SELECT canteiro.measurement_chain_lock($1,$2,$3)")
            .bind(tenant)
            .bind(contract)
            .bind(work)
            .execute(&mut *holder)
            .await
            .unwrap();
        let mut writer = f.admin.begin().await.unwrap();
        sqlx::query(sqlx::AssertSqlSafe(tenant_sql))
            .execute(&mut *writer)
            .await
            .unwrap();
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *writer)
            .await
            .unwrap();
        let write = async {
            let out = sqlx::query(sqlx::AssertSqlSafe(insert))
                .bind(tenant)
                .bind(contract)
                .bind(work)
                .execute(&mut *writer)
                .await;
            writer.rollback().await.unwrap();
            out
        };
        let check = async {
            // A gravação está parada esperando a fila da obra.
            let mut waiting = false;
            for _ in 0..50 {
                waiting = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE pid=$1 AND locktype='advisory' AND NOT granted)",
                )
                .bind(pid)
                .fetch_one(&f.admin)
                .await
                .unwrap();
                if waiting {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            let shared = contract_lock(&f, pid, tenant, contract, "ShareLock", true).await;
            sqlx::query("SET LOCAL lock_timeout='3s'")
                .execute(&mut *holder)
                .await
                .unwrap();
            let exclusive = sqlx::query("SELECT canteiro.contract_closure_lock($1,$2,true)")
                .bind(tenant)
                .bind(contract)
                .execute(&mut *holder)
                .await;
            holder.rollback().await.unwrap();
            (waiting, shared, exclusive)
        };
        let (written, (waiting, shared, exclusive)) = tokio::join!(write, check);
        assert!(waiting, "{insert}: a gravação não esperou a fila da obra");
        assert!(
            !shared,
            "{insert}: a gravação segurava a trava do contrato enquanto esperava a fila da obra"
        );
        exclusive.unwrap();
        // Depois da fila, a gravação segue e é recusada pelas próprias guardas.
        assert!(written.is_err(), "{insert}");
    }
    f.close().await;
}

/// N4, N5 e N9, em empreitada por preço global. Com lote em conferência, aprovar
/// cronograma com outra decomposição é recusado pela aplicação e pelo banco.
/// Cronograma aprovado com vigência futura e outra decomposição impede a carga,
/// na aplicação e no banco: o saldo deixaria de servir nessa data e o
/// pré-aditivo e a reprogramação passariam a recusar.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
#[allow(clippy::too_many_lines)]
async fn med04_global_schedule_approval_frozen_and_future_plan_change_blocks_load() {
    use super::contract_start_tests::seed_global_started;
    use canteiro_contracts::execution_planning::{PlanningChange, PlanningCommand};
    use canteiro_domain::{
        calendar::execution_end,
        execution_planning::{GroupShares, PlanningScheduleInput, StageInput, StageItemInput},
    };
    let f = Fixture::new(12).await;
    let g = seed_global_started(&f).await;
    let o = Opening::new(&f, &g).await;
    let owner = &g.owner.token;
    let view = f
        .service
        .execution_planning_view(owner, None, Some(g.contract), Some(0))
        .await
        .unwrap();
    let detail = view.detail.unwrap();
    let original = detail.selected_schedule.unwrap().schedule;
    let group = &detail.groups[0];
    let base = PlanningCommand {
        context: view.context.unwrap(),
        contract_id: g.contract,
        expected_contract_version: detail.contract_version,
        operation_key: key(),
        reason: "Reprogramar as etapas da empreitada sintética.".into(),
        change: PlanningChange::CreateOriginalSchedule,
    };
    // Decomposição 2 gravada antes da carga e cronograma 1 proposto com ela,
    // para vigorar daqui a alguns dias.
    f.service
        .execution_planning_execute(
            owner,
            PlanningCommand {
                operation_key: key(),
                change: PlanningChange::SaveGlobalPlan {
                    expected_plan_version: Some(1),
                    stages: vec![StageInput {
                        group: group.key.clone(),
                        name: "Fundação".into(),
                        acceptance: "Medição e vistoria conjunta".into(),
                        items: group
                            .services
                            .iter()
                            .map(|s| StageItemInput {
                                service_id: s.id.clone(),
                                internal_percent: None,
                            })
                            .collect(),
                    }],
                },
                ..base.clone()
            },
        )
        .await
        .unwrap();
    let future = execution_end(g.day, 6).unwrap();
    let proposed = f
        .service
        .execution_planning_execute(
            owner,
            PlanningCommand {
                operation_key: key(),
                change: PlanningChange::ProposeSchedule {
                    expected_schedule_version: 0,
                    schedule: PlanningScheduleInput {
                        starts_on: original.starts_on,
                        ends_on: original.ends_on,
                        effective_on: future,
                        calendar: original.calendar,
                        groups: original
                            .groups
                            .iter()
                            .map(|g| GroupShares {
                                group: g.key.clone(),
                                percentages: g.periods.iter().map(|p| p.percentage).collect(),
                            })
                            .collect(),
                        milestones: vec![],
                        extension: None,
                    },
                },
                ..base.clone()
            },
        )
        .await
        .unwrap();
    assert_eq!(proposed.version, 1);
    let approve = || async {
        let context = f
            .service
            .execution_planning_view(&g.approver.token, None, Some(g.contract), Some(1))
            .await
            .unwrap()
            .context
            .unwrap();
        f.service
            .execution_planning_execute(
                &g.approver.token,
                PlanningCommand {
                    context,
                    operation_key: key(),
                    change: PlanningChange::ApproveSchedule {
                        schedule_version: 1,
                    },
                    ..base.clone()
                },
            )
            .await
    };

    // A carga usa a decomposição do cronograma em vigor hoje, a 1.
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;;20;24,69;;;;")]);
    let loaded = o.load(&content).await;
    let bound: Option<i64> = sqlx::query_scalar(
        "SELECT global_plan_version FROM canteiro.implantation_batches WHERE id=$1",
    )
    .bind(loaded.batch.as_uuid())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(bound, Some(1));

    // N4, aplicação: aprovar o cronograma 1 (decomposição 2) é recusado, com a
    // única saída que existe para lote em conferência.
    let refused_approval = approve().await.unwrap_err();
    assert_eq!(
        refused_approval.kind(),
        AuthErrorKind::InvalidInput,
        "{refused_approval:?}"
    );
    let text = refused_approval.message();
    assert!(
        text.contains("Este cronograma usa outra decomposição que a da implantação")
            && text.contains("descarte o lote em conferência")
            && !text.contains("revert"),
        "{text}"
    );
    // N4, banco: a aprovação inserida direto é recusada pelo gatilho.
    let direct = sqlx::query(
        "INSERT INTO canteiro.contract_execution_schedule_approvals(tenant_id,contract_id,version,actor_id,reason)
         VALUES($1,$2,1,$3,'Aprovação direta de ensaio')",
    )
    .bind(g.tenant)
    .bind(g.contract.as_uuid())
    .bind(g.approver.id)
    .execute(&f.admin)
    .await
    .unwrap_err()
    .to_string();
    assert!(
        direct.contains("Este cronograma usa outra decomposição que a da implantação")
            && direct.contains("descarte o lote em conferência"),
        "{direct}"
    );

    let on = {
        let d = future.as_naive_date();
        format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
    };
    let waiting = "Até lá, não registre medição nesta obra: qualquer medição registrada, mesmo um rascunho depois descartado, torna a implantação impossível.";
    let load_message = format!(
        "Este contrato tem cronograma aprovado que troca a decomposição em {on}. O saldo do sistema anterior seria conferido com etapas que deixam de valer nessa data, por isso a implantação não pode ser carregada antes dela. A partir de {on}, carregue o arquivo conferido com as etapas novas. {waiting}"
    );
    let accept_message = format!(
        "Este contrato tem cronograma aprovado que troca a decomposição em {on}. O saldo deste lote foi conferido com etapas que deixam de valer nessa data, por isso ele não pode ser aceito. Descarte o lote e, a partir de {on}, carregue o arquivo conferido com as etapas novas. {waiting}"
    );

    // T1, aceite: corrida em que a aprovação do cronograma 1 é confirmada com o
    // lote já carregado. A aprovação é gravada sem gatilhos só para montar esse
    // estado; a aplicação e o banco recusam o aceite com a data, a saída e a
    // consequência de medir antes dela.
    o.owner_run(
        1,
        ImplantationChange::Simulate {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();
    let admin = &f.admin;
    let raced = |sql: &'static str| async move {
        let mut tx = admin.begin().await.unwrap();
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(sql)
            .bind(g.tenant)
            .bind(g.contract.as_uuid())
            .bind(g.approver.id)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    raced(
        "INSERT INTO canteiro.contract_execution_schedule_approvals(tenant_id,contract_id,version,actor_id,reason)
         VALUES($1,$2,1,$3,'Aprovação concorrente de ensaio')",
    )
    .await;
    let late = o
        .owner_run(
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        )
        .await;
    assert_eq!(refused(late, AuthErrorKind::InvalidInput), accept_message);
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SET LOCAL canteiro.tenant_id='{}'",
        g.tenant
    )))
    .execute(&mut *tx)
    .await
    .unwrap();
    let direct_accept = sqlx::query(
        "INSERT INTO canteiro.implantation_events(tenant_id,batch_id,version,state,action,actor_id,reason,operation_key,fingerprint,payload)
         VALUES($1,$2,3,'accepted','accept',$3,'Aceite direto de ensaio.',gen_random_uuid(),decode(repeat('ef',32),'hex'),'{}'::JSONB)",
    )
    .bind(g.tenant)
    .bind(loaded.batch.as_uuid())
    .bind(g.owner.id)
    .execute(&mut *tx)
    .await
    .unwrap_err()
    .to_string();
    assert!(direct_accept.contains(&accept_message), "{direct_accept}");
    tx.rollback().await.unwrap();
    raced(
        "DELETE FROM canteiro.contract_execution_schedule_approvals
          WHERE (tenant_id,contract_id,version)=($1,$2,1) AND actor_id=$3",
    )
    .await;

    // Sem lote vivo, o cronograma 1 é aprovado e passa a vigorar no futuro.
    o.owner_run(
        2,
        ImplantationChange::Discard {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();
    approve().await.unwrap();
    // N5, aplicação: a carga é recusada com a data e o caminho.
    let blocked = o
        .owner_run(
            0,
            ImplantationChange::Load {
                content: content.clone(),
            },
        )
        .await;
    // T1: a mensagem diz a data, a saída e que medir antes dela torna a
    // implantação impossível.
    assert_eq!(refused(blocked, AuthErrorKind::InvalidInput), load_message);
    // N5, banco: uma carga gravada sem passar pela aplicação também é recusada.
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SET LOCAL canteiro.tenant_id='{}'",
        g.tenant
    )))
    .execute(&mut *tx)
    .await
    .unwrap();
    let copy = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO canteiro.implantation_batches
         SELECT (jsonb_populate_record(NULL::canteiro.implantation_batches, to_jsonb(b)
             || jsonb_build_object('id',$3::UUID,'operation_key',gen_random_uuid(),'recorded_at',clock_timestamp()))).*
           FROM canteiro.implantation_batches b WHERE (b.tenant_id,b.id)=($1,$2)",
    )
    .bind(g.tenant)
    .bind(loaded.batch.as_uuid())
    .bind(copy)
    .execute(&mut *tx)
    .await
    .unwrap();
    // N9: carga registrada por outra pessoa tem mensagem própria, separada da
    // de lote vivo.
    sqlx::query("SAVEPOINT outro_autor")
        .execute(&mut *tx)
        .await
        .unwrap();
    let other = sqlx::query(
        "INSERT INTO canteiro.implantation_events(tenant_id,batch_id,version,state,action,actor_id,reason,operation_key,fingerprint,payload)
         VALUES($1,$2,1,'loaded','load',$3,'Carga direta de ensaio.',gen_random_uuid(),decode(repeat('ef',32),'hex'),'{}'::JSONB)",
    )
    .bind(g.tenant)
    .bind(copy)
    .bind(g.approver.id)
    .execute(&mut *tx)
    .await
    .unwrap_err()
    .to_string();
    assert!(
        other.contains("A carga do lote precisa ser registrada por quem enviou o arquivo.")
            && !other.contains("já tem um lote"),
        "{other}"
    );
    sqlx::query("ROLLBACK TO SAVEPOINT outro_autor")
        .execute(&mut *tx)
        .await
        .unwrap();
    let error = sqlx::query(
        "INSERT INTO canteiro.implantation_events(tenant_id,batch_id,version,state,action,actor_id,reason,operation_key,fingerprint,payload)
         VALUES($1,$2,1,'loaded','load',$3,'Carga direta de ensaio.',gen_random_uuid(),decode(repeat('ef',32),'hex'),'{}'::JSONB)",
    )
    .bind(g.tenant)
    .bind(copy)
    .bind(g.owner.id)
    .execute(&mut *tx)
    .await
    .unwrap_err()
    .to_string();
    assert!(error.contains(&load_message), "{error}");
    tx.rollback().await.unwrap();
    f.close().await;
}

/// N6: com lote em conferência, a aplicação recusa aditivo e pré-aditivo com
/// mensagem própria. Com lote aceito, o pré-aditivo usa o saldo implantado como
/// execução reconhecida e a reprogramação o mostra como executado; depois da
/// reversão, o saldo sai dos dois.
#[tokio::test]
#[ignore = "requer PostgreSQL local isolado, com papéis distintos e migrações"]
#[allow(clippy::too_many_lines)]
async fn n6_open_batch_blocks_amendments_in_application_and_consumers_use_the_balance() {
    use super::formal_amendments_tests::{delta, detail, formalize, release, request, seed_change};
    use canteiro_contracts::pre_amendments::{AmendmentChange, AmendmentCommand};
    use canteiro_domain::{
        calendar::execution_end,
        pre_amendments::{GroupChange, LineChange, ProposalInput, QuantityEntry},
    };
    let f = Fixture::new(16).await;
    let x: FinalFixture = seed_final_fixture(&f).await;
    let g = &x.graph;
    let o = Opening::new(&f, g).await;
    let c = seed_change(&f, &x).await;
    let pre = {
        let d = detail(&f, &x).await;
        let s = &d.works[0].services[0];
        (s.id.clone(), s.group.clone())
    };
    // Pré-aditivo liberado e aditivo conferido na prévia antes da carga.
    let proposal = release(&f, &x, &c, vec![delta(&pre.0, "50")], None).await;
    let command = formalize(
        &f,
        &x,
        request(&f, &x, proposal, execution_end(g.day, 1).unwrap()).await,
    )
    .await;
    let service = o.service().await;
    let content = implantation_file(g.day, &[format!("saldo;{service};;;1;;10,00;;;;")]);
    let loaded = o.load(&content).await;

    // Aditivo pela aplicação com lote em conferência: recusa própria.
    let amendment = f
        .service
        .formal_amendment_execute(&g.owner.token, command)
        .await
        .unwrap_err();
    assert_eq!(
        amendment.kind(),
        AuthErrorKind::InvalidInput,
        "{amendment:?}"
    );
    // O aditivo é do contrato: a recusa fala do contrato com obra em implantação.
    assert_eq!(
        amendment.message(),
        "Este contrato tem obra em implantação. Aceite ou descarte o lote em Implantação de obra existente antes de registrar aditivos."
    );
    let open = |lines: Vec<LineChange>| async {
        let d = detail(&f, &x).await;
        let today = f
            .service
            .pre_amendment_page(&g.owner.token, None, None, None)
            .await
            .unwrap()
            .today;
        f.service
            .pre_amendment_execute(
                &g.owner.token,
                AmendmentCommand {
                    context: x.owner_context.clone(),
                    contract: g.contract,
                    contract_version: d.version,
                    operation_key: key(),
                    change: AmendmentChange::Open {
                        proposal: ProposalInput {
                            on: today,
                            title: "Supressão de ensaio".into(),
                            reason: "Compatibilização de projeto".into(),
                            declared_delta: "0".parse().unwrap(),
                            groups: vec![GroupChange {
                                work: g.work,
                                group: pre.1.clone(),
                                location: "Frente única".into(),
                                reason: "Ajuste técnico".into(),
                                solution: "Revisar quantidades".into(),
                                consequences: "Efeito só no saldo".into(),
                                lines,
                            }],
                            time: None,
                            documents: vec![],
                        },
                    },
                },
            )
            .await
    };
    let reduce = || {
        vec![LineChange::Quantity {
            service: pre.0.clone(),
            entry: QuantityEntry::Result("0.5".parse().unwrap()),
        }]
    };
    // Pré-aditivo pela aplicação com lote em conferência: recusa própria.
    let early = open(reduce()).await.unwrap_err();
    assert_eq!(early.kind(), AuthErrorKind::InvalidInput, "{early:?}");
    assert_eq!(
        early.message(),
        "Este contrato tem obra em implantação. Aceite ou descarte o lote em Implantação de obra existente antes de registrar pré-aditivos."
    );

    for (version, change) in [
        (
            1,
            ImplantationChange::Simulate {
                batch: loaded.batch,
            },
        ),
        (
            2,
            ImplantationChange::Accept {
                batch: loaded.batch,
            },
        ),
    ] {
        o.owner_run(version, change).await.unwrap();
    }
    // Pré-aditivo: a quantidade 1 implantada é execução reconhecida.
    let floor = open(reduce()).await.unwrap_err();
    assert_eq!(floor.kind(), AuthErrorKind::InvalidInput, "{floor:?}");
    assert_eq!(
        floor.message(),
        "A supressão não pode reduzir a quantidade abaixo da execução reconhecida. Trate primeiro a medição pelo procedimento de correção."
    );
    // Reprogramação: o saldo implantado aparece como executado da obra.
    let executed = || async {
        f.service
            .execution_planning_view(&g.owner.token, None, Some(g.contract), None)
            .await
            .unwrap()
            .detail
            .unwrap()
            .memory
            .executed
            .into_iter()
            .filter(|e| e.group.work_id == g.work)
            .map(|e| e.amount)
            .collect::<Vec<_>>()
    };
    assert_eq!(executed().await, vec![money("10.00")]);

    // Depois da reversão, o saldo sai do pré-aditivo e da reprogramação.
    o.owner_run(
        3,
        ImplantationChange::Revert {
            batch: loaded.batch,
        },
    )
    .await
    .unwrap();
    assert!(executed().await.is_empty());
    // Sem o saldo implantado, a mesma redução é aceita e vai para análise.
    let reopened = open(reduce()).await.unwrap();
    assert_eq!(
        reopened.state,
        Some(canteiro_domain::pre_amendments::AmendmentState::Review)
    );
    f.close().await;
}
