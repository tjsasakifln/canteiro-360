//! Issue 30: paralisação, retomada e ajuste de prazo com papéis reais e banco isolado.
//! Cobre os critérios de aceite (paralisação de 3 dias retomada no dia seguinte ao último
//! dia parado conta 3 dias; reenvio não cria outro intervalo nem soma dias; o registro de
//! ajuste aplicado uma vez muda só o prazo formal e nunca a vigência; projeção além da
//! vigência bloqueia a retomada e a consolidação; serviço da frente parada não entra no
//! diário), além de concorrência de duas ordens sobrepostas, chave repetida, versão
//! antiga, empresa errada, troca de identificador e instrução direta pelo papel de
//! execução contra cada guarda do banco. Todos os dados são fictícios, gerados aqui.
use super::*;
use sha2::{Digest, Sha256};

const WHY: &str = "Chuva fictícia contínua alagou a frente de fundação";
const TOLD: &str = "Contratante avisado por ofício fictício nº 12";
const RESUME_WHY: &str = "Frente fictícia drenada e liberada pela fiscalização";
const ADJUST_WHY: &str = "Consolidação fictícia dos dias parados pela chuva";
const IRREGULAR: &str = "Equipe fictícia concretou parte da sapata durante a paralisação";

impl Fixture {
    /// Foto do contrato (categoria Fotografia, imagem PNG) com conteúdo próprio.
    async fn pz_photo(&self, s: &Shop, title: &str) -> String {
        let (d, v, u) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let (t, c, a) = (&s.company, &s.contract, s.admin.id);
        let sha = canteiro_domain::documents::hex(&Sha256::digest(d.as_bytes()));
        self.sql(&format!("
            INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{t}','{d}','{c}','{title}','fotografia','{v}',1,'{a}');
            INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) VALUES('{t}','{v}','{d}',1,'{u}',decode('{sha}','hex'),10,'image/png','foto.png','Foto fictícia','objects/{t}/{sha}','teste','{a}',clock_timestamp());")).await;
        d.to_string()
    }
    #[allow(clippy::too_many_arguments)]
    async fn pz_prepare_cmd(
        &self,
        p: &Person,
        c: &str,
        front: &str,
        start: &str,
        doc: &str,
        photo: &str,
        responsible: &Person,
        percent: &str,
    ) -> ContractCommand {
        ContractCommand::PreparePause {
            context: self.ct_ctx(p).await,
            contract_id: c.into(),
            expected_version: self.ct_detail(p, c).await.version,
            pause: Box::new(PauseInput {
                group_code: front.into(),
                issued_on: start.into(),
                start_on: start.into(),
                estimated_resume_on: String::new(),
                cause: "weather".into(),
                justification: WHY.into(),
                responsible_id: responsible.id.to_string(),
                physical_percent: percent.into(),
                communication: TOLD.into(),
                document_id: doc.into(),
                photos: vec![PausePhotoInput {
                    document_id: photo.into(),
                    caption: "Frente fictícia antes da parada".into(),
                    taken_on: start.into(),
                }],
            }),
        }
    }
    async fn pz_prepare(
        &self,
        x: &Field,
        front: &str,
        start: &str,
        doc: &str,
        photo: &str,
    ) -> Result<ContractResponse, AuthError> {
        let cmd = self
            .pz_prepare_cmd(&x.d.mgr, &x.c, front, start, doc, photo, &x.d.mgr, "42,50")
            .await;
        self.ct_x(&x.d.mgr, cmd).await
    }
    async fn pz_decide_cmd(
        &self,
        p: &Person,
        c: &str,
        act: &str,
        target: (&str, i64),
        reason: &str,
    ) -> ContractCommand {
        ContractCommand::DecidePause {
            context: self.ct_ctx(p).await,
            contract_id: c.into(),
            expected_version: self.ct_detail(p, c).await.version,
            act: act.into(),
            target_id: target.0.into(),
            target_version: target.1,
            reason: reason.into(),
        }
    }
    async fn pz_decide(
        &self,
        p: &Person,
        c: &str,
        act: &str,
        target: (&str, i64),
        reason: &str,
    ) -> Result<ContractResponse, AuthError> {
        let cmd = self.pz_decide_cmd(p, c, act, target, reason).await;
        self.ct_x(p, cmd).await
    }
    /// Identificador e versão do registro vivo mais recente na tabela dada.
    async fn pz_target(&self, table: &str, c: &str) -> (String, i64) {
        let v = self
            .sc_text(&format!(
                "SELECT id::text || ' ' || version FROM canteiro.{table} WHERE contract_id='{c}' ORDER BY created_at DESC LIMIT 1"
            ))
            .await;
        let (id, ver) = v.split_once(' ').unwrap();
        (id.to_owned(), ver.parse().unwrap())
    }
    async fn pz_resume(
        &self,
        x: &Field,
        pause: (&str, i64),
        resume: &str,
        doc: &str,
    ) -> Result<ContractResponse, AuthError> {
        let p = &x.d.mgr;
        let cmd = ContractCommand::PrepareResume {
            context: self.ct_ctx(p).await,
            contract_id: x.c.clone(),
            expected_version: self.ct_detail(p, &x.c).await.version,
            pause_id: pause.0.into(),
            pause_version: pause.1,
            resume: Box::new(ResumeInput {
                issued_on: resume.into(),
                resume_on: resume.into(),
                justification: RESUME_WHY.into(),
                document_id: doc.into(),
                photos: vec![],
            }),
        };
        self.ct_x(p, cmd).await
    }
    async fn pz_adjust(
        &self,
        x: &Field,
        pause: (&str, i64),
        doc: &str,
    ) -> Result<ContractResponse, AuthError> {
        let p = &x.d.mgr;
        let cmd = ContractCommand::PrepareAdjustment {
            context: self.ct_ctx(p).await,
            contract_id: x.c.clone(),
            expected_version: self.ct_detail(p, &x.c).await.version,
            pause_id: pause.0.into(),
            pause_version: pause.1,
            justification: ADJUST_WHY.into(),
            document_id: doc.into(),
        };
        self.ct_x(p, cmd).await
    }
    async fn pz_irregular(
        &self,
        x: &Field,
        pause: (&str, i64),
        on: &str,
    ) -> Result<ContractResponse, AuthError> {
        let p = &x.d.mgr;
        let cmd = ContractCommand::RecordIrregular {
            context: self.ct_ctx(p).await,
            contract_id: x.c.clone(),
            expected_version: self.ct_detail(p, &x.c).await.version,
            pause_id: pause.0.into(),
            pause_version: pause.1,
            occurred_on: on.into(),
            description: IRREGULAR.into(),
            document_id: String::new(),
        };
        self.ct_x(p, cmd).await
    }
    async fn pz_count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
}

#[track_caller]
fn pz_code<T: std::fmt::Debug>(r: Result<T, AuthError>, code: &str, part: &str) {
    let e = r.expect_err("o ato devia ser recusado");
    assert_eq!(e.code(), code, "{}", e.message());
    assert!(e.message().contains(part), "{part}: {}", e.message());
    assert!(!e.message().contains("canteiro."), "{}", e.message());
    assert!(
        !e.message().contains('\u{2014}') && !e.message().contains('\u{2013}'),
        "{}",
        e.message()
    );
}

fn line_of(lines: &[PauseLine], label: &str) -> String {
    lines
        .iter()
        .find(|l| l.label == label)
        .map(|l| l.value.clone())
        .unwrap_or_else(|| panic!("linha {label} ausente: {lines:?}"))
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn pause_resume_and_adjustment_count_once_and_keep_the_validity() {
    Box::pin(pause_resume_and_adjustment_count_once_and_keep_the_validity_body()).await;
}

struct Pz1 {
    st: DiaryStore,
    x: Field,
    apr: Person,
    second: Person,
    term2: String,
    photo2: String,
    early: String,
    w: WorkDiary,
}

fn inbox_of(who: &Person) -> String {
    format!(
        "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_pause' AND status='open' AND recipient_id='{}'",
        who.id
    )
}

#[allow(clippy::too_many_lines)]
async fn pause_resume_and_adjustment_count_once_and_keep_the_validity_body() {
    let f = Fixture::new(10).await;
    let st = DiaryStore::new();
    let x = Box::pin(f.fd_field("pz1", true)).await;
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let work = s.work.clone();
    let apr = f.sc_approver(d, "pz1-aprova-ajuste", true).await;
    let second = f.so_authorizer(d, "pz1-formaliza2").await;
    let term = f
        .signed_document(s, "Termo de paralisação fictício", true)
        .await;
    let term2 = f
        .signed_document(s, "Termo de paralisação fictício 2", true)
        .await;
    let photo = f.pz_photo(s, "Foto fictícia da fundação").await;
    let photo2 = f.pz_photo(s, "Foto fictícia da fundação 2").await;

    // A ficha mostra a seção com o contrato inteiro e a regra versionada.
    let det = f.ct_detail(&d.mgr, &c).await;
    assert!(
        det.pause.available && det.pause.can_prepare,
        "{:?}",
        det.pause
    );
    assert_eq!(det.pause.ruleset, "C360-PARALISACAO-2");
    assert_eq!(det.pause.fronts[0].label, "Contrato inteiro");
    assert!(!f.ct_detail(&d.reader, &c).await.pause.can_prepare);

    // Validações na ordem estável, com o motivo e a saída.
    let reader_try = f
        .pz_prepare_cmd(&d.reader, &c, "", &day(-10), &term, &photo, &d.mgr, "42,50")
        .await;
    error(
        f.ct_x(&d.reader, reader_try).await,
        "contract_manage_denied",
    );
    for doc in ["", d.doc.as_str()] {
        pz_code(
            f.pz_prepare(&x, "", &day(-10), doc, &photo).await,
            "contract_pause_document",
            "documento próprio",
        );
    }
    pz_code(
        f.pz_prepare(&x, "", &day(-21), &term, &photo).await,
        "contract_pause_dates",
        &br(&day(-20)),
    );
    pz_code(
        f.pz_prepare(&x, "", &day(1), &term, &photo).await,
        "contract_pause_input",
        "futuro",
    );
    pz_code(
        f.pz_prepare(&x, "ZZ-inexistente", &day(-10), &term, &photo)
            .await,
        "contract_pause_front",
        "grupo de serviço",
    );
    let bad_percent = f
        .pz_prepare_cmd(&d.mgr, &c, "", &day(-10), &term, &photo, &d.mgr, "100,01")
        .await;
    pz_code(
        f.ct_x(&d.mgr, bad_percent).await,
        "contract_pause_input",
        "de 0 a 100",
    );
    let not_manager = f
        .pz_prepare_cmd(&d.mgr, &c, "", &day(-10), &term, &photo, &d.reader, "42,50")
        .await;
    pz_code(
        f.ct_x(&d.mgr, not_manager).await,
        "contract_pause_responsible",
        "gestor ativo",
    );
    pz_code(
        f.pz_prepare(&x, "", &day(-10), &term, &term2).await,
        "contract_pause_photo",
        "foto",
    );

    // Diário em rascunho no dia que ficará parado, gravado antes da autorização.
    let w = f.fd_work(&x.writer, &work, None).await;
    let early = f
        .fd_create(&x.writer, &st, &work, &day(-8))
        .await
        .unwrap()
        .subject
        .unwrap();
    f.fd_save(
        &x.writer,
        &st,
        &work,
        &early,
        full(&w, &x.writer, "Dia fictício"),
    )
    .await
    .unwrap();

    // Concorrência: duas ordens sobrepostas do contrato inteiro ao mesmo tempo; uma vence.
    let a = f
        .pz_prepare_cmd(&d.mgr, &c, "", &day(-10), &term, &photo, &d.mgr, "42,50")
        .await;
    let b = f
        .pz_prepare_cmd(&d.mgr, &c, "", &day(-9), &term2, &photo2, &d.mgr, "43")
        .await;
    let (ra, rb) = tokio::join!(f.ct_x(&d.mgr, a), f.ct_x(&d.mgr, b));
    assert_eq!(
        [ra.is_ok(), rb.is_ok()].iter().filter(|v| **v).count(),
        1,
        "{ra:?} {rb:?}"
    );
    let (won_first, lost) = if ra.is_ok() { (true, rb) } else { (false, ra) };
    let code = lost.unwrap_err().code().to_owned();
    assert!(
        [
            "contract_pause_overlap",
            "contract_pause_open",
            "version_conflict"
        ]
        .contains(&code.as_str()),
        "{code}"
    );
    assert_eq!(
        f.pz_count(&format!(
            "SELECT count(*) FROM canteiro.contract_pauses WHERE contract_id='{c}'"
        ))
        .await,
        1
    );
    // Segue com a ordem de 10 dias atrás; a outra é descartada se tiver vencido.
    if !won_first {
        let p = f.pz_target("contract_pauses", &c).await;
        f.pz_decide(
            &d.mgr,
            &c,
            "discard_pause",
            (&p.0, p.1),
            "Concorrência fictícia, mantida a outra data",
        )
        .await
        .unwrap();
        let again = f
            .pz_prepare_cmd(&d.mgr, &c, "", &day(-10), &term, &photo, &d.mgr, "42,50")
            .await;
        f.ct_x(&d.mgr, again).await.unwrap();
    }
    let pause = f.pz_target("contract_pauses", &c).await;
    let det = f.ct_detail(&d.formal, &c).await;
    let item = det
        .pause
        .items
        .iter()
        .find(|i| i.id == pause.0)
        .unwrap()
        .clone();
    assert_eq!(item.state, "draft");
    assert_eq!(line_of(&item.lines, "Início"), br(&day(-10)));
    assert_eq!(
        line_of(&item.lines, "Percentual físico executado"),
        "42,50%"
    );
    assert_eq!(det.execution_status, "in_progress");
    // Sobreposição com a ordem em preparação: recusada com o número e a saída.
    pz_code(
        f.pz_prepare(&x, "", &day(-5), &term2, &photo2).await,
        "contract_pause_overlap",
        "paralisação nº",
    );
    // Caixa de pendências: quem formaliza recebe; gestores não.
    assert_eq!(f.pz_count(&inbox_of(&d.formal)).await, 1);
    assert_eq!(f.pz_count(&inbox_of(&d.mgr)).await, 0);
    let k = Pz1 {
        st,
        x,
        apr,
        second,
        term2,
        photo2,
        early,
        w,
    };
    Box::pin(pz1_authorize(&f, &k)).await;
    Box::pin(pz1_resume(&f, &k)).await;
    Box::pin(pz1_adjust(&f, &k)).await;
    f.close().await;
}

#[allow(clippy::too_many_lines)]
async fn pz1_authorize(f: &Fixture, k: &Pz1) {
    let (st, x, apr, second) = (&k.st, &k.x, &k.apr, &k.second);
    let (term2, photo2, early, w) = (&k.term2, &k.photo2, &k.early, &k.w);
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let work = s.work.clone();
    let _ = (st, apr, second, term2, photo2, early, w, s, &work);
    let pause = f.pz_target("contract_pauses", &c).await;
    // Autorização: gestor não autoriza; sem Formalizar também não; versão antiga e ato
    // trocado são recusados.
    pz_code(
        f.pz_decide(&d.mgr, &c, "authorize_pause", (&pause.0, pause.1), "")
            .await,
        "contract_pause_denied",
        "Formalizar contrato",
    );
    pz_code(
        f.pz_decide(&d.reader, &c, "authorize_pause", (&pause.0, pause.1), "")
            .await,
        "contract_pause_denied",
        "Formalizar contrato",
    );
    pz_code(
        f.pz_decide(
            &d.formal,
            &c,
            "authorize_pause",
            (&pause.0, pause.1 + 1),
            "",
        )
        .await,
        "version_conflict",
        "continua na tela",
    );
    pz_code(
        f.pz_decide(&d.formal, &c, "authorize_resume", (&pause.0, pause.1), "")
            .await,
        "contract_pause_missing",
        "soma dias",
    );
    // Mesma chave duas vezes ao mesmo tempo: um efeito, a mesma resposta.
    let cmd = f
        .pz_decide_cmd(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
        .await;
    let key = Uuid::new_v4();
    let (r1, r2) = tokio::join!(
        f.ct_keyed(&d.formal, cmd.clone(), key),
        f.ct_keyed(&d.formal, cmd.clone(), key)
    );
    let (r1, r2) = (r1.unwrap(), r2.unwrap());
    assert_eq!(r1.message, r2.message);
    assert!(
        r1.message.contains("passou para Paralisado"),
        "{}",
        r1.message
    );
    assert!(
        r1.message.contains("A vigência não mudou"),
        "{}",
        r1.message
    );
    // Outra pessoa repetindo depois: a ordem não está mais em preparação.
    pz_code(
        f.pz_decide(second, &c, "authorize_pause", (&pause.0, pause.1), "")
            .await,
        "contract_pause_missing",
        "não cria outro intervalo",
    );
    assert_eq!(
        f.pz_count(&format!(
            "SELECT count(*) FROM canteiro.contract_status_events WHERE contract_id='{c}' AND to_state='paused'"
        ))
        .await,
        1
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_status, "paused");
    assert!(!det.pause.can_prepare);
    assert!(
        det.pause.prepare_blocker.contains("ordem de retomada"),
        "{}",
        det.pause.prepare_blocker
    );
    assert_eq!(f.pz_count(&inbox_of(&d.formal)).await, 0);
    pz_code(
        f.pz_prepare(x, "", &day(-3), term2, photo2).await,
        "contract_pause_status",
        "retomada",
    );

    // Diário: o serviço da frente parada não é oferecido nem aceito no dia parado; o rascunho
    // gravado antes não segue para conferência; dia anterior ao início segue livre.
    let detail = f.fd_work(&x.writer, &work, Some(early)).await;
    assert!(detail.services.is_empty(), "{:?}", detail.services);
    fd_code(
        f.fd_step(&x.writer, st, &work, early, "submit", "").await,
        "field_diary_service_paused",
        "paralisação nº 1",
    );
    let late = f
        .fd_create(&x.writer, st, &work, &day(-9))
        .await
        .unwrap()
        .subject
        .unwrap();
    fd_code(
        f.fd_save(
            &x.writer,
            st,
            &work,
            &late,
            full(w, &x.writer, "Dia fictício"),
        )
        .await,
        "field_diary_service_paused",
        "ocorrência de execução irregular",
    );
    let before = f
        .fd_create(&x.writer, st, &work, &day(-11))
        .await
        .unwrap()
        .subject
        .unwrap();
    f.fd_save(
        &x.writer,
        st,
        &work,
        &before,
        full(w, &x.writer, "Dia fictício"),
    )
    .await
    .unwrap();
    // Ato administrativo continua: ocorrência de execução irregular, sem liberar cobrança.
    let pause = f.pz_target("contract_pauses", &c).await;
    pz_code(
        f.pz_irregular(x, (&pause.0, pause.1), &day(-11)).await,
        "contract_irregular_date",
        "dentro do intervalo",
    );
    let r = f
        .pz_irregular(x, (&pause.0, pause.1), &day(-9))
        .await
        .unwrap();
    assert!(
        r.message
            .contains("não autoriza o fato nem libera cobrança"),
        "{}",
        r.message
    );
}

#[allow(clippy::too_many_lines)]
async fn pz1_resume(f: &Fixture, k: &Pz1) {
    let (st, x, apr, second) = (&k.st, &k.x, &k.apr, &k.second);
    let (term2, photo2, early, w) = (&k.term2, &k.photo2, &k.early, &k.w);
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let work = s.work.clone();
    let _ = (st, apr, second, term2, photo2, early, w, s, &work);
    let pause = f.pz_target("contract_pauses", &c).await;
    // Retomada: a data da retomada já é de execução; 10 dias atrás até 7 dias atrás são 3.
    let resume_doc = f
        .signed_document(s, "Ordem de retomada fictícia", true)
        .await;
    pz_code(
        f.pz_resume(x, (&pause.0, pause.1), &day(-10), &resume_doc)
            .await,
        "contract_pause_input",
        "depois do início",
    );
    pz_code(
        f.pz_resume(x, (&pause.0, pause.1 + 1), &day(-7), &resume_doc)
            .await,
        "version_conflict",
        "continua na tela",
    );
    let r = f
        .pz_resume(x, (&pause.0, pause.1), &day(-7), &resume_doc)
        .await
        .unwrap();
    assert!(
        r.message.contains("com 3 dias de paralisação"),
        "{}",
        r.message
    );
    pz_code(
        f.pz_resume(x, (&pause.0, pause.1), &day(-6), &resume_doc)
            .await,
        "contract_resume_open",
        "Já há ordem de retomada",
    );
    let resume = f.pz_target("contract_resume_orders", &c).await;
    pz_code(
        f.pz_decide(&d.mgr, &c, "authorize_resume", (&resume.0, resume.1), "")
            .await,
        "contract_pause_denied",
        "Formalizar contrato",
    );
    let cmd = f
        .pz_decide_cmd(&d.formal, &c, "authorize_resume", (&resume.0, resume.1), "")
        .await;
    let key = Uuid::new_v4();
    let r = f.ct_keyed(&d.formal, cmd.clone(), key).await.unwrap();
    assert!(r.message.contains("durou 3 dias corridos"), "{}", r.message);
    assert!(
        r.message.contains("voltou para Em andamento"),
        "{}",
        r.message
    );
    // Repetir com a mesma chave devolve a resposta registrada; com outra, é recusado.
    let again = f.ct_keyed(&d.formal, cmd, key).await.unwrap();
    assert_eq!(again.message, r.message);
    pz_code(
        f.pz_decide(second, &c, "authorize_resume", (&resume.0, resume.1), "")
            .await,
        "contract_pause_missing",
        "soma dias",
    );
    let pause = f.pz_target("contract_pauses", &c).await;
    pz_code(
        f.pz_resume(x, (&pause.0, pause.1), &day(-6), &resume_doc)
            .await,
        "contract_pause_resumed",
        "não cria outro intervalo",
    );
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_status, "in_progress");
    let front = &det.pause.fronts[0];
    assert_eq!(
        line_of(&front.lines, "Dias de paralisação retomados"),
        "3 dias"
    );
    assert_eq!(
        line_of(&front.lines, "Dias ainda não consolidados"),
        "3 dias"
    );
    assert_eq!(
        f.pz_count(&format!(
            "SELECT count(*) FROM canteiro.contract_status_events WHERE contract_id='{c}' AND to_state='in_progress'"
        ))
        .await,
        2
    );
}

#[allow(clippy::too_many_lines)]
async fn pz1_adjust(f: &Fixture, k: &Pz1) {
    let (st, x, apr, second) = (&k.st, &k.x, &k.apr, &k.second);
    let (term2, photo2, early, w) = (&k.term2, &k.photo2, &k.early, &k.w);
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let work = s.work.clone();
    let _ = (st, apr, second, term2, photo2, early, w, s, &work);
    let pause = f.pz_target("contract_pauses", &c).await;
    // Registro de ajuste: término formal mais 3 dias, uma única vez; a vigência não muda.
    let so_end = f
        .sc_text(&format!(
            "SELECT end_date::text FROM canteiro.contract_start_orders WHERE contract_id='{c}' AND state='authorized'"
        ))
        .await;
    let new_end = plus_days(&so_end, 3);
    let valid_to = f
        .sc_text(&format!(
            "SELECT valid_to::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await;
    let adj_doc = f
        .signed_document(s, "Registro de ajuste fictício", true)
        .await;
    let r = f.pz_adjust(x, (&pause.0, pause.1), &adj_doc).await.unwrap();
    assert!(r.message.contains("3 dias"), "{}", r.message);
    assert!(r.message.contains(&br(&new_end)), "{}", r.message);
    assert!(r.message.contains("A vigência não muda"), "{}", r.message);
    pz_code(
        f.pz_adjust(x, (&pause.0, pause.1), &adj_doc).await,
        "contract_adjustment_open",
        "não soma os dias",
    );
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    for p in [&d.mgr, &d.formal] {
        pz_code(
            f.pz_decide(p, &c, "approve_adjustment", (&adj.0, adj.1), "")
                .await,
            "contract_adjustment_denied",
            "Aprovar alteração",
        );
    }
    f.pz_decide(apr, &c, "approve_adjustment", (&adj.0, adj.1), "")
        .await
        .unwrap();
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    pz_code(
        f.pz_decide(&d.mgr, &c, "apply_adjustment", (&adj.0, adj.1), "")
            .await,
        "contract_adjustment_schedule",
        "seção Cronograma",
    );
    // Reprogramação do cronograma com o novo término do registro aprovado.
    let start = CivilDate::from_str(&day(-20)).unwrap().as_naive_date();
    let from = start
        .checked_add_months(chrono::Months::new(1))
        .unwrap()
        .to_string();
    let addendum = f
        .signed_document(s, "Instrumento fictício do novo término", true)
        .await;
    f.sc_open(&d.mgr, &c, &new_end, &from, REASON, &addendum, MEMORY)
        .await
        .unwrap();
    f.sc_group(&d.mgr, &c, 1, vec![], true).await.unwrap();
    f.sc_approve(apr, &c, 1).await.unwrap();
    // Duas aplicações ao mesmo tempo: uma aplica; a outra não soma os dias.
    let cmd = f
        .pz_decide_cmd(&d.mgr, &c, "apply_adjustment", (&adj.0, adj.1), "")
        .await;
    let cmd2 = f
        .pz_decide_cmd(&d.mgr, &c, "apply_adjustment", (&adj.0, adj.1), "")
        .await;
    let (ra, rb) = tokio::join!(f.ct_x(&d.mgr, cmd), f.ct_x(&d.mgr, cmd2));
    assert_eq!(
        [ra.is_ok(), rb.is_ok()].iter().filter(|v| **v).count(),
        1,
        "{ra:?} {rb:?}"
    );
    let won = ra.or(rb).unwrap();
    assert!(won.message.contains(&br(&new_end)), "{}", won.message);
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    let third = f
        .pz_decide(&d.mgr, &c, "apply_adjustment", (&adj.0, adj.1), "")
        .await;
    // Revisão 030, I4: o efeito é conferido antes do código da recusa. Com as defesas
    // desligadas juntas, a terceira tentativa aplicaria de novo e a contagem chegaria a 2.
    assert_eq!(
        f.pz_count(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE entity_id='{c}' AND action='contract_term_adjustment_applied'"
        ))
        .await,
        1,
        "o registro de ajuste é aplicado uma única vez"
    );
    pz_code(third, "contract_adjustment_applied", "não soma os dias");
    let det = f.ct_detail(&d.mgr, &c).await;
    let front = &det.pause.fronts[0];
    assert_eq!(
        line_of(&front.lines, "Prazo formal da execução"),
        br(&new_end)
    );
    assert_eq!(
        line_of(&front.lines, "Dias ainda não consolidados"),
        "0 dias"
    );
    assert_eq!(
        f.sc_text(&format!(
            "SELECT valid_to::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await,
        valid_to,
        "a vigência não muda"
    );
    // Histórico com os novos eventos, rótulos e papel de quem revisa.
    let events = f
        .pz_count(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE entity_id='{c}' AND action IN ('contract_pause_prepared','contract_pause_authorized','contract_pause_irregular_recorded','contract_resume_prepared','contract_resume_authorized','contract_term_adjustment_prepared','contract_term_adjustment_approved','contract_term_adjustment_applied')"
        ))
        .await;
    assert!(events >= 8, "{events}");
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn pause_front_validity_company_swap_and_database_guards() {
    Box::pin(pause_front_validity_company_swap_and_database_guards_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn pause_front_validity_company_swap_and_database_guards_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.fd_field("pz2", false)).await;
    let other = Box::pin(f.fd_field("pz3", true)).await;
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let t = s.company.clone();
    // Vigência curta: termina 2 dias depois do término da execução.
    let start_iso = day(-20);
    let start = CivilDate::from_str(&start_iso).unwrap().as_naive_date();
    let exec_end = start
        .checked_add_months(chrono::Months::new(12))
        .unwrap()
        .to_string();
    let valid_to = plus_days(&exec_end, 2);
    f.sql(&format!(
        "UPDATE canteiro.contracts SET valid_to='{valid_to}' WHERE id='{c}'"
    ))
    .await;
    f.fd_start(d, &c, "pz2").await;
    let det = f.ct_detail(&d.mgr, &c).await;
    let group = det.pause.groups[1].value.clone();
    let term = f.signed_document(s, "Termo de frente fictício", true).await;
    let term2 = f
        .signed_document(s, "Termo de frente fictício 2", true)
        .await;
    let photo = f.pz_photo(s, "Foto fictícia do grupo").await;

    // Instrução direta pelo papel de execução: só gestor ativo, nunca autoautorização.
    let insert = |by: &Person, start: &str, document: &str| {
        format!(
            "INSERT INTO canteiro.contract_pauses(tenant_id,id,contract_id,number,state,group_code,group_title,issued_on,start_on,cause,justification,responsible_id,physical_percent,communication,document_id,document_version_id,document_sha256,contract_version,formal_end_on,valid_to,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}',0,'draft',NULL,NULL,'{start}','{start}','weather','{WHY}','{0}',10,'{TOLD}',d.id,d.current_version_id,v.sha256,0,NULL,NULL,'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{document}'",
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &d.formal, &insert(&d.formal, &day(-10), &term))
            .await,
        "Só gestor ativo",
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert(&d.mgr, &day(-25), &term))
            .await,
        "início da execução",
    );
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert(&d.mgr, &day(-10), &d.doc))
            .await,
        "documento próprio",
    );

    // Frente parcial: o contrato segue Em andamento; outra do mesmo grupo e a do contrato
    // inteiro se sobrepõem.
    f.pz_prepare(&x, &group, &day(-10), &term, &photo)
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    refused_with(
        f.ct_statement(&t, &d.mgr, &insert(&d.mgr, &day(-8), &term2))
            .await,
        "se sobrepõe",
    );
    pz_code(
        f.pz_prepare(&x, "", &day(-8), &term2, &photo).await,
        "contract_pause_overlap",
        "contrato inteiro alcança todos os grupos",
    );
    // O gestor não se autoautoriza pelo banco.
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "UPDATE canteiro.contract_pauses SET state='paused', version=version+1, updated_by='{0}' WHERE id='{1}'",
                d.mgr.id, pause.0
            ),
        )
        .await,
        "",
    );
    Box::pin(pz2_validity(&f, &x, &other, &valid_to)).await;
    f.close().await;
}

