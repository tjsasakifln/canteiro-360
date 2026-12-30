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
    /// Outra foto JPEG da obra A, com conteúdo próprio (comentário JPEG fictício): cada
    /// arquivo entra uma vez por NC (revisão 029, I5).
    async fn qa_new_photo(&self, q: &Qa) -> String {
        let base = sea_jpeg();
        let note = format!("foto ficticia {}", Uuid::new_v4());
        let mut bytes = base[..2].to_vec();
        bytes.extend_from_slice(&[0xff, 0xfe]);
        bytes.extend_from_slice(&((note.len() + 2) as u16).to_be_bytes());
        bytes.extend_from_slice(note.as_bytes());
        bytes.extend_from_slice(&base[2..]);
        self.fd_photo(&q.st, &q.fd.d.b.d.s, &q.work, &bytes, "fotografia")
            .await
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
            both,
            &nc,
            "nc_correct",
            &[("correction", &long("Correção"))],
        )
        .await,
        "quality_record_denied",
        "responsável pela correção",
    );
    // Revisão 029, I3: quem registra só como Fornecedor nem vê a NC de outra pessoa sem
    // contrato citado.
    qa_code(
        f.qa(
            &q.fd.writer2,
            "nc_correct",
            &q.work,
            &nc,
            1,
            &[("correction", &long("Correção"))],
        )
        .await,
        "quality_unavailable",
        "fora do seu acesso",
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
    // Revisão 029, I5: a foto da constatação não serve de evidência da correção, e o
    // mesmo arquivo não entra duas vezes, na aplicação e no banco.
    qa_code(
        f.qa_evidence(&q, writer, &nc, &q.photo).await,
        "quality_evidence_repeated",
        "cada arquivo entra uma vez",
    );
    let fixed = f.qa_new_photo(&q).await;
    f.qa_evidence(&q, writer, &nc, &fixed).await.unwrap();
    qa_code(
        f.qa_evidence(&q, writer, &nc, &fixed).await,
        "quality_evidence_repeated",
        "Documentos",
    );
    let direct = f
        .ct_statement(&q.t, writer, &format!(
            "INSERT INTO canteiro.quality_nc_evidence(tenant_id,id,nc_id,cycle,kind,document_id,document_version_id,sha256,caption,created_by) SELECT '{}',gen_random_uuid(),'{nc}',1,'correction',d.id,v.id,v.sha256,'Repetida fictícia','{}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{}'",
            q.t, writer.id, q.photo))
        .await
        .unwrap();
    assert!(direct.contains("cada arquivo entra uma vez"), "{direct}");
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
    let again = f.qa_new_photo(&q).await;
    f.qa_evidence(&q, writer, &nc, &again).await.unwrap();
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
    let second = f.qa_new_photo(&q).await;
    f.qa_evidence(&q, writer, &nc, &second).await.unwrap();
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
        // Revisão 029-fix, m-3: a reescrita do comprovante vem antes da exclusão, que a chave
        // estrangeira do registro de resultados também barraria.
        format!(
            "UPDATE canteiro.quality_warning_sends SET recipient_email='outra@example.test' WHERE warning_id='{w}'"
        ),
        format!("DELETE FROM canteiro.quality_warning_sends WHERE warning_id='{w}'"),
    ] {
        let direct = f.ct_statement(&q.t, mgr, &sql).await;
        // Recusa do guarda (definitiva) ou falta de permissão do papel de execução.
        assert!(
            direct.as_deref().is_some_and(|d| d.starts_with("42501")),
            "{sql}: {direct:?}"
        );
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
    // Revisão 029, I1: sem aviso entregue, a cópia por e-mail é descartada.
    let o = f.qa_outbox_of(&w, 3, 1).await;
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro_auth.mail_outbox WHERE source_id='{o}' AND discarded_at IS NOT NULL AND released_at IS NULL")).await,
        1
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
        "ativo desta obra",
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
    // Revisão 029, I2: o PDF do contrato não entra como anexo (quem consulta a obra o
    // veria por Documentos depois da emissão); um PDF da obra entra.
    let v = f.qa_wv(&q, &wa).await;
    qa_code(
        f.qa(
            mgr,
            "warning_attach",
            &q.work,
            &wa,
            v,
            &[("document", &q.pdf), ("caption", "Relatório fictício")],
        )
        .await,
        "invalid_input",
        "ativo desta obra",
    );
    let work_pdf = f.qa_pdf(&q.st, &q.fd.d.b.d.s, &q.work).await;
    f.qa(
        mgr,
        "warning_attach",
        &q.work,
        &wa,
        v,
        &[("document", &work_pdf), ("caption", "Relatório fictício")],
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

// ---------------------------------------------------------------------------------------
// Correção das revisões 028-fix e 029 (migração 0056).

impl Fixture {
    /// Mensagem da fila da tentativa `attempt` da revisão `number`.
    async fn qa_outbox_of(&self, w: &str, number: i32, attempt: i32) -> Uuid {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT s.outbox_id FROM canteiro.quality_warning_sends s JOIN canteiro.quality_warning_revisions r ON r.id=s.revision_id WHERE s.warning_id='{w}' AND r.number={number} AND s.attempt={attempt}"
        )))
        .fetch_one(&self.admin)
        .await
        .unwrap()
    }
    async fn qa_nc_ids(&self, p: &Person, work: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .qa_view(p, Some(work), None, None)
            .await
            .unwrap()
            .work
            .unwrap()
            .items
            .into_iter()
            .filter(|i| i.kind == "nc")
            .map(|i| i.id)
            .collect();
        v.sort();
        v
    }
    async fn qa_history(&self, p: &Person) -> canteiro_contracts::history::HistoryResponse {
        self.service
            .history_context(&p.token, None, false)
            .await
            .unwrap()
    }
}

