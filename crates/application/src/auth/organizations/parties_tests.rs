//! Issue 11: cadastros com base isolada e papéis reais. Cobre consulta antes de
//! cadastrar, deduplicação por empresa sem revelar outra empresa, CNPJ alfanumérico
//! na exportação, conta bancária restrita com revisões, profissional sem acesso
//! automático, versões antigas, repetição, concorrência e importação.
use super::*;
use canteiro_contracts::parties::{
    PartiesContext, PartiesResponse, PartyCommand, PartyInput, ProfessionalInput,
};
use canteiro_domain::parties::{AccountType, Capability, Council, DesignationFunction, PartyKind};

fn pcontext(scope: &OrganizationScope) -> PartiesContext {
    PartiesContext {
        organization_id: scope.organization_id.clone(),
        context_version: scope.context_version,
    }
}

fn supplier(name: &str) -> PartyInput {
    PartyInput {
        name: name.into(),
        supplier: true,
        ..PartyInput::default()
    }
}

fn list() -> PartiesQuery {
    PartiesQuery::default()
}

impl Fixture {
    async fn parties(&self, p: &Person, query: &PartiesQuery) -> PartiesResponse {
        self.service.parties_context(&p.token, query).await.unwrap()
    }
    async fn party_command(
        &self,
        p: &Person,
        command: PartyCommand,
    ) -> Result<PartiesResponse, AuthError> {
        self.service
            .parties_execute(&p.token, command, Some(Uuid::new_v4()), &list())
            .await
    }
    async fn pctx(&self, p: &Person) -> PartiesContext {
        pcontext(&self.current_scope(p).await)
    }
    async fn create_party(
        &self,
        p: &Person,
        kind: PartyKind,
        tax_id: &str,
        name: &str,
    ) -> Result<PartiesResponse, AuthError> {
        self.party_command(
            p,
            PartyCommand::CreateParty {
                context: self.pctx(p).await,
                kind,
                tax_id: tax_id.into(),
                party: supplier(name),
            },
        )
        .await
    }
    async fn capability(&self, admin: &Person, target: &Person, cap: Capability, granted: bool) {
        self.party_command(
            admin,
            PartyCommand::SetCapability {
                context: self.pctx(admin).await,
                user_id: target.id.to_string(),
                capability: cap,
                granted,
                reason: "Função no setor de compras".into(),
            },
        )
        .await
        .unwrap();
    }
    async fn party_rows(&self) -> (i64, i64, i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM canteiro.parties),(SELECT count(*) FROM canteiro.party_bank_account_revisions),(SELECT count(*) FROM canteiro.professional_designations),(SELECT count(*) FROM canteiro.audit_events)")
            .fetch_one(&self.admin).await.unwrap()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn parties_lookup_reuses_identity_in_company_and_never_reveals_another() {
    let f = Fixture::new(4).await;
    let a = f.person("parties-a", true).await;
    let b = f.person("parties-b", true).await;
    let (company_a, _) = f.create(&a, "Construtora Fictícia Alfa").await;
    let (company_b, _) = f.create(&b, "Construtora Fictícia Beta").await;
    f.select(&a, &company_a).await;
    f.select(&b, &company_b).await;
    let in_b = f
        .create_party(
            &b,
            PartyKind::Company,
            "12ABC34501DE35",
            "Fornecedora de Beta",
        )
        .await
        .unwrap();
    let b_id = in_b.subject.clone().unwrap();

    // A consulta em A não revela o cadastro de B e responde como um documento livre.
    let lookup = |doc: &'static str| PartyCommand::Lookup {
        context: PartiesContext {
            organization_id: company_a.clone(),
            context_version: 0,
        },
        kind: PartyKind::Company,
        tax_id: doc.into(),
    };
    let ctx = f.pctx(&a).await;
    let with_ctx = |c: PartyCommand| match c {
        PartyCommand::Lookup { kind, tax_id, .. } => PartyCommand::Lookup {
            context: ctx.clone(),
            kind,
            tax_id,
        },
        other => other,
    };
    let foreign = f
        .service
        .parties_execute(&a.token, with_ctx(lookup("12abc34501de35")), None, &list())
        .await
        .unwrap();
    let free = f
        .service
        .parties_execute(&a.token, with_ctx(lookup("11222333000181")), None, &list())
        .await
        .unwrap();
    assert!(foreign.lookup.as_ref().unwrap().existing.is_none());
    assert_eq!(foreign.message, free.message);
    assert_eq!(foreign.lookup.unwrap().document, "12.ABC.345/01DE-35");

