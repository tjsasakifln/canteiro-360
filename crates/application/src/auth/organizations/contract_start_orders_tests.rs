//! Issue 27: autorização de início e ordem de serviço com papéis reais e banco isolado.
//! Cobre os critérios de aceite (sem documento ou responsável válido não inicia; início D
//! com prazo de 10 dias termina em D+10; reenvio não inicia duas vezes nem duplica prazo;
//! aprovação do orçamento ou formalização sozinha não inicia; execução fora da vigência é
//! bloqueada e um mês civil não vira 30 dias), além de segregação (quem prepara não
//! autoriza; gestor não autoriza), segundo fator, alçada, versão antiga, chave repetida com
//! outro conteúdo, concorrência, empresa errada, pessoa sem vínculo, exigência técnica,
//! caixa de pendências, histórico e instrução direta pelo papel de execução contra cada
//! guarda do banco.
use super::*;
use canteiro_domain::contract::{TermUnit, execution_term};

impl Fixture {
    async fn so_prepare(
        &self,
        p: &Person,
        c: &str,
        issued: &str,
        start: &str,
        doc: &str,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, c).await.version;
        self.ct_x(
            p,
            ContractCommand::PrepareStartOrder {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: v,
                issued_on: issued.into(),
                start_date: start.into(),
                document_id: doc.into(),
            },
        )
        .await
    }
    /// Comando de autorização da ordem em preparação, lida por `reader`.
    async fn so_authorize_cmd(&self, p: &Person, reader: &Person, c: &str) -> ContractCommand {
        let det = self.ct_detail(reader, c).await;
        let o = so_draft(&det);
        ContractCommand::AuthorizeStartOrder {
            context: self.ct_ctx(p).await,
            contract_id: c.into(),
            expected_version: det.version,
            order_id: o.id,
            order_version: o.version,
        }
    }
    async fn so_authorize(&self, p: &Person, c: &str) -> Result<ContractResponse, AuthError> {
        let cmd = self.so_authorize_cmd(p, p, c).await;
        self.ct_x(p, cmd).await
    }
    async fn so_discard(
        &self,
        p: &Person,
        c: &str,
        reason: &str,
    ) -> Result<ContractResponse, AuthError> {
        let det = self.ct_detail(p, c).await;
        let o = so_draft(&det);
        self.ct_x(
            p,
            ContractCommand::DiscardStartOrder {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: det.version,
                order_id: o.id,
                order_version: o.version,
                reason: reason.into(),
            },
        )
        .await
    }
    /// Pessoa com Formalizar contrato (e Consultar) neste contrato, com segundo fator.
    async fn so_authorizer(&self, d: &Desk2, tag: &str) -> Person {
        let s = &d.b.d.s;
        let p = self.person(tag, true).await;
        self.join_access_company(&s.admin, &p, &s.company).await;
        self.grant_on(
            s,
            &s.contract,
            &p,
            Role::Approver,
            vec![Action::FormalizeContract],
            "100000",
        )
        .await;
        p
    }
    /// Contrato formalizado com o cronograma zero aprovado, pronto para a ordem.
    async fn so_ready(&self, d: &Desk2, apr: &Person, cover: CoverInput) -> String {
        let c = Box::pin(draft(self, d)).await;
        self.ct_save(&d.mgr, &c, cover).await.unwrap();
        self.ct_justify(&d.mgr, &c).await;
        self.ct_simple(&d.mgr, &c, submit).await.unwrap();
        self.ct_simple(&d.formal, &c, formalize).await.unwrap();
        self.sc_open(&d.mgr, &c, "", "", "", "", "").await.unwrap();
        self.sc_group(&d.mgr, &c, 0, vec![], true).await.unwrap();
        self.sc_approve(apr, &c, 0).await.unwrap();
        c
    }
    async fn so_count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Mudança de estado montada direto, sem gatilhos, para simular o que outra etapa faria.
    async fn so_replica(&self, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "BEGIN; SET LOCAL session_replication_role = replica; {sql}; COMMIT;"
        )))
        .execute(&self.admin)
        .await
        .unwrap();
    }
}

