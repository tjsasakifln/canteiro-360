//! Issue 09: conflito recuperável, repetição idempotente, auditoria e saída transacional
//! com identidades, empresas e papéis reais de uma base isolada.
use super::*;
use crate::jobs::{
    Courier, DeliveryFailure, Dispatcher, DispatcherConfig, InternalCourier, Notice,
};
use canteiro_contracts::history::{
    HistoryCommand, HistoryContext, HistoryResponse, RecordSnapshot,
};
use canteiro_persistence::history::OutboxWorker;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

const REASON: &str = "Atualização do nome fantasia conforme contrato social fictício";

fn hcontext(r: &HistoryResponse) -> HistoryContext {
    HistoryContext {
        organization_id: r.state.organization.as_ref().unwrap().id.clone(),
        context_version: r.state.context_version,
    }
}

fn refused_history(
    result: Result<HistoryResponse, HistoryError>,
    code: &str,
) -> Option<RecordSnapshot> {
    match result {
        Err(e) => {
            assert_eq!(e.error.code(), code, "{e:?}");
            assert!(!e.error.message().contains("canteiro."));
            e.current.map(|c| *c)
        }
        Ok(_) => panic!("a operação deveria ser recusada com {code}"),
    }
}

impl Fixture {
    async fn history(&self, p: &Person) -> HistoryResponse {
        self.service
            .history_context(&p.token, None, false)
            .await
            .unwrap()
    }
    async fn history_verified(&self, p: &Person) -> HistoryResponse {
        self.service
            .history_context(&p.token, None, true)
            .await
            .unwrap()
    }
    async fn history_command(
        &self,
        p: &Person,
        command: HistoryCommand,
        key: Option<Uuid>,
    ) -> Result<HistoryResponse, HistoryError> {
        self.service.history_execute(&p.token, command, key).await
    }
    async fn start_edit(&self, p: &Person) -> Result<(HistoryResponse, String), HistoryError> {
        let context = hcontext(&self.history(p).await);
        let r = self
            .history_command(p, HistoryCommand::StartEdit { context }, None)
            .await?;
        let lease = r
            .state
            .allocation
            .as_ref()
            .and_then(|a| a.lease_id.clone())
            .unwrap();
        Ok((r, lease))
    }
    async fn save_name(
        &self,
        p: &Person,
        lease_id: &str,
        expected_version: i64,
        name: &str,
        key: Option<Uuid>,
    ) -> Result<HistoryResponse, HistoryError> {
        let context = hcontext(&self.history(p).await);
        self.history_command(
            p,
            HistoryCommand::SaveOrganization {
                context,
                lease_id: lease_id.into(),
                expected_version,
                name: name.into(),
                reason: REASON.into(),
            },
            key,
        )
        .await
    }
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn organization_version(&self, p: &Person) -> i64 {
        self.history(p).await.state.organization.unwrap().version
    }
    async fn named(&self, name: &str) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM canteiro.organizations WHERE name=$1")
            .bind(name)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Versão do cadastro (nome), usada pela edição protegida.
    async fn record_version(&self, p: &Person) -> i64 {
        self.history(p).await.state.record.unwrap().version
    }
}

/// Destino que aceita sem gravar: esvazia a fila preparada pelos convites (issue 15),
/// para que o teste conte só o aviso que ele mesmo provoca.
struct Sink;
impl Courier for Sink {
    async fn deliver(&self, _: &Notice) -> Result<(), DeliveryFailure> {
        Ok(())
    }
}

