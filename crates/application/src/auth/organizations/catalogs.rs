//! Catálogos de custos e preços de referência (issue 16; decisão 0014).
//!
//! - catálogos são da empresa; quem lê tem Consultar catálogos, Preparar edições ou
//!   Revisar e disponibilizar (o administrador com verificação em duas etapas consulta,
//!   sem preparar nem disponibilizar); catálogo, edição ou importação inexistente, de outra
//!   empresa ou fora do acesso recebe a mesma resposta;
//! - todo preço é lido por uma edição escolhida (competência, local, regime e revisão);
//!   não existe consulta de "preço atual";
//! - o arquivo é conferido inteiro numa transação; nada fica consultável até a revisão
//!   disponibilizar a edição de uma vez, por outra pessoa que não preparou a edição, não
//!   enviou o arquivo e não registrou conversão usada por ele;
//! - unidade diferente da já disponibilizada para o mesmo código exige conversão registrada;
//! - edição disponibilizada não muda; correção é nova revisão da mesma competência.
use super::catalog_import::{self, FileFailure, MAX_FILE_BYTES, Published};
use super::*;
use base64::Engine as _;
use canteiro_contracts::catalogs::*;
use canteiro_contracts::forms::{DecimalKind, format_decimal_pt_br, parse_decimal_pt_br};
use canteiro_domain::CivilDate;
use canteiro_domain::catalog::{
    self as rules, CatalogAbilities, CatalogCapability, CatalogCategory, CatalogError, Competence,
    EditionItem, ImportStatus, ItemDiff, LicenseKind, LicenseTerms, PayrollRegime, UnitConversion,
};
use canteiro_domain::decimal::{ExactDecimal, Factor, UnitPrice};
use canteiro_domain::units::MeasureUnit;
use canteiro_persistence::catalogs::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::str::FromStr;

pub const ITEMS_PAGE: i64 = 50;
pub const DIFF_PAGE: usize = 100;
const PROBLEMS_SHOWN: i64 = 200;
const REVALIDATED: &str = "Conferido de novo com o mesmo arquivo depois de registrar conversões.";

fn unavailable_catalog() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "catalog_unavailable",
        "Catálogo, edição ou importação não encontrado nesta empresa ou fora do seu acesso. Atualize a lista; se precisar consultar catálogos, peça ao administrador da empresa a permissão Consultar catálogos.",
    )
}
fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Forbidden, code, message)
}
fn manage_denied() -> AuthError {
    forbidden(
        "catalog_manage_denied",
        "Sua conta não pode preparar catálogos nesta empresa. Peça ao administrador a permissão Preparar edições de catálogo. Nada foi gravado.",
    )
}
fn review_denied() -> AuthError {
    forbidden(
        "catalog_review_denied",
        "Sua conta não pode disponibilizar nem retirar edições. Peça ao administrador a permissão Revisar e disponibilizar edições. Nada foi gravado.",
    )
}
fn administer_denied() -> AuthError {
    forbidden(
        "catalog_administer_denied",
        "Permissões de catálogo são concedidas por administrador da empresa com a verificação em duas etapas confirmada. Nada foi gravado.",
    )
}
fn segregation() -> AuthError {
    forbidden(
        "catalog_segregation",
        "Outra pessoa com a permissão de revisão precisa conferir e disponibilizar esta edição. Quem preparou a edição, enviou o arquivo ou registrou conversão usada por ele não a disponibiliza. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn version_conflict() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "Outra pessoa alterou este registro depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
fn state_error(message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, "catalog_state", message)
}
fn conflict(code: &'static str, message: impl Into<std::borrow::Cow<'static, str>>) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, code, message)
}
fn rule(error: CatalogError) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{error} Nada foi gravado."),
    )
}
fn input(message: impl std::fmt::Display) -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{message} Nada foi gravado."),
    )
}
/// Recusa de regra do banco que a aplicação não antecipou: nada foi gravado.
fn refused() -> AuthError {
    conflict(
        "catalog_refused",
        "A operação não atende às conferências do catálogo neste momento, provavelmente porque outra pessoa alterou a edição. Atualize a tela e confira antes de tentar de novo. Nada foi gravado.",
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn date(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}
fn show_date(value: &str) -> String {
    date(value)
        .map(|d| d.as_naive_date().format("%d/%m/%Y").to_string())
        .unwrap_or_default()
}
fn optional_date(value: &str, what: &'static str) -> Result<Option<String>, AuthError> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    date(v)
        .map(|d| Some(d.to_string()))
        .ok_or_else(|| input(what))
}
fn optional_line(
    value: &str,
    min: usize,
    max: usize,
    what: &'static str,
) -> Result<Option<String>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        rules::line(value, min, max, CatalogError::Name)
            .map(Some)
            .map_err(|_| input(what))
    }
}
fn reason(value: &str) -> Result<String, AuthError> {
    rules::line(value, 10, 500, CatalogError::Reason).map_err(rule)
}
fn price_text(price: Option<&str>) -> String {
    match price {
        Some(p) => format!("R$ {}", format_decimal_pt_br(p)),
        None => "Sem preço nesta edição".into(),
    }
}
fn brasilia(value: chrono::DateTime<chrono::Utc>) -> String {
    value
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .format("%d/%m/%Y %H:%M")
        .to_string()
}
fn size_text(bytes: i32) -> String {
    if bytes >= 1024 * 1024 {
        format!(
            "{},{} MiB",
            bytes / (1024 * 1024),
            (bytes % (1024 * 1024)) * 10 / (1024 * 1024)
        )
    } else {
        format!("{} KiB", (bytes + 1023) / 1024)
    }
}

/// Pessoa, empresa e capacidades conferidas na transação.
struct Reach {
    tenant: Uuid,
    can: CatalogAbilities,
    administer: bool,
}
impl Reach {
    /// Autor e e-mails só para quem prepara, revisa ou administra.
    fn sees_people(&self) -> bool {
        self.can.manage || self.can.review || self.administer
    }
}

async fn reach(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    own: &StoredMember,
) -> Result<Reach, AuthError> {
    let granted: Vec<CatalogCapability> = tx
        .party_capabilities(tenant, actor.id)
        .await?
        .iter()
        .filter_map(|c| CatalogCapability::parse(c))
        .collect();
    let administrator = own.role == "administrator";
    Ok(Reach {
        tenant,
        can: CatalogAbilities::resolve(&granted, administrator, actor.mfa),
        administer: administrator && actor.mfa,
    })
}

/// Filtros da tela vindos do endereço.
#[derive(Clone, Debug, Default)]
pub struct CatalogQuery {
    pub catalog: Option<String>,
    pub edition: Option<String>,
    pub text: String,
    pub category: Option<String>,
    pub page: u32,
    pub compare_from: Option<String>,
    pub compare_to: Option<String>,
    pub code: Option<String>,
}

fn check_query(q: &CatalogQuery) -> Result<(), AuthError> {
    for v in [&q.catalog, &q.edition, &q.compare_from, &q.compare_to]
        .into_iter()
        .flatten()
    {
        id(v)?;
    }
    if q.text.chars().count() > 120 || q.page > 10_000 {
        return Err(invalid("Confira a busca e a página."));
    }
    if q.category
        .as_deref()
        .is_some_and(|c| CatalogCategory::parse(c).is_none())
    {
        return Err(invalid("Escolha uma categoria da lista."));
    }
    if q.code
        .as_deref()
        .is_some_and(|c| rules::item_code(c).is_err())
    {
        return Err(invalid("Confira o código do item."));
    }
    if q.compare_from.is_some() != q.compare_to.is_some() {
        return Err(invalid(
            "Escolha as duas edições para comparar: a de origem e a de destino.",
        ));
    }
    Ok(())
}

fn license_of(c: &StoredCatalog) -> LicenseTerms {
    LicenseTerms {
        kind: LicenseKind::parse(&c.license_kind).unwrap_or(LicenseKind::Own),
        holder: c.license_holder.clone(),
        reference: c.license_reference.clone(),
        url: c.license_url.clone(),
        accessed_on: c.license_accessed_on.as_deref().and_then(date),
        valid_until: c.license_valid_until.as_deref().and_then(date),
    }
}
fn license_text(c: &StoredCatalog) -> String {
    license_line(
        &c.license_kind,
        c.license_holder.as_deref(),
        c.license_reference.as_deref(),
        c.license_url.as_deref(),
        c.license_accessed_on.as_deref(),
        c.license_valid_until.as_deref(),
    )
}
fn license_line(
    kind: &str,
    holder: Option<&str>,
    reference: Option<&str>,
    url: Option<&str>,
    accessed: Option<&str>,
    valid: Option<&str>,
) -> String {
    let kind = LicenseKind::parse(kind).unwrap_or(LicenseKind::Own);
    let mut parts = vec![kind.label().to_owned()];
    if let Some(h) = holder {
        parts.push(format!("titular {h}"));
    }
    if let Some(r) = reference {
        parts.push(format!("autorização {r}"));
    }
    if let Some(u) = url {
        parts.push(format!("fonte {u}"));
    }
    if let Some(a) = accessed {
        parts.push(format!("consultada em {}", show_date(a)));
    }
    if let Some(v) = valid {
        parts.push(format!("válida até {}", show_date(v)));
    }
    parts.join(" · ")
}
/// Licença guardada na edição ao disponibilizar (R4; revisão 018 da correção 016, M2).
fn published_license(e: &StoredEdition) -> Option<String> {
    e.published_license_kind.as_deref().map(|kind| {
        format!(
            "Licença registrada ao disponibilizar: {}.",
            license_line(
                kind,
                e.published_license_holder.as_deref(),
                e.published_license_reference.as_deref(),
                e.published_license_url.as_deref(),
                e.published_license_accessed_on.as_deref(),
                e.published_license_valid_until.as_deref(),
            )
        )
    })
}
fn license_warning(c: &StoredCatalog, today: CivilDate) -> Option<String> {
    license_of(c).expired(today).then(|| {
        format!(
            "A licença de uso desta base venceu em {}. As edições existentes continuam consultáveis para histórico; nova edição só é disponibilizada depois de atualizar a licença.",
            c.license_valid_until.as_deref().map(show_date).unwrap_or_default()
        )
    })
}

