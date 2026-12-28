//! Lotes de importação da planilha com o papel SQL de execução (issue 19; migrações 0033
//! e 0034): só o gestor com reserva vigente põe o lote na fila; só a leitura em nome de
//! quem enviou, com a reserva vigente, tira da fila; cada pessoa vê só os próprios lotes; só quem enviou exclui linhas, ajusta e
//! decide, com a reserva; o que foi decidido não muda; arquivo, revisão e autoria não
//! mudam; nada é apagado.
use super::*;
use crate::budget_sheets::{BudgetSheetJobs, QueuedSheetImport, ReadSheet};

/// sha256("abc"), o conteúdo fictício dos lotes.
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn import_sql(p: &Plant, id: Uuid, revision: Uuid, by: Uuid, sha: &str, status: &str) -> String {
    format!(
        "INSERT INTO canteiro.budget_sheet_imports(tenant_id,id,budget_id,revision_id,file_name,file_kind,file_size,file_sha256,content,convention,status,created_by) VALUES('{}','{id}','{}','{revision}','planilha-ficticia.csv','csv',3,'{sha}','\\x616263','pt_br','{status}','{by}')",
        p.tenant, p.budget
    )
}

fn sha(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

async fn count(tx: &mut AuthTransaction, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn sheet_imports_hold_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = BudgetSheetJobs::new(database.clone());
    let p = plant(&fixture, &store, "Importacao A").await;
    let t = p.tenant;
    let (_, revision) = created(&fixture, &store, &p).await;
    let editor_session = session(&fixture, p.editor).await;
    let import = Uuid::new_v4();

    // Sem reserva, sem vínculo de edição ou em nome de outra pessoa: recusado.
    let mut tx = scoped(&store, t, p.viewer).await;
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, import, revision, p.viewer, ABC, "queued")
        )
        .await
        .as_deref(),
        Some("42501"),
        "consulta"
    );
    drop(tx);
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, import, revision, p.editor, ABC, "queued")
        )
        .await
        .as_deref(),
        Some("42501"),
        "sem reserva"
    );
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, import, revision, p.owner, ABC, "queued")
        )
        .await
        .as_deref(),
        Some("42501"),
        "em nome de outra pessoa"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, import, revision, p.editor, ABC, "ready")
        )
        .await
        .as_deref(),
        Some("42501"),
        "já pronto"
    );
    run(
        &mut tx,
        &import_sql(&p, import, revision, p.editor, ABC, "queued"),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, Uuid::new_v4(), revision, p.editor, ABC, "queued")
        )
        .await
        .as_deref(),
        Some("23505"),
        "mesmo arquivo em aberto"
    );
    // A própria pessoa não lê o arquivo nem grava linhas: isso é da fila.
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET status='ready',content=NULL,header_line=1,titles='[]',mapping='{{}}',row_count=0,processed_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("42501"), "pronto pela pessoa");
    assert_eq!(attempt(&mut tx, &format!("INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) VALUES('{t}','{import}',2,'[]')")).await.as_deref(), Some("42501"), "linha pela pessoa");
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET file_sha256='{}' WHERE tenant_id='{t}' AND id='{import}'", sha(9))).await.as_deref(), Some("42501"), "trocar o arquivo");
    assert_eq!(
        attempt(
            &mut tx,
            &format!(
                "DELETE FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}' AND id='{import}'"
            )
        )
        .await
        .as_deref(),
        Some("42501"),
        "apagar lote"
    );
    tx.commit().await.unwrap();

    // Outra pessoa da empresa, inclusive o administrador, não vê o lote.
    let mut tx = scoped(&store, t, p.owner).await;
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}'")
        )
        .await,
        0,
        "lote alheio invisível"
    );
    let changed = sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE canteiro.budget_sheet_imports SET status='discarded',content=NULL,decided_by='{}',decided_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{import}'", p.owner)))
        .execute(&mut *tx.tx).await.unwrap().rows_affected();
    assert_eq!(changed, 0, "descartar lote alheio");
    drop(tx);

    // A fila: só um leitor reserva; a leitura grava linhas e deixa pronto, em nome de
    // quem enviou.
    let ready = jobs.ready(10).await.unwrap();
    let queued = QueuedSheetImport {
        tenant_id: t,
        id: import,
        created_by: p.editor,
    };
    assert!(ready.contains(&queued));
    let lease = Uuid::new_v4();
    let claimed = jobs
        .claim(queued, lease, 60)
        .await
        .unwrap()
        .expect("reserva");
    assert_eq!(claimed.content, b"abc");
    assert!(
        jobs.claim(queued, Uuid::new_v4(), 60)
            .await
            .unwrap()
            .is_none(),
        "segundo leitor"
    );
    // Com a leitura em andamento, a própria pessoa ainda não grava linhas.
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(attempt(&mut tx, &format!("INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) VALUES('{t}','{import}',2,'[]')")).await.as_deref(), Some("42501"), "linha pela pessoa durante a leitura");
    drop(tx);
    let read = |rows: &'static [(i32, String)]| ReadSheet {
        sheet: "",
        header_line: 1,
        titles: "[\"Item\"]",
        mapping: "{\"item\":0}",
        notes: "{}",
        rows,
    };
    assert_eq!(
        jobs.finish_ready(queued, Uuid::new_v4(), &read(&[]))
            .await
            .unwrap(),
        Saved::Stale,
        "reserva de outro leitor"
    );
    let mut job = jobs.begin(t, p.editor, Some(lease)).await.unwrap();
    assert_eq!(attempt(&mut job, &format!("UPDATE canteiro.budget_sheet_imports SET status='applied' WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("23514"), "fila não aplica");
    assert_eq!(attempt(&mut job, &format!("UPDATE canteiro.budget_sheet_imports SET convention='canonical' WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("42501"), "fila não troca convenção");
    drop(job);
    let rows: &'static [(i32, String)] = Box::leak(Box::new([
        (2, "[{\"s\":\"1\"}]".to_owned()),
        (3, "[{\"s\":\"1.1\"}]".to_owned()),
    ]));
    assert_eq!(
        jobs.finish_ready(queued, lease, &read(rows)).await.unwrap(),
        Saved::Done
    );
    let mut job = jobs.begin(t, p.editor, Some(lease)).await.unwrap();
    assert_eq!(attempt(&mut job, &format!("INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) VALUES('{t}','{import}',9,'[]')")).await.as_deref(), Some("42501"), "linha depois de pronto");
    drop(job);
    // Revisão 019, I4: as linhas gravadas não são lidas sem autor nem por outra pessoa da
    // empresa, mesmo com a reserva da leitura.
    let rows_sql =
        format!("SELECT count(*) FROM canteiro.budget_sheet_import_rows WHERE tenant_id='{t}'");
    for who in [None, Some(p.viewer), Some(p.owner)] {
        let mut tx = as_reader(&store, t, who, Some(lease)).await;
        assert_eq!(
            count(&mut tx, &rows_sql).await,
            0,
            "linhas lidas por {who:?}"
        );
    }
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(count(&mut tx, &rows_sql).await, 2, "linhas de quem enviou");
    drop(tx);

    // Só quem enviou exclui linhas, com o lote pronto e a reserva vigente.
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &format!("UPDATE canteiro.budget_sheet_import_rows SET excluded=true WHERE tenant_id='{t}' AND import_id='{import}' AND line=3")).await;
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_import_rows SET cells='[]' WHERE tenant_id='{t}' AND import_id='{import}'")).await.as_deref(), Some("42501"), "células não mudam");
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET status='applied',applied_operation_id='{}',applied_version=2,applied_summary='{{}}',decided_by='{}',decided_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{import}'", Uuid::new_v4(), p.editor)).await.as_deref(), Some("42501"), "aplicar sem operação");
    tx.commit().await.unwrap();
    expire(&fixture, t, revision).await;
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_import_rows SET excluded=false WHERE tenant_id='{t}' AND import_id='{import}' AND line=3")).await.as_deref(), Some("42501"), "reserva vencida");
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET mapping='{{}}' WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("42501"), "ajuste sem reserva");
    // Descartar não exige reserva; o lote decidido não volta.
    run(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET status='discarded',decided_by='{}',decided_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{import}'", p.editor)).await;
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET status='ready',decided_by=NULL,decided_at=NULL WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("23514"), "decidido não muda");
    // Nem a data do descarte muda depois da decisão.
    assert_eq!(attempt(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET decided_at=decided_at-interval '1 day' WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("23514"), "data da decisão não muda");
    tx.commit().await.unwrap();

    // Vínculo perdido: o lote some da leitura da própria pessoa.
    admin_sql(&fixture, &format!("UPDATE canteiro.access_grants SET revoked_at=clock_timestamp() WHERE tenant_id='{t}' AND user_id='{}'", p.editor)).await;
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}'")
        )
        .await,
        0,
        "sem vínculo"
    );
    drop(tx);
    // Outra empresa não vê nada.
    let q = plant(&fixture, &store, "Importacao B").await;
    let mut tx = scoped(&store, q.tenant, q.owner).await;
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.budget_sheet_import_rows"
        )
        .await,
        0,
        "outra empresa"
    );
    drop(tx);
    fixture.cleanup().await;
}

