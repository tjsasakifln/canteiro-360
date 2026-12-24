//! Revisões e atualização de preços com o papel SQL de execução (issue 20; migração 0035):
//! nova revisão só por gestor, a partir da mesma variação, com o número seguinte, uma em
//! preparação por variação; cópia fiel e completa na transação que cria; origem imutável;
//! atualização de preços só na revisão em preparação, com a conta registrada, resumo
//! conferido, alcance e acúmulo; registros imutáveis e leitura só com vínculo.
use super::*;
use crate::budget_revisions::{ItemCopy, NodeCopy};

/// Recusa no fim da transação (conferências adiadas): devolve a mensagem do COMMIT.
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

#[allow(clippy::too_many_arguments)]
fn new_revision_sql(
    p: &Plant,
    id: Uuid,
    variation: Uuid,
    sequence: i32,
    source: &str,
    mode: &str,
    edition: &str,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.budget_revisions(tenant_id,id,budget_id,variation_id,sequence,source_revision_id,creation_mode,price_edition_id,creation_reason,created_by,updated_by) VALUES('{}','{id}','{}','{variation}',{sequence},{source},'{mode}',{edition},'Motivo fictício da revisão','{by}','{by}')",
        p.tenant, p.budget
    )
}

/// Cópia fiel feita pelas mesmas funções da aplicação, com ajuste opcional nos serviços.
async fn copy_into(
    tx: &mut AuthTransaction,
    p: &Plant,
    source: Uuid,
    target: Uuid,
    adjust: Option<fn(&mut ItemCopy)>,
) {
    let t = p.tenant;
    let nodes = tx.budget_nodes(t, source, false).await.unwrap();
    let mut map = std::collections::BTreeMap::new();
    for kind in ["group", "stage", "substage"] {
        let mut rows = vec![];
        for n in nodes.iter().filter(|n| n.kind == kind) {
            let id = Uuid::new_v4();
            rows.push(NodeCopy {
                id,
                kind: n.kind.clone(),
                parent_id: n.parent_id.map(|x| map[&x]),
                position: n.position,
                service_group_id: n.service_group_id,
                title: n.title.clone(),
                predecessor: n.id,
            });
            map.insert(n.id, id);
        }
        assert!(matches!(
            tx.budget_nodes_copy(t, target, &rows, p.editor)
                .await
                .unwrap(),
            Saved::Done
        ));
    }
    let Some(adjust) = adjust else { return };
    let items: Vec<ItemCopy> = tx
        .budget_items(t, source)
        .await
        .unwrap()
        .into_iter()
        .map(|i| {
            let mut c = ItemCopy {
                id: Uuid::new_v4(),
                node_id: map[&i.node_id],
                position: i.position,
                code: i.code,
                description: i.description,
                unit: i.unit,
                quantity: i.quantity,
                unit_price: i.unit_price,
                line_total: i.line_total,
                origin_kind: i.origin_kind,
                origin_edition_id: i.origin_edition_id,
                origin_item_id: i.origin_item_id,
                origin_revision_id: i.origin_revision_id,
                predecessor: i.id,
            };
            adjust(&mut c);
            c
        })
        .collect();
    let _ = tx
        .budget_items_copy(t, target, &items, p.editor)
        .await
        .unwrap();
}