fn so_draft(d: &ContractDetail) -> StartOrderItemView {
    d.start_order
        .orders
        .iter()
        .find(|o| o.state == "draft")
        .cloned()
        .unwrap_or_else(|| panic!("ordem em preparação ausente: {:?}", d.start_order))
}

fn end_of(start: &str, quantity: u32, unit: TermUnit) -> (String, u32) {
    let t = execution_term(CivilDate::from_str(start).unwrap(), quantity, unit).unwrap();
    (t.end.to_string(), t.days)
}

#[track_caller]
fn code_and<T: std::fmt::Debug>(r: Result<T, AuthError>, code: &str, part: &str) {
    let e = r.expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), code, "{}", e.message());
    assert!(e.message().contains(part), "{part}: {}", e.message());
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn start_order_prepares_authorizes_once_and_keeps_the_validity() {
    Box::pin(start_order_prepares_authorizes_once_and_keeps_the_validity_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn start_order_prepares_authorizes_once_and_keeps_the_validity_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("so1")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let apr = f.sc_approver(&d, "so1-aprova", true).await;

    // Critério 4: orçamento aprovado e contrato formalizado não iniciam a execução.
    let c = Box::pin(draft(&f, &d)).await;
    let cover = f.ready_cover(&d, "532.00").await;
    f.ct_save(&d.mgr, &c, cover).await.unwrap();
    f.ct_justify(&d.mgr, &c).await;
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_status, "not_started");
    assert!(det.events.is_empty());
    assert!(det.start_order.available && !det.start_order.can_prepare);
    assert!(
        det.start_order
            .prepare_blocker
            .contains("cronograma contratual aprovado"),
        "{}",
        det.start_order.prepare_blocker
    );
    assert!(
        det.start_order.note.contains("formalizar não inicia"),
        "{}",
        det.start_order.note
    );
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), "").await,
        "contract_start_schedule",
        "cronograma contratual aprovado",
    );
    f.sc_open(&d.mgr, &c, "", "", "", "", "").await.unwrap();
    f.sc_group(&d.mgr, &c, 0, vec![], true).await.unwrap();
    f.sc_approve(&apr, &c, 0).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_status, "not_started");
    // Sem documento próprio assinado, a preparação fica bloqueada com a saída real.
    assert!(!det.start_order.can_prepare);
    assert!(
        det.start_order
            .prepare_blocker
            .contains("Envie em Documentos"),
        "{}",
        det.start_order.prepare_blocker
    );

    // Critério 1: sem documento exigido não há ordem (instrumento, não assinado, nenhum).
    let unsigned = f
        .signed_document(s, "Ordem de início fictícia sem assinatura", false)
        .await;
    for doc in ["", d.doc.as_str(), unsigned.as_str()] {
        code_and(
            f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), doc).await,
            "contract_start_document",
            "documento próprio",
        );
    }
    let doc = f.signed_document(s, "Ordem de início fictícia", true).await;
    // Só gestor ativo prepara.
    for p in [&d.reader, &d.formal, &apr] {
        error(
            f.so_prepare(p, &c, &day(-25), &day(-20), &doc).await,
            "contract_manage_denied",
        );
    }
    // Datas na ordem estável: emissão futura, início antes da emissão, fora da vigência,
    // fora do cronograma aprovado.
    code_and(
        f.so_prepare(&d.mgr, &c, &day(1), &day(1), &doc).await,
        "contract_start_dates",
        "emissão",
    );
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-25), &day(-26), &doc).await,
        "contract_start_dates",
        "anterior à emissão",
    );
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-35), &day(-31), &doc).await,
        "contract_start_validity",
        "não altera a vigência",
    );
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-25), &day(-21), &doc).await,
        "contract_start_schedule_range",
        "início do cronograma",
    );
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-25), &day(-19), &doc).await,
        "contract_start_schedule_range",
        "reprogramação do cronograma",
    );
    // Banco: instrução direta do gestor com execução fora do cronograma e de quem não gere.
    let insert = |by: &Person, start: &str, document: &str| {
        format!(
            "INSERT INTO canteiro.contract_start_orders(tenant_id,id,contract_id,number,state,issued_on,start_date,document_id,document_version_id,document_sha256,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}',1,'draft','{0}','{start}',d.id,d.current_version_id,v.sha256,'{1}','{1}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{document}'",
            day(-25),
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert(&d.mgr, &day(-19), &doc))
            .await,
        "dentro do cronograma aprovado",
    );
    refused_with(
        f.ct_statement(&t, &d.formal, &insert(&d.formal, &day(-20), &doc))
            .await,
        "Só gestor ativo",
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert(&d.mgr, &day(-20), &d.doc))
            .await,
        "documento próprio",
    );

    // Preparação: prazo, término, escopo, partes e valor vêm do contrato.
    let r = f
        .so_prepare(&d.mgr, &c, &day(-25), &day(-20), &doc)
        .await
        .unwrap();
    let (end, days) = end_of(&day(-20), 12, TermUnit::Months);
    assert!(r.message.contains(&br(&end)), "{}", r.message);
    assert!(r.message.contains("continua A iniciar"), "{}", r.message);
    // Critério 5 (parte): 12 meses civis não viram 360 dias.
    assert!(days == 365 || days == 366, "{days}");
    let det = f.ct_detail(&apr, &c).await;
    let o = so_draft(&det);
    assert_eq!(o.number, 1);
    assert_eq!(o.start, br(&day(-20)));
    assert_eq!(o.end, br(&end));
    assert!(o.term.starts_with("12 meses"), "{}", o.term);
    assert!(o.term.contains(&format!("{days} dias")), "{}", o.term);
    assert!(o.scope.contains("Cronograma zero"), "{}", o.scope);
    assert_eq!(o.value, "R$ 532,00");
    assert!(
        o.parties
            .iter()
            .any(|p| p == "Contratante: Cliente Fictício Alfa"),
        "{:?}",
        o.parties
    );
    assert!(o.validity.contains("sem alteração"), "{}", o.validity);
    assert_eq!(det.execution_status, "not_started");
    let stored_end = f
        .sc_text(&format!(
            "SELECT end_date::text FROM canteiro.contract_start_orders WHERE contract_id='{c}'"
        ))
        .await;
    assert_eq!(stored_end, end, "o banco calcula o mesmo término");
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), &doc).await,
        "contract_start_open",
        "Já há uma ordem",
    );
    // Caixa de pendências: quem formaliza (sem preparar nem gerir) recebe o item; gestores não.
    let items = |who: &Person| {
        format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_start_order' AND category='approval' AND status='open' AND recipient_id='{}'",
            who.id
        )
    };
    assert_eq!(f.so_count(&items(&d.formal)).await, 1);
    assert_eq!(f.so_count(&items(&d.mgr)).await, 0);
    assert_eq!(f.so_count(&items(&d.mgr2)).await, 0);

    Box::pin(so1_authorize(&f, &d, &c, &doc)).await;
    f.close().await;
}

