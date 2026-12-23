//! Issue 12: carteira com base isolada e papéis reais. Cobre o conjunto visível igual na
//! lista, no mapa, nos totais e no acesso direto; obra com vários vínculos sem duplicar;
//! rateio que fecha exatamente; coordenadas recusadas sem gravar; Editar cadastro da obra
//! sem herança; empresa errada, versão antiga, repetição e concorrência.
use super::*;
use canteiro_contracts::portfolio::{
    AssetInput, LinkKind, LocationInput, PortfolioCommand, PortfolioContext, PortfolioResponse,
    WorkInput,
};
use canteiro_domain::portfolio::{
    AllocationInput, AssetKind, CoordinateOrigin, DimensionUnit, SegmentInput, Tenure, WorkNature,
};

fn located(lat: &str, lon: &str) -> LocationInput {
    LocationInput {
        municipality: "4299001".into(),
        latitude: lat.into(),
        longitude: lon.into(),
        origin: (!lat.is_empty()).then_some(CoordinateOrigin::Survey),
        ..LocationInput::default()
    }
}

fn linear(code: &str, lat: &str, lon: &str) -> WorkInput {
    WorkInput {
        nature: Some(WorkNature::Linear),
        code: code.into(),
        road: "VIA-FICTICIA-01".into(),
        dimension: "1000".into(),
        dimension_unit: Some(DimensionUnit::Metre),
        location: located(lat, lon),
        ..WorkInput::default()
    }
}

fn line(municipality: &str, percent: &str, dimension: &str) -> AllocationInput {
    AllocationInput {
        municipality: municipality.into(),
        percent: percent.into(),
        dimension: dimension.into(),
    }
}

