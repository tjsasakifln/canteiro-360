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
    implantation::{BatchState, COLUMNS, FORMAT},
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
    // Quem carregou não aprova a própria diferença.
    let same = refused(
        o.owner_run(
            2,
            ImplantationChange::ApproveDifference {
                batch: loaded.batch,
                line: line.line,
            },
        )
        .await,
        AuthErrorKind::Forbidden,
    );
    assert!(!same.is_empty());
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
    assert!(revert.contains("já foram usados"), "{revert}");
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