/// Destino que falha sempre, para simular indisponibilidade do serviço de avisos.
struct Unavailable(Arc<AtomicU32>);
impl Courier for Unavailable {
    async fn deliver(&self, _: &Notice) -> Result<(), DeliveryFailure> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(DeliveryFailure::Unavailable)
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn history_two_editors_on_version_one_get_a_recoverable_comparison_without_overwrite() {
    let f = Fixture::new(4).await;
    let a = f.person("editor-a", true).await;
    let b = f.person("editor-b", true).await;
    let (company, _) = f.create(&a, "Construtora Aurora").await;
    f.select(&a, &company).await;
    f.add(&a, &b, OrganizationRole::Administrator).await;
    f.select(&b, &company).await;
    let base = f.record_version(&a).await;
    // As duas pessoas abriram o mesmo cadastro na mesma versão.
    assert_eq!(f.record_version(&b).await, base);

    let (_, lease_a) = f.start_edit(&a).await.unwrap();
    let busy = f.start_edit(&b).await;
    assert_eq!(busy.unwrap_err().error.code(), "edit_allocated");
    let seen = f.history(&b).await.state.allocation.unwrap();
    assert!(!seen.mine && seen.lease_id.is_none());
    assert_eq!(seen.holder_email, a.email);
    let current = refused_history(
        f.save_name(&b, &Uuid::new_v4().to_string(), base, "Nome B", None)
            .await,
        "edit_allocated",
    )
    .unwrap();
    assert_eq!(current.version, base);

    let saved = f
        .save_name(&a, &lease_a, base, "Construtora Aurora Sul", None)
        .await
        .unwrap();
    assert!(saved.message.contains(&format!("versão {}", base + 1)));
    assert!(saved.state.allocation.is_none());

    // B reserva agora, mas o rascunho dele ainda parte da versão antiga.
    let (_, lease_b) = f.start_edit(&b).await.unwrap();
    let current = refused_history(
        f.save_name(&b, &lease_b, base, "Construtora Aurora Norte", None)
            .await,
        "version_conflict",
    )
    .expect("o conflito devolve a versão salva para comparação");
    assert_eq!(current.version, base + 1);
    assert_eq!(current.fields[0].value, "Construtora Aurora Sul");
    assert_eq!(current.saved_by.as_deref(), Some(a.email.as_str()));
    assert!(current.saved_at.is_some());
    // Nada foi sobrescrito em silêncio, e a reserva de B continua para reaplicar o rascunho.
    let state = f.history(&b).await.state;
    assert_eq!(
        state.record.unwrap().fields[0].value,
        "Construtora Aurora Sul"
    );
    assert!(state.allocation.unwrap().mine);
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='organization_renamed'")
            .await,
        1
    );
    let rebased = f
        .save_name(&b, &lease_b, base + 1, "Construtora Aurora Norte", None)
        .await
        .unwrap();
    let event = rebased
        .state
        .events
        .iter()
        .rev()
        .find(|e| e.action == "organization_renamed")
        .unwrap();
    assert_eq!(
        (event.previous_version, event.version),
        (Some(base + 1), Some(base + 2))
    );
    assert_eq!(event.reason, REASON);
    assert_eq!(event.author, b.email);
    let name = event.changes.iter().find(|c| c.label == "Nome").unwrap();
    assert_eq!(
        (name.before.as_str(), name.after.as_str()),
        ("Construtora Aurora Sul", "Construtora Aurora Norte")
    );

