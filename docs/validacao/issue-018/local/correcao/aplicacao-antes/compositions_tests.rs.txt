//! Issue 17: composições, insumos, BDI e incidências com base isolada e papéis reais.
//! Cobre os cinco critérios de aceite, custo informado, dois conjuntos de parâmetros,
//! histórico preservado, publicação por outra pessoa (também com as duas permissões),
//! empresa errada, acesso direto por identificador, versão antiga, chave repetida e
//! reaproveitada, corrida entre revisoras e entre dois rascunhos que formariam ciclo,
//! permissão e vínculo perdidos, e dados pessoais escondidos de quem só consulta.
use super::*;
use crate::auth::organizations::CompositionQuery;
use canteiro_contracts::compositions::*;
use canteiro_domain::composition::{ApplyMode, ComponentCategory, CompositionKind, PriceBasis};

const CSV: &str = "codigo;descricao;categoria;unidade;preco_unitario\n\
SRV-01;Serviço fictício base;servico;m²;100,00\n\
MAT-01;Cimento fictício;material;kg;0,50\n\
PED-01;Pedreiro fictício;mao_de_obra;h;20,00\n\
CAM-01;Caminhão fictício;transporte;t·km;2,00\n\
SEM-01;Item fictício sem preço;material;kg;\n";

fn none() -> CompositionQuery {
    CompositionQuery::default()
}
fn open(id: &str) -> CompositionQuery {
    CompositionQuery {
        composition: Some(id.into()),
        ..CompositionQuery::default()
    }
}
fn params(bdi: &str, discount: &str, charges: &str) -> ParameterInput {
    ParameterInput {
        base_month: "2026-03".into(),
        reference_label: "Tabela fictícia própria".into(),
        reference_salary: "2.200,00".into(),
        hours_per_month: "220".into(),
        charges_percent: charges.into(),
        charges_mode: Some(if charges.is_empty() {
            ApplyMode::Incorporated
        } else {
            ApplyMode::Apply
        }),
        bdi_percent: bdi.into(),
        bdi_mode: Some(ApplyMode::Apply),
        discount_percent: discount.into(),
        equipment_interest_percent: String::new(),
    }
}
fn item(code: &str, coefficient: &str) -> ComponentInput {
    ComponentInput {
        kind: Some(ComponentKind::Item),
        item_code: code.into(),
        coefficient: coefficient.into(),
        ..ComponentInput::default()
    }
}
fn child(code: &str, coefficient: &str) -> ComponentInput {
    ComponentInput {
        kind: Some(ComponentKind::Child),
        child_code: code.into(),
        coefficient: coefficient.into(),
        ..ComponentInput::default()
    }
}
fn incidence(rate: &str, positions: &[u32]) -> ComponentInput {
    ComponentInput {
        kind: Some(ComponentKind::Incidence),
        rate: rate.into(),
        base_positions: positions.to_vec(),
        ..ComponentInput::default()
    }
}
fn formula(edition: &str, components: Vec<ComponentInput>) -> DraftInput {
    DraftInput {
        edition_id: edition.into(),
        components,
        ..DraftInput::default()
    }
}