/// Revisão 029, B1, M2 e M6: o resultado de cada tentativa é gravado pelo banco, só de
/// inclusão; a advertência com resultado não volta à fila pela tela de comunicações, pela
/// API nem por instrução direta; a ficha lê o resultado gravado e mostra falhas temporárias.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_send_proof_is_immutable_and_generic_retry_is_refused() {
    use canteiro_contracts::history::{HistoryCommand, HistoryContext};
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-prova").await;
    let (mgr, mgr2) = (&q.fd.d.mgr, &q.fd.d.mgr2);
    let admin = &q.fd.d.b.d.s.admin;
    f.qa_dispatch(Drain, 5).await;
    let w = f.qa_warning(&q).await;
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    let o1 = f.qa_outbox_of(&w, 1, 1).await;
    // Falha temporária: a ficha mostra a tentativa e que o sistema tenta de novo (M6).
    f.qa_dispatch(Down, 5).await;
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 1")
            .lines
            .iter()
            .any(|l| l.starts_with("Envio 1") && l.contains("falha temporária")),
        "{:?}",
        d.sections
    );
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.quality_warning_send_events WHERE outcome='retrying' AND send_id=(SELECT id FROM canteiro.quality_warning_sends WHERE outbox_id='{o1}')")).await,
        1
    );
    // Tentativas esgotadas: falha final gravada e cópia por e-mail descartada.
    f.so_replica(&format!(
        "UPDATE canteiro.outbox SET available_at=clock_timestamp() WHERE id='{o1}'"
    ))
    .await;
    f.qa_dispatch(Down, 1).await;
    assert_eq!(f.qa_outbox("failed").await, 1);
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro_auth.mail_outbox WHERE source_id='{o1}' AND discarded_at IS NOT NULL AND delivered_at IS NULL")).await,
        1
    );
    // Caminho do ataque pela tela de comunicações: sem botão, com a saída escrita.
    let h = f.qa_history(admin).await;
    let c = h
        .state
        .communications
        .iter()
        .find(|c| c.id == o1.to_string())
        .unwrap()
        .clone();
    assert_eq!(c.status, "failed");
    assert!(!c.retry, "{c:?}");
    assert!(
        c.retry_hint
            .as_deref()
            .is_some_and(|t| t.contains("ficha da advertência")),
        "{c:?}"
    );
    // Pela API do histórico: recusa com código e saída próprios, nada muda.
    let e = f
        .service
        .history_execute(
            &admin.token,
            HistoryCommand::RetryDelivery {
                context: HistoryContext {
                    organization_id: h.state.organization.as_ref().unwrap().id.clone(),
                    context_version: h.state.context_version,
                },
                message_id: c.id.clone(),
                message_version: c.version,
            },
            Some(Uuid::new_v4()),
        )
        .await
        .unwrap_err();
    assert_eq!(e.error.code(), "quality_retry_elsewhere");
    assert!(
        e.error.message().contains("Enviar de novo"),
        "{}",
        e.error.message()
    );
    assert_eq!(f.qa_outbox("failed").await, 1);
    // Por instrução direta: nem o papel de execução nem o dono recolocam na fila.
    let direct = f
        .ct_statement(&q.t, mgr, &format!(
            "UPDATE canteiro.outbox SET status='pending', last_error=NULL, version=version+1 WHERE id='{o1}'"
        ))
        .await
        .unwrap();
    assert!(direct.contains("não volta à fila"), "{direct}");
    let owner = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "UPDATE canteiro.outbox SET status='delivered', delivered_at=clock_timestamp() WHERE id='{o1}'"
    )))
    .execute(&f.admin)
    .await
    .unwrap_err();
    assert!(owner.to_string().contains("não volta à fila"), "{owner}");
    // O resultado gravado é só de inclusão.
    // Revisão 029-fix, m-3: alterações que nenhuma outra restrição barra (sem mudar o
    // resultado final, que o índice único também protegeria).
    for sql in [
        "UPDATE canteiro.quality_warning_send_events SET code=code",
        "DELETE FROM canteiro.quality_warning_send_events",
    ] {
        let direct = f.ct_statement(&q.t, mgr, sql).await;
        assert!(
            direct.as_deref().is_some_and(|d| d.starts_with("42501")),
            "{sql}: {direct:?}"
        );
        let owner = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&f.admin)
            .await
            .unwrap_err();
        assert!(
            owner.to_string().contains("não podem ser alterados"),
            "{owner}"
        );
    }
    // A ficha continua lendo a falha e oferece a nova tentativa, que tem comprovante próprio.
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 1")
            .lines
            .iter()
            .any(|l| l.starts_with("Envio 1") && l.contains("Falha de comunicação em")),
        "{:?}",
        d.sections
    );
    assert!(offers(&d, "warning_resend"));
    f.qa_simple(&q, mgr, &w, "warning_resend", &[])
        .await
        .unwrap();
    f.qa_deliver().await;
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    let lines = &section(&d, "Revisão 1").lines;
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
    // Queda entre entregar o aviso e confirmar (M2): a nova passada confirma a entrega
    // já feita, sem falha e sem aviso repetido.
    f.qa_simple(
        &q,
        mgr,
        &w,
        "warning_revise",
        &[("reason", &long("Revisão para a queda fictícia"))],
    )
    .await
    .unwrap();
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    let o3 = f.qa_outbox_of(&w, 2, 1).await;
    let worker = OutboxWorker::new(f.database.clone());
    let tenant = Uuid::parse_str(&q.t).unwrap();
    worker.claim(tenant, o3, 1).await.unwrap().unwrap();
    assert!(
        worker
            .deliver_notice(tenant, o3, q.supplier.id, "Advertência", "Entrega fictícia")
            .await
            .unwrap()
    );
    // O destinatário perde o vínculo depois da entrega e antes da confirmação.
    f.so_replica(&format!(
        "UPDATE canteiro.access_grants SET valid_until=clock_timestamp() WHERE user_id='{}'",
        q.supplier.id
    ))
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(1_300)).await;
    f.qa_deliver().await;
    assert_eq!(
        f.qa_count(&format!(
            "SELECT count(*) FROM canteiro.outbox WHERE id='{o3}' AND status='delivered'"
        ))
        .await,
        1
    );
    assert_eq!(
        f.qa_count(&format!(
            "SELECT count(*) FROM canteiro.notices WHERE source_id='{o3}'"
        ))
        .await,
        1
    );
}

