//! Carteira de empreendimentos, obras e ativos (issue 12; OP02, ORC04).
//!
//! - a obra é a referência de obra da issue 8: uma única chave de autorização;
//! - quem vê: administrador com verificação em duas etapas vê todas as obras; as demais
//!   pessoas, só as obras em que têm o ato Consultar. Lista, busca, filtros, mapa, totais
//!   e acesso direto usam o mesmo conjunto, calculado antes de filtrar e paginar;
//! - quem altera: cadastros base e criação de obra só pelo administrador com verificação
//!   em duas etapas; o cadastro de uma obra existente também por quem tem Editar cadastro
//!   da obra naquela obra (sem herança);
//! - obra inexistente, de outra empresa ou fora do acesso recebe a mesma resposta;
//! - trechos e rateio são revisões permanentes; vínculos são encerrados com motivo.
use super::*;
use canteiro_contracts::parties::Choice;
use canteiro_contracts::portfolio::*;
use canteiro_domain::access::AccessAction;
use canteiro_domain::decimal::ExactDecimal;
use canteiro_domain::portfolio::{
    self as rules, AllocationInput, AssetKind, CoordinateOrigin, DimensionUnit, GeoPoint,
    PortfolioError, SegmentInput, Tenure, WorkNature,
};
use canteiro_persistence::portfolio::{
    AssetFields, EnterpriseFields, LocationFields, Saved, StoredAsset, StoredEnterprise,
    StoredSegment, StoredWork, WorkFields,
};
use std::collections::{BTreeMap, BTreeSet};

/// Obras por página da lista.
pub const PORTFOLIO_PAGE: i64 = 50;
const MAP_WIDTH: i64 = 1000;
const MAP_HEIGHT: i64 = 560;
const MAP_MARGIN: i64 = 40;
/// Limite de referências por empresa da issue 8, que também limita as obras.
const SCOPE_LIMIT: usize = 500;

fn work_unavailable() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "work_unavailable",
        "Esta obra não está disponível para seu acesso. Atualize a carteira; se precisar dela, peça ao administrador o acesso Consultar na obra.",
    )
}
fn record_unavailable() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "record_unavailable",
        "Este cadastro não está disponível nesta empresa. Atualize a carteira e escolha de novo.",
    )
}
fn edit_denied() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "work_edit_denied",
        "Sua conta não pode alterar o cadastro desta obra. Peça ao administrador o ato Editar cadastro da obra nesta obra. Nada foi gravado.",
    )
}
fn admin_only() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "portfolio_admin_only",
        "Somente o administrador da empresa, com a verificação em duas etapas confirmada, cria obras e altera empreendimentos, ativos e centros de custo. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
fn duplicate(message: &'static str) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, "portfolio_duplicate", message)
}
fn duplicate_owned(message: String) -> AuthError {
    AuthError::new(AuthErrorKind::Conflict, "portfolio_duplicate", message)
}
/// Recusa por unicidade na empresa sem dizer onde está o valor (revisão 012, M-1).
fn code_refused() -> AuthError {
    duplicate("Este código não pode ser usado nesta obra. Escolha outro código. Nada foi gravado.")
}
fn external_id_refused() -> AuthError {
    duplicate(
        "Esta identificação externa não pode ser usada nesta obra. Confira o sistema e o código. Nada foi gravado.",
    )
}
fn needs_registration() -> AuthError {
    invalid(
        "Complete primeiro o cadastro da obra, com a natureza, e depois grave trechos, rateio e vínculos.",
    )
}

fn rule(error: PortfolioError) -> AuthError {
    let code = match error {
        PortfolioError::AllocationOpen(_) => "allocation_open",
        PortfolioError::OutsideBrazil => "outside_brazil",
        _ => "invalid_input",
    };
    let text = error.to_string();
    let text = if text.contains("Nada foi gravado") {
        text
    } else {
        format!("{text} Nada foi gravado.")
    };
    AuthError::new(AuthErrorKind::InvalidInput, code, text)
}

fn text(value: &str, max: usize, message: &'static str) -> Result<Option<String>, AuthError> {
    match rules::optional_text(value, max) {
        None => Ok(None),
        Some(Ok(v)) => Ok(Some(v)),
        Some(Err(())) => Err(invalid(message)),
    }
}
fn required(
    value: &str,
    min: usize,
    max: usize,
    message: &'static str,
) -> Result<String, AuthError> {
    let value = value.trim();
    if !(min..=max).contains(&value.chars().count()) || value.chars().any(char::is_control) {
        return Err(invalid(message));
    }
    Ok(value.to_owned())
}
fn reason(value: &str) -> Result<String, AuthError> {
    required(
        value,
        3,
        500,
        "Informe o motivo com 3 a 500 caracteres, sem quebras de linha.",
    )
}
fn optional_id(value: &str) -> Result<Option<Uuid>, AuthError> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        id(value.trim()).map(Some)
    }
}

/// Endereço e coordenadas validados no domínio; o município é conferido na tabela.
fn location(input: &LocationInput) -> Result<LocationFields, AuthError> {
    let municipality = if input.municipality.trim().is_empty() {
        None
    } else {
        Some(rules::municipality_code(&input.municipality).map_err(rule)?)
    };
    let point = rules::located(
        &input.latitude,
        &input.longitude,
        input.origin,
        input.confirm_outside_brazil,
    )
    .map_err(rule)?;
    Ok(LocationFields {
        municipality_code: municipality,
        cep: rules::cep(&input.cep).map_err(rule)?,
        street: text(
            &input.street,
            200,
            "Informe o logradouro com até 200 caracteres.",
        )?,
        number: text(&input.number, 20, "Informe o número com até 20 caracteres.")?,
        district: text(
            &input.district,
            120,
            "Informe o bairro com até 120 caracteres.",
        )?,
        latitude: point.map(|p| p.0.latitude.to_string()),
        longitude: point.map(|p| p.0.longitude.to_string()),
        origin: point.map(|p| p.1.as_str().to_owned()),
    })
}

/// Endereço (município, CEP, logradouro, número, bairro) e ponto (latitude, longitude,
/// origem) gravados, devolvidos como o formulário os mostra.
fn location_input(address: [&Option<String>; 5], point: [&Option<String>; 3]) -> LocationInput {
    let [municipality, cep, street, number, district] = address;
    let [latitude, longitude, origin] = point;
    let decimal = |v: &Option<String>| {
        v.as_deref()
            .and_then(|t| t.parse::<ExactDecimal>().ok())
            .map(rules::display)
            .unwrap_or_default()
    };
    LocationInput {
        municipality: municipality.clone().unwrap_or_default(),
        cep: cep.clone().unwrap_or_default(),
        street: street.clone().unwrap_or_default(),
        number: number.clone().unwrap_or_default(),
        district: district.clone().unwrap_or_default(),
        latitude: decimal(latitude).replace('.', ""),
        longitude: decimal(longitude).replace('.', ""),
        origin: origin.as_deref().and_then(CoordinateOrigin::parse),
        confirm_outside_brazil: false,
    }
}

fn point_of(latitude: &Option<String>, longitude: &Option<String>) -> Option<GeoPoint> {
    Some(GeoPoint {
        latitude: latitude.as_deref()?.parse().ok()?,
        longitude: longitude.as_deref()?.parse().ok()?,
    })
}

fn decimal_text(value: &Option<String>) -> String {
    value
        .as_deref()
        .and_then(|t| t.parse::<ExactDecimal>().ok())
        .map(|d| rules::display(d).replace('.', ""))
        .unwrap_or_default()
}

fn dimension_label(value: &Option<String>, unit: &Option<String>) -> String {
    match (
        value
            .as_deref()
            .and_then(|v| v.parse::<ExactDecimal>().ok()),
        unit.as_deref().and_then(DimensionUnit::parse),
    ) {
        (Some(v), Some(u)) => format!("{} {}", rules::display(v), u.label()),
        _ => String::new(),
    }
}

/// O rateio gravado não acompanha a dimensão atual, ou obra linear ainda sem rateio.
fn allocation_pending(w: &StoredWork) -> bool {
    if w.version == 0 {
        return false;
    }
    if w.allocation_revision == 0 {
        return w.nature.as_deref() == Some("linear");
    }
    allocation_outdated(w)
}
fn allocation_outdated(w: &StoredWork) -> bool {
    let same = |a: &Option<String>, b: &Option<String>| {
        a.as_deref().and_then(|v| v.parse::<ExactDecimal>().ok())
            == b.as_deref().and_then(|v| v.parse::<ExactDecimal>().ok())
    };
    w.allocation_revision > 0
        && (!same(&w.allocation_dimension, &w.dimension) || w.allocation_unit != w.dimension_unit)
}

fn registration(w: &StoredWork) -> String {
    if w.version == 0 || w.nature.is_none() {
        "Cadastro incompleto: informe a natureza da obra".into()
    } else if w.municipality_code.is_none() {
        "Cadastro incompleto: informe o município".into()
    } else {
        "Cadastro completo".into()
    }
}

/// Contratos distintos da obra que a pessoa consulta (todos, para o administrador).
fn visible_contracts<'a>(w: &'a StoredWork, reach: &'a Reach) -> impl Iterator<Item = Uuid> + 'a {
    w.contract_ids.iter().copied().filter(|c| reach.sees(*c))
}

