//! Lotes de importação da planilha com o papel SQL de execução (issue 19; migração 0033):
//! só o gestor com reserva vigente põe o lote na fila; só a leitura sem autor tira da
//! fila; cada pessoa vê só os próprios lotes; só quem enviou exclui linhas, ajusta e
//! decide, com a reserva; o que foi decidido não muda; arquivo, revisão e autoria não
//! mudam; nada é apagado.
use super::*;
use crate::budget_sheets::BudgetSheetJobs;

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
            &import_sql(&p, import, revision, p.viewer, &sha(1), "queued")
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
            &import_sql(&p, import, revision, p.editor, &sha(1), "queued")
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
            &import_sql(&p, import, revision, p.owner, &sha(1), "queued")
        )
        .await
        .as_deref(),
        Some("42501"),
        "em nome de outra pessoa"
    );
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, import, revision, p.editor, &sha(1), "ready")
        )
        .await
        .as_deref(),
        Some("42501"),
        "já pronto"
    );
    run(
        &mut tx,
        &import_sql(&p, import, revision, p.editor, &sha(1), "queued"),
    )
    .await;
    assert_eq!(
        attempt(
            &mut tx,
            &import_sql(&p, Uuid::new_v4(), revision, p.editor, &sha(1), "queued")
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

    // A fila: só um leitor reserva; a leitura grava linhas e deixa pronto.
    let ready = jobs.ready(10).await.unwrap();
    assert!(ready.contains(&(t, import)));
    let lease = Uuid::new_v4();
    let claimed = jobs
        .claim(t, import, lease, 60)
        .await
        .unwrap()
        .expect("reserva");
    assert_eq!(claimed.content, b"abc");
    assert!(
        jobs.claim(t, import, Uuid::new_v4(), 60)
            .await
            .unwrap()
            .is_none(),
        "segundo leitor"
    );
    // Com a leitura em andamento, a própria pessoa ainda não grava linhas.
    let mut tx = scoped(&store, t, p.editor).await;
    assert_eq!(attempt(&mut tx, &format!("INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) VALUES('{t}','{import}',2,'[]')")).await.as_deref(), Some("42501"), "linha pela pessoa durante a leitura");
    drop(tx);
    assert!(
        !jobs
            .finish_ready(t, import, Uuid::new_v4(), "", 1, "[]", "{}", &[])
            .await
            .unwrap(),
        "reserva de outro leitor"
    );
    let mut job = jobs.begin(t).await.unwrap();
    assert_eq!(attempt(&mut job, &format!("UPDATE canteiro.budget_sheet_imports SET status='applied' WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("42501"), "fila não aplica");
    assert_eq!(attempt(&mut job, &format!("UPDATE canteiro.budget_sheet_imports SET convention='canonical' WHERE tenant_id='{t}' AND id='{import}'")).await.as_deref(), Some("42501"), "fila não troca convenção");
    drop(job);
    let rows = vec![
        (2, "[{\"s\":\"1\"}]".to_owned()),
        (3, "[{\"s\":\"1.1\"}]".to_owned()),
    ];
    assert!(
        jobs.finish_ready(t, import, lease, "", 1, "[\"Item\"]", "{\"item\":0}", &rows)
            .await
            .unwrap()
    );
    let mut job = jobs.begin(t).await.unwrap();
    assert_eq!(attempt(&mut job, &format!("INSERT INTO canteiro.budget_sheet_import_rows(tenant_id,import_id,line,cells) VALUES('{t}','{import}',9,'[]')")).await.as_deref(), Some("42501"), "linha depois de pronto");
    drop(job);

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
