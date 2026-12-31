//! Issue 31: capa e cronologia das medições com papéis reais e banco isolado. Cobre os
//! critérios de aceite (duas capas concorrentes nunca recebem o mesmo número nem passam da
//! última elegível; período sobreposto e anterior inconsistente são recusados indicando o
//! conflito; o Sem avanço tem valor zero e nenhuma parcela faturável; mudar contrato ou obra
//! do rascunho com evidências exige confirmação e confere de novo; reabrir com sucessora
//! consolidada é recusado com conferência e trava na mesma transação), além de MED06,
//! paralisação do contrato inteiro (PA-01), empresa errada, pessoa sem vínculo, versão
//! antiga, chave repetida, segregação e instrução direta pelo papel de execução contra cada
//! guarda do banco. Todos os dados são fictícios, gerados aqui. As datas são relativas ao
//! dia de Brasília: a primeira competência é o mês de quatro meses atrás.
use super::*;
use canteiro_domain::measurement as md;
use chrono::{Datelike, NaiveDate};

const NO_WORK: &str = "Chuva fictícia contínua impediu qualquer serviço no mês";
const LATE: &str = "Fornecimento fictício de aço atrasou duas semanas";
const REASON: &str = "Correção fictícia do ritmo informado";

/// Primeiro dia do mês de `back` meses atrás, no dia de Brasília.
fn month(back: i32) -> String {
    let today = NaiveDate::parse_from_str(&day(0), "%Y-%m-%d").unwrap();
    let mut y = today.year();
    let mut m = i32::try_from(today.month()).unwrap() - back;
    while m < 1 {
        m += 12;
        y -= 1;
    }
    NaiveDate::from_ymd_opt(y, u32::try_from(m).unwrap(), 1)
        .unwrap()
        .to_string()
}
fn end_of(start: &str) -> String {
    md::month_end(start.parse().unwrap()).unwrap().to_string()
}
fn shift(date: &str, days: i64) -> String {
    (NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap() + chrono::Duration::days(days))
        .to_string()
}
fn br(date: &str) -> String {
    let p: Vec<&str> = date.split('-').collect();
    format!("{}/{}/{}", p[2], p[1], p[0])
}