fn row(w: &StoredWork, reach: &Reach) -> WorkRow {
    WorkRow {
        id: w.id.to_string(),
        name: w.name.clone(),
        code: w.code.clone().unwrap_or_default(),
        nature: w.nature.as_deref().and_then(WorkNature::parse),
        registration: registration(w),
        enterprise: w.enterprise_title.clone().unwrap_or_default(),
        municipality: w.municipality_name.clone().unwrap_or_default(),
        uf: w.municipality_uf.clone().unwrap_or_default(),
        dimension: dimension_label(&w.dimension, &w.dimension_unit),
        located: w.latitude.is_some(),
        allocation_pending: allocation_pending(w),
        assets: w.asset_ids.len() as i64,
        contracts: visible_contracts(w, reach).count() as i64,
        external_ids: w.external_ids.clone(),
    }
}

fn work_input(w: &StoredWork) -> WorkInput {
    WorkInput {
        nature: w.nature.as_deref().and_then(WorkNature::parse),
        code: w.code.clone().unwrap_or_default(),
        enterprise_id: w.enterprise_id.map(|v| v.to_string()).unwrap_or_default(),
        cost_center_id: w.cost_center_id.map(|v| v.to_string()).unwrap_or_default(),
        description: w.description.clone().unwrap_or_default(),
        road: w.road.clone().unwrap_or_default(),
        dimension: decimal_text(&w.dimension),
        dimension_unit: w.dimension_unit.as_deref().and_then(DimensionUnit::parse),
        location: location_input(
            [
                &w.municipality_code,
                &w.cep,
                &w.street,
                &w.number,
                &w.district,
            ],
            [&w.latitude, &w.longitude, &w.coordinate_origin],
        ),
    }
}

/// Filtro de texto, natureza, UF, empreendimento, ativo e pendências.
fn matches(w: &StoredWork, f: &PortfolioFilters) -> bool {
    let needle = f.text.trim().to_lowercase();
    let text_ok = needle.is_empty()
        || w.name.to_lowercase().contains(&needle)
        || w.code
            .as_deref()
            .is_some_and(|c| c.to_lowercase().contains(&needle))
        || w.municipality_name
            .as_deref()
            .is_some_and(|c| c.to_lowercase().contains(&needle))
        || w.enterprise_title
            .as_deref()
            .is_some_and(|c| c.to_lowercase().contains(&needle))
        || w.external_ids
            .iter()
            .any(|x| x.to_lowercase().contains(&needle));
    text_ok
        && f.nature
            .is_none_or(|n| w.nature.as_deref() == Some(n.as_str()))
        && (f.uf.is_empty() || w.municipality_uf.as_deref() == Some(f.uf.as_str()))
        && (f.enterprise_id.is_empty()
            || w.enterprise_id
                .is_some_and(|e| e.to_string() == f.enterprise_id))
        && (f.asset_id.is_empty() || w.asset_ids.iter().any(|a| a.to_string() == f.asset_id))
        && (!f.unlocated || w.latitude.is_none())
        && (!f.pending || allocation_pending(w) || registration(w) != "Cadastro completo")
}

fn summarize(works: &[&StoredWork], reach: &Reach) -> PortfolioSummary {
    let mut by_nature: BTreeMap<&str, i64> = BTreeMap::new();
    let mut by_uf: BTreeMap<String, i64> = BTreeMap::new();
    let mut totals: BTreeMap<String, ExactDecimal> = BTreeMap::new();
    let mut contracts: BTreeSet<Uuid> = BTreeSet::new();
    let mut summary = PortfolioSummary {
        works: works.len() as i64,
        ..PortfolioSummary::default()
    };
    for w in works {
        let nature = w
            .nature
            .as_deref()
            .and_then(WorkNature::parse)
            .map_or("Natureza não informada", WorkNature::label);
        *by_nature.entry(nature).or_default() += 1;
        *by_uf
            .entry(
                w.municipality_uf
                    .clone()
                    .unwrap_or_else(|| "UF não informada".into()),
            )
            .or_default() += 1;
        if w.latitude.is_none() {
            summary.unlocated += 1;
        }
        if registration(w) != "Cadastro completo" {
            summary.incomplete += 1;
        }
        if allocation_pending(w) {
            summary.allocation_pending += 1;
        }
        contracts.extend(visible_contracts(w, reach));
        if let (Some(v), Some(u)) = (
            w.dimension
                .as_deref()
                .and_then(|v| v.parse::<ExactDecimal>().ok()),
            w.dimension_unit.as_deref().and_then(DimensionUnit::parse),
        ) {
            let entry = totals
                .entry(u.label().to_owned())
                .or_insert(ExactDecimal::ZERO);
            if let Ok(sum) = entry.checked_add(v) {
                *entry = sum;
            }
        }
    }
    summary.contract_links = contracts.len() as i64;
    summary.by_nature = by_nature
        .into_iter()
        .map(|(label, count)| Count {
            label: label.into(),
            count,
        })
        .collect();
    summary.by_uf = by_uf
        .into_iter()
        .map(|(label, count)| Count { label, count })
        .collect();
    summary.dimension_totals = totals
        .into_iter()
        .map(|(unit, value)| format!("{} {unit}", rules::display(value)))
        .collect();
    summary
}

/// Pessoa, empresa e alcance conferidos na transação.
struct Reach {
    tenant: Uuid,
    administrator: bool,
    /// `None`: vê todas as obras da empresa.
    visible: Option<BTreeSet<Uuid>>,
}
impl Reach {
    fn sees(&self, work: Uuid) -> bool {
        self.visible.as_ref().is_none_or(|v| v.contains(&work))
    }
}

async fn reach(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    own: &StoredMember,
) -> Result<Reach, AuthError> {
    let now = tx.now().await?;
    if own.valid_until.is_some_and(|end| end <= now) {
        return Err(denied());
    }
    let administrator = own.role == "administrator" && actor.mfa;
    let visible = if administrator {
        None
    } else {
        Some(
            access::readable_scopes(tx, tenant, actor.id, now)
                .await?
                .into_iter()
                .collect(),
        )
    };
    Ok(Reach {
        tenant,
        administrator,
        visible,
    })
}

/// Pode alterar o cadastro desta obra agora: administrador com segundo fator, ou quem tem
/// Consultar e Editar cadastro da obra na obra exata.
async fn can_edit(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    work: Uuid,
) -> Result<bool, AuthError> {
    if reach.administrator {
        return Ok(true);
    }
    if !reach.sees(work) {
        return Ok(false);
    }
    let now = tx.now().await?;
    access::permitted(
        tx,
        reach.tenant,
        actor.id,
        work,
        AccessAction::EditWork,
        now,
    )
    .await
}

/// Filtros vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct PortfolioQuery {
    pub filters: PortfolioFilters,
    pub work: Option<String>,
}

fn check_query(query: &PortfolioQuery) -> Result<(), AuthError> {
    let f = &query.filters;
    if f.text.chars().count() > 120
        || f.text.chars().any(char::is_control)
        || !(f.uf.is_empty() || rules::UF_CODES.iter().any(|(uf, _)| *uf == f.uf))
        || f.offset < 0
        || f.offset > 10_000
    {
        return Err(invalid(
            "Confira a busca: até 120 caracteres, UF pela sigla e página válida.",
        ));
    }
    for value in [&f.enterprise_id, &f.asset_id] {
        optional_id(value)?;
    }
    if let Some(work) = &query.work {
        id(work)?;
    }
    Ok(())
}