/// Instrução do papel de execução: linhas alteradas ou o código da recusa.
async fn changed(tx: &mut AuthTransaction, sql: &str) -> Result<u64, String> {
    sqlx::raw_sql("SAVEPOINT sheet_statement")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    let result = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut *tx.tx)
        .await;
    sqlx::raw_sql("ROLLBACK TO SAVEPOINT sheet_statement")
        .execute(&mut *tx.tx)
        .await
        .unwrap();
    match result {
        Ok(done) => Ok(done.rows_affected()),
        Err(e) => Err(e
            .as_database_error()
            .and_then(|d| d.code().map(|c| c.into_owned()))
            .unwrap_or_else(|| e.to_string())),
    }
}

/// Transação do papel de execução com autor (vazio = "sem autor") e reserva de leitura.
async fn as_reader(
    store: &AuthStore,
    tenant: Uuid,
    actor: Option<Uuid>,
    lease: Option<Uuid>,
) -> AuthTransaction {
    let mut tx = scoped(store, tenant, actor.unwrap_or(tenant)).await;
    sqlx::query(
        "SELECT set_config('canteiro.actor_id',$1,true), set_config('canteiro.sheet_lease',$2,true)",
    )
    .bind(actor.map(|a| a.to_string()).unwrap_or_default())
    .bind(lease.map(|l| l.to_string()).unwrap_or_default())
    .execute(&mut *tx.tx)
    .await
    .unwrap();
    tx
}

