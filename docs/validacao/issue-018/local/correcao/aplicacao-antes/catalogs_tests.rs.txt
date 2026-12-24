//! Issue 16: catálogos de custos e preços de referência com base isolada e papéis reais.
//! Cobre os quatro critérios de aceite, a revisão por outra pessoa (também com as duas
//! permissões e com conversão registrada pela revisão), empresa errada, acesso direto
//! por identificador, versão antiga, chave repetida, corrida entre revisoras, vínculo e
//! permissão perdidos, e a comunicação de cada recusa.
use super::*;
use crate::auth::organizations::CatalogQuery;
use base64::Engine as _;
use canteiro_contracts::catalogs::*;
use canteiro_domain::catalog::{CatalogCapability, LicenseKind, PayrollRegime};
use canteiro_domain::units::MeasureUnit;

const HEAD: &str = "codigo;descricao;categoria;unidade;preco_unitario\n";

struct Team {
    admin: Person,
    prep: Person,
    rev: Person,
    viewer: Person,
    company: String,
}

fn q() -> CatalogQuery {
    CatalogQuery::default()
}
fn on_edition(id: &str) -> CatalogQuery {
    CatalogQuery {
        edition: Some(id.into()),
        ..CatalogQuery::default()
    }
}
fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
}

impl Fixture {
    async fn kctx(&self, p: &Person) -> CatalogsContext {
        let s = self.current_scope(p).await;
        CatalogsContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn kstate(&self, p: &Person, query: &CatalogQuery) -> Result<CatalogsState, AuthError> {
        self.service
            .catalogs_context(&p.token, query)
            .await
            .map(|r| r.state)
    }
    async fn kx(&self, p: &Person, c: CatalogCommand) -> Result<CatalogsResponse, AuthError> {
        self.service
            .catalogs_execute(&p.token, c, Some(Uuid::new_v4()), &q())
            .await
    }
    async fn kgrant(&self, admin: &Person, to: &Person, capability: CatalogCapability) {
        let context = self.kctx(admin).await;
        self.kx(
            admin,
            CatalogCommand::SetCapability {
                context,
                user_id: to.id.to_string(),
                capability,
                granted: true,
                reason: "Concessão de teste".into(),
            },
        )
        .await
        .unwrap();
    }
    async fn kcount(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Empresa com administrador (a), quem prepara (p), quem revisa (r) e quem consulta (v).
    async fn catalog_team(&self, label: &str) -> Team {
        let admin = self.person(&format!("{label}-admin"), true).await;
        let prep = self.person(&format!("{label}-prepara"), true).await;
        let rev = self.person(&format!("{label}-revisa"), true).await;
        let viewer = self.person(&format!("{label}-consulta"), true).await;
        let (company, _) = self
            .create(&admin, &format!("Construtora Fictícia {label}"))
            .await;
        self.select(&admin, &company).await;
        for p in [&prep, &rev, &viewer] {
            self.join_access_company(&admin, p, &company).await;
        }
        self.kgrant(&admin, &prep, CatalogCapability::Manage).await;
        self.kgrant(&admin, &rev, CatalogCapability::Review).await;
        self.kgrant(&admin, &viewer, CatalogCapability::View).await;
        Team {
            admin,
            prep,
            rev,
            viewer,
            company,
        }
    }
    async fn new_catalog(&self, p: &Person, name: &str) -> String {
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::CreateCatalog {
                context,
                catalog: CatalogInput {
                    name: name.into(),
                    source_name: "Fonte fictícia de preços".into(),
                    license_kind: Some(LicenseKind::Own),
                    ..CatalogInput::default()
                },
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn new_edition(&self, p: &Person, catalog: &str, competence: &str) -> String {
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::CreateEdition {
                context,
                edition: EditionInput {
                    catalog_id: catalog.into(),
                    competence: competence.into(),
                    uf: "SC".into(),
                    regime: Some(PayrollRegime::NotApplicable),
                    ..EditionInput::default()
                },
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn edition(&self, p: &Person, id: &str) -> EditionDetail {
        self.kstate(p, &on_edition(id))
            .await
            .unwrap()
            .edition
            .unwrap()
    }
    async fn submit(
        &self,
        p: &Person,
        edition: &str,
        csv: &str,
    ) -> Result<CatalogsResponse, AuthError> {
        let version = self.edition(p, edition).await.summary.version;
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::SubmitImport {
                context,
                edition_id: edition.into(),
                edition_version: version,
                file_name: "base-ficticia.csv".into(),
                numeric_convention: NumericConvention::PtBr,
                content_base64: b64(csv),
            },
        )
        .await
    }
    async fn publish(&self, p: &Person, edition: &str) -> Result<CatalogsResponse, AuthError> {
        let e = self.edition(p, edition).await;
        // Quem não prepara nem revisa não vê a importação: usa-se o que está gravado.
        let i = match e.import {
            Some(i) => i,
            None => {
                let (id, version, hash): (Uuid, i64, Vec<u8>) = sqlx::query_as("SELECT id,version,content_hash FROM canteiro.catalog_imports WHERE edition_id=$1 AND status='ready'")
                    .bind(Uuid::parse_str(edition).unwrap())
                    .fetch_one(&self.admin)
                    .await
                    .unwrap();
                ImportView {
                    id: id.to_string(),
                    version,
                    content_hash: hash.iter().map(|b| format!("{b:02x}")).collect(),
                    ..e.past_imports.first().cloned().unwrap_or_else(empty_import)
                }
            }
        };
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::PublishEdition {
                context,
                edition_id: edition.into(),
                edition_version: e.summary.version,
                import_id: i.id,
                import_version: i.version,
                reviewed_content_hash: i.content_hash,
            },
        )
        .await
    }
    /// Edição preparada por p e disponibilizada por r.
    async fn published(&self, t: &Team, catalog: &str, competence: &str, csv: &str) -> String {
        let e = self.new_edition(&t.prep, catalog, competence).await;
        self.submit(&t.prep, &e, csv).await.unwrap();
        self.publish(&t.rev, &e).await.unwrap();
        e
    }
}

fn empty_import() -> ImportView {
    ImportView {
        id: String::new(),
        version: 0,
        status: String::new(),
        status_label: String::new(),
        file_name: String::new(),
        file_text: String::new(),
        convention_label: String::new(),
        row_count: None,
        error_count: None,
        counts: vec![],
        content_hash: String::new(),
        file_sha256: String::new(),
        author: None,
        created_text: String::new(),
        failure_text: None,
        discarded_reason: None,
        problems: vec![],
        problems_hidden: 0,
        preview: None,
        can_discard: false,
        can_revalidate: false,
        can_publish: false,
        publish_block: None,
    }
}

fn current_competence(state: &CatalogsState) -> String {
    let (month, year) = state.current_month.split_once('/').unwrap();
    format!("{year}-{month}")
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn catalog_2021_price_stays_2021_and_two_editions_are_chosen_explicitly() {
    let f = Fixture::new(6).await;
    let t = f.catalog_team("cat-a").await;
    let catalog = f.new_catalog(&t.prep, "Base fictícia SC").await;
    let old = f.new_edition(&t.prep, &catalog, "2021-03").await;
    // Em preparação, nenhum preço é consultável e quem consulta não vê o arquivo.
    let response = f
        .submit(&t.prep, &old, &format!("{HEAD}CIM-001;Cimento fictício 50 kg;material;kg;0,85\nPED-01;Pedreiro fictício;mao_de_obra;h;25,50\nAREIA-01;Areia média fictícia;material;m³;\n"))
        .await
        .unwrap();
    assert!(
        response.message.contains("3 itens sem problema"),
        "{}",
        response.message
    );
    let draft = f.edition(&t.viewer, &old).await;
    assert!(draft.items.is_empty() && draft.import.is_none() && draft.total == 0);
    assert!(
        draft
            .summary
            .freshness_text
            .contains("nenhum preço é consultável")
    );
    // Quem prepara não disponibiliza: sem a permissão, nem com ela (segregação).
    assert_eq!(
        f.publish(&t.prep, &old).await.unwrap_err().code(),
        "catalog_review_denied"
    );
    let ready = f.edition(&t.prep, &old).await.import.unwrap();
    assert!(!ready.can_publish && ready.publish_block.is_some());
    f.kgrant(&t.admin, &t.prep, CatalogCapability::Review).await;
    let refused = f.publish(&t.prep, &old).await.unwrap_err();
    assert_eq!(refused.code(), "catalog_segregation");
    assert!(refused.message().contains("Nada foi gravado"));
    // O administrador consulta, mas não disponibiliza sem a permissão.
    assert_eq!(
        f.publish(&t.admin, &old).await.unwrap_err().code(),
        "catalog_review_denied"
    );
    // Hash diferente do revisado é recusado.
    let e = f.edition(&t.rev, &old).await;
    let i = e.import.clone().unwrap();
    let context = f.kctx(&t.rev).await;
    let mismatch = f
        .kx(
            &t.rev,
            CatalogCommand::PublishEdition {
                context,
                edition_id: old.clone(),
                edition_version: e.summary.version,
                import_id: i.id.clone(),
                import_version: i.version,
                reviewed_content_hash: "00".repeat(32),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(mismatch.code(), "catalog_review_mismatch");
    assert!(i.can_publish, "{:?}", i.publish_block);
    f.publish(&t.rev, &old).await.unwrap();
    // Critério 1: o preço de 2021 aparece como 2021, com origem, mês e local.
    let view = f.edition(&t.viewer, &old).await;
    assert_eq!(view.summary.competence_text, "03/2021");
    assert!(view.summary.outdated);
    assert!(
        view.summary
            .freshness_text
            .starts_with("Preço de referência de 03/2021")
    );
    assert!(
        !view.summary.freshness_text.contains("preço atual")
            && !view.summary.freshness_text.contains(" atual")
    );
    assert!(
        view.origin_text.contains("Fonte fictícia de preços")
            && view.origin_text.contains("03/2021")
            && view.origin_text.contains("SC"),
        "{}",
        view.origin_text
    );
    assert_eq!(view.total, 3);
    let cement = view.items.iter().find(|i| i.code == "CIM-001").unwrap();
    assert_eq!(
        (cement.price.as_str(), cement.price_text.as_str()),
        ("0.850000", "R$ 0,850000")
    );
    let sand = view.items.iter().find(|i| i.code == "AREIA-01").unwrap();
    assert_eq!(
        (sand.price.as_str(), sand.price_text.as_str()),
        ("", "Sem preço nesta edição")
    );
    // Quem só consulta não vê autoria do arquivo nem a publicação com e-mail.
    assert!(
        view.published_text
            .unwrap()
            .starts_with("Disponibilizada em")
            && view.import.is_none()
    );
    // Critério 2: duas edições consultáveis, escolhidas explicitamente.
    let state = f.kstate(&t.viewer, &q()).await.unwrap();
    let now = current_competence(&state);
    let new = f
        .published(&t, &catalog, &now, &format!("{HEAD}CIM-001;Cimento fictício 50 kg;material;kg;0,95\nPED-01;Pedreiro fictício;mao_de_obra;h;25,50\nBRITA-01;Brita fictícia;material;m³;120\n"))
        .await;
    let a = f.edition(&t.viewer, &old).await;
    let b = f.edition(&t.viewer, &new).await;
    assert!(
        a.items
            .iter()
            .any(|i| i.code == "CIM-001" && i.price == "0.850000")
    );
    assert!(
        b.items
            .iter()
            .any(|i| i.code == "CIM-001" && i.price == "0.950000")
    );
    assert!(
        a.summary
            .freshness_text
            .contains("Existe edição mais recente")
    );
    assert!(!b.summary.outdated);
    let compared = f
        .kstate(
            &t.viewer,
            &CatalogQuery {
                compare_from: Some(old.clone()),
                compare_to: Some(new.clone()),
                ..CatalogQuery::default()
            },
        )
        .await
        .unwrap()
        .comparison
        .unwrap();
    assert_eq!(
        (
            compared.added,
            compared.removed,
            compared.changed,
            compared.same
        ),
        (1, 1, 1, 1)
    );
    let changed = compared.rows.iter().find(|r| r.code == "CIM-001").unwrap();
    assert!(
        changed.difference_text.starts_with("+R$ 0,100000"),
        "{}",
        changed.difference_text
    );
    assert!(
        changed.difference_text.contains("+11,764706%"),
        "{}",
        changed.difference_text
    );
    // O catálogo nunca mostra "preço atual": a lista diz qual é a edição mais recente.
    let listed = &f.kstate(&t.viewer, &q()).await.unwrap().catalogs[0];
    assert!(
        listed
            .latest_text
            .starts_with("Mais recente disponível: Ref."),
        "{}",
        listed.latest_text
    );
    // Correção de edição disponibilizada é nova revisão da mesma competência.
    let fix = f.new_edition(&t.prep, &catalog, "2021-03").await;
    assert_eq!(f.edition(&t.prep, &fix).await.summary.revision, 2);
    assert_eq!(f.edition(&t.prep, &old).await.summary.revision, 1);
    let frozen = f
        .submit(
            &t.prep,
            &old,
            &format!("{HEAD}CIM-001;Cimento;material;kg;1\n"),
        )
        .await
        .unwrap_err();
    assert_eq!(frozen.code(), "catalog_state");
    // Auditoria: criação, conferência e disponibilização, com hash e regras.
    let tenant = f.current_scope(&t.admin).await.organization_id;
    assert_eq!(
        f.kcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE tenant_id='{tenant}' AND action='catalog_edition_published' AND after->>'hash_conteudo' IS NOT NULL AND after->>'regras'='C360-CATALOGO-1'")).await,
        2
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn catalog_incompatible_unit_needs_a_conversion_and_failed_import_leaves_nothing_usable() {
    let f = Fixture::new(6).await;
    let t = f.catalog_team("cat-b").await;
    let third = f.person("cat-b-terceira", true).await;
    f.join_access_company(&t.admin, &third, &t.company).await;
    f.kgrant(&t.admin, &third, CatalogCapability::Review).await;
    let catalog = f.new_catalog(&t.prep, "Base fictícia unidades").await;
    let first = f
        .published(
            &t,
            &catalog,
            "2026-01",
            &format!("{HEAD}CIM-001;Cimento fictício;material;kg;0,85\n"),
        )
        .await;
    // Arquivo que não pode ser lido: registrado como falha, sem nenhuma linha.
    let e = f.new_edition(&t.prep, &catalog, "2026-02").await;
    let failed = f
        .submit(&t.prep, &e, "codigo,descricao\nA,B\n")
        .await
        .unwrap();
    assert!(
        failed.message.contains("primeira linha")
            && failed.message.contains("Nenhuma linha foi gravada"),
        "{}",
        failed.message
    );
    let view = f.edition(&t.prep, &e).await;
    let i = view.import.clone().unwrap();
    assert_eq!((i.status.as_str(), i.row_count), ("failed", Some(0)));
    assert!(i.can_discard && !i.can_publish && view.items.is_empty());
    // Critério 3: unidade incompatível com a categoria é rejeitada; unidade diferente da
    // já disponibilizada exige conversão registrada.
    let context = f.kctx(&t.prep).await;
    f.kx(
        &t.prep,
        CatalogCommand::DiscardImport {
            context,
            import_id: i.id.clone(),
            import_version: i.version,
            reason: "Cabeçalho errado no arquivo".into(),
        },
    )
    .await
    .unwrap();
    let invalid = f
        .submit(&t.prep, &e, &format!("{HEAD}CIM-001;Cimento fictício;material;t;870\nPED-01;Pedreiro fictício;mao_de_obra;m2;10\n"))
        .await
        .unwrap();
    assert!(
        invalid
            .message
            .contains("O arquivo tem 2 linhas de itens e 2 com problema"),
        "{}",
        invalid.message
    );
    let view = f.edition(&t.prep, &e).await;
    let i = view.import.clone().unwrap();
    assert_eq!(i.status, "invalid");
    assert!(i.content_hash.is_empty() && !i.can_publish && i.can_revalidate);
    let unit = i.problems.iter().find(|p| p.line == 2).unwrap();
    assert!(
        unit.problems[0].contains("era kg") && unit.problems[0].contains("Registre a conversão"),
        "{:?}",
        unit.problems
    );
    let need = unit.conversion.clone().unwrap();
    assert_eq!(
        (need.from_unit, need.to_unit),
        (MeasureUnit::Kilogram, MeasureUnit::Tonne)
    );
    let category = i.problems.iter().find(|p| p.line == 3).unwrap();
    assert!(
        category.problems[0].contains("Mão de obra aceita somente h, mês"),
        "{:?}",
        category.problems
    );
    // Critério 4: com problema, nada é disponibilizado nem consultável.
    let rev_try = f.edition(&t.rev, &e).await;
    assert!(rev_try.items.is_empty() && !rev_try.import.unwrap().can_publish);
    // A conversão é registrada pela revisão: ela não poderá disponibilizar esta edição.
    f.kgrant(&t.admin, &t.rev, CatalogCapability::Manage).await;
    // Fator ambíguo e duplicidade de conversão são recusados com explicação.
    let context = f.kctx(&t.rev).await;
    let ambiguous = f
        .kx(
            &t.rev,
            CatalogCommand::RegisterConversion {
                context: context.clone(),
                catalog_id: catalog.clone(),
                code: "CIM-001".into(),
                from_unit: MeasureUnit::Kilogram,
                to_unit: MeasureUnit::Tonne,
                factor: "1.000".into(),
                justification: "Uma tonelada tem mil quilos".into(),
            },
        )
        .await
        .unwrap_err();
    assert!(ambiguous.message().contains("ponto sozinho"));
    let context = f.kctx(&t.rev).await;
    let conversion = CatalogCommand::RegisterConversion {
        context,
        catalog_id: catalog.clone(),
        code: "CIM-001".into(),
        from_unit: MeasureUnit::Kilogram,
        to_unit: MeasureUnit::Tonne,
        factor: "1000".into(),
        justification: "Uma tonelada tem mil quilos".into(),
    };
    let done = f.kx(&t.rev, conversion.clone()).await.unwrap();
    assert!(done.message.contains("1 t = 1.000 kg"), "{}", done.message);
    assert_eq!(
        f.kx(&t.rev, conversion).await.unwrap_err().code(),
        "catalog_conversion_duplicate"
    );
    // A linha de categoria continua com problema: corrige-se o arquivo.
    let i = f.edition(&t.prep, &e).await.import.unwrap();
    let context = f.kctx(&t.prep).await;
    let rechecked = f
        .kx(
            &t.prep,
            CatalogCommand::RevalidateImport {
                context,
                import_id: i.id.clone(),
                import_version: i.version,
            },
        )
        .await
        .unwrap();
    assert!(
        rechecked
            .message
            .contains("O arquivo tem 2 linhas de itens e 1 com problema"),
        "{}",
        rechecked.message
    );
    let i = f.edition(&t.prep, &e).await.import.unwrap();
    let context = f.kctx(&t.prep).await;
    f.kx(
        &t.prep,
        CatalogCommand::DiscardImport {
            context,
            import_id: i.id,
            import_version: i.version,
            reason: "Corrigir a unidade do pedreiro".into(),
        },
    )
    .await
    .unwrap();
    f.submit(&t.prep, &e, &format!("{HEAD}CIM-001;Cimento fictício;material;t;870\nPED-01;Pedreiro fictício;mao_de_obra;h;10\n"))
        .await
        .unwrap();
    let ready = f.edition(&t.rev, &e).await.import.unwrap();
    assert_eq!(ready.status, "ready");
    // A prévia compara convertendo: 0,85 por kg equivale a 850 por t.
    let preview = ready.preview.clone().unwrap();
    let cement = preview.rows.iter().find(|r| r.code == "CIM-001").unwrap();
    assert!(
        cement.difference_text.starts_with("+R$ 20,000000"),
        "{}",
        cement.difference_text
    );
    assert!(cement.note.contains("convertido"), "{}", cement.note);
    assert!(!ready.can_publish && ready.publish_block.unwrap().contains("conversão"));
    assert_eq!(
        f.publish(&t.rev, &e).await.unwrap_err().code(),
        "catalog_segregation"
    );
    f.publish(&third, &e).await.unwrap();
    // A edição anterior continua com a unidade e o preço dela.
    let old = f.edition(&t.viewer, &first).await;
    assert!(
        old.items
            .iter()
            .any(|i| i.code == "CIM-001" && i.unit == "kg" && i.price == "0.850000")
    );
    let history = f
        .kstate(
            &t.viewer,
            &CatalogQuery {
                catalog: Some(catalog.clone()),
                code: Some("CIM-001".into()),
                ..CatalogQuery::default()
            },
        )
        .await
        .unwrap()
        .history
        .unwrap();
    assert_eq!(history.points.len(), 2);
    assert_eq!(history.conversions.len(), 1);
    assert!(
        history.conversions[0].author.is_none(),
        "quem consulta não vê autoria"
    );
    // Retirada: some das novas escolhas, continua consultável com os mesmos preços.
    let s = f.edition(&t.rev, &first).await.summary;
    let context = f.kctx(&t.rev).await;
    let short = f
        .kx(
            &t.rev,
            CatalogCommand::WithdrawEdition {
                context: context.clone(),
                edition_id: first.clone(),
                edition_version: s.version,
                reason: "curto".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(short.code(), "invalid_input");
    f.kx(
        &t.rev,
        CatalogCommand::WithdrawEdition {
            context,
            edition_id: first.clone(),
            edition_version: s.version,
            reason: "Substituída pela edição de fevereiro".into(),
        },
    )
    .await
    .unwrap();
    let withdrawn = f.edition(&t.viewer, &first).await;
    assert!(withdrawn.summary.withdrawn && withdrawn.items.iter().any(|i| i.price == "0.850000"));
    // Licença vencida: nova edição não é disponibilizada; consulta continua.
    let detail = f
        .kstate(
            &t.prep,
            &CatalogQuery {
                catalog: Some(catalog.clone()),
                ..CatalogQuery::default()
            },
        )
        .await
        .unwrap()
        .catalog
        .unwrap();
    let context = f.kctx(&t.prep).await;
    let mut input = detail.input.clone();
    input.license_valid_until = "2020-01-31".into();
    f.kx(
        &t.prep,
        CatalogCommand::UpdateCatalog {
            context: context.clone(),
            catalog_id: catalog.clone(),
            expected_version: detail.version,
            catalog: input.clone(),
        },
    )
    .await
    .unwrap();
    // Versão antiga do catálogo é recusada.
    assert_eq!(
        f.kx(
            &t.prep,
            CatalogCommand::UpdateCatalog {
                context,
                catalog_id: catalog.clone(),
                expected_version: detail.version,
                catalog: input
            }
        )
        .await
        .unwrap_err()
        .code(),
        "version_conflict"
    );
    let late = f.new_edition(&t.prep, &catalog, "2026-03").await;
    f.submit(
        &t.prep,
        &late,
        &format!("{HEAD}CIM-001;Cimento fictício;material;t;880\n"),
    )
    .await
    .unwrap();
    let expired = f.publish(&third, &late).await.unwrap_err();
    assert_eq!(expired.code(), "catalog_license_expired");
    assert!(expired.message().contains("31/01/2020"));
    let still = f.edition(&t.viewer, &e).await;
    assert!(still.license_warning.is_some() && !still.items.is_empty());
    // Revisão 018 (016, M2): a tela mostra a licença guardada ao disponibilizar, que não
    // muda com a validade nova do catálogo.
    let frozen = still.published_license.clone().unwrap_or_default();
    assert!(
        frozen.starts_with("Licença registrada ao disponibilizar:")
            && !frozen.contains("31/01/2020"),
        "{frozen}"
    );
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn catalog_commands_check_company_identifier_version_key_race_and_lost_access() {
    let f = Fixture::new(8).await;
    let t = f.catalog_team("cat-c").await;
    let other = f.catalog_team("cat-d").await;
    let outsider = f.person("cat-c-sem-permissao", true).await;
    f.join_access_company(&t.admin, &outsider, &t.company).await;
    let catalog = f.new_catalog(&t.prep, "Base fictícia comandos").await;
    let e = f.new_edition(&t.prep, &catalog, "2026-05").await;
    // Empresa errada, sem permissão e identificador inexistente: a mesma resposta.
    for (p, query) in [
        (&other.viewer, on_edition(&e)),
        (&outsider, on_edition(&e)),
        (&t.viewer, on_edition(&Uuid::new_v4().to_string())),
    ] {
        assert_eq!(
            f.kstate(p, &query).await.unwrap_err().code(),
            "catalog_unavailable"
        );
    }
    let plain = f.kstate(&outsider, &q()).await.unwrap();
    assert!(!plain.permissions.view && plain.catalogs.is_empty() && plain.people.is_empty());
    // Comando com identificador de outra empresa, a partir da própria empresa.
    let context = f.kctx(&other.prep).await;
    let foreign = f
        .kx(
            &other.prep,
            CatalogCommand::SubmitImport {
                context,
                edition_id: e.clone(),
                edition_version: 1,
                file_name: "a.csv".into(),
                numeric_convention: NumericConvention::PtBr,
                content_base64: b64(HEAD),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(foreign.code(), "catalog_unavailable");
    // Quem consulta não prepara; o administrador sem verificação em duas etapas não concede.
    let context = f.kctx(&t.viewer).await;
    assert_eq!(
        f.kx(
            &t.viewer,
            CatalogCommand::CreateEdition {
                context,
                edition: EditionInput {
                    catalog_id: catalog.clone(),
                    competence: "2026-06".into(),
                    uf: "SC".into(),
                    regime: Some(PayrollRegime::NotApplicable),
                    ..EditionInput::default()
                }
            }
        )
        .await
        .unwrap_err()
        .code(),
        "catalog_manage_denied"
    );
    let context = f.kctx(&t.prep).await;
    let denied = f
        .kx(
            &t.prep,
            CatalogCommand::SetCapability {
                context,
                user_id: outsider.id.to_string(),
                capability: CatalogCapability::Review,
                granted: true,
                reason: "Tentativa sem ser administrador".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(denied.code(), "catalog_administer_denied");
    assert_eq!(
        f.kcount(&format!(
            "SELECT count(*) FROM canteiro.organization_capabilities WHERE user_id='{}'",
            outsider.id
        ))
        .await,
        0
    );
    // Versão antiga, chave repetida com outro conteúdo, repetição e contexto antigo.
    let context = f.kctx(&t.prep).await;
    let csv = format!("{HEAD}CIM-001;Cimento fictício;material;kg;0,85\n");
    let submit = |version: i64, text: &str| CatalogCommand::SubmitImport {
        context: context.clone(),
        edition_id: e.clone(),
        edition_version: version,
        file_name: "base.csv".into(),
        numeric_convention: NumericConvention::PtBr,
        content_base64: b64(text),
    };
    assert_eq!(
        f.kx(&t.prep, submit(7, &csv)).await.unwrap_err().code(),
        "version_conflict"
    );
    let key = Uuid::new_v4();
    let first = f
        .service
        .catalogs_execute(&t.prep.token, submit(1, &csv), Some(key), &q())
        .await
        .unwrap();
    assert!(!first.replayed);
    let again = f
        .service
        .catalogs_execute(&t.prep.token, submit(1, &csv), Some(key), &q())
        .await
        .unwrap();
    assert!(again.replayed && again.subject == first.subject);
    let reused = f
        .service
        .catalogs_execute(
            &t.prep.token,
            submit(1, &format!("{csv}X-2;Outro;material;kg;1\n")),
            Some(key),
            &q(),
        )
        .await
        .unwrap_err();
    assert_eq!(reused.code(), "operation_key_reused");
    assert_eq!(
        f.kcount(&format!(
            "SELECT count(*) FROM canteiro.catalog_imports WHERE edition_id='{e}'"
        ))
        .await,
        1
    );
    let stale = CatalogsContext {
        context_version: context.context_version - 1,
        ..context.clone()
    };
    assert_eq!(
        f.kx(
            &t.prep,
            CatalogCommand::CreateEdition {
                context: stale,
                edition: EditionInput {
                    catalog_id: catalog.clone(),
                    competence: "2026-06".into(),
                    uf: "SC".into(),
                    regime: Some(PayrollRegime::NotApplicable),
                    ..EditionInput::default()
                }
            }
        )
        .await
        .unwrap_err()
        .code(),
        "context_changed"
    );
    // Segunda importação em andamento é recusada.
    assert_eq!(
        f.submit(&t.prep, &e, &csv).await.unwrap_err().code(),
        "catalog_import_active"
    );
    // Duas revisoras disponibilizam ao mesmo tempo: uma vence, a outra recebe conflito.
    let third = f.person("cat-c-terceira", true).await;
    f.join_access_company(&t.admin, &third, &t.company).await;
    f.kgrant(&t.admin, &third, CatalogCapability::Review).await;
    let (a, b) = tokio::join!(f.publish(&t.rev, &e), f.publish(&third, &e));
    let codes: Vec<&str> = [&a, &b]
        .iter()
        .map(|r| r.as_ref().map_or_else(|e| e.code(), |_| "ok"))
        .collect();
    assert_eq!(codes.iter().filter(|c| **c == "ok").count(), 1, "{codes:?}");
    assert!(
        codes
            .iter()
            .any(|c| ["version_conflict", "catalog_state"].contains(c)),
        "{codes:?}"
    );
    assert_eq!(f.kcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='catalog_edition_published' AND entity_id='{e}'")).await, 1);
    // Permissão retirada: a mesma chave não repete o ato; consulta deixa de valer.
    let e2 = f.new_edition(&t.prep, &catalog, "2026-07").await;
    f.submit(&t.prep, &e2, &csv).await.unwrap();
    let seen = f.edition(&t.rev, &e2).await;
    let i = seen.import.clone().unwrap();
    let publish = |context: CatalogsContext| CatalogCommand::PublishEdition {
        context,
        edition_id: e2.clone(),
        edition_version: seen.summary.version,
        import_id: i.id.clone(),
        import_version: i.version,
        reviewed_content_hash: i.content_hash.clone(),
    };
    let context = f.kctx(&t.admin).await;
    f.kx(
        &t.admin,
        CatalogCommand::SetCapability {
            context,
            user_id: t.rev.id.to_string(),
            capability: CatalogCapability::Review,
            granted: false,
            reason: "Saiu da equipe de orçamento".into(),
        },
    )
    .await
    .unwrap();
    let context = f.kctx(&t.rev).await;
    assert_eq!(
        f.kx(&t.rev, publish(context)).await.unwrap_err().code(),
        "catalog_review_denied"
    );
    assert_eq!(
        f.kstate(&t.rev, &on_edition(&e2)).await.unwrap_err().code(),
        "catalog_unavailable"
    );
    // Vínculo encerrado: nada de catálogo, mesmo com a permissão ainda registrada.
    let before_removal = f.kctx(&third).await;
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
    let lost = f.kx(&third, publish(before_removal)).await.unwrap_err();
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
        f.kcount(&format!(
            "SELECT count(*) FROM canteiro.catalog_editions WHERE id='{e2}' AND status='published'"
        ))
        .await,
        0
    );
    // Auditoria das permissões e histórico só para o administrador com MFA.
    assert!(f.kcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='catalog_capability_revoked' AND entity_id='{}'", t.rev.id)).await >= 1);
}

impl Fixture {
    async fn kperson(&self, t: &Team, label: &str, caps: &[CatalogCapability]) -> Person {
        let p = self.person(label, true).await;
        self.join_access_company(&t.admin, &p, &t.company).await;
        for c in caps {
            self.kgrant(&t.admin, &p, *c).await;
        }
        p
    }
    async fn revalidate(&self, p: &Person, edition: &str) -> Result<CatalogsResponse, AuthError> {
        let i = self.edition(p, edition).await.import.unwrap();
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::RevalidateImport {
                context,
                import_id: i.id,
                import_version: i.version,
            },
        )
        .await
    }
    async fn convert(&self, p: &Person, catalog: &str, code: &str) -> CatalogsResponse {
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::RegisterConversion {
                context,
                catalog_id: catalog.into(),
                code: code.into(),
                from_unit: MeasureUnit::Kilogram,
                to_unit: MeasureUnit::Tonne,
                factor: "1.000,0".into(),
                justification: "Uma tonelada tem mil quilos".into(),
            },
        )
        .await
        .unwrap()
    }
    async fn update_source(&self, p: &Person, catalog: &str, source: &str) {
        let detail = self
            .kstate(
                p,
                &CatalogQuery {
                    catalog: Some(catalog.into()),
                    ..CatalogQuery::default()
                },
            )
            .await
            .unwrap()
            .catalog
            .unwrap();
        let mut input = detail.input.clone();
        input.source_name = source.into();
        let context = self.kctx(p).await;
        self.kx(
            p,
            CatalogCommand::UpdateCatalog {
                context,
                catalog_id: catalog.into(),
                expected_version: detail.version,
                catalog: input,
            },
        )
        .await
        .unwrap();
    }
}

/// Correção da revisão independente da issue 16: B1 (conferir de novo por outra pessoa),
/// I2 (origem congelada e auditada), I3 (fator mal formado), I4 (importação pronta que
/// ficou sem saída), M2 (competência futura) e M8 (quem alterou o catálogo).
#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn catalog_review_fixes_keep_the_reviewer_independent_and_explain_each_refusal() {
    let f = Fixture::new(8).await;
    let t = f.catalog_team("cat-r").await;
    let catalog = f.new_catalog(&t.prep, "Base fictícia revisão").await;
    f.published(
        &t,
        &catalog,
        "2026-01",
        &format!("{HEAD}CIM-001;Cimento fictício;material;kg;0,85\n"),
    )
    .await;
    // B1: C cria a edição; A (prepara e revisa) envia o arquivo com kg trocado por t;
    // B registra a conversão e confere de novo. A não disponibiliza o arquivo que enviou.
    f.kgrant(&t.admin, &t.prep, CatalogCapability::Review).await;
    let c = f
        .kperson(&t, "cat-r-cria", &[CatalogCapability::Manage])
        .await;
    let b = f
        .kperson(&t, "cat-r-confere", &[CatalogCapability::Manage])
        .await;
    let e = f.new_edition(&c, &catalog, "2026-02").await;
    f.submit(
        &t.prep,
        &e,
        &format!("{HEAD}CIM-001;Cimento fictício;material;t;870\n"),
    )
    .await
    .unwrap();
    // I3: fator com grupos de milhar mal formados é recusado antes de gravar.
    for wrong in ["1,000.5", "1.2.3,5", "10.00,5", "1.0000,5", "1,2,3"] {
        let context = f.kctx(&b).await;
        let refused = f
            .kx(
                &b,
                CatalogCommand::RegisterConversion {
                    context,
                    catalog_id: catalog.clone(),
                    code: "CIM-001".into(),
                    from_unit: MeasureUnit::Kilogram,
                    to_unit: MeasureUnit::Tonne,
                    factor: wrong.into(),
                    justification: "Uma tonelada tem mil quilos".into(),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(refused.code(), "invalid_input", "{wrong}");
    }
    let done = f.convert(&b, &catalog, "CIM-001").await;
    assert!(done.message.contains("1 t = 1.000 kg"), "{}", done.message);
    f.revalidate(&b, &e).await.unwrap();
    let ready = f.edition(&t.prep, &e).await.import.unwrap();
    assert_eq!(ready.status, "ready");
    assert!(
        !ready.can_publish
            && ready
                .publish_block
                .as_deref()
                .is_some_and(|b| b.contains("enviou o arquivo")),
        "{:?}",
        ready.publish_block
    );
    assert_eq!(
        f.publish(&t.prep, &e).await.unwrap_err().code(),
        "catalog_segregation",
        "quem enviou o arquivo não disponibiliza a nova conferência feita por outra pessoa"
    );
    // A revisão, que não preparou, não enviou e não converteu, disponibiliza.
    f.publish(&t.rev, &e).await.unwrap();
    // I2: alterar a origem do catálogo não muda a edição disponibilizada, e a auditoria
    // guarda antes e depois da origem.
    f.update_source(&t.prep, &catalog, "Outra fonte fictícia")
        .await;
    let view = f.edition(&t.viewer, &e).await;
    assert!(
        view.origin_text.contains("Fonte fictícia de preços")
            && !view.origin_text.contains("Outra fonte"),
        "{}",
        view.origin_text
    );
    assert_eq!(
        f.kcount(&format!("SELECT count(*) FROM canteiro.audit_events WHERE action='catalog_updated' AND entity_id='{catalog}' AND before->>'origem'='Fonte fictícia de preços' AND after->>'origem'='Outra fonte fictícia' AND after ? 'prazo_desatualizacao'")).await,
        1
    );
    // I4: duas edições prontas com unidades diferentes; disponibilizada a primeira, a
    // segunda não oferece disponibilizar e explica o código e o que fazer.
    let e3 = f.new_edition(&t.prep, &catalog, "2026-03").await;
    let e4 = f.new_edition(&t.prep, &catalog, "2026-04").await;
    f.submit(
        &t.prep,
        &e3,
        &format!("{HEAD}BLO-01;Bloco fictício;material;kg;2\n"),
    )
    .await
    .unwrap();
    f.submit(
        &t.prep,
        &e4,
        &format!("{HEAD}BLO-01;Bloco fictício;material;t;2000\n"),
    )
    .await
    .unwrap();
    f.publish(&t.rev, &e3).await.unwrap();
    let stuck = f.edition(&t.rev, &e4).await.import.unwrap();
    assert!(
        !stuck.can_publish
            && stuck
                .publish_block
                .as_deref()
                .is_some_and(|m| m.contains("BLO-01") && m.contains("Conferir")),
        "{:?}",
        stuck.publish_block
    );
    let conflict = f.publish(&t.rev, &e4).await.unwrap_err();
    assert_eq!(conflict.code(), "catalog_unit_conflict");
    assert!(
        conflict.message().contains("BLO-01") && conflict.message().contains("conversão"),
        "{}",
        conflict.message()
    );
    // A saída: registrar a conversão e conferir de novo a importação pronta.
    assert!(f.edition(&t.prep, &e4).await.import.unwrap().can_revalidate);
    f.convert(&b, &catalog, "BLO-01").await;
    f.revalidate(&t.prep, &e4).await.unwrap();
    f.publish(&t.rev, &e4).await.unwrap();
    // M2: competência posterior ao mês corrente é recusada com explicação.
    let state = f.kstate(&t.viewer, &q()).await.unwrap();
    let (month, year) = state.current_month.split_once('/').unwrap();
    let next = format!("{}-{month}", year.parse::<i32>().unwrap() + 1);
    let context = f.kctx(&t.prep).await;
    let future = f
        .kx(
            &t.prep,
            CatalogCommand::CreateEdition {
                context,
                edition: EditionInput {
                    catalog_id: catalog.clone(),
                    competence: next,
                    uf: "SC".into(),
                    regime: Some(PayrollRegime::NotApplicable),
                    ..EditionInput::default()
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(future.code(), "invalid_input");
    assert!(
        future.message().contains("posterior"),
        "{}",
        future.message()
    );
    // M8: quem alterou o catálogo depois de criada a edição não a disponibiliza.
    let e5 = f.new_edition(&t.prep, &catalog, "2026-05").await;
    f.submit(
        &t.prep,
        &e5,
        &format!("{HEAD}CIM-001;Cimento fictício;material;t;900\n"),
    )
    .await
    .unwrap();
    f.kgrant(&t.admin, &t.rev, CatalogCapability::Manage).await;
    f.update_source(&t.rev, &catalog, "Fonte fictícia atualizada")
        .await;
    let blocked = f.edition(&t.rev, &e5).await.import.unwrap();
    assert!(
        !blocked.can_publish
            && blocked
                .publish_block
                .as_deref()
                .is_some_and(|m| m.contains("alterou o catálogo")),
        "{:?}",
        blocked.publish_block
    );
    assert_eq!(
        f.publish(&t.rev, &e5).await.unwrap_err().code(),
        "catalog_segregation"
    );
    // Revisão 018 (016, M3): outra pessoa alterar o catálogo depois não apaga a alteração
    // de quem revisa; a regra lê o registro de alterações, não o último autor.
    f.update_source(&t.prep, &catalog, "Fonte fictícia trocada de novo")
        .await;
    let still_blocked = f.edition(&t.rev, &e5).await.import.unwrap();
    assert!(
        !still_blocked.can_publish
            && still_blocked
                .publish_block
                .as_deref()
                .is_some_and(|m| m.contains("alterou o catálogo")),
        "{:?}",
        still_blocked.publish_block
    );
    assert_eq!(
        f.publish(&t.rev, &e5).await.unwrap_err().code(),
        "catalog_segregation"
    );
    // A edição disponibilizada continua com a origem de quando foi disponibilizada.
    let kept = f.edition(&t.viewer, &e).await;
    assert!(kept.origin_text.contains("Fonte fictícia de preços"));
}

#[path = "compositions_tests.rs"]
mod compositions_tests;

#[path = "budgets_tests.rs"]
mod budgets_tests;
