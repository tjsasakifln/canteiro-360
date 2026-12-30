//! Issue 26: cronograma contratual e versões de planejamento com papéis reais e banco
//! isolado. Cobre os critérios de aceite (cronograma zero não muda depois de aprovado; cada
//! grupo fecha 100% e o total financeiro é o valor do contrato; mensal civil e 30 dias geram
//! datas distintas e identificadas; reprogramação não apaga a comparação com a versão
//! inicial), além de segregação (quem distribui não aprova; gestor não aprova), segundo
//! fator, versão antiga, chave repetida com outro conteúdo, concorrência, empresa errada,
//! pessoa sem vínculo, texto livre na ficha e no histórico, exportação e instrução direta
//! pelo papel de execução contra cada guarda do banco.
use super::*;
use canteiro_domain::CivilDate;
use canteiro_domain::calendar::CalendarPolicy;
use canteiro_domain::contract_schedule as cs;
use std::str::FromStr;

impl Fixture {
    #[allow(clippy::too_many_arguments)]
    async fn sc_open(
        &self,
        p: &Person,
        c: &str,
        end: &str,
        from: &str,
        reason: &str,
        doc: &str,
        memory: &str,
    ) -> Result<ContractResponse, AuthError> {
        let v = self.ct_detail(p, c).await.version;
        self.ct_x(
            p,
            sc_open_cmd(self.ct_ctx(p).await, c, v, end, from, reason, doc, memory),
        )
        .await
    }
    async fn sc_group(
        &self,
        p: &Person,
        c: &str,
        number: i32,
        percents: Vec<String>,
        linear: bool,
    ) -> Result<ContractResponse, AuthError> {
        let det = self.ct_detail(p, c).await;
        let v = version_of(&det, number);
        self.ct_x(
            p,
            sc_group_cmd(self.ct_ctx(p).await, c, det.version, &v, percents, linear),
        )
        .await
    }
    async fn sc_approve(
        &self,
        p: &Person,
        c: &str,
        number: i32,
    ) -> Result<ContractResponse, AuthError> {
        let det = self.ct_detail(p, c).await;
        let v = version_of(&det, number);
        self.ct_x(
            p,
            ContractCommand::ApproveSchedule {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: det.version,
                schedule_id: v.id.clone(),
                schedule_version: v.version,
            },
        )
        .await
    }
    async fn sc_discard(
        &self,
        p: &Person,
        c: &str,
        number: i32,
        reason: &str,
    ) -> Result<ContractResponse, AuthError> {
        let det = self.ct_detail(p, c).await;
        let v = version_of(&det, number);
        self.ct_x(
            p,
            ContractCommand::DiscardSchedule {
                context: self.ct_ctx(p).await,
                contract_id: c.into(),
                expected_version: det.version,
                schedule_id: v.id.clone(),
                schedule_version: v.version,
                reason: reason.into(),
            },
        )
        .await
    }
    /// Instrução como dono do esquema (sem contornar gatilhos), em nome de `actor`: prova a
    /// guarda do banco mesmo onde o papel de execução nem tem o privilégio.
    async fn sc_owner(&self, tenant: &str, actor: &Person, sql: &str) -> Option<String> {
        let mut tx = self.admin.begin().await.unwrap();
        sqlx::query("SELECT set_config('canteiro.actor_id',$1,true), set_config('canteiro.tenant_id',$2,true)")
            .bind(actor.id.to_string())
            .bind(tenant)
            .execute(&mut *tx)
            .await
            .unwrap();
        let r = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&mut *tx)
            .await;
        let _ = tx.rollback().await;
        r.err().map(|e| match e.as_database_error() {
            Some(d) => format!("{}: {}", d.code().unwrap_or_default(), d.message()),
            None => e.to_string(),
        })
    }
    async fn sc_text(&self, sql: &str) -> String {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Contrato formalizado em preço unitário (532,00 em um grupo), pronto para o
    /// cronograma, com o calendário pedido.
    async fn sc_formalized(&self, d: &Desk2, calendar: &str) -> String {
        let c = Box::pin(draft(self, d)).await;
        let mut cover = self.ready_cover(d, "532.00").await;
        cover.calendar_policy = calendar.into();
        self.ct_save(&d.mgr, &c, cover).await.unwrap();
        self.ct_justify(&d.mgr, &c).await;
        self.ct_simple(&d.mgr, &c, submit).await.unwrap();
        self.ct_simple(&d.formal, &c, formalize).await.unwrap();
        c
    }
    /// Pessoa com Aprovar alteração no contrato (e Consultar), com ou sem segundo fator.
    async fn sc_approver(&self, d: &Desk2, tag: &str, mfa: bool) -> Person {
        let s = &d.b.d.s;
        let p = self.person(tag, mfa).await;
        self.join_access_company(&s.admin, &p, &s.company).await;
        self.grant_on(
            s,
            &s.contract,
            &p,
            Role::Approver,
            vec![Action::ApproveChange],
            "100000",
        )
        .await;
        p
    }
}

#[allow(clippy::too_many_arguments)]
fn sc_open_cmd(
    context: ContractContext,
    c: &str,
    version: i64,
    end: &str,
    from: &str,
    reason: &str,
    doc: &str,
    memory: &str,
) -> ContractCommand {
    ContractCommand::OpenSchedule {
        context,
        contract_id: c.into(),
        expected_version: version,
        end_date: end.into(),
        effective_from: from.into(),
        reason: reason.into(),
        document_id: doc.into(),
        memory: memory.into(),
    }
}

fn sc_group_cmd(
    context: ContractContext,
    c: &str,
    version: i64,
    v: &ScheduleVersionView,
    percents: Vec<String>,
    linear: bool,
) -> ContractCommand {
    ContractCommand::SaveScheduleGroup {
        context,
        contract_id: c.into(),
        expected_version: version,
        schedule_id: v.id.clone(),
        schedule_version: v.version,
        group_id: v.groups[0].id.clone(),
        percents,
        linear,
    }
}

fn version_of(d: &ContractDetail, number: i32) -> ScheduleVersionView {
    d.schedule
        .versions
        .iter()
        .find(|v| v.number == number)
        .cloned()
        .unwrap_or_else(|| panic!("versão {number} ausente: {:?}", d.schedule.versions))
}

fn br(iso: &str) -> String {
    let d = CivilDate::from_str(iso).unwrap();
    d.as_naive_date().format("%d/%m/%Y").to_string()
}

fn plus_days(iso: &str, n: i64) -> String {
    (CivilDate::from_str(iso).unwrap().as_naive_date() + chrono::Duration::days(n)).to_string()
}

/// Célula do primeiro período do cronograma do contrato, com o avanço da versão em
/// preparação na mesma transação, como a aplicação faz.
fn cell_sql(c: &str, by: &Person, pct: &str, amt: &str) -> String {
    format!(
        "UPDATE canteiro.contract_schedules SET version=version+1, updated_by='{}' WHERE contract_id='{c}' AND state='draft'; {}",
        by.id,
        bare_cell_sql(c, pct, amt)
    )
}

/// A mesma célula, sem avançar a versão.
fn bare_cell_sql(c: &str, pct: &str, amt: &str) -> String {
    format!(
        "UPDATE canteiro.contract_schedule_cells SET percent={pct}, amount={amt} WHERE contract_id='{c}' AND period_id=(SELECT id FROM canteiro.contract_schedule_periods WHERE contract_id='{c}' AND position=1)"
    )
}