/// Revisão 019, I4: sem autor, o papel de execução não lê lote nenhum, não grava linhas
/// nem tira da fila; a leitura só vale em nome de quem enviou e com a reserva vigente
/// da própria transação; o resumo SHA-256 confere com o arquivo. Escrito só com SQL
/// direto, para valer contra a migração 0033 (prova "antes") e contra a 0034.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn sheet_queue_acts_only_for_the_author_with_its_own_lease() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Fila da planilha").await;
    let t = p.tenant;
    let (_, revision) = created(&fixture, &store, &p).await;
    let editor_session = session(&fixture, p.editor).await;
    let import = Uuid::new_v4();
    // sha256("abc")
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    run(
        &mut tx,
        &import_sql(&p, import, revision, p.editor, abc, "queued"),
    )
    .await;
    // Arquivo com o resumo de outro arquivo.
    let forged = changed(
        &mut tx,
        &import_sql(&p, Uuid::new_v4(), revision, p.editor, &sha(7), "queued"),
    )
    .await;
    tx.commit().await.unwrap();
    let mut wrong: Vec<String> = vec![];
    let mut check = |label: &str, got: Result<u64, String>, ok: &[Result<u64, String>]| {
        if !ok.contains(&got) {
            wrong.push(format!("{label}: {got:?}"));
        }
    };
    let refused = || Err::<u64, String>("42501".into());
    check(
        "resumo SHA-256 de outro arquivo",
        forged,
        &[Err("23514".into())],
    );
    // A reserva da leitura feita como a fila faria (sem gatilhos, pelo superusuário).
    let lease = Uuid::new_v4();
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_sheet_imports SET lease='{lease}',lease_until=clock_timestamp()+interval '60 seconds',attempts=1 WHERE tenant_id='{t}' AND id='{import}'; COMMIT")).await;
    let row = |line: u32| {
        format!(
            "INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) VALUES('{t}','{import}',{line},'[{{\"s\":\"forjada\"}}]')"
        )
    };
    let ready = format!(
        "UPDATE canteiro.budget_sheet_imports SET status='ready',content=NULL,header_line=1,titles='[]',mapping='{{}}',row_count=0,lease=NULL,lease_until=NULL,processed_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{import}'"
    );
    // Sem autor: não vê lote nem linhas, não reserva, não grava, não tira da fila.
    for reading in [None, Some(Uuid::new_v4()), Some(lease)] {
        let mut tx = as_reader(&store, t, None, reading).await;
        let label = if reading == Some(lease) {
            "sem autor, com a reserva vigente"
        } else {
            "sem autor"
        };
        check(
            &format!("{label}: lê o lote"),
            changed(
                &mut tx,
                &format!("SELECT 1 FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}'"),
            )
            .await,
            &[Ok(0)],
        );
        check(
            &format!("{label}: reserva de novo"),
            changed(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET lease='{}',lease_until=clock_timestamp()+interval '60 seconds' WHERE tenant_id='{t}' AND id='{import}'", Uuid::new_v4())).await,
            &[Ok(0), refused()],
        );
        check(
            &format!("{label}: grava linha"),
            changed(&mut tx, &row(2)).await,
            &[refused()],
        );
        check(
            &format!("{label}: marca pronto"),
            changed(&mut tx, &ready).await,
            &[Ok(0), refused()],
        );
        drop(tx);
    }
    // Outra pessoa da empresa, com a reserva vigente: nada.
    let mut tx = as_reader(&store, t, Some(p.viewer), Some(lease)).await;
    check(
        "outra pessoa grava linha",
        changed(&mut tx, &row(2)).await,
        &[refused()],
    );
    check(
        "outra pessoa marca pronto",
        changed(&mut tx, &ready).await,
        &[Ok(0), refused()],
    );
    drop(tx);
    // Em nome de quem enviou, com outra reserva: nada; com a reserva vigente: grava.
    let mut tx = as_reader(&store, t, Some(p.editor), Some(Uuid::new_v4())).await;
    check(
        "autor com outra reserva grava linha",
        changed(&mut tx, &row(2)).await,
        &[refused()],
    );
    check(
        "autor com outra reserva marca pronto",
        changed(&mut tx, &ready).await,
        &[refused()],
    );
    drop(tx);
    let mut tx = as_reader(&store, t, Some(p.editor), Some(lease)).await;
    check(
        "leitura do autor grava linha",
        changed(&mut tx, &row(2)).await,
        &[Ok(1)],
    );
    check(
        "pronto sem contar a linha lida",
        changed(&mut tx, &format!("{};{}", row(2), ready)).await,
        &[Err("23514".into())],
    );
    drop(tx);
    assert!(
        wrong.is_empty(),
        "regras que não valeram:\n{}",
        wrong.join("\n")
    );
    fixture.cleanup().await;
}

