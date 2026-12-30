use super::*;
use canteiro_domain::units::MeasureUnit;
use time::Date;

fn cost_category(value: &str) -> Result<CostCategory, AuthError> {
    match value {
        "material" => Ok(CostCategory::Material),
        "labor" => Ok(CostCategory::Labor),
        "equipment" => Ok(CostCategory::Equipment),
        "service" => Ok(CostCategory::Service),
        "transport" => Ok(CostCategory::Transport),
        _ => Err(AuthError::unavailable()),
    }
}
fn category_name(value: CostCategory) -> &'static str {
    match value {
        CostCategory::Material => "material",
        CostCategory::Labor => "labor",
        CostCategory::Equipment => "equipment",
        CostCategory::Service => "service",
        CostCategory::Transport => "transport",
    }
}
pub(super) async fn load_catalog(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    catalog: &str,
    edition: u32,
) -> Result<CatalogEdition, AuthError> {
    load_catalog_selection(tx, tenant, scope, catalog, edition, None).await
}

// Uma seleção é usada apenas no cálculo, nunca como uma edição para publicação
// ou comparação histórica.
pub(super) async fn load_catalog_selection(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    scope: Uuid,
    catalog: &str,
    edition: u32,
    codes: Option<&[String]>,
) -> Result<CatalogEdition, AuthError> {
    let edition_number = i32::try_from(edition).map_err(|_| invalid("Edição inválida."))?;
    let header = tx
        .catalog_header(tenant, scope, catalog, edition_number)
        .await?
        .ok_or_else(record_denied)?;
    let rows = if let Some(codes) = codes {
        let selected = tx
            .catalog_lines_for_codes(tenant, scope, catalog, edition_number, codes)
            .await?;
        if selected.len() != codes.len() {
            return Err(invalid(
                "O código do insumo não existe na edição informada.",
            ));
        }
        selected
    } else {
        tx.catalog_lines(tenant, scope, catalog, edition_number)
            .await?
    };
    let items = rows
        .into_iter()
        .map(|r| {
            Ok(CatalogItem {
                code: r.code,
                description: r.description,
                category: cost_category(&r.category)?,
                unit: r
                    .unit
                    .parse::<MeasureUnit>()
                    .map_err(|_| AuthError::unavailable())?,
                price: r.price.parse().map_err(|_| AuthError::unavailable())?,
            })
        })
        .collect::<Result<Vec<_>, AuthError>>()?;
    CatalogEdition::assemble(
        header.catalog_id,
        edition,
        header
            .published_on
            .to_string()
            .parse()
            .map_err(|_| AuthError::unavailable())?,
        CostSource {
            title: header.source_title,
            organization: header.source_organization,
            license: header.license,
            locality: header.locality,
            tax_regime: header.tax_regime,
            competence: format!(
                "{:04}-{:02}",
                header.competence.year(),
                header.competence.month() as u8
            ),
        },
        items,
    )
    .map_err(|_| AuthError::unavailable())
}

fn edition_from_csv(input: &CatalogCsvImportCommand) -> Result<CatalogEdition, AuthError> {
    let published_on: canteiro_domain::CivilDate = input
        .published_on
        .parse()
        .map_err(|_| invalid("Informe a data de publicação no formato AAAA-MM-DD."))?;
    let items = canteiro_domain::catalog_csv::preview_import(&input.csv, input.locale)
        .map_err(|error| invalid(error.to_string()))?;
    CatalogEdition::assemble(
        input.catalog_id.clone(),
        input.edition,
        published_on,
        input.source.clone(),
        items,
    )
    .map_err(|_| invalid("Confira a identificação, fonte, licença, edição e linhas de preços."))
}

async fn queued_catalog_import(
    input: CatalogCsvImportCommand,
) -> Result<
    (
        (CatalogCsvImportCommand, CatalogEdition),
        super::budgets::ImportPermits<'static>,
    ),
    AuthError,
> {
    super::budgets::queued_import(move || {
        let edition = edition_from_csv(&input)?;
        Ok((input, edition))
    })
    .await
}

// A primeira publicação cria também o cabeçalho do catálogo, cujo título
// precisa de dois caracteres no PostgreSQL. Edições seguintes mantêm o
// título original e podem ter uma fonte de um único caractere.
fn validate_catalog_identity(
    existing: Option<Uuid>,
    scope: Uuid,
    source_title: &str,
) -> Result<(), AuthError> {
    if existing.is_some_and(|existing| existing != scope) {
        return Err(record_conflict());
    }
    if existing.is_none() && source_title.chars().count() < 2 {
        return Err(invalid(
            "Informe um título de fonte com ao menos dois caracteres para o novo catálogo.",
        ));
    }
    Ok(())
}