impl Fixture {
    /// Frente de campo com execução desde o primeiro dia de quatro meses atrás, ordem de
    /// início autorizada e Consultar no contrato para quem trabalha na obra.
    async fn md_field(&self, label: &str) -> Field {
        let from = month(4);
        let x = Box::pin(self.fd_field_from(label, false, Some(&from))).await;
        let s = &x.d.b.d.s;
        let doc = self
            .signed_document(s, &format!("Ordem de início fictícia {label}"), true)
            .await;
        self.so_prepare(&x.d.mgr, &x.c, &shift(&from, -1), &from, &doc)
            .await
            .unwrap();
        let auth = self.so_authorizer(&x.d, &format!("{label}-autoriza")).await;
        self.so_authorize(&auth, &x.c).await.unwrap();
        for p in [&x.writer, &x.writer2, &x.reviewer, &x.both, &x.viewer] {
            self.grant_on(s, &s.contract, p, Role::Viewer, vec![], "0")
                .await;
        }
        x
    }
    fn md_input(x: &Field, kind: &str, start: &str, end: &str) -> MeasurementInput {
        MeasurementInput {
            target: format!("{}:{}", x.c, x.d.b.d.s.work),
            kind: kind.into(),
            stage: "partial".into(),
            period_start: start.into(),
            period_end: end.into(),
            schedule_status: "on_time".into(),
            pace: "normal".into(),
            physical_percent: if kind == "financial" {
                "0".into()
            } else {
                String::new()
            },
            justification: if kind == "no_progress" {
                NO_WORK.into()
            } else {
                String::new()
            },
            ..MeasurementInput::default()
        }
    }
    async fn md_prepare_cmd(
        &self,
        p: &Person,
        c: &str,
        input: MeasurementInput,
    ) -> ContractCommand {
        ContractCommand::PrepareMeasurement {
            context: self.ct_ctx(p).await,
            contract_id: c.into(),
            expected_version: self.ct_detail(p, c).await.version,
            measurement: Box::new(input),
        }
    }
    async fn md_prepare(
        &self,
        p: &Person,
        c: &str,
        input: MeasurementInput,
    ) -> Result<ContractResponse, AuthError> {
        let cmd = self.md_prepare_cmd(p, c, input).await;
        self.ct_x(p, cmd).await
    }
    /// Identificador e versão da medição de número `n` do contrato.
    async fn md_row(&self, c: &str, n: i32) -> (String, i64) {
        let v = self
            .sc_text(&format!(
                "SELECT id::text || ' ' || version FROM canteiro.measurements WHERE contract_id='{c}' AND number={n}"
            ))
            .await;
        let (id, ver) = v.split_once(' ').unwrap();
        (id.to_owned(), ver.parse().unwrap())
    }
    async fn md_save_cmd(
        &self,
        p: &Person,
        c: &str,
        target: (&str, i64),
        input: MeasurementInput,
        confirm: bool,
    ) -> ContractCommand {
        ContractCommand::SaveMeasurement {
            context: self.ct_ctx(p).await,
            contract_id: c.into(),
            expected_version: self.ct_detail(p, c).await.version,
            measurement_id: target.0.into(),
            measurement_version: target.1,
            measurement: Box::new(input),
            confirm_context_change: confirm,
        }
    }
    async fn md_save(
        &self,
        p: &Person,
        c: &str,
        target: (&str, i64),
        input: MeasurementInput,
        confirm: bool,
    ) -> Result<ContractResponse, AuthError> {
        let cmd = self.md_save_cmd(p, c, target, input, confirm).await;
        self.ct_x(p, cmd).await
    }
    async fn md_decide_cmd(
        &self,
        p: &Person,
        c: &str,
        act: &str,
        target: (&str, i64),
        reason: &str,
    ) -> ContractCommand {
        ContractCommand::DecideMeasurement {
            context: self.ct_ctx(p).await,
            contract_id: c.into(),
            expected_version: self.ct_detail(p, c).await.version,
            act: act.into(),
            target_id: target.0.into(),
            target_version: target.1,
            reason: reason.into(),
        }
    }
    async fn md_decide(
        &self,
        p: &Person,
        c: &str,
        act: &str,
        n: i32,
        reason: &str,
    ) -> Result<ContractResponse, AuthError> {
        let row = self.md_row(c, n).await;
        let cmd = self.md_decide_cmd(p, c, act, (&row.0, row.1), reason).await;
        self.ct_x(p, cmd).await
    }
    /// Sem avanço preparado por quem registra e registrado por quem confere.
    async fn md_no_progress(&self, x: &Field, c: &str, start: &str) -> i32 {
        let r = self
            .md_prepare(
                &x.writer,
                c,
                Self::md_input(x, "no_progress", start, &end_of(start)),
            )
            .await
            .unwrap();
        assert!(r.message.contains("Sem avanço"), "{}", r.message);
        let n: i32 = self
            .sc_text(&format!(
                "SELECT max(number)::text FROM canteiro.measurements WHERE contract_id='{c}'"
            ))
            .await
            .parse()
            .unwrap();
        self.md_decide(&x.reviewer, c, "register", n, "")
            .await
            .unwrap();
        n
    }
    async fn md_count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Folha do diário montada direto (sem gatilhos), com a revisão na situação dada.
    async fn md_diary(&self, x: &Field, work: &str, date: &str, state: &str) -> String {
        let (t, d, r) = (&x.d.b.d.s.company, Uuid::new_v4(), Uuid::new_v4());
        let (a, b) = (x.writer.id, x.reviewer.id);
        let confirmed = if state == "confirmed" {
            format!("'{b}', clock_timestamp()")
        } else {
            "NULL, NULL".into()
        };
        self.so_replica(&format!(
            "INSERT INTO canteiro.field_diaries(tenant_id,id,work_id,diary_date,last_number,created_by,updated_by) VALUES('{t}','{d}','{work}','{date}',1,'{a}','{a}');
             INSERT INTO canteiro.field_diary_revisions(tenant_id,id,diary_id,number,state,weather_morning,weather_afternoon,site_condition,editors,created_by,updated_by,submitted_by,submitted_at,confirmed_by,confirmed_at) VALUES('{t}','{r}','{d}',1,'{state}','clear','clear','dry',ARRAY['{a}'::uuid],'{a}','{a}','{a}',clock_timestamp(),{confirmed})"
        ))
        .await;
        d.to_string()
    }
    /// Não conformidade aberta montada direto, na obra dada.
    async fn md_nc(&self, x: &Field, work: &str, number: i32) -> String {
        let (t, q, a) = (&x.d.b.d.s.company, Uuid::new_v4(), x.reviewer.id);
        self.so_replica(&format!(
            "INSERT INTO canteiro.quality_nonconformities(tenant_id,id,work_id,number,requirement,finding,responsible_id,due_date,state,cycle,created_by,updated_by) VALUES('{t}','{q}','{work}',{number},'Requisito fictício','Constatação fictícia','{a}','{}','open',1,'{a}','{a}')",
            day(30)
        ))
        .await;
        q.to_string()
    }
    /// Segundo contrato, cópia do primeiro (mesma obra, ordem de início autorizada), para
    /// mudar o contexto do rascunho.
    async fn md_clone(&self, x: &Field) -> String {
        let (c, b) = (&x.c, Uuid::new_v4());
        let doc = self
            .signed_document(&x.d.b.d.s, "Ordem de início fictícia B", true)
            .await;
        self.so_replica(&format!(
            "INSERT INTO canteiro.access_scopes SELECT (jsonb_populate_record(NULL::canteiro.access_scopes, to_jsonb(s) || jsonb_build_object('id','{b}','name', s.name || ' B'))).* FROM canteiro.access_scopes s WHERE id='{c}';
             INSERT INTO canteiro.contracts SELECT (jsonb_populate_record(NULL::canteiro.contracts, to_jsonb(k) || jsonb_build_object('id','{b}','code','CT-09999/' || k.year,'sequence',9999))).* FROM canteiro.contracts k WHERE id='{c}';
             INSERT INTO canteiro.contract_works SELECT (jsonb_populate_record(NULL::canteiro.contract_works, to_jsonb(w) || jsonb_build_object('id',gen_random_uuid(),'contract_id','{b}'))).* FROM canteiro.contract_works w WHERE contract_id='{c}';
             INSERT INTO canteiro.contract_managers SELECT (jsonb_populate_record(NULL::canteiro.contract_managers, to_jsonb(m) || jsonb_build_object('id',gen_random_uuid(),'contract_id','{b}'))).* FROM canteiro.contract_managers m WHERE contract_id='{c}';
             INSERT INTO canteiro.contract_start_orders SELECT (jsonb_populate_record(NULL::canteiro.contract_start_orders, to_jsonb(o) || jsonb_build_object('id',gen_random_uuid(),'contract_id','{b}','document_id',d.id,'document_version_id',d.current_version_id,'document_sha256',to_jsonb(v.sha256)))).* FROM canteiro.contract_start_orders o, canteiro.documents d JOIN canteiro.document_versions v ON v.id = d.current_version_id WHERE o.contract_id='{c}' AND o.state='authorized' AND d.id='{doc}'"
        ))
        .await;
        b.to_string()
    }
    /// Espera outra transação parar numa trava (barreira determinística). Devolve se parou.
    async fn md_waits(&self, table: &str) -> bool {
        for _ in 0..250 {
            let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock' AND query LIKE '%canteiro.{table}%'"
            )))
            .fetch_one(&self.admin)
            .await
            .unwrap();
            if n > 0 {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        false
    }
}

