//! Conferência e aprovação com o papel SQL de execução (issue 21; migração 0038): o ato
//! é registrado em nome de quem age, com vínculo vigente, na versão atual; a situação da
//! revisão só muda junto com o ato e sem mudar mais nada; quem alterou a revisão, quem a
//! finalizou e quem está ligado a eles por delegação não aprovam quando a regra exige
//! segregação; alçada, quantidade de aprovações e resumo da fotografia conferidos; atos e
//! lista de quem alterou não mudam; desaprovação só sem contrato.
use super::*;

/// Executa num ponto de salvamento e devolve "código: mensagem" da recusa.
async fn refusal(tx: &mut AuthTransaction, sql: &str) -> Option<String> {
    sqlx::raw_sql("SAVEPOINT review_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas instruções.
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT review_attempt")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    result.err().map(|e| match e.as_database_error() {
        Some(d) => format!("{}: {}", d.code().unwrap_or_default(), d.message()),
        None => e.to_string(),
    })
}

async fn commit_refusal(tx: AuthTransaction) -> Option<String> {
    tx.tx
        .commit()
        .await
        .err()
        .map(|e| match e.as_database_error() {
            Some(d) => format!("{}: {}", d.code().unwrap_or_default(), d.message()),
            None => e.to_string(),
        })
}

fn code(found: Option<String>) -> Option<String> {
    found.map(|m| m.split(':').next().unwrap_or_default().to_owned())
}

/// Vínculo com valor e, opcionalmente, delegado de outro vínculo.
#[allow(clippy::too_many_arguments)]
fn grant_with(
    t: Uuid,
    id: Uuid,
    scope: Uuid,
    user: Uuid,
    actions: &str,
    amount: &str,
    source: Option<Uuid>,
    by: Uuid,
) -> String {
    let (source, until, reason) = match source {
        Some(s) => (
            format!("'{s}'"),
            "clock_timestamp()+interval '30 days'",
            "'Delegação fictícia'",
        ),
        None => ("NULL".to_owned(), "NULL", "''"),
    };
    format!(
        "INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,valid_until,source_grant_id,reason,created_by) VALUES('{t}','{id}','{scope}','{user}','approver',ARRAY[{actions}],{amount},clock_timestamp()-interval '1 hour',{until},{source},{reason},'{by}')"
    )
}

struct Ready {
    revision: Uuid,
    reviewer: Uuid,
    approver: Uuid,
    approver_grant: Uuid,
    second: Uuid,
    second_grant: Uuid,
    low: Uuid,
    low_grant: Uuid,
    editor_grant: Uuid,
    item: Uuid,
    professional: Uuid,
}

/// Revisão completa: responsável ativo, um grupo com um serviço de R$ 20,00, cronograma de
/// 30 dias com 100% no período; o orçamentista grava uma vez com a reserva (fica entre
/// os que alteraram). Conferente, dois aprovadores com alçada de R$ 1.000,00 e um com
/// R$ 10,00. Regra: a partir de R$ 15,00, duas aprovações, com segregação.
async fn ready(fixture: &Fixture, store: &AuthStore, p: &Plant) -> Ready {
    let t = p.tenant;
    let (_, revision) = created(fixture, store, p).await;
    let reviewer = member(fixture, t, "conferente").await;
    let approver = member(fixture, t, "aprovador").await;
    let second = member(fixture, t, "aprovador-dois").await;
    let low = member(fixture, t, "aprovador-baixo").await;
    let (approver_grant, second_grant, low_grant, editor_grant) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let (professional, group, item, period) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let o = p.owner;
    let b = p.budget;
    for sql in [
        grant_with(t, Uuid::new_v4(), b, reviewer, "'view','review_budget'", "0", None, o),
        grant_with(t, approver_grant, b, approver, "'view','approve_budget'", "1000", None, o),
        grant_with(t, second_grant, b, second, "'view','approve_budget'", "1000", None, o),
        grant_with(t, low_grant, b, low, "'view','approve_budget'", "10", None, o),
        // O orçamentista também tem Aprovar orçamento: a segregação o impede.
        grant_with(t, editor_grant, b, p.editor, "'view','approve_budget'", "1000", None, o),
        format!("INSERT INTO canteiro.access_policies(tenant_id,scope_id,action,threshold,approvals_above_threshold,segregate_proposer) VALUES('{t}','{b}','approve_budget',15,2,true)"),
        format!("INSERT INTO canteiro.professionals(tenant_id,id,name,search_key,council,registration,registration_uf,profession,created_by,updated_by) VALUES('{t}','{professional}','Profissional Fictício','profissional ficticio','crea','123456','SC','Engenheiro civil','{o}','{o}')"),
        format!("BEGIN; SET LOCAL session_replication_role = replica;
            UPDATE canteiro.budgets SET technical_professional_id='{professional}' WHERE tenant_id='{t}' AND id='{b}';
            INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,service_group_id,title,created_by) VALUES('{t}','{group}','{revision}','group',NULL,1,'{}','Grupo fictício','{o}');
            INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,created_by) VALUES('{t}','{item}','{revision}','{group}',1,'SRV-1','Serviço fictício','m²',2,10,20.00,'manual','{o}');
            INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,updated_by) VALUES('{t}','{revision}','2026-03-02',30,'{o}');
            INSERT INTO canteiro.budget_schedule_periods(tenant_id,id,revision_id,position,start_date,end_date,days,residual) VALUES('{t}','{period}','{revision}',1,'2026-03-02','2026-04-01',30,false);
            INSERT INTO canteiro.budget_schedule_cells(tenant_id,revision_id,group_id,period_id,percent) VALUES('{t}','{revision}','{group}','{period}',100);
            COMMIT", p.group),
    ] {
        admin_sql(fixture, &sql).await;
    }
    // Gravação real do orçamentista, com a reserva.
    let s = session(fixture, p.editor).await;
    let mut tx = scoped(store, t, p.editor).await;
    run(&mut tx, &lease_sql(p, revision, p.editor, s)).await;
    run(&mut tx, &advance_sql(p, revision, p.editor)).await;
    tx.commit().await.unwrap();
    admin_sql(fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; DELETE FROM canteiro.edit_allocations WHERE tenant_id='{t}' AND entity_id='{revision}'; COMMIT")).await;
    Ready {
        revision,
        reviewer,
        approver,
        approver_grant,
        second,
        second_grant,
        low,
        low_grant,
        editor_grant,
        item,
        professional,
    }
}

