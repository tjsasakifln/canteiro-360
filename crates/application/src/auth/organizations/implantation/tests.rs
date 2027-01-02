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
    // Lote em conferência: recusa própria, com a saída.
    let open = save().await.unwrap_err();
    assert!(bound(&open), "{}", open.message());
    assert!(open.message().contains("descarte ou reverta a implantação"));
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
    // Lote aceito e ainda não usado: a decomposição continua presa.
    let accepted = save().await.unwrap_err();
    assert!(bound(&accepted), "{}", accepted.message());
    // O banco recusa a nova decomposição inserida sem passar pela aplicação.
    let direct = sqlx::query(
        "INSERT INTO canteiro.contract_global_plans(tenant_id,contract_id,version) VALUES($1,$2,1)",
    )
    .bind(g.tenant)
    .bind(g.contract.as_uuid())
    .execute(&f.admin)
    .await
    .unwrap_err();
    assert!(
        direct
            .to_string()
            .contains("A decomposição está presa a uma implantação"),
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
    f.close().await;
}

/// I7 e M1: com lote aberto, pedido, aditivo e pré-aditivo são recusados com
/// mensagem própria; depois do aceite, título, pedido ou aditivo impedem a
/// reversão, inclusive quando o ato está em curso numa transação simultânea.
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

    // Duas transações: um título do contrato em curso segura a trava; a
    // reversão espera e, depois da confirmação, enxerga o título e recusa.
    let mut pending = f.admin.begin().await.unwrap();
    for sql in [
        format!("SET LOCAL canteiro.tenant_id='{}'", g.tenant),
        "SET LOCAL session_replication_role=replica".to_owned(),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&mut *pending)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO canteiro.financial_titles(tenant_id,id,scope_id,contract_id,direction,description,gross,net,actor_id)
         VALUES($1,gen_random_uuid(),$2,$2,'payable','Título em curso',10,10,$3)",
    )
    .bind(g.tenant)
    .bind(g.contract.as_uuid())
    .bind(g.owner.id)
    .execute(&mut *pending)
    .await
    .unwrap();
    // A mesma trava compartilhada que o gatilho do título toma.
    sqlx::query("SET LOCAL session_replication_role=origin")
        .execute(&mut *pending)
        .await
        .unwrap();
    sqlx::query("SELECT canteiro.contract_closure_lock($1,$2,false)")
        .bind(g.tenant)
        .bind(g.contract.as_uuid())
        .execute(&mut *pending)
        .await
        .unwrap();
    let revert = o.owner_run(
        3,
        ImplantationChange::Revert {
            batch: loaded.batch,
        },
    );
    let confirm = async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        pending.commit().await.unwrap();
    };
    let (outcome, ()) = tokio::join!(revert, confirm);
    let message = refused(outcome, AuthErrorKind::InvalidInput);
    assert!(
        message.contains("Depois do aceite, o contrato recebeu título financeiro."),
        "{message}"
    );
    assert_eq!(
        o.detail(Some(loaded.batch)).await.batch.unwrap().state,
        BatchState::Accepted
    );
    // O gatilho de título do contrato existe e toma a trava compartilhada.
    let trigger: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_trigger WHERE tgname='implantation_title_lock'
           AND tgrelid='canteiro.financial_titles'::regclass",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(trigger, 1);
    f.close().await;
}