/// Revisão 029, B1 e I1: revisão anterior não é entregue depois de outra emitida; a cópia
/// por e-mail fica retida até a entrega do aviso, sai uma vez com dois processos de
/// entrega e dois consumidores de e-mail, e não traz o conteúdo da advertência.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_old_revision_is_not_delivered_and_mail_follows_the_notice_once() {
    let f = Fixture::new(6).await;
    let q = f.qa_setup("qa-correio").await;
    let (mgr, mgr2) = (&q.fd.d.mgr, &q.fd.d.mgr2);
    f.qa_dispatch(Drain, 5).await;
    let w = f.qa_warning(&q).await;
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    let o1 = f.qa_outbox_of(&w, 1, 1).await;
    // Retida: sem entrega do aviso, a fila de e-mail não entrega a cópia.
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro_auth.mail_outbox WHERE source_id='{o1}' AND released_at IS NULL AND token_id IS NULL")).await,
        1
    );
    let early = f.service.pending_mail(50).await.unwrap();
    assert!(early.iter().all(|m| m.kind != "quality_warning"));
    // Antes da entrega, outra revisão é emitida: a anterior não chega depois dela.
    f.qa_simple(
        &q,
        mgr,
        &w,
        "warning_revise",
        &[("reason", &long("Correção de fato antes da entrega"))],
    )
    .await
    .unwrap();
    f.qa_save(&q, &w, &long("Fatos corrigidos antes da entrega"))
        .await
        .unwrap();
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    let o2 = f.qa_outbox_of(&w, 2, 1).await;
    // Dois processos de entrega ao mesmo tempo.
    tokio::join!(f.qa_deliver(), f.qa_deliver());
    f.qa_deliver().await;
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.outbox WHERE id='{o1}' AND status='failed' AND last_error='superseded'")).await,
        1
    );
    assert_eq!(
        f.qa_count(&format!(
            "SELECT count(*) FROM canteiro.notices WHERE source_id IN ('{o1}','{o2}')"
        ))
        .await,
        1
    );
    assert_eq!(
        f.qa_count(&format!(
            "SELECT count(*) FROM canteiro.notices WHERE source_id='{o2}'"
        ))
        .await,
        1
    );
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 1")
            .lines
            .iter()
            .any(|l| l.contains("para não chegar depois da mais nova")),
        "{:?}",
        d.sections
    );
    // Revisão 029-fix, m-2: a cópia da revisão superada aparece como não enviada porque o
    // aviso não foi entregue; m-7: cada revisão mostra a codificação do próprio resumo.
    assert!(
        section(&d, "Revisão 1")
            .lines
            .iter()
            .any(|l| l.contains("Cópia por e-mail não enviada, porque o aviso não foi entregue")),
        "{:?}",
        d.sections
    );
    for title in ["Revisão 1", "Revisão 2"] {
        assert!(
            section(&d, title).lines.iter().any(|l| l
                .contains("Resumo do conteúdo emitido (SHA-256, codificação C360-QUALIDADE-2)")),
            "{:?}",
            d.sections
        );
    }
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.quality_warning_revisions WHERE warning_id='{w}' AND summary_ruleset='C360-QUALIDADE-2'")).await,
        2
    );
    // Cópia da revisão anterior descartada; a da revisão 2 liberada uma vez.
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro_auth.mail_outbox WHERE source_id='{o1}' AND discarded_at IS NOT NULL")).await,
        1
    );
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro_auth.mail_outbox WHERE source_id='{o2}' AND released_at IS NOT NULL AND discarded_at IS NULL")).await,
        1
    );
    // Dois consumidores de e-mail ao mesmo tempo: um só recebe a cópia.
    let (x, y) = tokio::join!(f.service.pending_mail(50), f.service.pending_mail(50));
    let mails: Vec<_> = x
        .unwrap()
        .into_iter()
        .chain(y.unwrap())
        .filter(|m| m.kind == "quality_warning")
        .collect();
    assert_eq!(mails.len(), 1);
    let m = &mails[0];
    assert_eq!(m.email, q.supplier.email);
    assert!(
        m.subject.starts_with("Advertência do contrato"),
        "{}",
        m.subject
    );
    assert!(m.body.contains("revisão 2"), "{}", m.body);
    assert!(!m.body.contains("Fatos corrigidos"), "{}", m.body);
    assert!(m.token.is_empty());
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 2")
            .lines
            .iter()
            .any(|l| l.contains("Cópia por e-mail na fila")),
        "{:?}",
        d.sections
    );
    f.service.mark_mail_delivered(&m.id).await.unwrap();
    let again = f.service.pending_mail(50).await.unwrap();
    assert!(again.iter().all(|m| m.kind != "quality_warning"));
    let d = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        section(&d, "Revisão 2")
            .lines
            .iter()
            .any(|l| l.contains("Cópia por e-mail enviada")),
        "{:?}",
        d.sections
    );
    // Liberar de novo não muda nada; uma origem tem uma cópia só.
    let worker = OutboxWorker::new(f.database.clone());
    let tenant = Uuid::parse_str(&q.t).unwrap();
    assert!(!worker.release_mail(tenant, o2).await.unwrap());
    let dup = sqlx::query("INSERT INTO canteiro_auth.mail_outbox(id,source_tenant,source_id,payload) VALUES(gen_random_uuid(),$1,$2,'\\x00'::bytea)")
        .bind(tenant)
        .bind(o2)
        .execute(&f.admin)
        .await
        .unwrap_err();
    assert_eq!(
        dup.as_database_error().unwrap().code().as_deref(),
        Some("23505")
    );
    // Cópia sem origem e sem código é recusada pelo banco.
    let orphan = sqlx::query("INSERT INTO canteiro_auth.mail_outbox(id,payload) VALUES(gen_random_uuid(),'\\x00'::bytea)")
        .execute(&f.admin)
        .await
        .unwrap_err();
    assert_eq!(
        orphan.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    Box::pin(codes_go_before_copies(&f, &q)).await;
}

