//! Cotações com o papel SQL de execução (issue 22; migração 0040): atos novos só no
//! orçamento e no papel previsto; quem responde por fornecedor não recebe vínculo no
//! orçamento e só lê o próprio convite e as próprias propostas, sem preços internos
//! ocultos, quadro, equalizações, decisões, documentos de proposta, eventos e chaves de
//! operação de outros; administrador, consulta e orçamentista sem os atos não leem; a
//! fotografia repete a revisão; proposta enviada não muda; envio só aberto e no prazo;
//! linhas e total conferidos; equalização pelo método; decisão com comparação
//! confirmada, escopo atual, outra pessoa e alçada; corrida por duas decisões.
use super::*;

async fn count(tx: &mut AuthTransaction, sql: &str) -> i64 {
    // Somente identificadores fixos e UUIDs gerados no teste compõem estas consultas.
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&mut *tx.tx)
        .await
        .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn role_grant(
    t: Uuid,
    id: Uuid,
    scope: Uuid,
    user: Uuid,
    role: &str,
    actions: &str,
    amount: &str,
    by: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.access_grants(tenant_id,id,scope_id,user_id,role,actions,max_amount,valid_from,created_by) VALUES('{t}','{id}','{scope}','{user}','{role}',ARRAY[{actions}],{amount},clock_timestamp()-interval '1 hour','{by}')"
    )
}

struct Desk {
    t: Uuid,
    revision: Uuid,
    variation: Uuid,
    buyer: Uuid,
    chooser: Uuid,
    chooser_grant: Uuid,
    low: Uuid,
    low_grant: Uuid,
    s1: Uuid,
    s2: Uuid,
    p1: Uuid,
    p2: Uuid,
    srv1: Uuid,
    srv2: Uuid,
}

