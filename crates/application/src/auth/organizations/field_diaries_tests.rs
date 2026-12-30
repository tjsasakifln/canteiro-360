//! Issue 28: diário de obra, fotos e revisões com papéis reais, banco isolado e
//! armazenamento temporário real. Cobre os critérios de aceite (foto sem localização não
//! recebe coordenada inventada; confirmado só muda por revisão, com a anterior preservada e
//! consultável; foto de outra obra não entra por troca de identificador, na aplicação e no
//! banco; repetir depois de tempo esgotado não duplica folha nem anexo), além de empresa
//! errada, pessoa sem vínculo, versão antiga, chave repetida com outro conteúdo,
//! concorrência, segregação da confirmação e instrução direta pelo papel de execução contra
//! cada guarda do banco. Todos os arquivos e coordenadas são fictícios, gerados aqui.
use super::*;
use crate::files::{DocumentFiles, ObjectStore, Scanner};
use canteiro_contracts::field_diary::*;
use canteiro_domain::field_diary::samples;
use sha2::{Digest, Sha256};

struct DiaryStore {
    root: std::path::PathBuf,
    files: DocumentFiles,
}
impl DiaryStore {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("canteiro-diario-test-{}", Uuid::new_v4()));
        Self {
            files: DocumentFiles {
                store: ObjectStore::open(&root).unwrap(),
                scanner: Scanner::Structural,
                pdf: crate::pdf_sandbox::built_for_tests(),
            },
            root,
        }
    }
}
impl Drop for DiaryStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Pessoas do diário na obra A do contrato.
struct Field {
    d: Desk2,
    /// Contrato em andamento (ordem de início autorizada em D-20).
    c: String,
    writer: Person,
    writer2: Person,
    reviewer: Person,
    /// Registra e confere: escreve e por isso não confirma o que escreveu.
    both: Person,
    viewer: Person,
    /// Membro da empresa sem vínculo na obra.
    outsider: Person,
}

fn sea_jpeg() -> Vec<u8> {
    samples::jpeg_with_exif(&samples::sea())
}

#[track_caller]
fn fd_code<T>(r: Result<T, AuthError>, code: &str, part: &str) {
    let Err(e) = r else {
        panic!("o ato devia ser recusado: {part}")
    };
    assert_eq!(e.code(), code, "{}", e.message());
    assert!(e.message().contains(part), "{part}: {}", e.message());
    assert!(!e.message().contains("canteiro."), "{}", e.message());
    assert!(!e.message().contains('\u{2014}') && !e.message().contains('\u{2013}'));
}