async fn portfolio_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &PortfolioQuery,
) -> Result<PortfolioState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut state = PortfolioState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        permissions: PortfolioPermissions {
            administer: false,
            mfa: actor.mfa,
        },
        filters: query.filters.clone(),
        works: vec![],
        total: 0,
        summary: PortfolioSummary::default(),
        map: vec![],
        unlocated: vec![],
        detail: None,
        enterprises: vec![],
        assets: vec![],
        cost_centers: vec![],
        contracts: vec![],
        parties: vec![],
        municipalities: vec![],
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
    state.organization = Some(summary(&org, &own)?);
    let reach = reach(tx, actor, tenant, &own).await?;
    state.permissions.administer = reach.administrator;
    // O conjunto visível é aplicado antes de qualquer filtro, total, mapa ou página.
    let all = tx.portfolio_works(tenant, None).await?;
    let visible: Vec<&StoredWork> = all.iter().filter(|w| reach.sees(w.id)).collect();
    let filtered: Vec<&StoredWork> = visible
        .iter()
        .copied()
        .filter(|w| matches(w, &query.filters))
        .collect();
    state.total = filtered.len() as i64;
    state.summary = summarize(&filtered, &reach);
    let located: Vec<(&StoredWork, GeoPoint)> = filtered
        .iter()
        .filter_map(|w| point_of(&w.latitude, &w.longitude).map(|p| (*w, p)))
        .collect();
    let points: Vec<GeoPoint> = located.iter().map(|(_, p)| *p).collect();
    state.map = located
        .iter()
        .zip(rules::project(&points, MAP_WIDTH, MAP_HEIGHT, MAP_MARGIN))
        .map(|((w, p), (x, y))| MapPoint {
            id: w.id.to_string(),
            name: w.name.clone(),
            nature: w.nature.as_deref().and_then(WorkNature::parse),
            x,
            y,
            coordinate: format!(
                "{}, {}",
                rules::display(p.latitude),
                rules::display(p.longitude)
            ),
        })
        .collect();
    state.unlocated = filtered
        .iter()
        .filter(|w| w.latitude.is_none())
        .map(|w| Choice {
            value: w.id.to_string(),
            label: w.name.clone(),
        })
        .collect();
    state.works = filtered
        .iter()
        .skip(usize::try_from(query.filters.offset).unwrap_or(0))
        .take(PORTFOLIO_PAGE as usize)
        .map(|w| row(w, &reach))
        .collect();

    // Cadastros base: completos para o administrador; para as demais pessoas, só o nome
    // dos ligados a obras visíveis, para filtrar.
    let enterprise_ids: BTreeSet<Uuid> = visible.iter().filter_map(|w| w.enterprise_id).collect();
    let asset_ids: BTreeSet<Uuid> = visible
        .iter()
        .flat_map(|w| w.asset_ids.iter().copied())
        .collect();
    state.enterprises = tx
        .portfolio_enterprises(tenant, None)
        .await?
        .into_iter()
        .filter(|e| reach.administrator || enterprise_ids.contains(&e.id))
        .map(|e| enterprise_view(e, reach.administrator))
        .collect();
    state.assets = tx
        .portfolio_assets(tenant, None)
        .await?
        .into_iter()
        .filter(|a| reach.administrator || asset_ids.contains(&a.id))
        .map(|a| asset_view(a, reach.administrator))
        .collect();
    if reach.administrator {
        state.cost_centers = tx
            .portfolio_cost_centers(tenant)
            .await?
            .into_iter()
            .map(|c| CostCenterView {
                id: c.id.to_string(),
                code: c.code,
                name: c.name,
            })
            .collect();
        state.parties = tx
            .portfolio_parties(tenant)
            .await?
            .into_iter()
            .map(|(id, name)| Choice {
                value: id.to_string(),
                label: name,
            })
            .collect();
    }
    let scopes = tx.access_scopes(tenant).await?;
    let names: BTreeMap<Uuid, String> = scopes.iter().map(|s| (s.id, s.name.clone())).collect();
    state.contracts = scopes
        .iter()
        .filter(|s| s.kind == "contract" && reach.sees(s.id))
        .map(|s| Choice {
            value: s.id.to_string(),
            label: match s.parent_id.and_then(|p| names.get(&p)) {
                // O nome da obra principal só aparece se a pessoa vê a obra.
                Some(parent) if s.parent_id.is_some_and(|p| reach.sees(p)) => {
                    format!("{} (obra principal: {parent})", s.name)
                }
                _ => s.name.clone(),
            },
        })
        .collect();

    let mut ufs: BTreeSet<String> = BTreeSet::new();
    if !query.filters.uf.is_empty() {
        ufs.insert(query.filters.uf.clone());
    }
    if let Some(work) = query.work.as_deref().map(id).transpose()? {
        let w = visible
            .iter()
            .find(|w| w.id == work)
            .ok_or_else(work_unavailable)?;
        let detail = work_detail(tx, actor, &reach, w).await?;
        if let Some(uf) = &w.municipality_uf {
            ufs.insert(uf.clone());
        }
        state.detail = Some(detail);
    }
    let mut codes: Vec<String> = vec![];
    if let Some(detail) = &state.detail {
        codes.extend(
            detail
                .allocation
                .iter()
                .flat_map(|a| a.lines.iter().map(|l| l.municipality.clone())),
        );
        codes.extend(
            detail
                .segments
                .iter()
                .map(|s| s.municipality.clone())
                .filter(|c| !c.is_empty()),
        );
    }
    for uf in &ufs {
        state.municipalities.extend(
            tx.municipalities(Some(uf), &[])
                .await?
                .into_iter()
                .map(|m| MunicipalityOption {
                    code: m.code,
                    name: m.name,
                    uf: m.uf,
                }),
        );
    }
    let missing: Vec<String> = codes
        .into_iter()
        .filter(|c| !state.municipalities.iter().any(|m| &m.code == c))
        .collect();
    if !missing.is_empty() {
        state
            .municipalities
            .extend(
                tx.municipalities(None, &missing)
                    .await?
                    .into_iter()
                    .map(|m| MunicipalityOption {
                        code: m.code,
                        name: m.name,
                        uf: m.uf,
                    }),
            );
    }
    Ok(state)
}

fn enterprise_view(e: StoredEnterprise, full: bool) -> EnterpriseView {
    EnterpriseView {
        id: e.id.to_string(),
        version: e.version,
        input: if full {
            EnterpriseInput {
                title: e.title.clone(),
                code: e.code.clone().unwrap_or_default(),
                client_party_id: e.client_party_id.map(|v| v.to_string()).unwrap_or_default(),
                cost_center_id: e.cost_center_id.map(|v| v.to_string()).unwrap_or_default(),
                description: e.description.clone().unwrap_or_default(),
            }
        } else {
            EnterpriseInput {
                title: e.title.clone(),
                ..EnterpriseInput::default()
            }
        },
        client: if full {
            e.client.unwrap_or_default()
        } else {
            String::new()
        },
        cost_center: if full {
            e.cost_center.unwrap_or_default()
        } else {
            String::new()
        },
        works: if full { e.works } else { 0 },
    }
}

fn asset_view(a: StoredAsset, full: bool) -> AssetView {
    AssetView {
        id: a.id.to_string(),
        version: a.version,
        input: AssetInput {
            name: a.name.clone(),
            kind: AssetKind::parse(&a.kind),
            tenure: if full { Tenure::parse(&a.tenure) } else { None },
            holder_party_id: if full {
                a.holder_party_id.map(|v| v.to_string()).unwrap_or_default()
            } else {
                String::new()
            },
            location: if full {
                location_input(
                    [
                        &a.municipality_code,
                        &a.cep,
                        &a.street,
                        &a.number,
                        &a.district,
                    ],
                    [&a.latitude, &a.longitude, &a.coordinate_origin],
                )
            } else {
                LocationInput::default()
            },
        },
        holder: if full {
            a.holder.unwrap_or_default()
        } else {
            String::new()
        },
        municipality: if full {
            a.municipality.unwrap_or_default()
        } else {
            String::new()
        },
        works: if full { a.works } else { 0 },
    }
}

async fn work_detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    w: &StoredWork,
) -> Result<WorkDetail, AuthError> {
    let tenant = reach.tenant;
    let links = tx.portfolio_links(tenant, w.id).await?;
    let external_ids = tx.portfolio_external_ids(tenant, w.id).await?;
    let segments = if w.segments_revision > 0 {
        tx.portfolio_segments(tenant, w.id, w.segments_revision)
            .await?
    } else {
        vec![]
    };
    let allocation = if w.allocation_revision > 0 {
        let lines = tx
            .portfolio_allocation_lines(tenant, w.id, w.allocation_revision)
            .await?;
        Some(AllocationView {
            revision: w.allocation_revision,
            names: lines
                .iter()
                .map(|l| format!("{}/{}", l.name, l.uf))
                .collect(),
            lines: lines
                .iter()
                .map(|l| AllocationInput {
                    municipality: l.municipality_code.clone(),
                    percent: decimal_text(&Some(l.percent.clone())),
                    dimension: decimal_text(&l.dimension),
                })
                .collect(),
            total: dimension_label(&w.allocation_dimension, &w.allocation_unit),
            outdated: allocation_outdated(w),
        })
    } else {
        None
    };
    Ok(WorkDetail {
        row: row(w, reach),
        version: w.version,
        can_edit: can_edit(tx, actor, reach, w.id).await?,
        input: work_input(w),
        municipality_name: match (&w.municipality_name, &w.municipality_uf) {
            (Some(n), Some(u)) => format!("{n}/{u}"),
            _ => String::new(),
        },
        links: links
            .into_iter()
            // Contrato fora do acesso da pessoa aparece sem o nome.
            .map(|l| LinkView {
                id: l.id.to_string(),
                kind: if l.kind == "asset" {
                    LinkKind::Asset
                } else {
                    LinkKind::Contract
                },
                // O identificador do contrato fora do acesso também não vai à tela.
                target_id: if l.kind == "asset" || reach.sees(l.target_id) {
                    l.target_id.to_string()
                } else {
                    String::new()
                },
                label: if l.kind == "asset" || reach.sees(l.target_id) {
                    l.label
                } else {
                    "Contrato fora do seu acesso".into()
                },
                principal: l.kind == "principal",
            })
            .collect(),
        external_ids: external_ids
            .into_iter()
            .map(|x| ExternalIdView {
                id: x.id.to_string(),
                system: x.system,
                value: x.value,
            })
            .collect(),
        segments_revision: w.segments_revision,
        segments: segments
            .into_iter()
            .map(|s| SegmentInput {
                code: s.code,
                parent: s.parent_code.unwrap_or_default(),
                description: s.description.unwrap_or_default(),
                municipality: s.municipality_code.unwrap_or_default(),
                start: decimal_text(&s.start_chainage),
                end: decimal_text(&s.end_chainage),
                extension: decimal_text(&s.extension),
            })
            .collect(),
        allocation,
    })
}