    // Renovação só vale para a própria reserva vigente.
    let (_, lease_a) = f.start_edit(&a).await.unwrap();
    let context = hcontext(&f.history(&a).await);
    f.history_command(
        &a,
        HistoryCommand::RenewEdit {
            context: context.clone(),
            lease_id: lease_a.clone(),
        },
        None,
    )
    .await
    .unwrap();
    refused_history(
        f.history_command(
            &a,
            HistoryCommand::RenewEdit {
                context: context.clone(),
                lease_id: Uuid::new_v4().to_string(),
            },
            None,
        )
        .await,
        "edit_lost",
    );
    // Queda da sessão de A: B assume sem esperar o prazo, e a reserva antiga deixa de valer.
    sqlx::query("UPDATE canteiro_auth.sessions SET revoked_at=clock_timestamp() WHERE user_id=$1")
        .bind(a.id)
        .execute(&f.admin)
        .await
        .unwrap();
    let (_, lease_b) = f.start_edit(&b).await.unwrap();
    assert_ne!(lease_a, lease_b);
    // Prazo vencido sem renovação: a própria pessoa retoma com nova reserva.
    sqlx::query("UPDATE canteiro.edit_allocations SET acquired_at=clock_timestamp()-interval '1 hour',renewed_at=clock_timestamp()-interval '10 minutes',expires_at=clock_timestamp()-interval '1 second'")
        .execute(&f.admin)
        .await
        .unwrap();
    refused_history(
        f.history_command(
            &b,
            HistoryCommand::RenewEdit {
                context: hcontext(&f.history(&b).await),
                lease_id: lease_b.clone(),
            },
            None,
        )
        .await,
        "edit_lost",
    );
    let (_, resumed) = f.start_edit(&b).await.unwrap();
    assert_ne!(resumed, lease_b);
    // Encerrar sem gravar libera a edição e não muda a versão.
    let version = f.organization_version(&b).await;
    f.history_command(
        &b,
        HistoryCommand::CancelEdit {
            context: hcontext(&f.history(&b).await),
            lease_id: resumed,
        },
        None,
    )
    .await
    .unwrap();
    assert!(f.history(&b).await.state.allocation.is_none());
    assert_eq!(f.organization_version(&b).await, version);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn history_same_key_returns_the_same_result_once_and_different_input_conflicts() {
    let f = Fixture::new(6).await;
    let a = f.person("owner", true).await;
    let (company, _) = f.create(&a, "Construtora Boreal").await;
    f.select(&a, &company).await;
    let base = f.record_version(&a).await;
    let (_, lease) = f.start_edit(&a).await.unwrap();
    let key = Uuid::new_v4();
    let first = f
        .save_name(&a, &lease, base, "Construtora Boreal Engenharia", Some(key))
        .await
        .unwrap();
    assert!(!first.replayed);
    // Resposta perdida: o navegador reenvia o mesmo comando com a mesma chave.
    let again = f
        .save_name(&a, &lease, base, "Construtora Boreal Engenharia", Some(key))
        .await
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.message, first.message);
    assert_eq!(f.record_version(&a).await, base + 1);
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='organization_renamed'")
            .await,
        1
    );
    // Mesma chave com outro conteúdo: conflito, sem devolver o sucesso anterior.
    refused_history(
        f.save_name(&a, &lease, base, "Outro nome", Some(key)).await,
        "operation_key_reused",
    );
    assert_eq!(
        f.history(&a).await.state.record.unwrap().fields[0].value,
        "Construtora Boreal Engenharia"
    );

    // Duas repetições simultâneas de um comando da empresa: um único efeito.
    let general = f.organization_version(&a).await;
    let scope = f.current_scope(&a).await;
    let key = Uuid::new_v4();
    let command = OrganizationCommand::RotateAccessCode { scope };
    let (x, y) = tokio::join!(
        f.service
            .organizations_execute_keyed(&a.token, command.clone(), Some(key)),
        f.service
            .organizations_execute_keyed(&a.token, command.clone(), Some(key)),
    );
    let (x, y) = (x.unwrap(), y.unwrap());
    assert_ne!(x.replayed, y.replayed, "somente uma execução produz efeito");
    // O código de uso único aparece somente na execução que o gerou.
    assert_ne!(x.access_code.is_some(), y.access_code.is_some());
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='access_code_rotated'")
            .await,
        1
    );
    assert_eq!(f.organization_version(&a).await, general + 1);
    // A mesma chave com a versão nova da empresa é outra entrada: conflito, sem efeito.
    let other_act = f
        .service
        .organizations_execute_keyed(
            &a.token,
            OrganizationCommand::RotateAccessCode {
                scope: f.current_scope(&a).await,
            },
            Some(key),
        )
        .await;
    error(other_act, "operation_key_reused");

    // Concessão de acesso repetida: um único vínculo e um único aviso.
    let work = f.access_scope(&a, "Obra Fictícia Centro", None).await;
    let member = f.person("member", false).await;
    f.add(&a, &member, OrganizationRole::Member).await;
    let grant = AccessCommand::Grant {
        context: f.current_scope(&a).await,
        scope_id: work,
        user_email: member.email.clone(),
        role: Role::Viewer,
        actions: vec![Action::View],
        max_amount: money("0"),
        valid_from: "2000-01-01T00:00:00Z".into(),
        valid_until: Some("2099-01-01T00:00:00Z".into()),
        required: false,
    };
    let key = Uuid::new_v4();
    let first = f
        .service
        .access_execute_keyed(&a.token, grant.clone(), Some(key))
        .await
        .unwrap();
    let again = f
        .service
        .access_execute_keyed(&a.token, grant.clone(), Some(key))
        .await
        .unwrap();
    assert!(!first.replayed && again.replayed);
    assert_eq!(first.message, again.message);
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.access_grants").await,
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.outbox WHERE payload->>'topic'='access_granted'")
            .await,
        1
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn history_replay_revalidates_access_and_never_crosses_person_or_company() {
    let f = Fixture::new(4).await;
    let a = f.person("owner", true).await;
    let b = f.person("second-admin", true).await;
    let c = f.person("other-company", true).await;
    let (company, _) = f.create(&a, "Construtora Cobalto").await;
    let (other, _) = f.create(&c, "Construtora Duna").await;
    f.select(&a, &company).await;
    f.select(&c, &other).await;
    f.add(&a, &b, OrganizationRole::Administrator).await;
    f.select(&b, &company).await;
    let key = Uuid::new_v4();
    let command = OrganizationCommand::RotateAccessCode {
        scope: f.current_scope(&a).await,
    };
    f.service
        .organizations_execute_keyed(&a.token, command.clone(), Some(key))
        .await
        .unwrap();
    // Outra pessoa com a mesma chave e o mesmo conteúdo não consulta o efeito de A.
    let reused = f
        .service
        .organizations_execute_keyed(&b.token, command.clone(), Some(key))
        .await;
    error(reused, "operation_key_reused");
    // Outra empresa não alcança a empresa nem a chave de A.
    let foreign = f
        .service
        .organizations_execute_keyed(&c.token, command.clone(), Some(key))
        .await;
    error(foreign, "context_changed");
    let foreign = f.history(&c).await;
    assert!(
        foreign
            .state
            .events
            .iter()
            .all(|e| e.action != "access_code_rotated")
    );
    assert_eq!(foreign.state.organization.unwrap().name, "Construtora Duna");
    // A perde o papel de administrador: a repetição é recusada, não devolve o resultado.
    let members = f.context(&b).await.state.active.unwrap().members;
    let own = members.iter().find(|m| m.id == a.id.to_string()).unwrap();
    f.execute(
        &b,
        OrganizationCommand::ChangeMember {
            scope: f.current_scope(&b).await,
            user_id: a.id.to_string(),
            member_version: own.version,
            role: OrganizationRole::Member,
            valid_until: None,
        },
    )
    .await
    .unwrap();
    error(
        f.service
            .organizations_execute_keyed(&a.token, command.clone(), Some(key))
            .await,
        "organization_unavailable",
    );
    // A é removida: nenhuma consulta ao efeito anterior pela chave.
    let members = f.context(&b).await.state.active.unwrap().members;
    let own = members.iter().find(|m| m.id == a.id.to_string()).unwrap();
    f.execute(
        &b,
        OrganizationCommand::RemoveMember {
            scope: f.current_scope(&b).await,
            user_id: a.id.to_string(),
            member_version: own.version,
        },
    )
    .await
    .unwrap();
    error(
        f.service
            .organizations_execute_keyed(&a.token, command, Some(key))
            .await,
        "organization_unavailable",
    );
    let after = f.history(&a).await.state;
    assert!(after.organization.is_none() && after.events.is_empty());
    // O aviso da mudança de papel ficou registrado para A, mas A não o lê depois de sair.
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.outbox WHERE payload->>'topic'='member_changed'")
            .await,
        1
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn history_report_is_chronological_authorized_exported_and_chain_verified() {
    let f = Fixture::new(4).await;
    let a = f.person("owner", true).await;
    let viewer = f.person("viewer", false).await;
    let (company, _) = f.create(&a, "Construtora Estrela").await;
    f.select(&a, &company).await;
    let work = f.access_scope(&a, "Obra Fictícia Norte", None).await;
    let hidden = f.access_scope(&a, "Obra Fictícia Sul", None).await;
    f.join_access_company(&a, &viewer, &company).await;
    f.give_access(&a, &viewer, &work, Role::Viewer, "0", false)
        .await;
    let base = f.record_version(&a).await;
    let (_, lease) = f.start_edit(&a).await.unwrap();
    let saved = f
        .save_name(&a, &lease, base, "Construtora Estrela Azul", None)
        .await
        .unwrap();
    // O comando não percorre a cadeia enquanto segura os bloqueios da empresa.
    assert!(saved.state.chain.is_none());
    assert!(f.history(&a).await.state.chain.is_none());

    let report = f.history_verified(&a).await.state;
    assert!(report.full_history && report.can_edit);
    let chain = report.chain.unwrap();
    assert!(chain.intact && chain.checked == chain.head && chain.head == report.total_events);
    let sequences: Vec<i64> = report.events.iter().map(|e| e.sequence).collect();
    assert!(sequences.windows(2).all(|w| w[1] == w[0] + 1));
    assert!(
        report
            .events
            .iter()
            .any(|e| e.action == "organization_created")
    );
    assert!(report.events.iter().all(|e| !e.action_label.is_empty()));

    // Quem não administra vê apenas eventos das obras que pode consultar agora.
    let limited = f
        .service
        .history_context(&viewer.token, None, true)
        .await
        .unwrap()
        .state;
    assert!(!limited.full_history && !limited.can_edit && limited.chain.is_none());
    assert!(limited.communications.is_empty());
    assert!(!limited.events.is_empty());
    assert!(
        limited
            .events
            .iter()
            .all(|e| e.action.starts_with("access_"))
    );
    let grants_for_hidden: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE scope_id=$1")
            .bind(Uuid::parse_str(&hidden).unwrap())
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert!(grants_for_hidden > 0);
    assert_eq!(limited.total_events, limited.events.len() as i64);
    assert!(limited.total_events < report.total_events);
    // Sem papel de administrador, nada muda nem na edição protegida.
    refused_history(f.start_edit(&viewer).await.map(|v| v.0), "mfa_required");

    let context = report.context_version;
    let tsv = f
        .service
        .history_export(&a.token, &company, context)
        .await
        .unwrap();
    let lines: Vec<&str> = tsv.lines().collect();
    assert!(lines[0].starts_with("sequencia\tregistrado_em"));
    assert_eq!(lines.len() as i64, report.total_events + 1);
    assert!(tsv.contains("Nome da empresa alterado"));
    assert!(tsv.contains(REASON));
    let exported = f.history(&a).await.state;
    assert_eq!(exported.total_events, report.total_events + 1);
    assert_eq!(exported.events.last().unwrap().action, "history_exported");
    error(
        f.service
            .history_export(&a.token, &company, context + 1)
            .await,
        "context_changed",
    );
    error(
        f.service
            .history_export(&viewer.token, &Uuid::new_v4().to_string(), 1)
            .await,
        "context_changed",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn outbox_failure_between_commit_and_delivery_stays_pending_and_rerun_does_not_duplicate() {
    let f = Fixture::new(4).await;
    let a = f.person("owner", true).await;
    let m = f.person("member", false).await;
    let gone = f.person("gone", false).await;
    let (company, _) = f.create(&a, "Construtora Fictícia Litoral").await;
    f.select(&a, &company).await;
    f.add(&a, &m, OrganizationRole::Member).await;
    f.select(&m, &company).await;
    f.add(&a, &gone, OrganizationRole::Member).await;
    let change = |person: &Person, version: i64, scope: OrganizationScope| {
        OrganizationCommand::ChangeMember {
            scope,
            user_id: person.id.to_string(),
            member_version: version,
            role: OrganizationRole::Member,
            valid_until: Some("2099-01-01T00:00:00Z".into()),
        }
    };
    let members = f.context(&a).await.state.active.unwrap().members;
    let version = members
        .iter()
        .find(|v| v.id == m.id.to_string())
        .unwrap()
        .version;
    // Os convites da preparação geram avisos da caixa de pendências (issue 15).
    Dispatcher::new(
        OutboxWorker::new(f.database.clone()),
        Sink,
        DispatcherConfig::default(),
    )
    .run_once()
    .await
    .unwrap();
    f.execute(&a, change(&m, version, f.current_scope(&a).await))
        .await
        .unwrap();
    // O fato foi confirmado; a comunicação ficou pendente na mesma transação.
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.outbox WHERE status='pending'")
            .await,
        1
    );

    let worker = OutboxWorker::new(f.database.clone());
    let calls = Arc::new(AtomicU32::new(0));
    let failing = Dispatcher::new(
        worker.clone(),
        Unavailable(calls.clone()),
        DispatcherConfig::default(),
    );
    let summary = failing.run_once().await.unwrap();
    assert_eq!((summary.retrying, summary.delivered), (1, 0));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.outbox WHERE status='pending' AND attempts=1 AND last_error='unavailable' AND available_at>clock_timestamp()")
            .await,
        1
    );
    assert_eq!(f.count("SELECT count(*) FROM canteiro.notices").await, 0);
    // Antes do prazo de nova tentativa, nada é reenviado.
    assert_eq!(failing.run_once().await.unwrap(), Default::default());

    // Queda entre entregar e confirmar: o aviso chegou, a confirmação não.
    sqlx::query("UPDATE canteiro.outbox SET available_at=clock_timestamp() WHERE status='pending'")
        .execute(&f.admin)
        .await
        .unwrap();
    let (tenant, id) = worker.ready(10).await.unwrap()[0];
    let claimed = worker.claim(tenant, id, 1).await.unwrap().unwrap();
    assert!(
        worker
            .deliver_notice(tenant, id, m.id, "Aviso", "Primeira entrega")
            .await
            .unwrap()
    );
    tokio::time::sleep(StdDuration::from_millis(1_300)).await;
    let delivering = Dispatcher::new(
        worker.clone(),
        InternalCourier::new(worker.clone()),
        DispatcherConfig::default(),
    );
    let summary = delivering.run_once().await.unwrap();
    assert_eq!(summary.delivered, 1);
    assert_eq!(f.count("SELECT count(*) FROM canteiro.notices").await, 1);
    // A confirmação atrasada da reserva vencida não altera o estado.
    assert!(!worker.complete(tenant, id, claimed.lease_id).await.unwrap());
    assert_eq!(delivering.run_once().await.unwrap(), Default::default());
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.outbox WHERE status='delivered' AND attempts=3")
            .await,
        1
    );
    let notices = f.history(&m).await.state.notices;
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].body, "Primeira entrega");

    // Destinatário removido antes da entrega: falha definitiva auditada, sem aviso.
    let members = f.context(&a).await.state.active.unwrap().members;
    let version = members
        .iter()
        .find(|v| v.id == gone.id.to_string())
        .unwrap()
        .version;
    f.execute(&a, change(&gone, version, f.current_scope(&a).await))
        .await
        .unwrap();
    let version = f
        .context(&a)
        .await
        .state
        .active
        .unwrap()
        .members
        .iter()
        .find(|v| v.id == gone.id.to_string())
        .unwrap()
        .version;
    f.execute(
        &a,
        OrganizationCommand::RemoveMember {
            scope: f.current_scope(&a).await,
            user_id: gone.id.to_string(),
            member_version: version,
        },
    )
    .await
    .unwrap();
    let summary = delivering.run_once().await.unwrap();
    assert_eq!(summary.failed, 1);
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='communication_failed' AND origin='job' AND actor_id IS NULL")
            .await,
        1
    );

    // Tentativas esgotadas no serviço indisponível também viram falha definitiva.
    let members = f.context(&a).await.state.active.unwrap().members;
    let version = members
        .iter()
        .find(|v| v.id == m.id.to_string())
        .unwrap()
        .version;
    f.execute(&a, change(&m, version, f.current_scope(&a).await))
        .await
        .unwrap();
    let single = Dispatcher::new(
        worker.clone(),
        Unavailable(calls.clone()),
        DispatcherConfig {
            max_attempts: 1,
            ..DispatcherConfig::default()
        },
    );
    assert_eq!(single.run_once().await.unwrap().failed, 1);
    let state = f.history(&a).await.state;
    let failed = state
        .communications
        .iter()
        .find(|c| {
            c.status == "failed"
                && c.error_label.as_deref() == Some("O serviço de avisos estava indisponível.")
        })
        .unwrap()
        .clone();
    // Recolocar na fila exige a versão atual e a função de administrador.
    let context = hcontext(&f.history(&a).await);
    refused_history(
        f.history_command(
            &m,
            HistoryCommand::RetryDelivery {
                context: hcontext(&f.history(&m).await),
                message_id: failed.id.clone(),
                message_version: failed.version,
            },
            None,
        )
        .await,
        "mfa_required",
    );
    refused_history(
        f.history_command(
            &a,
            HistoryCommand::RetryDelivery {
                context: context.clone(),
                message_id: failed.id.clone(),
                message_version: failed.version - 1,
            },
            None,
        )
        .await,
        "version_conflict",
    );
    f.history_command(
        &a,
        HistoryCommand::RetryDelivery {
            context: context.clone(),
            message_id: failed.id.clone(),
            message_version: failed.version,
        },
        None,
    )
    .await
    .unwrap();
    assert_eq!(delivering.run_once().await.unwrap().delivered, 1);
    assert_eq!(f.count("SELECT count(*) FROM canteiro.notices").await, 2);
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='communication_retried'")
            .await,
        1
    );
    // Mensagem de outra empresa não é encontrada pelo identificador.
    let c = f.person("other", true).await;
    let (other, _) = f.create(&c, "Construtora Fictícia Serra").await;
    f.select(&c, &other).await;
    refused_history(
        f.history_command(
            &c,
            HistoryCommand::RetryDelivery {
                context: hcontext(&f.history(&c).await),
                message_id: failed.id,
                message_version: failed.version + 1,
            },
            None,
        )
        .await,
        "organization_unavailable",
    );
    f.close().await;
}

