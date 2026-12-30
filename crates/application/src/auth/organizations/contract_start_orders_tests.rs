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

// ---------------------------------------------------------------------------------------
// Correção da revisão 027: pendência administrativa (I1), delegação (I2), documento na
// autorização (I3), referência da exigência técnica (M1), documento e término da
// reprogramação depois do início (M2, M3), data do início contra os registros de situação
// (M4), auditoria (M5), versão antiga do cronograma, conferência sem vínculo e reenvio
// simultâneo com a mesma chave (M7).

impl Fixture {
    /// Registro de situação pelo gestor (pendência administrativa ou encerramento dela).
    async fn so_status(
        &self,
        p: &Person,
        c: &str,
        target: &str,
        on: &str,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, c).await.version;
        self.ct_x(
            p,
            ContractCommand::RecordStatus {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: v,
                target: target.into(),
                effective_on: on.into(),
                justification: "Aguardando documento fictício do cliente".into(),
            },
        )
        .await
    }
    /// Vínculo vigente mais recente da pessoa com o ato, na referência.
    async fn so_grant(&self, p: &Person, scope: &str, action: &str) -> String {
        self.sc_text(&format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{scope}' AND revoked_at IS NULL AND '{action}'=ANY(actions) ORDER BY created_at DESC LIMIT 1",
            p.id
        ))
        .await
    }
    /// `from` delega Formalizar contrato, do vínculo indicado, a `to`.
    async fn so_delegate(&self, from: &Person, grant: &str, to: &Person) {
        let source = self
            .access(from)
            .await
            .state
            .grants
            .into_iter()
            .find(|g| g.id == grant)
            .unwrap();
        self.access_command(
            from,
            AccessCommand::Delegate {
                context: self.current_scope(from).await,
                source_grant_id: source.id.clone(),
                source_version: source.version,
                user_email: to.email.clone(),
                actions: vec![Action::View, Action::FormalizeContract],
                max_amount: source.max_amount,
                valid_from: source.valid_from.clone(),
                valid_until: "2098-01-01T00:00:00Z".into(),
                substitution: false,
                reason: "Ausência temporária fictícia do titular".into(),
            },
        )
        .await
        .unwrap();
    }
}

/// Autorização direta pelo papel de execução, como a própria pessoa, com o vínculo dado.
fn so_direct(c: &str, by: &Person, grant: &str) -> String {
    format!(
        "UPDATE canteiro.contract_start_orders SET state='authorized', authorized_by='{0}', authorization_grant_id='{grant}', authorization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant}'), version=version+1, updated_by='{0}' WHERE contract_id='{c}' AND state='draft'",
        by.id
    )
}