fn competence(e: &StoredEdition) -> Competence {
    e.competence
        .parse()
        .unwrap_or_else(|_| Competence::new(1990, 1).expect("fixo"))
}
fn regime(e: &StoredEdition) -> PayrollRegime {
    PayrollRegime::parse(&e.regime).unwrap_or(PayrollRegime::NotApplicable)
}
fn locality(e: &StoredEdition) -> String {
    match &e.municipality_name {
        Some(m) if *m != e.locality_label => format!("{} ({m}/{})", e.locality_label, e.uf),
        _ => format!("{} · {}", e.locality_label, e.uf),
    }
}
fn same_series(a: &StoredEdition, b: &StoredEdition) -> bool {
    a.catalog_id == b.catalog_id
        && a.uf == b.uf
        && a.municipality_code == b.municipality_code
        && a.locality_label == b.locality_label
        && a.regime == b.regime
}
fn edition_label(e: &StoredEdition) -> String {
    format!(
        "Ref. {} · {} · {} · Revisão {}",
        competence(e),
        locality(e),
        regime(e).label(),
        e.revision
    )
}

/// Resumo da edição com o aviso de desatualização calculado contra a série.
fn edition_summary(
    e: &StoredEdition,
    all: &[StoredEdition],
    current: Competence,
    staleness: i16,
) -> EditionSummary {
    let c = competence(e);
    let newest = all
        .iter()
        .filter(|o| same_series(o, e) && o.status == "published" && o.withdrawn_at.is_none())
        .map(competence)
        .max();
    let f = rules::freshness(c, newest, current, u32::try_from(staleness).unwrap_or(6));
    let published = e.status == "published";
    EditionSummary {
        id: e.id.to_string(),
        catalog_id: e.catalog_id.to_string(),
        version: e.version,
        competence: c.canonical(),
        competence_text: c.to_string(),
        locality_text: locality(e),
        regime_label: regime(e).label().into(),
        revision: e.revision,
        label: edition_label(e),
        status: e.status.clone(),
        status_label: match (published, e.withdrawn_at.is_some()) {
            (true, true) => "Retirada de novas escolhas",
            (true, false) => "Disponível",
            _ => "Em preparação",
        }
        .into(),
        withdrawn: e.withdrawn_at.is_some(),
        withdrawn_reason: e.withdrawn_reason.clone(),
        outdated: published && f.outdated(),
        freshness_text: if published {
            rules::freshness_text(c, f)
        } else {
            format!("Edição de {c} em preparação: nenhum preço é consultável ainda.")
        },
        item_count: e.item_count,
    }
}

fn stored_item(i: &StoredItem) -> Option<EditionItem> {
    Some(EditionItem {
        code: i.code.clone(),
        description: i.description.clone(),
        category: CatalogCategory::parse(&i.category)?,
        unit: i.unit.parse().ok()?,
        price: match &i.unit_price {
            Some(p) => Some(p.parse().ok()?),
            None => None,
        },
    })
}

fn conversions_map(list: &[StoredConversion]) -> BTreeMap<String, Vec<UnitConversion>> {
    let mut map: BTreeMap<String, Vec<UnitConversion>> = BTreeMap::new();
    for c in list {
        if let (Ok(from), Ok(to), Ok(factor)) = (
            c.from_unit.parse::<MeasureUnit>(),
            c.to_unit.parse::<MeasureUnit>(),
            c.factor.parse::<Factor>(),
        ) && let Ok(conversion) = UnitConversion::new(from, to, factor)
        {
            map.entry(c.code.clone()).or_default().push(conversion);
        }
    }
    map
}

fn factor_text(value: &str) -> String {
    let trimmed = value.trim_end_matches('0').trim_end_matches('.').to_owned();
    format_decimal_pt_br(&trimmed)
}

fn conversion_view(c: &StoredConversion, people: bool) -> ConversionView {
    ConversionView {
        code: c.code.clone(),
        text: format!(
            "1 {} = {} {}",
            c.to_unit,
            factor_text(&c.factor),
            c.from_unit
        ),
        justification: c.justification.clone(),
        author: people.then(|| format!("{} em {}", c.author_email, brasilia(c.created_at))),
    }
}

fn money_text(value: ExactDecimal) -> String {
    let text = value.fixed_text(6).unwrap_or_else(|_| value.to_string());
    let (sign, digits) = text
        .strip_prefix('-')
        .map_or(("+", text.as_str()), |d| ("-", d));
    format!("{sign}R$ {}", format_decimal_pt_br(digits))
}

fn diff_rows(diffs: &[ItemDiff]) -> Vec<DiffRow> {
    let unit_price = |i: &EditionItem| {
        format!(
            "{} por {}",
            price_text(i.price.map(|p| p.to_string()).as_deref()),
            i.unit.symbol()
        )
    };
    diffs
        .iter()
        .map(|d| match d {
            ItemDiff::Added(i) => DiffRow {
                code: i.code.clone(),
                kind: "added".into(),
                kind_label: "Incluído".into(),
                description: i.description.clone(),
                before_text: "Não existia".into(),
                after_text: unit_price(i),
                difference_text: String::new(),
                note: String::new(),
            },
            ItemDiff::Removed(i) => DiffRow {
                code: i.code.clone(),
                kind: "removed".into(),
                kind_label: "Excluído".into(),
                description: i.description.clone(),
                before_text: unit_price(i),
                after_text: "Não consta".into(),
                difference_text: String::new(),
                note: String::new(),
            },
            ItemDiff::Changed {
                before,
                after,
                comparable_before,
                change,
                unit_changed,
                convertible,
                description_changed,
            } => {
                let mut notes = Vec::new();
                if *unit_changed {
                    notes.push(if *convertible {
                        format!(
                            "Unidade mudou de {} para {}; o preço anterior foi convertido pela conversão registrada ({} por {}, arredondado a 6 casas).",
                            before.unit.symbol(),
                            after.unit.symbol(),
                            price_text(comparable_before.map(|p| p.to_string()).as_deref()),
                            after.unit.symbol()
                        )
                    } else {
                        format!(
                            "Unidade mudou de {} para {} sem conversão registrada: os preços não são comparados.",
                            before.unit.symbol(),
                            after.unit.symbol()
                        )
                    });
                }
                if *description_changed {
                    notes.push(format!("Descrição anterior: {}", before.description));
                }
                if before.category != after.category {
                    notes.push(format!(
                        "Categoria mudou de {} para {}.",
                        before.category.label(),
                        after.category.label()
                    ));
                }
                DiffRow {
                    code: after.code.clone(),
                    kind: "changed".into(),
                    kind_label: "Alterado".into(),
                    description: after.description.clone(),
                    before_text: unit_price(before),
                    after_text: unit_price(after),
                    difference_text: change
                        .map(|c| {
                            let percent = c
                                .percent
                                .map(|p| {
                                    let t = p.fixed_text(6).unwrap_or_default();
                                    let (s, d) = t.strip_prefix('-').map_or(("+", t.as_str()), |d| ("-", d));
                                    format!(" ({s}{}%)", format_decimal_pt_br(d))
                                })
                                .unwrap_or_default();
                            format!("{}{percent}", money_text(c.difference))
                        })
                        .unwrap_or_default(),
                    note: notes.join(" "),
                }
            }
        })
        .collect()
}