async fn version(store: &AuthStore, t: Uuid, who: Uuid, revision: Uuid) -> i64 {
    scoped(store, t, who)
        .await
        .budget_revision(t, revision, false)
        .await
        .unwrap()
        .unwrap()
        .version
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn revisions_and_price_updates_hold_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento V").await;
    let t = p.tenant;
    let (variation, rev1) = created(&fixture, &store, &p).await;
    let s = session(&fixture, p.editor).await;
    // Revisão 1 com grupo, etapa e dois serviços; depois aprovada (etapa seguinte do fluxo,
    // simulada com os gatilhos desligados só nesta transação do superusuário).
    let (group, stage, a, b) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, rev1, p.editor, s)).await;
    run(&mut tx, &advance_sql(&p, rev1, p.editor)).await;
    run(
        &mut tx,
        &node_sql(&p, group, rev1, "group", None, Some(p.group), p.editor),
    )
    .await;
    run(
        &mut tx,
        &node_sql(&p, stage, rev1, "stage", Some(group), None, p.editor),
    )
    .await;
    run(&mut tx, &item_row_sql(&p, a, rev1, stage, "1.11", p.editor)).await;
    run(
        &mut tx,
        &item_row_sql(&p, b, rev1, stage, "200", p.editor)
            .replace("'SRV-1'", "'SRV-2'")
            .replace(",1,'SRV-2'", ",2,'SRV-2'")
            .replace("3.333333,0.335", "2,100"),
    )
    .await;
    tx.commit().await.unwrap();
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='approved' WHERE tenant_id='{t}' AND id='{rev1}'; COMMIT")).await;
    let expect = |m: &str| Some(m.to_owned());
    let src = format!("'{rev1}'");
    // Inclusão direta da revisão: cada regra com a própria mensagem.
    let mut tx = scoped(&store, t, p.owner).await;
    assert_eq!(
        refusal(
            &mut tx,
            &new_revision_sql(
                &p,
                Uuid::new_v4(),
                variation,
                2,
                &src,
                "duplicate",
                "NULL",
                p.owner
            )
        )
        .await,
        expect("42501: Nova revisão só por gestor com vínculo de edição neste orçamento.")
    );
    drop(tx);
    let other_variation = Uuid::new_v4();
    let other_rev = Uuid::new_v4();
    let mut tx = scoped(&store, t, p.owner).await;
    run(
        &mut tx,
        &variation_sql(&p, other_variation, p.budget, p.linked, 2, p.owner),
    )
    .await;
    run(
        &mut tx,
        &revision_sql(&p, other_rev, p.budget, other_variation, 1, p.owner),
    )
    .await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, p.editor).await;
    for (sql, message) in [
        (
            new_revision_sql(
                &p,
                Uuid::new_v4(),
                variation,
                2,
                "NULL",
                "duplicate",
                "NULL",
                p.editor,
            ),
            "23514: A nova revisão parte de uma revisão da mesma variação.",
        ),
        (
            new_revision_sql(
                &p,
                Uuid::new_v4(),
                other_variation,
                2,
                &src,
                "duplicate",
                "NULL",
                p.editor,
            ),
            "23514: A nova revisão parte de uma revisão da mesma variação.",
        ),
        (
            new_revision_sql(
                &p,
                Uuid::new_v4(),
                variation,
                3,
                &src,
                "duplicate",
                "NULL",
                p.editor,
            ),
            "23514: A nova revisão recebe o número seguinte da variação.",
        ),
        (
            new_revision_sql(
                &p,
                Uuid::new_v4(),
                variation,
                2,
                &src,
                "update",
                &format!("'{}'", Uuid::new_v4()),
                p.editor,
            ),
            "23514: A atualização usa uma edição de catálogo disponibilizada e não retirada.",
        ),
        (
            new_revision_sql(
                &p,
                Uuid::new_v4(),
                variation,
                2,
                &src,
                "duplicate",
                "NULL",
                p.editor,
            )
            .replace("created_by,updated_by)", "created_by,updated_by,state)")
            .replace(
                &format!("'{}','{}')", p.editor, p.editor),
                &format!("'{}','{}','approved')", p.editor, p.editor),
            ),
            "23514: A revisão nasce em conferência, sem contrato e sem aprovação, na variação do mesmo orçamento.",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{sql}");
    }
    drop(tx);
    // Na transação que cria: nível ou serviço sem origem, serviço diferente da origem,
    // preço ou procedência diferentes, operação ou nova versão: recusados; e a cópia
    // incompleta é recusada no fim.
    let id = Uuid::new_v4();
    let mut tx = scoped(&store, t, p.editor).await;
    run(
        &mut tx,
        &new_revision_sql(&p, id, variation, 2, &src, "duplicate", "NULL", p.editor),
    )
    .await;
    run(&mut tx, &lease_sql(&p, id, p.editor, s)).await;
    assert_eq!(
        refusal(
            &mut tx,
            &node_sql(
                &p,
                Uuid::new_v4(),
                id,
                "group",
                None,
                Some(p.group),
                p.editor
            )
        )
        .await,
        expect("23514: Na criação da revisão, cada nível vem da revisão de origem.")
    );
    copy_into(&mut tx, &p, rev1, id, None).await;
    let copied_stage: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.budget_nodes WHERE revision_id=$1 AND predecessor_node_id=$2",
    )
    .bind(id)
    .bind(stage)
    .fetch_one(&mut *tx.tx)
    .await
    .unwrap();
    let copy_b = |quantity: &str, price: &str, total: &str, origin: &str, pred: &str| {
        format!(
            "INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,created_by,predecessor_item_id) VALUES('{t}','{}','{id}','{copied_stage}',2,'SRV-2','Serviço fictício','m²',{quantity},{price},{total},'{origin}','{}',{pred})",
            Uuid::new_v4(),
            p.editor
        )
    };
    let pred = format!("'{b}'");
    for (sql, message) in [
        (
            copy_b("2", "100", "200", "manual", "NULL"),
            "23514: Na criação da revisão, cada serviço vem da revisão de origem.",
        ),
        (
            copy_b("9", "100", "900", "manual", &pred),
            "23514: O serviço copiado tem o código, a unidade, a descrição, a quantidade, a posição e o nível do serviço ativo de origem.",
        ),
        (
            copy_b("2", "101", "202", "manual", &pred),
            "23514: O serviço copiado mantém o preço e a procedência da origem quando não há preço novo da edição.",
        ),
        (
            copy_b("2", "100", "200", "catalog", &pred),
            "23514: O serviço copiado mantém o preço e a procedência da origem quando não há preço novo da edição.",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{}','{id}','prices_update','Operação fictícia','{}',1,2,'null')",
                Uuid::new_v4(),
                p.editor
            ),
            "23514: A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_schedules(tenant_id,revision_id,start_date,duration_days,updated_by) VALUES('{t}','{id}','2026-03-02',60,'{}')",
                p.editor
            ),
            "23514: Na criação da revisão, o cronograma é o da revisão de origem.",
        ),
        (
            advance_sql(&p, id, p.editor),
            "23514: A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.",
        ),
        (
            format!(
                "UPDATE canteiro.budget_nodes SET title='Outro título fictício' WHERE tenant_id='{t}' AND id='{copied_stage}'"
            ),
            "23514: A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{sql}");
    }
    assert_eq!(
        commit_refusal(tx).await,
        expect(
            "23514: A nova revisão leva cada nível, serviço e o cronograma da revisão de origem."
        )
    );
    // Cópia fiel: aceita; a origem não muda; a ligação com a origem não muda depois.
    let rev2 = Uuid::new_v4();
    let mut tx = scoped(&store, t, p.editor).await;
    run(
        &mut tx,
        &new_revision_sql(&p, rev2, variation, 2, &src, "duplicate", "NULL", p.editor),
    )
    .await;
    run(&mut tx, &lease_sql(&p, rev2, p.editor, s)).await;
    copy_into(&mut tx, &p, rev1, rev2, Some(|_: &mut ItemCopy| {})).await;
    assert!(
        refusal(&mut tx, &format!("UPDATE canteiro.budget_items SET description='Outra descrição fictícia' WHERE tenant_id='{t}' AND revision_id='{rev2}'")).await
            == expect("23514: A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.")
    );
    tx.commit().await.unwrap();
    // Uma em preparação por variação.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='approved' WHERE tenant_id='{t}' AND id='{other_rev}'; COMMIT")).await;
    let mut tx = scoped(&store, t, p.editor).await;
    let dup = refusal(
        &mut tx,
        &new_revision_sql(
            &p,
            Uuid::new_v4(),
            variation,
            3,
            &src,
            "duplicate",
            "NULL",
            p.editor,
        ),
    )
    .await;
    assert!(
        dup.as_deref().is_some_and(|m| m.starts_with("23505")),
        "{dup:?}"
    );
    run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
    for (sql, message) in [
        (
            format!(
                "UPDATE canteiro.budget_revisions SET creation_reason='Outro motivo fictício',version=version+1,updated_by='{}' WHERE tenant_id='{t}' AND id='{rev2}'",
                p.editor
            ),
            // Colunas de origem fora da concessão de UPDATE; o gatilho repete a regra.
            "42501: permission denied for table budget_revisions",
        ),
        (
            format!(
                "UPDATE canteiro.budget_items SET predecessor_item_id=NULL WHERE tenant_id='{t}' AND revision_id='{rev2}'"
            ),
            "42501: permission denied for table budget_items",
        ),
        (
            format!(
                "UPDATE canteiro.budget_nodes SET predecessor_node_id=NULL WHERE tenant_id='{t}' AND revision_id='{rev2}'"
            ),
            "42501: permission denied for table budget_nodes",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_nodes(tenant_id,id,revision_id,kind,parent_id,position,service_group_id,title,created_by,predecessor_node_id) VALUES('{t}','{}','{rev2}','group',NULL,5,'{}','Nível fictício','{}','{group}')",
                Uuid::new_v4(),
                p.group,
                p.editor
            ),
            "23514: Nível ligado à origem só entra na operação que cria a revisão.",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{sql}");
    }
    drop(tx);
    let r1_items = scoped(&store, t, p.editor)
        .await
        .budget_items(t, rev1)
        .await
        .unwrap();
    assert!(
        r1_items
            .iter()
            .any(|i| i.code == "SRV-2" && i.unit_price.starts_with("100"))
    );
    // Atualização de preços na revisão 2 (em preparação).
    let item_b: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.budget_items WHERE revision_id=$1 AND code='SRV-2'",
    )
    .bind(rev2)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    let item_a: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.budget_items WHERE revision_id=$1 AND code='SRV-1'",
    )
    .bind(rev2)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    let header = |id: Uuid,
                  op: Uuid,
                  factor: &str,
                  scope: &str,
                  count: i32,
                  before: &str,
                  after: &str,
                  accumulated: bool,
                  by: Uuid| {
        format!(
            "INSERT INTO canteiro.budget_price_updates(tenant_id,id,revision_id,operation_id,policy,basis,factor,reference_month,reason,scope,line_count,total_before,total_after,accumulated,actor_id) VALUES('{t}','{id}','{rev2}','{op}','C360-ATUALIZACAO-1','factor',{factor},'2026-03-01','Reajuste fictício de teste','{scope}',{count},{before},{after},{accumulated},'{by}')"
        )
    };
    let line = |update: Uuid,
                item: Uuid,
                q: &str,
                before: &str,
                after: &str,
                tb: &str,
                ta: &str| {
        format!(
            "INSERT INTO canteiro.budget_price_update_lines(tenant_id,update_id,item_id,revision_id,quantity,price_before,price_after,total_before,total_after) VALUES('{t}','{update}','{item}','{rev2}',{q},{before},{after},{tb},{ta})"
        )
    };
    let op_sql = |op: Uuid, from: i64| {
        format!(
            "INSERT INTO canteiro.budget_operations(tenant_id,id,revision_id,kind,summary,actor_id,from_version,to_version,inverse) VALUES('{t}','{op}','{rev2}','prices_update','Atualização fictícia','{}',{from},{from}+1,'null')",
            p.editor
        )
    };
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, rev2, p.editor, s)).await;
    tx.commit().await.unwrap();
    // Imediatas: autor, fator, conta da linha e preço atual.
    let v = version(&store, t, p.editor, rev2).await;
    let (u, op) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
    run(&mut tx, &op_sql(op, v)).await;
    assert_eq!(
        refusal(
            &mut tx,
            &header(
                Uuid::new_v4(),
                op,
                "1.1",
                "selection",
                1,
                "200",
                "220",
                false,
                p.owner
            )
        )
        .await,
        expect("42501: A atualização de preços registra quem a fez.")
    );
    let wide = refusal(
        &mut tx,
        &header(
            Uuid::new_v4(),
            op,
            "11",
            "selection",
            1,
            "200",
            "220",
            false,
            p.editor,
        ),
    )
    .await;
    assert!(
        wide.as_deref().is_some_and(|m| m.starts_with("23514")),
        "{wide:?}"
    );
    let index = refusal(
        &mut tx,
        &header(
            Uuid::new_v4(),
            op,
            "1.1",
            "selection",
            1,
            "200",
            "220",
            false,
            p.editor,
        )
        .replace("'factor',1.1,'2026-03-01'", "'index',1.1,'2026-03-01'"),
    )
    .await;
    assert!(
        index.as_deref().is_some_and(|m| m.starts_with("23514")),
        "{index:?}"
    );
    run(
        &mut tx,
        &header(u, op, "1.1", "selection", 1, "200", "220", false, p.editor),
    )
    .await;
    assert_eq!(
        refusal(
            &mut tx,
            &line(u, item_b, "2", "100", "110.000001", "200", "220")
        )
        .await,
        expect("23514: O preço novo é o preço atual vezes o fator, arredondado a 6 casas.")
    );
    assert_eq!(
        refusal(
            &mut tx,
            &line(u, item_b, "2", "99", "108.9", "198", "217.80")
        )
        .await,
        expect(
            "23514: A linha parte da quantidade e do preço atuais de um serviço ativo da revisão."
        )
    );
    run(&mut tx, &line(u, item_b, "2", "100", "110", "200", "220")).await;
    // Sem gravar o preço novo na planilha: recusado no fim.
    assert_eq!(
        commit_refusal(tx).await,
        expect("23514: A planilha fica com o preço atualizado de cada linha registrada.")
    );
    // Resumo que não confere e alcance "todos" com um só serviço: recusados no fim.
    for (scope, count, message) in [
        (
            "selection",
            2,
            "23514: O resumo da atualização de preços confere com as linhas.",
        ),
        (
            "all",
            1,
            "23514: A atualização em todos os serviços atinge cada serviço ativo da revisão.",
        ),
    ] {
        let (u, op) = (Uuid::new_v4(), Uuid::new_v4());
        let mut tx = scoped(&store, t, p.editor).await;
        run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
        run(&mut tx, &op_sql(op, v)).await;
        run(
            &mut tx,
            &header(u, op, "1.1", scope, count, "200", "220", false, p.editor),
        )
        .await;
        run(&mut tx, &line(u, item_b, "2", "100", "110", "200", "220")).await;
        run(&mut tx, &format!("UPDATE canteiro.budget_items SET unit_price=110,line_total=220 WHERE tenant_id='{t}' AND id='{item_b}'")).await;
        assert_eq!(commit_refusal(tx).await, expect(message));
    }
    // Atualização correta: aceita.
    let (u, op) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
    run(&mut tx, &op_sql(op, v)).await;
    run(
        &mut tx,
        &header(u, op, "1.1", "selection", 1, "200", "220", false, p.editor),
    )
    .await;
    run(&mut tx, &line(u, item_b, "2", "100", "110", "200", "220")).await;
    run(&mut tx, &format!("UPDATE canteiro.budget_items SET unit_price=110,line_total=220 WHERE tenant_id='{t}' AND id='{item_b}'")).await;
    tx.commit().await.unwrap();
    // Outro fator sobre o mesmo serviço sem marcar o acúmulo: recusado no fim.
    let v = version(&store, t, p.editor, rev2).await;
    let (u2, op2) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
    run(&mut tx, &op_sql(op2, v)).await;
    run(
        &mut tx,
        &header(
            u2,
            op2,
            "1.1",
            "selection",
            1,
            "220",
            "242",
            false,
            p.editor,
        ),
    )
    .await;
    run(&mut tx, &line(u2, item_b, "2", "110", "121", "220", "242")).await;
    run(&mut tx, &format!("UPDATE canteiro.budget_items SET unit_price=121,line_total=242 WHERE tenant_id='{t}' AND id='{item_b}'")).await;
    assert_eq!(
        commit_refusal(tx).await,
        expect(
            "23514: Aplicar outro fator a serviço já atualizado nesta revisão exige a confirmação do acúmulo."
        )
    );
    // Marcar acúmulo sem atualização anterior também é recusado.
    let (u3, op3) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
    run(&mut tx, &op_sql(op3, v)).await;
    run(
        &mut tx,
        &header(
            u3,
            op3,
            "1.1",
            "selection",
            1,
            "1.11",
            "1.22",
            true,
            p.editor,
        ),
    )
    .await;
    run(
        &mut tx,
        &line(u3, item_a, "3.333333", "0.335", "0.3685", "1.11", "1.22"),
    )
    .await;
    run(&mut tx, &format!("UPDATE canteiro.budget_items SET unit_price=0.3685,line_total=1.22 WHERE tenant_id='{t}' AND id='{item_a}'")).await;
    assert_eq!(
        commit_refusal(tx).await,
        expect(
            "23514: A atualização só é registrada como acumulada quando atinge serviço já atualizado nesta revisão."
        )
    );
    // Registros imutáveis; revisão aprovada não recebe atualização.
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
    for (sql, message) in [
        (
            format!(
                "UPDATE canteiro.budget_price_updates SET reason='Outro motivo fictício' WHERE tenant_id='{t}' AND id='{u}'"
            ),
            "42501: permission denied for table budget_price_updates",
        ),
        (
            format!(
                "DELETE FROM canteiro.budget_price_update_lines WHERE tenant_id='{t}' AND update_id='{u}'"
            ),
            "42501: permission denied for table budget_price_update_lines",
        ),
        (
            format!(
                "UPDATE canteiro.budget_price_update_lines SET price_after=1 WHERE tenant_id='{t}' AND update_id='{u}'"
            ),
            "42501: permission denied for table budget_price_update_lines",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{sql}");
    }
    drop(tx);
    let mut tx = scoped(&store, t, p.editor).await;
    let on_approved = refusal(
        &mut tx,
        &header(
            Uuid::new_v4(),
            Uuid::new_v4(),
            "1.1",
            "selection",
            1,
            "200",
            "220",
            false,
            p.editor,
        )
        .replace(&format!("'{rev2}'"), &format!("'{rev1}'")),
    )
    .await;
    assert_eq!(
        on_approved,
        expect(
            "42501: A planilha só muda com a reserva de edição vigente de gestor com vínculo de edição, em revisão em conferência."
        )
    );
    drop(tx);
    // Leitura: quem consulta o orçamento vê; quem tem vínculo em outro orçamento não.
    for (who, seen) in [(p.viewer, 1), (p.outsider, 0)] {
        let mut tx = scoped(&store, t, who).await;
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.budget_price_updates")
            .fetch_one(&mut *tx.tx)
            .await
            .unwrap();
        assert_eq!(n, seen, "{who}");
        let lines: i64 =
            sqlx::query_scalar("SELECT count(*) FROM canteiro.budget_price_update_lines")
                .fetch_one(&mut *tx.tx)
                .await
                .unwrap();
        assert_eq!(lines, seen, "{who}");
    }
    fixture.cleanup().await;
}

