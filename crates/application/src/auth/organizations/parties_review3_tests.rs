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
    // O próprio CPF e o próprio registro continuam aceitos na alteração.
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
    // Cada CPF conferido na prévia e na confirmação continua registrado.
    assert_eq!(f.audit_count("party_cpf_checked").await, audits + 40);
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