fn comparison(
    from: EditionSummary,
    to: EditionSummary,
    a: &[StoredItem],
    b: &[StoredItem],
    conversions: &BTreeMap<String, Vec<UnitConversion>>,
    page: u32,
    limit: usize,
) -> ComparisonView {
    let a: Vec<EditionItem> = a.iter().filter_map(stored_item).collect();
    let b: Vec<EditionItem> = b.iter().filter_map(stored_item).collect();
    let (diffs, same) = rules::compare_editions(&a, &b, conversions);
    let count = |k: &str| {
        u32::try_from(
            diffs
                .iter()
                .filter(|d| match d {
                    ItemDiff::Added(_) => k == "added",
                    ItemDiff::Removed(_) => k == "removed",
                    ItemDiff::Changed { .. } => k == "changed",
                })
                .count(),
        )
        .unwrap_or(u32::MAX)
    };
    let total = diffs.len();
    let pages = u32::try_from(total.div_ceil(limit).max(1)).unwrap_or(u32::MAX);
    let page = page.min(pages.saturating_sub(1));
    let start = (page as usize) * limit;
    let shown: Vec<ItemDiff> = diffs.iter().skip(start).take(limit).cloned().collect();
    ComparisonView {
        from,
        to,
        added: count("added"),
        removed: count("removed"),
        changed: count("changed"),
        same: u32::try_from(same).unwrap_or(u32::MAX),
        rows: diff_rows(&shown),
        total: u32::try_from(total).unwrap_or(u32::MAX),
        page,
        pages,
    }
}

/// Tudo o que a tela precisa de uma vez: catálogos, edições e conversões visíveis.
struct Loaded {
    today: CivilDate,
    current: Competence,
    catalogs: Vec<StoredCatalog>,
    editions: Vec<StoredEdition>,
}

impl Loaded {
    async fn load(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Self, AuthError> {
        let today = date(&tx.catalog_today().await?).ok_or_else(AuthError::unavailable)?;
        let current = Competence::of(today).map_err(|_| AuthError::unavailable())?;
        Ok(Self {
            today,
            current,
            catalogs: tx.catalogs(tenant).await?,
            editions: tx.catalog_editions(tenant).await?,
        })
    }
    fn catalog(&self, id: Uuid) -> Option<&StoredCatalog> {
        self.catalogs.iter().find(|c| c.id == id)
    }
    fn edition(&self, id: Uuid) -> Option<&StoredEdition> {
        self.editions.iter().find(|e| e.id == id)
    }
    fn staleness(&self, catalog: Uuid) -> i16 {
        self.catalog(catalog).map_or(6, |c| c.staleness_months)
    }
    fn summary(&self, e: &StoredEdition) -> EditionSummary {
        edition_summary(
            e,
            &self.editions,
            self.current,
            self.staleness(e.catalog_id),
        )
    }
    fn catalog_input(c: &StoredCatalog) -> CatalogInput {
        CatalogInput {
            name: c.name.clone(),
            source_name: c.source_name.clone(),
            license_kind: LicenseKind::parse(&c.license_kind),
            license_holder: c.license_holder.clone().unwrap_or_default(),
            license_reference: c.license_reference.clone().unwrap_or_default(),
            license_url: c.license_url.clone().unwrap_or_default(),
            license_accessed_on: c.license_accessed_on.clone().unwrap_or_default(),
            license_valid_until: c.license_valid_until.clone().unwrap_or_default(),
            staleness_months: c.staleness_months.to_string(),
        }
    }
}

async fn import_view(
    tx: &mut AuthTransaction,
    reach: &Reach,
    loaded: &Loaded,
    edition: &StoredEdition,
    i: &StoredImport,
    actor: &Actor,
    detail: bool,
) -> Result<ImportView, AuthError> {
    let status = ImportStatus::parse(&i.status).unwrap_or(ImportStatus::Failed);
    let (problems, hidden, counts, preview) = if detail {
        let rows = tx
            .catalog_import_problems(reach.tenant, i.id, PROBLEMS_SHOWN)
            .await?;
        let hidden = i64::from(i.error_count.unwrap_or(0)) - rows.len() as i64;
        let problems = rows
            .into_iter()
            .map(|r| ProblemRow {
                line: r.line_number,
                raw: r.raw,
                conversion: match (&r.code, &r.previous_unit, &r.unit) {
                    (Some(code), Some(from), Some(to)) => {
                        match (from.parse::<MeasureUnit>(), to.parse::<MeasureUnit>()) {
                            (Ok(from_unit), Ok(to_unit)) => Some(ConversionNeed {
                                code: code.clone(),
                                from_unit,
                                to_unit,
                            }),
                            _ => None,
                        }
                    }
                    _ => None,
                },
                problems: r.problems,
            })
            .collect();
        let counts = tx
            .catalog_import_counts(reach.tenant, i.id)
            .await?
            .into_iter()
            .map(|(k, n)| CategoryCount {
                label: CatalogCategory::parse(&k)
                    .map_or("Outra", CatalogCategory::label)
                    .into(),
                count: n,
            })
            .collect();
        // Prévia contra a edição disponibilizada mais recente da mesma série.
        let previous = loaded
            .editions
            .iter()
            .filter(|o| o.id != edition.id && same_series(o, edition) && o.status == "published")
            .max_by_key(|o| (competence(o), o.revision));
        let preview = match (previous, status) {
            // Só para importação pronta: na que tem problema, as linhas recusadas
            // apareceriam como excluídas e a prévia enganaria.
            (Some(p), ImportStatus::Ready) => {
                let a = tx.catalog_edition_items(reach.tenant, p.id).await?;
                let b = tx.catalog_import_items(reach.tenant, i.id).await?;
                let conversions =
                    conversions_map(&tx.catalog_conversions(reach.tenant, i.catalog_id).await?);
                Some(comparison(
                    loaded.summary(p),
                    loaded.summary(edition),
                    &a,
                    &b,
                    &conversions,
                    0,
                    50,
                ))
            }
            _ => None,
        };
        (problems, hidden.max(0), counts, preview)
    } else {
        (vec![], 0, vec![], None)
    };
    let mut block = None;
    let mut conflicted = false;
    let ready = status == ImportStatus::Ready && edition.status == "draft";
    if ready {
        let catalog = loaded.catalog(edition.catalog_id);
        let conflicts = unit_conflicts(tx, reach.tenant, i).await?;
        conflicted = !conflicts.is_empty();
        block = if !reach.can.review {
            Some("A disponibilização é feita por quem tem a permissão Revisar e disponibilizar edições.".to_owned())
        } else if let Some(reason) = match catalog {
            Some(_) => segregation_reason(tx, reach.tenant, actor.id, edition, i).await?,
            None => None,
        } {
            Some(reason.to_owned())
        } else if conflicted {
            Some(conflict_text(&conflicts))
        } else {
            catalog.and_then(|c| license_warning(c, loaded.today))
        };
    }
    Ok(ImportView {
        id: i.id.to_string(),
        version: i.version,
        status: i.status.clone(),
        status_label: status.label().into(),
        file_name: i.file_name.clone(),
        file_text: format!("{} · {}", i.file_name, size_text(i.file_size)),
        convention_label: NumericConvention::parse(&i.numeric_convention)
            .map_or("", NumericConvention::label)
            .into(),
        row_count: i.row_count,
        error_count: i.error_count,
        counts,
        content_hash: i.content_hash.as_deref().map(hex).unwrap_or_default(),
        file_sha256: hex(&i.file_sha256),
        author: reach
            .sees_people()
            .then(|| format!("{} em {}", i.author_email, brasilia(i.created_at))),
        created_text: brasilia(i.created_at),
        failure_text: i.failure.as_deref().map(|f| FileFailure::text(f).into()),
        discarded_reason: i.discarded_reason.clone(),
        problems,
        problems_hidden: hidden,
        preview,
        can_discard: status.can_become(ImportStatus::Discarded)
            && (reach.can.manage || reach.can.review),
        // Pronta que ficou em conflito com edição disponibilizada depois (revisão 016, I4)
        // também é conferida de novo.
        can_revalidate: (status == ImportStatus::Invalid
            || (conflicted && status == ImportStatus::Ready))
            && reach.can.manage,
        can_publish: ready && block.is_none(),
        publish_block: block,
    })
}

/// Autores das conversões que ligam unidades desta importação às já disponibilizadas.
async fn used_conversion_authors(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    i: &StoredImport,
) -> Result<Vec<Uuid>, AuthError> {
    let published = tx.catalog_published_units(tenant, i.catalog_id).await?;
    let conversions = tx.catalog_conversions(tenant, i.catalog_id).await?;
    if published.is_empty() || conversions.is_empty() {
        return Ok(vec![]);
    }
    let items = tx.catalog_import_items(tenant, i.id).await?;
    let mut authors = Vec::new();
    for item in &items {
        for (code, _, unit) in published
            .iter()
            .filter(|(c, _, u)| *c == item.code && *u != item.unit)
        {
            for c in conversions.iter().filter(|c| {
                c.code == *code
                    && ((c.from_unit == *unit && c.to_unit == item.unit)
                        || (c.to_unit == *unit && c.from_unit == item.unit))
            }) {
                authors.push(c.created_by);
            }
        }
    }
    authors.sort();
    authors.dedup();
    Ok(authors)
}

/// Por que esta pessoa não disponibiliza a edição (revisão 016, B1 e M8): preparou a
/// edição, enviou o arquivo (também numa importação anterior com o mesmo arquivo, como a
/// de "conferir de novo"), registrou conversão usada ou alterou o catálogo depois de criada
/// a edição. O gatilho da 0029 confere o mesmo.
async fn segregation_reason(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    edition: &StoredEdition,
    i: &StoredImport,
) -> Result<Option<&'static str>, AuthError> {
    let mut authors = used_conversion_authors(tx, tenant, i).await?;
    authors.push(i.file_uploaded_by);
    authors.extend(
        tx.catalog_file_uploaders(tenant, edition.id, &i.file_sha256)
            .await?,
    );
    if !rules::independent_reviewer(actor, edition.created_by, i.created_by, &authors) {
        return Ok(Some(
            "Outra pessoa com a permissão de revisão precisa conferir e disponibilizar esta edição: você preparou a edição, enviou o arquivo ou registrou conversão usada por ele.",
        ));
    }
    // Revisão 018 (016, M3): qualquer alteração da pessoa depois da criação da edição,
    // mesmo que outra pessoa tenha alterado o catálogo depois.
    if tx
        .catalog_changers_since(tenant, edition.catalog_id, edition.created_at)
        .await?
        .contains(&actor)
    {
        return Ok(Some(
            "Outra pessoa com a permissão de revisão precisa disponibilizar esta edição: você alterou o catálogo (origem, licença ou prazo) depois que a edição foi criada.",
        ));
    }
    Ok(None)
}