const REASON: &str = "Chuvas fictícias acima da média atrasaram a fundação";
const MEMORY: &str = "Trinta dias a mais pelo atraso fictício da fundação";

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_schedule_zero_reprogramming_and_approval_follow_the_rules() {
    Box::pin(contract_schedule_zero_reprogramming_and_approval_follow_the_rules_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn contract_schedule_zero_reprogramming_and_approval_follow_the_rules_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("sc1")).await;
    let apr = f.sc_approver(&d, "sc1-aprova", true).await;
    let apr_nomfa = f.sc_approver(&d, "sc1-aprova-sem-2fa", false).await;

    let c = Box::pin(sc1_zero(&f, &d, &apr)).await;
    let before = Box::pin(sc1_approve(&f, &d, &apr, &apr_nomfa, &c)).await;
    Box::pin(sc1_reprogram(&f, &d, &apr, &c, &before)).await;
    Box::pin(sc1_texts(&f, &d, &apr, &c)).await;
    f.close().await;
}

#[allow(clippy::too_many_lines)]
async fn sc1_zero(f: &Fixture, d: &Desk2, apr: &Person) -> String {
    let s = &d.b.d.s;
    let t = s.company.clone();
    // Antes da formalização não há cronograma contratual (aplicação e banco).
    let c = Box::pin(draft(f, d)).await;
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(!det.schedule.available);
    assert!(
        det.schedule.note.contains("formalizado"),
        "{}",
        det.schedule.note
    );
    error(
        f.sc_open(&d.mgr, &c, "", "", "", "", "").await,
        "contract_schedule_unavailable",
    );
    let insert = |by: &Person, reason: &str| {
        format!(
            "INSERT INTO canteiro.contract_schedules(tenant_id,id,contract_id,number,state,calendar_policy,start_date,end_date,effective_from,reason,contract_code,contract_version,base_total,editors,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{c}',0,'draft','DIAS_FIXOS_SICOP','{0}','{1}','{0}',{reason},'-',1,0,ARRAY['{2}'::uuid],'{2}','{2}')",
            day(-20),
            day(300),
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert(&d.mgr, "NULL")).await,
        "Só o contrato formalizado",
    );
    let mut cover = f.ready_cover(d, "532.00").await;
    cover.calendar_policy = "DIAS_FIXOS_SICOP".into();
    f.ct_save(&d.mgr, &c, cover).await.unwrap();
    f.ct_justify(&d.mgr, &c).await;
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(det.schedule.available && det.schedule.can_open && det.schedule.open_zero);
    assert!(
        det.schedule.calendar.starts_with("Mensal de 30 dias"),
        "{}",
        det.schedule.calendar
    );

    // Só gestor ativo abre; o cronograma zero usa as datas e o valor do contrato.
    for p in [&d.reader, apr, &d.formal] {
        error(
            f.sc_open(p, &c, "", "", "", "", "").await,
            "contract_manage_denied",
        );
    }
    error(
        f.sc_open(&d.mgr, &c, &day(300), "", "", "", "").await,
        "invalid_input",
    );
    // Banco: zero com motivo e pessoa sem gestão são recusados por instrução direta.
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &insert(&d.mgr, "'Motivo fictício para o cronograma zero'"),
        )
        .await,
        "proposta original",
    );
    refused_with(
        f.ct_statement(&t, &d.reader, &insert(&d.reader, "NULL"))
            .await,
        "Só gestor ativo",
    );
    let opened = f.sc_open(&d.mgr, &c, "", "", "", "", "").await.unwrap();
    assert!(
        opened.message.contains("Cronograma zero aberto"),
        "{}",
        opened.message
    );
    // Revisão 026, m2: a saída dita ao gestor é a que ele pode usar.
    let Err(e) = f.sc_open(&d.mgr, &c, "", "", "", "", "").await else {
        panic!("a segunda abertura devia ser recusada");
    };
    assert_eq!(e.code(), "contract_schedule_open");
    assert!(
        e.message()
            .contains("Peça a aprovação a quem aprova alterações")
            && !e.message().contains("Aprove ou descarte"),
        "{}",
        e.message()
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    let z = version_of(&det, 0);
    assert_eq!(z.role, "zero_draft");
    assert_eq!(z.role_label, "Cronograma zero em preparação");
    let start = day(-20);
    let end: String = f
        .sc_text(&format!(
            "SELECT execution_end::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await;
    assert_eq!(z.start, br(&start));
    assert_eq!(z.end, br(&end));
    assert_eq!(z.base_total, "R$ 532,00");
    assert_eq!(
        z.reference,
        format!("Contrato {}, versão {} da ficha", det.code, det.version)
    );
    // Critério 3 (30 dias): períodos de 30 dias contados da âncora, o último residual.
    let expected = cs::periods(
        CivilDate::from_str(&start).unwrap(),
        CivilDate::from_str(&end).unwrap(),
        CalendarPolicy::FixedDays,
    )
    .unwrap();
    assert_eq!(z.periods.len(), expected.len());
    for (i, p) in z.periods.iter().enumerate() {
        assert_eq!(
            p.start,
            br(&plus_days(&start, 30 * i as i64)),
            "período {i}"
        );
        assert_eq!(p.residual, expected[i].residual);
    }
    assert!(z.periods.last().unwrap().residual);
    assert_eq!(z.periods.last().unwrap().end, br(&end));
    assert_eq!(z.groups.len(), 1);
    assert!(
        z.groups[0].title.ends_with("Serviços preliminares"),
        "{}",
        z.groups[0].title
    );
    assert_eq!(z.groups[0].base, "R$ 532,00");
    assert!(
        z.milestones
            .iter()
            .any(|m| m.contains("Início da execução"))
    );
    assert!(
        z.milestones
            .iter()
            .any(|m| m.contains("Término do cronograma"))
    );
    // Critério 2: sem distribuição, a versão não fecha e não pode ser aprovada.
    assert!(
        z.issues
            .iter()
            .any(|i| i.contains("ainda não tem distribuição")),
        "{:?}",
        z.issues
    );
    let n = z.periods.len();
    error(
        f.sc_approve(apr, &c, 0).await,
        "contract_schedule_not_ready",
    );

    // Distribuição: contagem, faixa, versão antiga do cronograma e do contrato.
    error(
        f.sc_group(&d.mgr, &c, 0, vec!["100".into()], false).await,
        "invalid_input",
    );
    let mut over = vec!["0".to_owned(); n];
    over[0] = "60".into();
    over[1] = "50".into();
    error(
        f.sc_group(&d.mgr, &c, 0, over, false).await,
        "invalid_input",
    );
    let mut half = vec!["0".to_owned(); n];
    half[0] = "50".into();
    let ctx = f.ct_ctx(&d.mgr).await;
    let stale = ScheduleVersionView {
        version: z.version + 1,
        ..z.clone()
    };
    error(
        f.ct_x(
            &d.mgr,
            sc_group_cmd(ctx.clone(), &c, det.version, &stale, half.clone(), false),
        )
        .await,
        "version_conflict",
    );
    error(
        f.ct_x(
            &d.mgr,
            sc_group_cmd(ctx.clone(), &c, det.version - 1, &z, half.clone(), false),
        )
        .await,
        "version_conflict",
    );
    for p in [&d.reader, apr] {
        error(
            f.ct_x(
                p,
                sc_group_cmd(f.ct_ctx(p).await, &c, det.version, &z, half.clone(), false),
            )
            .await,
            "contract_manage_denied",
        );
    }
    // Chave repetida: o mesmo pedido é repetição; outro conteúdo é recusado.
    let key = Uuid::new_v4();
    let good = sc_group_cmd(ctx.clone(), &c, det.version, &z, half.clone(), false);
    let r = f.ct_keyed(&d.mgr, good.clone(), key).await.unwrap();
    assert!(r.message.contains("Faltam 50 pontos"), "{}", r.message);
    assert!(f.ct_keyed(&d.mgr, good, key).await.unwrap().replayed);
    let mut other = half.clone();
    other[1] = "10".into();
    error(
        f.ct_keyed(
            &d.mgr,
            sc_group_cmd(ctx.clone(), &c, det.version, &z, other, false),
            key,
        )
        .await,
        "operation_key_reused",
    );
    // Duas gravações simultâneas na mesma versão: uma só passa.
    let z = version_of(&f.ct_detail(&d.mgr, &c).await, 0);
    let mut a1 = half.clone();
    a1[1] = "5".into();
    let mut a2 = half.clone();
    a2[1] = "7".into();
    let (ra, rb) = tokio::join!(
        f.ct_x(
            &d.mgr,
            sc_group_cmd(ctx.clone(), &c, det.version, &z, a1, false)
        ),
        f.ct_x(
            &d.mgr,
            sc_group_cmd(ctx.clone(), &c, det.version, &z, a2, false)
        )
    );
    let codes: Vec<String> = [&ra, &rb]
        .iter()
        .filter_map(|r| r.as_ref().err().map(|e| e.code().to_owned()))
        .collect();
    assert_eq!(codes, ["version_conflict"], "{ra:?} {rb:?}");
    // Distribuição pelos dias: fecha 100% e o valor-base, sem diferença.
    let r = f.sc_group(&d.mgr, &c, 0, vec![], true).await.unwrap();
    assert!(r.message.contains("Fecha 100%"), "{}", r.message);
    let det = f.ct_detail(&d.mgr, &c).await;
    let z = version_of(&det, 0);
    assert!(z.issues.is_empty(), "{:?}", z.issues);
    assert!(z.groups[0].closed);
    assert_eq!(z.periods.last().unwrap().cumulative, "100,00%");
    let sums: (String, String) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT sum(percent)::text, sum(amount)::text FROM canteiro.contract_schedule_cells WHERE contract_id='{c}'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(sums, ("100.00".into(), "532.00".into()));
    // Valor de cada período na faixa exata do percentual (banco): fora dela, recusa.
    refused_with(
        f.ct_statement(&t, &d.mgr, &cell_sql(&c, &d.mgr, "50", "300"))
            .await,
        "parte exata",
    );
    // Sem avançar a versão, nem o gestor que editou muda a célula; outro gestor que não
    // editou também não.
    refused_with(
        f.ct_statement(&t, &d.mgr, &bare_cell_sql(&c, "50", "266"))
            .await,
        "junto com a versão",
    );
    refused_with(
        f.ct_statement(&t, &d.mgr2, &bare_cell_sql(&c, "50", "266"))
            .await,
        "editores",
    );
    assert!(
        f.ct_statement(&t, &d.mgr, &cell_sql(&c, &d.mgr, "50", "266"))
            .await
            .is_none()
    );

    c
}

#[allow(clippy::too_many_lines)]
async fn sc1_approve(f: &Fixture, d: &Desk2, apr: &Person, apr_nomfa: &Person, c: &str) -> String {
    let s = &d.b.d.s;
    let t = s.company.clone();
    let n = version_of(&f.ct_detail(&d.mgr, c).await, 0).periods.len();
    let mut half = vec!["0".to_owned(); n];
    half[0] = "50".into();
    // Segregação: gestor (mesmo com Aprovar alteração), sem o ato ou sem segundo fator não
    // aprovam; quem tem o ato, sem ter editado, aprova.
    f.grant_on(
        s,
        &s.contract,
        &d.mgr2,
        Role::Approver,
        vec![Action::ApproveChange],
        "100000",
    )
    .await;
    error(
        f.sc_approve(&d.mgr, c, 0).await,
        "contract_schedule_approve_denied",
    );
    error(
        f.sc_approve(&d.reader, c, 0).await,
        "contract_schedule_approve_denied",
    );
    error(
        f.sc_approve(&d.mgr2, c, 0).await,
        "contract_schedule_conflict",
    );
    error(f.sc_approve(apr_nomfa, c, 0).await, "mfa_required");
    let det = f.ct_detail(apr, c).await;
    let z = version_of(&det, 0);
    assert!(
        z.can_approve && z.approve_blocker.is_empty(),
        "{}",
        z.approve_blocker
    );
    assert!(!version_of(&f.ct_detail(&d.mgr2, c).await, 0).can_approve);
    // Banco: quem distribuiu não aprova nem com o vínculo de outra pessoa.
    let grant: String = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{}' AND 'approve_change'=ANY(actions)",
            apr.id, s.contract
        ))
        .await;
    let approve_sql = |by: &Person, g: &str| {
        format!(
            "UPDATE canteiro.contract_schedules SET state='approved', approved_by='{0}', approval_grant_id='{g}', approval_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{g}'), version=version+1, updated_by='{0}' WHERE contract_id='{c}' AND number=0",
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &d.mgr, &approve_sql(&d.mgr, &grant))
            .await,
        "Aprovar o cronograma exige",
    );
    // Banco: quem tem Gerir contrato vigente não aprova, mesmo com Aprovar alteração e sem
    // ter distribuído nem ser gestor indicado.
    let grant2: String = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{}' AND 'approve_change'=ANY(actions)",
            d.mgr2.id, s.contract
        ))
        .await;
    refused_with(
        f.ct_statement(&t, &d.mgr2, &approve_sql(&d.mgr2, &grant2))
            .await,
        "Aprovar o cronograma exige",
    );
    assert!(
        f.ct_statement(&t, apr, &approve_sql(apr, &grant))
            .await
            .is_none()
    );
    let r = f.sc_approve(apr, c, 0).await.unwrap();
    assert!(r.message.contains("original e o vigente"), "{}", r.message);
    let det = f.ct_detail(&d.mgr, c).await;
    let z = version_of(&det, 0);
    assert_eq!(z.role, "original_current");
    assert!(!z.can_edit && !z.can_approve);
    assert!(z.decided.starts_with("Aprovada em"));

    // Critério 1: aprovado, o cronograma zero não muda (aplicação e banco, até como dono).
    error(
        f.ct_x(
            &d.mgr,
            sc_group_cmd(
                f.ct_ctx(&d.mgr).await,
                c,
                det.version,
                &z,
                half.clone(),
                false,
            ),
        )
        .await,
        "contract_schedule_missing",
    );
    let before: String = f
        .sc_text(&format!(
            "SELECT string_agg(p.position||':'||p.start_date||':'||p.end_date||':'||x.percent||':'||x.amount, ',' ORDER BY p.position) FROM canteiro.contract_schedule_cells x JOIN canteiro.contract_schedule_periods p ON p.id=x.period_id WHERE x.contract_id='{c}'"
        ))
        .await;
    // Revisão 026, I-3: cada recusa confere o texto da própria guarda do banco; onde o
    // papel de execução nem tem o privilégio, a guarda é provada como dono do esquema.
    for (sql, part) in [
        (
            // Sem versão em preparação, o avanço não muda nada, e a guarda de situação da
            // própria célula recusa.
            cell_sql(c, &d.mgr, "50", "266"),
            "Versão aprovada ou descartada é definitiva: percentuais",
        ),
        (
            format!(
                "UPDATE canteiro.contract_schedules SET version=version+1, updated_by='{0}' WHERE contract_id='{c}'",
                d.mgr.id
            ),
            "Versão de cronograma aprovada ou descartada é definitiva",
        ),
        (
            format!(
                "UPDATE canteiro.contract_schedules SET end_date=end_date+1, version=version+1, updated_by='{0}' WHERE contract_id='{c}'",
                d.mgr.id
            ),
            "são gravados na abertura e não mudam",
        ),
        (
            format!(
                "UPDATE canteiro.contract_schedules SET state='discarded', discarded_by='{0}', discard_reason='Descarte fictício direto', version=version+1, updated_by='{0}' WHERE contract_id='{c}'",
                d.mgr.id
            ),
            "Versão de cronograma aprovada ou descartada é definitiva",
        ),
        (
            format!(
                "UPDATE canteiro.contract_schedule_periods SET end_date=end_date+1 WHERE contract_id='{c}'"
            ),
            "42501",
        ),
    ] {
        refused_with(f.ct_statement(&t, &d.mgr, &sql).await, part);
    }
    for (sql, part) in [
        (
            bare_cell_sql(c, "50", "266"),
            "Versão aprovada ou descartada é definitiva: percentuais",
        ),
        (
            format!("DELETE FROM canteiro.contract_schedule_cells WHERE contract_id='{c}'"),
            "Célula de cronograma não é apagada",
        ),
        (
            format!("DELETE FROM canteiro.contract_schedules WHERE contract_id='{c}'"),
            "Versão de cronograma não é apagada",
        ),
        (
            format!("DELETE FROM canteiro.contract_schedule_periods WHERE contract_id='{c}'"),
            "gerados pelo banco na abertura da versão e não mudam nem são apagados",
        ),
        (
            format!(
                "UPDATE canteiro.contract_schedule_periods SET end_date=end_date+1 WHERE contract_id='{c}'"
            ),
            "gerados pelo banco na abertura da versão e não mudam nem são apagados",
        ),
        (
            format!(
                "UPDATE canteiro.contract_schedule_groups SET base_amount=1 WHERE contract_id='{c}'"
            ),
            "gerados pelo banco na abertura da versão e não mudam nem são apagados",
        ),
        (
            "TRUNCATE canteiro.contract_schedule_cells CASCADE".to_owned(),
            "não podem ser alterados ou removidos",
        ),
    ] {
        refused_with(f.sc_owner(&t, &d.mgr, &sql).await, part);
    }

    before
}

