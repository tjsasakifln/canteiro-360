//! Issue 15: caixa de pendências, lembretes e comunicação com base isolada e papéis
//! reais. Cobre os quatro critérios de aceite, empresa errada, acesso direto por
//! identificador, versão antiga, chave repetida, concorrência, vínculo perdido e
//! falha do destino de entrega.
use super::*;
use crate::jobs::{
    Courier, DeliveryFailure, Dispatcher, DispatcherConfig, InternalCourier, Notice,
};
use canteiro_contracts::inbox::*;
use canteiro_persistence::history::OutboxWorker;
use std::sync::{Arc, Mutex};

/// Destino que guarda o que recebeu, para conferir o texto e a quantidade de envios.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Notice>>>);
impl Courier for Recorder {
    async fn deliver(&self, notice: &Notice) -> Result<(), DeliveryFailure> {
        self.0.lock().unwrap().push(notice.clone());
        Ok(())
    }
}
/// Destino fora do ar.
struct Down;
impl Courier for Down {
    async fn deliver(&self, _: &Notice) -> Result<(), DeliveryFailure> {
        Err(DeliveryFailure::Unavailable)
    }
}

impl Fixture {
    async fn ictx(&self, p: &Person) -> InboxContext {
        let s = self.current_scope(p).await;
        InboxContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn inbox(&self, p: &Person) -> InboxState {
        self.service.inbox_context(&p.token).await.unwrap().state
    }
    async fn open_items(&self, p: &Person) -> Vec<InboxItemView> {
        self.inbox(p)
            .await
            .groups
            .into_iter()
            .flat_map(|g| g.items)
            .collect()
    }
    async fn ix(&self, p: &Person, c: InboxCommand) -> Result<InboxResponse, AuthError> {
        self.service
            .inbox_execute(&p.token, c, Some(Uuid::new_v4()))
            .await
    }
    async fn icount(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Linhas de negócio e de comunicação, para provar que leituras não gravam.
    async fn effects(&self) -> (i64, i64, i64, i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM canteiro.inbox_items),(SELECT coalesce(sum(version),0)::bigint FROM canteiro.inbox_items),(SELECT count(*) FROM canteiro.outbox),(SELECT count(*) FROM canteiro.audit_events),(SELECT count(*) FROM canteiro.technical_exceptions WHERE status='requested')")
            .fetch_one(&self.admin).await.unwrap()
    }
    async fn dispatch<C: Courier>(&self, courier: C, attempts: i32) -> crate::jobs::RunSummary {
        Dispatcher::new(
            OutboxWorker::new(self.database.clone()),
            courier,
            DispatcherConfig {
                max_attempts: attempts,
                ..DispatcherConfig::default()
            },
        )
        .run_once()
        .await
        .unwrap()
    }
    /// Entrega os avisos de vínculo gerados na preparação, para contar só os da caixa.
    async fn drain(&self) {
        self.dispatch(
            InternalCourier::new(OutboxWorker::new(self.database.clone())),
            5,
        )
        .await;
    }
    async fn sweep(&self) -> crate::jobs::SweepSummary {
        Dispatcher::new(
            OutboxWorker::new(self.database.clone()),
            Recorder::default(),
            DispatcherConfig::default(),
        )
        .sweep_inbox()
        .await
        .unwrap()
    }
    /// Empresa com gestor (g), responsável técnico (t), aprovador (r) e consulta (v);
    /// devolve também o vínculo de r, para revogá-lo.
    #[allow(clippy::type_complexity)]
    async fn inbox_company(
        &self,
        label: &str,
    ) -> (
        Person,
        Person,
        Person,
        Person,
        Person,
        String,
        GrantView,
        GrantView,
    ) {
        let a = self.person(&format!("{label}-admin"), true).await;
        let g = self.person(&format!("{label}-gestor"), true).await;
        let t = self.person(&format!("{label}-tecnico"), true).await;
        let r = self.person(&format!("{label}-aprovador"), true).await;
        let v = self.person(&format!("{label}-consulta"), true).await;
        let (company, _) = self
            .create(&a, &format!("Construtora Fictícia {label}"))
            .await;
        self.select(&a, &company).await;
        for p in [&g, &t, &r, &v] {
            self.join_access_company(&a, p, &company).await;
        }
        let work = self
            .access_scope(&a, "Obra Fictícia Pendências", None)
            .await;
        let gg = self
            .grant_tc(
                &a,
                &g,
                &work,
                Role::Manager,
                vec![Action::View, Action::ManageTechnical],
            )
            .await;
        self.grant_tc(
            &a,
            &t,
            &work,
            Role::TechnicalResponsible,
            vec![
                Action::View,
                Action::ManageTechnical,
                Action::ApproveTechnicalException,
            ],
        )
        .await;
        let rg = self
            .grant_tc(
                &a,
                &r,
                &work,
                Role::Approver,
                vec![Action::View, Action::ApproveTechnicalException],
            )
            .await;
        self.grant_tc(&a, &v, &work, Role::Viewer, vec![Action::View])
            .await;
        (a, g, t, r, v, work, rg, gg)
    }
    /// Pedido de exceção de g numa exigência de política própria; devolve o pedido.
    async fn request(&self, g: &Person, work: &str) -> String {
        let o = self
            .obligation(
                g,
                work,
                Requirement::ArtOrRrt,
                Activity::Execution,
                Gate::ExecutionStart,
            )
            .await;
        self.ask_exception(g, work, &o, BasisKind::PrivateException, "", GOOD)
            .await
            .unwrap()
            .subject
            .unwrap()
    }
}

fn refused_ix<T: std::fmt::Debug>(result: Result<T, AuthError>, code: &str) -> AuthError {
    refused_tc(result, code)
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn inbox_exception_request_reaches_only_eligible_deciders_once() {
    let f = Fixture::new(6).await;
    let (a, g, t, r, v, work, _, _) = f.inbox_company("pend-c1").await;
    let o = f
        .obligation(
            &g,
            &work,
            Requirement::ArtOrRrt,
            Activity::Execution,
            Gate::ExecutionStart,
        )
        .await;
    let version = f
        .tc_detail(&g, &work, None, None)
        .await
        .obligations
        .into_iter()
        .find(|x| x.id == o)
        .unwrap()
        .version;
    let ask = TechnicalCommand::RequestException {
        context: f.tcctx(&g).await,
        scope_id: work.clone(),
        exception: ExceptionInput {
            obligation_id: o.clone(),
            obligation_version: version,
            basis_kind: Some(BasisKind::PrivateException),
            justification: GOOD.into(),
            ..ExceptionInput::default()
        },
    };
    let key = Uuid::new_v4();
    let first = f.tc_keyed(&g, ask.clone(), key).await.unwrap();
    let exception = first.subject.unwrap();
    // Critério 1: repetir a mesma operação não cria nova cobrança nem novo aviso.
    let again = f.tc_keyed(&g, ask, key).await.unwrap();
    assert!(again.replayed);
    // Destinatários explícitos: quem decide, sem quem pediu, sem quem só consulta e sem o
    // administrador, que não tem o ato na obra.
    for (p, expected) in [(&t, 1), (&r, 1), (&g, 0), (&v, 0), (&a, 0)] {
        let items: Vec<_> = f
            .open_items(p)
            .await
            .into_iter()
            .filter(|i| i.category == "approval")
            .collect();
        assert_eq!(items.len(), expected, "{}", p.email);
    }
    let item = &f.open_items(&r).await[0];
    assert_eq!(item.category, "approval");
    assert!(item.essential && !item.can_mute && !item.mute_note.is_empty());
    assert!(item.context.contains("Obra Fictícia Pendências"));
    assert_eq!(
        item.destination.as_deref(),
        Some(format!("/obrigacoes-tecnicas?referencia={work}").as_str())
    );
    assert!(
        item.recorded_text
            .starts_with("Registrada na sua caixa em ")
    );
    assert_eq!(item.communication_state, "queued");
    assert_eq!(
        f.icount(&format!("SELECT count(*) FROM canteiro.inbox_events WHERE duty_key='technical_exception:{exception}:decide'")).await,
        1
    );
    assert_eq!(
        f.icount("SELECT count(*) FROM canteiro.outbox o JOIN canteiro.inbox_items i ON i.id::text=o.payload->>'item_id' WHERE o.kind='inbox_notice' AND i.category='approval'").await,
        2
    );
    // A decisão por uma pessoa resolve o item de todas.
    f.decide_exception(&t, &work, &exception, true)
        .await
        .unwrap();
    assert!(f.open_items(&t).await.is_empty());
    assert!(f.open_items(&r).await.is_empty());
    // A mesma pessoa em duas funções: t gere e aprova; quando t pede, só r recebe.
    // (A exclusão por delegação está no teste próprio, mais abaixo.)
    let second = f
        .obligation(
            &t,
            &work,
            Requirement::ArtOrRrt,
            Activity::Execution,
            Gate::Measurement,
        )
        .await;
    f.ask_exception(&t, &work, &second, BasisKind::PrivateException, "", GOOD)
        .await
        .unwrap();
    let approvals = |items: Vec<InboxItemView>| {
        items
            .into_iter()
            .filter(|i| i.category == "approval")
            .count()
    };
    assert_eq!(approvals(f.open_items(&t).await), 0);
    assert_eq!(approvals(f.open_items(&r).await), 1);
    let closed = f.inbox(&r).await.closed;
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0].status_label, "Resolvida");
    assert!(!closed[0].can_forward && !closed[0].can_mute);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn inbox_link_is_read_only_revalidates_access_and_texts_carry_no_object_data() {
    let f = Fixture::new(6).await;
    let (a, g, t, r, v, work, rg, _) = f.inbox_company("pend-c2").await;
    f.drain().await;
    let exception = f.request(&g, &work).await;
    let item = f.open_items(&r).await.remove(0);
    let org = f.ictx(&r).await.organization_id;
    // Critério 2: o link só lê. Nada muda no banco ao abri-lo.
    let before = f.effects().await;
    let opened = f
        .service
        .inbox_item(&r.token, &org, &item.id)
        .await
        .unwrap();
    assert_eq!(opened.item.id, item.id);
    assert!(opened.item.link.ends_with(&item.id));
    assert!(!opened.item.destination.clone().unwrap().contains("decid"));
    f.inbox(&r).await;
    f.service.inbox_summary(&r.token).await.unwrap();
    assert_eq!(f.effects().await, before);
    // Mesma resposta para item de outra pessoa, inexistente, malformado e para quem não é
    // da empresa.
    let stranger = f.person("pend-c2-fora", true).await;
    for (p, o, i) in [
        (&v, org.as_str(), item.id.as_str()),
        (&r, org.as_str(), Uuid::new_v4().to_string().leak() as &str),
        (&r, org.as_str(), "nao-e-um-id"),
        (&stranger, org.as_str(), item.id.as_str()),
    ] {
        refused_ix(
            f.service.inbox_item(&p.token, o, i).await,
            "inbox_unavailable",
        );
    }
    // Empresa diferente da selecionada: pede a seleção, sem abrir o item.
    let (other, _) = f.create(&r, "Construtora Fictícia Outra Pendências").await;
    f.select(&r, &other).await;
    refused_ix(
        f.service.inbox_item(&r.token, &org, &item.id).await,
        "inbox_other_organization",
    );
    f.select(&r, &org).await;
    // Critério 3: revogado o acesso, o item some, o link responde indisponível e o aviso
    // pendente não é entregue.
    f.access_command(
        &a,
        AccessCommand::RevokeGrant {
            context: f.current_scope(&a).await,
            grant_id: rg.id.clone(),
            grant_version: rg.version,
        },
    )
    .await
    .unwrap();
    assert!(f.open_items(&r).await.is_empty());
    refused_ix(
        f.service.inbox_item(&r.token, &org, &item.id).await,
        "inbox_unavailable",
    );
    let sent = Recorder::default();
    let run = f.dispatch(sent.clone(), 5).await;
    // Entregues: o aviso da caixa para t e o aviso de vínculo encerrado para r.
    assert_eq!((run.delivered, run.failed), (2, 1), "{run:?}");
    let notices: Vec<Notice> = sent
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|n| n.title == "Aprovação aguardando você")
        .cloned()
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].recipient, t.id);
    assert_eq!(
        f.icount(&format!("SELECT count(*) FROM canteiro.outbox WHERE kind='inbox_notice' AND status='failed' AND last_error='not_pending' AND payload->>'recipient_id'='{}'", r.id)).await,
        1
    );
    // Cancelado porque a pendência deixou de valer: não é registrado como falha.
    assert!(
        f.icount("SELECT count(*) FROM canteiro.audit_events WHERE action='communication_cancelled' AND after->>'erro'='not_pending'")
            .await
            >= 1
    );
    // O texto não traz obra, pessoa, justificativa nem identificadores.
    let text = format!("{} {}", notices[0].title, notices[0].body);
    for leaked in [
        "Obra Fictícia Pendências",
        &g.email,
        GOOD,
        &exception,
        &work,
        "@",
    ] {
        assert!(!text.contains(leaked), "{leaked} em {text}");
    }
    assert!(!text.contains('—') && !text.contains('–'));
    // A varredura fecha o item de quem perdeu o acesso, com auditoria do processo.
    let swept = f.sweep().await;
    assert_eq!(swept.withdrawn, 1, "{swept:?}");
    assert_eq!(
        f.icount("SELECT count(*) FROM canteiro.inbox_items WHERE status='withdrawn' AND closed_reason='access_revoked'").await,
        1
    );
    assert_eq!(
        f.icount("SELECT count(*) FROM canteiro.audit_events WHERE action='inbox_withdrawn' AND actor_id IS NULL").await,
        1
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn inbox_provider_failure_keeps_the_item_and_separates_recorded_from_communicated() {
    let f = Fixture::new(6).await;
    let (a, g, t, r, _, work, _, _) = f.inbox_company("pend-c4").await;
    f.drain().await;
    f.request(&g, &work).await;
    // Destino fora do ar: a mensagem volta à fila e o item continua aberto.
    let run = f.dispatch(Down, 5).await;
    assert_eq!(run.retrying, 2, "{run:?}");
    let item = f.open_items(&r).await.remove(0);
    assert_eq!(item.status, "open");
    assert_eq!(item.communication_state, "retrying");
    assert!(item.recorded_text.starts_with("Registrada na sua caixa"));
    // Segundo pedido com tentativas esgotadas: falha definitiva, item continua aberto e a
    // falha fica auditada separada do fato.
    let second = f
        .obligation(
            &g,
            &work,
            Requirement::ArtOrRrt,
            Activity::Supervision,
            Gate::Measurement,
        )
        .await;
    f.ask_exception(&g, &work, &second, BasisKind::PrivateException, "", GOOD)
        .await
        .unwrap();
    let run = f.dispatch(Down, 1).await;
    assert_eq!(run.failed, 2, "{run:?}");
    let items = f.open_items(&t).await;
    assert_eq!(items.len(), 2);
    let failed: Vec<_> = items
        .iter()
        .filter(|i| i.communication_state == "failed")
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0].communication_text,
        "Aviso não entregue; a pendência continua aqui."
    );
    assert!(
        f.icount("SELECT count(*) FROM canteiro.audit_events WHERE action='communication_failed'")
            .await
            >= 2
    );
    // Reenvio pelo histórico entrega uma vez, sem duplicar.
    let id: Uuid = sqlx::query_scalar("SELECT id FROM canteiro.outbox WHERE kind='inbox_notice' AND status='failed' AND payload->>'recipient_id'=$1")
        .bind(t.id.to_string())
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let version: i64 = sqlx::query_scalar("SELECT version FROM canteiro.outbox WHERE id=$1")
        .bind(id)
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let scope = f.current_scope(&a).await;
    f.service
        .history_execute(
            &a.token,
            canteiro_contracts::history::HistoryCommand::RetryDelivery {
                context: canteiro_contracts::history::HistoryContext {
                    organization_id: scope.organization_id,
                    context_version: scope.context_version,
                },
                message_id: id.to_string(),
                message_version: version,
            },
            Some(Uuid::new_v4()),
        )
        .await
        .unwrap();
    let run = f
        .dispatch(
            InternalCourier::new(OutboxWorker::new(f.database.clone())),
            5,
        )
        .await;
    assert_eq!(run.delivered, 1, "{run:?}");
    assert!(
        f.open_items(&t)
            .await
            .iter()
            .any(|i| i.communication_state == "delivered"
                && i.communication_text.starts_with("Aviso entregue em "))
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn inbox_commands_check_owner_version_key_essential_and_forward_eligibility() {
    let f = Fixture::new(8).await;
    let (a, g, t, r, v, work, _, _) = f.inbox_company("pend-cmd").await;
    f.request(&g, &work).await;
    let item = f.open_items(&t).await.remove(0);
    let ctx = f.ictx(&t).await;
    let mute = |p_ctx: InboxContext, id: &str, version: i64| InboxCommand::Mute {
        context: p_ctx,
        item_id: id.into(),
        item_version: version,
    };
    // Essencial não é silenciado; aviso que não é informativo não é marcado como lido.
    refused_ix(
        f.ix(&t, mute(ctx.clone(), &item.id, item.version)).await,
        "essential_cannot_be_muted",
    );
    refused_ix(
        f.ix(
            &t,
            InboxCommand::Dismiss {
                context: ctx.clone(),
                item_id: item.id.clone(),
                item_version: item.version,
            },
        )
        .await,
        "only_notices_dismissed",
    );
    // Encaminhar: só para quem a lista oferece; não para si nem para quem só consulta.
    let offered: Vec<String> = item
        .forward_candidates
        .iter()
        .map(|c| c.value.clone())
        .collect();
    assert_eq!(offered, vec![r.id.to_string()]);
    let forward = |to: &Uuid, version: i64| InboxCommand::Forward {
        context: ctx.clone(),
        item_id: item.id.clone(),
        item_version: version,
        to_user_id: to.to_string(),
        note: "Confira, por favor, antes da medição".into(),
    };
    refused_ix(
        f.ix(&t, forward(&v.id, item.version)).await,
        "forward_not_eligible",
    );
    refused_ix(
        f.ix(&t, forward(&g.id, item.version)).await,
        "forward_not_eligible",
    );
    refused_ix(
        f.ix(&t, forward(&t.id, item.version)).await,
        "invalid_input",
    );
    // Item de outra pessoa pelo identificador: mesma resposta de indisponível.
    refused_ix(
        f.ix(
            &v,
            InboxCommand::Forward {
                context: f.ictx(&v).await,
                item_id: item.id.clone(),
                item_version: item.version,
                to_user_id: r.id.to_string(),
                note: String::new(),
            },
        )
        .await,
        "inbox_unavailable",
    );
    // Versão antiga e chave repetida com outro conteúdo.
    refused_ix(
        f.ix(&t, forward(&r.id, item.version + 1)).await,
        "version_conflict",
    );
    let key = Uuid::new_v4();
    let done = f
        .service
        .inbox_execute(&t.token, forward(&r.id, item.version), Some(key))
        .await
        .unwrap();
    assert!(
        done.message.contains("já tinha este item"),
        "{}",
        done.message
    );
    let replay = f
        .service
        .inbox_execute(&t.token, forward(&r.id, item.version), Some(key))
        .await
        .unwrap();
    assert!(replay.replayed);
    refused_ix(
        f.service
            .inbox_execute(
                &t.token,
                mute(ctx.clone(), &item.id, item.version),
                Some(key),
            )
            .await,
        "operation_key_reused",
    );
    assert!(f.open_items(&t).await.is_empty());
    assert_eq!(f.inbox(&t).await.closed[0].status_label, "Encaminhada");
    // r já tinha o item: o encaminhamento registra quem encaminhou e o recado, sem contar
    // como nova ocorrência do produtor.
    let received = f
        .open_items(&r)
        .await
        .into_iter()
        .find(|i| i.category == "approval")
        .unwrap();
    assert_eq!(received.occurrences_text, None);
    assert_eq!(
        received.forwarded_text.as_deref(),
        Some(
            format!(
                "Encaminhado por {}: Confira, por favor, antes da medição",
                t.email
            )
            .as_str()
        )
    );
    // Empresa errada no contexto.
    let mut wrong = ctx.clone();
    wrong.context_version += 7;
    refused_ix(
        f.ix(&t, mute(wrong, &item.id, item.version)).await,
        "context_changed",
    );
    // Convite: acompanhamento não essencial pode ser silenciado; duas abas silenciando
    // ao mesmo tempo, uma vence.
    let invited = f.person("pend-cmd-convidada", true).await;
    f.invite(&a, &invited, OrganizationRole::Member).await;
    let follow = f
        .open_items(&a)
        .await
        .into_iter()
        .find(|i| i.category == "deadline")
        .unwrap();
    assert_eq!(follow.category, "deadline");
    assert!(follow.can_mute && !follow.essential);
    assert!(follow.due_text.starts_with("Vence"), "{}", follow.due_text);
    let actx = f.ictx(&a).await;
    let (x, y) = tokio::join!(
        f.ix(&a, mute(actx.clone(), &follow.id, follow.version)),
        f.ix(&a, mute(actx.clone(), &follow.id, follow.version))
    );
    let codes: Vec<String> = [x, y]
        .into_iter()
        .map(|o| {
            o.map(|_| "ok".to_owned())
                .unwrap_or_else(|e| e.code().to_owned())
        })
        .collect();
    assert!(codes.contains(&"ok".to_owned()), "{codes:?}");
    assert!(codes.contains(&"version_conflict".to_owned()), "{codes:?}");
    assert!(
        f.open_items(&a)
            .await
            .iter()
            .any(|i| i.id == follow.id && i.muted)
    );
    // Preferência: avisos não essenciais de prazo ficam só na caixa; aprovação continua.
    let state = f.inbox(&a).await;
    let pref = state
        .preferences
        .iter()
        .find(|p| p.category == "deadline")
        .unwrap();
    f.ix(
        &a,
        InboxCommand::SetPreference {
            context: actx.clone(),
            category: "deadline".into(),
            quiet: true,
            expected_version: pref.version,
        },
    )
    .await
    .unwrap();
    refused_ix(
        f.ix(
            &a,
            InboxCommand::SetPreference {
                context: actx.clone(),
                category: "deadline".into(),
                quiet: false,
                expected_version: pref.version,
            },
        )
        .await,
        "version_conflict",
    );
    let before = f
        .icount("SELECT count(*) FROM canteiro.outbox WHERE kind='inbox_notice'")
        .await;
    let other = f.person("pend-cmd-outra", true).await;
    f.invite(&a, &other, OrganizationRole::Member).await;
    assert_eq!(
        f.icount("SELECT count(*) FROM canteiro.outbox WHERE kind='inbox_notice'")
            .await,
        before
    );
    assert_eq!(
        f.open_items(&a)
            .await
            .iter()
            .filter(|i| i.category == "deadline")
            .count(),
        2
    );
    // Aceite: o acompanhamento é resolvido e quem convidou recebe um aviso informativo,
    // que pode ser marcado como lido.
    let token = f.invite(&a, &invited, OrganizationRole::Member).await;
    f.execute(&invited, OrganizationCommand::AcceptInvitation { token })
        .await
        .unwrap();
    let items = f.open_items(&a).await;
    let notice = items
        .iter()
        .find(|i| i.category == "notice" && i.context.contains(&invited.email))
        .unwrap();
    assert_eq!(notice.title, "Convite aceito");
    assert!(notice.can_dismiss && !notice.can_forward);
    f.ix(
        &a,
        InboxCommand::Dismiss {
            context: actx,
            item_id: notice.id.clone(),
            item_version: notice.version,
        },
    )
    .await
    .unwrap();
    assert!(f.open_items(&a).await.iter().all(|i| i.id != notice.id));
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn inbox_reminders_follow_the_deadline_once_a_day_and_close_with_the_record() {
    let f = Fixture::new(6).await;
    let (_, g, t, _, v, work, _, _) = f.inbox_company("pend-prazo").await;
    let today = f.tc_state(&g, Some(&work), None, None).await.unwrap().today;
    let created = f
        .record(
            &g,
            &work,
            RecordKind::License,
            "LIC-2026-7781",
            "",
            &[Activity::Execution],
            &shift(&today, -30),
            &shift(&today, 1),
            "",
        )
        .await
        .unwrap();
    let record = created.subject.unwrap();
    // Prazo de renovação para quem gere obrigações técnicas, não para quem só consulta.
    assert_eq!(f.open_items(&g).await.len(), 1);
    assert_eq!(f.open_items(&t).await.len(), 1);
    assert!(f.open_items(&v).await.is_empty());
    let item = f.open_items(&g).await.remove(0);
    assert_eq!(item.group, "Próximos 7 dias");
    assert!(
        item.due_text.starts_with("Vence amanhã"),
        "{}",
        item.due_text
    );
    assert!(item.title.contains("LIC-2026-7781"));
    // Hoje já houve o aviso de criação: a varredura não manda outro no mesmo dia.
    assert_eq!(f.sweep().await.reminders, 0);
    // Simula o aviso de criação dois dias atrás (só a data muda, pelo administrador).
    sqlx::raw_sql("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.outbox SET created_at = created_at - interval '2 days' WHERE kind='inbox_notice'; COMMIT;")
        .execute(&f.admin)
        .await
        .unwrap();
    let first = f.sweep().await;
    assert_eq!(first.reminders, 2, "{first:?}");
    // Repetir a varredura no mesmo dia não grava de novo (critério 1).
    let (x, y) = tokio::join!(f.sweep(), f.sweep());
    assert_eq!(x.reminders + y.reminders, 0);
    assert_eq!(
        f.icount("SELECT count(*) FROM canteiro.outbox WHERE kind='inbox_notice' AND payload->>'stage'='due_1'").await,
        2
    );
    // Encerrar o registro resolve o acompanhamento.
    let version = f
        .tc_detail(&g, &work, None, None)
        .await
        .records
        .into_iter()
        .find(|x| x.id == record)
        .unwrap()
        .version;
    f.tc(
        &g,
        TechnicalCommand::EndRecord {
            context: f.tcctx(&g).await,
            scope_id: work.clone(),
            record_id: record.clone(),
            expected_version: version,
            ended_on: today.clone(),
            reason: "Licença substituída por outra emitida".into(),
        },
    )
    .await
    .unwrap();
    assert!(f.open_items(&g).await.is_empty());
    assert!(f.open_items(&t).await.is_empty());
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn inbox_decider_linked_to_the_requester_by_delegation_is_left_out() {
    let f = Fixture::new(6).await;
    let (a, g, t, _, _, work, _, gg) = f.inbox_company("pend-deleg").await;
    let d = f.person("pend-deleg-delegada", true).await;
    let company = f.ictx(&a).await.organization_id;
    f.join_access_company(&a, &d, &company).await;
    // d tem o próprio vínculo de aprovar exceção e recebeu de g, por delegação, Gerir
    // obrigações técnicas: fica ligada a quem pede e não recebe a cobrança.
    f.grant_tc(
        &a,
        &d,
        &work,
        Role::Approver,
        vec![Action::View, Action::ApproveTechnicalException],
    )
    .await;
    f.access_command(
        &g,
        AccessCommand::Delegate {
            context: f.current_scope(&g).await,
            source_grant_id: gg.id.clone(),
            source_version: gg.version,
            user_email: d.email.clone(),
            actions: vec![Action::View, Action::ManageTechnical],
            max_amount: gg.max_amount,
            valid_from: gg.valid_from.clone(),
            valid_until: gg
                .valid_until
                .clone()
                .unwrap_or_else(|| "2099-01-01T00:00:00Z".into()),
            substitution: true,
            reason: "Cobertura fictícia durante as férias do gestor".into(),
        },
    )
    .await
    .unwrap();
    f.request(&g, &work).await;
    let approvals = |items: Vec<InboxItemView>| {
        items
            .into_iter()
            .filter(|i| i.category == "approval")
            .count()
    };
    assert_eq!(approvals(f.open_items(&t).await), 1);
    assert_eq!(approvals(f.open_items(&d).await), 0);
    // Nem por encaminhamento: d não aparece entre as pessoas oferecidas.
    let item = f
        .open_items(&t)
        .await
        .into_iter()
        .find(|i| i.category == "approval")
        .unwrap();
    assert!(
        item.forward_candidates
            .iter()
            .all(|c| c.value != d.id.to_string())
    );
    let ctx = f.ictx(&t).await;
    refused_ix(
        f.ix(
            &t,
            InboxCommand::Forward {
                context: ctx,
                item_id: item.id.clone(),
                item_version: item.version,
                to_user_id: d.id.to_string(),
                note: String::new(),
            },
        )
        .await,
        "forward_not_eligible",
    );
    f.close().await;
}