/// Códigos da importação que mudam de categoria, ou de unidade sem conversão registrada,
/// em relação ao que já está disponibilizado no catálogo (revisão 016, I4).
async fn unit_conflicts(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    i: &StoredImport,
) -> Result<Vec<String>, AuthError> {
    let published = tx.catalog_published_units(tenant, i.catalog_id).await?;
    if published.is_empty() {
        return Ok(vec![]);
    }
    let conversions = conversions_map(&tx.catalog_conversions(tenant, i.catalog_id).await?);
    let items = tx.catalog_import_items(tenant, i.id).await?;
    let mut codes = Vec::new();
    for item in &items {
        let unit = item.unit.parse::<MeasureUnit>().ok();
        let clash = published
            .iter()
            .filter(|(code, _, _)| *code == item.code)
            .any(|(code, category, before)| {
                *category != item.category
                    || (*before != item.unit
                        && !match (before.parse::<MeasureUnit>().ok(), unit) {
                            (Some(b), Some(u)) => conversions
                                .get(code)
                                .is_some_and(|list| list.iter().any(|c| c.links(b, u))),
                            _ => false,
                        })
            });
        if clash {
            codes.push(item.code.clone());
        }
    }
    Ok(codes)
}

fn conflict_text(codes: &[String]) -> String {
    let shown: Vec<&str> = codes.iter().take(5).map(String::as_str).collect();
    let more = codes.len().saturating_sub(shown.len());
    format!(
        "Depois desta conferência, outra edição foi disponibilizada com {} em outra categoria ou unidade{}. Registre a conversão entre as unidades e use Conferir o mesmo arquivo de novo; se a categoria mudou, descarte esta importação e envie o arquivo corrigido.",
        shown.join(", "),
        if more > 0 {
            format!(" (e mais {more} códigos)")
        } else {
            String::new()
        }
    )
}

async fn catalogs_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &CatalogQuery,
) -> Result<CatalogsState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = CatalogsState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        permissions: CatalogPermissions {
            mfa: actor.mfa,
            ..CatalogPermissions::default()
        },
        current_month: String::new(),
        catalogs: vec![],
        catalog: None,
        edition: None,
        comparison: None,
        history: None,
        people: vec![],
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(state);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(CatalogOrganization {
        id: org.tenant_id.to_string(),
        name: org.name.clone(),
    });
    let reach = reach(tx, actor, tenant, &own).await?;
    state.permissions = CatalogPermissions {
        view: reach.can.view,
        manage: reach.can.manage,
        review: reach.can.review,
        administer: reach.administer,
        mfa: actor.mfa,
    };
    if reach.administer {
        state.people = people(tx, tenant).await?;
    }
    if !reach.can.view {
        if query.catalog.is_some() || query.edition.is_some() || query.compare_from.is_some() {
            return Err(unavailable_catalog());
        }
        return Ok(state);
    }
    let loaded = Loaded::load(tx, tenant).await?;
    state.current_month = loaded.current.to_string();
    state.catalogs = loaded
        .catalogs
        .iter()
        .map(|c| {
            let editions: Vec<&StoredEdition> = loaded
                .editions
                .iter()
                .filter(|e| e.catalog_id == c.id)
                .collect();
            let latest = editions
                .iter()
                .filter(|e| e.status == "published" && e.withdrawn_at.is_none())
                .max_by_key(|e| (competence(e), e.revision));
            CatalogSummary {
                id: c.id.to_string(),
                name: c.name.clone(),
                source_name: c.source_name.clone(),
                license_text: license_text(c),
                license_warning: license_warning(c, loaded.today),
                edition_count: u32::try_from(editions.len()).unwrap_or(u32::MAX),
                published_count: u32::try_from(
                    editions.iter().filter(|e| e.status == "published").count(),
                )
                .unwrap_or(u32::MAX),
                latest_text: latest.map_or_else(
                    || "Nenhuma edição disponível".into(),
                    |e| format!("Mais recente disponível: {}", edition_label(e)),
                ),
            }
        })
        .collect();
    // Edição pedida diretamente define o catálogo aberto.
    let edition_id = query.edition.as_deref().map(id).transpose()?;
    let edition = match edition_id {
        Some(e) => Some(loaded.edition(e).ok_or_else(unavailable_catalog)?.clone()),
        None => None,
    };
    let catalog_id = match (&edition, query.catalog.as_deref()) {
        (Some(e), _) => Some(e.catalog_id),
        (None, Some(c)) => Some(id(c)?),
        _ => None,
    };
    if let Some(cid) = catalog_id {
        let c = loaded.catalog(cid).ok_or_else(unavailable_catalog)?;
        let conversions = tx.catalog_conversions(tenant, cid).await?;
        state.catalog = Some(CatalogDetail {
            id: c.id.to_string(),
            version: c.version,
            name: c.name.clone(),
            source_name: c.source_name.clone(),
            license_text: license_text(c),
            license_warning: license_warning(c, loaded.today),
            staleness_months: c.staleness_months,
            input: Loaded::catalog_input(c),
            editions: loaded
                .editions
                .iter()
                .filter(|e| e.catalog_id == cid)
                .map(|e| loaded.summary(e))
                .collect(),
            conversions: conversions
                .iter()
                .map(|v| conversion_view(v, reach.sees_people()))
                .collect(),
        });
        if let Some(code) = &query.code {
            let code = rules::item_code(code).map_err(rule)?;
            let points = tx.catalog_code_history(tenant, cid, &code).await?;
            state.history = Some(CodeHistoryView {
                catalog_id: cid.to_string(),
                code: code.clone(),
                points: points
                    .into_iter()
                    .map(|p| {
                        let c = Competence::from_str(&p.competence)
                            .unwrap_or_else(|_| Competence::new(1990, 1).expect("fixo"));
                        HistoryPointView {
                            edition_id: p.edition_id.to_string(),
                            label: format!(
                                "Ref. {c} · {} · {} · {} · Revisão {}",
                                p.locality_label,
                                p.uf,
                                PayrollRegime::parse(&p.regime).map_or("", PayrollRegime::label),
                                p.revision
                            ),
                            description: p.description,
                            unit: p.unit,
                            price_text: price_text(p.unit_price.as_deref()),
                            withdrawn: p.withdrawn,
                        }
                    })
                    .collect(),
                conversions: conversions
                    .iter()
                    .filter(|v| v.code == code)
                    .map(|v| conversion_view(v, reach.sees_people()))
                    .collect(),
            });
        }
    }
    if let Some(e) = &edition {
        let c = loaded
            .catalog(e.catalog_id)
            .ok_or_else(unavailable_catalog)?;
        let summary = loaded.summary(e);
        let category = query.category.clone();
        let (items, total) = if e.status == "published" {
            tx.catalog_items(
                tenant,
                e.id,
                query.text.trim(),
                category.as_deref(),
                i64::from(query.page) * ITEMS_PAGE,
                ITEMS_PAGE,
            )
            .await?
        } else {
            (vec![], 0)
        };
        // Arquivos em preparação e seus problemas são vistos só por quem prepara ou revisa.
        let imports = if reach.can.manage || reach.can.review {
            tx.catalog_imports_of(tenant, e.id).await?
        } else {
            vec![]
        };
        let mut current = None;
        let mut past = Vec::new();
        for i in &imports {
            let status = ImportStatus::parse(&i.status).unwrap_or(ImportStatus::Failed);
            let open = current.is_none()
                && (status.active()
                    || (status == ImportStatus::Published)
                    || status == ImportStatus::Failed && past.is_empty());
            if open {
                current = Some(import_view(tx, &reach, &loaded, e, i, actor, true).await?);
            } else {
                past.push(import_view(tx, &reach, &loaded, e, i, actor, false).await?);
            }
        }
        let pages = u32::try_from(((total + ITEMS_PAGE - 1) / ITEMS_PAGE).max(1)).unwrap_or(1);
        state.edition = Some(EditionDetail {
            origin_text: format!(
                "Origem: {} · Competência {} · {} · {} · Revisão {}",
                // Edição disponibilizada mostra a origem guardada ao disponibilizar (I2).
                e.published_source_name.as_deref().unwrap_or(&c.source_name),
                summary.competence_text,
                summary.locality_text,
                summary.regime_label,
                e.revision
            ),
            catalog_name: c.name.clone(),
            license_warning: license_warning(c, loaded.today),
            published_license: published_license(e),
            published_text: e.published_at.map(|at| {
                if reach.sees_people() {
                    format!(
                        "Disponibilizada em {} por {}.",
                        brasilia(at),
                        e.publisher_email.clone().unwrap_or_default()
                    )
                } else {
                    format!("Disponibilizada em {}.", brasilia(at))
                }
            }),
            items: items
                .iter()
                .map(|i| ItemView {
                    code: i.code.clone(),
                    description: i.description.clone(),
                    category_label: CatalogCategory::parse(&i.category)
                        .map_or("", CatalogCategory::label)
                        .into(),
                    unit: i.unit.clone(),
                    price: i.unit_price.clone().unwrap_or_default(),
                    price_text: price_text(i.unit_price.as_deref()),
                })
                .collect(),
            total,
            page: query.page.min(pages - 1),
            pages,
            text: query.text.clone(),
            category: category.unwrap_or_default(),
            can_import: reach.can.manage
                && e.status == "draft"
                && !imports
                    .iter()
                    .any(|i| ImportStatus::parse(&i.status).is_some_and(ImportStatus::active)),
            can_withdraw: reach.can.review && e.status == "published" && e.withdrawn_at.is_none(),
            import: current,
            past_imports: past,
            summary,
        });
    }
    if let (Some(from), Some(to)) = (&query.compare_from, &query.compare_to) {
        let (from, to) = (id(from)?, id(to)?);
        let a = loaded.edition(from).ok_or_else(unavailable_catalog)?;
        let b = loaded.edition(to).ok_or_else(unavailable_catalog)?;
        if a.catalog_id != b.catalog_id
            || a.status != "published"
            || b.status != "published"
            || from == to
        {
            return Err(invalid(
                "Escolha duas edições disponíveis e diferentes do mesmo catálogo para comparar.",
            ));
        }
        let items_a = tx.catalog_edition_items(tenant, from).await?;
        let items_b = tx.catalog_edition_items(tenant, to).await?;
        let conversions = conversions_map(&tx.catalog_conversions(tenant, a.catalog_id).await?);
        state.comparison = Some(comparison(
            loaded.summary(a),
            loaded.summary(b),
            &items_a,
            &items_b,
            &conversions,
            query.page,
            DIFF_PAGE,
        ));
    }
    Ok(state)
}

