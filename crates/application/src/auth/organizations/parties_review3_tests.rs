//! Segunda revisão da correção da issue 11 (rodada 3): duplicidade de CPF na alteração
//! de profissional (I-1) e cota de CPF de quem tem Ver CPF completo (I-2).
use super::*;

impl Fixture {
    async fn professionals_count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM canteiro.professionals")
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn confirm(&self, p: &Person, text: &str) -> Result<PartiesResponse, AuthError> {
        let preview = self.preview(p, text).await?.import.unwrap();
        self.party_command(
            p,
            PartyCommand::ImportConfirm {
                context: self.pctx(p).await,
                text: text.into(),
                preview_hash: preview.preview_hash,
            },
        )
        .await
    }
}

/// Lote de `n` pessoas físicas com CPFs fictícios distintos a partir de `start`.
fn people(start: u32, n: u32) -> String {
    (start..start + n)
        .map(|i| format!("PF;{};Pessoa Lote {i};;cliente\n", cpf(i)))
        .collect()
}

/// I-1: A, mais antigo, tem o registro R; B tem o CPF C. Alterar A para (R, C) é
/// duplicidade de CPF: recusa com a mensagem certa, cobra a conferência e a registra.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn updating_a_professional_to_another_professionals_cpf_is_a_charged_audited_duplicate() {
    let f = Fixture::new(4).await;
    let owner = f.person("alt-owner", true).await;
    let clerk = f.person("alt-clerk", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Alteração").await;
    let tenant = f.tenant_of(&company).await;
    f.select(&owner, &company).await;
    f.add(&owner, &clerk, OrganizationRole::Member).await;
    f.select(&clerk, &company).await;
    f.capability(&owner, &clerk, Capability::PartiesView, true)
        .await;
    f.capability(&owner, &clerk, Capability::PartiesManage, true)
        .await;
    let registered = ProfessionalInput {
        name: "Engenheira Fictícia Antiga".into(),
        council: Some(Council::Crea),
        registration: "SP-123".into(),
        registration_uf: "SP".into(),
        ..ProfessionalInput::default()
    };
    f.party_command(
        &owner,
        PartyCommand::CreateProfessional {
            context: f.pctx(&owner).await,
            professional: registered.clone(),
        },
    )
    .await
    .unwrap();
    let state = f
        .party_command(
            &owner,
            PartyCommand::CreateProfessional {
                context: f.pctx(&owner).await,
                professional: ProfessionalInput {
                    name: "Mestre Fictício Novo".into(),
                    cpf: "529.982.247-25".into(),
                    ..ProfessionalInput::default()
                },
            },
        )
        .await
        .unwrap()
        .state;
    let a = state
        .professionals
        .iter()
        .find(|p| p.name == "Engenheira Fictícia Antiga")
        .unwrap()
        .clone();
    let used = f.cpf_quota_used(tenant, &clerk).await;
    let audits = f.audit_count("party_cpf_checked").await;
    let error = f
        .party_command(
            &clerk,
            PartyCommand::UpdateProfessional {
                context: f.pctx(&clerk).await,
                professional_id: a.id.clone(),
                expected_version: a.version,
                professional: ProfessionalInput {
                    cpf: "52998224725".into(),
                    ..registered.clone()
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "professional_exists", "{}", error.message());
    assert_eq!(f.cpf_quota_used(tenant, &clerk).await, used + 1);
    assert_eq!(f.audit_count("party_cpf_checked").await, audits + 1);
    let last = f.cpf_audit().await.pop().unwrap();
    assert_eq!(
        last,
        (
            "***.982.247-**".to_owned(),
            "Alteração recusada".to_owned(),
            "CPF ou registro já cadastrado".to_owned()
        )
    );
    assert_eq!(f.professionals_count().await, 2);
    // Um CPF ainda não usado, com o próprio registro de A, é aceito na alteração.
    let done = f
        .party_command(
            &clerk,
            PartyCommand::UpdateProfessional {
                context: f.pctx(&clerk).await,
                professional_id: a.id.clone(),
                expected_version: a.version,
                professional: ProfessionalInput {
                    cpf: "012.345.678-90".into(),
                    ..registered
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(done.message, "Profissional atualizado.");
    let updated: String = sqlx::query_scalar(
        "SELECT after->>'cpf' FROM canteiro.audit_events WHERE action='professional_updated' ORDER BY sequence DESC LIMIT 1",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(updated, "***.345.678-**");
    f.close().await;
}

/// Espera até `count` conexões de execução desta base estarem paradas em trava.
async fn wait_for_lock_waiters(f: &Fixture, count: i64) {
    for _ in 0..500 {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity WHERE usename=$1 AND datname=current_database() AND wait_event_type='Lock'",
        )
        .bind(&f.runtime)
        .fetch_one(&f.admin)
        .await
        .unwrap();
        if waiting >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("as alterações não chegaram à espera prevista");
}

/// Revisão 011-fix3 (M-2): (a) manter o próprio CPF na alteração não é duplicidade nem
/// gera registro de conferência; (b) duas alterações simultâneas para o mesmo CPF novo:
/// as duas passam pela conferência prévia, a segunda para no índice único enquanto a
/// primeira não termina e recebe a violação de unicidade, que volta como duplicidade,
/// cobrada e registrada como "Alteração recusada", sem gravar a segunda alteração.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn own_cpf_is_kept_and_concurrent_updates_to_the_same_cpf_refuse_the_second() {
    let f = Fixture::new(6).await;
    let owner = f.person("corrida-owner", true).await;
    let first = f.person("corrida-first", true).await;
    let second = f.person("corrida-second", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Corrida").await;
    let tenant = f.tenant_of(&company).await;
    f.select(&owner, &company).await;
    for person in [&first, &second] {
        f.add(&owner, person, OrganizationRole::Member).await;
        f.select(person, &company).await;
        f.capability(&owner, person, Capability::PartiesView, true)
            .await;
        f.capability(&owner, person, Capability::PartiesManage, true)
            .await;
    }
    for (name, document) in [
        ("Mestre Fictício A", "529.982.247-25"),
        ("Mestre Fictício B", "012.345.678-90"),
    ] {
        f.party_command(
            &owner,
            PartyCommand::CreateProfessional {
                context: f.pctx(&owner).await,
                professional: ProfessionalInput {
                    name: name.into(),
                    cpf: document.into(),
                    ..ProfessionalInput::default()
                },
            },
        )
        .await
        .unwrap();
    }
    let find = |state: &canteiro_contracts::parties::PartiesState, name: &str| {
        state
            .professionals
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .clone()
    };
    let state = f.parties(&owner, &list()).await.state;
    let a = find(&state, "Mestre Fictício A");
    let b = find(&state, "Mestre Fictício B");

    // (a) B mantém o próprio CPF: aceito, sem registro de conferência.
    let audits = f.audit_count("party_cpf_checked").await;
    let kept = f
        .party_command(
            &first,
            PartyCommand::UpdateProfessional {
                context: f.pctx(&first).await,
                professional_id: b.id.clone(),
                expected_version: b.version,
                professional: ProfessionalInput {
                    name: "Mestre Fictício B Revisto".into(),
                    cpf: "01234567890".into(),
                    ..ProfessionalInput::default()
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(kept.message, "Profissional atualizado.");
    assert_eq!(f.audit_count("party_cpf_checked").await, audits);
    let b = find(&kept.state, "Mestre Fictício B Revisto");

    // (b) A e B passam ao mesmo CPF novo ao mesmo tempo. A trava da cadeia de auditoria
    // da empresa segura a primeira alteração depois do UPDATE e antes do registro; a
    // segunda chega ao índice único e espera a primeira.
    let new_cpf = "111.444.777-35";
    let used = f.cpf_quota_used(tenant, &second).await;
    let audits = f.audit_count("party_cpf_checked").await;
    let mut hold = f.admin.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM canteiro.audit_heads WHERE tenant_id=$1 FOR UPDATE")
        .bind(tenant)
        .fetch_one(&mut *hold)
        .await
        .unwrap();
    let update = |context: PartiesContext, id: &str, version: i64, name: &str| {
        PartyCommand::UpdateProfessional {
            context,
            professional_id: id.to_owned(),
            expected_version: version,
            professional: ProfessionalInput {
                name: name.into(),
                cpf: new_cpf.into(),
                ..ProfessionalInput::default()
            },
        }
    };
    let first_command = update(
        f.pctx(&first).await,
        &b.id,
        b.version,
        "Mestre Fictício B Revisto",
    );
    let second_command = update(f.pctx(&second).await, &a.id, a.version, "Mestre Fictício A");
    let query = list();
    let (winner, loser, ()) = tokio::join!(
        f.service
            .parties_execute(&first.token, first_command, Some(Uuid::new_v4()), &query),
        async {
            wait_for_lock_waiters(&f, 1).await;
            f.service
                .parties_execute(&second.token, second_command, Some(Uuid::new_v4()), &query)
                .await
        },
        async {
            wait_for_lock_waiters(&f, 2).await;
            hold.rollback().await.unwrap();
        }
    );
    assert_eq!(winner.unwrap().message, "Profissional atualizado.");
    let error = loser.unwrap_err();
    assert_eq!(error.code(), "professional_exists", "{}", error.message());
    assert_eq!(f.cpf_quota_used(tenant, &second).await, used + 1);
    assert_eq!(f.audit_count("party_cpf_checked").await, audits + 1);
    assert_eq!(
        f.cpf_audit().await.pop().unwrap(),
        (
            "***.444.777-**".to_owned(),
            "Alteração recusada".to_owned(),
            "CPF ou registro já cadastrado".to_owned()
        )
    );
    let stored: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT name, cpf FROM canteiro.professionals ORDER BY name")
            .fetch_all(&f.admin)
            .await
            .unwrap();
    assert_eq!(
        stored,
        [
            (
                "Mestre Fictício A".to_owned(),
                Some("52998224725".to_owned())
            ),
            (
                "Mestre Fictício B Revisto".to_owned(),
                Some("11144477735".to_owned())
            ),
        ]
    );
    f.close().await;
}

/// I-2: quem tem Ver CPF completo já vê os CPFs e não paga cota por CPF. A prévia
/// seguida da confirmação de 20 pessoas físicas passa, sem cobrança e com registro.
/// Sem a permissão, a mensagem distingue operação maior que a cota de cota restante.
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn full_cpf_viewers_pay_no_cpf_quota_and_quota_messages_say_what_remains() {
    let f = Fixture::new(4).await;
    let owner = f.person("cota-owner", true).await;
    let clerk = f.person("cota-clerk", true).await;
    let auditor = f.person("cota-auditor", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Cota").await;
    let tenant = f.tenant_of(&company).await;
    f.select(&owner, &company).await;
    for person in [&clerk, &auditor] {
        f.add(&owner, person, OrganizationRole::Member).await;
        f.select(person, &company).await;
        f.capability(&owner, person, Capability::PartiesView, true)
            .await;
        f.capability(&owner, person, Capability::PartiesManage, true)
            .await;
    }
    f.capability(&owner, &auditor, Capability::PersonalDataView, true)
        .await;

    let audits = f.audit_count("party_cpf_checked").await;
    let batch = people(0, 20);
    let preview = f.preview(&auditor, &batch).await.unwrap().import.unwrap();
    assert_eq!(preview.new_count, 20);
    let preview_hash = preview.preview_hash.clone();
    let done = f
        .party_command(
            &auditor,
            PartyCommand::ImportConfirm {
                context: f.pctx(&auditor).await,
                text: batch.clone(),
                preview_hash: preview.preview_hash,
            },
        )
        .await
        .unwrap();
    assert!(
        done.message.contains("20 cadastros criados"),
        "{}",
        done.message
    );
    assert_eq!(f.cpf_quota_used(tenant, &auditor).await, 0);
    // Revisão 011-fix3 (M-1): quem é isento da cota tem um registro por operação, com a
    // contagem, e não um por CPF: a prévia e a confirmação de 20 CPFs geram dois.
    assert_eq!(f.audit_count("party_cpf_checked").await, audits + 2);
    let batch_audit: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT after->>'origem', after->>'quantidade', after->>'resultado', after->>'cpf' FROM canteiro.audit_events WHERE action='party_cpf_checked' ORDER BY sequence DESC LIMIT 2",
    )
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(
        batch_audit,
        [
            (
                "Importação".to_owned(),
                "20".to_owned(),
                "0 já cadastrados, 20 sem cadastro".to_owned(),
                None
            ),
            (
                "Prévia de importação".to_owned(),
                "20".to_owned(),
                "0 já cadastrados, 20 sem cadastro".to_owned(),
                None
            ),
        ]
    );
    // Revisão 012, N-2: os dois registros levam o resumo da mesma prévia, que liga o que
    // foi conferido na prévia ao que foi confirmado sem guardar o texto.
    let hashes: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT after->>'resumo_da_previa' FROM canteiro.audit_events WHERE action='party_cpf_checked' ORDER BY sequence DESC LIMIT 2",
    )
    .fetch_all(&f.admin)
    .await
    .unwrap();
    assert_eq!(hashes, [Some(preview_hash.clone()), Some(preview_hash)]);
    // A prévia de 500 linhas de pessoa física fica num só registro, com as linhas já
    // cadastradas pelo número.
    let audits = f.audit_count("party_cpf_checked").await;
    let large = f.preview(&auditor, &people(0, 500)).await.unwrap();
    assert_eq!(large.import.unwrap().existing_count, 20);
    assert_eq!(f.audit_count("party_cpf_checked").await, audits + 1);
    let (result, lines): (String, String) = sqlx::query_as(
        "SELECT after->>'resultado', after->>'linhas_ja_cadastradas' FROM canteiro.audit_events WHERE action='party_cpf_checked' ORDER BY sequence DESC LIMIT 1",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(result, "20 já cadastrados, 480 sem cadastro");
    assert!(
        lines.starts_with("1, 2, 3,") && lines.ends_with(", 20"),
        "{lines}"
    );
    // Lote maior que 30 também passa para quem vê o CPF completo.
    f.confirm(&auditor, &people(100, 31)).await.unwrap();
    assert_eq!(f.cpf_quota_used(tenant, &auditor).await, 0);

    // Sem a permissão: operação maior que a cota.
    let error = f.confirm(&clerk, &people(200, 31)).await.unwrap_err();
    assert_eq!(error.code(), "rate_limited");
    assert!(
        error.message().contains("31 CPFs") && error.message().contains("até 30"),
        "{}",
        error.message()
    );
    // Cota restante insuficiente: diz quantas conferências restam.
    f.confirm(&clerk, &people(300, 25)).await.unwrap();
    assert_eq!(f.cpf_quota_used(tenant, &clerk).await, 25);
    let error = f.confirm(&clerk, &people(400, 10)).await.unwrap_err();
    assert_eq!(error.code(), "rate_limited");
    assert!(
        error.message().contains("10 CPFs") && error.message().contains("Restam 5"),
        "{}",
        error.message()
    );
    assert_eq!(f.cpf_quota_used(tenant, &clerk).await, 25);
    f.close().await;
}