#[allow(clippy::too_many_lines)]
async fn sc1_reprogram(f: &Fixture, d: &Desk2, apr: &Person, c: &str, before: &str) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    let start = day(-20);
    let end: String = f
        .sc_text(&format!(
            "SELECT execution_end::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await;
    // Reprogramação: motivo, vigência, término na vigência e instrumento próprio.
    let current_end = end.clone();
    let longer = plus_days(&end, 30);
    let from = day(15);
    error(
        f.sc_open(&d.mgr, c, &current_end, &from, "curto", "", "")
            .await,
        "invalid_input",
    );
    error(
        f.sc_open(&d.mgr, c, &day(500), &from, REASON, &d.doc, MEMORY)
            .await,
        "invalid_input",
    );
    error(
        f.sc_open(&d.mgr, c, &longer, &from, REASON, "", "").await,
        "invalid_input",
    );
    error(
        f.sc_open(&d.mgr, c, &longer, &from, REASON, &d.doc, MEMORY)
            .await,
        "invalid_input",
    );
    error(
        f.sc_open(&d.mgr, c, &current_end, &day(-1), REASON, "", "")
            .await,
        "invalid_input",
    );
    let addendum = f
        .signed_document(s, "Termo aditivo de prazo fictício", true)
        .await;
    // Revisão 026, m4: o término depois da vigência diz o limite atual, sem mandar
    // registrar um aditivo que ainda não existe.
    let Err(e) = f
        .sc_open(&d.mgr, c, &day(500), &from, REASON, &addendum, MEMORY)
        .await
    else {
        panic!("o término depois da vigência devia ser recusado");
    };
    assert_eq!(e.code(), "invalid_input");
    assert!(
        e.message().contains("até o fim da vigência atual")
            && e.message().contains("ainda não está disponível"),
        "{}",
        e.message()
    );
    let det = f.ct_detail(&d.mgr, c).await;
    assert!(det.schedule.documents.iter().any(|x| x.id == addendum));
    assert!(!det.schedule.documents.iter().any(|x| x.id == d.doc));
    // Banco: término diferente sem instrumento é recusado por instrução direta.
    let reprogram = format!(
        "INSERT INTO canteiro.contract_schedules(tenant_id,id,contract_id,number,state,calendar_policy,start_date,end_date,effective_from,reason,contract_code,contract_version,base_total,editors,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{c}',0,'draft','DIAS_FIXOS_SICOP','{start}','{longer}','{from}','{REASON}','-',1,0,ARRAY['{0}'::uuid],'{0}','{0}')",
        d.mgr.id
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &reprogram).await,
        "instrumento assinado",
    );
    let r = f
        .sc_open(&d.mgr, c, &longer, &from, REASON, &addendum, MEMORY)
        .await
        .unwrap();
    assert!(
        r.message.contains("Reprogramação 1 aberta"),
        "{}",
        r.message
    );
    let det = f.ct_detail(&d.mgr, c).await;
    let p1 = version_of(&det, 1);
    assert_eq!(p1.role, "proposal");
    assert_eq!(p1.reason, REASON);
    assert_eq!(p1.memory, MEMORY);
    assert!(
        p1.instrument.starts_with("Termo aditivo de prazo fictício"),
        "{}",
        p1.instrument
    );
    assert_eq!(p1.effective_from, br(&from));
    assert_eq!(p1.end, br(&longer));
    assert_eq!(p1.start, br(&start), "a âncora original não muda");
    // Período encerrado até a vigência fica como estava (aplicação e banco).
    assert!(p1.periods[0].frozen && !p1.periods[1].frozen);
    assert_eq!(
        p1.groups[0].cells[0].percent,
        version_of(&det, 0).groups[0].cells[0].percent
    );
    // Revisão 026, I-2: o período residual da versão vigente é copiado para o período que
    // começa na mesma data, agora cheio; a proposta continua fechando 100%.
    let z0 = version_of(&det, 0);
    let last = z0.periods.len() - 1;
    assert!(z0.periods[last].residual);
    let same = p1
        .periods
        .iter()
        .position(|p| p.start == z0.periods[last].start)
        .unwrap();
    assert_ne!(p1.periods[same].end, z0.periods[last].end);
    assert_ne!(z0.groups[0].cells[last].percent, "0.00");
    assert_eq!(
        p1.groups[0].cells[same].percent,
        z0.groups[0].cells[last].percent
    );
    assert!(p1.groups[0].closed, "{:?}", p1.groups[0]);
    assert!(!r.message.contains("não fecha"), "{}", r.message);
    let mut moved: Vec<String> = p1.groups[0]
        .cells
        .iter()
        .map(|x| x.percent.clone())
        .collect();
    moved[0] = "1.00".into();
    error(
        f.sc_group(&d.mgr, c, 1, moved, false).await,
        "invalid_input",
    );
    let frozen_sql = format!(
        "UPDATE canteiro.contract_schedules SET version=version+1, updated_by='{0}' WHERE id='{1}'; UPDATE canteiro.contract_schedule_cells SET percent=0, amount=0 WHERE schedule_id='{1}' AND period_id=(SELECT id FROM canteiro.contract_schedule_periods WHERE schedule_id='{1}' AND position=1)",
        d.mgr.id, p1.id
    );
    refused_with(f.ct_statement(&t, &d.mgr, &frozen_sql).await, "encerrado");
    // Critério 4: a comparação mostra original e proposta lado a lado.
    assert_eq!(
        det.schedule.comparison_heads.len(),
        2,
        "{:?}",
        det.schedule.comparison_heads
    );
    assert!(det.schedule.comparison_heads[0].starts_with("Cronograma zero"));
    assert!(det.schedule.comparison_heads[1].contains("Proposta de revisão"));
    f.sc_group(&d.mgr, c, 1, vec![], true).await.unwrap();
    let r = f.sc_approve(apr, c, 1).await.unwrap();
    assert!(
        r.message.contains("cronograma zero continuam preservados"),
        "{}",
        r.message
    );
    let det = f.ct_detail(&d.mgr, c).await;
    assert_eq!(version_of(&det, 0).role, "original");
    assert_eq!(version_of(&det, 1).role, "current");
    assert_eq!(det.schedule.comparison_heads.len(), 2);
    let after: String = f
        .sc_text(&format!(
            "SELECT string_agg(p.position||':'||p.start_date||':'||p.end_date||':'||x.percent||':'||x.amount, ',' ORDER BY p.position) FROM canteiro.contract_schedule_cells x JOIN canteiro.contract_schedule_periods p ON p.id=x.period_id JOIN canteiro.contract_schedules s ON s.id=x.schedule_id WHERE x.contract_id='{c}' AND s.number=0"
        ))
        .await;
    assert_eq!(
        before, after,
        "a versão original fica idêntica, célula por célula"
    );
}