/// Fotografia mínima que o banco confere (revisão, versão, total, serviços, responsável,
/// cronograma, regra e aprovações exigidas), com o SHA-256 do texto; `change` troca um
/// trecho ("de|para").
async fn snapshot_for(
    fixture: &Fixture,
    p: &Plant,
    r: &Ready,
    version: i64,
    policy: i64,
    required: i32,
    change: &str,
) -> (String, String) {
    let base = format!(
        r#"{{"aprovacao":{{"aprovacoes_exigidas":"{required}"}},"conteudo":{{"cronograma":{{"inicio":"2026-03-02","prazo_dias":"30"}},"regra":{{"versao":"{policy}"}},"responsavel":{{"id":"{}"}},"revisao":{{"orcamento":"{}","revisao_id":"{}","versao_revisao":"{version}"}},"servicos":{{"servicos":[{{"codigo":"SRV-1"}}],"total":"20.00"}}}},"resumo_conferencia":"{HASH}"}}"#,
        r.professional, p.budget, r.revision
    );
    // `change` troca um trecho do texto: "de|para".
    let text = match change.split_once('|') {
        Some((from, to)) => {
            assert!(base.contains(from), "{from}");
            base.replace(from, to)
        }
        None => base,
    };
    let sha: String = sqlx::query_scalar("SELECT encode(sha256(convert_to($1,'UTF8')),'hex')")
        .bind(&text)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
    (text, sha)
}

const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn act_sql(p: &Plant, r: &Ready, action: &str, version: i64, actor: Uuid, extra: &str) -> String {
    let (cols, vals) = match action {
        "finalize" => ("review_hash,sections".to_owned(), format!("'{HASH}','[]'")),
        "return" => (
            "reason".to_owned(),
            "'Motivo fictício para ajustar a planilha'".to_owned(),
        ),
        _ => (String::new(), String::new()),
    };
    let (cols, vals) = if extra.is_empty() {
        (cols, vals)
    } else {
        let (c, v) = extra.split_once('|').unwrap();
        if cols.is_empty() {
            (c.to_owned(), v.to_owned())
        } else {
            (format!("{cols},{c}"), format!("{vals},{v}"))
        }
    };
    format!(
        "INSERT INTO canteiro.budget_review_acts(tenant_id,id,budget_id,revision_id,action,revision_version,actor_id,{cols}) VALUES('{}','{}','{}','{}','{action}',{version},'{actor}',{vals})",
        p.tenant,
        Uuid::new_v4(),
        p.budget,
        r.revision
    )
}

fn sign_extra(grant: Uuid, total: &str, required: i32, policy: i64) -> String {
    format!(
        "review_hash,sections,grant_id,grant_version,total,required_approvals,policy_version|'{HASH}','[]','{grant}',1,{total},{required},{policy}"
    )
}

fn transition_sql(p: &Plant, r: &Ready, state: &str, version: i64, actor: Uuid) -> String {
    format!(
        "UPDATE canteiro.budget_revisions SET state='{state}',version=version+1,updated_by='{actor}' WHERE tenant_id='{}' AND id='{}' AND version={version}",
        p.tenant, r.revision
    )
}