    // Documento inválido: recusado no servidor, nada gravado.
    let before = f.party_rows().await;
    for (doc, code) in [
        ("12ABC34501DE36", "cnpj_invalid"),
        ("12ABC34501DEA5", "cnpj_invalid"),
    ] {
        let error = f
            .create_party(&a, PartyKind::Company, doc, "Inválida")
            .await
            .unwrap_err();
        assert_eq!(error.code(), code);
    }
    assert_eq!(f.party_rows().await, before);

    // Minúsculas e pontuação são normalizadas; letras preservadas.
    let created = f
        .create_party(
            &a,
            PartyKind::Company,
            "12.abc.345/01de-35",
            "Fornecedora de Alfa",
        )
        .await
        .unwrap();
    let a_id = created.subject.clone().unwrap();
    assert_ne!(a_id, b_id);
    let detail = created.state.detail.unwrap();
    assert_eq!(detail.summary.document, "12.ABC.345/01DE-35");
    let again = f
        .create_party(&a, PartyKind::Company, "12ABC34501DE35", "Duplicada")
        .await
        .unwrap_err();
    assert_eq!(again.code(), "party_exists");
    let found = f
        .service
        .parties_execute(&a.token, with_ctx(lookup("12ABC34501DE35")), None, &list())
        .await
        .unwrap();
    assert_eq!(found.lookup.unwrap().existing.unwrap().id, a_id);

    // Acesso direto ao identificador de B: igual a um identificador inexistente.
    let open = |id: String| PartiesQuery {
        party: Some(id),
        ..list()
    };
    assert!(
        f.parties(&a, &open(b_id.clone()))
            .await
            .state
            .detail
            .is_none()
    );
    let mut refusals = vec![];
    for target in [b_id.clone(), Uuid::new_v4().to_string()] {
        let error = f
            .party_command(
                &a,
                PartyCommand::UpdateParty {
                    context: f.pctx(&a).await,
                    party_id: target,
                    expected_version: 1,
                    party: supplier("Tomada"),
                },
            )
            .await
            .unwrap_err();
        refusals.push((error.code(), error.message().to_owned()));
    }
    assert_eq!(refusals[0], refusals[1]);
    assert_eq!(refusals[0].0, "party_unavailable");

    // Inclusões simultâneas do mesmo documento: uma grava, a outra orienta reutilizar.
    let ctx = f.pctx(&a).await;
    let create = |name: &str| PartyCommand::CreateParty {
        context: ctx.clone(),
        kind: PartyKind::Person,
        tax_id: "012.345.678-90".into(),
        party: supplier(name),
    };
    let query = list();
    let (x, y) = tokio::join!(
        f.service
            .parties_execute(&a.token, create("Pessoa X"), Some(Uuid::new_v4()), &query),
        f.service
            .parties_execute(&a.token, create("Pessoa Y"), Some(Uuid::new_v4()), &query)
    );
    assert_eq!(usize::from(x.is_ok()) + usize::from(y.is_ok()), 1);
    for result in [x, y] {
        if let Err(error) = result {
            assert_eq!(error.code(), "party_exists");
        }
    }

    // Mesma chave e mesmo conteúdo: mesmo resultado e um único evento.
    let key = Uuid::new_v4();
    let command = PartyCommand::CreateParty {
        context: f.pctx(&a).await,
        kind: PartyKind::Company,
        tax_id: "01234567000195".into(),
        party: supplier("Fornecedora com Zero"),
    };
    let first = f
        .service
        .parties_execute(&a.token, command.clone(), Some(key), &list())
        .await
        .unwrap();
    let rows = f.party_rows().await;
    let repeat = f
        .service
        .parties_execute(&a.token, command.clone(), Some(key), &list())
        .await
        .unwrap();
    assert!(repeat.replayed && repeat.message == first.message);
    assert_eq!(f.party_rows().await, rows);
    let mut changed = command.clone();
    if let PartyCommand::CreateParty { party, .. } = &mut changed {
        party.name = "Outro nome".into();
    }
    let reused = f
        .service
        .parties_execute(&a.token, changed, Some(key), &list())
        .await
        .unwrap_err();
    assert_eq!(reused.code(), "operation_key_reused");
    // Mutação sem chave é recusada antes de qualquer gravação.
    let missing = f
        .service
        .parties_execute(&a.token, command, None, &list())
        .await
        .unwrap_err();
    assert_eq!(missing.code(), "operation_key_required");

