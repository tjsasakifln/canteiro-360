//! Issue 23: contratos, partes, regime e vigência com papéis reais e banco isolado. Cobre
//! os critérios de aceite (código único com tipo e ano; outra parte do cadastro; regime e
//! perspectiva; execução contida na vigência; valor informado igual ao calculado sem
//! tolerância; capa travada depois do envio e da formalização; rascunho não autoriza
//! execução; situação só por evento, com pendência repetível e correção preservando o
//! original; sempre um gestor), além de empresa errada, acesso direto, versão antiga, chave
//! repetida com outro conteúdo, segundo fator, alçada, segregação, concorrência e dados
//! pessoais das partes na ficha, na trilha e na caixa de pendências.
use super::*;
use canteiro_contracts::contracts::*;
use chrono::{Duration, FixedOffset, Utc};

fn day(offset: i64) -> String {
    (Utc::now() + Duration::days(offset))
        .with_timezone(&FixedOffset::west_opt(3 * 3600).unwrap())
        .date_naive()
        .to_string()
}

struct Desk2 {
    b: Bench,
    mgr: Person,
    mgr2: Person,
    formal: Person,
    low: Person,
    nomfa: Person,
    reader: Person,
    client: String,
    doc: String,
}

impl Fixture {
    async fn ct_ctx(&self, p: &Person) -> ContractContext {
        let s = self.current_scope(p).await;
        ContractContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn ct_state(
        &self,
        p: &Person,
        contract: Option<&str>,
    ) -> Result<ContractState, AuthError> {
        Box::pin(self.service.contract_context(
            &p.token,
            &ContractQuery {
                contract: contract.map(str::to_owned),
            },
        ))
        .await
        .map(|r| r.state)
    }
    async fn ct_detail(&self, p: &Person, contract: &str) -> ContractDetail {
        self.ct_state(p, Some(contract))
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    async fn ct_x(&self, p: &Person, c: ContractCommand) -> Result<ContractResponse, AuthError> {
        Box::pin(
            self.service
                .contract_execute(&p.token, c, Some(Uuid::new_v4())),
        )
        .await
    }
    /// O que os módulos de execução e faturamento consultarão no banco.
    /// Pergunta ao banco, pelo papel de execução e como `actor`, se o contrato autoriza
    /// executar. Desde a revisão 023 (I1) a função só responde a quem tem vínculo nele.
    async fn ct_operable(&self, tenant: &str, actor: &Person, contract: &str) -> bool {
        let mut tx = Box::pin(self.ct_runtime(tenant, actor)).await;
        let v: bool = sqlx::query_scalar("SELECT canteiro.contract_operable($1::uuid,$2::uuid)")
            .bind(tenant)
            .bind(contract)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let _ = tx.rollback().await;
        v
    }
    async fn ct_runtime(
        &self,
        tenant: &str,
        actor: &Person,
    ) -> sqlx::Transaction<'static, sqlx::Postgres> {
        let options = (*self.admin.connect_options())
            .clone()
            .username(&self.runtime);
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('canteiro.actor_id',$1,true), set_config('canteiro.tenant_id',$2,true), set_config('canteiro.operation_id',$3,true)")
            .bind(actor.id.to_string())
            .bind(tenant)
            .bind(Uuid::new_v4().to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx
    }
    /// Instrução direta com o papel de execução; devolve "código: mensagem" da recusa (ou
    /// `None`) e desfaz tudo.
    async fn ct_direct(&self, tenant: &str, actor: &Person, sql: &str) -> Option<String> {
        Box::pin(self.ct_attempt(tenant, actor, sql, true)).await
    }
    /// Como `ct_direct`, sem antecipar as conferências do fim da transação: a recusa vem
    /// da própria instrução.
    async fn ct_statement(&self, tenant: &str, actor: &Person, sql: &str) -> Option<String> {
        Box::pin(self.ct_attempt(tenant, actor, sql, false)).await
    }
    async fn ct_attempt(
        &self,
        tenant: &str,
        actor: &Person,
        sql: &str,
        immediate: bool,
    ) -> Option<String> {
        let mut tx = Box::pin(self.ct_runtime(tenant, actor)).await;
        // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
        let mut result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&mut *tx)
            .await
            .map(|_| ());
        if result.is_ok() && immediate {
            result = sqlx::raw_sql("SET CONSTRAINTS ALL IMMEDIATE")
                .execute(&mut *tx)
                .await
                .map(|_| ());
        }
        let _ = tx.rollback().await;
        result.err().map(|e| match e.as_database_error() {
            Some(d) => format!("{}: {}", d.code().unwrap_or_default(), d.message()),
            None => e.to_string(),
        })
    }
    /// Contagem lida com o papel de execução, em nome de `actor`.
    async fn ct_seen(&self, tenant: &str, actor: &Person, sql: &str) -> i64 {
        let mut tx = Box::pin(self.ct_runtime(tenant, actor)).await;
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let _ = tx.rollback().await;
        n
    }
    async fn ct_keyed(
        &self,
        p: &Person,
        c: ContractCommand,
        key: Uuid,
    ) -> Result<ContractResponse, AuthError> {
        Box::pin(self.service.contract_execute(&p.token, c, Some(key))).await
    }
    async fn grant_on(
        &self,
        s: &Shop,
        scope: &str,
        p: &Person,
        role: Role,
        actions: Vec<Action>,
        maximum: &str,
    ) {
        let mut all = vec![Action::View];
        all.extend(actions);
        let context = self.current_scope(&s.admin).await;
        Box::pin(self.access_command(
            &s.admin,
            AccessCommand::Grant {
                context,
                scope_id: scope.into(),
                user_email: p.email.clone(),
                role,
                actions: all,
                max_amount: money(maximum),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        ))
        .await
        .unwrap();
    }
    async fn contract_policy(&self, s: &Shop, action: Action) {
        self.access_command(
            &s.admin,
            AccessCommand::SetPolicy {
                context: self.current_scope(&s.admin).await,
                scope_id: s.contract.clone(),
                action,
                threshold: money("0"),
                approvals_above_threshold: 1,
                segregate_proposer: true,
                expected_version: None,
            },
        )
        .await
        .unwrap();
    }
    /// Documento da categoria Contrato na referência, com assinatura externa registrada na
    /// versão vigente (gravado direto: o envio de arquivos tem testes próprios).
    async fn signed_document(&self, s: &Shop, title: &str, signed: bool) -> String {
        let (d, v, u) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let (t, c, a) = (&s.company, &s.contract, s.admin.id);
        let sha = "ab".repeat(32);
        let signature = if signed {
            format!(
                "INSERT INTO canteiro.document_signatures(tenant_id,id,document_id,version_id,version_sha256,kind,signer_name,signer_role,signed_at,recorded_by) VALUES('{t}','{}','{d}','{v}',decode('{sha}','hex'),'external_electronic','Signatária Fictícia','Representante',clock_timestamp(),'{a}');",
                Uuid::new_v4()
            )
        } else {
            String::new()
        };
        self.sql(&format!("
            INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{t}','{d}','{c}','{title}','contrato','{v}',1,'{a}');
            INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) VALUES('{t}','{v}','{d}',1,'{u}',decode('{sha}','hex'),10,'image/png','contrato.png','Instrumento fictício','objects/{t}/{sha}','teste','{a}',clock_timestamp());
            {signature}")).await;
        d.to_string()
    }
    async fn approve_revision(&self, b: &Bench) {
        let (_, step) = self.seen(&b.d.first, &b.d.budget, true).await;
        self.rx(&b.d.first, &b.d.budget, step).await.unwrap();
    }
    async fn contract_desk(&self, label: &str) -> Desk2 {
        let b = Box::pin(self.bench(label)).await;
        let s = &b.d.s;
        let mgr = self.person(&format!("{label}-gestor"), true).await;
        let mgr2 = self.person(&format!("{label}-gestor2"), true).await;
        let formal = self.person(&format!("{label}-formaliza"), true).await;
        let low = self.person(&format!("{label}-alcada-baixa-ct"), true).await;
        let nomfa = self.person(&format!("{label}-sem-2fa"), false).await;
        let reader = self.person(&format!("{label}-leitura"), true).await;
        for p in [&mgr, &mgr2, &formal, &low, &nomfa, &reader] {
            self.join_access_company(&s.admin, p, &s.company).await;
        }
        let c = s.contract.clone();
        for p in [&mgr, &mgr2] {
            self.grant_on(s, &c, p, Role::Manager, vec![Action::ManageContract], "0")
                .await;
            self.grant_on(s, &s.scope, p, Role::Viewer, vec![], "0")
                .await;
        }
        self.grant_on(
            s,
            &c,
            &formal,
            Role::Approver,
            vec![Action::FormalizeContract],
            "100000",
        )
        .await;
        self.grant_on(
            s,
            &c,
            &low,
            Role::Approver,
            vec![Action::FormalizeContract],
            "10",
        )
        .await;
        self.grant_on(
            s,
            &c,
            &nomfa,
            Role::Approver,
            vec![Action::FormalizeContract],
            "100000",
        )
        .await;
        self.grant_on(s, &c, &reader, Role::Viewer, vec![], "0")
            .await;
        let client = Uuid::new_v4();
        let (t, a) = (&s.company, s.admin.id);
        self.sql(&format!("
            INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{t}','{}','parties_view','Concessão de teste','{a}');
            INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,email,created_by,updated_by) VALUES('{t}','{client}','company','22333444000181','Cliente Fictício Alfa','cliente ficticio alfa',true,false,'contato@cliente.example.test','{a}','{a}');",
            mgr.id)).await;
        let doc = self
            .signed_document(s, "Contrato assinado fictício", true)
            .await;
        self.contract_policy(s, Action::ApproveChange).await;
        self.contract_policy(s, Action::AuthorizePayment).await;
        Desk2 {
            b,
            mgr,
            mgr2,
            formal,
            low,
            nomfa,
            reader,
            client: client.to_string(),
            doc,
        }
    }
    async fn ready_cover(&self, d: &Desk2, declared: &str) -> CoverInput {
        CoverInput {
            perspective: "revenue".into(),
            kind: "construction".into(),
            regime: "unit_price".into(),
            object: "Construção fictícia do bloco A".into(),
            counterparty_id: d.client.clone(),
            proposal_date: day(-40),
            signature_date: day(-30),
            valid_from: day(-30),
            valid_to: day(400),
            execution_start: day(-20),
            term_quantity: "12".into(),
            term_unit: "months".into(),
            declared_value: declared.into(),
            readjust_kind: "index".into(),
            readjust_index: "INCC fictício".into(),
            readjust_base_date: day(-40),
            readjust_months: "12".into(),
            calendar_policy: "DIAS_FIXOS_SICOP".into(),
            retention_percent: "5".into(),
            retention_basis: "Sobre cada medição aprovada".into(),
            document_id: d.doc.clone(),
            ..CoverInput::default()
        }
    }
    async fn ct_save(
        &self,
        p: &Person,
        id: &str,
        cover: CoverInput,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, id).await.version;
        self.ct_x(
            p,
            ContractCommand::SaveCover {
                context: self.ct_ctx(p).await,
                contract_id: id.into(),
                expected_version: v,
                cover: Box::new(cover),
            },
        )
        .await
    }
    async fn ct_simple(
        &self,
        p: &Person,
        id: &str,
        make: fn(ContractContext, String, i64) -> ContractCommand,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, id).await.version;
        self.ct_x(p, make(self.ct_ctx(p).await, id.into(), v)).await
    }
    /// Issue 24: justifica a origem dos itens de preço digitado ainda pendentes.
    async fn ct_justify(&self, p: &Person, id: &str) {
        let det = self.ct_detail(p, id).await;
        if det.services.pending_notes.is_empty() {
            return;
        }
        self.ct_x(
            p,
            ContractCommand::JustifyOrigins {
                context: self.ct_ctx(p).await,
                contract_id: id.into(),
                expected_version: det.version,
                service_ids: det.services.pending_notes.clone(),
                note: "Preço de cotação avulsa fictícia arquivada na obra".into(),
            },
        )
        .await
        .unwrap();
    }
}