fn insert_sql(tenant: &str, c: &str, work: &str, actor: Uuid, start: &str) -> String {
    format!(
        "INSERT INTO canteiro.measurements(tenant_id,id,contract_id,work_id,number,state,kind,stage,period_start,period_end,competence,schedule_status,pace,physical_percent,justification,editors,created_by,updated_by) VALUES('{tenant}','{}','{c}','{work}',0,'draft','no_progress','partial','{start}','{}','{start}','on_time','normal',0,'{NO_WORK}',ARRAY[]::uuid[],'{actor}','{actor}')",
        Uuid::new_v4(),
        end_of(start)
    )
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn measurement_cover_chronology_and_no_progress() {
    Box::pin(measurement_cover_chronology_and_no_progress_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn measurement_cover_chronology_and_no_progress_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.md_field("md1")).await;
    let (c, s) = (x.c.clone(), &x.d.b.d.s);
    let (m1, m2, m3) = (month(4), month(3), month(2));
    let input = |kind: &str, start: &str, end: &str| Fixture::md_input(&x, kind, start, end);

    // Quem só consulta vê a seção, sem preparar; quem registra recebe o próximo período.
    let v = f.ct_detail(&x.viewer, &c).await.measurement;
    assert!(v.available && !v.can_prepare, "{v:?}");
    assert!(
        v.prepare_blocker.contains("Registrar execução"),
        "{}",
        v.prepare_blocker
    );
    let v = f.ct_detail(&x.writer, &c).await.measurement;
    assert!(v.can_prepare, "{}", v.prepare_blocker);
    assert_eq!(
        (v.form.period_start.as_str(), v.form.period_end.clone()),
        (m1.as_str(), end_of(&m1))
    );
    assert!(v.next_label.contains(&br(&m1)), "{}", v.next_label);

    // Recusas da capa, cada uma com o motivo e a saída.
    fd_code(
        f.md_prepare(
            &x.writer,
            &c,
            input("no_progress", &shift(&m1, 1), &end_of(&m1)),
        )
        .await,
        "contract_measurement_chronology",
        &format!("começa no início da execução, {}", br(&m1)),
    );
    fd_code(
        f.md_prepare(
            &x.writer,
            &c,
            input("no_progress", &m1, &shift(&end_of(&m1), -1)),
        )
        .await,
        "contract_measurement_period",
        &format!("termina em {}", br(&end_of(&m1))),
    );
    fd_code(
        f.md_prepare(&x.writer, &c, input("no_progress", &end_of(&m1), &m1))
            .await,
        "contract_measurement_period",
        "não pode ser anterior",
    );
    fd_code(
        f.md_prepare(&x.writer, &c, input("no_progress", &m1, &end_of(&m2)))
            .await,
        "contract_measurement_period",
        "mês civil",
    );
    let mut bad = input("no_progress", &m1, &end_of(&m1));
    bad.justification = "curta".into();
    fd_code(
        f.md_prepare(&x.writer, &c, bad).await,
        "contract_measurement_input",
        "justificativa",
    );
    let mut bad = input("no_progress", &m1, &end_of(&m1));
    bad.stage = "final".into();
    fd_code(
        f.md_prepare(&x.writer, &c, bad).await,
        "contract_measurement_input",
        "sempre parcial",
    );
    let mut bad = input("no_progress", &m1, &end_of(&m1));
    bad.schedule_status = "delayed".into();
    fd_code(
        f.md_prepare(&x.writer, &c, bad).await,
        "contract_measurement_input",
        "motivo do atraso",
    );
    fd_code(
        f.md_prepare(&x.viewer, &c, input("no_progress", &m1, &end_of(&m1)))
            .await,
        "contract_measurement_denied",
        "Registrar execução",
    );
    // Membro da empresa sem vínculo no contrato: a mesma resposta de contrato inexistente.
    let mut cmd = f
        .md_prepare_cmd(&x.writer, &c, input("no_progress", &m1, &end_of(&m1)))
        .await;
    if let ContractCommand::PrepareMeasurement { context, .. } = &mut cmd {
        *context = f.ct_ctx(&x.outsider).await;
    }
    fd_code(
        f.ct_x(&x.outsider, cmd).await,
        "contract_unavailable",
        "fora do seu acesso",
    );
    // Obra que não é do contrato.
    let mut bad = input("no_progress", &m1, &end_of(&m1));
    bad.target = format!("{c}:{}", s.other_work);
    fd_code(
        f.md_prepare(&x.writer, &c, bad).await,
        "contract_measurement_input",
        "obra deste contrato",
    );
    assert_eq!(
        f.md_count(&format!(
            "SELECT count(*) FROM canteiro.measurements WHERE contract_id='{c}'"
        ))
        .await,
        0
    );

    // Sem avanço: valor zero, percentual preservado (o digitado é ignorado), sem parcela.
    let mut first = input("no_progress", &m1, &end_of(&m1));
    first.physical_percent = "55".into();
    let r = f.md_prepare(&x.writer, &c, first).await.unwrap();
    assert!(
        r.message.contains("Medição nº 1") && r.message.contains("Nada foi liberado"),
        "{}",
        r.message
    );
    assert_eq!(
        f.sc_text(&format!("SELECT number || ' ' || coalesce(period_amount::text, 'nulo') || ' ' || billing_released || ' ' || physical_percent::text || ' ' || competence::text FROM canteiro.measurements WHERE contract_id='{c}'")).await,
        format!("1 0 false 0 {m1}")
    );
    fd_code(
        f.md_prepare(&x.writer2, &c, input("no_progress", &m2, &end_of(&m2)))
            .await,
        "contract_measurement_open_draft",
        "medição nº 1 em rascunho",
    );
    // Quem registra e confere escreve: depois não registra a própria medição.
    let mut late = input("no_progress", &m1, &end_of(&m1));
    late.schedule_status = "delayed".into();
    late.delay_reason = LATE.into();
    let row = f.md_row(&c, 1).await;
    let r = f
        .md_save(&x.both, &c, (&row.0, row.1), late.clone(), false)
        .await
        .unwrap();
    assert!(r.message.contains("cronograma"), "{}", r.message);
    fd_code(
        f.md_decide(&x.both, &c, "register", 1, "").await,
        "contract_measurement_segregation",
        "não registra a própria medição",
    );
    fd_code(
        f.md_decide(&x.writer, &c, "register", 1, "").await,
        "contract_measurement_review_denied",
        "Conferir medição",
    );
    // Versão antiga da medição: o digitado continua na tela.
    let r = f.md_save(&x.writer, &c, (&row.0, row.1), late, false).await;
    fd_code(r, "version_conflict", "continua na tela");
    // Versão antiga do contrato.
    let row = f.md_row(&c, 1).await;
    let mut cmd = f
        .md_decide_cmd(&x.reviewer, &c, "register", (&row.0, row.1), "")
        .await;
    if let ContractCommand::DecideMeasurement {
        expected_version, ..
    } = &mut cmd
    {
        *expected_version -= 1;
    }
    fd_code(
        f.ct_x(&x.reviewer, cmd).await,
        "version_conflict",
        "continua na tela",
    );
    let r = f
        .md_decide(&x.reviewer, &c, "register", 1, "")
        .await
        .unwrap();
    assert!(
        r.message.contains("nenhuma parcela faturável") && r.message.contains(&br(&m2)),
        "{}",
        r.message
    );
    assert_eq!(
        f.sc_text(&format!("SELECT state || ' ' || consolidated_by::text FROM canteiro.measurements WHERE contract_id='{c}' AND number=1")).await,
        format!("consolidated {}", x.reviewer.id)
    );

    // MED06: com 40% no anterior, 39% é recusado no fluxo ordinário.
    f.so_replica(&format!(
        "UPDATE canteiro.measurements SET physical_percent=40 WHERE contract_id='{c}' AND number=1"
    ))
    .await;
    let mut low = input("financial", &m2, &end_of(&m2));
    low.physical_percent = "39".into();
    let e = f
        .md_prepare(&x.writer, &c, low)
        .await
        .expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), "contract_measurement_percent", "{}", e.message());
    assert!(
        e.message().contains("39,00%")
            && e.message().contains("40,00%")
            && e.message().contains("aditivo"),
        "{}",
        e.message()
    );
    // Período sobreposto e lacuna: o conflito é indicado com número e datas.
    let e = f
        .md_prepare(
            &x.writer,
            &c,
            input("financial", &shift(&m1, 5), &end_of(&m1)),
        )
        .await
        .expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), "contract_measurement_chronology");
    assert!(
        e.message().contains("se sobrepõe à medição nº 1")
            && e.message().contains(&br(&m1))
            && e.message().contains(&br(&m2)),
        "{}",
        e.message()
    );
    let e = f
        .md_prepare(&x.writer, &c, input("financial", &m3, &end_of(&m3)))
        .await
        .expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), "contract_measurement_chronology");
    assert!(
        e.message().contains("deixa sem medição") && e.message().contains(&br(&end_of(&m2))),
        "{}",
        e.message()
    );
    // Medição financeira: rascunho sem valor, sem consolidação e sem liberação.
    let mut fin = input("financial", &m2, &end_of(&m2));
    fin.physical_percent = "40,5".into();
    let r = f.md_prepare(&x.writer, &c, fin).await.unwrap();
    assert!(r.message.contains("etapa seguinte"), "{}", r.message);
    assert_eq!(
        f.sc_text(&format!("SELECT physical_percent::text || ' ' || coalesce(period_amount::text,'nulo') FROM canteiro.measurements WHERE contract_id='{c}' AND number=2")).await,
        "40.5 nulo"
    );
    fd_code(
        f.md_decide(&x.reviewer, &c, "register", 2, "").await,
        "contract_measurement_financial",
        "Nada é consolidado",
    );
    fd_code(
        f.md_decide(&x.writer, &c, "discard", 2, "x").await,
        "contract_measurement_input",
        "motivo",
    );
    f.md_decide(&x.writer, &c, "discard", 2, REASON)
        .await
        .unwrap();
    // O número descartado fica no histórico e não é reaproveitado.
    let mut np = input("no_progress", &m2, &end_of(&m2));
    np.physical_percent = "10".into();
    f.md_prepare(&x.writer, &c, np).await.unwrap();
    assert_eq!(
        f.sc_text(&format!("SELECT number || ' ' || physical_percent::text || ' ' || previous_id::text FROM canteiro.measurements WHERE contract_id='{c}' AND state='draft'")).await,
        format!("3 40 {}", f.md_row(&c, 1).await.0)
    );

    // Chave repetida: o mesmo pedido não grava duas vezes.
    let row = f.md_row(&c, 3).await;
    let mut slow = input("no_progress", &m2, &end_of(&m2));
    slow.pace = "slow".into();
    let cmd = f
        .md_save_cmd(&x.writer, &c, (&row.0, row.1), slow, false)
        .await;
    let key = Uuid::new_v4();
    f.ct_keyed(&x.writer, cmd.clone(), key).await.unwrap();
    assert!(f.ct_keyed(&x.writer, cmd, key).await.unwrap().replayed);
    assert_eq!(f.md_row(&c, 3).await.1, row.1 + 1);

    // Instrução direta pelo papel de execução.
    let t = s.company.clone();
    let id3 = f.md_row(&c, 3).await.0;
    let id1 = f.md_row(&c, 1).await.0;
    for (who, sql, part) in [
        (
            &x.writer,
            format!("UPDATE canteiro.measurements SET billing_released=true WHERE id='{id3}'"),
            "42501",
        ),
        (
            &x.writer,
            format!("UPDATE canteiro.measurements SET number=7 WHERE id='{id3}'"),
            "42501",
        ),
        (
            &x.writer,
            format!("DELETE FROM canteiro.measurements WHERE id='{id3}'"),
            "42501",
        ),
        (
            &x.writer,
            format!(
                "UPDATE canteiro.measurements SET state='consolidated', consolidated_by='{}', version=version+1, updated_by='{}' WHERE id='{id3}'",
                x.writer.id, x.writer.id
            ),
            "Conferir medição",
        ),
        (
            &x.reviewer,
            format!(
                "UPDATE canteiro.measurements SET physical_percent=99, version=version+1, updated_by='{}' WHERE id='{id1}'",
                x.reviewer.id
            ),
            "só é reaberta",
        ),
        (
            &x.writer,
            insert_sql(&t, &c, &s.work, x.writer.id, &m3),
            "já tem uma medição em rascunho",
        ),
        (
            &x.viewer,
            format!(
                "UPDATE canteiro.measurements SET pace='fast', version=version+1, updated_by='{}' WHERE id='{id3}'",
                x.viewer.id
            ),
            "Registrar execução",
        ),
    ] {
        let e = f
            .ct_statement(&t, who, &sql)
            .await
            .unwrap_or_else(|| panic!("devia recusar: {sql}"));
        assert!(e.contains(part), "{sql}: {e}");
    }
    // Leitura por empresa e por vínculo: sem Consultar no contrato, nada aparece.
    assert_eq!(
        f.ct_seen(
            &t,
            &x.outsider,
            &format!("SELECT count(*) FROM canteiro.measurements WHERE contract_id='{c}'")
        )
        .await,
        0
    );
    assert_eq!(
        f.ct_seen(
            &t,
            &x.writer,
            &format!("SELECT count(*) FROM canteiro.measurements WHERE contract_id='{c}'")
        )
        .await,
        3
    );
    assert_eq!(
        f.md_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE entity_id='{c}' AND action LIKE 'contract_measurement_%'")).await,
        7
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn measurement_concurrent_covers_never_share_a_number() {
    Box::pin(measurement_concurrent_covers_never_share_a_number_body()).await;
}

async fn measurement_concurrent_covers_never_share_a_number_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.md_field("md2")).await;
    let (c, s) = (x.c.clone(), &x.d.b.d.s);
    let (m1, m2, m3) = (month(4), month(3), month(2));
    for start in [&m1, &m2] {
        let a = f
            .md_prepare_cmd(
                &x.writer,
                &c,
                Fixture::md_input(&x, "no_progress", start, &end_of(start)),
            )
            .await;
        let b = f
            .md_prepare_cmd(
                &x.writer2,
                &c,
                Fixture::md_input(&x, "no_progress", start, &end_of(start)),
            )
            .await;
        let (ra, rb) = tokio::join!(f.ct_x(&x.writer, a), f.ct_x(&x.writer2, b));
        assert!(ra.is_ok() != rb.is_ok(), "{ra:?} {rb:?}");
        let e = ra.err().or(rb.err()).unwrap();
        assert!(
            [
                "contract_measurement_open_draft",
                "contract_measurement_duplicate"
            ]
            .contains(&e.code()),
            "{}: {}",
            e.code(),
            e.message()
        );
        let n: i32 = f
            .sc_text(&format!(
                "SELECT max(number)::text FROM canteiro.measurements WHERE contract_id='{c}'"
            ))
            .await
            .parse()
            .unwrap();
        f.md_decide(&x.reviewer, &c, "register", n, "")
            .await
            .unwrap();
    }
    assert_eq!(
        f.sc_text(&format!("SELECT string_agg(number::text || ':' || period_start::text, ',' ORDER BY number) FROM canteiro.measurements WHERE contract_id='{c}'")).await,
        format!("1:{m1},2:{m2}")
    );
    // Barreira determinística no banco: a segunda capa espera a trava do contrato e,
    // depois da primeira, é recusada sem receber número nem passar da última elegível.
    let t = s.company.clone();
    let mut t1 = Box::pin(f.ct_runtime(&t, &x.writer)).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(insert_sql(
        &t,
        &c,
        &s.work,
        x.writer.id,
        &m3,
    )))
    .execute(&mut *t1)
    .await
    .unwrap();
    let mut t2 = Box::pin(f.ct_runtime(&t, &x.writer2)).await;
    let second = sqlx::raw_sql(sqlx::AssertSqlSafe(insert_sql(
        &t,
        &c,
        &s.work,
        x.writer2.id,
        &m3,
    )));
    let first = async {
        let waited = f.md_waits("measurements").await;
        t1.commit().await.unwrap();
        waited
    };
    let (waited, r2) = tokio::join!(first, second.execute(&mut *t2));
    let _ = t2.rollback().await;
    assert!(waited, "a segunda capa devia esperar a trava do contrato");
    let e = r2.expect_err("o ato devia ser recusado");
    assert!(
        e.to_string().contains("já tem uma medição em rascunho"),
        "{e}"
    );
    assert_eq!(
        f.sc_text(&format!("SELECT string_agg(number::text, ',' ORDER BY number) FROM canteiro.measurements WHERE contract_id='{c}'")).await,
        "1,2,3"
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn measurement_reopen_with_successor_is_refused_under_the_lock() {
    Box::pin(measurement_reopen_with_successor_is_refused_under_the_lock_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn measurement_reopen_with_successor_is_refused_under_the_lock_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.md_field("md3")).await;
    let (c, s) = (x.c.clone(), &x.d.b.d.s);
    let (m1, m2, m3, m4) = (month(4), month(3), month(2), month(1));
    f.md_no_progress(&x, &c, &m1).await;
    f.md_no_progress(&x, &c, &m2).await;
    let e = f
        .md_decide(&x.reviewer, &c, "reopen", 1, REASON)
        .await
        .expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), "contract_measurement_successor");
    assert!(
        e.message()
            .contains("medição nº 2, consolidada, sucede esta"),
        "{}",
        e.message()
    );
    fd_code(
        f.md_decide(&x.reviewer, &c, "reopen", 2, "").await,
        "contract_measurement_input",
        "motivo",
    );
    fd_code(
        f.md_decide(&x.writer, &c, "reopen", 2, REASON).await,
        "contract_measurement_review_denied",
        "Conferir medição",
    );
    // A ficha mostra o motivo do impedimento no lugar do botão.
    let v = f.ct_detail(&x.reviewer, &c).await.measurement;
    let one = v.items.iter().find(|i| i.number == 1).unwrap();
    assert!(
        one.actions
            .iter()
            .any(|a| a.act == "reopen" && a.blocker.contains("sucede esta")),
        "{one:?}"
    );
    f.md_decide(&x.reviewer, &c, "reopen", 2, REASON)
        .await
        .unwrap();
    assert_eq!(
        f.sc_text(&format!("SELECT state || ' ' || reopen_count FROM canteiro.measurements WHERE contract_id='{c}' AND number=2")).await,
        "draft 1"
    );
    fd_code(
        f.md_decide(&x.writer, &c, "discard", 2, REASON).await,
        "contract_measurement_discard_locked",
        "já foi registrada",
    );
    let row = f.md_row(&c, 2).await;
    // A reaberta continua Sem avanço: a financeira ainda não é registrada (aplicação e banco).
    let mut fin = Fixture::md_input(&x, "financial", &m2, &end_of(&m2));
    fin.physical_percent = "10".into();
    fd_code(
        f.md_save(&x.writer, &c, (&row.0, row.1), fin, false).await,
        "contract_measurement_input",
        "continua desse tipo",
    );
    {
        let t = s.company.clone();
        let mut tx = Box::pin(f.ct_runtime(&t, &x.writer)).await;
        let e = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "UPDATE canteiro.measurements SET kind='financial', physical_percent=10, version=version+1, updated_by='{w}' WHERE id='{id}'",
            w = x.writer.id,
            id = row.0
        )))
        .execute(&mut *tx)
        .await
        .expect_err("a reaberta não vira financeira pelo banco");
        assert!(e.to_string().contains("continua desse tipo"), "{e}");
        let _ = tx.rollback().await;
    }
    let mut fix = Fixture::md_input(&x, "no_progress", &m2, &end_of(&m2));
    fix.pace = "slow".into();
    f.md_save(&x.writer, &c, (&row.0, row.1), fix, false)
        .await
        .unwrap();
    f.md_decide(&x.reviewer, &c, "register", 2, "")
        .await
        .unwrap();

    // Barreira determinística: a reabertura da nº 2 espera a trava do contrato enquanto
    // outra transação grava a sucessora; depois, a conferência vê a sucessora e recusa.
    let t = s.company.clone();
    let mut t1 = Box::pin(f.ct_runtime(&t, &x.writer)).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(insert_sql(
        &t,
        &c,
        &s.work,
        x.writer.id,
        &m3,
    )))
    .execute(&mut *t1)
    .await
    .unwrap();
    let id2 = f.md_row(&c, 2).await.0;
    let mut t2 = Box::pin(f.ct_runtime(&t, &x.reviewer)).await;
    let reopen = format!(
        "UPDATE canteiro.measurements SET state='draft', reopened_by='{r}', reopen_reason='{REASON}', version=version+1, updated_by='{r}' WHERE id='{id2}'",
        r = x.reviewer.id
    );
    let second = sqlx::raw_sql(sqlx::AssertSqlSafe(reopen));
    let first = async {
        let waited = f.md_waits("measurements").await;
        t1.commit().await.unwrap();
        waited
    };
    let (waited, r2) = tokio::join!(first, second.execute(&mut *t2));
    let _ = t2.rollback().await;
    assert!(waited, "a reabertura devia esperar a trava do contrato");
    let e = r2.expect_err("o ato devia ser recusado");
    assert!(
        e.to_string()
            .contains("medição nº 3, em rascunho, sucede esta"),
        "{e}"
    );
    assert_eq!(
        f.sc_text(&format!(
            "SELECT state FROM canteiro.measurements WHERE id='{id2}'"
        ))
        .await,
        "consolidated"
    );
    // Pela aplicação, reabrir a última e preparar a próxima ao mesmo tempo: só um passa.
    f.md_decide(&x.reviewer, &c, "register", 3, "")
        .await
        .unwrap();
    let reopen = {
        let row = f.md_row(&c, 3).await;
        f.md_decide_cmd(&x.reviewer, &c, "reopen", (&row.0, row.1), REASON)
            .await
    };
    let prepare = f
        .md_prepare_cmd(
            &x.writer,
            &c,
            Fixture::md_input(&x, "no_progress", &m4, &end_of(&m4)),
        )
        .await;
    let (ra, rb) = tokio::join!(f.ct_x(&x.reviewer, reopen), f.ct_x(&x.writer, prepare));
    assert!(ra.is_ok() != rb.is_ok(), "{ra:?} {rb:?}");
    let e = ra.err().or(rb.err()).unwrap();
    assert!(
        [
            "contract_measurement_successor",
            "contract_measurement_open_draft",
            "version_conflict"
        ]
        .contains(&e.code()),
        "{}: {}",
        e.code(),
        e.message()
    );
    assert_eq!(
        f.md_count(&format!(
            "SELECT count(*) FROM canteiro.measurements WHERE contract_id='{c}' AND state='draft'"
        ))
        .await,
        1
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn measurement_context_change_needs_confirmation_and_revalidates() {
    Box::pin(measurement_context_change_needs_confirmation_and_revalidates_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn measurement_context_change_needs_confirmation_and_revalidates_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.md_field("md4")).await;
    let (c, s) = (x.c.clone(), &x.d.b.d.s);
    let (m1, m2) = (month(4), month(3));
    let b = f.md_clone(&x).await;
    f.grant_on(s, &b, &x.writer, Role::Viewer, vec![], "0")
        .await;
    let ok = f.md_diary(&x, &s.work, &shift(&m1, 2), "confirmed").await;
    let review = f.md_diary(&x, &s.work, &shift(&m1, 3), "in_review").await;
    let other = f
        .md_diary(&x, &s.other_work, &shift(&m1, 2), "confirmed")
        .await;
    let later = f.md_diary(&x, &s.work, &shift(&m2, 2), "confirmed").await;
    let doc = f
        .signed_document(s, "Relatório fictício de campo", true)
        .await;
    let nc = f.md_nc(&x, &s.work, 1).await;
    let nc_other = f.md_nc(&x, &s.other_work, 2).await;
    let v = f.ct_detail(&x.writer, &c).await.measurement;
    let values: Vec<&str> = v.evidences.iter().map(|e| e.value.as_str()).collect();
    for want in [
        format!("diary:{ok}"),
        format!("document:{doc}"),
        format!("nonconformity:{nc}"),
    ] {
        assert!(values.contains(&want.as_str()), "{want} {values:?}");
    }
    for refuse in [
        format!("diary:{review}"),
        format!("diary:{other}"),
        format!("diary:{later}"),
        format!("nonconformity:{nc_other}"),
    ] {
        assert!(!values.contains(&refuse.as_str()), "{refuse}");
    }
    let with = |e: Vec<String>| {
        let mut i = Fixture::md_input(&x, "no_progress", &m1, &end_of(&m1));
        i.evidence = e;
        i
    };
    for bad in [
        format!("diary:{review}"),
        format!("diary:{other}"),
        format!("diary:{later}"),
        format!("nonconformity:{nc_other}"),
    ] {
        fd_code(
            f.md_prepare(&x.writer, &c, with(vec![bad])).await,
            "contract_measurement_evidence",
            "Escolha da lista",
        );
    }
    fd_code(
        f.md_prepare(
            &x.writer,
            &c,
            with(vec![format!("diary:{ok}"), format!("diary:{ok}")]),
        )
        .await,
        "contract_measurement_input",
        "duas vezes",
    );
    let chosen = vec![
        format!("diary:{ok}"),
        format!("document:{doc}"),
        format!("nonconformity:{nc}"),
    ];
    f.md_prepare(&x.writer, &c, with(chosen.clone()))
        .await
        .unwrap();
    let id = f.md_row(&c, 1).await.0;
    assert_eq!(
        f.md_count(&format!(
            "SELECT count(*) FROM canteiro.measurement_evidence WHERE measurement_id='{id}'"
        ))
        .await,
        3
    );
    // O banco repete: evidência de outra obra e mudança de contexto com evidência.
    let t = s.company.clone();
    let e = f
        .ct_statement(&t, &x.writer, &format!(
            "INSERT INTO canteiro.measurement_evidence(tenant_id,id,measurement_id,contract_id,work_id,position,kind,diary_id,label,created_by) VALUES('{t}','{}','{id}','{c}','{}',0,'diary','{other}','x x x','{}')",
            Uuid::new_v4(), s.work, x.writer.id
        ))
        .await
        .expect("evidência de outra obra devia ser recusada pelo banco");
    assert!(e.contains("folha do diário é da obra"), "{e}");
    let e = f
        .ct_statement(&t, &x.writer, &format!("UPDATE canteiro.measurements SET contract_id='{b}', version=version+1, updated_by='{}' WHERE id='{id}'", x.writer.id))
        .await
        .expect("mudança de contexto com evidência devia ser recusada pelo banco");
    assert!(e.contains("retirar antes as evidências"), "{e}");
    // Mudar o contrato do rascunho com evidências pede confirmação; o digitado fica.
    let mut moved = with(chosen.clone());
    moved.target = format!("{b}:{}", s.work);
    let row = f.md_row(&c, 1).await;
    let e = f
        .md_save(&x.writer, &c, (&row.0, row.1), moved.clone(), false)
        .await
        .expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), "contract_measurement_context_confirm");
    assert!(
        e.message().contains("3 evidências") && e.message().contains("continua na tela"),
        "{}",
        e.message()
    );
    // Sem Registrar execução na obra de destino, não muda.
    let mut elsewhere = with(chosen.clone());
    elsewhere.target = format!("{b}:{}", s.other_work);
    fd_code(
        f.md_save(&x.writer, &c, (&row.0, row.1), elsewhere, true)
            .await,
        "contract_measurement_denied",
        "Registrar execução",
    );
    // Confirmado: as evidências são conferidas de novo no novo contexto.
    let r = f
        .md_save(&x.writer, &c, (&row.0, row.1), moved, true)
        .await
        .unwrap();
    assert!(
        r.message.contains("movido para o contrato CT-09999")
            && r.message.contains("1 evidência(s)"),
        "{}",
        r.message
    );
    assert_eq!(
        f.sc_text(&format!(
            "SELECT contract_id::text || ' ' || number FROM canteiro.measurements WHERE id='{id}'"
        ))
        .await,
        format!("{b} 1")
    );
    assert_eq!(
        f.sc_text(&format!("SELECT string_agg(kind, ',' ORDER BY position) FROM canteiro.measurement_evidence WHERE measurement_id='{id}' AND contract_id='{b}'")).await,
        "diary,nonconformity"
    );
    assert_eq!(
        f.md_count(&format!(
            "SELECT count(*) FROM canteiro.measurements WHERE contract_id='{c}'"
        ))
        .await,
        0
    );
    assert_eq!(
        f.md_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='contract_measurement_context_changed' AND entity_id IN ('{c}','{b}')")).await,
        2
    );
    // Medição que já foi consolidada não muda de contexto.
    f.md_no_progress(&x, &c, &m1).await;
    f.md_decide(&x.reviewer, &c, "reopen", 1, REASON)
        .await
        .unwrap();
    let row = f.md_row(&c, 1).await;
    let mut back = Fixture::md_input(&x, "no_progress", &m1, &end_of(&m1));
    back.target = format!("{b}:{}", s.work);
    fd_code(
        f.md_save(&x.writer, &c, (&row.0, row.1), back, true).await,
        "contract_measurement_context_locked",
        "já foi consolidada",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn measurement_respects_whole_contract_pause_and_status() {
    Box::pin(measurement_respects_whole_contract_pause_and_status_body()).await;
}

async fn measurement_respects_whole_contract_pause_and_status_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.md_field("md5")).await;
    let (c, s) = (x.c.clone(), &x.d.b.d.s);
    let (m1, m2, m3) = (month(4), month(3), month(2));
    f.md_no_progress(&x, &c, &m1).await;
    let photo = f.pz_photo(s, "Foto fictícia md5").await;
    let term = f.signed_document(s, "Termo fictício md5", true).await;
    f.pz_prepare(&x, "", &m2, &term, &photo).await.unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    f.pz_decide(&x.d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
        .await
        .unwrap();
    assert_eq!(f.ct_detail(&x.d.mgr, &c).await.execution_status, "paused");
    // PA-01: o período inteiro parado não recebe medição financeira; vira Sem avanço.
    let e = f
        .md_prepare(
            &x.writer,
            &c,
            Fixture::md_input(&x, "financial", &m2, &end_of(&m2)),
        )
        .await
        .expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), "contract_measurement_paused");
    assert!(
        e.message().contains("paralisação nº 1")
            && e.message().contains(&br(&m2))
            && e.message().contains("Sem avanço"),
        "{}",
        e.message()
    );
    let v = f.ct_detail(&x.writer, &c).await.measurement;
    assert_eq!(v.form.kind, "no_progress", "a sugestão segue a paralisação");
    f.md_no_progress(&x, &c, &m2).await;
    // Situação Concluído: sem nova capa, com o motivo.
    f.so_replica(&format!(
        "UPDATE canteiro.contracts SET execution_status='completed' WHERE id='{c}'"
    ))
    .await;
    fd_code(
        f.md_prepare(
            &x.writer,
            &c,
            Fixture::md_input(&x, "no_progress", &m3, &end_of(&m3)),
        )
        .await,
        "contract_measurement_status",
        "Em andamento ou Paralisado",
    );
    f.close().await;
}