async fn version_of(fixture: &Fixture, r: &Ready) -> (String, i64) {
    sqlx::query_as("SELECT state,version FROM canteiro.budget_revisions WHERE id=$1")
        .bind(r.revision)
        .fetch_one(&fixture.admin)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn review_acts_hold_authorship_state_segregation_and_quorum_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Conferencia A").await;
    let r = ready(&fixture, &store, &p).await;
    let t = p.tenant;
    let (_, v) = version_of(&fixture, &r).await;
    assert_eq!(v, 2);
    // Quem alterou: o administrador que criou a revisão e o orçamentista que gravou.
    let editors: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM canteiro.budget_revision_editors WHERE revision_id=$1 ORDER BY recorded_at")
        .bind(r.revision).fetch_all(&fixture.admin).await.unwrap();
    assert!(
        editors.contains(&p.owner) && editors.contains(&p.editor),
        "{editors:?}"
    );

    // Situação não muda sem o ato, nem com o ato de outra pessoa, nem levando conteúdo.
    let mut tx = scoped(&store, t, r.reviewer).await;
    assert_eq!(
        code(refusal(&mut tx, &transition_sql(&p, &r, "finalized", v, r.reviewer)).await)
            .as_deref(),
        Some("42501"),
        "situação sem ato"
    );
    drop(tx);
    // Sem pessoa na transação não há ato.
    let mut tx = store.begin().await.unwrap();
    tx.org_set_tenant(t).await.unwrap();
    assert_eq!(
        code(refusal(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, "")).await).as_deref(),
        Some("42501"),
        "ato sem pessoa na transação"
    );
    drop(tx);
    let mut tx = scoped(&store, t, r.reviewer).await;
    assert_eq!(
        code(refusal(&mut tx, &act_sql(&p, &r, "finalize", v, p.editor, "")).await).as_deref(),
        Some("42501"),
        "ato em nome de outra pessoa"
    );
    drop(tx);
    // Finalizar: só com Conferir orçamento, na versão atual, sem pendência.
    for (who, version, expected, why) in [
        (p.editor, v, "42501", "orçamentista sem Conferir"),
        (r.approver, v, "42501", "aprovador sem Conferir"),
        (r.reviewer, v - 1, "23514", "versão antiga"),
    ] {
        let mut tx = scoped(&store, t, who).await;
        assert_eq!(
            code(refusal(&mut tx, &act_sql(&p, &r, "finalize", version, who, "")).await).as_deref(),
            Some(expected),
            "{why}"
        );
        drop(tx);
    }
    // Pendência: quantidade zero (gravada fora das regras só para o ensaio).
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_items SET quantity=0,line_total=0 WHERE id='{}'; COMMIT", r.item)).await;
    let mut tx = scoped(&store, t, r.reviewer).await;
    assert_eq!(
        refusal(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, ""))
            .await
            .as_deref(),
        Some("23514: A conferência tem pendências que impedem finalizar."),
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_items SET quantity=2,line_total=20.00 WHERE id='{}'; COMMIT", r.item)).await;
    // Responsável inativo também impede.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.professionals SET status='inactive',status_reason='Inativo no ensaio' WHERE tenant_id='{t}'; COMMIT")).await;
    let mut tx = scoped(&store, t, r.reviewer).await;
    assert_eq!(
        code(refusal(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, "")).await).as_deref(),
        Some("23514"),
        "responsável inativo"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.professionals SET status='active',status_reason=NULL WHERE tenant_id='{t}'; COMMIT")).await;
    // O ato sem a mudança de situação não fecha a transação.
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, "")).await;
    assert!(
        commit_refusal(tx)
            .await
            .unwrap_or_default()
            .contains("O ato muda a situação"),
        "ato sem transição"
    );
    // A mudança de situação não leva conteúdo junto (versão saltando, horário trocado).
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, "")).await;
    assert_eq!(
        code(refusal(&mut tx, &format!("UPDATE canteiro.budget_revisions SET state='finalized',version=version+2,updated_by='{}' WHERE id='{}'", r.reviewer, r.revision)).await).as_deref(),
        Some("42501"),
        "versão saltando"
    );
    assert_eq!(
        code(refusal(&mut tx, &format!("UPDATE canteiro.budget_revisions SET state='finalized',version=version+1,updated_by='{}',updated_at=clock_timestamp() WHERE id='{}'", r.reviewer, r.revision)).await).as_deref(),
        Some("42501"),
        "horário da planilha trocado"
    );
    assert_eq!(
        code(refusal(&mut tx, &format!("UPDATE canteiro.budget_revisions SET state='approved',version=version+1,updated_by='{}' WHERE id='{}'", r.reviewer, r.revision)).await).as_deref(),
        Some("42501"),
        "salto para aprovada"
    );
    run(&mut tx, &transition_sql(&p, &r, "finalized", v, r.reviewer)).await;
    tx.commit().await.unwrap();
    let (state, v) = version_of(&fixture, &r).await;
    assert_eq!((state.as_str(), v), ("finalized", 3));
    // Finalizada não aceita planilha nem segundo ato de transição na mesma versão.
    let s = session(&fixture, p.editor).await;
    let mut tx = scoped(&store, t, p.editor).await;
    assert!(
        refusal(&mut tx, &lease_sql(&p, r.revision, p.editor, s))
            .await
            .is_some(),
        "reserva da finalizada"
    );
    drop(tx);

    // Assinar e aprovar. Regra: total 20,00 >= 15,00 exige duas aprovações.
    let policy: i64 =
        sqlx::query_scalar("SELECT version FROM canteiro.access_policies WHERE scope_id=$1")
            .bind(p.budget)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    // Delegação do orçamentista a outra pessoa: quem recebe fica impedido.
    let delegate = member(&fixture, t, "delegado").await;
    let delegate_grant = Uuid::new_v4();
    admin_sql(
        &fixture,
        &grant_with(
            t,
            delegate_grant,
            p.budget,
            delegate,
            "'view','approve_budget'",
            "1000",
            Some(r.editor_grant),
            p.editor,
        ),
    )
    .await;
    for (who, grant, total, required, expected, why) in [
        (
            p.editor,
            r.editor_grant,
            "20.00",
            2,
            "42501",
            "quem alterou a revisão",
        ),
        (
            p.owner,
            Uuid::new_v4(),
            "20.00",
            2,
            "42501",
            "administrador sem vínculo de aprovação (criou a revisão)",
        ),
        (
            delegate,
            delegate_grant,
            "20.00",
            2,
            "42501",
            "delegação de quem alterou",
        ),
        (
            r.reviewer,
            r.approver_grant,
            "20.00",
            2,
            "42501",
            "vínculo de outra pessoa",
        ),
        (
            r.low,
            r.low_grant,
            "20.00",
            2,
            "42501",
            "alçada abaixo do total",
        ),
        (
            r.approver,
            r.approver_grant,
            "19.00",
            2,
            "23514",
            "total diferente",
        ),
        (
            r.approver,
            r.approver_grant,
            "20.00",
            1,
            "23514",
            "aprovações exigidas diferentes",
        ),
    ] {
        let mut tx = scoped(&store, t, who).await;
        let found = refusal(
            &mut tx,
            &act_sql(
                &p,
                &r,
                "sign",
                v,
                who,
                &sign_extra(grant, total, required, policy),
            ),
        )
        .await;
        assert!(
            code(found.clone()).as_deref() == Some(expected)
                || (expected == "42501" && code(found.clone()).as_deref() == Some("23503")),
            "{why}: {found:?}"
        );
        drop(tx);
    }
    let mut tx = scoped(&store, t, r.approver).await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &act_sql(
                    &p,
                    &r,
                    "sign",
                    v,
                    r.approver,
                    &sign_extra(r.approver_grant, "20.00", 2, policy + 1)
                )
            )
            .await
        )
        .as_deref(),
        Some("23514"),
        "versão da regra diferente"
    );
    // Primeira assinatura vale; aprovar com uma só é recusado.
    run(
        &mut tx,
        &act_sql(
            &p,
            &r,
            "sign",
            v,
            r.approver,
            &sign_extra(r.approver_grant, "20.00", 2, policy),
        ),
    )
    .await;
    let (snapshot, sha) = snapshot_for(&fixture, &p, &r, v, policy, 2, "").await;
    let approve_extra = |grant: Uuid, digest: &str| {
        format!(
            "review_hash,sections,grant_id,grant_version,total,required_approvals,policy_version,snapshot,snapshot_sha256|'{HASH}','[]','{grant}',1,20.00,2,{policy},'{snapshot}','{digest}'"
        )
    };
    assert_eq!(
        refusal(
            &mut tx,
            &act_sql(
                &p,
                &r,
                "approve",
                v,
                r.approver,
                &approve_extra(r.approver_grant, &sha)
            )
        )
        .await
        .as_deref(),
        Some("23514: Faltam aprovações independentes para esta revisão."),
    );
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &act_sql(
                    &p,
                    &r,
                    "sign",
                    v,
                    r.approver,
                    &sign_extra(r.approver_grant, "20.00", 2, policy)
                )
            )
            .await
        )
        .as_deref(),
        Some("23505"),
        "assinatura repetida"
    );
    tx.commit().await.unwrap();
    // Segunda pessoa completa; o resumo precisa ser o da fotografia.
    let mut tx = scoped(&store, t, r.second).await;
    run(
        &mut tx,
        &act_sql(
            &p,
            &r,
            "sign",
            v,
            r.second,
            &sign_extra(r.second_grant, "20.00", 2, policy),
        ),
    )
    .await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &act_sql(
                    &p,
                    &r,
                    "approve",
                    v,
                    r.second,
                    &approve_extra(r.second_grant, HASH)
                )
            )
            .await
        )
        .as_deref(),
        Some("23514"),
        "resumo que não é o da fotografia"
    );
    run(
        &mut tx,
        &act_sql(
            &p,
            &r,
            "approve",
            v,
            r.second,
            &approve_extra(r.second_grant, &sha),
        ),
    )
    .await;
    run(&mut tx, &transition_sql(&p, &r, "approved", v, r.second)).await;
    tx.commit().await.unwrap();
    let (state, v) = version_of(&fixture, &r).await;
    assert_eq!((state.as_str(), v), ("approved", 4));

    // Atos e lista de quem alterou não mudam.
    let mut tx = scoped(&store, t, r.second).await;
    for sql in [
        format!(
            "UPDATE canteiro.budget_review_acts SET reason='Outro motivo fictício' WHERE revision_id='{}'",
            r.revision
        ),
        format!(
            "DELETE FROM canteiro.budget_review_acts WHERE revision_id='{}'",
            r.revision
        ),
        format!(
            "DELETE FROM canteiro.budget_revision_editors WHERE revision_id='{}'",
            r.revision
        ),
        format!(
            "INSERT INTO canteiro.budget_revision_editors(tenant_id,revision_id,user_id,first_version) VALUES('{t}','{}','{}',9)",
            r.revision, r.second
        ),
    ] {
        assert_eq!(
            code(refusal(&mut tx, &sql).await).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    drop(tx);
    // Segunda camada: mesmo quem passa pelas permissões de tabela não altera nem apaga um ato.
    for sql in [
        format!(
            "UPDATE canteiro.budget_review_acts SET reason='Outro motivo fictício' WHERE revision_id='{}'",
            r.revision
        ),
        format!(
            "DELETE FROM canteiro.budget_review_acts WHERE revision_id='{}'",
            r.revision
        ),
    ] {
        let err = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&fixture.admin)
            .await
            .expect_err(&sql);
        assert!(err.to_string().contains("são definitivos"), "{sql}: {err}");
    }

    // Desaprovar: com motivo, Aprovar orçamento e a aprovação vigente; vinculada não.
    let approval: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.budget_review_acts WHERE revision_id=$1 AND action='approve'",
    )
    .bind(r.revision)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    let unapprove = |actor: Uuid, grant: Uuid, approval: Uuid| {
        act_sql(
            &p,
            &r,
            "unapprove",
            v,
            actor,
            &format!(
                "reason,grant_id,grant_version,approval_id|'Motivo fictício da desaprovação','{grant}',1,'{approval}'"
            ),
        )
    };
    let mut tx = scoped(&store, t, r.reviewer).await;
    assert_eq!(
        code(refusal(&mut tx, &unapprove(r.reviewer, r.approver_grant, approval)).await).as_deref(),
        Some("42501"),
        "sem Aprovar orçamento"
    );
    drop(tx);
    let mut tx = scoped(&store, t, r.approver).await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &unapprove(r.approver, r.approver_grant, Uuid::new_v4())
            )
            .await
        )
        .as_deref(),
        Some("23514"),
        "aprovação inexistente"
    );
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &act_sql(
                    &p,
                    &r,
                    "unapprove",
                    v,
                    r.approver,
                    &format!(
                        "grant_id,grant_version,approval_id|'{}',1,'{approval}'",
                        r.approver_grant
                    )
                )
            )
            .await
        )
        .as_deref(),
        Some("23514"),
        "sem motivo"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET contract_linked=true WHERE id='{}'; COMMIT", r.revision)).await;
    let mut tx = scoped(&store, t, r.approver).await;
    assert_eq!(
        refusal(&mut tx, &unapprove(r.approver, r.approver_grant, approval))
            .await
            .as_deref(),
        Some("23514: A revisão vinculada a contrato não é desaprovada."),
    );
    assert_eq!(
        code(refusal(&mut tx, &transition_sql(&p, &r, "in_review", v, r.approver)).await)
            .as_deref(),
        Some("42501"),
        "vinculada não volta"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET contract_linked=false WHERE id='{}'; COMMIT", r.revision)).await;
    // A aprovação exigiu duas pessoas: uma confirmação sozinha não desaprova.
    let confirm = |actor: Uuid, grant: Uuid| {
        act_sql(
            &p,
            &r,
            "unapprove_sign",
            v,
            actor,
            &format!(
                "reason,grant_id,grant_version,approval_id|'Motivo fictício da desaprovação','{grant}',1,'{approval}'"
            ),
        )
    };
    let mut tx = scoped(&store, t, r.approver).await;
    run(&mut tx, &confirm(r.approver, r.approver_grant)).await;
    assert_eq!(
        refusal(&mut tx, &unapprove(r.approver, r.approver_grant, approval))
            .await
            .as_deref(),
        Some("23514: Faltam confirmações independentes para desaprovar esta revisão."),
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, r.second).await;
    run(&mut tx, &confirm(r.second, r.second_grant)).await;
    run(&mut tx, &unapprove(r.second, r.second_grant, approval)).await;
    run(&mut tx, &transition_sql(&p, &r, "in_review", v, r.second)).await;
    tx.commit().await.unwrap();
    let (state, v) = version_of(&fixture, &r).await;
    assert_eq!((state.as_str(), v), ("in_review", 5));
    // A mudança de situação não entra na lista de quem alterou.
    let editors: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.budget_revision_editors WHERE revision_id=$1 AND user_id IN ($2,$3,$4)")
        .bind(r.revision).bind(r.reviewer).bind(r.approver).bind(r.second).fetch_one(&fixture.admin).await.unwrap();
    assert_eq!(editors, 0);

    // Devolver: finalizada, com Conferir ou Aprovar e motivo.
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, "")).await;
    run(&mut tx, &transition_sql(&p, &r, "finalized", v, r.reviewer)).await;
    tx.commit().await.unwrap();
    let v = v + 1;
    let mut tx = scoped(&store, t, p.viewer).await;
    assert_eq!(
        code(refusal(&mut tx, &act_sql(&p, &r, "return", v, p.viewer, "")).await).as_deref(),
        Some("42501"),
        "só consulta não devolve"
    );
    drop(tx);
    let mut tx = scoped(&store, t, r.approver).await;
    run(&mut tx, &act_sql(&p, &r, "return", v, r.approver, "")).await;
    run(&mut tx, &transition_sql(&p, &r, "in_review", v, r.approver)).await;
    tx.commit().await.unwrap();
    assert_eq!(
        version_of(&fixture, &r).await,
        ("in_review".to_owned(), v + 1)
    );
    fixture.cleanup().await;
}