/// Revisão 020, I2: a cópia com preços atualizados, em SQL direto. O serviço que está na
/// edição escolhida, com a mesma unidade, recebe o preço e a procedência da edição; o
/// serviço com outra unidade ou fora da edição mantém o preço e a procedência da origem.
/// Revisão 020, I3 e revisão 019, N6: a revisão aprovada ou vinculada a contrato não é
/// reservada nem muda, mesmo com uma reserva anterior ainda vigente.
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn revisions_and_price_copies_follow_the_edition_and_locks_hold() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Orcamento P").await;
    let t = p.tenant;
    // Catálogo da empresa com uma edição disponibilizada: SRV-1 em m² a 0,50 e SRV-2 em m
    // a 7,00. SRV-3 não está na edição.
    let prep = member(&fixture, t, "prepara-p").await;
    let rev = member(&fixture, t, "revisa-p").await;
    for (user, cap) in [
        (prep, "catalog_manage"),
        (rev, "catalog_review"),
        (p.editor, "catalog_view"),
    ] {
        allow(&store, t, p.owner, user, cap).await;
    }
    let catalog = Uuid::new_v4();
    let mut tx = scoped(&store, t, prep).await;
    run(&mut tx, &catalog_sql(t, catalog, "Base fictícia P", prep)).await;
    tx.commit().await.unwrap();
    let shop = Shop {
        tenant: t,
        owner: p.owner,
        prep,
        rev,
        viewer: p.viewer,
        catalog,
    };
    let (edition, import) = prepared(
        &store,
        &shop,
        prep,
        "2026-02-01",
        &[
            ("SRV-1", "service", "m²", "0.50"),
            ("SRV-2", "service", "m", "7.00"),
        ],
    )
    .await;
    let mut tx = scoped(&store, t, rev).await;
    run(&mut tx, &publish_sql(t, edition, import, rev)).await;
    run(&mut tx, &imported_sql(t, import)).await;
    tx.commit().await.unwrap();
    // Revisão 1 com três serviços em m², aprovada (etapa seguinte do fluxo, simulada).
    let (variation, rev1) = created(&fixture, &store, &p).await;
    let s = session(&fixture, p.editor).await;
    let (group, stage) = (Uuid::new_v4(), Uuid::new_v4());
    let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, p.editor).await;
    run(&mut tx, &lease_sql(&p, rev1, p.editor, s)).await;
    run(&mut tx, &advance_sql(&p, rev1, p.editor)).await;
    run(
        &mut tx,
        &node_sql(&p, group, rev1, "group", None, Some(p.group), p.editor),
    )
    .await;
    run(
        &mut tx,
        &node_sql(&p, stage, rev1, "stage", Some(group), None, p.editor),
    )
    .await;
    run(&mut tx, &item_row_sql(&p, a, rev1, stage, "1.11", p.editor)).await;
    for (id, code, position, price, total) in
        [(b, "SRV-2", 2, "100", "200"), (c, "SRV-3", 3, "9", "18")]
    {
        run(
            &mut tx,
            &item_row_sql(&p, id, rev1, stage, total, p.editor)
                .replace("'SRV-1'", &format!("'{code}'"))
                .replace(&format!(",1,'{code}'"), &format!(",{position},'{code}'"))
                .replace("3.333333,0.335", &format!("2,{price}")),
        )
        .await;
    }
    tx.commit().await.unwrap();
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='approved' WHERE tenant_id='{t}' AND id='{rev1}'; COMMIT")).await;
    let expect = |m: &str| Some(m.to_owned());
    let src = format!("'{rev1}'");
    let ed = format!("'{edition}'");
    // Revisão 2 com preços atualizados: cada serviço copiado à mão, para testar cada regra.
    let rev2 = Uuid::new_v4();
    let mut tx = scoped(&store, t, p.editor).await;
    run(
        &mut tx,
        &new_revision_sql(&p, rev2, variation, 2, &src, "update", &ed, p.editor),
    )
    .await;
    run(&mut tx, &lease_sql(&p, rev2, p.editor, s)).await;
    copy_into(&mut tx, &p, rev1, rev2, None).await;
    let copied_stage: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.budget_nodes WHERE revision_id=$1 AND predecessor_node_id=$2",
    )
    .bind(rev2)
    .bind(stage)
    .fetch_one(&mut *tx.tx)
    .await
    .unwrap();
    let copy = |pred: Uuid,
                code: &str,
                position: i32,
                quantity: &str,
                price: &str,
                total: &str,
                origin: &str,
                from: &str| {
        format!(
            "INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,origin_edition_id,created_by,predecessor_item_id) VALUES('{t}','{}','{rev2}','{copied_stage}',{position},'{code}','Serviço fictício','m²',{quantity},{price},{total},'{origin}',{from},'{}','{pred}')",
            Uuid::new_v4(),
            p.editor
        )
    };
    let new_price = "23514: Na revisão com preços atualizados, o serviço que está na edição escolhida recebe o preço dela.";
    let keep = "23514: O serviço copiado mantém o preço e a procedência da origem quando não há preço novo da edição.";
    let other_edition = format!("'{}'", Uuid::new_v4());
    for (sql, message, case) in [
        // SRV-1 está na edição, na mesma unidade: o preço antigo não serve.
        (
            copy(a, "SRV-1", 1, "3.333333", "0.335", "1.11", "manual", "NULL"),
            new_price,
            "preço da origem",
        ),
        // Preço diferente do da edição, mesmo com a procedência dela.
        (
            copy(a, "SRV-1", 1, "3.333333", "0.60", "1.99", "catalog", &ed),
            new_price,
            "preço diferente da edição",
        ),
        // Preço da edição com procedência errada: manual, sem edição ou outra edição.
        (
            copy(a, "SRV-1", 1, "3.333333", "0.50", "1.66", "manual", "NULL"),
            new_price,
            "procedência manual",
        ),
        (
            copy(a, "SRV-1", 1, "3.333333", "0.50", "1.66", "catalog", "NULL"),
            new_price,
            "procedência sem edição",
        ),
        (
            copy(
                a,
                "SRV-1",
                1,
                "3.333333",
                "0.50",
                "1.66",
                "catalog",
                &other_edition,
            ),
            new_price,
            "outra edição",
        ),
        // SRV-2 está na edição com outra unidade: não recebe o preço da edição.
        (
            copy(b, "SRV-2", 2, "2", "7.00", "14", "catalog", &ed),
            keep,
            "unidade diferente",
        ),
        (
            copy(b, "SRV-2", 2, "2", "7.00", "14", "manual", "NULL"),
            keep,
            "unidade diferente, preço da edição",
        ),
        // SRV-3 fora da edição: mantém o preço da origem.
        (
            copy(c, "SRV-3", 3, "2", "8", "16", "manual", "NULL"),
            keep,
            "fora da edição, outro preço",
        ),
        (
            copy(c, "SRV-3", 3, "2", "9", "18", "catalog", &ed),
            keep,
            "fora da edição, procedência da edição",
        ),
    ] {
        assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{case}");
    }
    // Cópia correta: aceita.
    for sql in [
        copy(a, "SRV-1", 1, "3.333333", "0.50", "1.66", "catalog", &ed),
        copy(b, "SRV-2", 2, "2", "100", "200", "manual", "NULL"),
        copy(c, "SRV-3", 3, "2", "9", "18", "manual", "NULL"),
    ] {
        run(&mut tx, &sql).await;
    }
    tx.commit().await.unwrap();
    type CopiedRow = (String, String, String, Option<Uuid>, Option<String>);
    let rows: Vec<CopiedRow> = sqlx::query_as(
        "SELECT code,unit_price::text,origin_kind,origin_edition_id,origin_unit_price::text FROM canteiro.budget_items WHERE revision_id=$1 ORDER BY position",
    )
    .bind(rev2)
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    let origin_ref: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT origin_unit_price::text FROM canteiro.budget_items WHERE revision_id=$1 ORDER BY position",
    )
    .bind(rev1)
    .fetch_all(&fixture.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (rows[0].1.as_str(), rows[0].2.as_str(), rows[0].3),
        ("0.50", "catalog", Some(edition)),
        "{rows:?}"
    );
    assert!(rows[0].4.as_deref() == Some("0.500000"), "{rows:?}");
    assert_eq!(
        (rows[1].1.as_str(), rows[1].2.as_str()),
        ("100", "manual"),
        "{rows:?}"
    );
    assert_eq!(
        (rows[2].1.as_str(), rows[2].2.as_str()),
        ("9", "manual"),
        "{rows:?}"
    );
    assert_eq!(rows[1].4, origin_ref[1], "referência da origem");
    assert_eq!(rows[2].4, origin_ref[2], "referência da origem");

    // I3 e N6: a revisão aprovada não muda nem é reservada, mesmo com reserva vigente.
    let writable = "42501: A planilha só muda com a reserva de edição vigente de gestor com vínculo de edição, em revisão em conferência.";
    let header =
        "42501: A revisão só muda com a reserva de edição vigente de gestor com vínculo de edição.";
    let lease_refused = "42501: Só a revisão em conferência e sem contrato é reservada para edição; a aprovada ou vinculada fica para consulta.";
    for (state, linked, case) in [
        ("approved", false, "aprovada sem contrato"),
        ("in_review", true, "em conferência vinculada"),
    ] {
        let mut tx = scoped(&store, t, p.editor).await;
        run(&mut tx, &advance_sql(&p, rev2, p.editor)).await;
        tx.commit().await.unwrap();
        admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='{state}',contract_linked={linked} WHERE tenant_id='{t}' AND id='{rev2}'; COMMIT")).await;
        let mut tx = scoped(&store, t, p.editor).await;
        for (sql, message) in [
            (advance_sql(&p, rev2, p.editor), header),
            (format!("UPDATE canteiro.budget_items SET description='Outra descrição fictícia' WHERE tenant_id='{t}' AND revision_id='{rev2}'"), writable),
            (node_sql(&p, Uuid::new_v4(), rev2, "stage", Some(group), None, p.editor)
                .replace(&format!("'{group}'"), &format!("(SELECT id FROM canteiro.budget_nodes WHERE revision_id='{rev2}' AND kind='group')")), writable),
        ] {
            assert_eq!(refusal(&mut tx, &sql).await, expect(message), "{case}: {sql}");
        }
        // Renovar a reserva vigente ou reservar de novo: recusado.
        assert_eq!(
            refusal(&mut tx, &lease_sql(&p, rev2, p.editor, s)).await,
            expect(lease_refused),
            "{case}"
        );
        drop(tx);
        // Encerrar a reserva continua possível.
        let mut tx = scoped(&store, t, p.editor).await;
        run(
            &mut tx,
            &format!(
                "DELETE FROM canteiro.edit_allocations WHERE tenant_id='{t}' AND entity_id='{rev2}'"
            ),
        )
        .await;
        tx.commit().await.unwrap();
        let mut tx = scoped(&store, t, p.editor).await;
        assert_eq!(
            refusal(&mut tx, &lease_sql(&p, rev2, p.editor, s)).await,
            expect(lease_refused),
            "{case}: nova reserva"
        );
        drop(tx);
        // Volta ao estado editável e reserva de novo, para o caso seguinte.
        admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='in_review',contract_linked=false WHERE tenant_id='{t}' AND id='{rev2}'; COMMIT")).await;
        let mut tx = scoped(&store, t, p.editor).await;
        run(&mut tx, &lease_sql(&p, rev2, p.editor, s)).await;
        tx.commit().await.unwrap();
    }
    // M6: a revisão em conferência vinculada a contrato não conta como em preparação: a
    // variação aceita a revisão seguinte; com a revisão 2 editável, não.
    let mut tx = scoped(&store, t, p.editor).await;
    let dup = refusal(
        &mut tx,
        &new_revision_sql(
            &p,
            Uuid::new_v4(),
            variation,
            3,
            &format!("'{rev2}'"),
            "duplicate",
            "NULL",
            p.editor,
        ),
    )
    .await;
    assert!(
        dup.as_deref().is_some_and(|m| m.starts_with("23505")),
        "{dup:?}"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET contract_linked=true WHERE tenant_id='{t}' AND id='{rev2}'; COMMIT")).await;
    let rev3 = Uuid::new_v4();
    let mut tx = scoped(&store, t, p.editor).await;
    run(
        &mut tx,
        &new_revision_sql(
            &p,
            rev3,
            variation,
            3,
            &format!("'{rev2}'"),
            "duplicate",
            "NULL",
            p.editor,
        ),
    )
    .await;
    run(&mut tx, &lease_sql(&p, rev3, p.editor, s)).await;
    copy_into(&mut tx, &p, rev2, rev3, Some(|_: &mut ItemCopy| {})).await;
    tx.commit().await.unwrap();
    fixture.cleanup().await;
}