impl Fixture {
    async fn cctx(&self, p: &Person) -> CompositionsContext {
        let s = self.current_scope(p).await;
        CompositionsContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn cstate(
        &self,
        p: &Person,
        query: &CompositionQuery,
    ) -> Result<CompositionsState, AuthError> {
        self.service
            .compositions_context(&p.token, query)
            .await
            .map(|r| r.state)
    }
    async fn cx(
        &self,
        p: &Person,
        c: CompositionCommand,
    ) -> Result<CompositionsResponse, AuthError> {
        self.service
            .compositions_execute(&p.token, c, Some(Uuid::new_v4()), &none())
            .await
    }
    async fn c_detail(&self, p: &Person, id: &str) -> CompositionDetail {
        self.cstate(p, &open(id))
            .await
            .unwrap()
            .composition
            .unwrap()
    }
    /// Conjunto preparado por p e publicado por r.
    async fn c_set(&self, t: &Team, name: &str, values: ParameterInput) -> String {
        let context = self.cctx(&t.prep).await;
        let id = self
            .cx(
                &t.prep,
                CompositionCommand::CreateParameterSet {
                    context,
                    name: name.into(),
                    parameters: values,
                },
            )
            .await
            .unwrap()
            .subject
            .unwrap();
        self.c_publish_set(&t.rev, &id).await.unwrap();
        id
    }
    async fn c_publish_set(&self, p: &Person, id: &str) -> Result<CompositionsResponse, AuthError> {
        let state = self.cstate(p, &none()).await.unwrap();
        let set = state.parameter_sets.iter().find(|s| s.id == id).unwrap();
        let draft = set.revisions.iter().find(|r| r.status == "draft").unwrap();
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::PublishParameterRevision {
                context,
                set_id: id.into(),
                revision: draft.revision,
                expected_version: draft.version,
            },
        )
        .await
    }
    async fn c_composition(&self, p: &Person, code: &str, edition: &str) -> String {
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::CreateComposition {
                context,
                code: code.into(),
                description: format!("Serviço fictício {code}"),
                unit: "m²".into(),
                kind: Some(CompositionKind::Service),
                edition_id: edition.into(),
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn c_save(
        &self,
        p: &Person,
        id: &str,
        draft: DraftInput,
    ) -> Result<CompositionsResponse, AuthError> {
        let d = self.c_detail(p, id).await;
        let r = d.revisions.iter().find(|r| r.status == "draft").unwrap();
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::SaveDraft {
                context,
                composition_id: id.into(),
                revision: r.revision,
                expected_version: r.version,
                draft,
            },
        )
        .await
    }
    async fn c_publish_composition(
        &self,
        p: &Person,
        id: &str,
    ) -> Result<CompositionsResponse, AuthError> {
        let d = self.c_detail(p, id).await;
        let r = d.revisions.iter().find(|r| r.status == "draft").unwrap();
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::PublishRevision {
                context,
                composition_id: id.into(),
                revision: r.revision,
                expected_version: r.version,
            },
        )
        .await
    }
    async fn c_derive(&self, p: &Person, id: &str) -> Result<CompositionsResponse, AuthError> {
        let d = self.c_detail(p, id).await;
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::DeriveRevision {
                context,
                composition_id: id.into(),
                expected_version: d.version,
            },
        )
        .await
    }
    /// Equipe da issue 16 com catálogo disponibilizado e conversão kg/t do cimento.
    async fn pricing_team(&self, label: &str) -> (Team, String) {
        let t = self.catalog_team(label).await;
        let catalog = self
            .new_catalog(&t.prep, "Base fictícia de composições")
            .await;
        let edition = self.published(&t, &catalog, "2026-03", CSV).await;
        let context = self.kctx(&t.prep).await;
        self.kx(
            &t.prep,
            canteiro_contracts::catalogs::CatalogCommand::RegisterConversion {
                context,
                catalog_id: catalog,
                code: "MAT-01".into(),
                from_unit: MeasureUnit::Kilogram,
                to_unit: MeasureUnit::Tonne,
                factor: "1000".into(),
                justification: "Uma tonelada tem mil quilos".into(),
            },
        )
        .await
        .unwrap();
        (t, edition)
    }
}

