//! Issue 29: qualidade, advertências e ações corretivas com papéis reais, banco isolado,
//! armazenamento temporário real e a fila de comunicações. Cobre os critérios de aceite
//! (alterar advertência enviada cria revisão e mantém o comprovante anterior; NC só encerra
//! com evidência e aceite competente; e-mail repetido pela fila não cria nova advertência;
//! fornecedor restrito não vê ocorrência de outra obra nem anexo fora do escopo), além de
//! empresa errada, obra errada, troca de identificador, versão antiga sem perder o que foi
//! digitado, chave repetida com outro conteúdo, concorrência e instrução direta pelo papel
//! de execução contra cada guarda do banco. Arquivos, pessoas e textos são fictícios.
use super::*;
use crate::jobs::{
    Courier, DeliveryFailure, Dispatcher, DispatcherConfig, InternalCourier, Notice,
};
use canteiro_contracts::quality::*;
use canteiro_persistence::history::OutboxWorker;
use std::collections::BTreeMap;

struct Qa {
    fd: Field,
    st: DiaryStore,
    t: String,
    work: String,
    other: String,
    /// Contrato de despesa formalizado da obra A.
    c: String,
    /// Fornecedor do contrato (Consultar no contrato, sem vínculo na obra).
    supplier: Person,
    /// Foto JPEG com coordenada, da obra A.
    photo: String,
    /// PDF do contrato.
    pdf: String,
    /// Foto da obra B.
    foreign: String,
}

/// Destino que falha sempre (serviço indisponível).
struct Down;
impl Courier for Down {
    async fn deliver(&self, _: &Notice) -> Result<(), DeliveryFailure> {
        Err(DeliveryFailure::Unavailable)
    }
}
/// Destino que aceita sem gravar (esvazia a fila da preparação).
struct Drain;
impl Courier for Drain {
    async fn deliver(&self, _: &Notice) -> Result<(), DeliveryFailure> {
        Ok(())
    }
}

#[track_caller]
fn qa_code<T>(r: Result<T, AuthError>, code: &str, part: &str) {
    fd_code(r, code, part)
}

fn long(prefix: &str) -> String {
    format!("{prefix}: texto fictício suficiente para o registro de qualidade.")
}