/// Revisão 019, M6, e revisão 019 da correção 018, M2: uma operação de importação aplica
/// um lote só; o total depois do resumo confere com a soma da revisão; a reserva de edição
/// da revisão não muda de revisão nem usa sessão de outra pessoa. Só SQL direto, para
/// valer contra a migração 0033 (prova "antes") e contra a 0034.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn applied_imports_and_revision_leases_hold_in_the_database() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Aplicacao da planilha").await;
    let t = p.tenant;
    let (_, revision) = created(&fixture, &store, &p).await;
    let (editor_session, viewer_session) = (
        session(&fixture, p.editor).await,
        session(&fixture, p.viewer).await,
    );
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    let other = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    // Segunda revisão do mesmo orçamento, na obra vinculada, onde a pessoa também é gestora.
    let (variation2, revision2) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.owner).await;
    run(
        &mut tx,
        &variation_sql(&p, variation2, p.budget, p.linked, 2, p.owner),
    )
    .await;
    run(
        &mut tx,
        &revision_sql(&p, revision2, p.budget, variation2, 1, p.owner),
    )
    .await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    run(
        &mut tx,
        &import_sql(&p, first, revision, p.editor, ABC, "queued"),
    )
    .await;
    tx.commit().await.unwrap();
    // O segundo lote, de outro arquivo, pelo superusuário (o conteúdo não importa aqui).
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; {}; UPDATE canteiro.budget_sheet_imports SET status='ready',content=NULL,header_line=1,titles='[]',mapping='{{}}',row_count=0,processed_at=clock_timestamp() WHERE tenant_id='{t}'; COMMIT", import_sql(&p, second, revision, p.editor, other, "queued"))).await;
    let mut wrong: Vec<String> = vec![];
    let mut check = |label: &str, got: Result<u64, String>, ok: &[Result<u64, String>]| {
        if !ok.contains(&got) {
            wrong.push(format!("{label}: {got:?}"));
        }
    };
    let operation = Uuid::new_v4();
    let apply = |import: Uuid, total: &str| {
        format!(
            "UPDATE canteiro.budget_sheet_imports SET status='applied',applied_operation_id='{operation}',applied_version=2,applied_summary='{{\"niveis\":0,\"servicos_alterados\":0,\"servicos_incluidos\":0,\"total_antes\":\"0.00\",\"total_depois\":\"{total}\"}}',decided_by='{}',decided_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{import}'",
            p.editor
        )
    };
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &advance_sql(&p, revision, p.editor)).await;
    run(&mut tx, &format!("INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{operation}','{revision}','import','Importação fictícia','{}',1,2,'[]'::jsonb)", p.editor)).await;
    check(
        "total depois forjado",
        changed(&mut tx, &apply(first, "999.00")).await,
        &[Err("23514".into())],
    );
    run(&mut tx, &apply(first, "0.00")).await;
    check(
        "mesma operação aplica outro lote",
        changed(&mut tx, &apply(second, "0.00")).await,
        &[Err("23505".into())],
    );
    // Reserva: não muda de revisão nem usa a sessão de outra pessoa.
    check(
        "reserva muda de revisão",
        changed(&mut tx, &format!("UPDATE canteiro.edit_allocations SET entity_id='{revision2}',renewed_at=clock_timestamp() WHERE tenant_id='{t}' AND entity_type='budget_revision' AND entity_id='{revision}'")).await,
        &[Err("42501".into())],
    );
    check(
        "reserva com sessão de outra pessoa",
        changed(&mut tx, &format!("UPDATE canteiro.edit_allocations SET session_id='{viewer_session}',renewed_at=clock_timestamp() WHERE tenant_id='{t}' AND entity_type='budget_revision' AND entity_id='{revision}'")).await,
        &[Err("42501".into())],
    );
    check(
        "reserva de revisão de outro orçamento",
        changed(&mut tx, &format!("INSERT INTO canteiro.edit_allocations(tenant_id,entity_type,entity_id,holder_id,session_id,lease_id,base_version,expires_at) VALUES('{t}','budget_revision','{}','{}','{editor_session}','{}',1,clock_timestamp()+interval '5 minutes')", Uuid::new_v4(), p.editor, Uuid::new_v4())).await,
        &[Err("42501".into())],
    );
    tx.commit().await.unwrap();
    assert!(
        wrong.is_empty(),
        "regras que não valeram:\n{}",
        wrong.join("\n")
    );
    fixture.cleanup().await;
}