// Correções da revisão adversarial da issue 9 (I1, I3, M1, M2, M4).

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_create_with_the_same_key_creates_one_company_and_unsupported_keys_are_refused() {
    let f = Fixture::new(4).await;
    let a = f.person("creator", true).await;
    let key = Uuid::new_v4();
    let create = |name: &str| OrganizationCommand::Create { name: name.into() };
    let first = f
        .service
        .organizations_execute_keyed(&a.token, create("Construtora Única"), Some(key))
        .await
        .unwrap();
    assert!(!first.replayed && first.access_code.is_some());
    // Resposta perdida: o mesmo pedido com a mesma chave devolve a empresa já criada.
    let again = f
        .service
        .organizations_execute_keyed(&a.token, create("Construtora Única"), Some(key))
        .await
        .unwrap();
    assert!(again.replayed);
    assert!(
        again.access_code.is_none(),
        "o código não é exibido de novo"
    );
    assert!(again.message.contains("já foi criada"));
    assert_eq!(f.named("Construtora Única").await, 1);
    assert_eq!(
        again
            .state
            .organizations
            .iter()
            .filter(|o| o.name == "Construtora Única")
            .count(),
        1
    );
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='organization_created'")
            .await,
        1
    );
    // Mesma chave com outro nome: conflito, nenhuma empresa nova.
    error(
        f.service
            .organizations_execute_keyed(&a.token, create("Outra Construtora"), Some(key))
            .await,
        "operation_key_reused",
    );
    assert_eq!(f.named("Outra Construtora").await, 0);
    // Duas abas simultâneas com a mesma chave: uma única empresa.
    let parallel = Uuid::new_v4();
    let (x, y) = tokio::join!(
        f.service.organizations_execute_keyed(
            &a.token,
            create("Construtora Paralela"),
            Some(parallel)
        ),
        f.service.organizations_execute_keyed(
            &a.token,
            create("Construtora Paralela"),
            Some(parallel)
        ),
    );
    let (x, y) = (x.unwrap(), y.unwrap());
    assert_ne!(x.replayed, y.replayed);
    assert_eq!(f.named("Construtora Paralela").await, 1);
    // Outra pessoa com a mesma chave cria a própria empresa e não alcança a de A.
    let b = f.person("other-creator", true).await;
    let other = f
        .service
        .organizations_execute_keyed(&b.token, create("Construtora Única"), Some(key))
        .await
        .unwrap();
    assert!(!other.replayed && other.access_code.is_some());
    assert_eq!(other.state.organizations.len(), 1);
    assert_eq!(f.named("Construtora Única").await, 2);
    // Removida da empresa criada, a pessoa não recebe a resposta guardada.
    let company = first
        .state
        .organizations
        .iter()
        .find(|o| o.name == "Construtora Única")
        .unwrap()
        .id
        .clone();
    f.select(&a, &company).await;
    let co_admin = f.person("co-admin", true).await;
    f.add(&a, &co_admin, OrganizationRole::Administrator).await;
    sqlx::query(
        "UPDATE canteiro.organization_members SET active=false WHERE user_id=$1 AND tenant_id=$2",
    )
    .bind(a.id)
    .bind(Uuid::parse_str(&company).unwrap())
    .execute(&f.admin)
    .await
    .unwrap();
    error(
        f.service
            .organizations_execute_keyed(&a.token, create("Construtora Única"), Some(key))
            .await,
        "organization_unavailable",
    );
    // Comandos sem repetição protegida recusam a chave em vez de ignorá-la.
    let context = f.context(&b).await.state.context_version;
    for command in [
        OrganizationCommand::Select {
            organization_id: other.state.organizations[0].id.clone(),
            expected_context_version: context,
        },
        OrganizationCommand::ClearSelection {
            expected_context_version: context,
        },
        OrganizationCommand::RequestAccess {
            code: format!("{}.codigo", Uuid::new_v4()),
            requested_role: OrganizationRole::Member,
        },
        OrganizationCommand::PreviewInvitation {
            token: format!("{}.codigo", Uuid::new_v4()),
        },
        OrganizationCommand::AcceptInvitation {
            token: format!("{}.codigo", Uuid::new_v4()),
        },
    ] {
        error(
            f.service
                .organizations_execute_keyed(&b.token, command, Some(Uuid::new_v4()))
                .await,
            "invalid_input",
        );
    }
    assert_eq!(f.context(&b).await.state.context_version, context);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_member_never_sees_who_saved_and_team_acts_do_not_conflict_with_the_name() {
    let f = Fixture::new(4).await;
    let a = f.person("owner", true).await;
    let m = f.person("member", false).await;
    let outsider = f.person("outsider", false).await;
    let (company, access) = f.create(&a, "Construtora Sigilo").await;
    f.select(&a, &company).await;
    f.add(&a, &m, OrganizationRole::Member).await;
    f.select(&m, &company).await;
    // Pessoa de fora pede acesso: muda a versão geral, não o cadastro.
    f.execute(
        &outsider,
        OrganizationCommand::RequestAccess {
            code: access,
            requested_role: OrganizationRole::Member,
        },
    )
    .await
    .unwrap();
    let seen = f.history(&m).await.state.record.unwrap();
    assert!(seen.saved_by.is_none() && seen.saved_at.is_none());
    assert_eq!(seen.version, 1);
    let full = f.history(&a).await.state.record.unwrap();
    assert_eq!(full.version, 1);
    assert_eq!(full.saved_by.as_deref(), Some(a.email.as_str()));
    assert!(full.saved_by.as_deref() != Some(outsider.email.as_str()));

    // A abre a edição; convites e troca de código mudam a versão geral no meio.
    let (_, lease) = f.start_edit(&a).await.unwrap();
    // Quem não pode editar também não recebe o e-mail de quem detém a edição.
    assert!(f.history(&m).await.state.allocation.is_none());
    assert!(f.history(&a).await.state.allocation.unwrap().mine);
    let guest = f.person("guest", false).await;
    f.invite(&a, &guest, OrganizationRole::Member).await;
    f.execute(
        &a,
        OrganizationCommand::RotateAccessCode {
            scope: f.current_scope(&a).await,
        },
    )
    .await
    .unwrap();
    let saved = f
        .save_name(&a, &lease, 1, "Construtora Sigilo Engenharia", None)
        .await
        .unwrap();
    assert!(saved.message.contains("versão 2"));
    let record = saved.state.record.unwrap();
    assert_eq!(record.version, 2);
    assert_eq!(record.saved_by.as_deref(), Some(a.email.as_str()));
    let member_view = f.history(&m).await.state.record.unwrap();
    assert_eq!(member_view.fields[0].value, "Construtora Sigilo Engenharia");
    assert!(member_view.saved_by.is_none() && member_view.saved_at.is_none());
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_two_tabs_of_the_same_person_get_the_comparison_and_cancel_tells_the_truth() {
    let f = Fixture::new(4).await;
    let a = f.person("owner", true).await;
    let (company, _) = f.create(&a, "Construtora Abas").await;
    f.select(&a, &company).await;
    let base = f.record_version(&a).await;
    let (_, lease) = f.start_edit(&a).await.unwrap();
    let context = hcontext(&f.history(&a).await);
    let save = |name: &str| HistoryCommand::SaveOrganization {
        context: context.clone(),
        lease_id: lease.clone(),
        expected_version: base,
        name: name.into(),
        reason: REASON.into(),
    };
    let (x, y) = tokio::join!(
        f.history_command(&a, save("Construtora Aba Um"), Some(Uuid::new_v4())),
        f.history_command(&a, save("Construtora Aba Dois"), Some(Uuid::new_v4())),
    );
    let (winner, loser) = match (x, y) {
        (Ok(w), Err(l)) | (Err(l), Ok(w)) => (w, l),
        _ => panic!("somente uma das abas grava"),
    };
    assert_eq!(loser.error.code(), "version_conflict");
    let current = loser.current.expect("a segunda aba recebe a versão salva");
    assert_eq!(current.version, base + 1);
    assert_eq!(
        current.fields[0].value,
        winner.state.record.unwrap().fields[0].value
    );
    assert_eq!(current.saved_by.as_deref(), Some(a.email.as_str()));
    assert_eq!(
        f.count("SELECT count(*) FROM canteiro.audit_events WHERE action='organization_renamed'")
            .await,
        1
    );

    // Reserva retomada em outra aba: encerrar com a reserva antiga não diz que liberou.
    let (_, old) = f.start_edit(&a).await.unwrap();
    let (_, current) = f.start_edit(&a).await.unwrap();
    assert_ne!(old, current);
    let cancelled = f
        .history_command(
            &a,
            HistoryCommand::CancelEdit {
                context: hcontext(&f.history(&a).await),
                lease_id: old,
            },
            None,
        )
        .await
        .unwrap();
    assert!(cancelled.message.contains("já tinha terminado"));
    let kept = cancelled.state.allocation.unwrap();
    assert!(kept.mine && kept.lease_id.as_deref() == Some(current.as_str()));
    let closed = f
        .history_command(
            &a,
            HistoryCommand::CancelEdit {
                context: hcontext(&f.history(&a).await),
                lease_id: current,
            },
            None,
        )
        .await
        .unwrap();
    assert!(closed.message.starts_with("Edição encerrada sem gravar"));
    assert!(closed.state.allocation.is_none());
    f.close().await;
}