#[allow(clippy::too_many_lines)]
async fn so1_authorize(f: &Fixture, d: &Desk2, c: &str, doc: &str) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    // Segregação e vínculo: quem prepara ou gere não autoriza; sem Formalizar, sem 2FA ou
    // sem alçada também não.
    code_and(
        f.so_authorize(&d.mgr, c).await,
        "contract_start_denied",
        "Formalizar contrato",
    );
    // Quem gere o contrato, mesmo com Formalizar contrato e alçada, não autoriza.
    f.grant_on(
        s,
        &s.contract,
        &d.mgr2,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    code_and(
        f.so_authorize(&d.mgr2, c).await,
        "contract_start_conflict",
        "Quem gere ou geriu o contrato",
    );
    code_and(
        f.so_authorize(&d.reader, c).await,
        "contract_start_denied",
        "Formalizar contrato",
    );
    let cmd = f.so_authorize_cmd(&d.nomfa, &d.formal, c).await;
    error(f.ct_x(&d.nomfa, cmd).await, "mfa_required");
    code_and(f.so_authorize(&d.low, c).await, "contract_limit", "alçada");
    let det = f.ct_detail(&d.mgr, c).await;
    let o = so_draft(&det);
    assert!(!o.can_authorize);
    assert!(
        o.authorize_blocker.contains("Você preparou"),
        "{}",
        o.authorize_blocker
    );

    // Critério 1: responsável técnico. Exigência de ART do início sem registro bloqueia.
    let obligation = Uuid::new_v4();
    f.so_replica(&format!(
        "INSERT INTO canteiro.technical_obligations(tenant_id,id,scope_id,requirement,activity,gate,origin,source_location,ruleset_version,created_by,updated_by) VALUES('{t}','{obligation}','{}','art','execution','execution_start','internal_policy','Política interna fictícia','RT-BR-2026.12','{1}','{1}')",
        s.contract, s.admin.id
    ))
    .await;
    let det = f.ct_detail(&d.formal, c).await;
    let o = so_draft(&det);
    assert!(!o.can_authorize);
    assert!(
        o.pending.iter().any(|p| p.contains("Obrigações técnicas")),
        "{:?}",
        o.pending
    );
    code_and(
        f.so_authorize(&d.formal, c).await,
        "contract_start_technical",
        "exigência técnica pendente",
    );
    // O banco repete: com a conferência da aplicação contornada pelo próprio papel de
    // execução, a guarda recusa a exigência técnica.
    let grant = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{}' AND 'formalize_contract'=ANY(actions)",
            d.formal.id, s.contract
        ))
        .await;
    let direct = |by: &Person, g: &str| {
        format!(
            "UPDATE canteiro.contract_start_orders SET state='authorized', authorized_by='{0}', authorization_grant_id='{g}', authorization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{g}'), version=version+1, updated_by='{0}' WHERE contract_id='{c}' AND state='draft'",
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &d.formal, &direct(&d.formal, &grant))
            .await,
        "exigência técnica",
    );
    f.so_replica(&format!(
        "UPDATE canteiro.technical_obligations SET active=false, retire_reason='Retirada fictícia do teste' WHERE id='{obligation}'"
    ))
    .await;

    // Critério 1: sem gestor ativo não inicia.
    f.so_replica(&format!(
        "UPDATE canteiro.contract_managers SET inactivated_at=clock_timestamp(), inactivated_by=user_id, reason='Saída fictícia' WHERE contract_id='{c}' AND inactivated_at IS NULL"
    ))
    .await;
    code_and(
        f.so_authorize(&d.formal, c).await,
        "contract_start_manager",
        "sem gestor ativo",
    );
    refused_with(
        f.ct_statement(&t, &d.formal, &direct(&d.formal, &grant))
            .await,
        "gestor ativo",
    );
    f.so_replica(&format!(
        "UPDATE canteiro.contract_managers SET inactivated_at=NULL, inactivated_by=NULL, reason=NULL WHERE contract_id='{c}'"
    ))
    .await;
    // Pelo banco, quem preparou ou gere não autoriza nem com vínculo próprio de formalizar.
    refused_with(
        f.ct_statement(&t, &d.mgr, &direct(&d.mgr, &grant)).await,
        "Autorizar o início exige Formalizar contrato",
    );
    // Quem gere o contrato, com Formalizar contrato e alçada próprios, também não.
    let grant2 = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{}' AND 'formalize_contract'=ANY(actions)",
            d.mgr2.id, s.contract
        ))
        .await;
    refused_with(
        f.ct_statement(&t, &d.mgr2, &direct(&d.mgr2, &grant2)).await,
        "não autorizam o início",
    );

    // Critério 4: a passagem manual para Em andamento continua recusada antes da ordem.
    let v = f.ct_detail(&d.mgr, c).await.version;
    let e = f
        .ct_x(
            &d.mgr,
            ContractCommand::RecordStatus {
                context: f.ct_ctx(&d.mgr).await,
                contract_id: c.into(),
                expected_version: v,
                target: "in_progress".into(),
                effective_on: day(0),
                justification: "Tentativa fictícia de início manual".into(),
            },
        )
        .await
        .unwrap_err();
    assert!(
        e.message().contains("ordem de início autorizada"),
        "{}",
        e.message()
    );
    // Versão antiga da ordem.
    let mut stale = f.so_authorize_cmd(&d.formal, &d.formal, c).await;
    if let ContractCommand::AuthorizeStartOrder { order_version, .. } = &mut stale {
        *order_version += 1;
    }
    error(f.ct_x(&d.formal, stale).await, "version_conflict");

    // Critério 3: autoriza uma vez; reenvio com a mesma chave devolve o resultado gravado,
    // a mesma chave com outro conteúdo é recusada e uma chave nova não inicia de novo.
    let good = f.so_authorize_cmd(&d.formal, &d.formal, c).await;
    let before = f.ct_detail(&d.mgr, c).await.version;
    let key = Uuid::new_v4();
    let r = f.ct_keyed(&d.formal, good.clone(), key).await.unwrap();
    assert!(r.message.contains("Em andamento"), "{}", r.message);
    assert!(
        r.message.contains("A vigência do contrato não mudou"),
        "{}",
        r.message
    );
    let det = f.ct_detail(&d.mgr, c).await;
    assert_eq!(det.execution_status, "in_progress");
    assert_eq!(det.version, before + 1);
    assert_eq!(det.events.len(), 1);
    assert_eq!(det.events[0].effective_on, br(&day(-20)));
    assert!(det.events[0].justification.contains("Ordem de início nº 1"));
    // O início não se corrige por evento: sem opção na tela, recusado na aplicação e no banco.
    assert!(!det.events[0].correctable);
    assert_eq!(
        det.events[0].author,
        "Quem formaliza o contrato, pela ordem de início"
    );
    code_and(
        f.ct_x(
            &d.mgr,
            ContractCommand::CorrectStatus {
                context: f.ct_ctx(&d.mgr).await,
                contract_id: c.into(),
                expected_version: det.version,
                event_id: det.events[0].id.clone(),
                effective_on: day(-19),
                justification: "Correção fictícia da data de início".into(),
            },
        )
        .await,
        "contract_start_event",
        "não se corrige por evento",
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_status_events(tenant_id,id,contract_id,sequence,kind,from_state,to_state,effective_on,justification,corrects_id,actor_id) VALUES('{t}',gen_random_uuid(),'{c}',2,'correction','not_started','in_progress','{}','Correção fictícia direta do início','{}','{}')",
                day(-19),
                det.events[0].id,
                d.mgr.id
            ),
        )
        .await,
        "não se corrige por evento",
    );
    assert!(
        f.ct_keyed(&d.formal, good.clone(), key)
            .await
            .unwrap()
            .replayed
    );
    let mut other = good.clone();
    if let ContractCommand::AuthorizeStartOrder { order_version, .. } = &mut other {
        *order_version += 7;
    }
    error(
        f.ct_keyed(&d.formal, other, key).await,
        "operation_key_reused",
    );
    error(f.ct_x(&d.formal, good).await, "version_conflict");
    let det = f.ct_detail(&d.formal, c).await;
    let o = det.start_order.orders[0].clone();
    assert_eq!(o.state, "authorized");
    error(
        f.ct_x(
            &d.formal,
            ContractCommand::AuthorizeStartOrder {
                context: f.ct_ctx(&d.formal).await,
                contract_id: c.into(),
                expected_version: det.version,
                order_id: o.id.clone(),
                order_version: o.version,
            },
        )
        .await,
        "contract_start_missing",
    );
    let once = format!(
        "SELECT count(*) FROM canteiro.contract_status_events WHERE contract_id='{c}' AND to_state='in_progress'"
    );
    assert_eq!(f.so_count(&once).await, 1);
    // O prazo não foi duplicado: uma ordem autorizada, com o mesmo término.
    assert_eq!(
        f.so_count(&format!(
            "SELECT count(*) FROM canteiro.contract_start_orders WHERE contract_id='{c}' AND state='authorized'"
        ))
        .await,
        1
    );
    code_and(
        f.so_prepare(&d.mgr, c, &day(-25), &day(-20), doc).await,
        "contract_start_once",
        "única vez",
    );
    // Ordem autorizada é definitiva, pelo banco.
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "UPDATE canteiro.contract_start_orders SET state='discarded', discarded_by='{0}', discard_reason='Descarte fictício direto', version=version+1, updated_by='{0}' WHERE contract_id='{c}'",
                d.mgr.id
            ),
        )
        .await,
        "definitiva",
    );
    refused_with(
        f.sc_owner(
            &t,
            &d.mgr,
            &format!("DELETE FROM canteiro.contract_start_orders WHERE contract_id='{c}'"),
        )
        .await,
        "não é apagada",
    );
    // Depois do início, o evento manual para Em andamento não repete a situação.
    let v = f.ct_detail(&d.mgr, c).await.version;
    let e = f
        .ct_x(
            &d.mgr,
            ContractCommand::RecordStatus {
                context: f.ct_ctx(&d.mgr).await,
                contract_id: c.into(),
                expected_version: v,
                target: "in_progress".into(),
                effective_on: day(0),
                justification: "Tentativa fictícia de início manual".into(),
            },
        )
        .await
        .unwrap_err();
    assert!(
        e.message().contains("A situação já é esta"),
        "{}",
        e.message()
    );
    // Caixa: o item de autorização fecha e os gestores recebem o aviso.
    let open = format!(
        "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_start_order' AND category='approval' AND status='open' AND recipient_id='{}'",
        d.formal.id
    );
    assert_eq!(f.so_count(&open).await, 0);
    assert_eq!(
        f.so_count(&format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_start_order' AND category='notice' AND recipient_id='{}'",
            d.mgr.id
        ))
        .await,
        1
    );
    // Histórico com rótulo, função e máscara do texto livre.
    let h = trail(f, &d.mgr).await;
    assert!(h.contains("Ordem de início preparada"), "{h}");
    assert!(h.contains("Início da execução autorizado"), "{h}");
    assert!(h.contains("Quem formaliza o contrato"), "{h}");
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn start_order_days_validity_discard_company_and_concurrency() {
    Box::pin(start_order_days_validity_discard_company_and_concurrency_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn start_order_days_validity_discard_company_and_concurrency_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("so2")).await;
    let other = Box::pin(f.contract_desk("so3")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let apr = f.sc_approver(&d, "so2-aprova", true).await;
    let second = f.so_authorizer(&d, "so2-formaliza2").await;

    // Critério 2: início D com prazo de 10 dias termina em D+10. A vigência termina no
    // mesmo dia do término planejado.
    let mut cover = f.ready_cover(&d, "532.00").await;
    cover.term_quantity = "10".into();
    cover.term_unit = "days".into();
    cover.valid_to = day(-10);
    let c = Box::pin(f.so_ready(&d, &apr, cover)).await;
    let doc = f
        .signed_document(s, "Ordem de serviço fictícia", true)
        .await;
    // Critério 5: execução que passaria do fim da vigência é bloqueada (aplicação e banco).
    code_and(
        f.so_prepare(&d.mgr, &c, &day(-25), &day(-19), &doc).await,
        "contract_start_validity",
        "não altera a vigência",
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_start_orders(tenant_id,id,contract_id,number,state,issued_on,start_date,document_id,document_version_id,document_sha256,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}',1,'draft','{0}','{1}',d.id,d.current_version_id,v.sha256,'{2}','{2}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{doc}'",
                day(-25),
                day(-19),
                d.mgr.id
            ),
        )
        .await,
        "inteira na vigência",
    );
    let r = f
        .so_prepare(&d.mgr, &c, &day(-22), &day(-20), &doc)
        .await
        .unwrap();
    assert!(r.message.contains(&br(&day(-10))), "{}", r.message);
    let o = so_draft(&f.ct_detail(&d.mgr, &c).await);
    assert_eq!(o.end, br(&day(-10)));
    assert!(o.term.starts_with("10 dias corridos"), "{}", o.term);
    assert!(
        o.term.contains("(10 dias corridos até o término)"),
        "{}",
        o.term
    );

    // Empresa errada: quem gere outro contrato, na própria empresa, não alcança este.
    let foreign = ContractCommand::AuthorizeStartOrder {
        context: f.ct_ctx(&other.formal).await,
        contract_id: c.clone(),
        expected_version: f.ct_detail(&d.mgr, &c).await.version,
        order_id: o.id.clone(),
        order_version: o.version,
    };
    error(f.ct_x(&other.formal, foreign).await, "contract_unavailable");
    // Contexto de outra empresa com o id deste contrato: a seleção não confere.
    let mixed = f.so_authorize_cmd(&d.formal, &d.formal, &c).await;
    error(f.ct_x(&other.formal, mixed).await, "context_changed");

    // Descarte: motivo com o limite do banco; o texto livre fica oculto a quem não registrou.
    error(f.so_discard(&d.mgr, &c, "curto").await, "invalid_input");
    error(
        f.so_discard(&d.formal, &c, "Motivo fictício de descarte")
            .await,
        "contract_manage_denied",
    );
    let r = f
        .so_discard(&d.mgr, &c, "Documento fictício com data errada de início")
        .await
        .unwrap();
    assert!(r.message.contains("Nada foi apagado"), "{}", r.message);
    let det = f.ct_detail(&d.reader, &c).await;
    assert_eq!(det.start_order.orders[0].state, "discarded");
    assert_eq!(
        det.start_order.orders[0].discard_reason,
        crate::auth::organizations::contracts::REASON_HIDDEN
    );
    assert_eq!(det.execution_status, "not_started");
    assert_eq!(
        f.so_count(&format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_start_order' AND status='open' AND recipient_id='{}'",
            d.formal.id
        ))
        .await,
        0
    );
    // O documento da ordem descartada pode sustentar a nova ordem; o número avança.
    f.so_prepare(&d.mgr, &c, &day(-22), &day(-20), &doc)
        .await
        .unwrap();
    let o = so_draft(&f.ct_detail(&d.mgr, &c).await);
    assert_eq!(o.number, 2);

    // Concorrência: duas pessoas com Formalizar contrato autorizam ao mesmo tempo; só uma
    // vence, e a situação muda uma vez.
    let a = f.so_authorize_cmd(&d.formal, &d.formal, &c).await;
    let b = f.so_authorize_cmd(&second, &second, &c).await;
    let (ra, rb) = tokio::join!(f.ct_x(&d.formal, a), f.ct_x(&second, b));
    let ok = [ra.is_ok(), rb.is_ok()];
    assert_eq!(ok.iter().filter(|x| **x).count(), 1, "{ra:?} {rb:?}");
    let lost = if ra.is_ok() { rb } else { ra };
    let code = lost.unwrap_err().code().to_owned();
    assert!(
        code == "version_conflict" || code == "contract_start_missing",
        "{code}"
    );
    assert_eq!(
        f.so_count(&format!(
            "SELECT count(*) FROM canteiro.contract_status_events WHERE contract_id='{c}' AND to_state='in_progress'"
        ))
        .await,
        1
    );
    assert_eq!(
        f.ct_detail(&d.mgr, &c).await.execution_status,
        "in_progress"
    );
    f.close().await;
}