/// A aprovação trava a referência: mudar a regra, revogar vínculo ou trocar gestor espera
/// a aprovação terminar, e a aprovação vê o que já estava gravado.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn approval_lock_makes_policy_grant_and_manager_changes_wait() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Conferencia B").await;
    let r = ready(&fixture, &store, &p).await;
    let t = p.tenant;
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", 2, r.reviewer, "")).await;
    run(&mut tx, &transition_sql(&p, &r, "finalized", 2, r.reviewer)).await;
    tx.commit().await.unwrap();
    // A trava da aprovação é tomada como a aplicação a toma.
    let mut approving = scoped(&store, t, r.approver).await;
    approving.budget_review_lock(t, p.budget).await.unwrap();
    for sql in [
        format!(
            "UPDATE canteiro.access_policies SET approvals_above_threshold=1,version=version+1 WHERE tenant_id='{t}' AND scope_id='{}'",
            p.budget
        ),
        format!(
            "UPDATE canteiro.access_grants SET revoked_at=clock_timestamp(),version=version+1 WHERE tenant_id='{t}' AND id='{}'",
            r.second_grant
        ),
        format!(
            "UPDATE canteiro.budget_managers SET inactivated_by='{}',inactivated_at=clock_timestamp(),reason='Saída fictícia' WHERE tenant_id='{t}' AND budget_id='{}'",
            p.owner, p.budget
        ),
        format!(
            "UPDATE canteiro.professionals SET status='inactive',status_reason='Inativo no ensaio',version=version+1 WHERE tenant_id='{t}'"
        ),
    ] {
        let admin = fixture.admin.clone();
        let other = tokio::spawn(async move {
            let started = std::time::Instant::now();
            let mut tx = admin.begin().await.unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(
                "SET LOCAL lock_timeout = '400ms'".to_owned(),
            ))
            .execute(&mut *tx)
            .await
            .unwrap();
            let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
                .execute(&mut *tx)
                .await;
            (result.err().map(|e| sql_state(&e)), started.elapsed(), sql)
        });
        let (state, waited, sql) = other.await.unwrap();
        assert_eq!(state.as_deref(), Some("55P03"), "{sql} esperou a trava");
        assert!(
            waited >= std::time::Duration::from_millis(350),
            "{sql}: {waited:?}"
        );
    }
    drop(approving);
    fixture.cleanup().await;
}