const PREVIEW_PAGE_SIZE: usize = 10;

fn preview_window(count: usize, requested: usize) -> (usize, usize, usize) {
    let pages = count.div_ceil(PREVIEW_PAGE_SIZE).max(1);
    let page = requested.clamp(1, pages);
    (page, pages, (page - 1) * PREVIEW_PAGE_SIZE)
}

impl AuthService {
    pub async fn estimating_catalog(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope_text: &str,
        catalog: &str,
        edition: u32,
    ) -> Result<CatalogEdition, AuthError> {
        self.limit("estimating-catalog", token, 30, 60).await?;
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(scope_text)?;
        require_budget(&a, scope, AccessAction::View, tx.now().await?)?;
        let value = load_catalog(&mut tx, a.tenant, scope, catalog, edition).await?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::View)
            .await?;
        tx.commit().await?;
        Ok(value)
    }
    /// Consulta comparativa autenticada em uma transação. A fonte anterior
    /// permanece legível e nenhuma edição histórica é regravada.
    pub async fn estimating_catalog_compare(
        &self,
        token: &str,
        context: &ReliabilityScope,
        scope_text: &str,
        catalog: &str,
        before: u32,
        after: u32,
    ) -> Result<CatalogComparison, AuthError> {
        self.limit("estimating-catalog-compare", token, 30, 60)
            .await?;
        if before == after {
            return Err(invalid(
                "Selecione duas edições diferentes da mesma tabela.",
            ));
        }
        let (mut tx, access) = self.record_access(token, Some(context)).await?;
        let a = access.ok_or_else(record_denied)?;
        let scope = id(scope_text)?;
        require_budget(&a, scope, AccessAction::View, tx.now().await?)?;
        let old = load_catalog(&mut tx, a.tenant, scope, catalog, before).await?;
        let new = load_catalog(&mut tx, a.tenant, scope, catalog, after).await?;
        let result = old
            .compare_to(&new)
            .map_err(|_| invalid("Não foi possível comparar essas edições."))?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::View)
            .await?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn estimating_catalog_publish(
        &self,
        token: &str,
        input: CatalogPublishCommand,
    ) -> Result<CatalogHeader, AuthError> {
        self.limit("estimating-publish-catalog", token, 20, 60)
            .await?;
        reason(&input.reason)?;
        let scope = id(&input.scope_id)?;
        let edition = &input.edition;
        let version =
            i32::try_from(edition.edition).map_err(|_| invalid("Edição de preços inválida."))?;
        let validated = CatalogEdition::assemble(
            edition.catalog_id.clone(),
            edition.edition,
            edition.published_on,
            edition.source.clone(),
            edition.items.values().cloned().collect(),
        )
        .map_err(|_| invalid("Confira a fonte, edição, unidades, preços e códigos da tabela."))?;
        if validated.items != edition.items {
            return Err(invalid(
                "Os códigos das linhas não correspondem ao catálogo enviado.",
            ));
        }
        let competence = Date::parse(
            &format!("{}-01", edition.source.competence),
            &time::macros::format_description!("[year]-[month]-[day]"),
        )
        .map_err(|_| invalid("Informe a competência da fonte no formato AAAA-MM."))?;
        let (mut tx, access) = self.record_access(token, Some(&input.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        require_budget(&a, scope, AccessAction::EditBudget, tx.now().await?)?;
        if tx
            .catalog_edition_exists(a.tenant, &edition.catalog_id, version)
            .await?
        {
            return Err(record_conflict());
        }
        validate_catalog_identity(
            tx.catalog_scope(a.tenant, &edition.catalog_id).await?,
            scope,
            &edition.source.title,
        )?;
        let rows = edition
            .items
            .values()
            .map(|item| {
                (
                    item.code.clone(),
                    item.description.clone(),
                    category_name(item.category).to_owned(),
                    item.unit.to_string(),
                    item.price.to_string(),
                )
            })
            .collect::<Vec<_>>();
        let borrowed = rows
            .iter()
            .map(
                |(code, description, category, unit, price)| NewCatalogLine {
                    code,
                    description,
                    category,
                    unit,
                    price,
                },
            )
            .collect::<Vec<_>>();
        let header = NewCatalogEdition {
            tenant: a.tenant,
            scope,
            catalog_id: &edition.catalog_id,
            edition: version,
            source_title: &edition.source.title,
            source_organization: &edition.source.organization,
            license: &edition.source.license,
            locality: &edition.source.locality,
            tax_regime: &edition.source.tax_regime,
            competence,
            published_on: edition.published_on.as_naive_date(),
            actor: a.actor.id,
        };
        let created = tx.catalog_publish(&header, &borrowed).await?;
        if !created {
            return Err(record_conflict());
        }
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "catalog_edition_published",
            Some(scope),
            &format!("catalog:{};edition:{}", edition.catalog_id, edition.edition),
        )
        .await?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::EditBudget)
            .await?;
        tx.commit().await?;
        Ok(CatalogHeader {
            scope_id: scope.to_string(),
            catalog_id: edition.catalog_id.clone(),
            edition: edition.edition,
            source: edition.source.clone(),
            published_on: edition.published_on.to_string(),
        })
    }
    /// Uma consulta autenticada, sem gravação, de todos os preços e da variação histórica.
    async fn authorize_catalog_import(
        &self,
        token: &str,
        input: &CatalogCsvImportCommand,
    ) -> Result<(), AuthError> {
        reason(&input.reason)?;
        let scope = id(&input.scope_id)?;
        let (mut tx, access) = self.record_access(token, Some(&input.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        require_budget(&a, scope, AccessAction::EditBudget, tx.now().await?)?;
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::EditBudget)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn estimating_catalog_csv_preview(
        &self,
        token: &str,
        input: CatalogCsvImportCommand,
    ) -> Result<CatalogCsvPreviewReply, AuthError> {
        self.estimating_catalog_csv_preview_page(token, input, 1)
            .await
    }

    pub async fn estimating_catalog_csv_preview_page(
        &self,
        token: &str,
        input: CatalogCsvImportCommand,
        requested_page: usize,
    ) -> Result<CatalogCsvPreviewReply, AuthError> {
        self.limit("estimating-catalog-import-preview", token, 10, 60)
            .await?;
        self.authorize_catalog_import(token, &input).await?;
        let ((input, edition), _permits) = queued_catalog_import(input).await?;
        // Revalida a autorização após a espera e o processamento do arquivo.
        let scope = id(&input.scope_id)?;
        let (mut tx, access) = self.record_access(token, Some(&input.context)).await?;
        let a = access.ok_or_else(record_denied)?;
        require_budget(&a, scope, AccessAction::EditBudget, tx.now().await?)?;
        let edition_number =
            i32::try_from(edition.edition).map_err(|_| invalid("Edição de preços inválida."))?;
        if tx
            .catalog_edition_exists(a.tenant, &edition.catalog_id, edition_number)
            .await?
        {
            return Err(record_conflict());
        }
        // A prévia não pode oferecer a criação de uma edição que a
        // publicação recusaria por pertencer a outro escopo da empresa.
        validate_catalog_identity(
            tx.catalog_scope(a.tenant, &edition.catalog_id).await?,
            scope,
            &edition.source.title,
        )?;
        let previous = tx
            .catalog_previous_header(a.tenant, scope, &edition.catalog_id, edition_number)
            .await?;
        let (
            previous_edition,
            previous_source,
            page,
            pages,
            included,
            changed,
            removed,
            added_sample,
            changed_sample,
            removed_sample,
        ) = if let Some(previous) = previous {
            let old = load_catalog(
                &mut tx,
                a.tenant,
                scope,
                &edition.catalog_id,
                previous.edition as u32,
            )
            .await?;
            let differences = old
                .compare_to(&edition)
                .map_err(|_| AuthError::unavailable())?;
            let included = differences.added.len();
            let changed = differences.changed.len();
            let removed = differences.removed.len();
            let (page, pages, offset) =
                preview_window(included.max(changed).max(removed), requested_page);
            (
                Some(previous.edition as u32),
                Some(old.source),
                page,
                pages,
                included,
                changed,
                removed,
                differences
                    .added
                    .into_iter()
                    .skip(offset)
                    .take(PREVIEW_PAGE_SIZE)
                    .collect(),
                differences
                    .changed
                    .into_iter()
                    .skip(offset)
                    .take(PREVIEW_PAGE_SIZE)
                    .collect(),
                differences
                    .removed
                    .into_iter()
                    .skip(offset)
                    .take(PREVIEW_PAGE_SIZE)
                    .collect(),
            )
        } else {
            let (page, pages, offset) = preview_window(edition.items.len(), requested_page);
            (
                None,
                None,
                page,
                pages,
                edition.items.len(),
                0,
                0,
                edition
                    .items
                    .values()
                    .skip(offset)
                    .take(PREVIEW_PAGE_SIZE)
                    .cloned()
                    .collect(),
                Vec::new(),
                Vec::new(),
            )
        };
        self.record_revalidate(&mut tx, token, &a, scope, AccessAction::EditBudget)
            .await?;
        tx.commit().await?;
        Ok(CatalogCsvPreviewReply {
            header: CatalogHeader {
                scope_id: scope.to_string(),
                catalog_id: edition.catalog_id,
                edition: edition.edition,
                source: edition.source,
                published_on: edition.published_on.to_string(),
            },
            items_total: edition.items.len(),
            sample: edition.items.values().take(20).cloned().collect(),
            previous_edition,
            previous_competence: previous_source
                .as_ref()
                .map(|source| source.competence.clone()),
            previous_source,
            page,
            pages,
            included,
            changed,
            removed,
            added_sample,
            changed_sample,
            removed_sample,
        })
    }

    /// Publica numa transação existente: nenhuma linha de uma edição rejeitada persiste.
    pub async fn estimating_catalog_csv_publish(
        &self,
        token: &str,
        input: CatalogCsvImportCommand,
    ) -> Result<CatalogHeader, AuthError> {
        self.limit("estimating-catalog-import-publish", token, 10, 60)
            .await?;
        self.authorize_catalog_import(token, &input).await?;
        let ((input, edition), _permits) = queued_catalog_import(input).await?;
        self.estimating_catalog_publish(
            token,
            CatalogPublishCommand {
                context: input.context,
                scope_id: input.scope_id,
                edition,
                reason: input.reason,
            },
        )
        .await
    }
}

#[cfg(test)]
mod import_diagnostics_tests {
    use super::*;

    #[test]
    fn first_catalog_title_matches_database_constraint() {
        let scope = Uuid::nil();
        for title in ["A", "Á"] {
            let error = validate_catalog_identity(None, scope, title).unwrap_err();
            assert!(error.message().contains("dois caracteres"));
            assert!(validate_catalog_identity(Some(scope), scope, title).is_ok());
        }
        assert!(validate_catalog_identity(None, scope, "ÁB").is_ok());
        assert!(validate_catalog_identity(Some(Uuid::from_u128(1)), scope, "Fonte").is_err());
    }

    #[test]
    fn preview_pages_cover_ten_thousand_differences() {
        assert_eq!(preview_window(0, 1), (1, 1, 0));
        assert_eq!(preview_window(31, 2), (2, 4, 10));
        assert_eq!(preview_window(10_000, usize::MAX), (1000, 1000, 9990));
        assert_eq!(preview_window(10_000, 0), (1, 1000, 0));
    }

    #[tokio::test]
    async fn catalog_import_reports_physical_row_and_column_without_publication() {
        let mut command = CatalogCsvImportCommand {
            context: ReliabilityScope {
                organization_id: Uuid::nil().to_string(),
                context_version: 1,
            },
            scope_id: Uuid::nil().to_string(),
            catalog_id: "historico".into(),
            edition: 1,
            published_on: "2026-11-01".into(),
            source: CostSource {
                title: "Teste".into(),
                organization: "Fonte".into(),
                license: "Uso interno".into(),
                locality: "SC".into(),
                tax_regime: "regular".into(),
                competence: "2026-11".into(),
            },
            reason: "Conferência".into(),
            csv: format!(
                "{}\ncodigo;descricao;categoria;unidade;preco\nA;Serviço;service;m;=2+2",
                canteiro_domain::catalog_csv::FORMAT_VERSION
            ),
            locale: canteiro_domain::budget_csv::NumberLocale::PtBr,
        };
        let Err(error) = queued_catalog_import(command.clone()).await else {
            panic!("a fórmula não pode ser importada");
        };
        assert!(error.message().contains("Linha 3, coluna 5"));
        assert!(error.message().contains("Conteúdo executável"));

        // Exercita a mesma fila da prévia e da publicação com um lote completo.
        use std::fmt::Write;
        command.csv = format!(
            "{}\ncodigo;descricao;categoria;unidade;preco\n",
            canteiro_domain::catalog_csv::FORMAT_VERSION
        );
        for index in 1..=10_000 {
            writeln!(&mut command.csv, "I{index};Serviço;service;m;1,25").unwrap();
        }
        let ((mut command, edition), permits) = queued_catalog_import(command).await.unwrap();
        assert_eq!(edition.items.len(), 10_000);
        assert!(edition.items.contains_key("I10000"));
        drop(permits);
        let last = command.csv.rfind(";1,25").unwrap();
        command.csv.replace_range(last..last + 5, ";=2+2");
        let Err(error) = queued_catalog_import(command).await else {
            panic!("a última célula deve invalidar o lote completo");
        };
        assert!(error.message().contains("Linha 10002, coluna 5"));
        assert!(error.message().contains("Conteúdo executável"));
    }
}