/// Inserção direta de ordem pelo gestor, com o documento dado.
fn so_insert(t: &str, c: &str, by: &Person, issued: &str, start: &str, document: &str) -> String {
    format!(
        "INSERT INTO canteiro.contract_start_orders(tenant_id,id,contract_id,number,state,issued_on,start_date,document_id,document_version_id,document_sha256,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}',1,'draft','{issued}','{start}',d.id,d.current_version_id,v.sha256,'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{document}'",
        by.id
    )
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn start_order_review_pending_document_delegation_and_stale_schedule() {
    Box::pin(start_order_review_pending_document_delegation_and_stale_schedule_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn start_order_review_pending_document_delegation_and_stale_schedule_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("so4")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let apr = f.sc_approver(&d, "so4-aprova", true).await;
    let cover = f.ready_cover(&d, "532.00").await;
    let c = Box::pin(f.so_ready(&d, &apr, cover)).await;

    // I2: delegações nos dois sentidos, antes da preparação, para a caixa de pendências.
    // `peer` tem Formalizar contrato próprio e delegou ao gestor (delegante de gestor);
    // `deputy` recebeu Formalizar contrato de um gestor (delegado de gestor).
    let peer = f.so_authorizer(&d, "so4-delegante").await;
    let peer_grant = f.so_grant(&peer, &s.contract, "formalize_contract").await;
    f.so_delegate(&peer, &peer_grant, &d.mgr).await;
    f.grant_on(
        s,
        &s.contract,
        &d.mgr2,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    let mgr2_grant = f.so_grant(&d.mgr2, &s.contract, "formalize_contract").await;
    let deputy = f.person("so4-delegada", true).await;
    f.join_access_company(&s.admin, &deputy, &s.company).await;
    f.so_delegate(&d.mgr2, &mgr2_grant, &deputy).await;
    let deputy_grant = f.so_grant(&deputy, &s.contract, "formalize_contract").await;

    let doc1 = f
        .signed_document(s, "Ordem de início fictícia um", true)
        .await;
    let doc2 = f
        .signed_document(s, "Ordem de início fictícia dois", true)
        .await;
    f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), &doc1)
        .await
        .unwrap();
    let oid = so_draft(&f.ct_detail(&d.mgr, &c).await).id;

    // M7: a conferência do banco não responde a quem não tem vínculo no contrato (a função
    // devolve uma linha só com nulos, sem nenhuma das três respostas).
    let nobody = f.person("so4-sem-vinculo", true).await;
    f.join_access_company(&s.admin, &nobody, &s.company).await;
    let checks = format!(
        "SELECT count(*) FROM canteiro.contract_start_checks('{t}','{oid}') WHERE technical_start IS NOT NULL OR technical_today IS NOT NULL OR document_signed IS NOT NULL"
    );
    assert_eq!(f.ct_seen(&t, &nobody, &checks).await, 0);
    assert_eq!(f.ct_seen(&t, &d.formal, &checks).await, 1);

    // I3: depois da preparação, nova versão do documento (sem assinatura) entra como
    // vigente: a ficha mostra a pendência e a autorização é recusada (aplicação e banco).
    let (v2, sha2) = (Uuid::new_v4(), "cd".repeat(32));
    f.so_replica(&format!(
        "INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) VALUES('{t}','{v2}','{doc1}',2,'{}',decode('{sha2}','hex'),10,'image/png','ordem.png','Nova versão fictícia','objects/{t}/{sha2}','teste','{}',clock_timestamp()); UPDATE canteiro.documents SET current_version_id='{v2}', current_number=2 WHERE id='{doc1}'",
        Uuid::new_v4(),
        s.admin.id
    ))
    .await;
    let o = so_draft(&f.ct_detail(&d.formal, &c).await);
    assert!(!o.can_authorize);
    assert!(
        o.pending
            .iter()
            .any(|p| p.contains("deixou de estar assinado") && p.contains("preparar outra")),
        "{:?}",
        o.pending
    );
    code_and(
        f.so_authorize(&d.formal, &c).await,
        "contract_start_document",
        "deixou de estar assinado",
    );
    let formal_grant = f
        .so_grant(&d.formal, &s.contract, "formalize_contract")
        .await;
    refused_with(
        f.ct_statement(&t, &d.formal, &so_direct(&c, &d.formal, &formal_grant))
            .await,
        "deixou de estar assinado",
    );
    f.so_discard(
        &d.mgr,
        &c,
        "Documento fictício trocado depois da preparação",
    )
    .await
    .unwrap();

    // M7: versão antiga do cronograma. Ordem nº 2 preparada; depois, reprogramação com o
    // mesmo término é aprovada; a autorização é recusada (aplicação e banco).
    f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), &doc2)
        .await
        .unwrap();
    let start = CivilDate::from_str(&day(-20)).unwrap().as_naive_date();
    let from = start
        .checked_add_months(chrono::Months::new(1))
        .unwrap()
        .to_string();
    let end: String = f
        .sc_text(&format!(
            "SELECT execution_end::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await;
    // M2: enquanto a ordem nº 2 está viva, o documento dela não serve de instrumento de
    // prorrogação: fora da lista, recusado na aplicação e no banco.
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(!det.schedule.documents.iter().any(|x| x.id == doc2));
    let shorter = start
        .checked_add_months(chrono::Months::new(11))
        .unwrap()
        .to_string();
    code_and(
        f.sc_open(&d.mgr, &c, &shorter, &from, REASON, &doc2, MEMORY)
            .await,
        "invalid_input",
        "diferente do contrato original e da ordem de início",
    );
    let reprogram_with = |document: &str| {
        format!(
            "INSERT INTO canteiro.contract_schedules(tenant_id,id,contract_id,number,state,calendar_policy,start_date,end_date,effective_from,reason,memory,document_id,document_version_id,document_sha256,contract_code,contract_version,base_total,editors,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}',0,'draft','DIAS_FIXOS_SICOP','{start}','{shorter}','{from}','{REASON}','{MEMORY}',d.id,d.current_version_id,v.sha256,'-',1,0,ARRAY['{0}'::uuid],'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{document}'",
            d.mgr.id
        )
    };
    refused_with(
        f.ct_statement(&t, &d.mgr, &reprogram_with(&doc2)).await,
        "não pode ser o documento de uma ordem de início",
    );
    f.sc_open(&d.mgr, &c, &end, &from, REASON, "", "")
        .await
        .unwrap();
    f.sc_group(&d.mgr, &c, 1, vec![], true).await.unwrap();
    f.sc_approve(&apr, &c, 1).await.unwrap();
    let o = so_draft(&f.ct_detail(&d.formal, &c).await);
    assert!(
        o.pending
            .iter()
            .any(|p| p.contains("O cronograma aprovado mudou depois da preparação")),
        "{:?}",
        o.pending
    );
    code_and(
        f.so_authorize(&d.formal, &c).await,
        "contract_start_changed",
        "O cronograma aprovado mudou",
    );
    refused_with(
        f.ct_statement(&t, &d.formal, &so_direct(&c, &d.formal, &formal_grant))
            .await,
        "O cronograma aprovado mudou depois da preparação",
    );
    f.so_discard(
        &d.mgr,
        &c,
        "Cronograma fictício reprogramado depois da ordem",
    )
    .await
    .unwrap();

    Box::pin(so4_pending(&f, &d, &c, &doc2)).await;
    Box::pin(so4_delegation_and_start(
        &f,
        &d,
        &apr,
        &c,
        (&peer, &peer_grant),
        (&deputy, &deputy_grant),
    ))
    .await;
    f.close().await;
}

/// I1: pendência administrativa aberta a partir de A iniciar, com a ordem nº 3 preparada.
async fn so4_pending(f: &Fixture, d: &Desk2, c: &str, doc: &str) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    f.so_prepare(&d.mgr, c, &day(-25), &day(-20), doc)
        .await
        .unwrap();
    f.so_status(&d.mgr, c, "administrative_pending", &day(-20))
        .await
        .unwrap();
    let det = f.ct_detail(&d.formal, c).await;
    assert_eq!(det.execution_status, "administrative_pending");
    let o = so_draft(&det);
    assert!(!o.can_authorize);
    assert!(
        o.pending
            .iter()
            .any(|p| p.contains("pendência administrativa")
                && p.contains("Encerre a pendência na seção Situação da execução")
                && !p.contains("já começou")),
        "{:?}",
        o.pending
    );
    let det = f.ct_detail(&d.mgr, c).await;
    assert!(
        det.start_order
            .prepare_blocker
            .contains("pendência administrativa")
            && !det.start_order.prepare_blocker.contains("já começou"),
        "{}",
        det.start_order.prepare_blocker
    );
    let e = f.so_authorize(&d.formal, c).await.unwrap_err();
    assert_eq!(e.code(), "contract_start_pending", "{}", e.message());
    assert!(
        e.message().contains("Encerre a pendência")
            && e.message().contains("descarte esta ordem")
            && !e.message().contains("já começou"),
        "{}",
        e.message()
    );
    let formal_grant = f
        .so_grant(&d.formal, &s.contract, "formalize_contract")
        .await;
    refused_with(
        f.ct_statement(&t, &d.formal, &so_direct(c, &d.formal, &formal_grant))
            .await,
        "pendência administrativa: a execução não começa",
    );
    // Revisão 027-fix, m3: a saída anunciada, na ordem anunciada. Encerrada a pendência com
    // a ordem viva, a ficha diz que o contrato mudou e a autorização recusa com o código
    // próprio; descartada a ordem, outra é preparada (a pendência é aberta de novo abaixo
    // para conferir a preparação recusada enquanto ela está aberta).
    f.so_status(&d.mgr, c, "resume", &day(-20)).await.unwrap();
    let o = so_draft(&f.ct_detail(&d.formal, c).await);
    assert!(
        o.pending
            .iter()
            .any(|p| p.contains("O contrato mudou depois da preparação")),
        "{:?}",
        o.pending
    );
    code_and(
        f.so_authorize(&d.formal, c).await,
        "contract_start_changed",
        "descartar esta ordem e preparar outra",
    );
    f.so_discard(&d.mgr, c, "Contrato mudou com o encerramento fictício")
        .await
        .unwrap();
    let again = f
        .signed_document(s, "Ordem de início fictícia depois da pendência", true)
        .await;
    f.so_prepare(&d.mgr, c, &day(-25), &day(-20), &again)
        .await
        .unwrap();
    f.so_status(&d.mgr, c, "administrative_pending", &day(-20))
        .await
        .unwrap();
    // Descartada, outra ordem não é preparada enquanto a pendência estiver aberta.
    f.so_discard(&d.mgr, c, "Pendência fictícia aberta antes da autorização")
        .await
        .unwrap();
    let e = f
        .so_prepare(&d.mgr, c, &day(-25), &day(-20), doc)
        .await
        .unwrap_err();
    assert_eq!(e.code(), "contract_start_pending", "{}", e.message());
    assert!(
        e.message().contains("Encerre a pendência") && !e.message().contains("já começou"),
        "{}",
        e.message()
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &so_insert(&t, c, &d.mgr, &day(-25), &day(-20), doc),
        )
        .await,
        "pendência administrativa: a execução não começou",
    );
    // Encerrada de novo, o contrato volta a A iniciar para os passos seguintes.
    f.so_status(&d.mgr, c, "resume", &day(-20)).await.unwrap();
    assert_eq!(f.ct_detail(&d.mgr, c).await.execution_status, "not_started");
}