/// Duas pessoas aprovam a mesma versão ao mesmo tempo: uma aprova, a outra é recusada
/// pela versão, sem segunda aprovação nem segunda transição.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn two_approvers_racing_on_the_same_version_approve_once() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Conferencia C").await;
    let r = ready(&fixture, &store, &p).await;
    let t = p.tenant;
    admin_sql(&fixture, &format!("UPDATE canteiro.access_policies SET threshold=100,version=version+1 WHERE tenant_id='{t}' AND scope_id='{}'", p.budget)).await;
    let policy: i64 =
        sqlx::query_scalar("SELECT version FROM canteiro.access_policies WHERE scope_id=$1")
            .bind(p.budget)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", 2, r.reviewer, "")).await;
    run(&mut tx, &transition_sql(&p, &r, "finalized", 2, r.reviewer)).await;
    tx.commit().await.unwrap();
    let (snapshot, sha) = snapshot_for(&fixture, &p, &r, 3, policy, 1, "").await;
    let mut tasks = vec![];
    for (who, grant) in [(r.approver, r.approver_grant), (r.second, r.second_grant)] {
        let sqls = vec![
            act_sql(
                &p,
                &r,
                "sign",
                3,
                who,
                &sign_extra(grant, "20.00", 1, policy),
            ),
            act_sql(
                &p,
                &r,
                "approve",
                3,
                who,
                &format!(
                    "review_hash,sections,grant_id,grant_version,total,required_approvals,policy_version,snapshot,snapshot_sha256|'{HASH}','[]','{grant}',1,20.00,1,{policy},'{snapshot}','{sha}'"
                ),
            ),
            transition_sql(&p, &r, "approved", 3, who),
        ];
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            let mut tx = scoped(&store, t, who).await;
            for sql in sqls {
                if let Err(e) = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                    .execute(&mut *tx.tx)
                    .await
                {
                    return Err(sql_state(&e));
                }
            }
            tx.commit().await.map_err(|_| "commit".to_owned())
        }));
    }
    let mut results = vec![];
    for task in tasks {
        results.push(task.await.unwrap());
    }
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert!(
        results
            .iter()
            .any(|r| r.as_ref().err().map(String::as_str) == Some("23514")),
        "{results:?}"
    );
    let approvals: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.budget_review_acts WHERE revision_id=$1 AND action='approve'")
        .bind(r.revision).fetch_one(&fixture.admin).await.unwrap();
    assert_eq!(approvals, 1);
    assert_eq!(version_of(&fixture, &r).await, ("approved".to_owned(), 4));
    fixture.cleanup().await;
}