fn price<'a>(r: &'a RevisionView, set: &str) -> &'a PriceView {
    r.prices.iter().find(|p| p.set_id == set).unwrap()
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn composition_price_cycle_incidence_unit_and_ranges_follow_the_policy() {
    let f = Fixture::new(8).await;
    let (t, edition) = f.pricing_team("cmp-a").await;
    // C1: custo 100, BDI 20% e desconto 10% resultam PU 108.
    let base = f
        .c_set(&t, "Base fictícia BDI 20", params("20", "10", ""))
        .await;
    let a = f.c_composition(&t.prep, "A", &edition).await;
    f.c_save(&t.prep, &a, formula(&edition, vec![item("SRV-01", "1")]))
        .await
        .unwrap();
    // Quem preparou não publica, nem tendo também a permissão de revisão.
    f.kgrant(&t.admin, &t.prep, CatalogCapability::Review).await;
    assert_eq!(
        f.c_publish_composition(&t.prep, &a)
            .await
            .unwrap_err()
            .code(),
        "composition_segregation"
    );
    let published = f.c_publish_composition(&t.rev, &a).await.unwrap();
    assert!(
        published.message.contains("PU R$ 108,000000"),
        "{}",
        published.message
    );
    let d = f.c_detail(&t.viewer, &a).await;
    let r1 = &d.revisions[0];
    let p = price(r1, &base);
    assert!(p.recorded && p.unit_price == "108.000000", "{p:?}");
    assert_eq!(p.groups[0].label, "Serviço");
    let stored: String = sqlx::query_scalar(
        "SELECT unit_price::text FROM canteiro.composition_calculations WHERE composition_id=$1",
    )
    .bind(Uuid::parse_str(&a).unwrap())
    .fetch_one(&f.admin)
    .await
    .unwrap();
    assert_eq!(stored, "108.000000");
    // Quem só consulta não vê quem preparou nem quem publicou.
    assert!(!r1.author_text.contains('@'), "{}", r1.author_text);
    assert!(
        f.c_detail(&t.rev, &a).await.revisions[0]
            .author_text
            .contains('@')
    );

    // C2: B usa A; A passar a usar B é recusado com o caminho do ciclo.
    let b = f.c_composition(&t.prep, "B", &edition).await;
    f.c_save(&t.prep, &b, formula(&edition, vec![child("A", "2")]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &b).await.unwrap();
    let pb = price(&f.c_detail(&t.viewer, &b).await.revisions[0], &base).clone();
    assert_eq!(pb.direct_cost, "200.000000");
    assert_eq!(pb.unit_price, "216.000000");
    f.c_derive(&t.prep, &a).await.unwrap();
    let cycle = f
        .c_save(
            &t.prep,
            &a,
            formula(&edition, vec![item("SRV-01", "1"), child("B", "1")]),
        )
        .await
        .unwrap_err();
    assert_eq!(cycle.code(), "composition_cycle");
    assert!(cycle.message().contains("A → B → A"), "{}", cycle.message());
    let self_ref = f
        .c_save(&t.prep, &a, formula(&edition, vec![child("A", "1")]))
        .await
        .unwrap_err();
    assert!(
        self_ref.message().contains("A → A"),
        "{}",
        self_ref.message()
    );

    // C3: incidência de 10% sobre a base 100 gera 10; a própria linha na base é recusada.
    let c = f.c_composition(&t.prep, "C", &edition).await;
    let own = f
        .c_save(
            &t.prep,
            &c,
            formula(
                &edition,
                vec![item("SRV-01", "1"), incidence("10", &[1, 2])],
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(own.code(), "invalid_input");
    assert!(own.message().contains("própria"), "{}", own.message());
    f.c_save(
        &t.prep,
        &c,
        formula(&edition, vec![item("SRV-01", "1"), incidence("10", &[1])]),
    )
    .await
    .unwrap();
    f.c_publish_composition(&t.rev, &c).await.unwrap();
    let pc = price(&f.c_detail(&t.viewer, &c).await.revisions[0], &base).clone();
    assert_eq!(pc.direct_cost, "110.000000");
    let inc = pc.groups.iter().find(|g| g.label == "Incidência").unwrap();
    assert_eq!(inc.lines[0].value_text, "R$ 10,000000");

    // C4: unidade diferente só com conversão registrada; a memória mostra o fator.
    let u = f.c_composition(&t.prep, "U", &edition).await;
    let tonne = ComponentInput {
        line_unit: "t".into(),
        ..item("MAT-01", "0,002")
    };
    f.c_save(&t.prep, &u, formula(&edition, vec![tonne.clone()]))
        .await
        .unwrap();
    let preview = f.c_detail(&t.prep, &u).await;
    let line = &price(&preview.revisions[0], &base).groups[0].lines[0];
    assert!(line.conversion.is_some(), "{line:?}");
    assert_eq!(price(&preview.revisions[0], &base).direct_cost, "1.000000");
    let mismatch = f
        .c_save(
            &t.prep,
            &u,
            formula(
                &edition,
                vec![ComponentInput {
                    line_unit: "m³".into(),
                    ..item("MAT-01", "1")
                }],
            ),
        )
        .await
        .unwrap_err();
    assert!(
        mismatch.message().contains("conversão"),
        "{}",
        mismatch.message()
    );
    // H1: nova revisão de A com outro coeficiente não muda o cálculo publicado de A.
    let before: (String, Vec<u8>) = sqlx::query_as("SELECT memory::text, input_hash FROM canteiro.composition_calculations WHERE composition_id=$1 AND revision=1")
        .bind(Uuid::parse_str(&a).unwrap())
        .fetch_one(&f.admin)
        .await
        .unwrap();
    f.c_save(&t.prep, &a, formula(&edition, vec![item("SRV-01", "1,2")]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &a).await.unwrap();
    let after: (String, Vec<u8>) = sqlx::query_as("SELECT memory::text, input_hash FROM canteiro.composition_calculations WHERE composition_id=$1 AND revision=1")
        .bind(Uuid::parse_str(&a).unwrap())
        .fetch_one(&f.admin)
        .await
        .unwrap();
    assert_eq!(before, after);
    let d = f.c_detail(&t.viewer, &a).await;
    let r2 = d.revisions.iter().find(|r| r.revision == 2).unwrap();
    let r1 = d.revisions.iter().find(|r| r.revision == 1).unwrap();
    assert_eq!(price(r2, &base).unit_price, "129.600000");
    assert_eq!(price(r1, &base).unit_price, "108.000000");
    assert_eq!(r1.status, "superseded");
    // B continua fixada na revisão 1 de A até receber nova revisão.
    let pb2 = price(&f.c_detail(&t.viewer, &b).await.revisions[0], &base).clone();
    assert_eq!(pb2.unit_price, "216.000000");
    assert!(
        f.c_detail(&t.viewer, &a)
            .await
            .dependents
            .iter()
            .any(|u| u.text.starts_with("B:"))
    );

    // C5: desconto 150%, coeficiente negativo e custo informado negativo são recusados.
    let sets_before = f
        .kcount("SELECT count(*) FROM canteiro.pricing_parameter_sets")
        .await;
    let context = f.cctx(&t.prep).await;
    let over = f
        .cx(
            &t.prep,
            CompositionCommand::CreateParameterSet {
                context,
                name: "Desconto inválido".into(),
                parameters: params("20", "150", ""),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(over.code(), "invalid_input");
    assert!(over.message().contains("Nada foi gravado"));
    assert_eq!(
        f.kcount("SELECT count(*) FROM canteiro.pricing_parameter_sets")
            .await,
        sets_before
    );
    let n = f.c_composition(&t.prep, "N", &edition).await;
    let negative = f
        .c_save(&t.prep, &n, formula(&edition, vec![item("SRV-01", "-1")]))
        .await
        .unwrap_err();
    assert_eq!(negative.code(), "invalid_input");
    let informed_negative = f
        .c_save(
            &t.prep,
            &n,
            DraftInput {
                edition_id: edition.clone(),
                informed: true,
                informed_cost: "-5".into(),
                informed_basis: Some(PriceBasis::DirectCost),
                informed_origin: "Cotação fictícia 12".into(),
                ..DraftInput::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(informed_negative.code(), "invalid_input");
    // Desconto 100% identifica item gratuito; dois conjuntos dão preços distintos.
    let free = f.c_set(&t, "Doação fictícia", params("0", "100", "")).await;
    let d = f.c_detail(&t.viewer, &c).await;
    let pf = price(&d.revisions[0], &free);
    assert!(
        pf.free && pf.unit_price == "0.000000" && pf.recorded,
        "{pf:?}"
    );
    assert_eq!(price(&d.revisions[0], &base).unit_price, "118.800000");

    // ORC14: custo informado substitui a fórmula e a origem aparece.
    f.c_save(
        &t.prep,
        &n,
        DraftInput {
            edition_id: edition.clone(),
            informed: true,
            informed_cost: "50".into(),
            informed_basis: Some(PriceBasis::DirectCost),
            informed_origin: "Cotação fictícia 12".into(),
            components: vec![item("SRV-01", "3")],
            ..DraftInput::default()
        },
    )
    .await
    .unwrap();
    f.c_publish_composition(&t.rev, &n).await.unwrap();
    let rn = f.c_detail(&t.viewer, &n).await.revisions[0].clone();
    assert!(
        rn.informed_text
            .as_deref()
            .is_some_and(|v| v.contains("Cotação fictícia 12"))
    );
    let pn = price(&rn, &base);
    assert_eq!(pn.direct_cost, "50.000000");
    assert_eq!(pn.unit_price, "54.000000");
    assert!(pn.groups.iter().flat_map(|g| &g.lines).all(|l| !l.counted));
    // Item sem preço não vira zero: o rascunho é recusado.
    let m = f.c_composition(&t.prep, "M", &edition).await;
    let missing = f
        .c_save(&t.prep, &m, formula(&edition, vec![item("SEM-01", "1")]))
        .await
        .unwrap_err();
    assert!(
        missing.message().contains("não tem preço"),
        "{}",
        missing.message()
    );
    // ORC17: arquivar A, usada por B, é recusado listando os usos.
    let d = f.c_detail(&t.prep, &a).await;
    let context = f.cctx(&t.prep).await;
    let used = f
        .cx(
            &t.prep,
            CompositionCommand::Archive {
                context,
                composition_id: a.clone(),
                expected_version: d.version,
                reason: "Serviço substituído por outro".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(used.code(), "composition_in_use");
    assert!(
        used.message().contains("B: revisão 1"),
        "{}",
        used.message()
    );
    // Auditoria da publicação e da política.
    assert!(
        f.kcount(&format!(
            "SELECT count(*) FROM canteiro.audit_events WHERE action='composition_published' AND entity_id='{a}'"
        ))
        .await
            == 2
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn composition_commands_check_company_identifier_version_key_race_and_lost_access() {
    let f = Fixture::new(10).await;
    let (t, edition) = f.pricing_team("cmp-b").await;
    let (other, other_edition) = f.pricing_team("cmp-c").await;
    let outsider = f.person("cmp-b-sem-permissao", true).await;
    f.join_access_company(&t.admin, &outsider, &t.company).await;
    let a = f.c_composition(&t.prep, "A", &edition).await;
    // Empresa errada, sem permissão e identificador inexistente: a mesma resposta.
    for (p, query) in [
        (&other.viewer, open(&a)),
        (&outsider, open(&a)),
        (&t.viewer, open(&Uuid::new_v4().to_string())),
        (&t.viewer, open("nao-e-identificador")),
    ] {
        assert_eq!(
            f.cstate(p, &query).await.unwrap_err().code(),
            "composition_unavailable"
        );
    }
    let plain = f.cstate(&outsider, &none()).await.unwrap();
    assert!(!plain.permissions.view && plain.compositions.is_empty());
    // Comando com identificador e edição de outra empresa, a partir da própria empresa.
    let context = f.cctx(&other.prep).await;
    let foreign = f
        .cx(
            &other.prep,
            CompositionCommand::SaveDraft {
                context,
                composition_id: a.clone(),
                revision: 1,
                expected_version: 1,
                draft: formula(&other_edition, vec![item("SRV-01", "1")]),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(foreign.code(), "composition_unavailable");
    let context = f.cctx(&other.prep).await;
    let foreign_edition = f
        .cx(
            &other.prep,
            CompositionCommand::CreateComposition {
                context,
                code: "X".into(),
                description: "Com edição alheia".into(),
                unit: "m²".into(),
                kind: Some(CompositionKind::Service),
                edition_id: edition.clone(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(foreign_edition.code(), "invalid_input");
    // Quem consulta não prepara; quem prepara sem revisão não publica.
    let context = f.cctx(&t.viewer).await;
    assert_eq!(
        f.cx(
            &t.viewer,
            CompositionCommand::CreateParameterSet {
                context,
                name: "Sem permissão".into(),
                parameters: params("20", "0", ""),
            }
        )
        .await
        .unwrap_err()
        .code(),
        "composition_manage_denied"
    );
    f.c_save(&t.prep, &a, formula(&edition, vec![item("SRV-01", "1")]))
        .await
        .unwrap();
    assert_eq!(
        f.c_publish_composition(&t.prep, &a)
            .await
            .unwrap_err()
            .code(),
        "composition_review_denied"
    );
    // Versão antiga, contexto antigo, chave repetida e chave com outro conteúdo.
    let d = f.c_detail(&t.prep, &a).await;
    let r = &d.revisions[0];
    let context = f.cctx(&t.prep).await;
    let save = |version: i64, coefficient: &str| CompositionCommand::SaveDraft {
        context: context.clone(),
        composition_id: a.clone(),
        revision: r.revision,
        expected_version: version,
        draft: formula(&edition, vec![item("SRV-01", coefficient)]),
    };
    assert_eq!(
        f.cx(&t.prep, save(r.version - 1, "2"))
            .await
            .unwrap_err()
            .code(),
        "version_conflict"
    );
    let key = Uuid::new_v4();
    let first = f
        .service
        .compositions_execute(&t.prep.token, save(r.version, "2"), Some(key), &none())
        .await
        .unwrap();
    assert!(!first.replayed);
    let again = f
        .service
        .compositions_execute(&t.prep.token, save(r.version, "2"), Some(key), &none())
        .await
        .unwrap();
    assert!(again.replayed && again.subject == first.subject);
    let reused = f
        .service
        .compositions_execute(&t.prep.token, save(r.version, "3"), Some(key), &none())
        .await
        .unwrap_err();
    assert_eq!(reused.code(), "operation_key_reused");
    assert!(
        f.service
            .compositions_execute(&t.prep.token, save(r.version, "2"), None, &none())
            .await
            .unwrap_err()
            .code()
            == "operation_key_required"
    );
    assert_eq!(
        f.kcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='composition_draft_saved' AND entity_id='{a}'")).await,
        2
    );
    let stale = CompositionsContext {
        context_version: context.context_version - 1,
        ..context.clone()
    };
    assert_eq!(
        f.cx(
            &t.prep,
            CompositionCommand::DeriveRevision {
                context: stale,
                composition_id: a.clone(),
                expected_version: d.version,
            }
        )
        .await
        .unwrap_err()
        .code(),
        "context_changed"
    );
    // Duas revisoras publicam ao mesmo tempo: uma vence, a outra recebe conflito.
    let third = f.person("cmp-b-terceira", true).await;
    f.join_access_company(&t.admin, &third, &t.company).await;
    f.kgrant(&t.admin, &third, CatalogCapability::Review).await;
    let (x, y) = tokio::join!(
        f.c_publish_composition(&t.rev, &a),
        f.c_publish_composition(&third, &a)
    );
    let codes: Vec<&str> = [&x, &y]
        .iter()
        .map(|r| r.as_ref().map_or_else(|e| e.code(), |_| "ok"))
        .collect();
    assert_eq!(codes.iter().filter(|c| **c == "ok").count(), 1, "{codes:?}");
    assert!(codes.contains(&"version_conflict"), "{codes:?}");
    assert_eq!(f.kcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='composition_published' AND entity_id='{a}'")).await, 1);
    // Dois rascunhos salvos ao mesmo tempo que formariam ciclo: um passa, o outro não.
    let b = f.c_composition(&t.prep, "B", &edition).await;
    f.c_save(&t.prep, &b, formula(&edition, vec![item("SRV-01", "1")]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &b).await.unwrap();
    f.c_derive(&t.prep, &a).await.unwrap();
    f.c_derive(&t.prep, &b).await.unwrap();
    let second = f.person("cmp-b-segunda", true).await;
    f.join_access_company(&t.admin, &second, &t.company).await;
    f.kgrant(&t.admin, &second, CatalogCapability::Manage).await;
    let (x, y) = tokio::join!(
        f.c_save(&t.prep, &a, formula(&edition, vec![child("B", "1")])),
        f.c_save(&second, &b, formula(&edition, vec![child("A", "1")]))
    );
    let codes: Vec<&str> = [&x, &y]
        .iter()
        .map(|r| r.as_ref().map_or_else(|e| e.code(), |_| "ok"))
        .collect();
    assert_eq!(codes.iter().filter(|c| **c == "ok").count(), 1, "{codes:?}");
    assert!(
        codes
            .iter()
            .any(|c| ["composition_cycle", "composition_refused"].contains(c)),
        "{codes:?}"
    );
    // Permissão retirada: nada de publicar nem consultar.
    let context = f.kctx(&t.admin).await;
    f.kx(
        &t.admin,
        canteiro_contracts::catalogs::CatalogCommand::SetCapability {
            context,
            user_id: t.rev.id.to_string(),
            capability: CatalogCapability::Review,
            granted: false,
            reason: "Saiu da equipe de orçamento".into(),
        },
    )
    .await
    .unwrap();
    let open_draft = f
        .c_detail(&t.prep, &a)
        .await
        .revisions
        .into_iter()
        .find(|r| r.status == "draft")
        .unwrap();
    let context = f.cctx(&t.rev).await;
    assert_eq!(
        f.cx(
            &t.rev,
            CompositionCommand::PublishRevision {
                context,
                composition_id: a.clone(),
                revision: open_draft.revision,
                expected_version: open_draft.version,
            }
        )
        .await
        .unwrap_err()
        .code(),
        "composition_review_denied"
    );
    assert_eq!(
        f.cstate(&t.rev, &open(&a)).await.unwrap_err().code(),
        "composition_unavailable"
    );
    // Vínculo encerrado: nada de composição, mesmo com a permissão ainda registrada.
    let before_removal = f.cctx(&third).await;
    let d = f.c_detail(&third, &a).await;
    let draft = d
        .revisions
        .iter()
        .find(|r| r.status == "draft")
        .unwrap()
        .clone();
    let members = f
        .kcount(&format!(
            "SELECT version FROM canteiro.organization_members WHERE user_id='{}'",
            third.id
        ))
        .await;
    f.execute(
        &t.admin,
        OrganizationCommand::RemoveMember {
            scope: f.current_scope(&t.admin).await,
            user_id: third.id.to_string(),
            member_version: members,
        },
    )
    .await
    .unwrap();
    let lost = f
        .cx(
            &third,
            CompositionCommand::PublishRevision {
                context: before_removal,
                composition_id: a.clone(),
                revision: draft.revision,
                expected_version: draft.version,
            },
        )
        .await
        .unwrap_err();
    assert!(
        [
            "access_denied",
            "context_changed",
            "organization_unavailable"
        ]
        .contains(&lost.code()),
        "{}",
        lost.code()
    );
    assert_eq!(
        f.kcount(&format!("SELECT count(*) FROM canteiro.composition_revisions WHERE composition_id='{a}' AND status='published'")).await,
        1
    );
}

impl Fixture {
    /// Nova revisão do conjunto, salva com outros valores por quem prepara.
    async fn c_revise_set(&self, p: &Person, id: &str, values: ParameterInput) {
        let state = self.cstate(p, &none()).await.unwrap();
        let set = state.parameter_sets.iter().find(|s| s.id == id).unwrap();
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::DeriveParameterRevision {
                context,
                set_id: id.into(),
                expected_version: set.version,
            },
        )
        .await
        .unwrap();
        let state = self.cstate(p, &none()).await.unwrap();
        let set = state.parameter_sets.iter().find(|s| s.id == id).unwrap();
        let draft = set.revisions.iter().find(|r| r.status == "draft").unwrap();
        let context = self.cctx(p).await;
        self.cx(
            p,
            CompositionCommand::SaveParameterDraft {
                context,
                set_id: id.into(),
                revision: draft.revision,
                expected_version: draft.version,
                parameters: values,
            },
        )
        .await
        .unwrap();
    }
}

/// Revisão independente da issue 17: I-3 (preço de venda recebe o desconto e 100% é
/// gratuito), I-5 (o cálculo registrado com a revisão anterior do conjunto continua
/// visível e a prévia identifica a revisão usada) e M-8 (composição usada como componente
/// fica na categoria do seu tipo, qualquer que seja a enviada).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn review_017_recorded_prices_selling_discount_and_child_category() {
    let f = Fixture::new(8).await;
    let (t, edition) = f.pricing_team("cmp-r").await;
    let s = f.c_set(&t, "Conjunto R", params("20", "10", "")).await;
    let free = f
        .c_set(&t, "Conjunto R gratuito", params("20", "100", ""))
        .await;
    // I-3: custo informado 200 como preço de venda; desconto 10% leva a 180.
    let v = f.c_composition(&t.prep, "V", &edition).await;
    f.c_save(
        &t.prep,
        &v,
        DraftInput {
            edition_id: edition.clone(),
            informed: true,
            informed_cost: "200".into(),
            informed_basis: Some(PriceBasis::SellingPrice),
            informed_origin: "Proposta fictícia de fornecedor".into(),
            ..DraftInput::default()
        },
    )
    .await
    .unwrap();
    f.c_publish_composition(&t.rev, &v).await.unwrap();
    let d = f.c_detail(&t.viewer, &v).await;
    let sale = d.revisions[0]
        .prices
        .iter()
        .find(|p| p.set_id == s && p.recorded)
        .unwrap();
    assert_eq!(sale.unit_price, "180.000000", "{sale:?}");
    assert!(sale.discount_text.contains("10%"), "{}", sale.discount_text);
    let gift = d.revisions[0]
        .prices
        .iter()
        .find(|p| p.set_id == free && p.recorded)
        .unwrap();
    assert!(gift.free && gift.unit_price == "0.000000", "{gift:?}");

    // I-5: A rev. 1 calculada com S rev. 1 (108); A rev. 2 publicada; S rev. 2 (BDI 30%).
    let a = f.c_composition(&t.prep, "A", &edition).await;
    f.c_save(&t.prep, &a, formula(&edition, vec![item("SRV-01", "1")]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &a).await.unwrap();
    f.c_derive(&t.prep, &a).await.unwrap();
    f.c_save(&t.prep, &a, formula(&edition, vec![item("SRV-01", "2")]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &a).await.unwrap();
    f.c_revise_set(&t.prep, &s, params("30", "10", "")).await;
    f.c_publish_set(&t.rev, &s).await.unwrap();
    let d = f.c_detail(&t.viewer, &a).await;
    let r1 = d.revisions.iter().find(|r| r.revision == 1).unwrap();
    let old = r1
        .prices
        .iter()
        .find(|p| p.set_id == s && p.recorded)
        .expect("cálculo registrado com a revisão 1 do conjunto");
    assert_eq!(old.unit_price, "108.000000");
    assert!(old.set_label.contains("revisão 1"), "{}", old.set_label);
    let preview = r1
        .prices
        .iter()
        .find(|p| p.set_id == s && !p.recorded)
        .expect("prévia com a revisão 2 do conjunto");
    assert!(
        preview.set_label.contains("revisão 2"),
        "{}",
        preview.set_label
    );
    assert_eq!(preview.unit_price, "117.000000");
    let r2 = d.revisions.iter().find(|r| r.revision == 2).unwrap();
    let recorded: Vec<&str> = r2
        .prices
        .iter()
        .filter(|p| p.set_id == s && p.recorded)
        .map(|p| p.unit_price.as_str())
        .collect();
    assert_eq!(recorded, vec!["216.000000", "234.000000"]);

    // I-4: rascunho da revisão 3 de S com BDI 40% mostra o efeito antes de publicar.
    f.c_revise_set(&t.prep, &s, params("40", "10", "")).await;
    let state = f.cstate(&t.viewer, &none()).await.unwrap();
    let set = state.parameter_sets.iter().find(|x| x.id == s).unwrap();
    let draft = set.revisions.iter().find(|r| r.status == "draft").unwrap();
    let effect = draft.effects.iter().find(|e| e.code == "A").unwrap();
    assert_eq!(
        (
            effect.before.as_str(),
            effect.after.as_str(),
            effect.difference.as_str()
        ),
        ("R$ 234,000000", "R$ 252,000000", "R$ 18,000000"),
        "{effect:?}"
    );
    let d = f.c_detail(&t.viewer, &a).await;
    let cmp = d
        .comparisons
        .iter()
        .find(|c| c.draft)
        .expect("comparação com o rascunho");
    assert!(cmp.title.contains("rascunho da revisão 3"), "{}", cmp.title);
    let pu = cmp
        .lines
        .iter()
        .find(|l| l.field == "Preço unitário")
        .unwrap();
    assert_eq!(
        (pu.before.as_str(), pu.after.as_str()),
        ("R$ 234,000000", "R$ 252,000000")
    );
    // Nada foi registrado com o rascunho.
    assert_eq!(
        f.kcount(&format!("SELECT count(*) FROM canteiro.composition_calculations WHERE set_id='{s}' AND set_revision=3")).await,
        0
    );

    // M-8: a filha enviada como mão de obra fica na categoria Serviço.
    let m = f.c_composition(&t.prep, "M", &edition).await;
    let mut labor_child = child("A", "1");
    labor_child.category = Some(ComponentCategory::Labor);
    f.c_save(&t.prep, &m, formula(&edition, vec![labor_child]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &m).await.unwrap();
    let d = f.c_detail(&t.viewer, &m).await;
    let p = d.revisions[0]
        .prices
        .iter()
        .find(|p| p.set_id == s && p.recorded)
        .unwrap();
    let labels: Vec<&str> = p.groups.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, vec!["Serviço"]);
    assert_eq!(
        f.kcount(&format!("SELECT count(*) FROM canteiro.composition_components WHERE composition_id='{m}' AND category='service'")).await,
        1
    );
}

/// Revisão 018 da correção 017, M1: o hash das entradas é reproduzido a partir dos campos
/// documentados em P25 (versão 3), sem nenhum texto de apresentação. A composição B usa a
/// filha A (custo 100, revisão 1) e cimento em tonelada com a conversão registrada.
#[tokio::test]
#[ignore = "requer PostgreSQL local; use cargo xtask test-persistence"]
async fn review_018_input_hash_is_rebuilt_from_structured_fields() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let f = Fixture::new(8).await;
    let (t, edition) = f.pricing_team("cmp-hash").await;
    let base = f
        .c_set(&t, "Base fictícia do hash", params("20", "10", ""))
        .await;
    let a = f.c_composition(&t.prep, "A", &edition).await;
    f.c_save(&t.prep, &a, formula(&edition, vec![item("SRV-01", "1")]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &a).await.unwrap();
    let b = f.c_composition(&t.prep, "B", &edition).await;
    let tonne = ComponentInput {
        line_unit: "t".into(),
        ..item("MAT-01", "0,002")
    };
    f.c_save(&t.prep, &b, formula(&edition, vec![child("A", "2"), tonne]))
        .await
        .unwrap();
    f.c_publish_composition(&t.rev, &b).await.unwrap();
    let b_id = Uuid::parse_str(&b).unwrap();
    let set_id = Uuid::parse_str(&base).unwrap();
    let stored: Vec<u8> = sqlx::query_scalar(
        "SELECT input_hash FROM canteiro.composition_calculations WHERE composition_id=$1 AND revision=1 AND set_id=$2",
    )
    .bind(b_id)
    .bind(set_id)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let components: Vec<canteiro_persistence::compositions::StoredComponent> = sqlx::query_as(
        "SELECT position,kind,category,item_code,line_unit,coefficient::text AS coefficient,equipment_use,child_id,child_revision,mass::text AS mass,distance::text AS distance,distance_unit,distance_confirmed,incidence_rate::text AS incidence_rate,base_positions,base_categories FROM canteiro.composition_components WHERE composition_id=$1 AND revision=1 ORDER BY position",
    )
    .bind(b_id)
    .fetch_all(&f.admin)
    .await
    .unwrap();
    let components: Vec<serde_json::Value> = components
        .iter()
        .map(|k| {
            json!({
                "position": k.position, "kind": k.kind, "category": k.category,
                "item_code": k.item_code, "line_unit": k.line_unit,
                "coefficient": k.coefficient, "equipment_use": k.equipment_use,
                "child_id": k.child_id, "child_revision": k.child_revision,
                "mass": k.mass, "distance": k.distance, "distance_unit": k.distance_unit,
                "distance_confirmed": k.distance_confirmed,
                "incidence_rate": k.incidence_rate, "base_positions": k.base_positions,
                "base_categories": k.base_categories,
            })
        })
        .collect();
    let p: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT ARRAY[base_month::text,reference_label,reference_salary::text,hours_per_month::text,charges_percent::text,charges_mode,bdi_percent::text,bdi_mode,discount_percent::text,equipment_interest_percent::text] FROM canteiro.pricing_parameter_revisions WHERE set_id=$1 AND revision=1",
    )
    .bind(set_id)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let r: (Uuid, String, Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT edition_id,cost_mode,informed_cost::text,informed_basis,productivity::text FROM canteiro.composition_revisions WHERE composition_id=$1 AND revision=1",
    )
    .bind(b_id)
    .fetch_one(&f.admin)
    .await
    .unwrap();
    let value = json!({
        "policy": "C360-PRECO-1",
        "composition": b_id, "revision": 1,
        "edition": r.0, "cost_mode": r.1, "informed_cost": r.2,
        "informed_basis": r.3, "productivity": r.4,
        "components": components,
        "set": set_id, "set_revision": 1,
        "parameters": {
            "base_month": p[0], "reference_label": p[1], "reference_salary": p[2],
            "hours_per_month": p[3], "charges_percent": p[4], "charges_mode": p[5],
            "bdi_percent": p[6], "bdi_mode": p[7], "discount_percent": p[8],
            "equipment_interest_percent": p[9],
        },
        "lines": [
            {
                "position": 1, "category": "service", "kind": "child",
                "code": "A", "child_revision": 1, "coefficient": "2",
                "child_direct_cost": "100", "child_basis": "direct_cost",
            },
            {
                "position": 2, "category": "material", "kind": "item",
                "code": "MAT-01", "coefficient": "0.002", "line_unit": "t",
                "item_unit": "kg", "price": "0.5",
                "conversion": {"from": "kg", "to": "t", "factor": "1000"},
                "equipment_use": null,
            },
        ],
    });
    let mut digest = Sha256::new();
    digest.update(b"canteiro-composition-v3\n");
    digest.update(value.to_string().as_bytes());
    assert_eq!(
        stored,
        digest.finalize().to_vec(),
        "o hash gravado não sai dos campos documentados: {value}"
    );
}