#[allow(clippy::too_many_lines)]
async fn pz2_validity(f: &Fixture, x: &Field, other: &Field, valid_to: &str) {
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let t = s.company.clone();
    let group = f.ct_detail(&d.mgr, &c).await.pause.groups[1].value.clone();
    let pause = f.pz_target("contract_pauses", &c).await;
    // Empresa errada e troca de identificador.
    let foreign = f
        .pz_decide_cmd(
            &other.d.formal,
            &other.c,
            "authorize_pause",
            (&pause.0, pause.1),
            "",
        )
        .await;
    pz_code(
        f.ct_x(&other.d.formal, foreign).await,
        "contract_pause_missing",
        "Atualize a página",
    );
    let mixed = ContractCommand::DecidePause {
        context: f.ct_ctx(&other.d.formal).await,
        contract_id: c.clone(),
        expected_version: f.ct_detail(&d.mgr, &c).await.version,
        act: "authorize_pause".into(),
        target_id: pause.0.clone(),
        target_version: pause.1,
        reason: String::new(),
    };
    let e = f.ct_x(&other.d.formal, mixed).await.unwrap_err();
    assert!(
        ["context_changed", "contract_unavailable"].contains(&e.code()),
        "{}",
        e.code()
    );
    f.pz_decide(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
        .await
        .unwrap();
    let det = f.ct_detail(&d.mgr, &c).await;
    assert_eq!(det.execution_status, "in_progress");
    let front = det
        .pause
        .fronts
        .iter()
        .find(|fr| fr.label.contains(&group))
        .unwrap();
    assert_eq!(front.state_label, "Paralisada");
    // Paralisação aberta há 10 dias: a projeção provisória já passa da vigência e a ficha
    // explica que ampliar a vigência depende de aditivo, sem oferecer saída inexistente.
    assert!(front.beyond_validity, "{front:?}");
    let note = line_of(&front.lines, "Vigência");
    assert!(note.contains("depende de aditivo"), "{note}");
    assert!(note.contains("ainda não existe"), "{note}");
    // Revisão 030, I3: a frente não oferece "Para retomar" quando retomar hoje é recusado.
    assert!(
        front.lines.iter().all(|l| l.label != "Para retomar"),
        "{front:?}"
    );
    let way = line_of(&front.lines, "Retomada");
    assert!(
        way.contains("aditivo") && way.contains("etapa posterior"),
        "{way}"
    );
    assert!(!way.contains("issue") && !way.contains("decisão"), "{way}");
    // Revisão 030, I1: a paralisação do grupo não para o contrato inteiro.
    let whole = &det.pause.fronts[0];
    assert_eq!(whole.label, "Contrato inteiro");
    assert_eq!(whole.state_label, "Em execução", "{whole:?}");
    assert!(!whole.beyond_validity, "{whole:?}");
    assert!(
        whole
            .lines
            .iter()
            .all(|l| l.label != "Paralisação em aberto"),
        "{whole:?}"
    );
    assert_eq!(
        line_of(&whole.lines, "Dias de paralisação retomados"),
        "0 dias"
    );

    // Retomada que passaria da vigência: bloqueada na aplicação e no banco.
    let pause = f.pz_target("contract_pauses", &c).await;
    let resume_doc = f
        .signed_document(s, "Retomada fictícia do grupo", true)
        .await;
    pz_code(
        f.pz_resume(x, (&pause.0, pause.1 + 1), &day(-7), &resume_doc)
            .await,
        "version_conflict",
        "continua na tela",
    );
    pz_code(
        f.pz_resume(x, (&pause.0, pause.1), &day(-7), &resume_doc)
            .await,
        "contract_pause_beyond_validity",
        "ampliar a vigência depende de aditivo",
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_resume_orders(tenant_id,id,contract_id,pause_id,number,state,issued_on,resume_on,justification,document_id,document_version_id,document_sha256,contract_version,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}','{1}',0,'draft','{2}','{2}','{RESUME_WHY}',d.id,d.current_version_id,v.sha256,0,'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{resume_doc}'",
                d.mgr.id,
                pause.0,
                day(-7)
            ),
        )
        .await,
        "depende de aditivo",
    );
    // Retomada de 2 dias cabe na vigência; o ajuste de 2 dias termina no fim da vigência.
    f.pz_resume(x, (&pause.0, pause.1), &day(-8), &resume_doc)
        .await
        .unwrap();
    let resume = f.pz_target("contract_resume_orders", &c).await;
    f.pz_decide(&d.formal, &c, "authorize_resume", (&resume.0, resume.1), "")
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    // Ocorrência com cobrança liberada não existe, nem pela instrução direta.
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_pause_occurrences(tenant_id,id,contract_id,pause_id,number,occurred_on,description,billing_released,created_by) VALUES('{t}',gen_random_uuid(),'{c}','{1}',0,'{2}','{IRREGULAR}',true,'{0}')",
                d.mgr.id,
                pause.0,
                day(-9)
            ),
        )
        .await,
        "",
    );
    // Nada é apagado.
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "DELETE FROM canteiro.contract_pauses WHERE id='{}'",
                pause.0
            ),
        )
        .await,
        "",
    );
    // Paralisação parcial: só a frente acumula os dias; o contrato inteiro não.
    let fronts = f.ct_detail(&d.mgr, &c).await.pause.fronts;
    let whole = &fronts[0];
    let part = fronts.iter().find(|fr| fr.label.contains(&group)).unwrap();
    assert_eq!(
        line_of(&whole.lines, "Dias ainda não consolidados"),
        "0 dias"
    );
    assert_eq!(
        line_of(&part.lines, "Dias ainda não consolidados"),
        "2 dias"
    );
    let adj_doc = f.signed_document(s, "Ajuste fictício do grupo", true).await;
    let r = f.pz_adjust(x, (&pause.0, pause.1), &adj_doc).await.unwrap();
    assert!(r.message.contains(&br(valid_to)), "{}", r.message);
    let apr = f.sc_approver(d, "pz2-aprova-ajuste", true).await;
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    f.pz_decide(&apr, &c, "approve_adjustment", (&adj.0, adj.1), "")
        .await
        .unwrap();
    let from = CivilDate::from_str(&day(-20))
        .unwrap()
        .as_naive_date()
        .checked_add_months(chrono::Months::new(1))
        .unwrap()
        .to_string();
    let addendum = f
        .signed_document(s, "Instrumento fictício do grupo", true)
        .await;
    f.sc_open(&d.mgr, &c, valid_to, &from, REASON, &addendum, MEMORY)
        .await
        .unwrap();
    f.sc_group(&d.mgr, &c, 1, vec![], true).await.unwrap();
    f.sc_approve(&apr, &c, 1).await.unwrap();
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    f.pz_decide(&d.mgr, &c, "apply_adjustment", (&adj.0, adj.1), "")
        .await
        .unwrap();
    let exec_end: String = f
        .sc_text(&format!(
            "SELECT end_date::text FROM canteiro.contract_start_orders WHERE contract_id='{c}' AND state='authorized'"
        ))
        .await;
    let fronts = f.ct_detail(&d.mgr, &c).await.pause.fronts;
    let part = fronts.iter().find(|fr| fr.label.contains(&group)).unwrap();
    assert_eq!(
        line_of(&fronts[0].lines, "Prazo formal da execução"),
        br(&exec_end),
        "a paralisação parcial não prorroga o contrato inteiro"
    );
    assert_eq!(
        line_of(&part.lines, "Prazo formal da execução"),
        br(valid_to)
    );
    assert_eq!(
        f.sc_text(&format!(
            "SELECT valid_to::text FROM canteiro.contracts WHERE id='{c}'"
        ))
        .await,
        valid_to
    );
    // Revisão 030, I1: depois da retomada do grupo, o contrato inteiro não soma os dias dele.
    assert_eq!(
        line_of(&fronts[0].lines, "Dias de paralisação retomados"),
        "0 dias"
    );
    Box::pin(pz2_reach_group_first(f, x, &group, valid_to)).await;
}