/// Sem regra de aprovação na referência do orçamento, ninguém assina nem aprova.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn approval_without_policy_is_refused() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Conferencia D").await;
    let r = ready(&fixture, &store, &p).await;
    let t = p.tenant;
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; DELETE FROM canteiro.access_policies WHERE tenant_id='{t}' AND scope_id='{}'; COMMIT", p.budget)).await;
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", 2, r.reviewer, "")).await;
    run(&mut tx, &transition_sql(&p, &r, "finalized", 2, r.reviewer)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, r.approver).await;
    assert_eq!(
        refusal(
            &mut tx,
            &act_sql(
                &p,
                &r,
                "sign",
                3,
                r.approver,
                &sign_extra(r.approver_grant, "20.00", 1, 1)
            )
        )
        .await
        .as_deref(),
        Some("23514: A aprovação segue a regra de aprovação vigente do orçamento."),
    );
    drop(tx);
    fixture.cleanup().await;
}

/// Revisão 021 no banco, com o papel de execução: quem só altera o cabeçalho entra entre
/// quem alterou (I1); quem alterou não finaliza (I2); conferente que também aprova,
/// delegado de quem finalizou, membro inativo e titular com o próprio delegado não
/// completam a aprovação (M2); a fotografia é conferida contra a revisão (I3); desaprovar
/// exige alçada, segregação e o mesmo número de pessoas (B1) e só a revisão aprovada mais
/// recente, sem outra em preparação (M1).
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn segregation_snapshot_and_unapproval_hold_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Conferencia E").await;
    let r = ready(&fixture, &store, &p).await;
    let t = p.tenant;
    let b = p.budget;
    let o = p.owner;
    // I1: o segundo aprovador passa a ser gestor e troca só o título do orçamento.
    admin_sql(
        &fixture,
        &grant_with(
            t,
            Uuid::new_v4(),
            b,
            r.second,
            "'view','edit_budget'",
            "0",
            None,
            o,
        ),
    )
    .await;
    let mut tx = scoped(&store, t, o).await;
    run(&mut tx, &format!("INSERT INTO canteiro.budget_managers(tenant_id,budget_id,user_id,added_by) VALUES('{t}','{b}','{}','{o}')", r.second)).await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, r.second).await;
    run(&mut tx, &format!("UPDATE canteiro.budgets SET title='Orçamento fictício renomeado',version=version+1,updated_by='{}' WHERE tenant_id='{t}' AND id='{b}'", r.second)).await;
    tx.commit().await.unwrap();
    let noted: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.budget_scope_editors WHERE budget_id=$1 AND user_id=$2 AND section='header'")
        .bind(b).bind(r.second).fetch_one(&fixture.admin).await.unwrap();
    assert_eq!(noted, 1, "cabeçalho registrado");
    // Revisão 021-fix, m5: quem não lê o orçamento não lê quem alterou o cabeçalho.
    let outsider = member(&fixture, t, "sem-vinculo-orcamento").await;
    for (who, expected) in [(outsider, 0), (r.second, 1)] {
        let mut tx = scoped(&store, t, who).await;
        let seen: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM canteiro.budget_scope_editors WHERE budget_id='{b}' AND section='header'"
        )))
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap();
        assert_eq!(seen, expected, "{who}");
    }
    // O papel de execução não grava nem apaga a lista.
    let mut tx = scoped(&store, t, r.second).await;
    for sql in [
        format!(
            "INSERT INTO canteiro.budget_scope_editors(tenant_id,budget_id,user_id,section) VALUES('{t}','{b}','{}','header')",
            r.low
        ),
        format!(
            "UPDATE canteiro.budget_scope_editors SET last_at=clock_timestamp() WHERE budget_id='{b}'"
        ),
        format!("DELETE FROM canteiro.budget_scope_editors WHERE budget_id='{b}'"),
        format!(
            "SELECT canteiro.note_budget_scope_editor('{t}','{b}','{}','header')",
            r.low
        ),
    ] {
        assert_eq!(
            code(refusal(&mut tx, &sql).await).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    drop(tx);
    // I2: o orçamentista recebe Conferir orçamento e não finaliza o que alterou.
    admin_sql(
        &fixture,
        &grant_with(
            t,
            Uuid::new_v4(),
            b,
            p.editor,
            "'view','review_budget'",
            "0",
            None,
            o,
        ),
    )
    .await;
    let (_, v) = version_of(&fixture, &r).await;
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        refusal(&mut tx, &act_sql(&p, &r, "finalize", v, p.editor, ""))
            .await
            .as_deref(),
        Some(
            "42501: Quem alterou a revisão, ou está ligado por delegação a essa pessoa, não finaliza a conferência."
        ),
    );
    drop(tx);
    // Sem regra de segregação, quem alterou finaliza (o ensaio volta a regra depois).
    admin_sql(&fixture, &format!("UPDATE canteiro.access_policies SET segregate_proposer=false,version=version+1 WHERE tenant_id='{t}' AND scope_id='{b}'")).await;
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        refusal(&mut tx, &act_sql(&p, &r, "finalize", v, p.editor, "")).await,
        None
    );
    drop(tx);
    admin_sql(&fixture, &format!("UPDATE canteiro.access_policies SET segregate_proposer=true,version=version+1 WHERE tenant_id='{t}' AND scope_id='{b}'")).await;
    // O conferente também tem Aprovar orçamento e finaliza.
    let reviewer_grant = Uuid::new_v4();
    admin_sql(
        &fixture,
        &grant_with(
            t,
            reviewer_grant,
            b,
            r.reviewer,
            "'view','approve_budget'",
            "1000",
            None,
            o,
        ),
    )
    .await;
    let mut tx = scoped(&store, t, r.reviewer).await;
    run(&mut tx, &act_sql(&p, &r, "finalize", v, r.reviewer, "")).await;
    run(&mut tx, &transition_sql(&p, &r, "finalized", v, r.reviewer)).await;
    tx.commit().await.unwrap();
    let v = v + 1;
    let policy: i64 =
        sqlx::query_scalar("SELECT version FROM canteiro.access_policies WHERE scope_id=$1")
            .bind(b)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    // Delegados do finalizador e do primeiro aprovador.
    let (fin_delegate, fin_delegate_grant) = (
        member(&fixture, t, "delegado-conferente").await,
        Uuid::new_v4(),
    );
    let (ap_delegate, ap_delegate_grant) = (
        member(&fixture, t, "delegado-aprovador").await,
        Uuid::new_v4(),
    );
    admin_sql(
        &fixture,
        &grant_with(
            t,
            fin_delegate_grant,
            b,
            fin_delegate,
            "'view','approve_budget'",
            "1000",
            Some(reviewer_grant),
            r.reviewer,
        ),
    )
    .await;
    admin_sql(
        &fixture,
        &grant_with(
            t,
            ap_delegate_grant,
            b,
            ap_delegate,
            "'view','approve_budget'",
            "1000",
            Some(r.approver_grant),
            r.approver,
        ),
    )
    .await;
    let sign = |who: Uuid, grant: Uuid| {
        act_sql(
            &p,
            &r,
            "sign",
            v,
            who,
            &sign_extra(grant, "20.00", 2, policy),
        )
    };
    for (who, grant, why) in [
        (
            r.reviewer,
            reviewer_grant,
            "quem finalizou, com Aprovar orçamento",
        ),
        (
            fin_delegate,
            fin_delegate_grant,
            "delegado de quem finalizou",
        ),
        (r.second, r.second_grant, "quem só alterou o cabeçalho"),
    ] {
        let mut tx = scoped(&store, t, who).await;
        assert_eq!(
            code(refusal(&mut tx, &sign(who, grant)).await).as_deref(),
            Some("42501"),
            "{why}"
        );
        drop(tx);
    }
    // Terceiro aprovador independente.
    let (third, third_grant) = (member(&fixture, t, "aprovador-tres").await, Uuid::new_v4());
    admin_sql(
        &fixture,
        &grant_with(
            t,
            third_grant,
            b,
            third,
            "'view','approve_budget'",
            "1000",
            None,
            o,
        ),
    )
    .await;
    let (snapshot, sha) = snapshot_for(&fixture, &p, &r, v, policy, 2, "").await;
    let approve = |who: Uuid, grant: Uuid, text: &str, digest: &str| {
        act_sql(
            &p,
            &r,
            "approve",
            v,
            who,
            &format!(
                "review_hash,sections,grant_id,grant_version,total,required_approvals,policy_version,snapshot,snapshot_sha256|'{HASH}','[]','{grant}',1,20.00,2,{policy},'{text}','{digest}'"
            ),
        )
    };
    let mut tx = scoped(&store, t, r.approver).await;
    run(&mut tx, &sign(r.approver, r.approver_grant)).await;
    tx.commit().await.unwrap();
    // Titular e o próprio delegado não completam a aprovação: o delegado assina pelo
    // mesmo titular, e a segunda assinatura do titular é recusada.
    let mut tx = scoped(&store, t, ap_delegate).await;
    assert_eq!(
        refusal(&mut tx, &sign(ap_delegate, ap_delegate_grant))
            .await
            .as_deref(),
        Some("23505: Esta aprovação já foi registrada para esta versão."),
        "titular e delegado"
    );
    drop(tx);
    // Assinatura de membro inativo não conta.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.organization_members SET active=false WHERE tenant_id='{t}' AND user_id='{}'; COMMIT", r.approver)).await;
    let mut tx = scoped(&store, t, third).await;
    run(&mut tx, &sign(third, third_grant)).await;
    assert_eq!(
        refusal(&mut tx, &approve(third, third_grant, &snapshot, &sha))
            .await
            .as_deref(),
        Some("23514: Faltam aprovações independentes para esta revisão."),
        "membro inativo"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.organization_members SET active=true WHERE tenant_id='{t}' AND user_id='{}'; COMMIT", r.approver)).await;
    // I3: a fotografia com o SHA-256 certo, mas outro conteúdo, é recusada.
    let mut tx = scoped(&store, t, third).await;
    run(&mut tx, &sign(third, third_grant)).await;
    for (change, why) in [
        ("\"total\":\"20.00\"|\"total\":\"2.00\"", "total"),
        (
            "\"servicos\":[{\"codigo\":\"SRV-1\"}]|\"servicos\":[]",
            "serviços",
        ),
        (
            &*format!(
                "\"id\":\"{}\"|\"id\":\"{}\"",
                r.professional,
                Uuid::new_v4()
            ),
            "responsável",
        ),
        (
            &*format!(
                "\"revisao_id\":\"{}\"|\"revisao_id\":\"{}\"",
                r.revision,
                Uuid::new_v4()
            ),
            "revisão",
        ),
        (
            &*format!(
                "\"versao_revisao\":\"{v}\"|\"versao_revisao\":\"{}\"",
                v - 1
            ),
            "versão",
        ),
        (
            "\"inicio\":\"2026-03-02\"|\"inicio\":\"2026-04-01\"",
            "cronograma",
        ),
        (
            "\"aprovacoes_exigidas\":\"2\"|\"aprovacoes_exigidas\":\"1\"",
            "aprovações",
        ),
        (
            &*format!("\"versao\":\"{policy}\"|\"versao\":\"{}\"", policy + 9),
            "regra",
        ),
        (
            &*format!(
                "\"resumo_conferencia\":\"{HASH}\"|\"resumo_conferencia\":\"{}\"",
                "b".repeat(64)
            ),
            "resumo",
        ),
    ] {
        let (text, digest) = snapshot_for(&fixture, &p, &r, v, policy, 2, change).await;
        assert_eq!(
            refusal(&mut tx, &approve(third, third_grant, &text, &digest))
                .await
                .as_deref(),
            Some(
                "23514: A fotografia aprovada não corresponde à revisão, ao total, ao responsável técnico, ao cronograma ou à regra vigentes."
            ),
            "{why}"
        );
    }
    run(&mut tx, &approve(third, third_grant, &snapshot, &sha)).await;
    run(&mut tx, &transition_sql(&p, &r, "approved", v, third)).await;
    tx.commit().await.unwrap();
    let v = v + 1;
    assert_eq!(version_of(&fixture, &r).await, ("approved".to_owned(), v));
    let approval: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.budget_review_acts WHERE revision_id=$1 AND action='approve'",
    )
    .bind(r.revision)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    let confirm = |who: Uuid, grant: Uuid, action: &str| {
        act_sql(
            &p,
            &r,
            action,
            v,
            who,
            &format!(
                "reason,grant_id,grant_version,approval_id|'Motivo fictício da desaprovação','{grant}',1,'{approval}'"
            ),
        )
    };
    // B1: alçada menor que o total aprovado, quem alterou, quem só alterou o cabeçalho e
    // quem finalizou não desaprovam.
    for (who, grant, why) in [
        (r.low, r.low_grant, "alçada abaixo do total"),
        (p.editor, r.editor_grant, "quem alterou a planilha"),
        (r.second, r.second_grant, "quem alterou o cabeçalho"),
        (r.reviewer, reviewer_grant, "quem finalizou"),
    ] {
        let mut tx = scoped(&store, t, who).await;
        assert_eq!(
            code(refusal(&mut tx, &confirm(who, grant, "unapprove_sign")).await).as_deref(),
            Some("42501"),
            "{why}"
        );
        drop(tx);
    }
    // Uma pessoa não desaprova o que duas aprovaram; o titular e o próprio delegado não
    // somam duas.
    let mut tx = scoped(&store, t, r.approver).await;
    run(
        &mut tx,
        &confirm(r.approver, r.approver_grant, "unapprove_sign"),
    )
    .await;
    assert_eq!(
        refusal(&mut tx, &confirm(r.approver, r.approver_grant, "unapprove"))
            .await
            .as_deref(),
        Some("23514: Faltam confirmações independentes para desaprovar esta revisão."),
    );
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &confirm(r.approver, r.approver_grant, "unapprove_sign")
            )
            .await
        )
        .as_deref(),
        Some("23505"),
        "confirmação repetida"
    );
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, ap_delegate).await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &confirm(ap_delegate, ap_delegate_grant, "unapprove_sign")
            )
            .await
        )
        .as_deref(),
        Some("23505"),
        "mesmo titular"
    );
    drop(tx);
    // M1: outra revisão da variação em preparação impede desaprovar esta.
    let copy = Uuid::new_v4();
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; INSERT INTO canteiro.budget_revisions SELECT (jsonb_populate_record(NULL::canteiro.budget_revisions, to_jsonb(x) || jsonb_build_object('id','{copy}','sequence',2,'state','in_review','version',1,'source_revision_id',x.id,'creation_mode','duplicate','creation_reason','Revisão fictícia de ensaio','created_at',clock_timestamp()))).* FROM canteiro.budget_revisions x WHERE x.id='{}'; COMMIT", r.revision)).await;
    // Revisão 021-fix, I-B: o cabeçalho conta desde a aprovação anterior à revisão, não
    // desde a criação dela. A troca anterior à aprovação da revisão 1 já foi aprovada por
    // outros; a troca entre essa aprovação e a criação da revisão 2 conta.
    let author = |rev: Uuid| {
        format!(
            "SELECT '{}'::uuid = ANY(canteiro.budget_revision_authors('{t}','{b}','{rev}'))",
            r.second
        )
    };
    let is_author = |sql: String| {
        let admin = fixture.admin.clone();
        async move {
            sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(sql))
                .fetch_one(&admin)
                .await
                .unwrap()
        }
    };
    assert!(!is_author(author(copy)).await, "troca já aprovada");
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_scope_editors SET last_at=(SELECT max(created_at) FROM canteiro.budget_review_acts WHERE revision_id='{}' AND action='approve')+interval '1 millisecond' WHERE budget_id='{b}' AND user_id='{}' AND section='header'; COMMIT", r.revision, r.second)).await;
    let created_after: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT s.last_at < x.created_at FROM canteiro.budget_scope_editors s, canteiro.budget_revisions x WHERE s.budget_id='{b}' AND s.user_id='{}' AND s.section='header' AND x.id='{copy}'",
        r.second
    )))
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    assert!(created_after, "a troca é anterior à criação da revisão 2");
    assert!(
        is_author(author(copy)).await,
        "troca entre aprovação e criação"
    );
    let mut tx = scoped(&store, t, third).await;
    assert_eq!(
        refusal(&mut tx, &confirm(third, third_grant, "unapprove_sign"))
            .await
            .as_deref(),
        Some(
            "23514: Só a revisão aprovada mais recente da variação, sem outra revisão em preparação, é desaprovada."
        ),
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='approved' WHERE id='{copy}'; COMMIT")).await;
    let mut tx = scoped(&store, t, third).await;
    assert_eq!(
        code(refusal(&mut tx, &confirm(third, third_grant, "unapprove_sign")).await).as_deref(),
        Some("23514"),
        "revisão mais recente aprovada"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; DELETE FROM canteiro.budget_revisions WHERE id='{copy}'; COMMIT")).await;
    // Revisão 021-fix, m7: membro inativo não confirma a desaprovação.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.organization_members SET active=false WHERE tenant_id='{t}' AND user_id='{third}'; COMMIT")).await;
    let mut tx = scoped(&store, t, third).await;
    assert!(
        refusal(&mut tx, &confirm(third, third_grant, "unapprove_sign"))
            .await
            .is_some(),
        "membro inativo"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.organization_members SET active=true WHERE tenant_id='{t}' AND user_id='{third}'; COMMIT")).await;
    // Segunda pessoa independente confirma e a revisão volta para conferência.
    let mut tx = scoped(&store, t, third).await;
    run(&mut tx, &confirm(third, third_grant, "unapprove_sign")).await;
    run(&mut tx, &confirm(third, third_grant, "unapprove")).await;
    run(&mut tx, &transition_sql(&p, &r, "in_review", v, third)).await;
    tx.commit().await.unwrap();
    assert_eq!(
        version_of(&fixture, &r).await,
        ("in_review".to_owned(), v + 1)
    );
    fixture.cleanup().await;
}

#[path = "quotations_database_tests.rs"]
mod quotations;
