//! Correções da revisão da issue 11: CPF fora da busca de quem não vê o CPF completo,
//! conferência de CPF restrita, limitada e auditada (B1); retirada do vínculo durante o
//! ato (I1); permissões sensíveis que não voltam sozinhas (I2); chave própria dos dados
//! de cadastro (I3); motivo da conta, exportação, revogação simultânea (I4); prévia de
//! importação, número normalizado e consulta de contas auditada (M2, M3, M7).
use super::*;
use crate::auth::PartyDataKeys;
use sha2::{Digest, Sha256};

impl Fixture {
    async fn tenant_of(&self, company: &str) -> Uuid {
        Uuid::parse_str(company).unwrap()
    }
    async fn audit_count(&self, action: &str) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE action=$1")
            .bind(action)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn search(&self, p: &Person, text: &str) -> Vec<(PartyKind, String)> {
        self.parties(
            p,
            &PartiesQuery {
                text: text.into(),
                ..list()
            },
        )
        .await
        .state
        .parties
        .into_iter()
        .map(|s| (s.kind, s.document))
        .collect()
    }
    async fn lookup_cpf(&self, p: &Person, cpf: &str) -> Result<PartiesResponse, AuthError> {
        self.service
            .parties_execute(
                &p.token,
                PartyCommand::Lookup {
                    context: self.pctx(p).await,
                    kind: PartyKind::Person,
                    tax_id: cpf.into(),
                },
                None,
                &list(),
            )
            .await
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn cpf_is_not_searchable_without_full_cpf_and_checks_are_restricted_limited_and_audited() {
    let f = Fixture::new(4).await;
    let owner = f.person("cpf-owner", true).await;
    let viewer = f.person("cpf-viewer", true).await;
    let clerk = f.person("cpf-clerk", true).await;
    let auditor = f.person("cpf-auditor", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia CPF").await;
    f.select(&owner, &company).await;
    for person in [&viewer, &clerk, &auditor] {
        f.add(&owner, person, OrganizationRole::Member).await;
        f.select(person, &company).await;
        f.capability(&owner, person, Capability::PartiesView, true)
            .await;
    }
    f.capability(&owner, &clerk, Capability::PartiesManage, true)
        .await;
    f.capability(&owner, &auditor, Capability::PersonalDataView, true)
        .await;
    f.create_party(&owner, PartyKind::Person, "012.345.678-90", "Pessoa Zero")
        .await
        .unwrap();
    f.create_party(&owner, PartyKind::Company, "01234567000195", "Empresa Zero")
        .await
        .unwrap();

    // Quem só consulta: o início do documento encontra a empresa, nunca a pessoa física.
    for term in ["012", "0123", "01234567890", "012.345.678-90"] {
        let found = f.search(&viewer, term).await;
        assert!(
            found.iter().all(|(kind, _)| *kind == PartyKind::Company),
            "busca {term} revelou CPF: {found:?}"
        );
    }
    assert_eq!(
        f.search(&viewer, "0123").await,
        vec![(PartyKind::Company, "01.234.567/0001-95".to_owned())]
    );
    // O administrador, sem Ver CPF completo, também não busca CPF.
    assert!(
        f.search(&owner, "012")
            .await
            .iter()
            .all(|(k, _)| *k == PartyKind::Company)
    );
    // Com Ver CPF completo, a busca pelo CPF continua disponível.
    assert!(
        f.search(&auditor, "012")
            .await
            .contains(&(PartyKind::Person, "012.345.678-90".to_owned()))
    );

    // Conferência prévia de CPF: só quem cadastra, com registro na auditoria.
    let denied = f.lookup_cpf(&viewer, "01234567890").await.unwrap_err();
    assert_eq!(denied.code(), "cpf_check_denied");
    let error = f
        .service
        .parties_execute(
            &viewer.token,
            PartyCommand::LookupProfessional {
                context: f.pctx(&viewer).await,
                professional: ProfessionalInput {
                    name: "Pessoa Zero".into(),
                    cpf: "012.345.678-90".into(),
                    ..ProfessionalInput::default()
                },
            },
            None,
            &list(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "cpf_check_denied");
    // CNPJ continua consultável por quem só consulta.
    f.service
        .parties_execute(
            &viewer.token,
            PartyCommand::Lookup {
                context: f.pctx(&viewer).await,
                kind: PartyKind::Company,
                tax_id: "01234567000195".into(),
            },
            None,
            &list(),
        )
        .await
        .unwrap();
    let checks = f.audit_count("party_cpf_checked").await;
    let found = f.lookup_cpf(&clerk, "012.345.678-90").await.unwrap();
    assert!(found.lookup.unwrap().existing.is_some());
    assert_eq!(f.audit_count("party_cpf_checked").await, checks + 1);
    let leaked: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE action='party_cpf_checked' AND (coalesce(after::text,'') ~ '01234567890|012\\.345\\.678-90')")
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(leaked, 0, "a auditoria registra o CPF mascarado");
    // Cota por pessoa: depois do limite, a conferência é recusada até a janela passar.
    let mut refused = None;
    for _ in 0..40 {
        if let Err(error) = f.lookup_cpf(&clerk, "529.982.247-25").await {
            refused = Some(error.code().to_owned());
            break;
        }
    }
    assert_eq!(refused.as_deref(), Some("rate_limited"));
    // A cota é da pessoa na empresa: outra pessoa com a permissão continua conferindo.
    f.capability(&owner, &auditor, Capability::PartiesManage, true)
        .await;
    f.lookup_cpf(&auditor, "529.982.247-25").await.unwrap();
    f.close().await;
}

/// Desativa o vínculo como faz a administração (organização travada), sem confirmar.
async fn hold_deactivation(
    f: &Fixture,
    tenant: Uuid,
    user: Uuid,
) -> sqlx::Transaction<'static, sqlx::Postgres> {
    let mut tx = f.admin.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM canteiro.organizations WHERE tenant_id=$1 FOR UPDATE")
        .bind(tenant)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.organization_members SET active=false,version=version+1 WHERE tenant_id=$1 AND user_id=$2")
        .bind(tenant).bind(user).execute(&mut *tx).await.unwrap();
    tx
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn deactivation_or_revocation_committed_during_an_act_prevails() {
    let f = Fixture::new(6).await;
    let owner = f.person("race-owner", true).await;
    let clerk = f.person("race-clerk", true).await;
    let treasurer = f.person("race-treasurer", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Corrida").await;
    let tenant = f.tenant_of(&company).await;
    f.select(&owner, &company).await;
    for person in [&clerk, &treasurer] {
        f.add(&owner, person, OrganizationRole::Member).await;
        f.select(person, &company).await;
        f.capability(&owner, person, Capability::PartiesView, true)
            .await;
    }
    f.capability(&owner, &clerk, Capability::PartiesManage, true)
        .await;
    f.capability(&owner, &treasurer, Capability::BankManage, true)
        .await;
    let party = f
        .create_party(
            &owner,
            PartyKind::Company,
            "11222333000181",
            "Fornecedora Corrida",
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let version = || async {
        sqlx::query_scalar::<_, i64>("SELECT version FROM canteiro.parties WHERE id=$1")
            .bind(Uuid::parse_str(&party).unwrap())
            .fetch_one(&f.admin)
            .await
            .unwrap()
    };
    let banked = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM canteiro.party_bank_account_revisions")
            .fetch_one(&f.admin)
            .await
            .unwrap()
    };

    // (a) Retirada do vínculo confirmada enquanto o ato espera: o ato é recusado.
    let context = f.pctx(&clerk).await;
    let held = hold_deactivation(&f, tenant, clerk.id).await;
    let service = f.service.clone();
    let token = clerk.token.clone();
    let update = PartyCommand::UpdateParty {
        context,
        party_id: party.clone(),
        expected_version: 1,
        party: supplier("Nome gravado depois da saída"),
    };
    let act = tokio::spawn(async move {
        service
            .parties_execute(&token, update, Some(Uuid::new_v4()), &list())
            .await
    });
    tokio::time::sleep(StdDuration::from_millis(600)).await;
    assert!(
        !act.is_finished(),
        "o ato precisa esperar a retirada do vínculo"
    );
    held.commit().await.unwrap();
    let error = act.await.unwrap().unwrap_err();
    assert_eq!(error.code(), "organization_unavailable");
    assert_eq!(version().await, 1, "nada gravado depois da saída");

    // (b) Revogação da permissão bancária confirmada durante o ato: recusado, nada gravado.
    let before = banked().await;
    let context = f.pctx(&treasurer).await;
    let mut held = f.admin.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM canteiro.organizations WHERE tenant_id=$1 FOR UPDATE")
        .bind(tenant)
        .execute(&mut *held)
        .await
        .unwrap();
    sqlx::query("UPDATE canteiro.organization_capabilities SET revoked_at=clock_timestamp(),revoked_by=$3,reason='Saída do setor',version=version+1 WHERE tenant_id=$1 AND user_id=$2 AND capability='bank_manage'")
        .bind(tenant).bind(treasurer.id).bind(owner.id).execute(&mut *held).await.unwrap();
    let service = f.service.clone();
    let token = treasurer.token.clone();
    let save = PartyCommand::SaveBankAccount {
        context,
        party_id: party.clone(),
        account_id: None,
        expected_revision: None,
        bank_code: "001".into(),
        branch: "1234-5".into(),
        account_type: AccountType::Checking,
        account_number: "98765-4".into(),
        reason: "Dados enviados pelo fornecedor".into(),
    };
    let act = tokio::spawn(async move {
        service
            .parties_execute(&token, save, Some(Uuid::new_v4()), &list())
            .await
    });
    tokio::time::sleep(StdDuration::from_millis(600)).await;
    assert!(!act.is_finished(), "o ato precisa esperar a revogação");
    held.commit().await.unwrap();
    let error = act.await.unwrap().unwrap_err();
    assert_eq!(error.code(), "bank_denied");
    assert_eq!(banked().await, before);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn sensitive_capabilities_do_not_return_when_membership_is_resumed() {
    let f = Fixture::new(4).await;
    let owner = f.person("resume-owner", true).await;
    let treasurer = f.person("resume-treasurer", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Retorno").await;
    let tenant = f.tenant_of(&company).await;
    f.select(&owner, &company).await;
    f.add(&owner, &treasurer, OrganizationRole::Member).await;
    f.select(&treasurer, &company).await;
    for cap in [
        Capability::PartiesView,
        Capability::BankManage,
        Capability::PersonalDataView,
    ] {
        f.capability(&owner, &treasurer, cap, true).await;
    }
    let permissions = |p: &Person| {
        let p = p.token.clone();
        let service = f.service.clone();
        async move {
            service
                .parties_context(&p, &list())
                .await
                .unwrap()
                .state
                .permissions
        }
    };
    let before = permissions(&treasurer).await;
    assert!(before.bank_manage && before.personal_data);

    let member_version: i64 = sqlx::query_scalar(
        "SELECT version FROM canteiro.organization_members WHERE tenant_id=$1 AND user_id=$2",
    )
    .bind(tenant)
    .bind(treasurer.id)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    f.execute(
        &owner,
        OrganizationCommand::RemoveMember {
            scope: f.current_scope(&owner).await,
            user_id: treasurer.id.to_string(),
            member_version,
        },
    )
    .await
    .unwrap();
    let revoked = f.audit_count("party_capability_revoked").await;
    // Readmitido meses depois, para outra função.
    f.add(&owner, &treasurer, OrganizationRole::Member).await;
    f.select(&treasurer, &company).await;
    let after = permissions(&treasurer).await;
    assert!(after.view, "consultar cadastros não é sensível e continua");
    assert!(
        !after.bank_view && !after.bank_manage && !after.personal_data,
        "permissões sensíveis exigem nova concessão"
    );
    assert_eq!(
        f.audit_count("party_capability_revoked").await,
        revoked + 2,
        "a retirada automática fica no histórico"
    );
    let dormant: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.organization_capabilities WHERE tenant_id=$1 AND user_id=$2 AND capability IN ('bank_manage','personal_data_view') AND revoked_at IS NULL")
        .bind(tenant).bind(treasurer.id).fetch_one(&f.admin).await.unwrap();
    assert_eq!(dormant, 0);
    // Nova concessão, com motivo e auditoria, devolve o acesso.
    let granted = f.audit_count("party_capability_granted").await;
    f.capability(&owner, &treasurer, Capability::BankView, true)
        .await;
    assert!(permissions(&treasurer).await.bank_view);
    assert_eq!(f.audit_count("party_capability_granted").await, granted + 1);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn bank_reason_required_equivalent_numbers_replay_and_shown_numbers_are_audited() {
    let f = Fixture::new(4).await;
    let owner = f.person("reason-owner", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Motivo").await;
    f.select(&owner, &company).await;
    f.capability(&owner, &owner, Capability::BankManage, true)
        .await;
    let party = f
        .create_party(
            &owner,
            PartyKind::Company,
            "11222333000181",
            "Fornecedora Motivo",
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let save = |ctx: PartiesContext, number: &str, reason: &str| PartyCommand::SaveBankAccount {
        context: ctx,
        party_id: party.clone(),
        account_id: None,
        expected_revision: None,
        bank_code: "001".into(),
        branch: "1234-5".into(),
        account_type: AccountType::Checking,
        account_number: number.into(),
        reason: reason.into(),
    };
    let rows = f.party_rows().await;
    for reason in ["", "  ", "ab", "a\nb"] {
        let error = f
            .party_command(&owner, save(f.pctx(&owner).await, "12345-6", reason))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "invalid_input", "motivo {reason:?}");
        assert!(error.message().contains("motivo"));
    }
    assert_eq!(f.party_rows().await, rows, "nada gravado sem motivo");

    // Mesmo número escrito de outra forma, com a mesma chave: repetição, não conflito.
    let key = Uuid::new_v4();
    let first = f
        .service
        .parties_execute(
            &owner.token,
            save(f.pctx(&owner).await, "12345-6", "Dados do fornecedor"),
            Some(key),
            &list(),
        )
        .await
        .unwrap();
    assert!(!first.replayed);
    let again = f
        .service
        .parties_execute(
            &owner.token,
            save(f.pctx(&owner).await, " 123456 ", "Dados do fornecedor"),
            Some(key),
            &list(),
        )
        .await
        .unwrap();
    assert!(again.replayed);

    // Mostrar o número completo deixa registro de quem consultou, sem o número.
    let viewed = f.audit_count("bank_accounts_viewed").await;
    let shown = f
        .parties(
            &owner,
            &PartiesQuery {
                party: Some(party.clone()),
                ..list()
            },
        )
        .await;
    assert_eq!(
        shown.state.detail.unwrap().bank_accounts.unwrap()[0].revisions[0].account_number,
        "12345-6"
    );
    assert_eq!(f.audit_count("bank_accounts_viewed").await, viewed + 1);
    let leaked: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE coalesce(before::text,'')||coalesce(after::text,'') ~ '12345'")
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(leaked, 0);
    // A lista sem cadastro aberto não abre números nem registra consulta.
    f.parties(&owner, &list()).await;
    assert_eq!(f.audit_count("bank_accounts_viewed").await, viewed + 1);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn export_neutralizes_formulas_and_import_needs_the_server_preview() {
    let f = Fixture::new(4).await;
    let owner = f.person("export-owner", true).await;
    let clerk = f.person("export-clerk", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Planilha").await;
    f.select(&owner, &company).await;
    f.add(&owner, &clerk, OrganizationRole::Member).await;
    f.select(&clerk, &company).await;
    f.capability(&owner, &clerk, Capability::PartiesView, true)
        .await;
    f.capability(&owner, &clerk, Capability::PartiesManage, true)
        .await;
    let formulas = [
        (
            "11222333000181",
            "=HYPERLINK(\"https://example.invalid\";\"x\")",
            "+SOMA(1;2)",
            "-2+3",
        ),
        ("01234567000195", "@SOMA(A1)", "=1+1", "@cidade"),
    ];
    for (doc, name, trade, city) in formulas {
        f.party_command(
            &owner,
            PartyCommand::CreateParty {
                context: f.pctx(&owner).await,
                kind: PartyKind::Company,
                tax_id: doc.into(),
                party: PartyInput {
                    name: name.into(),
                    trade_name: trade.into(),
                    city: city.into(),
                    supplier: true,
                    ..PartyInput::default()
                },
            },
        )
        .await
        .unwrap();
    }
    let scope = f.current_scope(&owner).await;
    let text = f
        .service
        .parties_export(&owner.token, &scope.organization_id, scope.context_version)
        .await
        .unwrap();
    let mut cells = 0;
    for line in text.lines().skip(1) {
        for cell in line.split('\t') {
            cells += 1;
            assert!(
                !cell.trim_start().starts_with(['=', '+', '-', '@']),
                "célula interpretável como fórmula: {cell}"
            );
        }
    }
    assert!(cells >= 20);
    assert!(text.contains("'=HYPERLINK") && text.contains("'+SOMA") && text.contains("'-2+3"));
    assert!(text.contains("'@SOMA") && text.contains("'@cidade"));

    // Confirmação sem a prévia do servidor: o código calculado pelo cliente não vale.
    let import = "tipo;documento;nome;nome_fantasia;papel\nPJ;A1B2C3D4000193;Importada sem prévia;;fornecedor";
    let mut digest = Sha256::new();
    digest.update(b"canteiro-parties-import-v1\n");
    digest.update(import.as_bytes());
    let forged: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let rows = f.party_rows().await;
    let error = f
        .party_command(
            &owner,
            PartyCommand::ImportConfirm {
                context: f.pctx(&owner).await,
                text: import.into(),
                preview_hash: forged,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "import_changed");
    // A prévia é da pessoa que a pediu: outra pessoa não confirma com o mesmo código.
    let preview = f
        .service
        .parties_execute(
            &owner.token,
            PartyCommand::ImportPreview {
                context: f.pctx(&owner).await,
                text: import.into(),
            },
            None,
            &list(),
        )
        .await
        .unwrap()
        .import
        .unwrap();
    let error = f
        .party_command(
            &clerk,
            PartyCommand::ImportConfirm {
                context: f.pctx(&clerk).await,
                text: import.into(),
                preview_hash: preview.preview_hash.clone(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "import_changed");
    assert_eq!(f.party_rows().await, rows);
    f.party_command(
        &owner,
        PartyCommand::ImportConfirm {
            context: f.pctx(&owner).await,
            text: import.into(),
            preview_hash: preview.preview_hash,
        },
    )
    .await
    .unwrap();
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn unreadable_bank_revision_becomes_a_local_notice() {
    let f = Fixture::new(4).await;
    let owner = f.person("key-owner", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Chave").await;
    f.select(&owner, &company).await;
    f.capability(&owner, &owner, Capability::BankManage, true)
        .await;
    let party = f
        .create_party(
            &owner,
            PartyKind::Company,
            "11222333000181",
            "Fornecedora Chave",
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    f.party_command(
        &owner,
        PartyCommand::SaveBankAccount {
            context: f.pctx(&owner).await,
            party_id: party.clone(),
            account_id: None,
            expected_revision: None,
            bank_code: "001".into(),
            branch: "1234-5".into(),
            account_type: AccountType::Checking,
            account_number: "98765-4".into(),
            reason: "Dados do fornecedor".into(),
        },
    )
    .await
    .unwrap();
    let open = PartiesQuery {
        party: Some(party.clone()),
        ..list()
    };
    let instance = |keys: Option<PartyDataKeys>| {
        let database = f.database.clone();
        async move {
            let service = AuthService::new(database, [73; 32]).await.unwrap();
            match keys {
                Some(keys) => service.with_party_keys(keys).unwrap(),
                None => service,
            }
        }
    };
    // Troca de chave: a nova (2) cifra; a anterior (1) continua abrindo a revisão 1.
    let rotated = instance(Some(
        PartyDataKeys::new(2, [92; 32])
            .unwrap()
            .with_previous(1, [91; 32])
            .unwrap(),
    ))
    .await;
    let shown = rotated.parties_context(&owner.token, &open).await.unwrap();
    let account = shown.state.detail.unwrap().bank_accounts.unwrap()[0].clone();
    assert_eq!(account.revisions[0].account_number, "98765-4");
    rotated
        .parties_execute(
            &owner.token,
            PartyCommand::SaveBankAccount {
                context: f.pctx(&owner).await,
                party_id: party.clone(),
                account_id: Some(account.id.clone()),
                expected_revision: Some(1),
                bank_code: "341".into(),
                branch: "4321".into(),
                account_type: AccountType::Savings,
                account_number: "55555-X".into(),
                reason: "Troca informada pelo fornecedor".into(),
            },
            Some(Uuid::new_v4()),
            &list(),
        )
        .await
        .unwrap();
    let ids: Vec<(i64, i32)> = sqlx::query_as("SELECT revision,get_byte(account_sealed,1) FROM canteiro.party_bank_account_revisions ORDER BY revision")
        .fetch_all(&f.admin).await.unwrap();
    assert_eq!(
        ids,
        vec![(1, 1), (2, 2)],
        "cada revisão guarda a chave que a cifrou"
    );
    // Sem a chave anterior: a revisão 1 vira aviso na própria linha; o cadastro abre.
    let only_new = instance(Some(PartyDataKeys::new(2, [92; 32]).unwrap())).await;
    let detail = only_new
        .parties_context(&owner.token, &open)
        .await
        .unwrap()
        .state
        .detail
        .unwrap();
    assert_eq!(detail.summary.name, "Fornecedora Chave");
    let revisions = &detail.bank_accounts.unwrap()[0].revisions;
    assert_eq!(revisions[0].account_number, "55555-X");
    assert!(revisions[1].account_number.starts_with("****7654"));
    assert!(revisions[1].account_number.contains("ilegível"));
    // Sem chave configurada: tudo como aviso e nenhuma conta nova é gravada.
    let none = instance(None).await;
    let detail = none
        .parties_context(&owner.token, &open)
        .await
        .unwrap()
        .state
        .detail
        .unwrap();
    assert!(
        detail.bank_accounts.unwrap()[0]
            .revisions
            .iter()
            .all(|r| r.account_number.contains("ilegível"))
    );
    let error = none
        .parties_execute(
            &owner.token,
            PartyCommand::SaveBankAccount {
                context: f.pctx(&owner).await,
                party_id: party.clone(),
                account_id: None,
                expected_revision: None,
                bank_code: "001".into(),
                branch: "1234".into(),
                account_type: AccountType::Checking,
                account_number: "11111-1".into(),
                reason: "Conta nova".into(),
            },
            Some(Uuid::new_v4()),
            &list(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "bank_keys_unavailable");
    // A chave de autenticação não pode ser reaproveitada para os dados de cadastro.
    assert!(
        instance(None)
            .await
            .with_party_keys(PartyDataKeys::new(1, [73; 32]).unwrap())
            .is_err()
    );
    f.close().await;
}