impl Fixture {
    async fn fd_person(&self, d: &Desk2, tag: &str, role: Role, actions: Vec<Action>) -> Person {
        let s = &d.b.d.s;
        let p = self.person(tag, true).await;
        self.join_access_company(&s.admin, &p, &s.company).await;
        self.grant_on(s, &s.work, &p, role, actions, "0").await;
        p
    }
    async fn fd_field(&self, label: &str, start: bool) -> Field {
        Box::pin(self.fd_field_from(label, start, None)).await
    }
    /// Frente de campo com início da execução informado (datas literais, revisão 030, M4).
    async fn fd_field_from(&self, label: &str, start: bool, from: Option<&str>) -> Field {
        let d = Box::pin(self.contract_desk(label)).await;
        let apr = self.sc_approver(&d, &format!("{label}-aprova"), true).await;
        let mut cover = self.ready_cover(&d, "532.00").await;
        if let Some(from) = from {
            let at = |days: i64| {
                (CivilDate::from_str(from).unwrap().as_naive_date() + chrono::Duration::days(days))
                    .to_string()
            };
            cover.proposal_date = at(-20);
            cover.signature_date = at(-10);
            cover.valid_from = at(-10);
            cover.execution_start = from.to_owned();
            cover.readjust_base_date = at(-20);
        }
        let c = Box::pin(self.so_ready(&d, &apr, cover)).await;
        let writer = self
            .fd_person(
                &d,
                &format!("{label}-registra"),
                Role::Inspector,
                vec![Action::RecordExecution],
            )
            .await;
        let writer2 = self
            .fd_person(
                &d,
                &format!("{label}-registra2"),
                Role::Supplier,
                vec![Action::RecordExecution],
            )
            .await;
        let reviewer = self
            .fd_person(
                &d,
                &format!("{label}-confere"),
                Role::Inspector,
                vec![Action::ReviewMeasurement],
            )
            .await;
        let both = self
            .fd_person(
                &d,
                &format!("{label}-ambos"),
                Role::TechnicalResponsible,
                vec![Action::RecordExecution, Action::ReviewMeasurement],
            )
            .await;
        let viewer = self
            .fd_person(&d, &format!("{label}-consulta"), Role::Viewer, vec![])
            .await;
        let outsider = self.person(&format!("{label}-fora"), true).await;
        self.join_access_company(&d.b.d.s.admin, &outsider, &d.b.d.s.company)
            .await;
        if start {
            self.fd_start(&d, &c, label).await;
        }
        Field {
            d,
            c,
            writer,
            writer2,
            reviewer,
            both,
            viewer,
            outsider,
        }
    }
    /// Ordem de início em D-20 autorizada: o contrato passa a Em andamento.
    async fn fd_start(&self, d: &Desk2, c: &str, label: &str) {
        let doc = self
            .signed_document(&d.b.d.s, "Ordem de início fictícia", true)
            .await;
        self.so_prepare(&d.mgr, c, &day(-25), &day(-20), &doc)
            .await
            .unwrap();
        let auth = self.so_authorizer(d, &format!("{label}-autoriza")).await;
        self.so_authorize(&auth, c).await.unwrap();
        assert_eq!(
            self.ct_detail(&d.mgr, c).await.execution_status,
            "in_progress"
        );
    }
    async fn fd_ctx(&self, p: &Person) -> DiaryContext {
        let s = self.current_scope(p).await;
        DiaryContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn fd_state(
        &self,
        p: &Person,
        work: &str,
        diary: Option<&str>,
        revision: Option<i32>,
        at: Option<&str>,
    ) -> Result<DiaryState, AuthError> {
        Box::pin(self.service.field_diary_context(
            &p.token,
            &FieldDiaryQuery {
                work: Some(work.into()),
                diary: diary.map(str::to_owned),
                revision,
                at: at.map(str::to_owned),
            },
        ))
        .await
        .map(|r| r.state)
    }
    async fn fd_work(&self, p: &Person, work: &str, diary: Option<&str>) -> WorkDiary {
        self.fd_state(p, work, diary, None, None)
            .await
            .unwrap()
            .work
            .unwrap()
    }
    async fn fd_detail(&self, p: &Person, work: &str, diary: &str) -> DiaryDetail {
        self.fd_work(p, work, Some(diary)).await.detail.unwrap()
    }
    async fn fd_keyed(
        &self,
        p: &Person,
        st: &DiaryStore,
        c: DiaryCommand,
        key: Uuid,
    ) -> Result<DiaryResponse, AuthError> {
        Box::pin(
            self.service
                .field_diary_execute(&p.token, c, Some(key), Some(&st.files)),
        )
        .await
    }
    async fn fd_x(
        &self,
        p: &Person,
        st: &DiaryStore,
        c: DiaryCommand,
    ) -> Result<DiaryResponse, AuthError> {
        self.fd_keyed(p, st, c, Uuid::new_v4()).await
    }
    async fn fd_create(
        &self,
        p: &Person,
        st: &DiaryStore,
        work: &str,
        date: &str,
    ) -> Result<DiaryResponse, AuthError> {
        let cmd = DiaryCommand::Create {
            context: self.fd_ctx(p).await,
            work_id: work.into(),
            date: date.into(),
        };
        self.fd_x(p, st, cmd).await
    }
    async fn fd_version(&self, work: &str, diary: &str, p: &Person) -> i64 {
        self.fd_detail(p, work, diary).await.version
    }
    async fn fd_save(
        &self,
        p: &Person,
        st: &DiaryStore,
        work: &str,
        diary: &str,
        content: DiaryContent,
    ) -> Result<DiaryResponse, AuthError> {
        let cmd = DiaryCommand::Save {
            context: self.fd_ctx(p).await,
            work_id: work.into(),
            diary_id: diary.into(),
            expected_version: self.fd_version(work, diary, p).await,
            content,
        };
        self.fd_x(p, st, cmd).await
    }
    async fn fd_step(
        &self,
        p: &Person,
        st: &DiaryStore,
        work: &str,
        diary: &str,
        step: &str,
        reason: &str,
    ) -> Result<DiaryResponse, AuthError> {
        let (context, v) = (self.fd_ctx(p).await, self.fd_version(work, diary, p).await);
        let (work_id, diary_id) = (work.to_owned(), diary.to_owned());
        let cmd = match step {
            "submit" => DiaryCommand::Submit {
                context,
                work_id,
                diary_id,
                expected_version: v,
            },
            "confirm" => DiaryCommand::Confirm {
                context,
                work_id,
                diary_id,
                expected_version: v,
            },
            "return" => DiaryCommand::Return {
                context,
                work_id,
                diary_id,
                expected_version: v,
                reason: reason.into(),
            },
            _ => DiaryCommand::OpenRevision {
                context,
                work_id,
                diary_id,
                expected_version: v,
                reason: reason.into(),
            },
        };
        self.fd_x(p, st, cmd).await
    }
    async fn fd_attach_cmd(
        &self,
        p: &Person,
        work: &str,
        diary: &str,
        document: &str,
        caption: &str,
    ) -> DiaryCommand {
        DiaryCommand::AttachPhoto {
            context: self.fd_ctx(p).await,
            work_id: work.into(),
            diary_id: diary.into(),
            expected_version: self.fd_version(work, diary, p).await,
            photo: PhotoInput {
                document_id: document.into(),
                upload_id: String::new(),
                caption: caption.into(),
                place: "Bloco A, fundação".into(),
                time: "09:30".into(),
                service_id: String::new(),
            },
        }
    }
    /// Foto gravada no armazenamento real e cadastrada como documento (o envio de
    /// arquivos tem testes próprios); devolve o documento.
    async fn fd_photo(
        &self,
        st: &DiaryStore,
        s: &Shop,
        scope: &str,
        bytes: &[u8],
        category: &str,
    ) -> String {
        let sha = canteiro_domain::documents::hex(&Sha256::digest(bytes));
        let t = &s.company;
        let dir = st.root.join("objects").join(t);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&sha), bytes).unwrap();
        let (d, v, u, a) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), s.admin.id);
        let media = if bytes.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        };
        self.sql(&format!("
            INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{t}','{d}','{scope}','Foto fictícia {d}','{category}','{v}',1,'{a}');
            INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) VALUES('{t}','{v}','{d}',1,'{u}',decode('{sha}','hex'),{},'{media}','foto.jpg','Foto fictícia','objects/{t}/{sha}','teste','{a}',clock_timestamp());",
            bytes.len())).await;
        d.to_string()
    }
    /// Envio de documento já concluído na situação dada, montado direto (o fluxo de envio
    /// tem testes próprios), com a versão atual do documento indicado.
    async fn fd_upload(&self, s: &Shop, by: &Person, doc: &str, status: &str) -> String {
        let (u, t) = (Uuid::new_v4(), &s.company);
        let (version, rejection, scan, finished) = match status {
            "accepted" => ("v.id", "NULL", "NULL", "clock_timestamp()"),
            "quarantined" => ("NULL", "NULL", "clock_timestamp()", "NULL"),
            _ => ("NULL", "'malware'", "NULL", "clock_timestamp()"),
        };
        self.sql(&format!("
            INSERT INTO canteiro.document_uploads(tenant_id,id,scope_id,title,category,description,original_name,declared_size,status,received_size,sha256,media_type,rejection,scan_available_at,version_id,created_by,expires_at,finished_at) SELECT '{t}','{u}',d.scope_id,'Foto enviada fictícia','fotografia','Foto do diário de obra','foto.jpg',v.size_bytes,'{status}',v.size_bytes,v.sha256,v.media_type,{rejection},{scan},{version},'{}',clock_timestamp()+interval '1 hour',{finished} FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{doc}';",
            by.id)).await;
        u.to_string()
    }
    /// Retira a foto de legenda dada (para o restante do teste seguir com duas fotos).
    async fn fd_unattach(
        &self,
        p: &Person,
        st: &DiaryStore,
        work: &str,
        diary: &str,
        caption: &str,
    ) {
        let det = self.fd_detail(p, work, diary).await;
        let photo = det
            .shown
            .photos
            .iter()
            .find(|x| x.caption == caption)
            .unwrap();
        let cmd = DiaryCommand::RemovePhoto {
            context: self.fd_ctx(p).await,
            work_id: work.into(),
            diary_id: diary.into(),
            expected_version: det.version,
            photo_id: photo.id.clone(),
        };
        self.fd_x(p, st, cmd).await.unwrap();
    }
    async fn fd_count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
}