/// Pessoas da empresa e as permissões de catálogo de cada uma (para o administrador).
async fn people(tx: &mut AuthTransaction, tenant: Uuid) -> Result<Vec<CatalogPerson>, AuthError> {
    let grants = tx.party_capability_list(tenant).await?;
    Ok(tx
        .org_members(tenant, "", 500, 0)
        .await?
        .into_iter()
        .filter(|m| m.effective)
        .map(|m| CatalogPerson {
            user_id: m.user_id.to_string(),
            grants: CatalogCapability::ALL
                .into_iter()
                .map(|c| CapabilityGrant {
                    capability: c,
                    label: c.label().into(),
                    granted: grants.iter().any(|g| {
                        g.user_id == m.user_id && g.capability == c.as_str() && g.effective
                    }),
                })
                .collect(),
            email: m.email,
        })
        .collect())
}

fn act(command: &CatalogCommand) -> &'static str {
    match command {
        CatalogCommand::SetCapability { .. } => "catalogs.capability",
        CatalogCommand::CreateCatalog { .. } => "catalogs.create",
        CatalogCommand::UpdateCatalog { .. } => "catalogs.update",
        CatalogCommand::CreateEdition { .. } => "catalogs.edition",
        CatalogCommand::SubmitImport { .. } => "catalogs.import",
        CatalogCommand::RevalidateImport { .. } => "catalogs.revalidate",
        CatalogCommand::DiscardImport { .. } => "catalogs.discard",
        CatalogCommand::RegisterConversion { .. } => "catalogs.conversion",
        CatalogCommand::PublishEdition { .. } => "catalogs.publish",
        CatalogCommand::WithdrawEdition { .. } => "catalogs.withdraw",
    }
}

/// O direito exigido é conferido antes da repetição: quem perdeu a permissão não repete.
fn required(command: &CatalogCommand, reach: &Reach) -> Result<(), AuthError> {
    match command {
        CatalogCommand::SetCapability { .. } => {
            if reach.administer {
                Ok(())
            } else {
                Err(administer_denied())
            }
        }
        CatalogCommand::PublishEdition { .. } | CatalogCommand::WithdrawEdition { .. } => {
            if reach.can.review {
                Ok(())
            } else {
                Err(review_denied())
            }
        }
        CatalogCommand::DiscardImport { .. } => {
            if reach.can.manage || reach.can.review {
                Ok(())
            } else {
                Err(manage_denied())
            }
        }
        _ => {
            if reach.can.manage {
                Ok(())
            } else {
                Err(manage_denied())
            }
        }
    }
}

fn catalog_fields(i: &CatalogInput, today: CivilDate) -> Result<CatalogFields, AuthError> {
    let name = rules::line(&i.name, 2, 160, CatalogError::Name).map_err(rule)?;
    let source_name = rules::line(&i.source_name, 2, 160, CatalogError::Source).map_err(rule)?;
    let kind = i
        .license_kind
        .ok_or_else(|| input("Escolha o tipo de licença de uso da base."))?;
    let holder = optional_line(
        &i.license_holder,
        2,
        160,
        "Confira o titular da licença: 2 a 160 caracteres.",
    )?;
    let reference = optional_line(
        &i.license_reference,
        2,
        300,
        "Confira a referência da autorização: 2 a 300 caracteres.",
    )?;
    let url = if i.license_url.trim().is_empty() {
        None
    } else {
        Some(i.license_url.trim().to_owned())
    };
    let accessed_on = optional_date(
        &i.license_accessed_on,
        "Confira a data de consulta da fonte.",
    )?;
    let valid_until = optional_date(&i.license_valid_until, "Confira a data final da licença.")?;
    let terms = LicenseTerms {
        kind,
        holder: holder.clone(),
        reference: reference.clone(),
        url: url.clone(),
        accessed_on: accessed_on.as_deref().and_then(date),
        valid_until: valid_until.as_deref().and_then(date),
    };
    terms.validate(today).map_err(rule)?;
    let staleness: i16 = if i.staleness_months.trim().is_empty() {
        6
    } else {
        i.staleness_months
            .trim()
            .parse()
            .ok()
            .filter(|v| (1..=60).contains(v))
            .ok_or_else(|| rule(CatalogError::Staleness))?
    };
    Ok(CatalogFields {
        name,
        source_name,
        license_kind: kind.as_str().into(),
        license_holder: holder,
        license_reference: reference,
        license_url: url,
        license_accessed_on: accessed_on,
        license_valid_until: valid_until,
        staleness_months: staleness,
    })
}

/// Fator em texto brasileiro (vírgula decimal) ou canônico sem milhar; ponto sozinho com
/// mais de três casas ou ambíguo é recusado.
fn parse_factor(text: &str) -> Result<Factor, AuthError> {
    let t = text.trim();
    if t.contains('.') && !t.contains(',') {
        return Err(input(
            "Escreva o fator com vírgula decimal, como 1000 ou 0,001. O ponto sozinho é ambíguo.",
        ));
    }
    // A parte inteira passa pela mesma leitura brasileira dos preços, que confere os
    // grupos de milhar (revisão 016, I3); a fração aceita até 10 casas.
    let (integer, fraction) = t.split_once(',').unwrap_or((t, ""));
    if fraction.contains([',', '.'])
        || (t.contains(',') && fraction.is_empty())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 10
    {
        return Err(rule(CatalogError::ConversionFactor));
    }
    let whole = parse_decimal_pt_br(&format!("{integer},0"), DecimalKind::Quantity)
        .map_err(|_| rule(CatalogError::ConversionFactor))?
        .canonical;
    let whole = whole.split('.').next().unwrap_or_default().to_owned();
    let canonical = if fraction.is_empty() {
        whole
    } else {
        format!("{whole}.{fraction}")
    };
    let factor = Factor::from_str(&canonical).map_err(|_| rule(CatalogError::ConversionFactor))?;
    if factor.value().is_zero() {
        return Err(rule(CatalogError::ConversionFactor));
    }
    Ok(factor)
}

fn file_name(value: &str) -> Result<String, AuthError> {
    let base = value.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    let n = base.chars().count();
    if n == 0 || n > 200 || base.chars().any(char::is_control) {
        return Err(input("Confira o nome do arquivo: até 200 caracteres."));
    }
    Ok(base.to_owned())
}