impl Fixture {
    async fn pfctx(&self, p: &Person) -> PortfolioContext {
        let s = self.current_scope(p).await;
        PortfolioContext {
            organization_id: s.organization_id,
            context_version: s.context_version,
        }
    }
    async fn portfolio(
        &self,
        p: &Person,
        work: Option<&str>,
    ) -> Result<PortfolioResponse, AuthError> {
        self.service
            .portfolio_context(
                &p.token,
                &PortfolioQuery {
                    work: work.map(str::to_owned),
                    ..PortfolioQuery::default()
                },
            )
            .await
    }
    async fn pf(
        &self,
        p: &Person,
        command: PortfolioCommand,
    ) -> Result<PortfolioResponse, AuthError> {
        self.pf_keyed(p, command, Uuid::new_v4()).await
    }
    async fn pf_keyed(
        &self,
        p: &Person,
        command: PortfolioCommand,
        key: Uuid,
    ) -> Result<PortfolioResponse, AuthError> {
        self.service
            .portfolio_execute(&p.token, command, Some(key), &PortfolioQuery::default())
            .await
    }
    async fn new_work(&self, p: &Person, name: &str, work: WorkInput) -> String {
        self.pf(
            p,
            PortfolioCommand::CreateWork {
                context: self.pfctx(p).await,
                name: name.into(),
                work,
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap()
    }
    async fn work_version(&self, p: &Person, work: &str) -> i64 {
        self.portfolio(p, Some(work))
            .await
            .unwrap()
            .state
            .detail
            .unwrap()
            .version
    }
    async fn grant_actions(
        &self,
        owner: &Person,
        person: &Person,
        scope: &str,
        actions: Vec<Action>,
    ) {
        self.access_command(
            owner,
            AccessCommand::Grant {
                context: self.current_scope(owner).await,
                scope_id: scope.into(),
                user_email: person.email.clone(),
                role: Role::Manager,
                actions,
                max_amount: money("0"),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await
        .unwrap();
    }
    async fn portfolio_rows(&self) -> (i64, i64, i64, i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM canteiro.works),(SELECT count(*) FROM canteiro.work_allocations),(SELECT count(*) FROM canteiro.work_links),(SELECT count(*) FROM canteiro.work_external_ids),(SELECT count(*) FROM canteiro.audit_events)")
            .fetch_one(&self.admin).await.unwrap()
    }
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn portfolio_visibility_is_the_same_in_list_map_totals_and_direct_access() {
    let f = Fixture::new(4).await;
    let a = f.person("pf-admin", true).await;
    let b = f.person("pf-other", true).await;
    let m = f.person("pf-member", true).await;
    let (company_a, _) = f.create(&a, "Construtora Fictícia Alfa").await;
    let (company_b, _) = f.create(&b, "Construtora Fictícia Beta").await;
    f.select(&a, &company_a).await;
    f.select(&b, &company_b).await;
    let w1 = f
        .new_work(
            &a,
            "Obra Fictícia Um",
            linear("OB-01", "-27,5954", "-48,548"),
        )
        .await;
    let w2 = f
        .new_work(
            &a,
            "Obra Fictícia Dois",
            WorkInput {
                nature: Some(WorkNature::Building),
                dimension: "250,5".into(),
                dimension_unit: Some(DimensionUnit::SquareMetre),
                location: located("", ""),
                ..WorkInput::default()
            },
        )
        .await;
    // Referência criada em Permissões, ainda sem cadastro: aparece como incompleta.
    let w3 = f.access_scope(&a, "Obra Fictícia Três", None).await;
    let foreign = f
        .new_work(&b, "Obra de Beta", linear("OB-01", "-27", "-48"))
        .await;

    let all = f.portfolio(&a, None).await.unwrap().state;
    assert!(all.permissions.administer);
    assert_eq!(all.total, 3);
    assert_eq!(all.summary.works, 3);
    assert_eq!(all.summary.unlocated, 2);
    assert_eq!(all.summary.incomplete, 1);
    assert_eq!(all.map.len(), 1);
    assert_eq!(all.summary.dimension_totals, ["1.000 m", "250,5 m²"]);
    let incomplete = all.works.iter().find(|w| w.id == w3).unwrap();
    assert!(incomplete.registration.contains("natureza"));
    assert!(all.works.iter().all(|w| w.id != foreign));

    // Membro com Consultar só na obra 1: lista, mapa e totais com a mesma obra.
    f.join_access_company(&a, &m, &company_a).await;
    let none = f.portfolio(&m, None).await.unwrap().state;
    assert_eq!((none.total, none.summary.works, none.map.len()), (0, 0, 0));
    assert!(!none.permissions.administer);
    f.grant_actions(&a, &m, &w1, vec![Action::View]).await;
    let mine = f.portfolio(&m, None).await.unwrap().state;
    assert_eq!((mine.total, mine.summary.works, mine.map.len()), (1, 1, 1));
    assert_eq!(mine.works[0].id, w1);
    assert!(mine.cost_centers.is_empty() && mine.parties.is_empty());
    let detail = f
        .portfolio(&m, Some(&w1))
        .await
        .unwrap()
        .state
        .detail
        .unwrap();
    assert!(!detail.can_edit);
    assert_eq!(detail.input.location.latitude, "-27,5954");

    // Acesso direto: outra obra da empresa, de outra empresa e inexistente, mesma resposta.
    for id in [w2.clone(), foreign.clone(), Uuid::new_v4().to_string()] {
        let e = match f.portfolio(&m, Some(&id)).await {
            Err(e) => e,
            Ok(_) => panic!("obra fora do acesso apareceu"),
        };
        assert_eq!(e.code(), "work_unavailable");
        let e2 = match f
            .pf(
                &m,
                PortfolioCommand::AddExternalId {
                    context: f.pfctx(&m).await,
                    work_id: id.clone(),
                    system: "ERP".into(),
                    value: "X-1".into(),
                },
            )
            .await
        {
            Err(e) => e,
            Ok(_) => panic!("ato em obra fora do acesso"),
        };
        assert_eq!((e2.code(), e2.message()), (e.code(), e.message()));
    }
    // Administrador também não alcança obra de outra empresa.
    error(f.portfolio(&a, Some(&foreign)).await, "work_unavailable");

    // A busca só encontra obras visíveis.
    let search = f
        .service
        .portfolio_context(
            &m.token,
            &PortfolioQuery {
                filters: canteiro_contracts::portfolio::PortfolioFilters {
                    text: "Dois".into(),
                    ..Default::default()
                },
                work: None,
            },
        )
        .await
        .unwrap()
        .state;
    assert_eq!((search.total, search.summary.works), (0, 0));
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn work_with_many_links_appears_once_and_duplicates_are_refused() {
    let f = Fixture::new(4).await;
    let a = f.person("pf-links", true).await;
    let (company, _) = f.create(&a, "Construtora Fictícia Gama").await;
    f.select(&a, &company).await;
    let w1 = f
        .new_work(
            &a,
            "Obra Fictícia Linear",
            linear("LIN-1", "-27,6", "-48,5"),
        )
        .await;
    let w2 = f
        .new_work(&a, "Obra Fictícia Vizinha", linear("LIN-2", "", ""))
        .await;
    let c1 = f.access_scope(&a, "Contrato Fictício 1", Some(&w2)).await;
    let c2 = f.access_scope(&a, "Contrato Fictício 2", Some(&w2)).await;
    let c_principal = f
        .access_scope(&a, "Contrato Fictício Principal", Some(&w1))
        .await;
    let mut assets = vec![];
    for name in ["Terreno Fictício", "Galpão Fictício"] {
        let r = f
            .pf(
                &a,
                PortfolioCommand::CreateAsset {
                    context: f.pfctx(&a).await,
                    asset: AssetInput {
                        name: name.into(),
                        kind: Some(AssetKind::Land),
                        tenure: Some(Tenure::Owned),
                        ..AssetInput::default()
                    },
                },
            )
            .await
            .unwrap();
        assets.push(r.subject.unwrap());
    }
    // Ativo de terceiro sem titular é recusado.
    error(
        f.pf(
            &a,
            PortfolioCommand::CreateAsset {
                context: f.pfctx(&a).await,
                asset: AssetInput {
                    name: "Ativo sem titular".into(),
                    kind: Some(AssetKind::Building),
                    tenure: Some(Tenure::Leased),
                    ..AssetInput::default()
                },
            },
        )
        .await,
        "invalid_input",
    );
    let link = |kind, target: &str| PortfolioCommand::Link {
        context: PortfolioContext {
            organization_id: String::new(),
            context_version: 0,
        },
        work_id: w1.clone(),
        kind,
        target_id: target.into(),
    };
    let ctx = f.pfctx(&a).await;
    let with = |c: PortfolioCommand| match c {
        PortfolioCommand::Link {
            work_id,
            kind,
            target_id,
            ..
        } => PortfolioCommand::Link {
            context: ctx.clone(),
            work_id,
            kind,
            target_id,
        },
        other => other,
    };
    for asset in &assets {
        f.pf(&a, with(link(LinkKind::Asset, asset))).await.unwrap();
    }
    for contract in [&c1, &c2] {
        f.pf(&a, with(link(LinkKind::Contract, contract)))
            .await
            .unwrap();
    }
    // Duas obras no mesmo ativo continuam distintas.
    f.pf(
        &a,
        PortfolioCommand::Link {
            context: ctx.clone(),
            work_id: w2.clone(),
            kind: LinkKind::Asset,
            target_id: assets[0].clone(),
        },
    )
    .await
    .unwrap();
    // Mesmo vínculo de novo e contrato da própria obra principal: recusados.
    error(
        f.pf(&a, with(link(LinkKind::Contract, &c1))).await,
        "portfolio_duplicate",
    );
    error(
        f.pf(&a, with(link(LinkKind::Contract, &c_principal))).await,
        "invalid_input",
    );
    // Contrato inexistente: mesma resposta de cadastro indisponível.
    error(
        f.pf(
            &a,
            with(link(LinkKind::Contract, &Uuid::new_v4().to_string())),
        )
        .await,
        "record_unavailable",
    );
    for (system, value) in [("ERP", "OB-0001"), ("Planilha antiga", "A-17")] {
        f.pf(
            &a,
            PortfolioCommand::AddExternalId {
                context: ctx.clone(),
                work_id: w1.clone(),
                system: system.into(),
                value: value.into(),
            },
        )
        .await
        .unwrap();
    }
    // Identificação externa repetida, mesmo com outra caixa e noutra obra: recusada.
    error(
        f.pf(
            &a,
            PortfolioCommand::AddExternalId {
                context: ctx.clone(),
                work_id: w2.clone(),
                system: "erp".into(),
                value: "ob-0001".into(),
            },
        )
        .await,
        "portfolio_duplicate",
    );
    // Código interno repetido em outra obra: recusado e nada gravado.
    let before = f.portfolio_rows().await;
    let v2 = f.work_version(&a, &w2).await;
    error(
        f.pf(
            &a,
            PortfolioCommand::UpdateWork {
                context: ctx.clone(),
                work_id: w2.clone(),
                expected_version: v2,
                work: linear("lin-1", "", ""),
            },
        )
        .await,
        "portfolio_duplicate",
    );
    error(
        f.pf(
            &a,
            PortfolioCommand::CreateWork {
                context: ctx.clone(),
                name: "Obra Repetida".into(),
                work: linear("LIN-2", "", ""),
            },
        )
        .await,
        "portfolio_duplicate",
    );
    assert_eq!(f.portfolio_rows().await, before);

    let state = f.portfolio(&a, Some(&w1)).await.unwrap().state;
    assert_eq!(state.total, 2, "cada obra uma vez");
    assert_eq!(state.works.iter().filter(|w| w.id == w1).count(), 1);
    let row = state.works.iter().find(|w| w.id == w1).unwrap();
    assert_eq!(
        (row.assets, row.contracts, row.external_ids.len()),
        (2, 3, 2)
    );
    assert_eq!(state.summary.works, 2);
    assert_eq!(state.map.iter().filter(|p| p.id == w1).count(), 1);
    let detail = state.detail.unwrap();
    assert_eq!(detail.links.iter().filter(|l| l.principal).count(), 1);
    // Filtro por ativo: as duas obras do mesmo ativo, cada uma uma vez.
    let by_asset = f
        .service
        .portfolio_context(
            &a.token,
            &PortfolioQuery {
                filters: canteiro_contracts::portfolio::PortfolioFilters {
                    asset_id: assets[0].clone(),
                    ..Default::default()
                },
                work: None,
            },
        )
        .await
        .unwrap()
        .state;
    assert_eq!(by_asset.total, 2);

    // Encerrar vínculo: exige motivo; o registro continua e não reabre.
    let link_id = detail
        .links
        .iter()
        .find(|l| l.kind == LinkKind::Contract && !l.principal)
        .unwrap()
        .id
        .clone();
    error(
        f.pf(
            &a,
            PortfolioCommand::EndLink {
                context: ctx.clone(),
                work_id: w1.clone(),
                link_id: link_id.clone(),
                reason: "x".into(),
            },
        )
        .await,
        "invalid_input",
    );
    f.pf(
        &a,
        PortfolioCommand::EndLink {
            context: ctx.clone(),
            work_id: w1.clone(),
            link_id: link_id.clone(),
            reason: "Contrato atende outra obra".into(),
        },
    )
    .await
    .unwrap();
    error(
        f.pf(
            &a,
            PortfolioCommand::EndLink {
                context: ctx.clone(),
                work_id: w1.clone(),
                link_id,
                reason: "Contrato atende outra obra".into(),
            },
        )
        .await,
        "record_unavailable",
    );
    let ended: i64 =
        sqlx::query_scalar("SELECT count(*) FROM canteiro.work_links WHERE ended_at IS NOT NULL")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(ended, 1);
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn allocation_closes_exactly_and_invalid_coordinates_are_refused_without_writes() {
    let f = Fixture::new(4).await;
    let a = f.person("pf-alloc", true).await;
    let (company, _) = f.create(&a, "Construtora Fictícia Delta").await;
    f.select(&a, &company).await;
    let ctx = f.pfctx(&a).await;
    let w = f
        .new_work(&a, "Obra Fictícia Rateada", linear("RAT-1", "", ""))
        .await;
    let before = f.portfolio_rows().await;
    let version = f.work_version(&a, &w).await;
    let save = |lines: Vec<AllocationInput>, expected: i64| PortfolioCommand::SaveAllocation {
        context: ctx.clone(),
        work_id: w.clone(),
        expected_version: expected,
        lines,
    };
    let open = f
        .pf(
            &a,
            save(
                vec![line("4299001", "60", "600"), line("4299002", "27,5", "275")],
                version,
            ),
        )
        .await;
    let e = match open {
        Err(e) => e,
        Ok(_) => panic!("rateio aberto gravado"),
    };
    assert_eq!(e.code(), "allocation_open");
    assert!(
        e.message().contains("faltam 12,5% e 125 m"),
        "{}",
        e.message()
    );
    // Município fora da tabela de referência: recusado.
    error(
        f.pf(
            &a,
            save(
                vec![line("4299001", "60", "600"), line("4298999", "40", "400")],
                version,
            ),
        )
        .await,
        "invalid_input",
    );
    assert_eq!(f.portfolio_rows().await, before, "nada gravado");
    let ok = f
        .pf(
            &a,
            save(
                vec![line("4299001", "60", "600"), line("4299002", "40", "400")],
                version,
            ),
        )
        .await
        .unwrap();
    let detail = ok.state.detail.unwrap();
    assert_eq!(detail.allocation.as_ref().unwrap().revision, 1);
    assert!(!detail.row.allocation_pending);
    // Versão antiga: recusada.
    error(
        f.pf(&a, save(vec![line("4299001", "100", "1000")], version))
            .await,
        "version_conflict",
    );
    // Mudar a dimensão deixa o rateio pendente, sem apagar a revisão gravada.
    let mut longer = linear("RAT-1", "", "");
    longer.dimension = "1200".into();
    let changed = f
        .pf(
            &a,
            PortfolioCommand::UpdateWork {
                context: ctx.clone(),
                work_id: w.clone(),
                expected_version: detail.version,
                work: longer,
            },
        )
        .await
        .unwrap();
    assert!(changed.message.contains("grave de novo o rateio"));
    let d = changed.state.detail.unwrap();
    assert!(d.row.allocation_pending && d.allocation.unwrap().outdated);

    // Coordenadas inválidas: recusadas no servidor sem gravar; ausência continua ausência.
    let rows = f.portfolio_rows().await;
    for (lat, lon, code) in [
        ("90,0000001", "-148", "invalid_input"),
        ("-27,59541234", "-48", "invalid_input"),
        ("0", "0", "invalid_input"),
        ("-27,5", "", "invalid_input"),
        ("38,7", "-9,1", "outside_brazil"),
    ] {
        error(
            f.pf(
                &a,
                PortfolioCommand::CreateWork {
                    context: ctx.clone(),
                    name: "Obra Fictícia Inválida".into(),
                    work: linear("", lat, lon),
                },
            )
            .await,
            code,
        );
    }
    let mut no_origin = linear("", "-27,5", "-48,5");
    no_origin.location.origin = None;
    error(
        f.pf(
            &a,
            PortfolioCommand::CreateWork {
                context: ctx.clone(),
                name: "Obra Fictícia Sem Origem".into(),
                work: no_origin,
            },
        )
        .await,
        "invalid_input",
    );
    assert_eq!(f.portfolio_rows().await, rows);
    let unlocated = f
        .new_work(&a, "Obra Fictícia Sem Mapa", linear("", "", ""))
        .await;
    let stored: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT latitude::text, longitude::text FROM canteiro.works WHERE id=$1")
            .bind(Uuid::parse_str(&unlocated).unwrap())
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(stored, (None, None));
    // Confirmação explícita aceita ativo no exterior; a coordenada é gravada exata.
    let mut abroad = linear("", "38,7", "-9,1");
    abroad.location.confirm_outside_brazil = true;
    let abroad = f.new_work(&a, "Obra Fictícia no Exterior", abroad).await;
    let stored: String =
        sqlx::query_scalar("SELECT latitude::text FROM canteiro.works WHERE id=$1")
            .bind(Uuid::parse_str(&abroad).unwrap())
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(stored, "38.7");

    // Trechos: só obra linear, no máximo dois níveis, revisões permanentes.
    let v = f.work_version(&a, &w).await;
    let seg = |code: &str, parent: &str| SegmentInput {
        code: code.into(),
        parent: parent.into(),
        municipality: "4299001".into(),
        start: "0".into(),
        end: "500".into(),
        extension: "500".into(),
        ..SegmentInput::default()
    };
    let saved = f
        .pf(
            &a,
            PortfolioCommand::SaveSegments {
                context: ctx.clone(),
                work_id: w.clone(),
                expected_version: v,
                segments: vec![seg("T1", ""), seg("T1.1", "T1"), seg("T2", "")],
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.state.detail.unwrap().segments.len(), 3);
    error(
        f.pf(
            &a,
            PortfolioCommand::SaveSegments {
                context: ctx.clone(),
                work_id: w.clone(),
                expected_version: v + 1,
                segments: vec![seg("T1", ""), seg("T1.1", "T1"), seg("T1.1.1", "T1.1")],
            },
        )
        .await,
        "invalid_input",
    );
    // Edificação não aceita trechos nem via.
    let building = f
        .new_work(
            &a,
            "Edifício Fictício",
            WorkInput {
                nature: Some(WorkNature::Building),
                location: located("", ""),
                ..WorkInput::default()
            },
        )
        .await;
    let bv = f.work_version(&a, &building).await;
    error(
        f.pf(
            &a,
            PortfolioCommand::SaveSegments {
                context: ctx.clone(),
                work_id: building,
                expected_version: bv,
                segments: vec![seg("T1", "")],
            },
        )
        .await,
        "invalid_input",
    );
    f.close().await;
}

#[tokio::test]
#[ignore = "requer PostgreSQL real isolado"]
async fn edit_work_needs_the_exact_grant_and_old_versions_replays_and_races_are_safe() {
    let f = Fixture::new(6).await;
    let a = f.person("pf-owner", true).await;
    let m = f.person("pf-manager", true).await;
    let n = f.person("pf-second", true).await;
    let (company, _) = f.create(&a, "Construtora Fictícia Épsilon").await;
    f.select(&a, &company).await;
    let w = f
        .new_work(&a, "Obra Fictícia Editável", linear("ED-1", "", ""))
        .await;
    let other = f
        .new_work(&a, "Obra Fictícia Outra", linear("ED-2", "", ""))
        .await;
    let contract = f
        .access_scope(&a, "Contrato Fictício da Obra", Some(&w))
        .await;
    f.join_access_company(&a, &m, &company).await;
    f.join_access_company(&a, &n, &company).await;
    let mctx = f.pfctx(&m).await;
    let update = |ctx: &PortfolioContext, work: &str, version: i64, code: &str| {
        PortfolioCommand::UpdateWork {
            context: ctx.clone(),
            work_id: work.into(),
            expected_version: version,
            work: linear(code, "", ""),
        }
    };
    // Consultar sem Editar: recusado. Editar no contrato não vale para a obra.
    f.grant_actions(&a, &m, &w, vec![Action::View]).await;
    let v = f.work_version(&a, &w).await;
    error(
        f.pf(&m, update(&mctx, &w, v, "ED-1")).await,
        "work_edit_denied",
    );
    let on_contract = f
        .access_command(
            &a,
            AccessCommand::Grant {
                context: f.current_scope(&a).await,
                scope_id: contract.clone(),
                user_email: m.email.clone(),
                role: Role::Manager,
                actions: vec![Action::View, Action::EditWork],
                max_amount: money("0"),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await;
    error(on_contract, "invalid_input");
    // Outro papel não recebe o ato.
    let viewer = f
        .access_command(
            &a,
            AccessCommand::Grant {
                context: f.current_scope(&a).await,
                scope_id: w.clone(),
                user_email: n.email.clone(),
                role: Role::Viewer,
                actions: vec![Action::View, Action::EditWork],
                max_amount: money("0"),
                valid_from: "2000-01-01T00:00:00Z".into(),
                valid_until: Some("2099-01-01T00:00:00Z".into()),
                required: false,
            },
        )
        .await;
    assert!(viewer.is_err());

    f.grant_actions(&a, &m, &w, vec![Action::View, Action::EditWork])
        .await;
    let detail = f
        .portfolio(&m, Some(&w))
        .await
        .unwrap()
        .state
        .detail
        .unwrap();
    assert!(detail.can_edit);
    // Sem herança: a outra obra continua fora do alcance.
    error(f.portfolio(&m, Some(&other)).await, "work_unavailable");
    // Gestor não cria obra nem altera empreendimento ou ativo.
    error(
        f.pf(
            &m,
            PortfolioCommand::CreateWork {
                context: mctx.clone(),
                name: "Obra do Gestor".into(),
                work: linear("", "", ""),
            },
        )
        .await,
        "portfolio_admin_only",
    );
    let enterprise = f
        .pf(
            &a,
            PortfolioCommand::CreateEnterprise {
                context: f.pfctx(&a).await,
                enterprise: canteiro_contracts::portfolio::EnterpriseInput {
                    title: "Empreendimento Fictício".into(),
                    code: "EMP-1".into(),
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap()
        .subject
        .unwrap();
    let mut with_enterprise = linear("ED-1", "", "");
    with_enterprise.enterprise_id = enterprise.clone();
    error(
        f.pf(
            &m,
            PortfolioCommand::UpdateWork {
                context: mctx.clone(),
                work_id: w.clone(),
                expected_version: v,
                work: with_enterprise,
            },
        )
        .await,
        "portfolio_admin_only",
    );

    // Repetição com a mesma chave devolve o resultado sem gravar de novo.
    let key = Uuid::new_v4();
    let first = f
        .pf_keyed(&m, update(&mctx, &w, v, "ED-1A"), key)
        .await
        .unwrap();
    assert!(!first.replayed);
    let rows = f.portfolio_rows().await;
    let again = f
        .pf_keyed(&m, update(&mctx, &w, v, "ED-1A"), key)
        .await
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.message, first.message);
    assert_eq!(f.portfolio_rows().await, rows);
    error(
        f.pf_keyed(&m, update(&mctx, &w, v, "ED-OUTRO"), key).await,
        "operation_key_reused",
    );
    // Versão antiga: recusada.
    error(
        f.pf(&m, update(&mctx, &w, v, "ED-1B")).await,
        "version_conflict",
    );

    // Corrida: duas alterações da mesma versão, uma grava e a outra recebe conflito.
    let current = f.work_version(&a, &w).await;
    let actx = f.pfctx(&a).await;
    let (x, y) = tokio::join!(
        f.pf(&a, update(&actx, &w, current, "ED-X")),
        f.pf(&m, update(&mctx, &w, current, "ED-Y"))
    );
    assert_eq!(
        [x.is_ok(), y.is_ok()].iter().filter(|ok| **ok).count(),
        1,
        "exatamente uma alteração vence"
    );
    for r in [x, y] {
        if let Err(e) = r {
            assert_eq!(e.code(), "version_conflict");
        }
    }
    assert_eq!(f.work_version(&a, &w).await, current + 1);

    // Retirado o acesso, a repetição também é recusada.
    let grants: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT g.id, g.version FROM canteiro.access_grants g WHERE g.user_id=$1 AND g.revoked_at IS NULL",
    )
    .bind(m.id)
    .fetch_all(&f.admin)
    .await
    .unwrap();
    for (grant, version) in grants {
        f.access_command(
            &a,
            AccessCommand::RevokeGrant {
                context: f.current_scope(&a).await,
                grant_id: grant.to_string(),
                grant_version: version,
            },
        )
        .await
        .unwrap();
    }
    error(
        f.pf_keyed(&m, update(&mctx, &w, v, "ED-1A"), key).await,
        "work_unavailable",
    );
    assert_eq!(f.portfolio(&m, None).await.unwrap().state.total, 0);

    // Administrador sem verificação em duas etapas vê só o que foi concedido.
    // Administrador cujo papel foi gravado sem a verificação em duas etapas ativa.
    let weak = f.person("pf-weak-admin", false).await;
    f.add(&a, &weak, OrganizationRole::Member).await;
    sqlx::query("UPDATE canteiro.organization_members SET role='administrator' WHERE user_id=$1")
        .bind(weak.id)
        .execute(&f.admin)
        .await
        .unwrap();
    f.select(&weak, &company).await;
    let weak_state = f.portfolio(&weak, None).await.unwrap().state;
    assert_eq!(weak_state.total, 0);
    assert!(!weak_state.permissions.administer);
    f.close().await;
}