#[allow(clippy::too_many_lines)]
async fn sc1_texts(f: &Fixture, d: &Desk2, apr: &Person, c: &str) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    let end: String = f
        .sc_text(&format!(
            "SELECT execution_end::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await;
    let longer = plus_days(&end, 30);
    // Descarte com motivo; número nunca reutilizado.
    f.sc_open(&d.mgr, c, &longer, &day(20), REASON, "", "")
        .await
        .unwrap();
    error(f.sc_discard(&d.mgr, c, 2, "curto").await, "invalid_input");
    error(
        f.sc_discard(apr, c, 2, "Descarte fictício sem gestão")
            .await,
        "contract_manage_denied",
    );
    f.sc_discard(&d.mgr, c, 2, "Proposta fictícia substituída por outra")
        .await
        .unwrap();
    f.sc_open(&d.mgr, c, &longer, &day(20), REASON, "", "")
        .await
        .unwrap();
    let det = f.ct_detail(&d.mgr, c).await;
    assert_eq!(version_of(&det, 2).role, "discarded");
    assert_eq!(version_of(&det, 3).role, "proposal");
    // Três versões na comparação: original, vigente e proposta.
    assert_eq!(det.schedule.comparison_heads.len(), 3);

    // Texto livre: quem consulta não lê motivo nem memória; quem aprova lê.
    let seen = f.ct_detail(&d.reader, c).await;
    let r1 = version_of(&seen, 1);
    assert!(r1.reason.contains("visível a quem gere"), "{}", r1.reason);
    assert!(
        !serde_json::to_string(&seen)
            .unwrap()
            .contains("Chuvas fictícias")
    );
    assert_eq!(version_of(&f.ct_detail(apr, c).await, 1).reason, REASON);
    let trail_reader = trail(f, &d.reader).await;
    assert!(
        trail_reader.contains("Versão do cronograma aprovada"),
        "{trail_reader}"
    );
    assert!(!trail_reader.contains("Chuvas fictícias"), "{trail_reader}");
    assert!(
        !trail_reader.contains("Proposta fictícia substituída"),
        "{trail_reader}"
    );
    let trail_apr = trail(f, apr).await;
    assert!(trail_apr.contains("Chuvas fictícias"), "{trail_apr}");
    assert!(
        trail_reader.contains("Quem aprova alterações do contrato"),
        "{trail_reader}"
    );
    assert!(
        !trail_reader.contains(&apr.email),
        "sem e-mail de quem aprovou na trilha"
    );

    // Exportação: quem consulta exporta; empresa errada não; a emissão fica registrada.
    let v0 = version_of(&det, 0).id;
    let file = f
        .service
        .contract_schedule_export(&d.reader.token, c, &v0)
        .await
        .unwrap();
    let text = String::from_utf8(file.bytes).unwrap();
    assert!(
        text.contains("Cronograma zero") && text.contains("532,00"),
        "{text}"
    );
    assert!(text.contains("Mensal de 30 dias"), "{text}");
    assert!(
        file.file_name.ends_with("_versao_0.csv"),
        "{}",
        file.file_name
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{t}' AND action='contract_schedule_exported'"
        ))
        .await,
        1
    );
    let stranger = f.person("sc1-outra", true).await;
    let (other, _) = f
        .create(&stranger, "Outra Construtora Fictícia Cronograma")
        .await;
    f.select(&stranger, &other).await;
    error(
        f.service
            .contract_schedule_export(&stranger.token, c, &v0)
            .await
            .map(|_| ()),
        "contract_unavailable",
    );
    error(
        f.ct_x(
            &stranger,
            sc_open_cmd(
                f.ct_ctx(&stranger).await,
                c,
                det.version,
                "",
                "",
                "",
                "",
                "",
            ),
        )
        .await,
        "contract_unavailable",
    );
    // Nenhum ato do cronograma mudou a versão do contrato nem a execução.
    assert_eq!(det.state, "formalized");
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_schedule_civil_calendar_concurrency_and_direct_guards() {
    Box::pin(contract_schedule_civil_calendar_concurrency_and_direct_guards_body()).await;
}