/// Revisão 029-fix, I-1: código de acesso pedido depois de muitas cópias liberadas sai
/// primeiro; cópia tem limite de tentativas (repetido no banco) e de retenção.
async fn codes_go_before_copies(f: &Fixture, q: &Qa) {
    let tenant = Uuid::parse_str(&q.t).unwrap();
    let store = canteiro_persistence::auth::AuthStore::new(f.database.clone());
    // 30 cópias fictícias liberadas e criadas antes do código.
    for _ in 0..30 {
        sqlx::query("INSERT INTO canteiro_auth.mail_outbox(id,source_tenant,source_id,payload,released_at,created_at) VALUES(gen_random_uuid(),$1,gen_random_uuid(),'\\x00'::bytea,clock_timestamp(),clock_timestamp()-interval '1 hour')")
            .bind(tenant)
            .execute(&f.admin)
            .await
            .unwrap();
    }
    let token = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.tokens(id,user_id,purpose,token_hash,expires_at) VALUES($1,$2,'reset_password',sha256($1::text::bytea),clock_timestamp()+interval '30 minutes')")
        .bind(token)
        .bind(q.supplier.id)
        .execute(&f.admin)
        .await
        .unwrap();
    let code = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO canteiro_auth.mail_outbox(id,token_id,payload) VALUES($1,$2,'\\x00'::bytea)",
    )
    .bind(code)
    .bind(token)
    .execute(&f.admin)
    .await
    .unwrap();
    let first = store.claim_mail(1).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, code, "o código de acesso vai antes das cópias");
    let clean = "UPDATE canteiro_auth.mail_outbox SET discarded_at=clock_timestamp(),payload='\\x'::bytea WHERE delivered_at IS NULL AND discarded_at IS NULL AND octet_length(payload)=1";
    sqlx::query(clean).execute(&f.admin).await.unwrap();
    // Tentativas: a cópia que já tentou 5 vezes não é mais pega e é descartada; o banco
    // recusa cópia com mais de 5 tentativas.
    let tired = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.mail_outbox(id,source_tenant,source_id,payload,released_at,attempts) VALUES($1,$2,gen_random_uuid(),'\\x00'::bytea,clock_timestamp(),5)")
        .bind(tired)
        .bind(tenant)
        .execute(&f.admin)
        .await
        .unwrap();
    // Retenção: cópia liberada há mais de 24 horas é descartada sem sair.
    let old = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.mail_outbox(id,source_tenant,source_id,payload,released_at,created_at) VALUES($1,$2,gen_random_uuid(),'\\x00'::bytea,clock_timestamp()-interval '25 hours',clock_timestamp()-interval '25 hours')")
        .bind(old)
        .bind(tenant)
        .execute(&f.admin)
        .await
        .unwrap();
    let taken: Vec<Uuid> = store
        .claim_mail(25)
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert!(
        !taken.contains(&tired) && !taken.contains(&old),
        "{taken:?}"
    );
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro_auth.mail_outbox WHERE id IN ('{tired}','{old}') AND discarded_at IS NOT NULL AND octet_length(payload)=0")).await,
        2
    );
    let over = sqlx::query("UPDATE canteiro_auth.mail_outbox SET attempts=6 WHERE id=$1")
        .bind(tired)
        .execute(&f.admin)
        .await
        .unwrap_err();
    assert_eq!(
        over.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    // Limpeza das cópias fictícias, para não chegarem a outro consumidor do teste.
    sqlx::query(clean).execute(&f.admin).await.unwrap();
}