/// Revisão 019, I3: linhas e títulos apagados quando o lote é decidido; lote aberto há
/// mais de 30 dias encerrado; nome do arquivo de lote decidido há mais de 30 dias
/// apagado; a manutenção não faz outra mudança.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn sheet_import_retention_holds_in_the_database() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let jobs = BudgetSheetJobs::new(database.clone());
    let p = plant(&fixture, &store, "Guarda da planilha").await;
    let t = p.tenant;
    let (_, revision) = created(&fixture, &store, &p).await;
    let editor_session = session(&fixture, p.editor).await;
    let (old_open, decided) = (Uuid::new_v4(), Uuid::new_v4());
    // Outro arquivo: "a", de 1 byte.
    let other = "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb";
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, revision, p.editor, editor_session)).await;
    run(
        &mut tx,
        &import_sql(&p, decided, revision, p.editor, ABC, "queued"),
    )
    .await;
    run(
        &mut tx,
        &import_sql(&p, old_open, revision, p.editor, other, "queued")
            .replace("',3,'", "',1,'")
            .replace("\\x616263", "\\x61"),
    )
    .await;
    tx.commit().await.unwrap();
    // A leitura do lote que será decidido.
    let queued = QueuedSheetImport {
        tenant_id: t,
        id: decided,
        created_by: p.editor,
    };
    let lease = Uuid::new_v4();
    jobs.claim(queued, lease, 60)
        .await
        .unwrap()
        .expect("reserva");
    let rows = [(2, "[{\"s\":\"1\"}]".to_owned())];
    let read = ReadSheet {
        sheet: "",
        header_line: 1,
        titles: "[\"Item\"]",
        mapping: "{\"item\":0}",
        notes: "{}",
        rows: &rows,
    };
    // Revisão 019, M1: valor que o banco recusa (aqui, a mesma linha duas vezes) é
    // defeito do arquivo (`Refused`), não falha da fila, e nada fica gravado.
    let twice = [rows[0].clone(), rows[0].clone()];
    assert_eq!(
        jobs.finish_ready(
            queued,
            lease,
            &ReadSheet {
                rows: &twice,
                ..read
            }
        )
        .await
        .unwrap(),
        Saved::Refused
    );
    let read = ReadSheet {
        sheet: "Aba fictícia de Fulano",
        header_line: 1,
        titles: "[\"Item\"]",
        mapping: "{\"item\":0}",
        notes: "{}",
        rows: &rows,
    };
    assert_eq!(
        jobs.finish_ready(queued, lease, &read).await.unwrap(),
        Saved::Done
    );
    let counts = |sql: String| {
        let admin = fixture.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
                .fetch_one(&admin)
                .await
                .unwrap()
        }
    };
    let row_count = format!(
        "SELECT count(*) FROM canteiro.budget_sheet_import_rows WHERE tenant_id='{t}' AND import_id='{decided}'"
    );
    assert_eq!(counts(row_count.clone()).await, 1);
    // A pessoa descarta: linhas e títulos apagados na mesma transação.
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &format!("UPDATE canteiro.budget_sheet_imports SET status='discarded',decided_by='{}',decided_at=clock_timestamp() WHERE tenant_id='{t}' AND id='{decided}'", p.editor)).await;
    tx.commit().await.unwrap();
    assert_eq!(counts(row_count).await, 0, "linhas do lote decidido");
    assert_eq!(counts(format!("SELECT count(*) FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}' AND id='{decided}' AND titles IS NULL")).await, 1, "títulos do lote decidido");
    // Nada vencido: a manutenção não muda nada.
    assert_eq!(jobs.expire(100).await.unwrap(), 0);
    let kept = |id: Uuid| {
        let admin = fixture.admin.clone();
        async move {
            sqlx::query_as::<_, (String, bool, Option<String>)>(sqlx::AssertSqlSafe(format!("SELECT file_name,name_purged,sheet_name FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}' AND id='{id}'")))
                .fetch_one(&admin).await.unwrap()
        }
    };
    // O tempo passa (fora das regras): 29 dias, ainda dentro do prazo; nada muda.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_sheet_imports SET created_at=created_at-interval '29 days',decided_at=decided_at-interval '29 days' WHERE tenant_id='{t}'; COMMIT")).await;
    assert_eq!(jobs.expire(100).await.unwrap(), 0, "29 dias");
    assert_eq!(
        kept(decided).await,
        (
            "planilha-ficticia.csv".to_owned(),
            false,
            Some("Aba fictícia de Fulano".to_owned())
        )
    );
    // 31 dias: o lote nunca lido é encerrado e perde o nome no próprio encerramento (o
    // prazo conta do envio, revisão 020, N2); o decidido perde o nome do arquivo e o da
    // aba.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_sheet_imports SET created_at=created_at-interval '2 days',decided_at=decided_at-interval '2 days' WHERE tenant_id='{t}'; COMMIT")).await;
    assert_eq!(jobs.expire(100).await.unwrap(), 2);
    let (status, code, content): (String, Option<String>, bool) = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT status,failure_code,content IS NULL FROM canteiro.budget_sheet_imports WHERE tenant_id='{t}' AND id='{old_open}'")))
        .fetch_one(&fixture.admin).await.unwrap();
    assert_eq!(
        (status.as_str(), code.as_deref(), content),
        ("failed", Some("expired"), true)
    );
    assert_eq!(kept(old_open).await, ("arquivo.csv".to_owned(), true, None));
    assert_eq!(kept(decided).await, ("arquivo.csv".to_owned(), true, None));
    assert_eq!(jobs.expire(100).await.unwrap(), 0);
    // A manutenção não faz outra mudança: o dono do esquema não troca o resumo nem
    // reabre o lote encerrado.
    let owner: String = sqlx::query_scalar(
        "SELECT nspowner::regrole::text FROM pg_namespace WHERE nspname='canteiro'",
    )
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    let owner = owner.trim_matches('"').to_owned();
    for change in [
        format!(
            "UPDATE canteiro.budget_sheet_imports SET file_sha256='{}' WHERE tenant_id='{t}' AND id='{decided}'",
            sha(3)
        ),
        format!(
            "UPDATE canteiro.budget_sheet_imports SET status='queued',content='\\x61',failure_code=NULL,failure_message=NULL WHERE tenant_id='{t}' AND id='{old_open}'"
        ),
    ] {
        let refused = owner_refusal(
            &fixture,
            t,
            p.owner,
            &format!("SET LOCAL ROLE \"{owner}\"; {change}"),
        )
        .await;
        assert!(
            refused.is_some_and(|r| r.starts_with("42501: A manutenção")),
            "manutenção: {change}"
        );
    }
    fixture.cleanup().await;
}