/// I2, M1, M3, M4, M5 e M7 (reenvio simultâneo) até o início da execução.
#[allow(clippy::too_many_lines)]
async fn so4_delegation_and_start(
    f: &Fixture,
    d: &Desk2,
    apr: &Person,
    c: &str,
    (peer, peer_grant): (&Person, &str),
    (deputy, deputy_grant): (&Person, &str),
) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    // M4: o início não antecede o último registro de situação (aplicação e banco). Os
    // registros da pendência têm a data do início (day(-20)), então o início day(-20)
    // passa; a recusa é provada com um registro posterior montado direto e desfeito.
    let doc = f
        .signed_document(s, "Ordem de início fictícia quatro", true)
        .await;
    let later = Uuid::new_v4();
    f.so_replica(&format!(
        "INSERT INTO canteiro.contract_status_events(tenant_id,id,contract_id,sequence,kind,from_state,to_state,effective_on,justification,corrects_id,actor_id) SELECT '{t}','{later}','{c}',(SELECT max(sequence)+1 FROM canteiro.contract_status_events WHERE contract_id='{c}'),'correction',e.from_state,e.to_state,'{}','Correção fictícia posterior',e.id,e.actor_id FROM canteiro.contract_status_events e WHERE e.contract_id='{c}' AND e.kind='normal' ORDER BY e.sequence DESC LIMIT 1",
        day(-18)
    ))
    .await;
    code_and(
        f.so_prepare(&d.mgr, c, &day(-25), &day(-20), &doc).await,
        "contract_start_after_events",
        &br(&day(-18)),
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &so_insert(&t, c, &d.mgr, &day(-25), &day(-20), &doc),
        )
        .await,
        "não antecede o último registro de situação",
    );
    f.so_replica(&format!(
        "DELETE FROM canteiro.contract_status_events WHERE id='{later}'"
    ))
    .await;
    f.so_prepare(&d.mgr, c, &day(-25), &day(-20), &doc)
        .await
        .unwrap();

    // I2: caixa de pendências sem o item para quem tem ligação por delegação.
    let items = |who: &Person| {
        format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_start_order' AND category='approval' AND status='open' AND recipient_id='{}'",
            who.id
        )
    };
    assert_eq!(f.so_count(&items(&d.formal)).await, 1);
    assert_eq!(f.so_count(&items(peer)).await, 0);
    assert_eq!(f.so_count(&items(deputy)).await, 0);
    // Delegante de gestor, com vínculo próprio: recusado na aplicação e no banco (só a
    // cláusula de delegação; o titular do vínculo não preparou nem gere o contrato).
    let o = so_draft(&f.ct_detail(peer, c).await);
    assert!(
        o.authorize_blocker.contains("ligação por delegação")
            && o.authorize_blocker.contains("gere ou geriu"),
        "{}",
        o.authorize_blocker
    );
    code_and(
        f.so_authorize(peer, c).await,
        "contract_start_conflict",
        "delegação",
    );
    refused_with(
        f.ct_statement(&t, peer, &so_direct(c, peer, peer_grant))
            .await,
        "não autorizam o início",
    );
    // Delegado de gestor: o vínculo responde pelo titular, que gere o contrato.
    code_and(
        f.so_authorize(deputy, c).await,
        "contract_start_conflict",
        "delegação",
    );
    refused_with(
        f.ct_statement(&t, deputy, &so_direct(c, deputy, deputy_grant))
            .await,
        "não autorizam o início",
    );
    // Revogada a delegação, a ligação continua impedindo (opção restritiva da decisão).
    let delegated = f.so_grant(&d.mgr, &s.contract, "formalize_contract").await;
    let g = f
        .access(&s.admin)
        .await
        .state
        .grants
        .into_iter()
        .find(|x| x.id == delegated)
        .unwrap_or_else(|| {
            panic!("a delegação devia aparecer ao administrador para revogar");
        });
    f.access_command(
        &s.admin,
        AccessCommand::RevokeGrant {
            context: f.current_scope(&s.admin).await,
            grant_id: g.id,
            grant_version: g.version,
        },
    )
    .await
    .unwrap();
    code_and(
        f.so_authorize(peer, c).await,
        "contract_start_conflict",
        "delegação",
    );
    refused_with(
        f.ct_statement(&t, peer, &so_direct(c, peer, peer_grant))
            .await,
        "não autorizam o início",
    );

    // M1: exigência no contrato e na obra do contrato, cada linha com a própria referência.
    let work_name = f
        .sc_text(&format!(
            "SELECT name FROM canteiro.access_scopes WHERE id='{}'",
            s.work
        ))
        .await;
    let code = f.ct_detail(&d.mgr, c).await.code;
    let (o1, o2) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, scope) in [(o1, s.contract.as_str()), (o2, s.work.as_str())] {
        f.so_replica(&format!(
            "INSERT INTO canteiro.technical_obligations(tenant_id,id,scope_id,requirement,activity,gate,origin,source_location,ruleset_version,created_by,updated_by) VALUES('{t}','{id}','{scope}','art','execution','execution_start','internal_policy','Política interna fictícia','RT-BR-2026.12','{0}','{0}')",
            s.admin.id
        ))
        .await;
    }
    let o = so_draft(&f.ct_detail(&d.formal, c).await);
    let lines: Vec<&String> = o
        .pending
        .iter()
        .filter(|p| p.contains("Obrigações técnicas"))
        .collect();
    assert!(
        lines
            .iter()
            .any(|p| p.contains(&format!("no contrato {code}"))),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|p| p.contains(&format!("na obra {work_name}"))),
        "{lines:?}"
    );
    f.so_replica(&format!(
        "UPDATE canteiro.technical_obligations SET active=false, retire_reason='Retirada fictícia do teste' WHERE id IN ('{o1}','{o2}')"
    ))
    .await;

    // M3 (preparação): reprogramação com término diferente aberta antes do início.
    let start = CivilDate::from_str(&day(-20)).unwrap().as_naive_date();
    let from = start
        .checked_add_months(chrono::Months::new(1))
        .unwrap()
        .to_string();
    let shorter = start
        .checked_add_months(chrono::Months::new(11))
        .unwrap()
        .to_string();
    let addendum = f
        .signed_document(s, "Termo aditivo de prazo fictício", true)
        .await;
    let r = f
        .sc_open(&d.mgr, c, &shorter, &from, REASON, &addendum, MEMORY)
        .await
        .unwrap();
    // Revisão 026-fix, m6: término menor deixa o grupo sem fechar, no singular.
    assert!(
        r.message.contains("Depois da cópia, o grupo ") && r.message.contains("não fecha 100%"),
        "{}",
        r.message
    );
    f.sc_group(&d.mgr, c, 2, vec![], true).await.unwrap();

    // M7: duas abas com a mesma chave autorizam ao mesmo tempo: uma executa, a outra
    // devolve a resposta registrada; a situação muda uma vez.
    let cmd = f.so_authorize_cmd(&d.formal, &d.formal, c).await;
    let key = Uuid::new_v4();
    let (x, y) = tokio::join!(
        f.ct_keyed(&d.formal, cmd.clone(), key),
        f.ct_keyed(&d.formal, cmd, key)
    );
    let (x, y) = (x.unwrap(), y.unwrap());
    assert_ne!(x.replayed, y.replayed);
    assert_eq!(
        f.so_count(&format!(
            "SELECT count(*) FROM canteiro.contract_status_events WHERE contract_id='{c}' AND to_state='in_progress'"
        ))
        .await,
        1
    );

    // M5: auditoria com número, datas, prazo, cronograma, documento e valor.
    for action in [
        "contract_start_order_prepared",
        "contract_start_order_authorized",
        "contract_start_order_discarded",
    ] {
        let missing = f
            .so_count(&format!(
                "SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{t}' AND action='{action}' AND NOT (after ?& ARRAY['numero_ordem_inicio','emissao','inicio_execucao','termino_execucao','prazo_execucao','cronograma','documento_ordem','valor_informado'])"
            ))
            .await;
        assert_eq!(missing, 0, "{action}");
    }

    // M3 (aprovação e abertura depois do início): o término vigente fica.
    let det = f.ct_detail(apr, c).await;
    let p2 = version_of(&det, 2);
    assert!(!p2.can_approve);
    assert!(
        p2.approve_blocker
            .contains("mantém o término da versão vigente"),
        "{}",
        p2.approve_blocker
    );
    code_and(
        f.sc_approve(apr, c, 2).await,
        "contract_schedule_started",
        "aditivo, que ainda não existe",
    );
    let apr_grant = f.so_grant(apr, &s.contract, "approve_change").await;
    refused_with(
        f.ct_statement(
            &t,
            apr,
            &format!(
                "UPDATE canteiro.contract_schedules SET state='approved', approved_by='{0}', approval_grant_id='{apr_grant}', approval_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{apr_grant}'), version=version+1, updated_by='{0}' WHERE id='{1}'",
                apr.id, p2.id
            ),
        )
        .await,
        "mantém o término da versão vigente",
    );
    f.sc_discard(
        &d.mgr,
        c,
        2,
        "Proposta fictícia com término menor descartada",
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, c).await;
    assert!(
        det.schedule.note.contains("mantém o término"),
        "{}",
        det.schedule.note
    );
    assert!(det.schedule.documents.is_empty());
    code_and(
        f.sc_open(&d.mgr, c, &shorter, &from, REASON, &addendum, MEMORY)
            .await,
        "contract_schedule_started",
        "repita o término vigente",
    );
}