async fn contract_schedule_civil_calendar_concurrency_and_direct_guards_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("sc2")).await;
    let apr = f.sc_approver(&d, "sc2-aprova", true).await;
    let apr2 = f.sc_approver(&d, "sc2-aprova2", true).await;
    let c = Box::pin(f.sc_formalized(&d, "CALENDARIO_CIVIL")).await;

    let sid = Box::pin(sc2_civil(&f, &d, &c)).await;
    Box::pin(sc2_guards(&f, &d, &apr, &c, &sid)).await;
    Box::pin(sc2_approve(&f, &d, &apr, &apr2, &c)).await;
    f.close().await;
}

async fn sc2_civil(f: &Fixture, d: &Desk2, c: &str) -> String {
    // Duas aberturas simultâneas: uma só versão nasce.
    let ctx = f.ct_ctx(&d.mgr).await;
    let v = f.ct_detail(&d.mgr, c).await.version;
    let (ra, rb) = tokio::join!(
        f.ct_x(&d.mgr, sc_open_cmd(ctx.clone(), c, v, "", "", "", "", "")),
        f.ct_x(&d.mgr, sc_open_cmd(ctx.clone(), c, v, "", "", "", "", ""))
    );
    assert_eq!(
        [&ra, &rb].iter().filter(|r| r.is_ok()).count(),
        1,
        "{ra:?} {rb:?}"
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.contract_schedules WHERE contract_id='{c}'"
        ))
        .await,
        1
    );

    // Critério 3 (mensal civil): mesmo dia do mês a partir da âncora, identificado.
    let det = f.ct_detail(&d.mgr, c).await;
    assert!(
        det.schedule.calendar.starts_with("Mensal civil"),
        "{}",
        det.schedule.calendar
    );
    let z = version_of(&det, 0);
    assert!(z.calendar.starts_with("Mensal civil"));
    let start = CivilDate::from_str(&day(-20)).unwrap().as_naive_date();
    for (i, p) in z.periods.iter().enumerate() {
        let want = start
            .checked_add_months(chrono::Months::new(u32::try_from(i).unwrap()))
            .unwrap();
        assert_eq!(p.start, want.format("%d/%m/%Y").to_string(), "período {i}");
    }
    assert_eq!(z.periods.len(), 12, "doze meses civis sem resíduo");
    assert!(z.periods.iter().all(|p| !p.residual));
    // As datas diferem do calendário de 30 dias para o mesmo contrato.
    let fixed = cs::periods(
        CivilDate::from_str(&day(-20)).unwrap(),
        CivilDate::from_str(
            &f.sc_text(&format!(
                "SELECT execution_end::text FROM canteiro.contracts WHERE id='{c}'"
            ))
            .await,
        )
        .unwrap(),
        CalendarPolicy::FixedDays,
    )
    .unwrap();
    assert_ne!(fixed.len(), z.periods.len());

    z.id
}