/// Revisão 029, I3: quem consulta a obra só como Fornecedor vê as NCs de que é
/// responsável e as que citam contrato que consulta; dois fornecedores na mesma obra.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_supplier_sees_only_own_or_own_contract_nonconformities() {
    let f = Fixture::new(6).await;
    let q = f.qa_setup("qa-forn2").await;
    let s = &q.fd.d.b.d.s;
    let reviewer = &q.fd.reviewer;
    let s1 = f
        .fd_person(
            &q.fd.d,
            "qa-forn-um",
            Role::Supplier,
            vec![Action::RecordExecution],
        )
        .await;
    let s2 = f
        .fd_person(
            &q.fd.d,
            "qa-forn-dois",
            Role::Supplier,
            vec![Action::RecordExecution],
        )
        .await;
    f.grant_on(s, &q.c, &s1, Role::Supplier, vec![], "0").await;
    let open = |responsible: &Person, contract: Option<&str>| {
        let mut fields = vec![
            ("requirement", long("Requisito")),
            ("finding", long("Constatação")),
            ("responsible", responsible.id.to_string()),
            ("due", day(5)),
        ];
        if let Some(c) = contract {
            fields.push(("contract", c.to_owned()));
        }
        fields
    };
    let nc = |r: Result<QualityResponse, AuthError>| r.unwrap().subject.unwrap();
    let nc_own_contract = nc(f
        .qa_owned(
            reviewer,
            "nc_open",
            &q.work,
            &open(&q.fd.writer, Some(&q.c)),
        )
        .await);
    let nc_s1 = nc(f
        .qa_owned(reviewer, "nc_open", &q.work, &open(&s1, None))
        .await);
    let nc_s2 = nc(f
        .qa_owned(reviewer, "nc_open", &q.work, &open(&s2, None))
        .await);
    let nc_other = nc(f
        .qa_owned(reviewer, "nc_open", &q.work, &open(&q.fd.writer, None))
        .await);
    let mut want1 = vec![nc_own_contract.clone(), nc_s1.clone()];
    want1.sort();
    assert_eq!(f.qa_nc_ids(&s1, &q.work).await, want1);
    assert_eq!(f.qa_nc_ids(&s2, &q.work).await, vec![nc_s2.clone()]);
    assert_eq!(f.qa_nc_ids(&q.fd.viewer, &q.work).await.len(), 4);
    for (p, hidden) in [
        (&s1, &nc_s2),
        (&s1, &nc_other),
        (&s2, &nc_own_contract),
        (&s2, &nc_s1),
    ] {
        qa_code(
            f.qa_view(p, Some(&q.work), Some(hidden), None).await,
            "quality_unavailable",
            "fora do seu acesso",
        );
        // O banco repete, com o papel de execução.
        assert_eq!(
            f.ct_seen(
                &q.t,
                p,
                &format!(
                    "SELECT count(*) FROM canteiro.quality_nonconformities WHERE id='{hidden}'"
                )
            )
            .await,
            0,
            "{hidden}"
        );
        assert_eq!(
            f.ct_seen(
                &q.t,
                p,
                &format!("SELECT count(*) FROM canteiro.quality_nc_steps WHERE nc_id='{hidden}'")
            )
            .await,
            0
        );
    }
    assert_eq!(
        f.ct_seen(
            &q.t,
            &s2,
            &format!("SELECT count(*) FROM canteiro.quality_nonconformities WHERE id='{nc_s2}'")
        )
        .await,
        1
    );
    // Com outro papel na obra, a pessoa volta a ver todas.
    f.grant_on(s, &q.work, &s2, Role::Viewer, vec![], "0").await;
    assert_eq!(f.qa_nc_ids(&s2, &q.work).await.len(), 4);
}