impl AuthService {
    pub async fn catalogs_context(
        &self,
        token: &str,
        query: &CatalogQuery,
    ) -> Result<CatalogsResponse, AuthError> {
        self.limit("catalogs-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = catalogs_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(CatalogsResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn catalogs_execute(
        &self,
        token: &str,
        command: CatalogCommand,
        operation_key: Option<Uuid>,
        query: &CatalogQuery,
    ) -> Result<CatalogsResponse, AuthError> {
        self.limit("catalogs-command", token, 60, 60).await?;
        check_query(query)?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
            return Err(context_changed());
        }
        let own = if matches!(command, CatalogCommand::SetCapability { .. }) {
            // Concessões se ordenam com as mudanças de vínculo (trava da empresa).
            authorize(&mut tx, &actor, tenant).await?.1
        } else {
            membership_before_lock(&mut tx, &actor, tenant).await?;
            if !tx.org_lock_shared(tenant).await? {
                return Err(denied());
            }
            tx.org_member(tenant, actor.id)
                .await?
                .filter(|m| m.effective)
                .ok_or_else(denied)?
        };
        // As permissões são lidas com trava compartilhada: uma retirada concorrente
        // espera este ato ou prevalece sobre ele.
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        required(&command, &reach)?;
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            let state = catalogs_state(&mut tx, &actor, query).await?;
            tx.commit().await?;
            return Ok(CatalogsResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject: result.subject.clone(),
            });
        }
        let (message, subject) = self
            .catalogs_apply(&mut tx, &actor, &reach, &command)
            .await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: None,
        };
        protection::finish_operation(
            &mut tx,
            tenant,
            &operation,
            &result,
            None,
            Some("catalog"),
            subject,
        )
        .await?;
        let state = catalogs_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(CatalogsResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }

    async fn catalogs_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        reach: &Reach,
        command: &CatalogCommand,
    ) -> Result<(String, Option<Uuid>), AuthError> {
        let tenant = reach.tenant;
        let today = date(&tx.catalog_today().await?).ok_or_else(AuthError::unavailable)?;
        let audit = |action: &'static str, entity: &'static str, subject: Uuid| {
            AuditDraft::new(action, entity, Some(subject)).after("regras", rules::RULESET)
        };
        match command {
            CatalogCommand::SetCapability {
                user_id,
                capability,
                granted,
                reason: why,
                ..
            } => {
                let why = rules::line(why, 3, 500, CatalogError::Reason)
                    .map_err(|_| input("Informe o motivo com 3 a 500 caracteres."))?;
                let user = id(user_id)?;
                let member = tx
                    .org_member(tenant, user)
                    .await?
                    .filter(|m| m.effective)
                    .ok_or_else(denied)?;
                if *granted && tx.quotation_responder_live(tenant, user).await? {
                    return Err(input(
                        "Esta pessoa responde por um fornecedor numa cotação em preparação ou aberta para propostas e não recebe permissão de cadastros agora. A restrição termina quando o recebimento de propostas é encerrado, quando a cotação é cancelada ou quando o convite dela é retirado ou declinado; se a cotação ainda está em preparação, retire o convite ou cancele a cotação.",
                    ));
                }
                let version = if *granted {
                    Some(
                        tx.party_capability_grant(
                            tenant,
                            user,
                            capability.as_str(),
                            &why,
                            actor.id,
                        )
                        .await?,
                    )
                } else {
                    tx.party_capability_revoke(tenant, user, capability.as_str(), &why, actor.id)
                        .await?
                };
                let Some(version) = version else {
                    return Err(input("Esta pessoa não tem essa permissão vigente."));
                };
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new(
                        if *granted {
                            "catalog_capability_granted"
                        } else {
                            "catalog_capability_revoked"
                        },
                        "catalog_capability",
                        Some(user),
                    )
                    .versions((version > 1).then_some(version - 1), version)
                    .reason(&why)
                    .after("pessoa", member.email.as_str())
                    .after("permissao", capability.label()),
                )
                .await?;
                Ok((
                    format!(
                        "Permissão {} {} para {}.",
                        capability.label(),
                        if *granted { "concedida" } else { "retirada" },
                        member.email
                    ),
                    Some(user),
                ))
            }
            CatalogCommand::CreateCatalog { catalog, .. } => {
                let f = catalog_fields(catalog, today)?;
                let new = Uuid::new_v4();
                match tx.catalog_insert(tenant, new, &f, actor.id).await? {
                    Saved::Done => {}
                    Saved::Duplicate => {
                        return Err(conflict(
                            "catalog_duplicate",
                            "Já existe um catálogo com este nome na empresa. Use outro nome ou abra o catálogo existente. Nada foi gravado.",
                        ));
                    }
                    _ => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("catalog_created", "cost_catalog", new)
                        .versions(None, 1)
                        .after("nome", f.name.as_str())
                        .after("origem", f.source_name.as_str())
                        .after("licenca", license_label(&f.license_kind)),
                )
                .await?;
                Ok((
                    format!(
                        "Catálogo {} cadastrado. Crie a primeira edição com competência, local e regime.",
                        f.name
                    ),
                    Some(new),
                ))
            }
            CatalogCommand::UpdateCatalog {
                catalog_id,
                expected_version,
                catalog,
                ..
            } => {
                let cid = id(catalog_id)?;
                let before = tx
                    .catalogs(tenant)
                    .await?
                    .into_iter()
                    .find(|c| c.id == cid)
                    .ok_or_else(unavailable_catalog)?;
                let f = catalog_fields(catalog, today)?;
                match tx
                    .catalog_update(tenant, cid, *expected_version, &f, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(version_conflict()),
                    Saved::Duplicate => {
                        return Err(conflict(
                            "catalog_duplicate",
                            "Já existe um catálogo com este nome na empresa. Nada foi gravado.",
                        ));
                    }
                    Saved::Refused => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    catalog_audit(
                        catalog_audit(
                            audit("catalog_updated", "cost_catalog", cid)
                                .versions(Some(*expected_version), expected_version + 1),
                            &Loaded::catalog_input(&before),
                            true,
                        ),
                        &CatalogInput {
                            name: f.name.clone(),
                            source_name: f.source_name.clone(),
                            license_kind: LicenseKind::parse(&f.license_kind),
                            license_holder: f.license_holder.clone().unwrap_or_default(),
                            license_reference: f.license_reference.clone().unwrap_or_default(),
                            license_url: f.license_url.clone().unwrap_or_default(),
                            license_accessed_on: f.license_accessed_on.clone().unwrap_or_default(),
                            license_valid_until: f.license_valid_until.clone().unwrap_or_default(),
                            staleness_months: f.staleness_months.to_string(),
                        },
                        false,
                    ),
                )
                .await?;
                Ok((
                    "Catálogo atualizado. As edições já disponibilizadas guardam a origem e a licença de quando foram disponibilizadas; o prazo de desatualização vale para todas as edições.".into(),
                    Some(cid),
                ))
            }
            CatalogCommand::CreateEdition { edition: i, .. } => {
                let cid = id(&i.catalog_id)?;
                tx.catalog_lock(tenant, cid)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                let competence = Competence::from_str(i.competence.trim()).map_err(rule)?;
                if competence > Competence::of(today).map_err(|_| AuthError::unavailable())? {
                    return Err(input(
                        "A competência não pode ser posterior ao mês corrente: o preço de referência é de um mês já iniciado.",
                    ));
                }
                let uf = rules::uf(&i.uf).map_err(rule)?;
                let municipality = rules::municipality(uf, &i.municipality_code).map_err(rule)?;
                let municipality_name = match &municipality {
                    Some(code) => {
                        let (name, muf) = tx
                            .catalog_municipality(code)
                            .await?
                            .ok_or_else(|| rule(CatalogError::Municipality))?;
                        if muf != uf {
                            return Err(rule(CatalogError::Municipality));
                        }
                        Some(name)
                    }
                    None => None,
                };
                let label = if i.locality_label.trim().is_empty() {
                    municipality_name
                        .clone()
                        .unwrap_or_else(|| format!("Estado {uf}"))
                } else {
                    rules::line(&i.locality_label, 2, 120, CatalogError::LocalityLabel)
                        .map_err(rule)?
                };
                let regime = i
                    .regime
                    .ok_or_else(|| input("Escolha o regime informado pela fonte."))?;
                let source_published_on = optional_date(
                    &i.source_published_on,
                    "Confira a data de publicação da fonte.",
                )?;
                if source_published_on
                    .as_deref()
                    .and_then(date)
                    .is_some_and(|d| d > today)
                {
                    return Err(input("A data de publicação da fonte não pode ser futura."));
                }
                let f = EditionFields {
                    catalog_id: cid,
                    competence: competence.first_day(),
                    uf: uf.into(),
                    municipality_code: municipality,
                    locality_label: label,
                    regime: regime.as_str().into(),
                    source_published_on,
                };
                let revision = tx.catalog_next_revision(tenant, &f).await?;
                let new = Uuid::new_v4();
                match tx
                    .catalog_edition_insert(tenant, new, &f, revision, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Duplicate | Saved::Stale => {
                        return Err(conflict(
                            "catalog_edition_duplicate",
                            "Outra pessoa criou esta revisão ao mesmo tempo. Atualize a tela e confira a lista de edições. Nada foi gravado.",
                        ));
                    }
                    Saved::Refused => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("catalog_edition_created", "catalog_edition", new)
                        .versions(None, 1)
                        .after("catalogo", cid.to_string())
                        .after("competencia", competence.canonical())
                        .after("uf", uf)
                        .after("local", f.locality_label.as_str())
                        .after("regime", regime.label())
                        .after("revisao", i64::from(revision)),
                )
                .await?;
                Ok((
                    format!(
                        "Edição {competence}, revisão {revision}, criada em preparação. Envie o arquivo de itens; nenhum preço fica consultável antes da revisão."
                    ),
                    Some(new),
                ))
            }
            CatalogCommand::SubmitImport {
                edition_id,
                edition_version,
                file_name: name,
                numeric_convention,
                content_base64,
                ..
            } => {
                let eid = id(edition_id)?;
                let name = file_name(name)?;
                if content_base64.len() > MAX_FILE_BYTES / 3 * 4 + 8 {
                    return Err(input(
                        "O arquivo passa de 4 MiB. Divida a base em edições menores.",
                    ));
                }
                let content = base64::engine::general_purpose::STANDARD
                    .decode(content_base64.as_bytes())
                    .map_err(|_| input("O arquivo não chegou inteiro. Envie de novo."))?;
                if content.is_empty() || content.len() > MAX_FILE_BYTES {
                    return Err(input("Envie um arquivo CSV com até 4 MiB."));
                }
                let e = tx
                    .catalog_edition(tenant, eid, true)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                if e.version != *edition_version {
                    return Err(version_conflict());
                }
                if e.status != "draft" {
                    return Err(state_error(
                        "Esta edição já foi disponibilizada e não muda. Para corrigir, crie uma nova revisão da mesma competência. Nada foi gravado.",
                    ));
                }
                self.import_file(
                    tx,
                    actor,
                    reach,
                    &e,
                    &name,
                    *numeric_convention,
                    &content,
                    None,
                )
                .await
            }
            CatalogCommand::RevalidateImport {
                import_id,
                import_version,
                ..
            } => {
                let iid = id(import_id)?;
                let i = tx
                    .catalog_import(tenant, iid, true)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                let e = tx
                    .catalog_edition(tenant, i.edition_id, true)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                if i.version != *import_version {
                    return Err(version_conflict());
                }
                if !matches!(i.status.as_str(), "invalid" | "ready") || e.status != "draft" {
                    return Err(state_error(
                        "Só uma importação com linhas a corrigir ou pronta, numa edição em preparação, é conferida de novo. Nada foi gravado.",
                    ));
                }
                let content = tx
                    .catalog_import_file(tenant, iid)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                match tx
                    .catalog_import_discard(tenant, iid, i.version, REVALIDATED, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(version_conflict()),
                    _ => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("catalog_import_discarded", "catalog_import", iid)
                        .versions(Some(i.version), i.version + 1)
                        .reason(REVALIDATED),
                )
                .await?;
                let convention = NumericConvention::parse(&i.numeric_convention)
                    .unwrap_or(NumericConvention::PtBr);
                self.import_file(
                    tx,
                    actor,
                    reach,
                    &e,
                    &i.file_name,
                    convention,
                    &content,
                    Some(iid),
                )
                .await
            }
            CatalogCommand::DiscardImport {
                import_id,
                import_version,
                reason: why,
                ..
            } => {
                let why = reason(why)?;
                let iid = id(import_id)?;
                let i = tx
                    .catalog_import(tenant, iid, true)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                if i.version != *import_version {
                    return Err(version_conflict());
                }
                if !ImportStatus::parse(&i.status)
                    .is_some_and(|s| s.can_become(ImportStatus::Discarded))
                {
                    return Err(state_error(
                        "Esta importação já foi disponibilizada ou descartada e não muda. Nada foi gravado.",
                    ));
                }
                match tx
                    .catalog_import_discard(tenant, iid, i.version, &why, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(version_conflict()),
                    _ => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("catalog_import_discarded", "catalog_import", iid)
                        .versions(Some(i.version), i.version + 1)
                        .reason(&why),
                )
                .await?;
                Ok(("Importação descartada. As linhas continuam guardadas como registro e nada foi disponibilizado. Você pode enviar outro arquivo.".into(), Some(iid)))
            }
            CatalogCommand::RegisterConversion {
                catalog_id,
                code,
                from_unit,
                to_unit,
                factor,
                justification,
                ..
            } => {
                let cid = id(catalog_id)?;
                tx.catalog_lock(tenant, cid)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                let code = rules::item_code(code).map_err(rule)?;
                let factor = parse_factor(factor)?;
                let conversion = UnitConversion::new(*from_unit, *to_unit, factor).map_err(rule)?;
                let justification =
                    rules::line(justification, 10, 500, CatalogError::Justification)
                        .map_err(rule)?;
                let new = Uuid::new_v4();
                let factor_text = factor.to_string();
                match tx
                    .catalog_conversion_insert(
                        tenant,
                        new,
                        cid,
                        &code,
                        conversion.from.symbol(),
                        conversion.to.symbol(),
                        &factor_text,
                        &justification,
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    Saved::Duplicate => {
                        return Err(conflict(
                            "catalog_conversion_duplicate",
                            format!(
                                "Já existe conversão entre {} e {} para o código {code}. Conversões registradas não mudam. Nada foi gravado.",
                                conversion.from.symbol(),
                                conversion.to.symbol()
                            ),
                        ));
                    }
                    _ => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit(
                        "catalog_conversion_registered",
                        "catalog_unit_conversion",
                        new,
                    )
                    .versions(None, 1)
                    .after("catalogo", cid.to_string())
                    .after("codigo", code.as_str())
                    .after(
                        "conversao",
                        format!(
                            "1 {} = {} {}",
                            conversion.to.symbol(),
                            factor_text,
                            conversion.from.symbol()
                        ),
                    )
                    .reason(&justification),
                )
                .await?;
                Ok((
                    format!(
                        "Conversão registrada para {code}: 1 {} = {} {}. Confira o arquivo de novo para usá-la.",
                        conversion.to.symbol(),
                        factor_text_pt(&factor_text),
                        conversion.from.symbol()
                    ),
                    Some(new),
                ))
            }
            CatalogCommand::PublishEdition {
                edition_id,
                edition_version,
                import_id,
                import_version,
                reviewed_content_hash,
                ..
            } => {
                let eid = id(edition_id)?;
                let iid = id(import_id)?;
                let e = tx
                    .catalog_edition(tenant, eid, true)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                let i = tx
                    .catalog_import(tenant, iid, true)
                    .await?
                    .filter(|i| i.edition_id == eid)
                    .ok_or_else(unavailable_catalog)?;
                if e.version != *edition_version || i.version != *import_version {
                    return Err(version_conflict());
                }
                if e.status != "draft" {
                    return Err(state_error(
                        "Esta edição já foi disponibilizada. Nada foi gravado.",
                    ));
                }
                if i.status != "ready" {
                    return Err(state_error(
                        "Só uma importação pronta, sem linhas com problema, é disponibilizada. Nenhuma linha foi disponibilizada.",
                    ));
                }
                let hash = i.content_hash.clone().ok_or_else(AuthError::unavailable)?;
                if !crypto::equal(&hex(&hash), reviewed_content_hash.trim()) {
                    return Err(conflict(
                        "catalog_review_mismatch",
                        "A importação mudou depois da sua revisão. Revise o novo resultado antes de disponibilizar. Nada foi gravado.",
                    ));
                }
                let c = tx
                    .catalogs(tenant)
                    .await?
                    .into_iter()
                    .find(|c| c.id == e.catalog_id)
                    .ok_or_else(unavailable_catalog)?;
                if segregation_reason(tx, tenant, actor.id, &e, &i)
                    .await?
                    .is_some()
                {
                    return Err(segregation());
                }
                let conflicts = unit_conflicts(tx, tenant, &i).await?;
                if !conflicts.is_empty() {
                    return Err(conflict(
                        "catalog_unit_conflict",
                        format!("{} Nada foi gravado.", conflict_text(&conflicts)),
                    ));
                }
                if license_of(&c).expired(today) {
                    return Err(conflict(
                        "catalog_license_expired",
                        format!(
                            "A licença de uso desta base venceu em {}. Atualize a licença no catálogo antes de disponibilizar nova edição; as edições existentes continuam consultáveis. Nada foi gravado.",
                            c.license_valid_until
                                .as_deref()
                                .map(show_date)
                                .unwrap_or_default()
                        ),
                    ));
                }
                let count = i.row_count.ok_or_else(AuthError::unavailable)?;
                match tx
                    .catalog_edition_publish(tenant, eid, e.version, iid, count, &hash, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(version_conflict()),
                    _ => return Err(refused()),
                }
                match tx.catalog_import_published(tenant, iid, i.version).await? {
                    Saved::Done => {}
                    _ => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("catalog_edition_published", "catalog_edition", eid)
                        .versions(Some(e.version), e.version + 1)
                        .after("importacao", iid.to_string())
                        .after("itens", i64::from(count))
                        .after("hash_conteudo", hex(&hash))
                        .after("hash_arquivo", hex(&i.file_sha256))
                        .after("competencia", competence(&e).canonical()),
                )
                .await?;
                Ok((
                    format!(
                        "Edição {} disponibilizada com {count} itens. Ela não muda mais; correções exigem nova revisão da mesma competência.",
                        competence(&e)
                    ),
                    Some(eid),
                ))
            }
            CatalogCommand::WithdrawEdition {
                edition_id,
                edition_version,
                reason: why,
                ..
            } => {
                let why = reason(why)?;
                let eid = id(edition_id)?;
                let e = tx
                    .catalog_edition(tenant, eid, true)
                    .await?
                    .ok_or_else(unavailable_catalog)?;
                if e.version != *edition_version {
                    return Err(version_conflict());
                }
                if e.status != "published" || e.withdrawn_at.is_some() {
                    return Err(state_error(
                        "Só uma edição disponível, ainda não retirada, pode ser retirada de novas escolhas. Nada foi gravado.",
                    ));
                }
                match tx
                    .catalog_edition_withdraw(tenant, eid, e.version, &why, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(version_conflict()),
                    _ => return Err(refused()),
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("catalog_edition_withdrawn", "catalog_edition", eid)
                        .versions(Some(e.version), e.version + 1)
                        .reason(&why),
                )
                .await?;
                Ok(("Edição retirada de novas escolhas. Ela continua consultável para histórico, com os mesmos preços.".into(), Some(eid)))
            }
        }
    }

    /// Confere o arquivo inteiro e grava importação e linhas na transação corrente.
    #[allow(clippy::too_many_arguments)]
    async fn import_file(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        reach: &Reach,
        e: &StoredEdition,
        name: &str,
        convention: NumericConvention,
        content: &[u8],
        source: Option<Uuid>,
    ) -> Result<(String, Option<Uuid>), AuthError> {
        let tenant = reach.tenant;
        let mut published: Published = BTreeMap::new();
        for (code, category, unit) in tx.catalog_published_units(tenant, e.catalog_id).await? {
            if let (Some(k), Ok(u)) = (
                CatalogCategory::parse(&category),
                unit.parse::<MeasureUnit>(),
            ) {
                published.entry(code).or_default().push((k, u));
            }
        }
        let conversions = conversions_map(&tx.catalog_conversions(tenant, e.catalog_id).await?);
        let checked = catalog_import::check(content, convention, &published, &conversions);
        let sha: [u8; 32] = Sha256::digest(content).into();
        let new = Uuid::new_v4();
        match tx
            .catalog_import_insert(
                tenant,
                new,
                e.id,
                e.catalog_id,
                convention.as_str(),
                name,
                content,
                &sha,
                actor.id,
                source,
            )
            .await?
        {
            Saved::Done => {}
            Saved::Duplicate => {
                return Err(conflict(
                    "catalog_import_active",
                    "Já há uma importação em andamento nesta edição. Descarte-a antes de enviar outro arquivo. Nada foi gravado.",
                ));
            }
            _ => return Err(refused()),
        }
        let (status, rows, errors, hash, failure) = match &checked {
            Ok(c) => {
                tx.catalog_import_rows_insert(tenant, new, e.catalog_id, &c.rows)
                    .await?;
                (
                    if c.errors == 0 {
                        ImportStatus::Ready
                    } else {
                        ImportStatus::Invalid
                    },
                    c.rows.len(),
                    c.errors,
                    c.hash,
                    None,
                )
            }
            Err(f) => (ImportStatus::Failed, 0, 0, None, Some(*f)),
        };
        let as_i32 = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
        match tx
            .catalog_import_finish(
                tenant,
                new,
                status.as_str(),
                as_i32(rows),
                as_i32(errors),
                hash.as_ref().map(|h| h.as_slice()),
                failure.map(FileFailure::as_str),
            )
            .await?
        {
            Saved::Done => {}
            _ => return Err(refused()),
        }
        let mut draft = AuditDraft::new("catalog_import_checked", "catalog_import", Some(new))
            .versions(None, 2)
            .after("regras", rules::RULESET)
            .after("edicao", e.id.to_string())
            .after("arquivo", name)
            .after("hash_arquivo", hex(&sha))
            .after("tamanho", i64::try_from(content.len()).unwrap_or(i64::MAX))
            .after("convencao", convention.label())
            .after("situacao", status.label())
            .after("linhas", i64::try_from(rows).unwrap_or(i64::MAX))
            .after(
                "linhas_com_problema",
                i64::try_from(errors).unwrap_or(i64::MAX),
            );
        if let Some(h) = &hash {
            draft = draft.after("hash_conteudo", hex(h));
        }
        protection::record(tx, tenant, actor.id, draft).await?;
        let message = match (status, failure) {
            (ImportStatus::Ready, _) => format!(
                "Arquivo conferido: {rows} {} sem problema. A edição continua em preparação; outra pessoa com a permissão de revisão confere e disponibiliza.",
                if rows == 1 { "item" } else { "itens" }
            ),
            (ImportStatus::Invalid, _) => format!(
                "O arquivo tem {rows} {} de itens e {errors} com problema. Corrija o arquivo ou registre as conversões indicadas; nenhuma linha foi disponibilizada.",
                if rows == 1 { "linha" } else { "linhas" }
            ),
            (_, Some(f)) => format!(
                "{} Nenhuma linha foi gravada nem disponibilizada.",
                FileFailure::text(f.as_str())
            ),
            _ => "Arquivo registrado.".into(),
        };
        Ok((message, Some(new)))
    }
}