#[allow(clippy::too_many_lines)]
async fn sc2_guards(f: &Fixture, d: &Desk2, apr: &Person, c: &str, sid: &str) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    // Instruções diretas contra cada guarda.
    for (who, sql, part) in [
        (
            &d.mgr,
            format!(
                "UPDATE canteiro.contract_schedules SET reason='Motivo fictício trocado depois', version=version+1, updated_by='{}' WHERE id='{sid}'",
                d.mgr.id
            ),
            "gravados na abertura",
        ),
        (
            &d.mgr,
            format!(
                "UPDATE canteiro.contract_schedules SET version=version+1, updated_by='{}' WHERE id='{sid}'",
                d.mgr2.id
            ),
            "pessoa da transação",
        ),
        (
            &d.reader,
            format!(
                "UPDATE canteiro.contract_schedules SET version=version+1, updated_by='{}' WHERE id='{sid}'",
                d.reader.id
            ),
            "Só gestor ativo",
        ),
        (
            apr,
            format!(
                "UPDATE canteiro.contract_schedules SET state='approved', approved_by='{0}', approval_grant_id=(SELECT id FROM canteiro.access_grants WHERE user_id='{0}' AND 'approve_change'=ANY(actions)), approval_grant_version=(SELECT version FROM canteiro.access_grants WHERE user_id='{0}' AND 'approve_change'=ANY(actions)), version=version+1, updated_by='{0}' WHERE id='{sid}'",
                apr.id
            ),
            "não fecha",
        ),
    ] {
        refused_with(f.ct_statement(&t, who, &sql).await, part);
    }
    // Sem o privilégio no papel de execução; a guarda é provada como dono do esquema.
    for (sql, part) in [
        (
            format!(
                "INSERT INTO canteiro.contract_schedule_periods(tenant_id,id,schedule_id,contract_id,position,start_date,end_date,days,residual) VALUES('{t}',gen_random_uuid(),'{sid}','{c}',99,'2030-01-01','2030-01-31',30,false)"
            ),
            "gerados pelo banco",
        ),
        (
            format!(
                "INSERT INTO canteiro.contract_schedule_groups(tenant_id,id,schedule_id,contract_id,position,group_code,title,base_amount) VALUES('{t}',gen_random_uuid(),'{sid}','{c}',99,'ZZ','Grupo fictício direto',1)"
            ),
            "gerados pelo banco",
        ),
        (
            format!(
                "INSERT INTO canteiro.contract_schedule_cells(tenant_id,schedule_id,contract_id,group_id,period_id,percent,amount) SELECT '{t}','{sid}','{c}',g.id,p.id,0,0 FROM canteiro.contract_schedule_groups g, canteiro.contract_schedule_periods p WHERE g.schedule_id='{sid}' AND p.schedule_id='{sid}' LIMIT 1"
            ),
            "nascem com a versão",
        ),
    ] {
        refused_with(f.sc_owner(&t, &d.mgr, &sql).await, part);
    }
    // Quem não tem Consultar no contrato não lê nada do cronograma pelo banco.
    let outsider = f.person("sc2-sem-vinculo", true).await;
    f.join_access_company(&s.admin, &outsider, &s.company).await;
    let count =
        format!("SELECT count(*) FROM canteiro.contract_schedule_cells WHERE contract_id='{c}'");
    assert_eq!(f.ct_seen(&t, &outsider, &count).await, 0);
    assert!(f.ct_seen(&t, &d.reader, &count).await > 0);
    let checks = format!(
        "SELECT count(*) FROM (SELECT canteiro.contract_schedule_checks('{t}','{sid}') AS ok) x WHERE ok"
    );
    assert_eq!(f.ct_seen(&t, &outsider, &checks).await, 0);
    let _ = f
        .ct_state(&outsider, Some(c))
        .await
        .map(|s| assert!(s.detail.is_none()));
}

async fn sc2_approve(f: &Fixture, d: &Desk2, apr: &Person, apr2: &Person, c: &str) {
    let s = &d.b.d.s;
    let t = s.company.clone();
    // Fecha, e duas aprovações simultâneas: uma só passa.
    let mut pcts = vec!["0".to_owned(); 12];
    pcts[0] = "33,33".into();
    pcts[5] = "33.33".into();
    pcts[11] = "33.34".into();
    error(
        f.sc_group(&d.mgr, c, 0, pcts.clone(), false).await,
        "invalid_input",
    );
    pcts[0] = "33.33".into();
    f.sc_group(&d.mgr, c, 0, pcts, false).await.unwrap();
    let det = f.ct_detail(&d.mgr, c).await;
    let z = version_of(&det, 0);
    assert!(z.issues.is_empty(), "{:?}", z.issues);
    let amounts: Vec<String> = [0, 5, 11]
        .iter()
        .map(|i| z.groups[0].cells[*i].amount.clone())
        .collect();
    // 532 × 33,33% = 177,3156 e 532 × 33,34% = 177,3688: truncados somam 531,98; os dois
    // centavos vão aos maiores restos (0,88 do terceiro, depois o primeiro no empate).
    assert_eq!(amounts, ["R$ 177,32", "R$ 177,31", "R$ 177,37"]);
    let cmd = |ctx: ContractContext| ContractCommand::ApproveSchedule {
        context: ctx,
        contract_id: c.to_owned(),
        expected_version: det.version,
        schedule_id: z.id.clone(),
        schedule_version: z.version,
    };
    let (ca, cb) = (f.ct_ctx(apr).await, f.ct_ctx(apr2).await);
    let (ra, rb) = tokio::join!(f.ct_x(apr, cmd(ca)), f.ct_x(apr2, cmd(cb)));
    assert_eq!(
        [&ra, &rb].iter().filter(|r| r.is_ok()).count(),
        1,
        "{ra:?} {rb:?}"
    );
    let e = [ra, rb].into_iter().find_map(Result::err).unwrap();
    assert!(
        ["contract_schedule_missing", "version_conflict"].contains(&e.code()),
        "{}",
        e.code()
    );
    assert_eq!(
        f.cs_count(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{t}' AND action='contract_schedule_approved'"
        ))
        .await,
        1
    );
}