    // Exportação: documento textual, letras e zeros preservados; CPF mascarado.
    let ctx = f.pctx(&a).await;
    let export = f
        .service
        .parties_export(&a.token, &ctx.organization_id, ctx.context_version)
        .await
        .unwrap();
    assert!(export.contains("\t12ABC34501DE35\t"));
    assert!(export.contains("\t01234567000195\t"));
    assert!(export.contains("***.345.678-**") && !export.contains("01234567890"));
    assert!(!export.contains("Beta"));
    f.capability(&a, &a, Capability::PersonalDataView, true)
        .await;
    let full = f
        .service
        .parties_export(&a.token, &ctx.organization_id, ctx.context_version)
        .await
        .unwrap();
    assert!(full.contains("\t01234567890\t"));
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn bank_account_change_needs_permission_keeps_old_revision_and_masks_history() {
    let f = Fixture::new(4).await;
    let owner = f.person("bank-owner", true).await;
    let treasurer = f.person("bank-treasurer", false).await;
    let buyer = f.person("bank-buyer", true).await;
    let other_admin = f.person("bank-admin", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Contas").await;
    f.select(&owner, &company).await;
    for (person, role) in [
        (&treasurer, OrganizationRole::Member),
        (&buyer, OrganizationRole::Member),
        (&other_admin, OrganizationRole::Administrator),
    ] {
        f.add(&owner, person, role).await;
        f.select(person, &company).await;
    }
    let party = f
        .create_party(
            &owner,
            PartyKind::Company,
            "11222333000181",
            "Fornecedora de Aço",
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let save =
        |ctx: PartiesContext, account: Option<String>, revision: Option<i64>, number: &str| {
            PartyCommand::SaveBankAccount {
                context: ctx,
                party_id: party.clone(),
                account_id: account,
                expected_revision: revision,
                bank_code: "001".into(),
                branch: "1234-5".into(),
                account_type: AccountType::Checking,
                account_number: number.into(),
                reason: "Dados enviados pelo fornecedor".into(),
            }
        };
    let before = f.party_rows().await;
    // Administrador não recebe a capacidade bancária de forma implícita.
    let error = f
        .party_command(&owner, save(f.pctx(&owner).await, None, None, "98765-4"))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "bank_denied");
    // Com a capacidade, mas sem verificação em duas etapas.
    f.capability(&owner, &treasurer, Capability::BankManage, true)
        .await;
    f.capability(&owner, &treasurer, Capability::PartiesView, true)
        .await;
    let error = f
        .party_command(
            &treasurer,
            save(f.pctx(&treasurer).await, None, None, "98765-4"),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "mfa_required");
    assert_eq!(f.party_rows().await.1, before.1);

    f.capability(&owner, &owner, Capability::BankManage, true)
        .await;
    let first = f
        .party_command(&owner, save(f.pctx(&owner).await, None, None, "98765-4"))
        .await
        .unwrap();
    let accounts = first.state.detail.unwrap().bank_accounts.unwrap();
    let account = accounts[0].id.clone();
    assert_eq!(accounts[0].current_revision, 1);
    // Revisão consultada antiga: conflito, nada gravado.
    let stale = f
        .party_command(
            &owner,
            save(
                f.pctx(&owner).await,
                Some(account.clone()),
                Some(0),
                "11111-1",
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code(), "version_conflict");
    let key = Uuid::new_v4();
    let revise = save(
        f.pctx(&owner).await,
        Some(account.clone()),
        Some(1),
        "55555-X",
    );
    let second = f
        .service
        .parties_execute(&owner.token, revise.clone(), Some(key), &list())
        .await
        .unwrap();
    assert!(second.message.contains("revisão anterior"));
    let detail = second.state.detail.unwrap();
    let revisions = &detail.bank_accounts.as_ref().unwrap()[0].revisions;
    assert_eq!(revisions.len(), 2);
    assert_eq!(
        (revisions[0].revision, revisions[0].account_number.as_str()),
        (2, "55555-X")
    );
    assert_eq!(
        (revisions[1].revision, revisions[1].account_number.as_str()),
        (1, "98765-4"),
        "antes e depois consultáveis; a revisão anterior não muda"
    );
    // Auditoria geral e resultado guardado nunca trazem o número completo.
    let leaked: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE coalesce(before::text,'')||coalesce(after::text,'')||reason ~ '98765|55555'")
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(leaked, 0);
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.operation_keys WHERE coalesce(result::text,'') ~ '98765|55555'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(stored, 0);
    let masked: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.audit_events WHERE action='bank_account_revised' AND before::text LIKE '%****7654%' AND after::text LIKE '%****555X%'")
        .fetch_one(&f.admin).await.unwrap();
    assert_eq!(masked, 1);
    // Aviso aos demais administradores e a quem altera contas, uma vez por alteração.
    let notices: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM canteiro.outbox WHERE payload::text LIKE '%bank_account_changed%'",
    )
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(notices, 4, "duas alterações, dois destinatários cada");

    // Quem consulta cadastros sem a capacidade bancária não sabe se há conta.
    f.capability(&owner, &buyer, Capability::PartiesView, true)
        .await;
    let seen = f
        .parties(
            &buyer,
            &PartiesQuery {
                party: Some(party.clone()),
                ..list()
            },
        )
        .await;
    assert!(seen.state.detail.unwrap().bank_accounts.is_none());

    // Repetição depois da revogação não mostra o resultado.
    f.capability(&owner, &owner, Capability::BankManage, false)
        .await;
    let replay = f
        .service
        .parties_execute(&owner.token, revise, Some(key), &list())
        .await
        .unwrap_err();
    assert_eq!(replay.code(), "bank_denied");
    let view = f
        .parties(
            &owner,
            &PartiesQuery {
                party: Some(party.clone()),
                ..list()
            },
        )
        .await;
    assert!(view.state.detail.unwrap().bank_accounts.is_none());
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn professional_without_login_is_designated_without_gaining_access() {
    let f = Fixture::new(4).await;
    let owner = f.person("pro-owner", true).await;
    let member = f.person("pro-member", true).await;
    let other = f.person("pro-other", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Profissionais").await;
    let (other_company, _) = f.create(&other, "Construtora Fictícia Outra").await;
    f.select(&owner, &company).await;
    f.select(&other, &other_company).await;
    f.join_access_company(&owner, &member, &company).await;
    let work = f
        .access_scope(&owner, "Obra Fictícia Horizonte", None)
        .await;
    let contract = f
        .access_scope(&owner, "Contrato Fictício Horizonte", Some(&work))
        .await;
    let foreign_work = f.access_scope(&other, "Obra de Outra Empresa", None).await;
    let budget = f
        .access_command(
            &owner,
            canteiro_contracts::access::AccessCommand::CreateScope {
                context: f.current_scope(&owner).await,
                kind: canteiro_contracts::access::ScopeKind::Budget,
                name: "Orçamento Fictício".into(),
                parent_id: Some(contract.clone()),
            },
        )
        .await
        .unwrap()
        .state
        .scopes
        .iter()
        .find(|s| s.name == "Orçamento Fictício")
        .unwrap()
        .id
        .clone();
    // O profissional usa o mesmo e-mail de um membro sem nenhum acesso à obra.
    let engineer = ProfessionalInput {
        name: "Engenheira Fictícia Silva".into(),
        council: Some(Council::Crea),
        registration: "sc-123456".into(),
        registration_uf: "sc".into(),
        profession: "Engenheira civil".into(),
        email: member.email.clone(),
        ..ProfessionalInput::default()
    };
    let created = f
        .party_command(
            &owner,
            PartyCommand::CreateProfessional {
                context: f.pctx(&owner).await,
                professional: engineer.clone(),
            },
        )
        .await
        .unwrap();
    let pro = created.state.professionals[0].clone();
    assert_eq!(pro.registration_label, "CREA SC-123456/SC");
    let found = f
        .service
        .parties_execute(
            &owner.token,
            PartyCommand::LookupProfessional {
                context: f.pctx(&owner).await,
                professional: engineer.clone(),
            },
            None,
            &list(),
        )
        .await
        .unwrap();
    assert_eq!(
        found.lookup.unwrap().existing_professional,
        Some(pro.id.clone())
    );
    let duplicate = f
        .party_command(
            &owner,
            PartyCommand::CreateProfessional {
                context: f.pctx(&owner).await,
                professional: engineer,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(duplicate.code(), "professional_exists");
    let foreman = f
        .party_command(
            &owner,
            PartyCommand::CreateProfessional {
                context: f.pctx(&owner).await,
                professional: ProfessionalInput {
                    name: "Mestre de Obras Fictício".into(),
                    cpf: "529.982.247-25".into(),
                    ..ProfessionalInput::default()
                },
            },
        )
        .await
        .unwrap()
        .state
        .professionals
        .into_iter()
        .find(|p| p.name.starts_with("Mestre"))
        .unwrap();
    assert_eq!(foreman.cpf, "***.982.247-**");

    let designate =
        |ctx: PartiesContext, professional: &str, scope: &str, function| PartyCommand::Designate {
            context: ctx,
            professional_id: professional.into(),
            scope_id: scope.into(),
            function,
            starts_on: "2026-03-01".into(),
            ends_on: String::new(),
        };
    let grants_before: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.access_grants")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let rows = f.party_rows().await;
    for (professional, scope, function, code) in [
        (
            &foreman.id,
            &work,
            DesignationFunction::TechnicalResponsible,
            "designation_requires_registration",
        ),
        (
            &pro.id,
            &budget,
            DesignationFunction::Inspector,
            "party_unavailable",
        ),
        (
            &pro.id,
            &foreign_work,
            DesignationFunction::Inspector,
            "party_unavailable",
        ),
    ] {
        let error = f
            .party_command(
                &owner,
                designate(f.pctx(&owner).await, professional, scope, function),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), code);
    }
    assert_eq!(f.party_rows().await.2, rows.2);
    let designated = f
        .party_command(
            &owner,
            designate(
                f.pctx(&owner).await,
                &pro.id,
                &work,
                DesignationFunction::TechnicalResponsible,
            ),
        )
        .await
        .unwrap();
    assert!(designated.message.contains("não dá acesso"));
    let grants_after: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.access_grants")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    assert_eq!(grants_before, grants_after);
    // O membro com o mesmo e-mail continua sem consultar a obra.
    let member_view = f.access(&member).await;
    assert!(
        member_view
            .state
            .grants
            .iter()
            .all(|g| g.user_id != member.id.to_string())
    );
    let docs = f
        .service
        .documents_context(&member.token, None, None, None)
        .await
        .unwrap();
    assert!(docs.state.scopes.is_empty(), "designação não abre a obra");
    // Membro que cadastra, mas não consulta a obra, não designa nela.
    f.capability(&owner, &member, Capability::PartiesManage, true)
        .await;
    let error = f
        .party_command(
            &member,
            designate(
                f.pctx(&member).await,
                &foreman.id,
                &work,
                DesignationFunction::Inspector,
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "party_unavailable");
    let designation = designated
        .state
        .professionals
        .iter()
        .find(|p| p.id == pro.id)
        .unwrap()
        .designations[0]
        .clone();
    let ended = f
        .party_command(
            &owner,
            PartyCommand::EndDesignation {
                context: f.pctx(&owner).await,
                designation_id: designation.id.clone(),
                expected_version: designation.version,
                ends_on: "2026-06-30".into(),
            },
        )
        .await
        .unwrap();
    assert!(
        !ended
            .state
            .professionals
            .iter()
            .find(|p| p.id == pro.id)
            .unwrap()
            .designations[0]
            .active
    );
    let again = f
        .party_command(
            &owner,
            PartyCommand::EndDesignation {
                context: f.pctx(&owner).await,
                designation_id: designation.id,
                expected_version: designation.version,
                ends_on: "2026-06-30".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(again.code(), "version_conflict");
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn permissions_versions_inactivation_and_import_preview_are_enforced() {
    let f = Fixture::new(4).await;
    let owner = f.person("perm-owner", true).await;
    let member = f.person("perm-member", true).await;
    let plain_admin = f.person("perm-plain-admin", true).await;
    let stranger = f.person("perm-stranger", true).await;
    let (company, _) = f.create(&owner, "Construtora Fictícia Permissões").await;
    f.select(&owner, &company).await;
    f.add(&owner, &member, OrganizationRole::Member).await;
    f.select(&member, &company).await;
    f.add(&owner, &plain_admin, OrganizationRole::Administrator)
        .await;
    f.select(&plain_admin, &company).await;
    // Administrador cuja sessão atual não tem verificação em duas etapas.
    for sql in [
        "UPDATE canteiro_auth.sessions SET mfa_verified=false WHERE user_id=$1",
        "UPDATE canteiro_auth.users SET mfa_secret=NULL WHERE id=$1",
    ] {
        sqlx::query(sql)
            .bind(plain_admin.id)
            .execute(&f.admin)
            .await
            .unwrap();
    }
    // Membro sem permissão não lista nem cadastra.
    let state = f.parties(&member, &list()).await.state;
    assert!(!state.permissions.view && state.parties.is_empty());
    let before = f.party_rows().await;
    let error = f
        .create_party(
            &member,
            PartyKind::Company,
            "11222333000181",
            "Sem permissão",
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "parties_denied");
    // Administrador sem verificação em duas etapas consulta, mas não altera.
    let state = f.parties(&plain_admin, &list()).await.state;
    assert!(state.permissions.view && !state.permissions.manage && state.members.is_empty());
    let error = f
        .create_party(
            &plain_admin,
            PartyKind::Company,
            "11222333000181",
            "Sem MFA",
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "parties_manage_denied");
    // Só administrador com verificação concede; alvo precisa ser membro efetivo.
    for (who, code) in [
        (&member, "organization_unavailable"),
        (&plain_admin, "mfa_required"),
    ] {
        let error = f
            .party_command(
                who,
                PartyCommand::SetCapability {
                    context: f.pctx(who).await,
                    user_id: who.id.to_string(),
                    capability: Capability::PartiesManage,
                    granted: true,
                    reason: "Tentativa".into(),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), code);
    }
    let error = f
        .party_command(
            &owner,
            PartyCommand::SetCapability {
                context: f.pctx(&owner).await,
                user_id: stranger.id.to_string(),
                capability: Capability::PartiesView,
                granted: true,
                reason: "Pessoa de fora".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "organization_unavailable");
    assert_eq!(f.party_rows().await, before);
    f.capability(&owner, &member, Capability::PartiesView, true)
        .await;
    let error = f
        .create_party(&member, PartyKind::Company, "11222333000181", "Só consulta")
        .await
        .unwrap_err();
    assert_eq!(error.code(), "parties_manage_denied");
    f.capability(&owner, &member, Capability::PartiesManage, true)
        .await;
    let created = f
        .create_party(
            &member,
            PartyKind::Company,
            "11222333000181",
            "Fornecedora Aurora",
        )
        .await
        .unwrap();
    let detail = created.state.detail.unwrap();
    let id = detail.summary.id.clone();

    // Versão antiga: conflito sem sobrescrever.
    let mut input = detail.input.clone();
    input.client = true;
    let updated = f
        .party_command(
            &owner,
            PartyCommand::UpdateParty {
                context: f.pctx(&owner).await,
                party_id: id.clone(),
                expected_version: 1,
                party: input.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        updated.state.detail.unwrap().summary.roles_label,
        "Cliente e fornecedor"
    );
    input.name = "Nome que se perderia".into();
    let stale = f
        .party_command(
            &member,
            PartyCommand::UpdateParty {
                context: f.pctx(&member).await,
                party_id: id.clone(),
                expected_version: 1,
                party: input,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code(), "version_conflict");

    // Inativação com motivo: some da lista padrão, segue com filtro; contato recusado.
    let reason_missing = f
        .party_command(
            &owner,
            PartyCommand::SetPartyStatus {
                context: f.pctx(&owner).await,
                party_id: id.clone(),
                expected_version: 2,
                active: false,
                reason: " ".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(reason_missing.code(), "invalid_input");
    f.party_command(
        &owner,
        PartyCommand::SetPartyStatus {
            context: f.pctx(&owner).await,
            party_id: id.clone(),
            expected_version: 2,
            active: false,
            reason: "Fornecedor encerrou as atividades".into(),
        },
    )
    .await
    .unwrap();
    assert!(f.parties(&owner, &list()).await.state.parties.is_empty());
    let with_inactive = f
        .parties(
            &owner,
            &PartiesQuery {
                inactive: true,
                ..list()
            },
        )
        .await;
    assert!(!with_inactive.state.parties[0].active);
    let error = f
        .party_command(
            &owner,
            PartyCommand::AddContact {
                context: f.pctx(&owner).await,
                party_id: id.clone(),
                name: "Contato Fictício".into(),
                role_title: String::new(),
                email: "contato@example.invalid".into(),
                phone: String::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "party_inactive");
    f.party_command(
        &owner,
        PartyCommand::SetPartyStatus {
            context: f.pctx(&owner).await,
            party_id: id.clone(),
            expected_version: 3,
            active: true,
            reason: "Retomou o fornecimento".into(),
        },
    )
    .await
    .unwrap();
    let with_contact = f
        .party_command(
            &owner,
            PartyCommand::AddContact {
                context: f.pctx(&owner).await,
                party_id: id.clone(),
                name: "Contato Fictício".into(),
                role_title: "Vendas".into(),
                email: "contato@example.invalid".into(),
                phone: "(48) 3333-0000".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(with_contact.state.detail.unwrap().contacts.len(), 1);

    // Importação: prévia sem efeito, confirmação com o mesmo texto, nada sobrescrito.
    let text = "tipo;documento;nome;nome_fantasia;papel\nPJ;11.222.333/0001-81;Nome novo que não entra;;cliente\nPJ;A1B2C3D4000193;Importada Alfa;;fornecedor\nPF;00000001910;Pessoa Importada;;cliente\nPJ;A1B2C3D4000194;Errada;;fornecedor\nPJ;ZZZZZZZZ000191;Criada no meio;;fornecedor";
    let rows = f.party_rows().await;
    let preview = f
        .service
        .parties_execute(
            &owner.token,
            PartyCommand::ImportPreview {
                context: f.pctx(&owner).await,
                text: text.into(),
            },
            None,
            &list(),
        )
        .await
        .unwrap()
        .import
        .unwrap();
    // A prévia não grava cadastros. O administrador sem Ver CPF completo não confere o
    // CPF na prévia (revisão da correção da issue 11, B1-R): nada a registrar.
    assert_eq!(
        f.party_rows().await,
        rows,
        "a prévia não grava nem confere CPF"
    );
    assert!(
        preview
            .lines
            .iter()
            .any(|l| l.status == "pending" && l.name == "Pessoa Importada")
    );
    assert_eq!(
        (
            preview.new_count,
            preview.pending_count,
            preview.existing_count,
            preview.invalid_count
        ),
        (2, 1, 1, 1)
    );
    let wrong = f
        .party_command(
            &owner,
            PartyCommand::ImportConfirm {
                context: f.pctx(&owner).await,
                text: format!("{text}\n"),
                preview_hash: preview.preview_hash.clone(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(wrong.code(), "import_changed");
    // Linha que passa a existir entre a prévia e a confirmação não é sobrescrita.
    f.create_party(
        &owner,
        PartyKind::Company,
        "ZZZZZZZZ000191",
        "Cadastrada antes",
    )
    .await
    .unwrap();
    let key = Uuid::new_v4();
    let confirm = PartyCommand::ImportConfirm {
        context: f.pctx(&owner).await,
        text: text.into(),
        preview_hash: preview.preview_hash,
    };
    let done = f
        .service
        .parties_execute(&owner.token, confirm.clone(), Some(key), &list())
        .await
        .unwrap();
    assert!(
        done.message.contains("2 cadastros criados"),
        "{}",
        done.message
    );
    let again = f
        .service
        .parties_execute(&owner.token, confirm, Some(key), &list())
        .await
        .unwrap();
    assert!(again.replayed);
    let names: Vec<String> = f
        .parties(&owner, &list())
        .await
        .state
        .parties
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert!(names.contains(&"Fornecedora Aurora".to_owned()));
    assert!(names.contains(&"Cadastrada antes".to_owned()));
    assert!(
        !names
            .iter()
            .any(|n| n == "Nome novo que não entra" || n == "Criada no meio")
    );
    assert_eq!(names.len(), 4);
    // Busca por nome sem acento e por início do documento.
    let search = |text: &str| PartiesQuery {
        text: text.into(),
        ..list()
    };
    assert_eq!(f.parties(&owner, &search("importada")).await.state.total, 2);
    assert_eq!(f.parties(&owner, &search("a1b2")).await.state.total, 1);
    f.close().await;
}

#[path = "parties_review_tests.rs"]
mod review;