/// Todos os campos do catálogo na auditoria, antes ou depois (revisão 016, I2).
fn catalog_audit(draft: AuditDraft, c: &CatalogInput, before: bool) -> AuditDraft {
    let fields: [(&'static str, String); 9] = [
        ("nome", c.name.clone()),
        ("origem", c.source_name.clone()),
        (
            "licenca",
            c.license_kind.map_or("", LicenseKind::label).to_owned(),
        ),
        ("titular", c.license_holder.clone()),
        ("referencia", c.license_reference.clone()),
        ("endereco", c.license_url.clone()),
        ("consulta", c.license_accessed_on.clone()),
        ("validade", c.license_valid_until.clone()),
        ("prazo_desatualizacao", c.staleness_months.clone()),
    ];
    fields.into_iter().fold(draft, |d, (k, v)| {
        if before {
            d.before(k, v)
        } else {
            d.after(k, v)
        }
    })
}

fn license_label(kind: &str) -> &'static str {
    LicenseKind::parse(kind).map_or("", LicenseKind::label)
}

fn factor_text_pt(canonical: &str) -> String {
    factor_text(canonical)
}

// UnitPrice é usado nos testes de conversão e na leitura de preços.
#[allow(dead_code)]
fn _price(value: &str) -> Option<UnitPrice> {
    value.parse().ok()
}