/// Revisão 029, I4, I5, I6 e I7: troca do responsável com motivo; evidência de quem não
/// envia arquivos; quem enviou o arquivo da correção não dá o aceite; limite por ciclo e
/// tipo com saída; e-mail só para o administrador e para a própria pessoa.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_refusals_have_a_real_exit() {
    let f = Fixture::new(6).await;
    let q = f.qa_setup("qa-saidas").await;
    let s = &q.fd.d.b.d.s;
    let (writer, reviewer, viewer) = (&q.fd.writer, &q.fd.reviewer, &q.fd.viewer);
    let reviewer2 = f
        .fd_person(
            &q.fd.d,
            "qa-saidas-confere2",
            Role::Inspector,
            vec![Action::ReviewMeasurement],
        )
        .await;
    // Responsável com papel de Fornecedor: registra execução, não envia arquivos.
    let supplier = f
        .fd_person(
            &q.fd.d,
            "qa-saidas-forn",
            Role::Supplier,
            vec![Action::RecordExecution],
        )
        .await;
    let nc = f.qa_open(&q, reviewer, &supplier, &day(5)).await;
    let d = f.qa_detail(&supplier, &q.work, Some(&nc), None).await;
    assert!(offers(&d, "nc_evidence"), "{:?}", d.blockers);
    // I7: quem não é administrador lê a função; a própria pessoa e o administrador, o e-mail.
    let line = |d: &ItemDetail| {
        section(d, "Não conformidade")
            .lines
            .iter()
            .find(|l| l.starts_with("Responsável pela correção"))
            .unwrap()
            .clone()
    };
    assert!(line(&d).contains(&supplier.email), "{}", line(&d));
    for p in [viewer, reviewer, writer] {
        let d = f.qa_detail(p, &q.work, Some(&nc), None).await;
        assert!(!line(&d).contains('@'), "{}", line(&d));
        assert!(
            section(&d, "Histórico da não conformidade")
                .lines
                .iter()
                .all(|l| !l.contains('@') || l.contains(&p.email)),
            "{:?}",
            section(&d, "Histórico da não conformidade").lines
        );
    }
    // O administrador com verificação em duas etapas, com Consultar na obra.
    f.grant_on(s, &q.work, &s.admin, Role::Viewer, vec![], "0")
        .await;
    let d = f.qa_detail(&s.admin, &q.work, Some(&nc), None).await;
    assert!(line(&d).contains(&supplier.email), "{}", line(&d));
    // I5: arquivo enviado por outra pessoa (quem confere) é escolhido pelo responsável;
    // quem o enviou não dá o aceite, na aplicação e no banco.
    let sent = f.qa_new_photo(&q).await;
    f.so_replica(&format!(
        "UPDATE canteiro.document_versions SET created_by='{}' WHERE document_id='{sent}'",
        reviewer2.id
    ))
    .await;
    f.qa_evidence(&q, &supplier, &nc, &sent).await.unwrap();
    f.qa_step(
        &q,
        &supplier,
        &nc,
        "nc_correct",
        &[("correction", &long("Correção"))],
    )
    .await
    .unwrap();
    let d = f.qa_detail(&reviewer2, &q.work, Some(&nc), None).await;
    assert!(!offers(&d, "nc_close"));
    assert!(
        d.blockers
            .iter()
            .any(|b| b.contains("enviou o arquivo dela")),
        "{:?}",
        d.blockers
    );
    qa_code(
        f.qa_step(
            &q,
            &reviewer2,
            &nc,
            "nc_close",
            &[("note", &long("Aceite"))],
        )
        .await,
        "quality_segregation",
        "enviou o arquivo dela",
    );
    let v = f
        .qa_detail(&reviewer2, &q.work, Some(&nc), None)
        .await
        .version;
    let direct = f
        .ct_statement(&q.t, &reviewer2, &format!(
            "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{r}', state='closed', closing_note='Aceite fictício direto', closed_by='{r}' WHERE id='{nc}'",
            v + 1, r = reviewer2.id))
        .await
        .unwrap();
    assert!(direct.contains("enviou o arquivo dela"), "{direct}");
    f.qa_step(&q, reviewer, &nc, "nc_close", &[("note", &long("Aceite"))])
        .await
        .unwrap();

    // I4: troca do responsável, com motivo, quando ele perde o vínculo.
    let nc = f.qa_open(&q, reviewer, &supplier, &day(5)).await;
    f.so_replica(&format!(
        "UPDATE canteiro.access_grants SET valid_until=clock_timestamp() WHERE user_id='{}' AND scope_id='{}'",
        supplier.id, q.work
    ))
    .await;
    let d = f.qa_detail(reviewer, &q.work, Some(&nc), None).await;
    assert!(
        d.blockers
            .iter()
            .any(|b| b.contains("Troque o responsável")),
        "{:?}",
        d.blockers
    );
    assert!(offers(&d, "nc_reassign"));
    // Quem não confere não troca; a troca exige motivo e pessoa com Registrar execução.
    let w2 = q.fd.writer2.id.to_string();
    let reason = long("Responsável saiu da obra");
    qa_code(
        f.qa_step(
            &q,
            writer,
            &nc,
            "nc_reassign",
            &[("responsible", &w2), ("reason", &reason)],
        )
        .await,
        "quality_review_denied",
        "Conferir medição",
    );
    qa_code(
        f.qa_step(
            &q,
            reviewer,
            &nc,
            "nc_reassign",
            &[("responsible", &viewer.id.to_string()), ("reason", &reason)],
        )
        .await,
        "invalid_input",
        "Registrar execução vigente",
    );
    qa_code(
        f.qa_step(
            &q,
            reviewer,
            &nc,
            "nc_reassign",
            &[("responsible", &w2), ("reason", "curto")],
        )
        .await,
        "invalid_input",
        "Motivo da troca",
    );
    // O banco repete: quem só registra não troca; sem motivo não troca.
    let v = f
        .qa_detail(reviewer, &q.work, Some(&nc), None)
        .await
        .version;
    for (who, extra) in [
        (writer, format!("reassign_reason='{reason}'")),
        (reviewer, "reassign_reason=NULL".to_owned()),
    ] {
        let direct = f
            .ct_statement(&q.t, who, &format!(
                "UPDATE canteiro.quality_nonconformities SET version={}, updated_by='{}', responsible_id='{w2}', {extra} WHERE id='{nc}'",
                v + 1, who.id))
            .await
            .unwrap();
        assert!(direct.contains("Trocar o responsável"), "{direct}");
    }
    let r = f
        .qa_step(
            &q,
            reviewer,
            &nc,
            "nc_reassign",
            &[("responsible", &w2), ("reason", &reason)],
        )
        .await
        .unwrap();
    assert!(r.message.contains("Responsável trocado"), "{}", r.message);
    let d = f.qa_detail(&q.fd.writer2, &q.work, Some(&nc), None).await;
    assert!(
        section(&d, "Histórico da não conformidade")
            .lines
            .iter()
            .any(|l| l.contains("Responsável trocado") && l.contains("saiu da obra")),
        "{:?}",
        d.sections
    );
    assert!(offers(&d, "nc_evidence"));
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='quality_nc_reassigned' AND entity_id='{nc}'")).await,
        1
    );
    // Revisão 029-fix, I-2: segunda troca, de volta para quem registra; cada passo guarda
    // de quem para quem, na ficha, no passo e na auditoria.
    let back = long("Responsável voltou para a obra");
    f.qa_step(
        &q,
        reviewer,
        &nc,
        "nc_reassign",
        &[("responsible", &writer.id.to_string()), ("reason", &back)],
    )
    .await
    .unwrap();
    // Quem confere lê os papéis (revisão 029, I7); o administrador lê os e-mails.
    let d = f.qa_detail(reviewer, &q.work, Some(&nc), None).await;
    let trail = &section(&d, "Histórico da não conformidade").lines;
    assert_eq!(
        trail
            .iter()
            .filter(|l| l.contains("De responsável anterior para novo responsável."))
            .count(),
        2,
        "{trail:?}"
    );
    assert!(trail.iter().all(|l| !l.contains(&w2)), "{trail:?}");
    // A própria pessoa lê o próprio e-mail na troca que a indicou.
    let d = f.qa_detail(writer, &q.work, Some(&nc), None).await;
    let trail = &section(&d, "Histórico da não conformidade").lines;
    let second = format!("De responsável anterior para você ({}).", writer.email);
    assert!(
        trail
            .iter()
            .any(|l| l.contains("Responsável trocado") && l.contains(&second)),
        "{trail:?}"
    );
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.quality_nc_steps WHERE nc_id='{nc}' AND kind='reassigned' AND previous_responsible='{w2}' AND responsible='{}'", writer.id)).await,
        1
    );
    assert_eq!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='quality_nc_reassigned' AND entity_id='{nc}' AND before->>'responsavel'='{w2}' AND after->>'responsavel'='{}'", writer.id)).await,
        1
    );
    // Volta para quem enviará as evidências a seguir.
    f.qa_step(
        &q,
        reviewer,
        &nc,
        "nc_reassign",
        &[("responsible", &w2), ("reason", &reason)],
    )
    .await
    .unwrap();

    // I6: limite de 20 evidências por ciclo e tipo, com a saída; o outro tipo continua.
    let (t, a, work) = (&q.t, s.admin.id, &q.work);
    f.so_replica(&format!(
        "CREATE TEMP TABLE qa_g ON COMMIT DROP AS SELECT gen_random_uuid() d, gen_random_uuid() v, gen_random_uuid() u, i FROM generate_series(1,20) i;
         INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) SELECT '{t}',d,'{work}','Foto fictícia '||i,'fotografia',v,1,'{a}' FROM qa_g;
         INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) SELECT '{t}',v,d,1,u,sha256(convert_to(i::text||'{nc}','UTF8')),10,'image/jpeg','foto.jpg','Foto fictícia','objects/{t}/'||encode(sha256(convert_to(i::text||'{nc}','UTF8')),'hex'),'teste','{a}',clock_timestamp() FROM qa_g;
         INSERT INTO canteiro.quality_nc_evidence(tenant_id,id,nc_id,cycle,kind,document_id,document_version_id,sha256,caption,created_by) SELECT '{t}',gen_random_uuid(),'{nc}',1,'finding',d,v,sha256(convert_to(i::text||'{nc}','UTF8')),'Evidência fictícia '||i,'{r}' FROM qa_g",
        r = reviewer.id
    ))
    .await;
    let d = f.qa_detail(reviewer, &q.work, Some(&nc), None).await;
    assert!(!offers(&d, "nc_evidence"));
    assert!(
        d.blockers
            .iter()
            .any(|b| b.contains("20 evidências deste tipo")
                && b.contains("abra outra não conformidade")),
        "{:?}",
        d.blockers
    );
    let extra = f.qa_new_photo(&q).await;
    qa_code(
        f.qa_evidence(&q, reviewer, &nc, &extra).await,
        "invalid_input",
        "20 evidências deste tipo",
    );
    let direct = f
        .ct_statement(&q.t, reviewer, &format!(
            "INSERT INTO canteiro.quality_nc_evidence(tenant_id,id,nc_id,cycle,kind,document_id,document_version_id,sha256,caption,created_by) SELECT '{t}',gen_random_uuid(),'{nc}',1,'finding',d.id,v.id,v.sha256,'Evidência além do limite','{}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{extra}'",
            reviewer.id))
        .await
        .unwrap();
    assert!(direct.contains("20 evidências de cada tipo"), "{direct}");
    f.qa_evidence(&q, &q.fd.writer2, &nc, &extra).await.unwrap();

    // I5: sem arquivo disponível, quem não envia arquivos recebe a saída que tem.
    let nc = f.qa_open(&q, reviewer, writer, &day(5)).await;
    let s3 = f
        .fd_person(
            &q.fd.d,
            "qa-saidas-forn3",
            Role::Supplier,
            vec![Action::RecordExecution],
        )
        .await;
    let v = f
        .qa_detail(reviewer, &q.work, Some(&nc), None)
        .await
        .version;
    let _ = v;
    f.qa_step(
        &q,
        reviewer,
        &nc,
        "nc_reassign",
        &[
            ("responsible", &s3.id.to_string()),
            ("reason", &long("Correção passa ao fornecedor")),
        ],
    )
    .await
    .unwrap();
    f.so_replica(&format!(
        "UPDATE canteiro.documents SET status='withdrawn', withdrawn_reason='Retirada fictícia para o teste' WHERE tenant_id='{t}' AND scope_id='{work}'"
    ))
    .await;
    let d = f.qa_detail(&s3, &q.work, Some(&nc), None).await;
    assert!(!offers(&d, "nc_evidence"));
    assert!(
        d.blockers
            .iter()
            .any(|b| b.contains("peça a quem tem Anexar documentos nesta obra")),
        "{:?}",
        d.blockers
    );
}