/// Célula de um período (por posição) de uma versão, sem avançar a versão.
fn pos_cell_sql(sid: &str, pos: i32, pct: &str, amt: &str) -> String {
    format!(
        "UPDATE canteiro.contract_schedule_cells SET percent={pct}, amount={amt} WHERE schedule_id='{sid}' AND period_id=(SELECT id FROM canteiro.contract_schedule_periods WHERE schedule_id='{sid}' AND position={pos})"
    )
}

/// Avanço da versão em preparação, como a aplicação faz antes de mudar células.
fn touch_sql(sid: &str, by: &Person) -> String {
    format!(
        "UPDATE canteiro.contract_schedules SET version=version+1, updated_by='{}' WHERE id='{sid}';",
        by.id
    )
}

/// Revisão 026: valor do período encerrado preservado na regravação (B-1), cópia do
/// período residual da versão vigente com término vencido (I-2), descarte e célula na mesma
/// transação (I-1) e a cláusula de envolvidos na aprovação pelo banco (m1).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_schedule_frozen_value_residual_copy_and_definitive_versions() {
    Box::pin(contract_schedule_frozen_value_residual_copy_and_definitive_versions_body()).await;
}

async fn contract_schedule_frozen_value_residual_copy_and_definitive_versions_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("sc3")).await;
    let apr = f.sc_approver(&d, "sc3-aprova", true).await;
    let apr2 = f.sc_approver(&d, "sc3-aprova2", true).await;
    let c = Box::pin(f.sc_formalized(&d, "CALENDARIO_CIVIL")).await;
    Box::pin(sc3_zero(&f, &d, &apr, &apr2, &c)).await;
    Box::pin(sc3_frozen_value(&f, &d, &apr, &c)).await;
    // Outro orçamento e outra mesa: cada mesa aprova a revisão do orçamento uma vez.
    let d4 = Box::pin(f.contract_desk("sc4")).await;
    let apr4 = f.sc_approver(&d4, "sc4-aprova", true).await;
    Box::pin(sc3_elapsed(&f, &d4, &apr4)).await;
    f.close().await;
}

async fn sc3_zero(f: &Fixture, d: &Desk2, apr: &Person, apr2: &Person, c: &str) {
    let t = d.b.d.s.company.clone();
    f.sc_open(&d.mgr, c, "", "", "", "", "").await.unwrap();
    let mut pcts = vec!["0".to_owned(); 12];
    pcts[0] = "33.33".into();
    pcts[5] = "33.33".into();
    pcts[11] = "33.34".into();
    f.sc_group(&d.mgr, c, 0, pcts, false).await.unwrap();
    let sid = version_of(&f.ct_detail(&d.mgr, c).await, 0).id;
    // I-1: descarte e célula na mesma transação, pelo gestor que descarta (gestor ativo,
    // editor e pessoa da transação): só a guarda de situação da célula recusa.
    let discard_and_cell = format!(
        "UPDATE canteiro.contract_schedules SET state='discarded', discarded_by='{0}', discard_reason='Descarte fictício direto com célula', version=version+1, updated_by='{0}' WHERE id='{sid}'; {1}",
        d.mgr.id,
        pos_cell_sql(&sid, 1, "50", "266")
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &discard_and_cell).await,
        "Versão aprovada ou descartada é definitiva: percentuais",
    );
    refused_with(
        f.sc_owner(&t, &d.mgr, &discard_and_cell).await,
        "Versão aprovada ou descartada é definitiva: percentuais",
    );
    // m1: quem consta entre os editores (por exemplo, quem distribuiu e depois deixou a
    // gestão) não aprova pelo banco, mesmo com o próprio vínculo de Aprovar alteração e sem
    // Gerir contrato; só a cláusula de envolvidos recusa. O estado é montado direto, sem
    // gatilhos, e desfeito depois.
    let hack = |editors: &str| {
        format!(
            "BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.contract_schedules SET editors={editors} WHERE id='{sid}'; COMMIT;"
        )
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(hack(&format!(
        "editors || '{}'::uuid",
        apr2.id
    ))))
    .execute(&f.admin)
    .await
    .unwrap();
    let grant2: String = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.access_grants WHERE user_id='{}' AND scope_id='{}' AND 'approve_change'=ANY(actions)",
            apr2.id, d.b.d.s.contract
        ))
        .await;
    let approve2 = format!(
        "UPDATE canteiro.contract_schedules SET state='approved', approved_by='{0}', approval_grant_id='{grant2}', approval_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant2}'), version=version+1, updated_by='{0}' WHERE id='{sid}'",
        apr2.id
    );
    refused_with(
        f.ct_statement(&t, apr2, &approve2).await,
        "Aprovar o cronograma exige",
    );
    error(f.sc_approve(apr2, c, 0).await, "contract_schedule_conflict");
    sqlx::raw_sql(sqlx::AssertSqlSafe(hack(&format!(
        "array_remove(editors, '{}'::uuid)",
        apr2.id
    ))))
    .execute(&f.admin)
    .await
    .unwrap();
    assert!(f.ct_statement(&t, apr2, &approve2).await.is_none());
    f.sc_approve(apr, c, 0).await.unwrap();
}