impl Fixture {
    async fn qa_setup(&self, label: &str) -> Qa {
        let fd = Box::pin(self.fd_field(label, false)).await;
        let st = DiaryStore::new();
        let s = &fd.d.b.d.s;
        let (t, c) = (s.company.clone(), s.contract.clone());
        // Contrato de despesa: a empresa contrata o fornecedor. Dois gestores ativos.
        self.so_replica(&format!(
            "UPDATE canteiro.contracts SET perspective='expense' WHERE tenant_id='{t}' AND id='{c}'"
        ))
        .await;
        let (m1, m2) = (fd.d.mgr.id, fd.d.mgr2.id);
        self.so_replica(&format!(
            "INSERT INTO canteiro.contract_managers(tenant_id,contract_id,user_id,added_by) SELECT '{t}','{c}','{m2}','{m1}' WHERE NOT EXISTS (SELECT 1 FROM canteiro.contract_managers WHERE tenant_id='{t}' AND contract_id='{c}' AND user_id='{m2}' AND inactivated_at IS NULL)"
        ))
        .await;
        // Os gestores preparam a advertência na página da obra: Consultar na obra.
        for p in [&fd.d.mgr, &fd.d.mgr2] {
            self.grant_on(s, &s.work, p, Role::Viewer, vec![], "0")
                .await;
        }
        let supplier = self.person(&format!("{label}-fornecedor"), true).await;
        self.join_access_company(&s.admin, &supplier, &s.company)
            .await;
        self.grant_on(s, &c, &supplier, Role::Supplier, vec![], "0")
            .await;
        let photo = self
            .fd_photo(&st, s, &s.work, &sea_jpeg(), "fotografia")
            .await;
        let foreign = self
            .fd_photo(
                &st,
                s,
                &s.other_work,
                &samples::jpeg_with_xmp(),
                "fotografia",
            )
            .await;
        let pdf = self.qa_pdf(&st, s, &c).await;
        Qa {
            t,
            work: s.work.clone(),
            other: s.other_work.clone(),
            c,
            fd,
            st,
            supplier,
            photo,
            pdf,
            foreign,
        }
    }
    async fn qa_pdf(&self, st: &DiaryStore, s: &Shop, scope: &str) -> String {
        let bytes = b"%PDF-1.4\n% documento ficticio\n%%EOF\n".to_vec();
        let sha = canteiro_domain::documents::hex(&Sha256::digest(&bytes));
        let t = &s.company;
        let dir = st.root.join("objects").join(t);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&sha), &bytes).unwrap();
        let (d, v, u, a) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), s.admin.id);
        self.sql(&format!("
            INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{t}','{d}','{scope}','Relatório fictício','outro','{v}',1,'{a}');
            INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at,served_sha256,served_size,served_storage_key) VALUES('{t}','{v}','{d}',1,'{u}',decode('{sha}','hex'),{n},'application/pdf','relatorio.pdf','Relatório fictício','objects/{t}/{sha}','teste','{a}',clock_timestamp(),decode('{sha}','hex'),{n},'objects/{t}/{sha}');",
            n = bytes.len())).await;
        d.to_string()
    }
    #[allow(clippy::too_many_arguments)]
    async fn qa_keyed(
        &self,
        p: &Person,
        action: &str,
        work: &str,
        target: &str,
        version: i64,
        fields: &[(&str, &str)],
        key: Uuid,
    ) -> Result<QualityResponse, AuthError> {
        let s = self.current_scope(p).await;
        let command = QualityCommand {
            context: QualityContext {
                organization_id: s.organization_id,
                context_version: s.context_version,
            },
            action: action.into(),
            work_id: work.into(),
            target_id: target.into(),
            expected_version: version,
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        Box::pin(self.service.quality_execute(&p.token, command, Some(key))).await
    }
    async fn qa(
        &self,
        p: &Person,
        action: &str,
        work: &str,
        target: &str,
        version: i64,
        fields: &[(&str, &str)],
    ) -> Result<QualityResponse, AuthError> {
        Box::pin(self.qa_keyed(p, action, work, target, version, fields, Uuid::new_v4())).await
    }
    async fn qa_owned(
        &self,
        p: &Person,
        action: &str,
        work: &str,
        fields: &[(&'static str, String)],
    ) -> Result<QualityResponse, AuthError> {
        let refs: Vec<(&str, &str)> = fields.iter().map(|(k, x)| (*k, x.as_str())).collect();
        self.qa(p, action, work, "", 0, &refs).await
    }
    async fn qa_view(
        &self,
        p: &Person,
        work: Option<&str>,
        nc: Option<&str>,
        warning: Option<&str>,
    ) -> Result<QualityState, AuthError> {
        Box::pin(self.service.quality_context(
            &p.token,
            &QualityQuery {
                work: work.map(str::to_owned),
                nc: nc.map(str::to_owned),
                warning: warning.map(str::to_owned),
            },
        ))
        .await
        .map(|r| r.state)
    }
    async fn qa_detail(
        &self,
        p: &Person,
        work: &str,
        nc: Option<&str>,
        w: Option<&str>,
    ) -> ItemDetail {
        self.qa_view(p, Some(work), nc, w)
            .await
            .unwrap()
            .detail
            .unwrap()
    }
    /// NC aberta por quem confere, com o responsável e o prazo dados.
    async fn qa_open(&self, q: &Qa, by: &Person, responsible: &Person, due: &str) -> String {
        let r = self
            .qa(
                by,
                "nc_open",
                &q.work,
                "",
                0,
                &[
                    ("requirement", &long("Requisito")),
                    ("finding", &long("Constatação")),
                    ("responsible", &responsible.id.to_string()),
                    ("due", due),
                ],
            )
            .await
            .unwrap();
        r.subject.unwrap()
    }
    async fn qa_evidence(
        &self,
        q: &Qa,
        p: &Person,
        nc: &str,
        doc: &str,
    ) -> Result<QualityResponse, AuthError> {
        let v = self.qa_detail(p, &q.work, Some(nc), None).await.version;
        self.qa(
            p,
            "nc_evidence",
            &q.work,
            nc,
            v,
            &[("document", doc), ("caption", "Foto fictícia do local")],
        )
        .await
    }
    async fn qa_step(
        &self,
        q: &Qa,
        p: &Person,
        nc: &str,
        action: &str,
        fields: &[(&str, &str)],
    ) -> Result<QualityResponse, AuthError> {
        let v = self.qa_detail(p, &q.work, Some(nc), None).await.version;
        self.qa(p, action, &q.work, nc, v, fields).await
    }
    /// Advertência preparada por `mgr` e gravada com o destinatário e um anexo.
    async fn qa_warning(&self, q: &Qa) -> String {
        let r = self
            .qa(
                &q.fd.d.mgr,
                "warning_create",
                &q.work,
                "",
                0,
                &[
                    ("contract", &q.c),
                    ("subject", "Atraso na limpeza do canteiro"),
                    ("facts", &long("Fatos da advertência")),
                ],
            )
            .await
            .unwrap();
        let w = r.subject.unwrap();
        self.qa_save(q, &w, &long("Fatos da advertência"))
            .await
            .unwrap();
        let v = self.qa_wv(q, &w).await;
        self.qa(
            &q.fd.d.mgr,
            "warning_attach",
            &q.work,
            &w,
            v,
            &[
                ("document", &q.photo),
                ("caption", "Foto fictícia do canteiro"),
            ],
        )
        .await
        .unwrap();
        w
    }
    async fn qa_wv(&self, q: &Qa, w: &str) -> i64 {
        self.qa_detail(&q.fd.d.mgr, &q.work, None, Some(w))
            .await
            .version
    }
    async fn qa_save(&self, q: &Qa, w: &str, facts: &str) -> Result<QualityResponse, AuthError> {
        let v = self.qa_wv(q, w).await;
        self.qa(
            &q.fd.d.mgr,
            "warning_save",
            &q.work,
            w,
            v,
            &[
                ("subject", "Atraso na limpeza do canteiro"),
                ("facts", facts),
                ("recipient", &q.supplier.id.to_string()),
            ],
        )
        .await
    }
    async fn qa_simple(
        &self,
        q: &Qa,
        p: &Person,
        w: &str,
        action: &str,
        fields: &[(&str, &str)],
    ) -> Result<QualityResponse, AuthError> {
        let v = self.qa_wv(q, w).await;
        self.qa(p, action, &q.work, w, v, fields).await
    }
    /// Advertência, revisões, envios e mensagens de advertência na fila.
    async fn qa_counts(&self, w: &str) -> (i64, i64, i64, i64) {
        (
            self.qa_count(&format!(
                "SELECT count(*) FROM canteiro.quality_warnings WHERE id='{w}'"
            ))
            .await,
            self.qa_count(&format!(
                "SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{w}'"
            ))
            .await,
            self.qa_count(&format!(
                "SELECT count(*) FROM canteiro.quality_warning_sends WHERE warning_id='{w}'"
            ))
            .await,
            self.qa_count("SELECT count(*) FROM canteiro.outbox WHERE kind='quality_warning'")
                .await,
        )
    }
    /// Mensagens de advertência na fila na situação dada.
    async fn qa_outbox(&self, status: &str) -> i64 {
        self.qa_count(&format!("SELECT count(*) FROM canteiro.outbox WHERE kind='quality_warning' AND status='{status}'")).await
    }
    async fn qa_count(&self, sql: &str) -> i64 {
        self.fd_count(sql).await
    }
    async fn qa_dispatch<C: Courier>(&self, courier: C, attempts: i32) -> crate::jobs::RunSummary {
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
    async fn qa_deliver(&self) -> crate::jobs::RunSummary {
        let worker = OutboxWorker::new(self.database.clone());
        self.qa_dispatch(InternalCourier::new(worker), 5).await
    }
}

fn section<'a>(d: &'a ItemDetail, title: &str) -> &'a Section {
    d.sections
        .iter()
        .find(|s| s.title == title)
        .unwrap_or_else(|| panic!("seção {title} ausente: {:?}", d.sections))
}
fn offers(d: &ItemDetail, action: &str) -> bool {
    d.actions.iter().any(|a| a.action == action)
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_nc_closes_only_with_current_evidence_and_competent_acceptance() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-nc").await;
    let (writer, reviewer, both) = (&q.fd.writer, &q.fd.reviewer, &q.fd.both);
    // Abrir é de quem confere; prazo e responsável são conferidos.
    for p in [writer, &q.fd.viewer] {
        qa_code(
            f.qa(
                p,
                "nc_open",
                &q.work,
                "",
                0,
                &[("requirement", &long("Requisito"))],
            )
            .await,
            "quality_review_denied",
            "Conferir medição",
        );
    }
    let mut fields = vec![
        ("requirement", long("Requisito")),
        ("finding", long("Constatação")),
        ("responsible", q.fd.viewer.id.to_string()),
        ("due", day(5)),
    ];
    qa_code(
        f.qa_owned(reviewer, "nc_open", &q.work, &fields).await,
        "invalid_input",
        "Registrar execução vigente",
    );
    fields[2].1 = writer.id.to_string();
    fields[3].1 = day(-1);
    qa_code(
        f.qa_owned(reviewer, "nc_open", &q.work, &fields).await,
        "invalid_input",
        "prazo da correção",
    );
    fields[3].1 = day(731);
    qa_code(
        f.qa_owned(reviewer, "nc_open", &q.work, &fields).await,
        "invalid_input",
        "730 dias",
    );
    // Diário de outra obra não entra por troca de identificador.
    fields[3].1 = day(5);
    fields.push(("diary", Uuid::new_v4().to_string()));
    qa_code(
        f.qa_owned(reviewer, "nc_open", &q.work, &fields).await,
        "invalid_input",
        "folha do diário desta obra",
    );
    fields.pop();
    let nc = f
        .qa_owned(reviewer, "nc_open", &q.work, &fields)
        .await
        .unwrap()
        .subject
        .unwrap();
    let d = f.qa_detail(writer, &q.work, Some(&nc), None).await;
    assert!(offers(&d, "nc_evidence") && !offers(&d, "nc_correct"));
    assert!(
        d.blockers.iter().any(|b| b.contains("anexe antes")),
        "{:?}",
        d.blockers
    );
    // Sem evidência da correção, o servidor recusa mesmo sem a ação oferecida.
    qa_code(
        f.qa_step(
            &q,
            writer,
            &nc,
            "nc_correct",
            &[("correction", &long("Correção"))],
        )
        .await,
        "quality_evidence_required",
        "evidência da correção",
    );
    // Outro executor não é o responsável.
    qa_code(
        f.qa_step(
            &q,
            &q.fd.writer2,
            &nc,
            "nc_correct",
            &[("correction", &long("Correção"))],
        )
        .await,
        "quality_record_denied",
        "responsável pela correção",
    );
    // Arquivo de outra obra não entra (troca de identificador), na aplicação e no banco.
    qa_code(
        f.qa_evidence(&q, writer, &nc, &q.foreign).await,
        "invalid_input",
        "ativo desta obra",
    );
    let doc = f
        .qa_count(&format!(
            "SELECT count(*) FROM canteiro.documents WHERE id='{}'",
            q.foreign
        ))
        .await;
    assert_eq!(doc, 1);
    let direct = f
        .ct_statement(&q.t, writer, &format!(
            "INSERT INTO canteiro.quality_nc_evidence(tenant_id,id,nc_id,cycle,kind,document_id,document_version_id,sha256,caption,created_by) SELECT '{}',gen_random_uuid(),'{nc}',1,'correction',d.id,v.id,v.sha256,'Troca fictícia','{}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{}'",
            q.t, writer.id, q.foreign))
        .await
        .unwrap();
    assert!(direct.contains("documento ativo desta obra"), "{direct}");
    // Evidências: constatação por quem confere, correção pelo responsável.
    f.qa_evidence(&q, reviewer, &nc, &q.photo).await.unwrap();
    f.qa_evidence(&q, writer, &nc, &q.photo).await.unwrap();
    qa_code(
        f.qa_evidence(&q, writer, &nc, &q.photo).await,
        "quality_duplicate",
        "já está registrado",
    );
    f.qa_step(
        &q,
        writer,
        &nc,
        "nc_correct",
        &[("correction", &long("Correção do ciclo 1"))],
    )
    .await
    .unwrap();
    // Quem só registra não aceita; devolução com motivo e novo prazo abre o ciclo 2.
    qa_code(
        f.qa_step(&q, writer, &nc, "nc_close", &[("note", &long("Aceite"))])
            .await,
        "quality_review_denied",
        "Conferir medição",
    );
    f.qa_step(
        &q,
        reviewer,
        &nc,
        "nc_return",
        &[("reason", &long("Devolução")), ("due", &day(9))],
    )
    .await
    .unwrap();
    let d = f.qa_detail(reviewer, &q.work, Some(&nc), None).await;
    assert_eq!(d.state_label, "Aberta");
    assert!(
        section(&d, "Não conformidade")
            .lines
            .iter()
            .any(|l| l == "Ciclo de correção: 2.")
    );
    // A evidência do ciclo 1 continua, mas não conta para o ciclo 2.
    assert_eq!(section(&d, "Evidências").files.len(), 2);
    qa_code(
        f.qa_step(
            &q,
            writer,
            &nc,
            "nc_correct",
            &[("correction", &long("Correção"))],
        )
        .await,
        "quality_evidence_required",
        "evidência da correção",
    );
    f.qa_evidence(&q, writer, &nc, &q.photo).await.unwrap();
    f.qa_step(
        &q,
        writer,
        &nc,
        "nc_correct",
        &[("correction", &long("Correção do ciclo 2"))],
    )
    .await
    .unwrap();
    // O banco repete: encerrar direto sem evidência do ciclo é recusado.
    let direct = f
        .ct_statement(
            &q.t,
            reviewer,
            &format!("DELETE FROM canteiro.quality_nc_evidence WHERE nc_id='{nc}'"),
        )
        .await
        .unwrap();
    assert!(direct.starts_with("42501"), "{direct}");
    let closed = f
        .qa_step(
            &q,
            reviewer,
            &nc,
            "nc_close",
            &[("note", &long("Aceite técnico"))],
        )
        .await
        .unwrap();
    assert!(closed.message.contains("definitiva"), "{}", closed.message);
    // Encerrada é definitiva, na aplicação e no banco.
    qa_code(
        f.qa_step(
            &q,
            reviewer,
            &nc,
            "nc_return",
            &[("reason", &long("Devolução")), ("due", &day(9))],
        )
        .await,
        "quality_state",
        "encerrada e é definitiva",
    );
    let direct = f
        .ct_statement(&q.t, reviewer, &format!(
            "UPDATE canteiro.quality_nonconformities SET version=version+1, updated_by='{}', due_date=due_date+1 WHERE id='{nc}'", reviewer.id))
        .await
        .unwrap();
    assert!(direct.contains("encerrada é definitiva"), "{direct}");
    // Histórico da NC gravado pelo banco, com a correção devolvida preservada.
    let d = f.qa_detail(reviewer, &q.work, Some(&nc), None).await;
    let trail = &section(&d, "Histórico da não conformidade").lines;
    assert_eq!(trail.len(), 5, "{trail:?}");
    assert!(trail.iter().any(|l| l.contains("Correção do ciclo 1")));
    assert!(d.actions.is_empty());
    let direct = f
        .ct_statement(
            &q.t,
            reviewer,
            &format!("UPDATE canteiro.quality_nc_steps SET text='x' WHERE nc_id='{nc}'"),
        )
        .await
        .unwrap();
    assert!(direct.starts_with("42501"), "{direct}");
    let direct = f
        .ct_statement(&q.t, reviewer, &format!(
            "INSERT INTO canteiro.quality_nc_steps(tenant_id,nc_id,sequence,cycle,kind,text,actor_id) VALUES('{}','{nc}',99,1,'closed','x','{}')", q.t, reviewer.id))
        .await
        .unwrap();
    assert!(direct.starts_with("42501"), "{direct}");

    // Segregação do aceite: quem informou a correção (e confere) não encerra.
    let nc2 = f.qa_open(&q, reviewer, both, &day(3)).await;
    f.qa_evidence(&q, both, &nc2, &q.photo).await.unwrap();
    f.qa_step(
        &q,
        both,
        &nc2,
        "nc_correct",
        &[("correction", &long("Correção própria"))],
    )
    .await
    .unwrap();
    let d = f.qa_detail(both, &q.work, Some(&nc2), None).await;
    assert!(!offers(&d, "nc_close") && offers(&d, "nc_return"));
    assert!(
        d.blockers.iter().any(|b| b.contains("não dá o aceite")),
        "{:?}",
        d.blockers
    );
    qa_code(
        f.qa_step(&q, both, &nc2, "nc_close", &[("note", &long("Aceite"))])
            .await,
        "quality_segregation",
        "não dá o aceite",
    );
    let v = f.qa_detail(both, &q.work, Some(&nc2), None).await.version;
    let direct = f
        .ct_statement(&q.t, both, &format!(
            "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{b}', state='closed', closing_note='Aceite fictício direto', closed_by='{b}' WHERE id='{nc2}'",
            v + 1, b = both.id))
        .await
        .unwrap();
    assert!(
        direct.contains("não dá o aceite") || direct.contains("23514"),
        "{direct}"
    );
    // Outra pessoa que confere encerra.
    f.qa_step(&q, reviewer, &nc2, "nc_close", &[("note", &long("Aceite"))])
        .await
        .unwrap();
    // Prazo vencido só é destacado; a ficha diz que não há sanção.
    let nc3 = f.qa_open(&q, reviewer, writer, &day(0)).await;
    f.so_replica(&format!(
        "UPDATE canteiro.quality_nonconformities SET due_date=current_date-2 WHERE id='{nc3}'"
    ))
    .await;
    let w = f
        .qa_view(reviewer, Some(&q.work), None, None)
        .await
        .unwrap()
        .work
        .unwrap();
    let row = w.items.iter().find(|i| i.id == nc3).unwrap();
    assert!(row.urgent && row.attention.contains("vencido"), "{row:?}");
    assert_eq!(w.items[0].id, nc3, "vencidas primeiro");
    let d = f.qa_detail(reviewer, &q.work, Some(&nc3), None).await;
    assert!(section(&d, "Efeitos").lines[0].contains("não calcula multa"));
    // Auditoria com a família de qualidade, sem identificadores ao leitor.
    assert!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{}' AND action LIKE 'quality_nc_%'", q.t)).await >= 12
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_old_version_keeps_typed_text_and_concurrent_acceptance_has_one_winner() {
    let f = Fixture::new(6).await;
    let q = f.qa_setup("qa-versao").await;
    let (writer, reviewer) = (&q.fd.writer, &q.fd.reviewer);
    let reviewer2 = f
        .fd_person(
            &q.fd.d,
            "qa-versao-confere2",
            Role::Inspector,
            vec![Action::ReviewMeasurement],
        )
        .await;
    let nc = f.qa_open(&q, reviewer, writer, &day(5)).await;
    let old = f
        .qa_detail(reviewer, &q.work, Some(&nc), None)
        .await
        .version;
    f.qa_evidence(&q, writer, &nc, &q.photo).await.unwrap();
    f.qa_step(
        &q,
        writer,
        &nc,
        "nc_correct",
        &[("correction", &long("Correção"))],
    )
    .await
    .unwrap();
    // Versão antiga: recusa com o texto da tela preservado e a ficha atual.
    let r = f
        .qa(
            reviewer,
            "nc_return",
            &q.work,
            &nc,
            old,
            &[("reason", &long("Devolução")), ("due", &day(8))],
        )
        .await;
    qa_code(r, "version_conflict", "continua no formulário");
    // Chave repetida com outro conteúdo é recusada; com o mesmo, só repete a resposta.
    let key = Uuid::new_v4();
    let v = f
        .qa_detail(reviewer, &q.work, Some(&nc), None)
        .await
        .version;
    let first = f
        .qa_keyed(
            reviewer,
            "nc_return",
            &q.work,
            &nc,
            v,
            &[("reason", &long("Devolução")), ("due", &day(8))],
            key,
        )
        .await
        .unwrap();
    assert!(!first.replayed);
    let again = f
        .qa_keyed(
            reviewer,
            "nc_return",
            &q.work,
            &nc,
            v,
            &[("reason", &long("Devolução")), ("due", &day(8))],
            key,
        )
        .await
        .unwrap();
    assert!(again.replayed && again.subject == first.subject);
    qa_code(
        f.qa_keyed(
            reviewer,
            "nc_return",
            &q.work,
            &nc,
            v,
            &[("reason", &long("Outro motivo")), ("due", &day(8))],
            key,
        )
        .await,
        "operation_key_reused",
        "",
    );
    assert_eq!(
        f.qa_count(&format!(
            "SELECT count(*) FROM canteiro.quality_nc_steps WHERE nc_id='{nc}' AND kind='returned'"
        ))
        .await,
        1
    );
    // Concorrência: devolver e encerrar ao mesmo tempo, na mesma versão; um só vence.
    f.qa_evidence(&q, writer, &nc, &q.pdf_or_photo())
        .await
        .unwrap();
    f.qa_step(
        &q,
        writer,
        &nc,
        "nc_correct",
        &[("correction", &long("Correção 2"))],
    )
    .await
    .unwrap();
    let v = f
        .qa_detail(reviewer, &q.work, Some(&nc), None)
        .await
        .version;
    let note = long("Aceite");
    let reason = long("Devolução concorrente");
    let due = day(8);
    let close = [("note", note.as_str())];
    let back = [("reason", reason.as_str()), ("due", due.as_str())];
    let (a, b) = tokio::join!(
        f.qa(reviewer, "nc_close", &q.work, &nc, v, &close),
        f.qa(&reviewer2, "nc_return", &q.work, &nc, v, &back),
    );
    assert_eq!(a.is_ok() as u8 + b.is_ok() as u8, 1, "{a:?} {b:?}");
    let loser = if a.is_ok() { b } else { a };
    assert_eq!(loser.unwrap_err().code(), "version_conflict");
    let steps = f
        .qa_count(&format!(
            "SELECT count(*) FROM canteiro.quality_nc_steps WHERE nc_id='{nc}'"
        ))
        .await;
    assert_eq!(steps, 5);
    // Advertência: rascunho alterado por outro gestor; quem gravava recebe a recusa e
    // a ficha mostra o conteúdo gravado agora.
    let w = f.qa_warning(&q).await;
    let stale = f.qa_wv(&q, &w).await;
    let v = stale;
    f.qa(
        &q.fd.d.mgr2,
        "warning_save",
        &q.work,
        &w,
        v,
        &[
            ("subject", "Assunto gravado por outro gestor"),
            ("facts", &long("Fatos do outro gestor")),
            ("recipient", &q.supplier.id.to_string()),
        ],
    )
    .await
    .unwrap();
    qa_code(
        f.qa(
            &q.fd.d.mgr,
            "warning_save",
            &q.work,
            &w,
            stale,
            &[
                ("subject", "Assunto digitado"),
                ("facts", &long("Fatos digitados")),
            ],
        )
        .await,
        "version_conflict",
        "continua no formulário",
    );
    let d = f.qa_detail(&q.fd.d.mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 1")
            .lines
            .iter()
            .any(|l| l.contains("outro gestor"))
    );
}

impl Qa {
    fn pdf_or_photo(&self) -> String {
        // O PDF é do contrato, não da obra: a evidência usa a foto da obra.
        self.photo.clone()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_warning_change_after_sending_creates_revision_and_keeps_previous_proof() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-adv").await;
    let (mgr, mgr2) = (&q.fd.d.mgr, &q.fd.d.mgr2);
    f.qa_dispatch(Drain, 5).await;
    // Só gestor ativo prepara; só contrato de despesa formalizado da obra.
    qa_code(
        f.qa(
            &q.fd.reviewer,
            "warning_create",
            &q.work,
            "",
            0,
            &[
                ("contract", &q.c),
                ("subject", "Assunto"),
                ("facts", &long("Fatos")),
            ],
        )
        .await,
        "quality_manager_denied",
        "gestor ativo do contrato",
    );
    f.so_replica(&format!(
        "UPDATE canteiro.contracts SET perspective='revenue' WHERE id='{}'",
        q.c
    ))
    .await;
    qa_code(
        f.qa(
            mgr,
            "warning_create",
            &q.work,
            "",
            0,
            &[
                ("contract", &q.c),
                ("subject", "Assunto"),
                ("facts", &long("Fatos")),
            ],
        )
        .await,
        "invalid_input",
        "empresa é contratante",
    );
    let direct = f
        .ct_direct(&q.t, mgr, &format!(
            "INSERT INTO canteiro.quality_warnings(tenant_id,id,work_id,contract_id,contract_code,number,created_by,updated_by) VALUES('{}',gen_random_uuid(),'{}','{}','-',1,'{m}','{m}')",
            q.t, q.work, q.c, m = mgr.id))
        .await
        .unwrap();
    assert!(direct.contains("empresa é contratante"), "{direct}");
    f.so_replica(&format!(
        "UPDATE canteiro.contracts SET perspective='expense' WHERE id='{}'",
        q.c
    ))
    .await;
    let w = f.qa_warning(&q).await;
    // Quem escreveu não emite; outro gestor emite e o envio entra na fila.
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(!offers(&d, "warning_issue"));
    assert!(d.blockers.iter().any(|b| b.contains("não a emite")));
    qa_code(
        f.qa_simple(&q, mgr, &w, "warning_issue", &[]).await,
        "quality_segregation",
        "não a emite",
    );
    let rev1 = f
        .qa_count(&format!(
            "SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{w}'"
        ))
        .await;
    assert_eq!(rev1, 1);
    let direct = f
        .ct_direct(&q.t, mgr, &format!(
            "UPDATE canteiro.quality_warning_revisions SET state='issued', issued_by='{m}', updated_by='{m}', version=version+1 WHERE warning_id='{w}'", m = mgr.id))
        .await
        .unwrap();
    assert!(direct.contains("não escreveu a revisão"), "{direct}");
    let issued = f
        .qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    assert!(
        issued.message.contains("emitida e enviada"),
        "{}",
        issued.message
    );
    let hash1: Vec<u8> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT content_sha256 FROM canteiro.quality_warning_revisions WHERE warning_id='{w}' AND number=1")))
        .fetch_one(&f.admin).await.unwrap();
    f.qa_deliver().await;
    assert_eq!(f.qa_outbox("delivered").await, 1);
    // Emitida é definitiva: aplicação e banco recusam mudar; alterar abre revisão.
    qa_code(
        f.qa_save(&q, &w, &long("Fatos alterados")).await,
        "quality_state",
        "abra nova revisão com motivo",
    );
    for sql in [
        format!(
            "UPDATE canteiro.quality_warning_revisions SET facts='Fatos alterados direto no registro fictício', updated_by='{m}', version=version+1 WHERE warning_id='{w}'",
            m = mgr.id
        ),
        format!(
            "DELETE FROM canteiro.quality_warning_attachments WHERE revision_id IN (SELECT id FROM canteiro.quality_warning_revisions WHERE warning_id='{w}')"
        ),
        format!("DELETE FROM canteiro.quality_warning_sends WHERE warning_id='{w}'"),
        format!(
            "UPDATE canteiro.quality_warning_sends SET recipient_email='outra@example.test' WHERE warning_id='{w}'"
        ),
    ] {
        let direct = f.ct_statement(&q.t, mgr, &sql).await.unwrap();
        // Recusa do guarda (definitiva) ou falta de permissão do papel de execução.
        assert!(direct.starts_with("42501"), "{sql}: {direct}");
    }
    qa_code(
        f.qa_simple(&q, mgr, &w, "warning_revise", &[("reason", "curto")])
            .await,
        "invalid_input",
        "Motivo da nova revisão",
    );
    let r = f
        .qa_simple(
            &q,
            mgr,
            &w,
            "warning_revise",
            &[("reason", &long("Correção do prazo citado"))],
        )
        .await
        .unwrap();
    assert!(r.message.contains("continuam como estão"), "{}", r.message);
    f.qa_save(&q, &w, &long("Fatos da revisão 2"))
        .await
        .unwrap();
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    f.qa_deliver().await;
    assert_eq!(f.qa_outbox("delivered").await, 2);
    // A revisão 1 e seu comprovante continuam consultáveis e iguais.
    let hash1_after: Vec<u8> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT content_sha256 FROM canteiro.quality_warning_revisions WHERE warning_id='{w}' AND number=1")))
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(hash1, hash1_after);
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    let r1 = section(&d, "Revisão 1");
    assert!(r1.lines.iter().any(|l| l.contains("Fatos da advertência")));
    assert!(
        r1.lines
            .iter()
            .any(|l| l.contains("Envio 1") && l.contains("entregue")),
        "{:?}",
        r1.lines
    );
    assert!(
        r1.lines
            .iter()
            .any(|l| l.contains(&canteiro_domain::documents::hex(&hash1)))
    );
    assert_eq!(r1.files.len(), 1);
    let r2 = section(&d, "Revisão 2");
    assert!(r2.lines.iter().any(|l| l.contains("Motivo desta revisão")));
    assert!(r2.lines.iter().any(|l| l.contains("Fatos da revisão 2")));
    assert_eq!(r2.files.len(), 1, "anexo copiado");
    // O fornecedor vê as duas revisões emitidas e responde; a resposta não muda nada.
    let ds = f.qa_detail(&q.supplier, &q.work, None, Some(&w)).await;
    assert!(offers(&ds, "warning_respond") && !offers(&ds, "warning_revise"));
    f.qa(
        &q.supplier,
        "warning_respond",
        &q.work,
        &w,
        ds.version,
        &[("body", &long("Resposta do fornecedor"))],
    )
    .await
    .unwrap();
    qa_code(
        f.qa(
            mgr,
            "warning_respond",
            &q.work,
            &w,
            ds.version,
            &[("body", &long("Resposta"))],
        )
        .await,
        "quality_recipient_denied",
        "destinatário",
    );
    assert_eq!(f.qa_count(&format!("SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{w}' AND state='issued'")).await, 2);
    // Nenhuma multa ou sanção.
    assert!(section(&d, "Efeitos").lines[0].contains("não calcula multa"));
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_queue_repetition_does_not_create_new_warning_and_failure_is_visible() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-fila").await;
    let (mgr, mgr2) = (&q.fd.d.mgr, &q.fd.d.mgr2);
    f.qa_dispatch(Drain, 5).await;
    let w = f.qa_warning(&q).await;
    // Repetir a emissão com a mesma chave não cria novo envio.
    let key = Uuid::new_v4();
    let v = f.qa_wv(&q, &w).await;
    let a = f
        .qa_keyed(mgr2, "warning_issue", &q.work, &w, v, &[], key)
        .await
        .unwrap();
    let b = f
        .qa_keyed(mgr2, "warning_issue", &q.work, &w, v, &[], key)
        .await
        .unwrap();
    assert!(!a.replayed && b.replayed);
    assert_eq!(f.qa_counts(&w).await, (1, 1, 1, 1));
    // A mesma chave de deduplicação na fila é recusada pelo banco.
    let dedup = sqlx::query(
        "INSERT INTO canteiro.outbox(tenant_id,id,kind,dedup_key,payload) SELECT tenant_id,gen_random_uuid(),kind,dedup_key,payload FROM canteiro.outbox WHERE kind='quality_warning'")
        .execute(&f.admin)
        .await
        .unwrap_err();
    assert_eq!(
        dedup.as_database_error().unwrap().code().as_deref(),
        Some("23505")
    );
    // Queda entre entregar e confirmar: a entrega repetida usa a mesma origem.
    let worker = OutboxWorker::new(f.database.clone());
    let (tenant, id): (Uuid, Uuid) =
        sqlx::query_as("SELECT tenant_id, id FROM canteiro.outbox WHERE kind='quality_warning'")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    let claimed = worker.claim(tenant, id, 1).await.unwrap().unwrap();
    assert_eq!(claimed.kind, "quality_warning");
    assert!(
        worker
            .deliver_notice(
                tenant,
                id,
                q.supplier.id,
                "Advertência",
                "Primeira entrega fictícia"
            )
            .await
            .unwrap()
    );
    tokio::time::sleep(std::time::Duration::from_millis(1_300)).await;
    f.qa_deliver().await;
    assert_eq!(f.qa_outbox("delivered").await, 1);
    f.qa_deliver().await;
    assert_eq!(f.qa_outbox("delivered").await, 1);
    assert_eq!(
        f.qa_count(&format!(
            "SELECT count(*) FROM canteiro.notices WHERE recipient_id='{}' AND source_id='{id}'",
            q.supplier.id
        ))
        .await,
        1
    );
    assert_eq!(f.qa_counts(&w).await, (1, 1, 1, 1));
    // Reenviar só depois de falha: entregue não reenvia.
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(!offers(&d, "warning_resend"));
    qa_code(
        f.qa_simple(&q, mgr, &w, "warning_resend", &[]).await,
        "quality_state",
        "depois de falha",
    );
    // Nova revisão; o serviço de comunicação cai e as tentativas se esgotam.
    f.qa_simple(
        &q,
        mgr,
        &w,
        "warning_revise",
        &[("reason", &long("Inclusão de fato novo"))],
    )
    .await
    .unwrap();
    f.qa_save(&q, &w, &long("Fatos com fato novo"))
        .await
        .unwrap();
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    f.qa_dispatch(Down, 1).await;
    assert_eq!(f.qa_outbox("failed").await, 1);
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 2")
            .lines
            .iter()
            .any(|l| l.contains("Falha de comunicação")),
        "{:?}",
        d.sections
    );
    assert!(offers(&d, "warning_resend"));
    let resent = f
        .qa_simple(&q, mgr, &w, "warning_resend", &[])
        .await
        .unwrap();
    assert!(resent.message.contains("continua na ficha"));
    // Pendente: não há segunda tentativa simultânea.
    qa_code(
        f.qa_simple(&q, mgr, &w, "warning_resend", &[]).await,
        "quality_state",
        "depois de falha",
    );
    f.qa_deliver().await;
    assert_eq!(
        (f.qa_outbox("delivered").await, f.qa_outbox("failed").await),
        (2, 1)
    );
    assert_eq!(f.qa_counts(&w).await, (1, 2, 3, 3));
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    let lines = &section(&d, "Revisão 2").lines;
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Envio 1") && l.contains("Falha de comunicação"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Envio 2") && l.contains("entregue"))
    );
    // O banco também não aceita tentativa sem falha anterior.
    let send = Uuid::new_v4();
    let direct = f
        .ct_statement(&q.t, mgr, &format!(
            "INSERT INTO canteiro.outbox(tenant_id,id,kind,dedup_key,payload) VALUES('{t}','{o}','quality_warning','quality_warning:{send}',jsonb_build_object('send_id','{send}')); INSERT INTO canteiro.quality_warning_sends(tenant_id,id,warning_id,revision_id,attempt,recipient_id,recipient_email,content_sha256,outbox_id,requested_by) SELECT '{t}','{send}','{w}',r.id,1,r.recipient_id,r.recipient_email,r.content_sha256,'{o}','{m}' FROM canteiro.quality_warning_revisions r WHERE r.warning_id='{w}' AND r.number=2",
            t = q.t, o = Uuid::new_v4(), m = mgr.id))
        .await
        .unwrap();
    assert!(direct.contains("depois de falha"), "{direct}");
    // Destinatário que perde o vínculo antes da entrega: falha visível, sem aviso.
    f.qa_simple(
        &q,
        mgr,
        &w,
        "warning_revise",
        &[("reason", &long("Terceira revisão fictícia"))],
    )
    .await
    .unwrap();
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    f.so_replica(&format!(
        "UPDATE canteiro.access_grants SET valid_until=clock_timestamp() WHERE user_id='{}'",
        q.supplier.id
    ))
    .await;
    let before = f.qa_count(&format!("SELECT count(*) FROM canteiro.notices n JOIN canteiro.outbox o ON o.tenant_id=n.tenant_id AND o.id=n.source_id WHERE n.recipient_id='{}' AND o.kind='quality_warning'", q.supplier.id)).await;
    f.qa_deliver().await;
    assert_eq!(f.qa_outbox("failed").await, 2);
    assert_eq!(f.qa_count(&format!("SELECT count(*) FROM canteiro.notices n JOIN canteiro.outbox o ON o.tenant_id=n.tenant_id AND o.id=n.source_id WHERE n.recipient_id='{}' AND o.kind='quality_warning'", q.supplier.id)).await, before);
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 3")
            .lines
            .iter()
            .any(|l| l.contains("perdeu o vínculo")),
        "{:?}",
        d.sections
    );
    assert!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{}' AND action='communication_failed'", q.t)).await >= 2
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_restricted_supplier_sees_neither_other_work_nor_attachment_out_of_scope() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-escopo").await;
    let (mgr, mgr2) = (&q.fd.d.mgr, &q.fd.d.mgr2);
    let s = &q.fd.d.b.d.s;
    f.qa_dispatch(Drain, 5).await;
    // Contrato de despesa da obra B, com outro fornecedor e os mesmos gestores.
    let c2 = f
        .bscope(
            &s.admin,
            ScopeKind::Contract,
            "Contrato fictício B",
            Some(&q.other),
        )
        .await;
    let t = &q.t;
    f.so_replica(&format!(
        "INSERT INTO canteiro.contracts SELECT (jsonb_populate_record(NULL::canteiro.contracts, to_jsonb(c) || jsonb_build_object('id','{c2}','code','CT-09999/2099','year',2099,'sequence',9999))).* FROM canteiro.contracts c WHERE c.tenant_id='{t}' AND c.id='{}';
         INSERT INTO canteiro.contract_managers(tenant_id,contract_id,user_id,added_by) VALUES('{t}','{c2}','{a}','{a}'),('{t}','{c2}','{b}','{a}');",
        q.c, a = mgr.id, b = mgr2.id)).await;
    for p in [mgr, mgr2] {
        f.grant_on(s, &c2, p, Role::Manager, vec![Action::ManageContract], "0")
            .await;
        f.grant_on(s, &q.other, p, Role::Viewer, vec![], "0").await;
    }
    let reviewer_b = f.person("qa-escopo-confere-b", true).await;
    f.join_access_company(&s.admin, &reviewer_b, &s.company)
        .await;
    f.grant_on(
        s,
        &q.other,
        &reviewer_b,
        Role::Inspector,
        vec![Action::ReviewMeasurement, Action::RecordExecution],
        "0",
    )
    .await;
    let supplier_b = f.person("qa-escopo-fornecedor-b", true).await;
    f.join_access_company(&s.admin, &supplier_b, &s.company)
        .await;
    f.grant_on(s, &c2, &supplier_b, Role::Supplier, vec![], "0")
        .await;
    // NC da obra B com evidência.
    let nc_b = f
        .qa(
            &reviewer_b,
            "nc_open",
            &q.other,
            "",
            0,
            &[
                ("requirement", &long("Requisito B")),
                ("finding", &long("Constatação B")),
                ("responsible", &reviewer_b.id.to_string()),
                ("due", &day(4)),
            ],
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let v = f
        .qa_detail(&reviewer_b, &q.other, Some(&nc_b), None)
        .await
        .version;
    f.qa(
        &reviewer_b,
        "nc_evidence",
        &q.other,
        &nc_b,
        v,
        &[("document", &q.foreign), ("caption", "Foto fictícia B")],
    )
    .await
    .unwrap();
    // Advertência da obra B, emitida ao fornecedor B, com anexo da obra B.
    let wb = f
        .qa(
            mgr,
            "warning_create",
            &q.other,
            "",
            0,
            &[
                ("contract", &c2),
                ("subject", "Advertência da obra B"),
                ("facts", &long("Fatos B")),
            ],
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let v = f.qa_detail(mgr, &q.other, None, Some(&wb)).await.version;
    f.qa(
        mgr,
        "warning_save",
        &q.other,
        &wb,
        v,
        &[
            ("subject", "Advertência da obra B"),
            ("facts", &long("Fatos B")),
            ("recipient", &supplier_b.id.to_string()),
        ],
    )
    .await
    .unwrap();
    // Fornecedor de outro contrato não é destinatário (troca de identificador).
    let v = f.qa_detail(mgr, &q.other, None, Some(&wb)).await.version;
    qa_code(
        f.qa(
            mgr,
            "warning_save",
            &q.other,
            &wb,
            v,
            &[
                ("subject", "Advertência da obra B"),
                ("facts", &long("Fatos B")),
                ("recipient", &q.supplier.id.to_string()),
            ],
        )
        .await,
        "invalid_input",
        "vínculo vigente de Fornecedor",
    );
    // Arquivo da obra A não entra na advertência da obra B (fora da obra e do contrato).
    let v = f.qa_detail(mgr, &q.other, None, Some(&wb)).await.version;
    qa_code(
        f.qa(
            mgr,
            "warning_attach",
            &q.other,
            &wb,
            v,
            &[("document", &q.photo), ("caption", "Troca fictícia")],
        )
        .await,
        "invalid_input",
        "da obra ou do contrato",
    );
    f.qa(
        mgr,
        "warning_attach",
        &q.other,
        &wb,
        v,
        &[("document", &q.foreign), ("caption", "Foto fictícia B")],
    )
    .await
    .unwrap();
    let v = f.qa_detail(mgr, &q.other, None, Some(&wb)).await.version;
    f.qa(mgr2, "warning_issue", &q.other, &wb, v, &[])
        .await
        .unwrap();
    // Advertência da obra A emitida ao fornecedor A, com nova revisão em rascunho.
    let wa = f.qa_warning(&q).await;
    f.qa_simple(&q, mgr2, &wa, "warning_issue", &[])
        .await
        .unwrap();
    f.qa_simple(
        &q,
        mgr,
        &wa,
        "warning_revise",
        &[("reason", &long("Rascunho fictício"))],
    )
    .await
    .unwrap();
    let v = f.qa_wv(&q, &wa).await;
    f.qa(
        mgr,
        "warning_attach",
        &q.work,
        &wa,
        v,
        &[("document", &q.pdf), ("caption", "Relatório fictício")],
    )
    .await
    .unwrap();
    // O fornecedor A vê só a advertência do seu contrato, sem rascunho.
    let state = f.qa_view(&q.supplier, None, None, None).await.unwrap();
    assert!(state.works.is_empty(), "{:?}", state.works);
    assert_eq!(state.received.len(), 1);
    assert_eq!(state.received[0].id, wa);
    for (work, nc, w) in [
        (Some(q.other.as_str()), None, Some(wb.as_str())),
        (None, None, Some(wb.as_str())),
        (Some(q.other.as_str()), Some(nc_b.as_str()), None),
        (Some(q.work.as_str()), Some(nc_b.as_str()), None),
    ] {
        qa_code(
            f.qa_view(&q.supplier, work, nc, w).await,
            "quality_unavailable",
            "fora do seu acesso",
        );
    }
    let d = f.qa_detail(&q.supplier, &q.work, None, Some(&wa)).await;
    assert!(
        d.sections.iter().all(|s| s.title != "Revisão 2"),
        "rascunho escondido"
    );
    let own = d
        .sections
        .iter()
        .find(|s| s.title == "Revisão 1")
        .unwrap()
        .files[0]
        .clone();
    assert!(own.href.contains(&wa));
    // Arquivos: o próprio anexo sai sem localização; o da obra B, o do rascunho e a
    // evidência da NC não saem, nem trocando identificadores.
    let target = |href: &str| {
        let parts: BTreeMap<&str, Uuid> = href
            .split('?')
            .nth(1)
            .unwrap()
            .split('&')
            .map(|kv| {
                let (k, v) = kv.split_once('=').unwrap();
                (k, Uuid::parse_str(v).unwrap())
            })
            .collect();
        match (
            parts.get("advertencia"),
            parts.get("anexo"),
            parts.get("nc"),
            parts.get("evidencia"),
        ) {
            (Some(w), Some(a), _, _) => QualityFileTarget::Attachment {
                warning: *w,
                attachment: *a,
            },
            (_, _, Some(n), Some(e)) => QualityFileTarget::Evidence {
                nc: *n,
                evidence: *e,
            },
            _ => unreachable!(),
        }
    };
    let file = f
        .service
        .quality_file(&q.supplier.token, &q.st.files, target(&own.href))
        .await
        .unwrap();
    assert_eq!(file.media_type, "image/jpeg");
    assert_eq!(
        canteiro_domain::field_diary::file_coordinate(&file.bytes),
        canteiro_domain::field_diary::FileCoordinate::Absent,
        "imagem servida sem coordenada"
    );
    assert!(!file.bytes.windows(4).any(|w| w == b"Exif"));
    let mgr_view = f.qa_detail(mgr, &q.other, None, Some(&wb)).await;
    let foreign_href = mgr_view
        .sections
        .iter()
        .find(|s| s.title == "Revisão 1")
        .unwrap()
        .files[0]
        .href
        .clone();
    let draft_href = f
        .qa_detail(mgr, &q.work, None, Some(&wa))
        .await
        .sections
        .iter()
        .find(|s| s.title == "Revisão 2")
        .unwrap()
        .files
        .iter()
        .find(|x| x.label.contains("Relatório"))
        .unwrap()
        .href
        .clone();
    let evidence_href = f
        .qa_detail(&reviewer_b, &q.other, Some(&nc_b), None)
        .await
        .sections
        .iter()
        .find(|s| s.title == "Evidências")
        .unwrap()
        .files[0]
        .href
        .clone();
    let (
        QualityFileTarget::Attachment {
            attachment: foreign_att,
            ..
        },
        QualityFileTarget::Attachment { warning: own_w, .. },
    ) = (target(&foreign_href), target(&own.href))
    else {
        unreachable!()
    };
    for t in [
        target(&foreign_href),
        target(&draft_href),
        target(&evidence_href),
        // Troca: advertência própria com o anexo da obra B.
        QualityFileTarget::Attachment {
            warning: own_w,
            attachment: foreign_att,
        },
    ] {
        qa_code(
            f.service
                .quality_file(&q.supplier.token, &q.st.files, t)
                .await,
            "quality_unavailable",
            "fora do seu acesso",
        );
    }
    // O gestor recebe o PDF do rascunho como guardado.
    let pdf = f
        .service
        .quality_file(&mgr.token, &q.st.files, target(&draft_href))
        .await
        .unwrap();
    assert!(pdf.bytes.starts_with(b"%PDF"));
    // O banco repete: com o papel de execução, o fornecedor A não lê nada de B nem o
    // rascunho de A.
    for sql in [
        format!("SELECT count(*) FROM canteiro.quality_warnings WHERE id='{wb}'"),
        format!("SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{wb}'"),
        format!(
            "SELECT count(*) FROM canteiro.quality_warning_attachments a JOIN canteiro.quality_warning_revisions r ON r.id=a.revision_id WHERE r.warning_id='{wb}'"
        ),
        format!("SELECT count(*) FROM canteiro.quality_warning_sends WHERE warning_id='{wb}'"),
        format!("SELECT count(*) FROM canteiro.quality_nonconformities WHERE id='{nc_b}'"),
        format!("SELECT count(*) FROM canteiro.quality_nc_evidence WHERE nc_id='{nc_b}'"),
        format!("SELECT count(*) FROM canteiro.quality_nc_steps WHERE nc_id='{nc_b}'"),
        format!(
            "SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{wa}' AND state='draft'"
        ),
    ] {
        assert_eq!(f.ct_seen(t, &q.supplier, &sql).await, 0, "{sql}");
    }
    assert_eq!(
        f.ct_seen(
            t,
            &q.supplier,
            &format!(
                "SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{wa}'"
            )
        )
        .await,
        1
    );
    // Fornecedor A não responde à advertência B, nem direto no banco.
    qa_code(
        f.qa(
            &q.supplier,
            "warning_respond",
            &q.other,
            &wb,
            1,
            &[("body", &long("Resposta indevida"))],
        )
        .await,
        "quality_unavailable",
        "fora do seu acesso",
    );
    let rb: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id::text FROM canteiro.quality_warning_revisions WHERE warning_id='{wb}'"
    )))
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let direct = f
        .ct_statement(t, &q.supplier, &format!(
            "INSERT INTO canteiro.quality_warning_responses(tenant_id,id,warning_id,revision_id,number,body,created_by) VALUES('{t}',gen_random_uuid(),'{wb}','{rb}',1,'Resposta indevida fictícia','{}')", q.supplier.id))
        .await
        .unwrap();
    assert!(direct.contains("Responde só o destinatário"), "{direct}");
    // Funções internas não são executáveis pelo papel de execução.
    let direct = f
        .ct_statement(
            t,
            &q.supplier,
            &format!(
                "SELECT canteiro.quality_recipient_ok('{t}','{c2}','{}')",
                q.supplier.id
            ),
        )
        .await
        .unwrap();
    assert!(direct.starts_with("42501"), "{direct}");
    // A entrega pela fila só roda sem pessoa na transação.
    assert_eq!(
        f.ct_seen(
            t,
            &q.supplier,
            &format!(
                "SELECT count(*) FROM canteiro.quality_warning_delivery('{t}', gen_random_uuid())"
            )
        )
        .await,
        0
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_wrong_company_and_wrong_work_get_the_same_answer() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-empresa").await;
    let nc = f.qa_open(&q, &q.fd.reviewer, &q.fd.writer, &day(5)).await;
    let w = f.qa_warning(&q).await;
    // Pessoa de outra empresa, com a própria empresa ativa.
    let other = f.person("qa-empresa-outra", true).await;
    let (company_b, _) = f.create(&other, "Construtora Fictícia Outra").await;
    f.select(&other, &company_b).await;
    for (action, target) in [
        ("nc_correct", nc.as_str()),
        ("warning_issue", w.as_str()),
        ("nc_open", ""),
    ] {
        let r = f
            .qa(
                &other,
                action,
                &q.work,
                target,
                1,
                &[("correction", &long("Correção"))],
            )
            .await;
        let e = r.unwrap_err();
        assert!(
            matches!(e.code(), "quality_unavailable"),
            "{action}: {} {}",
            e.code(),
            e.message()
        );
    }
    qa_code(
        f.qa_view(&other, Some(&q.work), None, None).await,
        "quality_unavailable",
        "fora do seu acesso",
    );
    qa_code(
        f.qa_view(&other, None, None, Some(&w)).await,
        "quality_unavailable",
        "fora do seu acesso",
    );
    assert_eq!(
        f.ct_seen(
            &company_b,
            &other,
            "SELECT count(*) FROM canteiro.quality_nonconformities"
        )
        .await,
        0
    );
    // Contexto de outra empresa no comando: recusa antes de qualquer efeito.
    let s = f.current_scope(&q.fd.reviewer).await;
    let command = QualityCommand {
        context: QualityContext {
            organization_id: company_b.clone(),
            context_version: s.context_version,
        },
        action: "nc_open".into(),
        work_id: q.work.clone(),
        target_id: String::new(),
        expected_version: 0,
        fields: BTreeMap::new(),
    };
    qa_code(
        f.service
            .quality_execute(&q.fd.reviewer.token, command, Some(Uuid::new_v4()))
            .await,
        "context_changed",
        "empresa ativa mudou",
    );
    // Obra errada: NC da obra A citada com a obra B.
    qa_code(
        f.qa(&q.fd.reviewer, "nc_return", &q.other, &nc, 1, &[])
            .await,
        "quality_unavailable",
        "",
    );
    // Membro sem vínculo na obra.
    qa_code(
        f.qa_view(&q.fd.outsider, Some(&q.work), None, None).await,
        "quality_unavailable",
        "Consultar na obra",
    );
    // Ação inexistente e campos demais.
    qa_code(
        f.qa(&q.fd.reviewer, "nc_delete", &q.work, &nc, 1, &[])
            .await,
        "invalid_input",
        "ação oferecida",
    );
    let many: Vec<(String, String)> = (0..13).map(|i| (format!("c{i}"), "x".into())).collect();
    let refs: Vec<(&str, &str)> = many.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    qa_code(
        f.qa(&q.fd.reviewer, "nc_open", &q.work, "", 0, &refs).await,
        "invalid_input",
        "campos demais",
    );
    // Sem chave de operação.
    let command = QualityCommand {
        context: QualityContext {
            organization_id: q.t.clone(),
            context_version: s.context_version,
        },
        action: "nc_open".into(),
        work_id: q.work.clone(),
        target_id: String::new(),
        expected_version: 0,
        fields: BTreeMap::new(),
    };
    qa_code(
        f.service
            .quality_execute(&q.fd.reviewer.token, command, None)
            .await,
        "operation_key_required",
        "Atualize a página",
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_database_guards_refuse_direct_instructions() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-banco").await;
    let (t, work, writer, reviewer) = (&q.t, &q.work, &q.fd.writer, &q.fd.reviewer);
    let insert_nc = |by: &Person, responsible: &Person, due: &str| {
        format!(
            "INSERT INTO canteiro.quality_nonconformities(tenant_id,id,work_id,number,requirement,finding,responsible_id,due_date,state,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{work}',1,'Requisito fictício direto','Constatação fictícia direta','{}','{due}','open','{b}','{b}')",
            responsible.id,
            b = by.id
        )
    };
    for (who, responsible, due, part) in [
        (writer, writer, day(3), "Conferir medição"),
        (reviewer, &q.fd.viewer, day(3), "Registrar execução"),
        (reviewer, writer, day(-1), "730 dias"),
        (reviewer, writer, day(800), "730 dias"),
    ] {
        let r = f
            .ct_statement(t, who, &insert_nc(who, responsible, &due))
            .await
            .unwrap();
        assert!(r.contains(part), "{part}: {r}");
    }
    // Em nome de outra pessoa.
    let r = f
        .ct_statement(t, reviewer, &format!(
            "INSERT INTO canteiro.quality_nonconformities(tenant_id,id,work_id,number,requirement,finding,responsible_id,due_date,state,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{work}',1,'Requisito fictício direto','Constatação fictícia direta','{w}','{}','open','{w}','{w}')", day(3), w = writer.id))
        .await
        .unwrap();
    assert!(r.contains("em nome próprio"), "{r}");
    // Aberta não pula para encerrada; correção só pelo responsável com evidência.
    let nc = f.qa_open(&q, reviewer, writer, &day(5)).await;
    let v = 1;
    for (who, sql, part) in [
        (
            reviewer,
            format!(
                "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{r}', state='closed', correction='Correção fictícia direta', corrected_by='{r}', closing_note='Aceite fictício direto', closed_by='{r}' WHERE id='{nc}'",
                v + 1,
                r = reviewer.id
            ),
            "não é permitida",
        ),
        (
            writer,
            format!(
                "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{w}', state='correction_informed', correction='Correção fictícia direta', corrected_by='{w}' WHERE id='{nc}'",
                v + 1,
                w = writer.id
            ),
            "evidência da correção",
        ),
        // Colunas permanentes e remoção nem são permitidas ao papel de execução.
        (
            reviewer,
            format!(
                "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{r}', requirement='Requisito trocado direto' WHERE id='{nc}'",
                v + 1,
                r = reviewer.id
            ),
            "42501",
        ),
        (
            reviewer,
            format!(
                "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{r}', responsible_id='{r}' WHERE id='{nc}'",
                v + 1,
                r = reviewer.id
            ),
            "42501",
        ),
        (
            reviewer,
            format!("DELETE FROM canteiro.quality_nonconformities WHERE id='{nc}'"),
            "42501",
        ),
        (
            reviewer,
            format!(
                "UPDATE canteiro.quality_nonconformities SET version=version+5, updated_by='{}' WHERE id='{nc}'",
                reviewer.id
            ),
            "avança a versão",
        ),
    ] {
        let r = f.ct_statement(t, who, &sql).await.unwrap();
        assert!(r.contains(part), "{part}: {r}");
    }
    // Evidência: só em NC aberta, da própria pessoa, com resumo conferido.
    let r = f
        .ct_statement(t, writer, &format!(
            "INSERT INTO canteiro.quality_nc_evidence(tenant_id,id,nc_id,cycle,kind,document_id,document_version_id,sha256,caption,created_by) SELECT '{t}',gen_random_uuid(),'{nc}',1,'correction',d.id,v.id,decode('{}','hex'),'Resumo trocado','{}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{}'",
            "cd".repeat(32), writer.id, q.photo))
        .await
        .unwrap();
    assert!(r.contains("resumo informado"), "{r}");
    let r = f
        .ct_statement(t, reviewer, &format!(
            "INSERT INTO canteiro.quality_nc_evidence(tenant_id,id,nc_id,cycle,kind,document_id,document_version_id,sha256,caption,created_by) SELECT '{t}',gen_random_uuid(),'{nc}',1,'correction',d.id,v.id,v.sha256,'Correção de outra pessoa','{}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{}'",
            reviewer.id, q.photo))
        .await
        .unwrap();
    assert!(r.contains("responsável pela correção"), "{r}");
    // Advertência: rascunho só por gestor; emissão exige destinatário autorizado e envio.
    let w = f.qa_warning(&q).await;
    let r = f
        .ct_statement(t, writer, &format!("UPDATE canteiro.quality_warning_revisions SET facts='Fatos trocados por quem não gere', updated_by='{}', version=version+1 WHERE warning_id='{w}'", writer.id))
        .await;
    // O executor nem vê a revisão em rascunho: nada muda.
    assert!(
        r.is_none() || r.as_deref().unwrap().contains("gestor ativo"),
        "{r:?}"
    );
    assert_eq!(f.qa_count(&format!("SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{w}' AND facts LIKE 'Fatos trocados%'")).await, 0);
    let m2 = q.fd.d.mgr2.id;
    let r = f
        .ct_direct(t, &q.fd.d.mgr2, &format!("UPDATE canteiro.quality_warning_revisions SET state='issued', issued_by='{m2}', updated_by='{m2}', version=version+1 WHERE warning_id='{w}'"))
        .await
        .unwrap();
    assert!(r.contains("envio ao destinatário"), "{r}");
    let r = f
        .ct_statement(t, &q.fd.d.mgr2, &format!("UPDATE canteiro.quality_warning_revisions SET recipient_id='{}', updated_by='{m2}', version=version+1 WHERE warning_id='{w}'", writer.id))
        .await
        .unwrap();
    assert!(r.contains("vínculo de Fornecedor"), "{r}");
    let r = f
        .ct_statement(t, &q.fd.d.mgr2, &format!("UPDATE canteiro.quality_warning_revisions SET editors=ARRAY['{m2}']::uuid[], updated_by='{m2}', version=version+1 WHERE warning_id='{w}'"))
        .await
        .unwrap();
    assert!(r.starts_with("42501"), "coluna sem permissão: {r}");
    let r = f
        .ct_statement(t, &q.fd.d.mgr2, "TRUNCATE canteiro.quality_warning_sends")
        .await
        .unwrap();
    assert!(r.starts_with("42501"), "{r}");
}