fn submit(context: ContractContext, contract_id: String, expected_version: i64) -> ContractCommand {
    ContractCommand::Submit {
        context,
        contract_id,
        expected_version,
    }
}
fn formalize(
    context: ContractContext,
    contract_id: String,
    expected_version: i64,
) -> ContractCommand {
    ContractCommand::Formalize {
        context,
        contract_id,
        expected_version,
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_draft_values_formalization_segregation_and_status_follow_the_rules() {
    Box::pin(contract_draft_values_formalization_segregation_and_status_follow_the_rules_body())
        .await;
}

async fn contract_draft_values_formalization_segregation_and_status_follow_the_rules_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("ct1")).await;
    let s = &d.b.d.s;
    let c = s.contract.clone();
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;

    // Sem Consultar no contrato: administrador, orçamentista do orçamento e outra empresa
    // recebem a mesma resposta.
    for p in [&s.admin, &s.viewer] {
        error(f.ct_state(p, Some(&c)).await, "contract_unavailable");
    }
    let stranger = f.person("ct1-outra", true).await;
    let (other, _) = f.create(&stranger, "Outra Construtora Fictícia").await;
    f.select(&stranger, &other).await;
    error(
        f.ct_state(&stranger, Some(&c)).await,
        "contract_unavailable",
    );
    error(
        f.ct_x(
            &stranger,
            ContractCommand::Create {
                context: f.ct_ctx(&stranger).await,
                contract_id: c.clone(),
                perspective: "revenue".into(),
                kind: "construction".into(),
                regime: "unit_price".into(),
                object: "Tentativa de outra empresa".into(),
            },
        )
        .await,
        "contract_unavailable",
    );

    // Quem formaliza não abre o rascunho; o gestor abre e recebe código com tipo e ano.
    let create = |ctx: ContractContext| ContractCommand::Create {
        context: ctx,
        contract_id: c.clone(),
        perspective: "revenue".into(),
        kind: "construction".into(),
        regime: "unit_price".into(),
        object: "Construção fictícia do bloco A".into(),
    };
    error(
        f.ct_x(&d.formal, create(f.ct_ctx(&d.formal).await)).await,
        "contract_manage_denied",
    );
    let opened = f
        .ct_x(&d.mgr, create(f.ct_ctx(&d.mgr).await))
        .await
        .unwrap();
    assert!(
        opened.message.contains("não autoriza execução"),
        "{}",
        opened.message
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    let year = &day(0)[..4];
    assert!(
        det.code.starts_with("CT-") && det.code.ends_with(&format!("/{year}")),
        "{}",
        det.code
    );
    assert_eq!(det.state, "draft");
    assert!(!det.operable);
    assert!(det.missing.iter().any(|m| m.contains("outra parte")));
    error(
        f.ct_x(&d.mgr, create(f.ct_ctx(&d.mgr).await)).await,
        "contract_exists",
    );
    // Outra empresa tem a própria numeração: o mesmo código não colide e cada uma vê só o
    // seu contrato.
    let other_work = f
        .bscope(&stranger, ScopeKind::Work, "Obra da outra empresa", None)
        .await;
    let other_ref = f
        .bscope(
            &stranger,
            ScopeKind::Contract,
            "Contrato da outra empresa",
            Some(&other_work),
        )
        .await;
    Box::pin(f.access_command(
        &stranger,
        AccessCommand::Grant {
            context: f.current_scope(&stranger).await,
            scope_id: other_ref.clone(),
            user_email: stranger.email.clone(),
            role: Role::Manager,
            actions: vec![Action::View, Action::ManageContract],
            max_amount: money("0"),
            valid_from: "2000-01-01T00:00:00Z".into(),
            valid_until: Some("2099-01-01T00:00:00Z".into()),
            required: false,
        },
    ))
    .await
    .unwrap();
    f.ct_x(
        &stranger,
        ContractCommand::Create {
            context: f.ct_ctx(&stranger).await,
            contract_id: other_ref.clone(),
            perspective: "expense".into(),
            kind: "renovation".into(),
            regime: "global_price".into(),
            object: "Reforma fictícia da outra empresa".into(),
        },
    )
    .await
    .unwrap();
    let theirs = f.ct_state(&stranger, None).await.unwrap();
    assert_eq!(theirs.contracts.len(), 1);
    assert_eq!(theirs.contracts[0].code, det.code);
    assert_eq!(f.ct_state(&d.mgr, None).await.unwrap().contracts.len(), 1);
    error(
        f.ct_state(&stranger, Some(&c)).await,
        "contract_unavailable",
    );
    // Direto no banco, com o papel de execução: leitura só com Consultar no contrato;
    // capa só pelo gestor; envio só pronto; sem apagar; lista de quem alterou e eventos
    // de situação só pelo próprio banco ou depois da formalização.
    let t = s.company.clone();
    let rows = format!("SELECT count(*) FROM canteiro.contracts WHERE id='{c}'");
    assert_eq!(f.ct_seen(&t, &s.admin, &rows).await, 0);
    assert_eq!(f.ct_seen(&t, &s.viewer, &rows).await, 0);
    assert_eq!(f.ct_seen(&t, &d.reader, &rows).await, 1);
    // Cada instrução vem da própria pessoa e avança a versão, para que a recusa venha da
    // regra conferida, e não da autoria.
    let upd = |by: &Person, set: &str| {
        format!(
            "UPDATE canteiro.contracts SET {set}, version=version+1, updated_by='{}' WHERE id='{c}'",
            by.id
        )
    };
    let refused = |r: Option<String>| r.expect("o banco devia recusar");
    let refused_with = |r: Option<String>, part: &str| {
        let r = r.expect("o banco devia recusar");
        assert!(r.starts_with("42501") && r.contains(part), "{part}: {r}");
    };
    refused_with(
        f.ct_direct(
            &t,
            &d.formal,
            &upd(&d.formal, "object='Objeto trocado direto'"),
        )
        .await,
        "altera o rascunho",
    );
    let r = refused(
        f.ct_direct(
            &t,
            &d.mgr,
            &upd(
                &d.mgr,
                "state='submitted', submitted_by=updated_by, submitted_at=now()",
            ),
        )
        .await,
    );
    assert!(r.starts_with("42501") || r.starts_with("23514"), "{r}");
    refused(
        f.ct_direct(
            &t,
            &d.mgr,
            &format!("DELETE FROM canteiro.contracts WHERE id='{c}'"),
        )
        .await,
    );
    refused(f.ct_direct(&t, &d.mgr, &format!("INSERT INTO canteiro.contract_editors(tenant_id,contract_id,user_id) VALUES('{t}','{c}','{}')", d.mgr.id)).await);
    let event = |id: Uuid| {
        format!(
            "INSERT INTO canteiro.contract_status_events(tenant_id,id,contract_id,sequence,kind,from_state,to_state,effective_on,justification,actor_id) VALUES('{t}','{id}','{c}',1,'normal','not_started','administrative_pending',canteiro.contract_today(),'Tentativa direta de situação','{}')",
            d.mgr.id
        )
    };
    refused(f.ct_direct(&t, &d.mgr, &event(Uuid::new_v4())).await);
    // O gestor não sai sem outro gestor ativo, nem indica quem não tem Gerir contrato.
    let r = refused(f.ct_direct(&t, &d.mgr, &format!("UPDATE canteiro.contract_managers SET inactivated_by='{0}', inactivated_at=clock_timestamp(), reason='Saída direta' WHERE contract_id='{c}' AND user_id='{0}'", d.mgr.id)).await);
    assert!(r.starts_with("42501"), "{r}");
    refused(f.ct_direct(&t, &d.mgr, &format!("INSERT INTO canteiro.contract_managers(tenant_id,contract_id,user_id,added_by) VALUES('{t}','{c}','{}','{}')", d.reader.id, d.mgr.id)).await);
    // Quem não tem Gerir contrato não abre rascunho em outra referência de contrato.
    let other_contract = f
        .bscope(
            &s.admin,
            ScopeKind::Contract,
            "Contrato fictício direto",
            Some(&s.work),
        )
        .await;
    f.grant_on(s, &other_contract, &d.reader, Role::Viewer, vec![], "0")
        .await;
    let r = refused(f.ct_statement(&t, &d.reader, &format!("INSERT INTO canteiro.contracts(tenant_id,id,perspective,kind,regime,object,created_by,updated_by) VALUES('{t}','{other_contract}','revenue','construction','unit_price','Objeto direto','{0}','{0}')", d.reader.id)).await);
    assert!(r.starts_with("42501"), "{r}");
    assert!(!f.ct_operable(&s.company, &d.mgr, &c).await);

    // Execução fora da vigência e outra parte com papel errado são recusadas.
    let mut bad = f.ready_cover(&d, "100").await;
    bad.execution_start = day(-40);
    let e = f.ct_save(&d.mgr, &c, bad).await.unwrap_err();
    assert!(
        e.message().contains("antes do início da vigência"),
        "{}",
        e.message()
    );
    let mut bad = f.ready_cover(&d, "100").await;
    bad.valid_to = day(30);
    let e = f.ct_save(&d.mgr, &c, bad).await.unwrap_err();
    assert!(
        e.message().contains("passa do fim da vigência"),
        "{}",
        e.message()
    );
    let mut bad = f.ready_cover(&d, "100").await;
    bad.counterparty_id = d.b.p1.clone();
    error(f.ct_save(&d.mgr, &c, bad).await, "invalid_input");
    // Quem tem Gerir contrato mas não foi indicado gestor não altera o rascunho.
    error(
        f.ct_save(&d.mgr2, &c, f.ready_cover(&d, "100").await).await,
        "contract_manage_denied",
    );

    // Valor informado diferente do calculado: grava, mas não envia.
    f.ct_save(&d.mgr, &c, f.ready_cover(&d, "500.00").await)
        .await
        .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_end, {
        let start: chrono::NaiveDate = day(-20).parse().unwrap();
        (start + chrono::Months::new(12))
            .format("%d/%m/%Y")
            .to_string()
    });
    assert!(det.missing.iter().any(|m| m.contains("obra")));
    let option = det
        .base_options
        .iter()
        .find(|o| o.base_kind == "budget_revision")
        .unwrap()
        .clone();
    let add = |ctx: ContractContext, v: i64, o: &BaseOption| ContractCommand::AddWork {
        context: ctx,
        contract_id: c.clone(),
        expected_version: v,
        work_id: o.work_id.clone(),
        budget_id: o.budget_id.clone(),
        base_kind: o.base_kind.clone(),
        base_id: o.base_id.clone(),
    };
    // Versão antiga é recusada sem gravar.
    error(
        f.ct_x(
            &d.mgr,
            add(f.ct_ctx(&d.mgr).await, det.version - 1, &option),
        )
        .await,
        "version_conflict",
    );
    f.ct_x(&d.mgr, add(f.ct_ctx(&d.mgr).await, det.version, &option))
        .await
        .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.works.len(), 1);
    assert!(!det.values.consolidable);
    assert!(
        det.missing.iter().any(|m| m.contains("não há tolerância")),
        "{:?}",
        det.missing
    );
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");

    // Mesma chave com outro conteúdo é recusada; com o mesmo, devolve o resultado.
    let key = Uuid::new_v4();
    let good = ContractCommand::SaveCover {
        context: f.ct_ctx(&d.mgr).await,
        contract_id: c.clone(),
        expected_version: det.version,
        cover: Box::new(f.ready_cover(&d, &option.amount).await),
    };
    f.ct_keyed(&d.mgr, good.clone(), key).await.unwrap();
    assert!(f.ct_keyed(&d.mgr, good, key).await.unwrap().replayed);
    error(
        f.ct_keyed(
            &d.mgr,
            ContractCommand::SaveCover {
                context: f.ct_ctx(&d.mgr).await,
                contract_id: c.clone(),
                expected_version: det.version,
                cover: Box::new(f.ready_cover(&d, "1.00").await),
            },
            key,
        )
        .await,
        "operation_key_reused",
    );
    // Issue 24: o item de preço digitado no orçamento só passa com origem justificada.
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.missing
            .iter()
            .any(|m| m.contains("sem justificativa de origem")),
        "{:?}",
        det.missing
    );
    error(f.ct_simple(&d.mgr, &c, submit).await, "contract_not_ready");
    f.ct_justify(&d.mgr, &c).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.values.consolidable, "{:?}", det.values);
    assert!(det.missing.is_empty(), "{:?}", det.missing);

    // Dados pessoais: quem só consulta o contrato vê o nome da outra parte, sem documento
    // nem e-mail, e os gestores pela função.
    let seen = f.ct_detail(&d.reader, &c).await;
    let party = seen.counterparty.clone().unwrap();
    assert_eq!(party.name, "Cliente Fictício Alfa");
    assert!(party.document.is_none() && party.email.is_none());
    assert!(
        seen.managers
            .iter()
            .all(|m| m.label == "Gestor do contrato")
    );
    assert!(!seen.can_edit && !seen.can_submit);
    let own = f.ct_detail(&d.mgr, &c).await.counterparty.unwrap();
    assert_eq!(own.document.as_deref(), Some("22.333.444/0001-81"));
    assert_eq!(own.email.as_deref(), Some("contato@cliente.example.test"));

    // Segunda metade em futuro próprio: a pilha de 2 MiB do teste não comporta o corpo
    // inteiro num só quadro em compilação de depuração.
    Box::pin(async {
    // Envio: capa travada, pendência para quem tem alçada e não participou.
    let sent = f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    assert!(sent.message.contains("pessoa(s)"), "{}", sent.message);
    let inbox = |p: &Person| {
        format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{}' AND source_type='contract' AND status='open'",
            p.id
        )
    };
    assert_eq!(f.bcount(&inbox(&d.formal)).await, 1);
    for p in [&d.low, &d.mgr, &d.reader] {
        assert_eq!(f.bcount(&inbox(p)).await, 0, "{}", p.email);
    }
    let items: Vec<_> = f
        .service
        .inbox_context(&d.formal.token)
        .await
        .unwrap()
        .state
        .groups
        .into_iter()
        .flat_map(|g| g.items)
        .collect();
    let item = items
        .iter()
        .find(|i| i.title == "Contrato aguardando formalização")
        .unwrap();
    let text = format!("{item:?}");
    assert!(
        !text.contains("Cliente Fictício")
            && !text.contains("22333444")
            && !text.contains("contato@"),
        "{text}"
    );
    error(
        f.ct_save(&d.mgr, &c, f.ready_cover(&d, &option.amount).await)
            .await,
        "contract_locked",
    );

    // Formalização: sem o ato, sem segundo fator, sem alçada e com participação são
    // recusadas.
    let r = refused(
        f.ct_direct(
            &t,
            &d.mgr,
            &upd(&d.mgr, "object='Objeto trocado depois do envio'"),
        )
        .await,
    );
    assert!(r.starts_with("42501"), "{r}");
    let grant: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{c}' AND revoked_at IS NULL", d.formal.id))).fetch_one(&f.admin).await.unwrap();
    let formal_sql = |by: &Person| {
        upd(
            by,
            &format!(
                "state='formalized', execution_status='not_started', formalized_by='{0}', formalization_grant_id='{grant}', formalization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant}')",
                by.id
            ),
        )
    };
    // Sem o ato, o gerente não formaliza nem usando o vínculo de outra pessoa.
    refused_with(
        f.ct_direct(&t, &d.mgr, &formal_sql(&d.mgr)).await,
        "Formalizar exige",
    );
    error(
        f.ct_simple(&d.mgr, &c, formalize).await,
        "contract_formalize_denied",
    );
    error(f.ct_simple(&d.nomfa, &c, formalize).await, "mfa_required");
    error(f.ct_simple(&d.low, &c, formalize).await, "contract_limit");
    f.grant_on(
        s,
        &c,
        &d.mgr,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    error(
        f.ct_simple(&d.mgr, &c, formalize).await,
        "contract_conflict",
    );
    assert_eq!(f.ct_detail(&d.formal, &c).await.formalize_blocker, "");

    // Devolução com motivo volta ao rascunho; novo envio; formalização.
    let v = f.ct_detail(&d.formal, &c).await.version;
    f.ct_x(
        &d.formal,
        ContractCommand::Return {
            context: f.ct_ctx(&d.formal).await,
            contract_id: c.clone(),
            expected_version: v,
            reason: "Conferir a data de assinatura com o cliente".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(f.bcount(&inbox(&d.formal)).await, 0);
    assert_eq!(f.ct_detail(&d.mgr, &c).await.state, "draft");
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    let done = f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    assert!(
        done.message
            .contains("não equivale a assinatura qualificada"),
        "{}",
        done.message
    );
    let det = f.ct_detail(&d.formal, &c).await;
    assert_eq!(
        (det.state.as_str(), det.execution_status.as_str()),
        ("formalized", "not_started")
    );
    assert!(det.operable);
    assert_eq!(f.bcount(&inbox(&d.formal)).await, 0);
    assert!(f.ct_operable(&s.company, &d.mgr, &c).await);
    // Quem não tem vínculo no contrato recebe falso, não o estado real (revisão 023, I1).
    assert!(!f.ct_operable(&s.company, &s.viewer, &c).await);
    error(
        f.ct_save(&d.mgr, &c, f.ready_cover(&d, &option.amount).await)
            .await,
        "contract_locked",
    );
    // Direto no banco: contrato formalizado não muda capa, valor, estado nem obras, e a
    // situação só muda junto com um evento.
    for (set, part) in [
        (
            "object='Objeto trocado depois da formalização'",
            "não é editado",
        ),
        ("declared_value=declared_value+1", "não é editado"),
        ("state='draft'", "não é permitida"),
        ("execution_status='in_progress'", "muda só por evento"),
    ] {
        refused_with(f.ct_direct(&t, &d.mgr, &upd(&d.mgr, set)).await, part);
    }
    refused(
        f.ct_direct(
            &t,
            &d.mgr,
            &format!("DELETE FROM canteiro.contract_works WHERE contract_id='{c}'"),
        )
        .await,
    );
    // A trilha não guarda documento nem e-mail da outra parte.
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{}' AND action LIKE 'contract\\_%' AND (coalesce(after::text,'') || coalesce(before::text,'') || reason) ~ '22333444|22\\.333|contato@'", s.company)).await, 0);
    assert!(f.bcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{}' AND action='contract_formalized'", s.company)).await == 1);

    // Situação: só a pendência administrativa nesta etapa, repetível; encerrar volta à
    // anterior; fora da vigência recusa; correção preserva o original.
    let status =
        |ctx: ContractContext, v: i64, target: &str, on: String| ContractCommand::RecordStatus {
            context: ctx,
            contract_id: c.clone(),
            expected_version: v,
            target: target.into(),
            effective_on: on,
            justification: "Aguardando documento do cliente".into(),
        };
    let v = f.ct_detail(&d.mgr, &c).await.version;
    let e = f
        .ct_x(
            &d.mgr,
            status(f.ct_ctx(&d.mgr).await, v, "in_progress", day(0)),
        )
        .await
        .unwrap_err();
    assert!(e.message().contains("registro próprio"), "{}", e.message());
    let e = f
        .ct_x(
            &d.mgr,
            status(
                f.ct_ctx(&d.mgr).await,
                v,
                "administrative_pending",
                day(-60),
            ),
        )
        .await
        .unwrap_err();
    assert!(e.message().contains("fora da vigência"), "{}", e.message());
    error(
        f.ct_x(
            &d.reader,
            status(
                f.ct_ctx(&d.reader).await,
                v,
                "administrative_pending",
                day(0),
            ),
        )
        .await,
        "contract_manage_denied",
    );
    for _ in 0..2 {
        let v = f.ct_detail(&d.mgr, &c).await.version;
        f.ct_x(
            &d.mgr,
            status(f.ct_ctx(&d.mgr).await, v, "administrative_pending", day(0)),
        )
        .await
        .unwrap();
    }
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(
        (det.execution_status.as_str(), det.resume_label.as_str()),
        ("administrative_pending", "A iniciar")
    );
    f.ct_x(
        &d.mgr,
        status(f.ct_ctx(&d.mgr).await, det.version, "resume", day(0)),
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_status, "not_started");
    assert_eq!(det.events.len(), 3);
    let first = det.events[0].id.clone();
    refused(f.ct_direct(&t, &d.mgr, &format!("UPDATE canteiro.contract_status_events SET justification='Texto trocado direto' WHERE id='{first}'")).await);
    refused(
        f.ct_direct(
            &t,
            &d.mgr,
            &format!("DELETE FROM canteiro.contract_status_events WHERE id='{first}'"),
        )
        .await,
    );
    let correct = ContractCommand::CorrectStatus {
        context: f.ct_ctx(&d.mgr).await,
        contract_id: c.clone(),
        expected_version: det.version,
        event_id: first.clone(),
        effective_on: day(-50),
        justification: "Data registrada errada; o aviso do cliente foi anterior".into(),
    };
    f.ct_x(&d.mgr, correct).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.events.len(), 4);
    assert!(det.events[3].correction && det.events[3].corrects == Some(1));
    assert_eq!(det.events[0].effective_on, {
        let x: chrono::NaiveDate = day(0).parse().unwrap();
        x.format("%d/%m/%Y").to_string()
    });
    assert_eq!(det.execution_status, "not_started");

    // Sempre um gestor: inativar o único sem substituto é recusado; com substituto, passa.
    let remove = |ctx: ContractContext, v: i64, who: &Person, replacement: &str| {
        ContractCommand::RemoveManager {
            context: ctx,
            contract_id: c.clone(),
            expected_version: v,
            user_id: who.id.to_string(),
            replacement: replacement.into(),
            reason: "Troca de equipe".into(),
        }
    };
    let v = f.ct_detail(&d.mgr, &c).await.version;
    error(
        f.ct_x(&d.mgr, remove(f.ct_ctx(&d.mgr).await, v, &d.mgr, ""))
            .await,
        "contract_last_manager",
    );
    f.ct_x(
        &d.mgr,
        remove(f.ct_ctx(&d.mgr).await, v, &d.mgr, &d.mgr2.email),
    )
    .await
    .unwrap();
    let det = f.ct_detail(&d.mgr2, &c).await;
    assert_eq!(det.managers.iter().filter(|m| m.active).count(), 1);
    assert!(
        det.managers
            .iter()
            .any(|m| m.label == d.mgr2.email && m.active)
    );
    f.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_supplier_choice_base_segregation_and_concurrency() {
    Box::pin(contract_supplier_choice_base_segregation_and_concurrency_body()).await;
}

async fn contract_supplier_choice_base_segregation_and_concurrency_body() {
    let f = Fixture::new(12).await;
    let d = Box::pin(f.contract_desk("ct2")).await;
    let s = &d.b.d.s;
    let c = s.contract.clone();
    // Escolha de fornecedor aprovada pelo fluxo real das cotações.
    let full = |a: &str, b2: &str| {
        proposal(
            vec![
                ("SRV-1", LineStatus::Quoted, a),
                ("SRV-2", LineStatus::Quoted, b2),
            ],
            30,
        )
    };
    let id = Box::pin(f.opened(&d.b, false)).await;
    f.qsubmit(&d.b.r1, 0, full("100", "9")).await.unwrap();
    f.qsubmit(&d.b.r2, 0, full("90", "8")).await.unwrap();
    f.close_request(&d.b, &id).await;
    let det = f.qdetail(&d.b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    f.qx(
        &d.b.buyer,
        QuotationCommand::Confirm {
            context: f.qctx(&d.b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&d.b.buyer, &id).await;
    let cmp = det.comparison.clone().unwrap();
    let low = cmp.columns.iter().find(|x| x.lowest).unwrap().clone();
    f.qx(
        &d.b.buyer,
        QuotationCommand::Propose {
            context: f.qctx(&d.b.buyer).await,
            request_id: id.clone(),
            expected_version: det.version,
            comparison_hash: cmp.hash.clone(),
            proposal_id: low.proposal_id.clone(),
            criteria: vec![Criterion::Price],
            reasons: "Menor preço comparável".into(),
            not_lowest_reason: String::new(),
            single_reason: String::new(),
        },
    )
    .await
    .unwrap();
    let det = f.qdetail(&d.b.buyer, &id).await;
    let dec = det.decisions[0].clone();
    f.qx(
        &d.b.chooser,
        QuotationCommand::Decide {
            context: f.qctx(&d.b.chooser).await,
            request_id: id.clone(),
            decision_id: dec.id.clone(),
            expected_version: dec.version,
            approve: true,
            reason: String::new(),
            comparison_hash: cmp.hash.clone(),
        },
    )
    .await
    .unwrap();
    // A escolha aprovada não cria contrato.
    assert_eq!(
        f.bcount(&format!(
            "SELECT count(*) FROM canteiro.contracts WHERE tenant_id='{}'",
            s.company
        ))
        .await,
        0
    );

    // Códigos distintos com dois rascunhos abertos ao mesmo tempo.
    let c2 = f
        .bscope(
            &s.admin,
            ScopeKind::Contract,
            "Contrato fictício dois",
            Some(&s.work),
        )
        .await;
    let c3 = f
        .bscope(
            &s.admin,
            ScopeKind::Contract,
            "Contrato fictício três",
            Some(&s.work),
        )
        .await;
    for x in [&c2, &c3] {
        f.grant_on(
            s,
            x,
            &d.mgr,
            Role::Manager,
            vec![Action::ManageContract],
            "0",
        )
        .await;
    }
    let open = |ctx: ContractContext, id: &str| ContractCommand::Create {
        context: ctx,
        contract_id: id.into(),
        perspective: "expense".into(),
        kind: "consulting".into(),
        regime: "global_price".into(),
        object: "Consultoria fictícia".into(),
    };
    let ctx = f.ct_ctx(&d.mgr).await;
    let (a, b) = tokio::join!(
        f.ct_x(&d.mgr, open(ctx.clone(), &c2)),
        f.ct_x(&d.mgr, open(ctx.clone(), &c3))
    );
    a.unwrap();
    b.unwrap();
    let codes = (
        f.ct_detail(&d.mgr, &c2).await.code,
        f.ct_detail(&d.mgr, &c3).await.code,
    );
    assert_ne!(codes.0, codes.1);

    // Despesa com o fornecedor escolhido, base na escolha aprovada.
    f.ct_x(&d.mgr, open(f.ct_ctx(&d.mgr).await, &c))
        .await
        .unwrap();
    // Remuneração percentual com contrato base, sem ciclo.
    let mut cover = f.ready_cover(&d, "0.01").await;
    cover.perspective = "expense".into();
    cover.kind = "consulting".into();
    cover.counterparty_id = d.b.p2.clone();
    cover.fee_percent = "3.5".into();
    cover.fee_base_contract_id = c2.clone();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.base_options
            .iter()
            .all(|o| o.base_kind != "supplier_choice"),
        "sem Conduzir cotação não usa a escolha"
    );
    // Gestor sem consulta aos cadastros não escolhe a outra parte.
    let v = f.ct_detail(&d.mgr, &c).await.version;
    f.ct_x(
        &d.mgr,
        ContractCommand::AddManager {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: v,
            email: d.mgr2.email.clone(),
        },
    )
    .await
    .unwrap();
    error(
        f.ct_save(&d.mgr2, &c, cover.clone()).await,
        "contract_registry_denied",
    );
    f.ct_save(&d.mgr, &c, cover.clone()).await.unwrap();
    let mut cycle = f.ready_cover(&d, "").await;
    cycle.perspective = "expense".into();
    cycle.kind = "consulting".into();
    cycle.object = "Consultoria fictícia".into();
    cycle.counterparty_id = String::new();
    cycle.document_id = String::new();
    cycle.fee_percent = "1".into();
    cycle.fee_base_contract_id = c.clone();
    let e = f.ct_save(&d.mgr, &c2, cycle).await.unwrap_err();
    assert!(e.message().contains("ciclo"), "{}", e.message());
    f.grant_on(
        s,
        &s.scope,
        &d.mgr,
        Role::Budgeter,
        vec![Action::ManageQuotation],
        "0",
    )
    .await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let choice = det
        .base_options
        .iter()
        .find(|o| o.base_kind == "supplier_choice")
        .unwrap()
        .clone();
    assert_eq!(choice.amount, "384.00");
    f.ct_x(
        &d.mgr,
        ContractCommand::AddWork {
            context: f.ct_ctx(&d.mgr).await,
            contract_id: c.clone(),
            expected_version: det.version,
            work_id: choice.work_id.clone(),
            budget_id: choice.budget_id.clone(),
            base_kind: choice.base_kind.clone(),
            base_id: choice.base_id.clone(),
        },
    )
    .await
    .unwrap();
    // Com a escolha ligada, a outra parte não muda.
    let mut other = cover.clone();
    other.counterparty_id = d.b.p1.clone();
    error(f.ct_save(&d.mgr, &c, other).await, "contract_choice_bound");
    cover.declared_value = "384.00".into();
    f.ct_save(&d.mgr, &c, cover).await.unwrap();
    assert!(f.ct_detail(&d.mgr, &c).await.missing.is_empty());
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    // Revisão 023, I1: quem propôs e aprovou a escolha ligada só é revelado, pelo papel de
    // execução, a quem gere ou formaliza o contrato.
    let people = format!(
        "SELECT count(*) FROM unnest(canteiro.contract_choice_people('{}','{c}'))",
        s.company
    );
    assert!(f.ct_seen(&s.company, &d.mgr, &people).await >= 2);
    assert!(f.ct_seen(&s.company, &d.formal, &people).await >= 2);
    for who in [&d.reader, &s.viewer] {
        assert_eq!(
            f.ct_seen(&s.company, who, &people).await,
            0,
            "{}",
            who.email
        );
    }
    // Quem aprovou a escolha não formaliza.
    f.grant_on(
        s,
        &c,
        &d.b.chooser,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    error(
        f.ct_simple(&d.b.chooser, &c, formalize).await,
        "contract_conflict",
    );
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.inbox_items WHERE recipient_id='{}' AND source_type='contract'", d.b.chooser.id)).await, 0);
    // Duas formalizações simultâneas: uma passa, a outra encontra a versão nova.
    f.grant_on(
        s,
        &c,
        &d.low,
        Role::Approver,
        vec![Action::FormalizeContract],
        "100000",
    )
    .await;
    let v = f.ct_detail(&d.formal, &c).await.version;
    let (x, y) = tokio::join!(
        f.ct_x(
            &d.formal,
            formalize(f.ct_ctx(&d.formal).await, c.clone(), v)
        ),
        f.ct_x(&d.low, formalize(f.ct_ctx(&d.low).await, c.clone(), v))
    );
    assert_eq!(
        [x.is_ok(), y.is_ok()].iter().filter(|o| **o).count(),
        1,
        "{x:?} {y:?}"
    );
    assert_eq!(f.ct_detail(&d.formal, &c).await.state, "formalized");
    // Revisões 024-fix e 025, I-1: a revisão de origem da escolha ligada ao contrato
    // formalizado não volta para conferência, na aplicação e direto no banco; a cotação
    // não fica obsoleta e a base continua valendo. Antes da correção, este teste devolvia a
    // revisão, a conferia e a aprovava de novo, com o rastreio do contrato apontando para
    // conteúdo que podia ter mudado.
    let rev = f.revision(&d.b.d.first, &d.b.d.budget).await;
    assert!(!review_of(&rev).can_return);
    assert!(
        review_of(&rev)
            .notes
            .iter()
            .any(|n| n.contains("não volta para conferência")),
        "{:?}",
        review_of(&rev).notes
    );
    error(
        f.rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Return {
                reason: "Revisão fictícia devolvida depois do contrato".into(),
            },
        )
        .await,
        "revision_in_contract",
    );
    let back = format!(
        "INSERT INTO canteiro.budget_review_acts(tenant_id,id,budget_id,revision_id,action,revision_version,reason,actor_id) VALUES('{0}','{1}','{2}','{3}','return',{5},'Tentativa direta de devolver','{4}')",
        s.company,
        Uuid::new_v4(),
        d.b.d.budget,
        d.b.revision,
        d.b.d.first.id,
        rev.version
    );
    let r = f
        .ct_statement(&s.company, &d.b.d.first, &back)
        .await
        .expect("o banco devia recusar");
    assert!(r.contains("não volta para conferência"), "{r}");
    assert!(!f.qdetail(&d.b.buyer, &id).await.stale);
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.base_warning.is_empty(), "{}", det.base_warning);
    // Revisão 025-fix, I-2: a recusa diz a saída que funciona (aprovar e então criar nova
    // revisão a partir dela), a ficha não oferece a devolução, e criar nova revisão antes
    // da aprovação é recusado com a mesma saída.
    let Err(e) = f
        .rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Return {
                reason: "Revisão fictícia devolvida depois do contrato".into(),
            },
        )
        .await
    else {
        panic!("a devolução devia ser recusada");
    };
    assert!(
        e.message().contains("precisa antes ser aprovada")
            && e.message().contains("crie uma nova revisão a partir dela")
            && !e
                .message()
                .contains("para mudar o orçamento, crie uma nova revisão"),
        "{}",
        e.message()
    );
    assert!(
        review_of(&rev)
            .notes
            .iter()
            .any(|n| n.contains("precisa antes ser aprovada")),
        "{:?}",
        review_of(&rev).notes
    );
    let editor = &s.editor;
    let ed = f.revision(editor, &d.b.d.budget).await;
    let nr = ed.new_revision.as_deref().expect("quem edita vê a criação");
    assert!(!nr.allowed);
    assert!(
        !nr.blocked_reason.contains("Aprove-a ou devolva-a")
            && nr
                .blocked_reason
                .contains("Nova revisão só é criada depois que ela for aprovada"),
        "{}",
        nr.blocked_reason
    );
    let fx = &f;
    let create = |source: RevisionDetail, hash: String| async move {
        let f = fx;
        let context = f.bctx(editor).await;
        f.service
            .budgets_execute(
                &editor.token,
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id: source.id.clone(),
                    expected_version: source.version,
                    mode: "duplicate".into(),
                    edition_id: String::new(),
                    reason: "Revisão fictícia depois do contrato formalizado".into(),
                    preview_hash: hash,
                },
                Some(Uuid::new_v4()),
                &none(),
            )
            .await
    };
    error(
        create(ed.clone(), String::new()).await.map(|_| ()),
        "revision_in_preparation",
    );
    // Aprovada (sem voltar à conferência), a revisão de origem da escolha ligada não é
    // desaprovada: na aplicação e direto no banco.
    f.budget_policy(s, "100000", 1, true).await;
    Box::pin(f.approve_revision(&d.b)).await;
    error(
        f.rx(
            &d.b.d.first,
            &d.b.d.budget,
            ReviewStep::Unapprove {
                reason: "Tentativa fictícia de desaprovar a origem".into(),
            },
        )
        .await,
        "revision_in_contract",
    );
    let unapprove = format!(
        "INSERT INTO canteiro.budget_review_acts(tenant_id,id,budget_id,revision_id,action,revision_version,reason,actor_id) VALUES('{0}','{1}','{2}','{3}','unapprove',1,'Tentativa direta de desaprovar','{4}')",
        s.company,
        Uuid::new_v4(),
        d.b.d.budget,
        d.b.revision,
        d.b.d.first.id
    );
    let r = f
        .ct_statement(&s.company, &d.b.d.first, &unapprove)
        .await
        .expect("o banco devia recusar");
    assert!(r.contains("sustenta contrato formalizado"), "{r}");
    // Revisão 023-fix, m9: a escolha que sustenta o contrato formalizado não é anulada
    // por instrução direta, pelo papel de execução.
    let r = f
        .ct_statement(
            &s.company,
            &d.b.buyer,
            &format!(
                "UPDATE canteiro.quotation_decisions SET state='invalidated', decision_reason='Anulação direta de teste', decision_grant_id=NULL, decision_grant_version=NULL, decided_by='{}', version=version+1 WHERE id='{}'",
                d.b.buyer.id, dec.id
            ),
        )
        .await
        .expect("o banco devia recusar");
    assert!(r.contains("sustenta contrato formalizado"), "{r}");
    // Revisão 025-fix, I-2: percorre a saída anunciada; aprovada a origem, a nova revisão
    // é criada a partir dela.
    let approved = f.revision(editor, &d.b.d.budget).await;
    let preview = create(approved.clone(), String::new())
        .await
        .unwrap()
        .preview
        .expect("prévia antes de criar");
    let created = create(approved.clone(), preview.hash.clone())
        .await
        .unwrap();
    assert!(created.preview.is_none(), "{:?}", created.message);

    // Duas inativações simultâneas de gestores diferentes: o contrato não fica sem gestor.
    let v = f.ct_detail(&d.mgr, &c).await.version;
    let remove = |ctx: ContractContext, who: &Person| ContractCommand::RemoveManager {
        context: ctx,
        contract_id: c.clone(),
        expected_version: v,
        user_id: who.id.to_string(),
        replacement: String::new(),
        reason: "Saída simultânea".into(),
    };
    let (x, y) = tokio::join!(
        f.ct_x(&d.mgr, remove(f.ct_ctx(&d.mgr).await, &d.mgr2)),
        f.ct_x(&d.mgr2, remove(f.ct_ctx(&d.mgr2).await, &d.mgr))
    );
    assert_eq!(
        [x.is_ok(), y.is_ok()].iter().filter(|o| **o).count(),
        1,
        "{x:?} {y:?}"
    );
    assert_eq!(f.bcount(&format!("SELECT count(*) FROM canteiro.contract_managers WHERE contract_id='{c}' AND inactivated_at IS NULL")).await, 1);
    f.close().await;
}

#[path = "contracts_review_tests.rs"]
mod contracts_review_tests;