async fn sc3_frozen_value(f: &Fixture, d: &Desk2, apr: &Person, c: &str) {
    let t = d.b.d.s.company.clone();
    // B-1: reprogramação com o primeiro período encerrado até a vigência.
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
    f.sc_open(&d.mgr, c, &end, &from, REASON, "", "")
        .await
        .unwrap();
    let p1 = version_of(&f.ct_detail(&d.mgr, c).await, 1);
    assert!(p1.periods[0].frozen && !p1.periods[1].frozen);
    assert_eq!(p1.groups[0].cells[0].amount, "R$ 177,32");
    assert!(p1.issues.is_empty(), "{:?}", p1.issues);
    let sid = p1.id.clone();
    // Banco: o que sobra (354,68) repartido pelos 66,67 pontos livres é aceito; fora da
    // faixa do que sobra, recusado com o texto da regra nova.
    let fits = format!(
        "{} {}; {}",
        touch_sql(&sid, &d.mgr),
        pos_cell_sql(&sid, 6, "33.30", "177.15"),
        pos_cell_sql(&sid, 12, "33.37", "177.53")
    );
    assert!(f.ct_statement(&t, &d.mgr, &fits).await.is_none());
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "{} {}",
                touch_sql(&sid, &d.mgr),
                pos_cell_sql(&sid, 6, "33.30", "177.20")
            ),
        )
        .await,
        "do que sobra do valor-base",
    );
    // A regra nova não é só a antiga com outro texto: 0,25% num período livre vale
    // 1,32 a 1,33 sobre o que sobra (354,68 × 0,25 / 66,67 = 1,3299...), enquanto a parte
    // do valor-base inteiro (532,00 × 0,25 / 100 = 1,33) aceitaria 1,34.
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "{} {}",
                touch_sql(&sid, &d.mgr),
                pos_cell_sql(&sid, 6, "0.25", "1.34")
            ),
        )
        .await,
        "do que sobra do valor-base",
    );
    let edge = format!(
        "{} {}",
        touch_sql(&sid, &d.mgr),
        pos_cell_sql(&sid, 6, "0.25", "1.32")
    );
    assert!(f.ct_statement(&t, &d.mgr, &edge).await.is_none());
    // Aplicação: 33,33 / 33,30 / 33,37 grava, e o encerrado continua com 177,32.
    let mut pcts = vec!["0".to_owned(); 12];
    pcts[0] = "33.33".into();
    pcts[5] = "33,30".into();
    pcts[11] = "33.37".into();
    let pcts: Vec<String> = pcts.into_iter().map(|p| p.replace(',', ".")).collect();
    let r = f.sc_group(&d.mgr, c, 1, pcts.clone(), false).await.unwrap();
    assert!(r.message.contains("Fecha 100%"), "{}", r.message);
    let p1 = version_of(&f.ct_detail(&d.mgr, c).await, 1);
    let amounts: Vec<String> = [0, 5, 11]
        .iter()
        .map(|i| p1.groups[0].cells[*i].amount.clone())
        .collect();
    assert_eq!(amounts, ["R$ 177,32", "R$ 177,15", "R$ 177,53"]);
    assert!(p1.issues.is_empty(), "{:?}", p1.issues);
    let sums: (String, String) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT sum(percent)::text, sum(amount)::text FROM canteiro.contract_schedule_cells WHERE schedule_id='{sid}'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(sums, ("100.00".into(), "532.00".into()));
    // m3: regravar o que já confere não muda nada e diz por quê.
    let again = f.sc_group(&d.mgr, c, 1, pcts, false).await.unwrap();
    assert!(again.message.contains("já conferem"), "{}", again.message);
    // Distribuir pelos dias com o encerrado mantido também fecha o valor-base.
    f.sc_group(&d.mgr, c, 1, vec![], true).await.unwrap();
    let p1 = version_of(&f.ct_detail(&d.mgr, c).await, 1);
    assert_eq!(p1.groups[0].cells[0].amount, "R$ 177,32");
    assert!(p1.issues.is_empty(), "{:?}", p1.issues);
    f.sc_approve(apr, c, 1).await.unwrap();
}

async fn sc3_elapsed(f: &Fixture, d: &Desk2, apr: &Person) {
    let s = &d.b.d.s;
    // I-2: término da execução já vencido (12 dias a partir de 20 dias atrás).
    let c = Box::pin(draft(f, d)).await;
    let mut cover = f.ready_cover(d, "532.00").await;
    cover.term_quantity = "12".into();
    cover.term_unit = "days".into();
    f.ct_save(&d.mgr, &c, cover).await.unwrap();
    f.ct_justify(&d.mgr, &c).await;
    f.ct_simple(&d.mgr, &c, submit).await.unwrap();
    f.ct_simple(&d.formal, &c, formalize).await.unwrap();
    f.sc_open(&d.mgr, &c, "", "", "", "", "").await.unwrap();
    let z = version_of(&f.ct_detail(&d.mgr, &c).await, 0);
    assert_eq!(z.periods.len(), 1);
    assert!(z.periods[0].residual);
    f.sc_group(&d.mgr, &c, 0, vec![], true).await.unwrap();
    f.sc_approve(apr, &c, 0).await.unwrap();
    let addendum = f
        .signed_document(s, "Termo aditivo de prazo fictício vencido", true)
        .await;
    let r = f
        .sc_open(&d.mgr, &c, &day(40), &day(10), REASON, &addendum, MEMORY)
        .await
        .unwrap();
    assert!(!r.message.contains("não fecha"), "{}", r.message);
    let p1 = version_of(&f.ct_detail(&d.mgr, &c).await, 1);
    // O período residual antigo vira o primeiro período cheio, encerrado até a vigência:
    // fica com o percentual e o valor que tinha, e a proposta fecha sem redistribuir.
    assert!(p1.periods[0].frozen && !p1.periods[1].frozen);
    assert_eq!(p1.periods[0].start, z.periods[0].start);
    assert_ne!(p1.periods[0].end, z.periods[0].end);
    assert_eq!(p1.groups[0].cells[0].percent, "100.00");
    assert_eq!(p1.groups[0].cells[0].amount, "R$ 532,00");
    assert!(p1.issues.is_empty(), "{:?}", p1.issues);
    f.sc_approve(apr, &c, 1).await.unwrap();
}

/// Revisão 026-fix, m2: na abertura da reprogramação, os valores dos períodos livres são
/// recalculados sobre o que sobra do encerrado, e não ficam como a cópia. Com 33,03 /
/// 33,61 / 33,36 de R$ 532,00, a cópia seria 178,81 e 177,47; o recálculo dá 178,80 e
/// 177,48 (356,28 × 33,61 / 66,97 = 178,8049; 356,28 × 33,36 / 66,97 = 177,4750).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn contract_schedule_reopening_recalculates_the_free_periods() {
    Box::pin(contract_schedule_reopening_recalculates_the_free_periods_body()).await;
}

async fn contract_schedule_reopening_recalculates_the_free_periods_body() {
    let f = Fixture::new(10).await;
    let d = Box::pin(f.contract_desk("sc5")).await;
    let apr = f.sc_approver(&d, "sc5-aprova", true).await;
    let c = Box::pin(f.sc_formalized(&d, "CALENDARIO_CIVIL")).await;
    f.sc_open(&d.mgr, &c, "", "", "", "", "").await.unwrap();
    let mut pcts = vec!["0".to_owned(); 12];
    pcts[0] = "33.03".into();
    pcts[5] = "33.61".into();
    pcts[11] = "33.36".into();
    f.sc_group(&d.mgr, &c, 0, pcts, false).await.unwrap();
    let pick = |v: &ScheduleVersionView| -> Vec<String> {
        [0, 5, 11]
            .iter()
            .map(|i| v.groups[0].cells[*i].amount.clone())
            .collect()
    };
    let z = version_of(&f.ct_detail(&d.mgr, &c).await, 0);
    assert_eq!(pick(&z), ["R$ 175,72", "R$ 178,81", "R$ 177,47"]);
    f.sc_approve(&apr, &c, 0).await.unwrap();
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
    let r = f
        .sc_open(&d.mgr, &c, &end, &from, REASON, "", "")
        .await
        .unwrap();
    assert!(!r.message.contains("não fecha"), "{}", r.message);
    let p1 = version_of(&f.ct_detail(&d.mgr, &c).await, 1);
    assert!(p1.periods[0].frozen && !p1.periods[1].frozen);
    assert_eq!(pick(&p1), ["R$ 175,72", "R$ 178,80", "R$ 177,48"]);
    assert!(p1.issues.is_empty(), "{:?}", p1.issues);
    // Gravado pelo banco na mesma transação da abertura, dentro da faixa da regra nova.
    let stored: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT c.amount::text FROM canteiro.contract_schedule_cells c JOIN canteiro.contract_schedule_periods p ON p.id=c.period_id WHERE c.schedule_id='{}' AND p.position IN (1,6,12) ORDER BY p.position",
        p1.id
    )))
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(stored, ["175.72", "178.80", "177.48"]);
    f.sc_approve(&apr, &c, 1).await.unwrap();
    f.close().await;
}

// Issue 27: ordem de início, montada aqui para reaproveitar o contrato com cronograma.
#[path = "contract_start_orders_tests.rs"]
mod contract_start_orders_tests;