#[cfg(test)]
mod review_tests {
    use super::*;

    fn edition(label: &str) -> StoredEdition {
        StoredEdition {
            id: Uuid::new_v4(),
            catalog_id: Uuid::nil(),
            competence: "2026-01-01".into(),
            uf: "SC".into(),
            municipality_code: None,
            municipality_name: None,
            locality_label: label.into(),
            regime: "not_applicable".into(),
            revision: 1,
            source_published_on: None,
            status: "published".into(),
            published_at: None,
            published_import_id: None,
            item_count: Some(1),
            content_hash: None,
            withdrawn_at: None,
            withdrawn_reason: None,
            version: 2,
            created_by: Uuid::nil(),
            author_email: String::new(),
            publisher_email: None,
            created_at: chrono::Utc::now(),
            published_source_name: None,
            published_license_kind: None,
            published_license_holder: None,
            published_license_reference: None,
            published_license_url: None,
            published_license_accessed_on: None,
            published_license_valid_until: None,
        }
    }

    /// I3 da revisão 016: grupos de milhar conferidos; nada vira outra grandeza.
    #[test]
    fn factor_rejects_misgrouped_thousands() {
        for wrong in [
            "1,000.5", "1.2.3,5", "10.00,5", "1.0000,5", "1,2,3", ",5", "1.000", "0", "0,0",
        ] {
            assert!(parse_factor(wrong).is_err(), "{wrong}");
        }
        for (text, value) in [
            ("1.000,5", "1000.5"),
            ("1000", "1000"),
            ("0,0000000001", "0.0000000001"),
            ("12.345.678,25", "12345678.25"),
        ] {
            assert_eq!(
                parse_factor(text).unwrap().value(),
                Factor::from_str(value).unwrap().value(),
                "{text}"
            );
        }
    }

    /// M1 da revisão 016: a série inclui o local, como na decisão C12.
    #[test]
    fn series_includes_the_locality_label() {
        let capital = edition("Capital");
        let inland = edition("Interior");
        assert!(!same_series(&capital, &inland));
        assert!(same_series(&capital, &edition("Capital")));
    }
}