fn act(command: &PortfolioCommand) -> &'static str {
    match command {
        PortfolioCommand::CreateCostCenter { .. } => "portfolio.create_cost_center",
        PortfolioCommand::CreateEnterprise { .. } => "portfolio.create_enterprise",
        PortfolioCommand::UpdateEnterprise { .. } => "portfolio.update_enterprise",
        PortfolioCommand::CreateAsset { .. } => "portfolio.create_asset",
        PortfolioCommand::UpdateAsset { .. } => "portfolio.update_asset",
        PortfolioCommand::CreateWork { .. } => "portfolio.create_work",
        PortfolioCommand::UpdateWork { .. } => "portfolio.update_work",
        PortfolioCommand::SaveSegments { .. } => "portfolio.segments",
        PortfolioCommand::SaveAllocation { .. } => "portfolio.allocation",
        PortfolioCommand::Link { .. } => "portfolio.link",
        PortfolioCommand::EndLink { .. } => "portfolio.end_link",
        PortfolioCommand::AddExternalId { .. } => "portfolio.add_external_id",
        PortfolioCommand::EndExternalId { .. } => "portfolio.end_external_id",
    }
}

/// Atos reservados ao administrador com verificação em duas etapas.
fn admin_act(command: &PortfolioCommand) -> bool {
    matches!(
        command,
        PortfolioCommand::CreateCostCenter { .. }
            | PortfolioCommand::CreateEnterprise { .. }
            | PortfolioCommand::UpdateEnterprise { .. }
            | PortfolioCommand::CreateAsset { .. }
            | PortfolioCommand::UpdateAsset { .. }
            | PortfolioCommand::CreateWork { .. }
    ) || matches!(
        command,
        PortfolioCommand::Link {
            kind: LinkKind::Asset,
            ..
        }
    )
}

/// Municípios informados existem na tabela de referência.
async fn known_municipalities(
    tx: &mut AuthTransaction,
    codes: impl IntoIterator<Item = String>,
) -> Result<(), AuthError> {
    let codes: BTreeSet<String> = codes.into_iter().collect();
    if codes.is_empty() {
        return Ok(());
    }
    let list: Vec<String> = codes.iter().cloned().collect();
    let found = tx.municipalities(None, &list).await?;
    if found.len() != codes.len() {
        return Err(rule(PortfolioError::Municipality));
    }
    Ok(())
}

async fn party_choice(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    value: &str,
) -> Result<Option<Uuid>, AuthError> {
    let Some(party) = optional_id(value)? else {
        return Ok(None);
    };
    if !tx.portfolio_party_active(tenant, party).await? {
        return Err(invalid(
            "Escolha um cliente ou fornecedor ativo desta empresa. Cadastros inativos não são aceitos.",
        ));
    }
    Ok(Some(party))
}

async fn work_fields(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    input: &WorkInput,
) -> Result<WorkFields, AuthError> {
    let nature = input
        .nature
        .ok_or_else(|| invalid("Escolha a natureza da obra: edificação, obra linear ou outra."))?;
    let road = text(
        &input.road,
        40,
        "Informe a via ou rodovia com até 40 caracteres.",
    )?;
    if road.is_some() && nature != WorkNature::Linear {
        return Err(rule(PortfolioError::RoadRequiresLinear));
    }
    let dimension =
        rules::dimension(&input.dimension, input.dimension_unit, nature).map_err(rule)?;
    let location = location(&input.location)?;
    known_municipalities(tx, location.municipality_code.clone()).await?;
    let enterprise_id = optional_id(&input.enterprise_id)?;
    let cost_center_id = optional_id(&input.cost_center_id)?;
    if let Some(e) = enterprise_id
        && tx.portfolio_enterprises(tenant, Some(e)).await?.is_empty()
    {
        return Err(record_unavailable());
    }
    if let Some(c) = cost_center_id
        && !tx
            .portfolio_cost_centers(tenant)
            .await?
            .iter()
            .any(|cc| cc.id == c)
    {
        return Err(record_unavailable());
    }
    Ok(WorkFields {
        nature: nature.as_str().into(),
        code: rules::code(&input.code).map_err(rule)?,
        enterprise_id,
        cost_center_id,
        description: text(
            &input.description,
            2000,
            "Informe a descrição com até 2.000 caracteres.",
        )?,
        road,
        dimension: dimension.map(|d| d.0.to_string()),
        dimension_unit: dimension.map(|d| d.1.as_str().into()),
        location,
    })
}

fn location_changes(
    mut draft: AuditDraft,
    before: Option<&StoredWork>,
    after: &WorkFields,
    labels: &Labels,
) -> AuditDraft {
    let l = &after.location;
    let pairs: [(&str, Option<String>, Option<String>); 12] = [
        (
            "natureza",
            before.and_then(|b| b.nature.clone()),
            Some(after.nature.clone()),
        ),
        (
            "codigo",
            before.and_then(|b| b.code.clone()),
            after.code.clone(),
        ),
        (
            "empreendimento",
            before.and_then(|b| b.enterprise_id.map(|v| v.to_string())),
            after.enterprise_id.map(|v| v.to_string()),
        ),
        (
            "centro_de_custo",
            before.and_then(|b| b.cost_center_id.map(|v| v.to_string())),
            after.cost_center_id.map(|v| v.to_string()),
        ),
        (
            "via",
            before.and_then(|b| b.road.clone()),
            after.road.clone(),
        ),
        (
            "dimensao",
            before
                .map(|b| dimension_label(&b.dimension, &b.dimension_unit))
                .filter(|v| !v.is_empty()),
            Some(dimension_label(&after.dimension, &after.dimension_unit))
                .filter(|v| !v.is_empty()),
        ),
        (
            "municipio",
            before.and_then(|b| b.municipality_code.clone()),
            l.municipality_code.clone(),
        ),
        ("cep", before.and_then(|b| b.cep.clone()), l.cep.clone()),
        (
            "endereco",
            before
                .map(|b| {
                    format!(
                        "{} {} {}",
                        b.street.clone().unwrap_or_default(),
                        b.number.clone().unwrap_or_default(),
                        b.district.clone().unwrap_or_default()
                    )
                    .trim()
                    .to_owned()
                })
                .filter(|v| !v.is_empty()),
            Some(
                format!(
                    "{} {} {}",
                    l.street.clone().unwrap_or_default(),
                    l.number.clone().unwrap_or_default(),
                    l.district.clone().unwrap_or_default()
                )
                .trim()
                .to_owned(),
            )
            .filter(|v| !v.is_empty()),
        ),
        (
            "latitude",
            before.and_then(|b| b.latitude.clone()),
            l.latitude.clone(),
        ),
        (
            "longitude",
            before.and_then(|b| b.longitude.clone()),
            l.longitude.clone(),
        ),
        (
            "origem_coordenada",
            before.and_then(|b| b.coordinate_origin.clone()),
            l.origin.clone(),
        ),
    ];
    for (key, old, new) in pairs {
        let canon = |v: &Option<String>| {
            v.as_deref().map(|t| {
                t.parse::<ExactDecimal>()
                    .map(|d| d.to_string())
                    .unwrap_or_else(|_| t.to_owned())
            })
        };
        if canon(&old) != canon(&new) {
            if before.is_some() {
                draft = draft.before(key, labels.show(key, old));
            }
            draft = draft.after(key, labels.show(key, new));
        }
    }
    draft
}

fn link_kind(kind: LinkKind) -> &'static str {
    match kind {
        LinkKind::Asset => "asset",
        LinkKind::Contract => "contract",
    }
}

/// Valores legíveis para o histórico (revisão 012, M-4): rótulos em português no lugar dos
/// códigos internos, títulos e nomes no lugar de identificadores e decimais com vírgula.
#[derive(Default)]
struct Labels {
    enterprises: BTreeMap<Uuid, String>,
    cost_centers: BTreeMap<Uuid, String>,
    parties: BTreeMap<Uuid, String>,
    municipalities: BTreeMap<String, String>,
}