/// Revisão 029, I7: na advertência, o e-mail do destinatário é do comprovante (gestores,
/// o próprio destinatário e o administrador); quem escreveu aparece como função.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn quality_warning_shows_roles_instead_of_emails() {
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-emails").await;
    let (mgr, mgr2) = (&q.fd.d.mgr, &q.fd.d.mgr2);
    f.qa_dispatch(Drain, 5).await;
    let w = f.qa_warning(&q).await;
    f.qa_simple(&q, mgr2, &w, "warning_issue", &[])
        .await
        .unwrap();
    let lines = |d: &ItemDetail| section(d, "Revisão 1").lines.clone();
    let sup = f.qa_detail(&q.supplier, &q.work, None, Some(&w)).await;
    let l = lines(&sup);
    assert!(
        l.iter()
            .any(|x| x == &format!("Destinatário: {}.", q.supplier.email)),
        "{l:?}"
    );
    assert!(
        l.iter()
            .any(|x| x.starts_with("Escrita por gestor do contrato")),
        "{l:?}"
    );
    assert!(
        l.iter()
            .any(|x| x.starts_with("Emitida por gestor do contrato")),
        "{l:?}"
    );
    assert!(
        !l.iter()
            .any(|x| x.contains(&mgr.email) || x.contains(&mgr2.email)),
        "{l:?}"
    );
    let other = f.qa_detail(mgr2, &q.work, None, Some(&w)).await;
    let l = lines(&other);
    assert!(l.iter().any(|x| x.contains(&q.supplier.email)), "{l:?}");
    assert!(
        l.iter()
            .any(|x| x.starts_with("Escrita por gestor do contrato")),
        "{l:?}"
    );
    assert!(!l.iter().any(|x| x.contains(&mgr.email)), "{l:?}");
    let own = f.qa_detail(mgr, &q.work, None, Some(&w)).await;
    assert!(
        lines(&own)
            .iter()
            .any(|x| x.contains(&format!("você ({})", mgr.email)))
    );
    let s = &q.fd.d.b.d.s;
    f.grant_on(s, &q.work, &s.admin, Role::Viewer, vec![], "0")
        .await;
    f.grant_on(s, &q.c, &s.admin, Role::Viewer, vec![], "0")
        .await;
    let admin = f.qa_detail(&s.admin, &q.work, None, Some(&w)).await;
    assert!(
        lines(&admin).iter().any(|x| x.contains(&mgr.email)),
        "{:?}",
        lines(&admin)
    );
}