/// Revisão 030, B1, ordem "grupo primeiro": o grupo já está no fim da vigência pelo próprio
/// ajuste; a paralisação de 1 dia do contrato inteiro caberia na frente do contrato inteiro,
/// mas leva o grupo além da vigência. A retomada é recusada na aplicação e no banco, com o
/// grupo na mensagem.
async fn pz2_reach_group_first(f: &Fixture, x: &Field, group: &str, valid_to: &str) {
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let t = s.company.clone();
    let term = f
        .signed_document(s, "Termo fictício do contrato inteiro", true)
        .await;
    let photo = f.pz_photo(s, "Foto fictícia do contrato inteiro").await;
    f.pz_prepare(x, "", &day(-6), &term, &photo).await.unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    f.pz_decide(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    let resume_doc = f
        .signed_document(s, "Retomada fictícia do contrato inteiro", true)
        .await;
    let r = f
        .pz_resume(x, (&pause.0, pause.1), &day(-5), &resume_doc)
        .await;
    pz_code(
        r,
        "contract_pause_beyond_validity",
        &format!("do grupo {group}, {}", br(&plus_days(valid_to, 1))),
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_resume_orders(tenant_id,id,contract_id,pause_id,number,state,issued_on,resume_on,justification,document_id,document_version_id,document_sha256,contract_version,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}','{1}',0,'draft','{2}','{2}','{RESUME_WHY}',d.id,d.current_version_id,v.sha256,0,'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{resume_doc}'",
                d.mgr.id,
                pause.0,
                day(-5)
            ),
        )
        .await,
        &format!("do grupo {group}"),
    );
    // A frente do contrato inteiro, sozinha, caberia: a recusa vem do grupo.
    let fronts = f.ct_detail(&d.mgr, &c).await.pause.fronts;
    let item = f.ct_detail(&d.mgr, &c).await.pause.items[0].clone();
    assert!(!item.can_resume, "{item:?}");
    assert!(
        item.resume_blocker.contains(&format!("do grupo {group}")),
        "{}",
        item.resume_blocker
    );
    assert_eq!(fronts[0].state_label, "Paralisada");
}