impl Labels {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        codes: impl IntoIterator<Item = Option<String>>,
    ) -> Result<Self, AuthError> {
        let codes: Vec<String> = codes
            .into_iter()
            .flatten()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let municipalities = if codes.is_empty() {
            BTreeMap::new()
        } else {
            tx.municipalities(None, &codes)
                .await?
                .into_iter()
                .map(|m| (m.code, format!("{}/{}", m.name, m.uf)))
                .collect()
        };
        Ok(Self {
            enterprises: tx
                .portfolio_enterprises(tenant, None)
                .await?
                .into_iter()
                .map(|e| (e.id, e.title))
                .collect(),
            cost_centers: tx
                .portfolio_cost_centers(tenant)
                .await?
                .into_iter()
                .map(|c| (c.id, format!("{} {}", c.code, c.name)))
                .collect(),
            parties: tx.portfolio_parties(tenant).await?.into_iter().collect(),
            municipalities,
        })
    }

    fn show(&self, key: &str, value: Option<String>) -> String {
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            return String::new();
        };
        let named = |map: &BTreeMap<Uuid, String>| {
            Uuid::parse_str(&value)
                .ok()
                .and_then(|id| map.get(&id).cloned())
                .unwrap_or_else(|| "Cadastro sem nome disponível".into())
        };
        match key {
            "natureza" => WorkNature::parse(&value).map_or(value, |v| v.label().into()),
            "tipo" => AssetKind::parse(&value).map_or(value, |v| v.label().into()),
            "posse" => Tenure::parse(&value).map_or(value, |v| v.label().into()),
            "origem_coordenada" => {
                CoordinateOrigin::parse(&value).map_or(value, |v| v.label().into())
            }
            "empreendimento" => named(&self.enterprises),
            "centro_de_custo" => named(&self.cost_centers),
            "cliente" | "titular" => named(&self.parties),
            "municipio" => self.municipalities.get(&value).cloned().unwrap_or(value),
            "latitude" | "longitude" => value
                .parse::<ExactDecimal>()
                .map(rules::display)
                .unwrap_or(value),
            _ => value,
        }
    }
}

/// Resumo verificável de linhas gravadas (revisão 012, M-6): os primeiros 16 dígitos
/// hexadecimais do SHA-256 das linhas canônicas, uma por linha.
fn digest_lines(lines: impl IntoIterator<Item = String>) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for line in lines {
        digest.update(line.as_bytes());
        digest.update(b"\n");
    }
    digest
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Até este número de municípios o histórico lista o rateio por extenso.
const ALLOCATION_AUDIT_LINES: usize = 20;