/// Revisão finalizada com dois serviços (SRV-1 2 m² a R$ 10,00 e SRV-2 3 un a R$ 5,00),
/// quem conduz a cotação, quem aprova a escolha com alçada de R$ 1.000,00 e de R$ 10,00,
/// dois fornecedores ativos e duas pessoas que respondem por eles, sem vínculo.
async fn desk(fixture: &Fixture, store: &AuthStore, p: &Plant) -> Desk {
    let r = ready(fixture, store, p).await;
    let t = p.tenant;
    let o = p.owner;
    let variation: Uuid =
        sqlx::query_scalar("SELECT variation_id FROM canteiro.budget_revisions WHERE id=$1")
            .bind(r.revision)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    let node: Uuid = sqlx::query_scalar("SELECT node_id FROM canteiro.budget_items WHERE id=$1")
        .bind(r.item)
        .fetch_one(&fixture.admin)
        .await
        .unwrap();
    let srv2 = Uuid::new_v4();
    let buyer = member(fixture, t, "comprador").await;
    let chooser = member(fixture, t, "aprovador-escolha").await;
    let low = member(fixture, t, "aprovador-escolha-baixo").await;
    let s1 = member(fixture, t, "fornecedor-um").await;
    let s2 = member(fixture, t, "fornecedor-dois").await;
    let (chooser_grant, low_grant, p1, p2) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let b = p.budget;
    for sql in [
        role_grant(t, Uuid::new_v4(), b, buyer, "budgeter", "'view','manage_quotation'", "0", o),
        role_grant(t, chooser_grant, b, chooser, "approver", "'view','approve_supplier_selection'", "1000", o),
        role_grant(t, low_grant, b, low, "approver", "'view','approve_supplier_selection'", "10", o),
        format!("BEGIN; SET LOCAL session_replication_role = replica;
            INSERT INTO canteiro.budget_items(tenant_id,id,revision_id,node_id,position,code,description,unit,quantity,unit_price,line_total,origin_kind,created_by) VALUES('{t}','{srv2}','{}','{node}',2,'SRV-2','Outro serviço fictício','un',3,5,15.00,'manual','{o}');
            UPDATE canteiro.budget_revisions SET state='finalized' WHERE id='{}';
            INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{t}','{p1}','company','11222333000181','Fornecedor Fictício Um','fornecedor ficticio um',false,true,'{o}','{o}');
            INSERT INTO canteiro.parties(tenant_id,id,kind,tax_id,name,search_key,is_client,is_supplier,created_by,updated_by) VALUES('{t}','{p2}','company','11444777000161','Fornecedor Fictício Dois','fornecedor ficticio dois',false,true,'{o}','{o}');
            COMMIT", r.revision, r.revision),
    ] {
        admin_sql(fixture, &sql).await;
    }
    Desk {
        t,
        revision: r.revision,
        variation,
        buyer,
        chooser,
        chooser_grant,
        low,
        low_grant,
        s1,
        s2,
        p1,
        p2,
        srv1: r.item,
        srv2,
    }
}

async fn scope_hash(fixture: &Fixture, d: &Desk) -> String {
    sqlx::query_scalar("SELECT canteiro.quotation_scope_hash($1,$2)")
        .bind(d.t)
        .bind(d.revision)
        .fetch_one(&fixture.admin)
        .await
        .unwrap()
}

fn request_sql(p: &Plant, d: &Desk, id: Uuid, hash: &str, actor: Uuid) -> String {
    format!(
        "INSERT INTO canteiro.quotation_requests(tenant_id,id,budget_id,variation_id,revision_id,revision_sequence,scope_hash,title,created_by,updated_by) VALUES('{}','{id}','{}','{}','{}',1,'{hash}','Cotação fictícia','{actor}','{actor}')",
        d.t, p.budget, d.variation, d.revision
    )
}

#[allow(clippy::too_many_arguments)]
fn item_sql(
    p: &Plant,
    d: &Desk,
    request: Uuid,
    id: Uuid,
    source: Uuid,
    position: i32,
    code: &str,
    desc: &str,
    unit: &str,
    qty: &str,
    price: &str,
) -> String {
    format!(
        "INSERT INTO canteiro.quotation_items(tenant_id,id,request_id,budget_id,item_key,budget_item_id,position,code,description,unit,quantity) VALUES('{t}','{id}','{request}','{b}','{}','{source}',{position},'{code}','{desc}','{unit}',{qty}); INSERT INTO canteiro.quotation_item_prices(tenant_id,item_id,request_id,budget_id,internal_unit_price) VALUES('{t}','{id}','{request}','{b}',{price})",
        Uuid::new_v4(),
        t = d.t,
        b = p.budget
    )
}

fn invite_sql(
    p: &Plant,
    d: &Desk,
    request: Uuid,
    id: Uuid,
    party: Uuid,
    responder: Uuid,
    actor: Uuid,
) -> String {
    format!(
        "INSERT INTO canteiro.quotation_invitations(tenant_id,id,request_id,budget_id,supplier_party_id,responder_id,created_by,updated_by) VALUES('{}','{id}','{request}','{}','{party}','{responder}','{actor}','{actor}')",
        d.t, p.budget
    )
}

/// Proposta completa: `lines` são (item, status, preço, total).
#[allow(clippy::too_many_arguments)]
fn proposal_sql(
    p: &Plant,
    d: &Desk,
    request: Uuid,
    invitation: Uuid,
    id: Uuid,
    number: i32,
    source: &str,
    total: &str,
    lines: &[(Uuid, &str, &str, &str)],
    actor: Uuid,
) -> String {
    let mut sql = format!(
        "INSERT INTO canteiro.quotation_proposals(tenant_id,id,invitation_id,request_id,budget_id,number,source,valid_until,execution_days,computed_total,submitted_by,submitted_at) VALUES('{}','{id}','{invitation}','{request}','{}',{number},'{source}',canteiro.quotation_today()+30,30,{total},'{actor}',now());",
        d.t, p.budget
    );
    for (item, status, price, line) in lines {
        sql.push_str(&format!(
            "INSERT INTO canteiro.quotation_proposal_lines(tenant_id,proposal_id,item_id,request_id,budget_id,status,unit_price,line_total) VALUES('{}','{id}','{item}','{request}','{}','{status}',{price},{line});",
            d.t, p.budget
        ));
    }
    sql.push_str("SET CONSTRAINTS canteiro.check_quotation_proposal IMMEDIATE");
    sql
}

fn change_sql(d: &Desk, request: Uuid, set: &str, version: i64, actor: Uuid) -> String {
    format!(
        "UPDATE canteiro.quotation_requests SET {set},version=version+1,updated_by='{actor}' WHERE tenant_id='{}' AND id='{request}' AND version={version}",
        d.t
    )
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn quotations_keep_suppliers_apart_and_decisions_segregated_against_direct_sql() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Cotacao A").await;
    let d = desk(&fixture, &store, &p).await;
    let t = d.t;
    let b = p.budget;
    let hash = scope_hash(&fixture, &d).await;

    // 1. Atos novos: só orçamentista e aprovador, só na referência de orçamento.
    let mut tx = scoped(&store, t, p.owner).await;
    for (sql, expected) in [
        (
            role_grant(
                t,
                Uuid::new_v4(),
                b,
                d.s1,
                "approver",
                "'view','manage_quotation'",
                "0",
                p.owner,
            ),
            "23514: Conduzir cotação só pode ser concedido ao orçamentista.",
        ),
        (
            role_grant(
                t,
                Uuid::new_v4(),
                b,
                d.s1,
                "budgeter",
                "'view','approve_supplier_selection'",
                "0",
                p.owner,
            ),
            "23514: Aprovar escolha de fornecedor só pode ser concedido ao aprovador.",
        ),
        (
            role_grant(
                t,
                Uuid::new_v4(),
                p.contract,
                d.s1,
                "budgeter",
                "'view','manage_quotation'",
                "0",
                p.owner,
            ),
            "23514: Conduzir cotação e Aprovar escolha de fornecedor só valem numa referência de orçamento.",
        ),
    ] {
        assert_eq!(
            refusal(&mut tx, &sql).await.as_deref(),
            Some(expected),
            "{sql}"
        );
    }
    drop(tx);

    // 2. Criação: só quem conduz, com o resumo atual; fotografia exata.
    let q = Uuid::new_v4();
    for actor in [p.owner, p.editor, d.chooser] {
        let mut tx = scoped(&store, t, actor).await;
        assert_eq!(
            code(refusal(&mut tx, &request_sql(&p, &d, q, &hash, actor)).await).as_deref(),
            Some("42501"),
            "{actor}"
        );
    }
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        code(refusal(&mut tx, &request_sql(&p, &d, q, &"0".repeat(64), d.buyer)).await).as_deref(),
        Some("42501"),
        "resumo antigo"
    );
    run(&mut tx, &request_sql(&p, &d, q, &hash, d.buyer)).await;
    let (i1, i2) = (Uuid::new_v4(), Uuid::new_v4());
    for sql in [
        item_sql(
            &p,
            &d,
            q,
            Uuid::new_v4(),
            d.srv1,
            1,
            "SRV-1",
            "Serviço fictício",
            "m²",
            "3",
            "10",
        ),
        item_sql(
            &p,
            &d,
            q,
            Uuid::new_v4(),
            d.srv1,
            1,
            "SRV-1",
            "Serviço alterado",
            "m²",
            "2",
            "10",
        ),
        item_sql(
            &p,
            &d,
            q,
            Uuid::new_v4(),
            d.srv1,
            1,
            "SRV-1",
            "Serviço fictício",
            "m²",
            "2",
            "9",
        ),
    ] {
        assert_eq!(
            code(refusal(&mut tx, &sql).await).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    run(
        &mut tx,
        &item_sql(
            &p,
            &d,
            q,
            i1,
            d.srv1,
            1,
            "SRV-1",
            "Serviço fictício",
            "m²",
            "2",
            "10",
        ),
    )
    .await;
    run(
        &mut tx,
        &item_sql(
            &p,
            &d,
            q,
            i2,
            d.srv2,
            2,
            "SRV-2",
            "Outro serviço fictício",
            "un",
            "3",
            "5",
        ),
    )
    .await;
    // 3. Convites: não administrador, sem vínculo no orçamento, não quem convida.
    for responder in [p.owner, p.viewer, d.buyer] {
        assert_eq!(
            code(
                refusal(
                    &mut tx,
                    &invite_sql(&p, &d, q, Uuid::new_v4(), d.p1, responder, d.buyer)
                )
                .await
            )
            .as_deref(),
            Some("42501"),
            "{responder}"
        );
    }
    let (v1, v2) = (Uuid::new_v4(), Uuid::new_v4());
    run(&mut tx, &invite_sql(&p, &d, q, v1, d.p1, d.s1, d.buyer)).await;
    run(&mut tx, &invite_sql(&p, &d, q, v2, d.p2, d.s2, d.buyer)).await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &invite_sql(&p, &d, q, Uuid::new_v4(), d.p1, d.s2, d.buyer)
            )
            .await
        )
        .as_deref(),
        Some("23505"),
        "mesmo fornecedor"
    );
    assert_eq!(code(refusal(&mut tx, &change_sql(&d, q, "state='open',deadline_at=clock_timestamp()-interval '1 hour',opened_at=clock_timestamp()", 1, d.buyer)).await).as_deref(), Some("42501"), "prazo passado");
    run(&mut tx, &change_sql(&d, q, "state='open',deadline_at=clock_timestamp()+interval '2 days',opened_at=clock_timestamp()", 1, d.buyer)).await;
    tx.commit().await.unwrap();

    // Vínculo no orçamento para quem responde por fornecedor é recusado.
    let mut tx = scoped(&store, t, p.owner).await;
    assert_eq!(
        refusal(
            &mut tx,
            &role_grant(t, Uuid::new_v4(), b, d.s1, "viewer", "'view'", "0", p.owner)
        )
        .await
        .as_deref(),
        Some(
            "23514: Esta pessoa responde por um fornecedor numa cotação deste orçamento e não recebe vínculo nele."
        )
    );
    // O administrador sem os atos não lê nada da cotação.
    for table in [
        "quotation_requests",
        "quotation_items",
        "quotation_item_prices",
        "quotation_invitations",
    ] {
        assert_eq!(
            count(&mut tx, &format!("SELECT count(*) FROM canteiro.{table}")).await,
            0,
            "{table}"
        );
    }
    drop(tx);
    for actor in [p.editor, p.viewer] {
        let mut tx = scoped(&store, t, actor).await;
        assert_eq!(
            count(&mut tx, "SELECT count(*) FROM canteiro.quotation_requests").await,
            0
        );
    }

    // 4. Fornecedor: envio no prazo, linhas conferidas, só o próprio convite.
    let (a1, a2) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = scoped(&store, t, d.s1).await;
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.quotation_requests").await,
        1
    );
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.quotation_items").await,
        2
    );
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.quotation_item_prices"
        )
        .await,
        0,
        "preços internos ocultos"
    );
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.quotation_invitations"
        )
        .await,
        1,
        "só o próprio convite"
    );
    let bad = [
        // Total da linha sem truncar e total calculado errado.
        proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "supplier",
            "19.00",
            &[
                (i1, "quoted", "9.50", "19.01"),
                (i2, "omitted", "NULL", "NULL"),
            ],
            d.s1,
        ),
        proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "supplier",
            "20.00",
            &[
                (i1, "quoted", "9.50", "19.00"),
                (i2, "omitted", "NULL", "NULL"),
            ],
            d.s1,
        ),
        // Falta um item.
        proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "supplier",
            "19.00",
            &[(i1, "quoted", "9.50", "19.00")],
            d.s1,
        ),
        // Convite de outro fornecedor e número fora da sequência.
        proposal_sql(
            &p,
            &d,
            q,
            v2,
            a1,
            1,
            "supplier",
            "19.00",
            &[
                (i1, "quoted", "9.50", "19.00"),
                (i2, "omitted", "NULL", "NULL"),
            ],
            d.s1,
        ),
        proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            2,
            "supplier",
            "19.00",
            &[
                (i1, "quoted", "9.50", "19.00"),
                (i2, "omitted", "NULL", "NULL"),
            ],
            d.s1,
        ),
        // Registro como comprador.
        proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "buyer",
            "19.00",
            &[
                (i1, "quoted", "9.50", "19.00"),
                (i2, "omitted", "NULL", "NULL"),
            ],
            d.s1,
        ),
    ];
    for sql in bad {
        assert!(
            matches!(
                code(refusal(&mut tx, &sql).await).as_deref(),
                Some("42501" | "23514")
            ),
            "{sql}"
        );
    }
    run(
        &mut tx,
        &proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "supplier",
            "19.00",
            &[
                (i1, "quoted", "9.50", "19.00"),
                (i2, "omitted", "NULL", "NULL"),
            ],
            d.s1,
        ),
    )
    .await;
    // Proposta enviada não muda nem é apagada.
    for sql in [
        format!("UPDATE canteiro.quotation_proposals SET computed_total=1 WHERE id='{a1}'"),
        format!(
            "UPDATE canteiro.quotation_proposal_lines SET unit_price=1,line_total=2 WHERE proposal_id='{a1}' AND item_id='{i1}'"
        ),
        format!("DELETE FROM canteiro.quotation_proposals WHERE id='{a1}'"),
        // Retirada registrada em nome de outra pessoa.
        format!(
            "UPDATE canteiro.quotation_proposals SET state='withdrawn',state_by='{}' WHERE id='{a1}'",
            d.s2
        ),
    ] {
        assert_eq!(
            code(refusal(&mut tx, &sql).await).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    // Evento e chave de operação do próprio fornecedor.
    let own_event = Uuid::new_v4();
    run(&mut tx, &format!("INSERT INTO canteiro.audit_events(tenant_id,id,actor_id,origin,scope_id,entity_type,entity_id,action) VALUES('{t}','{own_event}','{}','web','{b}','quotation_proposal','{a1}','quotation_proposal_submitted')", d.s1)).await;
    run(&mut tx, &format!("INSERT INTO canteiro.operation_keys(tenant_id,act,key,actor_id,request_hash,result_expires_at) VALUES('{t}','quotation_supplier.submit','{}','{}',decode(repeat('ab',32),'hex'),clock_timestamp()+interval '1 day')", Uuid::new_v4(), d.s1)).await;
    tx.commit().await.unwrap();

    let mut tx = scoped(&store, t, d.s2).await;
    run(
        &mut tx,
        &proposal_sql(
            &p,
            &d,
            q,
            v2,
            a2,
            1,
            "supplier",
            "34.99",
            &[
                (i1, "quoted", "11", "22.00"),
                (i2, "quoted", "4.333", "12.99"),
            ],
            d.s2,
        ),
    )
    .await;
    // Nada do concorrente: proposta, linhas, convite, eventos e chaves de operação.
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.quotation_proposals").await,
        1
    );
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.quotation_proposals WHERE id='{a1}'")
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &mut tx,
            &format!(
                "SELECT count(*) FROM canteiro.quotation_proposal_lines WHERE proposal_id='{a1}'"
            )
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.quotation_proposal_lines"
        )
        .await,
        2
    );
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.quotation_invitations WHERE id='{v1}'")
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.audit_events WHERE id='{own_event}'")
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.operation_keys WHERE act LIKE 'quotation_supplier.%'"
        )
        .await,
        0
    );
    // Sem ver, também não altera: retirar a proposta do outro não alcança linha alguma.
    run(&mut tx, &format!("UPDATE canteiro.quotation_proposals SET state='withdrawn',state_by='{}' WHERE id='{a1}'", d.s2)).await;
    tx.commit().await.unwrap();
    let state: String =
        sqlx::query_scalar("SELECT state FROM canteiro.quotation_proposals WHERE id=$1")
            .bind(a1)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_eq!(state, "submitted");

    // Preços internos aparecem ao fornecedor só quando o comprador os mostra.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET hide_internal_prices=false WHERE id='{q}'; COMMIT")).await;
    let mut tx = scoped(&store, t, d.s1).await;
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.quotation_item_prices"
        )
        .await,
        2
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET hide_internal_prices=true WHERE id='{q}'; COMMIT")).await;

    // Lacre (revisão 022, B1): antes do encerramento, quem conduz e quem aprova não leem
    // propostas, linhas nem documentos ligados; veem só quem enviou e a versão. O evento do
    // fornecedor continua legível.
    for actor in [d.buyer, d.chooser] {
        let mut tx = scoped(&store, t, actor).await;
        for table in [
            "quotation_proposals",
            "quotation_proposal_lines",
            "quotation_proposal_documents",
        ] {
            assert_eq!(
                count(&mut tx, &format!("SELECT count(*) FROM canteiro.{table}")).await,
                0,
                "{table}"
            );
        }
        assert_eq!(
            count(
                &mut tx,
                &format!("SELECT count(*) FROM canteiro.quotation_receipts('{q}')")
            )
            .await,
            2
        );
        assert_eq!(
            count(
                &mut tx,
                &format!("SELECT count(*) FROM canteiro.audit_events WHERE id='{own_event}'")
            )
            .await,
            1
        );
    }

    // 5. Encerramento: depois dele, nada entra; equalização pelo método.
    let mut tx = scoped(&store, t, d.buyer).await;
    run(
        &mut tx,
        &change_sql(
            &d,
            q,
            "state='closed',closed_at=clock_timestamp()",
            2,
            d.buyer,
        ),
    )
    .await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, d.s1).await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &proposal_sql(
                    &p,
                    &d,
                    q,
                    v1,
                    Uuid::new_v4(),
                    2,
                    "supplier",
                    "19.00",
                    &[
                        (i1, "quoted", "9.50", "19.00"),
                        (i2, "omitted", "NULL", "NULL")
                    ],
                    d.s1
                )
            )
            .await
        )
        .as_deref(),
        Some("42501"),
        "proposta depois do encerramento"
    );
    drop(tx);
    let eq = |id: Uuid, proposal: Uuid, item: Uuid, method: &str, amount: &str, reason: &str| {
        format!(
            "INSERT INTO canteiro.quotation_equalizations(tenant_id,id,request_id,budget_id,proposal_id,item_id,method,amount,reason,created_by) VALUES('{t}','{id}','{q}','{b}','{proposal}','{item}','{method}',{amount},'{reason}','{}')",
            d.buyer
        )
    };
    let mut tx = scoped(&store, t, d.buyer).await;
    for sql in [
        eq(Uuid::new_v4(), a1, i2, "highest_quoted", "15.00", ""),
        eq(Uuid::new_v4(), a1, i2, "internal_price", "12.99", ""),
        eq(
            Uuid::new_v4(),
            a2,
            i1,
            "manual",
            "1.00",
            "Motivo fictício de equalização",
        ),
    ] {
        assert_eq!(
            code(refusal(&mut tx, &sql).await).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    assert_eq!(
        code(refusal(&mut tx, &eq(Uuid::new_v4(), a1, i2, "manual", "1.00", "")).await).as_deref(),
        Some("23514"),
        "manual sem motivo"
    );
    run(
        &mut tx,
        &eq(Uuid::new_v4(), a1, i2, "highest_quoted", "12.99", ""),
    )
    .await;
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, d.s1).await;
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.quotation_equalizations"
        )
        .await,
        0
    );
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &eq(Uuid::new_v4(), a1, i2, "highest_quoted", "12.99", "")
            )
            .await
        )
        .as_deref(),
        Some("42501")
    );
    drop(tx);

    // 6. Decisão: comparação confirmada, valor equalizado, outra pessoa, alçada.
    let comparison = "c".repeat(64);
    let decision = |id: Uuid, proposal: Uuid, amount: &str, actor: Uuid| {
        format!(
            "INSERT INTO canteiro.quotation_decisions(tenant_id,id,request_id,budget_id,proposal_id,comparison_hash,amount,criteria,reasons,proposed_by) VALUES('{t}','{id}','{q}','{b}','{proposal}','{comparison}',{amount},ARRAY['price'],'Menor preço equalizado fictício','{actor}')"
        )
    };
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        code(refusal(&mut tx, &decision(Uuid::new_v4(), a1, "31.99", d.buyer)).await).as_deref(),
        Some("42501"),
        "sem comparação confirmada"
    );
    run(
        &mut tx,
        &change_sql(
            &d,
            q,
            &format!(
                "comparison_hash='{comparison}',comparison_by='{}',comparison_at=clock_timestamp()",
                d.buyer
            ),
            3,
            d.buyer,
        ),
    )
    .await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &eq(Uuid::new_v4(), a1, i2, "internal_price", "15.00", "")
            )
            .await
        )
        .as_deref(),
        Some("42501"),
        "equalizar depois de confirmar"
    );
    assert_eq!(
        code(refusal(&mut tx, &decision(Uuid::new_v4(), a1, "19.00", d.buyer)).await).as_deref(),
        Some("42501"),
        "valor sem equalização"
    );
    let dec = Uuid::new_v4();
    run(&mut tx, &decision(dec, a1, "31.99", d.buyer)).await;
    assert_eq!(
        code(refusal(&mut tx, &decision(Uuid::new_v4(), a2, "34.99", d.buyer)).await).as_deref(),
        Some("23505"),
        "segunda decisão viva"
    );
    tx.commit().await.unwrap();
    let decide = |state: &str, grant: Uuid, actor: Uuid| {
        format!(
            "UPDATE canteiro.quotation_decisions SET state='{state}',decision_grant_id='{grant}',decision_grant_version=1,decided_by='{actor}',version=version+1 WHERE id='{dec}' AND version=1"
        )
    };
    let mut tx = scoped(&store, t, d.low).await;
    assert_eq!(
        code(refusal(&mut tx, &decide("approved", d.low_grant, d.low)).await).as_deref(),
        Some("42501"),
        "alçada menor"
    );
    drop(tx);
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        code(refusal(&mut tx, &decide("approved", d.chooser_grant, d.buyer)).await).as_deref(),
        Some("42501"),
        "quem propôs"
    );
    drop(tx);
    // Quem propôs recebe também Aprovar escolha com alçada: continua sem decidir a própria
    // escolha, aprovando ou recusando.
    let own_grant = Uuid::new_v4();
    admin_sql(
        &fixture,
        &role_grant(
            t,
            own_grant,
            b,
            d.buyer,
            "approver",
            "'view','approve_supplier_selection'",
            "1000",
            p.owner,
        ),
    )
    .await;
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        code(refusal(&mut tx, &decide("approved", own_grant, d.buyer)).await).as_deref(),
        Some("42501"),
        "quem propôs, com alçada própria"
    );
    assert_eq!(
        code(refusal(&mut tx, &format!("UPDATE canteiro.quotation_decisions SET state='rejected',decision_reason='Motivo fictício de recusa',decided_by='{}',version=version+1 WHERE id='{dec}' AND version=1", d.buyer)).await).as_deref(),
        Some("42501"),
        "quem propôs recusa"
    );
    drop(tx);
    // Escopo revisto depois da comparação: aprovação recusada.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='in_review' WHERE id='{}'; COMMIT", d.revision)).await;
    let mut tx = scoped(&store, t, d.chooser).await;
    assert_eq!(
        code(refusal(&mut tx, &decide("approved", d.chooser_grant, d.chooser)).await).as_deref(),
        Some("42501"),
        "escopo revisto"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.budget_revisions SET state='finalized' WHERE id='{}'; COMMIT", d.revision)).await;
    let mut tx = scoped(&store, t, d.chooser).await;
    run(&mut tx, &decide("approved", d.chooser_grant, d.chooser)).await;
    tx.commit().await.unwrap();
    let (state, version): (String, i64) =
        sqlx::query_as("SELECT state,version FROM canteiro.quotation_decisions WHERE id=$1")
            .bind(dec)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_eq!((state.as_str(), version), ("approved", 2));
    // Decisão aprovada não volta nem muda de valor; cotação com escolha não é cancelada.
    let mut tx = scoped(&store, t, d.chooser).await;
    assert_eq!(code(refusal(&mut tx, &format!("UPDATE canteiro.quotation_decisions SET state='rejected',decision_reason='Motivo fictício de recusa',decided_by='{}',version=version+1 WHERE id='{dec}'", d.chooser)).await).as_deref(), Some("42501"));
    drop(tx);
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &change_sql(
                    &d,
                    q,
                    "state='cancelled',cancel_reason='Motivo fictício de cancelamento'",
                    4,
                    d.buyer
                )
            )
            .await
        )
        .as_deref(),
        Some("42501")
    );
    drop(tx);
    let mut tx = scoped(&store, t, d.s1).await;
    assert_eq!(
        count(&mut tx, "SELECT count(*) FROM canteiro.quotation_decisions").await,
        0
    );
    drop(tx);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn proposal_documents_are_hidden_from_everyone_outside_the_quotation() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Cotacao B").await;
    let d = desk(&fixture, &store, &p).await;
    let t = d.t;
    let (doc, other) = (Uuid::new_v4(), Uuid::new_v4());
    // Sem gatilhos nem chaves estrangeiras, só para montar o cenário: documento e versão
    // de proposta e um memorial no mesmo orçamento.
    let mut setup = String::from("BEGIN; SET LOCAL session_replication_role = replica;");
    for (id, title, category) in [
        (doc, "Proposta fictícia recebida", "proposta"),
        (other, "Memorial fictício", "memorial"),
    ] {
        let version = Uuid::new_v4();
        setup.push_str(&format!("INSERT INTO canteiro.documents(tenant_id,id,scope_id,title,category,current_version_id,current_number,created_by) VALUES('{t}','{id}','{b}','{title}','{category}','{version}',1,'{u}');
            INSERT INTO canteiro.document_versions(tenant_id,id,document_id,number,upload_id,sha256,size_bytes,media_type,original_name,description,storage_key,scanner,created_by,received_at) VALUES('{t}','{version}','{id}',1,'{}',decode(repeat('ab',32),'hex'),10,'image/png','arquivo.png','Arquivo fictício','objects/{t}/{}','ficticio','{u}',clock_timestamp());",
            Uuid::new_v4(), "ab".repeat(32), b = p.budget, u = d.buyer));
    }
    setup.push_str("COMMIT");
    admin_sql(&fixture, &setup).await;
    for (actor, expected) in [
        (p.owner, 1),
        (p.viewer, 1),
        (p.editor, 1),
        (d.s1, 1),
        // Lacre: documento de proposta sem ligação com cotação encerrada só para quem o
        // enviou (revisão 022, B1).
        (d.buyer, 2),
        (d.chooser, 1),
    ] {
        let mut tx = scoped(&store, t, actor).await;
        assert_eq!(
            count(
                &mut tx,
                &format!(
                    "SELECT count(*) FROM canteiro.documents WHERE scope_id='{}'",
                    p.budget
                )
            )
            .await,
            expected,
            "{actor}"
        );
        assert_eq!(
            count(&mut tx, &format!("SELECT count(*) FROM canteiro.document_versions WHERE document_id IN ('{doc}','{other}')")).await,
            expected,
            "{actor}"
        );
    }
    // O processo interno (sem pessoa na transação) continua lendo para concluir envios.
    let mut tx = store.begin().await.unwrap();
    sqlx::query(
        "SELECT set_config('canteiro.tenant_id',$1,true), set_config('canteiro.actor_id','',true)",
    )
    .bind(t.to_string())
    .execute(&mut *tx.tx)
    .await
    .unwrap();
    assert_eq!(
        count(
            &mut tx,
            &format!("SELECT count(*) FROM canteiro.documents WHERE id='{doc}'")
        )
        .await,
        1
    );
    drop(tx);
    let _ = (d.s2, d.p1, d.p2, d.srv2);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn two_decisions_racing_for_the_same_quotation_keep_one() {
    let fixture = Fixture::ready().await;
    // Duas conexões de verdade: a segunda espera no índice da decisão viva.
    let database = fixture
        .database(TransactionLimits::new(2, 2_000, 3_000, 2_000, 10_000).unwrap())
        .await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Cotacao C").await;
    let d = desk(&fixture, &store, &p).await;
    let t = d.t;
    let b = p.budget;
    let hash = scope_hash(&fixture, &d).await;
    let second_buyer = member(&fixture, t, "comprador-dois").await;
    admin_sql(
        &fixture,
        &role_grant(
            t,
            Uuid::new_v4(),
            b,
            second_buyer,
            "budgeter",
            "'view','manage_quotation'",
            "0",
            p.owner,
        ),
    )
    .await;
    let q = Uuid::new_v4();
    let (i1, i2, v1, a1) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = scoped(&store, t, d.buyer).await;
    run(&mut tx, &request_sql(&p, &d, q, &hash, d.buyer)).await;
    run(
        &mut tx,
        &item_sql(
            &p,
            &d,
            q,
            i1,
            d.srv1,
            1,
            "SRV-1",
            "Serviço fictício",
            "m²",
            "2",
            "10",
        ),
    )
    .await;
    run(
        &mut tx,
        &item_sql(
            &p,
            &d,
            q,
            i2,
            d.srv2,
            2,
            "SRV-2",
            "Outro serviço fictício",
            "un",
            "3",
            "5",
        ),
    )
    .await;
    run(&mut tx, &invite_sql(&p, &d, q, v1, d.p1, d.s1, d.buyer)).await;
    run(&mut tx, &change_sql(&d, q, "state='open',deadline_at=clock_timestamp()+interval '2 days',opened_at=clock_timestamp()", 1, d.buyer)).await;
    tx.commit().await.unwrap();
    // O prazo passa com a cotação ainda aberta: o fornecedor não envia mais.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET deadline_at=clock_timestamp()-interval '1 minute' WHERE id='{q}'; COMMIT")).await;
    let mut tx = scoped(&store, t, d.s1).await;
    let late = proposal_sql(
        &p,
        &d,
        q,
        v1,
        Uuid::new_v4(),
        1,
        "supplier",
        "35.00",
        &[(i1, "quoted", "10", "20.00"), (i2, "quoted", "5", "15.00")],
        d.s1,
    );
    assert_eq!(
        code(refusal(&mut tx, &late).await).as_deref(),
        Some("42501"),
        "proposta depois do prazo"
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET deadline_at=clock_timestamp()+interval '2 days' WHERE id='{q}'; COMMIT")).await;
    let mut tx = scoped(&store, t, d.s1).await;
    run(
        &mut tx,
        &proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "supplier",
            "35.00",
            &[(i1, "quoted", "10", "20.00"), (i2, "quoted", "5", "15.00")],
            d.s1,
        ),
    )
    .await;
    tx.commit().await.unwrap();
    let comparison = "d".repeat(64);
    let mut tx = scoped(&store, t, d.buyer).await;
    run(
        &mut tx,
        &change_sql(
            &d,
            q,
            "state='closed',closed_at=clock_timestamp()",
            2,
            d.buyer,
        ),
    )
    .await;
    run(
        &mut tx,
        &change_sql(
            &d,
            q,
            &format!(
                "comparison_hash='{comparison}',comparison_by='{}',comparison_at=clock_timestamp()",
                d.buyer
            ),
            3,
            d.buyer,
        ),
    )
    .await;
    tx.commit().await.unwrap();
    let decision = |actor: Uuid| {
        format!(
            "INSERT INTO canteiro.quotation_decisions(tenant_id,id,request_id,budget_id,proposal_id,comparison_hash,amount,criteria,reasons,single_reason,proposed_by) VALUES('{t}','{}','{q}','{b}','{a1}','{comparison}',35.00,ARRAY['price'],'Proposta fictícia completa','Só um fornecedor fictício respondeu','{actor}')",
            Uuid::new_v4()
        )
    };
    let mut first = scoped(&store, t, d.buyer).await;
    let mut second = scoped(&store, t, second_buyer).await;
    run(&mut first, &decision(d.buyer)).await;
    let late = decision(second_buyer);
    let racing = tokio::spawn(async move {
        let result = sqlx::raw_sql(sqlx::AssertSqlSafe(late))
            .execute(&mut *second.tx)
            .await;
        result.err().and_then(|e| {
            e.as_database_error()
                .and_then(|d| d.code().map(|c| c.into_owned()))
        })
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    first.commit().await.unwrap();
    assert_eq!(racing.await.unwrap().as_deref(), Some("23505"));
    let live: i64 = sqlx::query_scalar("SELECT count(*) FROM canteiro.quotation_decisions WHERE request_id=$1 AND state IN ('pending','approved')").bind(q).fetch_one(&fixture.admin).await.unwrap();
    assert_eq!(live, 1);
    // Revisão 022, I3: quem criou a cotação e confirmou a comparação não aprova a escolha
    // proposta por outra pessoa, mesmo com vínculo próprio e alçada; quem não fez nada
    // disso aprova.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_decisions SET proposed_by='{second_buyer}' WHERE request_id='{q}' AND state='pending'; COMMIT")).await;
    let dec: Uuid = sqlx::query_scalar(
        "SELECT id FROM canteiro.quotation_decisions WHERE request_id=$1 AND state='pending'",
    )
    .bind(q)
    .fetch_one(&fixture.admin)
    .await
    .unwrap();
    let own_grant = Uuid::new_v4();
    admin_sql(
        &fixture,
        &role_grant(
            t,
            own_grant,
            b,
            d.buyer,
            "approver",
            "'view','approve_supplier_selection'",
            "1000",
            p.owner,
        ),
    )
    .await;
    let approve = |actor: Uuid, grant: Uuid| {
        format!(
            "UPDATE canteiro.quotation_decisions SET state='approved',decision_grant_id='{grant}',decision_grant_version=1,decided_by='{actor}',version=version+1 WHERE id='{dec}' AND version=1"
        )
    };
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        code(refusal(&mut tx, &approve(d.buyer, own_grant)).await).as_deref(),
        Some("42501"),
        "quem criou e confirmou não aprova"
    );
    drop(tx);
    let mut tx = scoped(&store, t, d.chooser).await;
    run(&mut tx, &approve(d.chooser, d.chooser_grant)).await;
    tx.commit().await.unwrap();
    fixture.cleanup().await;
}

/// Revisão 022 no banco: o lacre vale até o encerramento efetivo, também em cotação
/// cancelada ou substituída antes dele (B1); encerramento não é forjado fora da transição
/// (B1); quem responde por fornecedor não vira administrador, gestor do orçamento nem
/// recebe permissão de cadastros, e perde a leitura se ganhar algo disso por fora (I4).
#[tokio::test]
#[ignore = "requer PostgreSQL real local e CANTEIRO_TEST_DATABASE_URL"]
async fn seal_holds_until_closing_and_supplier_conditions_hold_on_every_read() {
    let fixture = Fixture::ready().await;
    let database = fixture.database(limits()).await;
    let store = AuthStore::new(database.clone());
    let p = plant(&fixture, &store, "Cotacao D").await;
    let d = desk(&fixture, &store, &p).await;
    let t = d.t;
    let hash = scope_hash(&fixture, &d).await;
    let q = Uuid::new_v4();
    let (i1, i2, v1, a1) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = scoped(&store, t, d.buyer).await;
    run(&mut tx, &request_sql(&p, &d, q, &hash, d.buyer)).await;
    for sql in [
        item_sql(
            &p,
            &d,
            q,
            i1,
            d.srv1,
            1,
            "SRV-1",
            "Serviço fictício",
            "m²",
            "2",
            "10",
        ),
        item_sql(
            &p,
            &d,
            q,
            i2,
            d.srv2,
            2,
            "SRV-2",
            "Outro serviço fictício",
            "un",
            "3",
            "5",
        ),
        invite_sql(&p, &d, q, v1, d.p1, d.s1, d.buyer),
        invite_sql(&p, &d, q, Uuid::new_v4(), d.p2, d.s2, d.buyer),
        change_sql(
            &d,
            q,
            "state='open',deadline_at=clock_timestamp()+interval '2 days',opened_at=clock_timestamp()",
            1,
            d.buyer,
        ),
    ] {
        run(&mut tx, &sql).await;
    }
    tx.commit().await.unwrap();
    let mut tx = scoped(&store, t, d.s1).await;
    run(
        &mut tx,
        &proposal_sql(
            &p,
            &d,
            q,
            v1,
            a1,
            1,
            "supplier",
            "35.00",
            &[(i1, "quoted", "10", "20.00"), (i2, "quoted", "5", "15.00")],
            d.s1,
        ),
    )
    .await;
    tx.commit().await.unwrap();

    // Quem conduz não grava encerramento sem encerrar nem encerra antes do prazo com convite
    // sem resposta.
    let mut tx = scoped(&store, t, d.buyer).await;
    for set in [
        "closed_at=clock_timestamp()",
        "state='closed',closed_at=clock_timestamp()",
    ] {
        assert_eq!(
            code(refusal(&mut tx, &change_sql(&d, q, set, 2, d.buyer)).await).as_deref(),
            Some("42501"),
            "{set}"
        );
    }
    drop(tx);

    // Cancelada ou substituída antes do encerramento: continua lacrada para quem conduz e
    // para quem aprova; o fornecedor lê a própria proposta.
    for (state, extra) in [
        ("cancelled", ",cancel_reason='Cancelada antes do prazo'"),
        ("superseded", ",cancel_reason=NULL"),
    ] {
        admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET state='{state}'{extra} WHERE id='{q}'; COMMIT")).await;
        for actor in [d.buyer, d.chooser] {
            let mut tx = scoped(&store, t, actor).await;
            for table in ["quotation_proposals", "quotation_proposal_lines"] {
                assert_eq!(
                    count(&mut tx, &format!("SELECT count(*) FROM canteiro.{table}")).await,
                    0,
                    "{state} {table}"
                );
            }
            assert_eq!(
                count(
                    &mut tx,
                    &format!("SELECT count(*) FROM canteiro.quotation_receipts('{q}')")
                )
                .await,
                1,
                "{state}"
            );
        }
        let mut tx = scoped(&store, t, d.s1).await;
        assert_eq!(
            count(
                &mut tx,
                "SELECT count(*) FROM canteiro.quotation_proposal_lines"
            )
            .await,
            2
        );
    }
    // Só o encerramento efetivo abre.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET state='closed',closed_at=clock_timestamp() WHERE id='{q}'; COMMIT")).await;
    let mut tx = scoped(&store, t, d.buyer).await;
    assert_eq!(
        count(
            &mut tx,
            "SELECT count(*) FROM canteiro.quotation_proposal_lines"
        )
        .await,
        2
    );
    drop(tx);
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; UPDATE canteiro.quotation_requests SET state='open',closed_at=NULL WHERE id='{q}'; COMMIT")).await;

    // I4: promoções recusadas no banco.
    for (sql, expected) in [
        (
            format!(
                "UPDATE canteiro.organization_members SET role='administrator' WHERE tenant_id='{t}' AND user_id='{}'",
                d.s1
            ),
            "Esta pessoa respondeu por um fornecedor numa cotação que ainda vale e não vira administradora.",
        ),
        (
            format!(
                "INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{t}','{}','parties_view','Concessão fictícia indevida','{}')",
                d.s1, p.owner
            ),
            "Esta pessoa responde por um fornecedor numa cotação em andamento e não recebe permissão de cadastros.",
        ),
        (
            format!(
                "INSERT INTO canteiro.budget_managers(tenant_id,budget_id,user_id,added_by) VALUES('{t}','{}','{}','{}')",
                p.budget, d.s1, p.owner
            ),
            "Esta pessoa responde por um fornecedor numa cotação deste orçamento e não vira gestora dele.",
        ),
    ] {
        // Na empresa e em nome do administrador, como a aplicação grava; as demais regras
        // aceitariam a mudança, e só a regra de quem responde a recusa.
        let mut admin = fixture.admin.begin().await.unwrap();
        sqlx::query("SELECT set_config('canteiro.tenant_id', $1, true), set_config('canteiro.actor_id', $2, true)")
            .bind(t.to_string())
            .bind(p.owner.to_string())
            .execute(&mut *admin)
            .await
            .unwrap();
        let found = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&mut *admin)
            .await
            .expect_err(&sql);
        drop(admin);
        let db = found.as_database_error().unwrap();
        assert_eq!(
            (db.code().as_deref(), db.message()),
            (Some("23514"), expected),
            "{sql}"
        );
    }
    // Permissão gravada por fora do gatilho: o fornecedor deixa de ler e de agir.
    admin_sql(&fixture, &format!("BEGIN; SET LOCAL session_replication_role = replica; INSERT INTO canteiro.organization_capabilities(tenant_id,user_id,capability,reason,granted_by) VALUES('{t}','{}','parties_view','Concessão fictícia indevida','{}'); COMMIT", d.s1, p.owner)).await;
    let mut tx = scoped(&store, t, d.s1).await;
    for table in [
        "quotation_requests",
        "quotation_invitations",
        "quotation_items",
        "quotation_proposals",
    ] {
        assert_eq!(
            count(&mut tx, &format!("SELECT count(*) FROM canteiro.{table}")).await,
            0,
            "{table}"
        );
    }
    assert_eq!(
        code(
            refusal(
                &mut tx,
                &format!("UPDATE canteiro.quotation_proposals SET state='withdrawn',state_by='{}' WHERE id='{a1}'", d.s1)
            )
            .await
        ),
        None,
        "sem ver, a retirada não alcança linha"
    );
    drop(tx);
    let state: String =
        sqlx::query_scalar("SELECT state FROM canteiro.quotation_proposals WHERE id=$1")
            .bind(a1)
            .fetch_one(&fixture.admin)
            .await
            .unwrap();
    assert_eq!(state, "submitted");
}