/// Revisão 020-fix, M3: a 0037 aplica sobre lotes que a 0034 encerrou pelo prazo sem
/// apagar o nome do arquivo. Depois dela, esses lotes ficam sem nome de arquivo, de aba e
/// sem títulos; os outros lotes não mudam.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn expired_names_migration_purges_batches_closed_before_0036() {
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
    partial(36).run(&mut connection).await.unwrap();
    connection.close().await.unwrap();
    // Lotes como a 0034 os deixava, gravados fora das regras (sem gatilhos nem chaves
    // estrangeiras): um encerrado pelo prazo com o nome, um encerrado pelo prazo já
    // expurgado e um que falhou na leitura há pouco.
    let (tenant, expired, purged, unread) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let user = Uuid::new_v4();
    let row = |id: Uuid, name: &str, code: &str, done: bool| {
        format!(
            "INSERT INTO canteiro.budget_sheet_imports(tenant_id,id,budget_id,revision_id,file_name,file_kind,file_size,file_sha256,convention,status,sheet_name,titles,failure_code,failure_message,processed_at,created_by,created_at,name_purged) VALUES('{tenant}','{id}',gen_random_uuid(),gen_random_uuid(),'{name}','csv',3,'{ABC}','pt_br','failed','Aba de Fulano','[\"Código\"]','{code}','Mensagem fictícia.',clock_timestamp()-interval '20 days','{user}',clock_timestamp()-interval '50 days',{done});"
        )
    };
    admin_sql(
        &fixture,
        &format!(
            "BEGIN; SET LOCAL session_replication_role = replica; {}{}{} COMMIT",
            row(expired, "planilha-de-fulano.csv", "expired", false),
            row(purged, "arquivo.csv", "expired", true),
            row(unread, "planilha-com-defeito.csv", "unreadable", false),
        ),
    )
    .await;
    migrate(
        &fixture.migrator,
        &fixture.runtime,
        DatabaseEnvironment::Test,
    )
    .await
    .expect("a 0037 aplica sobre lotes encerrados pela 0034");
    let state = |id: Uuid| {
        let admin = fixture.admin.clone();
        async move {
            sqlx::query_as::<_, (String, bool, Option<String>, bool)>(sqlx::AssertSqlSafe(format!("SELECT file_name,name_purged,sheet_name,titles IS NULL FROM canteiro.budget_sheet_imports WHERE tenant_id='{tenant}' AND id='{id}'")))
                .fetch_one(&admin).await.unwrap()
        }
    };
    assert_eq!(
        state(expired).await,
        ("arquivo.csv".to_owned(), true, None, true),
        "o lote encerrado pelo prazo perde o nome agora"
    );
    assert_eq!(
        state(purged).await,
        (
            "arquivo.csv".to_owned(),
            true,
            Some("Aba de Fulano".to_owned()),
            false
        ),
        "o lote já expurgado não é tocado pela 0037"
    );
    assert_eq!(
        state(unread).await,
        (
            "planilha-com-defeito.csv".to_owned(),
            false,
            Some("Aba de Fulano".to_owned()),
            false
        ),
        "o lote que falhou por outro motivo segue o prazo da decisão"
    );
    fixture.cleanup().await;
}