impl AuthService {
    pub async fn portfolio_context(
        &self,
        token: &str,
        query: &PortfolioQuery,
    ) -> Result<PortfolioResponse, AuthError> {
        self.limit("portfolio-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = portfolio_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(PortfolioResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    /// Municípios de uma UF para escolha, para qualquer pessoa com vínculo na empresa.
    pub async fn portfolio_municipalities(
        &self,
        token: &str,
        uf: &str,
    ) -> Result<Vec<MunicipalityOption>, AuthError> {
        self.limit("portfolio-municipalities", token, 120, 60)
            .await?;
        if !rules::UF_CODES.iter().any(|(u, _)| *u == uf) {
            return Err(invalid("Escolha a UF pela sigla de duas letras."));
        }
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(denied)?;
        membership_before_lock(&mut tx, &actor, tenant).await?;
        let list = tx
            .municipalities(Some(uf), &[])
            .await?
            .into_iter()
            .map(|m| MunicipalityOption {
                code: m.code,
                name: m.name,
                uf: m.uf,
            })
            .collect();
        tx.commit().await?;
        Ok(list)
    }

    pub async fn portfolio_execute(
        &self,
        token: &str,
        command: PortfolioCommand,
        operation_key: Option<Uuid>,
        query: &PortfolioQuery,
    ) -> Result<PortfolioResponse, AuthError> {
        self.limit("portfolio-command", token, 120, 60).await?;
        check_query(query)?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
            return Err(context_changed());
        }
        // Criação e cadastros base travam a empresa para alteração (limite de obras, códigos
        // e ordem com mudanças de vínculo); os atos sobre uma obra travam em modo
        // compartilhado, e a retirada de vínculo ou de acesso confirmada antes prevalece.
        let admin = admin_act(&command);
        let own = if admin {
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
        let reach = reach(&mut tx, &actor, tenant, &own).await?;
        if admin {
            require_mfa(&actor)?;
            if !reach.administrator {
                return Err(admin_only());
            }
        }
        let work = command.work_id().map(id).transpose()?;
        if let Some(work) = work {
            // Mesma resposta para obra inexistente, de outra empresa ou fora do acesso.
            if !reach.sees(work) {
                return Err(work_unavailable());
            }
            if tx.portfolio_lock_work(tenant, work).await?.is_none() {
                return Err(work_unavailable());
            }
            if !can_edit(&mut tx, &actor, &reach, work).await? {
                return Err(edit_denied());
            }
        }
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        if let protection::Operation::Replay(result) = &operation {
            // A autorização já foi revalidada acima com o acesso de agora.
            let subject = result.subject.clone();
            let query = PortfolioQuery {
                work: query.work.clone().or_else(|| work.map(|w| w.to_string())),
                ..query.clone()
            };
            let state = portfolio_state(&mut tx, &actor, &query).await?;
            tx.commit().await?;
            return Ok(PortfolioResponse {
                state,
                csrf: self.csrf(token),
                message: result.replay_text(),
                replayed: true,
                subject,
            });
        }
        let (message, subject) = self
            .portfolio_apply(&mut tx, &actor, &reach, &command)
            .await?;
        let result = protection::OperationResult {
            message: message.clone(),
            subject: subject.map(|s| s.to_string()),
            replay_message: None,
            scope_id: work,
        };
        protection::finish_operation(&mut tx, tenant, &operation, &result, work, None, subject)
            .await?;
        let detail = match &command {
            PortfolioCommand::CreateWork { .. } => subject.map(|s| s.to_string()),
            _ => work.map(|w| w.to_string()),
        };
        let query = PortfolioQuery {
            work: detail.or_else(|| query.work.clone()),
            ..query.clone()
        };
        let state = portfolio_state(&mut tx, &actor, &query).await?;
        tx.commit().await?;
        Ok(PortfolioResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: false,
            subject: result.subject,
        })
    }

    async fn portfolio_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        reach: &Reach,
        command: &PortfolioCommand,
    ) -> Result<(String, Option<Uuid>), AuthError> {
        let tenant = reach.tenant;
        match command {
            PortfolioCommand::CreateCostCenter { code, name, .. } => {
                let code = rules::code(code)
                    .map_err(rule)?
                    .ok_or_else(|| invalid("Informe o código do centro de custo."))?;
                let name = required(
                    name,
                    2,
                    120,
                    "Informe o nome do centro de custo com 2 a 120 caracteres.",
                )?;
                if tx.portfolio_cost_centers(tenant).await?.len() >= SCOPE_LIMIT {
                    return Err(invalid(
                        "O limite desta etapa é de 500 centros de custo por empresa.",
                    ));
                }
                let new_id = Uuid::new_v4();
                if !tx
                    .portfolio_insert_cost_center(tenant, new_id, &code, &name, actor.id)
                    .await?
                {
                    return Err(duplicate(
                        "Já existe centro de custo com este código nesta empresa. Use o existente ou outro código. Nada foi gravado.",
                    ));
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("cost_center_created", "cost_center", Some(new_id))
                        .versions(None, 1)
                        .after("codigo", code.as_str())
                        .after("nome", name.as_str()),
                )
                .await?;
                Ok(("Centro de custo cadastrado. Ele já pode ser escolhido em empreendimentos e obras.".into(), Some(new_id)))
            }
            PortfolioCommand::CreateEnterprise { enterprise, .. }
            | PortfolioCommand::UpdateEnterprise { enterprise, .. } => {
                let fields = EnterpriseFields {
                    title: required(
                        &enterprise.title,
                        2,
                        160,
                        "Informe o título do empreendimento com 2 a 160 caracteres.",
                    )?,
                    code: rules::code(&enterprise.code).map_err(rule)?,
                    client_party_id: party_choice(tx, tenant, &enterprise.client_party_id).await?,
                    cost_center_id: optional_id(&enterprise.cost_center_id)?,
                    description: text(
                        &enterprise.description,
                        2000,
                        "Informe a descrição com até 2.000 caracteres.",
                    )?,
                };
                if let Some(c) = fields.cost_center_id
                    && !tx
                        .portfolio_cost_centers(tenant)
                        .await?
                        .iter()
                        .any(|cc| cc.id == c)
                {
                    return Err(record_unavailable());
                }
                let dup = || {
                    duplicate(
                        "Já existe empreendimento com este código nesta empresa. Use o existente ou outro código. Nada foi gravado.",
                    )
                };
                if let PortfolioCommand::UpdateEnterprise {
                    enterprise_id,
                    expected_version,
                    ..
                } = command
                {
                    let target = id(enterprise_id)?;
                    let before = tx
                        .portfolio_enterprises(tenant, Some(target))
                        .await?
                        .into_iter()
                        .next()
                        .ok_or_else(record_unavailable)?;
                    if before.version != *expected_version {
                        return Err(stale());
                    }
                    match tx
                        .portfolio_update_enterprise(
                            tenant,
                            target,
                            before.version,
                            &fields,
                            actor.id,
                        )
                        .await?
                    {
                        Saved::Done => {}
                        Saved::Stale => return Err(stale()),
                        Saved::Duplicate => return Err(dup()),
                    }
                    let labels = Labels::load(tx, tenant, []).await?;
                    let mut draft =
                        AuditDraft::new("enterprise_updated", "enterprise", Some(target))
                            .versions(Some(before.version), before.version + 1);
                    if before.title != fields.title {
                        draft = draft
                            .before("titulo", before.title.as_str())
                            .after("titulo", fields.title.as_str());
                    }
                    if before.code != fields.code {
                        draft = draft
                            .before("codigo", before.code.clone().unwrap_or_default())
                            .after("codigo", fields.code.clone().unwrap_or_default());
                    }
                    if before.client_party_id != fields.client_party_id {
                        draft = draft
                            .before(
                                "cliente",
                                labels
                                    .show("cliente", before.client_party_id.map(|v| v.to_string())),
                            )
                            .after(
                                "cliente",
                                labels
                                    .show("cliente", fields.client_party_id.map(|v| v.to_string())),
                            );
                    }
                    if before.cost_center_id != fields.cost_center_id {
                        draft = draft
                            .before(
                                "centro_de_custo",
                                labels.show(
                                    "centro_de_custo",
                                    before.cost_center_id.map(|v| v.to_string()),
                                ),
                            )
                            .after(
                                "centro_de_custo",
                                labels.show(
                                    "centro_de_custo",
                                    fields.cost_center_id.map(|v| v.to_string()),
                                ),
                            );
                    }
                    protection::record(tx, tenant, actor.id, draft).await?;
                    Ok(("Empreendimento alterado.".into(), Some(target)))
                } else {
                    if tx.portfolio_enterprises(tenant, None).await?.len() >= SCOPE_LIMIT {
                        return Err(invalid(
                            "O limite desta etapa é de 500 empreendimentos por empresa.",
                        ));
                    }
                    let new_id = Uuid::new_v4();
                    if !tx
                        .portfolio_insert_enterprise(tenant, new_id, &fields, actor.id)
                        .await?
                    {
                        return Err(dup());
                    }
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        AuditDraft::new("enterprise_created", "enterprise", Some(new_id))
                            .versions(None, 1)
                            .after("titulo", fields.title.as_str())
                            .after("codigo", fields.code.clone().unwrap_or_default()),
                    )
                    .await?;
                    Ok((
                        "Empreendimento cadastrado. Ligue as obras a ele no cadastro de cada obra."
                            .into(),
                        Some(new_id),
                    ))
                }
            }
            PortfolioCommand::CreateAsset { asset, .. }
            | PortfolioCommand::UpdateAsset { asset, .. } => {
                let tenure = asset.tenure.ok_or_else(|| {
                    invalid("Escolha a situação do ativo: próprio, locado ou de terceiro.")
                })?;
                let holder = party_choice(tx, tenant, &asset.holder_party_id).await?;
                if tenure != Tenure::Owned && holder.is_none() {
                    return Err(invalid(
                        "Ativo locado ou de terceiro exige o titular: escolha o cliente ou fornecedor dono do ativo.",
                    ));
                }
                let location = location(&asset.location)?;
                known_municipalities(tx, location.municipality_code.clone()).await?;
                let fields = AssetFields {
                    name: required(
                        &asset.name,
                        2,
                        160,
                        "Informe o nome do ativo com 2 a 160 caracteres.",
                    )?,
                    kind: asset
                        .kind
                        .ok_or_else(|| invalid("Escolha o tipo do ativo."))?
                        .as_str()
                        .into(),
                    tenure: tenure.as_str().into(),
                    holder_party_id: holder,
                    location,
                };
                if let PortfolioCommand::UpdateAsset {
                    asset_id,
                    expected_version,
                    ..
                } = command
                {
                    let target = id(asset_id)?;
                    let before = tx
                        .portfolio_assets(tenant, Some(target))
                        .await?
                        .into_iter()
                        .next()
                        .ok_or_else(record_unavailable)?;
                    if before.version != *expected_version
                        || !tx
                            .portfolio_update_asset(
                                tenant,
                                target,
                                before.version,
                                &fields,
                                actor.id,
                            )
                            .await?
                    {
                        return Err(stale());
                    }
                    let labels = Labels::load(
                        tx,
                        tenant,
                        [
                            before.municipality_code.clone(),
                            fields.location.municipality_code.clone(),
                        ],
                    )
                    .await?;
                    let mut draft = AuditDraft::new("asset_updated", "asset", Some(target))
                        .versions(Some(before.version), before.version + 1);
                    for (key, old, new) in [
                        ("nome", Some(before.name.clone()), Some(fields.name.clone())),
                        ("tipo", Some(before.kind.clone()), Some(fields.kind.clone())),
                        (
                            "posse",
                            Some(before.tenure.clone()),
                            Some(fields.tenure.clone()),
                        ),
                        (
                            "titular",
                            before.holder_party_id.map(|v| v.to_string()),
                            fields.holder_party_id.map(|v| v.to_string()),
                        ),
                        (
                            "municipio",
                            before.municipality_code.clone(),
                            fields.location.municipality_code.clone(),
                        ),
                        (
                            "latitude",
                            before.latitude.clone(),
                            fields.location.latitude.clone(),
                        ),
                        (
                            "longitude",
                            before.longitude.clone(),
                            fields.location.longitude.clone(),
                        ),
                    ] {
                        let canon = |v: &Option<String>| {
                            v.as_deref().map(|t| {
                                t.parse::<ExactDecimal>()
                                    .map(|d| d.to_string())
                                    .unwrap_or_else(|_| t.to_owned())
                            })
                        };
                        if canon(&old) != canon(&new) {
                            draft = draft
                                .before(key, labels.show(key, old))
                                .after(key, labels.show(key, new));
                        }
                    }
                    protection::record(tx, tenant, actor.id, draft).await?;
                    Ok(("Ativo alterado.".into(), Some(target)))
                } else {
                    if tx.portfolio_assets(tenant, None).await?.len() >= SCOPE_LIMIT {
                        return Err(invalid("O limite desta etapa é de 500 ativos por empresa."));
                    }
                    let new_id = Uuid::new_v4();
                    tx.portfolio_insert_asset(tenant, new_id, &fields, actor.id)
                        .await?;
                    protection::record(
                        tx,
                        tenant,
                        actor.id,
                        AuditDraft::new("asset_created", "asset", Some(new_id))
                            .versions(None, 1)
                            .after("nome", fields.name.as_str())
                            .after(
                                "tipo",
                                Labels::default().show("tipo", Some(fields.kind.clone())),
                            )
                            .after(
                                "posse",
                                Labels::default().show("posse", Some(fields.tenure.clone())),
                            ),
                    )
                    .await?;
                    Ok(("Ativo cadastrado. Duas obras no mesmo ativo continuam sendo obras distintas.".into(), Some(new_id)))
                }
            }
            PortfolioCommand::CreateWork {
                name: input, work, ..
            } => {
                let name = required(
                    input,
                    2,
                    160,
                    "Informe o nome da obra com 2 a 160 caracteres, sem quebras de linha.",
                )?;
                let fields = work_fields(tx, tenant, work).await?;
                if tx.access_scopes(tenant).await?.len() >= SCOPE_LIMIT {
                    return Err(invalid(
                        "O limite desta configuração é de 500 obras, contratos e orçamentos por empresa.",
                    ));
                }
                let new_id = Uuid::new_v4();
                tx.access_create_scope(tenant, new_id, "work", &name, None, actor.id)
                    .await?;
                match tx
                    .portfolio_insert_work(tenant, new_id, &fields, actor.id)
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(stale()),
                    Saved::Duplicate => {
                        return Err(duplicate(
                            "Já existe obra com este código nesta empresa. Abra a obra existente ou use outro código. Nada foi gravado.",
                        ));
                    }
                }
                let draft = AuditDraft::new("work_created", "work", Some(new_id))
                    .scope(Some(new_id))
                    .versions(None, 1)
                    .after("nome", name.as_str());
                let labels =
                    Labels::load(tx, tenant, [fields.location.municipality_code.clone()]).await?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    location_changes(draft, None, &fields, &labels),
                )
                .await?;
                Ok((
                    "Obra cadastrada. Conceda o acesso Consultar à equipe na página de permissões para que ela apareça para outras pessoas.".into(),
                    Some(new_id),
                ))
            }
            PortfolioCommand::UpdateWork {
                work_id,
                expected_version,
                work,
                ..
            } => {
                let target = id(work_id)?;
                let before = tx
                    .portfolio_works(tenant, Some(target))
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(work_unavailable)?;
                if before.version != *expected_version {
                    return Err(stale());
                }
                let fields = work_fields(tx, tenant, work).await?;
                // Código de outra obra: só confirma qual é para quem vê essa obra (M-1).
                if let Some(code) = &fields.code
                    && let Some(owner) = tx
                        .portfolio_works(tenant, None)
                        .await?
                        .into_iter()
                        .find(|w| w.id != target && w.code.as_ref() == Some(code))
                {
                    return Err(if reach.sees(owner.id) {
                        duplicate_owned(format!(
                            "A obra {} já usa este código nesta empresa. Use outro código. Nada foi gravado.",
                            owner.name
                        ))
                    } else {
                        code_refused()
                    });
                }
                // Empreendimento e centro de custo são cadastros do administrador.
                if !reach.administrator
                    && (fields.enterprise_id != before.enterprise_id
                        || fields.cost_center_id != before.cost_center_id)
                {
                    return Err(admin_only());
                }
                if before.segments_revision > 0
                    && fields.nature != "linear"
                    && !tx
                        .portfolio_segments(tenant, target, before.segments_revision)
                        .await?
                        .is_empty()
                {
                    return Err(invalid(
                        "Esta obra tem trechos gravados. Para mudar a natureza, grave antes uma lista de trechos vazia.",
                    ));
                }
                let outcome = if before.version == 0 {
                    tx.portfolio_insert_work(tenant, target, &fields, actor.id)
                        .await?
                } else {
                    tx.portfolio_update_work(tenant, target, before.version, &fields, actor.id)
                        .await?
                };
                match outcome {
                    Saved::Done => {}
                    Saved::Stale => return Err(stale()),
                    Saved::Duplicate => return Err(code_refused()),
                }
                let draft = AuditDraft::new("work_updated", "work", Some(target))
                    .scope(Some(target))
                    .versions(
                        (before.version > 0).then_some(before.version),
                        before.version + 1,
                    );
                let labels = Labels::load(
                    tx,
                    tenant,
                    [
                        before.municipality_code.clone(),
                        fields.location.municipality_code.clone(),
                    ],
                )
                .await?;
                let draft = location_changes(
                    draft,
                    (before.version > 0).then_some(&before),
                    &fields,
                    &labels,
                );
                protection::record(tx, tenant, actor.id, draft).await?;
                let dimension_changed = before.version > 0
                    && before.allocation_revision > 0
                    && (before
                        .dimension
                        .as_deref()
                        .and_then(|v| v.parse::<ExactDecimal>().ok())
                        != fields
                            .dimension
                            .as_deref()
                            .and_then(|v| v.parse::<ExactDecimal>().ok())
                        || before.dimension_unit != fields.dimension_unit);
                Ok((
                    if dimension_changed {
                        "Cadastro da obra gravado. A dimensão mudou: grave de novo o rateio por município para que ele feche com a nova dimensão.".into()
                    } else {
                        "Cadastro da obra gravado.".into()
                    },
                    Some(target),
                ))
            }
            PortfolioCommand::SaveSegments {
                work_id,
                expected_version,
                segments,
                ..
            } => {
                let target = id(work_id)?;
                let before = self
                    .registered(tx, tenant, target, *expected_version)
                    .await?;
                let nature = before
                    .nature
                    .as_deref()
                    .and_then(WorkNature::parse)
                    .ok_or_else(needs_registration)?;
                let checked = rules::check_segments(nature, segments).map_err(rule)?;
                // Lista vazia só retira trechos existentes; sem trechos, não há o que gravar
                // (o banco também recusa revisão vazia sem trechos anteriores).
                if checked.is_empty()
                    && (before.segments_revision == 0
                        || tx
                            .portfolio_segments(tenant, target, before.segments_revision)
                            .await?
                            .is_empty())
                {
                    return Err(invalid(
                        "A obra não tem trechos para retirar. Inclua ao menos um trecho para gravar uma revisão. Nada foi gravado.",
                    ));
                }
                known_municipalities(tx, checked.iter().filter_map(|s| s.municipality.clone()))
                    .await?;
                let revision = before.segments_revision + 1;
                let rows: Vec<StoredSegment> = checked
                    .iter()
                    .map(|s| StoredSegment {
                        position: s.position,
                        code: s.code.clone(),
                        parent_code: s.parent.clone(),
                        description: s.description.clone(),
                        municipality_code: s.municipality.clone(),
                        start_chainage: s.start.map(|v| v.to_string()),
                        end_chainage: s.end.map(|v| v.to_string()),
                        extension: s.extension.map(|v| v.to_string()),
                    })
                    .collect();
                tx.portfolio_insert_segments(tenant, target, revision, &rows, actor.id)
                    .await?;
                if !tx
                    .portfolio_bump_work(
                        tenant,
                        target,
                        before.version,
                        Some(revision),
                        None,
                        actor.id,
                    )
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("work_segments_saved", "work", Some(target))
                        .scope(Some(target))
                        .versions(Some(before.version), before.version + 1)
                        .after("revisao", revision)
                        .after(
                            "trechos",
                            rows.iter().filter(|s| s.parent_code.is_none()).count(),
                        )
                        .after(
                            "subtrechos",
                            rows.iter().filter(|s| s.parent_code.is_some()).count(),
                        )
                        .after(
                            "conferencia_linhas",
                            digest_lines(rows.iter().map(|s| {
                                format!(
                                    "{};{};{};{};{};{};{}",
                                    s.code,
                                    s.parent_code.clone().unwrap_or_default(),
                                    s.municipality_code.clone().unwrap_or_default(),
                                    s.start_chainage.clone().unwrap_or_default(),
                                    s.end_chainage.clone().unwrap_or_default(),
                                    s.extension.clone().unwrap_or_default(),
                                    s.description.clone().unwrap_or_default()
                                )
                            })),
                        ),
                )
                .await?;
                Ok((
                    format!(
                        "Trechos gravados na revisão {revision}. A revisão anterior fica guardada sem alteração."
                    ),
                    Some(target),
                ))
            }
            PortfolioCommand::SaveAllocation {
                work_id,
                expected_version,
                lines,
                ..
            } => {
                let target = id(work_id)?;
                let before = self
                    .registered(tx, tenant, target, *expected_version)
                    .await?;
                let total = match (
                    before
                        .dimension
                        .as_deref()
                        .and_then(|v| v.parse::<ExactDecimal>().ok()),
                    before
                        .dimension_unit
                        .as_deref()
                        .and_then(DimensionUnit::parse),
                ) {
                    (Some(v), Some(u)) => Some((v, u)),
                    _ => None,
                };
                let checked = rules::validate_allocation(lines, total).map_err(rule)?;
                known_municipalities(tx, checked.iter().map(|l| l.municipality.clone())).await?;
                let revision = before.allocation_revision + 1;
                let stored: Vec<(String, String, Option<String>)> = checked
                    .iter()
                    .map(|l| {
                        (
                            l.municipality.clone(),
                            l.percent.to_string(),
                            l.dimension.map(|d| d.to_string()),
                        )
                    })
                    .collect();
                let total_text = total.map(|(v, u)| (v.to_string(), u.as_str()));
                tx.portfolio_insert_allocation(
                    tenant,
                    target,
                    revision,
                    total_text.as_ref().map(|(v, u)| (v.as_str(), *u)),
                    &stored,
                    actor.id,
                )
                .await?;
                if !tx
                    .portfolio_bump_work(
                        tenant,
                        target,
                        before.version,
                        None,
                        Some(revision),
                        actor.id,
                    )
                    .await?
                {
                    return Err(stale());
                }
                // Até 20 municípios o rateio vai por extenso; acima disso, só a quantidade e
                // o resumo das linhas, que cabem no registro de qualquer tamanho de rateio.
                let mut draft =
                    AuditDraft::new("work_allocation_saved", "work", Some(target))
                        .scope(Some(target))
                        .versions(Some(before.version), before.version + 1)
                        .after("revisao", revision)
                        .after("municipios", stored.len())
                        .after(
                            "conferencia_linhas",
                            digest_lines(stored.iter().map(|(m, p, d)| {
                                format!("{m};{p};{}", d.clone().unwrap_or_default())
                            })),
                        );
                if stored.len() <= ALLOCATION_AUDIT_LINES {
                    let labels =
                        Labels::load(tx, tenant, stored.iter().map(|(m, _, _)| Some(m.clone())))
                            .await?;
                    let unit = total.map(|(_, u)| u.label()).unwrap_or_default();
                    draft = draft.after(
                        "rateio",
                        checked
                            .iter()
                            .map(|l| {
                                let place = labels.show("municipio", Some(l.municipality.clone()));
                                match l.dimension {
                                    Some(d) => format!(
                                        "{place}: {}% e {} {unit}",
                                        rules::display(l.percent),
                                        rules::display(d)
                                    ),
                                    None => format!("{place}: {}%", rules::display(l.percent)),
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("; "),
                    );
                }
                protection::record(tx, tenant, actor.id, draft).await?;
                Ok((
                    format!(
                        "Rateio gravado na revisão {revision}: soma 100%{}.",
                        if total.is_some() {
                            " e a dimensão total da obra"
                        } else {
                            ""
                        }
                    ),
                    Some(target),
                ))
            }
            PortfolioCommand::Link {
                work_id,
                expected_version,
                kind,
                target_id,
                ..
            } => {
                let work = id(work_id)?;
                let before = self.registered(tx, tenant, work, *expected_version).await?;
                let target = id(target_id)?;
                let label = match kind {
                    LinkKind::Asset => {
                        tx.portfolio_assets(tenant, Some(target))
                            .await?
                            .into_iter()
                            .next()
                            .ok_or_else(record_unavailable)?
                            .name
                    }
                    LinkKind::Contract => {
                        let scope = tx
                            .access_scopes(tenant)
                            .await?
                            .into_iter()
                            .find(|s| s.id == target && s.kind == "contract")
                            .filter(|s| reach.sees(s.id))
                            .ok_or_else(record_unavailable)?;
                        if scope.parent_id == Some(work) {
                            return Err(invalid(
                                "Este contrato já pertence a esta obra como obra principal. Não é preciso vinculá-lo.",
                            ));
                        }
                        scope.name
                    }
                };
                let new_id = Uuid::new_v4();
                if !tx
                    .portfolio_insert_link(tenant, new_id, work, link_kind(*kind), target, actor.id)
                    .await?
                {
                    return Err(duplicate(
                        "Este vínculo já existe na obra. Nada foi gravado.",
                    ));
                }
                if !tx
                    .portfolio_bump_work(tenant, work, before.version, None, None, actor.id)
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("work_linked", "work", Some(work))
                        .scope(Some(work))
                        .versions(Some(before.version), before.version + 1)
                        .after(
                            "tipo_vinculo",
                            if *kind == LinkKind::Asset {
                                "Ativo"
                            } else {
                                "Contrato"
                            },
                        )
                        // O contrato fica só como referência: o histórico mostra o nome a
                        // quem consulta o contrato quando lê (revisão 012, I-2).
                        .after(
                            if *kind == LinkKind::Asset {
                                "vinculo"
                            } else {
                                "contrato"
                            },
                            if *kind == LinkKind::Asset {
                                label
                            } else {
                                target.to_string()
                            },
                        ),
                )
                .await?;
                Ok((
                    "Vínculo gravado. Ele é só organizacional: não cria rateio, custo, saldo nem acesso.".into(),
                    Some(work),
                ))
            }
            PortfolioCommand::EndLink {
                work_id,
                expected_version,
                link_id,
                reason: why,
                ..
            } => {
                let work = id(work_id)?;
                let before = self.registered(tx, tenant, work, *expected_version).await?;
                let why = reason(why)?;
                let link = id(link_id)?;
                // Encerrar vínculo de ativo também é ato de administrador.
                let current = tx.portfolio_links(tenant, work).await?;
                let found = current
                    .iter()
                    .find(|l| l.id == link && l.kind != "principal")
                    .ok_or_else(record_unavailable)?;
                if found.kind == "asset" && !reach.administrator {
                    return Err(admin_only());
                }
                let ended = tx
                    .portfolio_end_link(tenant, work, link, &why, actor.id)
                    .await?
                    .ok_or_else(stale)?;
                if !tx
                    .portfolio_bump_work(tenant, work, before.version, None, None, actor.id)
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("work_link_ended", "work", Some(work))
                        .scope(Some(work))
                        .versions(Some(before.version), before.version + 1)
                        .reason(&why)
                        .after(
                            "tipo_vinculo",
                            if ended.kind == "asset" {
                                "Ativo"
                            } else {
                                "Contrato"
                            },
                        )
                        .after(
                            if ended.kind == "asset" {
                                "vinculo"
                            } else {
                                "contrato"
                            },
                            if ended.kind == "asset" {
                                ended.label.clone()
                            } else {
                                ended.target_id.to_string()
                            },
                        ),
                )
                .await?;
                Ok((
                    "Vínculo encerrado. O registro continua no histórico da obra.".into(),
                    Some(work),
                ))
            }
            PortfolioCommand::AddExternalId {
                work_id,
                expected_version,
                system,
                value,
                ..
            } => {
                let work = id(work_id)?;
                let before = self.registered(tx, tenant, work, *expected_version).await?;
                let system = required(
                    system,
                    2,
                    40,
                    "Informe o sistema de origem com 2 a 40 caracteres.",
                )?;
                let value = required(
                    value,
                    1,
                    80,
                    "Informe o código no outro sistema com até 80 caracteres.",
                )?;
                if tx.portfolio_external_ids(tenant, work).await?.len() >= 20 {
                    return Err(invalid("Uma obra admite até 20 identificações externas."));
                }
                // Só confirma em qual obra está a identificação para quem vê essa obra
                // (revisão 012, M-1). A recusa em si continua inevitável: a identificação
                // é única na empresa (decisão 0009).
                let wanted = format!("{system}: {value}").to_uppercase();
                if let Some(owner) = tx
                    .portfolio_works(tenant, None)
                    .await?
                    .into_iter()
                    .find(|w| w.external_ids.iter().any(|x| x.to_uppercase() == wanted))
                {
                    return Err(if reach.sees(owner.id) {
                        duplicate_owned(format!(
                            "Esta identificação externa já está ligada à obra {}. Confira o sistema e o código. Nada foi gravado.",
                            owner.name
                        ))
                    } else {
                        external_id_refused()
                    });
                }
                let new_id = Uuid::new_v4();
                if !tx
                    .portfolio_insert_external_id(tenant, new_id, work, &system, &value, actor.id)
                    .await?
                {
                    return Err(external_id_refused());
                }
                if !tx
                    .portfolio_bump_work(tenant, work, before.version, None, None, actor.id)
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("work_external_id_added", "work", Some(work))
                        .scope(Some(work))
                        .versions(Some(before.version), before.version + 1)
                        .after("identificacao_externa", format!("{system}: {value}")),
                )
                .await?;
                Ok(("Identificação externa gravada.".into(), Some(work)))
            }
            PortfolioCommand::EndExternalId {
                work_id,
                expected_version,
                external_id,
                reason: why,
                ..
            } => {
                let work = id(work_id)?;
                let before = self.registered(tx, tenant, work, *expected_version).await?;
                let why = reason(why)?;
                let ended = tx
                    .portfolio_end_external_id(tenant, work, id(external_id)?, &why, actor.id)
                    .await?
                    .ok_or_else(record_unavailable)?;
                if !tx
                    .portfolio_bump_work(tenant, work, before.version, None, None, actor.id)
                    .await?
                {
                    return Err(stale());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("work_external_id_ended", "work", Some(work))
                        .scope(Some(work))
                        .versions(Some(before.version), before.version + 1)
                        .reason(&why)
                        .before(
                            "identificacao_externa",
                            format!("{}: {}", ended.system, ended.value),
                        ),
                )
                .await?;
                Ok((
                    "Identificação externa encerrada. O registro continua no histórico.".into(),
                    Some(work),
                ))
            }
        }
    }

    /// Obra com cadastro de carteira, já travada; confere a versão esperada quando informada.
    async fn registered(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        work: Uuid,
        expected: impl Into<Option<i64>>,
    ) -> Result<StoredWork, AuthError> {
        let w = tx
            .portfolio_works(tenant, Some(work))
            .await?
            .into_iter()
            .next()
            .ok_or_else(work_unavailable)?;
        if w.version == 0 {
            return Err(needs_registration());
        }
        if expected.into().is_some_and(|v| v != w.version) {
            return Err(stale());
        }
        Ok(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(version: i64, nature: Option<&str>) -> StoredWork {
        StoredWork {
            id: Uuid::new_v4(),
            name: "Obra Fictícia".into(),
            nature: nature.map(Into::into),
            code: None,
            enterprise_id: None,
            enterprise_title: None,
            cost_center_id: None,
            description: None,
            road: None,
            dimension: Some("1000.000000".into()),
            dimension_unit: Some("m".into()),
            municipality_code: Some("4299001".into()),
            municipality_name: Some("Município Fictício Alfa".into()),
            municipality_uf: Some("SC".into()),
            cep: None,
            street: None,
            number: None,
            district: None,
            latitude: None,
            longitude: None,
            coordinate_origin: None,
            segments_revision: 0,
            allocation_revision: 0,
            version,
            asset_ids: vec![],
            contract_ids: vec![],
            external_ids: vec![],
            allocation_dimension: None,
            allocation_unit: None,
        }
    }

    #[test]
    fn allocation_follows_the_current_dimension() {
        let mut w = stored(2, Some("linear"));
        assert!(allocation_pending(&w), "obra linear sem rateio");
        w.allocation_revision = 1;
        w.allocation_dimension = Some("1000".into());
        w.allocation_unit = Some("m".into());
        assert!(!allocation_pending(&w), "escala diferente, mesmo valor");
        w.dimension = Some("1200".into());
        assert!(allocation_pending(&w));
        assert!(!allocation_pending(&stored(0, None)));
        assert!(!allocation_pending(&stored(1, Some("building"))));
    }

    #[test]
    fn totals_never_mix_units_and_count_each_work_once() {
        let a = stored(1, Some("linear"));
        let mut b = stored(1, Some("building"));
        b.dimension = Some("250.5".into());
        b.dimension_unit = Some("m2".into());
        b.asset_ids = vec![Uuid::new_v4(), Uuid::new_v4()];
        let shared = Uuid::new_v4();
        let hidden = Uuid::new_v4();
        b.contract_ids = vec![shared, Uuid::new_v4()];
        let mut c = stored(1, Some("linear"));
        // O mesmo contrato em duas obras conta uma vez; o invisível não conta.
        c.contract_ids = vec![shared, hidden];
        let all = Reach {
            tenant: Uuid::nil(),
            administrator: true,
            visible: None,
        };
        let s = summarize(&[&a, &b, &c], &all);
        assert_eq!(s.works, 3);
        assert_eq!(s.dimension_totals, ["2.000 m", "250,5 m²"]);
        assert_eq!(s.contract_links, 3);
        let some = Reach {
            tenant: Uuid::nil(),
            administrator: false,
            visible: Some([a.id, b.id, c.id, shared].into_iter().collect()),
        };
        assert_eq!(summarize(&[&a, &b, &c], &some).contract_links, 1);
        assert_eq!(row(&c, &some).contracts, 1);
        assert_eq!(s.unlocated, 3);
    }
}