/// Revisão 030: alcance na ordem "contrato inteiro primeiro" (B1), registro aprovado usado
/// na reprogramação (M1), pendência de aplicar (M7) e segregação real de quem decide (I5).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn pause_reach_whole_first_segregation_and_used_adjustment() {
    Box::pin(pause_reach_whole_first_segregation_and_used_adjustment_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn pause_reach_whole_first_segregation_and_used_adjustment_body() {
    let f = Fixture::new(10).await;
    let x = Box::pin(f.fd_field("pz4", false)).await;
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let t = s.company.clone();
    let start = CivilDate::from_str(&day(-20)).unwrap().as_naive_date();
    let exec_end = start
        .checked_add_months(chrono::Months::new(12))
        .unwrap()
        .to_string();
    let valid_to = plus_days(&exec_end, 2);
    f.sql(&format!(
        "UPDATE canteiro.contracts SET valid_to='{valid_to}' WHERE id='{c}'"
    ))
    .await;
    f.fd_start(d, &c, "pz4").await;
    let group = f.ct_detail(&d.mgr, &c).await.pause.groups[1].value.clone();
    let photo = f.pz_photo(s, "Foto fictícia pz4").await;

    // I5: pessoas que não decidem, cada uma por um motivo.
    let both = f.so_authorizer(d, "pz4-gere-e-formaliza").await;
    f.grant_on(
        s,
        &s.contract,
        &both,
        Role::Manager,
        vec![Action::ManageContract],
        "0",
    )
    .await;
    let former = f.so_authorizer(d, "pz4-geriu").await;
    f.grant_on(
        s,
        &s.contract,
        &former,
        Role::Manager,
        vec![Action::ManageContract],
        "0",
    )
    .await;
    let manage = f.so_grant(&former, &s.contract, "manage_contract").await;
    f.sql(&format!(
        "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(), version=version+1 WHERE id='{manage}'"
    ))
    .await;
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
    let deputy = f.person("pz4-delegada", true).await;
    f.join_access_company(&s.admin, &deputy, &s.company).await;
    f.so_delegate(&d.mgr2, &mgr2_grant, &deputy).await;
    let deputy_grant = f.so_grant(&deputy, &s.contract, "formalize_contract").await;

    // Revisão 030, I3 e M5: emissão da paralisação antes do início da execução é recusada
    // na aplicação e no banco, com a data do início.
    let term = f.signed_document(s, "Termo fictício pz4", true).await;
    let mut early = f
        .pz_prepare_cmd(&d.mgr, &c, "", &day(-10), &term, &photo, &d.mgr, "10")
        .await;
    if let ContractCommand::PreparePause { pause, .. } = &mut early {
        pause.issued_on = day(-21);
    }
    pz_code(
        f.ct_x(&d.mgr, early).await,
        "contract_pause_dates",
        &format!("não antecede o início da execução, {}", br(&day(-20))),
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_pauses(tenant_id,id,contract_id,number,state,group_code,group_title,issued_on,start_on,cause,justification,responsible_id,physical_percent,communication,document_id,document_version_id,document_sha256,contract_version,formal_end_on,valid_to,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}',0,'draft',NULL,NULL,'{1}','{2}','weather','{WHY}','{0}',10,'{TOLD}',d.id,d.current_version_id,v.sha256,0,NULL,NULL,'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{term}'",
                d.mgr.id,
                day(-21),
                day(-10)
            ),
        )
        .await,
        "não antecede o início da execução",
    );
    // Paralisação de 1 dia do contrato inteiro.
    f.pz_prepare(&x, "", &day(-10), &term, &photo)
        .await
        .unwrap();
    // Revisão 030, M2: a preparação registra quem responde pela paralisação.
    assert_eq!(
        f.sc_text(&format!(
            "SELECT after->>'responsavel_paralisacao' FROM canteiro.audit_events WHERE entity_id='{c}' AND action='contract_pause_prepared' ORDER BY sequence DESC LIMIT 1"
        ))
        .await,
        d.mgr.email
    );
    let pause = f.pz_target("contract_pauses", &c).await;
    for p in [&both, &former, &deputy, &d.mgr2] {
        pz_code(
            f.pz_decide(p, &c, "authorize_pause", (&pause.0, pause.1), "")
                .await,
            "contract_pause_conflict",
            "geriu",
        );
    }
    // No banco, com o vínculo vigente da pessoa delegada: a segregação recusa.
    refused_with(
        f.ct_statement(
            &t,
            &deputy,
            &format!(
                "UPDATE canteiro.contract_pauses SET state='paused', authorized_by='{0}', authorization_grant_id='{deputy_grant}', authorization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{deputy_grant}'), version=version+1, updated_by='{0}' WHERE id='{1}'",
                deputy.id, pause.0
            ),
        )
        .await,
        "ligado a essas pessoas por delegação",
    );
    refused_with(
        f.ct_statement(
            &t,
            &former,
            &format!(
                "UPDATE canteiro.contract_pauses SET state='paused', authorized_by='{0}', authorization_grant_id='{1}', authorization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{1}'), version=version+1, updated_by='{0}' WHERE id='{2}'",
                former.id,
                f.so_grant(&former, &s.contract, "formalize_contract").await,
                pause.0
            ),
        )
        .await,
        "gere ou geriu",
    );
    f.pz_decide(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    let resume_doc = f.signed_document(s, "Retomada fictícia pz4", true).await;
    // I3 e M5: emissão da retomada antes do início da paralisação é recusada.
    let early = ContractCommand::PrepareResume {
        context: f.ct_ctx(&d.mgr).await,
        contract_id: c.clone(),
        expected_version: f.ct_detail(&d.mgr, &c).await.version,
        pause_id: pause.0.clone(),
        pause_version: pause.1,
        resume: Box::new(ResumeInput {
            issued_on: day(-11),
            resume_on: day(-9),
            justification: RESUME_WHY.into(),
            document_id: resume_doc.clone(),
            photos: vec![],
        }),
    };
    pz_code(
        f.ct_x(&d.mgr, early).await,
        "contract_pause_input",
        "entre o início da paralisação e hoje",
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "INSERT INTO canteiro.contract_resume_orders(tenant_id,id,contract_id,pause_id,number,state,issued_on,resume_on,justification,document_id,document_version_id,document_sha256,contract_version,created_by,updated_by) SELECT '{t}',gen_random_uuid(),'{c}','{1}',0,'draft','{2}','{3}','{RESUME_WHY}',d.id,d.current_version_id,v.sha256,0,'{0}','{0}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{resume_doc}'",
                d.mgr.id,
                pause.0,
                day(-11),
                day(-9)
            ),
        )
        .await,
        "entre o início da paralisação",
    );
    f.pz_resume(&x, (&pause.0, pause.1), &day(-9), &resume_doc)
        .await
        .unwrap();
    let resume = f.pz_target("contract_resume_orders", &c).await;
    // A pessoa que já geriu também não autoriza a retomada.
    pz_code(
        f.pz_decide(&former, &c, "authorize_resume", (&resume.0, resume.1), "")
            .await,
        "contract_pause_conflict",
        "geriu",
    );
    f.pz_decide(&d.formal, &c, "authorize_resume", (&resume.0, resume.1), "")
        .await
        .unwrap();
    // Ajuste do contrato inteiro: 1 dia, término formal exec_end + 1.
    let pause = f.pz_target("contract_pauses", &c).await;
    let adj_doc = f.signed_document(s, "Ajuste fictício pz4", true).await;
    f.pz_adjust(&x, (&pause.0, pause.1), &adj_doc)
        .await
        .unwrap();
    let apr = f.sc_approver(d, "pz4-aprova-ajuste", true).await;
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    f.pz_decide(&apr, &c, "approve_adjustment", (&adj.0, adj.1), "")
        .await
        .unwrap();
    // M7: a gestão ativa recebe a pendência de aplicar.
    let task = |who: &Person| {
        format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_pause' AND category='task' AND status='open' AND recipient_id='{}'",
            who.id
        )
    };
    assert_eq!(f.pz_count(&task(&d.mgr)).await, 1);
    assert_eq!(f.pz_count(&task(&apr)).await, 0);
    let new_end = plus_days(&exec_end, 1);
    let from = start
        .checked_add_months(chrono::Months::new(1))
        .unwrap()
        .to_string();
    let addendum = f.signed_document(s, "Instrumento fictício pz4", true).await;
    f.sc_open(&d.mgr, &c, &new_end, &from, REASON, &addendum, MEMORY)
        .await
        .unwrap();
    f.sc_group(&d.mgr, &c, 1, vec![], true).await.unwrap();
    f.sc_approve(&apr, &c, 1).await.unwrap();
    // M1: o registro aprovado que sustentou a reprogramação não é descartado.
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    pz_code(
        f.pz_decide(
            &d.mgr,
            &c,
            "discard_adjustment",
            (&adj.0, adj.1),
            "Descarte fictício depois da reprogramação",
        )
        .await,
        "contract_adjustment_used",
        "Aplique o registro",
    );
    refused_with(
        f.ct_statement(
            &t,
            &d.mgr,
            &format!(
                "UPDATE canteiro.contract_term_adjustments SET state='discarded', discarded_by='{0}', discard_reason='Descarte fictício direto', version=version+1, updated_by='{0}' WHERE id='{1}'",
                d.mgr.id, adj.0
            ),
        )
        .await,
        "não é descartado",
    );
    f.pz_decide(&d.mgr, &c, "apply_adjustment", (&adj.0, adj.1), "")
        .await
        .unwrap();
    assert_eq!(f.pz_count(&task(&d.mgr)).await, 0);

    // B1, ordem "contrato inteiro primeiro": o grupo herda o dia do contrato inteiro. Dois
    // dias no grupo passariam da vigência (recusado, com o grupo); um dia cabe.
    let term2 = f.signed_document(s, "Termo fictício pz4 grupo", true).await;
    f.pz_prepare(&x, &group, &day(-8), &term2, &photo)
        .await
        .unwrap();
    let gp = f.pz_target("contract_pauses", &c).await;
    f.pz_decide(&d.formal, &c, "authorize_pause", (&gp.0, gp.1), "")
        .await
        .unwrap();
    let gp = f.pz_target("contract_pauses", &c).await;
    let gdoc = f
        .signed_document(s, "Retomada fictícia pz4 grupo", true)
        .await;
    pz_code(
        f.pz_resume(&x, (&gp.0, gp.1), &day(-6), &gdoc).await,
        "contract_pause_beyond_validity",
        &format!("do grupo {group}, {}", br(&plus_days(&exec_end, 3))),
    );
    f.pz_resume(&x, (&gp.0, gp.1), &day(-7), &gdoc)
        .await
        .unwrap();
    let fronts = f.ct_detail(&d.mgr, &c).await.pause.fronts;
    let part = fronts.iter().find(|fr| fr.label.contains(&group)).unwrap();
    assert_eq!(
        line_of(&part.lines, "Prazo formal da execução"),
        br(&new_end)
    );
    assert_eq!(fronts[0].state_label, "Em execução");
    f.close().await;
}