/// Conteúdo completo para envio, com o primeiro serviço oferecido e a pessoa indicada.
fn full(w: &WorkDiary, responsible: &Person, notes: &str) -> DiaryContent {
    DiaryContent {
        weather_morning: "clear".into(),
        weather_afternoon: "light_rain".into(),
        site_condition: "wet".into(),
        notes: notes.into(),
        teams: vec![
            TeamInput {
                role: "Pedreiro".into(),
                quantity: "4".into(),
            },
            TeamInput {
                role: "Servente".into(),
                quantity: "6".into(),
            },
        ],
        services: w
            .services
            .first()
            .map(|s| ServiceInput {
                service_id: s.value.clone(),
                note: "Concretagem parcial".into(),
            })
            .into_iter()
            .collect(),
        impediments: vec!["Chuva fraca no fim da tarde".into()],
        responsibles: vec![responsible.id.to_string()],
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn field_diary_records_photos_confirms_and_revises() {
    Box::pin(field_diary_records_photos_confirms_and_revises_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn field_diary_records_photos_confirms_and_revises_body() {
    let f = Fixture::new(10).await;
    let st = DiaryStore::new();
    let x = Box::pin(f.fd_field("fd1", false)).await;
    let s = &x.d.b.d.s;
    let work = s.work.clone();

    // Sem contrato Em andamento não há diário: a mensagem explica a saída real.
    let w = f.fd_work(&x.writer, &work, None).await;
    assert!(w.first_start.is_empty());
    assert!(w.notice.contains("ordem de início"), "{}", w.notice);
    fd_code(
        f.fd_create(&x.writer, &st, &work, &day(-1)).await,
        "invalid_input",
        "contrato Em andamento",
    );
    f.fd_start(&x.d, &x.c, "fd1").await;
    let w = f.fd_work(&x.writer, &work, None).await;
    assert_eq!(w.first_start_iso, day(-20));
    assert!(w.can_record && !w.can_review && w.notice.is_empty());
    assert!(
        !w.services.is_empty(),
        "itens com preço do contrato na obra"
    );
    // Datas: futura e antes do início autorizado são recusadas.
    fd_code(
        f.fd_create(&x.writer, &st, &work, &day(1)).await,
        "invalid_input",
        "futuro",
    );
    fd_code(
        f.fd_create(&x.writer, &st, &work, &day(-21)).await,
        "invalid_input",
        &br(&day(-20)),
    );
    // Quem só consulta ou não tem vínculo na obra não abre folha.
    fd_code(
        f.fd_create(&x.viewer, &st, &work, &day(-1)).await,
        "field_diary_record_denied",
        "Registrar execução",
    );
    fd_code(
        f.fd_create(&x.reviewer, &st, &work, &day(-1)).await,
        "field_diary_record_denied",
        "Registrar execução",
    );
    fd_code(
        f.fd_create(&x.outsider, &st, &work, &day(-1)).await,
        "field_diary_unavailable",
        "Consultar na obra",
    );

    let r = f.fd_create(&x.writer, &st, &work, &day(-1)).await.unwrap();
    let diary = r.subject.clone().unwrap();
    assert!(r.message.contains("rascunho"), "{}", r.message);
    fd_code(
        f.fd_create(&x.writer2, &st, &work, &day(-1)).await,
        "field_diary_exists",
        "Já existe folha",
    );

    // Rascunho: envio incompleto é recusado com o que falta.
    fd_code(
        f.fd_step(&x.writer, &st, &work, &diary, "submit", "").await,
        "invalid_input",
        "tempo da manhã",
    );
    let mut bad = full(&w, &x.writer, "Dia de fundação.");
    bad.teams[1].quantity = "0".into();
    fd_code(
        f.fd_save(&x.writer, &st, &work, &diary, bad).await,
        "invalid_input",
        "Equipe 2",
    );
    let mut bad = full(&w, &x.writer, "");
    bad.responsibles = vec![x.outsider.id.to_string()];
    fd_code(
        f.fd_save(&x.writer, &st, &work, &diary, bad).await,
        "invalid_input",
        "vínculo vigente",
    );
    let mut bad = full(&w, &x.writer, "");
    bad.services = vec![ServiceInput {
        service_id: Uuid::new_v4().to_string(),
        note: String::new(),
    }];
    fd_code(
        f.fd_save(&x.writer, &st, &work, &diary, bad).await,
        "invalid_input",
        "Em andamento desta obra",
    );
    f.fd_save(
        &x.writer,
        &st,
        &work,
        &diary,
        full(&w, &x.writer, "Dia de fundação."),
    )
    .await
    .unwrap();

    // Critério 1: foto sem localização não recebe coordenada; com localização fictícia no
    // arquivo, a coordenada vem do próprio arquivo, com a origem registrada.
    let plain = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::jpeg(8, 8),
            "fotografia",
        )
        .await;
    let gps = f.fd_photo(&st, s, &work, &sea_jpeg(), "fotografia").await;
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &plain, "Fundação sem localização")
        .await;
    let r = f.fd_x(&x.writer, &st, cmd).await.unwrap();
    assert!(
        r.message.contains("nenhuma foi preenchida"),
        "{}",
        r.message
    );
    let cmd = f
        .fd_attach_cmd(&x.writer2, &work, &diary, &gps, "Fundação com localização")
        .await;
    let r = f.fd_x(&x.writer2, &st, cmd).await.unwrap();
    assert!(
        r.message.contains("lida do próprio arquivo"),
        "{}",
        r.message
    );
    let det = f.fd_detail(&x.writer, &work, &diary).await;
    let photos = &det.shown.photos;
    assert_eq!(photos.len(), 2);
    assert_eq!(photos[0].coordinate, "Sem coordenada no arquivo");
    assert_eq!(
        photos[1].coordinate,
        "Lida do próprio arquivo: -30.2584722, -40.5042361"
    );
    let stored = f
        .sc_text(&format!(
            "SELECT string_agg(coordinate_source||':'||coalesce(latitude::text,'-')||':'||coalesce(longitude::text,'-'), '|' ORDER BY position) FROM canteiro.field_diary_photos WHERE document_id IN ('{plain}','{gps}')"
        ))
        .await;
    assert_eq!(stored, "absent:-:-|file:-30.2584722:-40.5042361");
    // Revisão 028, I3: a coordenada só aparece para quem registra ou confere (tela e API
    // usam esta mesma resposta), como os e-mails; quem só consulta lê o aviso.
    for (who, shown) in [(&x.reviewer, true), (&x.viewer, false)] {
        let p = f.fd_detail(who, &work, &diary).await.shown.photos;
        assert_eq!(
            p[1].coordinate.contains("-30.2584722"),
            shown,
            "{}",
            p[1].coordinate
        );
        if !shown {
            assert!(
                p.iter().all(|x| x.coordinate
                    == "Coordenada visível só para quem registra ou confere o diário desta obra. Em Documentos, quem só consulta recebe esta imagem sem os dados de localização"),
                "{p:?}"
            );
        }
    }
    // Revisão 028, M1: localização em formato que o servidor não lê não vira "sem
    // coordenada"; a origem gravada é própria.
    let xmp = f
        .fd_photo(&st, s, &work, &samples::jpeg_with_xmp(), "fotografia")
        .await;
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &xmp, "Fundação com XMP")
        .await;
    let r = f.fd_x(&x.writer, &st, cmd).await.unwrap();
    assert!(r.message.contains("não foram lidos"), "{}", r.message);
    let det = f.fd_detail(&x.writer, &work, &diary).await;
    assert_eq!(
        det.shown.photos[2].coordinate,
        "Coordenada não lida do arquivo"
    );
    assert_eq!(
        f.sc_text(&format!(
            "SELECT coordinate_source||':'||coalesce(latitude::text,'-') FROM canteiro.field_diary_photos WHERE document_id='{xmp}'"
        ))
        .await,
        "unreadable:-"
    );
    assert_eq!(
        f.fd_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='field_diary_photo_attached' AND entity_id='{diary}' AND after->>'origem_coordenada_foto'='unreadable'")).await,
        1
    );
    f.fd_unattach(&x.writer, &st, &work, &diary, "Fundação com XMP")
        .await;
    // Revisão 028, I2: a mesma imagem por outro documento (reenvio depois de tempo
    // esgotado) não duplica o anexo, com mensagem própria.
    let twin = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::jpeg(8, 8),
            "fotografia",
        )
        .await;
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &twin, "Reenvio da mesma foto")
        .await;
    fd_code(
        f.fd_x(&x.writer, &st, cmd).await,
        "field_diary_photo_same_content",
        "Esta imagem já está nesta revisão",
    );

    // Critério 3 (aplicação): foto de outra obra, de outra categoria ou inexistente recebe
    // a mesma resposta, mesmo trocando o identificador.
    let foreign = f
        .fd_photo(&st, s, &s.other_work, &sea_jpeg(), "fotografia")
        .await;
    let contract_doc = f.fd_photo(&st, s, &work, &sea_jpeg(), "contrato").await;
    for doc in [
        foreign.as_str(),
        contract_doc.as_str(),
        &Uuid::new_v4().to_string(),
    ] {
        let cmd = f
            .fd_attach_cmd(&x.writer, &work, &diary, doc, "Troca de identificador")
            .await;
        fd_code(
            f.fd_x(&x.writer, &st, cmd).await,
            "field_diary_photo_unavailable",
            "Foto não encontrada nesta obra",
        );
    }
    // Foto recém-enviada: só envio aceito da própria pessoa; envio inexistente ou os dois
    // campos juntos recebem a mesma resposta.
    for (doc, upload) in [
        (String::new(), Uuid::new_v4().to_string()),
        (foreign.clone(), Uuid::new_v4().to_string()),
    ] {
        let mut cmd = f
            .fd_attach_cmd(&x.writer, &work, &diary, &doc, "Envio trocado")
            .await;
        if let DiaryCommand::AttachPhoto { photo, .. } = &mut cmd {
            photo.upload_id = upload;
        }
        fd_code(
            f.fd_x(&x.writer, &st, cmd).await,
            "field_diary_photo_unavailable",
            "Foto não encontrada nesta obra",
        );
    }
    // Revisão 028, I4: envio aceito de outra pessoa, envio aceito de outra obra, envio em
    // quarentena e envio rejeitado recebem a mesma resposta; o envio aceito da própria
    // pessoa, nesta obra, anexa (controle positivo).
    let mine = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::png(6, 6),
            "fotografia",
        )
        .await;
    for upload in [
        f.fd_upload(s, &x.writer2, &mine, "accepted").await,
        f.fd_upload(s, &x.writer, &foreign, "accepted").await,
        f.fd_upload(s, &x.writer, &mine, "quarantined").await,
        f.fd_upload(s, &x.writer, &mine, "rejected").await,
    ] {
        let mut cmd = f
            .fd_attach_cmd(&x.writer, &work, &diary, "", "Envio de outro caminho")
            .await;
        if let DiaryCommand::AttachPhoto { photo, .. } = &mut cmd {
            photo.upload_id = upload;
        }
        fd_code(
            f.fd_x(&x.writer, &st, cmd).await,
            "field_diary_photo_unavailable",
            "Foto não encontrada nesta obra",
        );
    }
    let upload = f.fd_upload(s, &x.writer, &mine, "accepted").await;
    let mut cmd = f
        .fd_attach_cmd(
            &x.writer,
            &work,
            &diary,
            "",
            "Envio aceito da própria pessoa",
        )
        .await;
    if let DiaryCommand::AttachPhoto { photo, .. } = &mut cmd {
        photo.upload_id = upload;
    }
    f.fd_x(&x.writer, &st, cmd).await.unwrap();
    assert_eq!(
        f.fd_count(&format!(
            "SELECT count(*) FROM canteiro.field_diary_photos WHERE document_id='{mine}'"
        ))
        .await,
        1
    );
    f.fd_unattach(
        &x.writer,
        &st,
        &work,
        &diary,
        "Envio aceito da própria pessoa",
    )
    .await;
    // Arquivo guardado adulterado: nada é anexado e o fato vai ao histórico.
    let tampered = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::png(7, 7),
            "fotografia",
        )
        .await;
    let sha = f
        .sc_text(&format!("SELECT encode(v.sha256,'hex') FROM canteiro.document_versions v WHERE v.document_id='{tampered}'"))
        .await;
    let path = st.root.join("objects").join(&s.company).join(&sha);
    let same = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"conteudo trocado").unwrap();
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &tampered, "Arquivo adulterado")
        .await;
    fd_code(
        f.fd_x(&x.writer, &st, cmd).await,
        "document_integrity",
        "não confere",
    );
    std::fs::write(&path, same).unwrap();
    // Revisão 028, I1: o comando foi desfeito, mas o fato ficou no histórico.
    assert_eq!(
        f.fd_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='document_integrity_failed' AND entity_id='{tampered}'")).await,
        1
    );
    assert_eq!(
        f.fd_count(&format!(
            "SELECT count(*) FROM canteiro.field_diary_photos WHERE document_id='{tampered}'"
        ))
        .await,
        0
    );

    // Envio, segregação e confirmação.
    f.fd_step(&x.writer, &st, &work, &diary, "submit", "")
        .await
        .unwrap();
    fd_code(
        f.fd_save(&x.writer, &st, &work, &diary, full(&w, &x.writer, "x"))
            .await,
        "field_diary_state",
        "não está em rascunho",
    );
    fd_code(
        f.fd_step(&x.writer, &st, &work, &diary, "confirm", "")
            .await,
        "field_diary_review_denied",
        "Conferir medição",
    );
    f.fd_step(
        &x.reviewer,
        &st,
        &work,
        &diary,
        "return",
        "Falta a equipe de armação do dia.",
    )
    .await
    .unwrap();
    // `both` escreve depois da devolução: passa a ser autor e não confirma.
    f.fd_save(
        &x.both,
        &st,
        &work,
        &diary,
        full(&w, &x.writer, "Dia de fundação e armação."),
    )
    .await
    .unwrap();
    f.fd_step(&x.writer, &st, &work, &diary, "submit", "")
        .await
        .unwrap();
    let det = f.fd_detail(&x.both, &work, &diary).await;
    assert!(
        !det.actions.contains(&"confirm".to_owned()),
        "{:?}",
        det.actions
    );
    assert!(
        det.blockers.iter().any(|b| b.contains("outra pessoa")),
        "{:?}",
        det.blockers
    );
    fd_code(
        f.fd_step(&x.both, &st, &work, &diary, "confirm", "").await,
        "field_diary_segregation",
        "não a confirma",
    );
    let r = f
        .fd_step(&x.reviewer, &st, &work, &diary, "confirm", "")
        .await
        .unwrap();
    assert!(r.message.contains("definitiva"), "{}", r.message);
    let first_confirmed = f
        .sc_text(&format!("SELECT to_char(date_trunc('second', confirmed_at) AT TIME ZONE 'America/Sao_Paulo' + interval '1 second','YYYY-MM-DD\"T\"HH24:MI:SS') FROM canteiro.field_diary_revisions WHERE diary_id='{diary}' AND number=1"))
        .await;

    // Critério 2: confirmado só muda por nova revisão; a anterior fica preservada.
    fd_code(
        f.fd_save(&x.writer, &st, &work, &diary, full(&w, &x.writer, "x"))
            .await,
        "field_diary_state",
        "nova revisão",
    );
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &tampered, "Depois de confirmada")
        .await;
    fd_code(
        f.fd_x(&x.writer, &st, cmd).await,
        "field_diary_state",
        "não está em rascunho",
    );
    fd_code(
        f.fd_step(&x.writer, &st, &work, &diary, "open", "curto")
            .await,
        "invalid_input",
        "motivo",
    );
    fd_code(
        f.fd_step(
            &x.reviewer,
            &st,
            &work,
            &diary,
            "open",
            "Corrigir a quantidade de serventes.",
        )
        .await,
        "field_diary_record_denied",
        "Registrar execução",
    );
    let r = f
        .fd_step(
            &x.writer,
            &st,
            &work,
            &diary,
            "open",
            "Corrigir a quantidade de serventes.",
        )
        .await
        .unwrap();
    assert!(r.message.contains("preservada"), "{}", r.message);
    let det = f.fd_detail(&x.writer, &work, &diary).await;
    assert_eq!(det.shown.number, 2);
    assert_eq!(det.shown.reason, "Corrigir a quantidade de serventes.");
    assert_eq!(det.shown.photos.len(), 2, "o conteúdo anterior foi copiado");
    assert_eq!(
        det.shown.photos[1].coordinate,
        "Lida do próprio arquivo: -30.2584722, -40.5042361"
    );
    let mut changed = det.shown.content.clone();
    changed.teams[1].quantity = "8".into();
    changed.notes = "Revisado: oito serventes.".into();
    f.fd_save(&x.writer, &st, &work, &diary, changed)
        .await
        .unwrap();
    let pid = f.fd_detail(&x.writer, &work, &diary).await.shown.photos[0]
        .id
        .clone();
    let cmd = DiaryCommand::RemovePhoto {
        context: f.fd_ctx(&x.writer).await,
        work_id: work.clone(),
        diary_id: diary.clone(),
        expected_version: f.fd_version(&work, &diary, &x.writer).await,
        photo_id: pid,
    };
    f.fd_x(&x.writer, &st, cmd).await.unwrap();
    let seen = f
        .fd_state(&x.viewer, &work, Some(&diary), Some(1), None)
        .await
        .unwrap()
        .work
        .unwrap();
    // Quem só consulta não recebe e-mails: nem na lista de pessoas nem no resumo.
    assert!(seen.people.is_empty(), "{:?}", seen.people);
    let old = seen.detail.unwrap();
    assert!(
        old.shown.summary.iter().all(|l| !l.contains('@')),
        "{:?}",
        old.shown.summary
    );
    assert!(
        old.shown
            .summary
            .iter()
            .any(|l| l == "Responsável: pessoa indicada pela equipe da obra."),
        "{:?}",
        old.shown.summary
    );
    assert_eq!(old.shown.number, 1);
    assert_eq!(old.shown.content.teams[1].quantity, "6");
    assert_eq!(old.shown.content.notes, "Dia de fundação e armação.");
    assert_eq!(
        old.shown.photos.len(),
        2,
        "a revisão confirmada mantém as duas fotos"
    );
    assert!(old.actions.is_empty() && !old.open && old.report);
    // Quem só consulta vê a função, não o e-mail, na trilha.
    assert!(
        old.shown.trail.iter().all(|t| !t.contains('@')),
        "{:?}",
        old.shown.trail
    );
    f.fd_step(&x.writer, &st, &work, &diary, "submit", "")
        .await
        .unwrap();
    // A segunda confirmação fica num segundo posterior ao instante consultado.
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    f.fd_step(&x.reviewer, &st, &work, &diary, "confirm", "")
        .await
        .unwrap();
    // Consulta temporal: no instante da primeira confirmação, vale a revisão 1.
    let then = f
        .fd_state(&x.viewer, &work, Some(&diary), None, Some(&first_confirmed))
        .await
        .unwrap()
        .work
        .unwrap()
        .detail
        .unwrap();
    assert_eq!(then.shown.number, 1, "{}", then.as_of);
    assert!(
        then.as_of.contains("revisão 1 confirmada"),
        "{}",
        then.as_of
    );
    fd_code(
        f.fd_state(
            &x.viewer,
            &work,
            Some(&diary),
            None,
            Some("2000-01-01T10:00"),
        )
        .await,
        "invalid_input",
        "ainda não tinha revisão confirmada",
    );
    let now = f.fd_detail(&x.viewer, &work, &diary).await;
    assert_eq!(now.shown.number, 2);
    assert_eq!(now.shown.content.teams[1].quantity, "8");

    // Relatório: cita a revisão e o resumo do conteúdo; sem coordenadas.
    let q = |n: i32| FieldDiaryQuery {
        work: Some(work.clone()),
        diary: Some(diary.clone()),
        revision: Some(n),
        at: None,
    };
    let one = f
        .service
        .field_diary_report(&x.viewer.token, &q(1))
        .await
        .unwrap();
    let (name1, one) = (one.file_name, one.bytes);
    let two = f
        .service
        .field_diary_report(&x.writer.token, &q(2))
        .await
        .unwrap()
        .bytes;
    let (one, two) = (
        String::from_utf8(one).unwrap(),
        String::from_utf8(two).unwrap(),
    );
    assert!(name1.ends_with("revisao-1.txt"), "{name1}");
    assert!(one.contains("Revisão 1 confirmada"), "{one}");
    assert!(
        two.contains("Revisão 2 confirmada") && two.contains("Motivo desta revisão"),
        "{two}"
    );
    assert!(one.contains("Servente, 6 pessoa(s)") && two.contains("Servente, 8 pessoa(s)"));
    assert!(!one.contains("-30.25") && !one.contains("-40.50"), "{one}");
    assert!(one.contains("coordenadas das fotos não constam"), "{one}");
    assert!(
        !one.contains(&x.reviewer.email),
        "quem só consulta vê funções: {one}"
    );
    assert!(
        one.contains("Confirmada por quem confere o diário"),
        "{one}"
    );
    let digest = |t: &str| {
        t.lines()
            .find_map(|l| l.strip_prefix("Resumo do conteúdo (SHA-256): "))
            .unwrap()
            .to_owned()
    };
    assert_ne!(digest(&one), digest(&two));
    let again = f
        .service
        .field_diary_report(&x.writer.token, &q(1))
        .await
        .unwrap()
        .bytes;
    assert_eq!(
        digest(&String::from_utf8(again).unwrap()),
        digest(&one),
        "conteúdo imutável"
    );
    // Relatório só de revisão confirmada; obra fora do acesso tem a mesma resposta.
    let cmd_open = f
        .fd_step(
            &x.writer,
            &st,
            &work,
            &diary,
            "open",
            "Acrescentar a foto da armação.",
        )
        .await;
    cmd_open.unwrap();
    fd_code(
        f.service.field_diary_report(&x.writer.token, &q(3)).await,
        "invalid_input",
        "só revisão confirmada",
    );
    fd_code(
        f.service.field_diary_report(&x.outsider.token, &q(1)).await,
        "field_diary_unavailable",
        "Consultar na obra",
    );
    assert_eq!(
        f.fd_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='field_diary_report_exported' AND entity_id='{diary}'")).await,
        3
    );

    // Banco: o confirmado não muda nem é apagado, nem pelo papel de execução.
    let t = s.company.clone();
    for (sql, part) in [
        (
            format!(
                "UPDATE canteiro.field_diary_revisions SET notes='trocado', version=version+1, updated_by='{}' WHERE diary_id='{diary}' AND number=1",
                x.writer.id
            ),
            "definitiva",
        ),
        (
            format!(
                "UPDATE canteiro.field_diary_revisions SET state='draft', version=version+1, updated_by='{}' WHERE diary_id='{diary}' AND number=1",
                x.reviewer.id
            ),
            "definitiva",
        ),
        // Folha e revisão nem têm privilégio de apagar para o papel de execução.
        (
            format!(
                "DELETE FROM canteiro.field_diary_revisions WHERE diary_id='{diary}' AND number=1"
            ),
            "permission denied",
        ),
        (
            format!("DELETE FROM canteiro.field_diaries WHERE id='{diary}'"),
            "permission denied",
        ),
        (
            format!(
                "DELETE FROM canteiro.field_diary_teams WHERE revision_id=(SELECT id FROM canteiro.field_diary_revisions WHERE diary_id='{diary}' AND number=1)"
            ),
            "só em rascunho",
        ),
        (
            format!(
                "DELETE FROM canteiro.field_diary_photos WHERE revision_id=(SELECT id FROM canteiro.field_diary_revisions WHERE diary_id='{diary}' AND number=1)"
            ),
            "só em rascunho",
        ),
        (
            format!(
                "INSERT INTO canteiro.field_diary_impediments(tenant_id,revision_id,position,description) SELECT tenant_id,id,9,'Inserido depois' FROM canteiro.field_diary_revisions WHERE diary_id='{diary}' AND number=1"
            ),
            "só em rascunho",
        ),
    ] {
        refused_with(f.ct_statement(&t, &x.writer, &sql).await, part);
    }
    // Histórico: cada evento novo tem rótulo e o autor aparece pela função a quem só consulta.
    for a in [
        "field_diary_created",
        "field_diary_saved",
        "field_diary_submitted",
        "field_diary_returned",
        "field_diary_confirmed",
        "field_diary_revision_opened",
        "field_diary_photo_attached",
        "field_diary_photo_removed",
        "field_diary_report_exported",
    ] {
        assert!(history::classified(a), "{a}");
        assert!(f.fd_count(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='{a}' AND entity_id='{diary}'")).await > 0, "{a}");
    }
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn field_diary_company_version_retries_and_concurrency() {
    Box::pin(field_diary_company_version_retries_and_concurrency_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn field_diary_company_version_retries_and_concurrency_body() {
    let f = Fixture::new(14).await;
    let st = DiaryStore::new();
    let x = Box::pin(f.fd_field("fd2", true)).await;
    let other = Box::pin(f.fd_field("fd3", false)).await;
    let s = &x.d.b.d.s;
    let work = s.work.clone();
    let count = |sql: String| {
        let f = &f;
        async move { f.fd_count(&sql).await }
    };

    // Empresa errada: quem registra em outra empresa não alcança esta obra.
    fd_code(
        f.fd_create(&other.writer, &st, &work, &day(-1)).await,
        "field_diary_unavailable",
        "Consultar na obra",
    );
    fd_code(
        f.fd_state(&other.writer, &work, None, None, None).await,
        "field_diary_unavailable",
        "Consultar na obra",
    );
    let cmd = DiaryCommand::Create {
        context: f.fd_ctx(&other.writer).await,
        work_id: work.clone(),
        date: day(-1),
    };
    fd_code(
        f.fd_x(&x.writer, &st, cmd).await,
        "context_changed",
        "empresa ativa mudou",
    );

    // Critério 4: repetir depois de tempo esgotado não duplica a folha.
    let key = Uuid::new_v4();
    let create = DiaryCommand::Create {
        context: f.fd_ctx(&x.writer).await,
        work_id: work.clone(),
        date: day(-2),
    };
    let first = f
        .fd_keyed(&x.writer, &st, create.clone(), key)
        .await
        .unwrap();
    let again = f
        .fd_keyed(&x.writer, &st, create.clone(), key)
        .await
        .unwrap();
    assert!(!first.replayed && again.replayed);
    assert_eq!(first.subject, again.subject);
    let diary = first.subject.clone().unwrap();
    let days = format!("SELECT count(*) FROM canteiro.field_diaries WHERE work_id='{work}'");
    assert_eq!(count(days.clone()).await, 1);
    // Mesma chave com outro conteúdo: recusada sem gravar.
    let changed = DiaryCommand::Create {
        context: f.fd_ctx(&x.writer).await,
        work_id: work.clone(),
        date: day(-3),
    };
    fd_code(
        f.fd_keyed(&x.writer, &st, changed, key).await,
        "operation_key_reused",
        "outros dados",
    );
    assert_eq!(count(days.clone()).await, 1);
    // Duas transações ao mesmo tempo para o mesmo dia com chaves diferentes: uma grava.
    let d4 = day(-4);
    let (a, b) = tokio::join!(
        f.fd_create(&x.writer, &st, &work, &d4),
        f.fd_create(&x.writer2, &st, &work, &d4)
    );
    assert_eq!(
        usize::from(a.is_ok()) + usize::from(b.is_ok()),
        1,
        "{a:?} {b:?}"
    );
    let lost = if a.is_ok() { b } else { a };
    fd_code(lost, "field_diary_exists", "Já existe folha");
    // E com a mesma chave: uma grava, a outra repete a resposta.
    let key = Uuid::new_v4();
    let same = DiaryCommand::Create {
        context: f.fd_ctx(&x.writer).await,
        work_id: work.clone(),
        date: day(-5),
    };
    let (a, b) = tokio::join!(
        f.fd_keyed(&x.writer, &st, same.clone(), key),
        f.fd_keyed(&x.writer, &st, same.clone(), key)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.subject, b.subject);
    assert!(a.replayed != b.replayed);
    assert_eq!(count(days.clone()).await, 3);

    // Versão antiga: a tela de antes não sobrescreve.
    let w = f.fd_work(&x.writer, &work, None).await;
    let v = f.fd_version(&work, &diary, &x.writer).await;
    f.fd_save(
        &x.writer,
        &st,
        &work,
        &diary,
        full(&w, &x.writer, "Primeira gravação."),
    )
    .await
    .unwrap();
    let stale = DiaryCommand::Save {
        context: f.fd_ctx(&x.writer2).await,
        work_id: work.clone(),
        diary_id: diary.clone(),
        expected_version: v,
        content: full(&w, &x.writer2, "Gravação com a tela antiga."),
    };
    fd_code(
        f.fd_x(&x.writer2, &st, stale).await,
        "version_conflict",
        "o que você digitou continua no formulário e o conteúdo gravado agora aparece à parte, em Gravado agora na folha",
    );
    assert_eq!(
        f.sc_text(&format!(
            "SELECT notes FROM canteiro.field_diary_revisions WHERE diary_id='{diary}'"
        ))
        .await,
        "Primeira gravação."
    );
    // Revisão 028-fix, m-A: em comando sem formulário (Enviar), a recusa por versão não
    // promete o aviso Gravado agora na folha.
    let stale = DiaryCommand::Submit {
        context: f.fd_ctx(&x.writer2).await,
        work_id: work.clone(),
        diary_id: diary.clone(),
        expected_version: v,
    };
    let e = f.fd_x(&x.writer2, &st, stale).await.unwrap_err();
    assert_eq!(e.code(), "version_conflict");
    assert!(
        e.message()
            .contains("A tela mostra agora a situação atual da folha")
            && !e.message().contains("Gravado agora"),
        "{}",
        e.message()
    );

    // Critério 4: o anexo repetido não duplica (mesma chave, chave nova, concorrência).
    let photo = f.fd_photo(&st, s, &work, &sea_jpeg(), "fotografia").await;
    let photos =
        format!("SELECT count(*) FROM canteiro.field_diary_photos WHERE document_id='{photo}'");
    let key = Uuid::new_v4();
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &photo, "Foto repetida")
        .await;
    let one = f.fd_keyed(&x.writer, &st, cmd.clone(), key).await.unwrap();
    let two = f.fd_keyed(&x.writer, &st, cmd.clone(), key).await.unwrap();
    assert!(!one.replayed && two.replayed);
    assert_eq!(count(photos.clone()).await, 1);
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &photo, "Foto repetida")
        .await;
    fd_code(
        f.fd_x(&x.writer, &st, cmd).await,
        "field_diary_photo_exists",
        "já está nesta revisão",
    );
    let p2 = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::png(4, 4),
            "fotografia",
        )
        .await;
    let c1 = f
        .fd_attach_cmd(&x.writer, &work, &diary, &p2, "Foto concorrente")
        .await;
    let c2 = c1.clone();
    let (a, b) = tokio::join!(f.fd_x(&x.writer, &st, c1), f.fd_x(&x.writer, &st, c2));
    assert_eq!(
        usize::from(a.is_ok()) + usize::from(b.is_ok()),
        1,
        "{a:?} {b:?}"
    );
    let lost = if a.is_ok() { b } else { a };
    let e = lost.unwrap_err();
    assert!(
        matches!(e.code(), "version_conflict" | "field_diary_photo_exists"),
        "{}",
        e.code()
    );
    assert_eq!(
        count(format!(
            "SELECT count(*) FROM canteiro.field_diary_photos WHERE document_id='{p2}'"
        ))
        .await,
        1
    );
    // Revisão 028-fix, m-C: foto gravada sob a 0053 como sem coordenada, cujo arquivo tem
    // dado de localização não lido. Anexar a mesma versão em outra folha recebe o motivo e
    // a saída, em vez da recusa genérica.
    let xmp = f
        .fd_photo(&st, s, &work, &samples::jpeg_with_xmp(), "fotografia")
        .await;
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &xmp, "Foto com XMP")
        .await;
    f.fd_x(&x.writer, &st, cmd).await.unwrap();
    f.so_replica(&format!(
        "UPDATE canteiro.field_diary_photos SET coordinate_source='absent', latitude=NULL, longitude=NULL WHERE document_id='{xmp}'"
    ))
    .await;
    let later = f
        .fd_create(&x.writer, &st, &work, &day(-6))
        .await
        .unwrap()
        .subject
        .unwrap();
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &later, &xmp, "Foto com XMP de novo")
        .await;
    fd_code(
        f.fd_x(&x.writer, &st, cmd).await,
        "field_diary_photo_reading_changed",
        "como novo documento na categoria Fotografia desta obra",
    );
    // Sem armazenamento configurado, a foto não é anexada e a mensagem diz por quê.
    let p3 = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::jpeg(9, 9),
            "fotografia",
        )
        .await;
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &p3, "Sem armazenamento")
        .await;
    fd_code(
        Box::pin(
            f.service
                .field_diary_execute(&x.writer.token, cmd, Some(Uuid::new_v4()), None),
        )
        .await,
        "document_storage_unavailable",
        "tente novamente",
    );
    // Sem chave de operação, nada é gravado.
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &p3, "Sem chave")
        .await;
    fd_code(
        Box::pin(
            f.service
                .field_diary_execute(&x.writer.token, cmd, None, Some(&st.files)),
        )
        .await,
        "operation_key_required",
        "Atualize a página",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn field_diary_database_guards_refuse_direct_instructions() {
    Box::pin(field_diary_database_guards_refuse_direct_instructions_body()).await;
}

#[allow(clippy::too_many_lines)]
async fn field_diary_database_guards_refuse_direct_instructions_body() {
    let f = Fixture::new(10).await;
    let st = DiaryStore::new();
    let x = Box::pin(f.fd_field("fd4", true)).await;
    let s = &x.d.b.d.s;
    let (t, work) = (s.company.clone(), s.work.clone());
    let w = f.fd_work(&x.writer, &work, None).await;
    let diary = f
        .fd_create(&x.writer, &st, &work, &day(-1))
        .await
        .unwrap()
        .subject
        .unwrap();
    f.fd_save(
        &x.writer,
        &st,
        &work,
        &diary,
        full(&w, &x.writer, "Base para as guardas."),
    )
    .await
    .unwrap();
    let rev = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.field_diary_revisions WHERE diary_id='{diary}'"
        ))
        .await;
    let gps = f.fd_photo(&st, s, &work, &sea_jpeg(), "fotografia").await;
    let cmd = f
        .fd_attach_cmd(&x.writer, &work, &diary, &gps, "Foto base")
        .await;
    f.fd_x(&x.writer, &st, cmd).await.unwrap();
    let foreign = f
        .fd_photo(&st, s, &s.other_work, &sea_jpeg(), "fotografia")
        .await;
    let plain = f
        .fd_photo(
            &st,
            s,
            &work,
            &canteiro_domain::documents::samples::jpeg(8, 8),
            "fotografia",
        )
        .await;
    let photo = |doc: &str, by: &Person, source: &str, lat: &str, lon: &str| {
        format!(
            "INSERT INTO canteiro.field_diary_photos(tenant_id,id,revision_id,position,document_id,document_version_id,sha256,caption,place,coordinate_source,latitude,longitude,created_by) SELECT '{t}',gen_random_uuid(),'{rev}',7,d.id,d.current_version_id,v.sha256,'Foto direta','Bloco A','{source}',{lat},{lon},'{}' FROM canteiro.documents d JOIN canteiro.document_versions v ON v.id=d.current_version_id WHERE d.id='{doc}'",
            by.id
        )
    };
    // Critério 3 (banco): foto de outra obra não entra, nem trocando o identificador direto.
    refused_with(
        f.ct_statement(
            &t,
            &x.writer,
            &photo(&foreign, &x.writer, "absent", "NULL", "NULL"),
        )
        .await,
        "Fotografia desta obra",
    );
    // A coordenada de um arquivo é a lida dele; sem coordenada, nada é preenchido.
    refused_with(
        f.ct_statement(
            &t,
            &x.writer,
            &photo(&plain, &x.writer, "absent", "-30.1", "-40.1"),
        )
        .await,
        "23514",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &photo(&plain, &x.writer, "file", "0", "0"))
            .await,
        "23514",
    );
    // Revisão 028, I2 (banco): a mesma imagem por outro documento não entra na revisão.
    let twin = f.fd_photo(&st, s, &work, &sea_jpeg(), "fotografia").await;
    refused_with(
        f.ct_statement(
            &t,
            &x.writer,
            &photo(&twin, &x.writer, "file", "-30.2584722", "-40.5042361"),
        )
        .await,
        "field_diary_photos_content",
    );
    // Revisão 028, M1 (banco): a origem "não lida" não tem coordenada; outra origem não
    // existe.
    assert_eq!(
        f.ct_statement(
            &t,
            &x.writer,
            &photo(&plain, &x.writer, "unreadable", "NULL", "NULL")
        )
        .await,
        None
    );
    for (source, lat, lon) in [("unreadable", "-30.1", "-40.1"), ("manual", "NULL", "NULL")] {
        refused_with(
            f.ct_statement(&t, &x.writer, &photo(&plain, &x.writer, source, lat, lon))
                .await,
            "23514",
        );
    }
    // A mesma versão do arquivo em outra folha (outra revisão, sem o arquivo ainda) não
    // recebe outra coordenada.
    let diary2 = f
        .fd_create(&x.writer, &st, &work, &day(-2))
        .await
        .unwrap()
        .subject
        .unwrap();
    let rev2 = f
        .sc_text(&format!(
            "SELECT id::text FROM canteiro.field_diary_revisions WHERE diary_id='{diary2}'"
        ))
        .await;
    let second_rev_photo = format!(
        "INSERT INTO canteiro.field_diary_photos(tenant_id,id,revision_id,position,document_id,document_version_id,sha256,caption,place,coordinate_source,latitude,longitude,created_by) SELECT tenant_id,gen_random_uuid(),'{rev2}',8,document_id,document_version_id,sha256,'Mesma versão','Bloco A','file',-31.0,-41.0,'{}' FROM canteiro.field_diary_photos WHERE document_id='{gps}'",
        x.writer.id
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &second_rev_photo).await,
        "não muda entre revisões",
    );
    // Em nome de outra pessoa, ou por quem não registra a execução na obra.
    refused_with(
        f.ct_statement(
            &t,
            &x.writer,
            &photo(&plain, &x.writer2, "absent", "NULL", "NULL"),
        )
        .await,
        "em nome próprio",
    );
    refused_with(
        f.ct_statement(
            &t,
            &x.viewer,
            &photo(&plain, &x.viewer, "absent", "NULL", "NULL"),
        )
        .await,
        "Registrar execução",
    );
    // Quem registra mas não está entre os autores da revisão não muda o conteúdo direto.
    refused_with(
        f.ct_statement(
            &t,
            &x.writer2,
            &photo(&plain, &x.writer2, "absent", "NULL", "NULL"),
        )
        .await,
        "autores da revisão",
    );
    // Serviço de fora da obra e responsável sem vínculo.
    let mine = format!(
        "UPDATE canteiro.field_diary_revisions SET version=version+1, updated_by='{}' WHERE id='{rev}';",
        x.writer.id
    );
    // Item de contrato que deixou de estar Em andamento (situação montada direto).
    let c = x.c.clone();
    f.so_replica(&format!(
        "UPDATE canteiro.contracts SET execution_status='administrative_pending' WHERE id='{c}'"
    ))
    .await;
    refused_with(
        f.ct_statement(&t, &x.writer, &format!("{mine} INSERT INTO canteiro.field_diary_services(tenant_id,revision_id,position,service_id) SELECT tenant_id,'{rev}',9,service_id FROM canteiro.field_diary_services WHERE revision_id='{rev}' LIMIT 1")).await,
        "item com preço",
    );
    f.so_replica(&format!(
        "UPDATE canteiro.contracts SET execution_status='in_progress' WHERE id='{c}'"
    ))
    .await;
    refused_with(
        f.ct_statement(&t, &x.writer, &format!("{mine} INSERT INTO canteiro.field_diary_responsibles(tenant_id,revision_id,position,user_id) VALUES('{t}','{rev}',9,'{}')", x.outsider.id)).await,
        "vínculo vigente",
    );
    // Folha: data fora do intervalo, quem não registra, em nome de outro.
    let new_diary = |by: &Person, date: &str| {
        format!(
            "INSERT INTO canteiro.field_diaries(tenant_id,id,work_id,diary_date,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{work}','{date}','{0}','{0}')",
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &x.writer, &new_diary(&x.writer, &day(1)))
            .await,
        "entre o início autorizado",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &new_diary(&x.writer, &day(-21)))
            .await,
        "entre o início autorizado",
    );
    refused_with(
        f.ct_statement(&t, &x.viewer, &new_diary(&x.viewer, &day(-3)))
            .await,
        "Registrar execução",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &new_diary(&x.writer2, &day(-3)))
            .await,
        "em nome próprio",
    );
    // Folha sem revisão no fim da transação.
    refused_with(
        f.ct_direct(&t, &x.writer, &new_diary(&x.writer, &day(-3)))
            .await,
        "revisão do seu último número",
    );
    // Duplicidade da folha do dia e de revisão aberta.
    refused_with(
        f.ct_statement(&t, &x.writer, &new_diary(&x.writer, &day(-1)))
            .await,
        "23505",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &format!("INSERT INTO canteiro.field_diary_revisions(tenant_id,id,diary_id,number,state,editors,created_by,updated_by) VALUES('{t}',gen_random_uuid(),'{diary}',1,'confirmed',ARRAY['{0}']::uuid[],'{0}','{0}')", x.writer.id)).await,
        "nasce em rascunho",
    );
    // Envio e confirmação diretos: quem escreveu não confirma; incompleto não vai à
    // conferência.
    let submit = |by: &Person| {
        format!(
            "UPDATE canteiro.field_diary_revisions SET state='in_review', submitted_by='{0}', version=version+1, updated_by='{0}' WHERE id='{rev}'",
            by.id
        )
    };
    refused_with(
        f.ct_statement(&t, &x.reviewer, &submit(&x.reviewer)).await,
        "Registrar execução",
    );
    refused_with(
        f.ct_statement(
            &t,
            &x.writer,
            &format!(
                "DELETE FROM canteiro.field_diary_responsibles WHERE revision_id='{rev}'; {}",
                submit(&x.writer)
            ),
        )
        .await,
        "responsável para ir à conferência",
    );
    f.fd_step(&x.writer, &st, &work, &diary, "submit", "")
        .await
        .unwrap();
    let confirm = |by: &Person| {
        format!(
            "UPDATE canteiro.field_diary_revisions SET state='confirmed', confirmed_by='{0}', version=version+1, updated_by='{0}' WHERE id='{rev}'",
            by.id
        )
    };
    let editor_reviewer = f
        .fd_person(
            &x.d,
            "fd4-autor-confere",
            Role::TechnicalResponsible,
            vec![Action::RecordExecution, Action::ReviewMeasurement],
        )
        .await;
    f.sql(&format!("UPDATE canteiro.field_diary_revisions SET editors = editors || '{}'::uuid WHERE id='{rev}'", editor_reviewer.id)).await;
    refused_with(
        f.ct_statement(&t, &editor_reviewer, &confirm(&editor_reviewer))
            .await,
        "não a confirma",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &confirm(&x.writer)).await,
        "Conferir medição",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &format!("INSERT INTO canteiro.field_diary_teams(tenant_id,revision_id,position,role,quantity) VALUES('{t}','{rev}',9,'Carpinteiro',1)")).await,
        "só em rascunho",
    );
    refused_with(
        f.ct_statement(&t, &x.writer, &format!("UPDATE canteiro.field_diary_revisions SET notes='mudado em conferência', version=version+1, updated_by='{}' WHERE id='{rev}'", x.writer.id)).await,
        "só em rascunho",
    );
    assert!(
        f.ct_statement(&t, &x.reviewer, &confirm(&x.reviewer))
            .await
            .is_none()
    );
    // Empresa errada e leitura: outra empresa da sessão não vê nem grava; quem não tem
    // vínculo na obra não lê a folha; a função de leitura não responde a quem não consulta.
    let other_tenant = Uuid::new_v4().to_string();
    assert_eq!(
        f.ct_seen(
            &other_tenant,
            &x.writer,
            &format!("SELECT count(*) FROM canteiro.field_diaries WHERE id='{diary}'")
        )
        .await,
        0
    );
    refused_with(
        f.ct_statement(&other_tenant, &x.writer, &new_diary(&x.writer, &day(-6)))
            .await,
        "empresa da sessão",
    );
    assert_eq!(
        f.ct_seen(
            &t,
            &x.outsider,
            &format!("SELECT count(*) FROM canteiro.field_diaries WHERE id='{diary}'")
        )
        .await,
        0
    );
    assert_eq!(f.ct_seen(&t, &x.outsider, &format!("SELECT count(*) FROM canteiro.field_diary_photos p JOIN canteiro.field_diary_revisions r ON r.id=p.revision_id WHERE r.diary_id='{diary}'")).await, 0);
    assert_eq!(
        f.ct_seen(
            &t,
            &x.viewer,
            &format!(
                "SELECT count(*) FROM canteiro.field_diary_revisions WHERE diary_id='{diary}'"
            )
        )
        .await,
        1
    );
    assert_eq!(
        f.ct_seen(
            &t,
            &x.outsider,
            &format!("SELECT count(*) FROM canteiro.field_diary_services('{t}','{work}')")
        )
        .await,
        0
    );
    assert_eq!(f.ct_seen(&t, &x.outsider, &format!("SELECT count(*) FROM (SELECT canteiro.field_diary_start('{t}','{work}') AS d) s WHERE d IS NOT NULL")).await, 0);
    assert_eq!(f.ct_seen(&t, &x.viewer, &format!("SELECT count(*) FROM (SELECT canteiro.field_diary_start('{t}','{work}') AS d) s WHERE d IS NOT NULL")).await, 1);
    f.close().await;
}

#[path = "quality_tests.rs"]
mod quality_tests;

#[path = "contract_pauses_tests.rs"]
mod contract_pauses_tests;