/// Revisão 028-fix, I-A, e 029, I2: pela tela de documentos, quem só consulta a obra
/// recebe a foto sem dados de localização; quem registra recebe o original.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn documents_serve_images_without_location_to_viewers() {
    use canteiro_domain::field_diary::{FileCoordinate, file_coordinate};
    let f = Fixture::new(4).await;
    let q = f.qa_setup("qa-docs").await;
    let version = f
        .sc_text(&format!(
            "SELECT current_version_id::text FROM canteiro.documents WHERE id='{}'",
            q.photo
        ))
        .await;
    let original = std::fs::read(
        q.st.root.join("objects").join(&q.t).join(
            f.sc_text(&format!(
                "SELECT encode(sha256,'hex') FROM canteiro.document_versions WHERE id='{version}'"
            ))
            .await,
        ),
    )
    .unwrap();
    assert!(matches!(
        file_coordinate(&original),
        FileCoordinate::Found(_)
    ));
    for preview in [false, true] {
        let link = f
            .link(&q.fd.viewer, &q.st.files, &version, preview)
            .await
            .unwrap();
        let file = f.download(&q.fd.viewer, &q.st.files, &link).await.unwrap();
        assert_eq!(file_coordinate(&file.bytes), FileCoordinate::Absent);
        assert!(!file.bytes.windows(4).any(|w| w == b"Exif"));
    }
    let link = f
        .link(&q.fd.writer, &q.st.files, &version, false)
        .await
        .unwrap();
    let file = f.download(&q.fd.writer, &q.st.files, &link).await.unwrap();
    assert_eq!(file.bytes, original);
    assert!(
        f.qa_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action IN ('document_downloaded','document_previewed') AND entity_id='{}' AND after->>'sem_localizacao'='true'", q.photo)).await >= 2
    );
    // Caso difícil: o PDF do contrato não entra como anexo de advertência da obra, nem
    // por instrução direta, então não passa a quem consulta a obra.
    let w = f.qa_warning(&q).await;
    let direct = f
        .ct_statement(&q.t, &q.fd.d.mgr, &format!(
            "INSERT INTO canteiro.quality_warning_attachments(tenant_id,id,revision_id,position,document_id,document_version_id,sha256,caption,created_by) SELECT '{t}',gen_random_uuid(),r.id,9,d.id,v.id,v.sha256,'Contrato fictício','{m}' FROM canteiro.quality_warning_revisions r, canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE r.warning_id='{w}' AND d.id='{p}'",
            t = q.t, m = q.fd.d.mgr.id, p = q.pdf))
        .await
        .unwrap();
    assert!(direct.contains("documento ativo desta obra"), "{direct}");
}