// Correção das revisões 027-fix e 028: o prazo que não cabe mais na vigência depois do
// último registro de situação (I-1), a correção para data anterior (m1) e as mensagens da
// segregação (m2, também em `so4_delegation_and_start` e no teste do módulo).
impl Fixture {
    async fn so_correct(&self, p: &Person, c: &str, event: &str, on: &str) {
        let v = self.ct_detail(p, c).await.version;
        self.ct_x(
            p,
            ContractCommand::CorrectStatus {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: v,
                event_id: event.into(),
                effective_on: on.into(),
                justification: "Data do encerramento registrada errada no teste".into(),
            },
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn start_order_term_that_no_longer_fits_and_corrected_dates() {
    Box::pin(start_order_term_that_no_longer_fits_and_corrected_dates_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn start_order_term_that_no_longer_fits_and_corrected_dates_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("so6")).await;
    let s = &d.b.d.s;
    let t = s.company.clone();
    let apr = f.sc_approver(&d, "so6-aprova", true).await;
    // Vigência justa: início da ficha day(-20), 10 dias, vigência até day(-10).
    let mut cover = f.ready_cover(&d, "532.00").await;
    cover.term_quantity = "10".into();
    cover.term_unit = "days".into();
    cover.valid_to = day(-10);
    let c = Box::pin(f.so_ready(&d, &apr, cover)).await;
    let doc1 = f
        .signed_document(s, "Ordem de início fictícia seis", true)
        .await;
    let doc2 = f
        .signed_document(s, "Ordem de início fictícia sete", true)
        .await;
    f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), &doc1)
        .await
        .unwrap();
    // Pendência aberta no início e encerrada em day(-15), com a ordem viva.
    f.so_status(&d.mgr, &c, "administrative_pending", &day(-20))
        .await
        .unwrap();
    f.so_status(&d.mgr, &c, "resume", &day(-15)).await.unwrap();
    let (last, to) = (br(&day(-15)), br(&day(-10)));
    let fits = |m: &str| {
        m.contains(&last)
            && m.contains(&to)
            && m.contains("o prazo pactuado não cabe mais na vigência")
            && m.contains("depende de aditivo, que ainda não existe")
    };
    // Ficha da ordem viva: preparar outra não resolve; nenhuma saída recusada.
    let o = so_draft(&f.ct_detail(&d.formal, &c).await);
    assert!(
        o.pending
            .iter()
            .any(|p| fits(p) && p.contains("preparar outra não resolve")),
        "{:?}",
        o.pending
    );
    assert!(
        !o.pending.iter().any(|p| p.contains("O contrato mudou")),
        "{:?}",
        o.pending
    );
    let e = f.so_authorize(&d.formal, &c).await.unwrap_err();
    assert_eq!(e.code(), "contract_start_no_room", "{}", e.message());
    assert!(
        fits(e.message()) && e.message().contains("não resolve"),
        "{}",
        e.message()
    );
    let formal_grant = f
        .so_grant(&d.formal, &s.contract, "formalize_contract")
        .await;
    refused_with(
        f.ct_statement(&t, &d.formal, &so_direct(&c, &d.formal, &formal_grant))
            .await,
        "Descartar esta ordem e preparar outra não resolve",
    );
    f.so_discard(&d.mgr, &c, "Prazo que não cabe mais na vigência fictícia")
        .await
        .unwrap();
    // Ficha da gestão: a preparação mostra o motivo e não oferece outro início.
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(!det.start_order.can_prepare);
    assert!(
        fits(&det.start_order.prepare_blocker),
        "{}",
        det.start_order.prepare_blocker
    );
    for start in [day(-20), day(-15)] {
        code_and(
            f.so_prepare(&d.mgr, &c, &day(-25), &start, &doc2).await,
            "contract_start_no_room",
            "o prazo pactuado não cabe mais na vigência",
        );
        refused_with(
            f.ct_statement(
                &t,
                &d.mgr,
                &so_insert(&t, &c, &d.mgr, &day(-25), &start, &doc2),
            )
            .await,
            "o prazo pactuado não cabe mais na vigência",
        );
    }
    // m1: o encerramento corrigido para day(-20) conta pela data da correção; o original,
    // de day(-15), deixa de contar. Agora o prazo cabe e o início day(-20) é aceito
    // (aplicação e banco).
    let det = f.ct_detail(&d.mgr, &c).await;
    let resume = det
        .events
        .iter()
        .find(|e| !e.correction && e.effective_on == br(&day(-15)))
        .unwrap()
        .id
        .clone();
    f.so_correct(&d.mgr, &c, &resume, &day(-20)).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.start_order.can_prepare,
        "{}",
        det.start_order.prepare_blocker
    );
    f.so_prepare(&d.mgr, &c, &day(-25), &day(-20), &doc2)
        .await
        .unwrap();
    // m2: textos da segregação alinhados ao conjunto real de impedidos.
    let o = so_draft(&f.ct_detail(&d.mgr, &c).await);
    assert!(
        o.authorize_blocker
            .contains("Você preparou esta ordem ou gere")
    );
}

#[path = "field_diaries_tests.rs"]
mod field_diaries_tests;