/// Revisão 030, I6 e I2: serviço executado no diário dentro do intervalo é conferido antes
/// do banco, com a data e a saída; a recusa própria do banco chega com o motivo; a
/// confirmação do diário e a autorização da paralisação ao mesmo tempo não deixam execução
/// confirmada dentro de intervalo autorizado.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn pause_execution_check_database_reason_and_diary_race() {
    Box::pin(pause_execution_check_database_reason_and_diary_race_body()).await;
}

async fn pz_diary(f: &Fixture, x: &Field, st: &DiaryStore, on: &str) -> String {
    let work = x.d.b.d.s.work.clone();
    let w = f.fd_work(&x.writer, &work, None).await;
    let diary = f
        .fd_create(&x.writer, st, &work, on)
        .await
        .unwrap()
        .subject
        .unwrap();
    f.fd_save(
        &x.writer,
        st,
        &work,
        &diary,
        full(&w, &x.writer, "Dia fictício"),
    )
    .await
    .unwrap();
    f.fd_step(&x.writer, st, &work, &diary, "submit", "")
        .await
        .unwrap();
    diary
}

#[allow(clippy::too_many_lines)]
async fn pause_execution_check_database_reason_and_diary_race_body() {
    let f = Fixture::new(10).await;
    let st = DiaryStore::new();
    let x = Box::pin(f.fd_field("pz6", true)).await;
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let t = s.company.clone();
    let work = s.work.clone();
    let photo = f.pz_photo(s, "Foto fictícia pz6").await;
    let terms: Vec<String> = Box::pin(async {
        let mut v = vec![];
        for n in 0..5 {
            v.push(
                f.signed_document(s, &format!("Termo fictício pz6 {n}"), true)
                    .await,
            );
        }
        v
    })
    .await;
    // Folha confirmada de 9 dias atrás com serviço do contrato.
    let d9 = pz_diary(&f, &x, &st, &day(-9)).await;
    f.fd_step(&x.reviewer, &st, &work, &d9, "confirm", "")
        .await
        .unwrap();
    // Preparação com início antes dessa folha: recusada antes do banco, com a data e a saída.
    pz_code(
        f.pz_prepare(&x, "", &day(-10), &terms[0], &photo).await,
        "contract_pause_executed",
        &format!("{}, dentro do intervalo pedido", br(&day(-9))),
    );
    pz_code(
        f.pz_prepare(&x, "", &day(-10), &terms[0], &photo).await,
        "contract_pause_executed",
        &format!("Escolha início a partir de {}", br(&day(-8))),
    );

    // Recusa própria do banco repassada com o motivo: o responsável indicado ainda aparece
    // como gestor na ficha, mas perdeu o vínculo de Gerir contrato.
    let mgr2 = f.so_grant(&d.mgr2, &s.contract, "manage_contract").await;
    f.sql(&format!(
        "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(), version=version+1 WHERE id='{mgr2}'"
    ))
    .await;
    let cmd = f
        .pz_prepare_cmd(&d.mgr, &c, "", &day(-8), &terms[0], &photo, &d.mgr2, "10")
        .await;
    let r = f.ct_x(&d.mgr, cmd).await;
    if let Err(e) = &r {
        if e.code() == "contract_pause_refused" {
            assert!(
                e.message()
                    .contains("O responsável pela paralisação é gestor ativo do contrato."),
                "{}",
                e.message()
            );
        } else {
            assert_eq!(e.code(), "contract_pause_responsible", "{}", e.message());
        }
    } else {
        panic!("o responsável sem vínculo devia ser recusado: {r:?}");
    }

    // Paralisação em preparação; depois dela, folha confirmada dentro do intervalo: a ficha
    // mostra a pendência e a autorização é recusada com a data.
    f.pz_prepare(&x, "", &day(-8), &terms[1], &photo)
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    let d7 = pz_diary(&f, &x, &st, &day(-7)).await;
    f.fd_step(&x.reviewer, &st, &work, &d7, "confirm", "")
        .await
        .unwrap();
    let item = f.ct_detail(&d.formal, &c).await.pause.items[0].clone();
    assert!(
        item.pending
            .iter()
            .any(|p| p.contains(&br(&day(-7)))
                && p.contains("descartar esta ordem e preparar outra")),
        "{:?}",
        item.pending
    );
    let button = item
        .actions
        .iter()
        .find(|a| a.act == "authorize_pause")
        .unwrap();
    assert!(button.blocker.contains("pendências"), "{}", button.blocker);
    pz_code(
        f.pz_decide(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
            .await,
        "contract_pause_pending",
        &br(&day(-7)),
    );
    // Pelo banco, com vínculo válido, a mesma recusa com a data.
    let grant = f
        .so_grant(&d.formal, &s.contract, "formalize_contract")
        .await;
    refused_with(
        f.ct_statement(
            &t,
            &d.formal,
            &format!(
                "UPDATE canteiro.contract_pauses SET state='paused', authorized_by='{0}', authorization_grant_id='{grant}', authorization_grant_version=(SELECT version FROM canteiro.access_grants WHERE id='{grant}'), version=version+1, updated_by='{0}' WHERE id='{1}'",
                d.formal.id, pause.0
            ),
        )
        .await,
        &format!("Há serviço executado registrado no diário em {}", br(&day(-7))),
    );
    f.pz_decide(
        &d.mgr,
        &c,
        "discard_pause",
        (&pause.0, pause.1),
        "Execução fictícia registrada no intervalo",
    )
    .await
    .unwrap();

    // Corrida: folha de 5 dias atrás em conferência e paralisação a partir de 6 dias atrás,
    // confirmadas ao mesmo tempo. Uma vence; a outra é recusada com o motivo.
    f.pz_prepare(&x, "", &day(-6), &terms[2], &photo)
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    let d5 = pz_diary(&f, &x, &st, &day(-5)).await;
    let confirm = f.fd_step(&x.reviewer, &st, &work, &d5, "confirm", "");
    let authorize = f.pz_decide(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "");
    let (rc, ra) = tokio::join!(confirm, authorize);
    assert_eq!(
        [rc.is_ok(), ra.is_ok()].iter().filter(|v| **v).count(),
        1,
        "{rc:?} {ra:?}"
    );
    let confirmed = f
        .pz_count(&format!(
            "SELECT count(*) FROM canteiro.field_diary_revisions r JOIN canteiro.field_diaries d ON d.id=r.diary_id WHERE d.id='{d5}' AND r.state='confirmed'"
        ))
        .await;
    let paused = f
        .pz_count(&format!(
            "SELECT count(*) FROM canteiro.contract_pauses WHERE id='{}' AND state='paused'",
            pause.0
        ))
        .await;
    assert_eq!(confirmed + paused, 1, "{rc:?} {ra:?}");
    if let Err(e) = ra {
        assert!(
            ["contract_pause_pending", "contract_pause_refused"].contains(&e.code()),
            "{}",
            e.code()
        );
        assert!(e.message().contains(&br(&day(-5))), "{}", e.message());
    }
    if let Err(e) = rc {
        assert!(e.message().contains("paralisação nº"), "{}", e.message());
    }
    f.close().await;
}

/// Revisão 030, M4: critério 1 com as datas literais (paralisação em 10/03/2026, retomada
/// em 13/03/2026, 3 dias) e nova paralisação no dia da retomada, no grupo e no contrato
/// inteiro, com o diário desse dia aceito antes da autorização e recusado depois.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn pause_literal_dates_and_new_pause_on_the_resume_day() {
    Box::pin(pause_literal_dates_and_new_pause_on_the_resume_day_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn pause_literal_dates_and_new_pause_on_the_resume_day_body() {
    let f = Fixture::new(10).await;
    let st = DiaryStore::new();
    let x = Box::pin(f.fd_field_from("pz7", false, Some("2026-03-02"))).await;
    let (d, c) = (&x.d, x.c.clone());
    let s = &d.b.d.s;
    let work = s.work.clone();
    let order = f
        .signed_document(s, "Ordem de início fictícia pz7", true)
        .await;
    f.so_prepare(&d.mgr, &c, "2026-03-01", "2026-03-02", &order)
        .await
        .unwrap();
    let auth = f.so_authorizer(d, "pz7-autoriza").await;
    f.so_authorize(&auth, &c).await.unwrap();
    let group = f.ct_detail(&d.mgr, &c).await.pause.groups[1].value.clone();
    let photo = f.pz_photo(s, "Foto fictícia pz7").await;
    let mut terms = vec![];
    for n in 0..4 {
        terms.push(
            f.signed_document(s, &format!("Termo fictício pz7 {n}"), true)
                .await,
        );
    }
    f.pz_prepare(&x, "", "2026-03-10", &terms[0], &photo)
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    f.pz_decide(&d.formal, &c, "authorize_pause", (&pause.0, pause.1), "")
        .await
        .unwrap();
    let pause = f.pz_target("contract_pauses", &c).await;
    let r = f
        .pz_resume(&x, (&pause.0, pause.1), "2026-03-13", &terms[1])
        .await
        .unwrap();
    assert!(
        r.message.contains("com 3 dias de paralisação"),
        "{}",
        r.message
    );
    let resume = f.pz_target("contract_resume_orders", &c).await;
    let r = f
        .pz_decide(&d.formal, &c, "authorize_resume", (&resume.0, resume.1), "")
        .await
        .unwrap();
    assert!(
        r.message
            .contains("durou 3 dias corridos, de 10/03/2026 até a véspera de 13/03/2026"),
        "{}",
        r.message
    );
    assert_eq!(
        f.pz_count(&format!(
            "SELECT days::bigint FROM canteiro.contract_resume_orders WHERE id='{}'",
            resume.0
        ))
        .await,
        3
    );
    // Nova paralisação no dia da retomada: adjacente, sem sobreposição, no grupo e no
    // contrato inteiro.
    f.pz_prepare(&x, &group, "2026-03-13", &terms[2], &photo)
        .await
        .unwrap();
    let gp = f.pz_target("contract_pauses", &c).await;
    f.pz_decide(
        &d.mgr,
        &c,
        "discard_pause",
        (&gp.0, gp.1),
        "Grupo fictício sem paralisação",
    )
    .await
    .unwrap();
    f.pz_prepare(&x, "", "2026-03-13", &terms[3], &photo)
        .await
        .unwrap();
    let again = f.pz_target("contract_pauses", &c).await;
    // Diário do dia da retomada: aceito enquanto a nova paralisação não foi autorizada.
    let d13 = pz_diary(&f, &x, &st, "2026-03-13").await;
    f.pz_decide(&d.formal, &c, "authorize_pause", (&again.0, again.1), "")
        .await
        .unwrap();
    fd_code(
        f.fd_step(&x.reviewer, &st, &work, &d13, "confirm", "")
            .await,
        "field_diary_service_paused",
        "paralisação nº 3",
    );
    // Revisão 030, M1 e decisão 0028, P14: o registro aprovado e ainda não usado na
    // reprogramação é descartado com motivo; a pendência de aplicar é encerrada.
    let first = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.contract_pauses WHERE contract_id='{c}' AND number=1"
        ))
        .await;
    let v: i64 = f
        .pz_count(&format!(
            "SELECT version FROM canteiro.contract_pauses WHERE id='{first}'"
        ))
        .await;
    let adj_doc = f.signed_document(s, "Ajuste fictício pz7", true).await;
    f.pz_adjust(&x, (&first, v), &adj_doc).await.unwrap();
    let apr = f.sc_approver(d, "pz7-aprova-ajuste", true).await;
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    f.pz_decide(&apr, &c, "approve_adjustment", (&adj.0, adj.1), "")
        .await
        .unwrap();
    let adj = f.pz_target("contract_term_adjustments", &c).await;
    f.pz_decide(
        &d.mgr,
        &c,
        "discard_adjustment",
        (&adj.0, adj.1),
        "Documento fictício substituído antes da reprogramação",
    )
    .await
    .unwrap();
    assert_eq!(
        f.pz_count(&format!(
            "SELECT count(*) FROM canteiro.contract_term_adjustments WHERE id='{}' AND state='discarded' AND approved_by IS NOT NULL",
            adj.0
        ))
        .await,
        1
    );
    assert_eq!(
        f.pz_count(&format!(
            "SELECT count(*) FROM canteiro.inbox_items WHERE source_type='contract_pause' AND category='task' AND status='open' AND recipient_id='{}'",
            d.mgr.id
        ))
        .await,
        0
    );
    f.close().await;
}

#[path = "contract_measurements_tests.rs"]
mod contract_measurements_tests;
