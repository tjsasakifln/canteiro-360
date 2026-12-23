//! Cadastros com papel SQL real: documento único só dentro da empresa, isolamento,
//! formato textual do CNPJ, conta bancária restrita pela capacidade e revisões
//! permanentes, ausência de exclusão e designação sem acesso.
use super::*;
use crate::{
    auth::{AuthStore, AuthTransaction},
    parties::{NewBankRevision, PartyFields},
};

struct Company {
    tenant: Uuid,
    owner: Uuid,
    work: Uuid,
    budget: Uuid,
}

async fn person(fixture: &Fixture, label: &str) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO canteiro_auth.users(id,email,password_hash,verified) VALUES($1,$2,'fixture-only',true)")
        .bind(id).bind(format!("{label}-{id}@example.invalid"))
        .execute(&fixture.admin).await.unwrap();
    id
}

async fn company(fixture: &Fixture, label: &str) -> Company {
    let owner = person(fixture, label).await;
    let tenant = Uuid::new_v4();
    let (work, contract, budget) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO canteiro.organizations(tenant_id,name,created_by) VALUES($1,$2,$3)")
        .bind(tenant)
        .bind(format!("Empresa fictícia {label}"))
        .bind(owner)
        .execute(&fixture.admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'administrator')")
        .bind(tenant).bind(owner).execute(&fixture.admin).await.unwrap();
    for (id, kind, parent) in [
        (work, "work", None),
        (contract, "contract", Some(work)),
        (budget, "budget", Some(contract)),
    ] {
        sqlx::query("INSERT INTO canteiro.access_scopes(tenant_id,id,kind,name,parent_id,created_by) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(tenant).bind(id).bind(kind).bind(format!("{kind} {label}")).bind(parent).bind(owner)
            .execute(&fixture.admin).await.unwrap();
    }
    Company {
        tenant,
        owner,
        work,
        budget,
    }
}

async fn scoped(store: &AuthStore, tenant: Uuid, user: Uuid) -> AuthTransaction {
    let mut tx = store.begin().await.unwrap();
    tx.org_set_actor(user).await.unwrap();
    tx.org_set_tenant(tenant).await.unwrap();
    tx
}

fn fields(name: &str) -> PartyFields {
    PartyFields {
        name: name.into(),
        search_key: name.to_lowercase(),
        is_supplier: true,
        ..PartyFields::default()
    }
}

/// Executa a instrução num ponto de salvamento e devolve o código do erro, se houver.
async fn attempt(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT parties_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT parties_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| sql_state(&e))
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn same_document_coexists_across_companies_but_never_twice_in_one() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let b = company(&fixture, "Beta").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let cnpj = "12ABC34501DE35";
    let ids = (Uuid::new_v4(), Uuid::new_v4());
    for (company, id) in [(&a, ids.0), (&b, ids.1)] {
        let mut tx = scoped(&store, company.tenant, company.owner).await;
        assert!(
            tx.party_insert(
                company.tenant,
                id,
                "company",
                cnpj,
                &fields("Fornecedora"),
                company.owner
            )
            .await
            .unwrap()
        );
        tx.commit().await.unwrap();
    }
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    // Mesma empresa: a inclusão não grava e a consulta devolve o cadastro desta empresa.
    assert!(
        !tx.party_insert(
            a.tenant,
            Uuid::new_v4(),
            "company",
            cnpj,
            &fields("Outra"),
            a.owner
        )
        .await
        .unwrap()
    );
    let found = tx.party_by_tax_id(a.tenant, cnpj).await.unwrap().unwrap();
    assert_eq!((found.id, found.tax_id.as_str()), (ids.0, cnpj));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.parties")
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap();
    assert_eq!(count, 1, "a outra empresa não é visível");
    assert!(tx.party(a.tenant, ids.1, false).await.unwrap().is_none());
    assert!(tx.party(b.tenant, ids.1, false).await.unwrap().is_none());
    // O banco recusa documento fora do formato textual, mesmo inserido diretamente.
    for (kind, document) in [
        ("company", "12abc34501de35"),
        ("company", "12ABC34501DE3"),
        ("company", "12ABC34501DEA5"),
        ("person", "1234567890"),
        ("person", "12ABC34501DE35"),
    ] {
        let sql = format!(
            "INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{}','{}','{kind}','{document}','Recusada','recusada',true,false,'{}','{}')",
            a.tenant,
            Uuid::new_v4(),
            a.owner,
            a.owner
        );
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("23514"),
            "{document}"
        );
    }
    // Zeros à esquerda e letras voltam idênticos.
    let cpf = Uuid::new_v4();
    assert!(
        tx.party_insert(
            a.tenant,
            cpf,
            "person",
            "01234567890",
            &fields("Maria"),
            a.owner
        )
        .await
        .unwrap()
    );
    assert_eq!(
        tx.party(a.tenant, cpf, false)
            .await
            .unwrap()
            .unwrap()
            .tax_id,
        "01234567890"
    );
    // Documento e tipo são permanentes; cadastros não são excluídos.
    for sql in [
        format!(
            "UPDATE canteiro.parties SET tax_id='11222333000181' WHERE id='{}'",
            ids.0
        ),
        format!(
            "UPDATE canteiro.parties SET kind='person' WHERE id='{}'",
            ids.0
        ),
        format!("DELETE FROM canteiro.parties WHERE id='{}'", ids.0),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    tx.commit().await.unwrap();
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn concurrent_inclusions_of_the_same_document_record_only_one() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let mut first = scoped(&store, a.tenant, a.owner).await;
    assert!(
        first
            .party_insert(
                a.tenant,
                Uuid::new_v4(),
                "company",
                "11222333000181",
                &fields("Primeira"),
                a.owner
            )
            .await
            .unwrap()
    );
    let second = tokio::spawn({
        let store = store.clone();
        async move {
            let mut tx = scoped(&store, a.tenant, a.owner).await;
            let inserted = tx
                .party_insert(
                    a.tenant,
                    Uuid::new_v4(),
                    "company",
                    "11222333000181",
                    &fields("Segunda"),
                    a.owner,
                )
                .await
                .unwrap();
            tx.commit().await.unwrap();
            inserted
        }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !second.is_finished(),
        "a segunda inclusão espera a primeira"
    );
    first.commit().await.unwrap();
    assert!(
        !second.await.unwrap(),
        "a segunda vê o documento já cadastrado"
    );
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn bank_rows_need_the_capability_and_revisions_are_permanent() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let party = Uuid::new_v4();
    let account = Uuid::new_v4();
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    assert!(
        tx.party_insert(
            a.tenant,
            party,
            "company",
            "12ABC34501DE35",
            &fields("Fornecedora"),
            a.owner
        )
        .await
        .unwrap()
    );
    // Administrador sem a capacidade bancária: o banco recusa gravar a conta.
    let insert = format!(
        "INSERT INTO canteiro.party_bank_accounts(tenant_id,id,party_id,created_by) VALUES('{}','{account}','{party}','{}')",
        a.tenant, a.owner
    );
    assert_eq!(attempt(&mut tx, &insert).await.as_deref(), Some("42501"));
    tx.party_capability_grant(a.tenant, a.owner, "bank_manage", "Teste de contas", a.owner)
        .await
        .unwrap();
    tx.party_bank_account_insert(a.tenant, account, party, a.owner)
        .await
        .unwrap();
    let revision = |n: i64, holder: &'static str, sealed: &'static [u8]| NewBankRevision {
        tenant: a.tenant,
        account_id: account,
        revision: n,
        bank_code: "001",
        branch: "1234",
        account_type: "checking",
        account_sealed: sealed,
        account_mask: "****4567",
        holder_name: "Fornecedora",
        holder_tax_id: holder,
        reason: "Cadastro inicial",
        created_by: a.owner,
    };
    tx.party_bank_revision_insert(&revision(1, "12ABC34501DE35", &[1; 40]))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    // Titular diferente da parte e revisão fora de sequência são recusados.
    for (n, holder) in [(2, "11222333000181"), (3, "12ABC34501DE35")] {
        let mut tx = scoped(&store, a.tenant, a.owner).await;
        assert!(
            tx.party_bank_revision_insert(&revision(n, holder, &[2; 40]))
                .await
                .is_err()
        );
        drop(tx);
    }
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    tx.party_bank_revision_insert(&revision(2, "12ABC34501DE35", &[2; 40]))
        .await
        .unwrap();
    assert!(
        tx.party_bank_account_advance(a.tenant, account, 1)
            .await
            .unwrap()
    );
    assert!(
        !tx.party_bank_account_advance(a.tenant, account, 1)
            .await
            .unwrap()
    );
    for sql in [
        format!(
            "UPDATE canteiro.party_bank_account_revisions SET branch='9999' WHERE account_id='{account}'"
        ),
        format!("DELETE FROM canteiro.party_bank_account_revisions WHERE account_id='{account}'"),
        "TRUNCATE canteiro.party_bank_account_revisions".to_owned(),
        format!("DELETE FROM canteiro.party_bank_accounts WHERE id='{account}'"),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    let revisions = tx.party_bank_revisions(a.tenant, account).await.unwrap();
    assert_eq!(revisions.len(), 2);
    assert_eq!(
        revisions[1].account_sealed,
        vec![1; 40],
        "revisão 1 intacta"
    );
    tx.party_capability_revoke(a.tenant, a.owner, "bank_manage", "Fim do teste", a.owner)
        .await
        .unwrap();
    // Sem a capacidade vigente, a leitura direta não devolve contas nem revisões.
    assert!(
        tx.party_bank_accounts(a.tenant, party)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        tx.party_bank_revisions(a.tenant, account)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
    // Somente leitura (bank_view) não grava.
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    tx.party_capability_grant(a.tenant, a.owner, "bank_view", "Conferência", a.owner)
        .await
        .unwrap();
    assert_eq!(
        tx.party_bank_accounts(a.tenant, party).await.unwrap().len(),
        1
    );
    let sql = format!(
        "UPDATE canteiro.party_bank_accounts SET current_revision=3,version=3 WHERE id='{account}'"
    );
    assert!(attempt(&mut tx, &sql).await.is_none());
    let unchanged = tx.party_bank_accounts(a.tenant, party).await.unwrap();
    assert_eq!(
        unchanged[0].current_revision, 2,
        "a atualização não alcança a linha"
    );
    // Bloquear para alterar também exige a capacidade de alteração.
    assert!(
        tx.party_bank_account(a.tenant, account)
            .await
            .unwrap()
            .is_none()
    );
    tx.commit().await.unwrap();
    // Revisão da correção (M-e): contagem administrativa das revisões por chave, sem
    // números e sem mudar a proteção da tabela.
    // Rodada 3 (M-4): a revisão vigente é contada à parte e a conta que depende de cada
    // chave é listada, sem número.
    let (usage, accounts) = crate::party_key_usage(&fixture.migrator).await.unwrap();
    assert_eq!(
        usage,
        vec![
            crate::PartyKeyUsage {
                envelope: 1,
                key: None,
                revisions: 1,
                current: 0
            },
            crate::PartyKeyUsage {
                envelope: 2,
                key: Some(2),
                revisions: 1,
                current: 1
            },
        ]
    );
    assert_eq!(
        accounts,
        vec![crate::PartyKeyAccount {
            envelope: 2,
            key: Some(2),
            tenant_id: a.tenant,
            party_id: party,
            account_id: account,
        }]
    );
    for table in ["party_bank_account_revisions", "party_bank_accounts"] {
        let forced: bool = sqlx::query_scalar(
            "SELECT relrowsecurity AND relforcerowsecurity FROM pg_class WHERE oid=('canteiro.' || $1)::regclass",
        )
        .bind(table)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
        assert!(forced, "a proteção por linha continua forçada em {table}");
    }
    database.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn designation_needs_work_or_contract_and_never_creates_access() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Alfa").await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let professional = Uuid::new_v4();
    let unregistered = Uuid::new_v4();
    let base = crate::parties::ProfessionalFields {
        name: "Engenheira Fictícia".into(),
        search_key: "engenheira ficticia".into(),
        council: Some("crea".into()),
        registration: Some("SC-123456".into()),
        registration_uf: Some("SC".into()),
        ..Default::default()
    };
    assert!(
        tx.professional_insert(a.tenant, professional, &base, a.owner)
            .await
            .unwrap()
    );
    let duplicate = crate::parties::ProfessionalFields {
        name: "Outro nome".into(),
        ..base.clone()
    };
    assert!(
        !tx.professional_insert(a.tenant, Uuid::new_v4(), &duplicate, a.owner)
            .await
            .unwrap(),
        "mesmo registro na mesma empresa"
    );
    let cpf_only = crate::parties::ProfessionalFields {
        name: "Mestre de obras fictício".into(),
        search_key: "mestre".into(),
        cpf: Some("52998224725".into()),
        ..Default::default()
    };
    assert!(
        tx.professional_insert(a.tenant, unregistered, &cpf_only, a.owner)
            .await
            .unwrap()
    );
    // Rodada 3 (I-1): o registro do próprio alvo não esconde o CPF de outro profissional,
    // e a violação de unicidade na alteração volta como duplicidade, não como falha.
    let registration = Some(("crea", "SC", "SC-123456"));
    assert!(
        tx.professional_identity_taken(
            a.tenant,
            Some("52998224725"),
            registration,
            Some(professional)
        )
        .await
        .unwrap()
    );
    assert!(
        !tx.professional_identity_taken(a.tenant, None, registration, Some(professional))
            .await
            .unwrap(),
        "o próprio registro não é duplicidade"
    );
    // Revisão 011-fix3 (M-2): o próprio CPF também não é duplicidade, com ou sem o
    // próprio registro junto; o mesmo CPF visto de outro profissional é.
    assert!(
        !tx.professional_identity_taken(a.tenant, Some("52998224725"), None, Some(unregistered))
            .await
            .unwrap(),
        "o próprio CPF não é duplicidade"
    );
    assert!(
        tx.professional_identity_taken(a.tenant, Some("52998224725"), None, Some(professional))
            .await
            .unwrap(),
        "o CPF de outro profissional é duplicidade"
    );
    tx.savepoint().await.unwrap();
    let taken = crate::parties::ProfessionalFields {
        cpf: Some("52998224725".into()),
        ..base.clone()
    };
    assert_eq!(
        tx.professional_update(a.tenant, professional, 1, &taken, a.owner)
            .await
            .unwrap(),
        crate::parties::ProfessionalUpdate::Duplicate
    );
    tx.rollback_to_savepoint().await.unwrap();
    assert_eq!(
        tx.professional_update(a.tenant, professional, 9, &base, a.owner)
            .await
            .unwrap(),
        crate::parties::ProfessionalUpdate::Stale
    );
    let grants_before: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.access_grants")
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
    tx.designation_insert(
        a.tenant,
        Uuid::new_v4(),
        a.work,
        professional,
        "technical_responsible",
        day,
        None,
        a.owner,
    )
    .await
    .unwrap();
    let grants_after: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.access_grants")
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap();
    assert_eq!(grants_before, grants_after, "designar não concede acesso");
    for sql in [
        format!(
            "INSERT INTO canteiro.professional_designations(tenant_id,id,scope_id,professional_id,function,starts_on,created_by) VALUES('{}','{}','{}','{professional}','inspector','2026-03-01','{}')",
            a.tenant,
            Uuid::new_v4(),
            a.budget,
            a.owner
        ),
        format!(
            "INSERT INTO canteiro.professional_designations(tenant_id,id,scope_id,professional_id,function,starts_on,created_by) VALUES('{}','{}','{}','{unregistered}','technical_responsible','2026-03-01','{}')",
            a.tenant,
            Uuid::new_v4(),
            a.work,
            a.owner
        ),
    ] {
        assert_eq!(
            attempt(&mut tx, &sql).await.as_deref(),
            Some("23514"),
            "{sql}"
        );
    }
    let designation = tx
        .designations(a.tenant, Some(professional), None)
        .await
        .unwrap();
    assert_eq!(designation.len(), 1);
    assert!(
        !tx.designation_end(a.tenant, designation[0].id, 1, day.pred_opt().unwrap())
            .await
            .unwrap(),
        "fim anterior ao início"
    );
    assert!(
        tx.designation_end(a.tenant, designation[0].id, 1, day)
            .await
            .unwrap()
    );
    let sql = format!(
        "UPDATE canteiro.professional_designations SET status='active',version=3 WHERE id='{}'",
        designation[0].id
    );
    assert_eq!(
        attempt(&mut tx, &sql).await.as_deref(),
        Some("42501"),
        "encerrada é definitiva"
    );
    tx.commit().await.unwrap();
    database.close().await;
    fixture.cleanup().await;
}

/// Revisão da issue 11 (M4 e M5): o autor gravado é sempre a pessoa da transação, e o
/// histórico de concessões guarda cada concessão e retirada, mesmo depois de reconceder.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn authors_must_be_the_transaction_actor_and_capability_history_is_kept() {
    let fixture = Fixture::ready().await;
    let a = company(&fixture, "Autoria").await;
    let other = person(&fixture, "outra").await;
    sqlx::query(
        "INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'member')",
    )
    .bind(a.tenant)
    .bind(other)
    .execute(&fixture.admin)
    .await
    .unwrap();
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let party = Uuid::new_v4();
    // Autoria de outra pessoa: recusada pelo banco em cada tabela de cadastro.
    let forged = [
        format!(
            "INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{}','{}','company','11222333000181','Forjada','forjada',false,true,'{other}','{other}')",
            a.tenant,
            Uuid::new_v4()
        ),
        format!(
            "INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{}','{}','company','11222333000181','Forjada','forjada',false,true,'{}','{other}')",
            a.tenant,
            Uuid::new_v4(),
            a.owner
        ),
        format!(
            "INSERT INTO canteiro.professionals(tenant_id,id,name,search_key,cpf,created_by,updated_by) VALUES('{}','{}','Forjado','forjado','52998224725','{other}','{other}')",
            a.tenant,
            Uuid::new_v4()
        ),
        format!(
            "INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{}','{other}','bank_manage','Concessão forjada','{other}')",
            a.tenant
        ),
    ];
    for sql in &forged {
        assert_eq!(
            attempt(&mut tx, sql).await.as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    assert!(
        tx.party_insert(
            a.tenant,
            party,
            "company",
            "11222333000181",
            &fields("Própria"),
            a.owner
        )
        .await
        .unwrap()
    );
    let contact = format!(
        "INSERT INTO canteiro.party_contacts(tenant_id,id,party_id,name,email,created_by) VALUES('{}','{}','{party}','Contato','c@example.invalid','{other}')",
        a.tenant,
        Uuid::new_v4()
    );
    assert_eq!(attempt(&mut tx, &contact).await.as_deref(), Some("42501"));
    let update = format!(
        "UPDATE canteiro.parties SET name='Trocada',updated_by='{other}',version=version+1 WHERE tenant_id='{}' AND id='{party}'",
        a.tenant
    );
    assert_eq!(attempt(&mut tx, &update).await.as_deref(), Some("42501"));
    // Concede, retira e concede de novo: as três ocorrências ficam no histórico.
    tx.party_capability_grant(
        a.tenant,
        other,
        "bank_view",
        "Conferência de pagamentos",
        a.owner,
    )
    .await
    .unwrap();
    tx.party_capability_revoke(a.tenant, other, "bank_view", "Saiu do financeiro", a.owner)
        .await
        .unwrap();
    tx.party_capability_grant(
        a.tenant,
        other,
        "bank_view",
        "Voltou ao financeiro",
        a.owner,
    )
    .await
    .unwrap();
    let revoke_forged = format!(
        "UPDATE canteiro.organization_capabilities SET revoked_at=clock_timestamp(),revoked_by='{other}',version=version+1 WHERE tenant_id='{}' AND user_id='{other}'",
        a.tenant
    );
    assert_eq!(
        attempt(&mut tx, &revoke_forged).await.as_deref(),
        Some("42501")
    );
    // Revisão da correção (M-c): o histórico só é gravado pelo gatilho. Inserção direta,
    // com outro autor ou ocupando antes a próxima versão, é recusada pelo banco.
    for author in [other, a.owner] {
        let forged_history = format!(
            "INSERT INTO canteiro.organization_capability_history(tenant_id,user_id,capability,version,event,reason,actor_id) VALUES('{}','{other}','bank_view',4,'granted','Concessão forjada','{author}')",
            a.tenant
        );
        assert_eq!(
            attempt(&mut tx, &forged_history).await.as_deref(),
            Some("42501"),
            "{forged_history}"
        );
    }
    tx.commit().await.unwrap();
    let history: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT version,event,reason FROM canteiro.organization_capability_history WHERE tenant_id=$1 AND user_id=$2 ORDER BY version",
    )
    .bind(a.tenant)
    .bind(other)
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        history,
        vec![
            (1, "granted".into(), "Conferência de pagamentos".into()),
            (2, "revoked".into(), "Saiu do financeiro".into()),
            (3, "granted".into(), "Voltou ao financeiro".into()),
        ]
    );
    let mut tx = scoped(&store, a.tenant, a.owner).await;
    let rewrite = format!(
        "UPDATE canteiro.organization_capability_history SET reason='Apagado' WHERE tenant_id='{}'",
        a.tenant
    );
    assert_eq!(attempt(&mut tx, &rewrite).await.as_deref(), Some("42501"));
    drop(tx);
    database.close().await;
    fixture.cleanup().await;
}

/// Revisão da correção da issue 11 (I-a): concessões gravadas antes da 0011 entram no
/// histórico. A 0011 lia a tabela sob segurança forçada e não copiava nada; a 0013 copia
/// sem duplicar a versão que o gatilho da 0011 já registrou.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn capabilities_granted_before_the_history_are_copied_once() {
    use sqlx::migrate::Migrator;
    use std::borrow::Cow;
    let fixture = Fixture::new().await;
    let partial = |count: usize| Migrator {
        migrations: Cow::Owned(MIGRATOR.migrations[..count].to_vec()),
        ignore_missing: MIGRATOR.ignore_missing,
        locking: MIGRATOR.locking,
        no_tx: MIGRATOR.no_tx,
        table_name: MIGRATOR.table_name.clone(),
        create_schemas: MIGRATOR.create_schemas.clone(),
    };
    let mut connection = PgConnection::connect_with(&fixture.migrator.options())
        .await
        .unwrap();
    sqlx::raw_sql("SET search_path = public")
        .execute(&mut connection)
        .await
        .unwrap();
    initialize_environment(&mut connection, DatabaseEnvironment::Test)
        .await
        .unwrap();
    // Base na versão 0010, com concessões já gravadas (uma vigente e uma retirada).
    partial(10).run(&mut connection).await.unwrap();
    let a = company(&fixture, "Anterior").await;
    let other = person(&fixture, "anterior").await;
    sqlx::query(
        "INSERT INTO canteiro.organization_members(tenant_id,user_id,role) VALUES($1,$2,'member')",
    )
    .bind(a.tenant)
    .bind(other)
    .execute(&fixture.admin)
    .await
    .unwrap();
    sqlx::query("INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES($1,$2,'bank_view','Concessão antiga',$3),($1,$2,'parties_view','Consulta antiga',$3)")
        .bind(a.tenant).bind(other).bind(a.owner).execute(&fixture.admin).await.unwrap();
    sqlx::query("UPDATE canteiro.organization_capabilities SET revoked_at=clock_timestamp(),revoked_by=$3,reason='Retirada antiga',version=2 WHERE tenant_id=$1 AND user_id=$2 AND capability='parties_view'")
        .bind(a.tenant).bind(other).bind(a.owner).execute(&fixture.admin).await.unwrap();
    // 0011 e 0012: a nova concessão já entra pelo gatilho.
    partial(12).run(&mut connection).await.unwrap();
    sqlx::query("INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES($1,$2,'bank_manage','Concessão nova',$3)")
        .bind(a.tenant).bind(other).bind(a.owner).execute(&fixture.admin).await.unwrap();
    connection.close().await.unwrap();
    // Migração completa, como em produção.
    migrate(
        &fixture.migrator,
        &fixture.runtime,
        DatabaseEnvironment::Test,
    )
    .await
    .unwrap();
    let history: Vec<(String, i64, String, String)> = sqlx::query_as(
        "SELECT capability,version,event,reason FROM canteiro.organization_capability_history WHERE tenant_id=$1 AND user_id=$2 ORDER BY capability,version",
    )
    .bind(a.tenant)
    .bind(other)
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(
        history,
        vec![
            (
                "bank_manage".into(),
                1,
                "granted".into(),
                "Concessão nova".into()
            ),
            (
                "bank_view".into(),
                1,
                "granted".into(),
                "Concessão antiga".into()
            ),
            (
                "parties_view".into(),
                2,
                "revoked".into(),
                "Retirada antiga".into()
            ),
        ]
    );
    let forced: bool = sqlx::query_scalar(
        "SELECT bool_and(relrowsecurity AND relforcerowsecurity) FROM pg_class WHERE oid IN ('canteiro.organization_capabilities'::regclass,'canteiro.organization_capability_history'::regclass)",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(forced, "a segurança por linha volta a ser forçada");
    // O usuário de execução conecta: a verificação ao conectar aceita o novo estado.
    let database = fixture.database(limits()).await;
    database.close().await;
    fixture.cleanup().await;
}
